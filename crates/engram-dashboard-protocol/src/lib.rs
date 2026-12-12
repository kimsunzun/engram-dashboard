//! # engram-dashboard-protocol — boundary contract (linchpin)
//!
//! The wire protocol between UI ↔ daemon (daemon-only single path — ADR-0029; ADR-0036 src-tauri relays as the single daemon client). Two
//!   segments carry these types:
//!   - frontend ↔ src-tauri (local IPC): Tauri invoke (commands) · events (broadcast) · Channel (output frames, raw bytes).
//!   - src-tauri(DaemonClient) ↔ daemon: 127.0.0.1 WS.
//!
//! ## Design (daemon-design.md)
//! - §1-1 single WS connection·single receive loop (no lane split).
//! - §1-2 **output hot path = custom fixed-header binary frame** (`codec`), control = JSON.
//!
//! ## No Tauri imports, no domain logic (pure types·serde·codec only); no workspace crate dependencies (ADR-0272 「Impact」; gate = `ci.yml`
//!   step `protocol gate 1`).
//!
//! ## ★ Name collision note
//! This crate's [`AgentCommand`] = **client→daemon request envelope** (design §3). The agent crate's `profile.rs::AgentCommand` = **spawn
//!   kind** (Claude/Shell/Codex);
//! its wire mirror is [`AgentSpawnCommand`].
//!
//! ## TS mapping of seq
//! u64 seq is pinned to `#[ts(type="number")]` (ts-rs default is `bigint`) for consistency with the frontend (`PtyEvent.seq: number`) and
//!   safety within the JSON number limit (2^53).
//! The binary frame's seq is read with JS `DataView.getBigUint64`, so only the JSON path is number.

mod codec;
mod discovery;
mod domain;
pub mod handshake;
mod ids;
mod messages;
// ADR-0231: placeholder for the seq of an output event that could not be carried — the daemon sink and the shell relay share one set.
mod placeholder;
mod secret;

pub use codec::{
    decode_frame, encode_structured_frame, encode_terminal_frame, peek_frame_header, CodecError,
    DecodedFrame, FrameHeader, FRAME_HEADER_LEN, FRAME_TAG_STRUCTURED_EVENT,
    FRAME_TAG_TERMINAL_BYTES,
};
pub use discovery::DaemonInfo;
pub use domain::{
    AgentBackendKind, AgentFailureKind, AgentInfo, AgentOutputFormat, AgentProfile,
    AgentSpawnCommand, AgentStatus, Capabilities, ControlCaps, EnvelopeFormat, InputCaps,
    ModelCaps, OutputCaps, RestartPolicy, RestoreOutcome, RestoreReport, RuntimeAdapterEntry,
    RuntimeEntry, RuntimeRef, RuntimeSnapshot, RuntimeState, SessionCaps, SnapshotChunk,
    UsageLimitSnapshot, UsageScopedWindow, UsageStateDetail, UsageVendorState, UsageWindow,
};
pub use ids::{AgentId, OwnerToken, ProfileId, RequestId};
pub use messages::{
    AgentCommand, AgentEvent, CommandListEntry, DeliveredCopy, DropCause, OutputChunk,
    QueuedInputCancel, QueuedInputEvent, QueuedInputRow, StructuredEvent, SubscribeAction,
    ToolCategory, ToolOutcome, TurnOutcome,
};
pub use placeholder::{placeholder_error_frame, PLACEHOLDER_ERROR_MESSAGE};
pub use secret::Secret;

/// +1 only on breaking changes (field meaning change·removal). Carried in `daemon.json`, the Auth frame and `Hello`; enforced as below.
///
/// ★Bump criterion = silent malfunction★, not shape. Adding a command or spawn-kind variant is **non-tolerant additive**: an old daemon cannot decode the unknown
/// externally-tagged key / `kind`, and the failure is the whole response or an uncorrelated `Error{request_id: None}` the shell cannot match (it then waits forever).
/// The daemon outlives shell rebuilds, so old-daemon + new-shell arises routinely in development. The bump is enforced by auth's version check (daemon `link/auth.rs`)
/// + discovery's `check_acceptable` (shell `discovery`), which **refuse/restart instead of reusing** a mismatched daemon; measured by the shell `discovery` test
/// `version_mismatch_live_daemon_errors_without_spawn`.
///
/// - v2: ListAgents/ListProfiles replies became dedicated (AgentList/ProfileList) with request_id; request_id added to Snapshot and to the ListAgents/ListProfiles commands.
///   An old v1 daemon answers only the old shape, so a new client could wait forever.
/// - v3: `AgentCommand::SetEnvelopeFormat` (ADR-0096) — non-tolerant additive; the Ack would never come.
/// - v4: codex wiring — [`AgentSpawnCommand::Codex`] variant + `backend` ([`AgentBackendKind`]) in `SpawnByCwd`·`CreateProfile`. A variant add under `#[serde(tag = "kind")]`
///   is a deserialization failure, so "a `#[serde(default)]` field in an existing variant keeps the version" does not apply. New daemon + old shell: one codex profile fails
///   `AgentProfile.command` decoding of `ProfileList` — the **whole registry** is lost. Old daemon + new shell: `backend` is discarded and claude·StreamJson launches
///   behind a node labeled codex (why [`AgentBackendKind`] has no default).
/// - v5: `output_format` in [`AgentSpawnCommand::Codex`], carried by `CreateProfile.output_format` in the codex branch. Both sides `#[serde(default)]`, yet it bumps under the
///   criterion: old daemon + new shell launches `Terminal` instead of codex JSON with nothing loud. (New daemon + old shell only shows less — silent but harmless; not a reason.)
/// - v6: queued input — `AgentCommand::ListQueuedInputs`·`CancelQueuedInput` + replies `AgentEvent::QueuedInputs`·`QueuedInputCancelReply` (ADR-0231). Command axis: an old daemon
///   answers `Error{request_id: None}` and the new shell's request hangs until its reply cap. Not a reason: [`StructuredEvent::QueuedInput`] (daemon→shell only) and `stopped_after_error`.
/// - v7: usage limit slot (TRD S21 usage-limit-slot §1-6) — `AgentCommand::UsageSubscribe` (replaces the whole subscription set, no answer)·`RefreshUsageLimits` (answer = `Ack`)
///   + `AgentEvent::UsageLimitsUpdated`. Command axis: an old daemon's uncorrelated parse-failure `Error` leaves a subscribe failure invisible and ⟳ hanging.
///   Not a reason: the snapshot shape (`UsageLimitSnapshot`'s `revision` · `detail`) and `subscribed`.
///
/// - v8: the old preset (working-folder bookmark) wire is removed — commands `ListPresets` · `CreatePreset` · `DeletePreset` ·
///   `RenamePreset` and events `PresetList` · `PresetListUpdated` (TRD S25-preset-library §5-2 1). Command axis, non-tolerant like v3 · v6:
///   old shell + new daemon = the daemon cannot decode the preset command and answers `Error{request_id: None}`, so the shell's request
///   hangs until its reply cap.
///   v8 also widens the activation replies (TRD S25-preset-library §5-2 16) — `AgentEvent::Error.launch_blocked`
///   (the structured launch block) and `AgentEvent::Spawned.notices` (the launch notices). Both are optional fields:
///   absent = the old bytes, and an old reader drops the unknown key. The other direction (an earlier v8 daemon, a new
///   shell) is also safe: that daemon ran Noop launch kits, which neither block nor notify, so absent is the truth.
///   v8 also gains `AgentCommand::SpawnByCwd.deliver_notices` and `AgentEvent::Error.created_agent_id` (TRD S25 step 20,
///   ADR-0348) — optional both ways: absent = `false` / `None` = the old bytes, and an old peer drops the unknown key (an
///   earlier v8 daemon answers withheld, which only shows the set again; an old shell still has the asleep agent named in
///   the message text).
///
/// - v9: `AgentEvent::LibraryChanged` (ADR-0426) — a new broadcast. Old daemon + new shell is the silent malfunction: a view
///   that re-asks on the signal never hears it and stays stale with nothing loud.
///
/// - v10: harness ids (ADR-0441) — [`AgentSpawnCommand`] became `Harness { harness, mode, extra_args }` | `Program`, carried as
///   `launch` by `SpawnByCwd` · `CreateProfile` and as the profile wire's `command`; `AgentEvent::HarnessesChanged` was added.
///   Old peers cannot decode the new launch shape (the whole profile list) nor send the old one.
///
/// - v11: `AgentEvent::RuntimeChanged` (ADR-0469) — a new broadcast carrying the plugin runtime store's snapshot. Same axis as
///   v9: old daemon + new shell never hears it, and a view waiting for the runtime stays stale with nothing loud.
///
/// - v12: [`StructuredEvent::ToolOutput`] (ADR-0475 decision 10) — a tool call's output for the ACP chat bridge. Old shell + new
///   daemon: the accumulator draws an unknown-event marker and the tool OUT body never shows.
///
/// - v13: the preparing launch (ADR-0475) — [`AgentStatus::Preparing`] on the agent list, [`RestoreOutcome::Preparing`],
///   [`AgentFailureKind::RuntimeFailed`] and the profile's `last_failure_reason`. Old shell + new daemon: a list carrying
///   a preparing row fails to decode as a whole, so every agent vanishes from the tree.
///
/// Measured against this criterion and **not bumped**: [`StructuredEvent::TurnEnd`] — the analysis lives in that variant's doc.
pub const PROTOCOL_VERSION: u32 = 13;
