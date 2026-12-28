//! The ACP v1 messages the bridge sends and receives, as our own serde types.
//!
//! Receive side: every struct ignores unknown fields, an enum word we do not know falls to its `Other` variant, and a
//! `session/update` kind we do not map reads as [`SessionUpdate::Unknown`] with its kind word. `_meta` stays raw JSON.
//! Send side: only the shapes the bridge writes; an empty optional field is left out.
//! This file names nothing outside `acp/` (only `acp/debug.rs`): the fake ACP agent bin compiles it by `#[path]`.
// ADR-0475: own types — the published ACP crates fail the async-runtime gate or turn on serde_json `preserve_order` workspace-wide.

use std::fmt;
use std::path::PathBuf;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

pub(crate) const PROTOCOL_VERSION: u16 = 1;

pub(crate) mod method {
    pub(crate) const INITIALIZE: &str = "initialize";
    pub(crate) const SESSION_NEW: &str = "session/new";
    pub(crate) const SESSION_LOAD: &str = "session/load";
    pub(crate) const SESSION_RESUME: &str = "session/resume";
    pub(crate) const SESSION_SET_CONFIG_OPTION: &str = "session/set_config_option";
    pub(crate) const SESSION_PROMPT: &str = "session/prompt";
    pub(crate) const SESSION_CANCEL: &str = "session/cancel";
    pub(crate) const SESSION_UPDATE: &str = "session/update";
    pub(crate) const SESSION_REQUEST_PERMISSION: &str = "session/request_permission";

    /// Every method name the bridge speaks — the only names a Debug print shows as written.
    pub(crate) const ALL: [&str; 9] = [
        INITIALIZE,
        SESSION_NEW,
        SESSION_LOAD,
        SESSION_RESUME,
        SESSION_SET_CONFIG_OPTION,
        SESSION_PROMPT,
        SESSION_CANCEL,
        SESSION_UPDATE,
        SESSION_REQUEST_PERMISSION,
    ];
}

// ── initialize ──────────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InitializeRequest {
    pub(crate) protocol_version: u16,
    pub(crate) client_capabilities: ClientCapabilities,
    pub(crate) client_info: Implementation,
}

impl InitializeRequest {
    /// Protocol version 1 with every client capability off.
    // ADR-0437: no client `fs/*` or `terminal/*` API — the adapters use their own tools.
    pub(crate) fn new(client_info: Implementation) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            client_capabilities: ClientCapabilities::default(),
            client_info,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClientCapabilities {
    pub(crate) fs: FileSystemCapability,
    pub(crate) terminal: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileSystemCapability {
    pub(crate) read_text_file: bool,
    pub(crate) write_text_file: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Implementation {
    pub(crate) name: String,
    pub(crate) version: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InitializeResponse {
    pub(crate) protocol_version: u16,
    #[serde(default)]
    pub(crate) agent_capabilities: AgentCapabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) agent_info: Option<Implementation>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// The capabilities the handshake reads. A missing field means "not advertised".
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentCapabilities {
    #[serde(default)]
    pub(crate) load_session: bool,
    #[serde(default)]
    pub(crate) mcp_capabilities: McpCapabilities,
    #[serde(default)]
    pub(crate) session_capabilities: SessionCapabilities,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct McpCapabilities {
    #[serde(default)]
    pub(crate) http: bool,
}

/// Only an object advertises a capability (ACP's shape); `false`, `true`, `null`, any other value or absence does not.
///   The advertised object is kept as the agent sent it (its `_meta` included) and written back unchanged. The handshake
///   reads all three. Unverified which keys the pinned adapters use; if a key is wrong the bridge never tries that path
///   (load instead of resume, `_meta` instead of `additionalDirectories`, no system prompt and a launch notice).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionCapabilities {
    #[serde(
        default,
        deserialize_with = "object_only",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) resume: Option<Map<String, Value>>,
    #[serde(
        default,
        deserialize_with = "object_only",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) system_prompt: Option<Map<String, Value>>,
    #[serde(
        default,
        deserialize_with = "object_only",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) additional_directories: Option<Map<String, Value>>,
}

impl SessionCapabilities {
    pub(crate) fn advertises_resume(&self) -> bool {
        self.resume.is_some()
    }

    pub(crate) fn advertises_system_prompt(&self) -> bool {
        self.system_prompt.is_some()
    }

    pub(crate) fn advertises_additional_directories(&self) -> bool {
        self.additional_directories.is_some()
    }
}

fn object_only<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Map<String, Value>>, D::Error> {
    Ok(match Option::<Value>::deserialize(deserializer)? {
        Some(Value::Object(object)) => Some(object),
        _ => None,
    })
}

// ── session setup ───────────────────────────────────────────────────────────────────

/// The params of `session/new`. `mcpServers` is always written, `[]` when the launch has no MCP channel.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewSessionRequest {
    pub(crate) cwd: PathBuf,
    pub(crate) mcp_servers: Vec<McpServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) system_prompt: Option<SystemPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) additional_directories: Vec<PathBuf>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// The params of `session/load` and `session/resume` — one shape for both.
/// `session_id` is the adapter's opaque id as it gave it; bounding it is the caller's job.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReopenSessionRequest {
    pub(crate) session_id: String,
    pub(crate) cwd: PathBuf,
    pub(crate) mcp_servers: Vec<McpServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) system_prompt: Option<SystemPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) additional_directories: Vec<PathBuf>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// An MCP server handed to the agent. The bridge sends the HTTP form only (the host-built entry).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum McpServer {
    Http {
        name: String,
        url: String,
        headers: Vec<HttpHeader>,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HttpHeader {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// Always content blocks, never a bare string and never an empty list — both pinned adapters answer `-32602` otherwise.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SystemPrompt {
    pub(crate) mode: SystemPromptMode,
    pub(crate) content: Vec<ContentBlock>,
}

impl SystemPrompt {
    pub(crate) fn append(text: impl Into<String>) -> Self {
        Self {
            mode: SystemPromptMode::Append,
            content: vec![ContentBlock::Text { text: text.into() }],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SystemPromptMode {
    Append,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewSessionResponse {
    pub(crate) session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) config_options: Option<Vec<ConfigOption>>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// The result of `session/load` and `session/resume`. A `null` result reads as `None` through `Option<ReopenSessionResponse>`.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReopenSessionResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) config_options: Option<Vec<ConfigOption>>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// One session config option as the agent reports it; only the id and the current value are read back.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigOption {
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) current_value: Option<Value>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetConfigOptionRequest {
    pub(crate) session_id: String,
    pub(crate) config_id: String,
    pub(crate) value: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetConfigOptionResponse {
    #[serde(default)]
    pub(crate) config_options: Vec<ConfigOption>,
}

// ── prompt turn ─────────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PromptRequest {
    pub(crate) session_id: String,
    pub(crate) prompt: Vec<ContentBlock>,
}

impl PromptRequest {
    pub(crate) fn text(session_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            prompt: vec![ContentBlock::Text { text: text.into() }],
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PromptResponse {
    pub(crate) stop_reason: StopReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) usage: Option<ReportedUsage>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// A prompt response's `usage`. A shape [`TokenUsage`] cannot read is kept raw instead of failing the whole response —
///   the field names are unverified against the pinned adapters, and a lost response would lose the turn's end.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum ReportedUsage {
    Tokens(TokenUsage),
    Unreadable(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    #[serde(other)]
    Other,
}

/// Per-turn token counts of a prompt response. The adapters differ in what `inputTokens` holds: one reports fresh input
///   only and the cache counts apart, so the harness declares how the shown input number is formed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenUsage {
    pub(crate) input_tokens: u64,
    pub(crate) output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cached_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cached_write_tokens: Option<u64>,
}

/// `session/cancel` — a notification, so no response comes for it; the prompt response ends the turn.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CancelNotification {
    pub(crate) session_id: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ContentBlock {
    Text {
        text: String,
    },
    /// image, audio, resource, resource_link and any later kind — the bridge sends none and draws none.
    #[serde(other)]
    Other,
}

// ── session/update ──────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionNotification {
    pub(crate) session_id: String,
    pub(crate) update: SessionUpdate,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

const USER_MESSAGE_CHUNK: &str = "user_message_chunk";
const AGENT_MESSAGE_CHUNK: &str = "agent_message_chunk";
const AGENT_THOUGHT_CHUNK: &str = "agent_thought_chunk";
const TOOL_CALL: &str = "tool_call";
const TOOL_CALL_UPDATE: &str = "tool_call_update";
const PLAN: &str = "plan";
const USAGE_UPDATE: &str = "usage_update";

/// The most bytes of an unmapped kind word kept in [`SessionUpdate::Unknown`].
pub(crate) const MAX_KIND_BYTES: usize = 64;

/// One `session/update`, tagged by `sessionUpdate`.
///
/// Deserialized by hand so an unmapped kind keeps its word (the link counts dropped kinds per word); a known kind with a
///   broken body is an error, not `Unknown`.
#[derive(Clone, PartialEq, Serialize)]
#[serde(tag = "sessionUpdate", rename_all = "snake_case")]
pub(crate) enum SessionUpdate {
    UserMessageChunk(ContentChunk),
    AgentMessageChunk(ContentChunk),
    AgentThoughtChunk(ContentChunk),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallUpdate),
    Plan(Plan),
    UsageUpdate(UsageUpdate),
    /// Every kind above does not cover — the ACP kinds the bridge drops (`available_commands_update`,
    ///   `current_mode_update`, `config_option_update`, `session_info_update`) and any later one.
    #[serde(skip)]
    Unknown {
        kind: String,
    },
}

impl SessionUpdate {
    /// The `sessionUpdate` word of this update.
    pub(crate) fn kind(&self) -> &str {
        match self {
            Self::UserMessageChunk(_) => USER_MESSAGE_CHUNK,
            Self::AgentMessageChunk(_) => AGENT_MESSAGE_CHUNK,
            Self::AgentThoughtChunk(_) => AGENT_THOUGHT_CHUNK,
            Self::ToolCall(_) => TOOL_CALL,
            Self::ToolCallUpdate(_) => TOOL_CALL_UPDATE,
            Self::Plan(_) => PLAN,
            Self::UsageUpdate(_) => USAGE_UPDATE,
            Self::Unknown { kind } => kind,
        }
    }
}

impl<'de> Deserialize<'de> for SessionUpdate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn body<T: DeserializeOwned, E: serde::de::Error>(value: Value) -> Result<T, E> {
            T::deserialize(value).map_err(E::custom)
        }
        let value = Value::deserialize(deserializer)?;
        let Some(kind) = value.get("sessionUpdate").and_then(Value::as_str) else {
            return Err(D::Error::missing_field("sessionUpdate"));
        };
        Ok(match kind {
            USER_MESSAGE_CHUNK => Self::UserMessageChunk(body(value)?),
            AGENT_MESSAGE_CHUNK => Self::AgentMessageChunk(body(value)?),
            AGENT_THOUGHT_CHUNK => Self::AgentThoughtChunk(body(value)?),
            TOOL_CALL => Self::ToolCall(body(value)?),
            TOOL_CALL_UPDATE => Self::ToolCallUpdate(body(value)?),
            PLAN => Self::Plan(body(value)?),
            USAGE_UPDATE => Self::UsageUpdate(body(value)?),
            other => Self::Unknown {
                kind: bounded_kind(other),
            },
        })
    }
}

/// The kind word cut to [`MAX_KIND_BYTES`] at a character boundary — the word is peer input that the link counts and logs.
fn bounded_kind(kind: &str) -> String {
    if kind.len() <= MAX_KIND_BYTES {
        return kind.to_owned();
    }
    let mut cut = MAX_KIND_BYTES;
    while !kind.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &kind[..cut])
}

/// A message, thought or history chunk. `messageId` is optional in ACP v1; unverified that the pinned adapters send it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContentChunk {
    pub(crate) content: ContentBlock,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) message_id: Option<String>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCall {
    pub(crate) tool_call_id: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) kind: ToolKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<ToolCallStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) content: Vec<ToolCallContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) raw_input: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// A change to an earlier tool call; only the fields present change. `content`, when present, replaces the call's whole
///   content (ACP v1), it does not append. Also the `toolCall` of a permission request.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCallUpdate {
    pub(crate) tool_call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<ToolKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<ToolCallStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) content: Option<Vec<ToolCallContent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) raw_input: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    /// `other`, `switch_mode` and any later word.
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolCallStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    #[serde(other)]
    Other,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ToolCallContent {
    Content {
        content: ContentBlock,
    },
    #[serde(rename_all = "camelCase")]
    Diff {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_text: Option<String>,
        new_text: String,
    },
    /// `terminal` (a client terminal — never granted) and any later kind.
    #[serde(other)]
    Other,
}

/// A plan update; the entries pass through as raw JSON for a generic row.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Plan {
    #[serde(default)]
    pub(crate) entries: Vec<Value>,
}

/// `_meta` is read, and whether there is a `cost` ([`super::UsageCost`]) — its amount is not; `used` / `size` describe the context window,
///   which the dashboard does not show.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct UsageUpdate {
    /// The session's cost so far (`{amount, currency}`); absent or `null` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cost: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

// ── session/request_permission ──────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionRequest {
    pub(crate) session_id: String,
    pub(crate) tool_call: ToolCallUpdate,
    pub(crate) options: Vec<PermissionOption>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Value>,
}

/// What a harness guest is asked about (the WIT `permission-req`): the request as this schema read it.
impl RequestPermissionRequest {
    /// The `toolCall` as JSON text — the fields this schema reads, unknown ones dropped.
    pub fn tool_call_json(&self) -> String {
        serde_json::to_value(&self.tool_call)
            .map(|value| value.to_string())
            .unwrap_or_default()
    }

    /// Each option as (option id, name, ACP kind word); a kind this schema does not know reads as `other`.
    pub fn options(&self) -> impl Iterator<Item = (&str, &str, &'static str)> {
        self.options.iter().map(|option| {
            let kind = match option.kind {
                PermissionOptionKind::AllowOnce => "allow_once",
                PermissionOptionKind::AllowAlways => "allow_always",
                PermissionOptionKind::RejectOnce => "reject_once",
                PermissionOptionKind::RejectAlways => "reject_always",
                PermissionOptionKind::Other => "other",
            };
            (option.option_id.as_str(), option.name.as_str(), kind)
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionOption {
    pub(crate) option_id: String,
    pub(crate) name: String,
    pub(crate) kind: PermissionOptionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PermissionOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
    #[serde(other)]
    Other,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RequestPermissionResponse {
    pub(crate) outcome: PermissionOutcome,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub(crate) enum PermissionOutcome {
    Cancelled,
    Selected {
        #[serde(rename = "optionId")]
        option_id: String,
    },
}

// ── Debug (the acp/ Debug rule) ─────────────────────────────────────────────────────

opaque_debug!(
    InitializeRequest,
    Implementation,
    InitializeResponse,
    NewSessionRequest,
    ReopenSessionRequest,
    McpServer,
    HttpHeader,
    SystemPrompt,
    NewSessionResponse,
    ReopenSessionResponse,
    ConfigOption,
    SetConfigOptionRequest,
    SetConfigOptionResponse,
    PromptRequest,
    PromptResponse,
    CancelNotification,
    ContentBlock,
    SessionNotification,
    ContentChunk,
    ToolCall,
    ToolCallUpdate,
    ToolCallContent,
    Plan,
    UsageUpdate,
    RequestPermissionRequest,
    PermissionOption,
    RequestPermissionResponse,
    PermissionOutcome,
);

/// The variant name and the byte length of the body; an unmapped kind word is the peer's, so it shows as its length.
impl fmt::Debug for SessionUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (variant, len) = match self {
            Self::UserMessageChunk(body) => ("UserMessageChunk", super::json_len(body)),
            Self::AgentMessageChunk(body) => ("AgentMessageChunk", super::json_len(body)),
            Self::AgentThoughtChunk(body) => ("AgentThoughtChunk", super::json_len(body)),
            Self::ToolCall(body) => ("ToolCall", super::json_len(body)),
            Self::ToolCallUpdate(body) => ("ToolCallUpdate", super::json_len(body)),
            Self::Plan(body) => ("Plan", super::json_len(body)),
            Self::UsageUpdate(body) => ("UsageUpdate", super::json_len(body)),
            Self::Unknown { kind } => ("Unknown", kind.len()),
        };
        write!(f, "{variant}(len={len})")
    }
}

/// The load and MCP flags are ours to read as bools; the session capabilities hold peer JSON.
impl fmt::Debug for AgentCapabilities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentCapabilities")
            .field("load_session", &self.load_session)
            .field("mcp_capabilities", &self.mcp_capabilities)
            .field("session_capabilities", &self.session_capabilities)
            .finish()
    }
}

/// Each capability prints as absent or as the byte length of the object the agent sent.
impl fmt::Debug for SessionCapabilities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = |object: &Option<Map<String, Value>>| {
            object.as_ref().map(|o| super::Len(super::json_len(o)))
        };
        f.debug_struct("SessionCapabilities")
            .field("resume", &shown(&self.resume))
            .field("system_prompt", &shown(&self.system_prompt))
            .field(
                "additional_directories",
                &shown(&self.additional_directories),
            )
            .finish()
    }
}

/// Token counts are numbers and print; an unreadable value prints as its shape.
impl fmt::Debug for ReportedUsage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tokens(usage) => f.debug_tuple("Tokens").field(usage).finish(),
            Self::Unreadable(value) => f
                .debug_tuple("Unreadable")
                .field(&super::Shape(value))
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::fmt::Debug;

    use serde::de::DeserializeOwned;
    use serde_json::{json, Value};

    use super::*;
    use crate::acp::rpc::{self, Id, Inbound};
    use crate::acp::{fixtures, MARKER};

    /// typed → JSON → typed is the identity. Returns the JSON the typed value writes.
    fn round_trip<T: DeserializeOwned + Serialize + PartialEq + Debug>(value: &Value) -> Value {
        let typed: T =
            serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"));
        let written = serde_json::to_value(&typed).unwrap();
        let back: T = serde_json::from_value(written.clone()).unwrap();
        assert_eq!(back, typed, "{value}");
        written
    }

    #[test]
    fn every_fixture_message_round_trips_and_every_sent_message_is_written_as_the_fixture_shows() {
        let mut covered = BTreeSet::new();
        for (name, _) in fixtures::ALL {
            let mut asked: HashMap<Id, String> = HashMap::new();
            for line in fixtures::lines(name) {
                let bytes = serde_json::to_vec(&line.msg).unwrap();
                let inbound = rpc::parse_line(&bytes).unwrap().unwrap();
                match (line.out, inbound) {
                    (true, Inbound::Request { id, method, params }) => {
                        let written = match method.as_str() {
                            method::INITIALIZE => round_trip::<InitializeRequest>(&params),
                            method::SESSION_NEW => round_trip::<NewSessionRequest>(&params),
                            method::SESSION_LOAD | method::SESSION_RESUME => {
                                round_trip::<ReopenSessionRequest>(&params)
                            }
                            method::SESSION_SET_CONFIG_OPTION => {
                                round_trip::<SetConfigOptionRequest>(&params)
                            }
                            method::SESSION_PROMPT => round_trip::<PromptRequest>(&params),
                            other => panic!("{name}: unexpected request {other}"),
                        };
                        assert_eq!(written, params, "{name}: {method}");
                        covered.insert(format!("{method} request"));
                        asked.insert(id, method);
                    }
                    (true, Inbound::Notification { method, params }) => {
                        assert_eq!(method, method::SESSION_CANCEL, "{name}");
                        assert_eq!(round_trip::<CancelNotification>(&params), params, "{name}");
                        covered.insert(format!("{method} notification"));
                    }
                    (true, Inbound::Response { outcome, .. }) => {
                        let result = outcome.expect("a permission answer is a result");
                        assert_eq!(round_trip::<RequestPermissionResponse>(&result), result);
                        covered.insert("session/request_permission response".to_owned());
                    }
                    (false, Inbound::Notification { method, .. })
                        if method != method::SESSION_UPDATE =>
                    {
                        covered.insert("other notification".to_owned());
                    }
                    (false, Inbound::Notification { params, .. }) => {
                        let note: SessionNotification =
                            serde_json::from_value(params.clone()).unwrap();
                        if let SessionUpdate::Unknown { kind } = &note.update {
                            assert_eq!(params["update"]["sessionUpdate"], kind.as_str());
                            covered.insert("session/update unknown".to_owned());
                        } else {
                            round_trip::<SessionNotification>(&params);
                            covered.insert(format!("session/update {}", note.update.kind()));
                        }
                    }
                    (false, Inbound::Request { method, params, .. }) => {
                        assert_eq!(method, method::SESSION_REQUEST_PERMISSION, "{name}");
                        round_trip::<RequestPermissionRequest>(&params);
                        covered.insert(format!("{method} request"));
                    }
                    (false, Inbound::Response { id, outcome }) => {
                        let method = asked
                            .remove(&id)
                            .unwrap_or_else(|| panic!("{name}: a response to nothing we asked"));
                        let Ok(result) = outcome else {
                            covered.insert(format!("{method} error"));
                            continue;
                        };
                        match method.as_str() {
                            method::INITIALIZE => round_trip::<InitializeResponse>(&result),
                            method::SESSION_NEW => round_trip::<NewSessionResponse>(&result),
                            method::SESSION_LOAD | method::SESSION_RESUME => {
                                round_trip::<Option<ReopenSessionResponse>>(&result)
                            }
                            method::SESSION_SET_CONFIG_OPTION => {
                                round_trip::<SetConfigOptionResponse>(&result)
                            }
                            method::SESSION_PROMPT => round_trip::<PromptResponse>(&result),
                            other => panic!("{name}: a response to {other}"),
                        };
                        covered.insert(format!("{method} result"));
                    }
                }
            }
        }
        let expected: BTreeSet<String> = [
            "initialize request",
            "initialize result",
            "session/new request",
            "session/new result",
            "session/load request",
            "session/load result",
            "session/resume request",
            "session/resume result",
            "session/set_config_option request",
            "session/set_config_option result",
            "session/prompt request",
            "session/prompt result",
            "session/prompt error",
            "session/cancel notification",
            "session/request_permission request",
            "session/request_permission response",
            "session/update user_message_chunk",
            "session/update agent_message_chunk",
            "session/update agent_thought_chunk",
            "session/update tool_call",
            "session/update tool_call_update",
            "session/update usage_update",
            "session/update unknown",
            "other notification",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(covered, expected);
    }

    fn engram_mcp() -> Vec<McpServer> {
        vec![McpServer::Http {
            name: "engram".to_owned(),
            url: "http://127.0.0.1:47100/mcp".to_owned(),
            headers: vec![
                HttpHeader {
                    name: "Authorization".to_owned(),
                    value: "Bearer [issued-token]".to_owned(),
                },
                HttpHeader {
                    name: "X-Engram-Attach".to_owned(),
                    value: "[attach-nonce]".to_owned(),
                },
            ],
        }]
    }

    fn sent_line<P: Serialize>(id: i64, method: &str, params: &P) -> Value {
        serde_json::from_slice(&rpc::request_line(&Id::Number(id), method, params).unwrap())
            .unwrap()
    }

    #[test]
    fn the_three_setup_requests_are_written_in_the_fixture_shapes() {
        let claude_meta =
            json!({ "claudeCode": { "options": { "settingSources": ["project", "local"] } } });
        let new = NewSessionRequest {
            cwd: "C:/work/demo".into(),
            mcp_servers: engram_mcp(),
            system_prompt: Some(SystemPrompt::append("You are agent Ada.")),
            additional_directories: Vec::new(),
            meta: Some(claude_meta.clone()),
        };
        assert_eq!(
            sent_line(1, method::SESSION_NEW, &new),
            fixtures::sent("claude/session-new.jsonl", method::SESSION_NEW)
        );
        let new_without_meta = NewSessionRequest { meta: None, ..new };
        assert_eq!(
            sent_line(1, method::SESSION_NEW, &new_without_meta),
            fixtures::sent("codex/session-new.jsonl", method::SESSION_NEW)
        );
        let load = ReopenSessionRequest {
            session_id: "e5ebf9b1-49a9-4afb-917b-06d856c16ff4".to_owned(),
            cwd: "C:/work/demo".into(),
            mcp_servers: engram_mcp(),
            system_prompt: Some(SystemPrompt::append("You are agent Ada.")),
            additional_directories: Vec::new(),
            meta: Some(claude_meta),
        };
        assert_eq!(
            sent_line(1, method::SESSION_LOAD, &load),
            fixtures::sent("claude/session-load.jsonl", method::SESSION_LOAD)
        );
        // The link reopens with the same request by either method.
        assert_eq!(
            sent_line(1, method::SESSION_RESUME, &load),
            fixtures::sent("claude/session-resume.jsonl", method::SESSION_RESUME)
        );
        let without_servers = ReopenSessionRequest {
            mcp_servers: Vec::new(),
            meta: None,
            ..load
        };
        assert_eq!(
            sent_line(1, method::SESSION_RESUME, &without_servers)["params"]["mcpServers"],
            json!([]),
            "mcpServers is written even when empty"
        );
    }

    #[test]
    fn initialize_is_written_with_every_client_capability_off() {
        let request = InitializeRequest::new(Implementation {
            name: "engram-dashboard".to_owned(),
            version: "0.5.0".to_owned(),
        });
        assert_eq!(
            sent_line(0, method::INITIALIZE, &request),
            fixtures::sent("claude/session-new.jsonl", method::INITIALIZE)
        );
    }

    #[test]
    fn optional_setup_fields_are_left_out_when_empty_and_written_when_set() {
        let bare = NewSessionRequest {
            cwd: "C:/work/demo".into(),
            mcp_servers: Vec::new(),
            system_prompt: None,
            additional_directories: Vec::new(),
            meta: None,
        };
        assert_eq!(
            serde_json::to_value(&bare).unwrap(),
            json!({ "cwd": "C:/work/demo", "mcpServers": [] })
        );
        let dirs = NewSessionRequest {
            additional_directories: vec!["D:/shared".into()],
            ..bare
        };
        assert_eq!(
            serde_json::to_value(&dirs).unwrap()["additionalDirectories"],
            json!(["D:/shared"])
        );
    }

    #[test]
    fn the_system_prompt_is_one_text_block_in_append_mode() {
        assert_eq!(
            serde_json::to_value(SystemPrompt::append("be brief")).unwrap(),
            json!({ "mode": "append", "content": [{ "type": "text", "text": "be brief" }] })
        );
    }

    #[test]
    fn capabilities_read_load_resume_and_http_and_default_to_off() {
        let full: InitializeResponse = serde_json::from_value(json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "mcpCapabilities": { "http": true, "sse": false },
                "sessionCapabilities": { "resume": {}, "systemPrompt": {}, "additionalDirectories": {} },
                "promptCapabilities": { "image": true }
            },
            "authMethods": []
        }))
        .unwrap();
        let caps = &full.agent_capabilities;
        assert!(caps.load_session && caps.mcp_capabilities.http);
        assert!(caps.session_capabilities.advertises_resume());
        assert!(caps
            .session_capabilities
            .advertises_additional_directories());
        assert!(caps.session_capabilities.advertises_system_prompt());
        let written = serde_json::to_value(&full).unwrap();
        assert_eq!(
            written["agentCapabilities"]["sessionCapabilities"]["systemPrompt"],
            json!({})
        );

        let bare: InitializeResponse =
            serde_json::from_value(json!({ "protocolVersion": 1, "agentCapabilities": { "sessionCapabilities": { "resume": null, "systemPrompt": null } } }))
                .unwrap();
        assert_eq!(bare.agent_capabilities, AgentCapabilities::default());
    }

    #[test]
    fn only_an_object_advertises_the_system_prompt() {
        let read = |caps: Value| {
            serde_json::from_value::<SessionCapabilities>(caps)
                .unwrap()
                .advertises_system_prompt()
        };
        assert!(read(json!({ "systemPrompt": {} })));
        assert!(read(json!({ "systemPrompt": { "modes": ["append"] } })));
        assert!(!read(json!({ "systemPrompt": false })));
        assert!(!read(json!({ "systemPrompt": true })));
        assert!(!read(json!({ "systemPrompt": null })));
        assert!(!read(json!({ "systemPrompt": [] })));
        assert!(!read(json!({})));
        for off in [
            json!({ "resume": false }),
            json!({ "resume": true }),
            json!({ "resume": null }),
            json!({ "resume": [] }),
            json!({}),
        ] {
            let caps: SessionCapabilities = serde_json::from_value(off.clone()).unwrap();
            assert!(!caps.advertises_resume(), "{off}");
            assert_eq!(serde_json::to_value(&caps).unwrap(), json!({}), "{off}");
        }
        assert_eq!(
            serde_json::to_value(SessionCapabilities::default()).unwrap(),
            json!({})
        );
    }

    #[test]
    fn capabilities_debug_shows_presence_and_length_only() {
        let caps: SessionCapabilities =
            serde_json::from_value(json!({ "resume": { "k": "v" } })).unwrap();
        assert_eq!(
            format!("{caps:?}"),
            "SessionCapabilities { resume: Some(len=9), system_prompt: None, additional_directories: None }"
        );
    }

    #[test]
    fn an_advertised_capability_object_round_trips_unchanged() {
        let sent = json!({
            "resume": { "_meta": { "vendor/x": { "depth": 2 } } },
            "systemPrompt": { "modes": ["append"], "_meta": { "k": "v" } },
            "additionalDirectories": {}
        });
        let caps: SessionCapabilities = serde_json::from_value(sent.clone()).unwrap();
        assert!(
            caps.advertises_resume()
                && caps.advertises_system_prompt()
                && caps.advertises_additional_directories()
        );
        assert_eq!(serde_json::to_value(&caps).unwrap(), sent);
    }

    #[test]
    fn the_recorded_initialize_answers_advertise_the_system_prompt_for_both_adapters() {
        for name in ["claude/session-new.jsonl", "codex/session-new.jsonl"] {
            let init = fixtures::lines(name)
                .into_iter()
                .find(|l| !l.out && l.msg["id"] == 0)
                .expect("an initialize result");
            let result: InitializeResponse =
                serde_json::from_value(init.msg["result"].clone()).unwrap();
            assert!(
                result
                    .agent_capabilities
                    .session_capabilities
                    .advertises_system_prompt(),
                "{name}"
            );
        }
    }

    #[test]
    fn an_unreadable_usage_is_kept_raw_and_the_response_still_reads() {
        for usage in [
            json!({ "inputTokens": "12", "outputTokens": 3 }),
            json!({ "input": 12, "output": 3 }),
            json!({ "inputTokens": -1, "outputTokens": 3 }),
            json!(7),
        ] {
            let response: PromptResponse =
                serde_json::from_value(json!({ "stopReason": "end_turn", "usage": usage.clone() }))
                    .unwrap();
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            assert_eq!(response.usage, Some(ReportedUsage::Unreadable(usage)));
        }
        let none: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "end_turn", "usage": null })).unwrap();
        assert_eq!(none.usage, None);
    }

    #[test]
    fn an_oversized_unmapped_kind_word_is_cut() {
        let long = format!("{}€tail", "k".repeat(MAX_KIND_BYTES - 1));
        let update: SessionUpdate =
            serde_json::from_value(json!({ "sessionUpdate": long })).unwrap();
        let SessionUpdate::Unknown { kind } = &update else {
            panic!("{update:?}");
        };
        assert_eq!(
            kind,
            &format!("{}…", "k".repeat(MAX_KIND_BYTES - 1)),
            "cut at the character boundary before the cap"
        );
        let exact = "k".repeat(MAX_KIND_BYTES);
        let update: SessionUpdate =
            serde_json::from_value(json!({ "sessionUpdate": exact.clone() })).unwrap();
        assert_eq!(update.kind(), exact);
    }

    #[test]
    fn unknown_fields_are_ignored_at_every_level() {
        let note: SessionNotification = serde_json::from_value(json!({
            "sessionId": "s",
            "future": 1,
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "t",
                "title": "Bash",
                "kind": "execute",
                "locations": [{ "path": "C:/x", "line": 3 }],
                "rawOutput": { "stdout": "" },
                "content": [{ "type": "content", "content": { "type": "text", "text": "hi", "annotations": { "audience": [] } }, "extra": true }],
                "future": "x"
            }
        }))
        .unwrap();
        let SessionUpdate::ToolCall(call) = note.update else {
            panic!("a tool call: {note:?}");
        };
        assert_eq!(
            call.content,
            vec![ToolCallContent::Content {
                content: ContentBlock::Text {
                    text: "hi".to_owned()
                }
            }]
        );
        let response: PromptResponse = serde_json::from_value(json!({
            "stopReason": "end_turn",
            "usage": { "inputTokens": 1, "outputTokens": 2, "thoughtTokens": 3, "totalTokens": 6, "future": 0 },
            "future": {}
        }))
        .unwrap();
        let Some(ReportedUsage::Tokens(usage)) = response.usage else {
            panic!("readable usage: {response:?}");
        };
        assert_eq!((usage.input_tokens, usage.output_tokens), (1, 2));
    }

    #[test]
    fn unknown_enum_words_fall_to_other() {
        let other = |kind: &str| serde_json::from_value::<ToolKind>(json!(kind)).unwrap();
        assert_eq!(other("switch_mode"), ToolKind::Other);
        assert_eq!(other("other"), ToolKind::Other);
        assert_eq!(
            serde_json::from_value::<ToolCallStatus>(json!("paused")).unwrap(),
            ToolCallStatus::Other
        );
        assert_eq!(
            serde_json::from_value::<StopReason>(json!("paused")).unwrap(),
            StopReason::Other
        );
        assert_eq!(
            serde_json::from_value::<PermissionOptionKind>(json!("ask_later")).unwrap(),
            PermissionOptionKind::Other
        );
        assert_eq!(
            serde_json::from_value::<ContentBlock>(
                json!({ "type": "audio", "data": "", "mimeType": "audio/wav" })
            )
            .unwrap(),
            ContentBlock::Other
        );
        assert_eq!(
            serde_json::from_value::<ToolCallContent>(
                json!({ "type": "terminal", "terminalId": "t1" })
            )
            .unwrap(),
            ToolCallContent::Other
        );
    }

    #[test]
    fn an_unmapped_update_kind_keeps_its_word() {
        let update: SessionUpdate = serde_json::from_value(
            json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" }),
        )
        .unwrap();
        assert_eq!(
            update,
            SessionUpdate::Unknown {
                kind: "current_mode_update".to_owned()
            }
        );
        assert_eq!(update.kind(), "current_mode_update");
    }

    #[test]
    fn a_known_update_kind_with_a_broken_body_is_an_error_not_unknown() {
        assert!(serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "agent_message_chunk" })
        )
        .is_err());
        assert!(serde_json::from_value::<SessionUpdate>(
            json!({ "sessionUpdate": "tool_call", "title": "x" })
        )
        .is_err());
        assert!(serde_json::from_value::<SessionUpdate>(
            json!({ "content": { "type": "text", "text": "x" } })
        )
        .is_err());
        assert!(serde_json::from_value::<SessionUpdate>(json!({ "sessionUpdate": 3 })).is_err());
    }

    #[test]
    fn every_mapped_kind_word_matches_its_serialized_tag() {
        let chunk = ContentChunk {
            content: ContentBlock::Text {
                text: String::new(),
            },
            message_id: None,
            meta: None,
        };
        let updates = [
            SessionUpdate::UserMessageChunk(chunk.clone()),
            SessionUpdate::AgentMessageChunk(chunk.clone()),
            SessionUpdate::AgentThoughtChunk(chunk),
            SessionUpdate::ToolCall(ToolCall {
                tool_call_id: "t".to_owned(),
                title: "x".to_owned(),
                kind: ToolKind::Other,
                status: None,
                content: Vec::new(),
                raw_input: None,
                meta: None,
            }),
            SessionUpdate::ToolCallUpdate(ToolCallUpdate {
                tool_call_id: "t".to_owned(),
                title: None,
                kind: None,
                status: None,
                content: None,
                raw_input: None,
                meta: None,
            }),
            SessionUpdate::Plan(Plan {
                entries: Vec::new(),
            }),
            SessionUpdate::UsageUpdate(UsageUpdate {
                cost: Some(json!({ "amount": 0.5, "currency": "USD" })),
                meta: None,
            }),
        ];
        for update in updates {
            let written = serde_json::to_value(&update).unwrap();
            assert_eq!(written["sessionUpdate"], update.kind());
            assert_eq!(
                serde_json::from_value::<SessionUpdate>(written).unwrap(),
                update
            );
        }
    }

    #[test]
    fn vendor_meta_passes_through_raw() {
        let rate = json!({ "_claude/rateLimit": { "five_hour": { "utilization": 0.42 } } });
        let update: SessionUpdate = serde_json::from_value(
            json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2, "_meta": rate.clone() }),
        )
        .unwrap();
        assert_eq!(
            update,
            SessionUpdate::UsageUpdate(UsageUpdate {
                cost: None,
                meta: Some(rate)
            })
        );
        let quota = json!({ "quota": { "model_usage": { "m": 1 } } });
        let response: PromptResponse =
            serde_json::from_value(json!({ "stopReason": "end_turn", "_meta": quota.clone() }))
                .unwrap();
        assert_eq!(response.meta, Some(quota));
    }

    #[test]
    fn a_null_reopen_result_reads_as_none() {
        assert_eq!(
            serde_json::from_value::<Option<ReopenSessionResponse>>(Value::Null).unwrap(),
            None
        );
    }

    #[test]
    fn a_permission_answer_is_written_in_both_outcome_shapes() {
        let selected = RequestPermissionResponse {
            outcome: PermissionOutcome::Selected {
                option_id: "allow".to_owned(),
            },
        };
        assert_eq!(
            serde_json::to_value(&selected).unwrap(),
            json!({ "outcome": { "outcome": "selected", "optionId": "allow" } })
        );
        let cancelled = RequestPermissionResponse {
            outcome: PermissionOutcome::Cancelled,
        };
        assert_eq!(
            serde_json::to_value(&cancelled).unwrap(),
            json!({ "outcome": { "outcome": "cancelled" } })
        );
    }

    fn of<T: DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"))
    }

    fn marked_mcp() -> Value {
        json!([{ "type": "http", "name": MARKER, "url": MARKER, "headers": [{ "name": MARKER, "value": MARKER }] }])
    }

    fn marked_tool_update() -> Value {
        json!({
            "toolCallId": MARKER, "title": MARKER, "kind": "edit", "status": "failed",
            "content": [
                { "type": "content", "content": { "type": "text", "text": MARKER } },
                { "type": "diff", "path": MARKER, "oldText": MARKER, "newText": MARKER }
            ],
            "rawInput": { MARKER: MARKER }, "_meta": { MARKER: MARKER }
        })
    }

    debug_hides_peer_data! {
        debug_hides_initialize_request: of::<InitializeRequest>(json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": MARKER, "version": MARKER }
        }));
        debug_hides_implementation: of::<Implementation>(json!({ "name": MARKER, "version": MARKER }));
        debug_hides_session_capabilities: of::<SessionCapabilities>(json!({
            "resume": { MARKER: MARKER }, "systemPrompt": { "_meta": { MARKER: MARKER } }, "additionalDirectories": { MARKER: [MARKER] }
        }));
        debug_hides_agent_capabilities: of::<AgentCapabilities>(json!({
            "loadSession": true, "sessionCapabilities": { "resume": { MARKER: MARKER } }
        }));
        debug_hides_initialize_response: of::<InitializeResponse>(json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "mcpCapabilities": { "http": true },
                "sessionCapabilities": { "resume": { MARKER: MARKER }, "systemPrompt": { MARKER: MARKER }, "additionalDirectories": {} }
            },
            "agentInfo": { "name": MARKER, "version": MARKER },
            "_meta": { MARKER: MARKER }
        }));
        debug_hides_new_session_request: of::<NewSessionRequest>(json!({
            "cwd": MARKER, "mcpServers": marked_mcp(),
            "systemPrompt": { "mode": "append", "content": [{ "type": "text", "text": MARKER }] },
            "additionalDirectories": [MARKER], "_meta": { MARKER: MARKER }
        }));
        debug_hides_reopen_session_request: of::<ReopenSessionRequest>(json!({
            "sessionId": MARKER, "cwd": MARKER, "mcpServers": marked_mcp(),
            "systemPrompt": { "mode": "append", "content": [{ "type": "text", "text": MARKER }] },
            "additionalDirectories": [MARKER], "_meta": { MARKER: MARKER }
        }));
        debug_hides_mcp_server: of::<McpServer>(marked_mcp()[0].clone());
        debug_hides_http_header: HttpHeader { name: MARKER.to_owned(), value: MARKER.to_owned() };
        debug_hides_system_prompt: SystemPrompt::append(MARKER);
        debug_hides_new_session_response: of::<NewSessionResponse>(json!({
            "sessionId": MARKER, "configOptions": [{ "id": MARKER, "currentValue": MARKER }], "_meta": { MARKER: MARKER }
        }));
        debug_hides_reopen_session_response: of::<ReopenSessionResponse>(json!({
            "configOptions": [{ "id": MARKER, "currentValue": MARKER }], "_meta": { MARKER: MARKER }
        }));
        debug_hides_config_option: of::<ConfigOption>(json!({ "id": MARKER, "currentValue": MARKER }));
        debug_hides_set_config_option_request: of::<SetConfigOptionRequest>(json!({
            "sessionId": MARKER, "configId": MARKER, "value": MARKER
        }));
        debug_hides_set_config_option_response: of::<SetConfigOptionResponse>(json!({
            "configOptions": [{ "id": MARKER, "currentValue": MARKER }]
        }));
        debug_hides_prompt_request: PromptRequest::text(MARKER, MARKER);
        debug_hides_prompt_response: of::<PromptResponse>(json!({
            "stopReason": "end_turn", "usage": { MARKER: MARKER }, "_meta": { MARKER: MARKER }
        }));
        debug_hides_reported_usage: of::<ReportedUsage>(json!({ "inputTokens": MARKER, "note": MARKER }));
        debug_hides_cancel_notification: CancelNotification { session_id: MARKER.to_owned() };
        debug_hides_content_block: ContentBlock::Text { text: MARKER.to_owned() };
        debug_hides_session_notification: of::<SessionNotification>(json!({
            "sessionId": MARKER,
            "update": { "sessionUpdate": "agent_message_chunk", "messageId": MARKER, "content": { "type": "text", "text": MARKER } },
            "_meta": { MARKER: MARKER }
        }));
        debug_hides_an_unmapped_update_kind: of::<SessionUpdate>(json!({ "sessionUpdate": MARKER, "text": MARKER }));
        debug_hides_a_mapped_update: of::<SessionUpdate>(json!({
            "sessionUpdate": "tool_call", "toolCallId": MARKER, "title": MARKER, "rawInput": { MARKER: MARKER }
        }));
        debug_hides_content_chunk: of::<ContentChunk>(json!({
            "content": { "type": "text", "text": MARKER }, "messageId": MARKER, "_meta": { MARKER: MARKER }
        }));
        debug_hides_tool_call: of::<ToolCall>(marked_tool_update());
        debug_hides_tool_call_update: of::<ToolCallUpdate>(marked_tool_update());
        debug_hides_tool_call_content: of::<ToolCallContent>(json!({
            "type": "diff", "path": MARKER, "oldText": MARKER, "newText": MARKER
        }));
        debug_hides_plan: of::<Plan>(json!({ "entries": [{ "content": MARKER }] }));
        debug_hides_usage_update: of::<UsageUpdate>(json!({ "cost": { MARKER: MARKER }, "_meta": { MARKER: MARKER } }));
        debug_hides_permission_request: of::<RequestPermissionRequest>(json!({
            "sessionId": MARKER, "toolCall": marked_tool_update(),
            "options": [{ "optionId": MARKER, "name": MARKER, "kind": "allow_once" }], "_meta": { MARKER: MARKER }
        }));
        debug_hides_permission_option: of::<PermissionOption>(json!({ "optionId": MARKER, "name": MARKER, "kind": "reject_once" }));
        debug_hides_permission_response: RequestPermissionResponse {
            outcome: PermissionOutcome::Selected { option_id: MARKER.to_owned() },
        };
        debug_hides_permission_outcome: PermissionOutcome::Selected { option_id: MARKER.to_owned() };
    }
}
