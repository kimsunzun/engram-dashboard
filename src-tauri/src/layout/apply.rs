//! The layout apply service — the transport-neutral single path where human clicks (Tauri invoke) and relayed LLM calls land on **the same function**
//! (ADR-0081 decision 3). The shape ADR-0081 「Rejected alternatives」 rejected = the caller locking `ViewManager`
//! directly and calling it (the human path and the LLM path split into 2 code paths) — this module is the only alternative to that.
//!
//! ★0 Tauri dependencies★: all are free functions with `AppHandle` · `State<..>` taken out of the arguments — because standalone calls ·
//! tests must work without a window (TRD S20 §7 「shell apply service」). It reaches the outside world (frontend notices · OS windows · daemon round trips ·
//! subscription tables) only through the 6 ports of `ports.rs` — and the paths that bring a window forward ([`open_settings`] and the unique-slot writes of `show.rs`) through the window state port (`window_ctl::WindowControl`), the latter also through `library_view::ViewStateEvents`; both are called outside the lock. The `#[tauri::command]` wrapper is `commands/layout.rs`.
//!
//! ## ★Lock discipline★
//! Write functions take the ViewManager lock **briefly to mutate + copy the needed data (snapshots · tab lists)** and notify **after
//! dropping the lock**. The lock drop is enforced by scope (`{ ... }`). The only port called while holding the lock is
//! `SubscriptionSync` (synchronous · non-blocking contract), and the other five (`LayoutEvents` · `WindowHost` · `LabelSource` ·
//! `AgentSpawner` · `TerminalHost`) are always outside the lock. **The two rules have different grounds:**
//! - **0 external calls while holding the lock** (notices · OS windows · daemon round trips · await) = ADR-0006's principle ("no external calls while holding a
//!   lock") applied to this lock. ★That ADR's body only covers the core's sessions/status locks — do not look there for the layout lock or
//!   subscription delta clauses.★
//! - **Only the subscription resync inside the lock** = grounded not in an ADR but in the call contract of `output_router::rebuild` (RMW serialization of
//!   load→compute→store) and the F1/F2 fixes on top of it. Canonical = that function's comment.
//!
//! invalid view_id/slot_id/window → no-op + Err (no panic · no partial change). Errors are strings, except where the caller must tell
//! the kind apart; those have a type of their own: `DockError` · `TargetDockError` (docking), `TargetError` (target-version area · tab writes),
//! `SpawnAtError` · `SpawnRefusal` (spawn), `OpenTerminalError`, `OpenSettingsError`, `OpenGraphError`, `ShowSlotError`.
//!
//! ## The ports a function receives = what that command touches
//! A port absent from the arguments **means that path does not touch it** — `focus_slot` · `rename_tab` ·
//! `set_split_ratio` lacking `SubscriptionSync` is not an omission but an expression of routing invariance (ADR-0066), and
//! `close_window` lacking `LayoutEvents` is the fact that that path fires nothing at the frontend.
//!
//! The 9 read-only ones (`get_view` · `list_tabs` · `list_windows` · `resolve_spatial` · `list_splits` · `layout_rows` · `agent_display_name` · `terminals_leaving` · `shown_terminals`)
//! have no mutation and take no port at all (the first four joined the v1 command scope by ADR-0156 decision 2
//! · `list_splits` by ADR-0227 · `layout_rows` by TRD S28 §4-5).
//!
//! The 2 measurement reports (`report_window_canvas` · `report_ui_metrics`) take no port either — they write to shell
//! state but touch none of version · notices · subscriptions (measurement, not control — ADR-0227).
//!
//! ## Target versions (`*_at` · `dock_target`)
//! Beside the writes taking ids there are versions taking a [`Target`](super::target::Target) (agent · spatial word · id) — LLM commands use them (TRD S28 §5-2). The target is
//! resolved **inside the same lock that changes it** (`target::locate`), so a write cutting in between resolving and applying cannot make it change the wrong tab.
//! Target versions that change the layout also capture the layout rows of the changed tab in that lock and put them in the outcome ([`Wrote`] · [`DockOutcome::rows`]) (TRD S28 §7).
//! Mouse · web · drop commands call the id versions. The two versions of a write in `slots.rs` · `tabs.rs` are thin wrappers over one body and differ only in `pick`, which that body runs inside its lock (ids as given · target resolved), and in the rows, which only the target version takes. The lock · port discipline of the two versions is the same.

mod docking;
mod follow_terminals;
mod measurements;
mod notices;
mod ports;
mod queries;
mod settings_screen;
mod show;
mod slot_move;
mod slots;
mod spawn;
mod tabs;
mod target_write;
mod terminals;
mod windows;

pub use docking::{
    dock_tab, dock_target, DockDest, DockOutcome, DockRequest, TabBarSpot, TargetDest,
    TargetDockError, TargetDockRequest,
};
pub use follow_terminals::{follow_terminals, TELL_AGAIN_AFTER};
pub use measurements::{report_ui_metrics, report_window_canvas};
pub(crate) use notices::announce;
pub use ports::{
    AgentSpawner, LabelSource, LayoutEvents, MoveFailed, MoveStep, NotOpened, SpareClaim,
    SpawnChoice, SpawnRefusal, SpawnedAgent, SubscriptionSync, TerminalHost, WindowHost,
    WindowPlace, WindowTabsPayload, ONE_WINDOW,
};
pub use queries::{
    agent_display_name, get_view, layout_rows, list_splits, list_tabs, list_windows,
    resolve_spatial,
};
pub use settings_screen::{open_settings, OpenSettingsError, SettingsOpened};
pub use show::{
    focus_last, open_agent_presets, open_reference_graph, open_unique, reveal_in_library,
    OpenGraphError, ShowSlotError, SlotShown, NO_EMPTY_SLOT_REASON,
};
pub use slot_move::{move_slot_to_window, move_slot_to_window_at, SlotMove};
pub use slots::{
    assign_agent, assign_agent_at, assign_agent_beside_terminals, close_slot, close_slot_at,
    collapse_slot, collapse_slot_at, expand_slot_at, focus_slot, focus_slot_at, set_slot_content,
    set_slot_content_at, set_split_ratio, set_usage_slot, set_usage_slot_at, split_slot,
    split_slot_at, toggle_slot_expand,
};
pub use spawn::{spawn_into, spawn_into_at, spawn_into_placed, SpawnAtError};
pub use tabs::{
    agent_names_updated, agent_roster_answered, ask_agent_roster, close_empty_tab, close_tab,
    close_tab_at, create_tab, language_changed, rename_tab, rename_tab_at, switch_tab,
    switch_tab_at, switch_tab_if, sync_titles,
};
pub use target_write::{TargetError, Wrote};
pub use terminals::{
    empty_gone_terminals, open_terminal, shown_terminals, terminals_leaving, OpenTerminalError,
    TerminalAsk, TerminalPlace,
};
pub(crate) use windows::close_window_in_model;
pub use windows::{close_window, create_window, NewWindow};
