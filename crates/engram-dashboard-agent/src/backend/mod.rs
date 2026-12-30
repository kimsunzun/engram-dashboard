//! Agent harnesses — the [`AgentHarness`] trait ([`harness`]), the native `Program` implementation ([`shell`]) and the
//!   dispatch helpers over a resolved harness. Every harness id is a plugin's (plugin-host `PluginHarness`), reached through
//!   the injected port ([`crate::harness_lookup::HarnessLookup`]).
//!
//! ★This file names no harness★: the only harness words in this crate's production code are the usage vendor keys in
//!   [`native`] (the harness-word gate, `scripts/harness-word-gate.mjs`, keeps it so). Every piece of harness knowledge comes
//!   out only through [`AgentHarness`] methods and the [`SettingsView`] implementations.
//!
//! tauri import 0.

pub mod harness;
pub mod hooks;
pub mod native;
pub mod settings_check;
pub mod shell;
#[cfg(any(test, feature = "test-support", feature = "test-harness"))]
pub mod stand_in;

pub use harness::{AgentHarness, CallCtx, HarnessCallError, CALL_CAP};
pub use settings_check::SettingsView;
pub use shell::ShellBackend;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::failure::AgentFailureKind;
use crate::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use crate::profile::{AgentLaunch, AgentProfile, SpawnMode};
use crate::session_id::SessionId;
use crate::session_tracker::SessionIdSource;
use crate::transport::{AgentTransport, LinkSink};
use crate::turn::TurnSignal;
use crate::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, MidTurnPolicy, OutputEvent, PtyError,
    CLI_EXE_ENV, CLI_EXE_NAME, TOKEN_ENV,
};
use crate::usage::UsageVendorKey;

// ── CLI entry injection (shared by backends) ────────────────────────────────────────────────

/// ADR-0086 step 2 (CLI entry): CLI credentials in the spawn env + PATH prepend of the directory of the control-plane CLI (`CLI_EXE_NAME`)
///   sibling.
///
/// ★Lives here because these three carry no backend knowledge (ADR-0004)★: only three env values and PATH, none a flag or file convention
///   of a specific program. A **translation** like `--mcp-config` is that program's grammar and stays in its backend folder.
/// ★[`crate::types::ControlEndpoint::config_path`] states this division as a contract★: that Option means only **whether there is an MCP
///   entry**, not whether there is CLI wiring.
///
/// ★Call condition = every spawn with a control endpoint★: control verbs are open to everyone (ADR-0132 decision 5) and one executable
///   cannot be split by family. Mail is not filtered here — enforcement is only the daemon's credential refusal (ADR-0133 decision 3).
/// ★Do not send mail availability in env★: it attaches to the agent's own erasable process, so it enforces nothing while giving the
///   outside a way to choose the CLI screen.
/// ★Why env★: the agent's shell call reads these and POSTs to the daemon control route with a Bearer token; the portable-pty
///   CommandBuilder seeds the parent env, so it is **inherited by every child process (Bash · its grandchildren)**.
/// ★So these are credentials of **auxiliary processes that program launches on its behalf** too★ — unless that program overrides the child
///   env; which programs do is recorded by measurement in that backend's folder (not counted by name here — ADR-0004).
/// ★Security★: the token is inherited only by children of the same OS user and not logged, but hard isolation is impossible (ADR-0086
///   §Invariants). ★Sub-agents the agent launched hold the same token★ — a report trusted as one identity would put the child in the
///   parent's place.
/// ★**So do not open a new report entry that establishes identity from this token alone**★ (the session id hook report was removed —
///   ADR-0216); today it opens only the control verbs and mail **the agent itself types**.
// ADR-0086 / ADR-0133 / ADR-0004 / ADR-0208 / ADR-0216
pub(crate) fn inject_cli_entrance(env: &mut Vec<(String, String)>, endpoint: &ControlEndpoint) {
    // ★ENGRAM_CONTROL_URL = base (scheme+host+port)★: endpoint.url is the MCP route (`http://127.0.0.1:<port>/mcp`); the route suffix
    //   (`/mcp`) is stripped to give the base the CLI attaches to (the CLI assembles `<base>/control/send` — route path knowledge is the CLI's).
    //   Without the suffix the url is used as the base (defensive).
    //   ★keep-in-sync (M5)★: the literal "/mcp" of strip_suffix is **hand-matched** to the daemon-side MCP_PATH
    //   (`crates/engram-dashboard-daemon/src/control/mcp_server.rs`); the build cannot enforce it — a divergence makes the CLI silently
    //   get 404. Fix both together.
    let base = endpoint
        .url
        .strip_suffix("/mcp")
        .unwrap_or(&endpoint.url)
        .to_string();
    env.push((TOKEN_ENV.to_string(), endpoint.token.clone()));
    env.push(("ENGRAM_CONTROL_URL".to_string(), base));
    // ★ENGRAM_CLI_EXE = absolute path of the CLI binary (F1)★: priming and grants teach the bare name (`CLI_EXE_NAME`, resolved by the
    //   PATH injection below); this absolute path is carried for diagnostics and manual operation.
    //   ★No priming teaches this value — do not count it as the recovery for the loud skip branch below (PATH join failure · non-UTF8)★:
    //   there the agent knows only the bare name and cannot resolve it, so it effectively cannot send; the only signal is the warn log.
    //   The None branch leaves no send entry and the daemon already cuts it fail-closed at provision — a defensive path not reached here.
    if let Some(send_exe) = &endpoint.send_exe {
        env.push((
            CLI_EXE_ENV.to_string(),
            send_exe.to_string_lossy().into_owned(),
        ));
        // ★PATH injection (ADR-0094 bare name resolution)★: grants (`Bash(<CLI_EXE_NAME>:*)`) and priming teach the bare name, so the
        //   agent's shell (and its child Bash tool) must be able to **find** it. The **parent directory** of send_exe goes at the **very
        //   front** of PATH.
        //
        // ★base = the PATH already in the env vector (profile first, FIX-1)★: rebuilding from the daemon PATH (std::env::var_os) would
        //   erase the custom PATH the profile carried, so the daemon PATH is the fallback only when the vector has no PATH.
        //   ★Key case (Windows)★: "Path" and "PATH" are the same variable.
        //   ★last-match-wins + dedupe (load-bearing)★: the transport (portable-pty) applies env **in order** with cmd.env(k,v), so with
        //   duplicates the **last** value lives (Windows `[("PATH", daemon), ("Path", profile)]`). So the last case-equivalent PATH is
        //   both base and winning entry,
        //   replaced in place with that key notation, and **all other PATH entries are removed** — a surviving later duplicate would win
        //   and **silently neutralize** the injection. Composition: `send_exe_parent + separator + base` — sibling directory **first**
        //   (shadowing defense),
        //   profile/daemon PATH **survives as the tail**.
        if let Some(parent) = send_exe.parent() {
            let is_path_key = |k: &str| engram_dashboard_platform::env::env_key_eq(k, "PATH");
            let winner_idx = env.iter().rposition(|(k, _)| is_path_key(k));
            let base_os = winner_idx
                .map(|i| std::ffi::OsString::from(env[i].1.clone()))
                .or_else(|| std::env::var_os("PATH"));
            let mut dirs = vec![parent.to_path_buf()];
            if let Some(base) = &base_os {
                dirs.extend(std::env::split_paths(base));
            }
            match std::env::join_paths(dirs)
                .ok()
                .and_then(|j| j.into_string().ok())
            {
                Some(joined) => match winner_idx {
                    Some(i) => {
                        env[i].1 = joined;
                        let mut seen = 0usize;
                        env.retain(|(k, _)| {
                            if is_path_key(k) {
                                let keep = seen == i;
                                seen += 1;
                                keep
                            } else {
                                seen += 1;
                                true
                            }
                        });
                    }
                    None => env.push(("PATH".to_string(), joined)),
                },
                // ★loud skip (FIX-2/3)★: on a join failure or non-UTF8 the injection is **skipped entirely** — a lossily converted PATH is
                //   never pushed (silently corrupting non-Unicode entries is worse than skipping). The env vector is left **exactly as it
                //   was**, so the inherited PATH is the safe fallback.
                None => {
                    tracing::warn!(
                        "CLI PATH injection skipped (PATH join failed or non-UTF8) — grants/priming promise the bare `{}` but on this installation the child may not resolve the name; keeping the inherited PATH",
                        CLI_EXE_NAME
                    );
                }
            }
        }
    }
}

// ── Session id record port ─────────────────────────────────────────────────────────

/// A **one-verb** port through which a backend hands the session id it **fetched** from the other side to the assembly point.
///
/// Called exactly once after the id is actually received, never otherwise. The argument is the string as given — ★it does not check the
///   id★ (the receiver reads it as a [`crate::session_id::SessionId`]), so the port holds for any string the peer gave.
///
/// ★This shape keeps `ProfileRegistry` out of `backend/` (ADR-0004)★: visible here, the link would know the profile schema; the assembly
///   point wraps its recording means in this verb.
/// ★No backend in the name is part of the contract★ — a name "for codex" leaks the same isolation. ★One verb is part of the contract★ — no
///   second verb asking "was it recorded"; the call **order** stands in its place (see [`AgentHarness::open_spawn`]).
///
/// No return: **a failure does not go back to the caller** — the recording side swallows it into a log, so 「it was persisted」 must not be
///   inferred from this port returning.
// ADR-0004
// ADR-0185
pub type SessionIdSink = Arc<dyn Fn(&str) + Send + Sync>;

/// The one-verb port that tells the assembly point "this incarnation's conversation really has a turn now" — the
/// assembly point plugs the submission input of the session-id first-submission latch in here.
///
/// ★Only the transport of a backend whose transport carries the turn (`MidTurnPolicy::TransportOwned` — the ACP link)
///   calls it★ — that mode's session does not count submissions. The ACP link calls this on the first-turn evidence the
///   harness declares (`acp::FirstTurnEvidence`). Every other backend's session counts before sending, so it ignores this
///   port. ★The two are a pair★: a backend that declares `TransportOwned` without plugging this port into its transport
///   never persists an id (no error — every resume becomes a new conversation).
/// The argument = whether the instructions reached the model: `true` when there were none to deliver or the turn carried
///   them; `false` when they were due and their delivery is not confirmed — the handshake sent no system prompt, or a
///   reopen with changed instructions deferred them. Session-id persistence does not depend on it.
/// It may be called many times — the receiver (the latch) counts only the first call and keeps that call's argument;
///   the manager records the applied instructions hash only when that first argument is `true`.
// ADR-0226
// ADR-0231
// ADR-0337
pub type FirstTurnSink = Arc<dyn Fn(bool) + Send + Sync>;
/// The bundle a backend hands out **in one dispatch** to assemble one spawn ([`AgentHarness::open_spawn`]).
///
/// ★The caps ownership split stays (ADR-0030)★: `backend_caps` is only the backend's share, composed with the link's input/output/control
///   caps by `Capabilities::compose` in the session layer; merging in advance would lose which side reported what.
// ADR-0191
pub struct SpawnParts {
    pub transport: Box<dyn AgentTransport>,
    pub child_pid: Option<u32>,
    pub backend_caps: BackendCaps,
    pub encoder: InputEncoder,
    pub turn_classifier: TurnClassifier,
    pub reads_messages: bool,
    /// Who classifies and releases mid-turn input — the session decides only by this value.
    // ADR-0231
    pub mid_turn: MidTurnPolicy,
    /// Whether the program takes no input until its output or a tool call of the agent says so — mail to this incarnation waits until then.
    /// ★`true` only when `transport` was given the rule that ends it★ (`PtyTransport::with_input_ready_rule`).
    // ADR-0590
    pub starts_unready: bool,
}

/// The output event → turn signal mapping function (ADR-0113). The backend hands out its own function and `OutputCore` holds the pointer
///   for the session's lifetime, calling it on every event.
///
/// ★Why a function pointer★: emit is the hot path on every agent output — dispatching by `AgentLaunch` per event would need a command
///   copy or manager retrace, and `Box<dyn Fn>` allocates. The backend is a stateless unit struct, so the mapping is a pure function taken
///   once at spawn:
///   zero allocation, locking and lookup.
pub type TurnClassifier = fn(&OutputEvent) -> Option<TurnSignal>;

/// Assemblies that need no observation (test harnesses) also plug this in to state "no signal" explicitly.
pub fn no_turn_signals(_event: &OutputEvent) -> Option<TurnSignal> {
    None
}

// ── The native port ─────────────────────────────────────────────────────────────────

// The `Program` implementation's handle and the native-only port live in [`native`]. Callers reach a harness through the
//   injected port ([`crate::harness_lookup::HarnessLookup`]) or the handle their activation resolved; the functions below take
//   that harness.

// ── Usage vendor keys ───────────────────────────────────────────────────────────

/// Every usage vendor key — the table the usage wire maps its vendor words to keys with. The probers are not here: the daemon
///   takes them from the harness registry (`AgentHarness::usage_probe`, ADR-0441) and hardcodes no vendor policy.
/// ★A new key must be an `AgentBackendKind` wire word★ — daemon `usage_service::book::wire_vendor` drops any other with a warning; the shell
///   `SlotContent::Usage` `show_*` fields, `usage_interest::interest_from_layout` and TS `SHOW_FIELD` (`usageCommands.ts`) must gain it too.
///
/// ★Kept apart from the harness registry until the usage wire is rewritten (T-263)★ (it keeps `AgentBackendKind`); each key equals
///   the vendor key the built-in plugin's prober reports (plugin-host `tests/builtin.rs`). Keys are distinct (a test measures it).
// ADR-0004
// ADR-0246
// ADR-0441
pub fn usage_vendor_keys() -> [UsageVendorKey; 2] {
    native::usage_vendor_keys()
}

/// Word → that vendor's usage key; `None` = no usage vendor has that word. ASCII case folded and trimmed — the wire (`"claude"`) and the bus
///   (any spelling of the id) reach one key.
/// ★The key comes from the table ([`usage_vendor_keys`]), not the incoming word★ — a key from the incoming spelling would
///   hit different entries.
// ADR-0441
pub fn usage_vendor_key(word: &str) -> Option<UsageVendorKey> {
    let word = word.trim();
    usage_vendor_keys()
        .into_iter()
        .find(|key| key.as_str().eq_ignore_ascii_case(word))
}

/// The built-in harness ids as the built-in plugin's manifest (`plugins/builtin-agent-harnesses/plugin.toml`) declares them —
///   the words `agent.new` and the usage wire key their backends by; the source the usage-key tests pair with.
#[cfg(test)]
pub(crate) fn builtin_harness_ids() -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/builtin-agent-harnesses/plugin.toml");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let manifest: toml::Table =
        toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    manifest["agent_harnesses"]
        .as_array()
        .expect("the manifest's agent_harnesses")
        .iter()
        .map(|h| h["id"].as_str().expect("a harness id").to_owned())
        .collect()
}

// ── Dispatch over a resolved harness ───────────────────────────────────────────────

/// Whether this profile **can be resumed with the stored sid** = the resume axis of its harness ∧ a stored sid exists.
///
/// ★Keeps the activation entries from each writing this rule★: boot restore, the command bus and WS all call here (the last two through
///   [`crate::manager::AgentManager::activation_mode`], which resolves the harness); a copy could transcribe one of the two terms and
///   only that entry would silently decide differently.
/// ★Does not know an explicit resume request★ — the calling entry decides whether to add it.
// ADR-0185
pub fn can_resume_profile(harness: &dyn AgentHarness, p: &AgentProfile) -> bool {
    can_resume_stored_session(harness, &p.command) && p.backend_session_id.is_some()
}

/// Canonical doc = [`AgentHarness::materialize`]. ★This call may write to disk★ (through `fs`, only inside the volatile folder).
///
/// ★The harness is never handed `fs` as is★ — it gets a port confined to `kit.volatile_dir`. A write anywhere else (the working
///   folder included) fails the placement (`place_in_volatile`).
// ADR-0334
// TRD S25 §1-5 (na) 6
pub fn materialize(
    harness: &dyn AgentHarness,
    c: &AgentLaunch,
    kit: &LaunchKit,
    cwd: &Path,
    fs: &dyn LaunchFs,
    ctx: &CallCtx,
) -> Result<LaunchArtifacts, HarnessCallError> {
    crate::launch::place_in_volatile(kit, fs, |confined| {
        match harness.materialize(c, kit, cwd, confined, ctx) {
            // A refusal joins the blocked-write text as today; an unavailable harness passes through as itself.
            Err(HarnessCallError::Refused(reason)) => Err(reason),
            answered => Ok(answered),
        }
    })
    .unwrap_or_else(|reason| Err(HarnessCallError::Refused(reason)))
}

/// The fail-closed gate **right before** assembly (canonical doc = [`AgentHarness::precheck_control_endpoint`]).
///
/// ★The assembly point must call this **after** the provision guard is armed★ — so a cut here reclaims the token and file already issued.
pub fn precheck_control_endpoint(
    harness: &dyn AgentHarness,
    c: &AgentLaunch,
    control: Option<&ControlEndpoint>,
    ctx: &CallCtx,
) -> Result<(), HarnessCallError> {
    harness.precheck_control_endpoint(c, control, ctx)
}

/// Whether this harness's link can be used only **after setting up a connection** = whether there is an axis to deliver the outcome.
///
/// ★The assembly point decides by this **whether to lay down** the delivery port★ — a port to a harness without the axis would make the
///   supervisor wait on a channel nobody calls. A `false` harness (shell · terminal mode) keeps the old path byte for byte.
/// ★Why the harness (ADR-0004)★: 「usable right after launch, or needs a round trip」 is per-program; the manager matching the launch would leak it.
/// ★An ACP launch always declares one★ — the bridge reports its handshake outcome whatever the harness's own answer.
// ADR-0475 decision 6
pub fn declares_link(harness: &dyn AgentHarness, c: &AgentLaunch) -> bool {
    harness.declares_link(c) || harness.transport_shape(c) == TransportShape::Acp
}

/// Canonical doc = [`AgentHarness::assigns_session_id`]. ★Never for an ACP launch, whatever the harness answers★ — the adapter
///   issues the id in its handshake; a UUID drawn here would take the first-submission latch first and the adapter's real id
///   would be refused as its second offer.
// ADR-0475 decision 9
// ADR-0226
pub fn assigns_session_id(harness: &dyn AgentHarness, c: &AgentLaunch) -> bool {
    harness.assigns_session_id(c) && harness.transport_shape(c) != TransportShape::Acp
}

/// Canonical doc = [`AgentHarness::can_resume_stored_session`]. ★Always for an ACP launch, whatever the harness answers★ — the
///   bridge reopens a stored session with `session/load` or `session/resume`, so a stored id is never dropped for Fresh before
///   the handshake.
// ADR-0475 decision 8
// ADR-0185
pub fn can_resume_stored_session(harness: &dyn AgentHarness, c: &AgentLaunch) -> bool {
    harness.can_resume_stored_session(c) || harness.transport_shape(c) == TransportShape::Acp
}

pub fn supports_control_channel(harness: &dyn AgentHarness) -> bool {
    harness.supports_control_channel()
}

/// Canonical doc = [`AgentHarness::accepts_mcp_config`] — asked per launch.
// ADR-0475 decision 4
pub fn accepts_mcp_config(harness: &dyn AgentHarness, c: &AgentLaunch) -> bool {
    harness.accepts_mcp_config(c)
}

/// Canonical doc = [`AgentHarness::writes_mcp_config_file`] — asked per launch.
// ADR-0475 decision 4
pub fn writes_mcp_config_file(harness: &dyn AgentHarness, c: &AgentLaunch) -> bool {
    harness.writes_mcp_config_file(c)
}

pub fn uses_mail(harness: &dyn AgentHarness) -> bool {
    harness.uses_mail()
}

/// Canonical doc = [`AgentHarness::build_spec`].
#[allow(clippy::too_many_arguments)]
pub fn build_command_spec(
    harness: &dyn AgentHarness,
    c: &AgentLaunch,
    mode: SpawnMode,
    session_id: Option<SessionId>,
    resume_session_id: Option<SessionId>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    control: Option<ControlEndpoint>,
    artifacts: &LaunchArtifacts,
    ctx: &CallCtx,
) -> Result<CommandSpec, HarnessCallError> {
    harness.build_spec(
        c,
        mode,
        session_id,
        resume_session_id,
        cwd,
        env,
        control,
        artifacts,
        ctx,
    )
}

pub fn transport_shape(harness: &dyn AgentHarness, c: &AgentLaunch) -> TransportShape {
    harness.transport_shape(c)
}

/// The real link and the aspect values on it are owned by [`AgentHarness::open_spawn`]; this function only forwards — a new harness
///   implements that method in its own folder and this function is untouched (swappability). ★This call launches the child process★ —
///   unlike the calls around it it has side effects, and if it fails that spawn does not hold.
// ADR-0191
#[allow(clippy::too_many_arguments)]
pub fn open_spawn(
    harness: &dyn AgentHarness,
    c: &AgentLaunch,
    spec: &CommandSpec,
    cols: u16,
    rows: u16,
    sid_sink: Option<SessionIdSink>,
    first_turn_sink: Option<FirstTurnSink>,
    resume_session_id: Option<SessionId>,
    link_sink: Option<LinkSink>,
    control: Option<&ControlEndpoint>,
    artifacts: &LaunchArtifacts,
) -> Result<SpawnParts, PtyError> {
    harness.open_spawn(
        c,
        spec,
        cols,
        rows,
        sid_sink,
        first_turn_sink,
        resume_session_id,
        link_sink,
        control,
        artifacts,
    )
}

pub fn turn_classifier(harness: &dyn AgentHarness) -> TurnClassifier {
    harness.turn_classifier()
}

pub fn reads_messages(harness: &dyn AgentHarness) -> bool {
    harness.reads_messages()
}

pub fn session_id_source(
    harness: &dyn AgentHarness,
    agent_id: AgentId,
    child_pid: u32,
    expected_sid: SessionId,
) -> Option<Box<dyn SessionIdSource>> {
    harness.session_id_source(agent_id, child_pid, expected_sid)
}

/// The kind a failed resume is classified as from `evidence` (canonical doc = [`AgentHarness::resume_failure_kind`]). A harness that
///   could not answer classifies as [`AgentFailureKind::Other`] (ADR-0441).
pub fn resume_failure_kind(
    harness: &dyn AgentHarness,
    evidence: &str,
    ctx: &CallCtx,
) -> Option<AgentFailureKind> {
    harness
        .resume_failure_kind(evidence, ctx)
        .unwrap_or(Some(AgentFailureKind::Other))
}

/// [`resume_failure_kind`] for a session still running: `Err` = the harness could not answer (busy, past the deadline), so
///   the resume is not settled — the caller keeps polling and never reads it as `Other`, which would end a live resume. The
///   classification after the exit is [`resume_failure_kind`] (ADR-0441).
// ADR-0441
pub fn live_resume_failure_kind(
    harness: &dyn AgentHarness,
    evidence: &str,
    ctx: &CallCtx,
) -> Result<Option<AgentFailureKind>, HarnessCallError> {
    harness.resume_failure_kind(evidence, ctx)
}

// ── Input submission (ADR-0004) ───────────────────────────────────────────────────

/// The physical link shape the backend requires — a **reported value**. The real link is built by [`AgentHarness::open_spawn`], and even
///   there this value is not matched again to pick a constructor (ADR-0191 — the only deciding switch is the resolved harness). The one
///   value the manager reads is [`TransportShape::Acp`], whose launch the bridge opens instead (ADR-0475 decision 2).
// ADR-0004
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportShape {
    /// Terminal (ConPTY/pty) — bytes as is, resize available.
    Pty,
    /// The ACP v1 bridge — the manager builds the launch with [`AgentHarness::chat_launch`] and opens the link itself, instead of
    ///   [`AgentHarness::build_spec`] and [`AgentHarness::open_spawn`]. A link that reports its outcome ([`declares_link`]).
    // ADR-0475 decision 2
    Acp,
}

/// How the session submits input to its transport — the tag the session receives at spawn and keeps. The transport always
///   receives the bytes as given; the tag decides only the submit bytes ([`InputEncoder::submit_sequence`]) and what counts as
///   a submitted turn ([`InputEncoder::submits_turn`]).
// ADR-0004
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEncoder {
    /// A keyboard through a PTY (terminal · shell) — Enter (CR) submits.
    Raw,
    /// The envelope **is made by the link** — one write is one turn.
    ///
    /// ★`Raw` is not reused★: `Raw` imitates a human keyboard through a PTY, so [`InputEncoder::submit_sequence`] emits a CR and the
    ///   session emits it **as a `send_input` call separate from the body** ([`crate::session::AgentSession::submit_input_observed`]);
    ///   reaching a link that builds
    ///   the envelope itself, it would send one more turn with an empty body.
    TransportFramed,
}

impl InputEncoder {
    /// The submit (turn start) bytes that must be sent once more **as a separate write** after the body. `None` = the one body
    ///   write is already the submit.
    ///
    /// ★Cannot be appended to the body write (measured 2026-08-17 — do not bring it back)★: `body + CR` in **one write** into a live
    ///   claude TUI leaves the text in the input box and the turn does not start. The submit depends on **when the receiver reads it**,
    ///   which one byte sequence cannot express — hence a separate question.
    /// ★Splitting the write alone is not enough★: **without a gap** the two writes bundle into one PTY chunk and one read, same as writing
    ///   together; so a paired wait is needed — [`SUBMIT_PACING`] (the two go together — do not fix one side).
    /// ★`Raw` = CR★ (terminal · shell imitate a human keyboard through a PTY; Enter = 0x0D). ★`TransportFramed` = None★: one body byte sequence
    ///   is one turn and the link
    ///   makes the envelope; a value here would make the session emit those bytes again **as a separate `send_input` call** and the link
    ///   would open an empty turn.
    /// ★The keystroke path does not look at this★: the only consumer is `AgentSession::submit_input_observed` ("one completed message =
    ///   one turn"); a submit inserted into terminal streaming input where a person types Enter (`write_input`) would submit a turn per
    ///   keystroke.
    // ADR-0004
    pub fn submit_sequence(&self) -> Option<&'static [u8]> {
        match self {
            InputEncoder::Raw => Some(b"\r"),
            InputEncoder::TransportFramed => None,
        }
    }

    /// Whether this one piece of input **submits a user turn** — the criterion the session id first-submission latch counts by.
    ///
    /// - `TransportFramed` → always `true`: 1 call = 1 complete user turn (the link makes one turn per write).
    /// - `Raw` → `true` if it contains the submit bytes (CR).
    ///
    /// ★The CR decision of `Raw` is tied to the frontend's key encoding★: Enter = CR is xterm's **default** encoding; a mode sending Enter
    ///   differently (kitty keyboard · win32-input-mode) makes this **silently** false, submits are not counted and every resume of that
    ///   mode disappears.
    /// Paired with [`InputEncoder::submit_sequence`], which stands on the same assumption — do not fix only one side.
    // ADR-0226
    pub fn submits_turn(&self, bytes: &[u8]) -> bool {
        match self {
            InputEncoder::Raw => bytes.contains(&b'\r'),
            InputEncoder::TransportFramed => true,
        }
    }
}

/// The **wait placed between** the body write and the submit write ([`InputEncoder::submit_sequence`]).
///
/// ★Needed (measured 2026-08-17 — do not delete)★: splitting the write alone does not submit — **without a gap** the two writes bundle
///   into one PTY chunk, the claude TUI receives them in **one read** and treats the CR as part of pasted text, keeping it in the input
///   box. What makes the
///   boundary is **the receiver's read boundary**, and this wait widens it.
/// ★The observation "it submits even with 0 delay" was a measurement error (do not bring it back)★: that measurement sent control-plane
///   commands **twice separately**, so websocket round trip and task switching had already opened a few ms; the delivery path writing
///   consecutively in the same function
///   has no gap and did not submit (reconfirmed with a live agent).
/// ★The value is not arbitrary (ADR-0038)★: tmux-based multi-agent orchestrators solving the same problem use 0.5 s against Claude Code
///   for the same reason (text and Enter close together race with the input buffer). Do not change it without grounds — shrinking brings
///   this defect back.
pub const SUBMIT_PACING: std::time::Duration = std::time::Duration::from_millis(500);

pub fn input_encoder(harness: &dyn AgentHarness, c: &AgentLaunch) -> InputEncoder {
    harness.input_encoder(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::OutputEvent;
    use uuid::Uuid;

    fn program() -> AgentLaunch {
        AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        }
    }

    // The harness a program launch resolves to — what the registry hands an activation of it (ADR-0441).
    fn harness(c: &AgentLaunch) -> &'static dyn AgentHarness {
        native::native_harness(c).expect("a native launch")
    }

    // ── ADR-0099 tripwire: the native program launch declares its channel capabilities consciously ──────
    //
    // The harness ids' declarations are their plugins' (plugin-host `tests/builtin.rs` for the built-in ones).
    //   (supports_control_channel, accepts_mcp_config, writes_mcp_config_file) of a program: a standalone process without
    //   messaging — no control channel, no MCP, no token file.
    // ADR-0099
    // ADR-0209
    #[test]
    fn backend_channel_matrix_is_consciously_declared() {
        let c = program();
        let h = harness(&c);
        assert_eq!(
            (
                h.supports_control_channel(),
                h.accepts_mcp_config(&c),
                h.writes_mcp_config_file(&c)
            ),
            (false, false, false),
            "a program launch declares no control channel (ADR-0099)"
        );
    }

    // ── ADR-0113/0004: turn-signal classifier dispatch (the mapping is owned by the backend, the vocabulary is shared) ──────────────

    #[test]
    fn a_backend_without_a_turn_mapping_is_silent() {
        let classify = turn_classifier(harness(&program()));
        let delta = OutputEvent::TextDelta {
            text: "x".into(),
            turn_id: None,
            message_id: None,
        };
        let done = OutputEvent::MessageDone {
            turn_id: None,
            message_id: None,
        };
        let meta = OutputEvent::Structured {
            kind: "session_meta".into(),
            json: "{}".into(),
        };
        for ev in [&delta, &done, &meta] {
            assert_eq!(
                classify(ev),
                None,
                "a backend that declared no mapping emits no signal for any event (default = silence)"
            );
        }
    }

    // ── ADR-0172/0004: resume-failure classification dispatch (text knowledge is owned by the backend) ──────────────────

    #[test]
    fn resume_failure_dispatch_stays_silent_for_a_backend_that_declared_nothing() {
        let tail = "\u{1b}[?25hNo conversation found with session ID: 8b1c…\r\n";
        assert_eq!(
            resume_failure_kind(harness(&program()), tail, &CallCtx::capped()),
            None,
            "a backend that declared nothing does not read someone else's text"
        );
    }

    #[test]
    fn raw_input_encoder_for_a_program() {
        assert_eq!(
            input_encoder(harness(&program()), &program()),
            InputEncoder::Raw
        );
    }

    // ── Mail eligibility: a program executes its input, so it is no reader of mail ──────────────────
    //
    // Criterion: true if it **reads and interprets** input (CLI coding agents etc.), false if it **executes** input (shell · REPL kinds).
    #[test]
    fn a_program_is_no_reader_of_mail() {
        assert!(
            !reads_messages(harness(&program())),
            "a program executes input — an envelope reaching it would run as a command"
        );
    }

    // ── Session two-axis tripwire ────────────────────
    //
    // ① assigns_session_id — whether **we** draw the id and hand it over at spawn. ② can_resume_stored_session — whether it can resume
    //   with that stored id; **does not ask who issued it**. A program has neither.
    // ADR-0185
    #[test]
    fn a_program_has_neither_session_axis() {
        let c = program();
        assert_eq!(
            (
                harness(&c).assigns_session_id(&c),
                harness(&c).can_resume_stored_session(&c)
            ),
            (false, false)
        );
    }

    /// The regression net of the decision the three activation entries call together — ★having a stored sid alone does not mean it can
    ///   resume★. Both terms are measured, so an entry reverted to `sid.is_some()` breaks its own test and this one.
    #[test]
    fn a_stored_sid_alone_does_not_make_a_profile_resumable() {
        let mut p = AgentProfile::new(
            "t".into(),
            program(),
            std::path::PathBuf::from("."),
            vec![],
            false,
        );
        p.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
        assert!(
            !can_resume_profile(harness(&p.command), &p),
            "a command whose resume axis is false does not resume even with a sid — turning it on would report a new conversation as resumed"
        );
    }

    // ── Codec-axis tripwire: the program launch's I/O codec ──────────
    //
    // ① input_encoder (how that program reads stdin) · ② transport_shape (terminal or pipe for that output): a program is a keyboard
    //   through a PTY.
    #[test]
    fn a_program_reads_raw_keys_through_a_pty() {
        let c = program();
        assert_eq!(input_encoder(harness(&c), &c), InputEncoder::Raw);
        assert_eq!(transport_shape(harness(&c), &c), TransportShape::Pty);
    }

    // ── The declared link shape and the link actually handed over ────────────────────────────────────────────
    //
    // ★Measured separately from the codec-axis declaration above (since ADR-0191)★: link creation lives in the backend's
    //   `open_spawn`, so a declared shape and the link handed over can drift apart; the runtime symptom is only a broken screen.
    // ★spec is not a real CLI★: `open_spawn` takes what to launch from spec and which link from command, so a probe ending
    //   immediately launches and only the link choice is looked at (ADR-0012).
    // ADR-0191
    #[cfg(windows)]
    #[test]
    fn declared_transport_shape_matches_the_transport_handed_over() {
        let probe = CommandSpec {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo shape-probe".into()],
            env: vec![],
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        };
        let c = program();
        assert_eq!(transport_shape(harness(&c), &c), TransportShape::Pty);
        let parts = harness(&c)
            .open_spawn(
                &c,
                &probe,
                80,
                24,
                None,
                None,
                None,
                None,
                None,
                &LaunchArtifacts::default(),
            )
            .expect("open_spawn");
        let caps = parts.transport.capabilities();
        let actual = (caps.output.terminal_bytes, caps.control.resize);
        parts.transport.shutdown();
        assert_eq!(
            actual,
            (true, true),
            "a declared Pty must hand over a link with terminal bytes and resize"
        );
    }

    // ── Submit bytes (submit_sequence) — per encoder, "does the body write alone fail to start a turn" ──────────────
    #[test]
    fn submit_sequence_is_cr_for_raw_and_absent_for_a_framing_link() {
        assert_eq!(
            InputEncoder::Raw.submit_sequence(),
            Some(b"\r".as_slice()),
            "terminal · shell imitate a PTY keyboard — Enter = CR"
        );
        assert_eq!(
            InputEncoder::TransportFramed.submit_sequence(),
            None,
            "one body is one turn — a separate submit write would open an empty turn"
        );
    }

    // ── Turn submit decision (submits_turn) — the criterion of the session id first-submission latch (ADR-0226) ──────────────────
    /// ★The assumption is baked into the name★: this stands on xterm's default key encoding (Enter = CR); if a mode sending Enter
    ///   differently comes in, **the decision itself**, not this entry, must be revisited.
    #[test]
    fn raw_submission_is_cr_under_default_xterm_encoding() {
        assert!(
            !InputEncoder::Raw.submits_turn(b"hel"),
            "a keystroke fragment without CR is not a turn"
        );
        assert!(
            !InputEncoder::Raw.submits_turn(b""),
            "an empty fragment is not a turn"
        );
        assert!(
            !InputEncoder::Raw.submits_turn(b"\n"),
            "LF is not Enter in xterm's default key encoding"
        );
        assert!(InputEncoder::Raw.submits_turn(b"\r"), "Enter alone");
        assert!(
            InputEncoder::Raw.submits_turn(b"hello\r"),
            "Enter after the body came in the same fragment"
        );
        assert!(
            InputEncoder::Raw.submits_turn(b"a\rb"),
            "a fragment with a CR in the middle, like a paste, also counts as a submit"
        );
    }

    #[test]
    fn structured_encoders_always_submit_a_turn() {
        let encoder = InputEncoder::TransportFramed;
        assert!(
            encoder.submits_turn(b"hello"),
            "{encoder:?}: 1 call = 1 user turn — a turn even without CR"
        );
        assert!(
            encoder.submits_turn(b""),
            "{encoder:?}: the call itself is a turn regardless of content"
        );
    }

    /// ★An encoder emitting submit bytes counts them as a turn★ — mail delivery counts with `submits_turn(submit bytes)` ahead of them, so
    ///   if only one side (e.g. `Raw`'s submit bytes) changes, mail is **silently** not counted and that agent's resume disappears.
    // ADR-0226
    #[test]
    fn every_submit_sequence_counts_as_a_turn_submission() {
        // If the variants grow, this match breaks compilation — a signal to add to the list below.
        let _exhaustive = |e: InputEncoder| match e {
            InputEncoder::Raw | InputEncoder::TransportFramed => {}
        };
        for encoder in [InputEncoder::Raw, InputEncoder::TransportFramed] {
            if let Some(submit) = encoder.submit_sequence() {
                assert!(
                    encoder.submits_turn(submit),
                    "{encoder:?}: the submit bytes {submit:?} are not counted as a turn submit — mail cannot call persistence"
                );
            }
        }
    }

    // ── Usage vendor keys ──────────────────────────────────────────────────────────

    #[test]
    fn usage_vendor_keys_are_the_agent_new_backend_words() {
        let words = crate::backend::builtin_harness_ids();
        assert_eq!(
            usage_vendor_keys().len(),
            words.len(),
            "keys and `agent.new` words must pair one to one: {words:?}"
        );
        for word in &words {
            let key = usage_vendor_key(word)
                .unwrap_or_else(|| panic!("no usage key for the `agent.new` word {word}"));
            assert!(
                key.as_str().eq_ignore_ascii_case(word),
                "{word} → {}",
                key.as_str()
            );
        }
    }

    #[test]
    fn usage_vendor_keys_are_unique() {
        let keys = usage_vendor_keys();
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                assert!(
                    !a.as_str().eq_ignore_ascii_case(b.as_str()),
                    "keys overlap: {}",
                    a.as_str()
                );
            }
        }
    }

    #[test]
    fn usage_vendor_key_folds_case_and_trims_and_refuses_unknown_words() {
        for spellings in [
            ["claude", "Claude", "CLAUDE", " claude"],
            ["codex", "Codex", "CODEX", "codex "],
        ] {
            let canonical =
                usage_vendor_key(spellings[0]).unwrap_or_else(|| panic!("{}", spellings[0]));
            for word in spellings {
                let key = usage_vendor_key(word).unwrap_or_else(|| panic!("{word}"));
                assert_eq!(key, canonical, "{word}");
            }
        }
        for unknown in ["", "codx", "gemini", "shell", "cl aude"] {
            assert!(
                usage_vendor_key(unknown).is_none(),
                "unknown word {unknown:?}"
            );
        }
    }

    // ── launch-material placement (ADR-0334) ──

    /// A fake that records every spot a write through the placement port tried — measures 「no writes」.
    #[derive(Default)]
    struct RecordingFs {
        writes: std::sync::Mutex<Vec<PathBuf>>,
    }

    impl LaunchFs for RecordingFs {
        fn write_file(&self, path: &Path, _bytes: &[u8]) -> std::io::Result<()> {
            self.writes.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }

        fn link_dir(&self, link: &Path, _target: &Path) -> std::io::Result<()> {
            self.writes.lock().unwrap().push(link.to_path_buf());
            Ok(())
        }

        fn exists(&self, _path: &Path) -> bool {
            false
        }

        fn is_link(&self, _path: &Path) -> std::io::Result<bool> {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }

    fn noop_kit_for(command: &AgentLaunch, cwd: &Path) -> LaunchKit {
        use crate::launch::{LaunchKitSource, NoopLaunchKits};

        let profile = AgentProfile::new(
            "materialize".to_string(),
            command.clone(),
            cwd.to_path_buf(),
            Vec::new(),
            false,
        );
        let plan = NoopLaunchKits.check(&profile).expect("Noop never blocks");
        NoopLaunchKits
            .prepare(plan, profile.id, 1)
            .expect("Noop prepare")
    }

    fn materialize_program(
        kit: &LaunchKit,
        cwd: &Path,
        fs: &dyn LaunchFs,
    ) -> Result<LaunchArtifacts, String> {
        let c = program();
        super::materialize(harness(&c), &c, kit, cwd, fs, &CallCtx::capped())
            .map_err(|e| e.to_string())
    }

    /// Noop materials are placed as nothing to carry · no writes — the premise that the argv the golden
    /// (`tests/launch_argv_golden.rs`) measures with the default `artifacts` is the argv of a production Noop spawn.
    #[test]
    fn a_noop_kit_materializes_to_nothing_for_a_program() {
        let cwd = std::env::temp_dir();
        let fs = RecordingFs::default();
        assert_eq!(
            materialize_program(&noop_kit_for(&program(), &cwd), &cwd, &fs),
            Ok(LaunchArtifacts::default())
        );
        assert_eq!(*fs.writes.lock().unwrap(), Vec::<PathBuf>::new());
    }

    /// An empty real kit places nothing and writes nothing, but `real` is carried as planned — the default `materialize`.
    #[test]
    fn the_default_materialize_carries_real_and_nothing_else() {
        let cwd = std::path::absolute("/engram-fake/default-materialize").unwrap();
        let mut kit = noop_kit_for(&program(), &cwd);
        kit.plan.real = true;
        let fs = RecordingFs::default();
        assert_eq!(
            materialize_program(&kit, &cwd, &fs),
            Ok(LaunchArtifacts {
                real: true,
                ..LaunchArtifacts::default()
            })
        );
        assert_eq!(*fs.writes.lock().unwrap(), Vec::<PathBuf>::new());
    }
}
