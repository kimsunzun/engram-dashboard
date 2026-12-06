//! codex settings rules the harness golden does not pin — moved from the native view's own tests when that view left
//! (S52.3b chunk 7c): the OS name rule for codex's fixed names (the golden holds no case that differs from them only in
//! letter case), how often the front matter is parsed (the golden pins answers, not calls) and a blank short description.
// ADR-0341
// ADR-0436

use std::cell::RefCell;

use builtin_agent_harnesses::codex::settings as s;
use builtin_agent_harnesses::frontmatter::{
    FrontMatterError, FrontMatterParser, PathsFrontMatter, SkillFrontMatter, SubagentFrontMatter,
    YamlFrontMatter,
};
use builtin_agent_harnesses::Os;
use engram_dashboard_agent_harness_api::{
    FileText, FolderEntry, FolderListing, FolderLoadKind, LaunchMode, SkillFormat, SkillIdentity,
};

const SKILL_OK: &str = "---\nname: a\ndescription: does a\n---\nbody";

/// The guest's parser, recording the text of every `skill` call.
#[derive(Default)]
struct Counting {
    calls: RefCell<Vec<String>>,
}

impl FrontMatterParser for Counting {
    fn paths(&self, text: &str) -> Result<PathsFrontMatter, FrontMatterError> {
        YamlFrontMatter.paths(text)
    }

    fn subagent(&self, text: &str) -> Result<SubagentFrontMatter, FrontMatterError> {
        YamlFrontMatter.subagent(text)
    }

    fn skill(&self, text: &str) -> Result<SkillFrontMatter, FrontMatterError> {
        self.calls.borrow_mut().push(text.to_owned());
        YamlFrontMatter.skill(text)
    }

    fn is_yaml_value(&self, text: &str) -> bool {
        YamlFrontMatter.is_yaml_value(text)
    }
}

fn format_with(parser: &Counting, text: &str) -> SkillFormat {
    s::skill_format("SKILL.md", "folder", text, parser, LaunchMode::Chat)
}

fn valid(name: &str, description: &str) -> SkillFormat {
    SkillFormat::Valid(SkillIdentity {
        name: name.to_owned(),
        description: description.to_owned(),
    })
}

fn invalid_code(format: &SkillFormat) -> Option<(&str, Option<u32>)> {
    match format {
        SkillFormat::Invalid(reason) => Some((reason.code.as_str(), reason.line)),
        _ => None,
    }
}

/// A listing of top-level files with the given texts.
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

fn chat_loads(os: Os, files: &[(&str, &str)]) -> Vec<(String, FolderLoadKind)> {
    s::folder_load_set(os, &listing(files), &YamlFrontMatter, LaunchMode::Chat)
        .loads
        .into_iter()
        .map(|load| (load.path, load.kind))
        .collect()
}

#[test]
fn root_folder_names_follow_the_os_rule() {
    let files = [(".Agents/Skills/a/SKILL.md", SKILL_OK)];
    assert_eq!(
        chat_loads(Os::Windows, &files).len(),
        2,
        "the root and its skill"
    );
    assert!(chat_loads(Os::Linux, &files).is_empty());
}

#[test]
fn instruction_file_names_follow_the_os_rule() {
    let files = [
        ("agents.md", "# agents"),
        ("Agents.Override.MD", "# override"),
    ];
    assert_eq!(
        chat_loads(Os::Windows, &files),
        [(
            "Agents.Override.MD".to_owned(),
            FolderLoadKind::Instructions
        )]
    );
    assert!(chat_loads(Os::Linux, &files).is_empty());
}

#[test]
fn a_front_matter_that_parses_is_parsed_once() {
    let parser = Counting::default();
    assert_eq!(
        format_with(&parser, "---\nname: a\ndescription: Build for AWS\n---\n"),
        valid("a", "Build for AWS")
    );
    assert_eq!(parser.calls.borrow().len(), 1);
}

#[test]
fn a_failed_parse_is_retried_once_on_the_repaired_text() {
    let parser = Counting::default();
    assert_eq!(
        format_with(
            &parser,
            "---\nname: a\ndescription: Build for AWS: ECS\n---\n"
        ),
        valid("a", "Build for AWS: ECS")
    );
    assert_eq!(
        *parser.calls.borrow(),
        [
            "name: a\ndescription: Build for AWS: ECS",
            "name: a\ndescription: 'Build for AWS: ECS'",
        ]
    );
}

#[test]
fn when_the_repaired_text_fails_too_the_first_error_is_reported_at_its_file_line() {
    let parser = Counting::default();
    let format = format_with(&parser, "---\nname: a: b\nname: c\ndescription: d\n---\n");
    assert_eq!(
        invalid_code(&format),
        Some(("codex-skill-front-matter", Some(2))),
        "{format:?}"
    );
    assert_eq!(parser.calls.borrow().len(), 2);
}

#[test]
fn a_failed_parse_that_the_repair_does_not_change_is_not_retried() {
    let parser = Counting::default();
    let format = format_with(&parser, "---\ndescription: d\nname: a\nname: b\n---\n");
    assert_eq!(
        invalid_code(&format),
        Some(("codex-skill-front-matter", Some(4))),
        "{format:?}"
    );
    assert_eq!(parser.calls.borrow().len(), 1);
}

/// A valid flow value on a line the repair passes keeps its type: the repaired front matter parses …
#[test]
fn a_valid_flow_mapping_survives_the_repair_of_another_line() {
    let parser = Counting::default();
    assert_eq!(
        format_with(
            &parser,
            "---\nname: a\nmetadata: {}\ndescription: Build: x\n---\n"
        ),
        valid("a", "Build: x")
    );
    let calls = parser.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert!(
        calls[1].contains("\nmetadata: {}\n"),
        "the repaired text keeps the mapping: {:?}",
        calls[1]
    );
}

/// … and a valid flow sequence where a string belongs is not turned into a string (codex rejects the skill).
#[test]
fn a_valid_flow_sequence_for_the_name_is_not_repaired_into_a_string() {
    let parser = Counting::default();
    let format = format_with(&parser, "---\nname: [foo]\ndescription: d\n---\n");
    assert_eq!(
        invalid_code(&format),
        Some(("codex-skill-front-matter", Some(2))),
        "{format:?}"
    );
    assert_eq!(parser.calls.borrow().len(), 1);
}

/// A skill without a front-matter name takes its folder's name, under the same 64-character cap as an explicit name.
#[test]
fn a_folder_name_over_64_characters_is_refused_as_the_skill_name() {
    let folder = "f".repeat(65);
    let format = s::skill_format(
        "SKILL.md",
        &folder,
        "---\ndescription: d\n---\n",
        &YamlFrontMatter,
        LaunchMode::Chat,
    );
    assert_eq!(
        invalid_code(&format),
        Some(("codex-skill-name-too-long", None)),
        "{format:?}"
    );
    let folder = "f".repeat(64);
    assert_eq!(
        s::skill_format(
            "SKILL.md",
            &folder,
            "---\ndescription: d\n---\n",
            &YamlFrontMatter,
            LaunchMode::Chat,
        ),
        valid(&folder, "d")
    );
}

#[test]
fn a_blank_short_description_does_not_make_the_skill_invalid() {
    let parser = Counting::default();
    assert_eq!(
        format_with(
            &parser,
            "---\nname: a\ndescription: d\nmetadata:\n  short-description:    \n---\n"
        ),
        valid("a", "d")
    );
}
