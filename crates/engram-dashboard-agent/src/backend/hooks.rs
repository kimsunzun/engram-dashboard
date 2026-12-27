//! Hook components, backend-neutral — the hook component a launch plan carries ([`HookRef`]) and the path rule
//! ([`path_rule`]) the launch check calls, so a hook whose placeholder rewrite would be refused is refused on its entry
//! before any launch. The rewrite itself is the harness translation's (the built-in plugin's `hooks.rs`, which holds its
//! own copy of the rule).
// ADR-0420

use std::ops::Range;
use std::path::{Path, PathBuf};

use engram_dashboard_platform::fs::forward_slash_text;
use engram_dashboard_platform::os::windows_paths;
use serde_json::{json, Map, Value};

use crate::launch::Reason;

/// Problem code: a hook's definition uses the placeholder while its folder path cannot be put into a command as is
/// (see [`path_rule`]). `args` = `{hook: library path, path: the folder as forward-slash text}`.
// ADR-0420
pub const HOOK_PATH_UNSAFE: &str = "hook-path-unsafe";

/// The placeholder, braced — read wherever it appears.
const BRACED: &str = "${CLAUDE_PLUGIN_ROOT}";
/// The placeholder, unbraced — read only when the next character cannot continue a variable name.
const UNBRACED: &str = "$CLAUDE_PLUGIN_ROOT";

/// One hook component to carry — a library folder holding `hooks.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRef {
    /// The hook folder's library path (`team/hooks/notify`) — what its notices and refusals name.
    pub path: String,
    /// The hook folder, absolute. Its scripts run in place; nothing is copied into the volatile folder.
    pub dir: PathBuf,
    /// The `hooks` object of its `hooks.json`, as read — placeholders not rewritten.
    pub definition: Map<String, Value>,
}

/// The path rule of the placeholder: when a string value of `definition` uses it, the folder `dir` (forward-slash
/// text) must be UTF-8 and hold:
/// - no backtick;
/// - no typographic double quote `“` `”` `„` (U+201C · U+201D · U+201E) — PowerShell reads each as `"`, so it would
///   end the author's double quotes (measured, PowerShell 7.5);
/// - no `$` in the hook folder's own name (the last component) — the template's next text follows it (`notify$` with
///   `$CLAUDE_PLUGIN_ROOT-v2` reads `$-`);
/// - no `$` in any other component (the text between two `/`) unless it is that component's last character;
/// - on a host without Windows path rules, also no `"`, `\` or control character.
///
/// Inside the double quotes help recommends, Git Bash and PowerShell expand `$(…)`, `${…}`, `$name`, backticks and the
/// special parameters (`$$`, `$?`, `$1` …), while a `$` followed by `/` stays literal in both — so a hook below a
/// hidden share (`//srv/team$/library/…`) passes. A placeholder in single quotes or unquoted is the author's risk.
/// `Err` = [`HOOK_PATH_UNSAFE`] naming `hook` (the library path); a definition without the placeholder always passes.
// ADR-0420
pub fn path_rule(hook: &str, dir: &Path, definition: &Map<String, Value>) -> Result<(), Reason> {
    if !definition.values().any(uses_placeholder) {
        return Ok(());
    }
    let text = forward_slash_text(dir);
    if dir.to_str().is_some() && folder_text_is_safe(&text) {
        return Ok(());
    }
    Err(Reason {
        code: HOOK_PATH_UNSAFE.to_string(),
        args: json!({ "hook": hook, "path": text }),
        line: None,
    })
}

fn folder_text_is_safe(text: &str) -> bool {
    if text.contains(['`', '\u{201C}', '\u{201D}', '\u{201E}']) {
        return false;
    }
    if !windows_paths()
        && text
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
    {
        return false;
    }
    let mut components = text.trim_end_matches('/').split('/').rev();
    let name = components.next().unwrap_or_default();
    !name.contains('$')
        && components.all(|component| {
            component
                .find('$')
                .is_none_or(|at| at + 1 == component.len())
        })
}

/// The byte range of the first placeholder in `text`.
fn next_placeholder(text: &str) -> Option<Range<usize>> {
    let continues_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(found) = text[from..].find('$') {
        let at = from + found;
        let tail = &text[at..];
        if tail.starts_with(BRACED) {
            return Some(at..at + BRACED.len());
        }
        if let Some(after) = tail.strip_prefix(UNBRACED) {
            if !after.starts_with(continues_name) {
                return Some(at..at + UNBRACED.len());
            }
        }
        from = at + 1;
    }
    None
}

fn uses_placeholder(value: &Value) -> bool {
    match value {
        Value::String(text) => next_placeholder(text).is_some(),
        Value::Array(items) => items.iter().any(uses_placeholder),
        Value::Object(map) => map.values().any(uses_placeholder),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    /// One handler running `command` on `Stop`.
    fn running(command: &str) -> Value {
        json!({ "Stop": [{ "hooks": [{ "type": "command", "command": command }] }] })
    }

    /// A folder the rule refuses whenever the placeholder is used.
    const UNSAFE: &str = "/lib/notify$$";

    /// Both spellings are found in every string value, at any depth; an object key is not one.
    #[test]
    fn both_placeholder_spellings_are_found_in_every_string_value() {
        for value in [
            running("node \"${CLAUDE_PLUGIN_ROOT}/x.js\""),
            running("$CLAUDE_PLUGIN_ROOT/x"),
            running("echo $CLAUDE_PLUGIN_ROOTS $CLAUDE_PLUGIN_ROOT"),
            running("$CLAUDE_PLUGIN_ROOT-x"),
            json!({ "PreToolUse": [{ "matcher": "${CLAUDE_PLUGIN_ROOT}" }] }),
            json!({ "PreToolUse": [{ "hooks": [{ "args": [null, "$CLAUDE_PLUGIN_ROOT/a"] }] }] }),
        ] {
            assert!(
                path_rule("h", Path::new(UNSAFE), &definition(value.clone())).is_err(),
                "{value}"
            );
        }
        assert_eq!(
            path_rule(
                "h",
                Path::new(UNSAFE),
                &definition(json!({ "${CLAUDE_PLUGIN_ROOT}": [] }))
            ),
            Ok(())
        );
    }

    /// An unbraced placeholder followed by a name character is another variable, and no other variable or lone `$` is it.
    #[test]
    fn other_variables_and_longer_names_are_not_the_placeholder() {
        for command in [
            "$CLAUDE_PLUGIN_ROOTS/x",
            "$CLAUDE_PLUGIN_ROOT_2/x",
            "$CLAUDE_PLUGIN_DATA/x",
            "${CLAUDE_PLUGIN_DATA}/x",
            "$CLAUDE_PROJECT_DIR/x",
            "${CLAUDE_PLUGIN_ROOT/x",
            "echo $ $$ ${x}",
        ] {
            assert_eq!(
                path_rule("h", Path::new(UNSAFE), &definition(running(command))),
                Ok(()),
                "{command}"
            );
        }
    }

    /// The path rule with the placeholder used: a `$` ending a component above the hook folder passes (a hidden share);
    /// `$$`, `$?`, `$1`, `$name`, `${x}`, `$(x)`, a backtick, each of `“ ” „` and any `$` in the hook folder's own
    /// name (even last) are refused, one fixture each, naming the hook and the folder.
    #[test]
    fn a_folder_path_the_shells_would_expand_is_refused_when_the_placeholder_is_used() {
        let uses = running("node \"${CLAUDE_PLUGIN_ROOT}/x.js\"");
        for folder in [
            "//srv/team$/x",
            "//srv/team$/library/hooks/notify",
            "/lib/$/x",
            "/lib/a b/x",
            "/lib/a\u{2018}b\u{FF02}/x",
        ] {
            assert_eq!(
                path_rule(
                    "team/hooks/notify",
                    Path::new(folder),
                    &definition(uses.clone())
                ),
                Ok(()),
                "{folder}"
            );
        }
        for folder in [
            "/lib/notify$$",
            "/lib/a$?/x",
            "/lib/a$1/x",
            "/lib/$name/x",
            "/lib/${x}/y",
            "/lib/$(x)/y",
            "/lib/a`x`/y",
            "/lib/end`",
            "/lib/a\u{201C}b/x",
            "/lib/a\u{201D};x;\u{201C}b/x",
            "/lib/a\u{201E}b/x",
            "/lib/hooks/notify$",
            "/lib/hooks/notify$/",
            "/lib/team$",
        ] {
            assert_eq!(
                path_rule(
                    "team/hooks/notify",
                    Path::new(folder),
                    &definition(uses.clone())
                ),
                Err(Reason {
                    code: HOOK_PATH_UNSAFE.to_string(),
                    args: json!({ "hook": "team/hooks/notify", "path": folder }),
                    line: None,
                }),
                "{folder}"
            );
        }
    }

    /// `"`, `\` and a control character are refused only on a host without Windows path rules (on Windows a `\` is a
    /// separator and the others cannot be in a path).
    #[test]
    fn quote_backslash_and_control_characters_are_refused_off_windows_only() {
        let uses = definition(running("$CLAUDE_PLUGIN_ROOT/x"));
        for folder in ["/lib/a\"b", r"/lib/a\b", "/lib/a\u{7}b"] {
            assert_eq!(
                path_rule("h", Path::new(folder), &uses).is_err(),
                !windows_paths(),
                "{folder:?}"
            );
        }
    }

    /// A folder path that is not UTF-8 is refused — its lossy text would name another folder in the command.
    #[test]
    fn a_folder_path_that_is_not_utf8_is_refused() {
        let folder = engram_dashboard_platform::testing::non_utf8_path("/lib/hooks/notify");
        let refused = path_rule(
            "team/hooks/notify",
            &folder,
            &definition(running("$CLAUDE_PLUGIN_ROOT/x")),
        )
        .unwrap_err();
        assert_eq!(refused.code, HOOK_PATH_UNSAFE);
        assert_eq!(refused.args["path"], forward_slash_text(&folder));
    }

    /// Without the placeholder no folder path is refused — the path never reaches a command through Engram.
    #[test]
    fn a_definition_without_the_placeholder_passes_whatever_its_folder() {
        let plain = definition(running("node /opt/x.js $CLAUDE_PLUGIN_DATA"));
        for folder in ["/lib/notify$$", "/lib/a`b", "/lib/$(x)"] {
            assert_eq!(
                path_rule("h", Path::new(folder), &plain),
                Ok(()),
                "{folder}"
            );
        }
    }
}
