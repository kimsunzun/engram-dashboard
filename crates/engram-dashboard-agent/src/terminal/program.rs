//! The shell of a plain terminal: which program, started how, and whether something runs in it.
// ADR-0603

use std::path::{Path, PathBuf};

use engram_dashboard_platform::process::{process_creation_time, programs_run_by, ProcessIdentity};
use engram_dashboard_platform::shell::{interactive_shell, InteractiveShell};

use super::ShellKind;
use crate::transport::pty::{EndOfGroup, PtyTransport};
use crate::transport::AgentTransport;
use crate::types::{CommandSpec, PtyError};

/// Starts the program of a terminal — a fake in tests.
pub trait TerminalLauncher: Send + Sync + 'static {
    /// Whether this system has `shell`; starts nothing.
    fn has(&self, shell: ShellKind) -> bool;
    /// `cwd` is not checked by the caller: a folder that is gone is a [`LaunchRefused::Failed`]. Blocks for as long as a start takes.
    fn launch(
        &self,
        shell: ShellKind,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<Launched, LaunchRefused>;
}

/// A program that was started; its output pump is not running yet.
pub struct Launched {
    pub transport: Box<dyn AgentTransport>,
    /// Whether something runs in the shell now. `true` when it cannot be known: a question too many, not one too few.
    pub busy: Box<dyn Fn() -> bool + Send + Sync>,
}

pub enum LaunchRefused {
    /// This system has no such shell.
    NotAvailable,
    /// The reason, for the person who reads the slot.
    Failed(String),
}

/// The real shells.
pub struct ShellPrograms;

fn program_of(shell: ShellKind) -> Option<PathBuf> {
    interactive_shell(match shell {
        ShellKind::PowerShell => InteractiveShell::PowerShell,
        ShellKind::Cmd => InteractiveShell::CommandPrompt,
    })
}

impl TerminalLauncher for ShellPrograms {
    fn has(&self, shell: ShellKind) -> bool {
        program_of(shell).is_some()
    }

    /// Without arguments and with the environment a native program gets (`transport/pty.rs` `build_pty_command`).
    fn launch(
        &self,
        shell: ShellKind,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<Launched, LaunchRefused> {
        let program = program_of(shell).ok_or(LaunchRefused::NotAvailable)?;
        let Some(program) = program.to_str() else {
            return Err(LaunchRefused::Failed(format!(
                "the path of {shell} is not Unicode: {}",
                program.display()
            )));
        };
        let spec = CommandSpec {
            program: program.to_owned(),
            args: Vec::new(),
            console_line: None,
            env: Vec::new(),
            env_remove: Vec::new(),
            cwd: cwd.to_owned(),
        };
        let (transport, pid) = PtyTransport::open(&spec, cols, rows).map_err(|e| match e {
            PtyError::SpawnFailed(reason) => LaunchRefused::Failed(reason),
            other => LaunchRefused::Failed(other.to_string()),
        })?;
        // The transport holds the child, so the number is still its own here and as long as the question can be asked.
        let shell = pid.and_then(|pid| {
            process_creation_time(pid).map(|start_time| ProcessIdentity { pid, start_time })
        });
        Ok(Launched {
            transport: Box::new(transport.with_end_of_group(EndOfGroup::SpareWindowPrograms)),
            busy: Box::new(move || match shell.and_then(programs_run_by) {
                Some(running) => something_runs(&running),
                None => true,
            }),
        })
    }
}

/// Programs that draw the prompt and run beside it, not for the person — VS Code's list without its shells (`ignoreProcessNames` in
///   `terminalPlatformConfiguration.ts`).
const PROMPT_PROGRAMS: [&str; 2] = ["starship", "oh-my-posh"];

/// VS Code's rule (`childProcessMonitor.ts`): any program the shell started counts, but not a prompt program that is the only one.
// ADR-0603
fn something_runs(running: &[String]) -> bool {
    match running {
        [] => false,
        [only] => {
            let stem = Path::new(only).file_stem().and_then(|stem| stem.to_str());
            !PROMPT_PROGRAMS
                .iter()
                .any(|prompt| stem.is_some_and(|stem| stem.eq_ignore_ascii_case(prompt)))
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_prompt_program_is_no_work_and_anything_else_is() {
        for (running, busy) in [
            (&[][..], false),
            (&["starship.exe"], false),
            (&["Oh-My-Posh.exe"], false),
            (&["ping.exe"], true),
            (&["bash.exe"], true),
            (&["starship.exe", "oh-my-posh.exe"], true),
        ] {
            let running: Vec<String> = running.iter().map(|name| name.to_string()).collect();
            assert_eq!(something_runs(&running), busy, "{running:?}");
        }
    }
}
