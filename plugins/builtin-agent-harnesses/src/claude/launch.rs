//! claude launch: [`materialize`] turns a real launch kit into the writes and artifacts the launch carries (both modes; chat
//! takes them in `chat.rs`), and [`terminal_launch`] builds the terminal command line from them — ports of the agent crate's
//! `backend/claude/launch.rs` and the terminal branch of `ClaudeBackend::build_spec`.
//!
//! Launch-folder layout (every write is an `fs-op` relative to the launch folder; the host performs it confined there):
//! - `settings.json` = the raw claude settings merged in attach order, then one `{"hooks": …}` layer per hook component
//!   in plan order (its placeholder rewritten) → one `--settings`;
//! - `engram/skills/<name>` = a directory link to each skill folder → `--plugin-dir <launch folder>/engram`, under which
//!   claude names the skill `engram:<name>`.
// ADR-0316
// ADR-0328
// ADR-0334
// ADR-0341
// ADR-0420

use engram_dashboard_agent_harness_api::{
    Artifacts, FsOp, LaunchMode, LaunchReq, LaunchSpec, LinkDirOp, Materialized, SessionRef,
    ToolGrant, WriteFileOp,
};
use serde_json::{json, Map, Value};

use super::settings::merge;
use super::CLAUDE_PROGRAM;
use crate::hooks;
use crate::os::{path_is_cli_safe, Os};

const SETTINGS_FILE: &str = "settings.json";
/// The launch-folder child that claude takes as its plugin folder, and the folder of skill links inside it (agent
/// `launch.rs` `SKILL_LINKS_PARENT` · `SKILL_LINKS_DIR`).
const SKILL_LINKS_PARENT: &str = "engram";
const SKILL_LINKS_DIR: &str = "skills";

/// Without it claude loads no `CLAUDE.md` or rules from an `--add-dir` folder, silently.
// ADR-0341
const ADDED_DIRS_CLAUDE_MD_ENV: (&str, &str) =
    ("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "1");

/// env carried by every claude we launch — turns off only the background auto-update: the host ends claude forcibly
/// (Job Object terminate), and being cut off mid-update broke the shared installation.
pub(super) const NO_AUTOUPDATE_ENV: (&str, &str) = ("DISABLE_AUTOUPDATER", "1");

/// The claude `materialize`.
///
/// A kit that is not real → no writes, default artifacts. A real kit → `real` + the instructions file as prepared + the
/// plugin folder (only with ≥ 1 skill) + the merged settings file (only with ≥ 1 raw setting or hook component — the
/// raw settings in attach order, then each hook's `{"hooks": <rewritten definition>}` in plan order, by the ADR-0328
/// merge) + the folder entries in plan order + the folder env pair (only with ≥ 1 folder entry) + in chat, the merged
/// instructions text (only when non-blank) and whether it differs from what the conversation last received. The writes
/// come settings file first, then the links.
///
/// `Err` (no writes) when a hook's placeholder rewrite refuses its folder path, when the kit needs the launch folder
/// and has none, in chat when the host passed no text for the instructions file, when two skills land on the same link name, or when a path the command line carries (instructions
/// file · settings file · plugin folder · folder entry) fails [`path_is_cli_safe`]. A link name the host's launch-folder
/// confinement refuses (an empty skill name) is the host's refusal, not this one.
pub fn materialize(os: Os, req: &LaunchReq) -> Result<Materialized, String> {
    let kit = &req.kit;
    let plan = &kit.plan;
    if !plan.real {
        return Ok(Materialized {
            ops: Vec::new(),
            artifacts: Artifacts::default(),
        });
    }
    let mut hook_layers = Vec::with_capacity(plan.hooks.len());
    for hook in &plan.hooks {
        let definition: Map<String, Value> =
            serde_json::from_str(&hook.definition_json).map_err(|e| {
                format!(
                    "the claude hook component {:?} is not a JSON object: {e}",
                    hook.path
                )
            })?;
        let rewritten =
            hooks::rewrite(os, &hook.path, &hook.dir, &definition).map_err(|refused| {
                format!(
                    "the claude hook component {:?} cannot be carried ({}): {}",
                    hook.path, refused.code, refused.args
                )
            })?;
        hook_layers.push(json!({ "hooks": rewritten }));
    }
    let volatile = || {
        kit.volatile_dir.as_deref().ok_or_else(|| {
            "real claude launch materials need a volatile folder, and the kit has none".to_string()
        })
    };
    let settings = if plan.raw_settings.is_empty() && hook_layers.is_empty() {
        None
    } else {
        let mut raw_values = Vec::with_capacity(plan.raw_settings.len());
        for raw in &plan.raw_settings {
            let value: Value = serde_json::from_str(&raw.value_json).map_err(|e| {
                format!(
                    "the claude raw setting from {:?} is not JSON: {e}",
                    raw.source
                )
            })?;
            raw_values.push(value);
        }
        let layers: Vec<&Value> = raw_values.iter().chain(&hook_layers).collect();
        Some((os.join(volatile()?, SETTINGS_FILE), merge(&layers)))
    };
    let plugin_dir = if kit.skills.is_empty() {
        None
    } else {
        Some(os.join(volatile()?, SKILL_LINKS_PARENT))
    };
    let links = match &plugin_dir {
        Some(dir) => skill_links(os, dir, &kit.skills)?,
        None => Vec::new(),
    };
    let mut argv_paths = kit
        .instructions_file
        .iter()
        .chain(settings.as_ref().map(|(path, _)| path))
        .chain(&plugin_dir)
        .chain(&plan.folders);
    if let Some(path) = argv_paths.find(|path| !path_is_cli_safe(path)) {
        return Err(format!(
            "a claude launch path holds a character cmd.exe interprets (% & ^ | < >) or is not UTF-8: {path:?}"
        ));
    }

    let mut ops = Vec::with_capacity(1 + links.len());
    if let Some((_, value)) = &settings {
        ops.push(FsOp::WriteFile(WriteFileOp {
            path: SETTINGS_FILE.to_owned(),
            contents: format!("{value:#}"),
        }));
    }
    for link in links {
        ops.push(FsOp::LinkDir(LinkDirOp {
            link: link.relative,
            target: link.target.to_owned(),
        }));
    }
    let env = if plan.folders.is_empty() {
        Vec::new()
    } else {
        let (key, value) = ADDED_DIRS_CLAUDE_MD_ENV;
        vec![(key.to_owned(), value.to_owned())]
    };
    // ADR-0475 decision 3: in chat the host sends the merged instructions as the system prompt, so the text travels; the
    //   file the host could not hand over as text is a failed launch, as in codex chat.
    let (instructions_text, instructions_changed) = match req.mode {
        LaunchMode::Terminal => (None, false),
        LaunchMode::Chat => {
            let text = match &kit.instructions_file {
                Some(path) => kit.instructions_text.as_deref().ok_or_else(|| {
                    format!(
                        "could not read the merged claude instructions {path:?}: the host passed no text for this file"
                    )
                })?,
                None => "",
            };
            let text = Some(text.to_owned()).filter(|text| !text.trim().is_empty());
            let changed = text.is_some()
                && kit.instructions_hash.is_some()
                && kit.instructions_hash != kit.last_applied_instructions_hash;
            (text, changed)
        }
    };
    Ok(Materialized {
        ops,
        artifacts: Artifacts {
            real: true,
            args: Vec::new(),
            instructions_file: kit.instructions_file.clone(),
            skill_roots: plugin_dir.into_iter().collect(),
            settings_file: settings.map(|(path, _)| path),
            add_dirs: plan.folders.clone(),
            env,
            config_args: Vec::new(),
            hook_args: Vec::new(),
            hook_config_json: None,
            hook_trust: Vec::new(),
            instructions_override: None,
            instructions_text,
            instructions_changed,
        },
    })
}

/// One skill link: its path relative to the launch folder (the `fs-op`), its absolute path (for the collision check and
/// the refusal text) and the skill folder it points at.
struct SkillLink<'a> {
    relative: String,
    absolute: String,
    target: &'a str,
}

/// `<plugin_dir>/skills/<name>` for each skill, `<name>` = the skill name with every char outside `[A-Za-z0-9_-]`
/// replaced by `-` — claude derives a plugin skill's name from its folder name by that rule, and the name then holds no
/// separator, `:`, `.` or space. Two skills on the same link (as the OS compares paths) → `Err`; the launch check
/// normally blocks such a conflict earlier.
// ADR-0316
fn skill_links<'a>(
    os: Os,
    plugin_dir: &str,
    skills: &'a [engram_dashboard_agent_harness_api::SkillRef],
) -> Result<Vec<SkillLink<'a>>, String> {
    let links_dir = os.join(plugin_dir, SKILL_LINKS_DIR);
    let mut links: Vec<SkillLink<'a>> = Vec::with_capacity(skills.len());
    for skill in skills {
        let name: String = skill
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let absolute = os.join(&links_dir, &name);
        if let Some(taken) = links
            .iter()
            .find(|other| os.same_path(&other.absolute, &absolute))
        {
            return Err(format!(
                "the claude skill {:?} lands on the plugin folder another skill already took: {:?}",
                skill.name, taken.absolute
            ));
        }
        links.push(SkillLink {
            relative: format!("{SKILL_LINKS_PARENT}/{SKILL_LINKS_DIR}/{name}"),
            absolute,
            target: &skill.dir,
        });
    }
    Ok(links)
}

/// The claude `terminal-launch`: the program and args of an interactive claude, its env and working folder.
///
/// Arg order is load-bearing:
/// - the folder entries first — `--add-dir` is variadic, and the always-present `--permission-mode` right after the
///   group ends it, so no later bare value joins it (ADR-0341);
/// - `--permission-mode bypassPermissions` on every launch: the spawned claude is a headless worker with no approver
///   (ADR-0097);
/// - the agent's pass-through args before `--disallowedTools` and `--allowedTools`, both variadic — a bare pass-through
///   value after them would be read as one more tool, granting it (ADR-0094); `--allowedTools` goes last.
///
/// The env is the profile env, then the launch-material env (it overrides a profile value for the same key — ADR-0341),
/// then `DISABLE_AUTOUPDATER` unless the profile set it. The host adds the control-channel variables and the engram CLI
/// folder on PATH. No arg holds the bearer token, so nothing here waits for placeholder substitution.
///
/// claude claims no command-line budget: the host's console-wrapping refusal (`launch-spec`) is the only line check.
// ADR-0086
// ADR-0092
// ADR-0094
// ADR-0097
// ADR-0106
// ADR-0316
// ADR-0341
// ADR-0370
pub fn terminal_launch(
    os: Os,
    req: &LaunchReq,
    artifacts: &Artifacts,
) -> Result<LaunchSpec, String> {
    let mut args = Vec::with_capacity(8 + req.extra_args.len());
    for dir in &artifacts.add_dirs {
        args.push("--add-dir".to_owned());
        args.push(dir.clone());
    }
    args.push("--permission-mode".to_owned());
    args.push("bypassPermissions".to_owned());
    let mut env = req.profile_env.clone();
    for (key, value) in &artifacts.env {
        env.retain(|(k, _)| !os.env_key_eq(k, key));
        env.push((key.clone(), value.clone()));
    }
    let (key, value) = NO_AUTOUPDATE_ENV;
    if !env.iter().any(|(k, _)| os.env_key_eq(k, key)) {
        env.push((key.to_owned(), value.to_owned()));
    }
    // ADR-0481 decision 3: claude is handed only a UUID, in its canonical form — the argv reaches cmd.exe unescaped, and a
    //   stored id that is not one (a hand edit, an ACP chat id) could carry `% & ^ | < >`.
    let session = match &req.session {
        SessionRef::Fresh => None,
        SessionRef::Assigned(sid) => Some(("--session-id", sid)),
        SessionRef::Resume(sid) => Some(("--resume", sid)),
    };
    if let Some((flag, sid)) = session {
        let sid = canonical_uuid(sid).ok_or_else(|| {
            "the stored claude session id is not a UUID — not launching the process".to_owned()
        })?;
        args.push(flag.to_owned());
        args.push(sid);
    }
    if let Some(config) = req
        .mail
        .as_ref()
        .and_then(|mail| mail.mcp_config_file.as_ref())
    {
        args.push("--mcp-config".to_owned());
        args.push(config.clone());
    }
    // ADR-0316: real materials load the merged instructions and turn the system-prompt snapshot off, so a resumed
    //   session also gets the current text. ADR-0370: without real materials nothing is loaded.
    if artifacts.real {
        if let Some(instructions) = &artifacts.instructions_file {
            args.push("--append-system-prompt-file".to_owned());
            args.push(instructions.clone());
        }
        args.push("--system-prompt-snapshot".to_owned());
        args.push("off".to_owned());
        for root in &artifacts.skill_roots {
            args.push("--plugin-dir".to_owned());
            args.push(root.clone());
        }
        // A file path, not inline JSON: the Windows console wrapping breaks a `{"…":[…]}` argument (ADR-0109).
        if let Some(settings) = &artifacts.settings_file {
            args.push("--settings".to_owned());
            args.push(settings.clone());
        }
    }
    args.extend(req.extra_args.iter().cloned());
    if let Some(mail) = &req.mail {
        // ADR-0106: the built-in SendMessage is blocked only where the control channel primes messaging.
        args.push("--disallowedTools".to_owned());
        args.push("SendMessage".to_owned());
        let patterns = allowed_tools(&mail.grants);
        if !patterns.is_empty() {
            args.push("--allowedTools".to_owned());
            args.extend(patterns);
        }
    }
    Ok(LaunchSpec {
        program: req
            .user_cli_path
            .clone()
            .unwrap_or_else(|| CLAUDE_PROGRAM.to_owned()),
        args,
        env,
        cwd: req.cwd.clone(),
        env_remove: Vec::new(),
    })
}

/// `sid` as a lowercase hyphenated UUID when the native path reads it as one (`Uuid::parse_str`: 32 hex digits, or the
/// hyphenated form bare, in braces or after `urn:uuid:`), else `None`.
fn canonical_uuid(sid: &str) -> Option<String> {
    uuid::Uuid::parse_str(sid)
        .ok()
        .map(|id| id.hyphenated().to_string())
}

/// The `--allowedTools` patterns of the launch's grants, each its own arg (a pattern with spaces stays one arg). A CLI
/// grant gives two — the Bash and the PowerShell shape of the same entry (claude on Windows also exposes a PowerShell
/// tool), Bash first.
// ADR-0094
// ADR-0098
fn allowed_tools(grants: &[ToolGrant]) -> Vec<String> {
    let mut out = Vec::with_capacity(grants.len());
    for grant in grants {
        match grant {
            ToolGrant::Mcp(tool) => out.push(format!("mcp__{}__{}", tool.server, tool.tool)),
            ToolGrant::Cli(exe) => {
                out.push(format!("Bash({exe}:*)"));
                out.push(format!("PowerShell({exe}:*)"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::{LaunchKit, LaunchMode, LaunchPlan};

    use super::*;

    /// A terminal launch with no materials, no mail and no profile env.
    fn bare_req(session: SessionRef, user_cli_path: Option<&str>) -> LaunchReq {
        LaunchReq {
            agent_id: "a1".to_owned(),
            epoch: 1,
            mode: LaunchMode::Terminal,
            cwd: r"C:\work".to_owned(),
            session,
            profile_env: Vec::new(),
            extra_args: Vec::new(),
            user_cli_path: user_cli_path.map(str::to_owned),
            adapter: None,
            resolved_cli: None,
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
        }
    }

    fn launch(req: &LaunchReq) -> LaunchSpec {
        terminal_launch(Os::Windows, req, &Artifacts::default()).expect("a launch spec")
    }

    /// The profile's CLI path is the program as the WIT `launch-req` says; without one it is the manifest's `cli`.
    #[test]
    fn the_profile_cli_path_is_the_program() {
        let path = r"D:\tools\claude.cmd";
        assert_eq!(
            launch(&bare_req(SessionRef::Fresh, Some(path))).program,
            path
        );
        assert_eq!(
            launch(&bare_req(SessionRef::Fresh, None)).program,
            CLAUDE_PROGRAM
        );
    }

    const SID: &str = "4b1e0c2a-1111-4222-8333-444455556666";

    /// A fresh session carries no session arg; an assigned one `--session-id`, a resumed one `--resume`.
    #[test]
    fn only_an_assigned_or_resumed_session_carries_a_session_arg() {
        assert_eq!(
            launch(&bare_req(SessionRef::Fresh, None)).args,
            ["--permission-mode", "bypassPermissions"]
        );
        assert_eq!(
            launch(&bare_req(SessionRef::Assigned(SID.to_owned()), None)).args,
            [
                "--permission-mode",
                "bypassPermissions",
                "--session-id",
                SID
            ]
        );
        assert_eq!(
            launch(&bare_req(SessionRef::Resume(SID.to_owned()), None)).args,
            ["--permission-mode", "bypassPermissions", "--resume", SID]
        );
    }

    /// ADR-0475 decision 3: a chat launch's materials carry the merged instructions' text (non-blank only) and whether it
    ///   differs from what the conversation last received; an instructions file the host passed no text for refuses the
    ///   launch. A terminal launch carries neither — its command line loads the file.
    #[test]
    fn chat_materials_carry_the_instructions_text_and_whether_it_changed() {
        let req = |mode: LaunchMode, text: Option<&str>, hash: Option<&str>, last: Option<&str>| {
            let mut req = bare_req(SessionRef::Fresh, None);
            req.mode = mode;
            req.kit.plan.real = true;
            req.kit.instructions_file = Some(r"C:\data\merged.md".to_owned());
            req.kit.instructions_text = text.map(str::to_owned);
            req.kit.instructions_hash = hash.map(str::to_owned);
            req.kit.last_applied_instructions_hash = last.map(str::to_owned);
            req
        };
        let carried = |req: LaunchReq| {
            let artifacts = materialize(Os::Windows, &req).expect("materials").artifacts;
            (artifacts.instructions_text, artifacts.instructions_changed)
        };
        let brief = Some("be brief".to_owned());
        assert_eq!(
            carried(req(
                LaunchMode::Chat,
                Some("be brief"),
                Some("h2"),
                Some("h1")
            )),
            (brief.clone(), true)
        );
        assert_eq!(
            carried(req(
                LaunchMode::Chat,
                Some("be brief"),
                Some("h1"),
                Some("h1")
            )),
            (brief.clone(), false)
        );
        assert_eq!(
            carried(req(LaunchMode::Chat, Some("be brief"), None, Some("h1"))),
            (brief, false),
            "no hash, no change to report"
        );
        assert_eq!(
            carried(req(LaunchMode::Chat, Some(" \n "), Some("h2"), Some("h1"))),
            (None, false)
        );
        assert_eq!(
            carried(req(
                LaunchMode::Terminal,
                Some("be brief"),
                Some("h2"),
                Some("h1")
            )),
            (None, false)
        );
        let refused = materialize(Os::Windows, &req(LaunchMode::Chat, None, Some("h2"), None))
            .map(|_| ())
            .unwrap_err();
        assert!(refused.contains("the host passed no text"), "{refused}");
    }

    /// ADR-0481 decision 3: the argv takes only a UUID, written in its canonical form; any other stored id fails the launch
    ///   with a reason that does not repeat it.
    #[test]
    fn the_session_arg_is_a_canonical_uuid_and_any_other_id_fails_the_launch() {
        for spelling in [
            "4B1E0C2A-1111-4222-8333-444455556666",
            "4b1e0c2a111142228333444455556666",
            "{4b1e0c2a-1111-4222-8333-444455556666}",
            "urn:uuid:4b1e0c2a-1111-4222-8333-444455556666",
            "urn:uuid:4B1E0C2A-1111-4222-8333-444455556666",
        ] {
            let args = launch(&bare_req(SessionRef::Resume(spelling.to_owned()), None)).args;
            assert_eq!(args[2..], ["--resume", SID], "{spelling}");
        }
        for odd in [
            "sess/opaque:1",
            "%TEMP%&calc",
            "4b1e0c2a-1111-4222-8333-44445555666",
            "4b1e0c2a-11114-222-8333-444455556666",
            "4b1e0c2a-1111-4222-8333-44445555666g",
            "",
            // Spellings `Uuid::parse_str` refuses: braces and the URN prefix take only the hyphenated form, and the braces
            //   both.
            "{4b1e0c2a111142228333444455556666}",
            "urn:uuid:4b1e0c2a111142228333444455556666",
            "{4b1e0c2a-1111-4222-8333-444455556666",
            "4b1e0c2a-1111-4222-8333-444455556666}",
            " 4b1e0c2a-1111-4222-8333-444455556666",
        ] {
            for session in [
                SessionRef::Assigned(odd.to_owned()),
                SessionRef::Resume(odd.to_owned()),
            ] {
                let refused =
                    terminal_launch(Os::Windows, &bare_req(session, None), &Artifacts::default())
                        .unwrap_err();
                assert!(refused.contains("not a UUID"), "{odd}: {refused}");
                assert!(odd.is_empty() || !refused.contains(odd), "{odd}: {refused}");
            }
        }
    }
}
