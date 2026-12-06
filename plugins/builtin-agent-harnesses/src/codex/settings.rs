//! The codex settings checks — what codex loads and refuses at launch, pure over the records the host passes in. A port
//! of the agent crate's native codex settings view, which left in S52.3b chunk 7c — its answers stay as the frozen
//! `harness-golden/settings.json` that `tests/golden.rs` replays.
//!
//! Codex behaviour copied by hand, read in the codex source (openai/codex, Apache-2.0) at `rust-v0.163.0`: the `-c` line
//! split, the `SKILL.md` front-matter split and repair, the skill-root walk and codex's own skill roots. Codex updates
//! itself; a drift shows as a valid skill blocked or a bad one passed. The command-line check runs the hook assembly
//! ([`command_line_fits`] → `cmdline::assembled`), whose rules are copied from codex `rust-v0.171.0`.
// ADR-0334
// ADR-0337
// ADR-0341

use std::collections::HashMap;

use engram_dashboard_agent_harness_api::{
    CommandLine, FolderEntry, FolderListing, FolderLoad, FolderLoadKind, FolderLoadSet,
    FolderMalformed, FolderSkillName, FolderUnsure, InstructionLoad, LaunchMode, ModeLoads,
    NativePlaces, NativeSkillRoots, NoticeCodes, Reason as WitReason, SkillFormat, SkillIdentity,
    UnsureWhy,
};
use serde_json::{json, Value};

use super::cmdline::{self, Line};
use super::Reason;
use crate::frontmatter::FrontMatterParser;
use crate::os::Os;

/// The longest skill name codex accepts, in characters.
const MAX_SKILL_NAME_CHARS: usize = 64;

/// The only file name codex loads as a skill — compared as an exact string, as codex's walker does.
const SKILL_FILE: &str = "SKILL.md";

/// codex names a skill without a front-matter `name` after its folder, and calls it this when that is blank too.
const FALLBACK_SKILL_NAME: &str = "skill";

/// The folder name of every skill root this port names — the fallback name of a `SKILL.md` that lies directly in a
/// root listed by [`root_skills`], whose listing does not carry the root's own name.
const SKILL_ROOT_FOLDER_NAME: &str = "skills";

/// How many folder levels below a skill root codex descends: `root/a/b/c/d/e/f/SKILL.md` is found, one level more is
/// not.
const MAX_SCAN_DEPTH: usize = 6;

/// The instruction files codex reads from a folder: the override wins by existence alone.
// ADR-0341
const AGENTS_OVERRIDE_FILE: &str = "AGENTS.override.md";
const AGENTS_FILE: &str = "AGENTS.md";

/// The skill roots inside a folder entry (and the per-folder roots codex reads by itself), in this order.
// ADR-0341
const SKILL_ROOTS: [[&str; 2]; 2] = [[".agents", "skills"], [".codex", "skills"]];

/// `default_project_root_markers()` (`codex-rs/config/src/project_root_markers.rs`).
const PROJECT_ROOT_MARKERS: [&str; 1] = [".git"];

/// The variable that moves codex's home, and the home folder's name under the user home (the agent crate's usage gate
/// names the same variable: `backend/codex/usage.rs` `CODEX_HOME_ENV`).
const CODEX_HOME_ENV: &str = "CODEX_HOME";
const CODEX_HOME_SUBDIR: &str = ".codex";

/// Notice codes (agent `launch.rs`).
const CODEX_TERMINAL_OMITTED: &str = "codex-terminal-omitted";
const CODEX_TERMINAL_FOLDER_OMITTED: &str = "codex-terminal-folder-omitted";
const CODEX_SAME_NAME_SKILLS: &str = "codex-same-name-skills";

/// Both modes load hook components — the hook assembly writes them as terminal lines or as the JSON thread config.
// ADR-0337
// ADR-0420
pub fn loads(mode: LaunchMode) -> ModeLoads {
    match mode {
        LaunchMode::Chat => ModeLoads {
            instructions: InstructionLoad::All,
            skills: true,
            hooks: true,
        },
        LaunchMode::Terminal => ModeLoads {
            instructions: InstructionLoad::BuiltinPrimingOnly,
            skills: false,
            hooks: true,
        },
    }
}

/// Engram's rule for a library skill a codex JSON agent loads: 1–64 characters of `[a-z0-9-]`. The terminal mode loads
/// no library skills, so no name is an error there.
pub fn accepts_skill_name(name: &str, mode: LaunchMode) -> bool {
    match mode {
        LaunchMode::Chat => {
            (1..=MAX_SKILL_NAME_CHARS).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        }
        LaunchMode::Terminal => true,
    }
}

/// codex puts no folder path on its command line — the skill roots travel in JSON.
// ADR-0341
pub fn folder_entry_blocks() -> bool {
    false
}

/// The terminal mode puts the working folder on its command line (`--cd`) — the rule
/// [`cmdline::cwd_reaches_codex_unchanged`], the same function the terminal launch applies. JSON passes the folder in
/// JSON.
// ADR-0353
pub fn working_folder_blocks(cwd: &str, mode: LaunchMode) -> Option<WitReason> {
    match mode {
        LaunchMode::Terminal if !cmdline::cwd_reaches_codex_unchanged(cwd) => {
            Some(Reason::new("codex-working-folder-unsafe", json!({ "cwd": cwd }), None).into_wit())
        }
        LaunchMode::Terminal | LaunchMode::Chat => None,
    }
}

/// The terminal mode loads neither library instructions and skills nor folder entries; JSON loads skills from several
/// roots, where one name can select none of them. Both modes load hook components.
// ADR-0337
// ADR-0341
// ADR-0355
// ADR-0420
pub fn notice_codes(mode: LaunchMode) -> NoticeCodes {
    match mode {
        LaunchMode::Terminal => NoticeCodes {
            omitted: Some(CODEX_TERMINAL_OMITTED.to_owned()),
            folder_omitted: Some(CODEX_TERMINAL_FOLDER_OMITTED.to_owned()),
            same_name: None,
            hooks_omitted: None,
        },
        LaunchMode::Chat => NoticeCodes {
            same_name: Some(CODEX_SAME_NAME_SKILLS.to_owned()),
            ..NoticeCodes::default()
        },
    }
}

/// JSON carries rows from the listing; the terminal mode names from it what it omits.
// ADR-0341
pub fn folder_listing_at_launch() -> bool {
    true
}

/// Codex instructions replace the user's own in both modes.
pub fn instructions_append() -> bool {
    false
}

/// The listed texts by path (the first text for a path wins), read by the checks below. A listed file the host passed
/// no text for is unreadable.
struct Texts<'a>(HashMap<&'a str, &'a Result<String, String>>);

impl<'a> Texts<'a> {
    fn of(folder: &'a FolderListing) -> Self {
        let mut texts = HashMap::with_capacity(folder.texts.len());
        for text in &folder.texts {
            texts.entry(text.path.as_str()).or_insert(&text.text);
        }
        Self(texts)
    }

    fn read(&self, path: &str) -> Result<&'a str, String> {
        match self.0.get(path) {
            Some(text) => text.as_deref().map_err(String::clone),
            None => Err("the host passed no text for this file".to_owned()),
        }
    }
}

/// codex JSON loads from a folder entry: the instruction file (`AGENTS.override.md` if it exists — even empty — else
/// `AGENTS.md`, names compared by the OS rule; a blank file adds nothing) and the skill roots `.agents/skills` ·
/// `.codex/skills` with the skills codex's walk finds under them. Nothing else in the folder is loaded. A root is
/// reported when an entry lies under it (the listing has no folder entries, so an empty root is not seen). Only clear
/// cases are predicted; a link where codex would follow it is `unsure`, a skill that fails the format check is
/// `malformed`.
///
/// JSON carries the instruction file and the skill roots itself (`carried`); the skills under a root reach codex
/// through the root. The terminal mode loads nothing from the folder; its `omitted` is the JSON `loads`, computed by
/// the same code, so the omission notice and the JSON launch cannot disagree.
// ADR-0341
pub fn folder_load_set(
    os: Os,
    folder: &FolderListing,
    parser: &dyn FrontMatterParser,
    mode: LaunchMode,
) -> FolderLoadSet {
    let json = json_folder_load_set(os, folder, parser);
    match mode {
        LaunchMode::Chat => {
            let carried = json
                .loads
                .iter()
                .filter(|row| {
                    matches!(
                        row.kind,
                        FolderLoadKind::Instructions | FolderLoadKind::SkillRoot
                    )
                })
                .cloned()
                .collect();
            FolderLoadSet { carried, ..json }
        }
        LaunchMode::Terminal => FolderLoadSet {
            omitted: json.loads,
            ..FolderLoadSet::default()
        },
    }
}

/// The codex JSON check (`parse_skill_frontmatter_metadata`): the file name is exactly `SKILL.md`; a `---` front
/// matter (a leading BOM is not stripped, so it hides the front matter); the front matter parses with the caller's
/// parser, once more after codex's repair when the first parse fails (the error reported is the first one); the name
/// (whitespace collapsed, else the folder name) has at most 64 characters; the description is not blank. The terminal
/// mode loads no library skills.
pub fn skill_format(
    file_name: &str,
    folder_name: &str,
    text: &str,
    parser: &dyn FrontMatterParser,
    mode: LaunchMode,
) -> SkillFormat {
    match mode {
        LaunchMode::Chat => match check_skill(file_name, folder_name, text, parser) {
            Ok((name, description)) => SkillFormat::Valid(SkillIdentity { name, description }),
            Err(reason) => SkillFormat::Invalid(reason.into_wit()),
        },
        LaunchMode::Terminal => SkillFormat::NotChecked,
    }
}

/// The `-c` arguments one raw codex value adds (`cmdline::config_args`). A text that is not JSON is not a list of
/// lines either (`codex-config-not-a-list`) — the host passes the JSON it parsed, so it never is.
pub fn command_line_args(raw_json: &str) -> Result<Vec<String>, WitReason> {
    let raw: Value = serde_json::from_str(raw_json)
        .map_err(|_| Reason::new("codex-config-not-a-list", json!({}), None).into_wit())?;
    cmdline::config_args(&raw).map_err(Reason::into_wit)
}

/// The hook assembly's notices (`codex-hooks-left-off`, `codex-raw-hooks-trusted`) when its line fits — the same
/// [`cmdline::assembled`] `materialize` calls, so the check counts what goes on the line.
// ADR-0420
pub fn command_line_fits(os: Os, line: &CommandLine) -> Result<Vec<WitReason>, WitReason> {
    cmdline::assembled(
        os,
        &Line {
            mode: line.mode,
            cwd: &line.cwd,
            extra_args: &line.extra_args,
            config_args: &line.config_args,
            config_origins: &line.config_origins,
            hooks: &line.hooks,
            instructions: line.instructions.as_deref(),
        },
    )
    .map(|assembly| assembly.notices.into_iter().map(Reason::into_wit).collect())
    .map_err(Reason::into_wit)
}

/// codex JSON reads `$CODEX_HOME/skills` (default `<home>/.codex/skills`), `<home>/.agents/skills`, and
/// `.agents/skills` in every folder from the project root (found by the markers) down to `cwd`, plus the skills folder
/// of every project config layer (a project `.codex/skills` — every level is a candidate: at worst an extra notice,
/// never a missed one).
///
/// `CODEX_HOME` is the agent's: the profile env's value (an empty one reads as unset, as codex reads it), else the
/// daemon's (`daemon_env` — the `env-var` import, which reads one name and never enumerates the env). Not visible
/// here: codex's bundled system skills, the admin config layer, plugin roots and project-root markers set in the user's
/// codex config. The terminal mode loads no Engram skills, so it needs no notice.
pub fn native_skill_roots(
    os: Os,
    places: &NativePlaces,
    mode: LaunchMode,
    daemon_env: &dyn Fn(&str) -> Option<String>,
) -> NativeSkillRoots {
    match mode {
        LaunchMode::Chat => {
            let override_var = match places
                .profile_env
                .iter()
                .rev()
                .find(|(key, _)| os.env_key_eq(key, CODEX_HOME_ENV))
            {
                Some((_, value)) => Some(value.clone()),
                None => daemon_env(CODEX_HOME_ENV),
            };
            let codex_home = override_var
                .filter(|dir| !dir.is_empty())
                .unwrap_or_else(|| os.join(&places.home, CODEX_HOME_SUBDIR));
            let [agents, _] = SKILL_ROOTS;
            NativeSkillRoots {
                fixed: vec![
                    os.join(&codex_home, SKILL_ROOT_FOLDER_NAME),
                    os.join(&os.join(&places.home, agents[0]), agents[1]),
                ],
                per_folder: SKILL_ROOTS
                    .iter()
                    .map(|[dir, sub]| os.join(dir, sub))
                    .collect(),
                project_markers: PROJECT_ROOT_MARKERS.map(str::to_owned).to_vec(),
            }
        }
        LaunchMode::Terminal => NativeSkillRoots::default(),
    }
}

/// codex walks its own roots with the same discovery as an extra root (hidden folders skipped, directory links
/// followed except in the bundled system root).
pub fn root_skills(os: Os, root: &FolderListing, parser: &dyn FrontMatterParser) -> FolderLoadSet {
    let texts = Texts::of(root);
    let mut set = FolderLoadSet::default();
    for entry in &root.entries {
        let (path, is_link) = entry_path(entry);
        if let Some(parts) = os.normal_parts(path) {
            walk_entry(
                &mut set,
                path,
                &parts,
                is_link,
                SKILL_ROOT_FOLDER_NAME,
                &texts,
                parser,
            );
        }
    }
    set
}

/// The codex skill check of [`skill_format`] — `Ok((name, description))`.
fn check_skill(
    file_name: &str,
    folder_name: &str,
    text: &str,
    parser: &dyn FrontMatterParser,
) -> Result<(String, String), Reason> {
    if file_name != SKILL_FILE {
        return Err(Reason::new(
            "codex-skill-file-name",
            json!({ "file": file_name }),
            None,
        ));
    }
    let Some(block) = extract_front_matter(text) else {
        return Err(Reason::new("codex-skill-no-front-matter", json!({}), None));
    };
    let front = match parser.skill(&block) {
        Ok(front) => front,
        Err(original) => {
            match repair_front_matter(&block, parser).and_then(|r| parser.skill(&r).ok()) {
                Some(front) => front,
                // The front matter starts on the file's second line.
                None => {
                    return Err(Reason::new(
                        "codex-skill-front-matter",
                        json!({ "message": original.message }),
                        original.line.map(|line| line.saturating_add(1)),
                    ))
                }
            }
        }
    };
    let name = front
        .name
        .as_deref()
        .map(single_line)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            Some(single_line(folder_name))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| FALLBACK_SKILL_NAME.to_owned())
        });
    if name.chars().count() > MAX_SKILL_NAME_CHARS {
        return Err(Reason::new(
            "codex-skill-name-too-long",
            json!({ "name": name }),
            None,
        ));
    }
    let description = front
        .description
        .as_deref()
        .map(single_line)
        .unwrap_or_default();
    if description.is_empty() {
        return Err(Reason::new(
            "codex-skill-description-empty",
            json!({}),
            None,
        ));
    }
    Ok((name, description))
}

/// codex `sanitize_single_line` — whitespace runs collapsed to one space, trimmed.
fn single_line(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a line is a front-matter fence: `---` once trimmed (`trim` leaves U+FEFF, so a BOM hides the fence).
fn is_fence(line: &str) -> bool {
    line.trim() == "---"
}

/// The front matter of a `SKILL.md`: the lines between an opening fence on the first line and the next fence, joined
/// with `\n`. `None` = no opening fence, no closing fence, or nothing between them. A block of only whitespace is
/// returned (codex goes on to parse it).
///
/// The closing fence is found on the line iterator and the block sliced from `text`, so nothing is collected per
/// line: a text of millions of lines without a closing fence costs no memory (the guest store's limit is 64 MiB).
// Behaviour mirrors codex-rs/skills/src/parser.rs `extract_frontmatter` @ rust-v0.163.0 (Apache-2.0).
fn extract_front_matter(text: &str) -> Option<String> {
    // Pieces keep their line end, so their lengths sum to byte offsets; `is_fence` trims the line end away, as
    // `str::lines` would have.
    let mut pieces = text.split_inclusive('\n');
    let start = pieces.next().filter(|first| is_fence(first))?.len();
    let mut end = start;
    for piece in pieces {
        if is_fence(piece) {
            let block = &text[start..end];
            if block.is_empty() {
                return None;
            }
            let mut joined = String::with_capacity(block.len());
            for (index, line) in block.lines().enumerate() {
                if index > 0 {
                    joined.push('\n');
                }
                joined.push_str(line);
            }
            return Some(joined);
        }
        end += piece.len();
    }
    None
}

/// What the repair does to one front-matter line.
enum LineRepair {
    Keep,
    /// The line opens a block scalar (`|` / `>`): the more-indented lines after it are its text.
    OpenBlock,
    Replace(String),
}

/// The front matter with every plain scalar value YAML would refuse wrapped in single quotes, or `None` when no line
/// changed (codex then parses no second time). Lines inside a block scalar are left alone; every other `key: value`
/// line, at any indent, goes through [`repair_line`].
// Behaviour mirrors codex-rs/skills/src/parser.rs `repair_frontmatter_scalar_fields` @ rust-v0.163.0 (Apache-2.0).
fn repair_front_matter(front_matter: &str, parser: &dyn FrontMatterParser) -> Option<String> {
    let mut block_owner_indent: Option<usize> = None;
    let mut changed = false;
    let lines: Vec<String> = front_matter
        .lines()
        .map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            if let Some(owner) = block_owner_indent {
                if line.trim().is_empty() || indent > owner {
                    return line.to_owned();
                }
                block_owner_indent = None;
            }
            match repair_line(line, parser) {
                LineRepair::Keep => line.to_owned(),
                LineRepair::OpenBlock => {
                    block_owner_indent = Some(indent);
                    line.to_owned()
                }
                LineRepair::Replace(fixed) => {
                    changed = true;
                    fixed
                }
            }
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

/// One `key: value` line: a plain value (not quoted, not a block scalar) is quoted when it holds a `:` followed by
/// whitespace, or starts with `[`, `{`, `@` or a backtick and is not a YAML value on its own (the caller's parser
/// decides). A value must be empty or follow the `:` after whitespace; a trailing comment (a `#` at the start of the
/// value or after whitespace) stays outside the quotes, with the whitespace before it.
fn repair_line(line: &str, parser: &dyn FrontMatterParser) -> LineRepair {
    let Some((key, after_colon)) = line.split_once(':') else {
        return LineRepair::Keep;
    };
    if key.trim().is_empty() || after_colon.starts_with(|c: char| !c.is_whitespace()) {
        return LineRepair::Keep;
    }
    let value = after_colon.trim_start();
    let gap = &after_colon[..after_colon.len() - value.len()];
    let (scalar, comment) = split_comment(value);
    let scalar = scalar.trim_end();
    let Some(first) = scalar.chars().next() else {
        return LineRepair::Keep;
    };
    match first {
        '|' | '>' => LineRepair::OpenBlock,
        '\'' | '"' => LineRepair::Keep,
        _ if has_mapping_colon(scalar)
            || (matches!(first, '[' | '{' | '@' | '`') && !parser.is_yaml_value(scalar)) =>
        {
            LineRepair::Replace(format!(
                "{key}:{gap}'{}'{comment}",
                scalar.replace('\'', "''")
            ))
        }
        _ => LineRepair::Keep,
    }
}

/// A value and its trailing comment: the comment starts at the first `#` that opens the value or follows whitespace,
/// and takes the whitespace before it. No comment = `(value, "")`.
fn split_comment(value: &str) -> (&str, &str) {
    let hash = value.char_indices().find(|&(index, character)| {
        character == '#'
            && value[..index]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
    });
    match hash {
        Some((index, _)) => {
            let kept = value[..index].trim_end().len();
            value.split_at(kept)
        }
        None => (value, ""),
    }
}

/// Whether a plain value holds a `:` followed by whitespace — YAML would read a second mapping there.
fn has_mapping_colon(scalar: &str) -> bool {
    scalar
        .split(':')
        .skip(1)
        .any(|after| after.starts_with(char::is_whitespace))
}

fn entry_path(entry: &FolderEntry) -> (&str, bool) {
    match entry {
        FolderEntry::File(path) => (path, false),
        FolderEntry::UnenteredLink(path) => (path, true),
    }
}

/// The codex JSON load set of one folder entry (see [`folder_load_set`]).
fn json_folder_load_set(
    os: Os,
    folder: &FolderListing,
    parser: &dyn FrontMatterParser,
) -> FolderLoadSet {
    let texts = Texts::of(folder);
    let entries = &folder.entries;
    let instructions = instructions_pick(os, entries);
    let mut set = FolderLoadSet::default();
    let mut root_reported = [false; SKILL_ROOTS.len()];
    for (index, entry) in entries.iter().enumerate() {
        let (path, is_link) = entry_path(entry);
        if instructions == Some(index) {
            load_instructions(&mut set, path, is_link, &texts);
            continue;
        }
        let Some(parts) = os.normal_parts(path) else {
            continue;
        };
        let root = SKILL_ROOTS.iter().position(|[dir, sub]| {
            parts.len() >= 2 && os.same_path(parts[0], dir) && os.same_path(parts[1], sub)
        });
        match (root, parts.as_slice()) {
            // `.agents` or `.codex` itself as a link — a root may lie behind it.
            (None, [only])
                if is_link && SKILL_ROOTS.iter().any(|[dir, _]| os.same_path(only, dir)) =>
            {
                set.unsure.push(FolderUnsure {
                    path: path.to_owned(),
                    kind: Some(FolderLoadKind::SkillRoot),
                    why: UnsureWhy::Link,
                });
            }
            // The root itself as a link — codex follows it, the listing did not.
            (Some(_), [_, _]) if is_link => set.unsure.push(FolderUnsure {
                path: path.to_owned(),
                kind: Some(FolderLoadKind::SkillRoot),
                why: UnsureWhy::Link,
            }),
            (Some(root), [dir, sub, below @ ..]) if !below.is_empty() => {
                if !root_reported[root] {
                    root_reported[root] = true;
                    set.loads.push(FolderLoad {
                        path: os.join(dir, sub),
                        kind: FolderLoadKind::SkillRoot,
                    });
                }
                walk_entry(&mut set, path, below, is_link, sub, &texts, parser);
            }
            _ => {}
        }
    }
    set
}

/// The listing index of the instruction file codex reads: a top-level `AGENTS.override.md` if one is listed, else a
/// top-level `AGENTS.md` — the OS name rule, as codex opens them by a joined path.
// ADR-0341
fn instructions_pick(os: Os, entries: &[FolderEntry]) -> Option<usize> {
    let top_level = |name: &str| {
        entries.iter().position(|entry| {
            matches!(os.normal_parts(entry_path(entry).0).as_deref(), Some([only]) if os.same_path(only, name))
        })
    };
    top_level(AGENTS_OVERRIDE_FILE).or_else(|| top_level(AGENTS_FILE))
}

/// The picked instruction file. A blank file loads nothing and is not replaced by the other name.
fn load_instructions(set: &mut FolderLoadSet, path: &str, is_link: bool, texts: &Texts<'_>) {
    let kind = FolderLoadKind::Instructions;
    if is_link {
        set.unsure.push(FolderUnsure {
            path: path.to_owned(),
            kind: Some(kind),
            why: UnsureWhy::Link,
        });
        return;
    }
    match texts.read(path) {
        Ok(text) if text.trim().is_empty() => {}
        Ok(_) => set.loads.push(FolderLoad {
            path: path.to_owned(),
            kind,
        }),
        Err(error) => set.unsure.push(FolderUnsure {
            path: path.to_owned(),
            kind: Some(kind),
            why: UnsureWhy::Unreadable(error),
        }),
    }
}

/// One listed entry under a skill root, judged by codex's walk. `below` = its components below the root (not empty);
/// `root_name` = the root folder's own name (the fallback name of a `SKILL.md` directly in the root).
///
/// The walk: the root itself is read whatever its name; a folder below it whose name starts with `.` is not entered;
/// folders up to [`MAX_SCAN_DEPTH`] levels below the root are read; a file counts only when its name is exactly
/// `SKILL.md`, wherever it lies (directly in the root too). codex follows a directory link below the root and skips a
/// file link — a link that the walk would still enter is `unsure`.
///
/// Not mirrored — codex's walk caps (20,000 entries per root, 2,000 queued folders, a response-byte budget): past them
/// codex can load fewer skills than this walk reports.
fn walk_entry(
    set: &mut FolderLoadSet,
    path: &str,
    below: &[&str],
    is_link: bool,
    root_name: &str,
    texts: &Texts<'_>,
    parser: &dyn FrontMatterParser,
) {
    let Some((name, folders)) = below.split_last() else {
        return;
    };
    if folders.len() > MAX_SCAN_DEPTH || folders.iter().any(|folder| is_hidden(folder)) {
        return;
    }
    if is_link {
        if folders.len() < MAX_SCAN_DEPTH && !is_hidden(name) {
            set.unsure.push(FolderUnsure {
                path: path.to_owned(),
                kind: Some(FolderLoadKind::Skill),
                why: UnsureWhy::Link,
            });
        }
        return;
    }
    if *name != SKILL_FILE {
        return;
    }
    let text = match texts.read(path) {
        Ok(text) => text,
        Err(error) => {
            set.unsure.push(FolderUnsure {
                path: path.to_owned(),
                kind: Some(FolderLoadKind::Skill),
                why: UnsureWhy::Unreadable(error),
            });
            return;
        }
    };
    let folder_name = folders.last().copied().unwrap_or(root_name);
    match check_skill(SKILL_FILE, folder_name, text, parser) {
        Ok((name, _)) => {
            set.loads.push(FolderLoad {
                path: path.to_owned(),
                kind: FolderLoadKind::Skill,
            });
            set.skill_names.push(FolderSkillName {
                path: path.to_owned(),
                name,
            });
        }
        Err(reason) => set.malformed.push(FolderMalformed {
            path: path.to_owned(),
            why: reason.into_wit(),
        }),
    }
}

/// A name codex's walk treats as hidden.
fn is_hidden(part: &str) -> bool {
    part.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontmatter::YamlFrontMatter;

    #[test]
    fn a_json_skill_name_is_lowercase_ascii_and_dashes_up_to_64() {
        assert!(accepts_skill_name("a-1", LaunchMode::Chat));
        for odd in ["", "A", "a_b", "a:b", "a.b", &"a".repeat(65)] {
            assert!(!accepts_skill_name(odd, LaunchMode::Chat), "{odd:?}");
        }
        assert!(accepts_skill_name("A:B", LaunchMode::Terminal));
    }

    #[test]
    fn codex_home_comes_from_the_profile_then_the_daemon_and_empty_reads_as_unset() {
        let places = |env: Vec<(&str, &str)>| NativePlaces {
            home: r"C:\u".to_owned(),
            cwd: r"C:\w".to_owned(),
            profile_env: env
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        };
        let daemon = |name: &str| (name == CODEX_HOME_ENV).then(|| r"D:\daemon-home".to_owned());
        let fixed = |env, daemon: &dyn Fn(&str) -> Option<String>| {
            native_skill_roots(Os::Windows, &places(env), LaunchMode::Chat, daemon).fixed
        };
        assert_eq!(
            fixed(vec![("codex_home", r"P:\h")], &daemon)[0],
            r"P:\h\skills"
        );
        assert_eq!(fixed(vec![], &daemon)[0], r"D:\daemon-home\skills");
        assert_eq!(
            fixed(vec![("CODEX_HOME", "")], &daemon)[0],
            r"C:\u\.codex\skills"
        );
        assert_eq!(fixed(vec![], &|_| None)[1], r"C:\u\.agents\skills");
        assert_eq!(
            native_skill_roots(Os::Windows, &places(vec![]), LaunchMode::Terminal, &daemon),
            NativeSkillRoots::default()
        );
    }

    #[test]
    fn the_front_matter_is_the_lines_between_the_first_two_fences() {
        for (text, front) in [
            ("---\nname: a\n---\nbody", Some("name: a")),
            ("--- \r\nname: a\r\nb: c\r\n ---\r\n", Some("name: a\nb: c")),
            ("---\n  \n---", Some("  ")),
            ("---\n---\nname: a\n---\n", None),
            ("---\nname: a\n", None),
            ("name: a\n---\n---\n", None),
            ("", None),
        ] {
            assert_eq!(extract_front_matter(text).as_deref(), front, "{text:?}");
        }
    }

    /// Millions of lines and no closing fence: found on the iterator, nothing collected per line.
    #[test]
    fn a_huge_text_without_a_closing_fence_has_no_front_matter() {
        let mut text = String::from("---\n");
        text.push_str(&"a\n".repeat(3_000_000));
        assert_eq!(extract_front_matter(&text), None);
        text.push_str("---\n");
        assert_eq!(
            extract_front_matter(&text).map(|front| front.len()),
            Some(2 * 3_000_000 - 1)
        );
    }

    #[test]
    fn the_repair_quotes_a_flow_start_the_parser_refuses() {
        let format = skill_format(
            "SKILL.md",
            "f",
            "---\nname: [next,@supabase/ssr]\ndescription: d\n---\n",
            &YamlFrontMatter,
            LaunchMode::Chat,
        );
        assert_eq!(
            format,
            SkillFormat::Valid(SkillIdentity {
                name: "[next,@supabase/ssr]".to_owned(),
                description: "d".to_owned()
            })
        );
    }
}
