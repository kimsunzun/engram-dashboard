//! The chat-mode codex cases of the settings golden (`tests/fixtures/harness-golden/settings.json`, a frozen record of
//! the native settings view) replayed against the native functions chat `materialize` calls: the skill-name rule
//! ([`super::launch`]'s `accepts_skill_name`), the `-c` guard ([`cmdline::config_args`]) and the assembled line
//! ([`cmdline::assembled`]). The launch check asks the built-in plugin's codex view instead, and the guest crate's
//! `tests/golden.rs` replays the same cases on that view — so while both replays pass, the check and the launch judge
//! a chat launch by the same rules. Removed with this chat path (`chat.legacy`, S52.5).
// ADR-0436
// ADR-0441

#[path = "../../../tests/harness_golden/mod.rs"]
mod harness_golden;

use serde_json::{json, Value};

use self::harness_golden::{assert_replay, at, fill, fill_text, Norm, Replay};
use super::cmdline;
use super::launch::accepts_skill_name;
use crate::backend::hooks::HookRef;
use crate::backend::settings_check::{CommandLine, ConfigOrigin};
use crate::launch::Reason;
use crate::profile::AgentOutputFormat;

const NAME: &str = "settings.json";
const GOLDEN: &str = include_str!("../../../tests/fixtures/harness-golden/settings.json");

/// The case id prefixes replayed here — every chat-mode case of a rule the chat launch applies.
const PREFIXES: [&str; 3] = [
    "codex/accepts-skill-name/chat/",
    "codex/command-line-args/",
    "codex/command-line-fits/chat/",
];

fn reason(reason: &Reason, norm: &Norm) -> Value {
    // A hook-path-unsafe reason names the hook folder as forward-slash text — kept as written (the fixture's rule).
    let args = if reason.code == "hook-path-unsafe" {
        Norm::hooks().json(&reason.args)
    } else {
        norm.json(&reason.args)
    };
    json!({ "code": reason.code, "args": args, "line": reason.line })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} is a string: {value}"))
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|v| fill_text(v.as_str().expect("a string")))
                .collect()
        })
        .unwrap_or_default()
}

/// What the native chat path answers for one case's input, in the fixture's shape.
fn answer(input: &Value) -> Value {
    let norm = Norm::default();
    match text(input, "call") {
        "settings-accepts-skill-name" => {
            assert_eq!(text(input, "mode"), "chat", "{input}");
            json!(accepts_skill_name(text(input, "name")))
        }
        "settings-command-line-args" => match cmdline::config_args(&fill(&input["raw"])) {
            Ok(args) => json!({ "ok": args.iter().map(|a| norm.text(a)).collect::<Vec<_>>() }),
            Err(r) => json!({ "err": reason(&r, &norm) }),
        },
        "settings-command-line-fits" => {
            let line = &input["line"];
            assert_eq!(text(line, "mode"), "chat", "{input}");
            let cwd = at(text(line, "cwd"));
            let extra_args = strings(&line["extra_args"]);
            let config_args = strings(&line["config_args"]);
            let config_origins: Vec<ConfigOrigin> = line["config_origins"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| ConfigOrigin {
                    source: text(o, "source").to_owned(),
                    line: o["line"].as_u64().map(|l| l as u32),
                })
                .collect();
            let hooks: Vec<HookRef> = line["hooks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| HookRef {
                    path: text(h, "path").to_owned(),
                    dir: at(text(h, "dir")),
                    definition: fill(&h["definition"])
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                })
                .collect();
            let command_line = CommandLine {
                mode: AgentOutputFormat::StreamJson,
                cwd: &cwd,
                extra_args: &extra_args,
                config_args: &config_args,
                config_origins: &config_origins,
                hooks: &hooks,
                instructions: line["instructions"].as_str(),
            };
            match cmdline::assembled(&command_line) {
                Ok(assembly) => json!({
                    "ok": assembly.notices.iter().map(|n| reason(n, &norm)).collect::<Vec<_>>()
                }),
                Err(r) => json!({ "err": reason(&r, &norm) }),
            }
        }
        other => panic!("no chat rule replays {other}"),
    }
}

#[test]
fn the_chat_launch_rules_reproduce_the_settings_golden() {
    let golden: Value = serde_json::from_str(GOLDEN).expect("the settings golden parses");
    let cases: Vec<&Value> = golden["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|case| PREFIXES.iter().any(|p| text(case, "id").starts_with(p)))
        .collect();
    for prefix in PREFIXES {
        assert!(
            cases
                .iter()
                .any(|case| text(case, "id").starts_with(prefix)),
            "the golden holds no {prefix} case"
        );
    }
    let results = cases
        .into_iter()
        .map(|case| {
            Replay::plain(
                text(case, "id").to_owned(),
                case["expected"].clone(),
                answer(&case["input"]),
            )
        })
        .collect();
    assert_replay(NAME, "(frozen — no regenerate)", &[], results);
}
