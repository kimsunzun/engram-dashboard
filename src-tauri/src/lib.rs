//! The shell — the daemon's resident client: one crate for the PC app and the phone app.
//! - `pc` holds what only a PC has, `mobile` what only a phone has; a build has one of the two. Everything else is shared and never names a path into them — what it needs from them comes in at start as a trait object or a value.
//! - `desktop` and `mobile` are named in this file only: the two `mod` lines, the body of [`run`] and Tauri's entry attribute on it. Nothing here re-exports from the two folders. Held by `tests/pc_boundary.rs`.
// ADR-0551 · ADR-0029

// `bus/mod.rs` declares its commands in one macro call, whose expansion recurses once per item.
#![recursion_limit = "256"]

// "Go to location" on an agent: its open preset window, its preset slot, its tree row (ADR-0591).
pub mod agent_place;
// The window with one agent's preset editor (ADR-0591).
pub mod agent_presets_window;
// The declarations and thin bodies of every command the shell owns; it stands above the modules it calls (ADR-0155 decision 1).
pub mod bus;
pub mod commands;
pub mod daemon_client;
pub mod data_layout;
mod file_hooks;
mod fnv1a;
// The user's keybindings file — stored, checked against the disk and broadcast; rows are the frontend's (ADR-0528).
pub mod keybindings;
// The launch-block window — the reasons of the last refused screen launch per agent, the show decision and what its window shows.
pub mod launch_block;
pub mod layout;
// How the shell reads a library path — one rule for the library screens' state and the preset drafts.
mod library_path;
// The small windows with one content — one per key, their ledger, their close and their place (ADR-0591).
pub mod light_window;
// The parts only a phone has (ADR-0551).
#[cfg(mobile)]
mod mobile;
// The same files in a PC's test build, for their unit tests.
#[cfg(test)]
#[path = "mobile/mod.rs"]
mod mobile_in_tests;
pub mod output_channel;
pub mod output_router;
// The parts only a PC has; shared code never names a path into it (ADR-0551).
#[cfg(desktop)]
pub mod pc;
// ADR-0525: the preset edit drafts — one per preset, shared by every library view; the shell saves them and keeps them on disk.
pub mod preset_drafts;
// The window with one reference graph, and which viewer a request goes to (ADR-0591).
pub mod reference_graph_window;
pub mod settings;
// The start-up a PC and a phone share, as phases (ADR-0551).
mod shell;
// What shared code tells the side it runs on — window titles, the tray, a changed state (ADR-0551).
mod shell_surface;
pub mod state;
// The shell's part of tab drop — the one drop command after a drag ends (ADR-0296).
pub mod tab_drop;
pub mod theme;
// The parts of a UI build that do not make a window — usage marks, titles, subscription resync, restore ports.
mod ui_build;
// The effective `ui.language`, and applying a change of it to the shell-made text (ADR-0373).
pub mod ui_language;
// The shell-made UI text in both UI languages (ADR-0373).
pub mod ui_text;
pub mod ui_theme;
// ADR-0155: the shell-side leg of commands owned by the webview (registration proxy + the last hop of the two-stage delivery).
pub mod view_commands;
mod webview_env;
// What a webview is told about its own window — the window facts (ADR-0296) and its role.
pub mod window_facts;
// The first sizes of windows, by name.
pub mod window_size;

/// Runs the app until the process ends.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(desktop)]
    pc::run::run();
    #[cfg(mobile)]
    mobile::run::run();
}
