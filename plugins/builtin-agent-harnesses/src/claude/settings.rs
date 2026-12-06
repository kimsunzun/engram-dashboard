//! The claude settings checks — what claude loads and refuses at launch, pure over the records the host passes in — and
//! [`merge`], the merge of the one `--settings` file. A port of the agent crate's native claude settings view, which left
//! in S52.3b chunk 7c — its answers stay as the frozen `harness-golden/settings.json` that `tests/golden.rs` replays (the
//! native chat path keeps its own copy of the merge, agent `backend/claude/launch.rs`).
// ADR-0328
// ADR-0334
// ADR-0341
// ADR-0420

use std::collections::HashMap;

use engram_dashboard_agent_harness_api::{
    FolderEntry, FolderListing, FolderLoad, FolderLoadKind, FolderLoadSet, FolderUnsure,
    FrontMatterError as WitFrontMatterError, InstructionLoad, ModeLoads, NativeSkillRoots,
    NoticeCodes, Reason, SkillFormat, UnsureWhy,
};
use serde_json::{Map, Value};

use crate::frontmatter::{FrontMatterError, FrontMatterParser, SubagentFrontMatter};
use crate::os::{path_is_cli_safe, Os};

/// Characters whose NFKC form contains `:` (Unicode 16.0) — claude refuses a subagent `name` that contains `:` after
/// NFKC normalization (claude 2.1.284 binary).
const NFKC_COLONS: [char; 5] = [':', '\u{2A74}', '\u{FE13}', '\u{FE55}', '\u{FF1A}'];

/// Hook components load in both modes — one layer of the merged settings each.
// ADR-0420
pub fn loads() -> ModeLoads {
    ModeLoads {
        instructions: InstructionLoad::All,
        skills: true,
        hooks: true,
    }
}

/// claude derives a skill's name from its folder itself, so no name is an error here.
pub fn accepts_skill_name() -> bool {
    true
}

/// Each folder entry goes on the claude command line as `--add-dir <folder>`, and claude runs through the Windows
/// console wrapping.
// ADR-0341
pub fn folder_entry_blocks(folder: &str) -> bool {
    !path_is_cli_safe(folder)
}

/// claude takes its working folder from the spawn, never from its command line.
// ADR-0353
pub fn working_folder_blocks() -> Option<Reason> {
    None
}

/// claude loads every material in both modes and reads its folder entries itself — nothing to tell.
// ADR-0420
pub fn notice_codes() -> NoticeCodes {
    NoticeCodes::default()
}

/// claude loads a library skill from its placed folder without a format check of ours.
pub fn skill_format() -> SkillFormat {
    SkillFormat::NotChecked
}

/// The raw claude value goes into the merged `--settings` file, never onto the command line.
// ADR-0328
pub fn command_line_args() -> Result<Vec<String>, Reason> {
    Ok(Vec::new())
}

/// No claude command-line budget is claimed, and the line raises no notice.
pub fn command_line_fits() -> Result<Vec<Reason>, Reason> {
    Ok(Vec::new())
}

/// No same-name notice for claude, so no native skill folders to look at.
pub fn native_skill_roots() -> NativeSkillRoots {
    NativeSkillRoots::default()
}

/// claude gets no extra skill root from Engram (its skills ride in as a plugin folder), so it predicts none.
pub fn root_skills() -> FolderLoadSet {
    FolderLoadSet::default()
}

/// claude gets each folder entry as `--add-dir` and reads it itself.
// ADR-0341
pub fn folder_listing_at_launch() -> bool {
    false
}

/// claude takes the merged instructions with `--append-system-prompt-file`, which appends to its own prompt.
// ADR-0387
pub fn instructions_append() -> bool {
    true
}

/// A prediction of what claude loads from an `--add-dir` folder with `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=1`
/// under its default loading conditions — modelled on claude 2.1.284, not exact for other versions: `CLAUDE.md` ·
/// `.claude/CLAUDE.md` · `CLAUDE.local.md` · `.claude/rules/**/*.md` without `paths:` · `.claude/skills/*/SKILL.md`
/// without `paths:` · `.claude/agents/**/*.md` with a valid `name` and `description` · `.claude/commands/**/*.md`.
///
/// Only clear cases are predicted: a file whose answer depends on claude's finer front-matter or content rules goes to
/// `unsure`. The same set is predicted for both modes. claude's size caps and the skill folder names it reserves are not
/// modelled. Fixed folder and file names compare by the OS path rule; the `.md` suffix of walked files compares exactly,
/// as claude's walker does. A file's text comes from the listing (`texts`); a listed file without one is unreadable.
// ADR-0341
pub fn folder_load_set(
    os: Os,
    folder: &FolderListing,
    parser: &dyn FrontMatterParser,
) -> FolderLoadSet {
    // One map, built once (the first text for a path wins, as a search from the front would find it): a search per
    //   listed file was quadratic in the listing, and fuel traps count toward disabling the plugin.
    let mut texts: HashMap<&str, &Result<String, String>> =
        HashMap::with_capacity(folder.texts.len());
    for text in &folder.texts {
        texts.entry(text.path.as_str()).or_insert(&text.text);
    }
    let read = |path: &str| -> Result<&str, String> {
        match texts.get(path) {
            Some(text) => text.as_deref().map_err(String::clone),
            None => Err("the host passed no text for this file".to_owned()),
        }
    };
    let skill_files_per_command_folder = skill_files_per_command_folder(os, &folder.entries);
    let mut set = FolderLoadSet::default();
    for entry in &folder.entries {
        let file = match entry {
            FolderEntry::File(file) => file,
            FolderEntry::UnenteredLink(link) => {
                if let Some(kind) = link_kind(os, link) {
                    set.unsure.push(FolderUnsure {
                        path: link.clone(),
                        kind,
                        why: UnsureWhy::Link,
                    });
                }
                continue;
            }
        };
        let Some(kind) = native_kind(os, file) else {
            continue;
        };
        let decided = if kind == FolderLoadKind::Command {
            decide_command(os, file, &skill_files_per_command_folder)
        } else {
            decide(kind, read(file), parser)
        };
        match decided {
            Ok(true) => set.loads.push(FolderLoad {
                path: file.clone(),
                kind,
            }),
            Ok(false) => {}
            Err(why) => set.unsure.push(FolderUnsure {
                path: file.clone(),
                kind: Some(kind),
                why,
            }),
        }
    }
    set
}

/// Whether claude loads one native file of `kind` other than a command — `Err` = not predicted.
fn decide(
    kind: FolderLoadKind,
    text: Result<&str, String>,
    parser: &dyn FrontMatterParser,
) -> Result<bool, UnsureWhy> {
    let text = text.map_err(UnsureWhy::Unreadable)?;
    if kind == FolderLoadKind::Instructions {
        // claude skips a memory file with no content.
        return if may_be_blank(text) {
            Err(UnsureWhy::EmptyBody)
        } else {
            Ok(true)
        };
    }
    let (block, body) = split_front_matter(text)?;
    match kind {
        FolderLoadKind::Rule => {
            // claude's docs say it ignores unparseable rule front matter and loads the rule; ours is a different YAML
            // parser, so a failure here does not prove claude fails too — the rule stays unsure.
            let paths = match block {
                Some(block) => parser.paths(block).map_err(in_file)?.paths,
                None => None,
            };
            // A conditional rule loads only when claude touches a matching file under its cwd — never from an added
            // folder.
            if rule_is_conditional(paths.as_ref())? {
                return Ok(false);
            }
            // claude skips a rule with no content left after it strips HTML comments.
            if may_be_blank(body) {
                return Err(UnsureWhy::EmptyBody);
            }
            Ok(true)
        }
        FolderLoadKind::Skill => {
            let paths = match block {
                Some(block) => parser.paths(block).map_err(in_file)?.paths,
                None => None,
            };
            // claude holds a skill with `paths` back as conditional at start.
            match paths {
                Some(_) => Err(UnsureWhy::UnclearPaths),
                None => Ok(true),
            }
        }
        _ => {
            let subagent = match block {
                Some(block) => parser.subagent(block).map_err(in_file)?,
                None => SubagentFrontMatter::default(),
            };
            if !subagent_is_valid(&subagent) {
                return Ok(false);
            }
            if has_hook_keys(&subagent) {
                return Err(UnsureWhy::HookKeys);
            }
            Ok(true)
        }
    }
}

/// Whether claude loads one command file. claude 2.1.284 keeps, per folder, only the file named `skill.md` (ASCII
/// case-insensitive) when the folder holds one and drops its other files; such folders are kept to the clear case: the
/// single skill file loads, its siblings and several skill files are unsure.
fn decide_command(
    os: Os,
    file: &str,
    skill_files_per_command_folder: &HashMap<Vec<&str>, usize>,
) -> Result<bool, UnsureWhy> {
    let Some(&skill_files) =
        parent_parts(os, file).and_then(|folder| skill_files_per_command_folder.get(&folder))
    else {
        return Ok(true);
    };
    if skill_files == 1 && is_skill_file_name(os, file) {
        Ok(true)
    } else {
        Err(UnsureWhy::SkillFileInCommandFolder)
    }
}

/// Command folder (its components, compared exactly as `Path` equality does) → how many listed command files in it are
/// named `skill.md` (ASCII case-insensitive).
fn skill_files_per_command_folder(os: Os, entries: &[FolderEntry]) -> HashMap<Vec<&str>, usize> {
    let mut counts = HashMap::new();
    for entry in entries {
        if let FolderEntry::File(file) = entry {
            if native_kind(os, file) == Some(FolderLoadKind::Command)
                && is_skill_file_name(os, file)
            {
                if let Some(folder) = parent_parts(os, file) {
                    *counts.entry(folder).or_insert(0) += 1;
                }
            }
        }
    }
    counts
}

/// The components of a listed file's folder.
fn parent_parts(os: Os, file: &str) -> Option<Vec<&str>> {
    let mut parts = os.normal_parts(file)?;
    parts.pop()?;
    Some(parts)
}

fn is_skill_file_name(os: Os, file: &str) -> bool {
    os.normal_parts(file)
        .and_then(|parts| parts.last().copied())
        .is_some_and(|name| name.eq_ignore_ascii_case("skill.md"))
}

/// The keys claude reads as subagent hooks.
const HOOK_KEYS: [&str; 3] = ["hooks", "PreToolUse", "PermissionRequest"];

/// Top-level keys whose values are not searched for nested hook keys — their own shapes hold such names legitimately.
const HOOK_SEARCH_SKIPPED: [&str; 4] = ["hooks", "metadata", "mcpServers", "lspServers"];

/// How deep inside another top-level key's value a hook key still counts (each object or list is one level).
const HOOK_SEARCH_DEPTH: u32 = 3;

/// A top-level hook key, or a hook key nested within [`HOOK_SEARCH_DEPTH`] levels of any other top-level key except
/// [`HOOK_SEARCH_SKIPPED`] — claude may refuse such a subagent.
fn has_hook_keys(front_matter: &SubagentFrontMatter) -> bool {
    front_matter.has_hooks
        || front_matter.has_pre_tool_use
        || front_matter.has_permission_request
        || front_matter
            .other
            .iter()
            .filter(|(key, _)| !HOOK_SEARCH_SKIPPED.contains(&key.as_str()))
            .any(|(_, value)| holds_hook_key(value, 1))
}

fn holds_hook_key(value: &Value, depth: u32) -> bool {
    if depth > HOOK_SEARCH_DEPTH {
        return false;
    }
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            HOOK_KEYS.contains(&key.as_str()) || holds_hook_key(value, depth + 1)
        }),
        Value::Array(items) => items.iter().any(|item| holds_hook_key(item, depth + 1)),
        _ => false,
    }
}

/// Whether `text` is blank, or may be blank once claude strips `<!--…-->` comments (an unclosed `<!--` counts as
/// may-be-blank).
fn may_be_blank(text: &str) -> bool {
    let mut rest = text;
    let mut kept = String::new();
    while let Some(open) = rest.find("<!--") {
        kept.push_str(&rest[..open]);
        let Some(close) = rest[open + 4..].find("-->") else {
            return true;
        };
        rest = &rest[open + 4 + close + 3..];
    }
    kept.push_str(rest);
    kept.trim().is_empty()
}

/// A parser error with its line moved from the front-matter text to the file — the text starts on file line 2, right
/// after the opening `---`.
fn in_file(error: FrontMatterError) -> UnsureWhy {
    UnsureWhy::FrontMatter(WitFrontMatterError {
        message: error.message,
        line: error.line.map(|line| line.saturating_add(1)),
    })
}

/// `Ok(false)` = no `paths` (or `null`) — the rule loads. `Ok(true)` = a plain list of path globs with at least one that
/// is not a match-everything `**` — the rule is conditional. `Err` = any other value: claude itself flattens the
/// value, splits strings at top-level commas, expands braces and strips a trailing `/**`, which is not modelled here.
fn rule_is_conditional(paths: Option<&Value>) -> Result<bool, UnsureWhy> {
    let items: Vec<&Value> = match paths {
        None => return Ok(false),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(item) => vec![item],
    };
    let mut globs = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(glob)
                if !glob.trim().is_empty()
                    && glob.trim() == glob
                    && !glob.contains([',', '{', '}']) =>
            {
                globs.push(glob.as_str())
            }
            _ => return Err(UnsureWhy::UnclearPaths),
        }
    }
    let narrows = |glob: &&str| {
        let stem = glob.strip_suffix("/**").unwrap_or(glob);
        !stem.is_empty() && stem != "**"
    };
    if globs.iter().any(narrows) {
        Ok(true)
    } else {
        Err(UnsureWhy::UnclearPaths)
    }
}

/// claude 2.1.284 drops a subagent file unless `name` and `description` are non-empty strings, and drops a `name` that
/// starts with `-` or contains `:` after NFKC normalization.
fn subagent_is_valid(front_matter: &SubagentFrontMatter) -> bool {
    let text = |value: &Option<Value>| match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let (Some(name), Some(_)) = (text(&front_matter.name), text(&front_matter.description)) else {
        return false;
    };
    !name.starts_with('-') && !name.contains(NFKC_COLONS)
}

/// The claude settings merge, in attach order: objects merge key by key recursively · two lists in the same place are
/// concatenated · any other pair, a type mismatch included, takes the later value. Every list in the result (reached
/// through objects) holds each value once — the first occurrence stays. No layer = an empty object.
// ADR-0328
pub(super) fn merge(layers: &[&Value]) -> Value {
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

/// claude's walkers keep a file when its name ends with `.md` — a plain, case-sensitive string test.
fn is_md(part: &str) -> bool {
    part.ends_with(".md")
}

/// Which native item a listed file is — `None` = claude does not load it from an added folder.
fn native_kind(os: Os, file: &str) -> Option<FolderLoadKind> {
    let parts = os.normal_parts(file)?;
    let is = |part: &str, name: &str| os.same_path(part, name);
    match parts.as_slice() {
        [name] if is(name, "CLAUDE.md") || is(name, "CLAUDE.local.md") => {
            Some(FolderLoadKind::Instructions)
        }
        [dir, name] if is(dir, ".claude") && is(name, "CLAUDE.md") => {
            Some(FolderLoadKind::Instructions)
        }
        [dir, sub, rest @ .., name] if is(dir, ".claude") => {
            // A skill's `SKILL.md` is opened by a joined path; the other folders are walked for `.md` files.
            if is(sub, "skills") {
                (rest.len() == 1 && is(name, "SKILL.md")).then_some(FolderLoadKind::Skill)
            } else if !is_md(name) {
                None
            } else if is(sub, "rules") {
                Some(FolderLoadKind::Rule)
            } else if is(sub, "agents") {
                Some(FolderLoadKind::Agent)
            } else if is(sub, "commands") {
                Some(FolderLoadKind::Command)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// What an unfollowed link could hold that claude loads — `None` = nothing claude loads; `Some(None)` = items of several
/// kinds (the `.claude` folder itself).
fn link_kind(os: Os, link: &str) -> Option<Option<FolderLoadKind>> {
    let parts = os.normal_parts(link)?;
    let is = |part: &str, name: &str| os.same_path(part, name);
    let kind = match parts.as_slice() {
        [name] if is(name, ".claude") => return Some(None),
        [name] if is(name, "CLAUDE.md") || is(name, "CLAUDE.local.md") => {
            FolderLoadKind::Instructions
        }
        [dir, name] if is(dir, ".claude") && is(name, "CLAUDE.md") => FolderLoadKind::Instructions,
        [dir, sub, rest @ ..] if is(dir, ".claude") => {
            if is(sub, "rules") {
                FolderLoadKind::Rule
            } else if is(sub, "agents") {
                FolderLoadKind::Agent
            } else if is(sub, "commands") {
                FolderLoadKind::Command
            } else if is(sub, "skills")
                && match rest {
                    [] | [_] => true,
                    [_, name] => is(name, "SKILL.md"),
                    _ => false,
                }
            {
                FolderLoadKind::Skill
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(Some(kind))
}

/// A file's front matter and body, after a leading UTF-8 BOM: the front matter = the text between a leading `---` line
/// and the next `---` line, the body = what follows that closing line. No front matter = `None` and the whole text is
/// the body; a front matter of only whitespace = `None`.
///
/// `Err(DashesInFrontMatter)` = an opening `---` line whose front matter holds `---` before a whole closing line, or
/// that never closes while `---` follows somewhere — claude closes its front matter at the first `---`, even in the
/// middle of a line.
fn split_front_matter(text: &str) -> Result<(Option<&str>, &str), UnsureWhy> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let is_fence = |line: &str| line.trim_end() == "---";
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|first| is_fence(first)) else {
        return Ok((None, text));
    };
    let start = first.len();
    let mut end = start;
    for line in lines {
        if is_fence(line) {
            let block = &text[start..end];
            if block.contains("---") {
                return Err(UnsureWhy::DashesInFrontMatter);
            }
            let body = &text[end + line.len()..];
            return Ok(((!block.trim().is_empty()).then_some(block), body));
        }
        end += line.len();
    }
    if text[start..].contains("---") {
        return Err(UnsureWhy::DashesInFrontMatter);
    }
    Ok((None, text))
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::FileText;
    use serde_json::json;

    use super::*;
    use crate::frontmatter::YamlFrontMatter;

    fn listing(files: &[(&str, &str)]) -> FolderListing {
        FolderListing {
            entries: files
                .iter()
                .map(|(path, _)| FolderEntry::File((*path).to_owned()))
                .collect(),
            texts: files
                .iter()
                .map(|(path, text)| FileText {
                    path: (*path).to_owned(),
                    text: Ok((*text).to_owned()),
                })
                .collect(),
        }
    }

    #[test]
    fn the_merge_concatenates_lists_once_and_later_scalars_win() {
        let merged = merge(&[
            &json!({ "a": [1, 2, 2], "b": { "c": 1 }, "d": [1] }),
            &json!({ "a": [2, 3], "b": { "e": 2 }, "d": null }),
        ]);
        assert_eq!(
            merged,
            json!({ "a": [1, 2, 3], "b": { "c": 1, "e": 2 }, "d": null })
        );
        assert_eq!(merge(&[]), json!({}));
    }

    #[test]
    fn the_load_set_reads_memory_rules_skills_agents_and_commands() {
        let set = folder_load_set(
            Os::Windows,
            &listing(&[
                ("claude.md", "# rules"),
                (r".claude\rules\a.md", "body"),
                (".claude/rules/c.md", "---\npaths:\n  - src/**\n---\nbody"),
                (".claude/skills/s/SKILL.md", "---\nname: s\n---\n"),
                (
                    ".claude/agents/ok.md",
                    "---\nname: helper\ndescription: helps\n---\n",
                ),
                (
                    ".claude/agents/bad.md",
                    "---\nname: 'a:b'\ndescription: d\n---\n",
                ),
                (".claude/commands/grp/skill.md", "x"),
                (".claude/commands/grp/other.md", "x"),
                ("AGENTS.md", "x"),
            ]),
            &YamlFrontMatter,
        );
        let loads: Vec<(&str, FolderLoadKind)> = set
            .loads
            .iter()
            .map(|l| (l.path.as_str(), l.kind))
            .collect();
        assert_eq!(
            loads,
            [
                ("claude.md", FolderLoadKind::Instructions),
                (r".claude\rules\a.md", FolderLoadKind::Rule),
                (".claude/skills/s/SKILL.md", FolderLoadKind::Skill),
                (".claude/agents/ok.md", FolderLoadKind::Agent),
                (".claude/commands/grp/skill.md", FolderLoadKind::Command),
            ]
        );
        assert_eq!(set.unsure.len(), 1);
        assert_eq!(set.unsure[0].why, UnsureWhy::SkillFileInCommandFolder);
    }

    #[test]
    fn a_file_without_text_is_unreadable_and_a_link_is_unsure() {
        let folder = FolderListing {
            entries: vec![
                FolderEntry::File("CLAUDE.md".to_owned()),
                FolderEntry::UnenteredLink(".claude".to_owned()),
                FolderEntry::UnenteredLink("docs".to_owned()),
            ],
            texts: vec![],
        };
        let set = folder_load_set(Os::Linux, &folder, &YamlFrontMatter);
        assert_eq!(
            set.unsure,
            [
                FolderUnsure {
                    path: "CLAUDE.md".to_owned(),
                    kind: Some(FolderLoadKind::Instructions),
                    why: UnsureWhy::Unreadable("the host passed no text for this file".to_owned()),
                },
                FolderUnsure {
                    path: ".claude".to_owned(),
                    kind: None,
                    why: UnsureWhy::Link,
                },
            ]
        );
    }

    /// A large listing (50,000 files) loads every file and leaves none unsure. On the host this checks the result, not
    /// the running time.
    #[test]
    fn a_large_listing_loads_every_file() {
        let files: Vec<(String, String)> = (0..50_000)
            .map(|i| (format!(".claude/rules/r{i}.md"), format!("rule {i}")))
            .collect();
        let pairs: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let set = folder_load_set(Os::Linux, &listing(&pairs), &YamlFrontMatter);
        assert_eq!(set.loads.len(), files.len());
        assert!(set.unsure.is_empty());
    }

    #[test]
    fn fixed_names_follow_the_os_case_rule() {
        assert_eq!(
            native_kind(Os::Windows, ".CLAUDE/Rules/a.md"),
            Some(FolderLoadKind::Rule)
        );
        assert_eq!(native_kind(Os::Linux, ".CLAUDE/Rules/a.md"), None);
        assert_eq!(native_kind(Os::Windows, ".claude/rules/a.MD"), None);
    }
}
