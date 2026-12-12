//! codex launch-material translation — turns a real [`LaunchKit`] into the [`LaunchArtifacts`] that `build_spec` and
//! `open_spawn` load. A Noop kit translates to nothing, so the argv stays byte-for-byte today's.
//!
//! - The preset `-c` lines through the hook assembly ([`cmdline::assembled`] — the launch check's built-in plugin copy
//!   is held to the same settings golden, `chat_golden.rs`):
//!   the raw settings minus their hooks lines, and the hook output the plan's hook components and the raw hooks lines
//!   give, with a trust entry per handler written.
//! - Terminal: not here since S52.3b — the harness refuses a terminal launch before this translation
//!   ([`crate::backend::refuse_native_terminal`]); the built-in plugin translates it.
//! - JSON: the thread config's `hooks` object, the merged instructions text, whether it differs from what the
//!   conversation last received, and the extra skill roots — `engram/skills/<name>` in the volatile folder is a
//!   directory link (Windows: a junction) to each skill folder, passed as one root, followed by the plan's extra roots.
//!
//! ★Every refusal comes before the first write, and every refusal is `Err` (a failed spawn)★ — real materials have
//!   no warn-and-launch path. Most refusals repeat a rule the launch check (step 7) is to block earlier with `Broken`,
//!   so reaching one here means an input changed between the check and the launch. One has no check-side counterpart:
//!   a merged instructions file that cannot be read as UTF-8 (`prepare` writes it after the check, so only this read
//!   sees it).
//! Every link path is `kit.volatile_dir` joined with words and is used exactly as passed to `link_dir` — the
//! confinement refuses a respelled path or a path under a link, failing the placement.
// ADR-0334
// ADR-0337
// ADR-0341
// ADR-0351
// ADR-0353
// ADR-0420

use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_platform::fs::same_path;

use super::cmdline;
use super::hook_assembly::{HookAssembly, Subject, TrustEntry};
use crate::backend::settings_check::{CommandLine, ConfigOrigin};
use crate::launch::{
    HookTrust, LaunchArtifacts, LaunchFs, LaunchKit, Reason, SkillRef, SKILL_LINKS_DIR,
    SKILL_LINKS_PARENT,
};
use crate::profile::{AgentLaunch, AgentOutputFormat};

/// The codex [`crate::backend::AgentHarness::materialize`]. `read` reads the merged instructions file (a seam for
/// tests — the [`LaunchFs`] port is write-only).
///
/// A kit that is not real → [`LaunchArtifacts::default`]. A real kit (JSON mode — a terminal launch never gets here since
/// S52.3b) → `real` + from the hook assembly `config_args` (the raw lines minus their hooks lines) and `hook_trust` +
/// `hook_config` (`None` when nothing is written), `instructions_text` (only when non-blank),
///   `instructions_changed`, and `skill_roots` = the junction root (only with ≥ 1 skill, then one link per skill)
///   followed by the plan's extra skill roots.
///
/// `Err`, nothing written: a raw setting `-c` refusal (the line guard, `codex-hooks-unreadable`); an instructions
/// file that cannot be read as UTF-8 text; a hook assembly refusal (`codex-passthrough-hooks`,
/// `codex-hooks-unreadable`, `hook-path-unsafe`); a skill root that is not absolute or not UTF-8, skills without a
/// volatile folder, a skill name codex JSON refuses, two skills on one link; a command line over the budget.
/// A raw `hooks.state` entry naming a session-flags hook is dropped by the assembly and logged here at `warn`, once
/// per launch (the assembly itself logs nothing).
/// `Err` after a partial write when a link fails; the caller's release removes the volatile folder.
pub(super) fn materialize(
    command: &AgentLaunch,
    kit: &LaunchKit,
    cwd: &Path,
    fs: &dyn LaunchFs,
    read: &dyn Fn(&Path) -> io::Result<String>,
) -> Result<LaunchArtifacts, String> {
    if !kit.plan.real {
        return Ok(LaunchArtifacts::default());
    }
    let AgentLaunch::Harness {
        extra_args,
        mode: output_format,
        ..
    } = command
    else {
        unreachable!("CodexBackend handles only harness launches — a dispatch bug");
    };
    let config = preset_config_args(kit)?;
    let text = instructions_text(kit, read)?;
    match output_format {
        // Unreachable since S52.3b chunk 7 (the harness refuses a terminal launch — `refuse_native_terminal`); removed with
        //   the native chat path in S52.5 U7.
        AgentOutputFormat::Terminal => {
            unreachable!("a terminal launch is refused before the launch translation")
        }
        AgentOutputFormat::StreamJson => json(kit, cwd, extra_args, config, text, fs),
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
        let lines = cmdline::config_args(&raw.value).map_err(|reason| {
            format!(
                "the codex raw settings of preset {:?} cannot go on the command line: {}",
                raw.preset,
                described(&reason)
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

/// The merged instructions text — `None` without a file or when the text is blank. A read failure (including text
/// that is not UTF-8) fails the launch.
// ADR-0351
// ADR-0353
fn instructions_text(
    kit: &LaunchKit,
    read: &dyn Fn(&Path) -> io::Result<String>,
) -> Result<Option<String>, String> {
    let Some(path) = kit.instructions_file.as_deref() else {
        return Ok(None);
    };
    let text = read(path)
        .map_err(|e| format!("could not read the merged codex instructions {path:?}: {e}"))?;
    Ok(Some(text).filter(|text| !text.trim().is_empty()))
}

fn json(
    kit: &LaunchKit,
    cwd: &Path,
    extra_args: &[String],
    config: PresetConfig,
    text: Option<String>,
    fs: &dyn LaunchFs,
) -> Result<LaunchArtifacts, String> {
    // No text, no change to tell: a resume context needs a body.
    let instructions_changed = text.is_some()
        && kit.instructions_hash.is_some()
        && kit.instructions_hash != kit.last_applied_instructions_hash;
    let (junction_root, links) = skill_links(kit)?;
    let roots: Vec<PathBuf> = junction_root
        .into_iter()
        .chain(kit.plan.extra_skill_roots.iter().cloned())
        .collect();
    // The roots travel as JSON strings.
    if let Some(root) = roots
        .iter()
        .find(|root| !root.is_absolute() || root.to_str().is_none())
    {
        return Err(format!(
            "a codex skill root is not an absolute UTF-8 path: {root:?}"
        ));
    }
    let assembly = assembled(&CommandLine {
        mode: AgentOutputFormat::StreamJson,
        cwd,
        extra_args,
        config_args: &config.args,
        config_origins: &config.origins,
        hooks: &kit.plan.hooks,
        instructions: None,
    })?;

    for (link, target) in &links {
        fs.link_dir(link, target)
            .map_err(|e| format!("could not link the codex skill {link:?} to {target:?}: {e}"))?;
    }
    Ok(LaunchArtifacts {
        real: true,
        skill_roots: roots,
        config_args: assembly.config_args,
        hook_config: assembly.hook_config,
        hook_trust: hook_trust(assembly.expected),
        instructions_text: text,
        instructions_changed,
        ..LaunchArtifacts::default()
    })
}

/// The junction root and `<root>/<name>` paired with each skill folder — `(None, [])` without skills. codex names a
/// skill from its front matter or the link's target folder, so the link name only has to be unique; it is the skill
/// name as is, which must be one codex JSON accepts.
// ADR-0337
fn skill_links(kit: &LaunchKit) -> Result<(Option<PathBuf>, Vec<(PathBuf, &Path)>), String> {
    if kit.skills.is_empty() {
        return Ok((None, Vec::new()));
    }
    let volatile = kit.volatile_dir.as_deref().ok_or_else(|| {
        "real codex skills need a volatile folder, and the kit has none".to_string()
    })?;
    let root = volatile.join(SKILL_LINKS_PARENT).join(SKILL_LINKS_DIR);
    let mut links: Vec<(PathBuf, &Path)> = Vec::with_capacity(kit.skills.len());
    for SkillRef { name, dir } in &kit.skills {
        if !accepts_skill_name(name) {
            return Err(format!("{name:?} is not a skill name codex JSON accepts"));
        }
        let link = root.join(name);
        if let Some((taken, _)) = links.iter().find(|(other, _)| same_path(other, &link)) {
            return Err(format!(
                "the codex skill {name:?} lands on the link another skill already took: {taken:?}"
            ));
        }
        links.push((link, dir));
    }
    Ok((Some(root), links))
}

/// [`cmdline::assembled`] as a launch error, logging the raw session-flags state entries the assembly dropped — here,
/// once per launch; the assembly is pure.
// ADR-0337
// ADR-0420
fn assembled(line: &CommandLine<'_>) -> Result<HookAssembly, String> {
    let assembly = cmdline::assembled(line).map_err(|reason| {
        format!(
            "the codex launch command line was refused: {}",
            described(&reason)
        )
    })?;
    for key in &assembly.dropped_state_keys {
        tracing::warn!(
            "a codex settings hooks.state entry names a session-flags hook ({key:?}) — dropped: Engram writes every session-flags entry itself"
        );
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

fn described(reason: &Reason) -> String {
    format!("{} {}", reason.code, reason.args)
}

/// The longest skill name codex accepts, in characters.
const MAX_SKILL_NAME_CHARS: usize = 64;

/// Engram's rule for a library skill a codex chat agent loads: 1–64 characters of `[a-z0-9-]` — the name becomes a link
/// folder under the volatile skill root.
// The launch check asks the built-in plugin's codex view the same rule (guest `codex/settings.rs` `accepts_skill_name`,
//   chat mode) — the two must agree until this chat path leaves (S52.5); `chat_golden.rs` and the guest's golden replay
//   the same cases against each.
pub(super) fn accepts_skill_name(name: &str) -> bool {
    (1..=MAX_SKILL_NAME_CHARS).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::CallCtx;
    use crate::session_id::SessionId;

    use std::cell::Cell;

    use engram_dashboard_platform::shell::console_command;
    use serde_json::json;
    use uuid::Uuid;

    use super::super::{CodexBackend, CODEX_PROGRAM};
    use crate::backend::hooks::HookRef;
    use crate::backend::AgentHarness;
    use crate::launch::{LaunchKitSource, MemLaunchFs, NoopLaunchKits, RawSetting};
    use crate::profile::{AgentProfile, SpawnMode};
    use crate::types::{CommandSpec, ControlEndpoint, ToolGrant, MCP_SERVER_NAME};

    const PRIMING: &str = "You are an Engram agent.\nReply to <mail> with eg_send.";

    /// A fixed fake root, absolute on every OS and free of cmd metacharacters — the disk is never touched
    /// (`MemLaunchFs` and a fake reader).
    fn root() -> PathBuf {
        std::path::absolute("/engram-fake/codex-launch").unwrap()
    }

    fn vol() -> PathBuf {
        root().join("launch").join("a-1")
    }

    fn work() -> PathBuf {
        root().join("work")
    }

    fn library(name: &str) -> PathBuf {
        root().join("library").join(name)
    }

    fn instructions_path() -> PathBuf {
        vol().join("instructions.md")
    }

    fn command(output_format: AgentOutputFormat) -> AgentLaunch {
        AgentLaunch::harness("codex", output_format, vec!["--search".to_string()])
    }

    fn noop_kit() -> LaunchKit {
        let profile = AgentProfile::new(
            "launch".to_string(),
            command(AgentOutputFormat::Terminal),
            work(),
            Vec::new(),
            false,
        );
        let plan = NoopLaunchKits.check(&profile).unwrap();
        NoopLaunchKits.prepare(plan, profile.id, 1).unwrap()
    }

    fn empty_real_kit() -> LaunchKit {
        let mut kit = noop_kit();
        kit.plan.real = true;
        kit.volatile_dir = Some(vol());
        kit
    }

    /// Two skills · two extra skill roots · a folder entry · two raw settings (「Default」 first) · the instructions file.
    fn real_kit() -> LaunchKit {
        let mut kit = empty_real_kit();
        kit.instructions_file = Some(instructions_path());
        kit.instructions_hash = Some("k".to_string());
        kit.skills = vec![
            SkillRef {
                name: "review".to_string(),
                dir: library("review"),
            },
            SkillRef {
                name: "lint-2".to_string(),
                dir: library("lint"),
            },
        ];
        kit.plan.extra_skill_roots = vec![
            root().join("rules").join(".agents").join("skills"),
            root().join("rules").join(".codex").join("skills"),
        ];
        kit.plan.folders = vec![root().join("rules")];
        kit.plan.raw_settings = vec![
            RawSetting {
                preset: "builtin".to_string(),
                source: "builtin".to_string(),
                line: None,
                value: json!(["model_reasoning_effort=\"low\""]),
            },
            RawSetting {
                preset: "team.yaml".to_string(),
                source: "team.yaml".to_string(),
                line: None,
                value: json!(["model=\"o3\"", "features.web_search=true"]),
            },
        ];
        kit
    }

    fn preset_args() -> Vec<String> {
        [
            "-c",
            "model_reasoning_effort=\"low\"",
            "-c",
            "model=\"o3\"",
            "-c",
            "features.web_search=true",
        ]
        .map(String::from)
        .to_vec()
    }

    /// A reader that returns `text` for the instructions file and counts its calls.
    struct Reader {
        text: io::Result<String>,
        calls: Cell<usize>,
    }

    impl Reader {
        fn of(text: &str) -> Self {
            Self {
                text: Ok(text.to_string()),
                calls: Cell::new(0),
            }
        }

        fn failing(kind: io::ErrorKind) -> Self {
            Self {
                text: Err(io::Error::from(kind)),
                calls: Cell::new(0),
            }
        }

        fn read(&self, path: &Path) -> io::Result<String> {
            self.calls.set(self.calls.get() + 1);
            assert_eq!(path, instructions_path());
            match &self.text {
                Ok(text) => Ok(text.clone()),
                Err(e) => Err(io::Error::from(e.kind())),
            }
        }
    }

    fn materialized_with(
        output_format: AgentOutputFormat,
        kit: &LaunchKit,
        cwd: &Path,
        reader: &Reader,
    ) -> (Result<LaunchArtifacts, String>, MemLaunchFs) {
        let fs = MemLaunchFs::default();
        let result = materialize(&command(output_format), kit, cwd, &fs, &|p| reader.read(p));
        (result, fs)
    }

    fn materialized(
        output_format: AgentOutputFormat,
        kit: &LaunchKit,
    ) -> (Result<LaunchArtifacts, String>, MemLaunchFs) {
        materialized_with(output_format, kit, &work(), &Reader::of(PRIMING))
    }

    /// An absolute path that is not valid UTF-8.
    fn not_utf8() -> PathBuf {
        #[cfg(windows)]
        let path = {
            use std::os::windows::ffi::OsStringExt;
            // A lone surrogate is a valid Windows file name but not valid UTF-8.
            root().join(std::ffi::OsString::from_wide(&[u16::from(b'a'), 0xD800]))
        };
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            root().join(std::ffi::OsStr::from_bytes(b"a\xFF"))
        };
        assert!(path.to_str().is_none(), "the sample must not be UTF-8");
        path
    }

    // Chat mode only: a terminal launch is refused before the translation since S52.3b — terminal materialize is the
    //   built-in plugin's (its guest replays `harness-golden/materialize.json`).
    const MODES: [AgentOutputFormat; 1] = [AgentOutputFormat::StreamJson];

    // ── materialize ──

    /// A Noop kit translates to nothing in both modes — no write and no read, even with materials in it.
    #[test]
    fn a_noop_kit_translates_to_nothing() {
        let mut kit = real_kit();
        kit.plan.real = false;
        for mode in MODES {
            let reader = Reader::of(PRIMING);
            let (result, fs) = materialized_with(mode.clone(), &kit, &work(), &reader);
            assert_eq!(result, Ok(LaunchArtifacts::default()), "{mode:?}");
            assert!(fs.paths().is_empty(), "{mode:?}");
            assert_eq!(reader.calls.get(), 0, "{mode:?}");
        }
    }

    /// ★JSON links each skill under `<vol>/engram/skills/<name>` and nothing else★; the roots are the junction root then
    /// the plan's roots in order; the text and the change flag come along. The dispatch admits the same layout.
    // ADR-0337
    // ADR-0341
    #[test]
    fn a_real_json_kit_links_each_skill_inside_the_volatile_folder_only() {
        let kit = real_kit();
        let (result, fs) = materialized(AgentOutputFormat::StreamJson, &kit);
        let junction_root = vol().join("engram").join("skills");
        let review = junction_root.join("review");
        let lint = junction_root.join("lint-2");
        assert_eq!(fs.paths(), vec![lint.clone(), review.clone()]);
        assert!(fs.paths().iter().all(|p| p.starts_with(vol())));
        assert_eq!(fs.link_target(&review), Some(library("review")));
        assert_eq!(fs.link_target(&lint), Some(library("lint")));
        let artifacts = result.unwrap();
        assert_eq!(
            artifacts,
            LaunchArtifacts {
                real: true,
                skill_roots: vec![
                    junction_root,
                    root().join("rules").join(".agents").join("skills"),
                    root().join("rules").join(".codex").join("skills"),
                ],
                config_args: preset_args(),
                instructions_text: Some(PRIMING.to_string()),
                instructions_changed: true,
                ..LaunchArtifacts::default()
            }
        );

        let confined = MemLaunchFs::default();
        let placed = crate::launch::place_in_volatile(&kit, &confined, |fs| {
            materialize(
                &command(AgentOutputFormat::StreamJson),
                &kit,
                &work(),
                fs,
                &|p| Reader::of(PRIMING).read(p),
            )
        });
        assert_eq!(placed, Ok(artifacts));
        assert_eq!(confined.paths(), fs.paths());
    }

    /// `instructions_changed` = the kit hash is set and differs from the stored one.
    // ADR-0337
    #[test]
    fn instructions_changed_follows_the_hash_truth_table() {
        let cases = [
            (PRIMING, None, None, false),
            (PRIMING, Some("k"), Some("k"), false),
            (PRIMING, Some("k"), Some("h"), true),
            (PRIMING, Some("k"), None, true),
            (PRIMING, None, Some("h"), false),
            // A blank merged file is no text, so there is no change to tell even with differing hashes.
            (" \r\n\t", Some("k"), Some("h"), false),
        ];
        for (text, kit_hash, stored, changed) in cases {
            let mut kit = real_kit();
            kit.instructions_hash = kit_hash.map(String::from);
            kit.last_applied_instructions_hash = stored.map(String::from);
            let (result, _) = materialized_with(
                AgentOutputFormat::StreamJson,
                &kit,
                &work(),
                &Reader::of(text),
            );
            assert_eq!(
                result.unwrap().instructions_changed,
                changed,
                "{text:?} · {kit_hash:?} · {stored:?}"
            );
        }
    }

    /// An empty real kit carries `real` only and writes nothing, in both modes.
    #[test]
    fn an_empty_real_kit_carries_real_only_and_writes_nothing() {
        for mode in MODES {
            let (result, fs) = materialized(mode.clone(), &empty_real_kit());
            assert_eq!(
                result,
                Ok(LaunchArtifacts {
                    real: true,
                    ..LaunchArtifacts::default()
                }),
                "{mode:?}"
            );
            assert!(fs.paths().is_empty(), "{mode:?}");
        }
    }

    /// A blank instructions file is no instructions — no priming, no text.
    #[test]
    fn a_blank_instructions_file_is_none() {
        let reader = Reader::of(" \r\n\t");
        let (json, _) =
            materialized_with(AgentOutputFormat::StreamJson, &real_kit(), &work(), &reader);
        assert_eq!(json.unwrap().instructions_text, None);
    }

    /// ★A read failure fails the launch before any write★ — not found, denied, and text that is not UTF-8 (what
    /// `read_to_string` answers with `InvalidData`).
    // ADR-0351
    #[test]
    fn an_unreadable_instructions_file_fails_before_any_write() {
        for kind in [
            io::ErrorKind::NotFound,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::InvalidData,
        ] {
            for mode in MODES {
                let reader = Reader::failing(kind);
                let (result, fs) = materialized_with(mode.clone(), &real_kit(), &work(), &reader);
                let error = result.unwrap_err();
                assert!(error.contains("instructions.md"), "{error}");
                assert!(fs.paths().is_empty(), "{kind:?} · {mode:?}");
            }
        }
    }

    /// A raw setting the `-c` guard refuses fails the launch before any write, naming the preset.
    #[test]
    fn a_refused_raw_setting_fails_before_any_write() {
        for value in [
            json!(["model=\"o3"]),
            json!(["a=1&calc"]),
            json!("model=o3"),
        ] {
            let mut kit = real_kit();
            kit.plan.raw_settings[1].value = value.clone();
            for mode in MODES {
                let (result, fs) = materialized(mode.clone(), &kit);
                let error = result.unwrap_err();
                assert!(error.contains("team.yaml"), "{error}");
                assert!(fs.paths().is_empty(), "{value} · {mode:?}");
            }
        }
    }

    /// A relative extra root, a root that is not UTF-8, and a junction root that is not UTF-8 (a volatile folder that is
    /// not) all fail before any write.
    // ADR-0341
    #[test]
    fn a_skill_root_that_is_not_an_absolute_utf8_path_fails_before_any_write() {
        let not_utf8 = not_utf8();

        let mut relative = real_kit();
        relative
            .plan
            .extra_skill_roots
            .push(PathBuf::from("rules").join(".agents").join("skills"));
        let mut extra_not_utf8 = real_kit();
        extra_not_utf8.plan.extra_skill_roots.push(not_utf8.clone());
        let mut junction_not_utf8 = real_kit();
        junction_not_utf8.volatile_dir = Some(not_utf8);
        for kit in [relative, extra_not_utf8, junction_not_utf8] {
            let (result, fs) = materialized(AgentOutputFormat::StreamJson, &kit);
            assert!(result.is_err(), "{:?}", kit.plan.extra_skill_roots);
            assert!(fs.paths().is_empty(), "{:?}", fs.paths());
        }
    }

    /// A skill name outside codex JSON's rule (`[a-z0-9-]`, 1–64) fails before any write; a name at 64 passes.
    // ADR-0337
    #[test]
    fn a_skill_name_codex_json_refuses_fails_before_any_write() {
        for name in ["Review", "re_view", "a:b", "", &"a".repeat(65)] {
            let mut kit = real_kit();
            kit.skills[1].name = name.to_string();
            let (result, fs) = materialized(AgentOutputFormat::StreamJson, &kit);
            assert!(result.is_err(), "{name:?}");
            assert!(fs.paths().is_empty(), "{name:?}");
        }
        let mut kit = real_kit();
        kit.skills[1].name = "a".repeat(64);
        assert!(materialized(AgentOutputFormat::StreamJson, &kit).0.is_ok());
    }

    fn notify_hook() -> HookRef {
        let serde_json::Value::Object(definition) =
            json!({"Stop": [{"hooks": [{"type": "command", "command": "node notify.js"}]}]})
        else {
            unreachable!()
        };
        HookRef {
            path: "team/hooks/notify".to_string(),
            dir: library("notify"),
            definition,
        }
    }

    const RAW_STOP: &str = "hooks.Stop=[{hooks=[{type='command',command='node raw.js'}]}]";

    /// ★The hook assembly's output reaches the artifacts★ — a hook component and a raw settings hooks line: terminal
    /// carries the hook lines (one per event, then one state line) and JSON the thread config's `hooks` object (events
    /// and `state`), never both; the raw hooks line leaves `config_args` in both modes; both modes carry the same trust
    /// entries, the raw group's first (index rule), each named by its origin. Nothing is written to disk.
    // ADR-0420
    #[test]
    fn a_hook_component_and_a_raw_hooks_line_reach_the_lines_or_the_thread_config() {
        let mut kit = real_kit();
        kit.plan.hooks = vec![notify_hook()];
        kit.plan.raw_settings[1].value =
            json!(["model=\"o3\"", RAW_STOP, "features.web_search=true"]);

        let (json_mode, _) = materialized(AgentOutputFormat::StreamJson, &kit);
        let json_mode = json_mode.unwrap();
        assert_eq!(json_mode.config_args, preset_args());
        assert!(json_mode.hook_args.is_empty());
        let config = json_mode.hook_config.clone().expect("a thread config");
        assert_eq!(config["Stop"].as_array().map(Vec::len), Some(2), "{config}");
        assert_eq!(
            config["state"].as_object().map(|s| s.len()),
            Some(2),
            "{config}"
        );

        let from: Vec<&str> = json_mode
            .hook_trust
            .iter()
            .map(|t| t.from.as_str())
            .collect();
        assert_eq!(from, ["team.yaml", "team/hooks/notify"]);
        assert!(
            json_mode.hook_trust[0].key.ends_with(":stop:0:0"),
            "{:?}",
            json_mode.hook_trust
        );
        assert!(
            json_mode.hook_trust[1].key.ends_with(":stop:1:0"),
            "{:?}",
            json_mode.hook_trust
        );
        for entry in &json_mode.hook_trust {
            assert!(entry.hash.starts_with("sha256:"), "{entry:?}");
            assert_eq!(
                config["state"][&entry.key]["trusted_hash"],
                entry.hash.as_str()
            );
        }
    }

    /// ★A chat launch keeps its hooks off the counted line★ — 40 handlers whose hook lines put the terminal line over the
    /// budget (counted there: `hooks_counted`) leave a chat line that fits, and `materialize` writes a trust entry for
    /// each of them.
    // ADR-0420
    #[test]
    fn a_chat_launch_does_not_count_its_hooks_on_the_command_line() {
        let mut kit = real_kit();
        let handlers: Vec<serde_json::Value> = (0..40)
            .map(|n| json!({"type": "command", "command": format!("node \"D:/Library/hooks/notify/notify-{n}.js\"")}))
            .collect();
        let serde_json::Value::Object(definition) = json!({"Stop": [{"hooks": handlers}]}) else {
            unreachable!()
        };
        kit.plan.hooks = vec![HookRef {
            definition,
            ..notify_hook()
        }];
        let config = preset_config_args(&kit).unwrap();
        let cwd = work();
        let extra_args = ["--search".to_string()];
        let counted = cmdline::assembled(&CommandLine {
            mode: AgentOutputFormat::Terminal,
            cwd: &cwd,
            extra_args: &extra_args,
            config_args: &config.args,
            config_origins: &config.origins,
            hooks: &kit.plan.hooks,
            instructions: Some(PRIMING),
        })
        .unwrap_err();
        assert_eq!(counted.code, "command-line-too-long");
        assert_eq!(counted.args["hooks_counted"], true);
        let chat = cmdline::assembled(&CommandLine {
            mode: AgentOutputFormat::StreamJson,
            cwd: &cwd,
            extra_args: &extra_args,
            config_args: &config.args,
            config_origins: &config.origins,
            hooks: &kit.plan.hooks,
            instructions: None,
        })
        .unwrap();
        assert_eq!(chat.notices, Vec::new());
        let (launch, _) = materialized(AgentOutputFormat::StreamJson, &kit);
        assert_eq!(launch.unwrap().hook_trust.len(), 40);
    }

    /// ★U5★ — with a hook component attached, a pass-through `-c hooks…` argument fails the launch before any write in
    /// both modes; without hook inputs it passes untouched.
    // ADR-0420
    #[test]
    fn a_passthrough_hooks_argument_with_hook_inputs_fails_before_any_write() {
        let passthrough = AgentLaunch::harness(
            "codex",
            AgentOutputFormat::Terminal,
            vec!["-c".to_string(), "hooks.Stop=[]".to_string()],
        );
        for output_format in MODES {
            let command = match &passthrough {
                AgentLaunch::Harness { extra_args, .. } => {
                    AgentLaunch::harness("codex", output_format.clone(), extra_args.clone())
                }
                _ => unreachable!(),
            };
            let mut kit = real_kit();
            kit.plan.hooks = vec![notify_hook()];
            let fs = MemLaunchFs::default();
            let error = materialize(&command, &kit, &work(), &fs, &|p| {
                Reader::of(PRIMING).read(p)
            })
            .unwrap_err();
            assert!(
                error.contains("codex-passthrough-hooks"),
                "{output_format:?}: {error}"
            );
            assert!(fs.paths().is_empty(), "{output_format:?}");

            kit.plan.hooks.clear();
            let fs = MemLaunchFs::default();
            let artifacts = materialize(&command, &kit, &work(), &fs, &|p| {
                Reader::of(PRIMING).read(p)
            })
            .unwrap();
            assert!(artifacts.hook_args.is_empty() && artifacts.hook_config.is_none());
        }
    }

    /// ★A dropped raw session-flags state entry is logged once per launch★ — by `materialize`, at `warn`; the assembly
    /// itself is pure, so calling it again logs nothing.
    // ADR-0420
    #[test]
    fn a_dropped_session_flags_state_entry_is_logged_once_by_materialize_only() {
        use crate::log_capture::Capture;
        use std::sync::{Arc, Mutex};

        let key = if engram_dashboard_platform::os::windows_paths() {
            r"C:\<session-flags>\config.toml:stop:0:0"
        } else {
            "/<session-flags>/config.toml:stop:0:0"
        };
        let mut kit = real_kit();
        kit.plan.raw_settings[1].value =
            json!([format!("hooks.state={{'{key}'={{enabled=true}}}}")]);
        let config = preset_config_args(&kit).unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Capture(Arc::clone(&lines)), || {
            let line = CommandLine {
                mode: AgentOutputFormat::StreamJson,
                cwd: &work(),
                extra_args: &[],
                config_args: &config.args,
                config_origins: &config.origins,
                hooks: &[],
                instructions: None,
            };
            for _ in 0..3 {
                assert_eq!(
                    cmdline::assembled(&line).map(|assembly| assembly.notices),
                    Ok(Vec::new())
                );
            }
            assert!(
                lines.lock().unwrap().is_empty(),
                "{:?}",
                lines.lock().unwrap()
            );
            let (artifacts, _) = materialized(AgentOutputFormat::StreamJson, &kit);
            assert_eq!(artifacts.unwrap().hook_config, None);
        });
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].0, tracing::Level::WARN);
        assert!(lines[0].1["message"].contains("session-flags"), "{lines:?}");
    }

    /// Two skills on one link fail before any write.
    #[test]
    fn two_skills_on_one_link_fail_before_any_write() {
        let mut kit = real_kit();
        kit.skills[1].name = "review".to_string();
        let (result, fs) = materialized(AgentOutputFormat::StreamJson, &kit);
        let error = result.unwrap_err();
        assert!(error.contains("review"), "{error}");
        assert!(fs.paths().is_empty());
    }

    /// Skills without a volatile folder fail before any write.
    #[test]
    fn skills_without_a_volatile_folder_fail() {
        let mut kit = real_kit();
        kit.volatile_dir = None;
        let (result, fs) = materialized(AgentOutputFormat::StreamJson, &kit);
        assert!(result.is_err());
        assert!(fs.paths().is_empty());
    }

    /// A failed link fails the placement.
    // ADR-0351
    #[test]
    fn a_failed_link_fails_the_placement() {
        struct RefusesLinks(MemLaunchFs);
        impl LaunchFs for RefusesLinks {
            fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
                self.0.write_file(path, bytes)
            }
            fn link_dir(&self, _link: &Path, _target: &Path) -> io::Result<()> {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            }
            fn exists(&self, path: &Path) -> bool {
                self.0.exists(path)
            }
            fn is_link(&self, path: &Path) -> io::Result<bool> {
                self.0.is_link(path)
            }
        }
        let fs = RefusesLinks(MemLaunchFs::default());
        let error = materialize(
            &command(AgentOutputFormat::StreamJson),
            &real_kit(),
            &work(),
            &fs,
            &|p| Reader::of(PRIMING).read(p),
        )
        .unwrap_err();
        assert!(error.contains("review"), "{error}");
    }

    /// A command line over the budget fails before any write, in both modes.
    // ADR-0337
    #[test]
    fn a_line_over_the_budget_fails_before_any_write() {
        let mut kit = real_kit();
        kit.plan.raw_settings[1].value = json!([format!("a={}", "x".repeat(8000))]);
        for mode in MODES {
            let (result, fs) = materialized(mode.clone(), &kit);
            let error = result.unwrap_err();
            assert!(error.contains("command-line-too-long"), "{error}");
            assert!(fs.paths().is_empty(), "{mode:?}");
        }
    }

    // ── argv ──

    const SID: Uuid = Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);

    fn endpoint() -> ControlEndpoint {
        ControlEndpoint {
            agent_id: Uuid::nil(),
            epoch: 1,
            url: "http://127.0.0.1:7777/mcp".to_string(),
            token: "deadbeef".to_string(),
            config_path: None,
            send_exe: None,
            grants: vec![ToolGrant::Mcp {
                server: MCP_SERVER_NAME.to_string(),
                tool: "eg_send".to_string(),
            }],
            mail_allowed: false,
        }
    }

    fn mcp_value() -> String {
        super::super::mcp_override_value("http://127.0.0.1:7777/mcp")
    }

    fn real_spec(
        output_format: AgentOutputFormat,
        mode: SpawnMode,
        control: Option<ControlEndpoint>,
        artifacts: &LaunchArtifacts,
    ) -> CommandSpec {
        CodexBackend
            .build_spec(
                &command(output_format),
                mode,
                None,
                Some(SessionId::from(SID)),
                work(),
                Vec::new(),
                control,
                artifacts,
                &CallCtx::capped(),
            )
            .expect("a native harness builds its spec")
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    /// ★Real argv order★ — base args, pass-through, preset `-c` lines, MCP, priming (terminal); never `-m`.
    // ADR-0337
    #[test]
    fn real_materials_produce_the_pinned_codex_argv() {
        let control = endpoint();

        let (json, _) = materialized(AgentOutputFormat::StreamJson, &real_kit());
        let json = json.unwrap();
        let cases = [
            (AgentOutputFormat::StreamJson, SpawnMode::Fresh, &json, {
                let mut args = strings(&["app-server", "--stdio", "--search"]);
                args.extend(preset_args());
                args.extend(["-c".to_string(), mcp_value()]);
                args
            }),
            (AgentOutputFormat::StreamJson, SpawnMode::Resume, &json, {
                let mut args = strings(&["app-server", "--stdio", "--search"]);
                args.extend(preset_args());
                args.extend(["-c".to_string(), mcp_value()]);
                args
            }),
        ];
        for (output_format, mode, artifacts, expected) in cases {
            let spec = real_spec(
                output_format.clone(),
                mode,
                Some(control.clone()),
                artifacts,
            );
            let (program, args) = console_command(CODEX_PROGRAM, expected);
            let case = format!("{output_format:?} · {mode:?}");
            assert_eq!(spec.program, program, "{case}");
            assert_eq!(spec.args, args, "{case}");
            assert!(!spec.args.iter().any(|a| a == "-m"), "{case}");
        }
    }

    #[test]
    fn a_chat_skill_name_is_lowercase_ascii_digits_and_dashes_up_to_64() {
        let sixty_four = "a".repeat(64);
        let sixty_five = "a".repeat(65);
        for (name, ok) in [
            ("ok-name-2", true),
            (sixty_four.as_str(), true),
            ("-", true),
            (sixty_five.as_str(), false),
            ("", false),
            ("Upper", false),
            ("under_score", false),
            ("dot.name", false),
            ("spa ce", false),
            ("é", false),
        ] {
            assert_eq!(accepts_skill_name(name), ok, "{name:?}");
        }
    }
}
