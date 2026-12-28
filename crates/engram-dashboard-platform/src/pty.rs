//! Pseudo-terminal rules that differ by OS — whether closing waits for unread output ([`CLOSE_NEEDS_DRAIN`]), whether it is a
//! Windows console ([`IS_CONPTY`]) — and a pseudo console whose one child starts from a command line given as is ([`spawn_console_line`]; Windows ConPTY).
//! Outside Windows that spawn answers `Unsupported`: [`crate::shell::launch_command`] makes a console line only for a
//! Windows script shim, so no caller there has one to start.

// ADR-0266

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(not(windows))]
use self::unsupported as imp;
#[cfg(windows)]
use self::windows as imp;

#[cfg(windows)]
mod windows;

/// Whether closing a pseudo-terminal waits until the output it still holds has been read.
///
/// `true` on Windows: `ClosePseudoConsole` does not return while conhost holds output that nobody reads
/// (Microsoft: keep draining the output pipe while closing). Measured on Windows 26200 with portable-pty
/// 0.8.1: blocked > 20 s when the reader had stopped mid-burst, 12–17 ms while it kept reading (S34).
/// So a caller that closes the pseudo-terminal while output may still be flowing keeps reading until the
/// close has returned. Reading is not enough while a client keeps writing without end: the close then sometimes did not return
/// within 8–20 s (measured, S87) — end the writers first ([`crate::group::LeaderExitSweep`]). `false` elsewhere — closing a pty master does not wait on its reader (not measured
/// here; development and CI run Windows only). [`PseudoConsole`]'s drop is such a close.
pub const CLOSE_NEEDS_DRAIN: bool = cfg!(windows);

/// Whether a pseudo-terminal here is a Windows console (ConPTY). After a size change such a console redraws its whole screen from
/// the top row, and it pulls no line back out of the scrollback when the rows grow; the drawing side has to do the same.
// ADR-0564
pub const IS_CONPTY: bool = cfg!(windows);

/// What [`spawn_console_line`] hands over — the console, its one child and the two pipe ends that talk to it.
///
/// ★Close order★: dropping [`Self::console`] ends the console's clients and closes it; where [`CLOSE_NEEDS_DRAIN`] holds,
///   that drop does not return until [`Self::output`] has been read empty, so a caller that takes the ends out keeps reading
///   until the drop has returned. Once the console has ended, [`Self::output`] reads end of file and a write to [`Self::input`]
///   fails (a write blocked on a full console is released with an error); from Windows 11 24H2 the close may return before
///   that (Microsoft `ClosePseudoConsole`), so a reader waits for end of file, not for the close. ★The ends are declared before the console★ (fields drop in
///   declaration order): dropped whole, the value closes its ends first, so the console's close cannot wait on output nobody
///   reads.
pub struct ConsoleSpawn {
    /// What the console writes — the child's screen as terminal bytes.
    pub output: File,
    /// What the console reads as typed keys.
    pub input: File,
    pub console: PseudoConsole,
    pub child: ConsoleChild,
}

/// The pseudo console a [`ConsoleSpawn`] runs in. Dropping it closes it (rule: [`ConsoleSpawn`]).
pub struct PseudoConsole(imp::Console);

impl PseudoConsole {
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.0.resize(cols, rows)
    }
}

/// The child a [`ConsoleSpawn`] started — holds its process handle until dropped, so its pid is not reused meanwhile.
pub struct ConsoleChild(imp::Child);

impl ConsoleChild {
    pub fn pid(&self) -> u32 {
        self.0.pid()
    }

    /// The exit code once it has ended, `None` while it runs — does not wait.
    pub fn try_wait(&mut self) -> io::Result<Option<u32>> {
        self.0.try_wait()
    }

    /// Waits until it ends and answers its exit code.
    pub fn wait(&mut self) -> io::Result<u32> {
        self.0.wait()
    }

    /// Ends it with exit code 1 — does not wait. `Ok` when it had already ended; `Err` when the OS refused and it has not
    ///   finished ending (a child in the middle of exiting can answer this too).
    pub fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }
}

/// Opens a pseudo console of `cols` × `rows` and starts `program` in it with `line` appended to its command line as is —
///   the child's command line is `<program path> <line>`, the path resolved by [`crate::shell::resolve_program`] over
///   `env` alone (a `PATH` or `PATHEXT` it lacks counts as unset, never as this process's value) and quoted only when it
///   needs quotes (the argv convention). `line` is not quoted again, so it is what
///   [`crate::shell::LaunchCommand::ConsoleLine`] carries.
/// `env` = the child's whole environment (nothing of this process is added; names unique ignoring case; every entry
///   passes [`env_entry_passable`]); `cwd` = its working folder, made absolute against this process's. `Err` = the program
///   was not found, a value holds a NUL, an entry is not passable, or the OS refused; nothing started then.
///   `ErrorKind::Unsupported` outside Windows, before anything else is looked at.
// ADR-0266
pub fn spawn_console_line(
    program: &str,
    line: &str,
    env: &[(String, String)],
    cwd: &Path,
    cols: u16,
    rows: u16,
) -> io::Result<ConsoleSpawn> {
    let (console, child, output, input) = imp::spawn(program, line, env, cwd, cols, rows)?;
    Ok(ConsoleSpawn {
        output,
        input,
        console: PseudoConsole(console),
        child: ConsoleChild(child),
    })
}

/// Whether `name=value` can ride in a child's environment block — the name is not empty, holds no `=` after its first
///   character (a leading `=` is the hidden per-drive form, `=C:`) and neither holds a NUL. The same rule on every OS.
pub fn env_entry_passable(name: &str, value: &str) -> bool {
    !name.is_empty()
        && !name.chars().skip(1).any(|c| c == '=')
        && !name.contains('\0')
        && !value.contains('\0')
}

/// No console line is made outside Windows, so these types have no values.
#[cfg(not(windows))]
mod unsupported {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    pub(super) enum Console {}
    pub(super) enum Child {}

    impl Console {
        pub(super) fn resize(&self, _cols: u16, _rows: u16) -> io::Result<()> {
            match *self {}
        }
    }

    impl Child {
        pub(super) fn pid(&self) -> u32 {
            match *self {}
        }
        pub(super) fn try_wait(&mut self) -> io::Result<Option<u32>> {
            match *self {}
        }
        pub(super) fn wait(&mut self) -> io::Result<u32> {
            match *self {}
        }
        pub(super) fn kill(&mut self) -> io::Result<()> {
            match *self {}
        }
    }

    pub(super) fn spawn(
        _program: &str,
        _line: &str,
        _env: &[(String, String)],
        _cwd: &Path,
        _cols: u16,
        _rows: u16,
    ) -> io::Result<(Console, Child, File, File)> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a console line starts only on Windows",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outside Windows no console line is made, and starting one says so before anything else — a program that does not
    ///   exist still answers `Unsupported`, not `NotFound`.
    #[cfg(not(windows))]
    #[test]
    fn a_console_line_is_unsupported_outside_windows() {
        let err = spawn_console_line(
            "engram-no-such-program",
            "-c true",
            &[],
            Path::new("."),
            80,
            24,
        )
        .err()
        .expect("a console line must not start here");
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn an_env_entry_is_passable_unless_its_name_is_empty_holds_a_late_equals_or_either_holds_a_nul()
    {
        for (name, value, passable) in [
            ("PATH", "C:\\x", true),
            ("=C:", "C:\\x", true),
            ("", "x", false),
            ("A=B", "x", false),
            ("A\0B", "x", false),
            ("A", "x\0y", false),
        ] {
            assert_eq!(env_entry_passable(name, value), passable, "{name:?}");
        }
    }

    #[cfg(windows)]
    mod windows_console {
        use super::super::*;
        use crate::group::GroupOwner;
        use crate::shell::{launch_command, resolve_program, LaunchCommand, ResolvedProgram};
        use std::io::Read;
        use std::path::PathBuf;
        use std::time::{Duration, Instant};

        /// A fresh folder whose name holds a space, with `probe.cmd` holding `script` — removed on drop.
        struct Shim {
            root: PathBuf,
            program: PathBuf,
        }

        impl Shim {
            fn new(script: &str) -> Self {
                let root =
                    std::env::temp_dir().join(format!("engram-conpty-{}", uuid::Uuid::new_v4()));
                let dir = root.join("shim dir");
                std::fs::create_dir_all(&dir).unwrap();
                let program = dir.join("probe.cmd");
                std::fs::write(&program, script).unwrap();
                Self { root, program }
            }

            fn console_line(&self, args: &[&str]) -> (String, String) {
                let resolved = ResolvedProgram {
                    path: self.program.clone(),
                    shim: true,
                };
                let args = args.iter().map(|a| a.to_string()).collect();
                let Ok(LaunchCommand::ConsoleLine { program, line }) =
                    launch_command(&resolved, args)
                else {
                    panic!("the rule refused the items or did not wrap the shim");
                };
                (program, line)
            }
        }

        impl Drop for Shim {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }

        /// A started console whose output a thread keeps reading to the end — the close waits for it ([`CLOSE_NEEDS_DRAIN`]).
        struct Running {
            console: Option<PseudoConsole>,
            child: ConsoleChild,
            _input: std::fs::File,
            reader: Option<std::thread::JoinHandle<Vec<u8>>>,
        }

        impl Running {
            fn start(program: &str, line: &str, env: &[(String, String)], cwd: &Path) -> Self {
                let spawned = spawn_console_line(program, line, env, cwd, 80, 24).expect("start");
                let mut output = spawned.output;
                let reader = std::thread::spawn(move || {
                    let mut bytes = Vec::new();
                    let _ = output.read_to_end(&mut bytes);
                    bytes
                });
                Self {
                    console: Some(spawned.console),
                    child: spawned.child,
                    _input: spawned.input,
                    reader: Some(reader),
                }
            }

            fn exit_code_within(&mut self, limit: Duration) -> Option<u32> {
                let deadline = Instant::now() + limit;
                loop {
                    if let Some(code) = self.child.try_wait().expect("try_wait") {
                        return Some(code);
                    }
                    if Instant::now() >= deadline {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            /// Ends the child and waits for it (so nothing still holds the shim folder when it is removed), closes the
            ///   console and answers everything it printed.
            fn close(mut self) -> Vec<u8> {
                self.child.kill().expect("kill");
                let _ = self.child.wait();
                drop(self.console.take());
                self.reader.take().unwrap().join().unwrap()
            }
        }

        fn this_env_with(extra: &[(&str, &str)]) -> Vec<(String, String)> {
            let mut env: Vec<(String, String)> = std::env::vars()
                .filter(|(k, _)| !extra.iter().any(|(e, _)| e.eq_ignore_ascii_case(k)))
                .collect();
            env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            env
        }

        /// The child's real command line — what `GetCommandLineW` answers inside it — is the resolved program and the
        ///   console line as given, for the shim quoting cases: a shim path with a space, spaces, inner quotes, `%`,
        ///   `&`, `^` and non-ASCII text. Read from outside through the process handle while the shim waits for input.
        #[test]
        fn the_child_gets_the_console_line_as_its_command_line() {
            let shim = Shim::new("@set /p _=\r\n");
            let (program, line) = shim.console_line(&[
                "plain",
                "a b",
                r#"say "hi" there"#,
                "100% x",
                "R&D x",
                "a^b c",
                "na\u{ef}ve caf\u{e9} \u{2713} \u{65e5}\u{672c}",
            ]);
            let env = this_env_with(&[]);
            let cwd = shim.program.parent().unwrap();
            let cmd = resolve_program(&program, &env, &[], cwd).expect("cmd.exe on the PATH");
            let cmd = cmd.path.to_str().expect("UTF-8 path");
            assert!(
                !cmd.contains([' ', '"']),
                "the expectation below assumes an unquoted program path: {cmd}"
            );

            let running = Running::start(&program, &line, &env, cwd);
            let group = GroupOwner::new().expect("group");
            group.adopt(running.child.pid()).expect("adopt");
            let member = group
                .downgrade()
                .expect("Windows has a group")
                .pin_member(running.child.pid(), false)
                .expect("pin")
                .expect("the child is a member and still runs");
            assert_eq!(member.facts().cmdline, format!("{cmd} {line}"));
            drop(member);
            running.close();
        }

        /// The shim receives its arguments unchanged through the console — cmd's `/s` strips only the outer quotes
        ///   the wrapping added. The probe writes `%*` (before cmd parses it again) to the file named by an environment
        ///   variable, so the environment block reaches the child too. ASCII only: cmd writes the file in the console code page.
        #[test]
        fn a_shim_started_by_a_console_line_gets_its_arguments_unchanged() {
            // The rem-echo trick (as in `shell.rs`'s probe): with echo on, cmd prints the rem line after percent expansion and
            //   before it would act on `&`, `|`, `<`, `>`.
            let shim = Shim::new(
                "@echo off\r\nsetlocal DisableDelayedExpansion\r\nset prompt=$G\r\n>\"%PROBE_OUT%\" (\r\n  @echo on\r\n  @for %%a in (4) do (\r\n    rem #%*#\r\n  )\r\n)\r\n@echo off\r\n",
            );
            let out = shim.root.join("received.txt");
            let (program, line) = shim.console_line(&[
                "plain",
                "a b",
                r#"say "hi" there"#,
                "100% x",
                "R&D x",
                "a^b c",
                "",
            ]);
            let env = this_env_with(&[("PROBE_OUT", out.to_str().unwrap())]);
            let mut running = Running::start(&program, &line, &env, shim.program.parent().unwrap());
            let code = running.exit_code_within(Duration::from_secs(10));
            running.close();
            assert_eq!(code, Some(0), "the probe did not end by itself");
            let text = std::fs::read_to_string(&out).expect("the probe wrote nothing");
            let received = text
                .find('#')
                .zip(text.rfind('#'))
                .filter(|(start, end)| end > start)
                .map(|(start, end)| text[start + 1..end].to_owned());
            assert_eq!(
                received.as_deref(),
                Some(r#"plain "a b" "say \"hi\" there" "100% x" "R&D x" "a^b c" """#)
            );
        }

        /// A child that ends by itself reports its exit code, and its output reaches the reader.
        #[test]
        fn the_exit_code_and_the_output_come_back() {
            let shim = Shim::new("@echo engram-conpty-out %1\r\n@exit /b 7\r\n");
            let (program, line) = shim.console_line(&["marker"]);
            let mut running = Running::start(
                &program,
                &line,
                &this_env_with(&[]),
                shim.program.parent().unwrap(),
            );
            assert_eq!(running.exit_code_within(Duration::from_secs(10)), Some(7));
            let output = running.close();
            assert!(
                String::from_utf8_lossy(&output).contains("engram-conpty-out marker"),
                "{:?}",
                String::from_utf8_lossy(&output)
            );
        }

        /// Killing a child that has already ended is `Ok` (TerminateProcess itself refuses it).
        #[test]
        fn killing_an_ended_child_is_ok() {
            let shim = Shim::new("@exit /b 0\r\n");
            let (program, line) = shim.console_line(&[]);
            let mut running = Running::start(
                &program,
                &line,
                &this_env_with(&[]),
                shim.program.parent().unwrap(),
            );
            assert_eq!(running.exit_code_within(Duration::from_secs(10)), Some(0));
            running.child.kill().expect("killing an ended child");
            running.close();
        }

        /// A program path with a space is quoted in the child's command line, and the line follows as given — `cmd.exe` copied
        ///   into a folder whose name holds a space.
        #[test]
        fn a_program_path_with_a_space_is_quoted_in_the_command_line() {
            let shim = Shim::new("@set /p _=\r\n");
            let (_, line) = shim.console_line(&["a b"]);
            let env = this_env_with(&[]);
            let cwd = shim.program.parent().unwrap();
            let system_cmd =
                resolve_program("cmd.exe", &env, &[], cwd).expect("cmd.exe on the PATH");
            let copy_dir = shim.root.join("cmd dir");
            std::fs::create_dir_all(&copy_dir).unwrap();
            let copy = copy_dir.join("cmd.exe");
            std::fs::copy(&system_cmd.path, &copy).expect("copy cmd.exe");
            let program = copy.to_str().expect("UTF-8 path");

            let running = Running::start(program, &line, &env, cwd);
            let group = GroupOwner::new().expect("group");
            group.adopt(running.child.pid()).expect("adopt");
            let member = group
                .downgrade()
                .expect("Windows has a group")
                .pin_member(running.child.pid(), false)
                .expect("pin")
                .expect("the child is a member and still runs");
            assert_eq!(member.facts().cmdline, format!("\"{program}\" {line}"));
            drop(member);
            running.close();
        }

        /// The program is looked up only in the environment the child gets: without a `PATH` there, `cmd.exe` is not found
        ///   even though this process's own `PATH` holds it.
        #[test]
        fn the_lookup_uses_only_the_given_environment() {
            assert!(
                resolve_program("cmd.exe", &[], &[], Path::new(".")).is_ok(),
                "the experiment needs cmd.exe on this process's PATH"
            );
            let env: Vec<(String, String)> = std::env::vars()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("PATH"))
                .collect();
            let err = spawn_console_line("cmd.exe", "/d /c exit", &env, Path::new("."), 80, 24)
                .err()
                .expect("nothing may start");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }

        /// A start that fails after the console exists (a working folder that does not exist) returns the error promptly —
        ///   `CreateProcessW`'s `ERROR_DIRECTORY` (267), so the failure is that call's and not an earlier step's (the lookup
        ///   would answer `NotFound`). The close order of that path (ends before the console) is not observable here — the
        ///   console has no client, so it holds no output to wait on.
        #[test]
        fn a_failed_start_after_the_console_exists_returns_promptly() {
            let missing = std::env::temp_dir()
                .join(format!("engram-conpty-{}", uuid::Uuid::new_v4()))
                .join("missing");
            let env = this_env_with(&[]);
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let outcome = spawn_console_line("cmd.exe", "/d /c exit", &env, &missing, 80, 24)
                    .err()
                    .map(|e| e.raw_os_error());
                let _ = done_tx.send(outcome);
            });
            let outcome = done_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("the failed start did not return within 10 s");
            assert_eq!(
                outcome,
                Some(Some(267)),
                "a missing working folder must fail CreateProcessW with ERROR_DIRECTORY"
            );
        }

        /// A program that is not on the PATH fails the start instead of starting something else.
        #[test]
        fn a_missing_program_fails_the_start() {
            let err = spawn_console_line(
                "engram-no-such-program.exe",
                "/c exit",
                &this_env_with(&[]),
                Path::new("."),
                80,
                24,
            )
            .err()
            .expect("nothing may start");
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
    }
}
