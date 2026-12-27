//! The parts of the shell only a PC has: the tray, several OS windows, start at sign-in, and finding, starting and stopping the daemon of this machine.
//! - Compiled under `cfg(desktop)` (`lib.rs`). `desktop` and `mobile` pick a module of the shell and are named in `lib.rs` only; an OS difference stays in the platform crate (ADR-0266).
//! - Code here may use shared code (everything outside this folder). Shared code never names a path into it: what it needs from here is handed to it at start as a trait object or a value — `WindowHost`, `WindowControl`, `ShellSurface`, the dialer, the endpoint source and the attached sink. Code compiled only for tests may name it.
//! - A new shell feature belongs outside this folder unless it needs a window beyond the first, the tray, or this machine's daemon and files.
// ADR-0551

// Quitting the app — drafts, exiting flag, the daemon, the exit; `pub` for the real-daemon run (`tests/stop_smoke.rs`).
pub mod app_exit;
// Window chrome — the OS window title (TRD S26-window-chrome §4-4).
pub(crate) mod chrome;
pub mod commands;
pub mod daemon;
pub mod discovery;
// The PC's `run()` — plugins, launch modes, window events, exit.
pub(crate) mod run;
// Start at sign-in — one per-install `Run` value (ADR-0455).
pub(crate) mod sign_in;
pub mod spare;
// The PC's shell surface — window titles and the tray (ADR-0551).
pub(crate) mod surface;
pub(crate) mod tray;
// The texts only a PC shows, in both UI languages.
pub(crate) mod ui_text;
pub mod windows;
