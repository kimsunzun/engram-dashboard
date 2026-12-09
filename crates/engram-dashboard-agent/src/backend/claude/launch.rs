//! claude launch-material translation — turns a real [`LaunchKit`] into the [`LaunchArtifacts`] that `build_spec` loads,
//! and lays out the volatile folder for them. A Noop kit translates to nothing, so the argv stays byte-for-byte
//! today's.
//!
//! Volatile layout, written only through the confined [`LaunchFs`] (nothing in the working folder):
//! - `settings.json` = the raw claude settings merged in attach order, then one `{"hooks": …}` layer per hook component
//!   in plan order (its placeholder rewritten — `backend/hooks.rs`) → one `--settings`;
//! - `engram/skills/<name>` = a directory link (Windows: a junction) to each skill folder → `--plugin-dir <vol>/engram`,
//!   under which claude names the skill `engram:<name>`.
//!
//! Every file and link path is `kit.volatile_dir` joined with words, and a link path is used exactly as it was passed
//! to `link_dir` — a respelled path (case, prefix) or a path under a link is refused by the confinement, failing the
//! placement.
// ADR-0316
// ADR-0328
// ADR-0334
// ADR-0341
// ADR-0420

use std::path::{Path, PathBuf};

use engram_dashboard_platform::fs::same_path;
use engram_dashboard_platform::shell::path_is_cli_safe;
use serde_json::{json, Map, Value};

use crate::backend::hooks;
use crate::launch::{
    LaunchArtifacts, LaunchFs, LaunchKit, SkillRef, SKILL_LINKS_DIR, SKILL_LINKS_PARENT,
};

const SETTINGS_FILE: &str = "settings.json";

/// Without it claude loads no `CLAUDE.md` or rules from an `--add-dir` folder, silently.
// ADR-0341
const ADDED_DIRS_CLAUDE_MD_ENV: (&str, &str) =
    ("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "1");

/// The claude [`crate::backend::AgentHarness::materialize`].
///
/// A kit that is not real → [`LaunchArtifacts::default`]. A real kit → `real` + the instructions file as prepared +
/// the plugin folder (only with ≥ 1 skill) + the merged settings file (only with ≥ 1 raw setting or hook component —
/// the raw settings in attach order, then each hook's `{"hooks": <rewritten definition>}` in plan order, by the
/// ADR-0328 merge, so a settings preset's own hook groups come first in each event and identical groups once) + the
/// folder entries in plan order + the folder env pair (only with ≥ 1 folder entry). A real kit with none of these
/// writes nothing and needs no volatile folder.
///
/// `Err` (nothing written) when a hook's placeholder rewrite refuses its folder path (the launch check refuses it
/// first), when the kit needs the volatile folder and has none, when two skills land on the same link name, or when a
/// path the argv carries (instructions file · settings file · plugin folder · folder entry) fails
/// [`path_is_cli_safe`]. `Err` after a partial write when a write fails — the settings file first, then the links; the
/// caller's release removes the volatile folder.
pub(super) fn materialize(kit: &LaunchKit, fs: &dyn LaunchFs) -> Result<LaunchArtifacts, String> {
    let plan = &kit.plan;
    if !plan.real {
        return Ok(LaunchArtifacts::default());
    }
    let mut hook_layers = Vec::with_capacity(plan.hooks.len());
    for hook in &plan.hooks {
        let definition = hooks::rewrite(hook).map_err(|refused| {
            format!(
                "the claude hook component {:?} cannot be carried ({}): {}",
                hook.path, refused.code, refused.args
            )
        })?;
        hook_layers.push(json!({ "hooks": definition }));
    }
    let volatile = || {
        kit.volatile_dir.as_deref().ok_or_else(|| {
            "real claude launch materials need a volatile folder, and the kit has none".to_string()
        })
    };
    let settings = if plan.raw_settings.is_empty() && hook_layers.is_empty() {
        None
    } else {
        let layers: Vec<&Value> = plan
            .raw_settings
            .iter()
            .map(|raw| &raw.value)
            .chain(&hook_layers)
            .collect();
        Some((volatile()?.join(SETTINGS_FILE), merge(&layers)))
    };
    let plugin_dir = if kit.skills.is_empty() {
        None
    } else {
        Some(volatile()?.join(SKILL_LINKS_PARENT))
    };
    let links = match &plugin_dir {
        Some(dir) => skill_links(dir, &kit.skills)?,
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

    if let Some((path, value)) = &settings {
        fs.write_file(path, format!("{value:#}").as_bytes())
            .map_err(|e| format!("could not write the merged claude settings {path:?}: {e}"))?;
    }
    for (link, target) in &links {
        fs.link_dir(link, target)
            .map_err(|e| format!("could not link the claude skill {link:?} to {target:?}: {e}"))?;
    }

    let env = if plan.folders.is_empty() {
        Vec::new()
    } else {
        let (key, value) = ADDED_DIRS_CLAUDE_MD_ENV;
        vec![(key.to_string(), value.to_string())]
    };
    Ok(LaunchArtifacts {
        real: true,
        args: Vec::new(),
        instructions_file: kit.instructions_file.clone(),
        skill_roots: plugin_dir.into_iter().collect(),
        settings_file: settings.map(|(path, _)| path),
        add_dirs: plan.folders.clone(),
        env,
        config_args: Vec::new(),
        hook_args: Vec::new(),
        hook_config: None,
        hook_trust: Vec::new(),
        instructions_override: None,
        instructions_text: None,
        instructions_changed: false,
    })
}

/// `<plugin_dir>/skills/<name>` paired with the skill folder, for each skill. `<name>` = the skill name with every char
/// outside `[A-Za-z0-9_-]` replaced by `-` — claude derives a plugin skill's name from its folder name by that rule, so
/// the name is kept as claude would show it, and the name holds no separator, `:`, `.` or space. It is not checked
/// further: an empty name is refused by the dispatch's volatile-folder confinement (`Err`), and a Windows device name
/// goes to the OS as it is — measured on Windows 11 (2026-11-09, `mkdir` · `mklink /J`, not through the platform link):
/// `mkdir CON` · `COM1` · `AUX` made ordinary folders and `mklink /J LPT1` made a junction, while a `NUL` junction
/// failed. Two skills on the same link (as this OS compares paths) → `Err`; the launch check normally blocks such a
/// conflict earlier.
// ADR-0316
fn skill_links<'a>(
    plugin_dir: &Path,
    skills: &'a [SkillRef],
) -> Result<Vec<(PathBuf, &'a Path)>, String> {
    let mut links: Vec<(PathBuf, &Path)> = Vec::with_capacity(skills.len());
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
        let link = plugin_dir.join(SKILL_LINKS_DIR).join(name);
        if let Some((taken, _)) = links.iter().find(|(other, _)| same_path(other, &link)) {
            return Err(format!(
                "the claude skill {:?} lands on the plugin folder another skill already took: {taken:?}",
                skill.name
            ));
        }
        links.push((link, &skill.dir));
    }
    Ok(links)
}

/// The claude settings merge, in attach order: objects merge key by key recursively · two lists in the same place (at
/// the same key, or two whole layers) are concatenated · any other pair, a type mismatch included, takes the later
/// value. Every list in the result (reached through objects) holds each value once — the first occurrence stays,
/// repeats inside one layer included. No key is treated specially, so a later list cannot remove an item a former
/// layer put into a list; a later value of another type (`null`, an object, a string …) does replace the list. No
/// layer = an empty object.
// ADR-0328
fn merge(layers: &[&Value]) -> Value {
    layers
        .iter()
        .fold(Value::Object(Map::new()), |merged, layer| {
            merge_two(merged, layer)
        })
}

fn merge_two(former: Value, later: &Value) -> Value {
    match (former, later) {
        (Value::Object(mut former), Value::Object(later)) => {
            for (key, value) in later {
                match former.get_mut(key) {
                    Some(slot) => *slot = merge_two(std::mem::take(slot), value),
                    None => {
                        former.insert(key.clone(), without_repeats(value));
                    }
                }
            }
            Value::Object(former)
        }
        (Value::Array(former), Value::Array(later)) => {
            let mut merged: Vec<Value> = Vec::with_capacity(former.len() + later.len());
            for item in former.into_iter().chain(later.iter().cloned()) {
                if !merged.contains(&item) {
                    merged.push(item);
                }
            }
            Value::Array(merged)
        }
        (_, later) => without_repeats(later),
    }
}

/// `value` with every list reached through objects holding each value once (first occurrence kept). List items are
/// compared as whole values and not entered.
fn without_repeats(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), without_repeats(value)))
                .collect(),
        ),
        Value::Array(items) => {
            let mut kept: Vec<Value> = Vec::with_capacity(items.len());
            for item in items {
                if !kept.contains(item) {
                    kept.push(item.clone());
                }
            }
            Value::Array(kept)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::CallCtx;
    use crate::session_id::SessionId;

    use std::io;

    use engram_dashboard_platform::env::env_key_eq;
    use engram_dashboard_platform::shell::console_command;
    use serde_json::json;
    use uuid::Uuid;

    use super::super::{ClaudeBackend, CLAUDE_PROGRAM};
    use crate::backend::hooks::HookRef;
    use crate::backend::AgentHarness;
    use crate::launch::{LaunchKitSource, MemLaunchFs, NoopLaunchKits, RawSetting};
    use crate::profile::{AgentLaunch, AgentOutputFormat, AgentProfile, SpawnMode};
    use crate::types::{CommandSpec, ControlEndpoint, ToolGrant};

    const FOLDER_ENV: &str = ADDED_DIRS_CLAUDE_MD_ENV.0;

    /// A fixed fake root, absolute on every OS (Windows adds the current drive) and free of cmd metacharacters — the
    /// disk is never touched (`MemLaunchFs`), and a real folder such as the temp dir may hold `&` or `%` and trip the
    /// guard.
    fn root() -> PathBuf {
        std::path::absolute("/engram-fake/claude-launch").unwrap()
    }

    fn vol() -> PathBuf {
        root().join("launch").join("a-1")
    }

    fn library(name: &str) -> PathBuf {
        root().join("library").join(name)
    }

    fn command(output_format: AgentOutputFormat) -> AgentLaunch {
        AgentLaunch::harness("claude", output_format, vec!["stray".to_string()])
    }

    fn noop_kit() -> LaunchKit {
        let profile = AgentProfile::new(
            "launch".to_string(),
            command(AgentOutputFormat::Terminal),
            root().join("work"),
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

    /// Two skills (one name holding `:`) · two raw settings (「Default」 first) · two folder entries in a non-sorted plan
    /// order.
    fn real_kit() -> LaunchKit {
        let mut kit = empty_real_kit();
        kit.instructions_file = Some(vol().join("instructions.md"));
        kit.skills = vec![
            SkillRef {
                name: "alpha".to_string(),
                dir: library("alpha"),
            },
            SkillRef {
                name: "ns:beta".to_string(),
                dir: library("beta"),
            },
        ];
        kit.plan.raw_settings = vec![
            RawSetting {
                preset: "builtin".to_string(),
                source: "builtin".to_string(),
                line: None,
                value: json!({
                    "env": {"DISABLE_AUTOUPDATER": "1"},
                    "allowedMcpServers": [{"serverName": "engram"}],
                }),
            },
            RawSetting {
                preset: "later".to_string(),
                source: "later".to_string(),
                line: None,
                value: json!({
                    "allowedMcpServers": [],
                    "env": {"FOO": "x"},
                    "model": "opus",
                }),
            },
        ];
        kit.plan.folders = vec![
            root().join("rules").join("zeta"),
            root().join("rules").join("alpha"),
        ];
        kit
    }

    fn materialized(kit: &LaunchKit) -> (Result<LaunchArtifacts, String>, MemLaunchFs) {
        let fs = MemLaunchFs::default();
        let result = materialize(kit, &fs);
        (result, fs)
    }

    // ── materialize ──

    /// ★Writes land only in the volatile folder★: the merged settings file and one link per skill, whose target is the
    /// skill folder as given — called on the claude backend directly, so the confinement of the dispatch does not hide a
    /// stray write. The dispatch (with the confinement) admits the same layout.
    // TRD S25 §4 (agent backend — translation)
    #[test]
    fn a_real_kit_writes_the_merged_settings_and_skill_links_inside_the_volatile_folder_only() {
        let kit = real_kit();
        let fs = MemLaunchFs::default();
        let command = command(AgentOutputFormat::StreamJson);
        let artifacts = ClaudeBackend
            .materialize(
                &command,
                &kit,
                &root().join("work"),
                &fs,
                &CallCtx::capped(),
            )
            .map_err(|e| e.to_string())
            .unwrap();

        let settings = vol().join("settings.json");
        let alpha = vol().join("engram").join("skills").join("alpha");
        let beta = vol().join("engram").join("skills").join("ns-beta");
        assert_eq!(
            fs.paths(),
            vec![alpha.clone(), beta.clone(), settings.clone()]
        );
        assert!(fs.paths().iter().all(|p| p.starts_with(vol())));
        assert_eq!(fs.link_target(&alpha), Some(library("alpha")));
        assert_eq!(fs.link_target(&beta), Some(library("beta")));
        let merged = json!({
            "env": {"DISABLE_AUTOUPDATER": "1", "FOO": "x"},
            "allowedMcpServers": [{"serverName": "engram"}],
            "model": "opus",
        });
        assert_eq!(
            String::from_utf8(fs.file(&settings).unwrap()).unwrap(),
            format!("{merged:#}"),
            "pretty JSON of the attach-order merge — a later empty list keeps 「Default」's engram server"
        );

        assert_eq!(
            artifacts,
            LaunchArtifacts {
                real: true,
                args: Vec::new(),
                instructions_file: Some(vol().join("instructions.md")),
                skill_roots: vec![vol().join("engram")],
                settings_file: Some(settings),
                add_dirs: vec![
                    root().join("rules").join("zeta"),
                    root().join("rules").join("alpha")
                ],
                env: vec![(FOLDER_ENV.to_string(), "1".to_string())],
                config_args: Vec::new(),
                hook_args: Vec::new(),
                hook_config: None,
                hook_trust: Vec::new(),
                instructions_override: None,
                instructions_text: None,
                instructions_changed: false,
            }
        );

        let confined = MemLaunchFs::default();
        assert_eq!(
            crate::backend::materialize(
                crate::backend::native::native_harness(&command).expect("a native launch"),
                &command,
                &kit,
                &root().join("work"),
                &confined,
                &crate::backend::CallCtx::capped()
            )
            .map_err(|e| e.to_string()),
            Ok(artifacts)
        );
        assert_eq!(confined.paths(), fs.paths());
    }

    /// An empty real kit carries `real` only and writes nothing — even with a volatile folder. A Noop kit carries nothing.
    #[test]
    fn an_empty_real_kit_carries_real_only_and_writes_nothing() {
        let (result, fs) = materialized(&empty_real_kit());
        assert_eq!(
            result,
            Ok(LaunchArtifacts {
                real: true,
                ..LaunchArtifacts::default()
            })
        );
        assert!(fs.paths().is_empty());

        let (result, fs) = materialized(&noop_kit());
        assert_eq!(result, Ok(LaunchArtifacts::default()));
        assert!(fs.paths().is_empty());
    }

    /// The folder env pair comes only with ≥ 1 folder entry; a real kit that writes nothing needs no volatile folder.
    // ADR-0341
    #[test]
    fn the_folder_env_pair_comes_only_with_a_folder_entry() {
        let mut kit = noop_kit();
        kit.plan.real = true;
        kit.instructions_file = Some(vol().join("instructions.md"));
        kit.plan.folders = vec![root().join("rules").join("one")];
        let (result, fs) = materialized(&kit);
        let artifacts = result.unwrap();
        assert_eq!(
            artifacts.env,
            vec![(FOLDER_ENV.to_string(), "1".to_string())]
        );
        assert_eq!(artifacts.add_dirs, vec![root().join("rules").join("one")]);
        assert!(fs.paths().is_empty());

        kit.plan.folders.clear();
        let (result, _) = materialized(&kit);
        let artifacts = result.unwrap();
        assert!(artifacts.env.is_empty());
        assert!(artifacts.add_dirs.is_empty());
    }

    #[test]
    fn a_kit_that_needs_the_volatile_folder_without_one_fails_and_writes_nothing() {
        let mut skills_only = empty_real_kit();
        skills_only.volatile_dir = None;
        skills_only.skills = real_kit().skills;
        let mut settings_only = empty_real_kit();
        settings_only.volatile_dir = None;
        settings_only.plan.raw_settings = real_kit().plan.raw_settings;
        let mut hooks_only = empty_real_kit();
        hooks_only.volatile_dir = None;
        hooks_only.plan.hooks = vec![hook("notify", json!({"Stop": []}))];
        for kit in [skills_only, settings_only, hooks_only] {
            let (result, fs) = materialized(&kit);
            assert!(result.is_err(), "{:?}", kit.plan.raw_settings);
            assert!(fs.paths().is_empty());
        }
    }

    /// A hook component in the library folder `name` whose definition is `definition` (a JSON object).
    fn hook(name: &str, definition: Value) -> HookRef {
        let Value::Object(definition) = definition else {
            panic!("not an object: {definition}");
        };
        HookRef {
            path: format!("team/hooks/{name}"),
            dir: library(name),
            definition,
        }
    }

    /// The library folder `name` as the placeholder rewrite spells it — `/` separators.
    fn slashed(name: &str) -> String {
        library(name).to_string_lossy().replace('\\', "/")
    }

    /// ★Golden merged settings★ — the raw settings first (their own `hooks` group first in its event), then one layer
    /// per hook component in plan order with the placeholder rewritten to the hook folder; a component group identical
    /// to one already there is written once.
    // ADR-0328
    // ADR-0420
    #[test]
    fn hook_components_join_the_merged_settings_after_the_raw_settings() {
        let raw_group =
            json!({"matcher": "Bash", "hooks": [{"type": "command", "command": "echo raw"}]});
        let mut kit = real_kit();
        kit.plan.raw_settings[0].value["hooks"] = json!({ "PreToolUse": [raw_group.clone()] });
        kit.plan.hooks = vec![
            hook(
                "notify",
                json!({
                    "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/guard.js\"", "timeout": 30}]}],
                    "SessionStart": [{"hooks": [{"type": "command", "command": "node \"$CLAUDE_PLUGIN_ROOT/notify.js\" start"}]}],
                }),
            ),
            hook(
                "format",
                json!({ "PreToolUse": [
                    raw_group.clone(),
                    {"matcher": "Edit", "hooks": [{"type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/fmt.js\""}]},
                ] }),
            ),
        ];
        let (result, fs) = materialized(&kit);
        let artifacts = result.unwrap();

        let settings = vol().join("settings.json");
        assert_eq!(artifacts.settings_file, Some(settings.clone()));
        let notify = slashed("notify");
        let format = slashed("format");
        let merged = json!({
            "env": {"DISABLE_AUTOUPDATER": "1", "FOO": "x"},
            "allowedMcpServers": [{"serverName": "engram"}],
            "model": "opus",
            "hooks": {
                "PreToolUse": [
                    raw_group,
                    {"matcher": "Bash", "hooks": [{"type": "command", "command": format!("node \"{notify}/guard.js\""), "timeout": 30}]},
                    {"matcher": "Edit", "hooks": [{"type": "command", "command": format!("node \"{format}/fmt.js\"")}]},
                ],
                "SessionStart": [{"hooks": [{"type": "command", "command": format!("node \"{notify}/notify.js\" start")}]}],
            },
        });
        assert_eq!(
            String::from_utf8(fs.file(&settings).unwrap()).unwrap(),
            format!("{merged:#}")
        );
    }

    /// Hook components alone write the merged settings file — one `--settings` — with no raw setting.
    // ADR-0420
    #[test]
    fn hook_components_alone_write_the_settings_file() {
        let mut kit = empty_real_kit();
        kit.plan.hooks = vec![hook(
            "notify",
            json!({"Stop": [{"hooks": [{"type": "command", "command": "node ${CLAUDE_PLUGIN_ROOT}/x.js"}]}]}),
        )];
        let (result, fs) = materialized(&kit);
        let settings = vol().join("settings.json");
        assert_eq!(
            result,
            Ok(LaunchArtifacts {
                real: true,
                settings_file: Some(settings.clone()),
                ..LaunchArtifacts::default()
            })
        );
        assert_eq!(fs.paths(), vec![settings.clone()]);
        let written = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": format!("node {}/x.js", slashed("notify"))}]}]}});
        assert_eq!(
            String::from_utf8(fs.file(&settings).unwrap()).unwrap(),
            format!("{written:#}")
        );

        let spec = real_spec(
            AgentOutputFormat::StreamJson,
            SpawnMode::Fresh,
            None,
            &kit,
            Vec::new(),
        );
        let (_, args) = console_command(
            CLAUDE_PROGRAM,
            argv("--permission-mode bypassPermissions -p --input-format stream-json --output-format stream-json --replay-user-messages --verbose --include-partial-messages --session-id {SID} --system-prompt-snapshot off --settings {SETTINGS} stray"),
        );
        assert_eq!(spec.args, args);
    }

    /// A hook whose folder path the placeholder rewrite refuses fails the placement before any write.
    // ADR-0420
    #[test]
    fn a_hook_the_placeholder_rewrite_refuses_fails_before_any_write() {
        let mut kit = real_kit();
        kit.plan.hooks = vec![hook(
            "notify$$",
            json!({"Stop": [{"hooks": [{"type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/x.js\""}]}]}),
        )];
        let (result, fs) = materialized(&kit);
        let error = result.unwrap_err();
        assert!(error.contains("hook-path-unsafe"), "{error}");
        assert!(error.contains("team/hooks/notify$$"), "{error}");
        assert!(fs.paths().is_empty(), "{:?}", fs.paths());
    }

    /// Two skill names that become the same link name → `Err` before any write.
    // ADR-0316
    #[test]
    fn two_skills_on_one_link_name_fail_before_any_write() {
        let mut kit = real_kit();
        kit.skills = vec![
            SkillRef {
                name: "a:b".to_string(),
                dir: library("one"),
            },
            SkillRef {
                name: "a?b".to_string(),
                dir: library("two"),
            },
        ];
        let (result, fs) = materialized(&kit);
        let error = result.unwrap_err();
        assert!(error.contains("a?b"), "{error}");
        assert!(fs.paths().is_empty());

        kit.skills = vec![
            SkillRef {
                name: "Alpha".to_string(),
                dir: library("one"),
            },
            SkillRef {
                name: "alpha".to_string(),
                dir: library("two"),
            },
        ];
        let one_place = same_path(Path::new("Alpha"), Path::new("alpha"));
        let (result, fs) = materialized(&kit);
        assert_eq!(result.is_err(), one_place, "{result:?}");
        assert_eq!(fs.paths().is_empty(), one_place, "{:?}", fs.paths());
    }

    /// An empty skill name makes a link path with a trailing separator, which the confinement of the dispatch refuses.
    #[test]
    fn an_empty_skill_name_is_refused_by_the_confinement() {
        let mut kit = real_kit();
        kit.skills = vec![SkillRef {
            name: String::new(),
            dir: library("one"),
        }];
        let fs = MemLaunchFs::default();
        let result = crate::backend::materialize(
            crate::backend::native::native_harness(&command(AgentOutputFormat::Terminal))
                .expect("a native launch"),
            &command(AgentOutputFormat::Terminal),
            &kit,
            &root().join("work"),
            &fs,
            &crate::backend::CallCtx::capped(),
        )
        .map_err(|e| e.to_string());
        assert!(result.is_err(), "{result:?}");
    }

    /// ★Each path the argv carries passes the cmd guard★ — an unsafe instructions file, volatile folder (→ settings file ·
    /// plugin folder) or folder entry fails before any write.
    // ADR-0092
    // TRD S25 §1-5 (M8)
    #[test]
    fn a_cmd_unsafe_argv_path_fails_before_any_write() {
        let mut instructions = real_kit();
        instructions.instructions_file = Some(vol().join("in%structions.md"));
        let mut settings_volatile = real_kit();
        settings_volatile.skills.clear();
        settings_volatile.volatile_dir = Some(root().join("launch").join("a^1"));
        let mut plugin_volatile = real_kit();
        plugin_volatile.plan.raw_settings.clear();
        plugin_volatile.volatile_dir = Some(root().join("launch").join("a|1"));
        let mut folder = real_kit();
        folder.plan.folders.push(root().join("rules").join("R&D"));
        for kit in [instructions, settings_volatile, plugin_volatile, folder] {
            let (result, fs) = materialized(&kit);
            assert!(
                result.is_err(),
                "{:?} · {:?}",
                kit.volatile_dir,
                kit.plan.folders
            );
            assert!(fs.paths().is_empty(), "{:?}", fs.paths());
        }
    }

    /// A failed write of the merged settings fails the placement (no warn-and-continue — without it the engram MCP
    /// server permission is gone).
    // ADR-0328
    #[test]
    fn a_failed_settings_write_fails_the_placement() {
        struct RefusesFiles(MemLaunchFs);
        impl LaunchFs for RefusesFiles {
            fn write_file(&self, _path: &Path, _bytes: &[u8]) -> io::Result<()> {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            }
            fn link_dir(&self, link: &Path, target: &Path) -> io::Result<()> {
                self.0.link_dir(link, target)
            }
            fn exists(&self, path: &Path) -> bool {
                self.0.exists(path)
            }
            fn is_link(&self, path: &Path) -> io::Result<bool> {
                self.0.is_link(path)
            }
        }
        let fs = RefusesFiles(MemLaunchFs::default());
        let error = materialize(&real_kit(), &fs).unwrap_err();
        assert!(error.contains("settings.json"), "{error}");
    }

    // ── argv ──

    const SID: Uuid = Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);

    fn endpoint() -> ControlEndpoint {
        ControlEndpoint {
            agent_id: Uuid::nil(),
            epoch: 1,
            url: "http://127.0.0.1:54321/mcp".to_string(),
            token: "deadbeef".to_string(),
            config_path: Some(root().join("data").join("mcp.json")),
            send_exe: None,
            grants: vec![ToolGrant::Mcp {
                server: "engram".to_string(),
                tool: "eg_send".to_string(),
            }],
            mail_allowed: false,
        }
    }

    fn real_spec(
        output_format: AgentOutputFormat,
        mode: SpawnMode,
        control: Option<ControlEndpoint>,
        kit: &LaunchKit,
        profile_env: Vec<(String, String)>,
    ) -> CommandSpec {
        let (artifacts, _) = materialized(kit);
        ClaudeBackend
            .build_spec(
                &command(output_format),
                mode,
                Some(SessionId::from(SID)),
                None,
                root().join("work"),
                profile_env,
                control,
                &artifacts.unwrap(),
                &CallCtx::capped(),
            )
            .expect("a native harness builds its spec")
    }

    /// `template` split on spaces, with each `{NAME}` replaced by its path (paths may hold spaces).
    fn argv(template: &str) -> Vec<String> {
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        template
            .split(' ')
            .map(|word| match word {
                "{ZETA}" => path(root().join("rules").join("zeta")),
                "{ALPHA}" => path(root().join("rules").join("alpha")),
                "{SID}" => SID.to_string(),
                "{MCP}" => path(root().join("data").join("mcp.json")),
                "{INSTRUCTIONS}" => path(vol().join("instructions.md")),
                "{PLUGIN}" => path(vol().join("engram")),
                "{SETTINGS}" => path(vol().join("settings.json")),
                other => other.to_string(),
            })
            .collect()
    }

    /// ★Real-material argv golden★ — both modes × Fresh/Resume × control/none:
    /// - `--add-dir` pairs in plan order, first, so the always-present `--permission-mode` ends the variadic group and a
    ///   bare `extra_args` value (`stray`) never joins it;
    /// - the merged instructions + `--system-prompt-snapshot off`;
    /// - `--plugin-dir` + one `--settings`; `--allowedTools` last; no `--model` (the model rides in the merged settings).
    // ADR-0316
    // ADR-0328
    // ADR-0341
    // TRD S25 §4 (agent backend — translation · folder entries)
    #[test]
    fn real_materials_produce_the_pinned_claude_argv() {
        const JSON: &str = "-p --input-format stream-json --output-format stream-json --replay-user-messages --verbose --include-partial-messages";
        let cases: Vec<(AgentOutputFormat, SpawnMode, bool, String)> = vec![
            (
                AgentOutputFormat::StreamJson,
                SpawnMode::Fresh,
                true,
                format!("--add-dir {{ZETA}} --add-dir {{ALPHA}} --permission-mode bypassPermissions {JSON} --session-id {{SID}} --mcp-config {{MCP}} --append-system-prompt-file {{INSTRUCTIONS}} --system-prompt-snapshot off --plugin-dir {{PLUGIN}} --settings {{SETTINGS}} stray --disallowedTools SendMessage --allowedTools mcp__engram__eg_send"),
            ),
            (
                AgentOutputFormat::StreamJson,
                SpawnMode::Fresh,
                false,
                format!("--add-dir {{ZETA}} --add-dir {{ALPHA}} --permission-mode bypassPermissions {JSON} --session-id {{SID}} --append-system-prompt-file {{INSTRUCTIONS}} --system-prompt-snapshot off --plugin-dir {{PLUGIN}} --settings {{SETTINGS}} stray"),
            ),
            (
                AgentOutputFormat::StreamJson,
                SpawnMode::Resume,
                true,
                format!("--add-dir {{ZETA}} --add-dir {{ALPHA}} --permission-mode bypassPermissions {JSON} --resume {{SID}} --mcp-config {{MCP}} --append-system-prompt-file {{INSTRUCTIONS}} --system-prompt-snapshot off --plugin-dir {{PLUGIN}} --settings {{SETTINGS}} stray --disallowedTools SendMessage --allowedTools mcp__engram__eg_send"),
            ),
            (
                AgentOutputFormat::StreamJson,
                SpawnMode::Resume,
                false,
                format!("--add-dir {{ZETA}} --add-dir {{ALPHA}} --permission-mode bypassPermissions {JSON} --resume {{SID}} --append-system-prompt-file {{INSTRUCTIONS}} --system-prompt-snapshot off --plugin-dir {{PLUGIN}} --settings {{SETTINGS}} stray"),
            ),
        ];
        let kit = real_kit();
        for (output_format, mode, control, template) in cases {
            let spec = real_spec(
                output_format.clone(),
                mode,
                control.then(endpoint),
                &kit,
                Vec::new(),
            );
            let (program, args) = console_command(CLAUDE_PROGRAM, argv(&template));
            let case = format!("{output_format:?} · {mode:?} · control {control}");
            assert_eq!(spec.program, program, "{case}");
            assert_eq!(spec.args, args, "{case}");
            assert!(!spec.args.iter().any(|a| a == "--model"), "{case}");
        }
    }

    /// A real kit with no materials only turns the snapshot off; nothing else appears.
    // ADR-0316
    // ADR-0328
    #[test]
    fn an_empty_real_kit_only_turns_the_snapshot_off() {
        let spec = real_spec(
            AgentOutputFormat::StreamJson,
            SpawnMode::Fresh,
            Some(endpoint()),
            &empty_real_kit(),
            Vec::new(),
        );
        let (_, args) = console_command(
            CLAUDE_PROGRAM,
            argv("--permission-mode bypassPermissions -p --input-format stream-json --output-format stream-json --replay-user-messages --verbose --include-partial-messages --session-id {SID} --mcp-config {MCP} --system-prompt-snapshot off stray --disallowedTools SendMessage --allowedTools mcp__engram__eg_send"),
        );
        assert_eq!(spec.args, args);
    }

    /// ★The folder env var overrides a profile value★ (the stated exception to profile-wins) — exact key and a case
    /// variant (one key on Windows); without a folder entry the profile value stays and nothing is added.
    // ADR-0341
    // TRD S25 §1-5 (Plan and artifacts)
    #[test]
    fn the_folder_env_var_overrides_a_profile_value_only_with_a_folder_entry() {
        for profile_key in [FOLDER_ENV.to_string(), FOLDER_ENV.to_ascii_lowercase()] {
            let profile_env = vec![
                (profile_key.clone(), "0".to_string()),
                ("KEEP".to_string(), "k".to_string()),
            ];
            let spec = real_spec(
                AgentOutputFormat::StreamJson,
                SpawnMode::Fresh,
                None,
                &real_kit(),
                profile_env.clone(),
            );
            let folder_vars: Vec<&(String, String)> = spec
                .env
                .iter()
                .filter(|(k, _)| env_key_eq(k, FOLDER_ENV))
                .collect();
            assert_eq!(
                folder_vars,
                vec![&(FOLDER_ENV.to_string(), "1".to_string())],
                "{profile_key}"
            );
            assert!(spec.env.contains(&("KEEP".to_string(), "k".to_string())));

            let mut no_folder = real_kit();
            no_folder.plan.folders.clear();
            let spec = real_spec(
                AgentOutputFormat::StreamJson,
                SpawnMode::Fresh,
                None,
                &no_folder,
                profile_env,
            );
            assert!(spec.env.contains(&(profile_key.clone(), "0".to_string())));
            assert!(!spec
                .env
                .contains(&(FOLDER_ENV.to_string(), "1".to_string())));
            assert!(!spec.args.iter().any(|a| a == "--add-dir"));
        }
    }

    // ── the settings merge ─────────────────────────────────────────────────────────────────

    fn merged(layers: &[Value]) -> Value {
        let refs: Vec<&Value> = layers.iter().collect();
        merge(&refs)
    }

    /// The merge tables — `(name, layers, merged value)`.
    fn merge_cases() -> Vec<(&'static str, Vec<Value>, Value)> {
        vec![
            ("no layer", vec![], json!({})),
            (
                "one layer keeps its non-list values as they are",
                vec![json!({"model": "opus", "env": {"A": "1"}, "n": null})],
                json!({"model": "opus", "env": {"A": "1"}, "n": null}),
            ),
            (
                "a repeat inside one layer's list is dropped — first occurrence kept",
                vec![json!({"l": [1, 2, 1], "env": {"deep": ["x", "x"]}})],
                json!({"l": [1, 2], "env": {"deep": ["x"]}}),
            ),
            (
                "a list in a later layer that meets nothing is deduplicated too",
                vec![json!({"a": 1}), json!({"l": ["b", "b"]})],
                json!({"a": 1, "l": ["b"]}),
            ),
            (
                "a list that replaces a mismatched type is deduplicated too",
                vec![json!({"k": "flat"}), json!({"k": ["b", "b"]})],
                json!({"k": ["b"]}),
            ),
            (
                "list items are compared whole, not entered",
                vec![json!({"l": [{"x": [1, 1]}, {"x": [1, 1]}]})],
                json!({"l": [{"x": [1, 1]}]}),
            ),
            (
                "a later scalar wins",
                vec![json!({"model": "opus"}), json!({"model": "sonnet"})],
                json!({"model": "sonnet"}),
            ),
            (
                "a later null wins",
                vec![json!({"model": "opus"}), json!({"model": null})],
                json!({"model": null}),
            ),
            (
                "a later null at a list key replaces the list",
                vec![json!({"l": ["a"]}), json!({"l": null})],
                json!({"l": null}),
            ),
            (
                "objects merge recursively",
                vec![
                    json!({"env": {"A": "1", "B": "1"}, "permissions": {"deny": ["x"], "mode": "a"}}),
                    json!({"env": {"B": "2", "C": "3"}, "permissions": {"mode": "b"}}),
                ],
                json!({"env": {"A": "1", "B": "2", "C": "3"}, "permissions": {"deny": ["x"], "mode": "b"}}),
            ),
            (
                "lists concatenate in attach order",
                vec![
                    json!({"l": ["a", "b"]}),
                    json!({"l": ["c"]}),
                    json!({"l": ["d"]}),
                ],
                json!({"l": ["a", "b", "c", "d"]}),
            ),
            (
                "a repeated value stays once — first occurrence, over the whole list",
                vec![json!({"l": ["a", "b", "a"]}), json!({"l": ["c", "b", "c"]})],
                json!({"l": ["a", "b", "c"]}),
            ),
            (
                "repeated objects in a list compare by value",
                vec![
                    json!({"l": [{"x": 1, "y": 2}]}),
                    json!({"l": [{"y": 2, "x": 1}, {"x": 2}]}),
                ],
                json!({"l": [{"x": 1, "y": 2}, {"x": 2}]}),
            ),
            (
                "a type mismatch takes the later value — list then object",
                vec![json!({"k": ["a"]}), json!({"k": {"a": 1}})],
                json!({"k": {"a": 1}}),
            ),
            (
                "a type mismatch takes the later value — object then scalar",
                vec![json!({"k": {"a": 1}}), json!({"k": "flat"})],
                json!({"k": "flat"}),
            ),
            (
                "a non-object layer replaces everything before it",
                vec![json!({"a": 1}), json!(["x"])],
                json!(["x"]),
            ),
            (
                "two whole list layers concatenate",
                vec![json!(["x", "y"]), json!(["y", "z"])],
                json!(["x", "y", "z"]),
            ),
            (
                "an object layer after a non-object one replaces it",
                vec![json!("x"), json!({"a": 1})],
                json!({"a": 1}),
            ),
        ]
    }

    #[test]
    fn merge_follows_the_claude_rule() {
        for (name, layers, expected) in merge_cases() {
            assert_eq!(merged(&layers), expected, "{name}");
        }
    }

    #[test]
    fn a_later_empty_allowed_mcp_servers_does_not_remove_engram_from_the_default_preset() {
        let default_preset = json!({
            "env": {"DISABLE_AUTOUPDATER": "1"},
            "allowedMcpServers": [{"serverName": "engram"}],
        });
        let later = json!({"allowedMcpServers": [], "model": "opus"});
        assert_eq!(
            merged(&[default_preset, later]),
            json!({
                "env": {"DISABLE_AUTOUPDATER": "1"},
                "allowedMcpServers": [{"serverName": "engram"}],
                "model": "opus",
            })
        );
    }

    #[test]
    fn a_later_list_adds_to_the_default_preset_list() {
        let default_preset = json!({"allowedMcpServers": [{"serverName": "engram"}]});
        let later =
            json!({"allowedMcpServers": [{"serverName": "other"}, {"serverName": "engram"}]});
        assert_eq!(
            merged(&[default_preset, later]),
            json!({"allowedMcpServers": [{"serverName": "engram"}, {"serverName": "other"}]})
        );
    }
}
