//! Hook components: the placeholder rewrite of a hook definition and the path rule that guards it — a port of the
//! agent crate's `backend/hooks.rs` (the host keeps its own copy for its launch check, which refuses an unsafe hook
//! folder before any launch; this copy refuses it again where the guest writes the definition).
// ADR-0420

use std::ops::Range;

use serde_json::{json, Map, Value};

use crate::os::Os;

/// Problem code: a hook's definition uses the placeholder while its folder path cannot be put into a command as is.
/// `args` = `{hook: library path, path: the folder as forward-slash text}`.
// ADR-0420
pub const HOOK_PATH_UNSAFE: &str = "hook-path-unsafe";

/// The placeholder, braced — replaced wherever it appears.
const BRACED: &str = "${CLAUDE_PLUGIN_ROOT}";
/// The placeholder, unbraced — replaced only when the next character cannot continue a variable name.
const UNBRACED: &str = "$CLAUDE_PLUGIN_ROOT";

/// A refusal: its code and its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub args: Value,
}

/// `definition` (the hook folder `dir`'s `hooks` object) with `${CLAUDE_PLUGIN_ROOT}` and `$CLAUDE_PLUGIN_ROOT` replaced, in
/// every string value at any depth (object keys stay), by the hook folder as forward-slash text — the spelling claude
/// itself substitutes on Windows. Every other text stays as written. `Err` = [`path_rule`]'s refusal.
// ADR-0420
pub fn rewrite(
    os: Os,
    hook: &str,
    dir: &str,
    definition: &Map<String, Value>,
) -> Result<Map<String, Value>, Refusal> {
    path_rule(os, hook, dir, definition)?;
    let root = os.forward_slash_text(dir);
    Ok(definition
        .iter()
        .map(|(key, value)| (key.clone(), rewritten(value, &root)))
        .collect())
}

/// The path rule of the placeholder: when a string value of `definition` uses it, the folder (forward-slash text) holds
/// no backtick, no typographic double quote (U+201C · U+201D · U+201E — PowerShell reads each as `"`), no `$` in the
/// folder's own name, no `$` in another component unless it is that component's last character, and on a host without
/// Windows path rules no `"`, `\` or control character. A definition without the placeholder always passes.
// ADR-0420
pub fn path_rule(
    os: Os,
    hook: &str,
    dir: &str,
    definition: &Map<String, Value>,
) -> Result<(), Refusal> {
    if !definition.values().any(uses_placeholder) {
        return Ok(());
    }
    let text = os.forward_slash_text(dir);
    if folder_text_is_safe(os, &text) {
        return Ok(());
    }
    Err(Refusal {
        code: HOOK_PATH_UNSAFE,
        args: json!({ "hook": hook, "path": text }),
    })
}

fn folder_text_is_safe(os: Os, text: &str) -> bool {
    if text.contains(['`', '\u{201C}', '\u{201D}', '\u{201E}']) {
        return false;
    }
    if !os.windows_paths()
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

fn rewritten(value: &Value, root: &str) -> Value {
    match value {
        Value::String(text) => {
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(found) = next_placeholder(rest) {
                out.push_str(&rest[..found.start]);
                out.push_str(root);
                rest = &rest[found.end..];
            }
            out.push_str(rest);
            Value::String(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| rewritten(item, root)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), rewritten(value, root)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(command: &str) -> Map<String, Value> {
        json!({ "Stop": [{ "hooks": [{ "type": "command", "command": command }] }] })
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn both_placeholder_spellings_become_the_forward_slash_folder() {
        let out = rewrite(
            Os::Windows,
            "team/hooks/n",
            r"D:\Lib\n",
            &definition(
                "node \"${CLAUDE_PLUGIN_ROOT}/a.js\" $CLAUDE_PLUGIN_ROOT/b $CLAUDE_PLUGIN_ROOTX",
            ),
        )
        .unwrap();
        assert_eq!(
            out["Stop"][0]["hooks"][0]["command"],
            "node \"D:/Lib/n/a.js\" D:/Lib/n/b $CLAUDE_PLUGIN_ROOTX"
        );
    }

    #[test]
    fn an_unsafe_folder_is_refused_only_when_the_placeholder_is_used() {
        for dir in [r"D:\a`b\n", r"D:\a\n$", r"D:\a$b\n", "D:\\a\u{201C}\\n"] {
            let refused =
                rewrite(Os::Windows, "h", dir, &definition("$CLAUDE_PLUGIN_ROOT/x")).unwrap_err();
            assert_eq!(refused.code, HOOK_PATH_UNSAFE, "{dir}");
            assert!(
                rewrite(Os::Windows, "h", dir, &definition("echo hi")).is_ok(),
                "{dir}"
            );
        }
        assert!(rewrite(
            Os::Windows,
            "h",
            r"\\srv\team$\n",
            &definition("$CLAUDE_PLUGIN_ROOT")
        )
        .is_ok());
        assert!(rewrite(
            Os::Linux,
            "h",
            r"/a\b/n",
            &definition("$CLAUDE_PLUGIN_ROOT")
        )
        .is_err());
    }
}
