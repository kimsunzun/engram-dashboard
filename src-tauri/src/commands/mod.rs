pub mod agent;
pub mod daemon_link;
// ADR-0528: `keybindings_get` · `keybindings_write` and the `keybindings:changed` notification.
pub mod keybindings;
pub mod layout;
// The daemon reads of the launch-block window's show decision (`crate::launch_block`).
pub mod launch_block;
// ADR-0428: the library view-state notices, the find-and-focus report (`slot_focus_report` · `view_states`) and the library
//   screen's one invoke onto the shell table (`library_screen_command`).
pub mod library_view;
// ADR-0468: the webview's read of the last relayed peer state.
pub mod peer_state;
// ADR-0525: the preset edit drafts' invokes, daemon requests and events (`crate::preset_drafts`).
pub mod preset_drafts;
// `referenceGraph.show`'s shell side — viewer registration, touches, pending requests, opening a viewer (ADR-0427).
pub mod reference_graph;
pub mod settings;
pub mod state;
// The focus and the result notice of a tab drop (ADR-0296).
pub mod tab_drop;
// ADR-0603: opening a plain terminal in a slot, what a close would end, the daemon's list, and the ports behind them.
pub mod terminals;
pub mod usage;
// ADR-0155: reports of webview-owned commands · outcome retrieval (TRD §6 Step 4).
pub mod view_bus;
// Invoke `window_control` (TRD S26-window-chrome §6-4).
pub mod window_ctl;

pub use agent::*;
pub use daemon_link::*;
pub use keybindings::*;
pub use layout::*;
pub use library_view::*;
pub use peer_state::*;
pub use reference_graph::*;
pub use settings::*;
pub use state::*;
pub use terminals::*;
pub use usage::*;
pub use view_bus::*;
