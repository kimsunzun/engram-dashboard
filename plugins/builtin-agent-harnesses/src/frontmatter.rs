//! Front matter: the types the settings checks read from a file's YAML front matter, the [`FrontMatterParser`] seam they
//! read it through, and [`YamlFrontMatter`], the guest's own parser. The host keeps its own parser for the asset library
//! (asset-library `format/frontmatter.rs`); both use serde-saphyr 2.0.0 with the same options, so they read alike —
//! the goldens feed the settings checks a stand-in parser and do not compare the two.
// ADR-0336
// ADR-0436

use std::fmt;

use serde::de::{self, DeserializeOwned, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{Map, Value};

/// Parses front-matter text (without the `---` lines) into the types below.
pub trait FrontMatterParser {
    /// The front matter of a file whose `paths` field the checks read (a claude rule or skill file).
    fn paths(&self, text: &str) -> Result<PathsFrontMatter, FrontMatterError>;
    fn subagent(&self, text: &str) -> Result<SubagentFrontMatter, FrontMatterError>;
    /// The front matter of a `SKILL.md` as codex reads it.
    fn skill(&self, text: &str) -> Result<SkillFrontMatter, FrontMatterError>;
    /// Whether `text` alone parses as a YAML document holding any value.
    fn is_yaml_value(&self, text: &str) -> bool;
}

/// A parse failure: the message and the line within the text the parser was given (from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatterError {
    pub message: String,
    pub line: Option<u32>,
}

/// The `paths` field of a claude rule or skill file's front matter.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct PathsFrontMatter {
    /// `None` = no `paths` key (or `paths: null`).
    #[serde(default)]
    pub paths: Option<Value>,
}

/// The fields of a claude subagent file's front matter the folder load set reads. `name` and `description` stay
/// untyped (a wrong type is a reason not to load, not a parse failure); the `has_*` fields say whether that top-level
/// key is present at all; `other` holds every other top-level key.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct SubagentFrontMatter {
    #[serde(default)]
    pub name: Option<Value>,
    #[serde(default)]
    pub description: Option<Value>,
    #[serde(default, rename = "hooks", deserialize_with = "present")]
    pub has_hooks: bool,
    #[serde(default, rename = "PreToolUse", deserialize_with = "present")]
    pub has_pre_tool_use: bool,
    #[serde(default, rename = "PermissionRequest", deserialize_with = "present")]
    pub has_permission_request: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The fields codex reads from a `SKILL.md` front matter, typed the way codex deserializes them; a wrong type is a
/// parse failure. Unknown keys are ignored.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct SkillFrontMatter {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub metadata: SkillMetadata,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct SkillMetadata {
    #[serde(default, rename = "short-description")]
    pub short_description: Option<String>,
}

/// A key that is present — its value is not looked at.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer).map(|_| true)
}

/// serde-saphyr with the options of the host's asset library (asset-library `format/mod.rs` `options`); an error
/// carries its line within the given text.
#[derive(Debug, Clone, Copy, Default)]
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

    /// Read into [`YamlNode`], as the host reads into its own tree (asset-library `format/tree.rs` `Node`): a value
    /// that only skipping would accept — a duplicate key, a plain scalar that cannot start a token — is refused, as the
    /// host refuses it.
    fn is_yaml_value(&self, text: &str) -> bool {
        parse::<YamlNode>(text).is_ok()
    }
}

/// Any YAML value, read the way the host's asset-library tree reads one (`format/tree.rs` `Node` and its visitor, the
/// same calls in the same order): every node is visited, a map's entries pulled one by one, and an integer outside
/// `i128` is an error. Only whether the read succeeds is used (`is_yaml_value`), so nothing is kept.
// keep-in-sync: asset-library `format/tree.rs` `NodeVisitor` — `is_yaml_value` answers alike only while both visit
//   the same way.
struct YamlNode;

impl<'de> Deserialize<'de> for YamlNode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(YamlNodeVisitor)
    }
}

struct YamlNodeVisitor;

impl<'de> Visitor<'de> for YamlNodeVisitor {
    type Value = YamlNode;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any YAML value")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_i128<E: de::Error>(self, _: i128) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_u128<E: de::Error>(self, value: u128) -> Result<YamlNode, E> {
        i128::try_from(value)
            .map(|_| YamlNode)
            .map_err(|_| E::custom(format!("integer {value} is out of range")))
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_string<E: de::Error>(self, _: String) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_unit<E: de::Error>(self) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_none<E: de::Error>(self) -> Result<YamlNode, E> {
        Ok(YamlNode)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<YamlNode, D::Error> {
        YamlNode::deserialize(deserializer)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<YamlNode, D::Error> {
        YamlNode::deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<YamlNode, A::Error> {
        while seq.next_element::<YamlNode>()?.is_some() {}
        Ok(YamlNode)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<YamlNode, A::Error> {
        while map.next_entry::<YamlNode, YamlNode>()?.is_some() {}
        Ok(YamlNode)
    }
}

fn options() -> serde_saphyr::Options {
    serde_saphyr::options! {
        strict_booleans: true,
        non_finite_float_policy: serde_saphyr::NonFiniteFloatPolicy::PassThrough,
        ignore_binary_tag_for_string: true,
    }
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, FrontMatterError> {
    serde_saphyr::from_str_with_options(text, options()).map_err(|error| FrontMatterError {
        message: error.without_snippet().to_string(),
        line: error
            .location()
            .and_then(|location| u32::try_from(location.line()).ok())
            .filter(|&line| line > 0),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn subagent_front_matter_keeps_presence_and_the_other_keys() {
        let parsed = YamlFrontMatter
            .subagent("name: a\ndescription: d\nhooks:\ntools: {PreToolUse: 1}\n")
            .unwrap();
        assert_eq!(parsed.name, Some(json!("a")));
        assert!(parsed.has_hooks);
        assert!(!parsed.has_pre_tool_use);
        assert_eq!(parsed.other.get("tools"), Some(&json!({ "PreToolUse": 1 })));
    }

    #[test]
    fn paths_and_errors_carry_their_line() {
        assert_eq!(
            YamlFrontMatter.paths("paths:\n  - src/**\n").unwrap().paths,
            Some(json!(["src/**"]))
        );
        assert_eq!(YamlFrontMatter.paths("paths: ~\n").unwrap().paths, None);
        let error = YamlFrontMatter
            .paths("other: 1\npaths: [src\n")
            .unwrap_err();
        assert_eq!(error.line, Some(2), "{error:?}");
    }

    #[test]
    fn skill_front_matter_is_typed() {
        let parsed = YamlFrontMatter
            .skill("name: s\ndescription: d\nmetadata:\n  short-description: x\n")
            .unwrap();
        assert_eq!(parsed.metadata.short_description.as_deref(), Some("x"));
        assert!(YamlFrontMatter.skill("name: [a]\n").is_err());
        assert!(YamlFrontMatter.is_yaml_value("[a, b]"));
        assert!(!YamlFrontMatter.is_yaml_value("[a, b"));
    }

    /// The rows of the host's own test (asset-library `format/frontmatter.rs`
    /// `is_yaml_value_answers_whether_the_text_alone_parses`) — the codex repair asks this question, so both must answer
    /// alike.
    #[test]
    fn is_yaml_value_refuses_what_the_host_tree_refuses() {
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
