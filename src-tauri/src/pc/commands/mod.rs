//! The invokes only the PC has, or answers in its own way — a phone registers its own under the same names where the page needs an answer.
//! A changed name, argument or answer of such an invoke changes in `crate::mobile::invokes` too: a PC build does not compile that file, `src/device/phoneInvokes.test.ts` compares the two.
// ADR-0551

// The place that shows an agent, for a press on its name (`crate::agent_place`).
pub mod agent_place;
// The person's way to an agent's preset window (`crate::agent_presets_window`).
pub mod agent_presets;
pub mod autostart;
pub mod discovery;
pub mod first_paint;
// The launch-block window's invokes (`crate::launch_block`).
pub mod launch_block;
// The light windows' own invokes (`crate::light_window`).
pub mod light_window;
// ADR-0492: the webview's local OS requests — folder picker, open and reveal of a library file (not bus commands).
pub mod local_os;
// Invokes `show_main_ui` · `hide_main_ui` (TRD S26-window-chrome §6-4).
pub mod main_ui;
// ADR-0525: the quit held for unwritten preset edit drafts.
pub mod quit_drafts;
// A request to a graph viewer, and the graph window's own (`crate::reference_graph_window`).
pub mod reference_graph;
// Invoke `toggle_slot_expand` (ADR-0574).
pub mod slot_expand;
// Snap layout overlay invoke `report_max_button_rect` (TRD S26-window-chrome §8-4) — behind the shell feature `snap-overlay` (default off ·
//   user decision Q1 2026-10-24).
#[cfg(feature = "snap-overlay")]
pub mod snap_overlay;
// The shell-side window management of spare windows — spare window pool · building · role answer (TRD S21-slot-docking §3-9).
pub mod spare;
// Two tab-drop invokes (`tab_drop` · `window_frame`) — the one command after a drag ends · window facts (ADR-0296).
pub mod tab_drop;
// Measurement reports (webview → shell) — not bus commands (ADR-0227).
pub mod window_measures;
// Invoke `zoom_window` (ADR-0578).
pub mod window_zoom;
