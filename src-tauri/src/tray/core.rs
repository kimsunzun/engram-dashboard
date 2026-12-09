//! tray core — the pure logic of tray behavior (no dependence on OS/GUI/network).
// hangul-ok-begin
//! Purity invariant: zero tauri/discovery imports — only slices/enums (CLAUDE.md 「코어 격리」).
// hangul-ok-end
//! Seams of the Launcher/DaemonProbe kind are deliberately absent — in the integrated app the tray handler calls the daemon client directly (ADR-0026). There is no QuitTray in the menu because tray = app integration makes it meaningless (ADR-0026).
//! The menu (ADR-0444 · ADR-0460): one window item — 「Hide main window」 while main is shown, else 「Open main window」 (the same show as
//!   the left click) — and 「Close windows」 (unload the UI), one daemon item whose label and enabled state follow [`daemon_item`], two
//!   check items, 「Quit」 — every item's text, enabled state and mark come from [`item_views`].
// hangul-ok-begin
//! LLM/cdp control (CLAUDE.md 「LLM-우선 제어」) reaches the same actions through commands, not through the menu.
// hangul-ok-end

use crate::daemon_client::op::DaemonOp;
use crate::layout::MAIN_WINDOW_LABEL;
use crate::ui_host::UiPhase;
use crate::ui_text::{tray_label, Lang};

// ── Menu intent ──────────────────────────────────────────────────────────────────

// The **intent** a tray menu click expresses. Human clicks · LLM calls · shortcuts all converge
// on this intent (CLAUDE.md 「LLM-우선 제어」). // hangul-ok
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    /// Hide or open main — what a click does depends on the label last rendered ([`window_click`]).
    ToggleMainWindow,
    /// Unload the UI, keeping the process and the tray (`ui_host::unload_ui` — ADR-0460).
    CloseWindows,
    /// The one daemon item — what a click does depends on the item last rendered ([`daemon_click`]).
    ToggleDaemon,
    ToggleAutostart,
    ToggleStartOnLaunch,
    QuitApp,
}

impl MenuAction {
    // Stable id — unchanged even if the label changes or follows the UI language (click mapping stays stable); the label is `ui_text::tray_label`.
    pub const fn menu_id(self) -> &'static str {
        match self {
            MenuAction::ToggleMainWindow => "toggle_main_window",
            MenuAction::CloseWindows => "close_windows",
            MenuAction::ToggleDaemon => "daemon_toggle",
            MenuAction::ToggleAutostart => "toggle_autostart",
            MenuAction::ToggleStartOnLaunch => "toggle_start_on_launch",
            MenuAction::QuitApp => "quit_app",
        }
    }

    /// Menu order — the separators sit after [`MenuAction::CloseWindows`], after [`MenuAction::ToggleDaemon`] and after
    ///   [`MenuAction::ToggleStartOnLaunch`].
    // ADR-0444 decision 1 · ADR-0460 decision 6
    pub const ALL: [MenuAction; 6] = [
        MenuAction::ToggleMainWindow,
        MenuAction::CloseWindows,
        MenuAction::ToggleDaemon,
        MenuAction::ToggleAutostart,
        MenuAction::ToggleStartOnLaunch,
        MenuAction::QuitApp,
    ];
}

pub fn action_for_menu_id(id: &str) -> Option<MenuAction> {
    MenuAction::ALL.into_iter().find(|a| a.menu_id() == id)
}

// ── The daemon item and the menu render (pure) ─────────────────────────────────────────────

/// The daemon item's four states — the two transitional ones are disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonItem {
    Start,
    Starting,
    Stop,
    Stopping,
}

impl DaemonItem {
    #[cfg(test)]
    pub const ALL: [DaemonItem; 4] = [
        DaemonItem::Start,
        DaemonItem::Starting,
        DaemonItem::Stop,
        DaemonItem::Stopping,
    ];

    pub const fn enabled(self) -> bool {
        matches!(self, DaemonItem::Start | DaemonItem::Stop)
    }
}

/// The daemon item for the tray's liveness (`None` = not probed yet) and the operation in flight.
// ADR-0444 decision 2: an operation in flight wins over liveness — `DaemonOp` already resolves a start racing a stop to `Stopping`.
pub fn daemon_item(alive: Option<bool>, op: DaemonOp) -> DaemonItem {
    match (op, alive) {
        (DaemonOp::Stopping, _) => DaemonItem::Stopping,
        (DaemonOp::Starting, _) => DaemonItem::Starting,
        (DaemonOp::Idle, Some(true)) => DaemonItem::Stop,
        (DaemonOp::Idle, Some(false) | None) => DaemonItem::Start,
    }
}

/// The liveness a render shows: `alive` as the tray last applied it, except that a start find newer than the last one applied
///   (`found` = the op watch's last find sequence, `applied_find` = the last applied, 0 = none) counts as alive once the start is
///   over (`Idle`).
// ADR-0444: a render posted earlier can run after the start shows `Idle` and before the op watch applies the find — reading the
//   cached liveness alone it would show an enabled 「Start」 for a daemon the start just found.
pub fn shown_alive(
    alive: Option<bool>,
    op: DaemonOp,
    found: Option<u64>,
    applied_find: u64,
) -> Option<bool> {
    if op == DaemonOp::Idle && found.is_some_and(|seq| seq > applied_find) {
        Some(true)
    } else {
        alive
    }
}

/// What a click on the daemon item asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonRequest {
    Start,
    Stop,
}

/// A click on the daemon item — `rendered` = the item last rendered, `op` = the operation in flight at click time; `None` = a no-op.
// ADR-0444 decision 5: it acts on what the person read, never on a fresh probe (a probe could turn a click on 「Stop daemon」 into a
//   start); a click while an operation runs (a stale click) does nothing.
pub fn daemon_click(rendered: DaemonItem, op: DaemonOp) -> Option<DaemonRequest> {
    match (rendered, op) {
        (_, DaemonOp::Starting | DaemonOp::Stopping) => None,
        (DaemonItem::Start, DaemonOp::Idle) => Some(DaemonRequest::Start),
        (DaemonItem::Stop, DaemonOp::Idle) => Some(DaemonRequest::Stop),
        (DaemonItem::Starting | DaemonItem::Stopping, DaemonOp::Idle) => None,
    }
}

/// What the window items show of the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiView {
    Absent,
    Building,
    /// Built and main is on screen.
    Shown,
    /// Built and main is hidden.
    Hidden,
    Unloading,
    Failed,
}

impl UiView {
    #[cfg(test)]
    pub const ALL: [UiView; 6] = [
        UiView::Absent,
        UiView::Building,
        UiView::Shown,
        UiView::Hidden,
        UiView::Unloading,
        UiView::Failed,
    ];

    /// Whether 「Close windows」 can act — a UI exists, or an unload runs (pressing again retries).
    pub const fn closable(self) -> bool {
        matches!(self, UiView::Shown | UiView::Hidden | UiView::Unloading)
    }
}

/// The UI view for the `UiHost` phase — `main_shown` = main is in the record of completed shows (`actions::ShownWindows`), never an
///   OS read.
// ADR-0450 decision 4 · ADR-0460 decision 6
pub fn ui_view(phase: UiPhase, main_shown: bool) -> UiView {
    match phase {
        UiPhase::Absent => UiView::Absent,
        UiPhase::Building => UiView::Building,
        UiPhase::Built if main_shown => UiView::Shown,
        UiPhase::Built => UiView::Hidden,
        UiPhase::Unloading => UiView::Unloading,
        UiPhase::Failed => UiView::Failed,
    }
}

/// What a click on the window item asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    Hide,
    Show,
}

/// A click on the window item — `rendered` = the UI view last rendered: 「Hide main window」 hides, 「Open main window」 shows (or builds).
// ADR-0444 decision 5: it acts on what the person read, never on a fresh read of the state.
pub fn window_click(rendered: UiView) -> WindowRequest {
    match rendered {
        UiView::Shown => WindowRequest::Hide,
        UiView::Absent | UiView::Building | UiView::Hidden | UiView::Unloading | UiView::Failed => {
            WindowRequest::Show
        }
    }
}

/// The values one render shows, each read when the render runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuView {
    /// The window items' view of the UI ([`ui_view`]).
    pub ui: UiView,
    /// The crash-copy question is unresolved — 「Close windows」 is greyed out (ADR-0460 decision 5).
    pub copy_open: bool,
    pub daemon: DaemonItem,
    /// The 「Start at sign-in」 mark ([`sign_in_mark`]).
    pub sign_in: bool,
    /// The effective `daemon.startOnLaunch`.
    pub start_on_launch: bool,
}

/// The 「Start at sign-in」 mark — the registry entry read now, or the mark last rendered when it could not be read.
// ADR-0444 decision 6: never the mark as the click left it — muda flips it before the click is dispatched, so after a failed write
//   and a failed read it would show a change that was not written.
pub fn sign_in_mark(read: Option<bool>, last_rendered: bool) -> bool {
    read.unwrap_or(last_rendered)
}

/// What a render writes into one menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemView {
    pub action: MenuAction,
    pub text: &'static str,
    pub enabled: bool,
    /// The check mark — `None` for a plain item.
    pub checked: Option<bool>,
}

/// Every item's text, enabled state and mark in `lang`, in [`MenuAction::ALL`] order.
// ADR-0444 decision 4: one render writes all of it from the current language and the current values, so a language change cannot
//   reset a state label and a state change cannot reset the language.
pub fn item_views(lang: Lang, view: MenuView) -> [ItemView; 6] {
    MenuAction::ALL.map(|action| ItemView {
        action,
        text: tray_label(lang, action, view),
        enabled: match action {
            MenuAction::ToggleDaemon => view.daemon.enabled(),
            MenuAction::CloseWindows => view.ui.closable() && !view.copy_open,
            MenuAction::ToggleMainWindow
            | MenuAction::ToggleAutostart
            | MenuAction::ToggleStartOnLaunch
            | MenuAction::QuitApp => true,
        },
        checked: match action {
            MenuAction::ToggleAutostart => Some(view.sign_in),
            MenuAction::ToggleStartOnLaunch => Some(view.start_on_launch),
            MenuAction::ToggleMainWindow
            | MenuAction::CloseWindows
            | MenuAction::ToggleDaemon
            | MenuAction::QuitApp => None,
        },
    })
}

// ── State → display mapping (pure) ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    Active,
    Inactive,
}

pub fn icon_state_for(alive: bool) -> IconState {
    if alive {
        IconState::Active
    } else {
        IconState::Inactive
    }
}

// ── Target windows for show·hide (pure) ──────────────────────────────────────────────────────

// The windows tray show·hide handle = all popouts (ascending number) then main; other windows are left out so the tray does not bring up windows not made to be shown to a person.
// Main last is the contract: the caller shows · unminimizes · focuses in the order received, and all three activate the window (tao 0.35 Windows = `SW_SHOW` · `SW_RESTORE` · `SetForegroundWindow`) — a popout handled after main takes the focus; for the same reason the largest-number popout sits right below main.
// Do not keep popouts in received order: the `webview_windows()` the caller passes is a new HashMap with a random hasher on every call (tauri 2.11.3 `src/lib.rs:588-601`), so that order would shuffle the popout stacking on every show.
// The popout decision is an argument so non-test code does not lean on the Tauri-bound `commands` module, and tests pass the canonical decision (`commands::popout::is_popup_label`) as is to pin the contract.
// ADR-0229
pub fn ui_windows<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    is_popout: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    let mut main = None;
    let mut windows = Vec::new();
    for label in labels {
        if label == MAIN_WINDOW_LABEL {
            main = Some(label);
        } else if is_popout(label) {
            windows.push(label);
        }
    }
    // Numbered first (by number), unnumbered after by label. The same number ("7"·"007") is also split by label for a total order — a comparator mixing numeric·text comparison is not a total order and the sort may panic.
    windows.sort_by_key(|&label| {
        let n = popout_number(label);
        (n.is_none(), n, label)
    });
    windows.extend(main);
    windows
}

// Number = the tail after the last `-`; for an issued label (`slot-popup-<run marker>-<n>` — TRD S26-window-chrome §4-5) it is the issue sequence number n — the prefix constant lives in the Tauri-bound `commands::popout` and is not used here. An empty tail · non-digits · over u64 → `None`.
fn popout_number(label: &str) -> Option<u64> {
    label.rsplit_once('-')?.1.parse().ok()
}

// ── Icon pixel conversion (pure) ──────────────────────────────────────────────────────────

// `rgba.len()` must be `w*h*4` (RGBA 4 channels) — guaranteed by the caller (the `.rgba()` decoded with Tauri `Image::from_bytes` is a buffer consistent with `(width, height)`). len ≠ w*h*4 is always a contract violation (even a multiple of 4): a debug build catches it at once with the debug_assert below, and release is caught downstream but softly — the direct consumer `Image::new_owned(_, w, h)` is an unvalidated constructor, but before the `Image` reaches the tray it goes through the length check of `TryFrom → tray_icon::Icon::from_rgba` (builder path = swallowed with `.ok()` so the icon is not set / `set_icon` path = warn-log degrade; neither panics). So debug_assert is not the only defense but the only one that catches immediately and loudly. If the precondition holds there is no chunks_exact remainder.
pub fn to_grayscale_rgba(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    debug_assert_eq!(
        rgba.len(),
        (w as usize) * (h as usize) * 4,
        "to_grayscale_rgba: buffer length != w*h*4 (RGBA)"
    );
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        // Rec.601 luma. Round after f32 accumulation — avoids the accumulated error of integer approximation.
        let luma = 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
        let g = luma.round().clamp(0.0, 255.0) as u8;
        out.push(g);
        out.push(g);
        out.push(g);
        out.push(px[3]);
    }
    out
}

// ── Tests (pure units with no OS/GUI dependence) ─────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_id_roundtrips_to_action() {
        for action in MenuAction::ALL {
            assert_eq!(action_for_menu_id(action.menu_id()), Some(action));
        }
    }

    #[test]
    fn toggle_autostart_id_label_roundtrip() {
        assert_eq!(MenuAction::ToggleAutostart.menu_id(), "toggle_autostart");
        assert_eq!(
            tray_label(
                Lang::Ko,
                MenuAction::ToggleAutostart,
                view(DaemonItem::Start)
            ),
            "로그인 시 시작" // hangul-ok: the Korean UI table
        );
        assert_eq!(
            tray_label(
                Lang::En,
                MenuAction::ToggleAutostart,
                view(DaemonItem::Start)
            ),
            "Start at sign-in"
        );
        assert_eq!(
            action_for_menu_id("toggle_autostart"),
            Some(MenuAction::ToggleAutostart)
        );
    }

    // ADR-0444 decision 1 · ADR-0460 decision 6: the ids and the order of the menu.
    #[test]
    fn the_menu_ids_and_order() {
        assert_eq!(
            MenuAction::ALL.map(MenuAction::menu_id),
            [
                "toggle_main_window",
                "close_windows",
                "daemon_toggle",
                "toggle_autostart",
                "toggle_start_on_launch",
                "quit_app",
            ]
        );
    }

    #[test]
    fn the_daemon_item_follows_the_operation_first_then_liveness() {
        use DaemonOp::{Idle, Starting, Stopping};
        let table = [
            (Some(true), Stopping, DaemonItem::Stopping),
            (Some(false), Stopping, DaemonItem::Stopping),
            (None, Stopping, DaemonItem::Stopping),
            (Some(true), Starting, DaemonItem::Starting),
            (Some(false), Starting, DaemonItem::Starting),
            (None, Starting, DaemonItem::Starting),
            (Some(true), Idle, DaemonItem::Stop),
            (Some(false), Idle, DaemonItem::Start),
            (None, Idle, DaemonItem::Start),
        ];
        for (alive, op, item) in table {
            assert_eq!(daemon_item(alive, op), item, "{alive:?} {op:?}");
        }
        let enabled: Vec<DaemonItem> = DaemonItem::ALL
            .into_iter()
            .filter(|item| item.enabled())
            .collect();
        assert_eq!(enabled, [DaemonItem::Start, DaemonItem::Stop]);
    }

    // ADR-0444: a render between the start's `Idle` and the op watch applying its find shows 「Stop」, not an enabled 「Start」.
    #[test]
    fn a_find_not_applied_yet_shows_alive_once_the_start_is_over() {
        use DaemonOp::{Idle, Starting, Stopping};
        let down = Some(false);
        assert_eq!(shown_alive(down, Idle, Some(1), 0), Some(true));
        assert_eq!(
            daemon_item(shown_alive(down, Idle, Some(1), 0), Idle),
            DaemonItem::Stop
        );
        assert_eq!(shown_alive(down, Idle, Some(1), 1), down, "already applied");
        assert_eq!(shown_alive(None, Idle, Some(2), 1), Some(true));
        assert_eq!(shown_alive(down, Idle, None, 0), down, "no find yet");
        assert_eq!(shown_alive(down, Starting, Some(1), 0), down);
        assert_eq!(shown_alive(down, Stopping, Some(1), 0), down);
    }

    #[test]
    fn a_daemon_click_acts_on_the_rendered_item_and_never_while_an_operation_runs() {
        use DaemonOp::{Idle, Starting, Stopping};
        for item in DaemonItem::ALL {
            for op in [Starting, Stopping] {
                assert_eq!(daemon_click(item, op), None, "{item:?} {op:?}");
            }
        }
        assert_eq!(
            daemon_click(DaemonItem::Start, Idle),
            Some(DaemonRequest::Start)
        );
        assert_eq!(
            daemon_click(DaemonItem::Stop, Idle),
            Some(DaemonRequest::Stop)
        );
        assert_eq!(daemon_click(DaemonItem::Starting, Idle), None);
        assert_eq!(daemon_click(DaemonItem::Stopping, Idle), None);
    }

    fn view(daemon: DaemonItem) -> MenuView {
        MenuView {
            ui: UiView::Shown,
            copy_open: false,
            daemon,
            sign_in: true,
            start_on_launch: false,
        }
    }

    fn daemon_view(lang: Lang, daemon: DaemonItem) -> ItemView {
        item_views(lang, view(daemon))[2]
    }

    fn ui_items(lang: Lang, ui: UiView, copy_open: bool) -> (ItemView, ItemView) {
        let views = item_views(
            lang,
            MenuView {
                ui,
                copy_open,
                ..view(DaemonItem::Stop)
            },
        );
        (views[0], views[1])
    }

    // ADR-0460 decision 6: 「Hide main window」 only while main is shown; every other state offers 「Open main window」.
    #[test]
    fn the_window_item_reads_hide_only_while_main_is_shown() {
        for ui in UiView::ALL {
            let (window, _) = ui_items(Lang::En, ui, false);
            let want = match ui {
                UiView::Shown => "Hide main window",
                _ => "Open main window",
            };
            assert_eq!(
                (window.action, window.text, window.enabled),
                (MenuAction::ToggleMainWindow, want, true),
                "{ui:?}"
            );
        }
        assert_eq!(
            ui_items(Lang::Ko, UiView::Shown, false).0.text,
            "메인 창 숨기기" // hangul-ok: the Korean UI table
        );
        assert_eq!(
            ui_items(Lang::Ko, UiView::Hidden, false).0.text,
            "메인 창 열기" // hangul-ok: the Korean UI table
        );
    }

    // ADR-0460 decisions 5, 6: enabled with a UI or while unloading (a retry); greyed out with no UI, during a build, after a failure and
    //   while the crash-copy question is open.
    #[test]
    fn close_windows_is_enabled_with_a_ui_or_while_unloading_and_never_while_the_copy_question_is_open(
    ) {
        for ui in UiView::ALL {
            let enabled = matches!(ui, UiView::Shown | UiView::Hidden | UiView::Unloading);
            let (_, close) = ui_items(Lang::En, ui, false);
            assert_eq!(
                (close.action, close.text, close.enabled),
                (MenuAction::CloseWindows, "Close windows", enabled),
                "{ui:?}"
            );
            assert!(!ui_items(Lang::En, ui, true).1.enabled, "{ui:?} copy open");
        }
        assert_eq!(
            ui_items(Lang::Ko, UiView::Hidden, false).1.text,
            "창 닫기" // hangul-ok: the Korean UI table
        );
    }

    // ADR-0444 decision 5: the window item acts on the label the person read.
    #[test]
    fn a_window_item_click_acts_on_the_rendered_label() {
        for ui in UiView::ALL {
            let want = match ui {
                UiView::Shown => WindowRequest::Hide,
                _ => WindowRequest::Show,
            };
            assert_eq!(window_click(ui), want, "{ui:?}");
        }
    }

    // ADR-0450 decision 4: shown or hidden comes from the record of completed shows, only for a built UI.
    #[test]
    fn the_ui_view_follows_the_phase_and_main_s_completed_shows() {
        for (phase, shown, want) in [
            (UiPhase::Absent, true, UiView::Absent),
            (UiPhase::Building, true, UiView::Building),
            (UiPhase::Built, true, UiView::Shown),
            (UiPhase::Built, false, UiView::Hidden),
            (UiPhase::Unloading, true, UiView::Unloading),
            (UiPhase::Failed, true, UiView::Failed),
        ] {
            assert_eq!(ui_view(phase, shown), want, "{phase:?} shown={shown}");
        }
    }

    #[test]
    fn the_render_keeps_the_state_on_a_language_change_and_the_language_on_a_state_change() {
        let stopping = daemon_view(Lang::En, DaemonItem::Stopping);
        assert_eq!(
            (stopping.action, stopping.text, stopping.enabled),
            (MenuAction::ToggleDaemon, "Stopping daemon…", false)
        );
        let relabelled = daemon_view(Lang::Ko, DaemonItem::Stopping);
        assert_eq!(
            (relabelled.text, relabelled.enabled),
            ("데몬 끄는 중…", false) // hangul-ok: the Korean UI table
        );
        let next = daemon_view(Lang::Ko, DaemonItem::Start);
        assert_eq!((next.text, next.enabled), ("데몬 켜기", true)); // hangul-ok: the Korean UI table
        for item in DaemonItem::ALL {
            let shown = daemon_view(Lang::Ko, item);
            assert_eq!(shown.text, crate::ui_text::daemon_label(Lang::Ko, item));
            assert_eq!(shown.enabled, item.enabled());
        }
    }

    #[test]
    fn the_render_sets_only_the_check_items_marks_from_the_values_it_read() {
        let views = item_views(Lang::En, view(DaemonItem::Stop));
        assert_eq!(views.map(|v| v.action), MenuAction::ALL);
        assert_eq!(
            views.map(|v| v.checked),
            [None, None, None, Some(true), Some(false), None]
        );
        assert!(views.iter().all(|v| v.enabled));
    }

    // ADR-0444 decision 6: muda flipped the mark to "on" on the click; the toggle's read failed (nothing written) and so does the
    //   render's — the mark goes back to what was last rendered, not the flipped one.
    #[test]
    fn a_sign_in_entry_that_cannot_be_read_keeps_the_mark_last_rendered() {
        let last_rendered = false;
        assert!(!sign_in_mark(None, last_rendered));
        assert!(sign_in_mark(None, true));
        assert!(sign_in_mark(Some(true), last_rendered), "a read value wins");
        assert!(!sign_in_mark(Some(false), true));
    }

    #[test]
    fn unknown_menu_id_is_none() {
        assert_eq!(action_for_menu_id("nope"), None);
        assert_eq!(action_for_menu_id(""), None);
    }

    #[test]
    fn icon_state_maps_alive() {
        assert_eq!(icon_state_for(true), IconState::Active);
        assert_eq!(icon_state_for(false), IconState::Inactive);
    }

    #[test]
    fn all_variants_present_in_all_array() {
        // Prevents an ALL omission: a new variant makes the exhaustive match below a compile error (non-exhaustive), forcing "did you put this variant in ALL".
        fn assert_in_all(a: MenuAction) {
            assert!(
                MenuAction::ALL.contains(&a),
                "{a:?} is missing from MenuAction::ALL — silently dropped from routing"
            );
        }
        match MenuAction::ToggleMainWindow {
            MenuAction::ToggleMainWindow => assert_in_all(MenuAction::ToggleMainWindow),
            MenuAction::CloseWindows => assert_in_all(MenuAction::CloseWindows),
            MenuAction::ToggleDaemon => assert_in_all(MenuAction::ToggleDaemon),
            MenuAction::ToggleAutostart => assert_in_all(MenuAction::ToggleAutostart),
            MenuAction::ToggleStartOnLaunch => assert_in_all(MenuAction::ToggleStartOnLaunch),
            MenuAction::QuitApp => assert_in_all(MenuAction::QuitApp),
        }
        assert_eq!(
            MenuAction::ALL.len(),
            6,
            "variant count and ALL length do not match"
        );
    }

    #[test]
    fn menu_ids_are_unique() {
        // If ids collide, click routing breaks.
        let ids: Vec<&str> = MenuAction::ALL.iter().map(|a| a.menu_id()).collect();
        let mut dedup = ids.clone();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(ids.len(), dedup.len(), "duplicate menu_id: {ids:?}");
    }

    #[test]
    fn labels_are_unique_and_nonempty() {
        for lang in Lang::ALL {
            let labels: Vec<&str> = MenuAction::ALL
                .iter()
                .map(|&a| tray_label(lang, a, view(DaemonItem::Start)))
                .collect();
            assert!(
                labels.iter().all(|l| !l.is_empty()),
                "empty label: {labels:?}"
            );
            let mut dedup = labels.clone();
            dedup.sort_unstable();
            dedup.dedup();
            assert_eq!(labels.len(), dedup.len(), "duplicate label: {labels:?}");
        }
    }

    // ── Target windows for show·hide ──
    // Pass the same canonical popout decision as production — a separate decision for tests would stay green even if the canonical one changes.
    use crate::commands::popout::is_popup_label;

    #[test]
    fn ui_windows_puts_popouts_first_and_main_last() {
        let labels = ["main", "slot-popup-1", "slot-popup-2"];
        assert_eq!(
            ui_windows(labels, is_popup_label),
            ["slot-popup-1", "slot-popup-2", "main"],
        );
    }

    #[test]
    fn ui_windows_keeps_main_last_wherever_it_arrives() {
        let labels = ["slot-popup-1", "main", "slot-popup-2"];
        assert_eq!(
            ui_windows(labels, is_popup_label).last(),
            Some(&"main"),
            "if main is not last, a pop-out spread after it takes the focus",
        );
    }

    #[test]
    fn ui_windows_excludes_unknown_windows() {
        let labels = ["main", "slot-popup-7", "devtools", "Main"];
        assert_eq!(ui_windows(labels, is_popup_label), ["slot-popup-7", "main"]);
    }

    #[test]
    fn ui_windows_without_main_returns_popouts_only() {
        let labels = ["devtools", "slot-popup-3"];
        assert_eq!(ui_windows(labels, is_popup_label), ["slot-popup-3"]);
    }

    #[test]
    fn ui_windows_orders_popouts_by_number_not_by_arrival() {
        let labels = ["slot-popup-10", "main", "slot-popup-2", "slot-popup-1"];
        assert_eq!(
            ui_windows(labels, is_popup_label),
            ["slot-popup-1", "slot-popup-2", "slot-popup-10", "main"],
        );
    }

    // An issued label carries a run marker — the order is decided by the sequence number after it (even if the marker is only digits).
    #[test]
    fn ui_windows_orders_issued_popouts_by_their_trailing_number() {
        use crate::commands::popout::popup_label;
        let (ten, two) = (popup_label(10), popup_label(2));
        let labels = [ten.as_str(), "main", two.as_str()];
        assert_eq!(
            ui_windows(labels, is_popup_label),
            [two.as_str(), ten.as_str(), "main"],
        );
        let digits = ["slot-popup-12345678-10", "slot-popup-12345678-9"];
        assert_eq!(
            ui_windows(digits, is_popup_label),
            ["slot-popup-12345678-9", "slot-popup-12345678-10"],
        );
    }

    #[test]
    fn ui_windows_order_does_not_depend_on_arrival_order() {
        let a = ["slot-popup-3", "slot-popup-1", "slot-popup-2", "main"];
        let b = ["main", "slot-popup-2", "slot-popup-3", "slot-popup-1"];
        assert_eq!(ui_windows(a, is_popup_label), ui_windows(b, is_popup_label));
    }

    #[test]
    fn ui_windows_puts_unnumbered_popouts_after_numbered_in_lexical_order() {
        // An empty tail · a non-numeric tail · a tail over u64 is treated as having no number.
        let labels = [
            "slot-popup-x",
            "slot-popup-99999999999999999999999",
            "slot-popup-",
            "slot-popup-9",
        ];
        assert_eq!(
            ui_windows(labels, is_popup_label),
            [
                "slot-popup-9",
                "slot-popup-",
                "slot-popup-99999999999999999999999",
                "slot-popup-x",
            ],
        );
    }

    #[test]
    fn ui_windows_breaks_equal_numbers_by_label() {
        // "007" and "7" are the same number — split by label so the order does not lean on arrival order.
        let a = ["slot-popup-7", "slot-popup-007"];
        let b = ["slot-popup-007", "slot-popup-7"];
        assert_eq!(
            ui_windows(a, is_popup_label),
            ["slot-popup-007", "slot-popup-7"]
        );
        assert_eq!(
            ui_windows(b, is_popup_label),
            ["slot-popup-007", "slot-popup-7"]
        );
    }

    #[test]
    fn ui_windows_main_only_and_empty() {
        assert_eq!(ui_windows(["main"], is_popup_label), ["main"]);
        assert!(ui_windows([], is_popup_label).is_empty());
        assert!(ui_windows(["devtools"], is_popup_label).is_empty());
    }

    #[test]
    fn grayscale_converts_color_to_gray_preserving_alpha() {
        let rgba = [
            200u8, 10, 30, 128, // Reddish, alpha=128
            10, 200, 30, 255, // Greenish, alpha=255
        ];
        let out = to_grayscale_rgba(&rgba, 2, 1);
        assert_eq!(out.len(), rgba.len(), "length preserved");
        assert_eq!(out[0], out[1]);
        assert_eq!(out[1], out[2]);
        assert_eq!(out[3], 128, "alpha preserved (px0)");
        assert_eq!(out[4], out[5]);
        assert_eq!(out[5], out[6]);
        assert_eq!(out[7], 255, "alpha preserved (px1)");
        let expected0 = (0.299 * 200.0 + 0.587 * 10.0 + 0.114 * 30.0f32).round() as u8;
        assert_eq!(out[0], expected0, "px0 luma");
    }

    #[test]
    fn grayscale_pure_gray_input_is_idempotent_ish() {
        let rgba = [128u8, 128, 128, 255];
        let out = to_grayscale_rgba(&rgba, 1, 1);
        assert_eq!(out, vec![128, 128, 128, 255]);
    }

    #[test]
    fn grayscale_black_and_white_extremes() {
        let rgba = [0u8, 0, 0, 255, 255, 255, 255, 255];
        let out = to_grayscale_rgba(&rgba, 2, 1);
        assert_eq!(&out[0..4], &[0, 0, 0, 255]);
        assert_eq!(&out[4..8], &[255, 255, 255, 255]);
    }
}
