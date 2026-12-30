//! Showing and hiding the app's windows — main, the pop-outs and the light windows together — and the record of which are on screen.
//! - The one path of every caller: tray clicks, main's X, a relaunch, a held quit, the bus commands and the invokes all call [`show_main_ui`] / [`hide_main_ui`], so what a person's click does an LLM can do too (ADR-0229 · ADR-0055).
//! - A completed show or hide logs one info line with who asked ([`AskedBy`]); a request that finds no UI to act on is logged by `ui_host`.
//! - The tray's own part is called there: the menu render (`tray::post_render`) and the first-hide notice (`tray::notices`).

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;
use tauri::{AppHandle, Manager};

use crate::daemon_client::DaemonClient;
use crate::layout::labels::is_popup_label;
use crate::layout::window_ctl::{self, Activation, HideOrigin, WindowOps};
use crate::layout::{LayoutState, MAIN_WINDOW_LABEL};
use crate::light_window::is_light_label;
use crate::pc::commands::spare::is_spare_window;
use crate::pc::spare::pool::TrayShow;
use crate::pc::spare::SpareState;
use crate::pc::windows::ui_host::{self, RequestFound, UiRequest};
use crate::pc::windows::window_ctl::TauriOps;

/// Who asked for a show or hide of every window — the `asked_by` of its log line; for a hide also whether a person did (ADR-0456).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AskedBy {
    /// A click on the tray — its icon or its window item.
    Tray,
    /// The command bus or an invoke. A show by invoke says nothing about a person, so one made for a web button is here too.
    Command,
    /// A person elsewhere: main's X or the title bar's hide, starting the app again, a quit held for the person's drafts.
    Person,
}

impl AskedBy {
    fn hide_origin(self) -> HideOrigin {
        match self {
            AskedBy::Tray | AskedBy::Person => HideOrigin::User,
            AskedBy::Command => HideOrigin::Command,
        }
    }
}

impl From<HideOrigin> for AskedBy {
    fn from(origin: HideOrigin) -> Self {
        match origin {
            HideOrigin::User => AskedBy::Person,
            HideOrigin::Command => AskedBy::Command,
        }
    }
}

/// The UI windows a completed show left on screen — a label enters when its OS show returned `Ok` and leaves when its hide did, or
///   when the window is destroyed. Fed by every show path (the first-paint reveal, the click show, the no-steal show) and every
///   hide path; read by the tray Start failure's routing (`tray::actions::report_start_failure`) and the tray's window item
///   ([`main_shown`]). One leaf lock.
// ADR-0444 decision 7: from completed shows and hides, not the usage-interest marks — a UI build marks its windows visible before
//   their first paint, so a failure then would go to a band nobody can see.
#[derive(Default)]
pub struct ShownWindows(Mutex<HashSet<String>>);

impl ShownWindows {
    /// Records a completed show or hide — `true` when it changed the record.
    pub(crate) fn note(&self, label: &str, shown: bool) -> bool {
        let mut labels = sync::lock(&self.0);
        if shown {
            labels.insert(label.to_owned())
        } else {
            labels.remove(label)
        }
    }

    fn contains(&self, label: &str) -> bool {
        sync::lock(&self.0).contains(label)
    }

    pub(crate) fn any(&self) -> bool {
        !sync::lock(&self.0).is_empty()
    }
}

/// A completed show (`true`) or hide (`false`) of `label` — call it after the OS call returned `Ok`. A change of main re-renders the
///   tray menu (posted; inline on the main thread), whose window item follows it.
// ADR-0460 decision 6
pub(crate) fn note_shown(app: &AppHandle, label: &str, shown: bool) {
    if let Some(windows) = app.try_state::<ShownWindows>() {
        if windows.note(label, shown) && label == MAIN_WINDOW_LABEL {
            // The tray's reaction: its window item follows main.
            crate::pc::tray::post_render(app);
        }
    }
}

/// Whether main is on screen by the record of completed shows ([`ShownWindows`]) — the tray window item's Shown / Hidden.
// ADR-0450 decision 4: not an OS read.
pub(crate) fn main_shown(app: &AppHandle) -> bool {
    app.try_state::<ShownWindows>()
        .is_some_and(|windows| windows.contains(MAIN_WINDOW_LABEL))
}

// Bring back all of main, the popout windows and the light windows — hidden windows shown, minimized ones unminimized. `main` stays in the name because the same-named command is the LLM control surface; renaming changes the surface. Two branches (TRD S26-window-chrome §6-2; see the `Activation` docs):
// - Click (`TrayClick`): windows already up are also raised above other apps, focus goes last to main so main is on top and the popouts right below. A window waiting for first paint has that wait withdrawn and is shown (a person pressed it — §2-4 invariant 5).
// - Not stealing focus (`NoSteal`): [`show_main_ui_no_steal`]. Call it only from the main thread — it makes a raw Win32 raise (`SetWindowPos` in `raise_without_activation`); bus · invoke come in as main-thread work of `pc::windows::window_ctl::TauriWindowControl`.
// A failure on one window (e.g. a popout closed after the list was taken) must not stop the rest and main — no `?`. Prewarm pool windows are shown in neither branch; only one that left the pool by adoption in the meantime is shown like a normal window ([`show_ui_windows`]).
// Both branches and [`hide_main_ui`] ask `ui_host::gate` first: with no UI a show starts the UI build (its windows show at first paint, like a launch); during the build show and hide act on the windows that exist; while Close windows unloads a show is remembered for the rebuild and a hide does nothing; in `Failed` only a person's show answers, with the restart box.
// `asked_by` goes to the show's log line. Returns what `ui_host::gate_seen` found — the show ran only when that was `Building` or `Built`.
// ADR-0229 · ADR-0299 · ADR-0302 · ADR-0443
pub(crate) fn show_main_ui(app: &AppHandle, how: Activation, asked_by: AskedBy) -> RequestFound {
    match how {
        Activation::TrayClick => show_main_ui_on_click(app, asked_by),
        Activation::NoSteal => show_main_ui_no_steal(app, &TauriOps::new(app), asked_by),
    }
}

// The per-window order show()→unminimize()→apply the desire→set_focus() is load-bearing:
// - show → unminimize → set_focus (Windows focus-stealing): any other order may yield only a taskbar flash from hidden/minimized, with the window not actually up (TRD §4).
// - Applying the desire comes after unminimize — before it, a minimized window loses its original-size desire (`apply_deferred_maximize` header · TRD S26-window-chrome §6-2).
// The between-window order (main last) is load-bearing too: all four activate the window (tao 0.35 Windows = `SW_SHOW` · `SW_RESTORE` · `SW_MAXIMIZE`/`SW_RESTORE` of applying the desire · `SetForegroundWindow`), so anything done after main takes the focus from it. Order: [`ui_windows`].
// ADR-0229 · ADR-0299
fn show_main_ui_on_click(app: &AppHandle, asked_by: AskedBy) -> RequestFound {
    let (found, run) = ui_host::gate_seen(app, UiRequest::Show(Activation::TrayClick));
    if !run {
        return found;
    }
    let windows = app.webview_windows();
    let show = |label: &str| {
        let Some(w) = windows.get(label) else {
            return false;
        };
        // If the window was waiting for first paint, withdraw that raise — this show ends the wait (same path as hide); left, a later notification · time limit would show the already-shown window again outside this order (`crate::pc::windows::first_paint`).
        crate::pc::windows::first_paint::cancel_hold(app, label);
        let shown = w.show().is_ok();
        if shown {
            note_shown(app, label, true);
        }
        let _ = w.unminimize();
        crate::pc::windows::placement::apply_deferred_maximize(&w.as_ref().window());
        let _ = w.set_focus();
        shown
    };
    with_usage_visibility(app, |usage| {
        show_ui_windows(
            asked_by,
            windows.keys().map(String::as_str),
            usage,
            |label| is_spare_window(app, label),
            |label| spare_show(app, label),
            show,
        );
    });
    found
}

/// Show all windows without stealing focus (`Activation::NoSteal` — TRD S26-window-chrome §6-2): the click branch's window order (skip prewarmed windows · pool-leavers first · main last), `window_ctl::show_one_no_steal` per window — windows waiting for first paint are skipped (§2-4 invariant 5; their first-paint gate shows them), others are raised without activation, shown, unminimized, with the recorded maximize desire applied. Focus goes only to main, and only when our process already holds the foreground.
/// Call from the main thread: `ops` makes a raw Win32 raise, and the per-window wait decision · show must not interleave with the first-paint show (§5-2). Bus · invoke call it as main-thread work of `pc::windows::window_ctl::TauriWindowControl`.
/// The `ui_host::gate` is asked here, not in the callers, so `window.raise`'s `ShowAllThenRaise` follows it too (in `Failed` it skips the dead main).
// ADR-0299 · ADR-0443
pub(crate) fn show_main_ui_no_steal(
    app: &AppHandle,
    ops: &dyn WindowOps,
    asked_by: AskedBy,
) -> RequestFound {
    let (found, run) = ui_host::gate_seen(app, UiRequest::Show(Activation::NoSteal));
    if !run {
        return found;
    }
    let windows = app.webview_windows();
    with_usage_visibility(app, |usage| {
        show_ui_windows_no_steal(
            asked_by,
            windows.keys().map(String::as_str),
            usage,
            |label| is_spare_window(app, label),
            |label| spare_show(app, label),
            ops,
        );
    });
    found
}

fn show_ui_windows_no_steal<'a>(
    asked_by: AskedBy,
    labels: impl IntoIterator<Item = &'a str>,
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    spare_show: impl Fn(&str) -> TrayShow,
    ops: &dyn WindowOps,
) {
    show_ui_windows(asked_by, labels, usage, spare, spare_show, |label| {
        window_ctl::show_one_no_steal(ops, label, label == MAIN_WINDOW_LABEL)
    });
}

/// What the spare pool answers for a show of `label` — production's `spare_show` ([`show_ui_windows`]).
fn spare_show(app: &AppHandle, label: &str) -> TrayShow {
    app.try_state::<Arc<SpareState>>()
        .map_or(TrayShow::Untouched, |spare| spare.on_tray_show(label))
}

// The order of a show of all windows — run [`for_each_ui_window`] as a show, and for each label the prewarm predicate skipped (`spare`) ask the pool (`spare_show` — production = `SpareState::on_tray_show`). Only a window that left the pool by adoption after the predicate decision (`Adopted`) is shown with the same `show`; a handed-over window (`Rehold` — the pool re-applies the raise so adoption ③ shows it) and a not-handed-over prewarmed window (`Untouched`) are not shown — that would reveal a frame with no content.
// `Adopted` is shown before the windows whose order was decided — after them its focus would steal main's last focus. `spare_show` must return after releasing the pool lock: right after, usage interest takes the layout lock (order layout → pool) and calls the window (no window call while holding the pool lock — `SpareState`).
// (TRD S21-slot-docking §3-9 「staying hidden」)
// Ends with the show's one log line, `shown` = the windows whose show succeeded.
// ADR-0299
fn show_ui_windows<'a>(
    asked_by: AskedBy,
    labels: impl IntoIterator<Item = &'a str>,
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    spare_show: impl Fn(&str) -> TrayShow,
    show: impl Fn(&'a str) -> bool,
) {
    let shown = Cell::new(0_usize);
    let show = |label: &'a str| {
        let up = show(label);
        shown.set(shown.get() + usize::from(up));
        up
    };
    for_each_ui_window(
        labels,
        true,
        usage,
        spare,
        |skipped| {
            for &label in skipped {
                if spare_show(label) == TrayShow::Adopted {
                    usage.set_visible(label, true);
                    show(label);
                }
            }
        },
        &show,
    );
    tracing::info!(
        module = "ui_windows",
        ?asked_by,
        shown = shown.get(),
        "show all windows done"
    );
}

// Hide all of main, the popout windows and the light windows (not destruction — the WebView stays resident and [`show_main_ui`] brings it back). Main's X comes here too. Targets equal [`show_main_ui`]'s — a hidden window show cannot bring back could never be recovered. With no UI or a failed one it does nothing (`ui_host::gate`); during the build it hides the windows that exist then, but a popout or light window built later and a window (a light one too) created but not yet held for first paint (its hold is armed after the hide) are revealed at first paint, and that reveal marks the window visible in usage interest again (`first_paint`), overtaking the hide (known limit, ADR-0443 decision 5).
// `asked_by` = who asked: a person's hide (at the tray or elsewhere) that hid at least one window may show the first-hide notice once (`crate::pc::tray::notices`).
// ADR-0229 · ADR-0299 · ADR-0443 · ADR-0456
pub(crate) fn hide_main_ui(app: &AppHandle, asked_by: AskedBy) {
    if !ui_host::gate(app, UiRequest::Hide) {
        return;
    }
    let windows = app.webview_windows();
    let labels: Vec<&str> = windows.keys().map(String::as_str).collect();
    let origin = asked_by.hide_origin();
    let mut hid_any = false;
    with_usage_visibility(app, |usage| {
        hide_ui_windows(
            asked_by,
            &labels,
            usage,
            |label| is_spare_window(app, label),
            |label| {
                let Some(w) = windows.get(label) else {
                    return false;
                };
                // If the window was waiting for first paint, withdraw that raise — a notification · time limit after hiding would show it again (`crate::pc::windows::first_paint`). Withdrawn even if hiding fails: it was asked to hide.
                crate::pc::windows::first_paint::cancel_hold(app, label);
                match hide_window(
                    label,
                    origin == HideOrigin::User,
                    || w.is_visible(),
                    || w.hide(),
                ) {
                    Ok(was_shown) => {
                        note_shown(app, label, false);
                        hid_any |= was_shown;
                        true
                    }
                    Err(e) => {
                        tracing::warn!(
                            module = "ui_windows",
                            label,
                            "failed to hide the window — not removing it from usage interest: {e}"
                        );
                        false
                    }
                }
            },
            |label| crate::pc::windows::first_paint::cancel_hold(app, label),
        );
    });
    // The tray's reaction: its notice after the first hide by a person.
    if let Some(notices) = app.try_state::<crate::pc::tray::notices::Notices>() {
        if crate::pc::tray::notices::take_first_hide_notice(origin, hid_any, notices.inner()) {
            crate::pc::tray::notices::show_tray_hide_notice(app);
        }
    }
}

/// One window's OS hide for [`hide_main_ui`] — `Ok(was_shown)` = hidden, and whether it was on screen before (read first: after
///   the hide it is always hidden). The OS hide also answers `Ok` for a window already hidden or waiting for first paint, so only
///   `was_shown` tells a hide that changed the screen. `read_visibility` = false (a command's hide, whose `was_shown` nobody reads)
///   skips the query and answers `false`; an unreadable visibility is logged and counts as not shown.
// ADR-0456: a person's hide that changed nothing must not use up the first-hide notice.
fn hide_window<E: std::fmt::Display>(
    label: &str,
    read_visibility: bool,
    is_visible: impl FnOnce() -> Result<bool, E>,
    hide: impl FnOnce() -> Result<(), E>,
) -> Result<bool, E> {
    let was_shown = read_visibility
        && is_visible().unwrap_or_else(|e| {
            tracing::debug!(
                module = "ui_windows",
                label,
                "is_visible failed; hide counted as not shown: {e}"
            );
            false
        });
    hide()?;
    Ok(was_shown)
}

// The order of a hide of all windows — after running [`for_each_ui_window`] as a hide, withdraw the raise of all popout labels regardless of the prewarm predicate (`cancel_hold` — no-op for a label with no raise): that order never calls `hide` on predicate-skipped windows (a handed-over prewarmed window included), so a raise set at hand-over would make adoption ③ show that window over the hidden UI.
// Do not ask the pool again to pick out the skipped ones — it races with adoption ① ([`for_each_ui_window`]). Placed after the order, so the raise of a window handed over while it ran is withdrawn too (TRD S21-slot-docking §3-9 「staying hidden」).
// Ends with the hide's one log line, `hidden` = the windows whose OS hide succeeded.
// ADR-0299
fn hide_ui_windows<'a>(
    asked_by: AskedBy,
    labels: &[&'a str],
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    mut hide: impl FnMut(&'a str) -> bool,
    mut cancel_hold: impl FnMut(&'a str),
) {
    let mut hidden = 0_usize;
    for_each_ui_window(
        labels.iter().copied(),
        false,
        usage,
        spare,
        |_| {},
        |label| {
            let gone = hide(label);
            hidden += usize::from(gone);
            gone
        },
    );
    for &label in labels.iter().filter(|label| is_popup_label(label)) {
        cancel_hold(label);
    }
    tracing::info!(
        module = "ui_windows",
        ?asked_by,
        hidden,
        "hide all windows done"
    );
}

/// Tells usage interest when a show or hide changes one window's visibility (ADR-0012 seam — production = [`LayoutUsageVisibility`], test = recording type). A hidden window's usage slot drops out of interest (TRD S21 usage-limit-slot §1-7 「hidden」).
pub(crate) trait UsageVisibility {
    fn set_visible(&self, label: &str, visible: bool);
}

pub(crate) struct LayoutUsageVisibility<'a> {
    pub state: &'a LayoutState,
    pub client: &'a DaemonClient,
}

impl UsageVisibility for LayoutUsageVisibility<'_> {
    fn set_visible(&self, label: &str, visible: bool) {
        let Ok(mgr) = self.state.0.lock() else {
            tracing::warn!(
                module = "ui_windows",
                label,
                visible,
                "layout lock poisoned — skipping usage interest recount"
            );
            return;
        };
        self.client.usage_window_visibility(label, visible, &mgr);
    }
}

struct NoUsageVisibility;

impl UsageVisibility for NoUsageVisibility {
    fn set_visible(&self, _label: &str, _visible: bool) {}
}

pub(crate) fn with_usage_visibility(app: &AppHandle, run: impl FnOnce(&dyn UsageVisibility)) {
    match (
        app.try_state::<LayoutState>(),
        app.try_state::<Arc<DaemonClient>>(),
    ) {
        (Some(state), Some(client)) => run(&LayoutUsageVisibility {
            state: &state,
            client: &client,
        }),
        _ => run(&NoUsageVisibility),
    }
}

// For each window a show or hide of all windows handles ([`ui_windows`] order): handle the OS window (`os` — `true` = applied) and tell usage interest the visibility (not of a light window: it holds no slot, so there is none). A `spare` window (spare pool — TRD S21-slot-docking §3-9) is not handled — it waits hidden, so the show reveals it. Skipped labels go to `skipped` exactly once, after filtering and before the first `os` call (even if nothing was skipped). `spare` is asked once per popout label and that decision passed to `skipped` — a caller asking the pool again races with adoption ① and a label could be handled by neither side.
// Order differs by direction — toward the side safe if wrong: show = interest first, OS after (a failed show costs only a lookup for an invisible window); hide = OS first, only hidden windows removed from interest (a failed hide removed from interest would stall a visible window's value).
// `os` is called outside the lock: the production implementation's ViewManager lock is taken and released within a single `set_visible`. This function also runs off the main thread (`pc::windows::placement::TauriRestoreWindows::set_shown`), and OS calls inside that lock risk the same deadlock as the window-host port (`WindowHost` doc of `layout::apply`).
// ADR-0295 · ADR-0299
pub(crate) fn for_each_ui_window<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    visible: bool,
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    skipped: impl FnOnce(&[&'a str]),
    mut os: impl FnMut(&'a str) -> bool,
) {
    let (spares, rest): (Vec<&'a str>, Vec<&'a str>) = labels
        .into_iter()
        .partition(|&label| is_popup_label(label) && spare(label));
    skipped(&spares);
    for label in ui_windows(rest) {
        if is_light_label(label) {
            os(label);
        } else if visible {
            usage.set_visible(label, true);
            os(label);
        } else if os(label) {
            usage.set_visible(label, false);
        }
    }
}

// The windows a show or hide of all windows handles = the light windows, all popouts (each in ascending number), then main; other windows are left out so a show does not bring up windows not made to be shown to a person.
// Main last is the contract: the caller shows · unminimizes · focuses in the order received, and all three activate the window (tao 0.35 Windows = `SW_SHOW` · `SW_RESTORE` · `SetForegroundWindow`) — a popout handled after main takes the focus; for the same reason the largest-number popout sits right below main.
// Light windows come before the windows that own them, so the focus and the stacking are decided as without them (an owned window stands above its owner anyway — ADR-0591).
// Do not keep popouts in received order: the `webview_windows()` the caller passes is a new HashMap with a random hasher on every call (tauri 2.11.3 `src/lib.rs:588-601`), so that order would shuffle the popout stacking on every show.
// ADR-0229
fn ui_windows<'a>(labels: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut main = None;
    let mut windows = Vec::new();
    let mut lights = Vec::new();
    for label in labels {
        if label == MAIN_WINDOW_LABEL {
            main = Some(label);
        } else if is_popup_label(label) {
            windows.push(label);
        } else if is_light_label(label) {
            lights.push(label);
        }
    }
    // Numbered first (by number), unnumbered after by label. The same number ("7"·"007") is also split by label for a total order — a comparator mixing numeric·text comparison is not a total order and the sort may panic.
    for group in [&mut lights, &mut windows] {
        group.sort_by_key(|&label| {
            let n = issue_number(label);
            (n.is_none(), n, label)
        });
    }
    lights.extend(windows);
    lights.extend(main);
    lights
}

// Number = the tail after the last `-`; for an issued label (`slot-popup-<run marker>-<n>` — TRD S26-window-chrome §4-5) it is the issue sequence number n. An empty tail · non-digits · over u64 → `None`.
fn issue_number(label: &str) -> Option<u64> {
    label.rsplit_once('-')?.1.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::daemon_client::link::test_log::capture;

    #[derive(Default)]
    struct Log(RefCell<Vec<String>>);

    impl UsageVisibility for Log {
        fn set_visible(&self, label: &str, visible: bool) {
            self.0.borrow_mut().push(format!("usage:{label}:{visible}"));
        }
    }

    const WINDOWS: [&str; 4] = ["main", "slot-popup-2", "devtools", "slot-popup-1"];

    // Show fixes the interest per window first and then calls the OS. A window that is not handled (`devtools`) is not told to interest either.
    #[test]
    fn showing_tells_the_usage_interest_before_each_os_call() {
        let log = Log::default();
        for_each_ui_window(
            WINDOWS,
            true,
            &log,
            |_| false,
            |_| {},
            |label| {
                log.0.borrow_mut().push(format!("os:{label}"));
                true
            },
        );
        assert_eq!(
            log.0.into_inner(),
            [
                "usage:slot-popup-1:true",
                "os:slot-popup-1",
                "usage:slot-popup-2:true",
                "os:slot-popup-2",
                "usage:main:true",
                "os:main",
            ]
        );
    }

    // Hide calls the OS per window first and removes only hidden windows from interest — a window whose hide failed stays as a visible window.
    #[test]
    fn hiding_marks_only_the_windows_the_os_actually_hid() {
        let log = Log::default();
        for_each_ui_window(
            WINDOWS,
            false,
            &log,
            |_| false,
            |_| {},
            |label| {
                log.0.borrow_mut().push(format!("os:{label}"));
                label != "slot-popup-2"
            },
        );
        assert_eq!(
            log.0.into_inner(),
            [
                "os:slot-popup-1",
                "usage:slot-popup-1:false",
                "os:slot-popup-2",
                "os:main",
                "usage:main:false",
            ]
        );
    }

    // A window of the spare-window pool is touched by neither the OS nor interest, in either show or hide.
    #[test]
    fn a_spare_window_is_left_alone_both_ways() {
        for visible in [true, false] {
            let log = Log::default();
            for_each_ui_window(
                WINDOWS,
                visible,
                &log,
                |label| label == "slot-popup-2",
                |_| {},
                |label| {
                    log.0.borrow_mut().push(format!("os:{label}"));
                    true
                },
            );
            assert!(
                log.0
                    .borrow()
                    .iter()
                    .all(|line| !line.contains("slot-popup-2")),
                "visible={visible}: {:?}",
                log.0.borrow()
            );
            assert!(log.0.borrow().contains(&"os:slot-popup-1".to_owned()));
        }
    }

    // ── Prewarmed windows — the hook · show · hide for skipped labels (TRD S21-slot-docking §8-1 ⑫) ──

    // The predicate is asked only once per popout label, and the hook receives the labels skipped by that decision once, before the first `os` call.
    #[test]
    fn the_skipped_hook_gets_the_spare_labels_once_before_any_os_call() {
        for visible in [true, false] {
            let log = Log::default();
            for_each_ui_window(
                [
                    "main",
                    "slot-popup-3",
                    "slot-popup-2",
                    "devtools",
                    "slot-popup-1",
                ],
                visible,
                &log,
                |label| {
                    log.0.borrow_mut().push(format!("spare:{label}"));
                    label != "slot-popup-1"
                },
                |skipped| {
                    log.0
                        .borrow_mut()
                        .push(format!("skipped:{}", skipped.join(",")))
                },
                |label| {
                    log.0.borrow_mut().push(format!("os:{label}"));
                    true
                },
            );
            let log = log.0.into_inner();
            assert_eq!(
                log[..4],
                [
                    "spare:slot-popup-3",
                    "spare:slot-popup-2",
                    "spare:slot-popup-1",
                    "skipped:slot-popup-3,slot-popup-2",
                ],
                "visible={visible}: {log:?}"
            );
            assert_eq!(
                log.iter()
                    .filter(|line| line.starts_with("spare:") || line.starts_with("skipped:"))
                    .count(),
                4,
                "visible={visible}: {log:?}"
            );
            assert!(
                log.contains(&"os:slot-popup-1".to_owned()) && log.contains(&"os:main".to_owned()),
                "visible={visible}: {log:?}"
            );
        }

        let calls = Cell::new(0);
        for_each_ui_window(
            ["main"],
            true,
            &Log::default(),
            |_| false,
            |skipped| {
                assert!(skipped.is_empty());
                calls.set(calls.get() + 1);
            },
            |_| true,
        );
        assert_eq!(
            calls.get(),
            1,
            "the hook is called once even when nothing was skipped"
        );
    }

    // Show — among skipped prewarmed windows only one that left the pool meanwhile (`Adopted`) is shown with the same show, and since it precedes the ordered windows main stays last. A handed-over window (`Rehold`) · a not-handed-over one (`Untouched`) are not shown.
    #[test]
    fn showing_reveals_only_the_spares_that_left_the_pool_before_the_ordered_windows() {
        let log = Log::default();
        show_ui_windows(
            AskedBy::Tray,
            [
                "main",
                "slot-popup-1",
                "slot-popup-2",
                "slot-popup-3",
                "slot-popup-4",
            ],
            &log,
            |label| label != "slot-popup-1",
            |label| {
                log.0.borrow_mut().push(format!("pool:{label}"));
                match label {
                    "slot-popup-2" => TrayShow::Rehold,
                    "slot-popup-3" => TrayShow::Adopted,
                    _ => TrayShow::Untouched,
                }
            },
            |label| {
                log.0.borrow_mut().push(format!("os:{label}"));
                true
            },
        );
        assert_eq!(
            log.0.into_inner(),
            [
                "pool:slot-popup-2",
                "pool:slot-popup-3",
                "usage:slot-popup-3:true",
                "os:slot-popup-3",
                "pool:slot-popup-4",
                "usage:slot-popup-1:true",
                "os:slot-popup-1",
                "usage:main:true",
                "os:main",
            ]
        );
    }

    // ── Show without stealing focus (TRD S26-window-chrome §6-2 · §10-1) ──

    /// Stand-in for the OS side of hidden windows — `held` = windows waiting for first paint, `ours` = our process holds the foreground. Blows up if a state-command operation arrives (show-all does not call it).
    #[derive(Default)]
    struct Ops {
        held: Vec<&'static str>,
        ours: bool,
        calls: RefCell<Vec<String>>,
    }

    impl Ops {
        fn note(&self, call: &str, label: &str) {
            self.calls.borrow_mut().push(format!("{call}:{label}"));
        }
    }

    impl WindowOps for Ops {
        fn read(&self, label: &str) -> Option<crate::layout::window_ctl::OsWindowState> {
            Some(crate::layout::window_ctl::OsWindowState {
                awaiting_first_paint: self.held.iter().any(|held| *held == label),
                ..Default::default()
            })
        }
        fn minimize(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn maximize(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn unmaximize(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn enter_full_screen(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn leave_full_screen(&self, _: &str, _: bool) -> Result<(), String> {
            unreachable!()
        }
        fn defer_maximized(&self, _: &str, _: bool) {
            unreachable!()
        }
        fn drop_deferred(&self, _: &str) {
            unreachable!()
        }
        fn raise_without_activation(&self, label: &str) {
            self.note("top", label);
        }
        fn show(&self, label: &str) -> Result<(), String> {
            self.note("show", label);
            Ok(())
        }
        fn unminimize(&self, label: &str) -> Result<(), String> {
            self.note("unminimize", label);
            Ok(())
        }
        fn apply_deferred(&self, label: &str) {
            self.note("apply", label);
        }
        fn foreground_is_ours(&self) -> bool {
            self.ours
        }
        fn set_focus(&self, label: &str) {
            self.note("focus", label);
        }
        fn show_all_no_steal(&self) {
            unreachable!()
        }
    }

    // Show in the click branch's window order (pool-leavers first · main last) but skipping windows waiting for first paint, giving focus only to main when the foreground is ours — with another app in front, to no window.
    #[test]
    fn no_steal_skips_waiting_windows_and_focuses_only_main_when_the_foreground_is_ours() {
        for ours in [true, false] {
            let log = Log::default();
            let ops = Ops {
                held: vec!["slot-popup-1"],
                ours,
                ..Ops::default()
            };
            show_ui_windows_no_steal(
                AskedBy::Command,
                ["main", "slot-popup-1", "slot-popup-2", "slot-popup-3"],
                &log,
                |label| label == "slot-popup-3",
                |_| TrayShow::Adopted,
                &ops,
            );
            let mut want: Vec<String> = ["slot-popup-3", "slot-popup-2", "main"]
                .iter()
                .flat_map(|label| {
                    ["top", "show", "apply"]
                        .iter()
                        .map(move |call| format!("{call}:{label}"))
                })
                .collect();
            if ours {
                want.push("focus:main".to_string());
            }
            assert_eq!(ops.calls.into_inner(), want, "ours={ours}");
            assert_eq!(
                log.0.into_inner(),
                [
                    "usage:slot-popup-3:true",
                    "usage:slot-popup-1:true",
                    "usage:slot-popup-2:true",
                    "usage:main:true",
                ],
                "ours={ours} — the waiting window is shown soon too"
            );
        }
    }

    // Hide — the raise of prewarmed windows skipped by the predicate is also withdrawn after the order. The withdrawal is all popout labels and does not ask the predicate again.
    #[test]
    fn hiding_cancels_the_hold_of_every_popup_label_after_the_ordered_windows() {
        let log = Log::default();
        hide_ui_windows(
            AskedBy::Person,
            &WINDOWS,
            &log,
            |label| {
                log.0.borrow_mut().push(format!("spare:{label}"));
                label == "slot-popup-2"
            },
            |label| {
                log.0.borrow_mut().push(format!("os:{label}"));
                true
            },
            |label| log.0.borrow_mut().push(format!("cancel:{label}")),
        );
        assert_eq!(
            log.0.into_inner(),
            [
                "spare:slot-popup-2",
                "spare:slot-popup-1",
                "os:slot-popup-1",
                "usage:slot-popup-1:false",
                "os:main",
                "usage:main:false",
                "cancel:slot-popup-2",
                "cancel:slot-popup-1",
            ]
        );
    }

    // One line per show or hide of all windows, however many windows it handled — with who asked and how many windows it changed.
    #[test]
    fn a_show_and_a_hide_of_all_windows_log_one_info_line_each_with_who_asked() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        capture(lines.clone(), || {
            show_ui_windows(
                AskedBy::Tray,
                WINDOWS,
                &NoUsageVisibility,
                |_| false,
                |_| TrayShow::Untouched,
                |_| true,
            );
            hide_ui_windows(
                AskedBy::Command,
                &WINDOWS,
                &NoUsageVisibility,
                |_| false,
                |label| label != "slot-popup-2",
                |_| {},
            );
        });
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        for (line, says) in lines.iter().zip([
            ["message=show all windows done", "asked_by=Tray", "shown=3"],
            [
                "message=hide all windows done",
                "asked_by=Command",
                "hidden=2",
            ],
        ]) {
            assert!(line.starts_with("level=INFO "), "{line}");
            for part in says {
                assert!(line.contains(part), "{part}: {line}");
            }
        }
    }

    // ADR-0456: a hide at the tray and a hide elsewhere by a person may show the first-hide notice; a command's never does.
    #[test]
    fn only_a_commands_hide_is_not_a_persons() {
        assert_eq!(AskedBy::Tray.hide_origin(), HideOrigin::User);
        for origin in [HideOrigin::User, HideOrigin::Command] {
            assert_eq!(AskedBy::from(origin).hide_origin(), origin);
        }
    }

    /// The `.rs` files under `dir`, as paths relative to it with `/` separators.
    fn rust_sources(
        dir: &std::path::Path,
        base: &std::path::Path,
        out: &mut Vec<(String, String)>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_sources(&path, base, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }

    // ADR-0456: the first-hide notice counts only a window that was on screen — its visibility is read before the hide (which makes
    //   every window hidden), and an already-hidden window's `Ok` hide does not count.
    #[test]
    fn only_a_window_on_screen_that_was_hidden_counts_for_the_first_hide_notice() {
        let hide_from = |shown: bool| {
            let visible = Cell::new(shown);
            hide_window(
                MAIN_WINDOW_LABEL,
                true,
                || Ok::<_, String>(visible.get()),
                || {
                    visible.set(false);
                    Ok(())
                },
            )
        };
        assert_eq!(
            hide_from(true),
            Ok(true),
            "visibility is read before the hide"
        );
        assert_eq!(
            hide_from(false),
            Ok(false),
            "already hidden: the hide changed nothing"
        );
        assert_eq!(
            hide_window(
                MAIN_WINDOW_LABEL,
                true,
                || Ok::<_, String>(true),
                || Err("refused".to_owned())
            ),
            Err("refused".to_owned()),
            "a failed hide is the hide's error"
        );
        assert_eq!(
            hide_window(
                MAIN_WINDOW_LABEL,
                true,
                || Err("gone".to_owned()),
                || Ok(())
            ),
            Ok(false),
            "an unreadable visibility counts as not shown"
        );
    }

    // A command's hide never reads the window's visibility — its answer would be unused.
    #[test]
    fn a_command_hide_skips_the_visibility_query() {
        let hidden = Cell::new(false);
        let answer = hide_window(
            MAIN_WINDOW_LABEL,
            false,
            || -> Result<bool, String> { panic!("visibility queried for a command's hide") },
            || {
                hidden.set(true);
                Ok(())
            },
        );
        assert_eq!(answer, Ok(false));
        assert!(hidden.get(), "the window is still hidden");
    }

    #[test]
    fn a_shown_windows_note_reports_whether_it_changed_the_record() {
        // ADR-0460 decision 6: only a change of main re-renders the tray.
        let record = ShownWindows::default();
        assert!(record.note(MAIN_WINDOW_LABEL, true));
        assert!(!record.note(MAIN_WINDOW_LABEL, true), "already shown");
        assert!(record.contains(MAIN_WINDOW_LABEL));
        assert!(record.note(MAIN_WINDOW_LABEL, false));
        assert!(!record.note(MAIN_WINDOW_LABEL, false), "already hidden");
        assert!(!record.contains(MAIN_WINDOW_LABEL));
    }

    // ADR-0444 decision 7: only an OS show or hide that returned `Ok` (and a window's destruction) feeds `ShownWindows` — never the
    //   usage-interest marking, which a UI build sets before first paint. Pins every feed call in the shell's sources and the OS call
    //   right above it, so a new feed (say, from `UsageVisibility::set_visible`) fails here until it is checked against that rule.
    #[test]
    fn only_completed_os_shows_and_hides_feed_the_shown_windows() {
        let needle = concat!("note_", "shown(");
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut sources = Vec::new();
        rust_sources(&src, &src, &mut sources);
        let mut feeds: Vec<(String, usize)> = Vec::new();
        for (file, text) in &sources {
            let lines: Vec<&str> = text.lines().collect();
            let mut count = 0;
            for (i, line) in lines.iter().enumerate() {
                if !line.contains(needle) || line.contains(concat!("fn note_", "shown(")) {
                    continue;
                }
                count += 1;
                let above = &lines[i.saturating_sub(4)..=i];
                assert!(
                    above.iter().any(|l| {
                        ["show()", "hide()", "show_maximized(", "WindowEvent::Destroyed"]
                            .iter()
                            .any(|os| l.contains(os))
                    }),
                    "{file}:{} feeds ShownWindows with no OS show, hide or destruction right above it",
                    i + 1
                );
            }
            if count > 0 {
                feeds.push((file.clone(), count));
            }
        }
        feeds.sort();
        let expected = [
            ("pc/run.rs", 1),
            ("pc/windows/first_paint.rs", 1),
            ("pc/windows/placement.rs", 3),
            ("pc/windows/ui_windows.rs", 2),
            ("pc/windows/window_ctl.rs", 1),
        ]
        .map(|(file, count)| (file.to_owned(), count));
        assert_eq!(feeds, expected);
    }

    // ── Target windows for show·hide ──
    #[test]
    fn ui_windows_puts_popouts_first_and_main_last() {
        let labels = ["main", "slot-popup-1", "slot-popup-2"];
        assert_eq!(ui_windows(labels), ["slot-popup-1", "slot-popup-2", "main"]);
    }

    // ADR-0591
    #[test]
    fn ui_windows_puts_light_windows_before_the_windows_that_own_them() {
        let labels = [
            "light-0a1b2c3d-10",
            "main",
            "slot-popup-1",
            "light-0a1b2c3d-2",
        ];
        assert_eq!(
            ui_windows(labels),
            [
                "light-0a1b2c3d-2",
                "light-0a1b2c3d-10",
                "slot-popup-1",
                "main"
            ],
        );
    }

    #[test]
    fn a_light_window_is_shown_and_hidden_and_never_told_to_the_usage_interest() {
        for visible in [true, false] {
            let log = Log::default();
            for_each_ui_window(
                ["main", "light-0a1b2c3d-1"],
                visible,
                &log,
                |_| false,
                |_| {},
                |label| {
                    log.0.borrow_mut().push(format!("os:{label}"));
                    true
                },
            );
            let log = log.0.into_inner();
            assert_eq!(log[0], "os:light-0a1b2c3d-1", "visible={visible}");
            assert!(
                log.iter().all(|line| !line.starts_with("usage:light")),
                "visible={visible}: {log:?}"
            );
            assert!(log.contains(&"os:main".to_owned()));
        }
    }

    #[test]
    fn ui_windows_keeps_main_last_wherever_it_arrives() {
        let labels = ["slot-popup-1", "main", "slot-popup-2"];
        assert_eq!(
            ui_windows(labels).last(),
            Some(&"main"),
            "if main is not last, a pop-out spread after it takes the focus",
        );
    }

    #[test]
    fn ui_windows_excludes_unknown_windows() {
        let labels = ["main", "slot-popup-7", "devtools", "Main"];
        assert_eq!(ui_windows(labels), ["slot-popup-7", "main"]);
    }

    #[test]
    fn ui_windows_without_main_returns_popouts_only() {
        let labels = ["devtools", "slot-popup-3"];
        assert_eq!(ui_windows(labels), ["slot-popup-3"]);
    }

    #[test]
    fn ui_windows_orders_popouts_by_number_not_by_arrival() {
        let labels = ["slot-popup-10", "main", "slot-popup-2", "slot-popup-1"];
        assert_eq!(
            ui_windows(labels),
            ["slot-popup-1", "slot-popup-2", "slot-popup-10", "main"],
        );
    }

    // An issued label carries a run marker — the order is decided by the sequence number after it (even if the marker is only digits).
    #[test]
    fn ui_windows_orders_issued_popouts_by_their_trailing_number() {
        use crate::layout::labels::popup_label;
        let (ten, two) = (popup_label(10), popup_label(2));
        let labels = [ten.as_str(), "main", two.as_str()];
        assert_eq!(ui_windows(labels), [two.as_str(), ten.as_str(), "main"]);
        let digits = ["slot-popup-12345678-10", "slot-popup-12345678-9"];
        assert_eq!(
            ui_windows(digits),
            ["slot-popup-12345678-9", "slot-popup-12345678-10"],
        );
    }

    #[test]
    fn ui_windows_order_does_not_depend_on_arrival_order() {
        let a = ["slot-popup-3", "slot-popup-1", "slot-popup-2", "main"];
        let b = ["main", "slot-popup-2", "slot-popup-3", "slot-popup-1"];
        assert_eq!(ui_windows(a), ui_windows(b));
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
            ui_windows(labels),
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
        assert_eq!(ui_windows(a), ["slot-popup-007", "slot-popup-7"]);
        assert_eq!(ui_windows(b), ["slot-popup-007", "slot-popup-7"]);
    }

    #[test]
    fn ui_windows_main_only_and_empty() {
        assert_eq!(ui_windows(["main"]), ["main"]);
        assert!(ui_windows([]).is_empty());
        assert!(ui_windows(["devtools"]).is_empty());
    }
}
