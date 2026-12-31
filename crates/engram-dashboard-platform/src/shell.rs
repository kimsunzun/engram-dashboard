//! OS rules for launching console programs — the default interactive shell · where the shells a person works in are (`interactive_shell`) · wrapping a CLI in that OS's console shell ·
//! which path and text values survive that wrapping · resolving a program as its child would and picking how to start it
//! (`resolve_program` · `launch_command`) · a pipe-spawn `Command` for that start (`process_command`). Uses only std.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
pub fn default_shell() -> &'static str {
    "cmd.exe"
}
#[cfg(not(windows))]
pub fn default_shell() -> &'static str {
    "bash"
}

/// A shell a person works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveShell {
    PowerShell,
    CommandPrompt,
}

/// The program file of `shell`, `None` when it is not available on this system (always outside Windows). PowerShell = `pwsh.exe`, else
///   `powershell.exe`; each is looked for in the `PATH` of this process, then in the folder it is installed in. Relative `PATH` entries are
///   skipped — they would be taken against the working folder of this process.
// ADR-0603
pub fn interactive_shell(shell: InteractiveShell) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let folder = |variable: &str| std::env::var_os(variable).map(PathBuf::from);
        find_shell(
            shell,
            std::env::var_os("PATH").as_deref(),
            folder("ProgramFiles").as_deref(),
            folder("SystemRoot").as_deref(),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = shell;
        None
    }
}

#[cfg(windows)]
fn find_shell(
    shell: InteractiveShell,
    path: Option<&std::ffi::OsStr>,
    program_files: Option<&Path>,
    system_root: Option<&Path>,
) -> Option<PathBuf> {
    let programs: &[(&str, Option<&Path>, &str)] = match shell {
        InteractiveShell::PowerShell => &[
            ("pwsh.exe", program_files, "PowerShell\\7"),
            (
                "powershell.exe",
                system_root,
                "System32\\WindowsPowerShell\\v1.0",
            ),
        ],
        InteractiveShell::CommandPrompt => &[("cmd.exe", system_root, "System32")],
    };
    programs.iter().find_map(|&(name, base, folder)| {
        path.iter()
            .flat_map(std::env::split_paths)
            .filter(|entry| entry.is_absolute())
            .chain(base.map(|base| base.join(folder)))
            .map(|folder| folder.join(name))
            .find(|file| is_program_file(file))
    })
}

/// `symlink_metadata` = an app execution alias (a reparse point under WindowsApps) counts without being followed.
#[cfg(windows)]
fn is_program_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
}

/// Turns one CLI program into the `(program, args)` to launch — Windows = `("cmd.exe", ["/c", program, args…])`, elsewhere = as received.
/// **Why wrap:** an npm-installed CLI on Windows is an extensionless shim (+ `.cmd`), which `CreateProcessW` (ConPTY uses it too) cannot
///   launch directly (error 193 — no PATHEXT or shell interpretation); `cmd.exe /c <prog> …` lets cmd resolve the
/// `<prog>.cmd` shim. `cmd /c` ends with its target, so "launched child = that CLI" lifetime holds (killing the whole tree is the Job Object's).
/// - **CLI (shim) only** — not for an executable launchable directly (`cmd.exe` itself and the like).
/// - **Known limitation — arguments are not escaped by cmd rules.** On Windows arguments ride as is on `cmd.exe`'s command line, so an
///   argument with cmd metacharacters (`%NAME%` — expanded even inside quotes · `& ^ | < >`) or the `"` and `\` cmd
///   counts as quotes may arrive changed (decided not to fix). The caller mitigates per value — e.g. [`path_is_cli_safe`] ·
///   [`text_is_cli_safe`].
/// - A process launched with this command is, on Windows, the `cmd.exe` wrapper, not the CLI — the CLI is a descendant under it.
// ADR-0230
pub fn console_command(program: &str, args: Vec<String>) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let mut wrapped = Vec::with_capacity(args.len() + 2);
        wrapped.push("/c".to_string());
        wrapped.push(program.to_string());
        wrapped.extend(args);
        ("cmd.exe".to_string(), wrapped)
    }
    #[cfg(not(windows))]
    {
        (program.to_string(), args)
    }
}

/// Characters that `cmd.exe /c` may interpret in an argument (see [`console_command`]'s known limitation): `%NAME%`
/// is expanded as an environment variable even inside quotes, and `& ^ | < >` are shell metacharacters outside
/// quotes — an argument without whitespace is passed unquoted, so a path holding one of them reaches cmd bare.
/// Public so a caller with its own rule for these characters (codex's `--cd` guard) takes the set from here.
// ADR-0092
pub const CMD_UNSAFE_CHARS: &[char] = &['%', '&', '^', '|', '<', '>'];

/// Whether a path reaches a CLI wrapped by [`console_command`] unchanged — `false` when it holds one of `% & ^ | < >`
/// or is not valid UTF-8 (arguments are carried as text, so a lossy conversion would hand the CLI a
/// different path).
///
/// The rule is the same on every OS (no OS branch) — a path that passes here passes on Windows, where the wrapping
/// happens. A caller that gets `false` must not pass the path at all; it is not escaped here.
// ADR-0092
pub fn path_is_cli_safe(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    !text.chars().any(|c| CMD_UNSAFE_CHARS.contains(&c))
}

/// Whether a text argument reaches a CLI wrapped by [`console_command`] unchanged — `false` when it holds one of
/// `% & ^ | < >` or a control character (an LF silently truncates the rest of the command line).
///
/// `"` and `'` pass: a `"` survives the wrapping but flips cmd's quote state for every later argument, so a caller
/// that places several texts on one line needs its own rule for `"` as well (e.g. an even count per argument).
/// The rule is the same on every OS (no OS branch). A caller that gets `false` must not pass the text at all.
// ADR-0092
pub fn text_is_cli_safe(text: &str) -> bool {
    !text
        .chars()
        .any(|c| CMD_UNSAFE_CHARS.contains(&c) || c.is_control())
}

/// A program resolved the way its child would find it ([`resolve_program`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProgram {
    pub path: PathBuf,
    /// Windows: a script shim (`.cmd`, `.bat` or another `PATHEXT` type that is not `.exe` / `.com`) that only starts
    /// through the console wrapping. Always `false` elsewhere.
    pub shim: bool,
}

/// Resolves `program` with the `PATH` (on Windows also `PATHEXT`) of the child's final environment — `env_set` (last
/// wins), then `env_remove`, then this process's own value. A program holding a path separator is taken relative to
/// `cwd` and looked at only there; a bare name is looked for in each `PATH` entry in order (relative entries relative
/// to `cwd`) — never in `cwd` itself. On Windows a name with an extension is tried as is, otherwise with each
/// `PATHEXT` extension (the default list when unset or empty); elsewhere the file must be one this user may execute
/// (`access(X_OK)`), so an earlier entry the user may not run does not hide a later one.
/// `Err` = the reason, for the spawn's failure text.
// ADR-0439
pub fn resolve_program(
    program: &str,
    env_set: &[(String, String)],
    env_remove: &[String],
    cwd: &Path,
) -> Result<ResolvedProgram, String> {
    if program.is_empty() {
        return Err("the program is empty".to_owned());
    }
    let found = if has_separator(program) {
        find_in(&cwd.join(program), env_set, env_remove)
    } else {
        let path = crate::env::child_env(env_set, env_remove, "PATH");
        path.iter()
            .flat_map(std::env::split_paths)
            .filter(|entry| !entry.as_os_str().is_empty())
            .find_map(|entry| find_in(&cwd.join(entry).join(program), env_set, env_remove))
    };
    found.ok_or_else(|| format!("{program:?} was not found on the PATH of the launch environment"))
}

/// Whether [`resolve_program`] takes `program` as a path (relative to `cwd`) rather than a name looked up on `PATH`.
fn has_separator(program: &str) -> bool {
    program.contains('/') || (cfg!(windows) && program.contains(['\\', ':']))
}

/// Whether [`resolve_program`]'s answer depends on its `cwd`: a program given as a relative path is taken against it, and
///   so is every relative entry of the child's `PATH` (same arguments, same rules). `false` = the answer is the same in
///   any working folder.
// ADR-0439
pub fn lookup_depends_on_cwd(
    program: &str,
    env_set: &[(String, String)],
    env_remove: &[String],
) -> bool {
    if has_separator(program) {
        return Path::new(program).is_relative();
    }
    crate::env::child_env(env_set, env_remove, "PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .any(|entry| !entry.as_os_str().is_empty() && entry.is_relative())
}

#[cfg(windows)]
fn find_in(
    candidate: &Path,
    env_set: &[(String, String)],
    env_remove: &[String],
) -> Option<ResolvedProgram> {
    let classify = |path: PathBuf| {
        let direct = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com"));
        ResolvedProgram {
            path,
            shim: !direct,
        }
    };
    if candidate.extension().is_some() && is_program_file(candidate) {
        return Some(classify(candidate.to_path_buf()));
    }
    let pathext = crate::env::child_env(env_set, env_remove, "PATHEXT")
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut exts: Vec<&str> = pathext
        .split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .collect();
    if exts.is_empty() {
        exts = DEFAULT_PATHEXT.split(';').collect();
    }
    exts.into_iter().find_map(|ext| {
        let mut name = candidate.as_os_str().to_owned();
        name.push(ext);
        let path = PathBuf::from(name);
        is_program_file(&path).then(|| classify(path))
    })
}

#[cfg(windows)]
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC";

#[cfg(unix)]
fn find_in(
    candidate: &Path,
    _env_set: &[(String, String)],
    _env_remove: &[String],
) -> Option<ResolvedProgram> {
    use std::os::unix::ffi::OsStrExt;
    let is_file = std::fs::metadata(candidate).is_ok_and(|m| m.is_file());
    // The mode bits alone say nothing about this user: `access` weighs owner, group, ACLs and a read-only mount.
    let executable = std::ffi::CString::new(candidate.as_os_str().as_bytes())
        // SAFETY: a NUL-terminated path for the duration of the call.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0);
    (is_file && executable).then(|| ResolvedProgram {
        path: candidate.to_path_buf(),
        shim: false,
    })
}

/// How to start a resolved program ([`launch_command`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchCommand {
    /// The program with its args, which the spawner quotes as usual.
    Direct { program: String, args: Vec<String> },
    /// `program` (`cmd.exe`) with `line` appended to its command line as is (Windows `raw_arg`) — quoting `line` again
    /// breaks it.
    ConsoleLine { program: String, line: String },
}

/// The longest line `cmd.exe` runs, in UTF-16 units — its documented 8191-character limit. A console line
///   ([`LaunchCommand::ConsoleLine`]) must fit, with [`CONSOLE_PROGRAM_TOKEN_BOUND`] and [`SHIM_MARGIN`] counted.
pub const CONSOLE_LINE_LIMIT_UTF16: usize = 8191;

/// `cmd.exe`'s program token on the line, counted at Windows `MAX_PATH` (260) + 2 quotes: the spawner resolves `cmd.exe`
///   itself, so the real path is not known when the line is judged. A `PATH` selecting `cmd.exe` through a longer
///   (extended-length) path is not covered — no such install is known.
pub const CONSOLE_PROGRAM_TOKEN_BOUND: usize = 262;

/// Room kept for a script shim that expands `%*` again (an npm `.cmd`): `cmd.exe` applies [`CONSOLE_LINE_LIMIT_UTF16`] to
///   the expanded line too, so a line that fits can still fail with "The input line is too long". Measured on the codex
///   npm shim (148 units net on the measured install, M10 in
///   `docs/research/codex-launch-materials-measurements-2026-11-09.md`); a fixed margin because where node and npm are
///   installed is not known when the line is judged.
pub const SHIM_MARGIN: usize = 300;

/// How to start a resolved program, as `launch-spec` in the agent harness WIT states: a direct binary runs as itself with
/// the args as given; a Windows script shim runs as `cmd.exe /d /v:off /s /c "<program> <args>"` — each item quoted by
/// [`argv_quoted`], the whole line inside one more pair of quotes — and then the launch is refused (`Err` = the reason,
/// fail-closed) when the program path or any argument breaks [`console_line_refusal`]'s rule.
// ADR-0439
pub fn launch_command(
    resolved: &ResolvedProgram,
    args: Vec<String>,
) -> Result<LaunchCommand, String> {
    let Some(program) = resolved.path.to_str() else {
        return Err(format!(
            "the program path {:?} is not valid UTF-8",
            resolved.path
        ));
    };
    if !resolved.shim {
        return Ok(LaunchCommand::Direct {
            program: program.to_owned(),
            args,
        });
    }
    let items: Vec<&str> = std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .collect();
    if let Some(reason) = console_line_refusal(&items) {
        return Err(reason);
    }
    let line = items
        .iter()
        .map(|item| argv_quoted(item))
        .collect::<Vec<_>>()
        .join(" ");
    // Without `/s`, `cmd.exe /c` keeps the quotes only when the line holds exactly two and no special character between
    //   them, and otherwise strips the first and the last — a quoted program path then splits at its space (measured).
    //   `/s` strips exactly the outer pair added here (the Node.js / cross-spawn convention); `/d` skips AutoRun; `/v:off`
    //   keeps delayed expansion off even when the registry (`DelayedExpansion`) turns it on, so `!NAME!` stays as written.
    Ok(LaunchCommand::ConsoleLine {
        program: "cmd.exe".to_owned(),
        line: format!("/d /v:off /s /c \"{line}\""),
    })
}

/// Refuses a console line (a Windows script shim) longer than `cmd.exe` runs: the line, `cmd.exe`'s program token
///   ([`CONSOLE_PROGRAM_TOKEN_BOUND`]) and the room a shim takes when it expands `%*` again ([`SHIM_MARGIN`]), against
///   [`CONSOLE_LINE_LIMIT_UTF16`]. A direct launch always fits. `Err` = the reason, naming lengths only (a line may hold
///   a token).
// ADR-0439
pub fn console_line_fits(launch: &LaunchCommand) -> Result<(), String> {
    let LaunchCommand::ConsoleLine { line, .. } = launch else {
        return Ok(());
    };
    let needed = CONSOLE_PROGRAM_TOKEN_BOUND + 1 + line.encode_utf16().count() + SHIM_MARGIN;
    if needed > CONSOLE_LINE_LIMIT_UTF16 {
        return Err(format!(
            "the command line needs {needed} UTF-16 units through cmd.exe (a script shim, its re-expansion counted), \
             over its limit of {CONSOLE_LINE_LIMIT_UTF16}"
        ));
    }
    Ok(())
}

/// A `std::process::Command` that starts `launch` — the pipe-spawn counterpart of [`crate::pty::spawn_console_line`]: a
///   direct program with its args, or `cmd.exe` with the console line appended to its command line as is (Windows
///   `raw_arg`), so the line reaches `cmd.exe` exactly as [`launch_command`] built it. The caller adds pipes, env and cwd.
/// `Err` (`Unsupported`) = a console line outside Windows, where [`launch_command`] never makes one.
// ADR-0266
// ADR-0439
pub fn process_command(launch: &LaunchCommand) -> io::Result<Command> {
    match launch {
        LaunchCommand::Direct { program, args } => {
            let mut command = Command::new(program);
            command.args(args);
            Ok(command)
        }
        #[cfg(windows)]
        LaunchCommand::ConsoleLine { program, line } => {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new(program);
            command.raw_arg(line);
            Ok(command)
        }
        #[cfg(not(windows))]
        LaunchCommand::ConsoleLine { .. } => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a console line starts only on Windows",
        )),
    }
}

/// One item quoted by the Windows argv convention (`ArgvQuote`, as portable-pty's `append_quoted` spells it): left as is
/// unless it is empty or holds a space, TAB, LF, VT or `"`; otherwise inside quotes, with each inner `"` as `\"` and the
/// backslashes right before an inner `"` or the closing quote doubled.
pub(crate) fn argv_quoted(item: &str) -> String {
    if !item.is_empty() && !item.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return item.to_owned();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in item.chars() {
        if c == '\\' {
            backslashes += 1;
            continue;
        }
        let doubled = if c == '"' {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        out.extend(std::iter::repeat_n('\\', doubled));
        backslashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Why `cmd.exe` would not pass these items (the program path, then each argument) through unchanged — `None` = they
/// pass. `cmd.exe` reads its line itself: it only counts quotes (the `\"` escape of an argument's inner `"` means nothing
/// to it), `& | < > ^` act outside its quotes, `%NAME%` expands even inside them and a control character cuts or bends
/// the line. Refused, for every item alike:
/// - an item [`argv_quoted`] leaves unquoted (not empty, no space, TAB, LF, VT or `"`) holding `& | < > ^`;
/// - an item holding a `"` and one of `& | < > ^` (between its escaped quotes the text is outside `cmd.exe`'s quotes);
/// - two or more `%` over the whole line (a lone `%` stays);
/// - an item with an odd number of `"` (it flips the quoting of every later item);
/// - an item holding a control character.
// ADR-0092
// ADR-0439
pub fn console_line_refusal(items: &[&str]) -> Option<String> {
    const ACTS: &[char] = &['&', '|', '<', '>', '^'];
    let percents: usize = items.iter().map(|item| item.matches('%').count()).sum();
    if percents >= 2 {
        return Some("the command line holds two or more '%', which cmd.exe expands".to_owned());
    }
    for item in items {
        let quoted = item.is_empty() || item.contains([' ', '\t', '\n', '\u{b}', '"']);
        if item.chars().any(char::is_control) {
            return Some(format!("{item:?} holds a control character"));
        }
        if item.matches('"').count() % 2 == 1 {
            return Some(format!("{item:?} holds an odd number of '\"'"));
        }
        if item.contains(ACTS) && (!quoted || item.contains('"')) {
            return Some(format!(
                "{item:?} holds one of & | < > ^ where cmd.exe acts on it"
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_cli_safe_rejects_each_metachar() {
        for c in CMD_UNSAFE_CHARS {
            let path = std::path::PathBuf::from(format!("C:/base/na{c}me/agent.md"));
            assert!(!path_is_cli_safe(&path), "{c:?}");
        }
        assert!(path_is_cli_safe(Path::new(
            "C:/base/defaults/instructions/priming.md"
        )));
        assert!(path_is_cli_safe(Path::new(
            r"C:\Users\a b\AppData\Local\engram\vol (1)\settings.json"
        )));
    }

    #[test]
    fn path_is_cli_safe_rejects_a_path_that_is_not_utf8() {
        #[cfg(windows)]
        let path = {
            use std::os::windows::ffi::OsStringExt;
            // A lone surrogate is a valid Windows file name but not valid UTF-8.
            std::path::PathBuf::from(std::ffi::OsString::from_wide(&[
                u16::from(b'C'),
                u16::from(b':'),
                u16::from(b'/'),
                0xD800,
            ]))
        };
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b"/base/\xFF"))
        };
        assert!(path.to_str().is_none(), "the sample must not be UTF-8");
        assert!(!path_is_cli_safe(&path));
    }

    #[test]
    fn text_is_cli_safe_rejects_each_metachar_and_every_control_char() {
        let metachars = ['%', '&', '^', '|', '<', '>'];
        let controls = ['\n', '\r', '\t', '\u{0}', '\u{1b}', '\u{7f}', '\u{85}'];
        for c in metachars.into_iter().chain(controls) {
            assert!(!text_is_cli_safe(&format!("model=o{c}3")), "{c:?}");
        }
        for text in [
            r#"model="o3""#,
            "p0.lit='it''s'",
            "a b",
            "",
            "!bang",
            r"\\server\x",
            "한글", // hangul-ok — non-ASCII text is safe
        ] {
            assert!(text_is_cli_safe(text), "{text:?}");
        }
    }

    /// ★Arguments ride in order without changing a character★ — arguments with spaces or cmd metacharacters get no quotes or escapes added
    ///   (measures the "does not escape" above).
    #[test]
    fn console_command_wraps_only_on_windows_and_keeps_args_verbatim() {
        let args = vec![
            "--flag".to_string(),
            "a b".to_string(),
            "%HOME%&x".to_string(),
            String::new(),
        ];
        let (program, wrapped) = console_command("cli", args.clone());
        if cfg!(windows) {
            assert_eq!(program, "cmd.exe");
            let mut expected = vec!["/c".to_string(), "cli".to_string()];
            expected.extend(args);
            assert_eq!(wrapped, expected);
        } else {
            assert_eq!(program, "cli");
            assert_eq!(wrapped, args);
        }
    }

    #[test]
    fn console_line_refusal_follows_each_case_of_the_launch_spec_rule() {
        for (items, refused) in [
            (vec!["C:/npm/claude.cmd", "--flag", "a b"], false),
            (vec!["C:/npm/claude.cmd", "priming <b> text"], false),
            (vec!["C:/npm/claude.cmd", r"D:\R&D Projects"], false),
            (vec!["C:/npm/claude.cmd", r"D:\100% Projects"], false),
            (vec!["C:/npm/claude.cmd", "", "x"], false),
            (vec!["C:/npm/claude.cmd", r#"say "hi" there"#], false),
            (vec!["C:/npm/claude.cmd", "a&b"], true),
            (vec!["C:/npm/claude.cmd", "a|b"], true),
            (vec!["C:/npm/claude.cmd", "x>y"], true),
            (vec!["C:/npm/claude.cmd", "a^b"], true),
            (vec!["C:/R&D/claude.cmd"], true),
            (vec!["C:/npm/claude.cmd", r#"say "a&b" now"#], true),
            (vec!["C:/npm/claude.cmd", "100% a", "50% b"], true),
            (vec!["C:/npm/claude.cmd", "%PATH%"], true),
            (vec!["C:/npm/claude.cmd", r#"one " quote"#], true),
            (vec!["C:/npm/claude.cmd", "line\nbreak"], true),
            (vec!["C:/npm/claude.cmd", "tab\there"], true),
        ] {
            assert_eq!(console_line_refusal(&items).is_some(), refused, "{items:?}");
        }
    }

    #[test]
    fn launch_command_runs_a_direct_binary_as_is_and_wraps_only_a_shim() {
        let args = vec!["a&b".to_owned()];
        let direct = ResolvedProgram {
            path: PathBuf::from("C:/bin/tool.exe"),
            shim: false,
        };
        assert_eq!(
            launch_command(&direct, args.clone()),
            Ok(LaunchCommand::Direct {
                program: "C:/bin/tool.exe".to_owned(),
                args: args.clone()
            })
        );
        let shim = ResolvedProgram {
            path: PathBuf::from("C:/npm dir/tool.cmd"),
            shim: true,
        };
        assert!(
            launch_command(&shim, args).is_err(),
            "a refused argument fails the launch"
        );
        assert_eq!(
            launch_command(&shim, vec!["plain".to_owned(), "x y".to_owned()]),
            Ok(LaunchCommand::ConsoleLine {
                program: "cmd.exe".to_owned(),
                line: r#"/d /v:off /s /c ""C:/npm dir/tool.cmd" plain "x y"""#.to_owned()
            })
        );
    }

    #[test]
    fn argv_quoted_quotes_only_when_needed_and_doubles_backslashes_before_a_quote() {
        for (item, quoted) in [
            ("plain", "plain"),
            (r"C:\dir\x", r"C:\dir\x"),
            ("", r#""""#),
            ("a b", r#""a b""#),
            ("tab\there", "\"tab\there\""),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(argv_quoted(item), quoted, "{item:?}");
        }
    }

    #[test]
    fn resolve_program_uses_the_path_of_the_launch_env_not_the_working_folder() {
        let root = std::env::temp_dir().join(format!("engram-resolve-{}", std::process::id()));
        let bin = root.join("bin");
        let cwd = root.join("cwd");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let name = if cfg!(windows) {
            "probe-tool.cmd"
        } else {
            "probe-tool"
        };
        for dir in [&bin, &cwd] {
            std::fs::write(dir.join(name), "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        let env = vec![("PATH".to_owned(), bin.to_string_lossy().into_owned())];
        let found = resolve_program("probe-tool", &env, &[], &cwd).unwrap();
        assert!(
            crate::fs::same_path(&found.path, &bin.join(name)),
            "{found:?}"
        );
        assert_eq!(found.shim, cfg!(windows));
        assert!(resolve_program("probe-tool", &[], &["PATH".to_owned()], &cwd).is_err());
        let relative = resolve_program(&format!("./{name}"), &env, &[], &cwd).unwrap();
        assert_eq!(relative.path, cwd.join(format!("./{name}")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A file whose mode has execute bits, but none this user holds, is skipped for a later `PATH` entry. (As root,
    /// `access(X_OK)` passes any file with an execute bit, so the case cannot be made there.)
    #[cfg(unix)]
    #[test]
    fn resolve_program_skips_a_file_this_user_may_not_execute() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: reads the effective user id.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let root = std::env::temp_dir().join(format!("engram-resolve-x-{}", std::process::id()));
        let (first, second) = (root.join("first"), root.join("second"));
        for (dir, mode) in [(&first, 0o655), (&second, 0o755)] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("probe-tool"), "").unwrap();
            std::fs::set_permissions(
                dir.join("probe-tool"),
                std::fs::Permissions::from_mode(mode),
            )
            .unwrap();
        }
        let path = std::env::join_paths([&first, &second]).unwrap();
        let env = vec![("PATH".to_owned(), path.to_string_lossy().into_owned())];
        let found = resolve_program("probe-tool", &env, &[], &root).unwrap();
        assert_eq!(found.path, second.join("probe-tool"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Runs the real `cmd.exe` on the line [`launch_command`] builds for a probe `.cmd` in `program_dir`, passed as is
    /// (`raw_arg`) after `switches_before` (`cmd.exe` switches placed ahead of the wrapping's own). The probe writes the
    /// line it received (`%*`, before cmd parses it again) into a file under `root`. Answers that text, and whether a
    /// marker command smuggled into the line ran.
    #[cfg(windows)]
    fn run_probe(
        root: &Path,
        program_dir: &Path,
        switches_before: &str,
        args: &[&str],
    ) -> (Option<String>, bool) {
        use std::os::windows::process::CommandExt;
        // The rem-echo trick: with echo on, cmd prints the rem line after percent expansion and before it would act on
        //   `&`, `|`, `<`, `>`, so the received text lands in the file as is.
        let probe = "@echo off\r\nsetlocal DisableDelayedExpansion\r\nset prompt=$G\r\n>\"%PROBE_OUT%\" (\r\n  @echo on\r\n  @for %%a in (4) do (\r\n    rem #%*#\r\n  )\r\n)\r\n@echo off\r\n";
        std::fs::create_dir_all(program_dir).unwrap();
        let program = program_dir.join("probe.cmd");
        std::fs::write(&program, probe).unwrap();
        let out = root.join(format!("received-{}.txt", uuid::Uuid::new_v4()));
        let marker = root.join("marker.txt");
        let _ = std::fs::remove_file(&marker);
        let resolved = ResolvedProgram {
            path: program,
            shim: true,
        };
        let args: Vec<String> = args
            .iter()
            .map(|a| a.replace("{marker}", &marker.to_string_lossy()))
            .collect();
        let Ok(LaunchCommand::ConsoleLine { program, line }) = launch_command(&resolved, args)
        else {
            panic!("the rule refused the items or did not wrap the shim");
        };
        let status = std::process::Command::new(program)
            .raw_arg(format!("{switches_before}{line}"))
            .env("PROBE_OUT", &out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.code().is_some());
        let received = std::fs::read_to_string(&out).ok().and_then(|text| {
            let start = text.find('#')?;
            let end = text.rfind('#')?;
            (end > start).then(|| text[start + 1..end].to_owned())
        });
        (received, marker.exists())
    }

    /// Today's working launches pass the rule and reach the shim unchanged: `<` `>` inside a quoted text, folders like
    /// `D:\R&D Projects` and `D:\100% Projects`, an empty argument and an even number of inner quotes.
    #[cfg(windows)]
    #[test]
    fn wrapped_launches_the_rule_accepts_reach_a_real_cmd_shim_unchanged() {
        let dir = std::env::temp_dir().join(format!("engram-shim-{}", uuid::Uuid::new_v4()));
        let (received, smuggled) = run_probe(
            &dir,
            &dir,
            "",
            &[
                "plain",
                "priming <b> text",
                r"D:\R&D Projects",
                r"D:\100% Projects",
                "",
                r#"say "hi" there"#,
                "a & echo x>{marker}",
            ],
        );
        assert_eq!(
            received.as_deref(),
            Some(r#"plain "priming <b> text" "D:\R&D Projects" "D:\100% Projects" "" "say \"hi\" there" "a & echo x>"#)
                .map(|prefix| format!("{prefix}{}\"", dir.join("marker.txt").display()))
                .as_deref()
        );
        assert!(!smuggled, "a command inside a quoted argument ran");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A shim whose path holds a space, `&` or `%` starts and gets its arguments unchanged — without `/s`, `cmd.exe /c`
    /// strips the first and last quote of such a line and splits the program path at its space.
    #[cfg(windows)]
    #[test]
    fn a_shim_in_a_folder_with_a_space_ampersand_or_percent_starts_through_real_cmd() {
        let dir = std::env::temp_dir().join(format!("engram-shim-{}", uuid::Uuid::new_v4()));
        let cases: [(&str, &[&str], &str); 3] = [
            ("a b", &["plain"], "plain"),
            ("a b", &["x y"], r#""x y""#),
            ("D R&D 100% x", &["plain"], "plain"),
        ];
        let received: Vec<_> = cases
            .iter()
            .map(|(folder, args, _)| run_probe(&dir, &dir.join(folder), "", args).0)
            .collect();
        let expected: Vec<_> = cases.iter().map(|c| Some(c.2.to_owned())).collect();
        assert_eq!(received, expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `!NAME!` in an argument reaches the shim as written even when delayed expansion is on before the wrapping's own
    /// switches — standing in for the registry's `DelayedExpansion`, which this test cannot set: the wrapping's `/v:off`
    /// turns it off again (a later `/v` switch wins — measured). Without `/v:off` the shim receives the values.
    #[cfg(windows)]
    #[test]
    fn an_exclamation_name_reaches_a_real_cmd_shim_as_written_with_delayed_expansion_on() {
        let dir = std::env::temp_dir().join(format!("engram-shim-{}", uuid::Uuid::new_v4()));
        let (received, _) = run_probe(&dir, &dir, "/v:on ", &["!PATH!", "a !OS! b"]);
        assert_eq!(received.as_deref(), Some(r#"!PATH! "a !OS! b""#));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A bare name on a `PATH` of absolute entries resolves the same in any working folder; a relative program path or a
    ///   relative `PATH` entry depends on it.
    #[test]
    fn a_lookup_depends_on_the_working_folder_only_through_relative_paths() {
        let absolute = std::env::temp_dir();
        let path_of = |entries: &[&Path]| {
            vec![(
                "PATH".to_owned(),
                std::env::join_paths(entries)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            )]
        };
        let abs_only = path_of(&[&absolute]);
        assert!(!lookup_depends_on_cwd("tool", &abs_only, &[]));
        assert!(lookup_depends_on_cwd(
            "tool",
            &path_of(&[&absolute, Path::new("rel")]),
            &[]
        ));
        assert!(lookup_depends_on_cwd("bin/tool", &abs_only, &[]));
        let absolute_program = absolute.join("tool");
        assert!(!lookup_depends_on_cwd(
            absolute_program.to_str().unwrap(),
            &abs_only,
            &[]
        ));
    }

    /// A console line fits up to cmd.exe's limit with the program token and the shim's re-expansion counted; past it the
    ///   reason names the limit. A direct launch of any length fits.
    #[test]
    fn console_line_fits_counts_the_program_token_and_the_shim_margin() {
        let line = |len: usize| LaunchCommand::ConsoleLine {
            program: "cmd.exe".into(),
            line: "\u{e9}".repeat(len),
        };
        let room = CONSOLE_LINE_LIMIT_UTF16 - CONSOLE_PROGRAM_TOKEN_BOUND - 1 - SHIM_MARGIN;
        assert_eq!(console_line_fits(&line(room)), Ok(()));
        let long = console_line_fits(&line(room + 1)).unwrap_err();
        assert!(long.contains("8191"), "{long}");
        assert_eq!(
            console_line_fits(&LaunchCommand::Direct {
                program: "p".into(),
                args: vec!["x".repeat(20_000)],
            }),
            Ok(())
        );
    }

    /// A direct launch is the program with its args; a console line starts the shim through real `cmd.exe` (Windows) — the
    ///   shim exits with the code its argument names — and is refused before anything starts elsewhere.
    #[test]
    fn process_command_starts_a_direct_program_as_is_and_a_console_line_only_on_windows() {
        let direct = process_command(&LaunchCommand::Direct {
            program: "prog".into(),
            args: vec!["a b".into(), "c".into()],
        })
        .expect("a direct command");
        assert_eq!(direct.get_program(), "prog");
        assert_eq!(direct.get_args().collect::<Vec<_>>(), ["a b", "c"]);

        let dir = std::env::temp_dir().join(format!("engram-shim-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("exit code.cmd");
        std::fs::write(&shim, "@exit /b %1\r\n").unwrap();
        let resolved = ResolvedProgram {
            path: shim,
            shim: true,
        };
        let line = launch_command(&resolved, vec!["7".into()]).expect("the rule passes");
        assert!(
            matches!(line, LaunchCommand::ConsoleLine { .. }),
            "{line:?}"
        );
        let started = process_command(&line).map(|mut command| {
            command
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .expect("cmd.exe starts")
                .code()
        });
        std::fs::remove_dir_all(&dir).unwrap();
        if cfg!(windows) {
            assert_eq!(started.expect("a console line command"), Some(7));
        } else {
            assert_eq!(
                started.expect_err("refused").kind(),
                io::ErrorKind::Unsupported
            );
        }
    }

    /// Why the rule refuses an unquoted `&`: real `cmd.exe` runs what follows it as a second command.
    #[cfg(windows)]
    #[test]
    fn an_unquoted_ampersand_runs_a_second_command_in_real_cmd() {
        assert!(console_line_refusal(&["C:/x/probe.cmd", "a&echo"]).is_some());
        let dir = std::env::temp_dir().join(format!("engram-shim-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("marker.txt");
        let status = {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("cmd.exe")
                .raw_arg(format!("/c echo a&echo x>\"{}\"", marker.display()))
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap()
        };
        assert!(status.success());
        assert!(marker.exists(), "the second command did not run");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_shell_is_looked_for_in_the_path_first_and_pwsh_before_powershell() {
        use InteractiveShell::{CommandPrompt, PowerShell};
        let root = std::env::temp_dir().join(format!("engram-shells-{}", uuid::Uuid::new_v4()));
        let put = |file: &str| {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "").unwrap();
            file
        };
        let (files, system) = (root.join("files"), root.join("system"));
        let path = std::env::join_paths([
            PathBuf::from("relative"),
            root.join("nothing"),
            root.join("a"),
            root.join("b"),
        ])
        .unwrap();
        let find = |shell| find_shell(shell, Some(&path), Some(&files), Some(&system));

        assert_eq!(find(PowerShell), None);
        assert_eq!(find(CommandPrompt), None);
        let old_installed = put(r"system\System32\WindowsPowerShell\v1.0\powershell.exe");
        assert_eq!(find(PowerShell), Some(old_installed));
        let old_in_path = put(r"b\powershell.exe");
        assert_eq!(find(PowerShell), Some(old_in_path));
        let new_installed = put(r"files\PowerShell\7\pwsh.exe");
        assert_eq!(find(PowerShell), Some(new_installed));
        std::fs::create_dir_all(root.join(r"a\pwsh.exe")).unwrap();
        let new_in_path = put(r"b\pwsh.exe");
        assert_eq!(
            find(PowerShell),
            Some(new_in_path),
            "a folder is no program"
        );
        let cmd = put(r"system\System32\cmd.exe");
        assert_eq!(find(CommandPrompt), Some(cmd));
        assert_eq!(find_shell(CommandPrompt, Some(&path), None, None), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_system_without_the_shells_says_so_and_windows_has_both() {
        for shell in [
            InteractiveShell::PowerShell,
            InteractiveShell::CommandPrompt,
        ] {
            let found = interactive_shell(shell);
            assert_eq!(found.is_some(), cfg!(windows), "{shell:?}: {found:?}");
            assert!(found.is_none_or(|file| file.is_absolute()));
        }
    }
}
