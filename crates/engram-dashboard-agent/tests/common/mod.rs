//! Helpers shared by this crate's integration tests (`mod common;` in each test file that uses them).

use std::path::PathBuf;

use engram_dashboard_agent::types::CommandSpec;

/// A child that runs a script on this OS — Windows: `windows` as a powershell `-Command` script; elsewhere: `unix` =
/// `(program, script)`, run as `perl -e <script>` or `sh -c <script>`.
///
/// A byte-level stdin reader needs one long-lived process doing raw reads: powershell's `[Console]` streams on Windows, perl's
/// `sysread` elsewhere (perl ships on the Linux and macOS runners) — a sh loop of `dd` · `od` forks reads far slower than the
/// receivers these tests describe.
pub fn script_child(windows: &str, unix: (&str, &str)) -> CommandSpec {
    let (program, args) = if cfg!(windows) {
        (
            "powershell.exe",
            vec!["-NoProfile".to_string(), "-Command".into(), windows.into()],
        )
    } else {
        let (program, script) = unix;
        let flag = if program == "perl" { "-e" } else { "-c" };
        (program, vec![flag.to_string(), script.into()])
    };
    CommandSpec {
        program: program.into(),
        args,
        env: vec![],
        cwd: PathBuf::from("."),
        console_line: None,
        env_remove: Vec::new(),
    }
}
