pub mod agent;
pub mod autostart;
// The one finish of every window the PC builds — webview environment, then caption styling.
pub(crate) mod caption_style;
pub mod daemon_link;
pub mod discovery;
pub mod first_paint;
// ADR-0528: `keybindings_get` · `keybindings_write` and the `keybindings:changed` notification.
pub mod keybindings;
pub mod layout;
// The launch-block window's Tauri side — daemon reads, the window, and its invokes (`crate::launch_block`).
pub mod launch_block;
// ADR-0428: the library view-state notices, the find-and-focus report (`slot_focus_report` · `view_states`) and the library
//   screen's one invoke onto the shell table (`library_screen_command`).
pub mod library_view;
// ADR-0492: the webview's local OS requests — folder picker, open and reveal of a library file (not bus commands).
pub mod local_os;
// ADR-0468: the webview's read of the last relayed peer state.
pub mod peer_state;
pub mod popout;
// ADR-0525: the preset edit drafts' invokes, daemon requests, events and quit hold (`crate::layout::preset_drafts`).
pub mod preset_drafts;
// `referenceGraph.show`'s shell side — viewer registration, touches, pending requests, opening a viewer (ADR-0427).
pub mod reference_graph;
pub mod settings;
// Snap layout overlay invoke `report_max_button_rect` (TRD S26-window-chrome §8-4) — behind the shell feature `snap-overlay` (default off ·
//   user decision Q1 2026-10-24).
#[cfg(feature = "snap-overlay")]
pub mod snap_overlay;
// The shell-side window management of spare windows — spare window pool · building · role answer (TRD S21-slot-docking §3-9).
pub mod spare;
pub mod state;
// Two tab-drop invokes (`tab_drop` · `window_frame`) — the one command after a drag ends · window facts (ADR-0296).
pub mod tab_drop;
pub mod usage;
// ADR-0155: reports of webview-owned commands · outcome retrieval (TRD §6 Step 4).
pub mod view_bus;
// The Tauri adapter of the window-state port · invokes `window_control` · `show_main_ui` · `hide_main_ui` (TRD S26-window-chrome §6-2 · §6-4).
pub mod window_ctl;

pub use agent::*;
pub use autostart::*;
pub use daemon_link::*;
pub use discovery::*;
pub use first_paint::*;
pub use keybindings::*;
pub use layout::*;
pub use library_view::*;
pub use peer_state::*;
pub use popout::*;
pub use reference_graph::*;
pub use settings::*;
pub use spare::*;
pub use state::*;
pub use usage::*;
pub use view_bus::*;
