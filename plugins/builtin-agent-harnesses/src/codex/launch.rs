//! codex launch: [`materialize`] turns a real launch kit into what the launch carries, and [`terminal_launch`]
//! builds the terminal command line — ports of the agent crate's `backend/codex/launch.rs` and the terminal branch of
//! `CodexBackend::build_spec`.
//!
//! - Both modes: the preset `-c` lines through the hook assembly ([`cmdline::assembled`] — the same call the check
//!   makes): the raw settings minus their hooks lines, and the hook output the plan's hook components and the raw hooks
//!   lines give, with a trust entry per handler written.
//! - Terminal: the hook lines and the priming value built from the merged instructions (which hold only the built-in
//!   priming in this mode). Nothing is written; skills, extra skill roots and folder entries are not loaded.
//! - JSON (chat): the thread config's `hooks` object, the merged instructions text, whether it differs from what the
//!   conversation last received, and the extra skill roots — `engram/skills/<name>` in the launch folder is a
//!   directory link to each skill folder, passed as one root, followed by the plan's extra roots.
//!
//! Every refusal is `Err` (a failed spawn) and comes before any write: real materials have no warn-and-launch path.
// ADR-0334
// ADR-0337
// ADR-0341
// ADR-0351
// ADR-0353
// ADR-0420

use engram_dashboard_agent_harness_api::{
    Artifacts, ConfigOrigin, FsOp, HookTrust, LaunchKit, LaunchMode, LaunchReq, LaunchSpec,
    LinkDirOp, Materialized, SessionRef,
};
use serde_json::Value;

use super::cmdline::{self, Line};
use super::hook_assembly::{HookAssembly, Subject, TrustEntry};
use super::settings::accepts_skill_name;
use super::{
    mcp_attachment, originator_marker, passthrough_overrides_key, resume_argument, McpAttachment,
    APPROVAL_FLAG, APPROVAL_ON_REQUEST, CD_FLAG, CODEX_PROGRAM, CONFIG_OVERRIDE_FLAG,
    DEVELOPER_INSTRUCTIONS_KEY, MCP_SERVER_NAME, MCP_SERVER_OVERRIDE_PREFIX, ORIGINATOR_ENV,
    RESUME_SUBCOMMAND, SANDBOX_FLAG, SANDBOX_WORKSPACE_WRITE,
};
use crate::os::Os;

/// The launch-folder child that holds the skill links, and the folder of links inside it (agent `launch.rs`
/// `SKILL_LINKS_PARENT` · `SKILL_LINKS_DIR`).
const SKILL_LINKS_PARENT: &str = "engram";
const SKILL_LINKS_DIR: &str = "skills";

/// The codex `materialize`.
///
/// A kit that is not real → no writes, default artifacts. A real kit → `real` + from the hook assembly (both modes)
/// `config_args` (the raw lines minus their hooks lines) and `hook_trust` +, by mode:
/// - terminal: `hook_args` (empty when nothing is written) and `instructions_override` (only with non-blank
///   instructions);
/// - chat (JSON): `hook_config_json` (`None` when nothing is written), `instructions_text` (only when non-blank),
///   `instructions_changed`, and `skill_roots` = the link root (only with ≥ 1 skill, then one link per skill) followed
///   by the plan's extra skill roots.
///
/// `Err`, nothing written: a raw setting `-c` refusal; an instructions file the host passed no text for; a hook
/// assembly refusal; terminal — a plan with instruction sources, a working folder
/// [`cmdline::cwd_reaches_codex_unchanged`] refuses (it goes on the line as `--cd`), a priming the line cannot carry;
/// JSON — a skill root that is not absolute, skills without a launch folder, a skill name codex JSON refuses, two skills
/// on one link; both — a command line over the budget.
/// A raw `hooks.state` entry naming a session-flags hook is dropped by the assembly and reported to `warn` (no
/// silent overwriting, ADR-0216) — once per launch, not in the assembly the check calls up to three times.
pub fn materialize(
    os: Os,
    req: &LaunchReq,
    warn: &mut dyn FnMut(&str),
) -> Result<Materialized, String> {
    let kit = &req.kit;
    if !kit.plan.real {
        return Ok(Materialized {
            ops: Vec::new(),
            artifacts: Artifacts::default(),
        });
    }
    let config = preset_config_args(kit)?;
    let text = instructions_text(kit)?;
    match req.mode {
        LaunchMode::Terminal => terminal(os, req, config, text, warn),
        LaunchMode::Chat => json(os, req, config, text, warn),
    }
}

/// The `-c` arguments of every raw setting, in plan order, with the origin of each argument at the same index.
// ADR-0420
struct PresetConfig {
    args: Vec<String>,
    origins: Vec<ConfigOrigin>,
}

fn preset_config_args(kit: &LaunchKit) -> Result<PresetConfig, String> {
    let mut config = PresetConfig {
        args: Vec::new(),
        origins: Vec::new(),
    };
    for raw in &kit.plan.raw_settings {
        let value: Value = serde_json::from_str(&raw.value_json).map_err(|e| {
            format!(
                "the codex raw setting from {:?} is not JSON: {e}",
                raw.source
            )
        })?;
        let lines = cmdline::config_args(&value).map_err(|reason| {
            format!(
                "the codex raw settings of preset {:?} cannot go on the command line: {}",
                raw.preset,
                reason.described()
            )
        })?;
        let origin = ConfigOrigin {
            source: raw.source.clone(),
            line: raw.line,
        };
        config
            .origins
            .extend(std::iter::repeat_n(origin, lines.len()));
        config.args.extend(lines);
    }
    Ok(config)
}

/// The merged instructions text — `None` without a file or when the text is blank. The file lies under the Engram
/// data folder, which the guest cannot read, so the host passes the text; a file without one fails the launch.
// ADR-0351
// ADR-0353
fn instructions_text(kit: &LaunchKit) -> Result<Option<String>, String> {
    let Some(path) = kit.instructions_file.as_deref() else {
        return Ok(None);
    };
    let text = kit.instructions_text.as_deref().ok_or_else(|| {
        format!("could not read the merged codex instructions {path:?}: the host passed no text for this file")
    })?;
    Ok(Some(text.to_owned()).filter(|text| !text.trim().is_empty()))
}

// ADR-0353
fn terminal(
    os: Os,
    req: &LaunchReq,
    config: PresetConfig,
    text: Option<String>,
    warn: &mut dyn FnMut(&str),
) -> Result<Materialized, String> {
    let kit = &req.kit;
    if !kit.plan.instructions.is_empty() {
        return Err(format!(
            "a real codex terminal plan carries {} instruction source(s) — this mode loads only the built-in priming",
            kit.plan.instructions.len()
        ));
    }
    if !cmdline::cwd_reaches_codex_unchanged(&req.cwd) {
        return Err(format!(
            "the codex working folder goes on the terminal command line (`--cd`) and cmd.exe could change it (two `%`, a `\"`, a control character, or `& ^ | < >` without a space) or it is not UTF-8: {:?}",
            req.cwd
        ));
    }
    let instructions_override = text
        .as_deref()
        .map(cmdline::priming_value)
        .transpose()
        .map_err(|refusal| {
            format!(
                "the codex priming holds a character the terminal command line cannot carry: {:?}",
                refusal.bad
            )
        })?;
    let assembly = assembled(
        os,
        &Line {
            mode: LaunchMode::Terminal,
            cwd: &req.cwd,
            extra_args: &req.extra_args,
            config_args: &config.args,
            config_origins: &config.origins,
            hooks: &kit.plan.hooks,
            instructions: text.as_deref(),
        },
        warn,
    )?;
    Ok(Materialized {
        ops: Vec::new(),
        artifacts: Artifacts {
            real: true,
            config_args: assembly.config_args,
            hook_args: assembly.hook_args,
            hook_trust: hook_trust(assembly.expected),
            instructions_override,
            ..Artifacts::default()
        },
    })
}

fn json(
    os: Os,
    req: &LaunchReq,
    config: PresetConfig,
    text: Option<String>,
    warn: &mut dyn FnMut(&str),
) -> Result<Materialized, String> {
    let kit = &req.kit;
    // No text, no change to tell: a resume context needs a body.
    let instructions_changed = text.is_some()
        && kit.instructions_hash.is_some()
        && kit.instructions_hash != kit.last_applied_instructions_hash;
    let (link_root, links) = skill_links(os, kit)?;
    let roots: Vec<String> = link_root
        .into_iter()
        .chain(kit.plan.extra_skill_roots.iter().cloned())
        .collect();
    // The roots travel as JSON strings.
    if let Some(root) = roots.iter().find(|root| !os.is_absolute(root)) {
        return Err(format!(
            "a codex skill root is not an absolute UTF-8 path: {root:?}"
        ));
    }
    let assembly = assembled(
        os,
        &Line {
            mode: LaunchMode::Chat,
            cwd: &req.cwd,
            extra_args: &req.extra_args,
            config_args: &config.args,
            config_origins: &config.origins,
            hooks: &kit.plan.hooks,
            instructions: None,
        },
        warn,
    )?;
    Ok(Materialized {
        ops: links
            .into_iter()
            .map(|link| {
                FsOp::LinkDir(LinkDirOp {
                    link: link.relative,
                    target: link.target.to_owned(),
                })
            })
            .collect(),
        artifacts: Artifacts {
            real: true,
            skill_roots: roots,
            config_args: assembly.config_args,
            hook_config_json: assembly.hook_config.map(|config| config.to_string()),
            hook_trust: hook_trust(assembly.expected),
            instructions_text: text,
            instructions_changed,
            ..Artifacts::default()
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

/// The link root and `<root>/<name>` for each skill — `(None, [])` without skills. codex names a skill from its front
/// matter or the link's target folder, so the link name only has to be unique; it is the skill name as is, which must
/// be one codex JSON accepts (so it holds no separator, `:`, `.` or space).
// ADR-0337
fn skill_links(os: Os, kit: &LaunchKit) -> Result<(Option<String>, Vec<SkillLink<'_>>), String> {
    if kit.skills.is_empty() {
        return Ok((None, Vec::new()));
    }
    let volatile = kit.volatile_dir.as_deref().ok_or_else(|| {
        "real codex skills need a volatile folder, and the kit has none".to_string()
    })?;
    let root = os.join(&os.join(volatile, SKILL_LINKS_PARENT), SKILL_LINKS_DIR);
    let mut links: Vec<SkillLink<'_>> = Vec::with_capacity(kit.skills.len());
    for skill in &kit.skills {
        let name = &skill.name;
        if !accepts_skill_name(name, LaunchMode::Chat) {
            return Err(format!("{name:?} is not a skill name codex JSON accepts"));
        }
        let absolute = os.join(&root, name);
        if let Some(taken) = links
            .iter()
            .find(|other| os.same_path(&other.absolute, &absolute))
        {
            return Err(format!(
                "the codex skill {name:?} lands on the link another skill already took: {:?}",
                taken.absolute
            ));
        }
        links.push(SkillLink {
            relative: format!("{SKILL_LINKS_PARENT}/{SKILL_LINKS_DIR}/{name}"),
            absolute,
            target: &skill.dir,
        });
    }
    Ok((Some(root), links))
}

/// [`cmdline::assembled`] as a launch error, warning once per dropped raw session-flags state entry — here, once per
/// launch, rather than in the assembly the check calls up to three times. The key is a config key, never a value.
// ADR-0216
// ADR-0337
// ADR-0420
fn assembled(os: Os, line: &Line<'_>, warn: &mut dyn FnMut(&str)) -> Result<HookAssembly, String> {
    let assembly = cmdline::assembled(os, line).map_err(|reason| {
        format!(
            "the codex launch command line was refused: {}",
            reason.described()
        )
    })?;
    for key in &assembly.dropped_state_keys {
        warn(&format!(
            "a codex settings hooks.state entry names a session-flags hook ({key:?}) — dropped: Engram writes every session-flags entry itself"
        ));
    }
    Ok(assembly)
}

/// The assembly's trust entries as launch artifacts — each named by its hook component or settings asset.
// ADR-0420
fn hook_trust(expected: Vec<TrustEntry>) -> Vec<HookTrust> {
    expected
        .into_iter()
        .map(|entry| HookTrust {
            key: entry.key,
            hash: entry.hash,
            from: match entry.subject {
                Subject::Hook(path) => path,
                Subject::Source(origin) => origin.source,
                Subject::Unnamed => String::new(),
            },
        })
        .collect()
}

/// The codex `terminal-launch`: the program and args of an interactive codex, its env and working folder.
///
/// Arg order is load-bearing:
/// - `resume <id>` first, as a pair — pushed back, clap reads `resume` as the root's `[PROMPT]`, and `codex resume`
///   without an id opens the TUI picker. Only a carriable stored id resumes ([`resume_argument`]); any other value, a
///   fresh session and an assigned id (codex assigns its own) launch as a new conversation;
/// - `--cd <cwd> -s workspace-write -a on-request` — each flag takes one value, so none absorbs a later argument;
/// - the agent's pass-through args, then the preset `-c` lines and the hook lines (`artifacts`), then our overrides:
///   the MCP attachment and the priming come after every caller value, because the last `-c` for a key wins. When a
///   pass-through or preset `-c` sets the same key, `warn` hears that ours overrides it (no silent overwriting,
///   ADR-0216); so does a stored resume handle that cannot be carried (the launch starts a new conversation).
///
/// The env is the profile env, then — on a launch with the control channel — the incarnation marker. The host adds
/// the control-channel variables and the engram CLI folder on PATH, and substitutes the token-variable placeholder the
/// MCP attachment names. `Err` (fail-closed, also told to `warn`) when the control channel should attach the MCP
/// server but its address cannot be carried (the native spawn precheck).
///
/// Warnings name keys and fixed text — never an argument's value, which may hold a secret (the fail-closed warning may
/// name the control URL, which holds no token).
// ADR-0004
// ADR-0128
// ADR-0185
// ADR-0209
// ADR-0215
// ADR-0217
// ADR-0218
// ADR-0337
// ADR-0353
// ADR-0370
pub fn terminal_launch(
    req: &LaunchReq,
    artifacts: &Artifacts,
    warn: &mut dyn FnMut(&str),
) -> Result<LaunchSpec, String> {
    let mut args = Vec::with_capacity(12 + req.extra_args.len());
    if let SessionRef::Resume(sid) = &req.session {
        match resume_argument(sid) {
            Some(id) => {
                args.push(RESUME_SUBCOMMAND.to_owned());
                args.push(id);
            }
            None => warn(
                "the codex resume handle does not have a carriable shape — launching as a new conversation",
            ),
        }
    }
    args.push(CD_FLAG.to_owned());
    args.push(req.cwd.clone());
    args.push(SANDBOX_FLAG.to_owned());
    args.push(SANDBOX_WORKSPACE_WRITE.to_owned());
    args.push(APPROVAL_FLAG.to_owned());
    args.push(APPROVAL_ON_REQUEST.to_owned());
    args.extend(req.extra_args.iter().cloned());
    // ADR-0337: the preset `-c` lines, after the pass-through and before our overrides. ADR-0420: the hook lines
    //   right after the preset lines they were folded from.
    args.extend(artifacts.config_args.iter().cloned());
    args.extend(artifacts.hook_args.iter().cloned());
    match mcp_attachment(req.mail.as_ref()) {
        McpAttachment::Attach(value) => {
            let key = format!("{MCP_SERVER_OVERRIDE_PREFIX}{MCP_SERVER_NAME}");
            if passthrough_overrides_key(&req.extra_args, &key) {
                warn(&format!(
                    "the codex pass-through set `{key}` directly — carrying our attachment after it for the mail entrance, overriding that value (the last `-c` wins)"
                ));
            }
            if passthrough_overrides_key(&artifacts.config_args, &key) {
                warn(&format!(
                    "a codex preset `-c` line sets `{key}` — our MCP attachment comes later and overrides it (the last `-c` wins)"
                ));
            }
            args.push(CONFIG_OVERRIDE_FLAG.to_owned());
            args.push(value);
        }
        McpAttachment::NotWanted => {}
        McpAttachment::Unrepresentable(reason) => {
            warn(&format!("codex spawn fail-closed — {reason}"));
            return Err(reason);
        }
    }
    // The priming `materialize` built from the merged instructions; none without real materials (ADR-0370).
    if let Some(value) = &artifacts.instructions_override {
        if passthrough_overrides_key(&req.extra_args, DEVELOPER_INSTRUCTIONS_KEY) {
            warn(&format!(
                "the codex pass-through set `{DEVELOPER_INSTRUCTIONS_KEY}` directly — carrying our value after it for the receive-contract priming, overriding that value (the last `-c` wins)"
            ));
        }
        if passthrough_overrides_key(&artifacts.config_args, DEVELOPER_INSTRUCTIONS_KEY) {
            warn(&format!(
                "a codex preset `-c` line sets `{DEVELOPER_INSTRUCTIONS_KEY}` — our priming comes later and overrides it (the last `-c` wins)"
            ));
        }
        args.push(CONFIG_OVERRIDE_FLAG.to_owned());
        args.push(value.clone());
    }
    let mut env = req.profile_env.clone();
    if req.mail.is_some() {
        env.push((
            ORIGINATOR_ENV.to_owned(),
            originator_marker(&req.agent_id, req.epoch),
        ));
    }
    Ok(LaunchSpec {
        program: req
            .user_cli_path
            .clone()
            .unwrap_or_else(|| CODEX_PROGRAM.to_owned()),
        args,
        env,
        cwd: req.cwd.clone(),
        env_remove: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::{
        LaunchPlan, MailAttachment, McpTool, RawSetting, ToolGrant,
    };

    use super::*;

    fn req(session: SessionRef, mail: bool) -> LaunchReq {
        LaunchReq {
            agent_id: "A_1".to_owned(),
            epoch: 3,
            mode: LaunchMode::Terminal,
            cwd: r"C:\work".to_owned(),
            session,
            profile_env: vec![("PATH".to_owned(), r"C:\bin".to_owned())],
            extra_args: vec!["-m".to_owned(), "o3".to_owned()],
            user_cli_path: None,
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
            mail: mail.then(|| MailAttachment {
                url: "http://127.0.0.1:1/mcp".to_owned(),
                mcp_config_file: None,
                token_placeholder: "{mcp_token:n}".to_owned(),
                token_env_placeholder: "{mcp_token_env:n}".to_owned(),
                grants: vec![ToolGrant::Mcp(McpTool {
                    server: "engram".to_owned(),
                    tool: "eg_send".to_owned(),
                })],
                cli_mail_allowed: false,
                cli_exe: None,
            }),
        }
    }

    #[test]
    fn only_a_carriable_stored_id_resumes_and_it_goes_first() {
        let sid = "22222222-2222-4222-8222-222222222222";
        let spec = terminal_launch(
            &req(SessionRef::Resume(sid.to_owned()), false),
            &Artifacts::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(spec.args[..2], ["resume", sid]);
        assert_eq!(spec.args[2..4], ["--cd", r"C:\work"]);
        for session in [
            SessionRef::Fresh,
            SessionRef::Assigned(sid.to_owned()),
            SessionRef::Resume("00000000-0000-0000-0000-000000000000".to_owned()),
        ] {
            let spec =
                terminal_launch(&req(session, false), &Artifacts::default(), &mut |_| {}).unwrap();
            assert_eq!(spec.args[0], "--cd");
        }
    }

    #[test]
    fn our_overrides_follow_every_caller_value_and_the_marker_rides_with_mail_only() {
        let artifacts = Artifacts {
            config_args: vec!["-c".to_owned(), "model=o3".to_owned()],
            instructions_override: Some("developer_instructions='hi'".to_owned()),
            ..Artifacts::default()
        };
        let spec = terminal_launch(&req(SessionRef::Fresh, true), &artifacts, &mut |_| {}).unwrap();
        assert_eq!(
            spec.args[6..],
            [
                "-m",
                "o3",
                "-c",
                "model=o3",
                "-c",
                "mcp_servers.engram={url='http://127.0.0.1:1/mcp',bearer_token_env_var='{mcp_token_env:n}',default_tools_approval_mode='approve'}",
                "-c",
                "developer_instructions='hi'",
            ]
        );
        assert_eq!(
            spec.env,
            [
                ("PATH".to_owned(), r"C:\bin".to_owned()),
                (ORIGINATOR_ENV.to_owned(), "engram-a-1-3".to_owned()),
            ]
        );
        assert_eq!(spec.program, CODEX_PROGRAM);
        let without = terminal_launch(
            &req(SessionRef::Fresh, false),
            &Artifacts::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(without.env.len(), 1);
    }

    #[test]
    fn an_unrepresentable_control_address_fails_the_launch() {
        let mut r = req(SessionRef::Fresh, true);
        r.mail.as_mut().unwrap().url = "http://h/%a%".to_owned();
        let mut warned = Vec::new();
        assert!(terminal_launch(&r, &Artifacts::default(), &mut |m| warned
            .push(m.to_owned()))
        .is_err());
        assert_eq!(warned.len(), 1);
        assert!(
            warned[0].starts_with("codex spawn fail-closed — "),
            "{warned:?}"
        );
    }

    #[test]
    fn the_profile_cli_path_is_the_program() {
        let path = r"D:\tools\codex.cmd";
        let mut r = req(SessionRef::Fresh, false);
        r.user_cli_path = Some(path.to_owned());
        let spec = terminal_launch(&r, &Artifacts::default(), &mut |_| {}).unwrap();
        assert_eq!(spec.program, path);
        let spec = terminal_launch(
            &req(SessionRef::Fresh, false),
            &Artifacts::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(spec.program, CODEX_PROGRAM);
    }

    /// What one launch warned, in order.
    fn warnings(r: &LaunchReq, artifacts: &Artifacts) -> Vec<String> {
        let mut warned = Vec::new();
        terminal_launch(r, artifacts, &mut |m| warned.push(m.to_owned())).unwrap();
        warned
    }

    /// ADR-0216: an override of a caller value is told, never silent — and the warning names the key, not the value.
    #[test]
    fn an_override_of_our_keys_and_an_uncarriable_resume_handle_are_warned() {
        let artifacts = Artifacts {
            config_args: vec![
                "-c".to_owned(),
                "mcp_servers.engram.url='preset-secret'".to_owned(),
                "-c".to_owned(),
                "developer_instructions='preset-secret'".to_owned(),
            ],
            instructions_override: Some("developer_instructions='hi'".to_owned()),
            ..Artifacts::default()
        };
        let mut r = req(SessionRef::Fresh, true);
        r.extra_args = vec![
            "-c".to_owned(),
            "mcp_servers.engram={url='caller-secret'}".to_owned(),
            "-c".to_owned(),
            "developer_instructions='caller-secret'".to_owned(),
        ];
        let warned = warnings(&r, &artifacts);
        assert_eq!(warned.len(), 4, "{warned:?}");
        assert!(warned[0].starts_with("the codex pass-through set `mcp_servers.engram` directly"));
        assert!(warned[1].starts_with("a codex preset `-c` line sets `mcp_servers.engram`"));
        assert!(
            warned[2].starts_with("the codex pass-through set `developer_instructions` directly")
        );
        assert!(warned[3].starts_with("a codex preset `-c` line sets `developer_instructions`"));
        assert!(warned.iter().all(|m| !m.contains("secret")), "{warned:?}");

        // Without the control channel or the priming there is no override, so nothing to tell.
        let mut quiet = r.clone();
        quiet.mail = None;
        let no_priming = Artifacts {
            instructions_override: None,
            ..artifacts.clone()
        };
        assert!(warnings(&quiet, &no_priming).is_empty());
        assert!(warnings(&req(SessionRef::Fresh, true), &Artifacts::default()).is_empty());

        let uncarriable = req(SessionRef::Resume("not-a-thread-id".to_owned()), false);
        assert_eq!(
            warnings(&uncarriable, &Artifacts::default()),
            ["the codex resume handle does not have a carriable shape — launching as a new conversation"]
        );
    }

    /// A raw `hooks.state` entry naming a session-flags hook is dropped, and the launch says so once.
    #[test]
    fn a_dropped_session_flags_state_entry_is_warned() {
        let mut r = req(SessionRef::Fresh, false);
        r.kit.plan.real = true;
        r.kit.plan.raw_settings = vec![RawSetting {
            preset: "p".to_owned(),
            source: r"C:\presets\p.toml".to_owned(),
            line: Some(1),
            value_json:
                r#"["hooks.state={'C:\\<session-flags>\\config.toml:stop:0:0'={enabled=true}}"]"#
                    .to_owned(),
        }];
        let mut warned = Vec::new();
        materialize(Os::Windows, &r, &mut |m| warned.push(m.to_owned())).unwrap();
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(
            warned[0].starts_with("a codex settings hooks.state entry names a session-flags hook"),
            "{warned:?}"
        );
    }
}
