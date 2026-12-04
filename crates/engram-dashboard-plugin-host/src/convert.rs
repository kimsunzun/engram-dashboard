//! Conversions between the api crate's mirror records and the wasmtime bindgen types. Every record is taken apart and
//! built with all its fields named and no `..`, and every enum is matched with no wildcard, so a field or case added on
//! either side fails to compile here instead of being dropped.
// ADR-0438

use engram_dashboard_agent_harness_api as api;

use crate::bindings::engram::agent_harness::host as wh;
use crate::bindings::engram::agent_harness::types as w;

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
record!(api::LaunchReq => w::LaunchReq {
    agent_id: same, epoch: same, mode: into, cwd: same, session: into, profile_env: same, extra_args: same,
    user_cli_path: same, kit: into, mail: opt,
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
record!(w::LaunchSpec => api::LaunchSpec { program: same, args: same, env: same, cwd: same });
record!(w::ChatSpec => api::ChatSpec { launch: into, session_meta_json: same, config_options: same });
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
