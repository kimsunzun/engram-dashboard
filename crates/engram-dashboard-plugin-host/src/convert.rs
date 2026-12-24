//! Conversions between the api crate's mirror records and the wasmtime bindgen types, and between the api records and
//! the agent crate's host types. Every record is taken apart and built with all its fields named and no `..` (a field
//! left out is named `_`, with the reason), and every enum is matched with no wildcard, so a field or case added on
//! either side fails to compile here instead of being dropped.
// ADR-0438

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::settings_check::{
    CommandLine, ConfigOrigin, FolderLoad, FolderLoadKind, FolderLoadSet, FolderMalformed,
    FolderSkillName, FolderUnsure, FrontMatterError, InstructionLoad, ModeLoads, NativeSkillRoots,
    NoticeCodes, SkillFormat, UnsureWhy,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{
    HookTrust, LaunchArtifacts, LaunchKit, LaunchPlan, RawSetting, Reason, SkillRef, SourceRef,
};
use engram_dashboard_agent::profile::AgentOutputFormat;
use engram_dashboard_agent::types::{ControlEndpoint, ToolGrant};
use engram_dashboard_agent::usage::{
    ProbeError, ProbeFailure, ProbeScript, ScopedWindowObs, ScriptFile, ScriptOutput, ScriptStep,
    UpstreamText, UsageDetail, UsageObservation, UsagePolicy, UsageSource, UsageVendorKey,
    WindowObs, MAX_SCRIPT_STEPS,
};
use engram_dashboard_agent_harness_api as api;
use serde_json::Value;

use crate::bindings::engram::agent_harness::host as wh;
use crate::bindings::engram::agent_harness::types as w;
use crate::imports::{is_engram_name, ENGRAM_PREFIX};

fn same<T>(value: T) -> T {
    value
}

fn into<A: Into<B>, B>(value: A) -> B {
    value.into()
}

fn vec<A: Into<B>, B>(values: Vec<A>) -> Vec<B> {
    values.into_iter().map(Into::into).collect()
}

fn opt<A: Into<B>, B>(value: Option<A>) -> Option<B> {
    value.map(Into::into)
}

fn opt_vec<A: Into<B>, B>(value: Option<Vec<A>>) -> Option<Vec<B>> {
    value.map(vec)
}

/// `record!(A => B { field: converter, … })` = `impl From<A> for B`, naming every field on both sides.
macro_rules! record {
    ($from:path => $to:path { $($field:ident : $conv:expr),* $(,)? }) => {
        impl From<$from> for $to {
            fn from(value: $from) -> Self {
                let $from { $($field),* } = value;
                $to { $($field: ($conv)($field)),* }
            }
        }
    };
}

/// A unit-only enum both ways.
macro_rules! unit_enum {
    ($a:path, $b:path { $($case:ident),* $(,)? }) => {
        impl From<$a> for $b {
            fn from(value: $a) -> Self {
                use $a as A;
                use $b as B;
                match value { $(A::$case => B::$case),* }
            }
        }
        impl From<$b> for $a {
            fn from(value: $b) -> Self {
                use $a as A;
                use $b as B;
                match value { $(B::$case => A::$case),* }
            }
        }
    };
}

unit_enum!(api::LaunchMode, w::LaunchMode { Terminal, Chat });
unit_enum!(
    api::InstructionLoad,
    w::InstructionLoad {
        All,
        BuiltinPrimingOnly
    }
);
unit_enum!(
    api::FolderLoadKind,
    w::FolderLoadKind {
        Instructions,
        Rule,
        Skill,
        Agent,
        Command,
        SkillRoot
    }
);
unit_enum!(
    api::LogLevel,
    wh::LogLevel {
        Error,
        Warn,
        Info,
        Debug,
        Trace
    }
);
unit_enum!(
    api::OsKind,
    wh::OsKind {
        Windows,
        Macos,
        Linux
    }
);
unit_enum!(
    api::EntryKind,
    wh::EntryKind {
        File,
        Dir,
        Link,
        Other
    }
);

// ── both ways ─────────────────────────────────────────────────────────────────────────

record!(api::Reason => w::Reason { code: same, args_json: same, line: same });
record!(w::Reason => api::Reason { code: same, args_json: same, line: same });
record!(api::HookTrust => w::HookTrust { key: same, hash: same, from: same });
record!(w::HookTrust => api::HookTrust { key: same, hash: same, from: same });
record!(api::Artifacts => w::Artifacts {
    real: same, args: same, instructions_file: same, skill_roots: same, settings_file: same, add_dirs: same, env: same,
    config_args: same, hook_args: same, hook_config_json: same, hook_trust: vec, instructions_override: same,
    instructions_text: same, instructions_changed: same,
});
record!(w::Artifacts => api::Artifacts {
    real: same, args: same, instructions_file: same, skill_roots: same, settings_file: same, add_dirs: same, env: same,
    config_args: same, hook_args: same, hook_config_json: same, hook_trust: vec, instructions_override: same,
    instructions_text: same, instructions_changed: same,
});
record!(api::DirEntry => wh::DirEntry { name: same, kind: into });

// ── host → guest ──────────────────────────────────────────────────────────────────────

record!(api::SourceRef => w::SourceRef { path: same, file: same });
record!(api::SkillRef => w::SkillRef { name: same, dir: same });
record!(api::RawSetting => w::RawSetting { preset: same, source: same, line: same, value_json: same });
record!(api::HookRef => w::HookRef { path: same, dir: same, definition_json: same });
record!(api::LaunchPlan => w::LaunchPlan {
    instructions: vec, skills: vec, raw_settings: vec, hooks: vec, include_priming: same, notices: vec, real: same,
    folders: same, extra_skill_roots: same,
});
record!(api::LaunchKit => w::LaunchKit {
    plan: into, volatile_dir: same, instructions_file: same, instructions_text: same, skills: vec,
    instructions_hash: same, last_applied_instructions_hash: same,
});
record!(api::McpTool => w::McpTool { server: same, tool: same });
record!(api::MailAttachment => w::MailAttachment {
    url: same, mcp_config_file: same, token_placeholder: same, token_env_placeholder: same, grants: vec,
    cli_mail_allowed: same, cli_exe: same,
});
record!(api::AdapterRef => w::AdapterRef { node: same, script: same });
record!(api::LaunchReq => w::LaunchReq {
    agent_id: same, epoch: same, mode: into, cwd: same, session: into, profile_env: same, extra_args: same,
    user_cli_path: same, kit: into, mail: opt, adapter: opt, resolved_cli: same,
});
record!(api::PermissionOption => w::PermissionOption { option_id: same, name: same, kind: same });
record!(api::PermissionReq => w::PermissionReq { tool_call_json: same, options: vec });
record!(api::ProbeReq => w::ProbeReq { resolved_cli: same });
record!(api::ProbeExit => w::ProbeExit { code: same, not_installed: same });
record!(api::ProbeOutput => w::ProbeOutput {
    stdout_lines: same, exit: opt, timed_out_step: same, eof_step: same, write_error: same, read_error: same,
    stderr_lines: same,
});
record!(api::FileText => w::FileText { path: same, text: same });
record!(api::FolderListing => w::FolderListing { entries: vec, texts: vec });
record!(api::ConfigOrigin => w::ConfigOrigin { source: same, line: same });
record!(api::CommandLine => w::CommandLine {
    mode: into, cwd: same, extra_args: same, config_args: same, config_origins: vec, hooks: vec, instructions: same,
});
record!(api::NativePlaces => w::NativePlaces { home: same, cwd: same, profile_env: same });

impl From<api::ToolGrant> for w::ToolGrant {
    fn from(value: api::ToolGrant) -> Self {
        match value {
            api::ToolGrant::Mcp(tool) => Self::Mcp(tool.into()),
            api::ToolGrant::Cli(name) => Self::Cli(name),
        }
    }
}

impl From<api::SessionRef> for w::SessionRef {
    fn from(value: api::SessionRef) -> Self {
        match value {
            api::SessionRef::Fresh => Self::Fresh,
            api::SessionRef::Assigned(id) => Self::Assigned(id),
            api::SessionRef::Resume(id) => Self::Resume(id),
        }
    }
}

impl From<api::FolderEntry> for w::FolderEntry {
    fn from(value: api::FolderEntry) -> Self {
        match value {
            api::FolderEntry::File(path) => Self::File(path),
            api::FolderEntry::UnenteredLink(path) => Self::UnenteredLink(path),
        }
    }
}

// ── guest → host ──────────────────────────────────────────────────────────────────────

record!(w::WriteFileOp => api::WriteFileOp { path: same, contents: same });
record!(w::LinkDirOp => api::LinkDirOp { link: same, target: same });
record!(w::Materialized => api::Materialized { ops: vec, artifacts: into });
record!(w::LaunchSpec => api::LaunchSpec { program: same, args: same, env: same, cwd: same, env_remove: same });
record!(w::ChatSpec => api::ChatSpec {
    launch: into, session_meta_json: same, config_options: same, additional_dirs_meta_json: same, cli_args: same,
});
record!(w::ProbeFile => api::ProbeFile { path: same, contents: same });
record!(w::WaitForStep => api::WaitForStep { text: same, timeout_ms: same });
record!(w::ProbeSpec => api::ProbeSpec {
    program: same, args: same, env_set: same, env_remove: same, env_remove_prefixes: same, env_keep: same, files: vec,
    steps: vec, grace_ms: same, timeout_ms: same, cooldown_ms: same,
});
record!(w::WindowObs => api::WindowObs { used_pct: same, resets_at: same });
record!(w::ScopedWindowObs => api::ScopedWindowObs { label: same, window: into });
record!(w::UsageDetail => api::UsageDetail { kind: same, code: same, upstream: same });
record!(w::UsageObservation => api::UsageObservation {
    five_hour: opt, weekly: opt, model_scoped: opt_vec, plan: same, limits_unavailable: opt,
});
record!(w::ProbeError => api::ProbeError { kind: into, detail: opt });
record!(w::ModeLoads => api::ModeLoads { instructions: into, skills: same, hooks: same });
record!(w::NoticeCodes => api::NoticeCodes { omitted: same, folder_omitted: same, same_name: same, hooks_omitted: same });
record!(w::FolderLoad => api::FolderLoad { path: same, kind: into });
record!(w::FrontMatterError => api::FrontMatterError { message: same, line: same });
record!(w::FolderUnsure => api::FolderUnsure { path: same, kind: opt, why: into });
record!(w::FolderMalformed => api::FolderMalformed { path: same, why: into });
record!(w::FolderSkillName => api::FolderSkillName { path: same, name: same });
record!(w::FolderLoadSet => api::FolderLoadSet {
    loads: vec, unsure: vec, malformed: vec, skill_names: vec, omitted: vec, carried: vec,
});
record!(w::SkillIdentity => api::SkillIdentity { name: same, description: same });
record!(w::NativeSkillRoots => api::NativeSkillRoots { fixed: same, per_folder: same, project_markers: same });

impl From<w::FsOp> for api::FsOp {
    fn from(value: w::FsOp) -> Self {
        match value {
            w::FsOp::WriteFile(op) => Self::WriteFile(op.into()),
            w::FsOp::LinkDir(op) => Self::LinkDir(op.into()),
        }
    }
}

impl From<w::ProbeStep> for api::ProbeStep {
    fn from(value: w::ProbeStep) -> Self {
        match value {
            w::ProbeStep::WriteLine(line) => Self::WriteLine(line),
            w::ProbeStep::WaitFor(step) => Self::WaitFor(step.into()),
            w::ProbeStep::CloseStdin => Self::CloseStdin,
        }
    }
}

impl From<w::ProbeErrorKind> for api::ProbeErrorKind {
    fn from(value: w::ProbeErrorKind) -> Self {
        match value {
            w::ProbeErrorKind::NotInstalled => Self::NotInstalled,
            w::ProbeErrorKind::Unauthenticated => Self::Unauthenticated,
            w::ProbeErrorKind::RateLimited(wait) => Self::RateLimited(wait),
            w::ProbeErrorKind::Unsupported => Self::Unsupported,
            w::ProbeErrorKind::Timeout => Self::Timeout,
            w::ProbeErrorKind::Spawn(text) => Self::Spawn(text),
            w::ProbeErrorKind::Io(text) => Self::Io(text),
            w::ProbeErrorKind::Parse(text) => Self::Parse(text),
            w::ProbeErrorKind::Upstream(text) => Self::Upstream(text),
        }
    }
}

impl From<w::UnsureWhy> for api::UnsureWhy {
    fn from(value: w::UnsureWhy) -> Self {
        match value {
            w::UnsureWhy::Unreadable(text) => Self::Unreadable(text),
            w::UnsureWhy::FrontMatter(error) => Self::FrontMatter(error.into()),
            w::UnsureWhy::Link => Self::Link,
            w::UnsureWhy::DashesInFrontMatter => Self::DashesInFrontMatter,
            w::UnsureWhy::UnclearPaths => Self::UnclearPaths,
            w::UnsureWhy::EmptyBody => Self::EmptyBody,
            w::UnsureWhy::HookKeys => Self::HookKeys,
            w::UnsureWhy::SkillFileInCommandFolder => Self::SkillFileInCommandFolder,
        }
    }
}

impl From<w::SkillFormat> for api::SkillFormat {
    fn from(value: w::SkillFormat) -> Self {
        match value {
            w::SkillFormat::NotChecked => Self::NotChecked,
            w::SkillFormat::Valid(identity) => Self::Valid(identity.into()),
            w::SkillFormat::Invalid(reason) => Self::Invalid(reason.into()),
        }
    }
}

// ── the agent crate's host types ↔ the api records ─────────────────────────────────────
//
// Agent types do not mirror the WIT field for field (paths are `PathBuf`, JSON is a `Value`, codes are `&'static str`),
// so these are functions, each naming every field it carries.

/// A word the agent types keep as `&'static str` (notice codes, usage detail kinds, the usage vendor key) taken from
///   `plugin`'s manifest or guest answers: each distinct word is leaked once and reused by every plugin. Bounded per plugin
///   — at most [`MAX_WORDS_PER_PLUGIN`] distinct words of at most [`MAX_WORD_BYTES`] each; past that `Err` — so no guest
///   grows it without end, and one plugin's words never use up another's budget.
pub(crate) fn word(plugin: &str, text: &str) -> Result<&'static str, String> {
    #[derive(Default)]
    struct Words {
        leaked: BTreeSet<&'static str>,
        by_plugin: BTreeMap<String, BTreeSet<&'static str>>,
    }
    static WORDS: Mutex<Option<Words>> = Mutex::new(None);
    if text.len() > MAX_WORD_BYTES {
        return Err(format!("a word over {MAX_WORD_BYTES} bytes"));
    }
    let mut guard = engram_dashboard_base::sync::lock(&WORDS);
    let words = guard.get_or_insert_with(Words::default);
    let used = words.by_plugin.entry(plugin.to_owned()).or_default();
    if let Some(known) = used.get(text) {
        return Ok(known);
    }
    if used.len() >= MAX_WORDS_PER_PLUGIN {
        return Err(format!("more than {MAX_WORDS_PER_PLUGIN} distinct words"));
    }
    let word = match words.leaked.get(text) {
        Some(known) => *known,
        None => {
            let leaked: &'static str = Box::leak(text.to_owned().into_boxed_str());
            words.leaked.insert(leaked);
            leaked
        }
    };
    used.insert(word);
    Ok(word)
}

const MAX_WORDS_PER_PLUGIN: usize = 1024;
const MAX_WORD_BYTES: usize = 128;

/// A path as guest text. Guest strings are UTF-8, so a path that is not is refused rather than converted lossily — a
///   changed path would name another file.
pub(crate) fn utf8(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("the path {path:?} is not valid UTF-8"))
}

fn utf8_all(paths: &[PathBuf]) -> Result<Vec<String>, String> {
    paths.iter().map(|path| utf8(path)).collect()
}

fn utf8_opt(path: Option<&Path>) -> Result<Option<String>, String> {
    path.map(utf8).transpose()
}

pub(crate) fn launch_mode(format: AgentOutputFormat) -> api::LaunchMode {
    match format {
        AgentOutputFormat::Terminal => api::LaunchMode::Terminal,
        AgentOutputFormat::StreamJson => api::LaunchMode::Chat,
    }
}

pub(crate) fn reason_to_api(reason: &Reason) -> api::Reason {
    let Reason { code, args, line } = reason;
    api::Reason {
        code: code.clone(),
        args_json: args.to_string(),
        line: *line,
    }
}

/// `Err` = the guest answered `args-json` that is not JSON.
pub(crate) fn reason_from_api(reason: api::Reason) -> Result<Reason, String> {
    let api::Reason {
        code,
        args_json,
        line,
    } = reason;
    let args = serde_json::from_str(&args_json)
        .map_err(|e| format!("reason {code:?}: args-json is not JSON: {e}"))?;
    Ok(Reason { code, args, line })
}

pub(crate) fn hook_ref(hook: &HookRef) -> Result<api::HookRef, String> {
    let HookRef {
        path,
        dir,
        definition,
    } = hook;
    Ok(api::HookRef {
        path: path.clone(),
        dir: utf8(dir)?,
        definition_json: Value::Object(definition.clone()).to_string(),
    })
}

/// The plan as the guest sees it. `backend` (the harness id, already the call's first argument) and `stamp` (opaque to
///   everyone but the source that wrote it) are not carried.
fn launch_plan(plan: &LaunchPlan) -> Result<api::LaunchPlan, String> {
    let LaunchPlan {
        backend: _,
        instructions,
        skills,
        raw_settings,
        hooks,
        include_priming,
        notices,
        real,
        folders,
        extra_skill_roots,
        stamp: _,
    } = plan;
    Ok(api::LaunchPlan {
        instructions: instructions
            .iter()
            .map(|SourceRef { path, file }| {
                Ok(api::SourceRef {
                    path: path.clone(),
                    file: utf8(file)?,
                })
            })
            .collect::<Result<_, String>>()?,
        skills: skills.iter().map(skill_ref).collect::<Result<_, _>>()?,
        raw_settings: raw_settings
            .iter()
            .map(
                |RawSetting {
                     preset,
                     source,
                     line,
                     value,
                 }| api::RawSetting {
                    preset: preset.clone(),
                    source: source.clone(),
                    line: *line,
                    value_json: value.to_string(),
                },
            )
            .collect(),
        hooks: hooks.iter().map(hook_ref).collect::<Result<_, _>>()?,
        include_priming: *include_priming,
        notices: notices.iter().map(reason_to_api).collect(),
        real: *real,
        folders: utf8_all(folders)?,
        extra_skill_roots: utf8_all(extra_skill_roots)?,
    })
}

fn skill_ref(skill: &SkillRef) -> Result<api::SkillRef, String> {
    let SkillRef { name, dir } = skill;
    Ok(api::SkillRef {
        name: name.clone(),
        dir: utf8(dir)?,
    })
}

/// `instructions_text` = the merged instructions file's text, which the host reads (the file sits under the data folder
///   the guest's file imports refuse).
pub(crate) fn launch_kit(
    kit: &LaunchKit,
    instructions_text: Option<String>,
) -> Result<api::LaunchKit, String> {
    let LaunchKit {
        plan,
        volatile_dir,
        instructions_file,
        skills,
        instructions_hash,
        last_applied_instructions_hash,
    } = kit;
    Ok(api::LaunchKit {
        plan: launch_plan(plan)?,
        volatile_dir: utf8_opt(volatile_dir.as_deref())?,
        instructions_file: utf8_opt(instructions_file.as_deref())?,
        instructions_text,
        skills: skills.iter().map(skill_ref).collect::<Result<_, _>>()?,
        instructions_hash: instructions_hash.clone(),
        last_applied_instructions_hash: last_applied_instructions_hash.clone(),
    })
}

/// The control channel as the guest sees it: the token and the name of its variable only as this launch's placeholders.
pub(crate) fn mail_attachment(
    endpoint: &ControlEndpoint,
    placeholders: &Placeholders,
) -> Result<api::MailAttachment, String> {
    let ControlEndpoint {
        agent_id: _,
        epoch: _,
        url,
        token: _,
        config_path,
        send_exe,
        mail_allowed,
        grants,
    } = endpoint;
    Ok(api::MailAttachment {
        url: url.clone(),
        mcp_config_file: utf8_opt(config_path.as_deref())?,
        token_placeholder: placeholders.token.clone(),
        token_env_placeholder: placeholders.token_env.clone(),
        grants: grants
            .iter()
            .map(|grant| match grant {
                ToolGrant::Mcp { server, tool } => api::ToolGrant::Mcp(api::McpTool {
                    server: server.clone(),
                    tool: tool.clone(),
                }),
                ToolGrant::Cli { exe } => api::ToolGrant::Cli(exe.clone()),
            })
            .collect(),
        cli_mail_allowed: *mail_allowed,
        cli_exe: utf8_opt(send_exe.as_deref())?,
    })
}

/// One launch's placeholders, carrying its nonce (`{mcp_token:<nonce>}`), so text from users or presets never matches one.
pub(crate) struct Placeholders {
    pub(crate) token: String,
    pub(crate) token_env: String,
}

impl Placeholders {
    pub(crate) fn new(nonce: &str) -> Self {
        Self {
            token: format!("{{mcp_token:{nonce}}}"),
            token_env: format!("{{mcp_token_env:{nonce}}}"),
        }
    }

    /// `text` with this launch's placeholders replaced by the token and the name of the variable that holds it.
    pub(crate) fn substitute(&self, text: &str, token: &str, token_env: &str) -> String {
        text.replace(&self.token, token)
            .replace(&self.token_env, token_env)
    }
}

pub(crate) fn artifacts_to_api(artifacts: &LaunchArtifacts) -> Result<api::Artifacts, String> {
    let LaunchArtifacts {
        real,
        args,
        instructions_file,
        skill_roots,
        settings_file,
        add_dirs,
        env,
        config_args,
        hook_args,
        hook_config,
        hook_trust,
        instructions_override,
        instructions_text,
        instructions_changed,
    } = artifacts;
    Ok(api::Artifacts {
        real: *real,
        args: args.clone(),
        instructions_file: utf8_opt(instructions_file.as_deref())?,
        skill_roots: utf8_all(skill_roots)?,
        settings_file: utf8_opt(settings_file.as_deref())?,
        add_dirs: utf8_all(add_dirs)?,
        env: env.clone(),
        config_args: config_args.clone(),
        hook_args: hook_args.clone(),
        hook_config_json: hook_config.as_ref().map(Value::to_string),
        hook_trust: hook_trust
            .iter()
            .map(|HookTrust { key, hash, from }| api::HookTrust {
                key: key.clone(),
                hash: hash.clone(),
                from: from.clone(),
            })
            .collect(),
        instructions_override: instructions_override.clone(),
        instructions_text: instructions_text.clone(),
        instructions_changed: *instructions_changed,
    })
}

/// `Err` = `hook-config-json` that is not JSON.
pub(crate) fn artifacts_from_api(artifacts: api::Artifacts) -> Result<LaunchArtifacts, String> {
    let api::Artifacts {
        real,
        args,
        instructions_file,
        skill_roots,
        settings_file,
        add_dirs,
        env,
        config_args,
        hook_args,
        hook_config_json,
        hook_trust,
        instructions_override,
        instructions_text,
        instructions_changed,
    } = artifacts;
    let hook_config = hook_config_json
        .map(|json| serde_json::from_str(&json))
        .transpose()
        .map_err(|e| format!("hook-config-json is not JSON: {e}"))?;
    Ok(LaunchArtifacts {
        real,
        args,
        instructions_file: instructions_file.map(PathBuf::from),
        skill_roots: skill_roots.into_iter().map(PathBuf::from).collect(),
        settings_file: settings_file.map(PathBuf::from),
        add_dirs: add_dirs.into_iter().map(PathBuf::from).collect(),
        env,
        config_args,
        hook_args,
        hook_config,
        hook_trust: hook_trust
            .into_iter()
            .map(|api::HookTrust { key, hash, from }| HookTrust { key, hash, from })
            .collect(),
        instructions_override,
        instructions_text,
        instructions_changed,
    })
}

/// A `resume-failure-kind` word — the variant name, as the wire spells [`AgentFailureKind`]; an unknown word is
///   [`AgentFailureKind::Other`] (new words need no WIT bump).
pub(crate) fn failure_kind(word: &str) -> AgentFailureKind {
    match word {
        "NoConversationToResume" => AgentFailureKind::NoConversationToResume,
        "SpawnFailed" => AgentFailureKind::SpawnFailed,
        "EarlyExitAfterResume" => AgentFailureKind::EarlyExitAfterResume,
        _ => AgentFailureKind::Other,
    }
}

// ── settings ──

pub(crate) fn mode_loads(loads: api::ModeLoads) -> ModeLoads {
    let api::ModeLoads {
        instructions,
        skills,
        hooks,
    } = loads;
    ModeLoads {
        instructions: match instructions {
            api::InstructionLoad::All => InstructionLoad::All,
            api::InstructionLoad::BuiltinPrimingOnly => InstructionLoad::BuiltinPrimingOnly,
        },
        skills,
        hooks,
    }
}

pub(crate) fn notice_codes(plugin: &str, codes: api::NoticeCodes) -> Result<NoticeCodes, String> {
    let api::NoticeCodes {
        omitted,
        folder_omitted,
        same_name,
        hooks_omitted,
    } = codes;
    let code = |text: Option<String>| text.as_deref().map(|text| word(plugin, text)).transpose();
    Ok(NoticeCodes {
        omitted: code(omitted)?,
        folder_omitted: code(folder_omitted)?,
        same_name: code(same_name)?,
        hooks_omitted: code(hooks_omitted)?,
    })
}

fn load_kind(kind: api::FolderLoadKind) -> FolderLoadKind {
    match kind {
        api::FolderLoadKind::Instructions => FolderLoadKind::Instructions,
        api::FolderLoadKind::Rule => FolderLoadKind::Rule,
        api::FolderLoadKind::Skill => FolderLoadKind::Skill,
        api::FolderLoadKind::Agent => FolderLoadKind::Agent,
        api::FolderLoadKind::Command => FolderLoadKind::Command,
        api::FolderLoadKind::SkillRoot => FolderLoadKind::SkillRoot,
    }
}

fn folder_load(load: api::FolderLoad) -> FolderLoad {
    let api::FolderLoad { path, kind } = load;
    FolderLoad {
        path: PathBuf::from(path),
        kind: load_kind(kind),
    }
}

fn unsure_why(why: api::UnsureWhy) -> UnsureWhy {
    match why {
        api::UnsureWhy::Unreadable(text) => UnsureWhy::Unreadable(text),
        api::UnsureWhy::FrontMatter(api::FrontMatterError { message, line }) => {
            UnsureWhy::FrontMatter(FrontMatterError { message, line })
        }
        api::UnsureWhy::Link => UnsureWhy::Link,
        api::UnsureWhy::DashesInFrontMatter => UnsureWhy::DashesInFrontMatter,
        api::UnsureWhy::UnclearPaths => UnsureWhy::UnclearPaths,
        api::UnsureWhy::EmptyBody => UnsureWhy::EmptyBody,
        api::UnsureWhy::HookKeys => UnsureWhy::HookKeys,
        api::UnsureWhy::SkillFileInCommandFolder => UnsureWhy::SkillFileInCommandFolder,
    }
}

/// `Err` = a malformed reason whose `args-json` is not JSON.
pub(crate) fn folder_load_set(set: api::FolderLoadSet) -> Result<FolderLoadSet, String> {
    let api::FolderLoadSet {
        loads,
        unsure,
        malformed,
        skill_names,
        omitted,
        carried,
    } = set;
    Ok(FolderLoadSet {
        loads: loads.into_iter().map(folder_load).collect(),
        unsure: unsure
            .into_iter()
            .map(|api::FolderUnsure { path, kind, why }| FolderUnsure {
                path: PathBuf::from(path),
                kind: kind.map(load_kind),
                why: unsure_why(why),
            })
            .collect(),
        malformed: malformed
            .into_iter()
            .map(|api::FolderMalformed { path, why }| {
                Ok(FolderMalformed {
                    path: PathBuf::from(path),
                    reason: reason_from_api(why)?,
                })
            })
            .collect::<Result<_, String>>()?,
        skill_names: skill_names
            .into_iter()
            .map(|api::FolderSkillName { path, name }| FolderSkillName {
                path: PathBuf::from(path),
                name,
            })
            .collect(),
        omitted: omitted.into_iter().map(folder_load).collect(),
        carried: carried.into_iter().map(folder_load).collect(),
    })
}

pub(crate) fn skill_format(format: api::SkillFormat) -> Result<SkillFormat, String> {
    Ok(match format {
        api::SkillFormat::NotChecked => SkillFormat::NotChecked,
        api::SkillFormat::Valid(api::SkillIdentity { name, description }) => {
            SkillFormat::Valid { name, description }
        }
        api::SkillFormat::Invalid(reason) => SkillFormat::Invalid(reason_from_api(reason)?),
    })
}

pub(crate) fn command_line(line: &CommandLine<'_>) -> Result<api::CommandLine, String> {
    let CommandLine {
        mode,
        cwd,
        extra_args,
        config_args,
        config_origins,
        hooks,
        instructions,
    } = line;
    Ok(api::CommandLine {
        mode: launch_mode(*mode),
        cwd: utf8(cwd)?,
        extra_args: extra_args.to_vec(),
        config_args: config_args.to_vec(),
        config_origins: config_origins
            .iter()
            .map(|ConfigOrigin { source, line }| api::ConfigOrigin {
                source: source.clone(),
                line: *line,
            })
            .collect(),
        hooks: hooks.iter().map(hook_ref).collect::<Result<_, _>>()?,
        instructions: instructions.map(str::to_owned),
    })
}

pub(crate) fn native_skill_roots(roots: api::NativeSkillRoots) -> NativeSkillRoots {
    let api::NativeSkillRoots {
        fixed,
        per_folder,
        project_markers,
    } = roots;
    NativeSkillRoots {
        fixed: fixed.into_iter().map(PathBuf::from).collect(),
        per_folder: per_folder.into_iter().map(PathBuf::from).collect(),
        project_markers,
    }
}

// ── usage ──

/// The probe the guest described, and its policy (`timeout-ms` · `cooldown-ms`). Secret rule: every inherited `ENGRAM_*`
///   name is removed from the probe's env (the daemon's own may hold a control token, and what the probe prints goes into
///   the guest), and an `ENGRAM_*` name the guest sets or keeps is dropped (the WIT reserves them to the host). `Err` = more
///   than [`MAX_SCRIPT_STEPS`] steps.
// ADR-0438
pub(crate) fn probe_script(spec: api::ProbeSpec) -> Result<(ProbeScript, UsagePolicy), String> {
    let api::ProbeSpec {
        program,
        args,
        env_set,
        env_remove,
        env_remove_prefixes,
        env_keep,
        files,
        steps,
        grace_ms,
        timeout_ms,
        cooldown_ms,
    } = spec;
    if steps.len() > MAX_SCRIPT_STEPS {
        return Err(format!(
            "a probe spec of {} steps (at most {MAX_SCRIPT_STEPS})",
            steps.len()
        ));
    }
    let millis = |ms: u32| Duration::from_millis(u64::from(ms));
    let (engram_set, env_set): (Vec<_>, Vec<_>) = env_set
        .into_iter()
        .partition(|(name, _)| is_engram_name(name));
    if !engram_set.is_empty() {
        tracing::warn!(
            dropped = engram_set.len(),
            "usage probe spec: ENGRAM_* names the guest set are dropped (secret rule)"
        );
    }
    let mut env_remove_prefixes = env_remove_prefixes;
    env_remove_prefixes.push(ENGRAM_PREFIX.to_owned());
    // A kept name wins over every removal (agent `usage::probe` removed_names), so an `ENGRAM_*` one must go here, or
    //   the removal above stops holding.
    let (engram_kept, env_keep): (Vec<_>, Vec<_>) =
        env_keep.into_iter().partition(|name| is_engram_name(name));
    if !engram_kept.is_empty() {
        tracing::warn!(
            dropped = engram_kept.len(),
            "usage probe spec: ENGRAM_* names the guest kept are ignored (secret rule)"
        );
    }
    let script = ProbeScript {
        program,
        args,
        env_set,
        env_remove,
        env_remove_prefixes,
        env_keep,
        files: files
            .into_iter()
            .map(|api::ProbeFile { path, contents }| ScriptFile { path, contents })
            .collect(),
        steps: steps
            .into_iter()
            .map(|step| match step {
                api::ProbeStep::WriteLine(line) => ScriptStep::WriteLine(line),
                api::ProbeStep::WaitFor(api::WaitForStep { text, timeout_ms }) => {
                    ScriptStep::WaitFor {
                        text,
                        timeout: millis(timeout_ms),
                    }
                }
                api::ProbeStep::CloseStdin => ScriptStep::CloseStdin,
            })
            .collect(),
        grace: millis(grace_ms),
    };
    let policy = UsagePolicy {
        cooldown: millis(cooldown_ms),
        timeout: millis(timeout_ms),
    };
    Ok((script, policy))
}

pub(crate) fn probe_output(output: ScriptOutput) -> api::ProbeOutput {
    let ScriptOutput {
        stdout_lines,
        exit,
        timed_out_step,
        eof_step,
        write_error,
        read_error,
        stderr_lines,
    } = output;
    let index = |step: Option<usize>| step.map(|i| u32::try_from(i).unwrap_or(u32::MAX));
    api::ProbeOutput {
        stdout_lines,
        exit: exit.map(|exit| api::ProbeExit {
            code: exit.code(),
            not_installed: exit.looks_not_installed(),
        }),
        timed_out_step: index(timed_out_step),
        eof_step: index(eof_step),
        write_error,
        read_error,
        stderr_lines: u32::try_from(stderr_lines).unwrap_or(u32::MAX),
    }
}

fn window(window: api::WindowObs) -> WindowObs {
    let api::WindowObs {
        used_pct,
        resets_at,
    } = window;
    WindowObs {
        used_pct,
        resets_at,
    }
}

/// `Err` = a detail kind past the word bound ([`word`]).
fn usage_detail(plugin: &str, detail: api::UsageDetail) -> Result<UsageDetail, String> {
    let api::UsageDetail {
        kind,
        code,
        upstream,
    } = detail;
    Ok(UsageDetail {
        kind: word(plugin, &kind)?,
        code,
        upstream: upstream.as_deref().and_then(UpstreamText::non_blank),
    })
}

/// An observation of `vendor` by `plugin` — active from `usage-parse`, passive from `usage-from-meta`.
pub(crate) fn observation(
    plugin: &str,
    vendor: UsageVendorKey,
    observation: api::UsageObservation,
    source: UsageSource,
) -> Result<UsageObservation, String> {
    let api::UsageObservation {
        five_hour,
        weekly,
        model_scoped,
        plan,
        limits_unavailable,
    } = observation;
    Ok(UsageObservation {
        vendor,
        five_hour: five_hour.map(window),
        weekly: weekly.map(window),
        model_scoped: model_scoped.map(|scoped| {
            scoped
                .into_iter()
                .map(
                    |api::ScopedWindowObs { label, window: w }| ScopedWindowObs {
                        label,
                        window: window(w),
                    },
                )
                .collect()
        }),
        plan,
        source,
        limits_unavailable: limits_unavailable
            .map(|detail| usage_detail(plugin, detail))
            .transpose()?,
    })
}

pub(crate) fn probe_failure(plugin: &str, error: api::ProbeError) -> Result<ProbeFailure, String> {
    let api::ProbeError { kind, detail } = error;
    let error = match kind {
        api::ProbeErrorKind::NotInstalled => ProbeError::NotInstalled,
        api::ProbeErrorKind::Unauthenticated => ProbeError::Unauthenticated,
        api::ProbeErrorKind::RateLimited(wait_ms) => ProbeError::RateLimited {
            retry_after: wait_ms.map(Duration::from_millis),
        },
        api::ProbeErrorKind::Unsupported => ProbeError::Unsupported,
        api::ProbeErrorKind::Timeout => ProbeError::Timeout,
        api::ProbeErrorKind::Spawn(text) => ProbeError::Spawn(text),
        api::ProbeErrorKind::Io(text) => ProbeError::Io(text),
        api::ProbeErrorKind::Parse(text) => ProbeError::Parse(text),
        api::ProbeErrorKind::Upstream(text) => ProbeError::Upstream(text),
    };
    Ok(ProbeFailure {
        error,
        detail: detail
            .map(|detail| usage_detail(plugin, detail))
            .transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_plugin_has_its_own_word_budget_and_words_are_shared() {
        let a = format!("word-budget-a-{}", std::process::id());
        let b = format!("word-budget-b-{}", std::process::id());
        for i in 0..MAX_WORDS_PER_PLUGIN {
            word(&a, &format!("w{i}")).unwrap();
        }
        assert!(word(&a, "one-too-many").is_err());
        assert!(word(&a, "w0").is_ok(), "a known word is no new one");
        let shared = word(&b, "w0").expect("another plugin's budget is its own");
        assert!(std::ptr::eq(shared, word(&a, "w0").unwrap()), "leaked once");
        assert!(word(&b, &"x".repeat(MAX_WORD_BYTES + 1)).is_err());
    }

    fn spec(env_set: Vec<(String, String)>) -> api::ProbeSpec {
        api::ProbeSpec {
            program: "p".into(),
            args: Vec::new(),
            env_set,
            env_remove: Vec::new(),
            env_remove_prefixes: vec!["X_".into()],
            env_keep: vec![
                "Keep_Me".into(),
                "engram_token".into(),
                "ENGRAM_CONTROL_URL".into(),
            ],
            files: Vec::new(),
            steps: Vec::new(),
            grace_ms: 0,
            timeout_ms: 1,
            cooldown_ms: 1,
        }
    }

    #[test]
    fn a_probe_always_removes_engram_names_and_never_sets_one() {
        let (script, _) = probe_script(spec(vec![
            ("KEEP".into(), "1".into()),
            ("Engram_Token".into(), "forged".into()),
        ]))
        .unwrap();
        assert_eq!(script.env_set, [("KEEP".to_owned(), "1".to_owned())]);
        assert_eq!(script.env_remove_prefixes, ["X_", "ENGRAM_"]);
        assert_eq!(
            script.env_keep,
            ["Keep_Me"],
            "an ENGRAM_* name the guest keeps is ignored"
        );
    }

    #[test]
    fn a_probe_spec_past_the_step_cap_is_refused() {
        let mut long = spec(Vec::new());
        long.steps = vec![api::ProbeStep::CloseStdin; MAX_SCRIPT_STEPS];
        assert!(probe_script(long.clone()).is_ok());
        long.steps.push(api::ProbeStep::CloseStdin);
        assert!(probe_script(long).is_err());
    }
}
