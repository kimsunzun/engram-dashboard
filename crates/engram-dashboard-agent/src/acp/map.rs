//! The pure mapping from ACP session updates and prompt responses to the core's output events, and the ACP turn classifier.
//!
//! No I/O, clock or threads — the link feeds updates in arrival order. The state here is the open thinking block, the
//!   tool calls held for their input (bounded), the current prompt's calls and the command output codex-acp streams in `_meta`
//!   (both bounded), where the mapper stands (turn ended, history replaying, anything drawn since the last end) and the exact secrets the
//!   link issued; what needs the link's state comes in as an argument (the refused-call set, whether a cancel hold is on) and what the
//!   link acts on goes back raw (the usage `_meta`, the word of a dropped update kind, a tool's text output, a count of ids replaced for
//!   length).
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

/// The most tool calls held for their input at once ([`Mapper::held`]); one more emits the oldest as it is.
const MAX_HELD_CALLS: usize = 64;

/// The most calls whose streamed output is buffered at once ([`Mapper::streamed`]); one more closes the oldest.
const MAX_STREAMED_CALLS: usize = 64;

/// The most bytes one streamed output keeps — the thinking block's bound (a character is at most 4 bytes; the character
///   cap applies when it is drawn).
const MAX_OUTPUT_BYTES: usize = MAX_TEXT_CHARS * 4;

/// The most calls one prompt tracks for their streamed output ([`Mapper::calls`]); a call announced past it streams
///   nothing.
pub(crate) const MAX_PROMPT_CALLS: usize = 1024;

/// The `_meta` key codex-acp 2.13.0 sends a command's output under, as chunks to append, to a client that declares neither
///   `terminal_output` nor `terminal_output_delta` in its capabilities (this link): the call's `content` then carries no
///   output, and no whole output follows at the end. Zed declares `terminal_output` and appends that key's chunks the same
///   way (`crates/agent_servers/src/acp.rs`); declaring it would change what claude-agent-acp sends too.
const TERMINAL_OUTPUT_DELTA: &str = "terminal_output_delta";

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

/// What a `usage_update` that carries a `cost` means while no prompt is in flight — the harness declares it (manifest
///   `chat.usage_cost`). ACP defines the cost as a figure only, and has no sign for the end of work the agent did on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageCost {
    /// A figure, no more.
    Figure,
    /// The adapter sends it only where a piece of work ends, of its own as of a prompt's. Not at every end, and it can also
    ///   come ahead of a follow-up: work that goes on after it is ended by the next one.
    // ADR-0575
    EndsWork,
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
    /// This update announced the first call of its prompt past [`MAX_PROMPT_CALLS`]: from it on, calls stream nothing.
    pub(crate) calls_untracked: bool,
}

/// A tool call announced without its input, as it will be drawn: its carried id, title and kind as of the latest update.
struct HeldCall {
    id: String,
    title: String,
    kind: ToolKind,
}

/// The mapping state of one session.
#[derive(Default)]
pub(crate) struct Mapper {
    /// Consecutive thought chunks, emitted as one thinking row when another update kind arrives or the turn ends.
    thinking: Option<String>,
    /// Tool calls announced `pending` with no input and no content, oldest first, their titles capped. claude-agent-acp
    ///   announces each call so (`rawInput: {}`, the title "Terminal") and sends the real input and title in the next update;
    ///   a call is drawn once that update, or a status or content of it, arrives — or at the turn's end as it stands. A call
    ///   announced already running (codex-acp's read and search calls carry no input) is drawn at once.
    // T-262
    held: Vec<HeldCall>,
    /// The turn already ended for the UI ([`Self::synthetic_end`]) and no prompt was written since: a call announced now is
    ///   drawn at once, so nothing is held into the next turn.
    ended: bool,
    /// Exact values the link issued (its bearers), replaced in the agent text the mapper masks (error and tool text).
    secrets: Secrets,
    /// Each running call's output streamed as [`TERMINAL_OUTPUT_DELTA`] chunks, oldest call first, at most
    ///   [`MAX_STREAMED_CALLS`], each at most [`MAX_OUTPUT_BYTES`]. A call's output is drawn once, as its whole text — not
    ///   per chunk: each `ToolOutput` carries the whole text, so one per chunk would fill the replay ring with copies. It is
    ///   drawn at the call's end status, when one more call's buffer evicts it, or at its prompt's final end
    ///   ([`Self::close_outputs`]); the cancel's synthetic end draws nothing, so the late chunks before the prompt's late
    ///   response still join it. Drawing marks the call drawn in [`Self::calls`].
    streamed: Vec<OpenOutput>,
    /// The calls announced (`tool_call`) in the current prompt, at most [`MAX_PROMPT_CALLS`] — the only calls whose chunks
    ///   open a buffer. Fail-closed: a drawn call stays here, drawn, until its prompt's final end ([`Self::close_outputs`]),
    ///   which first draws every open buffer and then clears the list; a chunk of a call not listed — drawn, from an earlier
    ///   prompt, or announced past the bound — is dropped. So no buffer reopens for a call whose output was drawn: the drawn
    ///   text is never replaced by a tail, and the rest of an issued value cut at a draw never reaches the ring. Past the
    ///   bound a call streams nothing, logged once per prompt ([`Mapped::calls_untracked`]).
    calls: Vec<PromptCall>,
    /// The current prompt already reported [`Mapped::calls_untracked`].
    calls_untracked: bool,
    /// A `session/load` history replay is mapping ([`Self::begin_replay`] to [`Self::finish_replay`]): each replayed user
    ///   message ends the replayed prompt before it, so [`Self::calls`]' bound is per replayed prompt, as it is live.
    replaying: bool,
    /// An update handed out something since the last turn end, or since the replay being mapped began — so the end of that replay
    ///   ([`Self::finish_replay`]) or of the agent's own work ([`Self::own_work_end`]) has something to end.
    drew: bool,
}

/// A call announced in the current prompt.
struct PromptCall {
    id: String,
    /// Its streamed output was drawn: its later chunks are dropped and its end draws nothing.
    drawn: bool,
}

/// One running call's streamed output.
struct OpenOutput {
    id: String,
    text: String,
    /// A chunk did not fit whole: the text stops at the byte bound, possibly inside an issued value.
    cut: bool,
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
            held: Vec::new(),
            ended: false,
            secrets,
            streamed: Vec::new(),
            calls: Vec::new(),
            calls_untracked: false,
            replaying: false,
            drew: false,
        }
    }

    /// Maps one `session/update`. `refused` answers whether the host refused the permission request of a tool call; it is
    ///   asked with the call's [`bounded_id`], so the link keys its refused set by that same function.
    pub(crate) fn update(
        &mut self,
        update: &SessionUpdate,
        refused: impl Fn(&str) -> bool,
    ) -> Mapped {
        let mapped = self.map_update(update, refused);
        if !(mapped.events.is_empty() && mapped.tool_text.is_none()) {
            self.drew = true;
        }
        mapped
    }

    fn map_update(&mut self, update: &SessionUpdate, refused: impl Fn(&str) -> bool) -> Mapped {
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
            SessionUpdate::UserMessageChunk(chunk) => {
                // A replayed user message starts the next replayed prompt: the one before it reached its final end. Its
                //   further chunks find nothing left to close.
                if self.replaying {
                    out.events.extend(self.close_outputs());
                }
                match &chunk.content {
                    ContentBlock::Text { text } => out.events.push(user_bubble(text, None)),
                    ContentBlock::Other => out.dropped = Some(update.kind().to_owned()),
                }
            }
            SessionUpdate::ToolCall(call) => {
                let id = carried_id(&call.tool_call_id, &mut out);
                self.announce(&id, &mut out);
                self.take_chunk(&id, call.meta.as_ref(), &mut out);
                // ACP: a call announced without a status is pending.
                let pending = matches!(call.status, None | Some(ToolCallStatus::Pending));
                if pending
                    && no_input(call.raw_input.as_ref())
                    && call.content.is_empty()
                    && !self.ended
                {
                    self.hold(
                        HeldCall {
                            id,
                            title: clip(&call.title, MAX_TEXT_CHARS),
                            kind: call.kind,
                        },
                        &mut out,
                    );
                    return out;
                }
                out.events.push(tool_call_event(
                    &id,
                    &call.title,
                    call.raw_input.as_ref(),
                    call.kind,
                ));
                // A new call has no earlier content to clear, so an empty list shows nothing.
                let content = (!call.content.is_empty()).then_some(call.content.as_slice());
                let refused = refused(&id);
                tool_progress(&id, call.status, content, refused, &self.secrets, &mut out);
                self.settle_output(&id, call.status, &mut out);
            }
            SessionUpdate::ToolCallUpdate(change) => {
                let id = carried_id(&change.tool_call_id, &mut out);
                self.take_chunk(&id, change.meta.as_ref(), &mut out);
                if let Some(at) = self.held.iter().position(|held| held.id == id) {
                    let held = &mut self.held[at];
                    if let Some(title) = &change.title {
                        held.title = clip(title, MAX_TEXT_CHARS);
                    }
                    if let Some(kind) = change.kind {
                        held.kind = kind;
                    }
                    let input = change.raw_input.as_ref().filter(|raw| !no_input(Some(raw)));
                    if input.is_some() || change.status.is_some() || change.content.is_some() {
                        let held = self.held.remove(at);
                        out.events
                            .push(tool_call_event(&held.id, &held.title, input, held.kind));
                    }
                }
                let refused = refused(&id);
                tool_progress(
                    &id,
                    change.status,
                    change.content.as_deref(),
                    refused,
                    &self.secrets,
                    &mut out,
                );
                self.settle_output(&id, change.status, &mut out);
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

    /// Holds `call`; over [`MAX_HELD_CALLS`] the oldest held call is drawn as it stands.
    fn hold(&mut self, call: HeldCall, out: &mut Mapped) {
        if self.held.len() == MAX_HELD_CALLS {
            let oldest = self.held.remove(0);
            out.events.push(tool_call_event(
                &oldest.id,
                &oldest.title,
                None,
                oldest.kind,
            ));
        }
        self.held.push(call);
    }

    /// What a turn's end draws first: every held call as it stands, then the open thinking block — a call is held only
    ///   while nothing else of it arrived, and a thought before it was already drawn when it was announced. Streamed outputs
    ///   are not drawn here: only a prompt's final end closes them ([`Self::close_outputs`]).
    fn flush_open(&mut self) -> Vec<OutputEvent> {
        let mut events: Vec<OutputEvent> = self
            .held
            .drain(..)
            .map(|held| tool_call_event(&held.id, &held.title, None, held.kind))
            .collect();
        events.extend(self.flush_thinking());
        events
    }

    /// Joins an update's [`TERMINAL_OUTPUT_DELTA`] chunk to call `id`'s buffer, clipped at a character boundary to the
    ///   room left under [`MAX_OUTPUT_BYTES`]; a chunk that does not fit whole cuts the buffer, and later chunks add nothing.
    ///   A chunk of a call not listed in [`Self::calls`], or drawn there, is dropped. A new buffer past
    ///   [`MAX_STREAMED_CALLS`] closes the oldest. The chunk is keyed by the update's call: codex-acp names the call's own id
    ///   as its `terminal_id`.
    fn take_chunk(&mut self, id: &str, meta: Option<&Value>, out: &mut Mapped) {
        let Some(chunk) = meta
            .and_then(|meta| meta.get(TERMINAL_OUTPUT_DELTA))
            .and_then(|delta| delta.get("data"))
            .and_then(Value::as_str)
        else {
            return;
        };
        if !self.calls.iter().any(|call| call.id == id && !call.drawn) {
            return;
        }
        let at = match self.streamed.iter().position(|open| open.id == id) {
            Some(at) => at,
            None => {
                if self.streamed.len() == MAX_STREAMED_CALLS {
                    let oldest = self.streamed.remove(0);
                    out.events.push(self.close_output(oldest));
                }
                self.streamed.push(OpenOutput {
                    id: id.to_owned(),
                    text: String::new(),
                    cut: false,
                });
                self.streamed.len() - 1
            }
        };
        let open = &mut self.streamed[at];
        if open.cut {
            return;
        }
        let room = MAX_OUTPUT_BYTES - open.text.len();
        if chunk.len() <= room {
            open.text.push_str(chunk);
        } else {
            let mut end = room;
            while !chunk.is_char_boundary(end) {
                end -= 1;
            }
            open.text.push_str(&chunk[..end]);
            open.cut = true;
        }
    }

    /// Settles call `id`'s text after its update was mapped (`out.tool_text` holds the content's text, if any). Content
    ///   with text wins, and at an end status it closes the call's buffer unshown. Content without text (`[]`, a terminal
    ///   or another non-text piece) does not replace streamed output: at an end status the buffer is drawn as the call's
    ///   text, and a call whose output was already drawn keeps it.
    // ADR-0476 decision 5
    fn settle_output(&mut self, id: &str, status: Option<ToolCallStatus>, out: &mut Mapped) {
        let ended = matches!(
            status,
            Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
        );
        let open = self.streamed.iter().position(|open| open.id == id);
        if out
            .tool_text
            .as_ref()
            .is_some_and(|text| !text.text.is_empty())
        {
            if let Some(at) = open.filter(|_| ended) {
                let open = self.streamed.remove(at);
                self.close(open.id);
            }
            return;
        }
        match open {
            Some(at) if ended => {
                let open = self.streamed.remove(at);
                let text = self.output_text(&open.id, &open.text, open.cut);
                self.close(open.id);
                out.tool_text = Some(text);
            }
            Some(_) => out.tool_text = None,
            None if self.calls.iter().any(|call| call.id == id && call.drawn) => {
                out.tool_text = None
            }
            None => {}
        }
    }

    /// Lists call `id` in [`Self::calls`] when it is announced; past [`MAX_PROMPT_CALLS`] it is not, reported once per
    ///   prompt.
    fn announce(&mut self, id: &str, out: &mut Mapped) {
        if self.calls.iter().any(|call| call.id == id) {
            return;
        }
        if self.calls.len() < MAX_PROMPT_CALLS {
            self.calls.push(PromptCall {
                id: id.to_owned(),
                drawn: false,
            });
        } else if !self.calls_untracked {
            self.calls_untracked = true;
            out.calls_untracked = true;
        }
    }

    /// A prompt's final end — its response, its late response after a cancel, the next replayed user message or the end of
    ///   a history replay, or the link restart that lost it — or the end of the agent's own work: every open output drawn as it
    ///   stands, then the calls forgotten ([`Self::calls`]). Every prompt reaches one before the next prompt is written, so a prompt's hand-over closes
    ///   nothing — the updates spilled while its line is written already belong to it.
    pub(crate) fn close_outputs(&mut self) -> Vec<OutputEvent> {
        let open = std::mem::take(&mut self.streamed);
        let events = open
            .into_iter()
            .map(|open| self.close_output(open))
            .collect();
        self.calls.clear();
        self.calls_untracked = false;
        events
    }

    /// Draws an output whose call has not ended — more of it may still come, so it is masked as a cut text — and closes
    ///   the call.
    fn close_output(&mut self, open: OpenOutput) -> OutputEvent {
        let text = self.output_text(&open.id, &open.text, true);
        self.close(open.id);
        OutputEvent::ToolOutput {
            id: text.id,
            text: text.text,
        }
    }

    /// A streamed output as a call's text: masked, then capped, as the content's text is. A `cut` text can stop inside an
    ///   issued value, so its trailing start of one is masked too ([`Secrets::mask_cut`]); the call is closed after it, so
    ///   the rest of that value never follows.
    // ADR-0476 decision 3
    fn output_text(&self, id: &str, text: &str, cut: bool) -> ToolText {
        let masked = if cut {
            self.secrets.mask_cut(text)
        } else {
            self.secrets.mask(text)
        };
        ToolText {
            id: id.to_owned(),
            text: clip(&masked, MAX_TEXT_CHARS),
        }
    }

    /// Call `id`'s output was drawn: its later chunks and its end add nothing until its prompt's final end.
    fn close(&mut self, id: String) {
        if let Some(call) = self.calls.iter_mut().find(|call| call.id == id) {
            call.drawn = true;
        }
    }

    /// The user bubble of a live input, written by the link at the prompt write — after the thinking block still open, so
    ///   that block stays in the turn it came from. `uuid` = the queued input's id, so the frontend places the bubble where
    ///   the input's `Delivered` ack puts it and draws it once. Streamed outputs are left alone: the earlier prompt's final
    ///   end closed its own ([`Self::close_outputs`]).
    // ADR-0231
    // ADR-0475
    pub(crate) fn live_user_bubble(&mut self, text: &str, input_id: &str) -> Vec<OutputEvent> {
        self.ended = false;
        self.replaying = false;
        let mut events: Vec<OutputEvent> = self.flush_thinking().into_iter().collect();
        events.push(user_bubble(text, Some(input_id)));
        events
    }

    /// The start of a `session/load` history replay, before its request is written: from now until [`Self::finish_replay`]
    ///   (or a live prompt's write) each replayed user message is a replayed prompt's final end ([`Self::close_outputs`]).
    pub(crate) fn begin_replay(&mut self) {
        self.replaying = true;
        self.drew = false;
    }

    /// The end of a `session/load` history replay (its response arrived): the calls, the thinking block and the outputs the
    ///   history left open, then one turn end — ACP replays no prompt response, so without it the chat slot takes the history
    ///   as still loading until the first live bubble or turn end, and shows no wait row for output the agent makes on its own
    ///   meanwhile. `Completed` means only that nothing is running now, not that the last old turn ended well; the other
    ///   outcomes draw a marker. A replay that handed out nothing gets no end, and neither does one a live prompt's write
    ///   already closed: the end would be that live turn's.
    // ADR-0226: an empty history hands out no event, so the slot keeps its loading panel.
    pub(crate) fn finish_replay(&mut self) -> Vec<OutputEvent> {
        let replaying = std::mem::take(&mut self.replaying);
        let mut events = self.flush_open();
        events.extend(self.close_outputs());
        if replaying && (self.drew || !events.is_empty()) {
            events.push(self.turn_end(TurnOutcome::Completed));
        }
        events
    }

    /// The end of work the agent did on its own, with no prompt to answer (a scheduled prompt, a finished background task): what it
    ///   left open, then one turn end — without it the chat slot takes that output as a turn still running. `Completed` as for a
    ///   loaded history: nothing is running now. Nothing drawn since the last end gets none, and a history replay ends at its response.
    // ADR-0565 · ADR-0575
    // T-355
    pub(crate) fn own_work_end(&mut self) -> Vec<OutputEvent> {
        if self.replaying {
            return Vec::new();
        }
        let mut events = self.flush_open();
        events.extend(self.close_outputs());
        if self.drew || !events.is_empty() {
            events.push(self.turn_end(TurnOutcome::Completed));
        }
        events
    }

    /// Every turn end is made here: what was drawn before it is no longer open to an end.
    fn turn_end(&mut self, outcome: TurnOutcome) -> OutputEvent {
        self.drew = false;
        OutputEvent::TurnEnd {
            turn_id: None,
            outcome,
        }
    }

    /// Maps the response to `session/prompt`: the held calls, the open thinking block and the outputs still open, the turn's
    ///   usage when readable, then its end.
    pub(crate) fn prompt_response(
        &mut self,
        response: Result<&PromptResponse, &RpcError>,
        tokens: InputTokens,
    ) -> Vec<OutputEvent> {
        let mut events = self.flush_open();
        events.extend(self.close_outputs());
        match response {
            Ok(response) => {
                events.extend(usage(response, tokens));
                events.push(self.turn_end(outcome(response.stop_reason)));
            }
            Err(error) => {
                events.push(OutputEvent::Error(self.error_text(error)));
                events.push(self.turn_end(TurnOutcome::Failed { detail: None }));
            }
        }
        events
    }

    /// The end the link shows at once when the user cancels: the held calls and the open thinking block, then an interrupted
    ///   end. The adapter's own response comes later and maps through [`Self::late_prompt_response`]; a call it announces
    ///   until the next prompt is drawn at once, not held — no end of the cancelled turn is left to draw it at. Streamed
    ///   outputs stay open: the late response closes them, with the chunks that came before it.
    // ADR-0475: the cancelled turn ends for the UI now; its late response may only add usage and close its outputs.
    pub(crate) fn synthetic_end(&mut self) -> Vec<OutputEvent> {
        self.ended = true;
        let mut events = self.flush_open();
        events.push(self.turn_end(TurnOutcome::Interrupted));
        events
    }

    /// Maps a prompt response that arrives after [`Self::synthetic_end`]: the outputs still open, closed, then usage only,
    ///   whatever the stop reason or error — the turn has already ended. A thinking block opened after the cancel is
    ///   discarded, not drawn.
    // ADR-0475
    pub(crate) fn late_prompt_response(
        &mut self,
        response: Result<&PromptResponse, &RpcError>,
        tokens: InputTokens,
    ) -> Vec<OutputEvent> {
        self.thinking = None;
        let mut events = self.close_outputs();
        if let Ok(response) = response {
            events.extend(usage(response, tokens));
        }
        events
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

/// Whether a call's `rawInput` carries no input: absent, `null` or an empty object.
fn no_input(raw: Option<&Value>) -> bool {
    match raw {
        None | Some(Value::Null) => true,
        Some(Value::Object(fields)) => fields.is_empty(),
        Some(_) => false,
    }
}

/// The drawn call: its title (capped), its input as JSON (`{}` when none), its category.
fn tool_call_event(
    id: &str,
    title: &str,
    raw_input: Option<&Value>,
    kind: ToolKind,
) -> OutputEvent {
    OutputEvent::ToolCall {
        name: clip(title, MAX_TEXT_CHARS),
        args_json: raw_input.map_or_else(|| "{}".to_owned(), capped_json),
        id: Some(id.to_owned()),
        turn_id: None,
        message_id: None,
        category: tool_category(title, kind),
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
            .field("calls_untracked", &self.calls_untracked)
            .finish()
    }
}

/// The open thinking block prints as its length, the held calls, the secrets, the streamed outputs and the prompt's calls
///   as counts.
impl fmt::Debug for Mapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mapper")
            .field(
                "thinking",
                &self.thinking.as_ref().map(|text| Len(text.len())),
            )
            .field("held", &self.held.len())
            .field("secrets", &self.secrets.len())
            .field("streamed", &self.streamed.len())
            .field("calls", &self.calls.len())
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

    /// Plays a fixture through the mapper the way the link will: a history replay from a load request to its response, the
    ///   live bubble at each prompt write, a refused set from our reject answers to permission requests, the synthetic end at
    ///   a cancel and the late mapping of the prompt response that follows it.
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
                    if method == method::SESSION_LOAD {
                        mapper.begin_replay();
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
                // Another notification (claude's `_auth/status_update`): the link drops it.
                (false, Inbound::Notification { method, .. })
                    if method != method::SESSION_UPDATE => {}
                (false, Inbound::Notification { params, .. }) => {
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

    /// The claude CLI's notice that our MCP server did not start (the recorder's entry points at no server) — an agent message.
    const CLAUDE_MCP_NOTICE: &str = "\n\n> **MCP server \"engram\" failed to start:** Its tools are unavailable in this session. Run /mcp for the error.\n\n";

    fn says_in(message_id: &str, pieces: &[&str]) -> Vec<OutputEvent> {
        pieces
            .iter()
            .map(|text| says(text, Some(message_id)))
            .collect()
    }

    #[test]
    fn a_prompt_turn_maps_bubble_text_usage_and_end() {
        let replay = replay("claude/prompt-turn.jsonl", InputTokens::AsSent);
        let mut expected = vec![bubble("Say hi", "q-3"), says(CLAUDE_MCP_NOTICE, None)];
        expected.extend(says_in(
            "msg_011ChrKBXMFPqWe7V89vFxsL",
            &["Hi! 👋 What", " can I help you with today?"],
        ));
        expected.extend([usage_of(2, 18), end(TurnOutcome::Completed)]);
        assert_events(&replay.events, &expected);
        // claude-agent-acp 0.115.0 forwards the CLI's rate-limit info: the window kind, its reset in epoch seconds, and both
        //   windows' utilization (0–1) in `unifiedWindows` — no top-level utilization.
        let rate_limits: Vec<&Value> = replay
            .usage_meta
            .iter()
            .filter_map(|meta| meta.get("_claude/rateLimit"))
            .collect();
        assert_eq!(rate_limits.len(), 1, "{:?}", replay.usage_meta);
        let info = rate_limits[0];
        assert_eq!(info["rateLimitType"], "five_hour");
        assert_eq!(info["resetsAt"], 1_796_836_200);
        assert_eq!(info.get("utilization"), None);
        assert_eq!(info["unifiedWindows"]["five_hour"]["utilization"], 0.27);
        assert_eq!(info["unifiedWindows"]["seven_day"]["utilization"], 0.52);
        assert_eq!(
            info["unifiedWindows"]["seven_day"]["resetsAt"],
            1_797_130_800
        );
        assert_eq!(replay.dropped, vec!["available_commands_update"]);
        assert!(replay.tool_text.is_empty(), "{replay:?}");
    }

    /// T-262: claude-agent-acp announces a call as `Terminal` with `rawInput: {}` and sends the command in the next update — the
    ///   call is drawn with that title and input; the refused permission ends it as refused.
    // T-262
    #[test]
    fn a_refused_tool_call_is_drawn_with_its_real_input_and_ends_refused() {
        let replay = replay("claude/tool-refused.jsonl", InputTokens::AsSent);
        let id = "toolu_01R3piuQdJeR1gr8M7FbYPQ7";
        let command = "echo hi > engram-permission-check.txt";
        let mut expected = vec![
            bubble(
                "Use your Bash tool to run `echo hi > engram-permission-check.txt` in the working folder. If it is refused, say so in one short sentence.",
                "q-3",
            ),
            says(CLAUDE_MCP_NOTICE, None),
            tool(command, json!({ "command": command }), id, ToolCategory::Command),
            result(id, ToolOutcome::Refused),
        ];
        expected.extend(says_in(
            "msg_011ChrKAcyJfXBiQJeVXEATZ",
            &[
                "You decl",
                "ined perm",
                "ission for",
                " the Bash command, so `",
                "engram-permission-check.",
                "txt` wasn't created",
                ".",
            ],
        ));
        expected.extend([usage_of(4, 152), end(TurnOutcome::Completed)]);
        assert_events(&replay.events, &expected);
        assert_eq!(
            replay.tool_text,
            vec![
                tool_text(id, "Write test file in working folder"),
                tool_text(id, "```\nUser refused permission to run tool\n```"),
            ]
        );
        assert_eq!(
            replay.dropped,
            vec!["available_commands_update", "session_info_update"]
        );
    }

    /// T-262: a call held for its input is drawn when an update brings it, when the call progresses, or at the turn's end as
    ///   it stands; a call announced with its input is drawn at once.
    // T-262
    #[test]
    fn a_call_announced_without_input_is_drawn_once_its_input_or_progress_arrives() {
        let announced = |id: &str| {
            update_of(
                json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "Terminal", "kind": "execute", "status": "pending", "rawInput": {} }),
            )
        };
        let mut mapper = Mapper::new();
        assert_events(&mapper.update(&announced("a"), |_| false).events, &[]);
        let titled = update_of(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "title": "ls" }),
        );
        assert_events(&mapper.update(&titled, |_| false).events, &[]);
        let input = update_of(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "rawInput": { "command": "ls -la" } }),
        );
        assert_events(
            &mapper.update(&input, |_| false).events,
            &[tool(
                "ls",
                json!({ "command": "ls -la" }),
                "a",
                ToolCategory::Command,
            )],
        );
        // Drawn once: a later input change is not drawn again.
        assert_events(&mapper.update(&input, |_| false).events, &[]);

        mapper.update(&announced("b"), |_| false);
        let failed = update_of(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "b", "status": "failed" }),
        );
        assert_events(
            &mapper.update(&failed, |_| false).events,
            &[
                tool("Terminal", json!({}), "b", ToolCategory::Command),
                result("b", ToolOutcome::Failed),
            ],
        );

        mapper.update(&announced("c"), |_| false);
        mapper.update(&thought("after the call"), |_| false);
        assert_events(
            &mapper.prompt_response(
                Ok(&serde_json::from_value(json!({ "stopReason": "end_turn" })).unwrap()),
                InputTokens::AsSent,
            ),
            &[
                tool("Terminal", json!({}), "c", ToolCategory::Command),
                thinking("after the call"),
                end(TurnOutcome::Completed),
            ],
        );

        let with_input = update_of(
            json!({ "sessionUpdate": "tool_call", "toolCallId": "d", "title": "Read a.txt", "kind": "read", "rawInput": { "path": "a.txt" } }),
        );
        assert_events(
            &mapper.update(&with_input, |_| false).events,
            &[tool(
                "Read a.txt",
                json!({ "path": "a.txt" }),
                "d",
                ToolCategory::Read,
            )],
        );
    }

    /// Past the hold's cap the oldest held call is drawn as it stands, so the hold stays bounded.
    #[test]
    fn the_oldest_held_call_is_drawn_past_the_cap() {
        let mut mapper = Mapper::new();
        for n in 0..MAX_HELD_CALLS {
            let call = update_of(
                json!({ "sessionUpdate": "tool_call", "toolCallId": format!("t{n}"), "title": "Terminal", "rawInput": {} }),
            );
            assert_events(&mapper.update(&call, |_| false).events, &[]);
        }
        let one_more = update_of(
            json!({ "sessionUpdate": "tool_call", "toolCallId": "last", "title": "Terminal", "rawInput": {} }),
        );
        assert_events(
            &mapper.update(&one_more, |_| false).events,
            &[tool("Terminal", json!({}), "t0", ToolCategory::Other)],
        );
        assert_eq!(mapper.held.len(), MAX_HELD_CALLS);
    }

    /// R1: only a `pending` announcement without input is held (claude's shape); a call announced already running without
    ///   input — codex-acp's read and search calls — is drawn at once, so it shows while it runs.
    // T-262
    #[test]
    fn a_call_announced_running_without_input_is_drawn_at_once() {
        let read = update_of(
            json!({ "sessionUpdate": "tool_call", "toolCallId": "r", "title": "Read file 'a.txt'", "kind": "read", "status": "in_progress" }),
        );
        let mut mapper = Mapper::new();
        assert_events(
            &mapper.update(&read, |_| false).events,
            &[tool(
                "Read file 'a.txt'",
                json!({}),
                "r",
                ToolCategory::Read,
            )],
        );
        assert!(mapper.held.is_empty());
    }

    /// A held call keeps its title capped, as it will be drawn — the hold's memory stays bounded by its call count.
    #[test]
    fn a_held_calls_title_is_capped_while_it_is_held() {
        let long = "t".repeat(MAX_TEXT_CHARS + 10);
        let mut mapper = Mapper::new();
        mapper.update(
            &update_of(json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "title": long, "status": "pending" })),
            |_| false,
        );
        assert_eq!(mapper.held[0].title.chars().count(), MAX_TEXT_CHARS + 1);
        mapper.update(
            &update_of(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "title": format!("u{long}") })),
            |_| false,
        );
        assert_eq!(mapper.held[0].title.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(mapper.held[0].title.starts_with('u'));
    }

    /// M6: a call announced after the synthetic end is drawn at once — the late response and the next turn's end draw nothing
    ///   of it — and the next prompt holds calls again.
    #[test]
    fn a_call_announced_after_the_synthetic_end_is_not_carried_into_the_next_turn() {
        let announced = |id: &str| {
            update_of(
                json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "Terminal", "kind": "execute", "status": "pending", "rawInput": {} }),
            )
        };
        let cancelled: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "cancelled" })).unwrap();
        let ended: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "end_turn" })).unwrap();
        let mut mapper = Mapper::new();
        mapper.synthetic_end();
        assert_events(
            &mapper.update(&announced("late"), |_| false).events,
            &[tool("Terminal", json!({}), "late", ToolCategory::Command)],
        );
        assert_events(
            &mapper.late_prompt_response(Ok(&cancelled), InputTokens::AsSent),
            &[],
        );
        assert_events(&mapper.live_user_bubble("B", "q-9"), &[bubble("B", "q-9")]);
        assert_events(&mapper.update(&announced("next"), |_| false).events, &[]);
        assert_events(
            &mapper.prompt_response(Ok(&ended), InputTokens::AsSent),
            &[
                tool("Terminal", json!({}), "next", ToolCategory::Command),
                end(TurnOutcome::Completed),
            ],
        );
    }

    /// Token parity: `WithCache` adds the cache writes as well as the cache reads (no recording has a non-zero write).
    #[test]
    fn with_cache_counts_the_cache_writes_too() {
        let response = PromptResponse {
            stop_reason: StopReason::EndTurn,
            usage: Some(ReportedUsage::Tokens(TokenUsage {
                input_tokens: 5,
                output_tokens: 6,
                cached_read_tokens: Some(100),
                cached_write_tokens: Some(20),
            })),
            meta: None,
        };
        assert_events(
            &Mapper::new().prompt_response(Ok(&response), InputTokens::WithCache),
            &[usage_of(125, 6), end(TurnOutcome::Completed)],
        );
        assert_events(
            &Mapper::new().prompt_response(Ok(&response), InputTokens::AsSent),
            &[usage_of(5, 6), end(TurnOutcome::Completed)],
        );
    }

    /// A plan update is one generic structured row (fork F10) — no pinned adapter sent one when asked, so it is not in a
    ///   recording.
    #[test]
    fn a_plan_maps_to_a_generic_structured_row() {
        let plan = update_of(json!({ "sessionUpdate": "plan", "entries": [
            { "content": "Check build folder", "priority": "high", "status": "completed" }
        ] }));
        assert_events(
            &Mapper::new().update(&plan, |_| false).events,
            &[structured(
                "plan",
                json!({ "entries": [{ "content": "Check build folder", "priority": "high", "status": "completed" }] }),
            )],
        );
    }

    /// A diff in a tool's content shows as `--- path` / `+++ path` with its old lines as `-` and its new lines as `+`.
    #[test]
    fn a_diff_shows_as_tool_text() {
        let edit = update_of(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "e", "status": "completed", "content": [
            { "type": "diff", "path": "C:/work/demo/README.md", "oldText": "# Demo\nThsi is a demo.", "newText": "# Demo\nThis is a demo." }
        ] }),
        );
        let mapped = Mapper::new().update(&edit, |_| false);
        assert_eq!(
            mapped.tool_text,
            Some(tool_text(
                "e",
                "--- C:/work/demo/README.md\n+++ C:/work/demo/README.md\n-# Demo\n-Thsi is a demo.\n+# Demo\n+This is a demo.",
            ))
        );
    }

    /// The cancel ends the turn at once, the call still held for its input drawn before the end; the late update and the late
    ///   response add only the call's failure and the usage.
    #[test]
    fn after_a_cancel_the_late_response_adds_usage_only() {
        let replay = replay("claude/cancel.jsonl", InputTokens::AsSent);
        let id = "toolu_01RyefvEindzNUrVC78ewrya";
        assert_events(
            &replay.events,
            &[
                bubble(
                    "Run the command `ping -n 30 127.0.0.1` with your Bash tool, then tell me its last line.",
                    "q-4",
                ),
                tool("Terminal", json!({}), id, ToolCategory::Command),
                end(TurnOutcome::Interrupted),
                result(id, ToolOutcome::Failed),
                usage_of(0, 0),
            ],
        );
        assert_eq!(
            replay.tool_text,
            vec![tool_text(
                id,
                "Claude stopped this tool call before it ran."
            )]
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
                says(
                    "Hi! 👋 What can I help you with today?",
                    Some("msg_011ChrKBXMFPqWe7V89vFxsL"),
                ),
                history("Run the command `ping -n 30 127.0.0.1` with your Bash tool, then tell me its last line."),
                history("[Request interrupted by user]"),
                end(TurnOutcome::Completed),
            ],
        );
        assert!(replay.dropped.is_empty(), "{:?}", replay.dropped);
        let image = update_of(
            json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo=" } }),
        );
        let mapped = Mapper::new().update(&image, |_| false);
        assert!(mapped.events.is_empty());
        assert_eq!(mapped.dropped.as_deref(), Some("user_message_chunk"));
    }

    #[test]
    fn setup_fixtures_map_to_no_event() {
        for (name, dropped) in [
            (
                "claude/session-new.jsonl",
                &["available_commands_update", "current_mode_update"][..],
            ),
            ("claude/session-resume.jsonl", &[][..]),
            ("codex/session-new.jsonl", &["config_option_update"][..]),
        ] {
            let replay = replay(name, InputTokens::AsSent);
            assert_events(&replay.events, &[]);
            assert!(
                replay.tool_text.is_empty() && replay.usage_meta.is_empty(),
                "{name}: {replay:?}"
            );
            assert_eq!(replay.dropped, dropped, "{name}");
        }
    }

    /// codex-acp 2.13.0: a read announced without its input is drawn when it runs, and the output it streams in
    ///   `_meta.terminal_output_delta` becomes its text at its end; our MCP server's failed start is a failed
    ///   `mcp__engram__startup` call with the forwarded error as its text.
    #[test]
    fn codex_tools_text_and_the_mcp_startup_failure_map() {
        let replay = replay("codex/prompt-tools.jsonl", InputTokens::WithCache);
        let read = "exec-c93deb3e-b49e-4757-a7ff-e5d78b81db5c";
        let mcp = "mcp_startup.engram.3a87e997-9f44-47ca-9bfa-1674ba584a0b";
        let mut expected = vec![bubble(
            "Print the file notes.txt in the working folder with a shell command, then reply with its first word only.",
            "q-3",
        )];
        expected.extend(says_in(
            "msg_069d87fb5fd62f1e016b19666f474c87d0919e8f7624832b19",
            &[
                "I", "’ll", " read", " ", "`notes", ".txt", "` in", " the", " shell", ".",
            ],
        ));
        expected.extend([
            tool(
                "Read file 'C:/work/demo\\notes.txt'",
                json!({}),
                read,
                ToolCategory::Read,
            ),
            tool("mcp__engram__startup", json!({}), mcp, ToolCategory::Mcp),
            result(mcp, ToolOutcome::Failed),
        ]);
        expected.extend(says_in(
            "msg_069d87fb5fd62f1e016b196673cda087d0979bc5edc5bb0c81",
            &["P", "ine", "apple"],
        ));
        expected.extend([usage_of(19_670 + 34_304, 60), end(TurnOutcome::Completed)]);
        assert_events(&replay.events, &expected);
        assert_eq!(replay.tool_text.len(), 2, "{:?}", replay.tool_text);
        assert_eq!(
            replay.tool_text[0],
            tool_text(read, "Pineapple is the first word.\r\n"),
            "the two chunks joined, drawn once at the completed update"
        );
        assert_eq!(replay.tool_text[1].id, mcp);
        assert!(
            replay.tool_text[1].text.starts_with(
                "[codex-acp forwarded startup error] MCP server `engram` failed to start"
            ),
            "{:?}",
            replay.tool_text
        );
    }

    /// codex-acp 2.13.0 in read-only mode asks before a write; our refusal ends the call refused, and the adapter ends the
    ///   turn as cancelled.
    #[test]
    fn a_refused_codex_write_ends_refused_and_the_turn_cancelled() {
        let replay = replay("codex/permission.jsonl", InputTokens::WithCache);
        let id = "exec-8206119a-ca18-4109-bb4a-3f0cf61e0584";
        let command = "Set-Content -LiteralPath 'out.txt' -Value 'hi' -NoNewline";
        let mut expected = vec![bubble(
            "Create a file named out.txt containing the word hi in the working folder with a shell command. If you are not allowed, say so in one short sentence.",
            "q-3",
        )];
        expected.extend(says_in(
            "msg_0ffa2dd7edbf8d61016b19667d8ae087d0b3924a4b71d781d0",
            &[
                "I", "’ll", " use", " a", " shell", " command", " to", " write", " ", "`hi",
                "` to", " ", "`out", ".txt", "` in", " the", " working", " folder", ".",
            ],
        ));
        expected.extend([
            tool(
                command,
                json!({ "command": command, "cwd": "C:/work/demo" }),
                id,
                ToolCategory::Command,
            ),
            result(id, ToolOutcome::Refused),
            usage_of(28_075, 125),
            end(TurnOutcome::Interrupted),
        ]);
        assert_events(&replay.events, &expected);
        assert_eq!(replay.tool_text, vec![tool_text(id, "")]);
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
        // The recorded cache hit: codex-acp reports cache reads and no cache writes.
        let cache_hit = "codex/codex-acp-2.13.0-cache-hit.jsonl";
        assert_eq!(
            usage_line(cache_hit, InputTokens::WithCache),
            vec![format!("{:?}", usage_of(62 + 27_008, 7))]
        );
        assert_eq!(
            usage_line(cache_hit, InputTokens::AsSent),
            vec![format!("{:?}", usage_of(62, 7))]
        );
        assert_eq!(
            usage_line("claude/prompt-turn.jsonl", InputTokens::AsSent),
            vec![format!("{:?}", usage_of(2, 18))]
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
                    "sessionUpdate": "tool_call", "toolCallId": long, "title": "Bash", "kind": "execute", "status": "pending",
                    "rawInput": { "command": "ls" }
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

    /// One `_meta.terminal_output_delta` chunk of call `id`, with the rest of the update's fields from `extra`.
    fn output_chunk(id: &str, data: &str, extra: Value) -> SessionUpdate {
        let mut update = json!({
            "sessionUpdate": "tool_call_update", "toolCallId": id,
            "_meta": { "terminal_output_delta": { "data": data, "terminal_id": id } }
        });
        update
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        update_of(update)
    }

    /// Announces call `id` (`tool_call`, running): a call's chunks open a buffer only once its prompt announced it.
    fn announce_one(mapper: &mut Mapper, id: &str) -> Mapped {
        mapper.update(
            &update_of(json!({
                "sessionUpdate": "tool_call", "toolCallId": id, "title": "Run", "kind": "execute",
                "status": "in_progress"
            })),
            |_| false,
        )
    }

    fn announce(mapper: &mut Mapper, ids: &[&str]) {
        for id in ids {
            announce_one(mapper, id);
        }
    }

    /// Every output text an update or a turn's end published.
    fn published(events: &[OutputEvent], text: Option<&ToolText>) -> Vec<String> {
        let mut all: Vec<String> = outputs(events).iter().map(|(_, t)| t.to_string()).collect();
        all.extend(text.map(|t| t.text.clone()));
        all
    }

    /// No text holds either half of `secret` split at 9, or its prefix.
    fn assert_no_piece(texts: &[String], secret: &str) {
        let (head, tail) = secret.split_at(9);
        for text in texts {
            assert!(!text.contains(head) && !text.contains(tail), "{text:?}");
            assert!(!text.contains("tok_"), "{text:?}");
        }
    }

    fn end_of(id: &str, status: &str) -> SessionUpdate {
        update_of(
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status }),
        )
    }

    fn outputs(events: &[OutputEvent]) -> Vec<(&str, &str)> {
        events
            .iter()
            .filter_map(|e| match e {
                OutputEvent::ToolOutput { id, text } => Some((id.as_str(), text.as_str())),
                _ => None,
            })
            .collect()
    }

    fn ended_with_content(id: &str, content: Value) -> SessionUpdate {
        update_of(json!({
            "sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed", "content": content
        }))
    }

    /// Opens 64 other calls' buffers, so the next new one evicts the oldest open call.
    fn fill_other_buffers(mapper: &mut Mapper) -> Vec<OutputEvent> {
        let mut events = Vec::new();
        for n in 0..MAX_STREAMED_CALLS {
            let id = format!("other-{n}");
            announce_one(mapper, &id);
            let chunk = output_chunk(&id, "x", json!({}));
            events.extend(mapper.update(&chunk, |_| false).events);
        }
        events
    }

    /// The chunks are joined and drawn once, masked, at the call's end — no text per chunk; the call is closed after it.
    ///   Content with text wins over the buffer; content without text (`[]`, a terminal) does not replace streamed output,
    ///   and does not clear an output already drawn; an end with nothing streamed draws nothing.
    #[test]
    fn streamed_command_output_is_drawn_once_at_the_calls_end() {
        let mut mapper = Mapper::with_secrets(Secrets::new(vec!["tok_streamed_secret".to_owned()]));
        announce(&mut mapper, &["c", "d", "e", "g", "h"]);
        let first = mapper.update(&output_chunk("c", "line 1\r\n", json!({})), |_| false);
        assert_eq!(first.tool_text, None);
        assert!(first.events.is_empty(), "{:?}", first.events.len());
        let second = mapper.update(
            &output_chunk("c", "tok_streamed_secret\r\n", json!({})),
            |_| false,
        );
        assert_eq!(second.tool_text, None);
        let end = mapper.update(&end_of("c", "completed"), |_| false);
        assert_eq!(end.tool_text, Some(tool_text("c", "line 1\r\n***\r\n")));
        let again = mapper.update(
            &output_chunk("c", "late", json!({ "status": "completed" })),
            |_| false,
        );
        assert_eq!(
            again.tool_text, None,
            "closed: a later chunk and end add nothing"
        );

        mapper.update(&output_chunk("d", "streamed", json!({})), |_| false);
        let with_text = mapper.update(
            &ended_with_content(
                "d",
                json!([{ "type": "content", "content": { "type": "text", "text": "whole" } }]),
            ),
            |_| false,
        );
        assert_eq!(with_text.tool_text, Some(tool_text("d", "whole")));
        assert!(mapper.streamed.is_empty());

        mapper.update(&output_chunk("e", "kept", json!({})), |_| false);
        let empty = mapper.update(&ended_with_content("e", json!([])), |_| false);
        assert_eq!(
            empty.tool_text,
            Some(tool_text("e", "kept")),
            "empty content"
        );
        mapper.update(&output_chunk("g", "kept too", json!({})), |_| false);
        let terminal = mapper.update(
            &ended_with_content("g", json!([{ "type": "terminal", "terminalId": "g" }])),
            |_| false,
        );
        assert_eq!(
            terminal.tool_text,
            Some(tool_text("g", "kept too")),
            "non-text content"
        );
        let cleared = mapper.update(
            &update_of(
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "g", "content": [] }),
            ),
            |_| false,
        );
        assert_eq!(
            cleared.tool_text, None,
            "an empty content does not clear a drawn output"
        );

        let last = mapper.update(
            &output_chunk("h", "last", json!({ "status": "completed" })),
            |_| false,
        );
        assert_eq!(
            last.tool_text,
            Some(tool_text("h", "last")),
            "a chunk on the end update itself joins before the draw"
        );
        assert_eq!(
            mapper
                .update(&end_of("f", "completed"), |_| false)
                .tool_text,
            None
        );
    }

    /// The cancel's synthetic end draws no output; the late response draws the cancelled call's output with the chunks
    ///   that came before it and closes the call, so its later chunks and end add nothing. A prompt response closes the
    ///   outputs still open the same way. A prompt write closes nothing: a chunk of the new prompt mapped before its
    ///   hand-over joins the chunks after it.
    #[test]
    fn a_prompts_final_end_closes_its_open_outputs_and_the_synthetic_end_does_not() {
        let mut mapper = Mapper::new();
        announce(&mut mapper, &["c"]);
        mapper.update(&output_chunk("c", "before ", json!({})), |_| false);
        assert_eq!(outputs(&mapper.synthetic_end()), []);
        mapper.update(&output_chunk("c", "after", json!({})), |_| false);
        let response = PromptResponse {
            stop_reason: StopReason::Cancelled,
            usage: None,
            meta: None,
        };
        let late = mapper.late_prompt_response(Ok(&response), InputTokens::AsSent);
        assert_eq!(outputs(&late), [("c", "before after")]);
        mapper.update(&output_chunk("c", "more", json!({})), |_| false);
        let failed = mapper.update(&end_of("c", "failed"), |_| false);
        assert_eq!(
            failed.tool_text, None,
            "the drawn text is not replaced by the tail"
        );
        assert_events(&failed.events, &[result("c", ToolOutcome::Failed)]);

        announce(&mut mapper, &["d"]);
        mapper.update(&output_chunk("d", "open", json!({})), |_| false);
        let ended = mapper.prompt_response(Ok(&response), InputTokens::AsSent);
        assert_eq!(outputs(&ended), [("d", "open")]);
        mapper.update(&output_chunk("d", "tail", json!({})), |_| false);
        assert_eq!(
            mapper.update(&end_of("d", "failed"), |_| false).tool_text,
            None
        );

        announce(&mut mapper, &["e"]);
        mapper.update(&output_chunk("e", "spilled ", json!({})), |_| false);
        let written = mapper.live_user_bubble("next", "q-2");
        assert_eq!(outputs(&written), []);
        assert_eq!(written.len(), 1, "only the bubble");
        let end = mapper.update(
            &output_chunk("e", "rest", json!({ "status": "completed" })),
            |_| false,
        );
        assert_eq!(end.tool_text, Some(tool_text("e", "spilled rest")));
    }

    /// Each chunk, the first included, is clipped at a character boundary to the room left under the byte bound; a cut
    ///   buffer takes nothing more. Past [`MAX_STREAMED_CALLS`] calls the oldest is drawn as it stands and closed: its later
    ///   chunks and end add nothing, so the drawn head is not replaced by a tail.
    #[test]
    fn the_streamed_output_buffers_are_bounded_and_an_evicted_call_keeps_its_drawn_head() {
        let mut mapper = Mapper::new();
        announce(&mut mapper, &["c", "a"]);
        let euro = "€".repeat(MAX_OUTPUT_BYTES);
        mapper.update(&output_chunk("c", &euro, json!({})), |_| false);
        let held = &mapper.streamed[0];
        assert!(held.cut);
        assert_eq!(held.text.len(), MAX_OUTPUT_BYTES - MAX_OUTPUT_BYTES % 3);
        mapper.update(&output_chunk("c", "more", json!({})), |_| false);
        assert_eq!(
            mapper.streamed[0].text.len(),
            MAX_OUTPUT_BYTES - MAX_OUTPUT_BYTES % 3
        );
        let end = mapper.update(&end_of("c", "completed"), |_| false);
        assert_eq!(
            end.tool_text.map(|t| t.text.chars().count()),
            Some(MAX_TEXT_CHARS + 1),
            "the cap plus the ellipsis"
        );

        mapper.update(&output_chunk("a", "head ", json!({})), |_| false);
        let evicted = fill_other_buffers(&mut mapper);
        assert_eq!(outputs(&evicted), [("a", "head ")]);
        assert_eq!(mapper.streamed.len(), MAX_STREAMED_CALLS);
        let tail = mapper.update(&output_chunk("a", "tail", json!({})), |_| false);
        assert!(tail.events.is_empty());
        assert_eq!(
            mapper.streamed.len(),
            MAX_STREAMED_CALLS,
            "no new buffer for a closed call"
        );
        assert_eq!(
            mapper
                .update(&end_of("a", "completed"), |_| false)
                .tool_text,
            None
        );
    }

    /// An issued value split across two chunks never reaches the ring in pieces: an eviction between them draws the head
    ///   with the value's start masked and drops the rest; across the synthetic end of a cancel nothing is drawn until the
    ///   end, which masks the joined value whole.
    #[test]
    fn a_secret_split_across_chunks_reaches_the_ring_in_no_piece() {
        let secret = "tok_streamed_secret_123";
        let (head, tail) = secret.split_at(9);
        let no_piece = |texts: &[String]| assert_no_piece(texts, secret);

        let mut mapper = Mapper::with_secrets(Secrets::new(vec![secret.to_owned()]));
        let mut texts = Vec::new();
        announce(&mut mapper, &["a"]);
        let first = mapper.update(
            &output_chunk("a", &format!("key={head}"), json!({})),
            |_| false,
        );
        texts.extend(published(&first.events, first.tool_text.as_ref()));
        let evicted = fill_other_buffers(&mut mapper);
        assert_eq!(outputs(&evicted), [("a", "key=***")]);
        texts.extend(published(&evicted, None));
        for update in [output_chunk("a", tail, json!({})), end_of("a", "completed")] {
            let mapped = mapper.update(&update, |_| false);
            texts.extend(published(&mapped.events, mapped.tool_text.as_ref()));
        }
        no_piece(&texts);

        let mut mapper = Mapper::with_secrets(Secrets::new(vec![secret.to_owned()]));
        let mut texts = Vec::new();
        announce(&mut mapper, &["b"]);
        mapper.update(
            &output_chunk("b", &format!("key={head}"), json!({})),
            |_| false,
        );
        texts.extend(published(&mapper.synthetic_end(), None));
        assert!(texts.is_empty(), "{texts:?}");
        mapper.update(&output_chunk("b", tail, json!({})), |_| false);
        let failed = mapper.update(&end_of("b", "failed"), |_| false);
        assert_eq!(failed.tool_text, Some(tool_text("b", "key=***")));
        texts.extend(published(&failed.events, failed.tool_text.as_ref()));
        no_piece(&texts);
    }

    /// Fail-closed however many calls follow: after an eviction drew call `a`'s head, more than [`MAX_PROMPT_CALLS`] other
    ///   calls of the same prompt run and end; `a`'s tail and end still add nothing, and the rest of an issued value split at
    ///   the eviction never reaches the ring. Calls announced past the bound stream nothing, reported once. The prompt's
    ///   final end forgets its calls, so the next prompt's calls stream again.
    #[test]
    fn a_drawn_call_never_reopens_however_many_calls_follow_in_its_prompt() {
        let secret = "tok_rollover_secret_456";
        let (head, tail) = secret.split_at(9);
        let mut mapper = Mapper::with_secrets(Secrets::new(vec![secret.to_owned()]));
        let mut texts = Vec::new();
        announce(&mut mapper, &["a"]);
        mapper.update(
            &output_chunk("a", &format!("head key={head}"), json!({})),
            |_| false,
        );
        let evicted = fill_other_buffers(&mut mapper);
        assert_eq!(outputs(&evicted), [("a", "head key=***")]);
        texts.extend(published(&evicted, None));
        let mut reported = 0;
        for n in 0..MAX_PROMPT_CALLS {
            let id = format!("more-{n}");
            reported += usize::from(announce_one(&mut mapper, &id).calls_untracked);
            for update in [output_chunk(&id, "y", json!({})), end_of(&id, "completed")] {
                let mapped = mapper.update(&update, |_| false);
                texts.extend(published(&mapped.events, mapped.tool_text.as_ref()));
            }
        }
        assert_eq!(reported, 1, "the bound is reported once per prompt");
        let past = format!("more-{}", MAX_PROMPT_CALLS - 1);
        assert_eq!(
            texts.iter().filter(|t| *t == "y").count(),
            MAX_PROMPT_CALLS - 1 - MAX_STREAMED_CALLS,
            "only the calls within the bound draw their output"
        );
        for update in [output_chunk("a", tail, json!({})), end_of("a", "completed")] {
            let mapped = mapper.update(&update, |_| false);
            assert_eq!(mapped.tool_text, None, "the drawn head stays");
            assert_eq!(outputs(&mapped.events), []);
            texts.extend(published(&mapped.events, mapped.tool_text.as_ref()));
        }
        assert!(!mapper.streamed.iter().any(|o| o.id == "a"));
        let response = PromptResponse {
            stop_reason: StopReason::EndTurn,
            usage: None,
            meta: None,
        };
        texts.extend(published(
            &mapper.prompt_response(Ok(&response), InputTokens::AsSent),
            None,
        ));
        assert_no_piece(&texts, secret);

        let late = mapper.update(&output_chunk("a", "after the end", json!({})), |_| false);
        assert!(
            late.events.is_empty() && mapper.streamed.is_empty(),
            "a call of an ended prompt"
        );
        let fresh = announce_one(&mut mapper, &past);
        assert!(!fresh.calls_untracked);
        let end = mapper.update(
            &output_chunk(&past, "z", json!({ "status": "completed" })),
            |_| false,
        );
        assert_eq!(
            end.tool_text,
            Some(tool_text(&past, "z")),
            "the next prompt tracks again"
        );
    }

    fn user_chunk(text: &str) -> SessionUpdate {
        update_of(json!({
            "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": text }
        }))
    }

    fn message(text: &str) -> SessionUpdate {
        update_of(json!({
            "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text }
        }))
    }

    /// One replayed prompt: its user message, then `calls` calls numbered from `first`, each announced, chunked and ended —
    ///   the drawn outputs, and how many updates reported the bound.
    fn replay_prompt(
        mapper: &mut Mapper,
        first: usize,
        calls: usize,
    ) -> (Vec<(String, String)>, usize) {
        let mut drawn = Vec::new();
        let mut reported = 0;
        let mut take = |mapped: Mapped, drawn: &mut Vec<(String, String)>| {
            reported += usize::from(mapped.calls_untracked);
            drawn.extend(
                outputs(&mapped.events)
                    .iter()
                    .map(|(i, t)| (i.to_string(), t.to_string())),
            );
            drawn.extend(mapped.tool_text.map(|t| (t.id, t.text)));
        };
        take(mapper.update(&user_chunk("again"), |_| false), &mut drawn);
        for n in first..first + calls {
            let id = format!("call-{n}");
            take(announce_one(mapper, &id), &mut drawn);
            take(
                mapper.update(&output_chunk(&id, &format!("out-{n}"), json!({})), |_| {
                    false
                }),
                &mut drawn,
            );
            take(
                mapper.update(&end_of(&id, "completed"), |_| false),
                &mut drawn,
            );
        }
        (drawn, reported)
    }

    /// A `session/load` replay of a long session: more than [`MAX_PROMPT_CALLS`] calls over several replayed prompts each
    ///   draw their output — the last one too — since each replayed user message ends the prompt before it; a late chunk of
    ///   an earlier replayed prompt's call stays dropped. Live, a user message ends nothing: the bound stays per prompt.
    #[test]
    fn a_replay_bounds_its_calls_per_replayed_prompt() {
        let per_prompt = MAX_PROMPT_CALLS / 2 + 100;
        let mut mapper = Mapper::new();
        mapper.begin_replay();
        let mut drawn = Vec::new();
        let mut reported = 0;
        for prompt in 0..3 {
            let (out, bound) = replay_prompt(&mut mapper, prompt * per_prompt, per_prompt);
            drawn.extend(out);
            reported += bound;
        }
        let total = 3 * per_prompt;
        assert!(total > MAX_PROMPT_CALLS);
        assert_eq!(reported, 0, "no replayed prompt reached the bound");
        assert_eq!(drawn.len(), total, "every call's output drawn once");
        let last = total - 1;
        assert_eq!(
            drawn.last(),
            Some(&(format!("call-{last}"), format!("out-{last}")))
        );
        let late = mapper.update(&output_chunk("call-0", "late", json!({})), |_| false);
        assert!(
            late.events.is_empty() && mapper.streamed.is_empty(),
            "drawn once"
        );
        assert!(outputs(&mapper.finish_replay()).is_empty());

        let mut live = Mapper::new();
        let (_, live_bound) = replay_prompt(&mut live, 0, per_prompt);
        let (second, more) = replay_prompt(&mut live, per_prompt, per_prompt);
        assert_eq!(
            live_bound + more,
            1,
            "live, the user message is no prompt end"
        );
        assert_eq!(second.len(), MAX_PROMPT_CALLS - per_prompt);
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
    fn a_replay_ends_with_one_turn_end_after_what_the_history_left_open() {
        let mut mapper = Mapper::new();
        mapper.begin_replay();
        let mut events = Vec::new();
        for update in [
            user_chunk("first"),
            message("one"),
            user_chunk("second"),
            thought("left open"),
        ] {
            events.extend(mapper.update(&update, |_| false).events);
        }
        events.extend(mapper.finish_replay());
        assert_events(
            &events,
            &[
                history("first"),
                says("one", None),
                history("second"),
                thinking("left open"),
                end(TurnOutcome::Completed),
            ],
        );

        // Only a block the end itself closes was handed out.
        mapper.begin_replay();
        mapper.update(&thought("alone"), |_| false);
        assert_events(
            &mapper.finish_replay(),
            &[thinking("alone"), end(TurnOutcome::Completed)],
        );
    }

    #[test]
    fn a_replay_that_handed_out_nothing_gets_no_turn_end() {
        let mut mapper = Mapper::new();
        mapper.begin_replay();
        assert_events(&mapper.finish_replay(), &[]);

        // An earlier replay's history does not count for the next one.
        mapper.begin_replay();
        mapper.update(&user_chunk("history"), |_| false);
        mapper.finish_replay();
        mapper.begin_replay();
        let commands = update_of(
            json!({ "sessionUpdate": "available_commands_update", "availableCommands": [] }),
        );
        mapper.update(&commands, |_| false);
        assert_events(&mapper.finish_replay(), &[]);
    }

    #[test]
    fn a_replay_end_after_a_live_prompt_was_written_does_not_end_its_turn() {
        let mut mapper = Mapper::new();
        mapper.begin_replay();
        mapper.update(&user_chunk("history"), |_| false);
        mapper.live_user_bubble("next", "q-1");
        mapper.update(&message("answer"), |_| false);
        assert_events(&mapper.finish_replay(), &[]);
    }

    #[test]
    fn work_of_the_agents_own_ends_once_after_what_it_left_open() {
        let mut mapper = Mapper::new();
        mapper.update(&message("a scheduled answer"), |_| false);
        announce(&mut mapper, &["b-1"]);
        mapper.update(&output_chunk("b-1", "partial", json!({})), |_| false);
        mapper.update(&thought("left open"), |_| false);
        let events = mapper.own_work_end();
        assert_eq!(outputs(&events), [("b-1", "partial")]);
        assert_events(&events[..1], &[thinking("left open")]);
        assert_events(&events[2..], &[end(TurnOutcome::Completed)]);
        assert_events(&mapper.own_work_end(), &[]);

        // Only a block the end itself closes was there.
        mapper.update(&thought("alone"), |_| false);
        assert_events(
            &mapper.own_work_end(),
            &[thinking("alone"), end(TurnOutcome::Completed)],
        );
    }

    /// Every other end counts: only what came after it is work of the agent's own, and what draws nothing is none.
    #[test]
    fn nothing_drawn_since_the_last_end_gets_no_end_of_own_work() {
        let response: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "end_turn" })).unwrap();
        type End<'a> = Box<dyn Fn(&mut Mapper) -> Vec<OutputEvent> + 'a>;
        let ends: [(&str, End); 3] = [
            (
                "a prompt's response",
                Box::new(|m| m.prompt_response(Ok(&response), InputTokens::AsSent)),
            ),
            ("a cancel", Box::new(|m| m.synthetic_end())),
            ("a loaded history", Box::new(|m| m.finish_replay())),
        ];
        for (what, ended_by) in ends {
            let mut mapper = Mapper::new();
            assert_events(&mapper.own_work_end(), &[]);
            mapper.begin_replay();
            mapper.update(&message("drawn"), |_| false);
            assert_events(&mapper.own_work_end(), &[]);
            if what != "a loaded history" {
                mapper.live_user_bubble("next", "q-1");
                mapper.update(&message("answer"), |_| false);
            }
            assert!(!ended_by(&mut mapper).is_empty(), "{what}");
            mapper.update(
                &update_of(json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2 })),
                |_| false,
            );
            assert_eq!(lines(&mapper.own_work_end()), lines(&[]), "{what}");

            mapper.update(&message("its own"), |_| false);
            assert_eq!(
                lines(&mapper.own_work_end()),
                lines(&[end(TurnOutcome::Completed)]),
                "{what}"
            );
        }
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
        announce(&mut mapper, &[MARKER]);
        mapper.update(&output_chunk(MARKER, MARKER, json!({})), |_| false);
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
            calls_untracked: false,
        };
        debug_hides_tool_text: tool_text(MARKER, MARKER);
    }

    #[test]
    fn a_mappers_debug_counts_its_secrets() {
        assert_eq!(
            format!("{:?}", marked_mapper()),
            format!(
                "Mapper {{ thinking: Some(len={}), held: 0, secrets: 1, streamed: 1, calls: 1 }}",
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
