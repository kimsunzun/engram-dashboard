//! claude chat over its ACP adapter (claude-agent-acp): [`chat_launch`] turns the launch request and the materials
//! `materialize` produced into the adapter process and its session `_meta`. The host sends the system prompt (the merged
//! instructions) and the MCP entry itself and adds the manifest's `chat.env_remove`; everything else the materials carry
//! reaches the adapter here or refuses the launch, naming the material — never a silent drop (ADR-0475 decision 3).
//!
//! - The CLI the adapter runs is `CLAUDE_CODE_EXECUTABLE`: the resolved CLI as is, or — for the npm script shim a Windows
//!   install leaves, which the adapter cannot start (`spawn EINVAL`) — the package entry the shim launches (fork F8). A shim
//!   whose entry cannot be found refuses the launch. claude-agent-sdk runs a script CLI with its `executable` option, `node`
//!   from `PATH` when unset, and the adapter sets none — so a script CLI gets `executable` = the adapter's own Node.
//! - `_meta.claudeCode.options`: `settingSources` = project and local (fork F1), the merged settings file, the skill plugin
//!   folder, `executable` for a script CLI, and the profile's extra args as a flag → value map; the folder entries also go
//!   there when the live agent does not advertise `additionalDirectories` (the host decides). These option keys are
//!   claude-agent-sdk options the adapter passes on — 「미검」 against the pinned adapter until the live lane runs them.
// ADR-0475 decision 3
// ADR-0475 decision 29
// ADR-0475 decision 36

use engram_dashboard_agent_harness_api::{Artifacts, ChatSpec, LaunchReq, LaunchSpec};
use serde_json::{json, Map, Value};

use super::launch::NO_AUTOUPDATE_ENV;
use crate::os::Os;

/// The variable claude-agent-acp reads for the CLI it starts.
const CLI_ENV: &str = "CLAUDE_CODE_EXECUTABLE";

/// The manifest's `chat.config_options` for claude — a guest `chat-launch` answers them itself.
const CONFIG_OPTIONS: [(&str, &str); 1] = [("mode", "bypassPermissions")];

/// Fork F1: user-level settings and `~/.claude/CLAUDE.md` are not loaded in chat; the project's and the local ones are.
// ADR-0475 decision 29
const SETTING_SOURCES: [&str; 2] = ["project", "local"];

/// The oldest claude CLI that takes a session's MCP servers and settings over stdin from the pinned adapter.
const CLI_FLOOR: &str = "2.1.328";

/// The endings claude-agent-sdk 0.3.333 starts as a script under its `executable` (`endsWith`, so case counts); any other
/// path it spawns as a native binary.
const SDK_SCRIPT_ENDINGS: [&str; 5] = [".js", ".mjs", ".tsx", ".ts", ".jsx"];

/// The extra-args key claude-agent-sdk replaces with its `settings` option (it writes `--settings` itself).
const SETTINGS_FLAG: &str = "settings";

/// File names the host imports read for the shim follower — the guest has no file system of its own.
pub trait ShimReader {
    /// A UTF-8 file of at most 1 MiB (the `read-file` import).
    fn read_file(&self, path: &str) -> Result<String, String>;
    /// The names in a folder (the `list-dir` import).
    fn list_names(&self, path: &str) -> Result<Vec<String>, String>;
}

/// The claude `chat-launch`. `Err` cancels the spawn: no adapter, no CLI, a script shim whose entry cannot be found, a profile
/// extra arg that is not `--flag`, `--flag value` or `--flag=value` or that repeats a flag, a profile `--settings` beside
/// the preset settings file, or a material claude chat cannot carry.
// ADR-0475 decision 3
pub fn chat_launch(
    os: Os,
    req: &LaunchReq,
    artifacts: &Artifacts,
    fs: &dyn ShimReader,
    warn: &mut dyn FnMut(&str),
) -> Result<ChatSpec, String> {
    if let Some(field) = uncarried(artifacts) {
        return Err(format!(
            "claude chat cannot carry the launch material {field} — use terminal mode"
        ));
    }
    let adapter = req
        .adapter
        .as_ref()
        .ok_or("claude chat runs on its runtime adapter, which this launch was not given")?;
    let resolved = req
        .resolved_cli
        .as_deref()
        .ok_or_else(|| format!("{} not found on PATH", super::CLAUDE_PROGRAM))?;
    let cli = cli_for_adapter(os, resolved, fs)?;

    let mut env = req.profile_env.clone();
    for (key, value) in &artifacts.env {
        env.retain(|(k, _)| !os.env_key_eq(k, key));
        env.push((key.clone(), value.clone()));
    }
    let (key, value) = NO_AUTOUPDATE_ENV;
    if !env.iter().any(|(k, _)| os.env_key_eq(k, key)) {
        env.push((key.to_owned(), value.to_owned()));
    }
    let before = env.len();
    env.retain(|(k, _)| !os.env_key_eq(k, CLI_ENV));
    if env.len() != before {
        warn(&format!(
            "the claude profile sets {CLI_ENV} — the chat launch sets it to the agent's CLI instead"
        ));
    }
    let script = SDK_SCRIPT_ENDINGS
        .iter()
        .any(|ending| cli.ends_with(ending));
    env.push((CLI_ENV.to_owned(), cli));

    let mut options = Map::new();
    options.insert("settingSources".to_owned(), json!(SETTING_SOURCES));
    if script {
        options.insert("executable".to_owned(), json!(adapter.node));
    }
    if let Some(settings) = &artifacts.settings_file {
        options.insert("settings".to_owned(), json!(settings));
    }
    if !artifacts.skill_roots.is_empty() {
        let plugins: Vec<Value> = artifacts
            .skill_roots
            .iter()
            .map(|root| json!({ "type": "local", "path": root }))
            .collect();
        options.insert("plugins".to_owned(), Value::Array(plugins));
    }
    let extra = extra_args(&req.extra_args)?;
    if artifacts.settings_file.is_some() && extra.contains_key(SETTINGS_FLAG) {
        return Err(format!(
            "claude chat cannot take the extra argument --{SETTINGS_FLAG} beside the agent's preset settings, which would replace it — remove it or use terminal mode"
        ));
    }
    if !extra.is_empty() {
        options.insert("extraArgs".to_owned(), Value::Object(extra));
    }
    let additional_dirs_meta_json = (!artifacts.add_dirs.is_empty()).then(|| {
        json!({ "claudeCode": { "options": { "additionalDirectories": artifacts.add_dirs } } })
            .to_string()
    });
    Ok(ChatSpec {
        launch: LaunchSpec {
            program: adapter.node.clone(),
            args: vec![adapter.script.clone()],
            env,
            cwd: req.cwd.clone(),
            env_remove: Vec::new(),
        },
        session_meta_json: Some(json!({ "claudeCode": { "options": options } }).to_string()),
        config_options: CONFIG_OPTIONS
            .iter()
            .map(|(id, value)| ((*id).to_owned(), (*value).to_owned()))
            .collect(),
        additional_dirs_meta_json,
        cli_args: Vec::new(),
    })
}

/// The first material claude chat has no channel for, by its WIT `artifacts` name — claude's `materialize` writes none of
/// them, so one would come from a changed materializer. The instructions file needs none: the host sends its text.
fn uncarried(artifacts: &Artifacts) -> Option<&'static str> {
    [
        ("args", !artifacts.args.is_empty()),
        ("config-args", !artifacts.config_args.is_empty()),
        ("hook-args", !artifacts.hook_args.is_empty()),
        ("hook-config-json", artifacts.hook_config_json.is_some()),
        ("hook-trust", !artifacts.hook_trust.is_empty()),
        (
            "instructions-override",
            artifacts.instructions_override.is_some(),
        ),
    ]
    .into_iter()
    .find_map(|(field, set)| set.then_some(field))
}

/// The profile's extra args as claude-agent-sdk's `extraArgs` (a flag without its dashes → its value, `null` for a bare
/// flag): `--flag value` takes the next arg when it does not start with `-`. Anything else — a value with no flag, a
/// short flag — cannot be told apart in that map, and a repeated flag would overwrite the earlier one in it; either refuses
/// the launch, naming the position (an arg may hold a secret).
fn extra_args(args: &[String]) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let mut index = 0;
    while index < args.len() {
        let position = index + 1;
        let arg = &args[index];
        let Some(flag) = arg.strip_prefix("--").filter(|flag| !flag.is_empty()) else {
            return Err(format!(
                "claude chat takes extra arguments only as --flag, --flag value or --flag=value; extra argument #{} is not one — fix it or use terminal mode",
                index + 1
            ));
        };
        index += 1;
        let (name, value) = match flag.split_once('=') {
            Some((name, value)) => (name, Value::String(value.to_owned())),
            None => match args.get(index).filter(|next| !next.starts_with('-')) {
                Some(next) => {
                    index += 1;
                    (flag, Value::String(next.clone()))
                }
                None => (flag, Value::Null),
            },
        };
        if out.insert(name.to_owned(), value).is_some() {
            return Err(format!(
                "claude chat takes each extra flag once; extra argument #{position} repeats an earlier flag — fix it or use terminal mode"
            ));
        }
    }
    Ok(out)
}

/// The CLI the adapter can start for the resolved `path`: off Windows, or an executable, as is; on Windows an npm script
/// shim (`.cmd`, `.bat`, `.ps1`) → the package entry it launches, read from the shim and found next to it. `Err` = fork F8's
/// refusal.
// ADR-0475 decision 36
fn cli_for_adapter(os: Os, path: &str, fs: &dyn ShimReader) -> Result<String, String> {
    let lower = path.to_ascii_lowercase();
    let shim = [".cmd", ".bat", ".ps1"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    if !os.windows_paths() || !shim {
        return Ok(path.to_owned());
    }
    shim_entry(os, path, fs).ok_or_else(|| {
        format!(
            "put claude.exe (Claude Code {CLI_FLOOR} or newer) ahead of the script shim on the PATH this agent starts with — the agent's PATH variable or the system PATH (found a script shim at {path:?} whose package entry could not be found)"
        )
    })
}

/// The markers npm's shims put before a path relative to the shim's folder: `%dp0%\` (`.cmd`), `%~dp0\` (older `.cmd`)
/// and `$basedir/` (`.ps1`).
const SHIM_DIR_MARKERS: [&str; 3] = ["%dp0%\\", "%~dp0\\", "$basedir/"];

/// The last path a shim names under `node_modules` ending in `.js` or `.mjs` (a script claude-agent-sdk runs under its
/// `executable`) or `.exe`, joined to the shim's folder, when that file is listed there. The `node.exe` next to the shim,
/// also named relative to it, is not under `node_modules`.
fn shim_entry(os: Os, shim: &str, fs: &dyn ShimReader) -> Option<String> {
    let text = fs.read_file(shim).ok()?;
    let folder = parent(shim)?;
    let mut found = None;
    for marker in SHIM_DIR_MARKERS {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(marker) {
            rest = &rest[at + marker.len()..];
            let relative = rest
                .split(['"', '\'', '\r', '\n'])
                .next()
                .unwrap_or_default();
            let lower = relative.to_ascii_lowercase();
            let entry = lower.contains("node_modules")
                && (relative.ends_with(".js")
                    || relative.ends_with(".mjs")
                    || lower.ends_with(".exe"));
            if entry {
                found = Some(relative.to_owned());
            }
        }
    }
    let relative = found?.replace('/', "\\");
    let entry = os.join(folder, &relative);
    let (entry_folder, name) = entry.rsplit_once('\\')?;
    let listed = fs.list_names(entry_folder).ok()?;
    listed
        .iter()
        .any(|listed| os.same_path(listed, name))
        .then_some(entry)
}

/// The folder part of a Windows path (before its last separator).
fn parent(path: &str) -> Option<&str> {
    path.rfind(['\\', '/']).map(|at| &path[..at])
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use engram_dashboard_agent_harness_api::{
        AdapterRef, LaunchKit, LaunchMode, LaunchPlan, SessionRef,
    };

    use super::*;

    /// Files and folders the shim follower may read.
    #[derive(Default)]
    struct Files {
        texts: HashMap<String, String>,
        folders: HashMap<String, Vec<String>>,
    }

    impl ShimReader for Files {
        fn read_file(&self, path: &str) -> Result<String, String> {
            self.texts
                .get(path)
                .cloned()
                .ok_or_else(|| "no such file".to_owned())
        }
        fn list_names(&self, path: &str) -> Result<Vec<String>, String> {
            self.folders
                .get(path)
                .cloned()
                .ok_or_else(|| "no such folder".to_owned())
        }
    }

    fn req(resolved_cli: Option<&str>, extra_args: &[&str]) -> LaunchReq {
        LaunchReq {
            agent_id: "a1".to_owned(),
            epoch: 1,
            mode: LaunchMode::Chat,
            cwd: r"C:\work".to_owned(),
            session: SessionRef::Fresh,
            profile_env: vec![("PATH".to_owned(), r"C:\bin".to_owned())],
            extra_args: extra_args.iter().map(|a| (*a).to_owned()).collect(),
            user_cli_path: None,
            kit: LaunchKit {
                plan: LaunchPlan {
                    instructions: Vec::new(),
                    skills: Vec::new(),
                    raw_settings: Vec::new(),
                    hooks: Vec::new(),
                    include_priming: false,
                    notices: Vec::new(),
                    real: false,
                    folders: Vec::new(),
                    extra_skill_roots: Vec::new(),
                },
                volatile_dir: None,
                instructions_file: None,
                instructions_text: None,
                skills: Vec::new(),
                instructions_hash: None,
                last_applied_instructions_hash: None,
            },
            mail: None,
            adapter: Some(AdapterRef {
                node: r"C:\rt\node.exe".to_owned(),
                script: r"C:\rt\claude-agent-acp\dist\index.js".to_owned(),
            }),
            resolved_cli: resolved_cli.map(str::to_owned),
        }
    }

    fn launch(req: &LaunchReq, artifacts: &Artifacts) -> Result<ChatSpec, String> {
        chat_launch(Os::Windows, req, artifacts, &Files::default(), &mut |_| {})
    }

    fn env_of<'a>(spec: &'a ChatSpec, key: &str) -> Option<&'a str> {
        spec.launch
            .env
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn meta(text: &Option<String>) -> Value {
        serde_json::from_str(text.as_deref().expect("a _meta")).unwrap()
    }

    /// The adapter's Node runs its script; the resolved executable is the CLI; the manifest's mode is answered here.
    #[test]
    fn the_adapter_runs_the_resolved_executable_in_project_and_local_settings() {
        let spec = launch(
            &req(Some(r"C:\tools\claude.exe"), &[]),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(spec.launch.program, r"C:\rt\node.exe");
        assert_eq!(spec.launch.args, [r"C:\rt\claude-agent-acp\dist\index.js"]);
        assert_eq!(env_of(&spec, CLI_ENV), Some(r"C:\tools\claude.exe"));
        assert_eq!(env_of(&spec, "DISABLE_AUTOUPDATER"), Some("1"));
        assert_eq!(env_of(&spec, "PATH"), Some(r"C:\bin"));
        assert_eq!(
            meta(&spec.session_meta_json),
            json!({ "claudeCode": { "options": { "settingSources": ["project", "local"] } } })
        );
        assert_eq!(
            spec.config_options,
            [("mode".to_owned(), "bypassPermissions".to_owned())]
        );
        assert_eq!(spec.additional_dirs_meta_json, None);
        assert!(spec.cli_args.is_empty());
    }

    /// No CLI found: the start fails with the manifest default's words; no adapter: refused.
    #[test]
    fn a_missing_cli_or_adapter_refuses_the_launch() {
        assert_eq!(
            launch(&req(None, &[]), &Artifacts::default()).unwrap_err(),
            "claude not found on PATH"
        );
        let mut no_adapter = req(Some(r"C:\tools\claude.exe"), &[]);
        no_adapter.adapter = None;
        assert!(launch(&no_adapter, &Artifacts::default()).is_err());
    }

    /// ADR-0475 decision 3: the settings file, the skill plugin folder and the folder entries reach the adapter; the materials' env
    ///   wins over the profile's.
    #[test]
    fn the_materials_reach_the_session_meta_and_the_child_env() {
        let artifacts = Artifacts {
            real: true,
            settings_file: Some(r"C:\run\settings.json".to_owned()),
            skill_roots: vec![r"C:\run\engram".to_owned()],
            add_dirs: vec![r"D:\rules".to_owned()],
            env: vec![("PATH".to_owned(), r"C:\other".to_owned())],
            instructions_file: Some(r"C:\data\merged.md".to_owned()),
            instructions_text: Some("be brief".to_owned()),
            ..Artifacts::default()
        };
        let spec = launch(&req(Some(r"C:\tools\claude.exe"), &[]), &artifacts).unwrap();
        assert_eq!(
            meta(&spec.session_meta_json)["claudeCode"]["options"],
            json!({
                "settingSources": ["project", "local"],
                "settings": r"C:\run\settings.json",
                "plugins": [{ "type": "local", "path": r"C:\run\engram" }],
            })
        );
        assert_eq!(
            meta(&spec.additional_dirs_meta_json),
            json!({ "claudeCode": { "options": { "additionalDirectories": [r"D:\rules"] } } })
        );
        assert_eq!(env_of(&spec, "PATH"), Some(r"C:\other"));
    }

    /// A material with no channel in claude chat refuses the launch, naming it.
    #[test]
    fn a_material_claude_chat_cannot_carry_refuses_the_launch_by_name() {
        for (field, artifacts) in [
            (
                "args",
                Artifacts {
                    args: vec!["x".to_owned()],
                    ..Artifacts::default()
                },
            ),
            (
                "config-args",
                Artifacts {
                    config_args: vec!["-c".to_owned()],
                    ..Artifacts::default()
                },
            ),
            (
                "hook-config-json",
                Artifacts {
                    hook_config_json: Some("{}".to_owned()),
                    ..Artifacts::default()
                },
            ),
            (
                "instructions-override",
                Artifacts {
                    instructions_override: Some("x".to_owned()),
                    ..Artifacts::default()
                },
            ),
        ] {
            let refused = launch(&req(Some(r"C:\tools\claude.exe"), &[]), &artifacts).unwrap_err();
            assert!(refused.contains(field), "{field}: {refused}");
        }
    }

    /// The profile's extra args become a flag → value map; a value with no flag refuses the start, naming its position only.
    #[test]
    fn extra_args_become_a_flag_map_and_an_unparsable_one_refuses() {
        let spec = launch(
            &req(
                Some(r"C:\tools\claude.exe"),
                &["--model", "opus", "--verbose", "--effort=high", "--debug"],
            ),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(
            meta(&spec.session_meta_json)["claudeCode"]["options"]["extraArgs"],
            json!({ "model": "opus", "verbose": null, "effort": "high", "debug": null })
        );
        for bad in [&["secret-value"][..], &["-m", "x"][..], &["--"][..]] {
            let refused = launch(
                &req(Some(r"C:\tools\claude.exe"), bad),
                &Artifacts::default(),
            )
            .unwrap_err();
            assert!(refused.contains("extra argument #1"), "{refused}");
            assert!(!refused.contains("secret-value"), "{refused}");
        }
    }

    /// A repeated flag would overwrite the earlier one in the map: refused, naming the repeat's position, never a value.
    #[test]
    fn a_repeated_extra_flag_refuses_naming_its_position() {
        for (args, position) in [
            (
                &["--add-dir", "secret-a", "--add-dir", "secret-b"][..],
                "#3",
            ),
            (&["--verbose", "--debug", "--verbose"][..], "#3"),
            (&["--model=secret-a", "--model", "secret-b"][..], "#2"),
        ] {
            let refused = launch(
                &req(Some(r"C:\tools\claude.exe"), args),
                &Artifacts::default(),
            )
            .unwrap_err();
            assert!(
                refused.contains(&format!("extra argument {position} repeats")),
                "{refused}"
            );
            assert!(!refused.contains("secret"), "{refused}");
        }
    }

    /// claude-agent-sdk replaces an extra `--settings` with its `settings` option, the preset file: the pair is refused, naming
    ///   the flag; without a preset file the flag passes.
    #[test]
    fn a_profile_settings_flag_beside_the_preset_settings_file_refuses() {
        let preset = Artifacts {
            real: true,
            settings_file: Some(r"C:\run\settings.json".to_owned()),
            ..Artifacts::default()
        };
        for args in [
            &["--settings", "secret.json"][..],
            &["--settings=secret.json"][..],
        ] {
            let refused = launch(&req(Some(r"C:\tools\claude.exe"), args), &preset).unwrap_err();
            assert!(refused.contains("--settings"), "{refused}");
            assert!(!refused.contains("secret"), "{refused}");
        }
        let spec = launch(
            &req(Some(r"C:\tools\claude.exe"), &["--settings", "mine.json"]),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(
            meta(&spec.session_meta_json)["claudeCode"]["options"]["extraArgs"],
            json!({ "settings": "mine.json" })
        );
    }

    /// A profile value of the CLI variable is replaced, and the launch says so.
    #[test]
    fn the_profile_cli_variable_is_replaced_and_warned() {
        let mut r = req(Some(r"C:\tools\claude.exe"), &[]);
        r.profile_env
            .push((CLI_ENV.to_owned(), r"C:\elsewhere\claude.exe".to_owned()));
        let mut warned = Vec::new();
        let spec = chat_launch(
            Os::Windows,
            &r,
            &Artifacts::default(),
            &Files::default(),
            &mut |m| warned.push(m.to_owned()),
        )
        .unwrap();
        assert_eq!(env_of(&spec, CLI_ENV), Some(r"C:\tools\claude.exe"));
        assert_eq!(
            spec.launch.env.iter().filter(|(k, _)| k == CLI_ENV).count(),
            1
        );
        assert_eq!(warned.len(), 1, "{warned:?}");
    }

    /// The npm `.cmd` shim as npm writes it: `node.exe` next to the shim is not the entry; the package script is.
    const CMD_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n";

    /// The `.ps1` shim npm writes beside it.
    const PS1_SHIM: &str = "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n$exe=\"\"\nif (Test-Path \"$basedir/node$exe\") {\n  & \"$basedir/node$exe\"  \"$basedir/node_modules/@anthropic-ai/claude-code/cli.js\" $args\n}\n";

    fn npm_files(shim: &str, text: &str, listed: bool) -> Files {
        let mut files = Files::default();
        files.texts.insert(shim.to_owned(), text.to_owned());
        if listed {
            files.folders.insert(
                r"C:\npm\node_modules\@anthropic-ai\claude-code".to_owned(),
                vec!["CLI.js".to_owned(), "package.json".to_owned()],
            );
        }
        files
    }

    /// Fork F8: a script shim is followed to the package entry the shim names, found next to it; the SDK runs that script
    ///   under the adapter's Node (`executable`), not a `node` from `PATH`.
    // ADR-0475 decision 36
    #[test]
    fn a_script_shim_is_followed_to_its_package_entry() {
        for (shim, text) in [
            (r"C:\npm\claude.cmd", CMD_SHIM),
            (r"C:\npm\claude.ps1", PS1_SHIM),
        ] {
            let spec = chat_launch(
                Os::Windows,
                &req(Some(shim), &[]),
                &Artifacts::default(),
                &npm_files(shim, text, true),
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(
                env_of(&spec, CLI_ENV),
                Some(r"C:\npm\node_modules\@anthropic-ai\claude-code\cli.js"),
                "{shim}"
            );
            assert_eq!(
                meta(&spec.session_meta_json)["claudeCode"]["options"]["executable"],
                json!(r"C:\rt\node.exe"),
                "{shim}"
            );
        }
    }

    /// Fork F8: a shim whose entry is not listed, or that cannot be read, refuses with the guidance and the shim's path.
    // ADR-0475 decision 36
    #[test]
    fn a_shim_whose_entry_cannot_be_found_refuses_with_the_guidance() {
        let shim = r"C:\npm\claude.cmd";
        // A `.cjs` entry: the SDK would spawn it as a native binary.
        let mut cjs = npm_files(shim, &CMD_SHIM.replace("cli.js", "cli.cjs"), true);
        cjs.folders.insert(
            r"C:\npm\node_modules\@anthropic-ai\claude-code".to_owned(),
            vec!["cli.cjs".to_owned()],
        );
        for files in [
            npm_files(shim, CMD_SHIM, false),
            Files::default(),
            npm_files(shim, "@echo off", true),
            cjs,
        ] {
            let refused = chat_launch(
                Os::Windows,
                &req(Some(shim), &[]),
                &Artifacts::default(),
                &files,
                &mut |_| {},
            )
            .unwrap_err();
            assert!(
                refused.starts_with("put claude.exe (Claude Code 2.1.328 or newer) ahead of the script shim on the PATH"),
                "{refused}"
            );
            assert!(refused.contains(r"C:\\npm\\claude.cmd"), "{refused}");
        }
        // Off Windows the adapter starts any path itself (a script runs by its shebang).
        let spec = chat_launch(
            Os::Linux,
            &req(Some("/usr/local/bin/claude.cmd"), &[]),
            &Artifacts::default(),
            &Files::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(env_of(&spec, CLI_ENV), Some("/usr/local/bin/claude.cmd"));
    }
}
