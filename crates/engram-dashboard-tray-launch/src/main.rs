//! `engram-tray.exe` — the person's tray-only entry (ADR-0443 decision 11). It starts the app exe that sits next to it
//! with `--hidden` and exits without waiting; when the app already runs, the app's single-instance gate makes that
//! launch a no-op.
//! std only, so a failure (app exe missing, spawn refused) is exit code 1 and nothing on screen — no message box is
//! possible without an OS API crate (ADR-0446 exception).

// No console window in release — the same attribute as `src-tauri/src/main.rs`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

/// File stem of the app exe. Copy of the shell package's `[[bin]] name` (`src-tauri/Cargo.toml`) — change both.
const APP_STEM: &str = "engram-dashboard";

/// The app's tray-only boot flag. Copy of `HIDDEN_ARG` in `src-tauri/src/pc/run.rs` — change both.
const HIDDEN_ARG: &str = "--hidden";

/// The app exe in the launcher's own folder — ADR-0100 co-location (every shipped exe sits in one folder).
fn app_exe_beside(launcher: &Path) -> PathBuf {
    launcher.with_file_name(format!("{APP_STEM}{}", std::env::consts::EXE_SUFFIX))
}

/// The app gets null stdio, so its own standard streams never point at a caller's capture pipe. Known limit: std spawns
/// with handle inheritance on, so an inheritable pipe handle the caller gave this launcher can still be inherited by
/// the app and keep that caller waiting for EOF — scripts start engram-tray without capturing its output (persons start
/// it from a shortcut, which passes no pipes). Closing that would need an OS API (std only — ADR-0443).
fn app_command(app: &Path) -> Command {
    let mut command = Command::new(app);
    command
        .arg(HIDDEN_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Starts the app beside `launcher` through `spawn`, which starts the process and returns without waiting — it
/// hands back no `Child`, so nothing here can wait for the app.
fn run(launcher: io::Result<PathBuf>, spawn: impl FnOnce(Command) -> io::Result<()>) -> ExitCode {
    let launcher = match launcher {
        Ok(path) => path,
        Err(e) => {
            report(format_args!("engram-tray: current_exe failed: {e}"));
            return ExitCode::FAILURE;
        }
    };
    let app = app_exe_beside(&launcher);
    match spawn(app_command(&app)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            report(format_args!("engram-tray: spawn failed: {app:?}: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Never panics (unlike `eprintln!`): a failed stderr write — no handle in the release GUI subsystem, a closed pipe —
/// is ignored, so the exit code still carries the failure.
fn report(line: fmt::Arguments) {
    let _ = writeln!(io::stderr(), "{line}");
}

fn main() -> ExitCode {
    // Dropping the `Child` neither waits for the app nor ends it.
    run(std::env::current_exe(), |mut command| {
        command.spawn().map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::consts::EXE_SUFFIX;
    use std::ffi::{OsStr, OsString};

    fn portable_dir() -> PathBuf {
        Path::new("portable").join("engram-dashboard-v0.4.0")
    }

    #[test]
    fn the_app_exe_is_the_engram_dashboard_sibling_of_the_launcher() {
        let dir = portable_dir();
        let launcher = dir.join(format!("engram-tray{EXE_SUFFIX}"));

        assert_eq!(
            app_exe_beside(&launcher),
            dir.join(format!("engram-dashboard{EXE_SUFFIX}"))
        );
    }

    #[test]
    fn the_app_is_started_with_only_the_hidden_flag() {
        let app = Path::new("portable").join(format!("engram-dashboard{EXE_SUFFIX}"));

        let command = app_command(&app);

        assert_eq!(command.get_program(), app.as_os_str());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [OsStr::new("--hidden")]
        );
    }

    #[test]
    fn run_spawns_the_sibling_once_with_the_hidden_flag_and_succeeds() {
        let dir = portable_dir();
        let mut spawned: Vec<(OsString, Vec<OsString>)> = Vec::new();

        let code = run(
            Ok(dir.join(format!("engram-tray{EXE_SUFFIX}"))),
            |command| {
                spawned.push((
                    command.get_program().to_owned(),
                    command.get_args().map(OsStr::to_owned).collect(),
                ));
                Ok(())
            },
        );

        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(
            spawned,
            [(
                dir.join(format!("engram-dashboard{EXE_SUFFIX}"))
                    .into_os_string(),
                vec![OsString::from("--hidden")]
            )]
        );
    }

    #[test]
    fn run_fails_when_the_spawn_fails() {
        let code = run(Ok(portable_dir().join("engram-tray")), |_| {
            Err(io::Error::from(io::ErrorKind::NotFound))
        });

        assert_eq!(code, ExitCode::FAILURE);
    }

    #[test]
    fn run_fails_without_spawning_when_current_exe_fails() {
        let mut spawns = 0;

        let code = run(Err(io::Error::from(io::ErrorKind::Other)), |_| {
            spawns += 1;
            Ok(())
        });

        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(spawns, 0);
    }
}
