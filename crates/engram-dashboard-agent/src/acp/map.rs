//! The pure mapping from ACP session updates and prompt responses to the core's output events, and the ACP turn classifier.
//!
//! No I/O, clock or threads — the link feeds updates in arrival order. The only state here is the open thinking block and
//!   the exact secrets the link issued; what needs the link's state comes in as an argument (the refused-call set,
//!   whether a cancel hold is on) and what the link acts on goes back raw (the usage `_meta`, the word of a dropped update
//!   kind, a tool's text output, a count of ids replaced for length).
//! Every text and JSON payload is capped and every peer id is bounded in length before it becomes an event: the replay
//!   ring evicts every other entry to fit one event over its single-event cap, so one oversized line would wipe the
//!   conversation's rewind.
// ADR-0475

use std::borrow::Cow;
use std::fmt;

use serde_json::{Map, Value};

use super::redact::Secrets;
use super::rpc::RpcError;
use super::schema::{
    ContentBlock, PromptResponse, ReportedUsage, SessionUpdate, StopReason, ToolCallContent,
    ToolCallStatus, ToolKind,
};
use super::{Len, Shape};
use crate::turn::{TurnEndKind, TurnSignal};
use crate::types::{OutputEvent, ToolCategory, ToolOutcome, TurnOutcome};

/// The cap, in characters, on one text payload (message chunk, thinking block, history bubble, tool title or output).
const MAX_TEXT_CHARS: usize = 64 * 1024;

/// The cap, in bytes, on one JSON payload (`args_json`, a plan). Over it the payload becomes [`truncated_json`] — cut JSON
///   would not parse.
const MAX_JSON_BYTES: usize = 256 * 1024;

/// The cap, in characters, on the agent's error text of a failed prompt.
const MAX_ERROR_CHARS: usize = 1024;

/// The most bytes a peer id (tool call id, message id) keeps as written — the codex decoder's limit. A longer id is
///   replaced by [`surrogate_id`], not cut: ids are compared for equality, and two cut ids could read as one.
const MAX_ID_BYTES: usize = 128;

/// The prefix of every [`surrogate_id`] — reserved: a peer id that starts with it is replaced as well.
const SURROGATE_PREFIX: &str = "h:";

/// The title prefix of an MCP tool call.
const MCP_TOOL_PREFIX: &str = "mcp__";

/// How a prompt response's `usage` becomes [`OutputEvent::Usage`]`.input_tokens` — the harness declares it.
// ADR-0475: token parity — the shown input number keeps its meaning per harness when its chat moves to ACP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTokens {
    /// `inputTokens` as the adapter sent it.
    AsSent,
    /// `inputTokens + cachedReadTokens + cachedWriteTokens` — the full prompt, for an adapter whose `inputTokens` leaves the
    ///   cache out.
    WithCache,
}

/// The text a tool call's content shows, as of this update. ACP replaces a call's content on every update that carries it,
///   so this is the whole current text, not an increment — an empty `text` clears it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ToolText {
    pub(crate) id: String,
    pub(crate) text: String,
}

/// What one update maps to.
#[derive(Default)]
pub(crate) struct Mapped {
    pub(crate) events: Vec<OutputEvent>,
    pub(crate) tool_text: Option<ToolText>,
    /// A `usage_update`'s `_meta`, raw — the harness reads its vendor keys.
    pub(crate) usage_meta: Option<Value>,
    /// The kind word of an update that mapped to nothing: an unmapped kind, or a chunk whose content block is not text.
    pub(crate) dropped: Option<String>,
    /// Peer ids in this update carried as their [`surrogate_id`] — over [`MAX_ID_BYTES`], or in the surrogate namespace.
    pub(crate) oversized_ids: usize,
}

/// The mapping state of one session.
#[derive(Default)]
pub(crate) struct Mapper {
    /// Consecutive thought chunks, emitted as one thinking row when another update kind arrives or the turn ends.
    thinking: Option<String>,
    /// Exact values the link issued (its bearers), replaced in the agent text the mapper masks (error and tool text).
    secrets: Secrets,
}

impl Mapper {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A mapper that also replaces these exact values in the agent's error and tool text.
    pub(crate) fn with_secrets(secrets: Secrets) -> Self {
        Self {
            thinking: None,
            secrets,
        }
    }

    /// Maps one `session/update`. `refused` answers whether the host refused the permission request of a tool call; it is
    ///   asked with the call's [`bounded_id`], so the link keys its refused set by that same function.
    pub(crate) fn update(
        &mut self,
        update: &SessionUpdate,
        refused: impl Fn(&str) -> bool,
    ) -> Mapped {
        let mut out = Mapped::default();
        if !matches!(update, SessionUpdate::AgentThoughtChunk(_)) {
            out.events.extend(self.flush_thinking());
        }
        match update {
            SessionUpdate::AgentThoughtChunk(chunk) => match &chunk.content {
                ContentBlock::Text { text } => self.push_thought(text),
                ContentBlock::Other => out.dropped = Some(update.kind().to_owned()),
            },
            SessionUpdate::AgentMessageChunk(chunk) => match &chunk.content {
                ContentBlock::Text { text } => {
                    let message_id = chunk
                        .message_id
                        .as_deref()
                        .map(|id| carried_id(id, &mut out));
                    out.events.push(OutputEvent::TextDelta {
                        text: clip(text, MAX_TEXT_CHARS),
                        turn_id: None,
                        message_id,
                    });
                }
                ContentBlock::Other => out.dropped = Some(update.kind().to_owned()),
            },
            SessionUpdate::UserMessageChunk(chunk) => match &chunk.content {
                ContentBlock::Text { text } => out.events.push(user_bubble(text, None)),
                ContentBlock::Other => out.dropped = Some(update.kind().to_owned()),
            },
            SessionUpdate::ToolCall(call) => {
                let id = carried_id(&call.tool_call_id, &mut out);
                out.events.push(OutputEvent::ToolCall {
                    name: clip(&call.title, MAX_TEXT_CHARS),
                    args_json: call
                        .raw_input
                        .as_ref()
                        .map_or_else(|| "{}".to_owned(), capped_json),
                    id: Some(id.clone()),
                    turn_id: None,
                    message_id: None,
                    category: tool_category(&call.title, call.kind),
                });
                // A new call has no earlier content to clear, so an empty list shows nothing.
                let content = (!call.content.is_empty()).then_some(call.content.as_slice());
                let refused = refused(&id);
                tool_progress(&id, call.status, content, refused, &self.secrets, &mut out);
            }
            SessionUpdate::ToolCallUpdate(change) => {
                let id = carried_id(&change.tool_call_id, &mut out);
                let refused = refused(&id);
                tool_progress(
                    &id,
                    change.status,
                    change.content.as_deref(),
                    refused,
                    &self.secrets,
                    &mut out,
                );
            }
            SessionUpdate::Plan(plan) => {
                let mut json = Map::new();
                json.insert("entries".to_owned(), Value::Array(plan.entries.clone()));
                out.events.push(OutputEvent::Structured {
                    kind: "plan".to_owned(),
                    json: capped_json(&Value::Object(json)),
                });
            }
            SessionUpdate::UsageUpdate(usage) => out.usage_meta = usage.meta.clone(),
            SessionUpdate::Unknown { kind } => out.dropped = Some(kind.clone()),
        }
        out
    }

    /// The user bubble of a live input, written by the link at the prompt write — after the thinking block still open, so
    ///   that block stays in the turn it came from. `uuid` = the queued input's id, so the frontend places the bubble where
    ///   the input's `Delivered` ack puts it and draws it once.
    // ADR-0231
    // ADR-0475
    pub(crate) fn live_user_bubble(&mut self, text: &str, input_id: &str) -> Vec<OutputEvent> {
        let mut events: Vec<OutputEvent> = self.flush_thinking().into_iter().collect();
        events.push(user_bubble(text, Some(input_id)));
        events
    }

    /// The end of a `session/load` history replay (its response arrived): the thinking block the history left open.
    pub(crate) fn finish_replay(&mut self) -> Vec<OutputEvent> {
        self.flush_thinking().into_iter().collect()
    }

    /// Maps the response to `session/prompt`: the open thinking block, the turn's usage when readable, then its end.
    pub(crate) fn prompt_response(
        &mut self,
        response: Result<&PromptResponse, &RpcError>,
        tokens: InputTokens,
    ) -> Vec<OutputEvent> {
        let mut events: Vec<OutputEvent> = self.flush_thinking().into_iter().collect();
        match response {
            Ok(response) => {
                events.extend(usage(response, tokens));
                events.push(OutputEvent::TurnEnd {
                    turn_id: None,
                    outcome: outcome(response.stop_reason),
                });
            }
            Err(error) => {
                events.push(OutputEvent::Error(self.error_text(error)));
                events.push(OutputEvent::TurnEnd {
                    turn_id: None,
                    outcome: TurnOutcome::Failed { detail: None },
                });
            }
        }
        events
    }

    /// The end the link shows at once when the user cancels: the open thinking block, then an interrupted end. The
    ///   adapter's own response comes later and maps through [`Self::late_prompt_response`].
    // ADR-0475: the cancelled turn ends for the UI now; its late response may only add usage.
    pub(crate) fn synthetic_end(&mut self) -> Vec<OutputEvent> {
        let mut events: Vec<OutputEvent> = self.flush_thinking().into_iter().collect();
        events.push(OutputEvent::TurnEnd {
            turn_id: None,
            outcome: TurnOutcome::Interrupted,
        });
        events
    }

    /// Maps a prompt response that arrives after [`Self::synthetic_end`]: usage only, whatever the stop reason or error —
    ///   the turn has already ended. A thinking block opened after the cancel is discarded, not drawn.
    // ADR-0475
    pub(crate) fn late_prompt_response(
        &mut self,
        response: Result<&PromptResponse, &RpcError>,
        tokens: InputTokens,
    ) -> Vec<OutputEvent> {
        self.thinking = None;
        match response {
            Ok(response) => usage(response, tokens).into_iter().collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The buffer is bounded in bytes (a character is at most 4 bytes); the character cap applies at the flush.
    fn push_thought(&mut self, text: &str) {
        let block = self.thinking.get_or_insert_with(String::new);
        if block.len() <= MAX_TEXT_CHARS * 4 {
            block.push_str(text);
        }
    }

    /// The block shape the renderer reads for a thinking row (`{type: "thinking", thinking}`).
    fn flush_thinking(&mut self) -> Option<OutputEvent> {
        let text = self.thinking.take()?;
        let mut block = Map::new();
        block.insert("type".to_owned(), Value::from("thinking"));
        block.insert(
            "thinking".to_owned(),
            Value::from(clip(&text, MAX_TEXT_CHARS)),
        );
        Some(OutputEvent::Structured {
            kind: "thinking".to_owned(),
            json: Value::Object(block).to_string(),
        })
    }

    /// Masked before the cap — both maskers need the whole token to find it.
    fn error_text(&self, error: &RpcError) -> String {
        let message = clip(&self.secrets.mask(&error.message), MAX_ERROR_CHARS);
        format!("agent error {}: {message}", error.code)
    }
}

/// `{type: "text", text, uuid?}` under kind `user` — the queued-input bubble shape the accumulator already reads.
fn user_bubble(text: &str, uuid: Option<&str>) -> OutputEvent {
    #[derive(serde::Serialize)]
    struct TextBlock<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        text: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        uuid: Option<&'a str>,
    }
    let text = clip(text, MAX_TEXT_CHARS);
    let block = TextBlock {
        kind: "text",
        text: &text,
        uuid,
    };
    OutputEvent::Structured {
        kind: "user".to_owned(),
        // Serializing two strings and an optional string cannot fail.
        json: serde_json::to_string(&block).unwrap_or_default(),
    }
}

/// The turn classifier of every ACP link: the live bubble and every drawn update are progress, [`OutputEvent::TurnEnd`]
///   is the end. Each update maps to its own events and the bridge never emits `MessageDone`, so only `TurnEnd` ends a turn.
// ADR-0475
pub(crate) fn classify_turn(event: &OutputEvent) -> Option<TurnSignal> {
    match event {
        OutputEvent::TextDelta { .. }
        | OutputEvent::ToolCall { .. }
        | OutputEvent::Structured { .. } => Some(TurnSignal::Progress),
        OutputEvent::TurnEnd { outcome, .. } => Some(TurnSignal::Ended(match outcome {
            TurnOutcome::Completed => TurnEndKind::Clean,
            TurnOutcome::Failed { .. } => TurnEndKind::Failed,
            TurnOutcome::Interrupted | TurnOutcome::Unknown => TurnEndKind::Other,
        })),
        // A tool result or output can come after the turn's end (ADR-0241), and usage, errors and queue events are not progress.
        OutputEvent::ToolResult { .. }
        | OutputEvent::ToolOutput { .. }
        | OutputEvent::Usage { .. }
        | OutputEvent::Error(_)
        | OutputEvent::MessageDone { .. }
        | OutputEvent::TerminalBytes(_)
        | OutputEvent::QueuedInput(_) => None,
    }
}

/// The id the events carry for a peer id: as written when it is within [`MAX_ID_BYTES`] and outside the surrogate
///   namespace, else its [`surrogate_id`]. A short peer id that starts with [`SURROGATE_PREFIX`] is replaced too, so no
///   peer id can equal another id's surrogate. The link keys its refused set with this function.
pub(crate) fn bounded_id(id: &str) -> Cow<'_, str> {
    if id.len() <= MAX_ID_BYTES && !id.starts_with(SURROGATE_PREFIX) {
        Cow::Borrowed(id)
    } else {
        Cow::Owned(surrogate_id(id))
    }
}

/// [`bounded_id`] as an owned string, a replaced id counted on `out`.
fn carried_id(id: &str, out: &mut Mapped) -> String {
    let bounded = bounded_id(id);
    if matches!(bounded, Cow::Owned(_)) {
        out.oversized_ids += 1;
    }
    bounded.into_owned()
}

/// `h:` + 16 hex digits of the SHA-256 of the whole id: the same long id always gets the same short one, so a call, its
///   updates, its text and its result still link up. SHA-256 is fixed across runs and builds (a `RandomState` hash is not).
fn surrogate_id(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(id.as_bytes());
    let mut out = String::from(SURROGATE_PREFIX);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// A failed status ends the call as failed, or as refused when the host refused its permission request. A completed
///   status maps to nothing. Content present replaces the shown text, an empty list included. `id` is the call's
///   [`bounded_id`]; `refused` was asked with it.
// ADR-0241: absence of a result is not success — no translator emits `Completed`.
fn tool_progress(
    id: &str,
    status: Option<ToolCallStatus>,
    content: Option<&[ToolCallContent]>,
    refused: bool,
    secrets: &Secrets,
    out: &mut Mapped,
) {
    if let Some(content) = content {
        out.tool_text = Some(ToolText {
            id: id.to_owned(),
            text: tool_text(content, secrets),
        });
    }
    if status == Some(ToolCallStatus::Failed) {
        let outcome = if refused {
            ToolOutcome::Refused
        } else {
            ToolOutcome::Failed
        };
        out.events.push(OutputEvent::ToolResult {
            id: id.to_owned(),
            outcome,
        });
    }
}

/// The text pieces of a tool call's content joined by newlines; a diff shows as `--- path` / `+++ path` and its old
///   lines as `-`, its new lines as `+`. Pieces that are not text add nothing, so content without text reads as empty.
///   Masked before the cap, as the error text is — a tool can echo the issued bearer (ADR-0476 decision 3).
// ADR-0476 decision 3
fn tool_text(content: &[ToolCallContent], secrets: &Secrets) -> String {
    let pieces: Vec<String> = content
        .iter()
        .filter_map(|piece| match piece {
            ToolCallContent::Content {
                content: ContentBlock::Text { text },
            } => Some(text.clone()),
            ToolCallContent::Diff {
                path,
                old_text,
                new_text,
            } => Some(diff_text(path, old_text.as_deref(), new_text)),
            ToolCallContent::Content {
                content: ContentBlock::Other,
            }
            | ToolCallContent::Other => None,
        })
        .collect();
    clip(&secrets.mask(&pieces.join("\n")), MAX_TEXT_CHARS)
}

fn diff_text(path: &str, old_text: Option<&str>, new_text: &str) -> String {
    let mut text = format!("--- {path}\n+++ {path}");
    for line in old_text.unwrap_or_default().lines() {
        text.push_str("\n-");
        text.push_str(line);
    }
    for line in new_text.lines() {
        text.push_str("\n+");
        text.push_str(line);
    }
    text
}

/// ACP `kind` → neutral category; an MCP tool's title wins over its kind.
// ADR-0239
fn tool_category(title: &str, kind: ToolKind) -> ToolCategory {
    if title.starts_with(MCP_TOOL_PREFIX) {
        return ToolCategory::Mcp;
    }
    match kind {
        ToolKind::Read => ToolCategory::Read,
        ToolKind::Search => ToolCategory::Search,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ToolCategory::Edit,
        ToolKind::Execute => ToolCategory::Command,
        ToolKind::Fetch => ToolCategory::Web,
        ToolKind::Think | ToolKind::Other => ToolCategory::Other,
    }
}

/// A `usage` the schema could not read maps to no usage event; the turn still ends.
fn usage(response: &PromptResponse, tokens: InputTokens) -> Option<OutputEvent> {
    let Some(ReportedUsage::Tokens(usage)) = &response.usage else {
        return None;
    };
    let input_tokens = match tokens {
        InputTokens::AsSent => usage.input_tokens,
        InputTokens::WithCache => usage
            .input_tokens
            .saturating_add(usage.cached_read_tokens.unwrap_or(0))
            .saturating_add(usage.cached_write_tokens.unwrap_or(0)),
    };
    Some(OutputEvent::Usage {
        input_tokens,
        output_tokens: usage.output_tokens,
        turn_id: None,
    })
}

/// The stop reason → a neutral outcome; a stop that is not the user's or a clean end fails with the reason word.
fn outcome(stop: StopReason) -> TurnOutcome {
    let failed = |word: &str| TurnOutcome::Failed {
        detail: Some(word.to_owned()),
    };
    match stop {
        StopReason::EndTurn => TurnOutcome::Completed,
        StopReason::Cancelled => TurnOutcome::Interrupted,
        StopReason::Refusal => failed("refusal"),
        StopReason::MaxTokens => failed("max_tokens"),
        StopReason::MaxTurnRequests => failed("max_turn_requests"),
        StopReason::Other => TurnOutcome::Unknown,
    }
}

fn capped_json(value: &Value) -> String {
    let json = value.to_string();
    if json.len() > MAX_JSON_BYTES {
        truncated_json(json.len())
    } else {
        json
    }
}

/// What stands in for a JSON payload over [`MAX_JSON_BYTES`]: valid JSON that says it was cut and how big it was.
fn truncated_json(bytes: usize) -> String {
    format!("{{\"truncated\":true,\"bytes\":{bytes}}}")
}

fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

// ── Debug (the acp/ Debug rule) ─────────────────────────────────────────────────────

/// The id may be the peer's text, so both fields print as lengths.
impl fmt::Debug for ToolText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolText")
            .field("id", &Len(self.id.len()))
            .field("text", &Len(self.text.len()))
            .finish()
    }
}

/// Events print as a count — an output event's own Debug carries the peer's text.
impl fmt::Debug for Mapped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mapped")
            .field("events", &self.events.len())
            .field("tool_text", &self.tool_text)
            .field("usage_meta", &self.usage_meta.as_ref().map(Shape))
            .field(
                "dropped",
                &self.dropped.as_ref().map(|kind| Len(kind.len())),
            )
            .field("oversized_ids", &self.oversized_ids)
            .finish()
    }
}

/// The open thinking block prints as its length and the secrets as a count.
impl fmt::Debug for Mapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mapper")
            .field(
                "thinking",
                &self.thinking.as_ref().map(|text| Len(text.len())),
            )
            .field("secrets", &self.secrets.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use serde_json::{json, Value};

    use super::*;
    use crate::acp::rpc::{self, Id, Inbound};
    use crate::acp::schema::{
        method, PermissionOptionKind, PermissionOutcome, PromptRequest, ReportedUsage,
        RequestPermissionRequest, RequestPermissionResponse, SessionNotification, TokenUsage,
    };
    use crate::acp::{fixtures, MARKER};
    use crate::backend::TurnClassifier;

    /// What a fixture maps to, collected per output.
    #[derive(Default)]
    struct Replay {
        events: Vec<OutputEvent>,
        tool_text: Vec<ToolText>,
        usage_meta: Vec<Value>,
        dropped: Vec<String>,
    }

    /// Counts only, as the acp/ Debug rule asks.
    impl std::fmt::Debug for Replay {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Replay")
                .field("events", &self.events.len())
                .field("tool_text", &self.tool_text)
                .field("usage_meta", &self.usage_meta.len())
                .field("dropped", &self.dropped.len())
                .finish()
        }
    }

    /// The queued-input id the test link gives the input of a prompt request.
    fn input_id(id: &Id) -> String {
        match id {
            Id::Number(n) => format!("q-{n}"),
            Id::Text(s) => format!("q-{s}"),
            Id::Null => "q-null".to_owned(),
        }
    }

    /// Plays a fixture through the mapper the way the link will: the live bubble at each prompt write, a refused set
    ///   from our reject answers to permission requests, the synthetic end at a cancel and the late mapping of the prompt
    ///   response that follows it.
    fn replay(name: &str, tokens: InputTokens) -> Replay {
        let mut mapper = Mapper::new();
        let mut out = Replay::default();
        let mut asked: HashMap<Id, String> = HashMap::new();
        let mut permissions: HashMap<Id, RequestPermissionRequest> = HashMap::new();
        let mut refused: HashSet<String> = HashSet::new();
        let mut cancel_hold = false;
        for line in fixtures::lines(name) {
            let bytes = serde_json::to_vec(&line.msg).unwrap();
            let inbound = rpc::parse_line(&bytes).unwrap().unwrap();
            match (line.out, inbound) {
                (true, Inbound::Request { id, method, params }) => {
                    if method == method::SESSION_PROMPT {
                        let prompt: PromptRequest = serde_json::from_value(params).unwrap();
                        let ContentBlock::Text { text } = &prompt.prompt[0] else {
                            panic!("{name}: a text prompt");
                        };
                        out.events
                            .extend(mapper.live_user_bubble(text, &input_id(&id)));
                        cancel_hold = false;
                    }
                    asked.insert(id, method);
                }
                (true, Inbound::Notification { method, .. }) => {
                    assert_eq!(method, method::SESSION_CANCEL, "{name}");
                    out.events.extend(mapper.synthetic_end());
                    cancel_hold = true;
                }
                (true, Inbound::Response { id, outcome }) => {
                    let request = permissions
                        .remove(&id)
                        .expect("answers a permission request");
                    let answer: RequestPermissionResponse =
                        serde_json::from_value(outcome.unwrap()).unwrap();
                    if let PermissionOutcome::Selected { option_id } = answer.outcome {
                        let option = request
                            .options
                            .iter()
                            .find(|o| o.option_id == option_id)
                            .unwrap();
                        if matches!(
                            option.kind,
                            PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways
                        ) {
                            refused.insert(request.tool_call.tool_call_id.clone());
                        }
                    }
                }
                (false, Inbound::Notification { method, params }) => {
                    assert_eq!(method, method::SESSION_UPDATE, "{name}");
                    let note: SessionNotification = serde_json::from_value(params).unwrap();
                    let mapped = mapper.update(&note.update, |id| refused.contains(id));
                    out.events.extend(mapped.events);
                    out.tool_text.extend(mapped.tool_text);
                    out.usage_meta.extend(mapped.usage_meta);
                    out.dropped.extend(mapped.dropped);
                }
                (false, Inbound::Request { id, method, params }) => {
                    assert_eq!(method, method::SESSION_REQUEST_PERMISSION, "{name}");
                    permissions.insert(id, serde_json::from_value(params).unwrap());
                }
                (false, Inbound::Response { id, outcome }) => {
                    let method = asked.remove(&id).expect("answers our request");
                    if method == method::SESSION_LOAD {
                        out.events.extend(mapper.finish_replay());
                    }
                    if method == method::SESSION_PROMPT {
                        let response =
                            outcome.map(|v| serde_json::from_value::<PromptResponse>(v).unwrap());
                        out.events.extend(if cancel_hold {
                            mapper.late_prompt_response(response.as_ref(), tokens)
                        } else {
                            mapper.prompt_response(response.as_ref(), tokens)
                        });
                    }
                }
            }
        }
        out
    }

    /// Events as comparable lines; a structured payload is compared as parsed JSON, so key order does not matter.
    fn lines(events: &[OutputEvent]) -> Vec<String> {
        events
            .iter()
            .map(|event| match event {
                OutputEvent::Structured { kind, json } => {
                    let json: Value =
                        serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {json}"));
                    format!("Structured {kind} {json}")
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn assert_events(actual: &[OutputEvent], expected: &[OutputEvent]) {
        assert_eq!(lines(actual), lines(expected));
    }

    fn structured(kind: &str, json: Value) -> OutputEvent {
        OutputEvent::Structured {
            kind: kind.to_owned(),
            json: json.to_string(),
        }
    }

    fn bubble(text: &str, uuid: &str) -> OutputEvent {
        structured(
            "user",
            json!({ "type": "text", "text": text, "uuid": uuid }),
        )
    }

    fn history(text: &str) -> OutputEvent {
        structured("user", json!({ "type": "text", "text": text }))
    }

    fn thinking(text: &str) -> OutputEvent {
        structured("thinking", json!({ "type": "thinking", "thinking": text }))
    }

    fn says(text: &str, message_id: Option<&str>) -> OutputEvent {
        OutputEvent::TextDelta {
            text: text.to_owned(),
            turn_id: None,
            message_id: message_id.map(str::to_owned),
        }
    }

    fn tool(name: &str, args: Value, id: &str, category: ToolCategory) -> OutputEvent {
        OutputEvent::ToolCall {
            name: name.to_owned(),
            args_json: args.to_string(),
            id: Some(id.to_owned()),
            turn_id: None,
            message_id: None,
            category,
        }
    }

    fn result(id: &str, outcome: ToolOutcome) -> OutputEvent {
        OutputEvent::ToolResult {
            id: id.to_owned(),
            outcome,
        }
    }

    fn usage_of(input_tokens: u64, output_tokens: u64) -> OutputEvent {
        OutputEvent::Usage {
            input_tokens,
            output_tokens,
            turn_id: None,
        }
    }

    fn end(outcome: TurnOutcome) -> OutputEvent {
        OutputEvent::TurnEnd {
            turn_id: None,
            outcome,
        }
    }

    fn tool_text(id: &str, text: &str) -> ToolText {
        ToolText {
            id: id.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_prompt_turn_maps_bubble_thinking_text_usage_and_end() {
        let replay = replay("claude/prompt-turn.jsonl", InputTokens::AsSent);
        assert_events(
            &replay.events,
            &[
                bubble("Say hi", "q-3"),
                thinking("The user wants a greeting. Keep it short."),
                says("Hi", Some("msg_01")),
                says("!", Some("msg_01")),
                usage_of(12, 40),
                end(TurnOutcome::Completed),
            ],
        );
        assert_eq!(
            replay.usage_meta,
            vec![json!({ "_claude/rateLimit": {
                "five_hour": { "utilization": 0.42, "resets_at": "2026-12-08T20:00:00Z" },
                "seven_day": { "utilization": 0.18, "resets_at": "2026-12-12T00:00:00Z" }
            } })]
        );
        assert!(
            replay.dropped.is_empty() && replay.tool_text.is_empty(),
            "{replay:?}"
        );
    }

    #[test]
    fn tool_calls_map_with_categories_and_a_refused_call_ends_refused() {
        let replay = replay("claude/tool-refused.jsonl", InputTokens::AsSent);
        assert_events(
            &replay.events,
            &[
                bubble("Clean the build folder", "q-4"),
                tool(
                    "Bash",
                    json!({ "command": "rm -rf build", "description": "Remove build folder" }),
                    "toolu_01A",
                    ToolCategory::Command,
                ),
                result("toolu_01A", ToolOutcome::Refused),
                tool(
                    "Read build.log",
                    json!({ "file_path": "C:/work/demo/build.log" }),
                    "toolu_01B",
                    ToolCategory::Read,
                ),
                result("toolu_01B", ToolOutcome::Failed),
                tool(
                    "mcp__engram__send_message",
                    json!({ "to": "Bob", "text": "done" }),
                    "toolu_01C",
                    ToolCategory::Mcp,
                ),
                structured(
                    "plan",
                    json!({ "entries": [
                        { "content": "Check build folder", "priority": "high", "status": "completed" },
                        { "content": "Report", "priority": "medium", "status": "pending" }
                    ] }),
                ),
                says("I did not remove the folder.", None),
                usage_of(30, 55),
                end(TurnOutcome::Completed),
            ],
        );
        assert_eq!(
            replay.tool_text,
            vec![
                tool_text(
                    "toolu_01A",
                    "The user doesn't want to proceed with this tool use."
                ),
                tool_text("toolu_01B", "File does not exist."),
                tool_text("toolu_01C", "sent"),
            ]
        );
        assert_eq!(
            replay.dropped,
            vec!["available_commands_update", "turn_summary"]
        );
    }

    #[test]
    fn after_a_cancel_the_late_response_adds_usage_only() {
        let replay = replay("claude/cancel.jsonl", InputTokens::AsSent);
        assert_events(
            &replay.events,
            &[
                bubble("Count to 100 slowly", "q-5"),
                says("1, 2, 3", None),
                end(TurnOutcome::Interrupted),
                thinking("Stopping."),
                says(", 4", None),
                usage_of(8, 9),
            ],
        );
    }

    #[test]
    fn a_late_response_maps_to_usage_only_whatever_its_shape() {
        let failed = PromptResponse {
            stop_reason: StopReason::Refusal,
            usage: Some(ReportedUsage::Tokens(TokenUsage {
                input_tokens: 5,
                output_tokens: 6,
                cached_read_tokens: Some(100),
                cached_write_tokens: None,
            })),
            meta: None,
        };
        let mut mapper = Mapper::new();
        assert_events(&mapper.synthetic_end(), &[end(TurnOutcome::Interrupted)]);
        assert_events(
            &mapper.late_prompt_response(Ok(&failed), InputTokens::WithCache),
            &[usage_of(105, 6)],
        );
        let no_usage = PromptResponse {
            usage: None,
            ..failed
        };
        assert_events(
            &mapper.late_prompt_response(Ok(&no_usage), InputTokens::AsSent),
            &[],
        );
        let error = RpcError {
            code: -32603,
            message: "boom".to_owned(),
            data: None,
        };
        assert_events(
            &mapper.late_prompt_response(Err(&error), InputTokens::AsSent),
            &[],
        );
    }

    #[test]
    fn a_thinking_block_opened_after_the_cancel_is_discarded_on_the_late_path() {
        let error = RpcError {
            code: -32603,
            message: "boom".to_owned(),
            data: None,
        };
        let cancelled: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "cancelled" })).unwrap();
        for response in [Ok(&cancelled), Err(&error)] {
            let mut mapper = Mapper::new();
            mapper.synthetic_end();
            mapper.update(&thought("late"), |_| false);
            assert_events(
                &mapper.late_prompt_response(response, InputTokens::AsSent),
                &[],
            );
            assert_events(&mapper.finish_replay(), &[]);
        }
    }

    #[test]
    fn an_unreadable_usage_maps_to_no_usage_and_the_turn_still_ends() {
        let response: PromptResponse = serde_json::from_value(
            json!({ "stopReason": "end_turn", "usage": { "input": 1, "output": 2 } }),
        )
        .unwrap();
        assert_events(
            &Mapper::new().prompt_response(Ok(&response), InputTokens::AsSent),
            &[end(TurnOutcome::Completed)],
        );
    }

    #[test]
    fn an_error_response_maps_to_an_error_and_a_failed_end() {
        let replay = replay("claude/error.jsonl", InputTokens::AsSent);
        assert_events(
            &replay.events,
            &[
                bubble("Hello", "q-6"),
                thinking("Thinking"),
                OutputEvent::Error(
                    "agent error -32603: Internal error: API Error: 529 overloaded".to_owned(),
                ),
                end(TurnOutcome::Failed { detail: None }),
            ],
        );
    }

    #[test]
    fn a_secret_in_the_agents_error_text_is_masked() {
        let error = RpcError {
            code: -32000,
            message: "request failed: Authorization: Bearer abcdefghijklmnopqrstuvwxyz".to_owned(),
            data: None,
        };
        let events = Mapper::new().prompt_response(Err(&error), InputTokens::AsSent);
        let OutputEvent::Error(text) = &events[0] else {
            panic!("{events:?}");
        };
        assert!(!text.contains("abcdefghijklmnop"), "{text}");
    }

    #[test]
    fn a_loaded_history_draws_bubbles_without_uuid_and_drops_non_text_content() {
        let replay = replay("claude/session-load.jsonl", InputTokens::AsSent);
        assert_events(
            &replay.events,
            &[
                history("Say hi"),
                says("Hi!", None),
                thinking("Recalling the greeting."),
            ],
        );
        assert_eq!(replay.dropped, vec!["user_message_chunk"]);
    }

    #[test]
    fn setup_fixtures_map_to_no_event() {
        for name in [
            "claude/session-new.jsonl",
            "claude/session-resume.jsonl",
            "codex/session-new.jsonl",
        ] {
            let replay = replay(name, InputTokens::AsSent);
            assert_events(&replay.events, &[]);
            assert!(
                replay.tool_text.is_empty() && replay.usage_meta.is_empty(),
                "{name}: {replay:?}"
            );
        }
        assert_eq!(
            replay("claude/session-new.jsonl", InputTokens::AsSent).dropped,
            vec!["available_commands_update"]
        );
    }

    #[test]
    fn codex_reasoning_tools_diffs_and_the_mcp_startup_failure_map() {
        let replay = replay("codex/prompt-tools.jsonl", InputTokens::WithCache);
        assert_events(
            &replay.events,
            &[
                bubble("Fix the typo in README.md", "q-3"),
                tool(
                    "mcp__engram__startup",
                    json!({}),
                    "mcp-startup-engram",
                    ToolCategory::Mcp,
                ),
                result("mcp-startup-engram", ToolOutcome::Failed),
                thinking("**Planning the fix**\n\nI'll read README.md first."),
                tool(
                    "Read README.md",
                    json!({ "path": "README.md" }),
                    "call_1",
                    ToolCategory::Read,
                ),
                tool(
                    "Edit README.md",
                    json!({ "path": "README.md" }),
                    "call_2",
                    ToolCategory::Edit,
                ),
                tool(
                    "Run git diff --stat",
                    json!({ "command": ["pwsh", "-c", "git diff --stat"] }),
                    "call_3",
                    ToolCategory::Command,
                ),
                result("call_3", ToolOutcome::Failed),
                says("Fixed the typo.", None),
                usage_of(1840 + 22016, 96),
                end(TurnOutcome::Completed),
            ],
        );
        assert_eq!(
            replay.tool_text,
            vec![
                tool_text("mcp-startup-engram", "MCP server engram failed to start: connection refused"),
                tool_text("call_1", "# Demo\nThsi is a demo."),
                tool_text(
                    "call_2",
                    "--- C:/work/demo/README.md\n+++ C:/work/demo/README.md\n-# Demo\n-Thsi is a demo.\n+# Demo\n+This is a demo.",
                ),
                tool_text("call_3", "exit code 1"),
            ]
        );
    }

    #[test]
    fn token_parity_input_tokens_as_sent_or_with_cache() {
        let usage_line = |name: &str, tokens| {
            replay(name, tokens)
                .events
                .into_iter()
                .filter(|e| matches!(e, OutputEvent::Usage { .. }))
                .map(|e| format!("{e:?}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            usage_line("codex/cache-hit.jsonl", InputTokens::WithCache),
            vec![format!("{:?}", usage_of(310 + 23552 + 128, 12))]
        );
        assert_eq!(
            usage_line("codex/cache-hit.jsonl", InputTokens::AsSent),
            vec![format!("{:?}", usage_of(310, 12))]
        );
        assert_eq!(
            usage_line("claude/prompt-turn.jsonl", InputTokens::AsSent),
            vec![format!("{:?}", usage_of(12, 40))]
        );
    }

    #[test]
    fn stop_reasons_map_to_outcomes() {
        for (stop, expected) in [
            ("end_turn", TurnOutcome::Completed),
            ("cancelled", TurnOutcome::Interrupted),
            (
                "refusal",
                TurnOutcome::Failed {
                    detail: Some("refusal".to_owned()),
                },
            ),
            (
                "max_tokens",
                TurnOutcome::Failed {
                    detail: Some("max_tokens".to_owned()),
                },
            ),
            (
                "max_turn_requests",
                TurnOutcome::Failed {
                    detail: Some("max_turn_requests".to_owned()),
                },
            ),
            ("a_later_reason", TurnOutcome::Unknown),
        ] {
            let response: PromptResponse =
                serde_json::from_value(json!({ "stopReason": stop })).unwrap();
            assert_events(
                &Mapper::new().prompt_response(Ok(&response), InputTokens::AsSent),
                &[end(expected)],
            );
        }
    }

    #[test]
    fn the_live_bubble_carries_the_input_id_as_uuid() {
        let mut events = Mapper::new().live_user_bubble("hello", "input-42");
        assert_eq!(events.len(), 1, "{events:?}");
        let OutputEvent::Structured { kind, json } = events.remove(0) else {
            panic!("a structured bubble");
        };
        assert_eq!(kind, "user");
        assert_eq!(
            serde_json::from_str::<Value>(&json).unwrap(),
            json!({ "type": "text", "text": "hello", "uuid": "input-42" })
        );
    }

    #[test]
    fn the_classifier_counts_drawn_events_as_progress_and_only_turn_end_as_end() {
        let classify: TurnClassifier = classify_turn;
        let progress = [
            Mapper::new().live_user_bubble("x", "q").remove(0),
            says("x", None),
            tool("x", json!({}), "t", ToolCategory::Other),
            thinking("x"),
        ];
        for event in &progress {
            assert_eq!(classify(event), Some(TurnSignal::Progress), "{event:?}");
        }
        for (outcome, kind) in [
            (TurnOutcome::Completed, TurnEndKind::Clean),
            (TurnOutcome::Failed { detail: None }, TurnEndKind::Failed),
            (TurnOutcome::Interrupted, TurnEndKind::Other),
            (TurnOutcome::Unknown, TurnEndKind::Other),
        ] {
            assert_eq!(classify(&end(outcome)), Some(TurnSignal::Ended(kind)));
        }
        let silent = [
            result("t", ToolOutcome::Failed),
            OutputEvent::ToolOutput {
                id: "t".to_owned(),
                text: "out".to_owned(),
            },
            usage_of(1, 1),
            OutputEvent::Error("x".to_owned()),
            OutputEvent::MessageDone {
                turn_id: None,
                message_id: None,
            },
            OutputEvent::TerminalBytes(Vec::new()),
        ];
        for event in &silent {
            assert_eq!(classify(event), None, "{event:?}");
        }
    }

    #[test]
    fn a_thinking_block_closes_at_another_kind_or_at_the_turn_end() {
        let thought = |text: &str| {
            serde_json::from_value::<SessionUpdate>(
                json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": text } }),
            )
            .unwrap()
        };
        let chunk = serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "t" } }),
        )
        .unwrap();
        let mut mapper = Mapper::new();
        let mut events = Vec::new();
        for update in [thought("a"), thought("b"), chunk, thought("c")] {
            events.extend(mapper.update(&update, |_| false).events);
        }
        let response: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "end_turn" })).unwrap();
        events.extend(mapper.prompt_response(Ok(&response), InputTokens::AsSent));
        assert_events(
            &events,
            &[
                thinking("ab"),
                says("t", None),
                thinking("c"),
                end(TurnOutcome::Completed),
            ],
        );
    }

    #[test]
    fn kinds_map_to_categories_and_an_mcp_title_wins() {
        for (kind, category) in [
            (ToolKind::Read, ToolCategory::Read),
            (ToolKind::Search, ToolCategory::Search),
            (ToolKind::Edit, ToolCategory::Edit),
            (ToolKind::Delete, ToolCategory::Edit),
            (ToolKind::Move, ToolCategory::Edit),
            (ToolKind::Execute, ToolCategory::Command),
            (ToolKind::Fetch, ToolCategory::Web),
            (ToolKind::Think, ToolCategory::Other),
            (ToolKind::Other, ToolCategory::Other),
        ] {
            assert_eq!(tool_category("Some tool", kind), category, "{kind:?}");
            assert_eq!(
                tool_category("mcp__srv__tool", kind),
                ToolCategory::Mcp,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_completed_status_maps_to_no_result() {
        let update = serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "status": "completed" }),
        )
        .unwrap();
        let mapped = Mapper::new().update(&update, |_| true);
        assert_events(&mapped.events, &[]);
        assert_eq!(mapped.tool_text, None);
    }

    #[test]
    fn oversized_payloads_are_capped() {
        let long = "€".repeat(MAX_TEXT_CHARS + 10);
        let chunk = serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": long } }),
        )
        .unwrap();
        let mapped = Mapper::new().update(&chunk, |_| false);
        let OutputEvent::TextDelta { text, .. } = &mapped.events[0] else {
            panic!("{mapped:?}");
        };
        assert_eq!(
            text.chars().count(),
            MAX_TEXT_CHARS + 1,
            "the cap plus the ellipsis"
        );
        assert!(text.ends_with('…'));

        let big = "x".repeat(MAX_JSON_BYTES);
        let call = serde_json::from_value::<SessionUpdate>(json!({
            "sessionUpdate": "tool_call", "toolCallId": "t", "title": "Write", "kind": "edit",
            "rawInput": { "content": big }
        }))
        .unwrap();
        let mapped = Mapper::new().update(&call, |_| false);
        let OutputEvent::ToolCall { args_json, .. } = &mapped.events[0] else {
            panic!("{mapped:?}");
        };
        let bytes = json!({ "content": "x".repeat(MAX_JSON_BYTES) })
            .to_string()
            .len();
        assert_eq!(
            serde_json::from_str::<Value>(args_json).unwrap(),
            json!({ "truncated": true, "bytes": bytes })
        );

        let mut mapper = Mapper::new();
        let piece = "y".repeat(MAX_TEXT_CHARS);
        let thought = serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": piece } }),
        )
        .unwrap();
        for _ in 0..10 {
            mapper.update(&thought, |_| false);
        }
        let events = mapper.synthetic_end();
        let OutputEvent::Structured { json, .. } = &events[0] else {
            panic!("{events:?}");
        };
        let block: Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            block["thinking"].as_str().unwrap().chars().count(),
            MAX_TEXT_CHARS + 1
        );
    }

    fn update_of(value: Value) -> SessionUpdate {
        serde_json::from_value(value).unwrap()
    }

    fn thought(text: &str) -> SessionUpdate {
        update_of(
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": text } }),
        )
    }

    #[test]
    fn a_long_peer_id_is_replaced_by_a_stable_surrogate_that_still_links_the_call() {
        for long in ["i".repeat(MAX_ID_BYTES + 1), "j".repeat(3 * 1024 * 1024)] {
            let mut mapper = Mapper::new();
            let call = mapper.update(
                &update_of(json!({
                    "sessionUpdate": "tool_call", "toolCallId": long, "title": "Bash", "kind": "execute", "status": "pending"
                })),
                |_| false,
            );
            let Some(OutputEvent::ToolCall { id: Some(id), .. }) = call.events.first() else {
                panic!("{call:?}");
            };
            assert!(
                id.starts_with("h:") && id.len() <= MAX_ID_BYTES,
                "len={}",
                id.len()
            );
            assert_eq!(call.oversized_ids, 1);

            let text = mapper.update(
                &update_of(json!({
                    "sessionUpdate": "tool_call_update", "toolCallId": long,
                    "content": [{ "type": "content", "content": { "type": "text", "text": "out" } }]
                })),
                |_| false,
            );
            assert_eq!(text.tool_text, Some(tool_text(id, "out")));
            assert_eq!(text.oversized_ids, 1);

            let failed = update_of(
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": long, "status": "failed" }),
            );
            let seen = std::cell::RefCell::new(Vec::new());
            let refused = mapper.update(&failed, |asked| {
                seen.borrow_mut().push(asked.to_owned());
                asked == id.as_str()
            });
            assert_eq!(
                seen.into_inner(),
                vec![id.clone()],
                "refused is asked with the surrogate, not the long id"
            );
            assert_events(&refused.events, &[result(id, ToolOutcome::Refused)]);
            let plain = mapper.update(&failed, |_| false);
            assert_events(&plain.events, &[result(id, ToolOutcome::Failed)]);

            let chunk = mapper.update(
                &update_of(json!({
                    "sessionUpdate": "agent_message_chunk", "messageId": long, "content": { "type": "text", "text": "t" }
                })),
                |_| false,
            );
            assert_events(&chunk.events, &[says("t", Some(id.as_str()))]);
        }
        assert_ne!(
            surrogate_id(&"a".repeat(200)),
            surrogate_id(&"b".repeat(200))
        );
        // The first 8 bytes of SHA-256("a" x 200) — pins the surrogate across runs and builds.
        assert_eq!(surrogate_id(&"a".repeat(200)), "h:c2a908d98f5df987");

        let at_cap = "i".repeat(MAX_ID_BYTES);
        let kept = Mapper::new().update(
            &update_of(json!({ "sessionUpdate": "tool_call_update", "toolCallId": at_cap, "status": "failed" })),
            |_| false,
        );
        assert_events(&kept.events, &[result(&at_cap, ToolOutcome::Failed)]);
        assert_eq!(kept.oversized_ids, 0);
    }

    #[test]
    fn an_issued_secret_echoed_bare_in_the_error_text_is_replaced() {
        let bare = "tok_9f8e7d6c5b4a39281706";
        let error = RpcError {
            code: -32000,
            message: format!("mcp server rejected credential {bare} (401)"),
            data: None,
        };
        let events = Mapper::with_secrets(Secrets::new(vec![String::new(), bare.to_owned()]))
            .prompt_response(Err(&error), InputTokens::AsSent);
        assert_events(
            &events,
            &[
                OutputEvent::Error(
                    "agent error -32000: mcp server rejected credential *** (401)".to_owned(),
                ),
                end(TurnOutcome::Failed { detail: None }),
            ],
        );
        let unmasked = Mapper::new().prompt_response(Err(&error), InputTokens::AsSent);
        assert!(
            matches!(&unmasked[0], OutputEvent::Error(text) if text.contains(bare)),
            "the pattern masker alone does not find a bare token, which is why the exact list exists: {unmasked:?}"
        );
    }

    /// ADR-0476 decision 3: a tool that echoes the issued bearer bare (no `Bearer` prefix for the pattern masker) shows `***`,
    ///   in a new call's content and in an update's, masked before the cap — a token across the cut goes whole.
    #[test]
    fn an_issued_secret_echoed_bare_in_the_tool_text_is_replaced_before_the_cap() {
        let bare = "tok_9f8e7d6c5b4a39281706";
        let mut mapper = Mapper::with_secrets(Secrets::new(vec![bare.to_owned()]));
        let call = mapper.update(
            &update_of(json!({
                "sessionUpdate": "tool_call", "toolCallId": "t", "title": "Bash", "kind": "execute", "status": "in_progress",
                "content": [{ "type": "content", "content": { "type": "text", "text": format!("auth: {bare} ok") } }]
            })),
            |_| false,
        );
        assert_eq!(call.tool_text, Some(tool_text("t", "auth: *** ok")));
        let head = "x".repeat(MAX_TEXT_CHARS - 4);
        let at_the_cut = mapper.update(
            &update_of(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": "t",
                "content": [{ "type": "content", "content": { "type": "text", "text": format!("{head}{bare}") } }]
            })),
            |_| false,
        );
        assert_eq!(
            at_the_cut
                .tool_text
                .map(|shown| shown.text == format!("{head}***")),
            Some(true),
            "the whole token masked, then the cap"
        );
        let unmasked = Mapper::new().update(
            &update_of(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": "t",
                "content": [{ "type": "content", "content": { "type": "text", "text": bare } }]
            })),
            |_| false,
        );
        assert_eq!(unmasked.tool_text, Some(tool_text("t", bare)));
    }

    #[test]
    fn content_present_replaces_the_tool_text_and_an_empty_list_clears_it() {
        let mut mapper = Mapper::new();
        let cleared = mapper.update(
            &update_of(
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "content": [] }),
            ),
            |_| false,
        );
        assert_eq!(cleared.tool_text, Some(tool_text("t", "")));
        let only_terminal = mapper.update(
            &update_of(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": "t",
                "content": [{ "type": "terminal", "terminalId": "x" }]
            })),
            |_| false,
        );
        assert_eq!(only_terminal.tool_text, Some(tool_text("t", "")));
        let omitted = mapper.update(
            &update_of(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "status": "in_progress" })),
            |_| false,
        );
        assert_eq!(omitted.tool_text, None);
    }

    #[test]
    fn the_live_bubble_and_the_replay_end_close_an_open_thinking_block() {
        let mut mapper = Mapper::new();
        mapper.update(&thought("before the input"), |_| false);
        assert_events(
            &mapper.live_user_bubble("next", "q-9"),
            &[thinking("before the input"), bubble("next", "q-9")],
        );
        mapper.update(&thought("history"), |_| false);
        assert_events(&mapper.finish_replay(), &[thinking("history")]);
        assert_events(&mapper.finish_replay(), &[]);
    }

    #[test]
    fn the_thinking_buffer_stops_growing_past_its_byte_bound() {
        let piece = "y".repeat(MAX_TEXT_CHARS);
        let mut mapper = Mapper::new();
        for _ in 0..10 {
            mapper.update(&thought(&piece), |_| false);
        }
        let held = mapper.thinking.as_ref().map_or(0, String::len);
        assert!(
            held <= MAX_TEXT_CHARS * 4 + piece.len(),
            "{held} bytes held"
        );
        assert!(
            held > MAX_TEXT_CHARS * 4,
            "the buffer filled up to the bound: {held}"
        );
    }

    fn marked_mapper() -> Mapper {
        let mut mapper = Mapper::with_secrets(Secrets::new(vec![MARKER.to_owned()]));
        mapper.update(&thought(MARKER), |_| false);
        mapper
    }

    debug_hides_peer_data! {
        debug_hides_a_mapper: marked_mapper();
        debug_hides_mapped: Mapped {
            events: vec![says(MARKER, Some(MARKER))],
            tool_text: Some(tool_text(MARKER, MARKER)),
            usage_meta: Some(json!({ MARKER: MARKER })),
            dropped: Some(MARKER.to_owned()),
            oversized_ids: 0,
        };
        debug_hides_tool_text: tool_text(MARKER, MARKER);
    }

    #[test]
    fn a_mappers_debug_counts_its_secrets() {
        assert_eq!(
            format!("{:?}", marked_mapper()),
            format!(
                "Mapper {{ thinking: Some(len={}), secrets: 1 }}",
                MARKER.len()
            )
        );
    }

    #[test]
    fn a_short_peer_id_in_the_surrogate_namespace_cannot_take_a_long_ids_place() {
        let long = "a".repeat(200);
        let forged = surrogate_id(&long);
        assert!(forged.len() <= MAX_ID_BYTES);
        let mut out = Mapped::default();
        let carried_long = carried_id(&long, &mut out);
        let carried_forged = carried_id(&forged, &mut out);
        assert_eq!(carried_long, forged);
        assert_ne!(carried_forged, carried_long);
        assert!(carried_forged.starts_with(SURROGATE_PREFIX));
        assert_eq!(out.oversized_ids, 2);
        assert_eq!(bounded_id("call_1"), Cow::Borrowed("call_1"));
        assert_eq!(bounded_id("h:"), Cow::<str>::Owned(surrogate_id("h:")));
    }
}
