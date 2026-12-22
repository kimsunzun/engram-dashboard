//! The wasm glue: the `harness` world's exports, each converting the wit-bindgen records to the api crate's mirrors,
//! calling the policy code of the harness the id names and converting the answer back. Only the pairs `overrides` lists
//! reach the policy code; any other harness id gets the cheapest valid value. `overrides` itself takes no id, and the
//! exports no harness overrides (`permission-answer`; `usage-from-meta` for codex) answer that fallback. The host calls an
//! export only for a listed pair, so no fallback is reached.
// ADR-0438

use engram_dashboard_agent_harness_api as m;
use engram_dashboard_agent_harness_api::guest::bindings::engram::agent_harness::{
    host, types as w,
};
use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

use crate::frontmatter::YamlFrontMatter;
use crate::{claude, codex, Os, CLAUDE, CODEX};

struct Plugin;

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);

fn os() -> Os {
    match host::host_os() {
        host::OsKind::Windows => Os::Windows,
        host::OsKind::Macos => Os::Macos,
        host::OsKind::Linux => Os::Linux,
    }
}

/// The policy's `warn` callback: one message at `warn` through the host `log` import, which bounds each message and
/// the count per call and escapes control characters. Callers pass names and fixed text, never a secret (the fail-closed warning may name the control URL, which holds no token).
// ADR-0216
fn warn(message: &str) {
    host::log(host::LogLevel::Warn, message);
}

/// The chat launches' shim follower over the host's file imports.
struct HostFiles;

impl crate::shim::ShimReader for HostFiles {
    fn read_file(&self, path: &str) -> Result<String, String> {
        host::read_file(path)
    }

    fn list_names(&self, path: &str) -> Result<Vec<String>, String> {
        host::list_dir(path).map(|entries| entries.into_iter().map(|entry| entry.name).collect())
    }
}

fn not_overridden(harness: &str, export: &str) -> String {
    format!("{harness}: {export} is not overridden")
}

/// The harnesses this module answers for.
enum Harness {
    Claude,
    Codex,
}

fn harness(id: &str) -> Option<Harness> {
    match id {
        CLAUDE => Some(Harness::Claude),
        CODEX => Some(Harness::Codex),
        _ => None,
    }
}

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        crate::overrides()
    }

    fn materialize(harness_id: String, req: w::LaunchReq) -> Result<w::Materialized, String> {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::launch::materialize(os(), &launch_req(req)),
            Some(Harness::Codex) => codex::launch::materialize(os(), &launch_req(req), &mut warn),
            None => Err(not_overridden(&harness_id, "materialize")),
        }
        .map(materialized)
    }

    fn terminal_launch(
        harness_id: String,
        req: w::LaunchReq,
        artifacts: w::Artifacts,
    ) -> Result<w::LaunchSpec, String> {
        match harness(&harness_id) {
            Some(Harness::Claude) => {
                claude::launch::terminal_launch(os(), &launch_req(req), &artifacts_in(artifacts))
            }
            Some(Harness::Codex) => codex::launch::terminal_launch(
                &launch_req(req),
                &artifacts_in(artifacts),
                &mut warn,
            ),
            None => Err(not_overridden(&harness_id, "terminal-launch")),
        }
        .map(launch_spec)
    }

    fn chat_launch(
        harness_id: String,
        req: w::LaunchReq,
        artifacts: w::Artifacts,
    ) -> Result<w::ChatSpec, String> {
        let (req, artifacts) = (launch_req(req), artifacts_in(artifacts));
        match harness(&harness_id) {
            Some(Harness::Claude) => {
                claude::chat::chat_launch(os(), &req, &artifacts, &HostFiles, &mut warn)
            }
            Some(Harness::Codex) => codex::chat::chat_launch(
                os(),
                &req,
                &artifacts,
                host::env_var("SystemRoot").as_deref(),
                &HostFiles,
                &mut warn,
            ),
            None => Err(not_overridden(&harness_id, "chat-launch")),
        }
        .map(chat_spec)
    }

    fn resume_failure_kind(harness_id: String, evidence: String) -> Option<String> {
        match harness(&harness_id)? {
            Harness::Claude => claude::resume_failure_kind(&evidence),
            Harness::Codex => codex::resume_failure_kind(&evidence),
        }
    }

    fn permission_answer(_harness: String, _req: w::PermissionReq) -> Option<String> {
        None
    }

    fn usage_probe_spec(harness_id: String, _req: w::ProbeReq) -> Option<w::ProbeSpec> {
        Some(probe_spec(match harness(&harness_id)? {
            Harness::Claude => claude::usage::probe_spec(),
            Harness::Codex => codex::usage::probe_spec(),
        }))
    }

    fn usage_parse(
        harness_id: String,
        output: w::ProbeOutput,
    ) -> Result<w::UsageObservation, w::ProbeError> {
        let output = probe_output(output);
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::usage::parse(&output),
            Some(Harness::Codex) => codex::usage::parse(&output),
            None => {
                return Err(w::ProbeError {
                    kind: w::ProbeErrorKind::Unsupported,
                    detail: None,
                })
            }
        }
        .map(usage_observation)
        .map_err(probe_error)
    }

    fn usage_from_meta(
        harness_id: String,
        meta_json: String,
        profile_env: Vec<(String, String)>,
    ) -> Option<w::UsageObservation> {
        match harness(&harness_id)? {
            Harness::Claude => {
                claude::live_usage::usage_from_meta(os(), &meta_json, &profile_env, &host::env_var)
            }
            Harness::Codex => None,
        }
        .map(usage_observation)
    }

    fn settings_loads(harness_id: String, mode: w::LaunchMode) -> w::ModeLoads {
        let loads = match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::loads(),
            Some(Harness::Codex) => codex::settings::loads(launch_mode(mode)),
            None => m::ModeLoads {
                instructions: m::InstructionLoad::BuiltinPrimingOnly,
                skills: false,
                hooks: false,
            },
        };
        w::ModeLoads {
            instructions: match loads.instructions {
                m::InstructionLoad::All => w::InstructionLoad::All,
                m::InstructionLoad::BuiltinPrimingOnly => w::InstructionLoad::BuiltinPrimingOnly,
            },
            skills: loads.skills,
            hooks: loads.hooks,
        }
    }

    fn settings_accepts_skill_name(harness_id: String, name: String, mode: w::LaunchMode) -> bool {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::accepts_skill_name(),
            Some(Harness::Codex) => codex::settings::accepts_skill_name(&name, launch_mode(mode)),
            None => false,
        }
    }

    fn settings_folder_entry_blocks(harness_id: String, folder: String) -> bool {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::folder_entry_blocks(&folder),
            Some(Harness::Codex) => codex::settings::folder_entry_blocks(),
            None => true,
        }
    }

    fn settings_working_folder_blocks(
        harness_id: String,
        cwd: String,
        mode: w::LaunchMode,
    ) -> Option<w::Reason> {
        match harness(&harness_id)? {
            Harness::Claude => claude::settings::working_folder_blocks(),
            Harness::Codex => codex::settings::working_folder_blocks(&cwd, launch_mode(mode)),
        }
        .map(reason)
    }

    fn settings_notice_codes(harness_id: String, mode: w::LaunchMode) -> w::NoticeCodes {
        let codes = match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::notice_codes(),
            Some(Harness::Codex) => codex::settings::notice_codes(launch_mode(mode)),
            None => m::NoticeCodes::default(),
        };
        w::NoticeCodes {
            omitted: codes.omitted,
            folder_omitted: codes.folder_omitted,
            same_name: codes.same_name,
            hooks_omitted: codes.hooks_omitted,
        }
    }

    fn settings_folder_listing_at_launch(harness_id: String, _mode: w::LaunchMode) -> bool {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::folder_listing_at_launch(),
            Some(Harness::Codex) => codex::settings::folder_listing_at_launch(),
            None => false,
        }
    }

    fn settings_folder_load_set(
        harness_id: String,
        folder: w::FolderListing,
        mode: w::LaunchMode,
    ) -> w::FolderLoadSet {
        folder_load_set(match harness(&harness_id) {
            Some(Harness::Claude) => {
                claude::settings::folder_load_set(os(), &folder_listing(folder), &YamlFrontMatter)
            }
            Some(Harness::Codex) => codex::settings::folder_load_set(
                os(),
                &folder_listing(folder),
                &YamlFrontMatter,
                launch_mode(mode),
            ),
            None => m::FolderLoadSet::default(),
        })
    }

    fn settings_skill_format(
        harness_id: String,
        file_name: String,
        folder_name: String,
        text: String,
        mode: w::LaunchMode,
    ) -> w::SkillFormat {
        skill_format(match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::skill_format(),
            Some(Harness::Codex) => codex::settings::skill_format(
                &file_name,
                &folder_name,
                &text,
                &YamlFrontMatter,
                launch_mode(mode),
            ),
            None => m::SkillFormat::NotChecked,
        })
    }

    fn settings_command_line_args(
        harness_id: String,
        raw_json: String,
    ) -> Result<Vec<String>, w::Reason> {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::command_line_args(),
            Some(Harness::Codex) => codex::settings::command_line_args(&raw_json),
            None => Ok(Vec::new()),
        }
        .map_err(reason)
    }

    fn settings_command_line_fits(
        harness_id: String,
        line: w::CommandLine,
    ) -> Result<Vec<w::Reason>, w::Reason> {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::command_line_fits(),
            Some(Harness::Codex) => codex::settings::command_line_fits(os(), &command_line(line)),
            None => Ok(Vec::new()),
        }
        .map(|notices| notices.into_iter().map(reason).collect())
        .map_err(reason)
    }

    fn settings_instructions_append(harness_id: String, _mode: w::LaunchMode) -> bool {
        match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::instructions_append(),
            Some(Harness::Codex) => codex::settings::instructions_append(),
            None => false,
        }
    }

    fn settings_native_skill_roots(
        harness_id: String,
        places: w::NativePlaces,
        mode: w::LaunchMode,
    ) -> w::NativeSkillRoots {
        let roots = match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::native_skill_roots(),
            // The `env-var` import reads one daemon variable the profile env does not set (WIT `native-places`).
            Some(Harness::Codex) => codex::settings::native_skill_roots(
                os(),
                &m::NativePlaces {
                    home: places.home,
                    cwd: places.cwd,
                    profile_env: places.profile_env,
                },
                launch_mode(mode),
                &host::env_var,
            ),
            None => m::NativeSkillRoots::default(),
        };
        w::NativeSkillRoots {
            fixed: roots.fixed,
            per_folder: roots.per_folder,
            project_markers: roots.project_markers,
        }
    }

    fn settings_root_skills(harness_id: String, root: w::FolderListing) -> w::FolderLoadSet {
        folder_load_set(match harness(&harness_id) {
            Some(Harness::Claude) => claude::settings::root_skills(),
            Some(Harness::Codex) => {
                codex::settings::root_skills(os(), &folder_listing(root), &YamlFrontMatter)
            }
            None => m::FolderLoadSet::default(),
        })
    }
}

// ── wit-bindgen → mirror ─────────────────────────────────────────────────────────────────

fn launch_mode(mode: w::LaunchMode) -> m::LaunchMode {
    match mode {
        w::LaunchMode::Terminal => m::LaunchMode::Terminal,
        w::LaunchMode::Chat => m::LaunchMode::Chat,
    }
}

fn reason_in(reason: w::Reason) -> m::Reason {
    m::Reason {
        code: reason.code,
        args_json: reason.args_json,
        line: reason.line,
    }
}

fn skill_ref(skill: w::SkillRef) -> m::SkillRef {
    m::SkillRef {
        name: skill.name,
        dir: skill.dir,
    }
}

fn launch_req(req: w::LaunchReq) -> m::LaunchReq {
    let kit = req.kit;
    let plan = kit.plan;
    m::LaunchReq {
        agent_id: req.agent_id,
        epoch: req.epoch,
        mode: launch_mode(req.mode),
        cwd: req.cwd,
        session: match req.session {
            w::SessionRef::Fresh => m::SessionRef::Fresh,
            w::SessionRef::Assigned(sid) => m::SessionRef::Assigned(sid),
            w::SessionRef::Resume(sid) => m::SessionRef::Resume(sid),
        },
        profile_env: req.profile_env,
        extra_args: req.extra_args,
        user_cli_path: req.user_cli_path,
        adapter: req.adapter.map(|adapter| m::AdapterRef {
            node: adapter.node,
            script: adapter.script,
        }),
        resolved_cli: req.resolved_cli,
        kit: m::LaunchKit {
            plan: m::LaunchPlan {
                instructions: plan
                    .instructions
                    .into_iter()
                    .map(|source| m::SourceRef {
                        path: source.path,
                        file: source.file,
                    })
                    .collect(),
                skills: plan.skills.into_iter().map(skill_ref).collect(),
                raw_settings: plan
                    .raw_settings
                    .into_iter()
                    .map(|raw| m::RawSetting {
                        preset: raw.preset,
                        source: raw.source,
                        line: raw.line,
                        value_json: raw.value_json,
                    })
                    .collect(),
                hooks: plan.hooks.into_iter().map(hook_ref).collect(),
                include_priming: plan.include_priming,
                notices: plan.notices.into_iter().map(reason_in).collect(),
                real: plan.real,
                folders: plan.folders,
                extra_skill_roots: plan.extra_skill_roots,
            },
            volatile_dir: kit.volatile_dir,
            instructions_file: kit.instructions_file,
            instructions_text: kit.instructions_text,
            skills: kit.skills.into_iter().map(skill_ref).collect(),
            instructions_hash: kit.instructions_hash,
            last_applied_instructions_hash: kit.last_applied_instructions_hash,
        },
        mail: req.mail.map(|mail| m::MailAttachment {
            url: mail.url,
            mcp_config_file: mail.mcp_config_file,
            token_placeholder: mail.token_placeholder,
            token_env_placeholder: mail.token_env_placeholder,
            grants: mail
                .grants
                .into_iter()
                .map(|grant| match grant {
                    w::ToolGrant::Mcp(tool) => m::ToolGrant::Mcp(m::McpTool {
                        server: tool.server,
                        tool: tool.tool,
                    }),
                    w::ToolGrant::Cli(exe) => m::ToolGrant::Cli(exe),
                })
                .collect(),
            cli_mail_allowed: mail.cli_mail_allowed,
            cli_exe: mail.cli_exe,
        }),
    }
}

fn hook_ref(hook: w::HookRef) -> m::HookRef {
    m::HookRef {
        path: hook.path,
        dir: hook.dir,
        definition_json: hook.definition_json,
    }
}

fn artifacts_in(artifacts: w::Artifacts) -> m::Artifacts {
    m::Artifacts {
        real: artifacts.real,
        args: artifacts.args,
        instructions_file: artifacts.instructions_file,
        skill_roots: artifacts.skill_roots,
        settings_file: artifacts.settings_file,
        add_dirs: artifacts.add_dirs,
        env: artifacts.env,
        config_args: artifacts.config_args,
        hook_args: artifacts.hook_args,
        hook_config_json: artifacts.hook_config_json,
        hook_trust: artifacts
            .hook_trust
            .into_iter()
            .map(|trust| m::HookTrust {
                key: trust.key,
                hash: trust.hash,
                from: trust.from,
            })
            .collect(),
        instructions_override: artifacts.instructions_override,
        instructions_text: artifacts.instructions_text,
        instructions_changed: artifacts.instructions_changed,
    }
}

fn probe_output(output: w::ProbeOutput) -> m::ProbeOutput {
    m::ProbeOutput {
        stdout_lines: output.stdout_lines,
        exit: output.exit.map(|exit| m::ProbeExit {
            code: exit.code,
            not_installed: exit.not_installed,
        }),
        timed_out_step: output.timed_out_step,
        eof_step: output.eof_step,
        write_error: output.write_error,
        read_error: output.read_error,
        stderr_lines: output.stderr_lines,
    }
}

fn folder_listing(folder: w::FolderListing) -> m::FolderListing {
    m::FolderListing {
        entries: folder
            .entries
            .into_iter()
            .map(|entry| match entry {
                w::FolderEntry::File(path) => m::FolderEntry::File(path),
                w::FolderEntry::UnenteredLink(path) => m::FolderEntry::UnenteredLink(path),
            })
            .collect(),
        texts: folder
            .texts
            .into_iter()
            .map(|text| m::FileText {
                path: text.path,
                text: text.text,
            })
            .collect(),
    }
}

fn command_line(line: w::CommandLine) -> m::CommandLine {
    m::CommandLine {
        mode: launch_mode(line.mode),
        cwd: line.cwd,
        extra_args: line.extra_args,
        config_args: line.config_args,
        config_origins: line
            .config_origins
            .into_iter()
            .map(|origin| m::ConfigOrigin {
                source: origin.source,
                line: origin.line,
            })
            .collect(),
        hooks: line.hooks.into_iter().map(hook_ref).collect(),
        instructions: line.instructions,
    }
}

// ── mirror → wit-bindgen ─────────────────────────────────────────────────────────────────

fn reason(reason: m::Reason) -> w::Reason {
    w::Reason {
        code: reason.code,
        args_json: reason.args_json,
        line: reason.line,
    }
}

fn materialized(materialized: m::Materialized) -> w::Materialized {
    w::Materialized {
        ops: materialized
            .ops
            .into_iter()
            .map(|op| match op {
                m::FsOp::WriteFile(op) => w::FsOp::WriteFile(w::WriteFileOp {
                    path: op.path,
                    contents: op.contents,
                }),
                m::FsOp::LinkDir(op) => w::FsOp::LinkDir(w::LinkDirOp {
                    link: op.link,
                    target: op.target,
                }),
            })
            .collect(),
        artifacts: artifacts_out(materialized.artifacts),
    }
}

fn artifacts_out(artifacts: m::Artifacts) -> w::Artifacts {
    w::Artifacts {
        real: artifacts.real,
        args: artifacts.args,
        instructions_file: artifacts.instructions_file,
        skill_roots: artifacts.skill_roots,
        settings_file: artifacts.settings_file,
        add_dirs: artifacts.add_dirs,
        env: artifacts.env,
        config_args: artifacts.config_args,
        hook_args: artifacts.hook_args,
        hook_config_json: artifacts.hook_config_json,
        hook_trust: artifacts
            .hook_trust
            .into_iter()
            .map(|trust| w::HookTrust {
                key: trust.key,
                hash: trust.hash,
                from: trust.from,
            })
            .collect(),
        instructions_override: artifacts.instructions_override,
        instructions_text: artifacts.instructions_text,
        instructions_changed: artifacts.instructions_changed,
    }
}

fn chat_spec(spec: m::ChatSpec) -> w::ChatSpec {
    w::ChatSpec {
        launch: launch_spec(spec.launch),
        session_meta_json: spec.session_meta_json,
        config_options: spec.config_options,
        additional_dirs_meta_json: spec.additional_dirs_meta_json,
        cli_args: spec.cli_args,
    }
}

fn launch_spec(spec: m::LaunchSpec) -> w::LaunchSpec {
    w::LaunchSpec {
        program: spec.program,
        args: spec.args,
        env: spec.env,
        cwd: spec.cwd,
        env_remove: spec.env_remove,
    }
}

fn probe_spec(spec: m::ProbeSpec) -> w::ProbeSpec {
    w::ProbeSpec {
        program: spec.program,
        args: spec.args,
        env_set: spec.env_set,
        env_remove: spec.env_remove,
        env_remove_prefixes: spec.env_remove_prefixes,
        env_keep: spec.env_keep,
        files: spec
            .files
            .into_iter()
            .map(|file| w::ProbeFile {
                path: file.path,
                contents: file.contents,
            })
            .collect(),
        steps: spec
            .steps
            .into_iter()
            .map(|step| match step {
                m::ProbeStep::WriteLine(line) => w::ProbeStep::WriteLine(line),
                m::ProbeStep::WaitFor(wait) => w::ProbeStep::WaitFor(w::WaitForStep {
                    text: wait.text,
                    timeout_ms: wait.timeout_ms,
                }),
                m::ProbeStep::CloseStdin => w::ProbeStep::CloseStdin,
            })
            .collect(),
        grace_ms: spec.grace_ms,
        timeout_ms: spec.timeout_ms,
        cooldown_ms: spec.cooldown_ms,
    }
}

fn window(window: m::WindowObs) -> w::WindowObs {
    w::WindowObs {
        used_pct: window.used_pct,
        resets_at: window.resets_at,
    }
}

fn usage_detail(detail: m::UsageDetail) -> w::UsageDetail {
    w::UsageDetail {
        kind: detail.kind,
        code: detail.code,
        upstream: detail.upstream,
    }
}

fn usage_observation(observation: m::UsageObservation) -> w::UsageObservation {
    w::UsageObservation {
        five_hour: observation.five_hour.map(window),
        weekly: observation.weekly.map(window),
        model_scoped: observation.model_scoped.map(|windows| {
            windows
                .into_iter()
                .map(|scoped| w::ScopedWindowObs {
                    label: scoped.label,
                    window: window(scoped.window),
                })
                .collect()
        }),
        plan: observation.plan,
        limits_unavailable: observation.limits_unavailable.map(usage_detail),
    }
}

fn probe_error(error: m::ProbeError) -> w::ProbeError {
    w::ProbeError {
        kind: match error.kind {
            m::ProbeErrorKind::NotInstalled => w::ProbeErrorKind::NotInstalled,
            m::ProbeErrorKind::Unauthenticated => w::ProbeErrorKind::Unauthenticated,
            m::ProbeErrorKind::RateLimited(after) => w::ProbeErrorKind::RateLimited(after),
            m::ProbeErrorKind::Unsupported => w::ProbeErrorKind::Unsupported,
            m::ProbeErrorKind::Timeout => w::ProbeErrorKind::Timeout,
            m::ProbeErrorKind::Spawn(text) => w::ProbeErrorKind::Spawn(text),
            m::ProbeErrorKind::Io(text) => w::ProbeErrorKind::Io(text),
            m::ProbeErrorKind::Parse(text) => w::ProbeErrorKind::Parse(text),
            m::ProbeErrorKind::Upstream(text) => w::ProbeErrorKind::Upstream(text),
        },
        detail: error.detail.map(usage_detail),
    }
}

fn load_kind(kind: m::FolderLoadKind) -> w::FolderLoadKind {
    match kind {
        m::FolderLoadKind::Instructions => w::FolderLoadKind::Instructions,
        m::FolderLoadKind::Rule => w::FolderLoadKind::Rule,
        m::FolderLoadKind::Skill => w::FolderLoadKind::Skill,
        m::FolderLoadKind::Agent => w::FolderLoadKind::Agent,
        m::FolderLoadKind::Command => w::FolderLoadKind::Command,
        m::FolderLoadKind::SkillRoot => w::FolderLoadKind::SkillRoot,
    }
}

fn folder_loads(loads: Vec<m::FolderLoad>) -> Vec<w::FolderLoad> {
    loads
        .into_iter()
        .map(|load| w::FolderLoad {
            path: load.path,
            kind: load_kind(load.kind),
        })
        .collect()
}

fn folder_load_set(set: m::FolderLoadSet) -> w::FolderLoadSet {
    w::FolderLoadSet {
        loads: folder_loads(set.loads),
        unsure: set
            .unsure
            .into_iter()
            .map(|unsure| w::FolderUnsure {
                path: unsure.path,
                kind: unsure.kind.map(load_kind),
                why: match unsure.why {
                    m::UnsureWhy::Unreadable(text) => w::UnsureWhy::Unreadable(text),
                    m::UnsureWhy::FrontMatter(error) => {
                        w::UnsureWhy::FrontMatter(w::FrontMatterError {
                            message: error.message,
                            line: error.line,
                        })
                    }
                    m::UnsureWhy::Link => w::UnsureWhy::Link,
                    m::UnsureWhy::DashesInFrontMatter => w::UnsureWhy::DashesInFrontMatter,
                    m::UnsureWhy::UnclearPaths => w::UnsureWhy::UnclearPaths,
                    m::UnsureWhy::EmptyBody => w::UnsureWhy::EmptyBody,
                    m::UnsureWhy::HookKeys => w::UnsureWhy::HookKeys,
                    m::UnsureWhy::SkillFileInCommandFolder => {
                        w::UnsureWhy::SkillFileInCommandFolder
                    }
                },
            })
            .collect(),
        malformed: set
            .malformed
            .into_iter()
            .map(|malformed| w::FolderMalformed {
                path: malformed.path,
                why: reason(malformed.why),
            })
            .collect(),
        skill_names: set
            .skill_names
            .into_iter()
            .map(|named| w::FolderSkillName {
                path: named.path,
                name: named.name,
            })
            .collect(),
        omitted: folder_loads(set.omitted),
        carried: folder_loads(set.carried),
    }
}

fn skill_format(format: m::SkillFormat) -> w::SkillFormat {
    match format {
        m::SkillFormat::NotChecked => w::SkillFormat::NotChecked,
        m::SkillFormat::Valid(identity) => w::SkillFormat::Valid(w::SkillIdentity {
            name: identity.name,
            description: identity.description,
        }),
        m::SkillFormat::Invalid(why) => w::SkillFormat::Invalid(reason(why)),
    }
}
