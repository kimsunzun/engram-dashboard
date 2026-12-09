//! [`AgentHarness`] — the host trait one agent harness implements, and the two types its guest-reaching methods carry
//! ([`CallCtx`] in, [`HarnessCallError`] out).
//!
//! An activation gets its harness once from the injected registry port ([`crate::harness_lookup::HarnessLookup`]) and
//! keeps it ([`crate::harness_lookup::HarnessHandle`]); nothing here looks a harness up.
// ADR-0004
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::{
    no_turn_signals, FirstTurnSink, InputEncoder, SessionIdSink, SettingsView, SpawnParts,
    TransportShape, TurnClassifier,
};
use crate::acp::{ChatDeclarations, ChatLaunch, LinkGuest};
use crate::failure::AgentFailureKind;
use crate::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use crate::profile::{AgentLaunch, SpawnMode};
use crate::runtime::snapshot::RuntimeKey;
use crate::runtime::store::AdapterLaunch;
use crate::session_id::SessionId;
use crate::session_tracker::SessionIdSource;
use crate::transport::pty::PtyTransport;
use crate::transport::{LinkSink, OutputDecoder};
use crate::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, DeliveryAck, MidTurnPolicy, OutputEvent,
    PtyError,
};
use crate::usage::UsageProbe;

/// The cap of one harness call when the caller carries no deadline of its own — the plugin host's call cap.
// ADR-0439
pub const CALL_CAP: Duration = Duration::from_secs(5);

/// The caller's side of one harness call: when its answer stops being useful. Built by the caller (a launch from its
/// budget, a library operation from the bus command's remaining deadline, any other caller with [`CallCtx::capped`]).
// ADR-0441
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCtx {
    deadline: Instant,
}

impl CallCtx {
    /// A call that must answer by `deadline`.
    pub fn until(deadline: Instant) -> Self {
        Self { deadline }
    }

    /// A caller without a budget of its own: [`CALL_CAP`] from now.
    pub fn capped() -> Self {
        Self::until(Instant::now() + CALL_CAP)
    }

    /// The caller's deadline when it has one, else [`CALL_CAP`] from now — the per-operation context of a caller that may
    ///   or may not carry a deadline (a bus command).
    pub fn within(deadline: Option<Instant>) -> Self {
        deadline.map_or_else(Self::capped, Self::until)
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }
}

/// Why a guest-reaching harness call did not answer.
// ADR-0441
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessCallError {
    /// The harness's own refusal — a native implementation carries today's text here unchanged.
    Refused(String),
    /// The harness could not answer (busy, past the deadline, trapped, disabled).
    Unavailable(String),
}

impl HarnessCallError {
    /// The reason alone, without the kind's prefix — for a caller that renders its own text around it.
    pub fn reason(&self) -> &str {
        match self {
            HarnessCallError::Refused(reason) | HarnessCallError::Unavailable(reason) => reason,
        }
    }
}

impl std::fmt::Display for HarnessCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HarnessCallError::Refused(reason) => f.write_str(reason),
            HarnessCallError::Unavailable(reason) => {
                write!(f, "agent harness unavailable: {reason}")
            }
        }
    }
}

/// One agent harness — the host-side contract an activation calls (native implementations are stateless unit structs).
///
/// ★The methods that reach a plugin guest from S52.3b take a [`CallCtx`] and answer [`HarnessCallError`]★ (`materialize`,
///   `build_spec`, `precheck_control_endpoint`, `resume_failure_kind`, `settings_view`, `usage_probe`): the signatures are
///   settled now so the guest move changes no caller. A native implementation answers its own refusals as
///   [`HarnessCallError::Refused`] with today's text and never [`HarnessCallError::Unavailable`].
// ADR-0441
pub trait AgentHarness: Send + Sync {
    /// Whether **we** draw the session id and hand it to this program at spawn.
    ///
    /// If true, the manager draws a uuid on every Fresh, passes it as the `session_id` of [`AgentHarness::build_spec`], and persists it to
    ///   the profile **at the first submission** (ADR-0226 — not at spawn). The sid drift observer takes it as its reference too.
    ///
    /// ★Do not read false as 「there is no session」★: the program may **issue its own** id; planting our uuid would leave a value the
    ///   program never uses in the profile and the resume decision on that fake value. Whether it can resume is the separate axis
    /// ([`AgentHarness::can_resume_stored_session`]).
    // ADR-0185
    fn assigns_session_id(&self, command: &AgentLaunch) -> bool;

    /// **Can this command be resumed with the backend sid stored in the profile**.
    ///
    /// Boot restore and the activation entry decide 「Resume or Fresh」 from this together with whether a sid exists. It **does not ask who
    ///   issued** the sid (ADR-0185), only whether the stored value is used for resuming.
    ///
    /// ★It receives `command`★: even one program **differs by the shape it is launched in** — an argument-less predicate would apply one
    ///   shape's value to the other.
    // ADR-0185
    fn can_resume_stored_session(&self, command: &AgentLaunch) -> bool;

    /// Whether this backend **consumes** the daemon control channel (MCP entry) (ADR-0086 F3).
    /// If true, the manager calls provision before spawn (token + mcp-config) and passes the endpoint to build_spec
    ///   (claude=`--mcp-config`). If false, the manager **does not touch provision** — a backend like shell does not touch the registry,
    ///   so a config-write failure
    /// cannot abort a spawn that never needed MCP.
    ///
    /// ★fail-closed applies only to backends that **call** provision★: for a true backend a provision Err aborts the spawn (no agent
    ///   secretly running without a control channel).
    fn supports_control_channel(&self) -> bool;

    /// Whether this backend (program) **attaches the daemon control channel through MCP** (ADR-0099 → ADR-0209). Today claude = true
    ///   (mcp-config file via `--mcp-config`) · codex = true (command-line override) · shell = false.
    /// ★The name says 「does it accept a config」 but today's meaning is closer to 「does it use mail through MCP」 — kept knowingly
    ///   (combination table below); 「does it consume a file」 is a separate field★.
    /// ★Backend knowledge (ADR-0004)★: "which program consumes MCP how" is declared here — the manager does not branch with `matches!`.
    ///
    /// This flag drives the provision's grants and **mail permission** (`mail_allowed`). True →
    /// `DaemonControlChannel::provision` puts the MCP bits on the endpoint (with the MCP send grant when the backend
    /// uses mail) and refuses CLI mail;
    /// false → no MCP bits, and CLI mail is allowed when the backend uses mail (ADR-0133). It does not decide priming —
    /// the priming comes only from the launch materials (ADR-0370). Consistency invariant: the mail channel the priming
    /// teaches **=** the mail channel the spawn can use — teaching a channel it cannot use brings back the send freeze,
    /// and not teaching one it can use leaves an uncontrolled bypass surface. The control-CLI wiring goes to every spawn
    /// regardless of this axis.
    ///
    /// ★**This field no longer decides the mcp-config file write — do not revert**★ (ADR-0209 · the `writes_mcp_config_file` gate of
    ///   `control/mod.rs`): 「does it read the file we wrote」 is [`AgentHarness::writes_mcp_config_file`], and the write and its
    ///   fail-closed `?` hang only on
    /// that field; otherwise turning this on to match the mail axis gave codex **a plaintext Bearer token JSON nobody opens** on every spawn.
    ///
    /// ★All four combinations of the two fields are legitimate — especially `(true, false)`★:
    ///   - `(true, true)` = claude. Mail through MCP, and that entry is a file we wrote (`--mcp-config`).
    ///   - **`(true, false)` = codex. Mail through MCP but never opens that file** — attached by command-line override (`-c
    ///   mcp_servers.<server>=…`), token in **an env that value names**; no copy can appear on disk, which is the worth of this combination.
    ///   - `(false, false)` = shell. Outside the mail plane.
    ///   - `(false, true)` is used by none (the file is for the MCP entry).
    /// ★A backend that turns on only the first field and **does not look at** the second silently gets no MCP★: the second defaults to
    ///   `false`, so a backend that **must read** the file but does not declare it gets no file, `config_path` is `None`, its
    ///   `--mcp-config` injection runs not one
    /// line, and the symptom is the silence of 「no tools」. A new backend must **answer both together**.
    ///
    /// ★false picks 「no priming」, not 「another priming」 — do not revive a variant axis★: the CLI-only copy
    ///   (`prompts/agent-priming-cli.md`) was deleted in commit `2ef6902`. A non-MCP spawn gets no instructions, and the
    ///   consistency invariant above holds by **teaching nothing** (a document that describes a missing tool is a lie;
    ///   silence is not — ADR-0209 decision 3). The priming comes only from the launch materials, and the tripwire
    ///   `every_builtin_harness_with_a_settings_view_takes_mcp_and_mail` (plugin-host `tests/builtin.rs`) keeps every
    ///   built-in harness that can take it MCP- and mail-capable (ADR-0370).
    ///
    /// ★Relation to `supports_control_channel`★: that is "does it **call** provision"; this is "among the channels provision attaches,
    ///   **can it plug in MCP**" — orthogonal. Claude and codex are both true here (codex's attachment is not a file — table above), shell
    ///   false;
    /// "control channel only through the CLI" would be the former true, the latter false.
    /// ★Per launch★: one harness can answer differently by mode (a manifest's `mcp_terminal` ≠ `mcp_chat`), so the manager asks
    ///   with the launch it provisions for.
    // ADR-0126
    // ADR-0133
    // ADR-0209
    // ADR-0475 decision 4
    fn accepts_mcp_config(&self, command: &AgentLaunch) -> bool;

    /// Whether this backend **reads the mcp-config file the daemon wrote, by path** (claude=true — `--mcp-config <path>`).
    ///
    /// ★Split off the field above — do not fold it back★: the field above effectively means 「does it use mail through MCP」 (the daemon
    ///   derives `mail_allowed` from it — ADR-0133); this asks only 「do we write a plaintext Bearer token JSON to disk」. Folded, codex got
    ///   **a plaintext token file
    ///   nobody reads** on every spawn (default ACL · deleted on revoke) and the fail-closed write could **cut a spawn over a file nobody
    ///   reads**.
    /// ★Default = false (writes no secret)★, opposite to the fail-open of the two mail axes below because the costs differ: a wrong false
    ///   is **a missing file** (that backend's MCP does not attach and the contract table breaks on that row — loud); a wrong true is **a
    ///   plaintext token
    ///   on disk + a spawn-abort risk** (quiet). No secrets for unknown backends.
    /// ★A backend that declared true keeps fail-closed★ — without this file its MCP entry physically disappears, so continuing on a write
    ///   failure would run an agent without a control channel.
    /// ★Per launch★, as [`AgentHarness::accepts_mcp_config`]: a chat launch over ACP carries the bearer over the adapter's
    ///   stdin and answers false.
    // ADR-0086
    // ADR-0099
    // ADR-0209
    // ADR-0475 decision 4
    fn writes_mcp_config_file(&self, _command: &AgentLaunch) -> bool {
        false
    }

    /// Places this incarnation's materials `kit` in the shape this backend carries — disk writes only through `fs`, only inside the
    /// volatile folder (never in the working folder). The returned value goes as `artifacts` to the same incarnation's
    /// [`AgentHarness::build_spec`] · [`AgentHarness::open_spawn`].
    ///
    /// `cwd` = the same normalized working folder [`AgentHarness::build_spec`] receives.
    /// `Err` = the spawn is aborted (a native implementation's reason is [`HarnessCallError::Refused`]) — what was written meanwhile is
    ///   reclaimed with the volatile folder by [`crate::launch::LaunchKitSource::release`].
    /// ★Default = nothing to carry · no writes★ — only `real` is `kit.plan.real` as is; the rest is
    ///   `LaunchArtifacts::default()`. A backend that does not translate materials carries nothing even when given real ones.
    // ADR-0334
    fn materialize(
        &self,
        _command: &AgentLaunch,
        kit: &LaunchKit,
        _cwd: &Path,
        _fs: &dyn LaunchFs,
        _ctx: &CallCtx,
    ) -> Result<LaunchArtifacts, HarnessCallError> {
        Ok(LaunchArtifacts {
            real: kit.plan.real,
            ..LaunchArtifacts::default()
        })
    }

    /// cwd and env are passed as values the manager normalized.
    ///
    /// `control` (ADR-0086): the control channel endpoint the daemon issued (an abstract descriptor). If present the backend injects it
    ///   into the command line its program's way (claude=`--mcp-config <path>` — that knowledge is `backend/claude/` alone, ADR-0004);
    ///   None, or a backend not using
    ///   the control channel (shell), ignores it.
    ///
    /// `resume_session_id` = the stored backend sid this spawn **will resume**; `None` = no resume (Fresh, no stored value, or this
    ///   backend's resume axis off).
    /// ★**Not the `session_id` above — do not fold them**★: that is a value we issue ([`AgentHarness::assigns_session_id`]); this is a
    ///   value the other side issued and we recorded ([`SessionIdSink`]). Folding would falsify `assigns_session_id() == false`, since a
    ///   value we passed would be
    ///   carried in the argv of a backend whose issuing axis is off.
    /// ★**The same value** as the field of the same name in [`AgentHarness::open_spawn`]★ — only **what is done** differs: a backend
    ///   resuming by command line (codex terminal) assembles argv here, one whose link requests the resume (codex app-server) picks the
    ///   first request there.
    /// ★Looking at the mode together is legitimate here, unlike `open_spawn`★: this place receives `mode`, and **Fresh and Resume argv
    ///   differ anyway** (claude's `--session-id` ↔ `--resume`); the assembly point passes this field empty on Fresh.
    ///
    /// `artifacts` = this incarnation's [`AgentHarness::materialize`] result. With nothing to carry (the default) the argv is
    ///   byte-identical to the golden `tests/launch_argv_golden.rs`.
    // ADR-0185
    // ADR-0208
    // ADR-0334
    fn build_spec(
        &self,
        command: &AgentLaunch,
        mode: SpawnMode,
        session_id: Option<SessionId>,
        resume_session_id: Option<SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        control: Option<ControlEndpoint>,
        artifacts: &LaunchArtifacts,
        ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError>;

    /// Whether this spawn **can be set up** with the control endpoint the daemon issued. `Err` = fail-closed (spawn aborted; a native
    ///   implementation's reason is [`HarnessCallError::Refused`]).
    ///
    /// ★Asked **before** [`AgentHarness::build_spec`]★: a native `build_spec` never refuses, so 「could not build the arguments」 is said
    ///   here — the assembly point cuts the spawn on `Err` before assembly (the issued token is reclaimed by its provision guard).
    /// ★Default = `Ok(())`★ — most backends have no such state, and claude's daemon-side `?` (mcp-config write failure) already cuts it.
    ///   Only backends with **failures the daemon cannot see** need it — codex's MCP attachment value (no file written, so the daemon
    ///   cannot cut it).
    /// ★Do not cut 「not authorized」 here★ — a spawn the daemon gave no mail entry is **normal** (operator turned it off or the backend is
    ///   outside the mail plane); cutting it would kill that combination. This measures only 「must attach but cannot」.
    // ADR-0004
    // ADR-0209
    fn precheck_control_endpoint(
        &self,
        _command: &AgentLaunch,
        _control: Option<&ControlEndpoint>,
        _ctx: &CallCtx,
    ) -> Result<(), HarnessCallError> {
        Ok(())
    }

    /// The caps this backend (program) decides — session (resume) · model. The final Capabilities are composed by
    ///   `Capabilities::compose(transport_caps, backend_caps)` with the input/output/control the transport makes.
    ///
    /// It receives `command` (FIX 5): even one program (claude) has **caps that differ by mode**, so the backend is the source of the
    ///   session caps (ADR-0030) and reports honestly from command (type split kept — output/control stay the transport's).
    fn capabilities(&self, command: &AgentLaunch) -> BackendCaps;

    /// The **physical link shape** this backend requires for `command`.
    ///
    /// ★Why the backend (ADR-0004)★: "through which link must this program be launched" is per-program knowledge.
    /// ★Do not bring a decision predicate back to the shared layer★: the assembly point asking the `AgentLaunch` payload would let one
    ///   backend's output-format axis drive everyone's link choice.
    /// ★Not the render mode axis★: what the program draws (terminal TUI ↔ structured stream) is an axis of its command payload; this is
    ///   what that choice requires of **our link**. Even tied 1:1 inside one backend, do not merge the vocabularies — a new backend would
    ///   report its render mode
    ///   under our link's name.
    /// ★Default = `Pty`★: a backend that declares nothing launches as a terminal.
    // ADR-0004
    // ADR-0044
    fn transport_shape(&self, _command: &AgentLaunch) -> TransportShape {
        TransportShape::Pty
    }

    /// Whether this backend's link must set up a connection (the doc of the public wrapper [`declares_link`] is canonical).
    /// ★Default = `false`★ — a backend that declares nothing gets no delivery port and takes the old decision path.
    // ADR-0004
    fn declares_link(&self, _command: &AgentLaunch) -> bool {
        false
    }

    /// The runtime-store adapter `command` runs on, when it needs one — the manager asks it first for a launch whose
    ///   [`AgentHarness::transport_shape`] is [`TransportShape::Acp`], and the launch goes on only with that adapter usable.
    /// ★Default = `None`★ (no adapter: a native command).
    // ADR-0475 decision 2
    fn runtime_requirement(&self, _command: &AgentLaunch) -> Option<RuntimeKey> {
        None
    }

    /// Host-only checks of a chat launch over ACP that need no guest call (the CLI resolves, the extra-args rule) — asked before
    ///   the runtime gate, so a launch that cannot start never waits for its runtime. `env` = the profile env, `cwd` = the
    ///   profile's working folder (relative lookups are taken against it, as the child takes them).
    /// ★Default = `Ok`★.
    // ADR-0475 decision 2
    fn chat_precheck(
        &self,
        _command: &AgentLaunch,
        _env: &[(String, String)],
        _cwd: &Path,
    ) -> Result<(), HarnessCallError> {
        Ok(())
    }

    /// What one ACP chat launch hands the bridge — the call that replaces [`AgentHarness::build_spec`] for a launch whose
    ///   [`AgentHarness::transport_shape`] is [`TransportShape::Acp`]; the manager then opens the link itself.
    ///
    /// `adapter` = the usable runtime adapter of [`AgentHarness::runtime_requirement`] (`None` when it needs none). `resume` = the
    ///   stored session to reopen (`None` = a fresh session). `control` = the endpoint the daemon issued: the MCP entry
    ///   ([`ChatLaunch::mcp`]) is built from it by the host, never by a guest. `artifacts` = this incarnation's
    ///   [`AgentHarness::materialize`] result.
    /// ★Default = refused★: a harness that reports `Acp` must implement it.
    // ADR-0475 decision 2
    // ADR-0475 decision 3
    #[allow(clippy::too_many_arguments)]
    fn chat_launch(
        &self,
        _command: &AgentLaunch,
        _adapter: Option<AdapterLaunch>,
        _resume: Option<&SessionId>,
        _cwd: PathBuf,
        _env: Vec<(String, String)>,
        _control: Option<&ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<ChatLaunch, HarnessCallError> {
        Err(HarnessCallError::Refused(
            "this agent harness has no chat launch over ACP".to_owned(),
        ))
    }

    /// How the bridge reads this harness's ACP chat: the prompt response's token mapping and the first-turn evidence (manifest
    ///   `chat.input_tokens` · `chat.first_turn_evidence`).
    /// ★Default = the manifest defaults★ (`"as-sent"` · `"usage"`).
    // ADR-0475 decision 10
    // ADR-0475 decision 13
    fn chat_declarations(&self, _command: &AgentLaunch) -> ChatDeclarations {
        ChatDeclarations::default()
    }

    /// The live guest calls of an ACP chat launch (permission answers, usage from `_meta`), made on the link's worker.
    ///   `env` = the launch's profile env (a usage reading may depend on it, as the WIT `usage-from-meta` takes it).
    /// ★Default = `None`★: every permission request gets the host default and no usage is read from `_meta`.
    // ADR-0475 decision 19
    fn link_guest(
        &self,
        _command: &AgentLaunch,
        _env: &[(String, String)],
    ) -> Option<Arc<dyn LinkGuest>> {
        None
    }

    /// This backend **builds the physical link itself** to launch `command` and hands it out at once with the other values session
    ///   assembly needs.
    ///
    /// ★Why the backend (ADR-0191)★: "with which link implementation is this program launched" is per-program knowledge; the assembly
    ///   point matching [`TransportShape`] to pick a constructor would make **two deciding places** (the resolved harness + that match) and know
    ///   backend-only link types (ADR-0004).
    /// ★The assembly point does not know the returned link's actual type★ (`Box<dyn AgentTransport>`).
    /// ★Aspects are gathered in one dispatch★: caps, encoder, turn classifier and mail eligibility stay owned by their own methods and are
    ///   **only gathered** here, so the assembly point does not ride the same switch per aspect.
    /// ★The link implementation hardcoding `output.structured` is still forbidden (ADR-0044/0030)★ — the backend that chose the structured
    ///   pipe injects it. `cols`/`rows` are for terminal links only (a pipe ignores them).
    ///
    /// `sid_sink` = where a backend whose other side **issues** the session id sends it back ([`SessionIdSink`]); `None` = the assembly
    ///   point gave no recording means. ★A backend that does not receive the id itself ignores it★ (claude observes its own file via the
    ///   observer path).
    /// ★Order contract★: this port is called **before anything is sent through that session**, so no second verb asking back "was it
    ///   recorded" is needed (why one verb — [`SessionIdSink`]).
    ///
    /// `first_turn_sink` = where to announce the moment a turn actually happened ([`FirstTurnSink`]). ★Only a backend reporting
    ///   `MidTurnPolicy::TransportOwned` plugs it into its link — the rest ignore it★ (pairing discipline: that type's doc).
    ///
    /// `resume_session_id` = the stored backend sid this spawn **will resume**; `None` = no resume.
    /// ★**Not the `session_id` of [`AgentHarness::build_spec`] — do not fold them**★: that is a value we issue
    ///   ([`AgentHarness::assigns_session_id`]), this one the other side issued and we recorded ([`SessionIdSink`]).
    /// ★Not receiving the mode is intended★ — the assembly point passes this field empty on Fresh; both mode and value would make 「Fresh
    ///   but with a value to resume」 expressible and interpreted differently per backend.
    /// ★A backend resuming by command line (claude) ignores it★ (`build_spec` assembles `--resume <sid>`); it is for a backend **whose
    ///   link requests the resume**.
    /// ★Default = PTY + the values each aspect reports★: a backend not building its own link launches as a terminal (as the
    ///   [`AgentHarness::transport_shape`] default); other fields carry their own methods' output.
    /// ★But this default **does not read** `transport_shape`★: reporting a pipe while not implementing this method silently launches a
    ///   terminal, and the declaration-table tripwire (`tests::expected_codec_axis`) measures only the reported value, so it cannot see
    ///   that mismatch.
    ///
    /// `control` = the **same endpoint** [`AgentHarness::build_spec`] received — for a backend whose channel needs
    ///   control-plane data when it opens (claude's leftover cleaner reads the agent id from it).
    /// ★Do not send again here what `build_spec` already put on the command line★ — when one spawn sends the same
    ///   value by two means, our behavior hangs on how the other side merges them. Each mode has one assembly point
    ///   (the same rule that splits `resume_session_id` between argv and the handshake).
    /// ★Most backends ignore this field★ — a backend that translates everything into the command line is done in
    ///   `build_spec`.
    ///
    /// `artifacts` = the **same** [`AgentHarness::materialize`] result [`AgentHarness::build_spec`] received — for a backend
    ///   with materials to carry over its channel. A backend that puts everything on the command line ignores it.
    // ADR-0004
    // ADR-0191
    // ADR-0215
    // ADR-0334
    fn open_spawn(
        &self,
        command: &AgentLaunch,
        spec: &CommandSpec,
        cols: u16,
        rows: u16,
        sid_sink: Option<SessionIdSink>,
        first_turn_sink: Option<FirstTurnSink>,
        resume_session_id: Option<SessionId>,
        // Where the connection's outcome is delivered — comes only to backends whose `declares_link()` is true.
        _link_sink: Option<LinkSink>,
        control: Option<&ControlEndpoint>,
        artifacts: &LaunchArtifacts,
    ) -> Result<SpawnParts, PtyError> {
        // This default fetches no session id, has no link-owned turn, no link resume, and no handshake control data or materials —
        //   dropped explicitly instead of underscore names (names must match the doc above: rustdoc renders the signature).
        let _ = (
            sid_sink,
            first_turn_sink,
            resume_session_id,
            control,
            artifacts,
        );
        let (transport, child_pid) = PtyTransport::open(spec, cols, rows)?;
        Ok(SpawnParts {
            transport: Box::new(transport),
            child_pid,
            backend_caps: self.capabilities(command),
            encoder: self.input_encoder(command),
            turn_classifier: self.turn_classifier(),
            reads_messages: self.reads_messages(),
            mid_turn: MidTurnPolicy::None,
            delivery_ack: Arc::new(DeliveryAck::new()),
        })
    }

    /// This backend's **turn-signal classifier** (the backend-knowledge share of the ADR-0113 fact layer).
    ///
    /// ★Why the backend (ADR-0004 · ADR-0110 decision 4)★: "which output events are turn progress and which are turn ends" is per-program.
    ///   `OutputEvent::Structured` is **a per-backend escape hatch** whose `kind` meaning differs per backend — interpreting it in the
    ///   shared layer would
    ///   force one backend's convention on all (a backend emitting structured meta lines would be "in a turn" forever with no end signal).
    /// ★One shared signal vocabulary (`TurnSignal`)★: only the **mapping** differs per backend; a per-backend signal enum would make
    ///   consumers know the backend.
    /// ★Default = no signal (fail-open)★: unobserved is absorbed by the consumer as "deliver immediately", while a progress signal without
    ///   grounds creates an "in a turn" that cannot be woken — so the default is silence.
    // ADR-0004
    // ADR-0113
    fn turn_classifier(&self) -> TurnClassifier {
        no_turn_signals
    }

    /// When resuming failed, **can the cause be recognized from that program's output** (ADR-0172 classification entry).
    ///
    /// `evidence` = the text that incarnation left (best-effort — may be empty). The caller passes **the two streams merged**: console
    ///   tail (PTY) + diagnostic stderr tail (pipe); they fill exclusively by transport, so the implementation only looks at the text.
    /// `None` = not settled from this text alone → the caller falls back to the contextual default. `Err` = the harness could not
    ///   answer → the caller reads it as [`AgentFailureKind::Other`] (ADR-0441).
    ///
    /// ★Why the backend (ADR-0004)★: "what this text means" is per-program; the manager reading the string would leak that.
    /// ★Default = unknown (fail-open)★.
    /// ★Also called for live sessions★: the caller settles from the diagnostic stream without waiting for exit
    ///   (`EarlyVerdict::Diagnosed`), so declare **only text that program can emit only when it failed** — text that could appear in the
    ///   conversation body would stamp a successful activation a failure.
    // ADR-0004
    // ADR-0172
    fn resume_failure_kind(
        &self,
        _evidence: &str,
        _ctx: &CallCtx,
    ) -> Result<Option<AgentFailureKind>, HarnessCallError> {
        Ok(None)
    }

    /// Whether this backend **is a reader of mail** = eligibility for the recipient list of agent-to-agent mail.
    ///
    /// ★Not the "turn observability" axis (does not revert ADR-0116 decisions 1·7)★: terminal claude without structured output **still
    ///   receives**. What is decided is **what the input is interpreted as** — shell **executes** input as commands, so an envelope
    ///   reaching it is executed, not read
    ///   (the body is LLM free text; `&`·`|`·`;` would parse as a separate command).
    /// ★Default = true (fail-open)★: for a new CLI backend reading mail is the normal side, and cutting delivery on unknown would make
    ///   mail silently vanish; only an execution channel declares false.
    // ADR-0004
    fn reads_messages(&self) -> bool {
        true
    }

    /// Whether this backend **is assigned a mail channel** = the sending pair of [`AgentHarness::reads_messages`].
    ///
    /// ★Do not bring back the state without this field★: the daemon derived mail availability from `!accepts_mcp_config` **alone**, so a
    ///   backend 「using the control channel but not mail」 got **send authorization opened with it** while receiving stayed false — an
    ///   asymmetry declared nowhere.
    /// ★This axis is **stated by the backend** (ADR-0004)★: whether a program comes and goes on the mail plane is per-program fact. The
    ///   daemon derives **one value** (`mail_allowed`) from this and `accepts_mcp_config` (the single derivation point of ADR-0133 decision 2).
    /// ★Default = true (fail-open)★ as the receiving field above; only a backend outside the mail plane declares false.
    /// ★`false` means "cannot use mail", not "cannot use control"★ — control verbs are open to everyone (ADR-0132 decision 5).
    // ADR-0004
    // ADR-0133
    // ADR-0209
    fn uses_mail(&self) -> bool {
        true
    }

    /// The **input encoding tag** this backend uses for `command`; the session receives it once at spawn and keeps it.
    ///
    /// ★Why the backend (ADR-0004)★: "how this program reads stdin" is per-program; picking the tag from the command shape in the dispatch
    ///   layer would leak it.
    /// ★Default = `Raw`★: a made-up envelope on an unknown program's stdin would make it unable to read the input, so undeclared backends
    ///   pass bytes through.
    // ADR-0004
    // ADR-0044
    fn input_encoder(&self, _command: &AgentLaunch) -> InputEncoder {
        InputEncoder::Raw
    }

    /// Wraps one text turn into this backend's structured input line — the real thing behind [`InputEncoder::encode`].
    ///
    /// `msg_uuid` **must be the same** as the value passed to [`AgentHarness::input_echo_event`] (generated once, passed to both — the
    ///   dedup key).
    /// ★Default = no wrapping★: for a `Raw` backend [`crate::backend::native::harness_for_encoder`] gives `None` and this path is never taken; a placeholder
    ///   keeping the contract total, emitting the same bytes as `Raw`.
    fn wrap_input_turn(&self, text: &str, _msg_uuid: Uuid) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    /// The input-time user echo event the session layer emits right after input succeeds. `None` = none made.
    ///
    /// ★The event shape must equal what that backend's decoder makes for a replay★ — the frontend merges the two by uuid, and a divergence
    ///   leaves two on screen; the implementation owns the shape.
    /// ★Default = none★: where the PTY echoes locally, a synthetic echo would duplicate.
    // ADR-0044
    // ADR-0045
    fn input_echo_event(&self, _text: &str, _msg_uuid: Uuid) -> Option<OutputEvent> {
        None
    }

    /// The output refining decoder plugged in before pump→core. `None` = bytes pass straight through.
    ///
    /// The output-direction pair of [`AgentHarness::input_encoder`] — the side that wraps also owns the side that unwraps. ★Default =
    ///   none★ (terminal and plain text unchanged).
    // ADR-0004
    // ADR-0044
    fn output_decoder(&self, _command: &AgentLaunch) -> Option<Box<dyn OutputDecoder>> {
        None
    }

    /// The event list restoring this command's past conversation on a resume spawn. An empty Vec = no seed.
    ///
    /// The transcript's file layout and format belong to the implementation; the manager only calls this. ★Default = empty Vec★ (fresh
    ///   buffer behavior).
    // ADR-0004
    // ADR-0079
    fn resume_transcript_events(
        &self,
        _command: &AgentLaunch,
        _cwd: &std::path::Path,
        _session_id: &SessionId,
    ) -> Vec<OutputEvent> {
        Vec::new()
    }

    /// Whether **a change of this incarnation's session id can be recognized from outside** — and if so, that observer.
    ///
    /// The sid we set at spawn can change inside the program (claude switches with `/clear`·`/resume` while the process stays — spike
    ///   measurement); unfollowed, the next restore revives the old session. Where and how to read it (file path · JSON schema · PID
    ///   workaround) belongs to the
    /// implementation; the runner ([`crate::session_tracker`]) has only the period, registry and callback.
    ///
    /// `agent_id` is only the correlation key of the implementation's diagnostic logs.
    /// ★Default = `None` (no observation)★: an observer without grounds would read someone else's file and write a wrong sid into the
    ///   profile. ★`None` is not a failure★: restore works with the originally set sid (best-effort).
    // ADR-0004
    fn session_id_source(
        &self,
        _agent_id: AgentId,
        _child_pid: u32,
        _expected_sid: SessionId,
    ) -> Option<Box<dyn SessionIdSource>> {
        None
    }

    /// This harness's settings view — the per-harness settings knowledge the asset library asks without an agent
    ///   ([`SettingsView`]). `Ok(None)` = the harness has none (no settings asset applies to it).
    /// ★Default = none★.
    // ADR-0367
    // ADR-0441
    fn settings_view(
        &self,
        _ctx: &CallCtx,
    ) -> Result<Option<Arc<dyn SettingsView>>, HarnessCallError> {
        Ok(None)
    }

    /// This harness's usage-limit prober. `Ok(None)` = it reports no usage. The daemon takes its usage probers from the
    ///   harness registry through this method; the usage wire still maps its vendor words through
    ///   [`super::usage_vendor_keys`] until it is rewritten (S52.6). The native harnesses answer none — the built-in ids'
    ///   probers are the built-in plugin's (S52.3b).
    /// ★Default = none★.
    // ADR-0441
    fn usage_probe(&self, _ctx: &CallCtx) -> Result<Option<Arc<dyn UsageProbe>>, HarnessCallError> {
        Ok(None)
    }
}
