//! # engram-dashboard-protocol — boundary contract (linchpin)
//!
//! The wire protocol between UI ↔ daemon (daemon-only single path — ADR-0029; ADR-0036 src-tauri relays as the single daemon client). Two
//!   segments carry these types:
//!   - frontend ↔ src-tauri (local IPC): Tauri invoke (commands) · events (broadcast) · Channel (output frames, raw bytes).
//!   - src-tauri(DaemonClient) ↔ daemon: 127.0.0.1 WS on the PC, iroh from a phone ([`PHONE_LINK_PROTOCOL`]).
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
//! u64 seq is pinned to `#[ts(type="number")]` (ts-rs default is `bigint`) for consistency with the frontend, which reads it as `number`, and
//!   safety within the JSON number limit (2^53).
//! The binary frame's seq is read with JS `DataView.getBigUint64`, so only the JSON path is number.

mod codec;
mod discovery;
mod domain;
pub mod handshake;
mod ids;
mod messages;
// ADR-0394: the peer state the app shows (the PC connection tab, the approval popup).
mod peer;
// ADR-0389 · ADR-0552: the ID of a PC or a phone and its text forms.
pub mod peer_id;
// ADR-0231: placeholder for the seq of an output event that could not be carried — the daemon sink and the shell relay share one set.
mod placeholder;
mod secret;
// ADR-0603: the plain terminals.
mod terminal;

pub use codec::{
    decode_frame, encode_structured_frame, encode_terminal_frame, peek_frame_header, CodecError,
    DecodedFrame, FrameHeader, FRAME_HEADER_LEN, FRAME_TAG_STRUCTURED_EVENT,
    FRAME_TAG_TERMINAL_BYTES,
};
pub use discovery::{token_file_name, DaemonInfo};
pub use domain::{
    AgentBackendKind, AgentFailureKind, AgentInfo, AgentOutputFormat, AgentProfile,
    AgentSpawnCommand, AgentStatus, Capabilities, ControlCaps, EnvelopeFormat, InputCaps,
    ModelCaps, OutputCaps, RestartPolicy, RestoreOutcome, RestoreReport, RuntimeAdapterEntry,
    RuntimeEntry, RuntimeRef, RuntimeSnapshot, RuntimeState, SessionCaps, SnapshotChunk,
    UsageLimitSnapshot, UsageScopedWindow, UsageStateDetail, UsageVendorState, UsageWindow,
};
pub use ids::{AgentId, OwnerToken, ProfileId, RequestId, TerminalId};
pub use messages::{
    AgentCommand, AgentEvent, CommandListEntry, DeliveredCopy, DropCause, KillHeldReason,
    OutputChunk, PtyFacts, PtySizeFrom, QueuedInputCancel, QueuedInputEvent, QueuedInputRow,
    RequestIdAt, SpawnDelivery, StructuredEvent, SubscribeAction, ToolCategory, ToolOutcome,
    TurnOutcome,
};
pub use peer::{
    PeerAgents, PeerAgentsPc, PeerState, PeerStateAgent, PeerStateChange, PeerStateDetail,
    PeerStateEndpointReason, PeerStateKnock, PeerStateNearby, PeerStateNetwork, PeerStatePc,
    PeerStatePhone, PeerStateRequest,
};
pub use placeholder::{placeholder_error_frame, PLACEHOLDER_ERROR_MESSAGE};
pub use secret::Secret;
pub use terminal::{ShellKind, TerminalInfo, TerminalState};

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
/// - v10: the multi-daemon branch (S37) bumped to v8 and v9 apart from the line above, so its two changes land here as one bump.
///   (a) The shell token left `daemon.json` for the owner-only per-account file ([`token_file_name`]) and the record gained the
///   owner account (ADR-0395). Discovery axis: a new shell reading an old daemon's record finds no token file — the bump makes it take
///   the version-mismatch path instead (the old record still parses: the new type ignores its `token`). The other direction is not
///   covered by the bump: an old shell's `DaemonInfo` requires `token` (no `#[serde(default)]`), so a new record does not parse for it
///   and it takes its "not ready yet" path until its discovery times out.
///   (b) The app's peer state (ADR-0394 — the PC list slot when this was bumped) — `AgentCommand::PeerSubscribe` + `AgentEvent::PeerStateUpdated`. Development axis:
///   a daemon built before them meets a rebuilt shell routinely, answers the subscribe with an uncorrelated `Error` the shell only
///   logs, and never broadcasts — the slot would stay silently stale after its one `peer.list` read on mount. The bump sends that pair
///   down the version-mismatch path instead. Not a reason: the additive question fields of `PeerStateRequest` and the directory fields of `PeerStatePc` (`#[serde(default)]`).
///   Pulled in: the pre-S38 Korean placeholder marker the frontend still accepted (`LEGACY_PLACEHOLDER_ERROR_MESSAGE`) is gone — a
///   daemon old enough to send it is refused by this version (ADR-0383 consequence).
///
/// - v11: the PC connection settings (ADR-0463) — [`PeerStateNetwork`] drops `mdns` (required, so an older shell cannot read a new
///   daemon's peer state at all) and gains the switch and the method flags (`enabled` · `lan` · `relay_on` · `direct` · `lookup_on`),
///   whose `#[serde(default)]` false would show an older daemon's running endpoint as switched off — silent malfunction both ways.
///   Not a reason: the additive fields `PeerState::name` · `nearby`, `PeerStatePc::last_connected_ms`, `PeerStateKnock::name`,
///   `PeerStateRequest::popup` (an older daemon's rows read as no popup — its requests are still listed). `PeerState::accept_new` and
///   the request kinds `acceptNew` · `incoming` came in v11 and were removed again before any `v*` tag (ADR-0506) — not a reason: the
///   field was `#[serde(default)]` and an unknown field is dropped, and kinds are words, not enums.
///
/// - v12: launch notices recorded by who saw them (ADR-0491) — `AgentCommand::SpawnByCwd.deliver_notices` becomes the mode
///   `delivery` ([`SpawnDelivery`]), `Spawn` answers `Spawned` instead of `Ack`, `Spawned` gains `notice_token` · `notices_changed`,
///   and the agent catalog gains `agent.noticesShown`. Silent both ways: an old daemon answers `Spawn` with `Ack`, sends no token
///   and does not know the acknowledgement, so the screen shows nothing; a new daemon behind an old shell never hears an
///   acknowledgement, so it shows the set on every launch.
///
/// - v13: a changed empty launch-notice set is recorded by the daemon at once and carries no `notice_token` (ADR-0503 d2). Silent
///   with a v12 daemon: it still hands out a token for that set, which the new screen no longer sends back, so the empty set is
///   never recorded and X → none → X does not show X again. No reader of v12 is kept (ADR-0398 — v12 never shipped).
///
/// - v14: `preset.save` keeps the entries it cannot model and takes each list as optional (ADR-0523), and the editor no longer asks
///   before a save. Silent with a v13 daemon: it needs all four item lists, so a save that sends all four drops such an entry there with
///   nothing loud, the confirm that used to warn being gone. (A save that omits a list is refused loudly by a v13 daemon.)
///
/// - v15: the agent harness plugin branch (S52) bumped to v10–v13 apart from the lines above, so its four changes land here as one
///   bump (no reader of its v10–v13 is kept — none shipped, ADR-0398).
///   (a) Harness ids (ADR-0441) — [`AgentSpawnCommand`] became `Harness { harness, mode, extra_args }` | `Program`, carried as
///   `launch` by `SpawnByCwd` · `CreateProfile` and as the profile wire's `command`; `AgentEvent::HarnessesChanged` was added.
///   Old peers cannot decode the new launch shape (the whole profile list) nor send the old one.
///   (b) `AgentEvent::RuntimeChanged` (ADR-0469) — a new broadcast carrying the plugin runtime store's snapshot. Same axis as
///   v9: old daemon + new shell never hears it, and a view waiting for the runtime stays stale with nothing loud.
///   (c) [`StructuredEvent::ToolOutput`] (ADR-0475 decision 10) — a tool call's output for the ACP chat bridge. Old shell + new
///   daemon: the accumulator draws an unknown-event marker and the tool OUT body never shows.
///   (d) The preparing launch (ADR-0475) — [`AgentStatus::Preparing`] on the agent list, [`RestoreOutcome::Preparing`],
///   [`AgentFailureKind::RuntimeFailed`] and the profile's `last_failure_reason`. Old shell + new daemon: a list carrying
///   a preparing row fails to decode as a whole, so every agent vanishes from the tree.
///
/// - v16: the other PCs' agents (ADR-0550) — `AgentCommand::PeerSubscribe.agents` + [`AgentEvent::PeerAgentsUpdated`]. Same axis as v9:
///   an old daemon drops the unknown field and never sends the rows, and the new agent tree then shows every other PC as one without
///   agents, with nothing loud. (New daemon + old shell: the field is absent = false, no rows
///   are sent and the old tree shows what it always did — not a reason.)
///
/// - v17: a stop that leaves a working agent alone (ADR-0576) — `AgentCommand::Kill` gains `unless_working` · `epoch`, answered by
///   [`AgentEvent::KillHeld`]. An old daemon drops the unknown fields: it stops a working agent, or another incarnation than the one asked
///   for, without a question and answers `Ack`. (New daemon + old shell: neither field comes, so it stops as before — not a reason.)
///
/// - v18: why the PC connection page is blocked (ADR-0586) — `PeerStateRequest::put_off` is a word, not a bool, and `waits_for_ready` ·
///   `PeerState::retrying` are always there: a peer of the other version cannot read the peer state at all. No reader of the old shape is kept
///   (ADR-0398 — the peer state never shipped in a `v*` tag).
///
/// - v19: plain terminals (ADR-0603) — the commands `OpenTerminal` · `ShowTerminal` · `StartTerminal` · `CloseTerminal` · `TerminalsBusy` · `ListTerminals`, their
///   answers, and the broadcast [`AgentEvent::TerminalListUpdated`]. Command axis like v3 · v6: an old daemon answers an uncorrelated `Error`
///   and the request hangs. Event axis like v9: it never sends the list, so a terminal's slot would wait for good with nothing loud.
///   In the same version a daemon refuses [`AgentSpawnCommand::Program`] in `SpawnByCwd` · `CreateProfile` — loud, not a reason.
///
/// Measured against this criterion and **not bumped**: [`StructuredEvent::TurnEnd`] — the analysis lives in that variant's doc.
/// [`AgentCommand::SetUiLanguage`] — fire-and-forget, so nothing waits on it: an old daemon cannot decode it and answers an uncorrelated
/// `Error` the shell only logs, and an old daemon has no dialogs for the language to reach; a new daemon behind an old shell is never told
/// and shows its dialogs in English, the documented default.
/// The question fields of [`PeerStateRequest`] (its put-off mark is v18's), and `route` · `address_in_use` of [`PeerStatePc`] (ADR-0549) — every
/// one is absent-tolerant and says less, never something else: a new page behind an old daemon shows the old lines and no route; an old
/// page behind a new daemon drops the unknown keys. `presentation` goes back
/// with an answer only when the row had one, so an old daemon never gets the argument; without it the answer counts as before. The switch turning
/// Local network on (ADR-0548 decision 5) is decided and reported by the daemon — either page shows the methods that daemon has on.
/// Phones (ADR-0552) — `PeerState::phone_access` · `phones` and `PeerStateKnock::kind`, and the `phone.*` bus commands: a new page behind
/// an old daemon reads "access off, no phones", which is so there; an old page behind a new daemon drops the keys. Its one wrong reading is
/// loud enough: a phone asking to connect shows there as a PC, and adding it as one gives it no more than mail.
pub const PROTOCOL_VERSION: u32 = 19;

/// The name of the protocol a phone speaks to a daemon over iroh: the messages of this crate, one JSON message per text frame, as the
/// PC app sends them (ADR-0552, the name ADR-0388 reserved). The other protocol of the same endpoint, between PCs, is the daemon's own.
pub const PHONE_LINK_PROTOCOL: &[u8] = b"engram/shell/1";

/// Engram's own mDNS service: a PC announces itself on the same network under it, and phones and other PCs look there for its addresses. Both ends must use it.
// ADR-0465
pub const LAN_SERVICE: &str = "engram-peer";

/// The byte cap of one message on a phone's link, both directions — the cap of the PC app's link, so nothing passes on one and not on the
/// other. Both ends must use it.
pub const PHONE_LINK_MAX_MESSAGE_BYTES: usize = 16 << 20;
