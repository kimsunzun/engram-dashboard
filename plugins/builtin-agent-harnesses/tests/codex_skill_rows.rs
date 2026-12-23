//! The codex skill check through the guest's own front-matter parser — the pair the built-in plugin runs for
//! `settings-skill-format` and the skill walks (`wit.rs` hands [`YamlFrontMatter`] to the codex checks). Moved from the
//! asset library's `format/frontmatter.rs` in S52.3b chunk 7c, where it ran the host's parser through the native codex
//! view; the native view is gone and the host's parser no longer reaches a built-in harness.
// ADR-0336
// ADR-0436

use builtin_agent_harnesses::codex::settings as s;
use builtin_agent_harnesses::frontmatter::YamlFrontMatter;
use engram_dashboard_agent_harness_api::{LaunchMode, SkillFormat, SkillIdentity};

// ── codex skill golden (TRD S25 step-7 §8-1 P3 · M63 · parent §6-2 L1017) ───
//
// The guest's parser through its codex settings check. Expected values
// follow codex's behaviour as recorded upstream (`codex-rs/skills/src/parser_tests.rs` @ rust-v0.156.1 — its six
// tests at L6–22, L24–43, L45–61, L63–79, L81–97 and L99–119) and in
// `docs/research/skill-md-recognition-claude-codex-2026-10-20.md` (fixtures). Where serde-saphyr and
// codex's serde_yaml 0.9.34 may differ, the row says so.

/// The codex chat-mode check of one file with the guest's parser.
fn codex_format(file: &str, folder: &str, text: &str) -> SkillFormat {
    s::skill_format(file, folder, text, &YamlFrontMatter, LaunchMode::Chat)
}

fn skill(text: &str) -> SkillFormat {
    codex_format("SKILL.md", "fallback", text)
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

#[test]
fn upstream_parser_test_rows() {
    // parses_repairs_and_sanitizes_frontmatter
    assert_eq!(
        skill("---\nname:  deploy  service\ndescription: Build for AWS: ECS\nmetadata:\n  short-description:  Deploy   safely\n---\n"),
        valid("deploy service", "Build for AWS: ECS")
    );
    // uses_default_name_and_requires_description
    assert_eq!(
        codex_format("SKILL.md", "demo", "---\ndescription: Demo skill\n---\n"),
        valid("demo", "Demo skill")
    );
    assert_eq!(
        invalid_code(&skill("---\nname: demo\n---\n")),
        Some(("codex-skill-description-empty", None))
    );
    // repairs_short_descriptions_containing_colons_and_apostrophes
    assert_eq!(
        skill("---\nname: short\ndescription: Short skill\nmetadata:\n  short-description: What's included: builds and tests\n---\n"),
        valid("short", "Short skill")
    );
    // repairs_unrecognized_frontmatter_fields_that_need_quotes
    assert_eq!(
        skill("---\nname: unknown\ndescription: Unknown fields\nargument-hint: <duration: e.g. 7d, 2w>\ntags: [next,@supabase/ssr]\n---\n"),
        valid("unknown", "Unknown fields")
    );
    // preserves_block_scalar_bodies_while_repairing_other_fields
    assert_eq!(
        skill("---\nname: block\ndescription: |-\n  Build for AWS: ECS\nargument-hint: <duration: e.g. 7d>\n---\n"),
        valid("block", "Build for AWS: ECS")
    );
    // preserves_overlong_descriptions_and_short_descriptions
    let description = "💡".repeat(1_025);
    let short = "x".repeat(1_025);
    assert_eq!(
        skill(&format!("---\nname: long\ndescription: {description}\nmetadata:\n  short-description: {short}\n---\n")),
        valid("long", &description)
    );
}

#[test]
fn research_fixture_rows() {
    assert_eq!(
        skill("---\nname: c-exact\ndescription: d\n---\nbody"),
        valid("c-exact", "d")
    );
    for file in ["skill.md", "Skill.md"] {
        assert_eq!(
            invalid_code(&codex_format(
                file,
                "c-lower",
                "---\nname: c\ndescription: d\n---\n"
            )),
            Some(("codex-skill-file-name", None)),
            "{file}"
        );
    }
    assert_eq!(
        codex_format("SKILL.md", "c-noname", "---\ndescription: d\n---\n"),
        valid("c-noname", "d")
    );
    assert_eq!(
        codex_format(
            "SKILL.md",
            "c-emptyname",
            "---\nname: \"\"\ndescription: d\n---\n"
        ),
        valid("c-emptyname", "d")
    );
    assert_eq!(
        invalid_code(&skill("---\nname: c-nodesc\n---\n")),
        Some(("codex-skill-description-empty", None))
    );
    assert_eq!(
        invalid_code(&skill("# no front matter\n")),
        Some(("codex-skill-no-front-matter", None))
    );
    // c-badyaml: broken YAML the repair cannot fix (the error line is the file's)
    assert_eq!(
        invalid_code(&skill(
            "---\nname: c-badyaml\ndescription: d\n- item\n---\n"
        )),
        Some(("codex-skill-front-matter", Some(4)))
    );
    // A value starting with `[` that is not YAML on its own is repaired into text.
    assert_eq!(
        skill("---\nname: [unclosed\ndescription: d\n---\n"),
        valid("[unclosed", "d")
    );

    assert_eq!(
        invalid_code(&skill("\u{feff}---\nname: c-bom\ndescription: d\n---\n")),
        Some(("codex-skill-no-front-matter", None))
    );
    assert_eq!(
        skill("---\r\nname: c-crlf\r\ndescription: d\r\n---\r\nbody\r\n"),
        valid("c-crlf", "d")
    );
    assert_eq!(
        codex_format(
            "SKILL.md",
            "c-dir-mismatch",
            "---\nname: c-fm-other\ndescription: d\n---\n"
        ),
        valid("c-fm-other", "d")
    );
    assert_eq!(
        skill("---\nname: Weird Name.v2 한글\ndescription: d\n---\n"), // hangul-ok — non-ASCII name fixture
        valid("Weird Name.v2 한글", "d") // hangul-ok — non-ASCII name fixture
    );
    assert_eq!(
        skill("---\nname: ns:c-colon\ndescription: d\n---\n"),
        valid("ns:c-colon", "d")
    );
    let name64 = "n".repeat(64);
    assert_eq!(
        skill(&format!("---\nname: {name64}\ndescription: d\n---\n")),
        valid(&name64, "d")
    );
    assert_eq!(
        invalid_code(&skill(&format!(
            "---\nname: {}\ndescription: d\n---\n",
            "n".repeat(65)
        ))),
        Some(("codex-skill-name-too-long", None))
    );
}

#[test]
fn repair_rows_through_the_real_parser() {
    let cases: &[(&str, SkillFormat)] = &[
        // colon + space in a plain value, also after a tab
        ("description: Build: x", valid("r", "Build: x")),
        ("description:\tBuild: x", valid("r", "Build: x")),
        // values starting with `[` `{` `@` `` ` `` that are not YAML on their own, in unknown fields
        (
            "tags: [next,@supabase/ssr]\ndescription: d",
            valid("r", "d"),
        ),
        ("a: {x\ndescription: d", valid("r", "d")),
        ("a: @scope/pkg\ndescription: d", valid("r", "d")),
        ("a: `cmd`\ndescription: d", valid("r", "d")),
        // a valid flow value keeps its type and needs no repair
        (
            "tags: [a, b]\nmetadata: {}\ndescription: d",
            valid("r", "d"),
        ),
        // a trailing comment stays outside the quotes
        ("description: Build: x # note", valid("r", "Build: x")),
        // already quoted values are left alone
        ("description: 'Build: x'", valid("r", "Build: x")),
        ("description: \"Build: x\"", valid("r", "Build: x")),
        // block scalars are left alone
        (
            "description: >\n  Build: x\n  more",
            valid("r", "Build: x more"),
        ),
    ];
    for (front, expected) in cases {
        let text = format!("---\nname: r\n{front}\n---\n");
        assert_eq!(&skill(&text), expected, "{front:?}");
    }
}

#[test]
fn a_wrong_typed_name_fails_after_the_repair_with_the_original_error_line() {
    // A valid flow sequence where a string belongs: the repair leaves it, codex rejects the skill.
    assert_eq!(
        invalid_code(&skill("---\nname: [foo]\ndescription: d\n---\n")),
        Some(("codex-skill-front-matter", Some(2)))
    );
    assert_eq!(
        invalid_code(&skill("---\nname: a\ndescription: d\nmetadata: 5\n---\n")),
        Some(("codex-skill-front-matter", Some(4)))
    );
}

#[test]
fn yaml_edges_against_codex_s_reader() {
    // YAML 1.1 booleans are strings under `strict_booleans` (serde_yaml 0.9 reads YAML 1.2: also strings).
    for word in ["yes", "on", "off", "No"] {
        assert_eq!(
            skill(&format!("---\nname: {word}\ndescription: d\n---\n")),
            valid(word, "d"),
            "{word}"
        );
    }
    // `true` is a boolean in both readers; serde-saphyr hands its text to a string field (serde_yaml 0.9 does
    // the same for a plain scalar — not run side by side here).
    assert_eq!(
        skill("---\nname: true\ndescription: d\n---\n"),
        valid("true", "d")
    );
    // A number where a string belongs is taken as its text.
    assert_eq!(
        skill("---\nname: a\ndescription: 123\n---\n"),
        valid("a", "123")
    );
    // Non-string keys are unknown keys and ignored.
    assert_eq!(
        skill("---\n1: x\ntrue: y\nname: a\ndescription: d\n---\n"),
        valid("a", "d")
    );
    // A null name falls back to the folder name.
    assert_eq!(
        codex_format("SKILL.md", "folder", "---\nname: ~\ndescription: d\n---\n"),
        valid("folder", "d")
    );
    // Anchors and aliases expand.
    assert_eq!(
        skill("---\nname: &n a\ndescription: *n\n---\n"),
        valid("a", "a")
    );
    // A duplicate key is an error (serde_yaml: a duplicate struct field — also an error).
    assert_eq!(
        invalid_code(&skill("---\nname: a\nname: b\ndescription: d\n---\n")),
        Some(("codex-skill-front-matter", Some(3)))
    );
    // A whitespace-only block reaches the parser (codex parses it too).
    assert_eq!(
        invalid_code(&skill("---\n   \n---\n")),
        Some(("codex-skill-description-empty", None))
    );
}
