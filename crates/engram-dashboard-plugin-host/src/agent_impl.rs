//! `PluginHarness` as the agent crate's [`AgentHarness`]: every method answers from the manifest unless the guest
//! overrides the matching export (ADR-0438 decision 1). Terminal mode only — chat stays on the native legacy path until
//! S52.5, so a chat launch here gets the typed refusal [`chat_not_supported`], never a panic.
//!
//! **The launch path**
//! - `materialize`: the launch request from the kit, checked against the live bearers, then the guest's
//!   `materialize`; every fs-op is checked before the first is applied (plain paths inside the launch folder, links only to
//!   the kit's skill folders, nothing written through a link), then they go through the confined [`LaunchFs`] the caller
//!   passes, and the artifacts come back as [`LaunchArtifacts`]. The trait gives this call no agent id, epoch, session,
//!   profile env or control channel, so the request carries them empty (`""`, `0`, fresh, none) — and no placeholder
//!   exists to substitute in its file contents (the WIT `launch-req` says so).
//! - `build_spec`: the request again, now with the session, the profile env without `ENGRAM_*` names and — with a
//!   control channel — this launch's placeholders (a fresh nonce per launch); then the guest's `terminal-launch` (or the
//!   manifest default) with the `ENGRAM_*` names the guest set dropped, the placeholders replaced in env values, the
//!   profile's own `ENGRAM_*` entries added back, the control-channel env added by the host
//!   ([`mechanisms::inject_cli_entrance`]), the program resolved with the final env,
//!   the platform's launch command built while the args still hold the placeholders, then the placeholders replaced in
//!   it ([`CommandSpec::from_launch`]). The trait gives this call no kit either, so the request's kit is empty — the
//!   materials reach the guest as `terminal-launch`'s `artifacts`.
//!
//! **Guest errors**: a guest `err` is the harness's refusal ([`HarnessCallError::Refused`]); a call that did not answer
//! (loading, busy, late, trapped, disabled) or a secret-rule refusal is [`HarnessCallError::Unavailable`] — both fail a
//! launch closed.
// ADR-0209
// ADR-0438
// ADR-0439
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::{
    no_turn_signals, AgentHarness, CallCtx, FirstTurnSink, HarnessCallError, InputEncoder,
    SessionIdSink, SettingsView, SpawnParts,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use engram_dashboard_agent::mechanisms::{self, HeldFileThreadId, PidJson};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::session_tracker::SessionIdSource;
use engram_dashboard_agent::transport::pty::PtyTransport;
use engram_dashboard_agent::transport::LinkSink;
use engram_dashboard_agent::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, DeliveryAck, MidTurnPolicy, ModelCaps,
    PtyError, SessionCaps, TOKEN_ENV,
};
use engram_dashboard_agent::usage::UsageProbe;
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_platform::fs::{path_key, same_path, PathKey};
use engram_dashboard_platform::shell::{self, launch_command, resolve_program, LaunchCommand};
use uuid::Uuid;

use crate::convert::{self, Placeholders};
use crate::harness::{GuestAnswer, PluginHarness};
use crate::imports::is_engram_name;
use crate::manifest::{McpTerminal, SessionIdSource as SessionIdMechanism, Terminal};
use crate::runtime::CallError;
use crate::settings_view::PluginSettingsView;
use crate::usage::PluginUsageProbe;

/// The refusal of a chat launch: chat runs on the native legacy path until S52.5.
pub(crate) fn chat_not_supported(harness: &str) -> HarnessCallError {
    HarnessCallError::Refused(format!(
        "chat mode is not supported by the plugin harness {harness:?} yet"
    ))
}

/// A guest answer of a call that must reach the guest: not answered or not overridden is [`HarnessCallError::Unavailable`].
pub(crate) fn answered<T>(call: &str, answer: GuestAnswer<T>) -> Result<T, HarnessCallError> {
    match answer {
        Some(Ok(value)) => Ok(value),
        Some(Err(error)) => Err(unavailable(call, &error)),
        None => Err(HarnessCallError::Unavailable(format!(
            "{call}: the guest does not answer it"
        ))),
    }
}

pub(crate) fn unavailable(call: &str, error: &CallError) -> HarnessCallError {
    HarnessCallError::Unavailable(format!("{call}: {error}"))
}

/// A guest answer that broke the record contract (malformed JSON, a word past the bound) — the guest could not be read.
pub(crate) fn malformed(call: &str, why: String) -> HarnessCallError {
    HarnessCallError::Unavailable(format!("{call}: {why}"))
}

impl PluginHarness {
    fn terminal(&self) -> Option<&Terminal> {
        self.manifest().terminal.as_ref()
    }

    /// The launch request of `command` in terminal mode (`Err` = chat, or a launch that is not this harness's).
    fn terminal_extra_args<'a>(
        &self,
        command: &'a AgentLaunch,
    ) -> Result<&'a [String], HarnessCallError> {
        match command {
            AgentLaunch::Harness {
                mode: AgentOutputFormat::Terminal,
                extra_args,
                ..
            } => Ok(extra_args),
            AgentLaunch::Harness { .. } => Err(chat_not_supported(self.id())),
            AgentLaunch::Program { .. } => Err(HarnessCallError::Refused(format!(
                "a program launch is not the plugin harness {:?}",
                self.id()
            ))),
        }
    }

    fn is_terminal(command: &AgentLaunch) -> bool {
        command.mode() == Some(AgentOutputFormat::Terminal)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_req(
        &self,
        extra_args: &[String],
        kit: &LaunchKit,
        cwd: &Path,
        agent_id: String,
        epoch: u32,
        session: api::SessionRef,
        profile_env: api::EnvList,
        mail: Option<api::MailAttachment>,
    ) -> Result<api::LaunchReq, HarnessCallError> {
        let instructions_text = kit
            .instructions_file
            .as_deref()
            .map(std::fs::read_to_string)
            .transpose()
            .map_err(|e| {
                HarnessCallError::Refused(format!("cannot read the merged instructions file: {e}"))
            })?;
        Ok(api::LaunchReq {
            agent_id,
            epoch,
            mode: api::LaunchMode::Terminal,
            cwd: convert::utf8(cwd).map_err(HarnessCallError::Refused)?,
            session,
            profile_env,
            extra_args: extra_args.to_vec(),
            // The profile has no CLI path of its own (`AgentLaunch` carries none): the guest names the manifest `cli`.
            user_cli_path: None,
            kit: convert::launch_kit(kit, instructions_text).map_err(HarnessCallError::Refused)?,
            mail,
        })
    }

    /// The manifest default of `terminal-launch`: the manifest `cli` with the terminal `args`, then the session args with
    ///   `{sid}` replaced, then the agent's pass-through args, in the profile env and the working folder.
    fn default_launch(
        &self,
        req: &api::LaunchReq,
        env: Vec<(String, String)>,
    ) -> Result<api::LaunchSpec, HarnessCallError> {
        let id = self.id();
        let terminal = self.terminal().ok_or_else(|| {
            HarnessCallError::Refused(format!("harness {id:?} has no terminal mode"))
        })?;
        let program = self.manifest().cli.clone().ok_or_else(|| {
            HarnessCallError::Refused(format!("harness {id:?} names no cli in its manifest"))
        })?;
        let with_sid = |template: &[String],
                        sid: Option<&str>|
         -> Result<Vec<String>, HarnessCallError> {
            template
                .iter()
                .map(|arg| match (arg.contains(SID), sid) {
                    (false, _) => Ok(arg.clone()),
                    (true, Some(sid)) => Ok(arg.replace(SID, sid)),
                    (true, None) => Err(HarnessCallError::Refused(format!(
                        "harness {id:?}: a session argument needs a session id this launch does not have"
                    ))),
                })
                .collect()
        };
        let session_args = match &req.session {
            api::SessionRef::Fresh => with_sid(&terminal.new_session_args, None)?,
            api::SessionRef::Assigned(sid) => with_sid(&terminal.new_session_args, Some(sid))?,
            api::SessionRef::Resume(sid) => match &terminal.resume_args {
                Some(args) => with_sid(args, Some(sid))?,
                None => {
                    return Err(HarnessCallError::Refused(format!(
                        "harness {id:?} cannot resume a session"
                    )))
                }
            },
        };
        let mut args = terminal.args.clone();
        args.extend(session_args);
        args.extend(req.extra_args.iter().cloned());
        Ok(api::LaunchSpec {
            program,
            args,
            env,
            cwd: req.cwd.clone(),
        })
    }
}

/// The session-id placeholder of the manifest's session args.
const SID: &str = "{sid}";

/// The resume handle a launch uses, by the harness's session-id mechanism. A harness whose id the held-file capture
///   discovers names its session only by a UUID (the capture reads nothing else): it gets the stored id in canonical form,
///   and a nil spelling or a non-UUID reads as no resume — the native held-file harness's rule, and what the built-in
///   codex guest's `resume_argument` takes. Any other harness gets the id unchanged, so a guest that refuses a nil id (as
///   native claude does) fails loudly. `session_ref` (the argv) and `open_spawn` (the capture) both take it, so the launch
///   and its observer agree.
// ADR-0218
// ADR-0475 decision 9
fn resume_handle(id: Option<SessionId>, nil_is_no_resume: bool) -> Option<SessionId> {
    if !nil_is_no_resume {
        return id;
    }
    id.and_then(|id| id.as_uuid())
        .filter(|id| !id.is_nil())
        .map(SessionId::from)
}

/// `nil_is_no_resume` = [`resume_handle`]'s rule for this harness ([`PluginHarness::held_file_session_id`]).
fn session_ref(
    mode: SpawnMode,
    session_id: Option<SessionId>,
    resume_session_id: Option<SessionId>,
    nil_is_no_resume: bool,
) -> api::SessionRef {
    match mode {
        SpawnMode::Fresh => session_id.map_or(api::SessionRef::Fresh, |id| {
            api::SessionRef::Assigned(String::from(id))
        }),
        SpawnMode::Resume => resume_handle(resume_session_id.or(session_id), nil_is_no_resume)
            .map_or(api::SessionRef::Fresh, |id| {
                api::SessionRef::Resume(String::from(id))
            }),
    }
}

/// The profile env as a guest may see it — `ENGRAM_*` names removed (secret rule).
pub(crate) fn guest_env(env: &[(String, String)]) -> api::EnvList {
    env.iter()
        .filter(|(name, _)| !is_engram_name(name))
        .cloned()
        .collect()
}

/// A path an fs-op names: relative to the launch folder, plain names only ([`mechanisms::plain_relative_path`]).
fn inside_launch_folder(volatile: &Path, relative: &str) -> Result<PathBuf, HarnessCallError> {
    if !mechanisms::plain_relative_path(relative) {
        return Err(HarnessCallError::Refused(format!(
            "materialize: {relative:?} is not a plain path inside the launch folder"
        )));
    }
    Ok(volatile.join(relative))
}

/// The names of an fs-op path, for comparing two ops' places — each name case-folded only where the platform folds case
///   (its path-key rule: NTFS's uppercase table on Windows, as spelled elsewhere).
fn op_names(relative: &str) -> Vec<PathKey> {
    relative
        .split(['/', '\\'])
        .map(|name| path_key(Path::new(name)))
        .collect()
}

/// One fs-op after its checks, ready to apply.
enum CheckedOp {
    Write {
        at: PathBuf,
        label: String,
        contents: String,
    },
    Link {
        at: PathBuf,
        label: String,
        target: PathBuf,
    },
}

/// Checks every fs-op before any is applied, so a refusal of this check writes nothing: each path plain inside the launch
///   folder, each link target one of the kit's skill folders, and no op at or under a linked folder, or under a written
///   file (it would write into the skill folder through the link, or fail half-way). A failure while applying (the disk, or
///   the confined [`LaunchFs`] refusing a place) can still leave the ops before it written — that second layer only keeps
///   every write inside the launch folder.
fn check_fs_ops(
    ops: Vec<api::FsOp>,
    volatile: &Path,
    kit: &LaunchKit,
) -> Result<Vec<CheckedOp>, HarnessCallError> {
    let mut checked = Vec::with_capacity(ops.len());
    for op in ops {
        checked.push(match op {
            api::FsOp::WriteFile(api::WriteFileOp { path, contents }) => CheckedOp::Write {
                at: inside_launch_folder(volatile, &path)?,
                label: path,
                contents,
            },
            api::FsOp::LinkDir(api::LinkDirOp { link, target }) => {
                let at = inside_launch_folder(volatile, &link)?;
                // A link may only point at one of the kit's skill folders: anywhere else (the data folder,
                //   whose mcp-config files hold tokens) a third-party guest could expose to the child.
                let target = PathBuf::from(target);
                if !kit.skills.iter().any(|skill| same_path(&skill.dir, &target)) {
                    return Err(HarnessCallError::Refused(format!(
                        "materialize: {link:?} links to {target:?}, which is not a skill folder of this launch"
                    )));
                }
                CheckedOp::Link {
                    at,
                    label: link,
                    target,
                }
            }
        });
    }
    // A link or a written file is a leaf: no op names a place under it, and no other op names a link's place. Sorted by
    //   names, every place under a leaf follows it directly, so neighbours are all that need comparing (O(n log n)).
    let mut places: Vec<(Vec<PathKey>, &str, bool)> = checked
        .iter()
        .map(|op| match op {
            CheckedOp::Write { label, .. } => (op_names(label), label.as_str(), false),
            CheckedOp::Link { label, .. } => (op_names(label), label.as_str(), true),
        })
        .collect();
    places.sort_by(|a, b| a.0.cmp(&b.0));
    for pair in places.windows(2) {
        let [(leaf, leaf_label, leaf_link), (names, label, link)] = pair else {
            continue;
        };
        let under = names.len() > leaf.len() && names.starts_with(leaf);
        let same_link = names == leaf && (*leaf_link || *link);
        if under || same_link {
            return Err(HarnessCallError::Refused(format!(
                "materialize: {label:?} lies at or under {leaf_label:?}, which another fs-op makes a link or a file"
            )));
        }
    }
    Ok(checked)
}

impl AgentHarness for PluginHarness {
    fn assigns_session_id(&self, command: &AgentLaunch) -> bool {
        Self::is_terminal(command)
            && self.terminal().is_some_and(|terminal| {
                terminal
                    .new_session_args
                    .iter()
                    .any(|arg| arg.contains(SID))
            })
    }

    fn can_resume_stored_session(&self, command: &AgentLaunch) -> bool {
        Self::is_terminal(command)
            && self
                .terminal()
                .is_some_and(|terminal| terminal.resume_args.is_some())
    }

    fn supports_control_channel(&self) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.cli_entrance)
    }

    fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.mcp_terminal != McpTerminal::None)
    }

    fn writes_mcp_config_file(&self, _command: &AgentLaunch) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.mcp_terminal == McpTerminal::ConfigFile)
    }

    fn materialize(
        &self,
        command: &AgentLaunch,
        kit: &LaunchKit,
        cwd: &Path,
        fs: &dyn LaunchFs,
        ctx: &CallCtx,
    ) -> Result<LaunchArtifacts, HarnessCallError> {
        let extra_args = self.terminal_extra_args(command)?;
        if !self.overrides("materialize") {
            return Ok(LaunchArtifacts {
                real: kit.plan.real,
                ..LaunchArtifacts::default()
            });
        }
        let req = self.launch_req(
            extra_args,
            kit,
            cwd,
            String::new(),
            0,
            api::SessionRef::Fresh,
            Vec::new(),
            None,
        )?;
        self.bearers().check("materialize", &[&req])?;
        let materialized = answered("materialize", self.guest_materialize(req, ctx.deadline()))?
            .map_err(HarnessCallError::Refused)?;
        let api::Materialized { ops, artifacts } = materialized;
        if !ops.is_empty() {
            let volatile = kit.volatile_dir.as_deref().ok_or_else(|| {
                HarnessCallError::Refused("materialize: no launch folder to write in".to_owned())
            })?;
            for op in check_fs_ops(ops, volatile, kit)? {
                match op {
                    CheckedOp::Write {
                        at,
                        label,
                        contents,
                    } => fs.write_file(&at, contents.as_bytes()).map_err(|e| {
                        HarnessCallError::Refused(format!("materialize: writing {label:?}: {e}"))
                    })?,
                    CheckedOp::Link { at, label, target } => {
                        fs.link_dir(&at, &target).map_err(|e| {
                            HarnessCallError::Refused(format!(
                                "materialize: linking {label:?}: {e}"
                            ))
                        })?
                    }
                }
            }
        }
        convert::artifacts_from_api(artifacts).map_err(|why| malformed("materialize", why))
    }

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
    ) -> Result<CommandSpec, HarnessCallError> {
        let token = control.as_ref().map(|endpoint| endpoint.token.clone());
        self.terminal_spec(
            command,
            mode,
            session_id,
            resume_session_id,
            cwd,
            env,
            control,
            artifacts,
            ctx,
        )
        .map_err(|error| match &token {
            Some(token) => without_token(error, token),
            None => error,
        })
    }

    fn precheck_control_endpoint(
        &self,
        command: &AgentLaunch,
        _control: Option<&ControlEndpoint>,
        _ctx: &CallCtx,
    ) -> Result<(), HarnessCallError> {
        // A guest that cannot use the channel refuses in `terminal-launch` (its `err` cancels the spawn).
        self.terminal_extra_args(command).map(|_| ())
    }

    fn capabilities(&self, command: &AgentLaunch) -> BackendCaps {
        BackendCaps {
            session: SessionCaps {
                resume: self.can_resume_stored_session(command),
                snapshot: false,
                cwd_env: true,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        }
    }

    // The default `open_spawn` with the `held-file-thread-id` capture added: the lock appears only once the child is up.
    // ADR-0218
    fn open_spawn(
        &self,
        command: &AgentLaunch,
        spec: &CommandSpec,
        cols: u16,
        rows: u16,
        sid_sink: Option<SessionIdSink>,
        first_turn_sink: Option<FirstTurnSink>,
        resume_session_id: Option<SessionId>,
        _link_sink: Option<LinkSink>,
        _control: Option<&ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
    ) -> Result<SpawnParts, PtyError> {
        self.terminal_extra_args(command)
            .map_err(|e| PtyError::SpawnFailed(e.to_string()))?;
        // The session counts submissions in terminal mode; no link-owned turn.
        drop(first_turn_sink);
        let (transport, child_pid) = PtyTransport::open(spec, cols, rows)?;
        if let Some(capture) = self.held_file_capture() {
            let resumes_by_argv =
                resume_handle(resume_session_id, self.held_file_session_id()).is_some();
            capture.start_capture(&spec.env, resumes_by_argv, child_pid, sid_sink);
        }
        Ok(SpawnParts {
            transport: Box::new(transport),
            child_pid,
            backend_caps: self.capabilities(command),
            encoder: InputEncoder::Raw,
            turn_classifier: no_turn_signals,
            reads_messages: self.reads_messages(),
            mid_turn: MidTurnPolicy::None,
            delivery_ack: Arc::new(DeliveryAck::new()),
        })
    }

    fn resume_failure_kind(
        &self,
        evidence: &str,
        ctx: &CallCtx,
    ) -> Result<Option<AgentFailureKind>, HarnessCallError> {
        // An empty evidence holds nothing to classify — no guest call (the live poll asks every 100 ms, ADR-0172).
        if evidence.is_empty() || !self.overrides("resume-failure-kind") {
            return Ok(None);
        }
        let evidence = evidence.to_owned();
        self.bearers().check("resume-failure-kind", &[&evidence])?;
        let word = answered(
            "resume-failure-kind",
            self.guest_resume_failure_kind(evidence, ctx.deadline()),
        )?;
        Ok(word.as_deref().map(convert::failure_kind))
    }

    fn reads_messages(&self) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_none_or(|mail| mail.reads_messages)
    }

    fn uses_mail(&self) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.cli_mail)
    }

    fn session_id_source(
        &self,
        agent_id: AgentId,
        child_pid: u32,
        expected_sid: SessionId,
    ) -> Option<Box<dyn SessionIdSource>> {
        match self.terminal()?.session_id_source.as_ref()? {
            SessionIdMechanism::PidJson {
                dir_env,
                dir_default,
                subdir,
                field,
            } => PidJson {
                dir_env: dir_env.clone(),
                dir_default: dir_default.clone(),
                subdir: subdir.clone(),
                field: field.clone(),
            }
            .session_id_source(agent_id, child_pid, expected_sid),
            SessionIdMechanism::HeldFileThreadId { .. } => None,
        }
    }

    fn settings_view(
        &self,
        _ctx: &CallCtx,
    ) -> Result<Option<Arc<dyn SettingsView>>, HarnessCallError> {
        Ok(Some(Arc::new(PluginSettingsView::new(self.clone()))))
    }

    fn usage_probe(&self, ctx: &CallCtx) -> Result<Option<Arc<dyn UsageProbe>>, HarnessCallError> {
        PluginUsageProbe::for_harness(self, ctx)
    }
}

impl PluginHarness {
    /// [`AgentHarness::build_spec`]'s work; the caller takes the token out of its error texts.
    #[allow(clippy::too_many_arguments)]
    fn terminal_spec(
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
    ) -> Result<CommandSpec, HarnessCallError> {
        let extra_args = self.terminal_extra_args(command)?;
        let placeholders = Placeholders::new(&Uuid::new_v4().simple().to_string());
        // The profile's own `ENGRAM_*` entries never go to the guest (`guest_env`); they rejoin the child's env below.
        let profile_engram: Vec<(String, String)> = env
            .iter()
            .filter(|(name, _)| is_engram_name(name))
            .cloned()
            .collect();
        // The trait gives this call no kit: `terminal-launch` gets the materials as `artifacts`, and the request's kit is empty.
        let kit = empty_launch_kit();
        let (agent_id, epoch) = control.as_ref().map_or((String::new(), 0), |endpoint| {
            (endpoint.agent_id.to_string(), endpoint.epoch)
        });
        let req = self.launch_req(
            extra_args,
            &kit,
            &cwd,
            agent_id,
            epoch,
            session_ref(
                mode,
                session_id,
                resume_session_id,
                self.held_file_session_id(),
            ),
            guest_env(&env),
            control
                .as_ref()
                .map(|endpoint| convert::mail_attachment(endpoint, &placeholders))
                .transpose()
                .map_err(HarnessCallError::Refused)?,
        )?;
        let guest = self.overrides("terminal-launch");
        let spec = if guest {
            let guest_artifacts =
                convert::artifacts_to_api(artifacts).map_err(HarnessCallError::Refused)?;
            self.bearers()
                .check("terminal-launch", &[&req, &guest_artifacts])?;
            answered(
                "terminal-launch",
                self.guest_terminal_launch(req, guest_artifacts, ctx.deadline()),
            )?
            .map_err(HarnessCallError::Refused)?
        } else {
            self.default_launch(&req, env)?
        };
        let api::LaunchSpec {
            program,
            args,
            mut env,
            cwd,
        } = spec;
        if guest {
            // The WIT reserves `ENGRAM_*` to the host: a guest's would shadow or forge the control env added below.
            let before = env.len();
            env.retain(|(name, _)| !is_engram_name(name));
            if env.len() != before {
                tracing::warn!(
                    harness = %self.id(),
                    dropped = before - env.len(),
                    "terminal-launch: ENGRAM_* names the guest set are dropped (secret rule)"
                );
            }
            // As the native harnesses pass them: the profile's `ENGRAM_*` entries reach the child, and the control-channel
            //   env added after them wins a name both set.
            env.extend(profile_engram);
        }
        if let Some(endpoint) = &control {
            for (_, value) in &mut env {
                *value = placeholders.substitute(value, &endpoint.token, TOKEN_ENV);
            }
            mechanisms::inject_cli_entrance(&mut env, endpoint);
        }
        let cwd = PathBuf::from(cwd);
        let resolved =
            resolve_program(&program, &env, &[], &cwd).map_err(HarnessCallError::Refused)?;
        // ADR-0438: built while the args still hold the placeholders, so a refusal of a token-bearing argument names the
        //   placeholder, never the token; the token goes in after.
        let launch = launch_command(&resolved, args).map_err(HarnessCallError::Refused)?;
        let launch = match &control {
            Some(endpoint) => with_token(launch, &placeholders, &endpoint.token)?,
            None => launch,
        };
        console_line_fits(&launch)?;
        Ok(CommandSpec::from_launch(launch, env, cwd))
    }
}

/// `launch` with this launch's placeholders replaced by the token and the name of its variable. A console line (a Windows
///   script shim) takes the token where its quoting left the placeholder, so only a token of ASCII letters, digits, `-`,
///   `_` and `.` goes in — it needs no quoting and `cmd.exe` passes it unchanged (the daemon's tokens are hex).
fn with_token(
    launch: LaunchCommand,
    placeholders: &Placeholders,
    token: &str,
) -> Result<LaunchCommand, HarnessCallError> {
    Ok(match launch {
        LaunchCommand::Direct { program, args } => LaunchCommand::Direct {
            program,
            args: args
                .iter()
                .map(|arg| placeholders.substitute(arg, token, TOKEN_ENV))
                .collect(),
        },
        LaunchCommand::ConsoleLine { program, line } => {
            let plain = token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !plain {
                return Err(HarnessCallError::Refused(
                    "the bearer token holds a character a console line cannot carry unchanged"
                        .to_owned(),
                ));
            }
            LaunchCommand::ConsoleLine {
                program,
                line: placeholders.substitute(&line, token, TOKEN_ENV),
            }
        }
    })
}

/// Refuses a console line (a Windows script shim) longer than `cmd.exe` runs (platform `shell::console_line_fits`). The
///   guest's own budget does not count the wrapping (`/d /v:off /s /c`, the outer quotes, the resolved shim path), so the
///   host checks the final line. The reason names lengths only — the line holds the token.
fn console_line_fits(launch: &LaunchCommand) -> Result<(), HarnessCallError> {
    shell::console_line_fits(launch).map_err(HarnessCallError::Refused)
}

/// What a reason shows in place of a bearer token.
const TOKEN_REDACTED: &str = "<bearer token>";

/// `error` with every `token` in its reason replaced — defence in depth: no step of `build_spec` puts the token in a
///   reason, and none may start to.
fn without_token(error: HarnessCallError, token: &str) -> HarnessCallError {
    if token.is_empty() {
        return error;
    }
    match error {
        HarnessCallError::Refused(reason) => {
            HarnessCallError::Refused(reason.replace(token, TOKEN_REDACTED))
        }
        HarnessCallError::Unavailable(reason) => {
            HarnessCallError::Unavailable(reason.replace(token, TOKEN_REDACTED))
        }
    }
}

impl PluginHarness {
    /// Whether the manifest's session-id source is the `held-file-thread-id` capture (the harness discovers its own id).
    fn held_file_session_id(&self) -> bool {
        self.terminal().is_some_and(|terminal| {
            matches!(
                terminal.session_id_source,
                Some(SessionIdMechanism::HeldFileThreadId { .. })
            )
        })
    }

    /// The manifest's `held-file-thread-id` mechanism, when it names one. A malformed lock-file pattern starts no capture
    ///   (logged once per spawn): the observer is best-effort.
    fn held_file_capture(&self) -> Option<HeldFileThreadId> {
        let SessionIdMechanism::HeldFileThreadId {
            dir_env,
            dir_default,
            pattern,
        } = self.terminal()?.session_id_source.as_ref()?
        else {
            return None;
        };
        HeldFileThreadId::new(dir_env, dir_default, pattern)
            .map_err(
                |why| tracing::warn!(harness = %self.id(), "session id capture skipped: {why}"),
            )
            .ok()
    }
}

/// A kit with no materials — the request `build_spec` sends carries the materials as `terminal-launch`'s artifacts.
fn empty_launch_kit() -> LaunchKit {
    LaunchKit {
        plan: engram_dashboard_agent::launch::LaunchPlan {
            backend: String::new(),
            instructions: Vec::new(),
            skills: Vec::new(),
            raw_settings: Vec::new(),
            hooks: Vec::new(),
            include_priming: false,
            notices: Vec::new(),
            real: false,
            folders: Vec::new(),
            extra_skill_roots: Vec::new(),
            stamp: None,
        },
        volatile_dir: None,
        instructions_file: None,
        skills: Vec::new(),
        instructions_hash: None,
        last_applied_instructions_hash: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_fs_op_path_is_plain_names_inside_the_launch_folder_and_no_device_name() {
        let root = Path::new("D:/launch");
        for good in [
            "settings.json",
            "engram/skills/review",
            "a\\b.txt",
            "console.md",
            "com10",
            "nullish",
        ] {
            assert!(inside_launch_folder(root, good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "../x",
            "a/../b",
            "./a",
            "/abs",
            "C:/abs",
            "a//b",
            "a:b",
            "dot.",
            "space ",
            "con",
            "NUL.txt",
            "dir/aux",
            "Com1",
            "lpt9.log",
            "com\u{b9}",
            "prn .md",
        ] {
            assert!(inside_launch_folder(root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_nil_resume_id_is_fresh_only_for_a_held_file_harness_and_the_capture_reads_it_the_same() {
        let id = SessionId::from(Uuid::new_v4());
        let nil = Some(SessionId::from(Uuid::nil()));
        // held-file capture: nil = no resume, for the argv and the capture alike.
        assert_eq!(
            session_ref(SpawnMode::Resume, None, nil.clone(), true),
            api::SessionRef::Fresh
        );
        assert_eq!(resume_handle(nil.clone(), true), None);
        // Any other mechanism: the guest gets the stored id unchanged.
        assert_eq!(
            session_ref(SpawnMode::Resume, None, nil.clone(), false),
            api::SessionRef::Resume(Uuid::nil().to_string())
        );
        assert_eq!(resume_handle(nil.clone(), false), nil);
        // held-file: every UUID spelling of nil is no resume, a UUID goes out canonical, a non-UUID is no resume.
        let simple_nil = SessionId::parse(Uuid::nil().simple().to_string()).unwrap();
        assert_eq!(resume_handle(Some(simple_nil.clone()), true), None);
        assert_eq!(
            session_ref(SpawnMode::Resume, None, Some(simple_nil), true),
            api::SessionRef::Fresh
        );
        let upper = SessionId::parse(id.as_str().to_uppercase()).unwrap();
        assert_eq!(resume_handle(Some(upper), true), Some(id.clone()));
        let opaque = SessionId::parse("thread-7").unwrap();
        assert_eq!(resume_handle(Some(opaque.clone()), true), None);
        assert_eq!(resume_handle(Some(opaque.clone()), false), Some(opaque));
        for held_file in [true, false] {
            assert_eq!(
                session_ref(SpawnMode::Resume, None, Some(id.clone()), held_file),
                api::SessionRef::Resume(id.as_str().to_owned())
            );
        }
    }

    fn write(path: &str) -> api::FsOp {
        api::FsOp::WriteFile(api::WriteFileOp {
            path: path.into(),
            contents: String::new(),
        })
    }

    fn link(link: &str, target: &str) -> api::FsOp {
        api::FsOp::LinkDir(api::LinkDirOp {
            link: link.into(),
            target: target.into(),
        })
    }

    #[test]
    fn fs_ops_are_refused_as_a_whole_when_one_lies_under_a_link_or_a_file() {
        let mut kit = empty_launch_kit();
        kit.skills = vec![engram_dashboard_agent::launch::SkillRef {
            name: "s".into(),
            dir: PathBuf::from("D:/skills/s"),
        }];
        let root = Path::new("D:/launch");
        let fine = [
            write("a.json"),
            link("engram/s", "D:/skills/s"),
            write("engram/t/x.md"),
            write("a.json"),
        ];
        assert_eq!(
            check_fs_ops(fine.to_vec(), root, &kit).map(|ops| ops.len()),
            Ok(4)
        );
        for bad in [
            vec![link("engram/s", "D:/skills/s"), write("engram/s/x.md")],
            vec![link("s", "D:/skills/s"), link("s", "D:/skills/s")],
            vec![write("a"), write("a/b")],
            vec![write("ok.json"), write("../outside.json")],
            vec![write("ok.json"), link("x", "D:/elsewhere")],
        ] {
            assert!(check_fs_ops(bad.clone(), root, &kit).is_err(), "{bad:?}");
        }
        // Case folds only where the platform's paths do.
        let cased = vec![write("Engram/S/x.md"), link("engram/s", "D:/skills/s")];
        assert_eq!(
            check_fs_ops(cased, root, &kit).is_err(),
            engram_dashboard_platform::os::windows_paths()
        );
        let distinct = vec![write("A"), write("a/child")];
        assert_eq!(
            check_fs_ops(distinct, root, &kit).is_err(),
            engram_dashboard_platform::os::windows_paths()
        );
    }

    #[test]
    fn the_token_goes_into_the_launch_command_after_it_is_built_and_never_into_a_reason() {
        use engram_dashboard_platform::shell::{
            CONSOLE_LINE_LIMIT_UTF16, CONSOLE_PROGRAM_TOKEN_BOUND, SHIM_MARGIN,
        };
        let placeholders = Placeholders::new("n1");
        let direct = LaunchCommand::Direct {
            program: "p".into(),
            args: vec!["--b={mcp_token:n1}".into(), "{mcp_token_env:n1}".into()],
        };
        assert_eq!(
            with_token(direct, &placeholders, "tok-1"),
            Ok(LaunchCommand::Direct {
                program: "p".into(),
                args: vec!["--b=tok-1".into(), TOKEN_ENV.into()],
            })
        );
        let line = || LaunchCommand::ConsoleLine {
            program: "cmd.exe".into(),
            line: "/c \"x.cmd --b={mcp_token:n1}\"".into(),
        };
        assert_eq!(
            with_token(line(), &placeholders, "abc-1"),
            Ok(LaunchCommand::ConsoleLine {
                program: "cmd.exe".into(),
                line: "/c \"x.cmd --b=abc-1\"".into(),
            })
        );
        let fits = |len: usize| LaunchCommand::ConsoleLine {
            program: "cmd.exe".into(),
            line: "x".repeat(len),
        };
        let room = CONSOLE_LINE_LIMIT_UTF16 - CONSOLE_PROGRAM_TOKEN_BOUND - 1 - SHIM_MARGIN;
        assert_eq!(console_line_fits(&fits(room)), Ok(()));
        let long = console_line_fits(&fits(room + 1)).unwrap_err();
        assert!(long.reason().contains("8191"), "{long}");
        assert_eq!(
            console_line_fits(&LaunchCommand::Direct {
                program: "p".into(),
                args: vec!["x".repeat(20_000)],
            }),
            Ok(())
        );
        let refused = with_token(line(), &placeholders, "a&b").unwrap_err();
        assert!(!refused.reason().contains("a&b"), "{refused}");
        assert_eq!(
            without_token(
                HarnessCallError::Unavailable("x tok-9 y tok-9".into()),
                "tok-9"
            ),
            HarnessCallError::Unavailable(format!("x {TOKEN_REDACTED} y {TOKEN_REDACTED}"))
        );
    }
}
