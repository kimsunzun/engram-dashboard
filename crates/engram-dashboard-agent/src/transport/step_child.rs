//! A terminal child for tests that prints given bytes step by step — ★a real child process★, for a test that needs a program's
//!   output to come out of a real terminal at the moment it chooses.

use std::path::PathBuf;

use engram_dashboard_platform::os::windows_paths;

use crate::types::CommandSpec;

/// What to type to the child for its next step.
pub const NEXT: &[u8] = b"\r";

/// The child's folder, removed when dropped. The child prints the first step at its start and one more for each [`NEXT`]; the one
///   after the last step ends it.
pub struct StepChild(PathBuf);

impl StepChild {
    pub fn new(steps: &[&[u8]]) -> Self {
        let folder = std::env::temp_dir().join(format!("engram-steps-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).expect("test folder");
        // The steps are UTF-8, and `type` reads a file by the console's code page.
        let (head, print, wait, newline) = if windows_paths() {
            (
                "@echo off\r\nchcp 65001 >nul\r\n",
                "type",
                "set /p _=",
                "\r\n",
            )
        } else {
            ("", "cat", "read _", "\n")
        };
        let mut script = head.to_owned();
        for (n, bytes) in steps.iter().enumerate() {
            std::fs::write(folder.join(format!("{n}.txt")), bytes).expect("step file");
            script.push_str(&format!("{print} {n}.txt{newline}{wait}{newline}"));
        }
        std::fs::write(folder.join("steps.cmd"), script).expect("script file");
        Self(folder)
    }

    pub fn spec(&self) -> CommandSpec {
        let (program, args): (&str, &[&str]) = if windows_paths() {
            // With the path: `NoDefaultCurrentDirectoryInExePath` keeps cmd from looking in the current folder.
            ("cmd.exe", &["/d", "/c", r".\steps.cmd"])
        } else {
            ("sh", &["steps.cmd"])
        };
        CommandSpec {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: Vec::new(),
            cwd: self.0.clone(),
            console_line: None,
            env_remove: Vec::new(),
        }
    }
}

impl Drop for StepChild {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
