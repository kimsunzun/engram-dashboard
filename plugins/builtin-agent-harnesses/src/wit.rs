//! The wasm glue: the `harness` world's exports, each converting the wit-bindgen records to the api crate's mirrors,
//! calling the policy code and converting the answer back. Every export the module answers checks the harness id first:
//! only the claude pairs `overrides` lists reach the policy code, and any other harness gets the cheapest valid value.
//! `overrides` itself takes no id, and the exports no harness overrides (`chat-launch`, `permission-answer`,
//! `usage-from-meta`) ignore the id and always answer that fallback. The host calls an export only for a listed pair,
//! so no fallback is reached.
// ADR-0438

use engram_dashboard_agent_harness_api as m;
use engram_dashboard_agent_harness_api::guest::bindings::engram::agent_harness::{
    host, types as w,
};
use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

use crate::frontmatter::YamlFrontMatter;
use crate::{claude, Os, CLAUDE};

struct Plugin;

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);

fn os() -> Os {
    match host::host_os() {
        host::OsKind::Windows => Os::Windows,
        host::OsKind::Macos => Os::Macos,
        host::OsKind::Linux => Os::Linux,
    }
}

fn not_overridden(harness: &str, export: &str) -> String {
    format!("{harness}: {export} is not overridden")
}

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        crate::overrides()
    }

    fn materialize(harness: String, req: w::LaunchReq) -> Result<w::Materialized, String> {
        if harness != CLAUDE {
            return Err(not_overridden(&harness, "materialize"));
        }
        claude::launch::materialize(os(), &launch_req(req)).map(materialized)
    }

    fn terminal_launch(
        harness: String,
        req: w::LaunchReq,
        artifacts: w::Artifacts,
    ) -> Result<w::LaunchSpec, String> {
        if harness != CLAUDE {
            return Err(not_overridden(&harness, "terminal-launch"));
        }
        claude::launch::terminal_launch(os(), &launch_req(req), &artifacts_in(artifacts))
            .map(launch_spec)
    }

    fn chat_launch(
        harness: String,
        _req: w::LaunchReq,
        _artifacts: w::Artifacts,
    ) -> Result<w::ChatSpec, String> {
        Err(not_overridden(&harness, "chat-launch"))
    }

    fn resume_failure_kind(harness: String, evidence: String) -> Option<String> {
        if harness != CLAUDE {
            return None;
        }
        claude::resume_failure_kind(&evidence)
    }

    fn permission_answer(_harness: String, _req: w::PermissionReq) -> Option<String> {
        None
    }

    fn usage_probe_spec(harness: String, _req: w::ProbeReq) -> Option<w::ProbeSpec> {
        if harness != CLAUDE {
            return None;
        }
        Some(probe_spec(claude::usage::probe_spec()))
    }

    fn usage_parse(
        harness: String,
        output: w::ProbeOutput,
    ) -> Result<w::UsageObservation, w::ProbeError> {
        if harness != CLAUDE {
            return Err(w::ProbeError {
                kind: w::ProbeErrorKind::Unsupported,
                detail: None,
            });
        }
        claude::usage::parse(&probe_output(output))
            .map(usage_observation)
            .map_err(probe_error)
    }

    fn usage_from_meta(
        _harness: String,
        _meta_json: String,
        _profile_env: Vec<(String, String)>,
    ) -> Option<w::UsageObservation> {
        None
    }

    fn settings_loads(harness: String, _mode: w::LaunchMode) -> w::ModeLoads {
        if harness != CLAUDE {
            return w::ModeLoads {
                instructions: w::InstructionLoad::BuiltinPrimingOnly,
                skills: false,
                hooks: false,
            };
        }
        let loads = claude::settings::loads();
        w::ModeLoads {
            instructions: match loads.instructions {
                m::InstructionLoad::All => w::InstructionLoad::All,
                m::InstructionLoad::BuiltinPrimingOnly => w::InstructionLoad::BuiltinPrimingOnly,
            },
            skills: loads.skills,
            hooks: loads.hooks,
        }
    }

    fn settings_accepts_skill_name(harness: String, _name: String, _mode: w::LaunchMode) -> bool {
        harness == CLAUDE && claude::settings::accepts_skill_name()
    }

    fn settings_folder_entry_blocks(harness: String, folder: String) -> bool {
        harness != CLAUDE || claude::settings::folder_entry_blocks(&folder)
    }

    fn settings_working_folder_blocks(
        harness: String,
        _cwd: String,
        _mode: w::LaunchMode,
    ) -> Option<w::Reason> {
        if harness != CLAUDE {
            return None;
        }
        claude::settings::working_folder_blocks().map(reason)
    }

    fn settings_notice_codes(harness: String, _mode: w::LaunchMode) -> w::NoticeCodes {
        let codes = if harness == CLAUDE {
            claude::settings::notice_codes()
        } else {
            m::NoticeCodes::default()
        };
        w::NoticeCodes {
            omitted: codes.omitted,
            folder_omitted: codes.folder_omitted,
            same_name: codes.same_name,
            hooks_omitted: codes.hooks_omitted,
        }
    }

    fn settings_folder_listing_at_launch(harness: String, _mode: w::LaunchMode) -> bool {
        harness == CLAUDE && claude::settings::folder_listing_at_launch()
    }

    fn settings_folder_load_set(
        harness: String,
        folder: w::FolderListing,
        _mode: w::LaunchMode,
    ) -> w::FolderLoadSet {
        if harness != CLAUDE {
            return folder_load_set(m::FolderLoadSet::default());
        }
        folder_load_set(claude::settings::folder_load_set(
            os(),
            &folder_listing(folder),
            &YamlFrontMatter,
        ))
    }

    fn settings_skill_format(
        harness: String,
        _file_name: String,
        _folder_name: String,
        _text: String,
        _mode: w::LaunchMode,
    ) -> w::SkillFormat {
        if harness != CLAUDE {
            return w::SkillFormat::NotChecked;
        }
        skill_format(claude::settings::skill_format())
    }

    fn settings_command_line_args(
        harness: String,
        _raw_json: String,
    ) -> Result<Vec<String>, w::Reason> {
        if harness != CLAUDE {
            return Ok(Vec::new());
        }
        claude::settings::command_line_args().map_err(reason)
    }

    fn settings_command_line_fits(
        harness: String,
        _line: w::CommandLine,
    ) -> Result<Vec<w::Reason>, w::Reason> {
        if harness != CLAUDE {
            return Ok(Vec::new());
        }
        claude::settings::command_line_fits()
            .map(|notices| notices.into_iter().map(reason).collect())
            .map_err(reason)
    }

    fn settings_instructions_append(harness: String, _mode: w::LaunchMode) -> bool {
        harness == CLAUDE && claude::settings::instructions_append()
    }

    fn settings_native_skill_roots(
        harness: String,
        _places: w::NativePlaces,
        _mode: w::LaunchMode,
    ) -> w::NativeSkillRoots {
        let roots = if harness == CLAUDE {
            claude::settings::native_skill_roots()
        } else {
            m::NativeSkillRoots::default()
        };
        w::NativeSkillRoots {
            fixed: roots.fixed,
            per_folder: roots.per_folder,
            project_markers: roots.project_markers,
        }
    }

    fn settings_root_skills(harness: String, _root: w::FolderListing) -> w::FolderLoadSet {
        if harness != CLAUDE {
            return folder_load_set(m::FolderLoadSet::default());
        }
        folder_load_set(claude::settings::root_skills())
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

fn launch_spec(spec: m::LaunchSpec) -> w::LaunchSpec {
    w::LaunchSpec {
        program: spec.program,
        args: spec.args,
        env: spec.env,
        cwd: spec.cwd,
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
