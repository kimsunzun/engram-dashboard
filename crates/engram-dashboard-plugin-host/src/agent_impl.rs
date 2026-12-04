//! `PluginHarness` as the agent crate's [`AgentHarness`]: every method answers from the manifest unless the guest
//! overrides the matching export (ADR-0438 decision 1). Terminal mode only — chat stays on the native legacy path until
//! S52.5, so a chat launch here gets the typed refusal [`chat_not_supported`], never a panic.
//!
//! **The launch path**
//! - `materialize`: the launch request from the kit, checked against the live bearers, then the guest's
//!   `materialize`; its fs-ops go through the confined [`LaunchFs`] the caller passes (writes only inside the launch
//!   folder) and its artifacts come back as [`LaunchArtifacts`]. The trait gives this call no agent id, epoch, session,
//!   profile env or control channel, so the request carries them empty (`""`, `0`, fresh, none) — and no placeholder
//!   exists to substitute in its file contents.
//! - `build_spec`: the request again, now with the session, the profile env without `ENGRAM_*` names and — with a
//!   control channel — this launch's placeholders (a fresh nonce per launch); then the guest's `terminal-launch` (or the
//!   manifest default), the placeholders replaced in args and env values, the control-channel env added by the host
//!   ([`mechanisms::inject_cli_entrance`]), the program resolved with the final env and started as the platform's
//!   launch command says ([`CommandSpec::from_launch`]). The trait gives this call no kit either, so the request's kit is
//!   empty — the materials reach the guest as `terminal-launch`'s `artifacts`.
//!
//! **Guest errors**: a guest `err` is the harness's refusal ([`HarnessCallError::Refused`]); a call that did not answer
//! (loading, busy, late, trapped, disabled) or a secret-rule refusal is [`HarnessCallError::Unavailable`] — both fail a
//! launch closed.
// ADR-0209
// ADR-0438
// ADR-0439
// ADR-0441

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::{
    no_turn_signals, AgentHarness, CallCtx, FirstTurnSink, HarnessCallError, InputEncoder,
    SessionIdSink, SettingsView, SpawnParts,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use engram_dashboard_agent::mechanisms::{self, HeldFileThreadId, PidJson};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::session_tracker::SessionIdSource;
use engram_dashboard_agent::transport::pty::PtyTransport;
use engram_dashboard_agent::transport::LinkSink;
use engram_dashboard_agent::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, DeliveryAck, MidTurnPolicy, ModelCaps,
    PtyError, SessionCaps, TOKEN_ENV,
};
use engram_dashboard_agent::usage::UsageProbe;
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_platform::fs::same_path;
use engram_dashboard_platform::shell::{launch_command, resolve_program};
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

fn session_ref(
    mode: SpawnMode,
    session_id: Option<Uuid>,
    resume_session_id: Option<Uuid>,
) -> api::SessionRef {
    match mode {
        SpawnMode::Fresh => session_id.map_or(api::SessionRef::Fresh, |id| {
            api::SessionRef::Assigned(id.to_string())
        }),
        SpawnMode::Resume => resume_session_id
            .or(session_id)
            .map_or(api::SessionRef::Fresh, |id| {
                api::SessionRef::Resume(id.to_string())
            }),
    }
}

/// The profile env as a guest may see it — `ENGRAM_*` names removed (secret rule).
fn guest_env(env: &[(String, String)]) -> api::EnvList {
    env.iter()
        .filter(|(name, _)| !is_engram_name(name))
        .cloned()
        .collect()
}

/// A path an fs-op names: relative to the launch folder, plain names only (`/` or `\\` between them) — no empty name, `.`,
///   `..`, `:`, trailing dot or space, and no Windows device name (`con`, `nul`, `com1` … with or without an extension),
///   the same rule on every OS.
fn inside_launch_folder(volatile: &Path, relative: &str) -> Result<PathBuf, HarnessCallError> {
    let bad_name = |name: &str| {
        name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(':')
            || name.ends_with(['.', ' '])
            || is_device_name(name)
    };
    let plain = !relative.is_empty()
        && !relative.split(['/', '\\']).any(bad_name)
        && Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return Err(HarnessCallError::Refused(format!(
            "materialize: {relative:?} is not a plain path inside the launch folder"
        )));
    }
    Ok(volatile.join(relative))
}

/// A Windows device name: the part before the first `.`, trailing spaces ignored, ASCII case-insensitive.
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        upper.strip_prefix(prefix).is_some_and(|rest| {
            matches!(
                rest,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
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

    fn accepts_mcp_config(&self) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.mcp_terminal != McpTerminal::None)
    }

    fn writes_mcp_config_file(&self) -> bool {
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
        let materialized = answered(
            "materialize",
            PluginHarness::materialize(self, req, ctx.deadline()),
        )?
        .map_err(HarnessCallError::Refused)?;
        let api::Materialized { ops, artifacts } = materialized;
        if !ops.is_empty() {
            let volatile = kit.volatile_dir.as_deref().ok_or_else(|| {
                HarnessCallError::Refused("materialize: no launch folder to write in".to_owned())
            })?;
            for op in ops {
                match op {
                    api::FsOp::WriteFile(api::WriteFileOp { path, contents }) => {
                        let at = inside_launch_folder(volatile, &path)?;
                        fs.write_file(&at, contents.as_bytes()).map_err(|e| {
                            HarnessCallError::Refused(format!("materialize: writing {path:?}: {e}"))
                        })?;
                    }
                    api::FsOp::LinkDir(api::LinkDirOp { link, target }) => {
                        let at = inside_launch_folder(volatile, &link)?;
                        // A link may only point at one of the kit's skill folders: anywhere else (the data folder,
                        //   whose mcp-config files hold tokens) a third-party guest could expose to the child.
                        let target = Path::new(&target);
                        if !kit.skills.iter().any(|skill| same_path(&skill.dir, target)) {
                            return Err(HarnessCallError::Refused(format!(
                                "materialize: {link:?} links to {target:?}, which is not a skill folder of this launch"
                            )));
                        }
                        fs.link_dir(&at, target).map_err(|e| {
                            HarnessCallError::Refused(format!("materialize: linking {link:?}: {e}"))
                        })?;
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
        session_id: Option<Uuid>,
        resume_session_id: Option<Uuid>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        control: Option<ControlEndpoint>,
        artifacts: &LaunchArtifacts,
        ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        let extra_args = self.terminal_extra_args(command)?;
        let placeholders = Placeholders::new(&Uuid::new_v4().simple().to_string());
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
            session_ref(mode, session_id, resume_session_id),
            guest_env(&env),
            control
                .as_ref()
                .map(|endpoint| convert::mail_attachment(endpoint, &placeholders))
                .transpose()
                .map_err(HarnessCallError::Refused)?,
        )?;
        let spec = if self.overrides("terminal-launch") {
            let guest_artifacts =
                convert::artifacts_to_api(artifacts).map_err(HarnessCallError::Refused)?;
            self.bearers()
                .check("terminal-launch", &[&req, &guest_artifacts])?;
            answered(
                "terminal-launch",
                self.terminal_launch(req, guest_artifacts, ctx.deadline()),
            )?
            .map_err(HarnessCallError::Refused)?
        } else {
            self.default_launch(&req, env)?
        };
        let api::LaunchSpec {
            program,
            mut args,
            mut env,
            cwd,
        } = spec;
        if let Some(endpoint) = &control {
            for arg in &mut args {
                *arg = placeholders.substitute(arg, &endpoint.token, TOKEN_ENV);
            }
            for (_, value) in &mut env {
                *value = placeholders.substitute(value, &endpoint.token, TOKEN_ENV);
            }
            mechanisms::inject_cli_entrance(&mut env, endpoint);
        }
        let cwd = PathBuf::from(cwd);
        let resolved =
            resolve_program(&program, &env, &[], &cwd).map_err(HarnessCallError::Refused)?;
        let launch = launch_command(&resolved, args).map_err(HarnessCallError::Refused)?;
        Ok(CommandSpec::from_launch(launch, env, cwd))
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
        resume_session_id: Option<Uuid>,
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
            capture.start_capture(&spec.env, resume_session_id.is_some(), child_pid, sid_sink);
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
        if !self.overrides("resume-failure-kind") {
            return Ok(None);
        }
        let evidence = evidence.to_owned();
        self.bearers().check("resume-failure-kind", &[&evidence])?;
        let word = answered(
            "resume-failure-kind",
            PluginHarness::resume_failure_kind(self, evidence, ctx.deadline()),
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
        expected_sid: Uuid,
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
}
