//! Front matter of library `.md` files: the library's split (used for every backend's skill naming and the excerpt —
//! M13), the skill naming and collision key, and [`YamlFrontMatter`], the real parser the library hands agent's
//! [`FrontMatterParser`] seam. A harness's own front-matter rules (such as a repair pass) live in its settings view; the
//! built-in plugin's views parse with the guest's own parser and leave this one unused (M63).
// ADR-0336

use engram_dashboard_agent::backend::settings_check::{
    FrontMatterError, FrontMatterParser, PathsFrontMatter, SkillFrontMatter, SubagentFrontMatter,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use super::tree::Node;
use super::{line_of, options};

/// A front matter found by [`split_front_matter`]: the YAML text between the fences, the 1-based line of the file its
/// first line is on, and everything after the closing fence's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontMatter<'a> {
    pub yaml: &'a str,
    pub first_line: u32,
    pub body: &'a str,
}

/// The front matter of `text`: the first line is a fence (`---` once trimmed), the YAML runs up to the next fence line.
/// `None` = no opening fence on the first line, no closing fence, or nothing between them (a block of only whitespace
/// is returned). A leading BOM is not stripped, so it hides the fence. Line ends are `\n` or `\r\n`.
///
/// The rule was copied from a backend CLI's front-matter split (TRD S25 step-7 §3-4 — history, not a backend branch).
pub fn split_front_matter(text: &str) -> Option<FrontMatter<'_>> {
    let mut lines = text.split_inclusive('\n');
    let opening = lines.next()?;
    if !is_fence(opening) {
        return None;
    }
    let yaml_start = opening.len();
    let mut offset = yaml_start;
    for line in lines {
        if is_fence(line) {
            if offset == yaml_start {
                return None;
            }
            return Some(FrontMatter {
                yaml: &text[yaml_start..offset],
                first_line: 2,
                body: &text[offset + line.len()..],
            });
        }
        offset += line.len();
    }
    None
}

/// A fence line: `---` once its line end is cut and it is trimmed (`trim` leaves U+FEFF).
fn is_fence(line: &str) -> bool {
    line.trim() == "---"
}

/// The name a library skill goes by: the front-matter `name` of its `SKILL.md` with inner whitespace runs folded to one
/// space and the ends trimmed; the folder name when there is no `SKILL.md` text, no front matter, front matter that
/// does not parse, a `name` that is a list or a map, or a name that is blank once folded (M13). A number or boolean
/// `name` is taken as its text as the file spells it (`name: 123` → `123`).
pub fn library_skill_name(skill_md: Option<&str>, folder_name: &str) -> String {
    #[derive(Deserialize)]
    struct NameOnly {
        #[serde(default)]
        name: Option<String>,
    }
    skill_md
        .and_then(split_front_matter)
        .and_then(|front| parse::<NameOnly>(front.yaml).ok())
        .and_then(|front| front.name)
        .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| folder_name.to_owned())
}

/// The collision key of a skill name: lowercased, every character outside `[a-z0-9_-]` turned into `-` (M13 · M25).
/// Two skills whose keys are equal collide.
pub fn conflict_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '_' | '-' => c,
            _ => '-',
        })
        .collect()
}

/// The front-matter parser agent's settings-check port is given: serde-saphyr with [`options()`]. Errors carry the
/// line within the text it was given.
#[derive(Clone, Copy, Debug, Default)]
pub struct YamlFrontMatter;

impl FrontMatterParser for YamlFrontMatter {
    fn paths(&self, text: &str) -> Result<PathsFrontMatter, FrontMatterError> {
        parse(text)
    }

    fn subagent(&self, text: &str) -> Result<SubagentFrontMatter, FrontMatterError> {
        parse(text)
    }

    fn skill(&self, text: &str) -> Result<SkillFrontMatter, FrontMatterError> {
        parse(text)
    }

    fn is_yaml_value(&self, text: &str) -> bool {
        parse::<Node>(text).is_ok()
    }
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, FrontMatterError> {
    serde_saphyr::from_str_with_options(text, options()).map_err(|error| FrontMatterError {
        message: error.without_snippet().to_string(),
        line: line_of(&error),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // ── split ──────────────────────────────────────────────────────────────────

    #[test]
    fn the_split_takes_the_lines_between_two_fences() {
        let front = split_front_matter("---\nname: a\n---\nbody\n").unwrap();
        assert_eq!(
            front,
            FrontMatter {
                yaml: "name: a\n",
                first_line: 2,
                body: "body\n"
            }
        );
        let front = split_front_matter("--- \r\nname: a\r\nx: 1\r\n  ---\r\nbody").unwrap();
        assert_eq!((front.yaml, front.body), ("name: a\r\nx: 1\r\n", "body"));
        let front = split_front_matter("---\n  \n---").unwrap();
        assert_eq!((front.yaml, front.body), ("  \n", ""));
    }

    #[test]
    fn the_split_finds_nothing_without_both_fences_or_with_an_empty_block() {
        for text in [
            "",
            "name: a\n---\n",
            "---\nname: a\n",
            "---\n---\nbody",
            "\u{feff}---\nname: a\n---\n",
            "x\n---\nname: a\n---\n",
            "----\nname: a\n----\n",
        ] {
            assert_eq!(split_front_matter(text), None, "{text:?}");
        }
    }

    // ── naming ─────────────────────────────────────────────────────────────────

    #[test]
    fn a_library_skill_is_named_by_its_front_matter_else_its_folder() {
        let cases: &[(Option<&str>, &str)] = &[
            (
                Some("---\nname:  Deploy \t  Service \n---\n"),
                "Deploy Service",
            ),
            (Some("---\nname: yes\n---\n"), "yes"),
            (Some("---\nname: 123\n---\n"), "123"),
            (
                Some("---\nname: Weird Name.v2 한글\n---\n"), // hangul-ok — non-ASCII name fixture
                "Weird Name.v2 한글",                         // hangul-ok — non-ASCII name fixture
            ),
            (Some("---\nname: \"  \"\n---\n"), "fold er"),
            (Some("---\nname: ~\n---\n"), "fold er"),
            (Some("---\nname: [a]\n---\n"), "fold er"),
            (Some("---\ndescription: d\n---\n"), "fold er"),
            (Some("---\nname: a\ndescription: x: y\n---\n"), "fold er"),
            (Some("\u{feff}---\nname: a\n---\n"), "fold er"),
            (Some("no front matter"), "fold er"),
            (None, "fold er"),
        ];
        for (text, expected) in cases {
            assert_eq!(&library_skill_name(*text, "fold er"), expected, "{text:?}");
        }
    }

    #[test]
    fn the_conflict_key_lowercases_and_dashes_the_rest() {
        let cases = [
            ("C-Case", "c-case"),
            ("c_case-2", "c_case-2"),
            ("Weird Name.v2 한글", "weird-name-v2---"), // hangul-ok — non-ASCII name fixture
            ("ns:c-colon", "ns-c-colon"),
            ("", ""),
        ];
        for (name, key) in cases {
            assert_eq!(conflict_key(name), key, "{name:?}");
        }
        assert_eq!(conflict_key("C-Case"), conflict_key("c-case"));
    }

    // ── the parser ─────────────────────────────────────────────────────────────

    #[test]
    fn paths_and_subagent_front_matter_parse_into_agent_s_types() {
        let paths = YamlFrontMatter.paths("paths:\n- src/**\n- 1\n").unwrap();
        assert_eq!(paths.paths, Some(json!(["src/**", 1])));
        assert_eq!(YamlFrontMatter.paths("paths: ~\n").unwrap().paths, None);
        assert_eq!(YamlFrontMatter.paths("other: 1\n").unwrap().paths, None);

        let agent = YamlFrontMatter
            .subagent("name: x\ndescription: [d]\nhooks:\ntools: {PreToolUse: 1}\n")
            .unwrap();
        assert_eq!(agent.name, Some(json!("x")));
        assert_eq!(agent.description, Some(json!(["d"])));
        assert!(agent.has_hooks && !agent.has_pre_tool_use && !agent.has_permission_request);
        assert_eq!(
            serde_json::Value::Object(agent.other),
            json!({"tools": {"PreToolUse": 1}})
        );
    }

    #[test]
    fn a_parse_failure_carries_the_line_within_the_given_text() {
        let error = YamlFrontMatter.paths("a: 1\nb: [\n").unwrap_err();
        assert_eq!(error.line, Some(2), "{}", error.message);
        let error = YamlFrontMatter.skill("name: a\nname: b\n").unwrap_err();
        assert_eq!(error.line, Some(2), "{}", error.message);
    }

    #[test]
    fn is_yaml_value_answers_whether_the_text_alone_parses() {
        for text in ["[a, b]", "{}", "{x: 1}", "[next, supabase]", "plain", "'q'"] {
            assert!(YamlFrontMatter.is_yaml_value(text), "{text:?}");
        }
        for text in [
            "[next,@supabase/ssr]",
            "{x",
            "@scope/pkg",
            "`cmd`",
            "[a",
            "{a: 1, a: 2}",
        ] {
            assert!(!YamlFrontMatter.is_yaml_value(text), "{text:?}");
        }
    }
}
