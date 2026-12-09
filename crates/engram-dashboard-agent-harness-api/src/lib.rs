//! # engram-dashboard-agent-harness-api — the agent harness plugin contract
//!
//! `wit/agent-harness.wit` (package `engram:agent-harness`, world `harness`) is the contract between the host and a plugin
//! module; this file mirrors its records as plain Rust types (serde) that host and guest code can share. A WIT name maps to the
//! Rust name in the usual way (`launch-req` → [`LaunchReq`], `args-json` → `args_json`); fields named `*_json` hold one JSON
//! document as text. The `guest` feature adds the wit-bindgen side (`guest` module).
//!
//! **0 workspace crate dependencies** — a plugin module links this crate, so host internals must not leak in (ADR-0438
//! decision 1). Gate = the CI ceiling gate on this package.
// ADR-0436
// ADR-0438

use serde::{Deserialize, Serialize};

#[cfg(feature = "guest")]
pub mod guest;

/// The WIT package version (`package engram:agent-harness@…`). The guest export macro writes it into the module's
/// `engram:api-version` custom section, where the host reads it; the manifest `api` must equal it.
pub const API_VERSION: &str = "0.1.0";

/// The name of the custom section that carries [`API_VERSION`] in a plugin module.
pub const API_VERSION_SECTION: &str = "engram:api-version";

pub type HarnessId = String;
pub type FnName = String;
/// Environment pairs (name, value), in order.
pub type EnvList = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchMode {
    Terminal,
    Chat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub code: String,
    pub args_json: String,
    pub line: Option<u32>,
}

// ── launch kit ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub path: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRef {
    pub name: String,
    pub dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawSetting {
    pub preset: String,
    pub source: String,
    pub line: Option<u32>,
    pub value_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRef {
    pub path: String,
    pub dir: String,
    pub definition_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub instructions: Vec<SourceRef>,
    pub skills: Vec<SkillRef>,
    pub raw_settings: Vec<RawSetting>,
    pub hooks: Vec<HookRef>,
    pub include_priming: bool,
    pub notices: Vec<Reason>,
    pub real: bool,
    pub folders: Vec<String>,
    pub extra_skill_roots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchKit {
    pub plan: LaunchPlan,
    pub volatile_dir: Option<String>,
    pub instructions_file: Option<String>,
    pub instructions_text: Option<String>,
    pub skills: Vec<SkillRef>,
    pub instructions_hash: Option<String>,
    pub last_applied_instructions_hash: Option<String>,
}

// ── mail attachment ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolGrant {
    Mcp(McpTool),
    Cli(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTool {
    pub server: String,
    pub tool: String,
}

/// The guest sees placeholders, never the bearer token (secret rule, ADR-0438 decision 4) — the WIT record says how the
/// host substitutes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAttachment {
    pub url: String,
    pub mcp_config_file: Option<String>,
    pub token_placeholder: String,
    pub token_env_placeholder: String,
    pub grants: Vec<ToolGrant>,
    pub cli_mail_allowed: bool,
    pub cli_exe: Option<String>,
}

// ── launch ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionRef {
    Fresh,
    Assigned(String),
    Resume(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterRef {
    pub node: String,
    pub script: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchReq {
    pub agent_id: String,
    pub epoch: u32,
    pub mode: LaunchMode,
    pub cwd: String,
    pub session: SessionRef,
    pub profile_env: EnvList,
    pub extra_args: Vec<String>,
    pub user_cli_path: Option<String>,
    pub kit: LaunchKit,
    pub mail: Option<MailAttachment>,
    pub adapter: Option<AdapterRef>,
    pub resolved_cli: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FsOp {
    WriteFile(WriteFileOp),
    LinkDir(LinkDirOp),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileOp {
    pub path: String,
    pub contents: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDirOp {
    pub link: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookTrust {
    pub key: String,
    pub hash: String,
    pub from: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifacts {
    pub real: bool,
    pub args: Vec<String>,
    pub instructions_file: Option<String>,
    pub skill_roots: Vec<String>,
    pub settings_file: Option<String>,
    pub add_dirs: Vec<String>,
    pub env: EnvList,
    pub config_args: Vec<String>,
    pub hook_args: Vec<String>,
    pub hook_config_json: Option<String>,
    pub hook_trust: Vec<HookTrust>,
    pub instructions_override: Option<String>,
    pub instructions_text: Option<String>,
    pub instructions_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Materialized {
    pub ops: Vec<FsOp>,
    pub artifacts: Artifacts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: EnvList,
    pub cwd: String,
    pub env_remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSpec {
    pub launch: LaunchSpec,
    pub session_meta_json: Option<String>,
    pub config_options: Vec<(String, String)>,
    pub additional_dirs_meta_json: Option<String>,
    pub cli_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionReq {
    pub tool_call_json: String,
    pub options: Vec<PermissionOption>,
}

// ── usage ──────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeReq {
    pub resolved_cli: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeFile {
    pub path: String,
    pub contents: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitForStep {
    pub text: String,
    pub timeout_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeStep {
    WriteLine(String),
    WaitFor(WaitForStep),
    CloseStdin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env_set: EnvList,
    pub env_remove: Vec<String>,
    pub env_remove_prefixes: Vec<String>,
    pub env_keep: Vec<String>,
    pub files: Vec<ProbeFile>,
    pub steps: Vec<ProbeStep>,
    pub grace_ms: u32,
    pub timeout_ms: u32,
    pub cooldown_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeExit {
    pub code: Option<i32>,
    pub not_installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeOutput {
    pub stdout_lines: Vec<String>,
    pub exit: Option<ProbeExit>,
    pub timed_out_step: Option<u32>,
    pub eof_step: Option<u32>,
    pub write_error: Option<String>,
    pub read_error: Option<String>,
    pub stderr_lines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowObs {
    pub used_pct: Option<f64>,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopedWindowObs {
    pub label: String,
    pub window: WindowObs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDetail {
    pub kind: String,
    pub code: Option<i64>,
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageObservation {
    pub five_hour: Option<WindowObs>,
    pub weekly: Option<WindowObs>,
    pub model_scoped: Option<Vec<ScopedWindowObs>>,
    pub plan: Option<String>,
    pub limits_unavailable: Option<UsageDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeErrorKind {
    NotInstalled,
    Unauthenticated,
    RateLimited(Option<u64>),
    Unsupported,
    Timeout,
    Spawn(String),
    Io(String),
    Parse(String),
    Upstream(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeError {
    pub kind: ProbeErrorKind,
    pub detail: Option<UsageDetail>,
}

// ── settings ───────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstructionLoad {
    All,
    BuiltinPrimingOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeLoads {
    pub instructions: InstructionLoad,
    pub skills: bool,
    pub hooks: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeCodes {
    pub omitted: Option<String>,
    pub folder_omitted: Option<String>,
    pub same_name: Option<String>,
    pub hooks_omitted: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FolderEntry {
    File(String),
    UnenteredLink(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileText {
    pub path: String,
    pub text: Result<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderListing {
    pub entries: Vec<FolderEntry>,
    pub texts: Vec<FileText>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FolderLoadKind {
    Instructions,
    Rule,
    Skill,
    Agent,
    Command,
    SkillRoot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLoad {
    pub path: String,
    pub kind: FolderLoadKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontMatterError {
    pub message: String,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnsureWhy {
    Unreadable(String),
    FrontMatter(FrontMatterError),
    Link,
    DashesInFrontMatter,
    UnclearPaths,
    EmptyBody,
    HookKeys,
    SkillFileInCommandFolder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderUnsure {
    pub path: String,
    pub kind: Option<FolderLoadKind>,
    pub why: UnsureWhy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMalformed {
    pub path: String,
    pub why: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSkillName {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLoadSet {
    pub loads: Vec<FolderLoad>,
    pub unsure: Vec<FolderUnsure>,
    pub malformed: Vec<FolderMalformed>,
    pub skill_names: Vec<FolderSkillName>,
    pub omitted: Vec<FolderLoad>,
    pub carried: Vec<FolderLoad>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillIdentity {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillFormat {
    NotChecked,
    Valid(SkillIdentity),
    Invalid(Reason),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigOrigin {
    pub source: String,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandLine {
    pub mode: LaunchMode,
    pub cwd: String,
    pub extra_args: Vec<String>,
    pub config_args: Vec<String>,
    pub config_origins: Vec<ConfigOrigin>,
    pub hooks: Vec<HookRef>,
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePlaces {
    pub home: String,
    pub cwd: String,
    pub profile_env: EnvList,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeSkillRoots {
    pub fixed: Vec<String>,
    pub per_folder: Vec<String>,
    pub project_markers: Vec<String>,
}

// ── host imports ───────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsKind {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    File,
    Dir,
    Link,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub kind: EntryKind,
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use serde::de::DeserializeOwned;

    use super::*;

    fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
        let json = serde_json::to_string(value).unwrap();
        let back: T = serde_json::from_str(&json).unwrap();
        assert_eq!(&back, value, "{json}");
    }

    fn reason(code: &str) -> Reason {
        Reason {
            code: code.to_owned(),
            args_json: r#"{"needed":9000}"#.to_owned(),
            line: Some(4),
        }
    }

    fn hook() -> HookRef {
        HookRef {
            path: "team/hooks/notify".to_owned(),
            dir: "D:/Library/team/hooks/notify".to_owned(),
            definition_json: r#"{"Stop":[]}"#.to_owned(),
        }
    }

    fn launch_req() -> LaunchReq {
        let skill = SkillRef {
            name: "review".to_owned(),
            dir: "D:/Library/skills/review".to_owned(),
        };
        LaunchReq {
            agent_id: "7f0c".to_owned(),
            epoch: 3,
            mode: LaunchMode::Chat,
            cwd: "D:/work".to_owned(),
            session: SessionRef::Resume("4b1e".to_owned()),
            profile_env: vec![("CLAUDE_CONFIG_DIR".to_owned(), "D:/cfg".to_owned())],
            extra_args: vec!["--verbose".to_owned()],
            user_cli_path: Some("C:/tools/claude.exe".to_owned()),
            kit: LaunchKit {
                plan: LaunchPlan {
                    instructions: vec![SourceRef {
                        path: "folder:D:\\rules".to_owned(),
                        file: "D:/rules/AGENTS.md".to_owned(),
                    }],
                    skills: vec![skill.clone()],
                    raw_settings: vec![RawSetting {
                        preset: "team/fast".to_owned(),
                        source: "team/settings.yaml".to_owned(),
                        line: None,
                        value_json: r#"{"model":"x"}"#.to_owned(),
                    }],
                    hooks: vec![hook()],
                    include_priming: true,
                    notices: vec![reason("folder-listing-partial")],
                    real: true,
                    folders: vec!["D:/rules".to_owned()],
                    extra_skill_roots: vec!["D:/rules/.agents/skills".to_owned()],
                },
                volatile_dir: Some("D:/data/launch/1".to_owned()),
                instructions_file: Some("D:/data/launch/1/instructions.md".to_owned()),
                instructions_text: Some("priming".to_owned()),
                skills: vec![skill],
                instructions_hash: Some("sha256:aa".to_owned()),
                last_applied_instructions_hash: None,
            },
            mail: Some(MailAttachment {
                url: "http://127.0.0.1:4000/mcp".to_owned(),
                mcp_config_file: Some("D:/data/mcp/7f0c.json".to_owned()),
                token_placeholder: "{mcp_token:n0}".to_owned(),
                token_env_placeholder: "{mcp_token_env:n0}".to_owned(),
                grants: vec![
                    ToolGrant::Mcp(McpTool {
                        server: "engram".to_owned(),
                        tool: "eg_send".to_owned(),
                    }),
                    ToolGrant::Cli("engram".to_owned()),
                ],
                cli_mail_allowed: false,
                cli_exe: None,
            }),
            adapter: Some(AdapterRef {
                node: "D:/data/runtime/node/24/node.exe".to_owned(),
                script: "D:/data/runtime/adapters/p/a/0123456789ab/index.js".to_owned(),
            }),
            resolved_cli: Some("C:/tools/claude.exe".to_owned()),
        }
    }

    #[test]
    fn launch_records_survive_a_serde_round_trip() {
        round_trip(&launch_req());
        for session in [
            SessionRef::Fresh,
            SessionRef::Assigned("a".to_owned()),
            SessionRef::Resume("r".to_owned()),
        ] {
            round_trip(&LaunchReq {
                session,
                mode: LaunchMode::Terminal,
                mail: None,
                adapter: None,
                resolved_cli: None,
                ..launch_req()
            });
        }
        let artifacts = Artifacts {
            real: true,
            args: vec![
                "--plugin-dir".to_owned(),
                "D:/data/launch/1/engram".to_owned(),
            ],
            instructions_file: Some("D:/data/launch/1/instructions.md".to_owned()),
            skill_roots: vec!["D:/data/launch/1/engram/skills".to_owned()],
            settings_file: Some("D:/data/launch/1/settings.json".to_owned()),
            add_dirs: vec!["D:/rules".to_owned()],
            env: vec![("A".to_owned(), "{mcp_token:n0}".to_owned())],
            config_args: vec!["-c".to_owned(), "model=x".to_owned()],
            hook_args: vec!["-c".to_owned(), "hooks.state={}".to_owned()],
            hook_config_json: Some("{}".to_owned()),
            hook_trust: vec![HookTrust {
                key: "session:Stop:0:0".to_owned(),
                hash: "sha256:bb".to_owned(),
                from: "team/hooks/notify".to_owned(),
            }],
            instructions_override: Some("developer_instructions='x'".to_owned()),
            instructions_text: Some("x".to_owned()),
            instructions_changed: true,
        };
        round_trip(&Materialized {
            ops: vec![
                FsOp::WriteFile(WriteFileOp {
                    path: "settings.json".to_owned(),
                    contents: "{}".to_owned(),
                }),
                FsOp::LinkDir(LinkDirOp {
                    link: "engram/skills/review".to_owned(),
                    target: "D:/Library/skills/review".to_owned(),
                }),
            ],
            artifacts,
        });
        let launch = LaunchSpec {
            program: "claude".to_owned(),
            args: vec!["--resume".to_owned(), "4b1e".to_owned()],
            env: vec![("K".to_owned(), "V".to_owned())],
            cwd: "D:/work".to_owned(),
            env_remove: vec!["CLAUDECODE".to_owned()],
        };
        round_trip(&launch);
        round_trip(&ChatSpec {
            launch,
            session_meta_json: Some(r#"{"claudeCode":{}}"#.to_owned()),
            config_options: vec![("mode".to_owned(), "bypassPermissions".to_owned())],
            additional_dirs_meta_json: Some(r#"{"claudeCode":{"options":{}}}"#.to_owned()),
            cli_args: vec!["app-server".to_owned()],
        });
        round_trip(&PermissionReq {
            tool_call_json: r#"{"toolCallId":"t1"}"#.to_owned(),
            options: vec![PermissionOption {
                option_id: "allow".to_owned(),
                name: "Allow".to_owned(),
                kind: "allow_once".to_owned(),
            }],
        });
    }

    #[test]
    fn usage_records_survive_a_serde_round_trip() {
        round_trip(&ProbeReq {
            resolved_cli: Some("C:/tools/codex.exe".to_owned()),
        });
        round_trip(&ProbeSpec {
            program: "codex".to_owned(),
            args: vec!["app-server".to_owned()],
            env_set: vec![("K".to_owned(), "V".to_owned())],
            env_remove: vec!["CLAUDECODE".to_owned()],
            env_remove_prefixes: vec!["CLAUDE".to_owned()],
            env_keep: vec!["CLAUDE_CONFIG_DIR".to_owned()],
            files: vec![ProbeFile {
                path: "settings.json".to_owned(),
                contents: "{}".to_owned(),
            }],
            steps: vec![
                ProbeStep::WriteLine(r#"{"id":1}"#.to_owned()),
                ProbeStep::WaitFor(WaitForStep {
                    text: r#""id":1"#.to_owned(),
                    timeout_ms: 5_000,
                }),
                ProbeStep::CloseStdin,
            ],
            grace_ms: 2_000,
            timeout_ms: 30_000,
            cooldown_ms: 900_000,
        });
        round_trip(&ProbeOutput {
            stdout_lines: vec!["{}".to_owned()],
            exit: Some(ProbeExit {
                code: Some(-1),
                not_installed: true,
            }),
            timed_out_step: Some(1),
            eof_step: Some(2),
            write_error: Some("broken pipe".to_owned()),
            read_error: Some("line over the bound".to_owned()),
            stderr_lines: 3,
        });
        let detail = UsageDetail {
            kind: "no_limits".to_owned(),
            code: Some(429),
            upstream: Some("text".to_owned()),
        };
        round_trip(&UsageObservation {
            five_hour: Some(WindowObs {
                used_pct: Some(40.5),
                resets_at: Some(1_900_000_000),
            }),
            weekly: None,
            model_scoped: Some(vec![ScopedWindowObs {
                label: "Opus".to_owned(),
                window: WindowObs {
                    used_pct: None,
                    resets_at: Some(-1),
                },
            }]),
            plan: Some("max".to_owned()),
            limits_unavailable: Some(detail.clone()),
        });
        for kind in [
            ProbeErrorKind::NotInstalled,
            ProbeErrorKind::Unauthenticated,
            ProbeErrorKind::RateLimited(Some(60_000)),
            ProbeErrorKind::RateLimited(None),
            ProbeErrorKind::Unsupported,
            ProbeErrorKind::Timeout,
            ProbeErrorKind::Spawn("s".to_owned()),
            ProbeErrorKind::Io("i".to_owned()),
            ProbeErrorKind::Parse("p".to_owned()),
            ProbeErrorKind::Upstream("u".to_owned()),
        ] {
            round_trip(&ProbeError {
                kind,
                detail: Some(detail.clone()),
            });
        }
    }

    #[test]
    fn settings_and_host_records_survive_a_serde_round_trip() {
        round_trip(&ModeLoads {
            instructions: InstructionLoad::BuiltinPrimingOnly,
            skills: true,
            hooks: false,
        });
        round_trip(&NoticeCodes {
            omitted: Some("codex-terminal-omitted".to_owned()),
            folder_omitted: None,
            same_name: Some("codex-same-name-skills".to_owned()),
            hooks_omitted: Some("codex-hooks-left-off".to_owned()),
        });
        round_trip(&FolderListing {
            entries: vec![
                FolderEntry::File("CLAUDE.md".to_owned()),
                FolderEntry::UnenteredLink(".claude/skills".to_owned()),
            ],
            texts: vec![
                FileText {
                    path: "CLAUDE.md".to_owned(),
                    text: Ok("# rules".to_owned()),
                },
                FileText {
                    path: "AGENTS.md".to_owned(),
                    text: Err("access denied".to_owned()),
                },
            ],
        });
        let load = |kind| FolderLoad {
            path: "p".to_owned(),
            kind,
        };
        round_trip(&FolderLoadSet {
            loads: [
                FolderLoadKind::Instructions,
                FolderLoadKind::Rule,
                FolderLoadKind::Skill,
                FolderLoadKind::Agent,
                FolderLoadKind::Command,
                FolderLoadKind::SkillRoot,
            ]
            .into_iter()
            .map(load)
            .collect(),
            unsure: [
                UnsureWhy::Unreadable("e".to_owned()),
                UnsureWhy::FrontMatter(FrontMatterError {
                    message: "m".to_owned(),
                    line: Some(3),
                }),
                UnsureWhy::Link,
                UnsureWhy::DashesInFrontMatter,
                UnsureWhy::UnclearPaths,
                UnsureWhy::EmptyBody,
                UnsureWhy::HookKeys,
                UnsureWhy::SkillFileInCommandFolder,
            ]
            .into_iter()
            .map(|why| FolderUnsure {
                path: "u".to_owned(),
                kind: None,
                why,
            })
            .collect(),
            malformed: vec![FolderMalformed {
                path: "skills/x/SKILL.md".to_owned(),
                why: reason("skill-no-name"),
            }],
            skill_names: vec![FolderSkillName {
                path: "skills/x/SKILL.md".to_owned(),
                name: "x".to_owned(),
            }],
            omitted: vec![load(FolderLoadKind::Skill)],
            carried: vec![load(FolderLoadKind::Instructions)],
        });
        for format in [
            SkillFormat::NotChecked,
            SkillFormat::Valid(SkillIdentity {
                name: "x".to_owned(),
                description: "d".to_owned(),
            }),
            SkillFormat::Invalid(reason("skill-front-matter")),
        ] {
            round_trip(&format);
        }
        round_trip(&CommandLine {
            mode: LaunchMode::Terminal,
            cwd: "D:/work".to_owned(),
            extra_args: vec!["--x".to_owned()],
            config_args: vec!["-c".to_owned(), "k=v".to_owned()],
            config_origins: vec![
                ConfigOrigin {
                    source: "team/s.yaml".to_owned(),
                    line: Some(2),
                },
                ConfigOrigin {
                    source: "team/s.yaml".to_owned(),
                    line: None,
                },
            ],
            hooks: vec![hook()],
            instructions: Some("priming".to_owned()),
        });
        round_trip(&NativePlaces {
            home: "C:/Users/u".to_owned(),
            cwd: "D:/work".to_owned(),
            profile_env: vec![("CODEX_HOME".to_owned(), "D:/codex".to_owned())],
        });
        round_trip(&NativeSkillRoots {
            fixed: vec!["C:/Users/u/.codex/skills".to_owned()],
            per_folder: vec![".agents/skills".to_owned()],
            project_markers: vec![".git".to_owned()],
        });
        for level in [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ] {
            round_trip(&level);
        }
        for os in [OsKind::Windows, OsKind::Macos, OsKind::Linux] {
            round_trip(&os);
        }
        for kind in [
            EntryKind::File,
            EntryKind::Dir,
            EntryKind::Link,
            EntryKind::Other,
        ] {
            round_trip(&DirEntry {
                name: "n".to_owned(),
                kind,
            });
        }
    }

    /// The export macro writes the section under a literal (an attribute cannot take a const), so it must stay equal to
    /// the constant the host reads by. Whether a built module carries the section is checked on a built plugin (S52.2).
    #[test]
    fn the_section_name_constant_matches_the_export_macro_attribute() {
        let guest = include_str!("guest.rs");
        let attribute = format!("#[unsafe(link_section = \"{API_VERSION_SECTION}\")]");
        assert_eq!(guest.matches(attribute.as_str()).count(), 1, "{attribute}");
    }

    /// The host picks the binding by the version a module carries, so the constant the guest writes must be the WIT
    /// package version.
    #[test]
    fn api_version_is_the_wit_package_version() {
        let wit = include_str!("../wit/agent-harness.wit");
        let mut packages = wit
            .lines()
            .filter_map(|line| line.trim().strip_prefix("package "));
        let package = packages.next().expect("the WIT declares a package");
        assert_eq!(packages.next(), None, "one package declaration");
        let version = package
            .strip_prefix("engram:agent-harness@")
            .and_then(|rest| rest.strip_suffix(';'))
            .expect(package);
        assert_eq!(version, API_VERSION);
    }
}
