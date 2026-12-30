//! `PluginHarness` as the agent crate's [`AgentHarness`]: every method answers from the manifest unless the guest
//! overrides the matching export (ADR-0438 decision 1). Terminal mode spawns a PTY through `build_spec`; a chat launch of a
//! harness whose manifest has a chat table is served over ACP — it reports `TransportShape::Acp`, and the manager opens the
//! link from `chat_launch` (ADR-0475 decision 2). A chat launch of a harness with no chat table gets a typed refusal, never a
//! panic.
//!
//! **The launch path**
//! - `materialize` (both modes): the launch request from the kit, checked against the live bearers, then the guest's
//!   `materialize`; every fs-op is checked before the first is applied (plain paths inside the launch folder, links only to
//!   the kit's skill folders, nothing written through a link), then they go through the confined [`LaunchFs`] the caller
//!   passes, and the artifacts come back as [`LaunchArtifacts`]. The trait gives this call no agent id, epoch, session,
//!   profile env or control channel, so the request carries them empty (`""`, `0`, fresh, none) — and no placeholder
//!   exists to substitute in its file contents (the WIT `launch-req` says so). With no guest `materialize`, a chat launch
//!   still carries what ACP takes from any harness: the merged instructions and the folder entries.
//! - `build_spec` (terminal): the request again, now with the session, the profile env without `ENGRAM_*` names and — with
//!   a control channel — this launch's placeholders (a fresh nonce per launch); then the guest's `terminal-launch` (or the
//!   manifest default) with the `ENGRAM_*` names the guest set dropped, the placeholders replaced in env values, the
//!   profile's own `ENGRAM_*` entries added back, the control-channel env added by the host
//!   ([`mechanisms::inject_cli_entrance`]), the program resolved with the final env and the guest's removals, the platform's
//!   launch command built while the args still hold the placeholders, then the placeholders replaced in it
//!   ([`CommandSpec::from_launch`]). The trait gives this call no kit either, so the request's kit is empty — the
//!   materials reach the guest as `terminal-launch`'s `artifacts`.
//! - `chat_launch` (chat over ACP): the same request in chat mode, plus the runtime adapter and the CLI resolved as the child
//!   would find it; then the guest's `chat-launch` (or the manifest default) with the same `ENGRAM_*` rule, but the token
//!   placeholder is refused anywhere (only the variable-name placeholder is substituted) — the bearer reaches the adapter
//!   over its stdin and in the `ENGRAM_TOKEN` the host sets, and a command line or any other env value holding a live
//!   bearer is refused; the
//!   manifest's `chat.env_remove` joins the removals; the program must start directly (a script shim is refused). The MCP
//!   entry, the system prompt and the extra folders are the host's, from the control endpoint and the artifacts — never
//!   guest fields (ADR-0475 decision 3).
//!
//! **Guest errors**: a guest `err` is the harness's refusal ([`HarnessCallError::Refused`]); a call that did not answer
//! (loading, busy, late, trapped, disabled) or a secret-rule refusal is [`HarnessCallError::Unavailable`] — both fail a
//! launch closed.
// ADR-0209
// ADR-0438
// ADR-0439
// ADR-0441
// ADR-0475

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::acp::{
    ChatDeclarations, ChatLaunch, CliMatch, FirstTurnEvidence, InputTokens, LaunchRoles, LinkGuest,
    McpHttp, RequestPermissionRequest, UsageCost,
};
use engram_dashboard_agent::backend::{
    no_turn_signals, AgentHarness, CallCtx, FirstTurnSink, HarnessCallError, InputEncoder,
    SessionIdSink, SettingsView, SpawnParts, TransportShape,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use engram_dashboard_agent::mechanisms::working_report::{InputReadyRule, WorkingRule};
use engram_dashboard_agent::mechanisms::{self, HeldFileThreadId, PidJson};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::session_tracker::SessionIdSource;
use engram_dashboard_agent::transport::pty::PtyTransport;
use engram_dashboard_agent::transport::LinkSink;
use engram_dashboard_agent::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, MidTurnPolicy, ModelCaps, PtyError,
    SessionCaps, TOKEN_ENV,
};
use engram_dashboard_agent::usage::{UsageObservation, UsageProbe, UsageSource, UsageVendorKey};
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_platform::env::env_key_eq;
use engram_dashboard_platform::fs::{path_key, same_path, PathKey};
use engram_dashboard_platform::shell::{self, launch_command, resolve_program, LaunchCommand};
use serde_json::Value;
use uuid::Uuid;

use crate::convert::{self, Placeholders};
use crate::harness::{GuestAnswer, PluginHarness};
use crate::imports::is_engram_name;
use crate::manifest::{
    Chat, FirstTurnEvidence as ManifestFirstTurnEvidence, InputTokens as ManifestInputTokens,
    McpChat, McpTerminal, SessionIdSource as SessionIdMechanism, Terminal,
    UsageCost as ManifestUsageCost,
};
use crate::runtime::CallError;
use crate::settings_view::PluginSettingsView;
use crate::usage::PluginUsageProbe;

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

    fn chat(&self) -> Option<&Chat> {
        self.manifest().chat.as_ref()
    }

    /// The refusal of a chat launch of a harness whose manifest has no chat table.
    fn no_chat_mode(&self) -> HarnessCallError {
        HarnessCallError::Refused(format!(
            "the plugin harness {:?} has no chat mode",
            self.id()
        ))
    }

    /// The profile's extra args of a launch this harness serves (`Err` = a chat launch of a harness with no chat table, or a
    ///   launch that is not this harness's).
    fn launch_extra_args<'a>(
        &self,
        command: &'a AgentLaunch,
    ) -> Result<&'a [String], HarnessCallError> {
        match command {
            AgentLaunch::Harness {
                mode: AgentOutputFormat::Terminal,
                extra_args,
                ..
            } => Ok(extra_args),
            AgentLaunch::Harness { extra_args, .. } if self.chat().is_some() => Ok(extra_args),
            AgentLaunch::Harness { .. } => Err(self.no_chat_mode()),
            AgentLaunch::Program { .. } => Err(HarnessCallError::Refused(format!(
                "a program launch is not the plugin harness {:?}",
                self.id()
            ))),
        }
    }

    /// [`Self::launch_extra_args`] of a terminal launch — the PTY spawn path (`build_spec`, `open_spawn`); a chat launch is
    ///   opened over ACP from `chat_launch` instead.
    fn terminal_extra_args<'a>(
        &self,
        command: &'a AgentLaunch,
    ) -> Result<&'a [String], HarnessCallError> {
        let extra_args = self.launch_extra_args(command)?;
        if Self::is_terminal(command) {
            Ok(extra_args)
        } else {
            Err(HarnessCallError::Refused(format!(
                "the plugin harness {:?} serves chat mode over ACP, not as a terminal spawn",
                self.id()
            )))
        }
    }

    fn is_terminal(command: &AgentLaunch) -> bool {
        command.mode() == Some(AgentOutputFormat::Terminal)
    }

    /// A chat launch this harness serves over ACP: chat mode, and a chat table in the manifest.
    fn is_acp_chat(&self, command: &AgentLaunch) -> bool {
        command.mode() == Some(AgentOutputFormat::StreamJson) && self.chat().is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_req(
        &self,
        mode: api::LaunchMode,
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
            mode,
            cwd: convert::utf8(cwd).map_err(HarnessCallError::Refused)?,
            session,
            profile_env,
            extra_args: extra_args.to_vec(),
            // The profile has no CLI path of its own (`AgentLaunch` carries none): the guest names the manifest `cli`.
            user_cli_path: None,
            kit: convert::launch_kit(kit, instructions_text).map_err(HarnessCallError::Refused)?,
            mail,
            // Only `chat-launch` gets these (`PluginHarness::acp_launch`).
            adapter: None,
            resolved_cli: None,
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
            env_remove: Vec::new(),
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

    // ADR-0475 decision 8: an ACP chat launch can always reopen a stored session — the live `initialize` decides how.
    fn can_resume_stored_session(&self, command: &AgentLaunch) -> bool {
        if Self::is_terminal(command) {
            self.terminal()
                .is_some_and(|terminal| terminal.resume_args.is_some())
        } else {
            self.is_acp_chat(command)
        }
    }

    fn supports_control_channel(&self) -> bool {
        self.manifest()
            .mail
            .as_ref()
            .is_some_and(|mail| mail.cli_entrance)
    }

    // ADR-0475 decision 4: a chat launch answers from `mcp_chat`, a terminal launch from `mcp_terminal`.
    fn accepts_mcp_config(&self, command: &AgentLaunch) -> bool {
        self.manifest().mail.as_ref().is_some_and(|mail| {
            if Self::is_terminal(command) {
                mail.mcp_terminal != McpTerminal::None
            } else {
                mail.mcp_chat == McpChat::Acp
            }
        })
    }

    // ADR-0475 decision 4: a chat launch takes its bearer over the adapter's stdin, so no token file is written for it.
    fn writes_mcp_config_file(&self, command: &AgentLaunch) -> bool {
        Self::is_terminal(command)
            && self
                .manifest()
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
        let extra_args = self.launch_extra_args(command)?;
        let terminal = Self::is_terminal(command);
        if !self.overrides("materialize") {
            return if terminal {
                Ok(LaunchArtifacts {
                    real: kit.plan.real,
                    ..LaunchArtifacts::default()
                })
            } else {
                default_chat_artifacts(kit)
            };
        }
        let req = self.launch_req(
            if terminal {
                api::LaunchMode::Terminal
            } else {
                api::LaunchMode::Chat
            },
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
        // A guest that cannot use the channel refuses in its launch export (its `err` cancels the spawn).
        self.launch_extra_args(command).map(|_| ())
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

    fn transport_shape(&self, command: &AgentLaunch) -> TransportShape {
        if self.is_acp_chat(command) {
            TransportShape::Acp
        } else {
            TransportShape::Pty
        }
    }

    // A key the manifest check accepted always forms a `RuntimeKey` — the same id rule (`manifest::check_id`).
    fn runtime_requirement(&self, command: &AgentLaunch) -> Option<RuntimeKey> {
        let adapter = self.chat()?.adapter.as_deref()?;
        if !self.is_acp_chat(command) {
            return None;
        }
        RuntimeKey::new(self.plugin_id(), adapter).ok()
    }

    fn chat_precheck(
        &self,
        command: &AgentLaunch,
        env: &[(String, String)],
        cwd: &Path,
    ) -> Result<(), HarnessCallError> {
        let extra_args = self.launch_extra_args(command)?;
        let chat = self.chat().ok_or_else(|| self.no_chat_mode())?;
        if !chat.extra_args && !extra_args.is_empty() {
            return Err(HarnessCallError::Refused(format!(
                "{} chat takes no extra arguments — remove them from the profile or use terminal mode",
                self.manifest().name
            )));
        }
        // The control env is not issued yet, so the CLI is looked for over the profile env alone; `chat_launch` looks again
        //   over the final one.
        if chat.cli_env.is_some() {
            self.resolve_cli(env, &chat.env_remove, cwd)?
                .ok_or_else(|| self.cli_missing())?;
        }
        Ok(())
    }

    fn chat_launch(
        &self,
        command: &AgentLaunch,
        adapter: Option<AdapterLaunch>,
        resume: Option<&SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        control: Option<&ControlEndpoint>,
        artifacts: &LaunchArtifacts,
        ctx: &CallCtx,
    ) -> Result<ChatLaunch, HarnessCallError> {
        self.acp_launch(command, adapter, resume, cwd, env, control, artifacts, ctx)
            .map_err(|error| match control {
                Some(endpoint) => without_token(error, &endpoint.token),
                None => error,
            })
    }

    fn chat_declarations(&self, _command: &AgentLaunch) -> ChatDeclarations {
        let Some(chat) = self.chat() else {
            return ChatDeclarations::default();
        };
        ChatDeclarations {
            input_tokens: match chat.input_tokens {
                ManifestInputTokens::AsSent => InputTokens::AsSent,
                ManifestInputTokens::WithCache => InputTokens::WithCache,
            },
            first_turn_evidence: match chat.first_turn_evidence {
                ManifestFirstTurnEvidence::Usage => FirstTurnEvidence::Usage,
                ManifestFirstTurnEvidence::Update => FirstTurnEvidence::Update,
            },
            usage_cost: match chat.usage_cost {
                ManifestUsageCost::Figure => UsageCost::Figure,
                ManifestUsageCost::EndsWork => UsageCost::EndsWork,
            },
        }
    }

    fn link_guest(
        &self,
        command: &AgentLaunch,
        env: &[(String, String)],
    ) -> Option<Arc<dyn LinkGuest>> {
        let answers = self.overrides("permission-answer") || self.overrides("usage-from-meta");
        (self.is_acp_chat(command) && answers).then(|| {
            Arc::new(PluginLinkGuest {
                harness: self.clone(),
                profile_env: guest_env(env),
            }) as Arc<dyn LinkGuest>
        })
    }

    // The default `open_spawn` with the manifest's mechanisms added: the `held-file-thread-id` capture (the lock appears only once the
    //   child is up) and the rules the output is read by.
    // ADR-0218
    // ADR-0579
    // ADR-0590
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
        // ADR-0590: one resolved value for both — unready without the rule that ends it would hold mail until the agent's first tool call.
        let input_ready = self.input_ready_rule();
        let starts_unready = input_ready.is_some();
        let transport = transport
            .with_working_rule(self.working_rule())
            .with_input_ready_rule(input_ready);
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
            starts_unready,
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
            api::LaunchMode::Terminal,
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
            env_remove,
        } = spec;
        if guest {
            self.host_engram_env("terminal-launch", &mut env, profile_engram);
        }
        if let Some(endpoint) = &control {
            for (_, value) in &mut env {
                *value = placeholders.substitute(value, &endpoint.token, TOKEN_ENV);
            }
            mechanisms::inject_cli_entrance(&mut env, endpoint);
        }
        let cwd = PathBuf::from(cwd);
        let resolved = resolve_program(&program, &env, &env_remove, &cwd)
            .map_err(HarnessCallError::Refused)?;
        // ADR-0438: built while the args still hold the placeholders, so a refusal of a token-bearing argument names the
        //   placeholder, never the token; the token goes in after.
        let launch = launch_command(&resolved, args).map_err(HarnessCallError::Refused)?;
        let launch = match &control {
            Some(endpoint) => with_token(launch, &placeholders, &endpoint.token)?,
            None => launch,
        };
        console_line_fits(&launch)?;
        Ok(CommandSpec {
            env_remove,
            ..CommandSpec::from_launch(launch, env, cwd)
        })
    }

    /// A guest launch env made host-safe: the `ENGRAM_*` names the guest set dropped — the WIT reserves them to the host, so
    ///   a guest's would shadow or forge the control env added after — and the profile's own `ENGRAM_*` entries added back, as
    ///   the native harnesses pass them; the control-channel env added after them wins a name both set.
    fn host_engram_env(
        &self,
        export: &str,
        env: &mut Vec<(String, String)>,
        profile_engram: Vec<(String, String)>,
    ) {
        let before = env.len();
        env.retain(|(name, _)| !is_engram_name(name));
        if env.len() != before {
            tracing::warn!(
                harness = %self.id(),
                dropped = before - env.len(),
                "{export}: ENGRAM_* names the guest set are dropped (secret rule)"
            );
        }
        env.extend(profile_engram);
    }
}

impl PluginHarness {
    /// [`AgentHarness::chat_launch`]'s work; the caller takes the token out of its error texts.
    #[allow(clippy::too_many_arguments)]
    fn acp_launch(
        &self,
        command: &AgentLaunch,
        adapter: Option<AdapterLaunch>,
        resume: Option<&SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        control: Option<&ControlEndpoint>,
        artifacts: &LaunchArtifacts,
        ctx: &CallCtx,
    ) -> Result<ChatLaunch, HarnessCallError> {
        let id = self.id();
        let extra_args = self.launch_extra_args(command)?;
        let chat = self.chat().ok_or_else(|| self.no_chat_mode())?;
        let adapter = match (&chat.adapter, adapter) {
            (Some(_), Some(adapter)) => Some(adapter),
            (Some(key), None) => {
                return Err(HarnessCallError::Refused(format!(
                    "harness {id:?} chat runs on its runtime adapter {key:?}, which this launch was not given"
                )))
            }
            // A native `chat.command`: the manager asks no runtime for it.
            (None, _) => None,
        };
        let placeholders = Placeholders::new(&Uuid::new_v4().simple().to_string());
        let guest = self.overrides("chat-launch");
        let mut env = env;
        if !guest {
            // The manifest default carries the materials' env after the profile's, so it wins a key both set; its ENGRAM_*
            //   names are the host's. Overlaid here, so the CLI below is resolved in the env the child gets.
            let before = env.len() + artifacts.env.len();
            env.extend(
                artifacts
                    .env
                    .iter()
                    .filter(|(name, _)| !is_engram_name(name))
                    .cloned(),
            );
            if env.len() != before {
                tracing::warn!(
                    harness = %id,
                    dropped = before - env.len(),
                    "chat-launch: ENGRAM_* names in the launch materials' env are dropped (secret rule)"
                );
            }
        }
        let profile_engram: Vec<(String, String)> = env
            .iter()
            .filter(|(name, _)| is_engram_name(name))
            .cloned()
            .collect();
        // The CLI as the child finds it: the launch env plus the env the host injects, after the manifest's removals.
        let mut cli_env = env.clone();
        if let Some(endpoint) = control {
            mechanisms::inject_cli_entrance(&mut cli_env, endpoint);
        }
        let resolved_cli = self.resolve_cli(&cli_env, &chat.env_remove, &cwd)?;
        let (agent_id, epoch) = control.map_or((String::new(), 0), |endpoint| {
            (endpoint.agent_id.to_string(), endpoint.epoch)
        });
        // ADR-0475 decision 9: an ACP session id is opaque — no nil reading, the stored id as it is.
        let session = resume.map_or(api::SessionRef::Fresh, |id| {
            api::SessionRef::Resume(id.as_str().to_owned())
        });
        let mut req = self.launch_req(
            api::LaunchMode::Chat,
            extra_args,
            &empty_launch_kit(),
            &cwd,
            agent_id,
            epoch,
            session,
            guest_env(&env),
            control
                .map(|endpoint| convert::mail_attachment(endpoint, &placeholders))
                .transpose()
                .map_err(HarnessCallError::Refused)?,
        )?;
        req.adapter = adapter
            .as_ref()
            .map(|adapter| -> Result<api::AdapterRef, String> {
                Ok(api::AdapterRef {
                    node: convert::utf8(&adapter.node)?,
                    script: convert::utf8(&adapter.script)?,
                })
            })
            .transpose()
            .map_err(HarnessCallError::Refused)?;
        req.resolved_cli = resolved_cli.clone();
        let spec = if guest {
            let guest_artifacts =
                convert::artifacts_to_api(artifacts).map_err(HarnessCallError::Refused)?;
            self.bearers()
                .check("chat-launch", &[&req, &guest_artifacts])?;
            answered(
                "chat-launch",
                self.guest_chat_launch(req, guest_artifacts, ctx.deadline()),
            )?
            .map_err(HarnessCallError::Refused)?
        } else {
            self.default_chat_launch(&req, chat, env, artifacts)?
        };
        let api::ChatSpec {
            launch,
            session_meta_json,
            config_options,
            additional_dirs_meta_json,
            cli_args,
        } = spec;
        let api::LaunchSpec {
            program,
            args,
            mut env,
            cwd,
            mut env_remove,
        } = launch;
        if guest {
            self.host_engram_env("chat-launch", &mut env, profile_engram);
        }
        // ADR-0475 decision 4: the bearer reaches a chat adapter over its stdin and in the ENGRAM_TOKEN the host sets — a command
        //   line is readable by any process, and an adapter may turn an env value into one (codex-acp's CODEX_CONFIG).
        if std::iter::once(&program)
            .chain(&args)
            .chain(env.iter().map(|(_, value)| value))
            .any(|item| item.contains(&placeholders.token))
        {
            return Err(HarnessCallError::Refused(format!(
                "harness {id:?} chat-launch put the bearer token placeholder in its launch — a chat adapter gets the \
                 bearer over its stdin and in the ENGRAM_TOKEN the host sets, never in an argument or an env value of its own"
            )));
        }
        let args = match control {
            Some(endpoint) => {
                // The token placeholder is in neither (checked above): only the variable's name goes in.
                for (_, value) in &mut env {
                    *value = placeholders.substitute(value, &endpoint.token, TOKEN_ENV);
                }
                mechanisms::inject_cli_entrance(&mut env, endpoint);
                args.iter()
                    .map(|arg| placeholders.substitute(arg, &endpoint.token, TOKEN_ENV))
                    .collect()
            }
            None => args,
        };
        for name in &chat.env_remove {
            if !env_remove.iter().any(|kept| env_key_eq(kept, name)) {
                env_remove.push(name.clone());
            }
        }
        // ADR-0475 decision 4: the bearer reaches a chat adapter in the host's ENGRAM_TOKEN only — a live one in any other env
        //   value (a profile entry, the launch materials') is refused, naming the key.
        let host_token = control.map(|endpoint| endpoint.token.as_str());
        self.bearers().check_launch_env(
            "chat-launch",
            env.iter().filter(|(key, value)| {
                !(env_key_eq(key, TOKEN_ENV) && Some(value.as_str()) == host_token)
            }),
        )?;
        // Before resolution as well as after: a resolver or launch-command refusal quotes the program or an argument.
        self.bearers()
            .check_command_line("chat-launch", &[&program, &args])?;
        let cwd = PathBuf::from(cwd);
        let resolved = resolve_program(&program, &env, &env_remove, &cwd)
            .map_err(HarnessCallError::Refused)?;
        let LaunchCommand::Direct { program, args } =
            launch_command(&resolved, args).map_err(HarnessCallError::Refused)?
        else {
            return Err(HarnessCallError::Refused(format!(
                "harness {id:?} chat: {} is a script shim, and a chat adapter is started directly — name its executable",
                resolved.path.display()
            )));
        };
        // ADR-0475 decision 4: the resolved command line, as the child gets it.
        self.bearers()
            .check_command_line("chat-launch", &[&program, &args])?;
        let roles = launch_roles(
            adapter.as_ref(),
            chat.cli_env.as_deref(),
            &env,
            resolved_cli,
            cli_args,
        );
        // ADR-0475 decision 3: the MCP entry is built here from the endpoint, never by the guest.
        let mcp = control
            .filter(|endpoint| self.accepts_mcp_config(command) && endpoint.grants_mcp_send())
            .map(|endpoint| McpHttp {
                url: endpoint.url.clone(),
                bearer: endpoint.token.clone(),
            });
        Ok(ChatLaunch {
            spec: CommandSpec {
                program,
                args,
                console_line: None,
                env,
                env_remove,
                cwd,
            },
            session_meta: json_object("session-meta-json", session_meta_json)?,
            additional_dirs: artifacts.add_dirs.clone(),
            additional_dirs_meta: json_object(
                "additional-dirs-meta-json",
                additional_dirs_meta_json,
            )?,
            config_options,
            system_prompt: artifacts
                .instructions_text
                .clone()
                .filter(|text| !text.trim().is_empty()),
            mcp,
            roles,
        })
    }

    /// The manifest default of `chat-launch`: the adapter's Node with its script, or the manifest `command` with its `args`;
    ///   the profile's extra args after them unless `chat.extra_args` is false; `env` = the profile env with the artifacts' env
    ///   after it (`acp_launch` overlays it), with `<chat.cli_env>` set to the resolved CLI when the manifest names one; the
    ///   manifest's config options. The host adds `chat.env_remove`, and carries the artifacts' instructions text and folders
    ///   itself; launch materials it cannot carry refuse the launch, naming the field — never a silent drop (ADR-0351
    ///   precedent).
    fn default_chat_launch(
        &self,
        req: &api::LaunchReq,
        chat: &Chat,
        mut env: Vec<(String, String)>,
        artifacts: &LaunchArtifacts,
    ) -> Result<api::ChatSpec, HarnessCallError> {
        if let Some(field) = uncarried_artifact(artifacts) {
            return Err(HarnessCallError::Refused(format!(
                "harness {:?} chat: the launch materials carry {field}, which the manifest default chat launch cannot \
                 carry — the guest's chat-launch must",
                self.id()
            )));
        }
        let (program, mut args) = match (&req.adapter, &chat.command) {
            (Some(adapter), _) => (adapter.node.clone(), vec![adapter.script.clone()]),
            (None, Some(command)) => (command.clone(), chat.args.clone()),
            (None, None) => {
                return Err(HarnessCallError::Refused(format!(
                    "harness {:?} names no chat command",
                    self.id()
                )))
            }
        };
        if chat.extra_args {
            args.extend(req.extra_args.iter().cloned());
        }
        if let Some(name) = &chat.cli_env {
            let cli = req.resolved_cli.clone().ok_or_else(|| self.cli_missing())?;
            env.push((name.clone(), cli));
        }
        Ok(api::ChatSpec {
            launch: api::LaunchSpec {
                program,
                args,
                env,
                cwd: req.cwd.clone(),
                env_remove: Vec::new(),
            },
            session_meta_json: None,
            config_options: chat
                .config_options
                .iter()
                .map(|(id, value)| (id.clone(), value.clone()))
                .collect(),
            additional_dirs_meta_json: None,
            cli_args: Vec::new(),
        })
    }

    /// The manifest `cli` resolved with `env` and `env_remove` as the child would find it (`launch-req.resolved-cli`);
    ///   `None` = not found, or the manifest names none. The profile has no CLI path of its own (`AgentLaunch` carries none).
    fn resolve_cli(
        &self,
        env: &[(String, String)],
        env_remove: &[String],
        cwd: &Path,
    ) -> Result<Option<String>, HarnessCallError> {
        let Some(cli) = self.manifest().cli.as_deref() else {
            return Ok(None);
        };
        resolve_program(cli, env, env_remove, cwd)
            .ok()
            .map(|resolved| convert::utf8(&resolved.path))
            .transpose()
            .map_err(HarnessCallError::Refused)
    }

    /// The refusal of a chat launch whose `chat.cli_env` names a CLI that cannot be found.
    fn cli_missing(&self) -> HarnessCallError {
        HarnessCallError::Refused(match self.manifest().cli.as_deref() {
            Some(cli) => format!("{cli} not found on PATH"),
            None => format!("harness {:?} names chat.cli_env but no cli", self.id()),
        })
    }
}

/// The manifest default of `materialize` for a chat launch: what ACP carries for any harness — the merged instructions, which
///   the host sends as the system prompt, and the folder entries, sent as `additionalDirectories`. Nothing is written.
fn default_chat_artifacts(kit: &LaunchKit) -> Result<LaunchArtifacts, HarnessCallError> {
    if !kit.plan.real {
        return Ok(LaunchArtifacts::default());
    }
    let instructions_text = kit
        .instructions_file
        .as_deref()
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|e| {
            HarnessCallError::Refused(format!("cannot read the merged instructions file: {e}"))
        })?
        .filter(|text| !text.trim().is_empty());
    let instructions_changed = instructions_text.is_some()
        && kit.instructions_hash.is_some()
        && kit.instructions_hash != kit.last_applied_instructions_hash;
    Ok(LaunchArtifacts {
        real: true,
        add_dirs: kit.plan.folders.clone(),
        instructions_text,
        instructions_changed,
        ..LaunchArtifacts::default()
    })
}

/// The first launch material the manifest default `chat-launch` cannot carry, by its WIT `artifacts` name — it carries only the
///   instructions text and the folders (the host's system prompt and `additionalDirectories`) and the env (the child's).
///   `None` = nothing else is set.
fn uncarried_artifact(artifacts: &LaunchArtifacts) -> Option<&'static str> {
    let LaunchArtifacts {
        real: _,
        args,
        instructions_file,
        skill_roots,
        settings_file,
        add_dirs: _,
        env: _,
        config_args,
        hook_args,
        hook_config,
        hook_trust,
        instructions_override,
        instructions_text: _,
        instructions_changed: _,
    } = artifacts;
    [
        ("args", !args.is_empty()),
        ("instructions-file", instructions_file.is_some()),
        ("skill-roots", !skill_roots.is_empty()),
        ("settings-file", settings_file.is_some()),
        ("config-args", !config_args.is_empty()),
        ("hook-args", !hook_args.is_empty()),
        ("hook-config-json", hook_config.is_some()),
        ("hook-trust", !hook_trust.is_empty()),
        ("instructions-override", instructions_override.is_some()),
    ]
    .into_iter()
    .find_map(|(field, set)| set.then_some(field))
}

/// A guest's `*-json` field that must hold one JSON object (`None` = absent).
fn json_object(field: &str, text: Option<String>) -> Result<Option<Value>, HarnessCallError> {
    let Some(text) = text else {
        return Ok(None);
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value @ Value::Object(_)) => Ok(Some(value)),
        Ok(_) => Err(malformed(
            "chat-launch",
            format!("{field} is not a JSON object"),
        )),
        Err(e) => Err(malformed("chat-launch", format!("{field}: {e}"))),
    }
}

/// Who an adapter launch's processes are, for the leftover sweep's exemption by role (ADR-0480 decision 3). The CLI is the one
///   the adapter is told to run — the launch env's `<chat.cli_env>` value, else the resolved CLI. A script (`.js`, `.mjs`,
///   `.cjs`) runs under the adapter's own Node; anything else is its own image, identified on its command line only by the
///   guest's `cli-args` (ADR-0482 decision 5) — with none, the sweep exempts it by launch role only. A script shim's target is
///   not known to the host, so only the `cmd.exe` that names it matches, never its child. A native `chat.command` has no
///   role: only the processes alive at ready are exempt.
fn launch_roles(
    adapter: Option<&AdapterLaunch>,
    cli_env: Option<&str>,
    env: &[(String, String)],
    resolved_cli: Option<String>,
    cli_args: Vec<String>,
) -> LaunchRoles {
    let Some(adapter) = adapter else {
        return LaunchRoles::default();
    };
    let told = cli_env.and_then(|name| {
        env.iter()
            .rev()
            .find(|(key, _)| env_key_eq(key, name))
            .map(|(_, value)| value.clone())
    });
    let cli = told.or(resolved_cli).map(|path| {
        let script = [".js", ".mjs", ".cjs"].iter().any(|ext| {
            path.len() > ext.len()
                && path.is_char_boundary(path.len() - ext.len())
                && path[path.len() - ext.len()..].eq_ignore_ascii_case(ext)
        });
        CliMatch {
            image: if script {
                adapter.node.to_string_lossy().into_owned()
            } else {
                path.clone()
            },
            args: cli_args,
            script: script.then(|| path.clone()),
            named_as: vec![path],
        }
    });
    LaunchRoles { adapter: true, cli }
}

/// The live guest calls of one ACP chat launch, made on the link's worker. Every input — the permission request, the usage
///   `_meta` and the profile env — is checked against the live bearers before the guest call, as the launch request is
///   (ADR-0475 decision 3): the link's own screen knows only this launch's bearers (its MCP entry and its `ENGRAM_TOKEN`),
///   never another agent's live one. A hit is `Unavailable`, which the link settles fail-closed.
struct PluginLinkGuest {
    harness: PluginHarness,
    /// The launch's profile env, `ENGRAM_*` names removed.
    profile_env: api::EnvList,
}

impl LinkGuest for PluginLinkGuest {
    fn overrides_permission(&self) -> bool {
        self.harness.overrides("permission-answer")
    }

    fn permission_answer(
        &self,
        request: &RequestPermissionRequest,
    ) -> Result<Option<String>, HarnessCallError> {
        let req = api::PermissionReq {
            tool_call_json: request.tool_call_json(),
            options: request
                .options()
                .map(|(option_id, name, kind)| api::PermissionOption {
                    option_id: option_id.to_owned(),
                    name: name.to_owned(),
                    kind: kind.to_owned(),
                })
                .collect(),
        };
        self.harness.bearers().check("permission-answer", &[&req])?;
        answered(
            "permission-answer",
            self.harness
                .guest_permission_answer(req, CallCtx::capped().deadline()),
        )
    }

    fn usage_from_meta(&self, meta: &Value) -> Result<Option<UsageObservation>, HarnessCallError> {
        let export = "usage-from-meta";
        if !self.harness.overrides(export) {
            return Ok(None);
        }
        let meta_json = meta.to_string();
        self.harness
            .bearers()
            .check(export, &[&meta_json, &self.profile_env])?;
        let Some(observation) = answered(
            export,
            self.harness.guest_usage_from_meta(
                meta_json,
                self.profile_env.clone(),
                CallCtx::capped().deadline(),
            ),
        )?
        else {
            return Ok(None);
        };
        let plugin = self.harness.plugin_id();
        let key = UsageVendorKey::new(
            convert::word(plugin, self.harness.id()).map_err(|why| malformed(export, why))?,
        );
        convert::observation(plugin, key, observation, UsageSource::Passive)
            .map(Some)
            .map_err(|why| malformed(export, why))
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

    /// The rule of the manifest's `working_report`. The parse checked it, so a refusal here is only logged: it costs a question.
    // ADR-0579
    fn working_rule(&self) -> Option<WorkingRule> {
        self.terminal()?
            .working_report
            .as_ref()?
            .rule()
            .map_err(|why| tracing::warn!(harness = %self.id(), "working report skipped: {why}"))
            .ok()
    }

    /// The rule of the manifest's `input_ready`. The parse checked it, so a refusal here is only logged: mail is then written from the start.
    // ADR-0590
    fn input_ready_rule(&self) -> Option<InputReadyRule> {
        self.terminal()?
            .input_ready
            .as_ref()?
            .rule()
            .map_err(|why| tracing::warn!(harness = %self.id(), "input ready rule skipped: {why}"))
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
