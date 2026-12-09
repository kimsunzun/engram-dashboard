//! The codex command-line guard and budget — what a codex launch command line can carry and whether it fits in cmd's
//! 8191 UTF-16 units. Shared by the settings checks (`settings.rs`) and the launch (`launch.rs`), so the check and
//! the launch count the same line the same way: both call [`assembled`], which counts the line the hook assembly gives
//! (`hook_assembly.rs`) — the raw settings without their hooks lines, then the terminal hook lines. A port of the agent
//! crate's `backend/codex/cmdline.rs`.
//!
//! The count mirrors the native budget (the agent crate's count, so the goldens hold) rather than the line the host
//! builds: per argument its UTF-16 length, plus 1 for every `"` and every `\` (a `"` gets a `\` before it;
//! backslashes before a `"` or the closing quote are doubled), plus 3 (two wrapping quotes and the separator). The
//! priming value's backslashes are not doubled (see [`needed_with`]). Pieces only the launch knows (the program path,
//! the resume id, the control URL) are counted at a fixed bound, and the wrapper at the native `cmd /c` share
//! ([`wrapper_cost`]). The line is sized as if wrapped on every OS, so a line is judged the same on every machine.
//! This is the guest's advance check, which the settings checks and the launch share; the host enforces the final
//! 8191 limit on the real console line it builds (the WIT `launch-spec` wrapping).
// ADR-0337

use engram_dashboard_agent_harness_api::{ConfigOrigin, HookRef, LaunchMode};
use serde_json::{json, Map, Value};

use super::chat::{self, CHAT_BUDGET_ADVICE};
use super::hook_assembly::{
    hook_assembly, hooks_line_readable, is_hooks_line, HookAssembly, TERMINAL_HOOK_BUDGET_ADVICE,
};
use super::{
    mcp_override_value, Reason, APPROVAL_FLAG, APPROVAL_ON_REQUEST, APP_SERVER_STDIO_FLAG,
    APP_SERVER_SUBCOMMAND, CD_FLAG, CHAT_OVER_ACP, CMD_LINE_LIMIT_UTF16, CODEX_PROGRAM,
    CONFIG_OVERRIDE_FLAG, DEVELOPER_INSTRUCTIONS_KEY, MCP_URL_BUDGET, NEWLINE_REPLACEMENT,
    RESUME_SUBCOMMAND, SANDBOX_FLAG, SANDBOX_WORKSPACE_WRITE, TOKEN_ENV,
};
use crate::os::{text_is_cli_safe, Os};

/// The program token of the native wrapper — the `cmd.exe` path, quoted — counted at Windows `MAX_PATH` (260) + 2
/// quotes, not the resolved path, which neither the check nor the launch sees.
const PROGRAM_TOKEN_BOUND: usize = 262;

/// Room kept for the npm shim `codex.cmd`, whose line cmd expands again — and the 8191 limit applies to that expanded
/// line too (measured: a line that fits but whose expansion reaches 8192 fails with "The input line is too long"). A
/// fixed margin, because a pure check cannot read where node and npm are installed. The chat budget keeps it too (`chat.rs`).
pub(crate) const SHIM_MARGIN: usize = 300;

/// The switch the native wrapper put before the CLI (`cmd /c`). Counted on every OS; the host's wrapping adds
/// `/d /v:off /s` and an outer quote pair, which this count does not hold — the host checks the real line.
const CMD_RUN_SWITCH: &str = "/c";

/// A placeholder thread id at the length of every real one — a fresh launch is counted as if it resumed.
const RESUME_ID_BOUND: &str = "00000000-0000-0000-0000-000000000000";

/// One launch command line as the budget check and the hook assembly read it (the WIT `command-line`, borrowed).
pub(crate) struct Line<'a> {
    pub(crate) mode: LaunchMode,
    pub(crate) cwd: &'a str,
    pub(crate) extra_args: &'a [String],
    pub(crate) config_args: &'a [String],
    /// One per `config_args` entry, at the same index.
    pub(crate) config_origins: &'a [ConfigOrigin],
    pub(crate) hooks: &'a [HookRef],
    pub(crate) instructions: Option<&'a str>,
}

/// Why a priming text cannot go on the codex terminal command line — the first character the rule refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PrimingRefusal {
    pub(crate) bad: char,
}

/// The `key=value` strings of one raw codex value. `Err` = not an array of strings.
pub(crate) fn config_lines(raw: &Value) -> Result<Vec<&str>, Reason> {
    let Value::Array(items) = raw else {
        return Err(Reason::new("codex-config-not-a-list", json!({}), None));
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            item.as_str().ok_or_else(|| {
                Reason::new("codex-config-not-a-list", json!({ "index": index }), None)
            })
        })
        .collect()
}

/// Whether codex can split one `-c` line (at the first `=`, the key trimmed). `Err` = no `=`, an empty key, or a
/// line that starts with `-` after trimming (codex exits at startup on the first two; clap would likely read the third
/// as an option, and no codex key starts with `-`).
pub(crate) fn split_config_line(index: usize, line: &str) -> Result<(), Reason> {
    let invalid = || {
        Reason::new(
            "codex-config-line-invalid",
            json!({ "index": index, "line": line }),
            None,
        )
    };
    if line.trim_start().starts_with('-') {
        return Err(invalid());
    }
    let (key, _) = line.split_once('=').ok_or_else(invalid)?;
    if key.trim().is_empty() {
        return Err(invalid());
    }
    Ok(())
}

/// The arguments one raw codex value adds — `-c`, `key=value`, `-c`, `key=value`, … (flag and value alternating),
/// each line exactly as written. Each line first passes the `-c` split rule (`codex-config-line-invalid`), then
/// either:
/// - a hooks line ([`is_hooks_line`] — the predicate the hook assembly splits by): the assembly must be able to fold
///   it ([`hooks_line_readable`], `codex-hooks-unreadable` otherwise), and the guard below is skipped — the assembly
///   consumes every hooks line and writes what it keeps through its own writer and guard (ADR-0420, ADR-0422);
/// - any other line: the guard — a line [`text_is_cli_safe`] refuses, or one with an odd number of `"`, is
///   `codex-config-unsafe-char`.
///
/// Why an odd `"` count is refused — a `"` survives `cmd.exe /c` but flips cmd's quote state for every later
/// argument; the priming argument that follows the preset lines holds `<` and `>`, safe only while that state is
/// balanced when it arrives. Any `'` is fine.
// ADR-0337
// ADR-0420
pub(crate) fn config_args(raw: &Value) -> Result<Vec<String>, Reason> {
    let mut args = Vec::new();
    for (index, line) in config_lines(raw)?.into_iter().enumerate() {
        split_config_line(index, line)?;
        hooks_line_readable(index, line)?;
        let guarded = !is_hooks_line(line);
        if guarded && (!text_is_cli_safe(line) || line.matches('"').count() % 2 == 1) {
            return Err(Reason::new(
                "codex-config-unsafe-char",
                json!({ "index": index, "line": line }),
                None,
            ));
        }
        args.push(CONFIG_OVERRIDE_FLAG.to_owned());
        args.push(line.to_owned());
    }
    Ok(args)
}

/// The codex terminal priming value `developer_instructions='…'` for `text`, or the first character that cannot be
/// carried.
///
/// - Wrapped in a TOML literal string (single quotes), which has no escapes — so a `'` cannot be held.
/// - Refused rather than escaped: `'` breaks the TOML literal, `"` and `\` the command-line quoting around it, `%`
///   cmd's variable expansion (done even inside quotes); control characters other than CR / LF are refused too.
/// - Line breaks become the two characters `\n` — a real LF makes cmd cut the line there with no error.
/// - A text with no space (U+0020) also may not hold `% & ^ | < >`: it goes on the line unquoted and cmd acts on them.
/// - The guard reads the text before the replacement — after it, the replacement's own backslashes would trip it.
// ADR-0215
pub(crate) fn priming_value(text: &str) -> Result<String, PrimingRefusal> {
    let quoted_on_the_line = text.contains(' ');
    if let Some(bad) = text.chars().find(|c| {
        let line_break = matches!(c, '\n' | '\r');
        matches!(c, '\'' | '"' | '%' | '\\')
            || (!line_break && c.is_control())
            || (!line_break && !quoted_on_the_line && !text_is_cli_safe(c.encode_utf8(&mut [0; 4])))
    }) {
        return Err(PrimingRefusal { bad });
    }
    let single_line = text
        .replace("\r\n", NEWLINE_REPLACEMENT)
        .replace(['\n', '\r'], NEWLINE_REPLACEMENT);
    Ok(format!("{DEVELOPER_INSTRUCTIONS_KEY}='{single_line}'"))
}

/// Whether the terminal `--cd` value reaches codex as the folder it names — `false` when it holds two or more `%`
/// (cmd expands `%NAME%` even inside quotes), a `"` (it would end the quotes early), a control character (an LF cuts
/// the line), or one of `& ^ | < >` with no space (U+0020; with one the whole value is quoted and cmd takes them
/// literally). A single `%` passes: nothing else on the line holds a `%` to pair with it but `extra_args`. The one
/// rule of both the terminal launch and `settings-working-folder-blocks`.
// ADR-0353
pub(crate) fn cwd_reaches_codex_unchanged(cwd: &str) -> bool {
    let quoted_on_the_line = cwd.contains(' ');
    cwd.matches('%').count() < 2
        && !cwd.chars().any(|c| c == '"' || c.is_control())
        && (quoted_on_the_line || !cwd.contains(['&', '^', '|', '<', '>']))
}

/// The hook assembly of `line` ([`hook_assembly`]) when the command line it gives fits: [`fits_with`] over the
/// assembly's non-hook `config_args` and, in terminal mode, its `hook_args` right after them — the native JSON mode counts
/// no hook line, the thread config carries the hooks; a chat line over ACP ([`CHAT_OVER_ACP`]) is [`acp_chat_fits`]. The
/// one entry point of the check (its notices) and `materialize` (its lines), so both count the same line. `Err` = the
/// assembly's refusal, or the count's.
// ADR-0337
// ADR-0420
pub(crate) fn assembled(os: Os, line: &Line<'_>) -> Result<HookAssembly, Reason> {
    let assembly = hook_assembly(os, line)?;
    if line.mode == LaunchMode::Chat && CHAT_OVER_ACP {
        acp_chat_fits(&assembly)?;
    } else {
        fits_with(line, &assembly.config_args, &assembly.hook_args)?;
    }
    Ok(assembly)
}

/// The `CODEX_PATH` the ACP chat count assumes: an `.exe` path of Windows `MAX_PATH` (260) holding a space, so Node quotes
/// it (+2) — never below a real one.
fn codex_exe_bound() -> String {
    let mut path = String::from(r"C:\ ");
    path.push_str(&"x".repeat(260 - path.len() - ".exe".len()));
    path.push_str(".exe");
    path
}

/// Whether the chat line over ACP fits — the `app-server` command codex-acp starts, rendered as the chat launch renders it
/// (`chat::startup_args` / `chat::startup_line`): the hook object as one `-c hooks=…` argument and the provider overrides
/// the preset lines configure, behind a `codex.exe` at [`codex_exe_bound`] started directly. The preset lines, the MCP
/// attachment, the profile's extra args (refused in chat) and the instructions are not on that line. What only the launch
/// knows — the real `CODEX_PATH` and its form, a profile `MODEL_PROVIDER` or `CODEX_CONFIG` — the launch counts on the line
/// it renders; a `.cmd` `CODEX_PATH` (an npm shim the chat launch could not follow) has the smaller budget there, so a hook set
/// this check passes can still be refused at that launch. `Err` = `command-line-too-long` (`{needed, limit}`, with
/// `hooks_counted` and the chat `advice` when hooks are on the line) or `codex-config-line-invalid` (`{index, line}`: a
/// preset argument the thread config cannot take, counted over the assembly's preset lines).
// ADR-0420
// ADR-0483
pub(crate) fn acp_chat_fits(assembly: &HookAssembly) -> Result<(), Reason> {
    let mut config = Map::new();
    let preset = chat::preset_config(&assembly.config_args)
        .map_err(|_| invalid_preset_line(&assembly.config_args))?;
    for (key, value) in preset {
        config.insert(key, value);
    }
    if let Some(hooks) = &assembly.hook_config {
        config.insert(chat::HOOKS_KEY.to_owned(), hooks.clone());
    }
    let args = chat::startup_args(&config, None);
    let rendered = chat::direct_line(&codex_exe_bound(), &args);
    let limit = chat::DIRECT_LINE_LIMIT_UTF16;
    let needed = rendered.encode_utf16().count();
    if needed > limit {
        let mut args = json!({ "needed": needed, "limit": limit });
        if assembly.hook_config.is_some() {
            args["hooks_counted"] = json!(true);
            args["advice"] = json!(CHAT_BUDGET_ADVICE);
        }
        return Err(Reason::new("command-line-too-long", args, None));
    }
    Ok(())
}

/// `codex-config-line-invalid` for the first `-c` pair of `config_args` that [`chat::preset_config`] refuses: `index` = the
/// pair's place, `line` = its last argument.
fn invalid_preset_line(config_args: &[String]) -> Reason {
    let (index, line) = config_args
        .chunks(2)
        .enumerate()
        .find(|(_, pair)| {
            !matches!(pair, [flag, line] if flag == CONFIG_OVERRIDE_FLAG && line.contains('='))
        })
        .map(|(index, pair)| (index, pair.last().cloned().unwrap_or_default()))
        .unwrap_or_default();
    Reason::new(
        "codex-config-line-invalid",
        json!({ "index": index, "line": line }),
        None,
    )
}

/// Whether the whole launch command line of `line` — with `config_args` and `hook_args` in place of
/// `line.config_args` — fits in [`CMD_LINE_LIMIT_UTF16`], counted as an upper bound (see the module doc). Pieces,
/// after the wrapper (the program token at [`PROGRAM_TOKEN_BOUND`], `/c`, `codex`, [`SHIM_MARGIN`]):
/// - terminal = `resume <uuid>` (always counted) + `--cd <cwd> -s workspace-write -a on-request` + `extra_args` +
///   `config_args` + `hook_args` + the MCP attachment at its bound + the priming value of `instructions`;
/// - JSON = `app-server --stdio` + `extra_args` + `config_args` + the MCP attachment at its bound. `instructions` is
///   neither counted nor checked there — the JSON mode sends them in the protocol, not on the line.
///
/// `Err` = `codex-priming-unsafe-char` (terminal: `instructions` holds a character [`priming_value`] refuses) or
/// `command-line-too-long` (`{needed, limit}`; with hook lines on the line also `hooks_counted: true` and `advice`).
// ADR-0337
// ADR-0420
fn fits_with(line: &Line<'_>, config_args: &[String], hook_args: &[String]) -> Result<(), Reason> {
    let needed = needed_with(line, config_args, hook_args)?;
    if needed > CMD_LINE_LIMIT_UTF16 {
        let mut args = json!({ "needed": needed, "limit": CMD_LINE_LIMIT_UTF16 });
        if !hook_args.is_empty() {
            args["hooks_counted"] = json!(true);
            args["advice"] = json!(TERMINAL_HOOK_BUDGET_ADVICE);
        }
        return Err(Reason::new("command-line-too-long", args, None));
    }
    Ok(())
}

/// One text's share of the count: its UTF-16 length with every `"` and every `\` counted twice. Also the measure of
/// the control URL's bound ([`MCP_URL_BUDGET`]).
pub(crate) fn units(text: &str) -> usize {
    text.encode_utf16().count() + text.chars().filter(|c| matches!(c, '"' | '\\')).count()
}

/// The upper-bound cost of one argument: [`units`] + 2 wrapping quotes + 1 separator.
fn arg_cost(arg: &str) -> usize {
    units(arg) + 3
}

/// The wrapper's share as the native budget counts it: the program token, then `/c` and `codex`, each unquoted after
/// a separator, and the shim. It mirrors the native `cmd /c` wrapping, not the host's (WIT `launch-spec`): the count
/// is the shared advance check, and the host enforces the final 8191 limit on the real console line.
fn wrapper_cost() -> usize {
    PROGRAM_TOKEN_BOUND + 1 + CMD_RUN_SWITCH.len() + 1 + CODEX_PROGRAM.len() + SHIM_MARGIN
}

/// The count [`fits_with`] compares with the limit: the wrapper, every argument of [`counted_args_with`] at its
/// upper-bound cost, and the priming value of `line.instructions` (terminal only). `Err` = `codex-priming-unsafe-char`.
fn needed_with(
    line: &Line<'_>,
    config_args: &[String],
    hook_args: &[String],
) -> Result<usize, Reason> {
    let on_the_line = match line.mode {
        LaunchMode::Terminal => line.instructions,
        LaunchMode::Chat => None,
    };
    let priming = on_the_line
        .map(priming_value)
        .transpose()
        .map_err(|refusal| {
            Reason::new(
                "codex-priming-unsafe-char",
                json!({ "char": refusal.bad.to_string() }),
                None,
            )
        })?;
    // The priming value holds no `"` and no `\` of its own (refused above); its only backslashes are the `\n`
    //   replacements, each followed by `n` — never doubled. So its exact cost is its length + 3.
    let priming_cost = priming.map_or(0, |value| {
        arg_cost(CONFIG_OVERRIDE_FLAG) + value.encode_utf16().count() + 3
    });
    Ok(wrapper_cost()
        + counted_args_with(line, config_args, hook_args)
            .iter()
            .map(|arg| arg_cost(arg))
            .sum::<usize>()
        + priming_cost)
}

/// The arguments after `codex`, in launch order, with the bounded pieces at their bound — everything [`needed_with`]
/// counts except the priming value: the mode's fixed arguments, `extra_args`, `config_args`, then `hook_args` (where
/// `terminal-launch` puts them), then the MCP attachment naming the token variable the host substitutes.
fn counted_args_with(line: &Line<'_>, config_args: &[String], hook_args: &[String]) -> Vec<String> {
    let mut args: Vec<String> = match line.mode {
        LaunchMode::Terminal => vec![
            RESUME_SUBCOMMAND.to_owned(),
            RESUME_ID_BOUND.to_owned(),
            CD_FLAG.to_owned(),
            line.cwd.to_owned(),
            SANDBOX_FLAG.to_owned(),
            SANDBOX_WORKSPACE_WRITE.to_owned(),
            APPROVAL_FLAG.to_owned(),
            APPROVAL_ON_REQUEST.to_owned(),
        ],
        LaunchMode::Chat => vec![
            APP_SERVER_SUBCOMMAND.to_owned(),
            APP_SERVER_STDIO_FLAG.to_owned(),
        ],
    };
    args.extend(line.extra_args.iter().cloned());
    args.extend(config_args.iter().cloned());
    args.extend(hook_args.iter().cloned());
    args.push(CONFIG_OVERRIDE_FLAG.to_owned());
    // A URL of `MCP_URL_BUDGET` plain characters costs exactly the bound a real URL is held to.
    args.push(mcp_override_value(&"u".repeat(MCP_URL_BUDGET), TOKEN_ENV));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(mode: LaunchMode, cwd: &str, instructions: Option<&str>) -> usize {
        let line = Line {
            mode,
            cwd,
            extra_args: &[],
            config_args: &[],
            config_origins: &[],
            hooks: &[],
            instructions,
        };
        needed_with(&line, &[], &[]).expect("a count")
    }

    fn assembly(config_args: &[&str], hooks: Option<Value>) -> HookAssembly {
        HookAssembly {
            config_args: config_args.iter().map(|a| (*a).to_owned()).collect(),
            hook_config: hooks,
            ..HookAssembly::default()
        }
    }

    /// ADR-0483: over ACP the preset lines go in the thread config, not on the line — a set the native chat count refuses fits.
    #[test]
    fn the_acp_chat_count_leaves_the_preset_lines_off_the_line() {
        let long = format!("model_instructions={}", "x".repeat(9_000));
        let line = Line {
            mode: LaunchMode::Chat,
            cwd: "w",
            extra_args: &[],
            config_args: &[],
            config_origins: &[],
            hooks: &[],
            instructions: None,
        };
        let preset = assembly(&["-c", &long], None);
        assert_eq!(
            fits_with(&line, &preset.config_args, &[]).unwrap_err().code,
            "command-line-too-long"
        );
        assert_eq!(acp_chat_fits(&preset), Ok(()));
    }

    /// ADR-0420 decision 9 over ACP: a hook set the `.exe` line cannot hold is refused with the chat wording; the bound path is
    ///   quoted at MAX_PATH.
    // ADR-0420
    #[test]
    fn the_acp_chat_count_refuses_a_hook_set_over_the_exe_budget_with_the_chat_advice() {
        assert_eq!(codex_exe_bound().encode_utf16().count(), 260);
        let hooks = |n: usize| {
            Some(
                json!({ "Stop": [{ "hooks": [{ "type": "command", "command": "x".repeat(n) }] }] }),
            )
        };
        let refused = acp_chat_fits(&assembly(&[], hooks(33_000))).unwrap_err();
        assert_eq!(refused.code, "command-line-too-long");
        assert_eq!(refused.args["limit"], json!(32_766));
        assert_eq!(refused.args["hooks_counted"], json!(true));
        assert_eq!(refused.args["advice"], json!(CHAT_BUDGET_ADVICE));
        assert_eq!(acp_chat_fits(&assembly(&[], hooks(30_000))), Ok(()));
    }

    #[test]
    fn units_count_quotes_and_backslashes_twice_and_utf16_units() {
        assert_eq!(units(r#"a"b\c"#), 7);
        assert_eq!(units("\u{1F600}"), 2);
    }

    #[test]
    fn the_terminal_line_counts_the_resume_id_and_the_priming() {
        let without = bare(LaunchMode::Terminal, "w", None);
        assert_eq!(
            bare(LaunchMode::Terminal, "w", Some("a b")),
            without + arg_cost(CONFIG_OVERRIDE_FLAG) + "developer_instructions='a b'".len() + 3
        );
        assert_eq!(
            bare(LaunchMode::Chat, "w", Some("a b")),
            bare(LaunchMode::Chat, "w", None)
        );
        assert!(without > wrapper_cost() + arg_cost(RESUME_ID_BOUND));
    }

    #[test]
    fn the_priming_refuses_what_a_layer_would_break_and_folds_line_breaks() {
        assert_eq!(
            priming_value("a\r\nb\rc\nd e").as_deref(),
            Ok(r"developer_instructions='a\nb\nc\nd e'")
        );
        for (text, bad) in [
            ("don't x", '\''),
            ("a \"b", '"'),
            ("a %b", '%'),
            ("a \\b", '\\'),
            ("a\tb c", '\t'),
            ("<x>", '<'),
        ] {
            assert_eq!(priming_value(text), Err(PrimingRefusal { bad }), "{text:?}");
        }
        assert!(priming_value("reply to <mail> now").is_ok());
    }

    #[test]
    fn the_working_folder_rule_keeps_one_percent_and_quoted_cmd_characters() {
        assert!(cwd_reaches_codex_unchanged(r"C:\a%b"));
        assert!(cwd_reaches_codex_unchanged(r"C:\R&D Projects"));
        for odd in [r"C:\%a%", "C:\\a\"b", "C:\\a\tb", r"C:\R&D", r"C:\a^b"] {
            assert!(!cwd_reaches_codex_unchanged(odd), "{odd:?}");
        }
    }

    #[test]
    fn a_raw_value_must_be_a_list_of_splittable_safe_lines() {
        assert_eq!(
            config_args(&json!(["model=o3", "a.b=\"x\""])),
            Ok(vec![
                "-c".to_owned(),
                "model=o3".to_owned(),
                "-c".to_owned(),
                "a.b=\"x\"".to_owned()
            ])
        );
        let code = |raw: Value| config_args(&raw).unwrap_err().code;
        assert_eq!(code(json!({})), "codex-config-not-a-list");
        assert_eq!(code(json!([1])), "codex-config-not-a-list");
        assert_eq!(code(json!(["novalue"])), "codex-config-line-invalid");
        assert_eq!(code(json!([" =x"])), "codex-config-line-invalid");
        assert_eq!(code(json!([" -a=x"])), "codex-config-line-invalid");
        assert_eq!(code(json!(["a=b&c"])), "codex-config-unsafe-char");
        assert_eq!(code(json!(["a=\"b"])), "codex-config-unsafe-char");
    }

    /// The ACP count names the preset argument the thread config cannot take, as the other config refusals do.
    #[test]
    fn the_acp_count_names_the_preset_line_it_cannot_take() {
        let refused = acp_chat_fits(&HookAssembly {
            config_args: ["-c", "model=o3", "-c", "novalue"]
                .map(str::to_owned)
                .to_vec(),
            ..HookAssembly::default()
        })
        .unwrap_err();
        assert_eq!(refused.code, "codex-config-line-invalid");
        assert_eq!(refused.args, json!({ "index": 1, "line": "novalue" }));
    }
}
