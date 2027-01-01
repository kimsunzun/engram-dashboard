//! wire messages — client→daemon [`AgentCommand`], daemon→client [`AgentEvent`].
//! Both are externally-tagged JSON (serde default).
//! ★A wire change here is not caught on the webview side★: the generated `bindings/` (gate: `ci.yml` "ts-rs bindings are in sync") are imported
//!   only for `StructuredEvent`, queued-input and usage types; most control shapes are hand-written in `src/api/types.ts`, `agentClient.ts`,
//!   `wsFrame.ts` — update those by hand.

use serde_json::value::RawValue;
use ts_rs::TS;

use crate::domain::{
    AgentBackendKind, AgentInfo, AgentProfile, AgentSpawnCommand, AgentStatus, Capabilities,
    EnvelopeFormat, RestoreReport, RuntimeSnapshot, SnapshotChunk, UsageLimitSnapshot,
};
use crate::ids::{AgentId, OwnerToken, ProfileId, RequestId, TerminalId};
use crate::peer::{PeerAgents, PeerState};
use crate::terminal::{ShellKind, TerminalInfo};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
// ★There is no `Auth` variant here (ADR-0129 0-4)★: the first-frame auth frame is the separate type `handshake::AuthFrame` — token auth
//   decides whether the socket lives, so the
//   network layer must decode it without knowing this enum (ADR-0129 decision 1). Shape and canonical golden: that module. ★Do not put it
//   back here★: two definitions silently
//   diverge (hence `bindings/AgentCommand.ts` has no `Auth`).
//
// ★Name collision★ — agent `profile::AgentLaunch` is what a profile launches; its wire mirror is `AgentSpawnCommand`, not this enum.
// ★★Call contract of the activation set (`Spawn`·`SpawnByCwd`·`SpawnProfile`) — what the client must keep★★
//   The daemon **takes these three off** that connection's arrival-order lane and runs them **as separate tasks** (activation waits for
//   its outcome, so keeping it in the lane
//   would delay every other command of that connection — daemon `connection_core::dispatch_order`). The price:
//   ① **Send nothing addressed to that agent id before receiving the activation's answer (`Spawned`/`Error`).** `WriteStdin(X)` right
//   after `SpawnProfile(X)` on the same socket
//      runs first and fails with "agent not found". The answer carries the request's `request_id`, so the client can correlate.
//   ② **Do not send the activation of the same id again before the answer.** Both requests enter the daemon's check/register window
//   together (it pre-existed;
//      `SpawnReservation` narrows but does not close it — what changed is that a single connection alone can now reach it).
//   ★The frontend already follows this★ — `src/api/protocolClient.ts` holds the activation Promise in a `request_id` correlation table and
//   uses the returned `agent.id` after `await`.
//   ★Do not revert to ordering★: queuing commands for the same id behind its activation turns that wait into a stall of the whole
//   connection (activation typically 2 s · at most agent `LINK_RESOLUTION_BACKSTOP`).
pub enum AgentCommand {
    /// Activate by profile id. ★Contract of waiting for the answer = 「the call contract of the activation set」 at the head of this enum★.
    Spawn {
        #[ts(type = "string")]
        profile_id: ProfileId,
        request_id: RequestId,
    },
    /// Stops the agent. The answer is [`AgentEvent::Ack`] once it is stopped, or [`AgentEvent::KillHeld`] when one of the two conditions left it
    /// alone. A sender that gives neither (the shell's own `agent_kill`, a program) stops whatever stands for the agent and never gets the second.
    // ADR-0576
    Kill {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
        /// Leave an agent that works alone: its turn runs, or an input waits to be sent and the queue is not stopped by an error, or it is a
        /// terminal agent whose output says it works. Absent = `false`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        unless_working: bool,
        /// Stop this incarnation only (the `epoch` of a [`AgentEvent::KillHeld`]) — another one, or a pending launch, is left alone; with no
        /// agent there any more the answer is `Ack`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        epoch: Option<u32>,
    },
    /// Interrupts only the in-progress work. The process survives. Terminal mode (PTY) is refused — the terminal receives keys directly (ADR-0245).
    Interrupt {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
    },
    /// `agent_id` carries a plain terminal's id too, here and in `Resize`, `Subscribe`, `Unsubscribe` and `GetSnapshot` (ADR-0603).
    WriteStdin {
        #[ts(type = "string")]
        agent_id: AgentId,
        #[serde(with = "serde_bytes")]
        #[ts(type = "number[]")]
        data: Vec<u8>,
        request_id: RequestId,
    },
    /// viewport_id = which view among the multi-views made the request (for the ControlLease decision).
    Resize {
        #[ts(type = "string")]
        agent_id: AgentId,
        cols: u16,
        rows: u16,
        viewport_id: Option<String>,
    },
    /// Reconnect resume with epoch/after_seq (design §1-3).
    /// Both None = a new subscription that wants to receive from the start (from the oldest).
    Subscribe {
        #[ts(type = "string")]
        agent_id: AgentId,
        epoch: Option<u32>,
        #[ts(type = "number | null")]
        after_seq: Option<u64>,
    },
    Unsubscribe {
        #[ts(type = "string")]
        agent_id: AgentId,
    },
    /// Input lease acquire request (prevents input collisions between multiple viewers, Zellij explicit lease model). If the lease is empty,
    /// this connection takes the input right. If another connection already holds it, Error. §5: the LLM also takes the right with this command.
    AcquireInput {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
    },
    /// Only the holder can release it (Error if not the holder). After release anyone can acquire again.
    ReleaseInput {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
    },
    /// Query the whole agent list (the daemon also auto-pushes right after connecting, but explicit queries are allowed too).
    /// The response is [`AgentEvent::AgentList`] with request_id attached (dedicated reply).
    ListAgents { request_id: RequestId },
    /// Daemon shutdown. force=true shuts down even with active agents, kill_agents=true cleans them up together. Only the shell's stop flight sends it (tray Stop · Quit); the shell refuses it from a webview (ADR-0451).
    StopDaemon {
        force: bool,
        kill_agents: bool,
        request_id: RequestId,
    },

    // ── Profile CRUD + ad-hoc spawn (phase4 step 1) ───────────────────────────────────
    /// ad-hoc spawn with only cwd and what to launch — no profile made in advance by the caller is needed. It creates a profile on
    /// the spot (auto_restore=false on creation) and does a Fresh spawn, and the spawn path registers · persists that profile in the
    /// registry.
    ///
    /// `launch` is `#[serde(default)]` so a packet without it decodes; **the handler refuses its absence** (`MISSING_HARNESS`) —
    /// the decision not to have a silent default harness (user decision 2026-09-07). A harness `mode` left out = the harness's
    /// default. An id the daemon does not accept now is refused with the unknown-harness wording before anything is created.
    ///
    /// ★Contract of waiting for the answer = 「the call contract of the activation set」 at the head of this enum★.
    // ADR-0441
    SpawnByCwd {
        cwd: String,
        #[serde(default)]
        launch: Option<AgentSpawnCommand>,
        request_id: RequestId,
        /// Who records the reply's `notices` as shown for the new agent ([`SpawnDelivery`]). Absent = withheld.
        // ADR-0348 · ADR-0491
        #[serde(default, skip_serializing_if = "SpawnDelivery::is_withheld")]
        #[ts(as = "Option<SpawnDelivery>", optional)]
        delivery: SpawnDelivery,
    },

    /// The response is [`AgentEvent::ProfileList`] with request_id attached (dedicated reply).
    ListProfiles { request_id: RequestId },

    /// Create a profile (does not spawn — register · persist only). ※No credentials in env (persisted in plain text).
    /// `launch` absent = error (the same contract as sibling `SpawnByCwd.launch`); a harness `mode` left out = `Terminal` (this
    /// packet's default since before harness ids). An id the daemon does not accept now is refused with the unknown-harness wording
    /// and nothing is stored.
    // ADR-0441
    CreateProfile {
        name: String,
        cwd: String,
        env: Vec<(String, String)>,
        auto_restore: bool,
        #[serde(default)]
        launch: Option<AgentSpawnCommand>,
        request_id: RequestId,
    },

    DeleteProfile {
        #[ts(type = "string")]
        profile_id: ProfileId,
        request_id: RequestId,
    },

    /// resume=true resumes the existing session (claude `--resume`).
    ///
    /// ★Contract of waiting for the answer = 「the call contract of the activation set」 at the head of this enum★.
    SpawnProfile {
        #[ts(type = "string")]
        profile_id: ProfileId,
        resume: bool,
        request_id: RequestId,
    },

    SetProfileAutoRestore {
        #[ts(type = "string")]
        profile_id: ProfileId,
        auto_restore: bool,
        request_id: RequestId,
    },

    /// Set/clear the profile display name override (ADR-0061 enrichment — tree rename). `name=Some` → store override,
    /// `None` → clear (back to the cwd basename derivation). ★Normalization is the responsibility of the daemon's store gate (`AgentManager::try_rename_agent`)★
    /// — trimming both ends and deciding "only whitespace left means no override" are finished there **before** the name-uniqueness
    /// decision. So even if `" bob "` arrives as is, it is settled as a `bob` request, and the gate handles resubmission of the same request idempotently
    /// (no suffix number consumed). The frontend may trim before sending, but that is UX convenience, not the contract.
    /// Error for an unknown id (same shape as SetProfileAutoRestore). After success, [`AgentEvent::ProfileListUpdated`]
    /// broadcast (no optimistic update — every window synced).
    RenameProfile {
        #[ts(type = "string")]
        profile_id: ProfileId,
        #[ts(type = "string | null")]
        name: Option<String>,
        request_id: RequestId,
    },

    /// Set/clear the tree parent (ADR-0072 hierarchy reparent). `parent_id=Some(pid)` → child becomes a child of pid
    /// (one level of nesting), `None` → promoted to root. Validation (self-parent·nonexistent parent·one-level cap·no two levels) is done by the daemon
    /// in one critical section with `ProfileRegistry::try_reparent` — Error on violation, Ack +
    /// [`AgentEvent::ProfileListUpdated`] broadcast on success (same shape as RenameProfile — every window synced, no optimistic update).
    /// Per §5, the LLM/user builds the tree with the same command (human dragging is an auxiliary input).
    ReparentProfile {
        #[ts(type = "string")]
        child_id: ProfileId,
        #[ts(type = "string | null")]
        parent_id: Option<ProfileId>,
        request_id: RequestId,
    },

    /// The response is [`AgentEvent::Snapshot`].
    /// (A one-time query separate from Subscribe replay.)
    GetSnapshot {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
    },

    /// Global envelope format switch (ADR-0096) — switches the A→B message envelope to colon/xml. The daemon holds **one global
    /// state**, and every later `wrap_message` assembly reads that value (ADR-0086 single wrap point
    /// invariant kept — the state is only an input, assembly is still in one place). ★Steering surface only★: this command arrives only via the path where the src-tauri Tauri
    /// command `set_envelope_format` forwards it to the daemon — it is not exposed on the worker MCP channel
    /// (a managed agent must not change the team-wide format, ADR-0096 decision 3 · ADR-0094 least privilege).
    /// No persistence (reset on daemon restart — backlog).
    SetEnvelopeFormat {
        format: EnvelopeFormat,
        request_id: RequestId,
    },

    // ── Command bus registration wire (ADR-0155/0156 · TRD §3-7) ───────────────────────────────
    // The daemon dispatch reflects these three into the owner registry and answers with [`AgentEvent::CommandList`]
    //   (`connection_core.rs`). The senders are the shell: the full
    //   `RegisterCommands` per connection (`daemon_client/connection.rs`), `UpdateCommands` when the webview screen list changes
    //   (`commands/view_bus.rs`).
    //
    // ★Do not put `#[serde(default)]` on `request_id`★ — [`RequestId::default`] **mints a new v4** (`ids.rs`), so a packet missing the
    //   field would get a **correlation key that pairs
    //   with nothing** instead of refusal, and the reply would never attach (the tool crate's same-named type has no `Default` — see its
    //   `envelope.rs`).
    /// The owner puts its full set of declarations **at the moment it attaches**, in one shot (TRD §3-7 clause 1). No round trip per name;
    /// the full set is resent on every reconnect.
    ///
    /// ★Do not expect a handover through `owner` — this field is **an advertisement**★: the daemon derives the registry owner from **the connection the packet
    /// came on** and does not use this field (the contract that identity is the connection, not the envelope — TRD §4-⑧).
    /// So even if the sender prepares a fixed `owner` string, nothing is taken over through that value.
    /// The handover happens **last-wins per name** — when the new reconnected connection puts the same name again,
    /// that name's owner moves to the new connection (TRD §3-7 clauses 1·4). A phone's frame is acknowledged and registers nothing (ADR-0553).
    ///
    /// ★`decls` is a raw JSON field (ADR-0272 decision 3)★ — the bytes are the command bus tool crate's registration item list
    /// (an array of `CommandDecl` — shape in the TS field below) serialized as is, and this crate does not know that structure. The whole
    /// list is one field — the registry accepts or bounces the packet as a whole, so there is nothing to split per item. Wrapping is at the shell edge,
    /// unwrapping at the daemon edge (putting the agent-reference field `agent_args` into the registry is part of that unwrapping too — ADR-0308).
    /// Like the envelope field of [`AgentCommand::Command`], **a list with the wrong shape still decodes as a packet** — handling that branch is
    /// the edge's job (ADR-0272 decision 6). The correlation key (`request_id`) is outside the field, so it is read even if the list is broken.
    /// ★The compiler does not check the TS field★ — the guard that compares it with the tool crate's item shape is at the shell edge that wraps the field
    /// (`daemon_client::protocol_state`'s `command_decl_hand_written_ts_matches_rust_shape`).
    ///
    /// An item's `help` is **an opaque string** — it is a violation if the receiver (daemon) parses · validates it or branches on its content
    /// (TRD §3-7 hard constraint). That field being `String` in the tool crate is itself that gate.
    /// `catalog_version` is the sending crate's generation number and is **for diagnostics** — the receiver is wrong if it compares it with its own number
    /// and refuses (TRD §4-①).
    RegisterCommands {
        #[ts(type = "string")]
        owner: OwnerToken,
        #[ts(
            type = "Array<{ name: string, help: string, agent_args?: Array<string>, deadline?: \"Ordinary\" | \"Launch\" }>"
        )]
        decls: Box<RawValue>,
        catalog_version: u32,
        request_id: RequestId,
    },

    /// The **diff** while attached — a late-starting feature adds names and a feature turned off removes names
    /// (TRD §3-7 clause 3). The full resend is only [`AgentCommand::RegisterCommands`].
    ///
    /// `added` is the same raw field as `decls` of [`AgentCommand::RegisterCommands`] (ADR-0272 decision 3).
    /// It is intentional that `removed` carries only names — no shape is needed when removing. A removed name is **erased along with its spot**
    /// from the registry (ADR-0150 decision 3) and from then on answers with `UNKNOWN_COMMAND` — if it were left as a trace, an attached owner
    /// could keep changing names and fill its own share cap permanently.
    UpdateCommands {
        #[ts(type = "string")]
        owner: OwnerToken,
        #[ts(
            type = "Array<{ name: string, help: string, agent_args?: Array<string>, deadline?: \"Ordinary\" | \"Launch\" }>"
        )]
        added: Box<RawValue>,
        removed: Vec<String>,
        request_id: RequestId,
    },

    /// Query the whole registry. The response is [`AgentEvent::CommandList`] with request_id attached (dedicated reply).
    ListCommands { request_id: RequestId },

    /// A **command request** this client issues — the answer comes as [`AgentEvent::CommandReply`] (ADR-0155 decision 3).
    ///
    /// ★The mirror image of [`AgentEvent::CommandRequest`], and the envelope field is **the same**★ — the same vocabulary flows in two directions
    /// and **which connection it was written to is the direction** (TRD §3-2). So there is no direction field and no per-direction envelope.
    ///
    /// ★`envelope` is a raw JSON field (ADR-0272 decision 3)★ — the bytes are the command bus tool crate's envelope
    /// (`CommandEnvelope` — shape in the TS field below) serialized as is, and this crate does not know that structure. Unwrapping it into an envelope
    /// is the shell · daemon edge. When decoding the packet, the only thing checked in this field is 「is it valid JSON」, so **an envelope with the wrong shape
    /// still decodes as a packet** — handling that branch is the edge's job (ADR-0272 decision 6).
    ///
    /// ★The correlation key is inside the envelope, so this variant has no `request_id` field★ — it looks different from its siblings, but it is a pending-match
    /// target: the shell's pairing (`daemon_client::protocol_state`'s `command_request_id`) unwraps the envelope and reads the number
    /// (ADR-0272 decision 4). Its pair is the `CommandReply` branch of `event_reply_request_id` in the same module — **if only one of the two
    /// is `Some`, the round trip does not close.**
    ///
    /// The envelope's `owner` is the **destination** token, not the sender — the final targeting is done by the daemon with its own registry
    /// (ADR-0154). The envelope's `args` are passed through without the daemon interpreting them (ADR-0081 「keep the daemon opaque」) — except that fields the owner
    /// marked as agent references at registration are rewritten to ids by the daemon before relaying (ADR-0308).
    Command {
        #[ts(
            type = "{ name: string, request_id: string, owner: string, proto_ver: number, args: unknown }"
        )]
        envelope: Box<RawValue>,
    },

    /// The **outcome** of a command the daemon delivered ([`AgentEvent::CommandRequest`]).
    ///
    /// ★This is a reply, not a request★ — so it has no `request_id` field of its own, and the correlation key is inside `reply`
    /// (the very key the envelope received — not minted anew per hop, ADR-0081 「preserve request_id round trip」).
    /// The shell's pairing (`daemon_client::protocol_state`'s `command_request_id`) giving `None` to this variant
    /// is the expression of that fact: putting it into pending matching would leave nothing to wake, so it would stay pending forever.
    /// ★It pairs with the absence of a direction field★ — the same envelope vocabulary flows in two directions, and which connection it was written to is the direction
    /// (TRD §3-2 · tool crate `CommandEnvelope::owner` comment).
    ///
    /// ★`reply` is a raw JSON field (ADR-0272 decision 3)★ — the bytes are the command bus tool crate's reply (`CommandReply` —
    /// shape in the TS field below) serialized as is, and this crate does not know that structure. Unwrapping it into a reply is the shell · daemon
    /// edge. Like the envelope field of [`AgentCommand::Command`], **a reply with the wrong shape still decodes as a packet** — handling that branch
    /// is the edge's job (ADR-0272 decision 6).
    ///
    /// ★The TS field records **what the edge accepts when it unwraps a reply** — recording only what it emits would be false★: all three error
    /// fields allow omission · `null` (`CommandError`'s `RawError` is three `Option<String>`) and fields outside the contract
    /// pass through as is (`#[serde(flatten)] extra` — `deny_unknown_fields` is not attached because it breaks additive evolution). Writing them as required
    /// strings would make **valid input inexpressible in TS.** That tolerance is real in the sending-back direction too —
    /// when a relay hop reserializes the raw text it received, it goes out with some of the three fields missing (its `Serialize` impl). The test measuring that tolerance
    /// is at the daemon edge that unwraps the reply (`connection_core`'s
    /// `the_outcome_slot_accepts_everything_its_ts_type_advertises`).
    CommandOutcome {
        #[ts(
            type = "{ request_id: string, outcome: { Ok: unknown } | { Err: { code?: string | null, message?: string | null, retry?: string | null, [key: string]: unknown } } }"
        )]
        reply: Box<RawValue>,
    },

    // ── Queued input list (ADR-0231) ─────────────────────────────────────────────────────
    // The WS pair of bus `agent.listQueuedInputs`·`agent.cancelQueuedInput` — the daemon carries the same manager values.
    /// Query the queued input list of the live incarnation. The response is the dedicated reply [`AgentEvent::QueuedInputs`]. ★It does not look at the input lease★
    /// (it is a read). `Error` (`NOT_FOUND: …`) if there is no live session.
    ListQueuedInputs {
        #[ts(type = "string")]
        agent_id: AgentId,
        request_id: RequestId,
    },
    /// Cancels one queued input (the same command as the on-screen ✕). The response is the dedicated reply [`AgentEvent::QueuedInputCancelReply`].
    /// ★The input lease goes through the same check as `WriteStdin`★ — a non-holder is refused with an `Error` of the same wording.
    /// An id not in the list (unknown · already settled · sleeping agent) is `Error` (`NOT_FOUND: …`).
    /// `input_id` is required — no default like 「if absent, the most recent」.
    CancelQueuedInput {
        #[ts(type = "string")]
        agent_id: AgentId,
        input_id: String,
        request_id: RequestId,
    },

    // ── Usage limits (TRD S21 usage-limit-slot §1-6) ──────────────────────────────────────
    /// Replaces this connection's usage subscription set **as a whole** — empty array = unsubscribe; when the connection drops it is the empty set. No answer
    /// (no `request_id`). For each newly added vendor, one [`AgentEvent::UsageLimitsUpdated`] comes to this connection only. Vendor words the daemon
    /// keeps no usage for are discarded.
    /// ★No subscribe/unsubscribe pair★ — if one unsubscribe is lost, the query keeps running. With full replacement, the last one is the
    ///   state. So one connection's replacements are applied in arrival order.
    UsageSubscribe { vendors: Vec<AgentBackendKind> },
    /// ⟳ — query that vendor's usage anew. Answer = [`AgentEvent::Ack`] and it **carries no value** — the value goes to connections that subscribed
    /// to that vendor as [`AgentEvent::UsageLimitsUpdated`] (the sending connection receives it only if it subscribed too).
    /// If a query was started (or joined while in progress), `Ack` comes after waiting for its end up to the daemon's cap (a few seconds). Within the refusal
    /// deadline it comes right away without a query. If the daemon keeps no usage for that vendor, `Error` (this `request_id`).
    /// ★The daemon runs this command outside that connection's arrival-order lane★ — the answer to a later command of the same connection
    ///   can come before this answer.
    RefreshUsageLimits {
        vendor: AgentBackendKind,
        request_id: RequestId,
    },

    // ── UI language (ADR-0372 · ADR-0394) ──────────────────────────────────────────────────────
    /// The user's `ui.language` (a shell setting — `"en"` | `"ko"`), so the daemon's own user-facing text (its native approval
    /// dialogs) follows it. The shell sends it on every connection it opens and again when the setting changes; the last one wins, but a phone's
    /// changes nothing (ADR-0553).
    /// No answer (no `request_id`). A word the daemon does not know means English — the field is a plain string so a later language
    /// does not make an older daemon refuse the frame. ★The daemon does not read the shell's settings file★ — this is the only way it learns the language.
    SetUiLanguage { language: String },

    // ── Peer state (ADR-0394) ───────────────────────────────────────────────────────
    /// This connection's peer-state subscription, replaced whole — the last one wins; when the connection drops it is
    /// `{subscribed: false}`. No answer (no `request_id`).
    /// `subscribed` = the app's UI is built (its windows shown, minimized or hidden to the tray alike): the daemon sends
    ///   [`AgentEvent::PeerStateUpdated`] to this connection now and whenever the peer state or the waiting requests change, and its
    ///   "ask the user" seam routes questions to the app (its in-app popup) instead of the OS dialog while any connection of the PC's app
    ///   holds it (ADR-0468); a phone's does not count (ADR-0553).
    /// `agents` = the daemon also sends [`AgentEvent::PeerAgentsUpdated`] to this connection, now and whenever the other PCs' agent rows
    ///   change (ADR-0550). It does not take part in routing the questions. Absent = false (a shell built before it).
    /// ★The shell sends it, never the webview★ — it is the shell's UI phase (the shell's `forward_daemon_command` drops a webview
    ///   copy), so one page cannot keep the OS dialog away.
    PeerSubscribe {
        subscribed: bool,
        #[serde(default)]
        agents: bool,
    },

    // ── Plain terminals (ADR-0603) ──────────────────────────────────────────────────
    // Open, show, start and close of one terminal take effect in the order they were sent, whichever connection they come on, and each is answered
    //   once it is through: a later command of the same connection can be answered first. Their output, input and size go by the five stream
    //   messages.
    /// Opens a terminal; the sender makes the `id`. The same open sent twice opens one: the second is answered with its row.
    /// The app shows it from now on ([`Self::CloseTerminal`]). ★Not for a terminal of the list★: one that is just ending would be opened anew,
    /// in the home folder — [`Self::ShowTerminal`]. Answer = [`AgentEvent::TerminalOpened`], also when the shell did not start —
    /// the row then says so; `Error` = nothing was opened (no such shell, the limit, the daemon is stopping). Refused from a phone.
    OpenTerminal {
        #[ts(type = "string")]
        id: TerminalId,
        shell: ShellKind,
        /// The folder to start in. Absent = the user's home.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        cwd: Option<String>,
        /// `true` = its shell is started now, at a default size. `false` = it is `Stored`, and who shows it sends [`Self::StartTerminal`], after its
        /// size ([`Self::Resize`], which a terminal that does not run keeps for its start).
        start: bool,
        request_id: RequestId,
    },
    /// A slot of the app shows a terminal that is there — picked from the list, or back with a restored screen — so the app shows it again from
    /// now on. Starts nothing, whatever the state. Answer = [`AgentEvent::TerminalOpened`]; `Error` = it is not open (any more). Refused from a
    /// phone: its subscription says what it shows.
    ShowTerminal {
        #[ts(type = "string")]
        id: TerminalId,
        request_id: RequestId,
    },
    /// Starts the shell of a terminal that is `Stored` or `Failed`, and of one that `Ended` only when `after_epoch` is the epoch of that end, so
    /// that two devices start it once. Any other is left as it is. Answer = [`AgentEvent::TerminalOpened`] with the row it then has.
    StartTerminal {
        #[ts(type = "string")]
        id: TerminalId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        after_epoch: Option<u32>,
        request_id: RequestId,
    },
    /// No slot of the sender shows the terminal any more. It ends unless somebody else shows it: the app of this PC until it says this itself,
    /// connected or not, and every connected phone that is subscribed to it and has not closed it since. Answer = `Ack` once that is through — also
    /// for an id that is not there; after an `Error` or without an answer the sender sends it again.
    CloseTerminal {
        #[ts(type = "string")]
        id: TerminalId,
        request_id: RequestId,
    },
    /// Which of `ids` would end now if the sender closed them, and have something running in them? Answer = [`AgentEvent::TerminalsBusy`].
    TerminalsBusy {
        #[ts(type = "Array<string>")]
        ids: Vec<TerminalId>,
        request_id: RequestId,
    },
    /// Answer = one [`AgentEvent::TerminalListUpdated`] to this connection. It carries no `request_id`: a client keeps the newest list, whatever
    /// it was sent for.
    ListTerminals {},
}

/// One row of the daemon registry's **client projection** (an element of [`AgentEvent::CommandList`]).
///
/// ★It lives here because it is a wire contract, not a bus contract★ — its fields overlap with the tool crate's `CommandDecl` (registration unit),
/// but the direction and owner differ: `CommandDecl` is what the owner puts to the daemon, and this is what the daemon sweeps out of the registry
/// and hands down, so it carries one more field only the registry knows (`available`).
///
/// ★`available` is **always `true` now** and must not be used as a branching basis★ — when the owner disconnects, that name disappears from the registry
/// and is not listed at all (ADR-0150 decision 3), so every listed item is a live registration. `false` is
/// unreachable, and code that decides availability by this field is **a decision with nothing to decide**. The reason the field was not removed is
/// that removing it is itself a wire contract change with nothing gained (TRD §3-7).
/// `help` is the string the owner put, **as is** (the daemon does not open it, so there is no processing either).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct CommandListEntry {
    pub name: String,
    pub help: String,
    pub available: bool,
}

/// One row of the queued input list (an element of [`AgentEvent::QueuedInputs`]) — the same shape · words as the bus `agent.listQueuedInputs` row.
///
/// `state` = `queued` | `sent` | `unconfirmed` | `cancelling`. `sent` = a queued row the link handed to the vendor (reduced state — the reattach
///   reconciliation reads it as a row with the handover mark set · the mark of a cancel-pending row is buried in `cancelling`).
///   ★`unconfirmed` is not a reduced state of the registry★ — it is a mark patched onto an item the link held as acceptance-unknown
///   at query time, so it is not one atom with `as_of_seq`, and the reattach reconciliation reads it as `queued`.
/// ★The word field is not raised to an enum★ — when words grow, an old shell receives just that row with an unknown word
///   instead of failing to read the whole response (the bus row is a string too).
/// `cancel` = carried only on `cancelling` rows (`null` otherwise).
// ADR-0231
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct QueuedInputRow {
    /// Used as is as the `input_id` of [`AgentCommand::CancelQueuedInput`].
    pub id: String,
    pub text: String,
    pub state: String,
    pub cancel: Option<QueuedInputCancel>,
}

/// The two fields of a cancel-pending row — the registry's reduced state as is (both are needed to re-reduce later events on top of the snapshot).
/// `answer` = `none` (no response to our cancel request yet) | `not_removed` (answered that it did not remove it, or the request failed).
/// `vendor_closed` = the vendor close of that id was already seen.
// ADR-0231
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct QueuedInputCancel {
    pub answer: String,
    pub vendor_closed: bool,
}

/// Where [`AgentCommand::request_id_at`] finds a command's pairing number.
#[derive(Debug, Clone, Copy)]
pub enum RequestIdAt<'a> {
    /// The command's own field.
    Own(RequestId),
    /// Inside this envelope, which the shell · daemon edge unwraps (ADR-0272 decision 4).
    InEnvelope(&'a RawValue),
    /// The sender waits for no answer.
    Absent,
}

impl AgentCommand {
    /// Where the number pairing this command with its answer is — one list for the shell's pairing and the daemon's refusal: a refusal wakes
    /// the sender's wait slot only with that slot's key.
    /// ★No `_ =>`★: a silent `Absent` for a new variant would hang the sender until its deadline.
    // ADR-0272
    pub fn request_id_at(&self) -> RequestIdAt<'_> {
        match self {
            Self::Spawn { request_id, .. }
            | Self::Kill { request_id, .. }
            | Self::Interrupt { request_id, .. }
            | Self::WriteStdin { request_id, .. }
            | Self::AcquireInput { request_id, .. }
            | Self::ReleaseInput { request_id, .. }
            | Self::ListAgents { request_id }
            | Self::StopDaemon { request_id, .. }
            | Self::SpawnByCwd { request_id, .. }
            | Self::ListProfiles { request_id }
            | Self::CreateProfile { request_id, .. }
            | Self::DeleteProfile { request_id, .. }
            | Self::SpawnProfile { request_id, .. }
            | Self::SetProfileAutoRestore { request_id, .. }
            // ADR-0061
            | Self::RenameProfile { request_id, .. }
            // ADR-0072
            | Self::ReparentProfile { request_id, .. }
            | Self::GetSnapshot { request_id, .. }
            // ADR-0096
            | Self::SetEnvelopeFormat { request_id, .. }
            // ADR-0155 · ADR-0156: an Ack answers the registration and the diff, `CommandList` the query.
            | Self::RegisterCommands { request_id, .. }
            | Self::UpdateCommands { request_id, .. }
            | Self::ListCommands { request_id }
            // ADR-0231
            | Self::ListQueuedInputs { request_id, .. }
            | Self::CancelQueuedInput { request_id, .. }
            | Self::RefreshUsageLimits { request_id, .. }
            // ADR-0603
            | Self::OpenTerminal { request_id, .. }
            | Self::ShowTerminal { request_id, .. }
            | Self::StartTerminal { request_id, .. }
            | Self::CloseTerminal { request_id, .. }
            | Self::TerminalsBusy { request_id, .. } => RequestIdAt::Own(*request_id),
            Self::Command { envelope } => RequestIdAt::InEnvelope(envelope),
            Self::Resize { .. }
            | Self::Subscribe { .. }
            | Self::Unsubscribe { .. }
            | Self::UsageSubscribe { .. }
            | Self::SetUiLanguage { .. }
            // ADR-0394: a full replacement with no answer.
            | Self::PeerSubscribe { .. }
            // ADR-0603: answered by the list, which names no request.
            | Self::ListTerminals {}
            // The sender's reply: the key inside belongs to a request the receiver issued, so the sender has no wait slot — a number here would
            // leave an empty one until the connection drops.
            | Self::CommandOutcome { .. } => RequestIdAt::Absent,
        }
    }
}

/// Why [`AgentEvent::KillHeld`].
// ADR-0576
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KillHeldReason {
    /// It works, and the sender asked with `unless_working`.
    Working,
    /// Another incarnation than the `epoch` asked for, or a pending launch.
    Replaced,
}

/// The size a terminal has now, and whether that terminal is a Windows console (ConPTY).
// ADR-0564
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PtyFacts {
    pub cols: u16,
    pub rows: u16,
    pub conpty: bool,
}

/// The terminal has this size from output `from_seq` on, until the next entry of the list.
// ADR-0567
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PtySizeFrom {
    #[ts(type = "number")]
    pub from_seq: u64,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum AgentEvent {
    /// Handshake right after connecting.
    Hello {
        protocol_version: u32,
        daemon_version: String,
        /// Daemon-wide capability (per-agent capability is in AgentInfo).
        capabilities: Option<Capabilities>,
    },
    /// Acknowledgement of receiving/handling a side-effect command.
    Ack {
        request_id: RequestId,
    },
    /// [`AgentCommand::Kill`] left the agent alone (dedicated reply). `epoch` = the incarnation that runs on.
    // ADR-0576
    KillHeld {
        request_id: RequestId,
        #[ts(type = "string")]
        agent_id: AgentId,
        reason: KillHeldReason,
        epoch: u32,
    },
    SubscribeAck {
        #[ts(type = "string")]
        agent_id: AgentId,
        action: SubscribeAction,
        current_epoch: u32,
        #[ts(type = "number")]
        oldest_seq: u64,
        #[ts(type = "number")]
        latest_seq: u64,
        /// The head of this replay — the seq actually sent first. If nothing was sent, the next seq to issue for an empty ring,
        /// or `after_seq+1` if there is no tail to resume. ★It is not the dedup basis (「the last seen seq」)★ — the view
        /// uses this value only for the flush starting point `max(last+1, replay_from)` (ADR-0231).
        #[ts(type = "number")]
        replay_from: u64,
        /// Partial loss from being pushed out of the ring (clear+tail).
        truncated: bool,
        /// This replay's incarnation started to resume a stored conversation (the spawn carried a handle to resume) —
        /// ★it does not mean the resume **succeeded**★. It comes from the same subscribe response as `current_epoch`.
        /// An ack from an old daemon without the field reads as `false` (`serde(default)`).
        /// ★[`crate::PROTOCOL_VERSION`] is not bumped for this addition★ — measured against that criterion (a silent **harmful** malfunction),
        ///   both directions fall back to today's behavior:
        ///   - **new daemon + old shell**: the old shell drops the unknown field (no `deny_unknown_fields`) — a resuming slot
        ///     draws the first screen as today.
        ///   - **old daemon + new shell**: no field, so `false` — it also draws the first screen as today.
        ///   No combination runs something different; the feature is just absent. The shell↔webview marker bit has no version axis because the shell and the webview
        ///   ship in one build. (ADR-0226)
        #[serde(default)]
        continues_conversation: bool,
        /// The terminal of this replay as it is now; `None` for a chat agent. From the same subscribe response as `current_epoch`. An ack
        /// without the field reads `None` and the page keeps its own size, so [`crate::PROTOCOL_VERSION`] is not bumped (ADR-0226).
        // ADR-0564
        #[serde(default)]
        pty: Option<PtyFacts>,
        /// The sizes this replay was written at: the one in force at `replay_from` first, then every later one. Empty for a chat agent. An
        /// ack without the field reads as empty and the page draws the whole replay at the size of `pty`, so
        /// [`crate::PROTOCOL_VERSION`] is not bumped (ADR-0226).
        // ADR-0567
        #[serde(default)]
        pty_sizes: Vec<PtySizeFrom>,
    },
    /// [`AgentCommand::Subscribe`] was **refused** — the failure pair of [`AgentEvent::SubscribeAck`].
    ///
    /// ★Why not send it as `Error` (load-bearing — the reason this variant exists)★: `Subscribe` is a command without
    /// `request_id` (the shell's `protocol_state::command_request_id` is `None`), so its refusal went out as `Error{request_id: None}`,
    /// and that envelope has **no field identifying the owner**. The receiver (src-tauri) could not tell which agent's subscription
    /// broke, so it could not release its single-flight slot; that slot stayed a zombie and **that agent's Subscribe could never go out
    /// again** — after a daemon restart, that agent's output was permanently cut off in every window (measured 2026-08-19).
    /// So the refusal carries `agent_id` to make it correlatable.
    ///
    /// ★Contract★: when this event goes out, **neither `SubscribeAck` nor `ReplayComplete` for that Subscribe
    /// comes** (both are emitted only after the refusal point). The receiver can rely on this and release the slot immediately
    /// safely — no response exists that could arrive later and be misattributed.
    ///
    /// ★`reason` is a human-readable diagnostic string★ — no machine branching (the wording changes without notice). If branching is needed,
    /// add a new code field.
    SubscribeFailed {
        #[ts(type = "string")]
        agent_id: AgentId,
        reason: String,
    },
    /// The daemon ended this subscription because the viewer fell too far behind: the frames before this one are the last of it. The viewer
    /// asks for the replay again. Sent only to a phone, beside a PC app that keeps up — a viewer that is alone slows its agent down instead.
    // ADR-0563
    OutputLost {
        #[ts(type = "string")]
        agent_id: AgentId,
    },
    /// Never sent — the daemon sends live output as binary frames (tag0 terminal bytes · tag1 [`StructuredEvent`]). Only the variant
    /// remains in the vocabulary.
    Output {
        #[ts(type = "string")]
        agent_id: AgentId,
        epoch: u32,
        #[ts(type = "number")]
        seq: u64,
        chunk: OutputChunk,
    },
    /// End of the replay section — live from here on (the client-side signal of the C4 atomic switch).
    ReplayComplete {
        #[ts(type = "string")]
        agent_id: AgentId,
        epoch: u32,
    },
    /// epoch attached (defends against stale notices from an old session).
    StatusChanged {
        #[ts(type = "string")]
        agent_id: AgentId,
        status: AgentStatus,
        epoch: u32,
    },
    /// Whole-list update (broadcast). The terminal decision is made with this (not status_changed — design invariant).
    AgentListUpdated {
        agents: Vec<AgentInfo>,
    },
    /// ListAgents query response (dedicated reply) — request_id echo to match "the result of my request" exactly.
    /// Same payload as the broadcast AgentListUpdated, but request_id is attached to remove
    /// piggyback matching (pairing with the next arriving message) (same shape as Spawned/Created).
    AgentList {
        request_id: RequestId,
        agents: Vec<AgentInfo>,
    },
    RestoreResult {
        report: RestoreReport,
    },
    /// Input lease state change notice (lets multiple viewers know "it is locked now"). held=true means someone holds it,
    /// false means it is empty (anyone can acquire). The holder conn identifier is not exposed for security (only whether it is locked).
    InputLeaseChanged {
        #[ts(type = "string")]
        agent_id: AgentId,
        held: bool,
    },
    /// Profile list update (broadcast). Auto-pushed after CRUD (create/delete/toggle).
    ProfileListUpdated {
        profiles: Vec<AgentProfile>,
    },
    /// ListProfiles query response (dedicated reply) — request_id echo. Same payload as the broadcast ProfileListUpdated,
    /// but request_id is attached to remove piggyback matching (same shape as Spawned/Created).
    ProfileList {
        request_id: RequestId,
        profiles: Vec<AgentProfile>,
    },
    /// The library changed — a broadcast to every connection with no payload: a library write committed, a scan
    /// applied (except a whole scan that leaves the first scan unfinished and changes nothing), a late merge touched
    /// an item (it may have re-read identical content), or a mount's recorded state changed. Nothing says what
    /// changed: a receiver that shows library data asks for all of it again. Bursts are allowed (the receiver coalesces), and a
    /// connection the daemon skipped because its queue was full gets none, so a receiver also asks again on its own
    /// triggers.
    // ADR-0426
    LibraryChanged {},

    /// An agent harness changed state (loaded, failed, switched off) — a broadcast to every connection: a receiver showing
    /// harnesses asks `harness.list` again. `revision` only grows within one daemon run; a receiver may skip a revision it
    /// already read.
    // ADR-0441
    HarnessesChanged {
        #[ts(type = "number")]
        revision: u64,
    },

    /// The plugin runtime store changed — a broadcast to every connection carrying the whole snapshot, the same value
    /// `runtime.status` answers. Pushes are coalesced: a download count at most every 250 ms per entry, every state change at
    /// once, and the snapshot once more 1 s after an entry reaches a terminal state (the settle push). A receiver keeps the
    /// largest `revision` and asks `runtime.status` again on every (re)connect — a connection the daemon skipped while its
    /// queue was full gets none, and the revision starts again at 0 when the daemon restarts.
    // ADR-0469
    RuntimeChanged {
        snapshot: RuntimeSnapshot,
    },

    /// GetSnapshot response (dedicated reply) — the replay buffer snapshot at that moment.
    /// request_id echo to match concurrent queries of the same agent exactly (removes the old agent_id piggyback matching).
    /// Not a broadcast (responds only to the specific request).
    Snapshot {
        request_id: RequestId,
        #[ts(type = "string")]
        agent_id: AgentId,
        chunks: Vec<SnapshotChunk>,
    },

    /// CreateProfile response — the created profile with request_id attached (for DaemonClient's "mine" matching).
    /// Separate from the existing ProfileListUpdated broadcast (that one is for updating every connection's mirror, no request_id).
    Created {
        request_id: RequestId,
        profile: AgentProfile,
    },
    /// The success of an activation (`Spawn` · `SpawnByCwd` · `SpawnProfile`) — the spawned AgentInfo with request_id attached.
    /// Separate from the existing AgentListUpdated broadcast (StatusSink pushes it to every connection, no request_id).
    Spawned {
        request_id: RequestId,
        agent: AgentInfo,
        /// The launch notices of this activation, one row each: `{"code", "args", "line"?, "text"}` — `args` = the
        /// code's free JSON, `line` = the 1-based line in the asset file (only when the notice names one), `text` =
        /// the wording for a reader. Rows as agent `launch::notice_row` builds them.
        ///
        /// Absent = none: the activation launched nothing, its plan had none, or this agent was already shown the same
        /// set. The daemon never sends an empty list.
        // TRD S25 §1-8 · §5-2 16
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional, type = "Array<unknown>")]
        notices: Option<Vec<serde_json::Value>>,
        /// Present only for a popup-acknowledged activation — `SpawnByCwd` with [`SpawnDelivery::PopupAcknowledged`], and
        /// every `Spawn` and `SpawnProfile` — when this launch's notice set differs from the one the agent was last
        /// recorded as shown and the set is not empty: the screen sends it back in `agent.noticesShown` once the set is
        /// shown, and only then is it recorded. A changed empty set gets no token — it is recorded at once (ADR-0503 d2).
        /// Opaque — compare nothing in it.
        // ADR-0491
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        notice_token: Option<String>,
        /// This launch's notice set differs from the one the agent was last recorded as shown — also when the set is
        /// empty (X → none), which lists no notices — or this launch made a set of the agent handed out earlier with a
        /// `notice_token` and not acknowledged yet out of date: that token no longer records it, and a screen still
        /// holding the set unshown drops it. `false` when the activation launched nothing.
        // ADR-0491
        // ADR-0503 d2
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(optional, as = "Option<bool>")]
        notices_changed: bool,
    },

    /// [`AgentCommand::ListCommands`] response (dedicated reply, ADR-0155/0156) — request_id echo.
    /// Not a broadcast (goes only to the requesting connection). The daemon dispatch sweeps the registry and emits this.
    ///
    /// ★Old-shell safety relies only on the fact that it is a "dedicated reply"★ — an old shell does not send `ListCommands`,
    /// so it never receives this reply either, and even if it did, it silently drops an unknown externally-tagged variant key (no error,
    /// no log). **The moment this variant is changed to a broadcast (push without a request)**, every old shell
    /// loses that event without any signal — changing it to a broadcast requires redesigning this safety.
    ///
    /// Names whose owner disconnected are not listed — because they disappeared from the registry (ADR-0150 decision 3). So a name missing
    /// from the list is an answer that merges 「no such name」 and 「the owner is away」 (an accepted loss).
    CommandList {
        request_id: RequestId,
        entries: Vec<CommandListEntry>,
    },

    /// A **command** the daemon delivers addressed to this client (step 2 of ADR-0155 decision 3).
    ///
    /// This variant makes the client a 「daemon command **receiving** peer」 — what ADR-0081 recorded as a 「new capability」,
    /// and that ADR's 3-variant opaque relay envelope was replaced by ADR-0155 with this unified envelope.
    ///
    /// ★The only 「request」 variant of this enum★ — all the rest are notices or replies to commands I sent. So
    /// the receiver splits only this one out of the [`AgentEvent`] consumption flow and hands it to the inbound receiver, and the answer
    /// goes back as [`AgentCommand::CommandOutcome`]. The contract is that the shell's pairing (`daemon_client::protocol_state`'s
    /// `event_reply_request_id`) gives `None` here — with `Some`, the receiver's pending matching would read this
    /// request as 「the reply I was waiting for」 and swallow it (the envelope vanishes without being executed, and the sender hangs
    /// until the deadline).
    ///
    /// `envelope` is the same raw JSON field as [`AgentCommand::Command`] (shape · what the edge unwraps · handling of broken
    /// envelopes — see that variant's comment, ADR-0272). The envelope's `args` are values the daemon passed through without interpreting (ADR-0081 「keep the daemon opaque」) — except that fields the owner marked as agent references at registration are values the daemon rewrote to ids before relaying
    /// (ADR-0308). The envelope's `owner` is the **destination** token, not the sender.
    CommandRequest {
        #[ts(
            type = "{ name: string, request_id: string, owner: string, proto_ver: number, args: unknown }"
        )]
        envelope: Box<RawValue>,
    },

    /// The **reply** to [`AgentCommand::Command`] (dedicated reply, ADR-0155 decision 3) — the correlation key is the `request_id`
    /// inside the `reply` field.
    ///
    /// ★Same fields as [`AgentCommand::CommandOutcome`], only the direction differs★ — this one is the answer to a request I made, so
    /// the shell's `event_reply_request_id` gives `Some`, and that one is an answer I send, so `None`. They have the same shape, so
    /// this is an easy place to get confused, and the only basis for the split is **whether I own that round trip**.
    /// ★Do not change it to a broadcast★ — for the same reason as [`AgentEvent::CommandList`], old-shell safety stands on the
    /// fact that it is a 「dedicated reply」.
    ///
    /// `reply` is the same raw JSON field as [`AgentCommand::CommandOutcome`], and the basis for the tolerance the TS field advertises (three error fields
    /// may be omitted · `null` allowed, fields outside the contract pass through) is written there too — same field, same tolerance (ADR-0272).
    ///
    /// ★A producer exists★ — the daemon finds the owner in its own registry, delivers, and returns the outcome with this reply
    /// (`engram_dashboard_daemon::command_delivery` · ADR-0154).
    ///
    /// The shell correlates: the shell's pairing (`daemon_client::protocol_state`'s `command_request_id`)
    /// gives `Some` to [`AgentCommand::Command`], so `forward_daemon_command` (`src-tauri/src/commands/agent.rs`)
    /// takes the **wait for reply** branch (that function has no variant allowlist — it blocks only `Subscribe`/`Unsubscribe`, and the rest
    /// split on this one `Some`/`None`). When the reply comes, `src-tauri/src/daemon_client/connection.rs` wakes the pending with the same module's
    /// `event_reply_request_id` and returns that event **as is**.
    /// The carrier passes it too: `TauriTransport.send` (`src/api/tauriTransport.ts`) lifts that invoke return into a
    /// control message and puts it into `ProtocolClient.handleEvent`. ★The filter that rebuilds only a few named broadcasts
    /// exists **only in the push direction** — the reply direction passes unfiltered★.
    ///
    /// ★The webview's producer (`ProtocolClient.busCommand`, `src/api/protocolClient.ts`) and the `CommandReply` branch of
    /// `handleEvent` live and go **as a pair**★ — the same requirement as the shell's two correlation functions, one layer down. The PC link
    /// UI's `ProtocolClient.peerCommand` (the daemon's `peer.*`, ADR-0394) rides the same pair.
    /// Without the branch the reply passes the last `if` and is dropped silently, and that call's promise **never resolves**: the
    /// frontend `sendCommand` sets no timer, and `invoke` ended in **success**, so `send().catch` is not called either; the shell's
    /// 30-second reply cap guards only against **no reply coming**. Envelopes the daemon delivers to the shell are executed from its own
    /// table (`daemon_client::inbound`) and their replies stay in the shell — they do not pass through the webview's pending.
    CommandReply {
        #[ts(
            type = "{ request_id: string, outcome: { Ok: unknown } | { Err: { code?: string | null, message?: string | null, retry?: string | null, [key: string]: unknown } } }"
        )]
        reply: Box<RawValue>,
    },

    /// [`AgentCommand::ListQueuedInputs`] response (dedicated reply) — the same value as the answer of the bus `agent.listQueuedInputs`.
    ///
    /// `inputs` = non-final items only (in list order). `as_of_seq` = the seq of the last list event the row reduced (`null` = this
    /// incarnation has no list event yet) — ★compare only within `epoch`★ (the reattach reconciliation aligns the snapshot and live events by
    /// this seq). `stopped_after_error` = mail is stopped after a turn that ended in error, until the user's next turn succeeds.
    /// ★Do not change it to a broadcast★ — for the same reason as [`AgentEvent::CommandList`], old-shell safety stands on 「dedicated reply」.
    // ADR-0231
    QueuedInputs {
        request_id: RequestId,
        #[ts(type = "string")]
        agent_id: AgentId,
        inputs: Vec<QueuedInputRow>,
        #[ts(type = "number | null")]
        as_of_seq: Option<u64>,
        epoch: u32,
        stopped_after_error: bool,
    },
    /// [`AgentCommand::CancelQueuedInput`] response (dedicated reply). ★It is the answer to the cancel request, not 「it was cancelled」★ —
    /// `outcome` = `cancelled` (withdrawn right away) | `requested` (cancellation requested · it was already cancel-pending — the outcome is decided by the
    /// following list event). That is why the name is not `…Cancelled`. Failures (lease refusal · `NOT_FOUND` · failure to write the cancel line)
    /// come as `Error`, not this variant.
    // ADR-0231
    QueuedInputCancelReply {
        request_id: RequestId,
        #[ts(type = "string")]
        agent_id: AgentId,
        input_id: String,
        outcome: String,
    },

    // ADR-0253
    /// One usage sheet — goes only to connections that subscribed to that vendor ([`AgentCommand::UsageSubscribe`]). Not an answer to a request.
    /// `subscribed` = the receiving connection's subscription set — as of the moment the daemon built this sheet, so it can be one step behind.
    /// ★A sheet for the same area can arrive out of order or twice★ — keep only the largest `snapshot.revision` per area.
    UsageLimitsUpdated {
        snapshot: UsageLimitSnapshot,
        subscribed: Vec<AgentBackendKind>,
    },

    // ADR-0394
    /// The peer state — goes only to connections subscribed by [`AgentCommand::PeerSubscribe`]. Not an answer to a request. Sent on
    /// subscribing and on every change; a connection's copies go out in order, so the last one is the current state.
    PeerStateUpdated {
        state: PeerState,
    },

    // ADR-0550
    /// The other PCs' agent rows — goes only to connections that asked for them ([`AgentCommand::PeerSubscribe`] `agents`). Not an answer
    /// to a request. ★A whole snapshot★: it replaces the one before. Sent on subscribing — once the daemon knows its list — and on every
    /// change, apart from [`Self::PeerStateUpdated`] so that an approval question never waits behind a long list.
    PeerAgentsUpdated {
        agents: PeerAgents,
    },

    /// Every plain terminal, in every state, in the order they were opened — an id that is not in it is gone, never "not there yet". Sent after
    /// `Hello`, to every connection after every change, and as the answer to [`AgentCommand::ListTerminals`]. A size that changed is told to
    /// phones only (ADR-0555).
    /// ★Lists can arrive out of order★: `rev` grows with every change while a daemon runs — a client ignores a list older than the newest `rev` it
    ///   has seen on this connection, and starts anew with the next connection.
    // ADR-0603
    TerminalListUpdated {
        #[ts(type = "number")]
        rev: u64,
        terminals: Vec<TerminalInfo>,
    },
    /// The answer to [`AgentCommand::OpenTerminal`], [`AgentCommand::ShowTerminal`] and [`AgentCommand::StartTerminal`]: the terminal's row, and the `rev` it
    /// was read at — a list older than that says less. ★Do not wait for a list with this `rev` or a newer one★: a size raises it and is told to
    /// phones only, so none need come. ★Look at `state`★: a shell that did not start answers here too.
    // ADR-0603
    TerminalOpened {
        request_id: RequestId,
        #[ts(type = "number")]
        rev: u64,
        terminal: TerminalInfo,
    },
    /// The answer to [`AgentCommand::TerminalsBusy`]: the ones that would end and are busy. One whose processes could not be read counts as busy.
    // ADR-0603
    TerminalsBusy {
        request_id: RequestId,
        #[ts(type = "Array<string>")]
        ids: Vec<TerminalId>,
    },

    /// With request_id, a specific command failed.
    Error {
        request_id: Option<RequestId>,
        message: String,
        /// Present only when an activation (`Spawn`, `SpawnByCwd`, `SpawnProfile`) was refused because its launch
        /// material is blocked — nothing was started, and `message` says the same as text. The object is the `args`
        /// of the bus `agent.spawn` refusal (agent `launch::LaunchBlocked::to_args`): `{"reasons": [row, …]}`, a row
        /// per reason with its `kind` (`missing` · `broken` · `conflict` · `library_unavailable`), the blocked `item`
        /// and its `via` chain (a conflict: `items: [{"item", "via"}, …]`), and the reason's `code`, `args` and
        /// optional 1-based `line`.
        // TRD S25 §1-8 · §5-2 16
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional, type = "Record<string, unknown>")]
        launch_blocked: Option<serde_json::Map<String, serde_json::Value>>,
        /// Present only when an activation that creates (`SpawnByCwd`) added the agent to the roster and it did not
        /// start — the agent stays registered and asleep under this id; wake it instead of creating another. The
        /// shell bus `agent.spawnInto` carries it as `args.agent_id`, the same shape as bus `agent.spawn`.
        // ADR-0348 · TRD S25 step 20 (U3)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        created_agent_id: Option<AgentId>,
    },
}

/// Who records an activation's launch notices as shown (notices once per agent) — [`AgentCommand::SpawnByCwd`]'s
/// `delivery`; one string on the wire (`"ReplyRecorded"` etc.).
// ADR-0341 · ADR-0491
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum SpawnDelivery {
    /// The sender hands the reply's notices to its reader (the bus, the CLI): the daemon records the set with the reply.
    ReplyRecorded,
    /// The sender shows them in the screen's popup: the daemon records the set only when the screen acknowledges it
    /// (`agent.noticesShown` with the reply's `notice_token`).
    PopupAcknowledged,
    /// The sender shows nothing: nothing is recorded, so the next showing activation still gets the set.
    #[default]
    Withheld,
}

impl SpawnDelivery {
    pub fn is_withheld(&self) -> bool {
        *self == SpawnDelivery::Withheld
    }
}

/// Subscribe result branches (design §1-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum SubscribeAction {
    /// epoch mismatch → full reset, then from the oldest.
    Reset,
    /// epoch match & after_seq<oldest → from the oldest (front part lost, clear+tail).
    TruncatedReplay,
    /// epoch match & after_seq>=oldest → lossless resume from after_seq+1.
    Resume,
}

/// Structured output event wire mirror (ADR-0045 tag1 StructuredEvent) — a **faithful mirror** of agent `OutputEvent`.
///
/// ★Why a new type (not extending OutputChunk)★: the existing wire `OutputChunk` (below) is an S14 leftover, so it has no `turn_id`/
/// `id`/`message_id` and no `MessageDone`/`Error` variant. Besides, it is tied to the `AgentEvent::Output`·
/// `export_all_to` use sites, so extending it risks breaking that contract. Satisfying ADR-0045 "self-describing +
/// swappability (preserve optional turn_id/message_id)" requires mirroring agent `OutputEvent` with zero field loss,
/// so a clean **new wire type** is introduced (OutputChunk stays as is; nothing sends it now, see its doc).
///
/// ★The agent↔wire conversion is the daemon adapter★ (ADR-0003 isolation): agent `OutputEvent` (domain type, no Serialize)
/// → this wire type is mapped explicitly by daemon `connection_core::output_event_to_wire`. protocol owns only the wire
/// type (no agent dependency).
///
/// ★TerminalBytes is excluded★: console raw bytes flow only in the tag0 terminal frame (payload=raw bytes) and
/// are not carried in the tag1 payload. So this mirror has no TerminalBytes variant — if agent
/// `OutputEvent::TerminalBytes` comes to this conversion, the adapter absorbs it defensively (the rationale comment is in output_event_to_wire).
///
/// ★self-describing serde★: internally-tagged (`#[serde(tag="type")]`) — the `"type"` discriminator is embedded in the payload JSON
/// so the frontend splits the variant after JSON.parse.
/// wire serialization format = JSON (serde_json) — the daemon adapter builds the tag1 payload with `serde_json::to_vec`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum StructuredEvent {
    /// Assistant text increment (streaming delta).
    TextDelta {
        text: String,
        turn_id: Option<String>,
        message_id: Option<String>,
    },
    /// Serialized arguments (the per-backend schema as is).
    ToolCall {
        name: String,
        args_json: String,
        /// Call identifier (for permission UX · result matching) — the agent's tool call id (ACP `toolCallId`).
        id: Option<String>,
        turn_id: Option<String>,
        message_id: Option<String>,
        /// The tool's neutral category. ★If the field is absent (old daemon), the frontend consumer reads it as `Other`★ — a new daemon always carries it.
        // ADR-0239: `PROTOCOL_VERSION` not bumped for this field (same judgment as `TurnEnd`: one direction daemon→shell, nothing to
        //   misread on the old side).
        // ts-rs cannot read this serde attribute ("failed to parse" warning, ignored) — the TS field shape is decided by `ts(optional)` below.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        category: Option<ToolCategory>,
    },
    /// The end result of one tool call (mirror of agent `OutputEvent::ToolResult`) — points to the preceding `ToolCall` by `id`.
    /// ★Not a new row★ — if there is no call to point to, there is nowhere to attach.
    ///
    /// ★No such event ≠ success★ — absence is 「unknown」 (old daemon · pushed out of the ring · the end never came).
    /// ★It also comes **after** the turn end★ — it attaches to a row of the previous turn. Do not read it as 「new content arrived」 and release the waiting indicator.
    // ADR-0241: `PROTOCOL_VERSION` not bumped for this variant (same judgment as `TurnEnd`; an old daemon just does not send this event).
    ToolResult { id: String, outcome: ToolOutcome },
    /// The whole current output text of one tool call (mirror of agent `OutputEvent::ToolOutput`) — points to the preceding
    /// `ToolCall` by `id` and is shown as that row's OUT body.
    ///
    /// ★It replaces, never appends★ — each one carries the whole text as of now; an empty `text` clears it (ADR-0476 decision 5).
    /// ★It also comes **after** the turn end★, like `ToolResult` — it is not 「new content arrived」.
    // ADR-0475 decision 10: `PROTOCOL_VERSION` 12.
    ToolOutput { id: String, text: String },
    Usage {
        #[ts(type = "number")]
        input_tokens: u64,
        #[ts(type = "number")]
        output_tokens: u64,
        turn_id: Option<String>,
    },
    /// End signal of one message (turn response).
    MessageDone {
        turn_id: Option<String>,
        message_id: Option<String>,
    },
    /// Turn boundary + **how it ended** (mirror of agent `OutputEvent::TurnEnd`). A loaded history and an agent's own work outside a
    ///   prompt also end with one (`Completed`), which means only that nothing is running now.
    ///
    /// ★Being a separate type from `MessageDone` is the contract★ — that one is "one message closed", this one is "one turn closed with this
    ///   outcome". In backends with several completed items per turn, the two are not the same event.
    /// ★`PROTOCOL_VERSION` is not bumped for this addition★ — the bump criterion [`crate::PROTOCOL_VERSION`] records
    ///   is not shape but **silent malfunction**. Measuring each of the two directions against that criterion gives this:
    ///   - **new daemon + old shell**: the event enum lets an unknown variant pass silently on the Rust side, so that combination
    ///     does not break. ★But the frontend accumulator switch has no `default:` branch, so **it is not silent on the
    ///     screen**★ (an unknown `type` adds no item and does not move the turn indicator) — adding that branch is the job of
    ///     the side that consumes this vocabulary.
    ///   - **old daemon + new shell**: ★this is the everyday combination of local development★ — the daemon outlives shell rebuilds (that
    ///     fact is recorded in that constant's v4 entry). The old daemon **never sends** this event. So the new shell's
    ///     waiting indicator never releases and no notification shows — a person **cannot tell apart** 「my fix does not work」 and
    ///     「your daemon is stale」.
    /// ★Why it is still not bumped★ — the cases that criterion lists are all cases where **the two sides interpret the same data
    ///   differently**. This change is **one direction only**: events flow only daemon→shell, and the new shell sends nothing new
    ///   to the daemon. So the old daemon has nothing to misread at all and **merely lacks the feature**. Counting 「an old build lacks a new
    ///   fix」 as a silent malfunction would force a bump **for every daemon-side fix**.
    /// ★And it is unreleased, so the price is cheap★ — there are no outside users yet, so only developers meet this combination, and
    ///   reversing this judgment later is cheap too. (user decision 2026-09-14)
    /// ★The way to recover from the symptom★: **if the waiting indicator never releases, check whether the daemon is stale before digging for a bug.**
    TurnEnd {
        turn_id: Option<String>,
        outcome: TurnOutcome,
    },
    /// An error the backend reported — ★**not a turn boundary**★.
    ///
    /// ★What each of the two words means — consumers split here★:
    ///   - `Error` = **an incident within the turn**. The same turn continues after it (a retried stream error is
    ///     of this kind). Reading it as turn end splits one turn into as many pieces as incidents, and the real boundary that follows
    ///     attaches to an already-ended turn.
    ///   - [`StructuredEvent::TurnEnd`] = **the turn ended**. A turn that ended in failure also comes in this word — the reason
    ///     is carried by its outcome field.
    /// ★So 「is it retried」 is not emitted as a separate field★ — that distinction is already carried by the **event type**,
    ///   and making one more field would have the same fact live in two places until one goes stale.
    Error { message: String },
    /// The escape hatch for per-backend events not caught by the regular variants above (forward-compat).
    /// kind=category tag, json=original serialized payload (the frontend branches · interprets by kind).
    Structured { kind: String, json: String },
    /// Queued input registry event (mirror of agent `OutputEvent::QueuedInput`). Shape = `{"type":"QueuedInput","op":{"kind":…}}`.
    ///
    /// ★The frontend accumulator reads this event sequence with **the same reduction rules** as the agent registry★ — the shared golden of the two sides is
    ///   `crates/engram-dashboard-agent/src/queued_input_golden.json`, and its event object is exactly the shape of `op`.
    /// ★`PROTOCOL_VERSION` is not bumped for this variant★ — the same judgment as [`StructuredEvent::TurnEnd`]
    ///   (one direction daemon→shell · an old daemon just does not send this event, nothing to misread).
    // ADR-0231
    QueuedInput { op: QueuedInputEvent },
}

/// Queued input registry event — mirror of agent `QueuedInputEvent`. Discriminator = `"kind"` (so it does not overlap with the outer envelope's `"type"`
/// — the same reason as [`TurnOutcome`]).
///
/// ★`Delivered` does not carry the body★ — the bubble body is the preceding `Queued`'s `text` (our local copy).
/// ★`AckUnavailable.delivered` is always filled when written to the ring (the agent core fills it)★ — one (id, body) pair for each item that event closes
///   as received. Even a ring window that lost `Queued` draws that bubble from this copy.
// ADR-0231
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "kind")]
#[ts(export)]
pub enum QueuedInputEvent {
    Queued {
        id: String,
        text: String,
    },
    CancelRequested {
        id: String,
    },
    /// Only `removed: true` is an outcome (cancelled) — `false` is material for telling the cause of the following vendor close.
    CancelAnswered {
        id: String,
        removed: bool,
    },
    CancelFailed {
        id: String,
    },
    /// Handover mark — `sent: true` = the link handed it to the vendor · `false` = put back to the held spot. Not an outcome (the row stays —
    ///   a handed-over row hides ✕). No-op for an id not in the list · the last one wins.
    HandedOver {
        id: String,
        sent: bool,
    },
    Delivered {
        id: String,
    },
    /// `Rejected` also erases the bubble drawn with that id.
    Dropped {
        id: String,
        cause: DropCause,
    },
    AckUnavailable {
        delivered: Vec<DeliveredCopy>,
    },
}

/// The cause of [`QueuedInputEvent::Dropped`] — one string on the wire (`"Withdrawn"` etc.).
/// ★Only `Unknown` leaves a revivable tombstone★ (a late `Delivered` wins).
// ADR-0231
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum DropCause {
    Withdrawn,
    Interrupted,
    AgentEnded,
    Rejected,
    Unknown,
}

/// The bubble copy [`QueuedInputEvent::AckUnavailable`] carries.
// ADR-0231
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct DeliveredCopy {
    pub id: String,
    pub text: String,
}

/// **How** a turn ended — the neutral vocabulary [`StructuredEvent::TurnEnd`] carries (mirror of agent `TurnOutcome`).
///
/// ★What is neutral is the **discriminator** — `detail` is not★ (ADR-0004): the counterpart protocol's state vocabulary
///   (values like `completed`·`failed`·`inProgress`) ends inside each backend decoder, and only these four
///   branches go out. So **the axis consumers branch on** has no backend name.
/// ★Instead, `detail` carries the sentence the counterpart made as is — that is this field's contract★: the failure reason is
///   the only information the counterpart gave (codex puts its own label like `serverOverloaded` and 「the sentence to put in
///   the next turn as is」 there), and translating it into neutral vocabulary would mean inventing meaning. So this field's grade is
///   **the same** as `message` of [`StructuredEvent::Error`] — a human-readable opaque string, and only length and
///   credential masking are the backend decoder's responsibility.
/// ★Consumer duty = only draw it★: parsing `detail` or branching on its content makes the frontend know
///   backend vocabulary at that moment, and the isolation really leaks. Branch only on the discriminator.
/// ★Do not fold `Unknown` into one of the three known ones★ — folding requires guessing the meaning of an unknown value, and if wrong
///   the screen draws a false outcome. The fact that it is unknown is itself carried.
/// ★self-describing serde★: internally-tagged (`#[serde(tag="kind")]`) — the outer envelope uses `"type"`, so
///   this one uses `"kind"` (so two discriminators do not overlap in the same object).
// ADR-0045
// ADR-0004
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "kind")]
#[ts(export)]
pub enum TurnOutcome {
    /// Normal end.
    Completed,
    /// Failure. `detail` = **the human-readable reason the counterpart made** (may be absent — when only the failure is known, without a reason).
    ///   ★Not neutral vocabulary — do not branch on it, only draw it★ (type doc).
    Failed { detail: Option<String> },
    /// The user interrupted — ★not a failure★.
    Interrupted,
    /// The outcome cannot be known (an unknown value, or none at all). The turn still counts as ended.
    Unknown,
}

/// The neutral category of a tool call — `category` of [`StructuredEvent::ToolCall`] (mirror of agent `ToolCategory`). On the wire,
/// one string (`"Read"` etc.).
///
/// ★Vendor tool names · item types do not come here★ (ADR-0004) — the decision ends inside each backend translator.
/// ★The frontend consumer reads an unknown word as `Other`★ — the screen holds up even if a newer daemon adds variants.
// ADR-0239
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum ToolCategory {
    Read,
    Search,
    List,
    Edit,
    Command,
    Web,
    Agent,
    Mcp,
    Other,
}

/// The neutral outcome of a tool call's end result — `outcome` of [`StructuredEvent::ToolResult`] (mirror of agent `ToolOutcome`). On the wire,
/// one string (`"Failed"` etc.).
///
/// - `Completed` = completed normally. ★No daemon carries it now★ — only failure · refusal come, and this word exists only as laid-down vocabulary.
/// - `Failed` = it ran and failed.
/// - `Declined` = it was not executed — a refusal not attributed to our rejection. The reason is unknown.
/// - `Refused` = it was not executed because the dashboard rejected the approval request.
///
/// ★Vendor end-state strings do not come here★ (ADR-0004). ★The frontend consumer reads an unknown word as no mark★ —
/// the screen holds up even if a newer daemon adds words.
// ADR-0241
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum ToolOutcome {
    Completed,
    Failed,
    Declined,
    Refused,
}

/// Payload of [`AgentEvent::Output`], which the daemon never sends — a shape left in the wire vocabulary, carried by no live path.
/// Live output goes out as binary frames (tag0 terminal bytes · tag1 [`StructuredEvent`], ADR-0045); `GetSnapshot` answers with
/// `SnapshotChunk`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum OutputChunk {
    /// Console raw bytes. Real terminal output travels in the codec's tag0 binary frame, not in this type.
    TerminalBytes(
        #[serde(with = "serde_bytes")]
        #[ts(type = "number[]")]
        Vec<u8>,
    ),
    TextDelta(String),
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
    ToolCall {
        name: String,
        args_json: String,
    },
    /// Arbitrary structured payload (forward-compat escape hatch).
    Structured {
        kind: String,
        json: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer::{PeerAgentsPc, PeerStateAgent};
    use crate::terminal::TerminalState;
    use uuid::Uuid;

    #[test]
    fn structured_event_roundtrip_all_variants() {
        let cases = vec![
            StructuredEvent::TextDelta {
                text: "hello".into(),
                turn_id: Some("t1".into()),
                message_id: None,
            },
            StructuredEvent::ToolCall {
                name: "read".into(),
                args_json: r#"{"path":"/x"}"#.into(),
                id: Some("call_1".into()),
                turn_id: None,
                message_id: Some("m1".into()),
                category: Some(ToolCategory::Read),
            },
            StructuredEvent::ToolCall {
                name: "x".into(),
                args_json: "{}".into(),
                id: None,
                turn_id: None,
                message_id: None,
                category: None,
            },
            StructuredEvent::ToolResult {
                id: "call_1".into(),
                outcome: ToolOutcome::Declined,
            },
            StructuredEvent::ToolOutput {
                id: "call_1".into(),
                text: "line 1\nline 2".into(),
            },
            StructuredEvent::Usage {
                input_tokens: 123,
                output_tokens: 456,
                turn_id: Some("t2".into()),
            },
            StructuredEvent::MessageDone {
                turn_id: Some("t3".into()),
                message_id: Some("m2".into()),
            },
            StructuredEvent::TurnEnd {
                turn_id: Some("t4".into()),
                outcome: TurnOutcome::Completed,
            },
            StructuredEvent::TurnEnd {
                turn_id: None,
                outcome: TurnOutcome::Failed {
                    detail: Some("model refused".into()),
                },
            },
            StructuredEvent::TurnEnd {
                turn_id: None,
                outcome: TurnOutcome::Failed { detail: None },
            },
            StructuredEvent::TurnEnd {
                turn_id: Some("t5".into()),
                outcome: TurnOutcome::Interrupted,
            },
            StructuredEvent::TurnEnd {
                turn_id: Some("t6".into()),
                outcome: TurnOutcome::Unknown,
            },
            StructuredEvent::Error {
                message: "stream error".into(),
            },
            StructuredEvent::Structured {
                kind: "custom".into(),
                json: r#"{"k":1}"#.into(),
            },
            StructuredEvent::QueuedInput {
                op: QueuedInputEvent::Dropped {
                    id: "u1".into(),
                    cause: DropCause::Unknown,
                },
            },
            StructuredEvent::QueuedInput {
                op: QueuedInputEvent::AckUnavailable {
                    delivered: vec![DeliveredCopy {
                        id: "u2".into(),
                        text: "hi".into(),
                    }],
                },
            },
        ];
        for ev in cases {
            let json = serde_json::to_string(&ev).expect("serialization succeeds");
            assert!(
                json.contains("\"type\""),
                "internally-tagged discriminator missing: {json}"
            );
            let back: StructuredEvent =
                serde_json::from_str(&json).expect("deserialization succeeds");
            assert_eq!(ev, back, "lossless round trip (zero field loss)");
        }
    }

    /// Whether optional turn_id/message_id restore exactly as None when they are None (swappability — fields codex/gemini
    /// cannot fill must not be filled with arbitrary values).
    #[test]
    fn structured_event_optional_fields_preserve_none() {
        let ev = StructuredEvent::TextDelta {
            text: "x".into(),
            turn_id: None,
            message_id: None,
        };
        let json = serde_json::to_string(&ev).unwrap();
        let back: StructuredEvent = serde_json::from_str(&json).unwrap();
        match back {
            StructuredEvent::TextDelta {
                turn_id,
                message_id,
                ..
            } => {
                assert!(turn_id.is_none() && message_id.is_none(), "None preserved");
            }
            _ => panic!("variant mismatch"),
        }
    }

    /// ★The frontend reads these characters as is — pin them with a golden★: envelope discriminator `"type"`, outcome discriminator `"kind"` (the same name would overlap
    /// in one object and the outcome would vanish).
    ///
    /// ★The neutrality pinned here is the **discriminator set**★ — the four the frontend branches on; backend vocabulary there turns this red. ★`detail` is not that axis★ — it carries
    /// the counterpart's sentence as is (the last assertion pins it); it is false that no backend vocabulary reaches the wire.
    #[test]
    fn turn_end_wire_shape_is_pinned_and_the_outcome_discriminant_is_neutral() {
        assert_eq!(
            serde_json::to_string(&StructuredEvent::TurnEnd {
                turn_id: Some("t1".into()),
                outcome: TurnOutcome::Interrupted,
            })
            .unwrap(),
            r#"{"type":"TurnEnd","turn_id":"t1","outcome":{"kind":"Interrupted"}}"#
        );
        assert_eq!(
            serde_json::to_string(&StructuredEvent::TurnEnd {
                turn_id: None,
                outcome: TurnOutcome::Failed {
                    detail: Some("boom".into())
                },
            })
            .unwrap(),
            r#"{"type":"TurnEnd","turn_id":null,"outcome":{"kind":"Failed","detail":"boom"}}"#
        );
        assert_eq!(
            serde_json::to_string(&StructuredEvent::TurnEnd {
                turn_id: None,
                outcome: TurnOutcome::Unknown,
            })
            .unwrap(),
            r#"{"type":"TurnEnd","turn_id":null,"outcome":{"kind":"Unknown"}}"#
        );

        // ★The discriminator set is the neutrality★ — a value outside the four means backend vocabulary on the frontend's branching axis
        //   (values read as `serde_json` emits them).
        let discriminants: Vec<String> = [
            TurnOutcome::Completed,
            TurnOutcome::Failed { detail: None },
            TurnOutcome::Interrupted,
            TurnOutcome::Unknown,
        ]
        .iter()
        .map(|o| {
            serde_json::to_value(o).unwrap()["kind"]
                .as_str()
                .expect("kind")
                .to_string()
        })
        .collect();
        assert_eq!(
            discriminants,
            ["Completed", "Failed", "Interrupted", "Unknown"]
        );

        // ★`detail` goes **as is** — contract, not defect★: the counterpart's failure reason is the only information, so translating it
        //   would invent meaning;
        //   consumers only draw it (type doc).
        let raw = "stream error (serverOverloaded) [willRetry]";
        assert_eq!(
            serde_json::to_string(&StructuredEvent::TurnEnd {
                turn_id: None,
                outcome: TurnOutcome::Failed {
                    detail: Some(raw.into())
                },
            })
            .unwrap(),
            format!(
                r#"{{"type":"TurnEnd","turn_id":null,"outcome":{{"kind":"Failed","detail":"{raw}"}}}}"#
            )
        );
    }

    // ── Tool category (ADR-0239) ──────────────────────────────────────────────────────────

    /// ★The frontend reads these characters as is — pin them with a golden★: the category is one string, a line from an old daemon without the field
    /// is still read (→ `None`), and `None` does not carry the field at all.
    // ADR-0239
    #[test]
    fn tool_call_category_wire_shape_is_pinned_and_absent_means_none() {
        let with = StructuredEvent::ToolCall {
            name: "Read".into(),
            args_json: "{}".into(),
            id: Some("c1".into()),
            turn_id: None,
            message_id: None,
            category: Some(ToolCategory::Search),
        };
        let json = serde_json::to_string(&with).unwrap();
        assert_eq!(
            json,
            r#"{"type":"ToolCall","name":"Read","args_json":"{}","id":"c1","turn_id":null,"message_id":null,"category":"Search"}"#
        );
        assert_eq!(
            serde_json::from_str::<StructuredEvent>(&json).unwrap(),
            with
        );

        let old = r#"{"type":"ToolCall","name":"Read","args_json":"{}","id":"c1","turn_id":null,"message_id":null}"#;
        let back: StructuredEvent =
            serde_json::from_str(old).expect("an old line without the field does not read");
        assert_eq!(
            back,
            StructuredEvent::ToolCall {
                name: "Read".into(),
                args_json: "{}".into(),
                id: Some("c1".into()),
                turn_id: None,
                message_id: None,
                category: None,
            }
        );
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            old,
            "None carried the field"
        );
    }

    /// ★The nine words travel as strings as is★ — the frontend reads these words through the generated `ToolCategory.ts`
    /// (`TOOL_CATEGORIES` in `structuredAccumulator.ts`).
    // ADR-0239
    #[test]
    fn every_tool_category_round_trips_as_its_own_name() {
        let all = [
            (ToolCategory::Read, "Read"),
            (ToolCategory::Search, "Search"),
            (ToolCategory::List, "List"),
            (ToolCategory::Edit, "Edit"),
            (ToolCategory::Command, "Command"),
            (ToolCategory::Web, "Web"),
            (ToolCategory::Agent, "Agent"),
            (ToolCategory::Mcp, "Mcp"),
            (ToolCategory::Other, "Other"),
        ];
        for (category, name) in all {
            let json = serde_json::to_string(&category).unwrap();
            assert_eq!(json, format!("\"{name}\""));
            assert_eq!(
                serde_json::from_str::<ToolCategory>(&json).unwrap(),
                category
            );
        }
    }

    // ── Tool end result (ADR-0241) ──────────────────────────────────────────────────────────

    /// ★The frontend accumulator reads these characters as is — pin them with a golden★: discriminator `"type"`, the outcome is one string.
    // ADR-0241
    #[test]
    fn tool_result_wire_shape_is_pinned() {
        for (outcome, want) in [
            (
                ToolOutcome::Failed,
                r#"{"type":"ToolResult","id":"i-1","outcome":"Failed"}"#,
            ),
            (
                ToolOutcome::Refused,
                r#"{"type":"ToolResult","id":"i-1","outcome":"Refused"}"#,
            ),
        ] {
            let ev = StructuredEvent::ToolResult {
                id: "i-1".into(),
                outcome,
            };
            let json = serde_json::to_string(&ev).unwrap();
            assert_eq!(json, want);
            assert_eq!(serde_json::from_str::<StructuredEvent>(&json).unwrap(), ev);
        }
    }

    /// ★The four words travel as strings as is★ — the frontend reads these words through the generated `ToolOutcome.ts`
    /// (`toolResultMark` in `structuredAccumulator.ts`).
    // ADR-0241
    #[test]
    fn every_tool_outcome_round_trips_as_its_own_name() {
        let all = [
            (ToolOutcome::Completed, "Completed"),
            (ToolOutcome::Failed, "Failed"),
            (ToolOutcome::Declined, "Declined"),
            (ToolOutcome::Refused, "Refused"),
        ];
        for (outcome, name) in all {
            let json = serde_json::to_string(&outcome).unwrap();
            assert_eq!(json, format!("\"{name}\""));
            assert_eq!(serde_json::from_str::<ToolOutcome>(&json).unwrap(), outcome);
        }
    }

    // ── Queued input registry events (ADR-0231) ────────────────────────────────────────────────

    /// ★The frontend accumulator reads these characters as is — pin them with a golden★: outer discriminator `"type"`, event discriminator
    /// `"kind"`, the cause is one string, the copy is an `{id,text}` array.
    #[test]
    fn queued_input_wire_shape_is_pinned() {
        let json = |op| serde_json::to_string(&StructuredEvent::QueuedInput { op }).unwrap();
        assert_eq!(
            json(QueuedInputEvent::Queued {
                id: "u1".into(),
                text: "hi".into()
            }),
            r#"{"type":"QueuedInput","op":{"kind":"Queued","id":"u1","text":"hi"}}"#
        );
        assert_eq!(
            json(QueuedInputEvent::CancelAnswered {
                id: "u1".into(),
                removed: false
            }),
            r#"{"type":"QueuedInput","op":{"kind":"CancelAnswered","id":"u1","removed":false}}"#
        );
        assert_eq!(
            json(QueuedInputEvent::HandedOver {
                id: "u1".into(),
                sent: true
            }),
            r#"{"type":"QueuedInput","op":{"kind":"HandedOver","id":"u1","sent":true}}"#
        );
        assert_eq!(
            json(QueuedInputEvent::Dropped {
                id: "u1".into(),
                cause: DropCause::AgentEnded
            }),
            r#"{"type":"QueuedInput","op":{"kind":"Dropped","id":"u1","cause":"AgentEnded"}}"#
        );
        assert_eq!(
            json(QueuedInputEvent::AckUnavailable {
                delivered: vec![DeliveredCopy {
                    id: "u2".into(),
                    text: "yo".into()
                }]
            }),
            r#"{"type":"QueuedInput","op":{"kind":"AckUnavailable","delivered":[{"id":"u2","text":"yo"}]}}"#
        );
        let causes: Vec<String> = [
            DropCause::Withdrawn,
            DropCause::Interrupted,
            DropCause::AgentEnded,
            DropCause::Rejected,
            DropCause::Unknown,
        ]
        .iter()
        .map(|c| {
            serde_json::to_value(c)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
        assert_eq!(
            causes,
            [
                "Withdrawn",
                "Interrupted",
                "AgentEnded",
                "Rejected",
                "Unknown"
            ]
        );
    }

    /// The event objects of the shared golden are exactly the wire `op` — the accumulator eats that object as `{type:"QueuedInput", op}`. If the golden
    /// is changed and a shape the wire cannot read comes in, this turns red (the file is in the agent crate — its home is next to the registry).
    #[test]
    fn the_shared_queued_input_golden_speaks_the_wire_shape() {
        let golden: serde_json::Value = serde_json::from_str(include_str!(
            "../../engram-dashboard-agent/src/queued_input_golden.json"
        ))
        .expect("golden JSON");
        let mut fed = 0;
        for case in golden["cases"].as_array().expect("cases") {
            for ev in case["events"].as_array().expect("events") {
                let op: QueuedInputEvent = serde_json::from_value(ev.clone())
                    .unwrap_or_else(|e| panic!("golden event the wire cannot read {ev}: {e}"));
                assert_eq!(
                    &serde_json::to_value(&op).unwrap(),
                    ev,
                    "lossless round trip"
                );
                fed += 1;
            }
        }
        assert!(fed > 0);
    }

    // ── Resume marker (ADR-0226), terminal facts (ADR-0564) and sizes (ADR-0567) of the subscribe response ──────────────────────────────────────────
    #[test]
    fn subscribe_ack_json_golden_carries_continues_conversation_pty_and_its_sizes() {
        let agent_id = Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap();
        let json = serde_json::to_string(&AgentEvent::SubscribeAck {
            agent_id,
            action: SubscribeAction::Reset,
            current_epoch: 7,
            oldest_seq: 1,
            latest_seq: 2,
            replay_from: 0,
            truncated: false,
            continues_conversation: true,
            pty: Some(PtyFacts {
                cols: 120,
                rows: 36,
                conpty: true,
            }),
            pty_sizes: vec![
                PtySizeFrom {
                    from_seq: 0,
                    cols: 80,
                    rows: 24,
                },
                PtySizeFrom {
                    from_seq: 2,
                    cols: 120,
                    rows: 36,
                },
            ],
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"SubscribeAck":{"agent_id":"11111111-1111-1111-1111-111111111111","action":"Reset","current_epoch":7,"oldest_seq":1,"latest_seq":2,"replay_from":0,"truncated":false,"continues_conversation":true,"pty":{"cols":120,"rows":36,"conpty":true},"pty_sizes":[{"from_seq":0,"cols":80,"rows":24},{"from_seq":2,"cols":120,"rows":36}]}}"#
        );
    }

    /// An old daemon knows none of the fields — its ack must not be refused, so that a new shell attaches to it.
    #[test]
    fn a_subscribe_ack_from_an_older_daemon_reads_as_not_continuing_and_without_pty_or_sizes() {
        let old = r#"{"SubscribeAck":{"agent_id":"11111111-1111-1111-1111-111111111111","action":"Resume","current_epoch":7,"oldest_seq":1,"latest_seq":2,"replay_from":1,"truncated":true}}"#;
        match serde_json::from_str::<AgentEvent>(old)
            .expect("an old ack without the field reads too")
        {
            AgentEvent::SubscribeAck {
                continues_conversation,
                truncated,
                current_epoch,
                pty,
                pty_sizes,
                ..
            } => {
                assert!(!continues_conversation, "missing field = not resuming");
                assert_eq!(pty, None, "missing field = nothing known of the terminal");
                assert_eq!(pty_sizes, [], "missing field = no sizes");
                assert!(truncated, "the remaining fields read as is");
                assert_eq!(current_epoch, 7);
            }
            other => panic!("must be SubscribeAck: {other:?}"),
        }
    }

    // ── Activation replies: launch block reasons · launch notices (TRD S25 §5-2 16) ──

    /// An agent row for the `Spawned` goldens, in the field order the wire writes.
    const SPAWNED_AGENT_JSON: &str = r#"{"id":"11111111-1111-1111-1111-111111111111","name":"worker","cwd":"C:/proj","status":{"type":"Running"},"cols":80,"rows":24,"epoch":7,"capabilities":{"input":{"raw":true,"message":false,"attachment":false},"output":{"terminal_bytes":true,"structured":false,"markdown":false,"tool_events":false,"usage":false},"control":{"resize":true,"interrupt":true,"cancel":false,"graceful_shutdown":false},"session":{"resume":false,"snapshot":true,"cwd_env":true},"model":{"select":false,"temperature":false,"max_tokens":false}}}"#;

    /// Without a block the failure keeps the old bytes, and an old daemon's failure reads as "not a block".
    #[test]
    fn an_error_without_a_launch_block_keeps_the_old_bytes() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let old = format!(r#"{{"Error":{{"request_id":"{nil}","message":"boom"}}}}"#);
        let event: AgentEvent = serde_json::from_str(&old).expect("an old failure decodes");
        let AgentEvent::Error { launch_blocked, .. } = &event else {
            panic!("Error expected: {event:?}");
        };
        assert_eq!(launch_blocked, &None);
        assert_eq!(serde_json::to_string(&event).unwrap(), old);
    }

    #[test]
    fn an_error_carries_the_launch_block_reasons_and_round_trips() {
        let blocked = serde_json::json!({
            "reasons": [
                {
                    "kind": "missing", "item": "rules/a.md", "via": ["team.yaml"],
                    "code": "not-found", "args": { "path": "rules/a.md" }, "line": 3
                },
                {
                    "kind": "conflict",
                    "items": [{ "item": "a.md", "via": [] }, { "item": "b.md", "via": ["x.yaml"] }],
                    "code": "same-name", "args": {}
                }
            ]
        });
        let event = AgentEvent::Error {
            request_id: Some(RequestId(Uuid::nil())),
            message: "launch blocked".into(),
            launch_blocked: blocked.as_object().cloned(),
            created_agent_id: None,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "Error": {
                    "request_id": "00000000-0000-0000-0000-000000000000",
                    "message": "launch blocked",
                    "launch_blocked": blocked
                }
            })
        );
        let back: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
    }

    /// Without notices the success keeps the old bytes, and an old daemon's success reads as "no notices".
    #[test]
    fn a_spawned_reply_without_notices_keeps_the_old_bytes() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let old = format!(r#"{{"Spawned":{{"request_id":"{nil}","agent":{SPAWNED_AGENT_JSON}}}}}"#);
        let event: AgentEvent = serde_json::from_str(&old).expect("an old success decodes");
        let AgentEvent::Spawned { notices, .. } = &event else {
            panic!("Spawned expected: {event:?}");
        };
        assert_eq!(notices, &None);
        assert_eq!(serde_json::to_string(&event).unwrap(), old);
    }

    #[test]
    fn a_spawned_reply_carries_its_notices_and_round_trips() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let notices = serde_json::json!([
            {
                "code": "skipped-field", "args": { "field": "model" }, "line": 4,
                "text": "Notice (skipped-field): intended behavior. Target — model"
            },
            { "code": "plain", "args": {}, "text": "Notice (plain): intended behavior." }
        ]);
        let mut json: serde_json::Value = serde_json::from_str(&format!(
            r#"{{"Spawned":{{"request_id":"{nil}","agent":{SPAWNED_AGENT_JSON}}}}}"#
        ))
        .unwrap();
        json["Spawned"]["notices"] = notices.clone();
        let event: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        let AgentEvent::Spawned {
            notices: Some(rows),
            ..
        } = &event
        else {
            panic!("Spawned with notices expected: {event:?}");
        };
        assert_eq!(&serde_json::Value::Array(rows.clone()), &notices);
        assert_eq!(serde_json::to_value(&event).unwrap(), json);
    }

    /// The acknowledgement token and the changed flag ride `Spawned` next to the notices; absent = `None` / `false`,
    /// so a success without them keeps the old bytes (`a_spawned_reply_without_notices_keeps_the_old_bytes`).
    // ADR-0491
    #[test]
    fn a_spawned_reply_carries_the_notice_token_and_the_changed_flag_and_round_trips() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let mut json: serde_json::Value = serde_json::from_str(&format!(
            r#"{{"Spawned":{{"request_id":"{nil}","agent":{SPAWNED_AGENT_JSON}}}}}"#
        ))
        .unwrap();
        json["Spawned"]["notice_token"] = serde_json::json!("t-1");
        json["Spawned"]["notices_changed"] = serde_json::json!(true);
        let event: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        let AgentEvent::Spawned {
            notices,
            notice_token,
            notices_changed,
            ..
        } = &event
        else {
            panic!("Spawned expected: {event:?}");
        };
        assert_eq!(notices, &None, "a changed empty set lists no notices");
        assert_eq!(notice_token.as_deref(), Some("t-1"));
        assert!(notices_changed);
        assert_eq!(serde_json::to_value(&event).unwrap(), json);

        let old = format!(r#"{{"Spawned":{{"request_id":"{nil}","agent":{SPAWNED_AGENT_JSON}}}}}"#);
        let AgentEvent::Spawned {
            notice_token,
            notices_changed,
            ..
        } = serde_json::from_str::<AgentEvent>(&old).unwrap()
        else {
            panic!("Spawned expected");
        };
        assert_eq!((notice_token, notices_changed), (None, false));
    }

    // ── Create-and-start: delivery request · created-asleep id (TRD S25 step 20) ──

    /// A create without `delivery` reads as withheld, and withheld keeps the bytes without the key.
    // ADR-0491
    #[test]
    fn a_spawn_by_cwd_without_the_delivery_key_reads_as_withheld_and_keeps_the_old_bytes() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let old = format!(
            r#"{{"SpawnByCwd":{{"cwd":"C:/proj","launch":{{"kind":"Harness","harness":"claude","extra_args":[]}},"request_id":"{nil}"}}}}"#
        );
        let cmd: AgentCommand = serde_json::from_str(&old).expect("an old create decodes");
        let AgentCommand::SpawnByCwd { delivery, .. } = &cmd else {
            panic!("SpawnByCwd expected: {cmd:?}");
        };
        assert_eq!(*delivery, SpawnDelivery::Withheld);
        assert_eq!(serde_json::to_string(&cmd).unwrap(), old);
    }

    /// Each mode is one word on the wire and comes back as itself.
    // ADR-0491
    #[test]
    fn a_spawn_by_cwd_delivery_mode_is_its_word_and_round_trips() {
        for (delivery, word) in [
            (SpawnDelivery::ReplyRecorded, "ReplyRecorded"),
            (SpawnDelivery::PopupAcknowledged, "PopupAcknowledged"),
        ] {
            let cmd = AgentCommand::SpawnByCwd {
                cwd: "C:/proj".into(),
                launch: Some(AgentSpawnCommand::Harness {
                    harness: "codex".into(),
                    mode: None,
                    extra_args: vec![],
                }),
                request_id: RequestId(Uuid::nil()),
                delivery,
            };
            let json = serde_json::to_value(&cmd).unwrap();
            assert_eq!(json["SpawnByCwd"]["delivery"], serde_json::json!(word));
            let back: AgentCommand = serde_json::from_value(json.clone()).unwrap();
            let AgentCommand::SpawnByCwd { delivery: read, .. } = &back else {
                panic!("SpawnByCwd expected: {back:?}");
            };
            assert_eq!(*read, delivery);
            assert_eq!(serde_json::to_value(&back).unwrap(), json);
        }
        let withheld: AgentCommand = serde_json::from_value(serde_json::json!({
            "SpawnByCwd": { "cwd": "C:/proj", "request_id": Uuid::nil(), "delivery": "Withheld" }
        }))
        .expect("the explicit word reads too");
        assert!(matches!(
            withheld,
            AgentCommand::SpawnByCwd {
                delivery: SpawnDelivery::Withheld,
                ..
            }
        ));
    }

    /// The launch union carried by the create packets and the profile wire (ADR-0441): a harness launch by id, its `mode`
    /// and `extra_args` optional on the way in (absent = the door's default · none) and `mode` left out on the way out
    /// when absent; a program launch.
    #[test]
    fn the_launch_union_reads_ids_with_optional_mode_and_extra_args() {
        let bare: AgentSpawnCommand =
            serde_json::from_str(r#"{"kind":"Harness","harness":"Codex"}"#)
                .expect("a bare harness launch");
        assert_eq!(
            bare,
            AgentSpawnCommand::Harness {
                harness: "Codex".into(),
                mode: None,
                extra_args: vec![],
            },
            "the wire carries the id as sent — the daemon folds it"
        );
        assert_eq!(
            serde_json::to_value(&bare).unwrap(),
            serde_json::json!({ "kind": "Harness", "harness": "Codex", "extra_args": [] })
        );
        let full = AgentSpawnCommand::Harness {
            harness: "claude".into(),
            mode: Some(crate::domain::AgentOutputFormat::StreamJson),
            extra_args: vec!["--x".into()],
        };
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!(json["mode"], "StreamJson");
        assert_eq!(
            serde_json::from_value::<AgentSpawnCommand>(json).unwrap(),
            full
        );
        let program: AgentSpawnCommand =
            serde_json::from_str(r#"{"kind":"Program","program":"cmd.exe","args":["/c"]}"#)
                .unwrap();
        assert!(matches!(program, AgentSpawnCommand::Program { .. }));
        for old in [
            r#"{"kind":"Claude","extra_args":[]}"#,
            r#"{"kind":"Shell","program":"cmd.exe","args":[]}"#,
        ] {
            assert!(
                serde_json::from_str::<AgentSpawnCommand>(old).is_err(),
                "{old}"
            );
        }
    }

    /// `HarnessesChanged` is a broadcast carrying only its revision.
    // ADR-0441
    #[test]
    fn harnesses_changed_carries_its_revision() {
        let json = serde_json::to_string(&AgentEvent::HarnessesChanged { revision: 7 }).unwrap();
        assert_eq!(json, r#"{"HarnessesChanged":{"revision":7}}"#);
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AgentEvent::HarnessesChanged { revision: 7 }));
    }

    /// `RuntimeChanged` is a broadcast carrying the whole runtime snapshot.
    // ADR-0469
    #[test]
    fn runtime_changed_carries_the_snapshot() {
        use crate::{RuntimeAdapterEntry, RuntimeEntry, RuntimeState};
        let entry = |state, path: Option<&str>| RuntimeEntry {
            state,
            reason: None,
            url: None,
            path: path.map(str::to_owned),
            bytes: None,
            total: None,
        };
        let snapshot = RuntimeSnapshot {
            revision: 3,
            node: entry(RuntimeState::Ready, Some("/rt/node")),
            adapters: vec![RuntimeAdapterEntry {
                plugin: "p".to_owned(),
                adapter: "a".to_owned(),
                entry: RuntimeEntry {
                    bytes: Some(5),
                    total: Some(9),
                    ..entry(RuntimeState::Downloading, None)
                },
            }],
        };
        let json = serde_json::to_string(&AgentEvent::RuntimeChanged {
            snapshot: snapshot.clone(),
        })
        .unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"RuntimeChanged":{"snapshot":{"revision":3,"#,
                r#""node":{"state":"Ready","reason":null,"url":null,"path":"/rt/node","bytes":null,"total":null},"#,
                r#""adapters":[{"plugin":"p","adapter":"a","entry":{"state":"Downloading","reason":null,"url":null,"#,
                r#""path":null,"bytes":5,"total":9}}]}}}"#,
            )
        );
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AgentEvent::RuntimeChanged { snapshot: s } if s == snapshot));
    }

    /// ★The frontend accumulator reads these characters as is★.
    // ADR-0475 decision 10
    #[test]
    fn tool_output_wire_shape_is_pinned() {
        let ev = StructuredEvent::ToolOutput {
            id: "i-1".into(),
            text: "a\"b".into(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(json, r#"{"type":"ToolOutput","id":"i-1","text":"a\"b"}"#);
        assert_eq!(serde_json::from_str::<StructuredEvent>(&json).unwrap(), ev);
    }

    /// ★The frontend reads these characters as is★.
    // ADR-0475
    #[test]
    fn the_preparing_status_wire_shape_is_pinned() {
        let status = crate::AgentStatus::Preparing {
            runtime: crate::RuntimeRef {
                plugin: "p".into(),
                adapter: "a".into(),
            },
        };
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(
            json,
            r#"{"type":"Preparing","runtime":{"plugin":"p","adapter":"a"}}"#
        );
        assert_eq!(
            serde_json::from_str::<crate::AgentStatus>(&json).unwrap(),
            status
        );
        assert_eq!(
            serde_json::to_string(&crate::RestoreOutcome::Preparing).unwrap(),
            r#"{"type":"Preparing"}"#
        );
    }

    /// An old daemon's failure has no `created_agent_id` and reads as "nothing created"; `None` keeps the old bytes.
    #[test]
    fn an_error_without_a_created_agent_keeps_the_old_bytes() {
        let nil = "00000000-0000-0000-0000-000000000000";
        let old = format!(r#"{{"Error":{{"request_id":"{nil}","message":"boom"}}}}"#);
        let event: AgentEvent = serde_json::from_str(&old).expect("an old failure decodes");
        let AgentEvent::Error {
            created_agent_id, ..
        } = &event
        else {
            panic!("Error expected: {event:?}");
        };
        assert_eq!(created_agent_id, &None);
        assert_eq!(serde_json::to_string(&event).unwrap(), old);
    }

    #[test]
    fn an_error_carries_the_created_agent_next_to_the_launch_block_and_round_trips() {
        let id = Uuid::from_u128(0x1111_1111_1111_1111_1111_1111_1111_1111);
        let blocked = serde_json::json!({ "reasons": [{ "kind": "missing", "item": "a", "via": [], "code": "c", "args": {} }] });
        let event = AgentEvent::Error {
            request_id: None,
            message: "INTERNAL: agent 'w' was created but did not start".into(),
            launch_blocked: blocked.as_object().cloned(),
            created_agent_id: Some(id),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "Error": {
                    "request_id": null,
                    "message": "INTERNAL: agent 'w' was created but did not start",
                    "launch_blocked": blocked,
                    "created_agent_id": "11111111-1111-1111-1111-111111111111"
                }
            })
        );
        let back: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
    }

    /// A reader that predates `created_agent_id` still decodes a frame carrying it — the enums take no
    /// `deny_unknown_fields`, so the key is dropped. Modeled as a local copy of the step-16 `Error` shape.
    #[test]
    fn a_reader_that_predates_the_created_agent_drops_the_key() {
        #[derive(Debug, serde::Deserialize)]
        enum OldEvent {
            Error {
                request_id: Option<RequestId>,
                message: String,
                #[serde(default)]
                launch_blocked: Option<serde_json::Map<String, serde_json::Value>>,
            },
        }
        let event = AgentEvent::Error {
            request_id: None,
            message: "asleep".into(),
            launch_blocked: None,
            created_agent_id: Some(Uuid::nil()),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("created_agent_id"), "{json}");
        let OldEvent::Error {
            request_id,
            message,
            launch_blocked,
        } = serde_json::from_str::<OldEvent>(&json).expect("an old reader decodes the new frame");
        assert_eq!(request_id, None);
        assert_eq!(message, "asleep");
        assert_eq!(launch_blocked, None);
    }

    /// ★The old preset wire does not decode — that is why v8 bumped the version★ (`PROTOCOL_VERSION`'s v8 entry). A daemon of this
    ///   version fails to parse an old shell's preset command; the version check cuts that pair before the handshake.
    #[test]
    fn the_retired_preset_wire_does_not_decode() {
        let nil = "00000000-0000-0000-0000-000000000000";
        for cmd in [
            format!(r#"{{"ListPresets":{{"request_id":"{nil}"}}}}"#),
            format!(r#"{{"CreatePreset":{{"cwd":"C:/proj","request_id":"{nil}"}}}}"#),
            format!(r#"{{"DeletePreset":{{"preset_id":"{nil}","request_id":"{nil}"}}}}"#),
            format!(
                r#"{{"RenamePreset":{{"preset_id":"{nil}","name":null,"request_id":"{nil}"}}}}"#
            ),
        ] {
            assert!(serde_json::from_str::<AgentCommand>(&cmd).is_err(), "{cmd}");
        }
        for ev in [
            format!(r#"{{"PresetList":{{"request_id":"{nil}","presets":[]}}}}"#),
            r#"{"PresetListUpdated":{"presets":[]}}"#.to_string(),
        ] {
            assert!(serde_json::from_str::<AgentEvent>(&ev).is_err(), "{ev}");
        }
    }

    // ADR-0426: the signal carries nothing — an empty object under its key, decoded back to the same bytes; adding it
    //   bumped the version to 9 (the v9 line of `PROTOCOL_VERSION`; the version pin is the last-listed-bump test below).
    #[test]
    fn library_changed_is_a_bare_event_that_round_trips() {
        let json = serde_json::to_string(&AgentEvent::LibraryChanged {}).unwrap();
        assert_eq!(json, r#"{"LibraryChanged":{}}"#);
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AgentEvent::LibraryChanged {}));
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
    }

    /// A stop without a condition keeps the bytes it had, and both conditions and both reasons go by their names.
    // ADR-0576
    #[test]
    fn a_conditional_kill_and_its_answer_json_golden_and_roundtrip() {
        const NIL: &str = "00000000-0000-0000-0000-000000000000";
        let kill = |unless_working, epoch| AgentCommand::Kill {
            agent_id: AgentId::nil(),
            request_id: RequestId(uuid::Uuid::nil()),
            unless_working,
            epoch,
        };
        for (command, fields) in [
            (kill(false, None), ""),
            (kill(true, None), r#","unless_working":true"#),
            (kill(false, Some(7)), r#","epoch":7"#),
        ] {
            let json = serde_json::to_string(&command).unwrap();
            assert_eq!(
                json,
                format!(r#"{{"Kill":{{"agent_id":"{NIL}","request_id":"{NIL}"{fields}}}}}"#)
            );
            let back: AgentCommand = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
        for (reason, word) in [
            (KillHeldReason::Working, "working"),
            (KillHeldReason::Replaced, "replaced"),
        ] {
            let json = serde_json::to_string(&AgentEvent::KillHeld {
                request_id: RequestId(uuid::Uuid::nil()),
                agent_id: AgentId::nil(),
                reason,
                epoch: 7,
            })
            .unwrap();
            assert_eq!(
                json,
                format!(
                    r#"{{"KillHeld":{{"request_id":"{NIL}","agent_id":"{NIL}","reason":"{word}","epoch":7}}}}"#
                )
            );
            let back: AgentEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
    }

    /// The version a bump changes on purpose — move it with the newest line of `PROTOCOL_VERSION`'s list (v19, S103).
    #[test]
    fn the_protocol_version_is_the_last_listed_bump() {
        assert_eq!(crate::PROTOCOL_VERSION, 19);
    }

    // ADR-0603
    #[test]
    fn the_terminal_commands_json_golden_and_roundtrip() {
        const NIL: &str = "00000000-0000-0000-0000-000000000000";
        let (id, request_id) = (TerminalId::nil(), RequestId(uuid::Uuid::nil()));
        let open = |shell, cwd, start| AgentCommand::OpenTerminal {
            id,
            shell,
            cwd,
            start,
            request_id,
        };
        for (command, wire) in [
            (
                open(ShellKind::PowerShell, None, false),
                format!(
                    r#"{{"OpenTerminal":{{"id":"{NIL}","shell":"PowerShell","start":false,"request_id":"{NIL}"}}}}"#
                ),
            ),
            (
                open(ShellKind::Cmd, Some("C:/work".into()), true),
                format!(
                    r#"{{"OpenTerminal":{{"id":"{NIL}","shell":"Cmd","cwd":"C:/work","start":true,"request_id":"{NIL}"}}}}"#
                ),
            ),
            (
                AgentCommand::ShowTerminal { id, request_id },
                format!(r#"{{"ShowTerminal":{{"id":"{NIL}","request_id":"{NIL}"}}}}"#),
            ),
            (
                AgentCommand::StartTerminal {
                    id,
                    after_epoch: None,
                    request_id,
                },
                format!(r#"{{"StartTerminal":{{"id":"{NIL}","request_id":"{NIL}"}}}}"#),
            ),
            (
                AgentCommand::StartTerminal {
                    id,
                    after_epoch: Some(7),
                    request_id,
                },
                format!(
                    r#"{{"StartTerminal":{{"id":"{NIL}","after_epoch":7,"request_id":"{NIL}"}}}}"#
                ),
            ),
            (
                AgentCommand::CloseTerminal { id, request_id },
                format!(r#"{{"CloseTerminal":{{"id":"{NIL}","request_id":"{NIL}"}}}}"#),
            ),
            (
                AgentCommand::TerminalsBusy {
                    ids: vec![id],
                    request_id,
                },
                format!(r#"{{"TerminalsBusy":{{"ids":["{NIL}"],"request_id":"{NIL}"}}}}"#),
            ),
            (
                AgentCommand::ListTerminals {},
                r#"{"ListTerminals":{}}"#.to_string(),
            ),
        ] {
            let json = serde_json::to_string(&command).unwrap();
            assert_eq!(json, wire);
            let back: AgentCommand = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
            match command.request_id_at() {
                RequestIdAt::Own(own) => assert_eq!(own, request_id, "{wire}"),
                RequestIdAt::Absent => assert!(matches!(command, AgentCommand::ListTerminals {})),
                RequestIdAt::InEnvelope(_) => panic!("{wire}"),
            }
        }
    }

    // ADR-0603
    #[test]
    fn the_terminal_list_and_the_answers_json_golden_and_roundtrip() {
        const NIL: &str = "00000000-0000-0000-0000-000000000000";
        let row = |state| TerminalInfo {
            id: TerminalId::nil(),
            shell: ShellKind::Cmd,
            cwd: "C:/work".into(),
            cols: 80,
            rows: 24,
            opened_at: 1_700_000_000_000,
            state,
        };
        let row_text = |state: &str| {
            format!(
                r#"{{"id":"{NIL}","shell":"Cmd","cwd":"C:/work","cols":80,"rows":24,"opened_at":1700000000000,"state":{state}}}"#
            )
        };
        let states = [
            (
                TerminalState::Running { epoch: 7 },
                r#"{"type":"Running","epoch":7}"#,
            ),
            (
                TerminalState::Ended {
                    epoch: 7,
                    code: Some(1),
                },
                r#"{"type":"Ended","epoch":7,"code":1}"#,
            ),
            (
                TerminalState::Ended {
                    epoch: 7,
                    code: None,
                },
                r#"{"type":"Ended","epoch":7,"code":null}"#,
            ),
            (
                TerminalState::Failed {
                    reason: "gone".into(),
                },
                r#"{"type":"Failed","reason":"gone"}"#,
            ),
            (TerminalState::Stored, r#"{"type":"Stored"}"#),
        ];
        let rows: Vec<String> = states.iter().map(|(_, text)| row_text(text)).collect();
        let request_id = RequestId(uuid::Uuid::nil());
        for (event, wire) in [
            (
                AgentEvent::TerminalListUpdated {
                    rev: 3,
                    terminals: states.iter().map(|(state, _)| row(state.clone())).collect(),
                },
                format!(
                    r#"{{"TerminalListUpdated":{{"rev":3,"terminals":[{}]}}}}"#,
                    rows.join(",")
                ),
            ),
            (
                AgentEvent::TerminalOpened {
                    request_id,
                    rev: 3,
                    terminal: row(TerminalState::Stored),
                },
                format!(
                    r#"{{"TerminalOpened":{{"request_id":"{NIL}","rev":3,"terminal":{}}}}}"#,
                    row_text(r#"{"type":"Stored"}"#)
                ),
            ),
            (
                AgentEvent::TerminalsBusy {
                    request_id,
                    ids: vec![TerminalId::nil()],
                },
                format!(r#"{{"TerminalsBusy":{{"request_id":"{NIL}","ids":["{NIL}"]}}}}"#),
            ),
        ] {
            let json = serde_json::to_string(&event).unwrap();
            assert_eq!(json, wire);
            let back: AgentEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
    }

    #[test]
    fn rename_profile_command_json_golden_and_roundtrip() {
        let cmd = AgentCommand::RenameProfile {
            profile_id: Uuid::nil(),
            name: Some("내 에이전트".into()), // hangul-ok
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"RenameProfile":{"profile_id":"00000000-0000-0000-0000-000000000000","name":"내 에이전트","request_id":"00000000-0000-0000-0000-000000000000"}}"#, // hangul-ok
            "RenameProfile wire shape does not match the golden"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            back,
            AgentCommand::RenameProfile { name: Some(ref n), .. } if n == "내 에이전트" // hangul-ok
        ));
    }

    #[test]
    fn set_envelope_format_command_json_golden_and_roundtrip() {
        let cmd = AgentCommand::SetEnvelopeFormat {
            format: EnvelopeFormat::Xml,
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"SetEnvelopeFormat":{"format":"xml","request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "SetEnvelopeFormat wire shape does not match the golden (format must be lowercase xml — invoke JSON contract)"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            back,
            AgentCommand::SetEnvelopeFormat {
                format: EnvelopeFormat::Xml,
                ..
            }
        ));

        let colon = AgentCommand::SetEnvelopeFormat {
            format: EnvelopeFormat::Colon,
            request_id: RequestId(Uuid::nil()),
        };
        let colon_json = serde_json::to_string(&colon).unwrap();
        assert_eq!(
            colon_json,
            r#"{"SetEnvelopeFormat":{"format":"colon","request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "the colon variant must be lowercase too"
        );
        let colon_back: AgentCommand = serde_json::from_str(&colon_json).unwrap();
        assert_eq!(colon_json, serde_json::to_string(&colon_back).unwrap());
    }

    #[test]
    fn envelope_format_default_is_xml_and_lowercase_deserializes() {
        assert_eq!(
            EnvelopeFormat::default(),
            EnvelopeFormat::Xml,
            "default envelope format = xml (ADR-0103 default flip — consistent with the daemon's operating default)"
        );
        let xml: EnvelopeFormat = serde_json::from_str(r#""xml""#).unwrap();
        assert_eq!(xml, EnvelopeFormat::Xml);
        let colon: EnvelopeFormat = serde_json::from_str(r#""colon""#).unwrap();
        assert_eq!(colon, EnvelopeFormat::Colon);
    }

    #[test]
    fn reparent_profile_command_json_golden_and_roundtrip() {
        let child = Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap();
        let parent = Uuid::parse_str("22222222-2222-2222-2222-222222222222").unwrap();

        let cmd = AgentCommand::ReparentProfile {
            child_id: child,
            parent_id: Some(parent),
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"ReparentProfile":{"child_id":"11111111-1111-1111-1111-111111111111","parent_id":"22222222-2222-2222-2222-222222222222","request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "ReparentProfile(Some) wire shape does not match the golden"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            back,
            AgentCommand::ReparentProfile { parent_id: Some(p), .. } if p == parent
        ));

        let clear = AgentCommand::ReparentProfile {
            child_id: child,
            parent_id: None,
            request_id: RequestId(Uuid::nil()),
        };
        let clear_json = serde_json::to_string(&clear).unwrap();
        assert_eq!(
            clear_json,
            r#"{"ReparentProfile":{"child_id":"11111111-1111-1111-1111-111111111111","parent_id":null,"request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "ReparentProfile(None) wire shape does not match the golden"
        );
        let clear_back: AgentCommand = serde_json::from_str(&clear_json).unwrap();
        assert!(matches!(
            clear_back,
            AgentCommand::ReparentProfile {
                parent_id: None,
                ..
            }
        ));
    }

    // ── Command bus registration wire (ADR-0155/0156) ─────────────────────────────────────────
    //
    // ★The registration item list field is raw JSON (ADR-0272 decision 3)★ — this measures only the packet's outer shape and that the
    //   field bytes cross as is. The item → bytes golden
    //   (with · without `agent_args`) and the hand-written TS guard live at the shell edge (`daemon_client::protocol_state` tests);
    //   unwrapping an old item missing `agent_args`
    //   is the daemon edge's (`connection_core` tests).

    const SPAWN_DECLS: &str = r#"[{"name":"agent.spawn","help":"{\"name\":\"agent.spawn\",\"effect\":\"Write\",\"since\":1}"}]"#;
    const MIXED_DECLS: &str = r#"[{"name":"slot.focus","help":"{}","agent_args":["agent","after_tab"]},{"name":"tab.focus","help":"{}"}]"#;

    /// A registration packet round-trips carrying the item list field — `owner` is a bare string, the field crosses **byte for byte** (relays do not open an item's `help`).
    #[test]
    fn register_commands_round_trips_declarations() {
        let cmd = AgentCommand::RegisterCommands {
            owner: OwnerToken::new("shell"),
            decls: raw_slot(SPAWN_DECLS),
            catalog_version: 1,
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"RegisterCommands":{"owner":"shell","decls":[{"name":"agent.spawn","help":"{\"name\":\"agent.spawn\",\"effect\":\"Write\",\"since\":1}"}],"catalog_version":1,"request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "RegisterCommands wire shape does not match the golden (owner is a bare string, help is a whole string)"
        );

        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        match back {
            AgentCommand::RegisterCommands { owner, decls, .. } => {
                assert_eq!(owner.as_str(), "shell");
                assert_eq!(
                    decls.get(),
                    SPAWN_DECLS,
                    "the raw field crosses byte for byte"
                );
            }
            other => panic!("variant mismatch: {other:?}"),
        }
    }

    /// The diff splits into `added` (with shape) + `removed` (names only) — merging the two into one shape would require inventing
    /// a nonexistent `help` when removing.
    #[test]
    fn update_commands_carries_added_shapes_and_removed_names() {
        let cmd = AgentCommand::UpdateCommands {
            owner: OwnerToken::new("shell"),
            added: raw_slot(r#"[{"name":"chat.get","help":"{}"}]"#),
            removed: vec!["chat.reset".into()],
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"UpdateCommands":{"owner":"shell","added":[{"name":"chat.get","help":"{}"}],"removed":["chat.reset"],"request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "UpdateCommands wire shape does not match the golden"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());
    }

    /// ★Old items without the agent-reference field (ADR-0308) and new items with it cross through the same raw field★ — an empty field is left out on the wire, so the goldens above
    /// stand; reading the missing field as empty is the daemon edge's job (`connection_core`'s `an_old_register_slot_unpacks_to_no_agent_args`).
    #[test]
    fn decl_agent_args_are_optional_on_the_wire() {
        let old_decls = r#"[{"name":"tab.focus","help":"{}"}]"#;
        let old = format!(
            r#"{{"RegisterCommands":{{"owner":"shell","decls":{old_decls},"catalog_version":1,"request_id":"00000000-0000-0000-0000-000000000000"}}}}"#
        );
        match serde_json::from_str::<AgentCommand>(&old).expect("old packet") {
            AgentCommand::RegisterCommands { decls, .. } => assert_eq!(decls.get(), old_decls),
            other => panic!("variant mismatch: {other:?}"),
        }

        let cmd = AgentCommand::UpdateCommands {
            owner: OwnerToken::new("shell"),
            added: raw_slot(
                r#"[{"name":"slot.focus","help":"{}","agent_args":["agent","after_tab"]}]"#,
            ),
            removed: vec![],
            request_id: RequestId(Uuid::nil()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"UpdateCommands":{"owner":"shell","added":[{"name":"slot.focus","help":"{}","agent_args":["agent","after_tab"]}],"removed":[],"request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            "with marks, they are carried in declaration order"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());
    }

    #[test]
    fn register_commands_json_golden_carries_agent_args() {
        let cmd = AgentCommand::RegisterCommands {
            owner: OwnerToken::new("shell"),
            decls: raw_slot(MIXED_DECLS),
            catalog_version: 1,
            request_id: RequestId(Uuid::nil()),
        };
        let golden = r#"{"RegisterCommands":{"owner":"shell","decls":[{"name":"slot.focus","help":"{}","agent_args":["agent","after_tab"]},{"name":"tab.focus","help":"{}"}],"catalog_version":1,"request_id":"00000000-0000-0000-0000-000000000000"}}"#;
        assert_eq!(
            serde_json::to_string(&cmd).unwrap(),
            golden,
            "RegisterCommands packet outer shape does not match the golden — the item shape is guarded by the shell's \
             `command_decl_json_golden_with_and_without_agent_args`"
        );
        match serde_json::from_str::<AgentCommand>(golden).unwrap() {
            AgentCommand::RegisterCommands {
                owner,
                decls,
                catalog_version,
                request_id,
            } => {
                assert_eq!(owner.as_str(), "shell");
                assert_eq!(
                    decls.get(),
                    MIXED_DECLS,
                    "the raw field crosses byte for byte"
                );
                assert_eq!(catalog_version, 1);
                assert_eq!(request_id, RequestId(Uuid::nil()));
            }
            other => panic!("variant mismatch: {other:?}"),
        }
    }

    /// ★The item list field also checks only "is it valid JSON"★ (ADR-0272 decisions 3 · 6) — a wrong-shape list must still decode as a packet for the edge
    /// (daemon = refuse with the packet's `request_id` · webview = invoke failure).
    #[test]
    fn the_decl_slots_take_any_json_but_reject_non_json() {
        let nil = "00000000-0000-0000-0000-000000000000";
        for decls in [r#"[{"name":1}]"#, r#"{"name":"tab.focus"}"#, "null"] {
            let registered: AgentCommand = serde_json::from_str(&format!(
                r#"{{"RegisterCommands":{{"owner":"shell","decls":{decls},"catalog_version":1,"request_id":"{nil}"}}}}"#
            ))
            .expect("a list with the wrong shape must still decode as a RegisterCommands packet");
            let AgentCommand::RegisterCommands { decls: carried, .. } = registered else {
                panic!("must be RegisterCommands");
            };
            assert_eq!(carried.get(), decls);

            let updated: AgentCommand = serde_json::from_str(&format!(
                r#"{{"UpdateCommands":{{"owner":"shell","added":{decls},"removed":[],"request_id":"{nil}"}}}}"#
            ))
            .expect("a list with the wrong shape must still decode as an UpdateCommands packet");
            let AgentCommand::UpdateCommands { added: carried, .. } = updated else {
                panic!("must be UpdateCommands");
            };
            assert_eq!(carried.get(), decls);
        }
        assert!(serde_json::from_str::<AgentCommand>(&format!(
            r#"{{"RegisterCommands":{{"owner":"shell","decls":,"catalog_version":1,"request_id":"{nil}"}}}}"#
        ))
        .is_err());
        assert!(
            serde_json::from_str::<AgentCommand>(&format!(
                r#"{{"UpdateCommands":{{"owner":"shell","removed":[],"request_id":"{nil}"}}}}"#
            ))
            .is_err(),
            "a packet without the list field is refused"
        );
    }

    /// Query round trip; bakes `available=false` in too — the daemon does not emit it (ADR-0150 decision 3), but the contract carries both values and this keeps the field from silently disappearing.
    #[test]
    fn list_commands_and_command_list_round_trip() {
        let req = AgentCommand::ListCommands {
            request_id: RequestId(Uuid::nil()),
        };
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            r#"{"ListCommands":{"request_id":"00000000-0000-0000-0000-000000000000"}}"#
        );

        let reply = AgentEvent::CommandList {
            request_id: RequestId(Uuid::nil()),
            entries: vec![
                CommandListEntry {
                    name: "agent.spawn".into(),
                    help: "{}".into(),
                    available: true,
                },
                CommandListEntry {
                    name: "tab.create".into(),
                    help: "{}".into(),
                    available: false,
                },
            ],
        };
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            json,
            r#"{"CommandList":{"request_id":"00000000-0000-0000-0000-000000000000","entries":[{"name":"agent.spawn","help":"{}","available":true},{"name":"tab.create","help":"{}","available":false}]}}"#,
            "CommandList wire shape does not match the golden"
        );
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());
    }

    // ── Queued input list wire (ADR-0231) — the frontend · shell read these characters as is ─────────────
    const NIL: &str = "00000000-0000-0000-0000-000000000000";

    #[test]
    fn queued_input_commands_json_golden_and_roundtrip() {
        let list = AgentCommand::ListQueuedInputs {
            agent_id: Uuid::nil(),
            request_id: RequestId(Uuid::nil()),
        };
        let cancel = AgentCommand::CancelQueuedInput {
            agent_id: Uuid::nil(),
            input_id: "q1".into(),
            request_id: RequestId(Uuid::nil()),
        };
        for (cmd, golden) in [
            (
                list,
                format!(r#"{{"ListQueuedInputs":{{"agent_id":"{NIL}","request_id":"{NIL}"}}}}"#),
            ),
            (
                cancel,
                format!(
                    r#"{{"CancelQueuedInput":{{"agent_id":"{NIL}","input_id":"q1","request_id":"{NIL}"}}}}"#
                ),
            ),
        ] {
            let json = serde_json::to_string(&cmd).unwrap();
            assert_eq!(
                json, golden,
                "queued input command wire shape does not match the golden"
            );
            let back: AgentCommand = serde_json::from_str(&json).unwrap();
            assert_eq!(json, serde_json::to_string(&back).unwrap());
        }
    }

    /// The row shape · words are the same as the bus `agent.listQueuedInputs` row — only cancel-pending rows carry the two fields (`answer`·`vendor_closed`),
    /// the rest `cancel: null`. `as_of_seq` is a JSON number (the frontend binding is `number | null` too).
    #[test]
    fn queued_inputs_reply_json_golden_and_roundtrip() {
        let reply = AgentEvent::QueuedInputs {
            request_id: RequestId(Uuid::nil()),
            agent_id: Uuid::nil(),
            inputs: vec![
                QueuedInputRow {
                    id: "q1".into(),
                    text: "first".into(),
                    state: "queued".into(),
                    cancel: None,
                },
                QueuedInputRow {
                    id: "q2".into(),
                    text: "second".into(),
                    state: "cancelling".into(),
                    cancel: Some(QueuedInputCancel {
                        answer: "not_removed".into(),
                        vendor_closed: true,
                    }),
                },
            ],
            as_of_seq: Some(7),
            epoch: 3,
            stopped_after_error: true,
        };
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            json,
            format!(
                r#"{{"QueuedInputs":{{"request_id":"{NIL}","agent_id":"{NIL}","inputs":[{{"id":"q1","text":"first","state":"queued","cancel":null}},{{"id":"q2","text":"second","state":"cancelling","cancel":{{"answer":"not_removed","vendor_closed":true}}}}],"as_of_seq":7,"epoch":3,"stopped_after_error":true}}}}"#
            ),
            "QueuedInputs wire shape does not match the golden"
        );
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());

        let empty = AgentEvent::QueuedInputs {
            request_id: RequestId(Uuid::nil()),
            agent_id: Uuid::nil(),
            inputs: vec![],
            as_of_seq: None,
            epoch: 0,
            stopped_after_error: false,
        };
        assert_eq!(
            serde_json::to_string(&empty).unwrap(),
            format!(
                r#"{{"QueuedInputs":{{"request_id":"{NIL}","agent_id":"{NIL}","inputs":[],"as_of_seq":null,"epoch":0,"stopped_after_error":false}}}}"#
            ),
            "an incarnation with no list event yet = as_of_seq null"
        );
    }

    #[test]
    fn queued_input_cancel_reply_json_golden_and_roundtrip() {
        let reply = AgentEvent::QueuedInputCancelReply {
            request_id: RequestId(Uuid::nil()),
            agent_id: Uuid::nil(),
            input_id: "q1".into(),
            outcome: "requested".into(),
        };
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            json,
            format!(
                r#"{{"QueuedInputCancelReply":{{"request_id":"{NIL}","agent_id":"{NIL}","input_id":"q1","outcome":"requested"}}}}"#
            ),
            "QueuedInputCancelReply wire shape does not match the golden"
        );
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());
    }

    /// `input_id` has no default — a missing cancel is not absorbed into something like 「the most recent」 but bounced.
    #[test]
    fn queued_input_commands_reject_missing_fields() {
        for json in [
            format!(r#"{{"CancelQueuedInput":{{"agent_id":"{NIL}","request_id":"{NIL}"}}}}"#),
            format!(r#"{{"CancelQueuedInput":{{"agent_id":"{NIL}","input_id":"q1"}}}}"#),
            format!(r#"{{"ListQueuedInputs":{{"agent_id":"{NIL}"}}}}"#),
        ] {
            assert!(
                serde_json::from_str::<AgentCommand>(&json).is_err(),
                "a missing field must not be absorbed into a default: {json}"
            );
        }
    }

    /// A packet missing `request_id` **must be refused**: `RequestId::default()` mints a new v4, so `#[serde(default)]` would silently create an unpaired correlation key (the reply
    /// would never attach).
    #[test]
    fn registration_variants_reject_missing_request_id() {
        for json in [
            r#"{"RegisterCommands":{"owner":"shell","decls":[],"catalog_version":1}}"#,
            r#"{"UpdateCommands":{"owner":"shell","added":[],"removed":[]}}"#,
            r#"{"ListCommands":{}}"#,
        ] {
            assert!(
                serde_json::from_str::<AgentCommand>(json).is_err(),
                "a missing request_id must not be absorbed into a default: {json}"
            );
        }
    }

    #[test]
    fn agent_profile_wire_roundtrip_includes_parent_id() {
        use crate::domain::{AgentProfile as WireProfile, RestartPolicy};

        let parent = Uuid::parse_str("33333333-3333-3333-3333-333333333333").unwrap();
        let mk = |parent_id: Option<Uuid>| WireProfile {
            id: Uuid::nil(),
            name: "p".into(),
            display_name: None,
            parent_id,
            command: AgentSpawnCommand::Program {
                program: "cmd.exe".into(),
                args: vec![],
            },
            cwd: "C:/proj".into(),
            env: vec![],
            backend_session_id: None,
            old_session_ids: vec![],
            epoch: 0,
            auto_restore: true,
            restart_policy: RestartPolicy::Always,
            restart_count: 0,
            failed_reason: None,
            last_failure: None,
            last_failure_reason: None,
            created_at: 1,
            last_active: 1,
            last_start_at: None,
        };

        for parent_id in [Some(parent), None] {
            let p = mk(parent_id);
            let json = serde_json::to_string(&p).unwrap();
            let back: WireProfile = serde_json::from_str(&json).unwrap();
            assert_eq!(
                back.parent_id, parent_id,
                "parent_id preserved in round trip"
            );
            assert_eq!(json, serde_json::to_string(&back).unwrap());
        }

        let legacy = r#"{
            "id": "00000000-0000-0000-0000-000000000000",
            "name": "legacy",
            "command": { "kind": "Program", "program": "cmd.exe", "args": [] },
            "cwd": "C:/proj",
            "env": [],
            "backend_session_id": null,
            "old_session_ids": [],
            "epoch": 0,
            "auto_restore": true,
            "restart_policy": "Always",
            "restart_count": 0,
            "failed_reason": null,
            "created_at": 1,
            "last_active": 1,
            "last_start_at": null
        }"#;
        let p: WireProfile =
            serde_json::from_str(legacy).expect("deserialize wire without parent_id");
        assert_eq!(p.parent_id, None, "parent_id absent → None (root)");
        assert_eq!(
            p.last_failure, None,
            "last_failure absent → None (ADR-0172 additive — old wire must pass as is so there is no version bump)"
        );
    }

    /// ★Protects old peers when the vocabulary grows★: one unknown kind string must not break decoding of the **whole** `AgentProfile` message (the profile would vanish
    /// from the screen). Pairs with the frontend's `table[kind] ?? Other`.
    // ADR-0172
    #[test]
    fn an_unknown_failure_kind_is_absorbed_instead_of_failing_the_whole_profile() {
        use crate::domain::{AgentFailureKind, AgentProfile as WireProfile};

        let with_future_kind = r#"{
            "id": "00000000-0000-0000-0000-000000000000",
            "name": "future",
            "command": { "kind": "Program", "program": "cmd.exe", "args": [] },
            "cwd": "C:/proj",
            "env": [],
            "backend_session_id": null,
            "old_session_ids": [],
            "epoch": 0,
            "auto_restore": true,
            "restart_policy": "Always",
            "restart_count": 0,
            "failed_reason": null,
            "last_failure": "SomeKindFromANewerDaemon",
            "created_at": 1,
            "last_active": 1,
            "last_start_at": null
        }"#;
        let p: WireProfile = serde_json::from_str(with_future_kind)
            .expect("an unknown kind must not break the message");
        assert_eq!(
            p.name, "future",
            "the rest of the profile's fields remain intact"
        );
        assert_eq!(
            p.last_failure,
            Some(AgentFailureKind::Other),
            "an unknown kind is absorbed into `Other` (retriable = fail-open)"
        );

        // Known vocabulary passes as is (the absorption does not squash everything).
        let known = with_future_kind.replace("SomeKindFromANewerDaemon", "NoConversationToResume");
        let p: WireProfile = serde_json::from_str(&known).expect("known kind");
        assert_eq!(
            p.last_failure,
            Some(AgentFailureKind::NoConversationToResume)
        );

        // ★Absorption is open only to **unknown strings**★: if it swallowed format violations too, a broken value would turn into `Other` and
        //   a failure message would show on an item with no failure (fabrication, not absorption).
        for bad in ["42", "[]", "{}", "true"] {
            let broken = with_future_kind.replace("\"SomeKindFromANewerDaemon\"", bad);
            assert!(
                serde_json::from_str::<WireProfile>(&broken).is_err(),
                "non-string {bad} is not subject to absorption"
            );
        }
    }

    /// ★The wire vocabulary and the **generated TS union** must be the same★: ts-rs builds the frontend type, `as_wire_str` builds the JSON; if they diverge the frontend table
    /// absorbs every value into `Other`.
    ///
    /// ★Do not write the vocabulary again inside the test (it would measure nothing)★: one side comes from the generated file, the other from the macro's `stringify!` list.
    // ADR-0172
    #[test]
    fn failure_kind_vocabulary_matches_the_generated_ts_union() {
        use crate::domain::AgentFailureKind;

        // Extract the union members from the generated file (the side ts-rs made from variant names).
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/bindings/AgentFailureKind.ts");
        let src = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("must read the generated binding ({path}): {e}"));
        let decl = src
            .lines()
            .find(|l| l.starts_with("export type AgentFailureKind"))
            .expect("union declaration line");
        // `export type X = "A" | "B";` → the odd pieces are the members.
        let ts_members: Vec<&str> = decl.split('"').skip(1).step_by(2).collect();

        let wire_names: Vec<&str> = AgentFailureKind::wire_names().collect();
        assert_eq!(
            ts_members, wire_names,
            "the TS union and the wire vocabulary diverged — values the frontend receives are not in the table, so all fold into `Other`"
        );

        // And that vocabulary actually round-trips (serialized string = that name, deserialized = that variant).
        for (kind, name) in AgentFailureKind::all() {
            assert_eq!(serde_json::to_string(kind).unwrap(), format!("\"{name}\""));
            assert_eq!(
                &serde_json::from_str::<AgentFailureKind>(&format!("\"{name}\"")).unwrap(),
                kind,
                "the round trip must hold"
            );
        }
    }

    /// ★Values containing escapes must decode too★: a borrowed `&str` broke the **whole** `AgentProfile` message on a single `"Other"`, and the src-tauri receiver silently
    /// discarded it (symptom: the tree never changes).
    // ADR-0172
    #[test]
    fn an_escaped_failure_kind_string_still_decodes() {
        use crate::domain::AgentFailureKind;

        // `O` = 'O' — same value, only the encoding is an escape.
        let escaped = r#""Other""#;
        assert_eq!(
            serde_json::from_str::<AgentFailureKind>(escaped).expect("escapes decode too"),
            AgentFailureKind::Other
        );

        // An unknown word + escape combination also falls into absorption (not an error).
        let unknown_escaped = r#""SomeKindFromANewerDaemon""#;
        assert_eq!(
            serde_json::from_str::<AgentFailureKind>(unknown_escaped).expect("absorbed"),
            AgentFailureKind::Other
        );

        // The owned value path (`from_value`) is the same — the borrowed `&str` failed here too.
        let owned = serde_json::Value::String("SpawnFailed".to_string());
        assert_eq!(
            serde_json::from_value::<AgentFailureKind>(owned).expect("from_value path"),
            AgentFailureKind::SpawnFailed
        );
    }

    // ── Command bus wire contract (step 2 of ADR-0155 decision 3) ─────────────────────────────────
    //
    // ★These goldens guard the hand-written `#[ts(type = …)]`★ — the envelope types belong to the tool crate (no ts-rs derive), so the TS
    //   field is written by hand and silently stays
    //   as is when the Rust shape changes; the actual JSON is pinned here.
    //
    // ★The envelope · reply fields are raw JSON (ADR-0272 decision 3; the registration list follows the same rule)★ — packet goldens are
    //   byte literals and only "crosses byte for byte"
    //   is measured inside the raw field. Envelope · reply struct → bytes goldens (against the hand-written TS field) live at the
    //   unwrapping edge with the same literals
    //   (shell `daemon_client::protocol_state`, daemon `connection_core` tests).
    //
    // ★One literal used **together** by the relay leg and the sender leg is intended★ — same fields · same shape in both legs is the
    //   contract (TRD §3-2 symmetry).

    const NIL_ENVELOPE: &str = r#"{"name":"tab.create","request_id":"00000000-0000-0000-0000-000000000000","owner":"shell","proto_ver":1,"args":{"window":"main"}}"#;
    const NIL_FAILED_REPLY: &str = r#"{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Err":{"code":"NOT_FOUND","message":"no view 'x'","retry":"never"}}}"#;
    const NIL_OK_REPLY: &str = r#"{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Ok":{"view_id":"v1"}}}"#;

    fn raw_slot(json: &str) -> Box<RawValue> {
        RawValue::from_string(json.to_string()).expect("the field literal is valid JSON")
    }

    fn nil_envelope() -> Box<RawValue> {
        raw_slot(NIL_ENVELOPE)
    }

    #[test]
    fn command_request_json_golden_and_roundtrip() {
        let ev = AgentEvent::CommandRequest {
            envelope: nil_envelope(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(
            json,
            r#"{"CommandRequest":{"envelope":{"name":"tab.create","request_id":"00000000-0000-0000-0000-000000000000","owner":"shell","proto_ver":1,"args":{"window":"main"}}}}"#,
            "CommandRequest packet outer shape does not match the golden — the envelope shape is guarded by the shell's \
             `the_envelope_slot_unpacks_to_the_bus_envelope_byte_for_byte` · the daemon's \
             `the_relay_repacks_the_envelope_into_the_golden_bytes`"
        );
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        let AgentEvent::CommandRequest { envelope } = &back else {
            panic!("must decode as CommandRequest");
        };
        assert_eq!(
            envelope.get(),
            NIL_ENVELOPE,
            "the raw field crosses byte for byte"
        );
    }

    /// ★The packet checks only "is it valid JSON", not the envelope shape★ (ADR-0272 decisions 3 · 6): a wrong-shape envelope must still decode for the edge to handle
    /// (shell = no request number · daemon = `Error{request_id: None}`); a non-JSON field is refused with the whole packet.
    #[test]
    fn the_envelope_slot_takes_any_json_but_rejects_non_json() {
        for envelope in [r#"{"name":1}"#, "[]", "null", r#""tab.create""#] {
            let sent: AgentCommand =
                serde_json::from_str(&format!(r#"{{"Command":{{"envelope":{envelope}}}}}"#))
                    .expect(
                        "an envelope with the wrong shape must still decode as a Command packet",
                    );
            let AgentCommand::Command { envelope: carried } = sent else {
                panic!("must be Command");
            };
            assert_eq!(carried.get(), envelope);

            let delivered: AgentEvent = serde_json::from_str(&format!(
                r#"{{"CommandRequest":{{"envelope":{envelope}}}}}"#
            ))
            .expect(
                "an envelope with the wrong shape must still decode as a CommandRequest packet",
            );
            let AgentEvent::CommandRequest { envelope: carried } = delivered else {
                panic!("must be CommandRequest");
            };
            assert_eq!(carried.get(), envelope);
        }
        assert!(serde_json::from_str::<AgentCommand>(r#"{"Command":{"envelope":}}"#).is_err());
        assert!(
            serde_json::from_str::<AgentCommand>(r#"{"Command":{}}"#).is_err(),
            "a packet without the envelope field is refused"
        );
    }

    #[test]
    fn command_outcome_json_golden_and_roundtrip() {
        for (reply, golden) in [
            (
                NIL_FAILED_REPLY,
                r#"{"CommandOutcome":{"reply":{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Err":{"code":"NOT_FOUND","message":"no view 'x'","retry":"never"}}}}}"#,
            ),
            (
                NIL_OK_REPLY,
                r#"{"CommandOutcome":{"reply":{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Ok":{"view_id":"v1"}}}}}"#,
            ),
        ] {
            let json = serde_json::to_string(&AgentCommand::CommandOutcome {
                reply: raw_slot(reply),
            })
            .unwrap();
            assert_eq!(
                json, golden,
                "CommandOutcome packet outer shape does not match the golden — the reply shape is guarded by the shell's \
                 `the_reply_slot_unpacks_to_the_bus_reply_byte_for_byte` · the daemon's \
                 `the_relay_repacks_the_reply_into_the_golden_bytes`"
            );
            let back: AgentCommand = serde_json::from_str(&json).unwrap();
            let AgentCommand::CommandOutcome { reply: carried } = &back else {
                panic!("must decode as CommandOutcome");
            };
            assert_eq!(carried.get(), reply, "the raw field crosses byte for byte");
        }
    }

    /// ★The reply field also checks only "is it valid JSON"★ (ADR-0272 decisions 3 · 6) — a wrong-shape reply must still decode for the edge (shell = no request number ·
    /// daemon = `Error{request_id: None}`). The tolerance the TS field advertises is measured at the unwrapping edge (daemon `the_outcome_slot_accepts_everything_its_ts_type_advertises`).
    #[test]
    fn the_reply_slot_takes_any_json_but_rejects_non_json() {
        for reply in [
            r#"{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Err":{"detail":{"n":1}}}}"#,
            r#"{"request_id":"not-a-uuid"}"#,
            "[]",
            "null",
        ] {
            let sent: AgentCommand =
                serde_json::from_str(&format!(r#"{{"CommandOutcome":{{"reply":{reply}}}}}"#))
                    .expect(
                        "a reply with the wrong shape must still decode as a CommandOutcome packet",
                    );
            let AgentCommand::CommandOutcome { reply: carried } = sent else {
                panic!("must be CommandOutcome");
            };
            assert_eq!(carried.get(), reply);

            let answered: AgentEvent = serde_json::from_str(&format!(
                r#"{{"CommandReply":{{"reply":{reply}}}}}"#
            ))
            .expect("a reply with the wrong shape must still decode as a CommandReply packet");
            let AgentEvent::CommandReply { reply: carried } = answered else {
                panic!("must be CommandReply");
            };
            assert_eq!(carried.get(), reply);
        }
        assert!(serde_json::from_str::<AgentEvent>(r#"{"CommandReply":{"reply":}}"#).is_err());
        assert!(
            serde_json::from_str::<AgentCommand>(r#"{"CommandOutcome":{}}"#).is_err(),
            "a packet without the reply field is refused"
        );
    }

    #[test]
    fn command_json_golden_and_roundtrip() {
        let cmd = AgentCommand::Command {
            envelope: nil_envelope(),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"Command":{"envelope":{"name":"tab.create","request_id":"00000000-0000-0000-0000-000000000000","owner":"shell","proto_ver":1,"args":{"window":"main"}}}}"#,
            "Command packet outer shape does not match the golden — the envelope shape is guarded by the shell's \
             `the_envelope_slot_unpacks_to_the_bus_envelope_byte_for_byte` · the daemon's \
             `the_relay_repacks_the_envelope_into_the_golden_bytes`"
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        let AgentCommand::Command { envelope } = &back else {
            panic!("must decode as Command");
        };
        assert_eq!(
            envelope.get(),
            NIL_ENVELOPE,
            "the raw field crosses byte for byte"
        );
    }

    #[test]
    fn command_reply_json_golden_and_roundtrip() {
        for (reply, golden) in [
            (
                NIL_FAILED_REPLY,
                r#"{"CommandReply":{"reply":{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Err":{"code":"NOT_FOUND","message":"no view 'x'","retry":"never"}}}}}"#,
            ),
            (
                NIL_OK_REPLY,
                r#"{"CommandReply":{"reply":{"request_id":"00000000-0000-0000-0000-000000000000","outcome":{"Ok":{"view_id":"v1"}}}}}"#,
            ),
        ] {
            let json = serde_json::to_string(&AgentEvent::CommandReply {
                reply: raw_slot(reply),
            })
            .unwrap();
            assert_eq!(
                json, golden,
                "CommandReply packet outer shape does not match the golden — the reply shape is guarded by the shell's \
                 `the_reply_slot_unpacks_to_the_bus_reply_byte_for_byte` · the daemon's \
                 `the_relay_repacks_the_reply_into_the_golden_bytes`"
            );
            let back: AgentEvent = serde_json::from_str(&json).unwrap();
            let AgentEvent::CommandReply { reply: carried } = &back else {
                panic!("must decode as CommandReply");
            };
            assert_eq!(carried.get(), reply, "the raw field crosses byte for byte");
        }
    }

    // ── UI language ──

    #[test]
    fn set_ui_language_json_golden_and_roundtrip() {
        let cmd = AgentCommand::SetUiLanguage {
            language: "ko".to_owned(),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(json, r#"{"SetUiLanguage":{"language":"ko"}}"#);
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AgentCommand::SetUiLanguage { language } if language == "ko"));
    }

    // ── Usage limits ──

    #[test]
    fn usage_commands_json_golden_and_roundtrip() {
        for (cmd, golden) in [
            (
                AgentCommand::UsageSubscribe {
                    vendors: vec![AgentBackendKind::Claude, AgentBackendKind::Codex],
                },
                r#"{"UsageSubscribe":{"vendors":["claude","codex"]}}"#.to_owned(),
            ),
            (
                AgentCommand::UsageSubscribe { vendors: vec![] },
                r#"{"UsageSubscribe":{"vendors":[]}}"#.to_owned(),
            ),
            (
                AgentCommand::RefreshUsageLimits {
                    vendor: AgentBackendKind::Codex,
                    request_id: RequestId(Uuid::nil()),
                },
                format!(r#"{{"RefreshUsageLimits":{{"vendor":"codex","request_id":"{NIL}"}}}}"#),
            ),
        ] {
            let json = serde_json::to_string(&cmd).unwrap();
            assert_eq!(
                json, golden,
                "usage command wire shape does not match the golden"
            );
            let back: AgentCommand = serde_json::from_str(&json).unwrap();
            assert_eq!(json, serde_json::to_string(&back).unwrap());
        }
        // If absorbed into a default, ⟳ waits for an unpaired answer.
        assert!(serde_json::from_str::<AgentCommand>(
            r#"{"RefreshUsageLimits":{"vendor":"claude"}}"#
        )
        .is_err());
    }

    // ── Peer state (ADR-0394) ──

    #[test]
    fn peer_subscribe_json_golden_and_roundtrip() {
        let cmd = AgentCommand::PeerSubscribe {
            subscribed: true,
            agents: true,
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            json,
            r#"{"PeerSubscribe":{"subscribed":true,"agents":true}}"#
        );
        let back: AgentCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&back).unwrap());
        // The field is required — an empty frame must not fold into a default.
        assert!(serde_json::from_str::<AgentCommand>(r#"{"PeerSubscribe":{}}"#).is_err());
        // ADR-0550: a shell built before the rows does not name them — it gets none.
        assert!(matches!(
            serde_json::from_str::<AgentCommand>(r#"{"PeerSubscribe":{"subscribed":true}}"#),
            Ok(AgentCommand::PeerSubscribe {
                subscribed: true,
                agents: false
            })
        ));
    }

    // ADR-0550
    #[test]
    fn peer_agents_updated_json_golden_and_roundtrip() {
        let ev = AgentEvent::PeerAgentsUpdated {
            agents: PeerAgents {
                pcs: vec![PeerAgentsPc {
                    id: "def".into(),
                    agents: vec![PeerStateAgent {
                        name: "worker".into(),
                        id: "a1".into(),
                        state: "sleeping".into(),
                    }],
                    omitted: 3,
                }],
            },
        };
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "PeerAgentsUpdated": { "agents": { "pcs": [{
                "id": "def",
                "agents": [{ "name": "worker", "id": "a1", "state": "sleeping" }],
                "omitted": 3
            }] } } })
        );
        let back: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
    }

    /// The canonical state shape is the golden in `peer` — this measures the event envelope.
    #[test]
    fn peer_state_updated_json_golden_and_roundtrip() {
        let ev = AgentEvent::PeerStateUpdated {
            state: crate::peer::tests::sample(),
        };
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "PeerStateUpdated": { "state": serde_json::to_value(crate::peer::tests::sample()).unwrap() } })
        );
        let back: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
    }

    /// The canonical full snapshot shape is the golden in `domain` — this measures the event envelope and `subscribed`.
    #[test]
    fn usage_limits_updated_json_golden_and_roundtrip() {
        let ev = AgentEvent::UsageLimitsUpdated {
            snapshot: UsageLimitSnapshot {
                vendor: AgentBackendKind::Claude,
                account_key: "default".into(),
                five_hour: None,
                weekly: None,
                model_scoped: vec![],
                plan: None,
                in_flight: false,
                state: crate::domain::UsageVendorState::Ready,
                revision: 3,
            },
            subscribed: vec![AgentBackendKind::Claude, AgentBackendKind::Codex],
        };
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "UsageLimitsUpdated": {
                    "snapshot": {
                        "vendor": "claude",
                        "account_key": "default",
                        "five_hour": null,
                        "weekly": null,
                        "model_scoped": [],
                        "plan": null,
                        "in_flight": false,
                        "state": { "kind": "Ready" },
                        "revision": 3
                    },
                    "subscribed": ["claude", "codex"]
                }
            })
        );
        let back: AgentEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
    }
}
