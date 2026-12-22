//! Tray actions — side-effect functions the tray handler and the Tauri command share (impure: Tauri/discovery).
//!
// hangul-ok-begin
//! ## Why this module is separate (CLAUDE.md 「LLM-우선 제어」)
// hangul-ok-end
//! The native tray popup is not a WebView DOM, so cdp cannot click it; a tray menu click and an LLM/cdp invoke therefore call the same internal function (here). Both the tray handler (mod.rs `on_menu_event`) and the command (commands/tray.rs) call only these functions — no duplicated behavior logic. Separate from core.rs (pure decisions): this one touches real windows/icons/the daemon.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::ProcessIdentity;

use tauri::{AppHandle, Emitter, Manager};

use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use super::core::{self, IconState};
use super::TrayIcons;
use crate::commands::popout::is_popup_label;
use crate::commands::spare::is_spare_window;
use crate::commands::window_ctl::TauriOps;
use crate::daemon_client::op::{OpState, StartFound, StopEnd};
use crate::daemon_client::shutdown::{StopOrigin, StopOutcome, StopPlan};
use crate::daemon_client::DaemonClient;
use crate::layout::window_ctl::{self, Activation, HideOrigin, WindowOps};
use crate::layout::{LayoutState, MAIN_WINDOW_LABEL};
use crate::settings::{toggle_and_notify, SettingsService, DAEMON_START_ON_LAUNCH};
use crate::sign_in::SignIn;
use crate::spare::pool::TrayShow;
use crate::spare::SpareState;
use crate::theme::EffectiveThemes;
use crate::ui_host::{self, RequestFound, UiHost, UiRequest};
use crate::ui_text;

pub const TRAY_ID: &str = "engram-main-tray";

// Single-owner state of the daemon liveness push (ADR-0028 single channel). Every source (observer probe · the refresh after a start · a start search's found daemon · a stop flight's end) enters through [`publish_daemon_liveness`] or a [`WatchStep::Alive`] / [`WatchStep::Down`] and is compared with the last observation → tray + emit only when alive/down changes.
// Liveness is shared manage state (M-1): were the observer (periodic probe) and a stop's "the daemon is gone" not to share it, the observer could probe alive=true while the daemon is still dying and turn the just-set gray icon back to color (S13 race). A stop end therefore suppresses alive observations of the stopped daemon for a while.
// Each observation keeps the daemon's identity (ADR-0444): a stop end for daemon X is ignored while the tray shows another live daemon Y, and suppresses only X — a start of daemon B while A's stop finishes cannot leave the tray showing "down" while B runs.
// One leaf lock — no `set_icon` / emit under it (ADR-0006).
#[derive(Default)]
pub struct LivenessState(Mutex<Liveness>);

impl LivenessState {
    /// The liveness the tray shows now — `None` = not probed yet.
    pub(crate) fn alive(&self) -> Option<bool> {
        sync::lock(&self.0).last.map(|seen| seen.alive)
    }

    /// The liveness now and the sequence of the last start find applied to it (0 = none), read together.
    pub(crate) fn alive_and_applied_find(&self) -> (Option<bool>, u64) {
        let liveness = sync::lock(&self.0);
        (liveness.last.map(|seen| seen.alive), liveness.applied_find)
    }
}

#[derive(Default)]
struct Liveness {
    last: Option<Observation>,
    /// After a stop end: alive observations of this daemon are ignored until the instant.
    suppress: Option<(ProcessIdentity, Instant)>,
    /// The sequence of the last start find applied ([`Liveness::found`]) — a render compares it with the op watch's
    ///   (`core::shown_alive`).
    applied_find: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Observation {
    alive: bool,
    /// The daemon `daemon.json` named (`None` = no readable record).
    daemon: Option<ProcessIdentity>,
    /// When its fact was read — a probe's read start, a find's publish, a stop end's apply.
    at: Instant,
}

impl Liveness {
    /// An observation read at `read_at` — the new liveness to show when it changed. One read before the observation shown is
    ///   dropped (the shown one is newer). An alive observation of the suppressed daemon inside its window is ignored; one of any
    ///   other daemon passes and ends the suppression.
    // ADR-0444: a probe that read `daemon.json` before a start's find, or before another daemon's newer record, applied after it
    //   would show an enabled 「Start」 for a running daemon, or replace the identity a later stop end must match — until the next
    //   probe. Stop ends are not ordered this way ([`Self::stopped`]).
    // ADR-0444 accepted limits: equal instants count as in order; a find is stamped when published, after its search read the
    //   record; with no op-watch thread no find or stop end reaches the tray — each heals at the next probe.
    fn observe(
        &mut self,
        alive: bool,
        daemon: Option<ProcessIdentity>,
        read_at: Instant,
    ) -> Option<bool> {
        // No log here: this runs under the liveness lock, which is a leaf (the file logger takes its own mutex).
        if self.last.is_some_and(|shown| read_at < shown.at) {
            return None;
        }
        if alive {
            if let Some((stopped, until)) = self.suppress {
                if read_at < until && daemon == Some(stopped) {
                    return None;
                }
                self.suppress = None;
            }
        }
        self.record(Observation {
            alive,
            daemon,
            at: read_at,
        })
    }

    /// A start found its daemon — an alive observation of it read when the find was published ([`Self::observe`]: dropped when the
    ///   shown observation is newer, ignored when the daemon is suppressed); the find counts as applied either way.
    fn found(&mut self, found: StartFound) -> Option<bool> {
        self.applied_find = self.applied_find.max(found.seq);
        self.observe(true, Some(found.daemon), found.at)
    }

    /// A stop flight ended at `at` (when its end was published) with `stopped` gone — ignored while the last observation is another
    ///   live daemon (it is about a daemon the tray does not show); otherwise down, with alive observations of `stopped` suppressed
    ///   for [`STOP_GRACE`].
    fn stopped(&mut self, stopped: ProcessIdentity, at: Instant) -> Option<bool> {
        if let Some(Observation {
            alive: true,
            daemon: Some(shown),
            ..
        }) = self.last
        {
            if shown != stopped {
                return None;
            }
        }
        self.suppress = Some((stopped, at + STOP_GRACE));
        self.record(Observation {
            alive: false,
            daemon: Some(stopped),
            at,
        })
    }

    // The shown instant never goes back — a stop end (not ordered) can carry an older one than the observation it replaces.
    fn record(&mut self, seen: Observation) -> Option<bool> {
        let changed = self.last.map(|last| last.alive) != Some(seen.alive);
        let at = self.last.map_or(seen.at, |last| last.at.max(seen.at));
        self.last = Some(Observation { at, ..seen });
        changed.then_some(seen.alive)
    }
}

// Death-window suppression right after a stop end: the margin until the daemon closes the connection and exits, equal to discovery's stop polling timeout (5 s), so a false alive probe of that daemon inside it is ignored.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// The UI windows a completed show left on screen — a label enters when its OS show returned `Ok` and leaves when its hide did, or
///   when the window is destroyed. Fed by every show path (the first-paint reveal, the tray click show, the no-steal show) and every
///   hide path; read by the tray Start failure's routing ([`report_start_failure`]) and the tray's window item ([`main_shown`]). One
///   leaf lock.
// ADR-0444 decision 7: from completed shows and hides, not the usage-interest marks — a UI build marks its windows visible before
//   their first paint, so a failure then would go to a band nobody can see.
#[derive(Default)]
pub struct ShownWindows(Mutex<HashSet<String>>);

impl ShownWindows {
    /// Records a completed show or hide — `true` when it changed the record.
    fn note(&self, label: &str, shown: bool) -> bool {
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

    fn any(&self) -> bool {
        !sync::lock(&self.0).is_empty()
    }
}

/// A completed show (`true`) or hide (`false`) of `label` — call it after the OS call returned `Ok`. A change of main re-renders the
///   tray menu (posted; inline on the main thread), whose window item follows it.
// ADR-0460 decision 6
pub(crate) fn note_shown(app: &AppHandle, label: &str, shown: bool) {
    if let Some(windows) = app.try_state::<ShownWindows>() {
        if windows.note(label, shown) && label == MAIN_WINDOW_LABEL {
            super::post_render(app);
        }
    }
}

/// Whether main is on screen by the record of completed shows ([`ShownWindows`]) — the tray window item's Shown / Hidden.
// ADR-0450 decision 4: not an OS read.
pub(crate) fn main_shown(app: &AppHandle) -> bool {
    app.try_state::<ShownWindows>()
        .is_some_and(|windows| windows.contains(MAIN_WINDOW_LABEL))
}

// Bring back all of main and the popout windows — hidden windows shown, minimized ones unminimized. `main` stays in the name because the same-named command is the LLM control surface; renaming changes the surface. Two branches (TRD S26-window-chrome §6-2; see the `Activation` docs):
// - Click (`TrayClick`): windows already up are also raised above other apps, focus goes last to main so main is on top and the popouts right below. A window waiting for first paint has that wait withdrawn and is shown (a person pressed it — §2-4 invariant 5).
// - Not stealing focus (`NoSteal`): [`show_main_ui_no_steal`]. Call it only from the main thread — it makes a raw Win32 raise (`SetWindowPos` in `raise_without_activation`); bus · invoke come in as main-thread work of `commands::window_ctl::TauriWindowControl`.
// A failure on one window (e.g. a popout closed after the list was taken) must not stop the rest and main — no `?`. Prewarm pool windows are shown in neither branch; only one that left the pool by adoption in the meantime is shown like a normal window ([`show_ui_windows`]).
// Both branches and [`hide_main_ui`] ask `ui_host::gate` first: with no UI a show starts the UI build (its windows show at first paint, like a launch); during the build show and hide act on the windows that exist; while Close windows unloads a show is remembered for the rebuild and a hide does nothing; in `Failed` only a person's show answers, with the restart box.
// Returns what `ui_host::gate_seen` found — the show ran only when that was `Building` or `Built`.
// ADR-0229 · ADR-0299 · ADR-0302 · ADR-0443
pub(crate) fn show_main_ui(app: &AppHandle, how: Activation) -> RequestFound {
    match how {
        Activation::TrayClick => show_main_ui_on_click(app),
        Activation::NoSteal => show_main_ui_no_steal(app, &TauriOps::new(app)),
    }
}

// The per-window order show()→unminimize()→apply the desire→set_focus() is load-bearing:
// - show → unminimize → set_focus (Windows focus-stealing): any other order may yield only a taskbar flash from hidden/minimized, with the window not actually up (TRD §4).
// - Applying the desire comes after unminimize — before it, a minimized window loses its original-size desire (`apply_deferred_maximize` header · TRD S26-window-chrome §6-2).
// The between-window order (main last) is load-bearing too: all four activate the window (tao 0.35 Windows = `SW_SHOW` · `SW_RESTORE` · `SW_MAXIMIZE`/`SW_RESTORE` of applying the desire · `SetForegroundWindow`), so anything done after main takes the focus from it. Order: [`core::ui_windows`].
// ADR-0229 · ADR-0299
fn show_main_ui_on_click(app: &AppHandle) -> RequestFound {
    let (found, run) = ui_host::gate_seen(app, UiRequest::Show(Activation::TrayClick));
    if !run {
        return found;
    }
    let windows = app.webview_windows();
    let show = |label: &str| {
        let Some(w) = windows.get(label) else {
            return false;
        };
        // If the window was waiting for first paint, withdraw that raise — this show ends the wait (same path as hide); left, a later notification · time limit would show the already-shown window again outside this order (`crate::first_paint`).
        crate::first_paint::cancel_hold(app, label);
        if w.show().is_ok() {
            note_shown(app, label, true);
        }
        let _ = w.unminimize();
        crate::state::placement::apply_deferred_maximize(&w.as_ref().window());
        let _ = w.set_focus();
        true
    };
    with_usage_visibility(app, |usage| {
        show_ui_windows(
            windows.keys().map(String::as_str),
            usage,
            |label| is_spare_window(app, label),
            |label| tray_show(app, label),
            show,
        );
    });
    found
}

/// Show all windows without stealing focus (`Activation::NoSteal` — TRD S26-window-chrome §6-2): the click branch's window order (skip prewarmed windows · pool-leavers first · main last), `window_ctl::show_one_no_steal` per window — windows waiting for first paint are skipped (§2-4 invariant 5; their first-paint gate shows them), others are raised without activation, shown, unminimized, with the recorded maximize desire applied. Focus goes only to main, and only when our process already holds the foreground.
/// Call from the main thread: `ops` makes a raw Win32 raise, and the per-window wait decision · show must not interleave with the first-paint show (§5-2). Bus · invoke call it as main-thread work of `commands::window_ctl::TauriWindowControl`.
/// The `ui_host::gate` is asked here, not in the callers, so `window.raise`'s `ShowAllThenRaise` follows it too (in `Failed` it skips the dead main).
// ADR-0299 · ADR-0443
pub(crate) fn show_main_ui_no_steal(app: &AppHandle, ops: &dyn WindowOps) -> RequestFound {
    let (found, run) = ui_host::gate_seen(app, UiRequest::Show(Activation::NoSteal));
    if !run {
        return found;
    }
    let windows = app.webview_windows();
    with_usage_visibility(app, |usage| {
        show_ui_windows_no_steal(
            windows.keys().map(String::as_str),
            usage,
            |label| is_spare_window(app, label),
            |label| tray_show(app, label),
            ops,
        );
    });
    found
}

fn show_ui_windows_no_steal<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    tray_show: impl Fn(&str) -> TrayShow,
    ops: &dyn WindowOps,
) {
    show_ui_windows(labels, usage, spare, tray_show, |label| {
        window_ctl::show_one_no_steal(ops, label, label == MAIN_WINDOW_LABEL)
    });
}

fn tray_show(app: &AppHandle, label: &str) -> TrayShow {
    app.try_state::<Arc<SpareState>>()
        .map_or(TrayShow::Untouched, |spare| spare.on_tray_show(label))
}

// The order of the tray show — run [`for_each_ui_window`] as a show, and for each label the prewarm predicate skipped (`spare`) ask the pool (`tray_show` — production = `SpareState::on_tray_show`). Only a window that left the pool by adoption after the predicate decision (`Adopted`) is shown with the same `show`; a handed-over window (`Rehold` — the pool re-applies the raise so adoption ③ shows it) and a not-handed-over prewarmed window (`Untouched`) are not shown — that would reveal a frame with no content.
// `Adopted` is shown before the windows whose order was decided — after them its focus would steal main's last focus. `tray_show` must return after releasing the pool lock: right after, usage interest takes the layout lock (order layout → pool) and calls the window (no window call while holding the pool lock — `SpareState`).
// (TRD S21-slot-docking §3-9 「staying hidden」)
// ADR-0299
fn show_ui_windows<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    tray_show: impl Fn(&str) -> TrayShow,
    show: impl Fn(&'a str) -> bool,
) {
    for_each_ui_window(
        labels,
        true,
        usage,
        spare,
        |skipped| {
            for &label in skipped {
                if tray_show(label) == TrayShow::Adopted {
                    usage.set_visible(label, true);
                    show(label);
                }
            }
        },
        &show,
    );
}

// Hide all of main and the popout windows (not destruction — the WebView stays resident and [`show_main_ui`] brings it back). Main's X comes here too. Targets equal [`show_main_ui`]'s — a hidden window show cannot bring back could never be recovered. With no UI or a failed one it does nothing (`ui_host::gate`); during the build it hides the windows that exist then, but a popout built later and a window created but not yet held for first paint (its hold is armed after the hide) are revealed at first paint, and that reveal marks the window visible in usage interest again (`first_paint`), overtaking the hide (known limit, ADR-0443 decision 5).
// `origin` = who started it: a person's hide that hid at least one window may show the first-hide notice once (`super::notices`).
// ADR-0229 · ADR-0299 · ADR-0443 · ADR-0456
pub fn hide_main_ui(app: &AppHandle, origin: HideOrigin) {
    if !ui_host::gate(app, UiRequest::Hide) {
        return;
    }
    let windows = app.webview_windows();
    let labels: Vec<&str> = windows.keys().map(String::as_str).collect();
    let mut hid_any = false;
    with_usage_visibility(app, |usage| {
        hide_ui_windows(
            &labels,
            usage,
            |label| is_spare_window(app, label),
            |label| {
                let Some(w) = windows.get(label) else {
                    return false;
                };
                // If the window was waiting for first paint, withdraw that raise — a notification · time limit after hiding would show it again (`crate::first_paint`). Withdrawn even if hiding fails: it was asked to hide.
                crate::first_paint::cancel_hold(app, label);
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
                            label,
                            "[tray] failed to hide the window — not removing it from usage interest: {e}"
                        );
                        false
                    }
                }
            },
            |label| crate::first_paint::cancel_hold(app, label),
        );
    });
    if let Some(notices) = app.try_state::<super::notices::Notices>() {
        if super::notices::take_first_hide_notice(origin, hid_any, notices.inner()) {
            super::notices::show_tray_hide_notice(app);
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
                label,
                "[tray] is_visible failed; hide counted as not shown: {e}"
            );
            false
        });
    hide()?;
    Ok(was_shown)
}

// The order of the tray hide — after running [`for_each_ui_window`] as a hide, withdraw the raise of all popout labels regardless of the prewarm predicate (`cancel_hold` — no-op for a label with no raise): that order never calls `hide` on predicate-skipped windows (a handed-over prewarmed window included), so a raise set at hand-over would make adoption ③ show that window over the hidden UI.
// Do not ask the pool again to pick out the skipped ones — it races with adoption ① ([`for_each_ui_window`]). Placed after the order, so the raise of a window handed over while it ran is withdrawn too (TRD S21-slot-docking §3-9 「staying hidden」).
// ADR-0299
fn hide_ui_windows<'a>(
    labels: &[&'a str],
    usage: &dyn UsageVisibility,
    spare: impl Fn(&str) -> bool,
    hide: impl FnMut(&'a str) -> bool,
    mut cancel_hold: impl FnMut(&'a str),
) {
    for_each_ui_window(labels.iter().copied(), false, usage, spare, |_| {}, hide);
    for &label in labels.iter().filter(|label| is_popup_label(label)) {
        cancel_hold(label);
    }
}

/// Tells usage interest when tray show·hide changes one window's visibility (ADR-0012 seam — production = [`LayoutUsageVisibility`], test = recording type). A hidden window's usage slot drops out of interest (TRD S21 usage-limit-slot §1-7 「hidden」).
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
                label,
                visible,
                "[tray] layout lock poisoned — skipping usage interest recount"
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

// For each window the tray will handle ([`core::ui_windows`] order): handle the OS window (`os` — `true` = applied) and tell usage interest the visibility. A `spare` window (spare pool — TRD S21-slot-docking §3-9) is not handled — it waits hidden, so the show reveals it. Skipped labels go to `skipped` exactly once, after filtering and before the first `os` call (even if nothing was skipped). `spare` is asked once per popout label and that decision passed to `skipped` — a caller asking the pool again races with adoption ① and a label could be handled by neither side.
// Order differs by direction — toward the side safe if wrong: show = interest first, OS after (a failed show costs only a lookup for an invisible window); hide = OS first, only hidden windows removed from interest (a failed hide removed from interest would stall a visible window's value).
// `os` is called outside the lock: the production implementation's ViewManager lock is taken and released within a single `set_visible`. This function also runs off the main thread (`state::placement::TauriRestoreWindows::set_shown`), and OS calls inside that lock risk the same deadlock as the window-host port (`WindowHost` doc of `layout::apply`).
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
    for label in core::ui_windows(rest, is_popup_label) {
        if visible {
            usage.set_visible(label, true);
            os(label);
        } else if os(label) {
            usage.set_visible(label, false);
        }
    }
}

// Quit the whole app — write the preset drafts (a failed write or a save in flight holds the quit here, ADR-0338 decision 10 — `commands::preset_drafts::quit_held_by_drafts`), set the UI exiting flag, end the daemon this app started, then exit whatever the outcome (ADR-0026 · ADR-0445): close the launch admission, wait for a launch call in flight (no cutoff), end a spawned daemon that has not published, then stop the published one on the one stop path's `Exit` plan — at most 4 s on this thread, with the identity-checked kill at its bound on Windows (unix never kills; a daemon that does not stop outlives the app there — ADR-0024). The stop runs on the daemon client's runtime, the only runtime the shell owns — with no client (setup failed to build it) there is nothing to end, only the exit (R10).
pub fn quit_app(app: &AppHandle) {
    let ui = app.try_state::<Arc<UiHost>>();
    let client = app.try_state::<Arc<DaemonClient>>();
    let quit = quit_in_order(
        || crate::commands::preset_drafts::quit_held_by_drafts(app),
        crate::tray::quit::hold,
        || {
            if let Some(ui) = &ui {
                ui.mark_exiting();
            }
        },
        client
            .as_ref()
            .map(|client| client.inner() as &dyn TrayDaemonClient),
    );
    if quit.is_ok() {
        app.exit(0);
    }
}

/// [`quit_in_order`] stopped at the drafts: nothing else was done.
#[derive(Debug, PartialEq, Eq)]
struct DraftsHeld;

// The order of [`quit_app`] before its exit: the final draft writes (a failure or a save in flight holds the quit — nothing after them runs), the exiting flag, then the spawned, unpublished daemon, then the daemon stop.
// ADR-0443 decision 9: a relaunch's `WM_COPYDATA` (a cross-process sent message) and a queued tray click are dispatched before tao's posted `RequestExit` that `app.exit(0)` sends — a flag set only at `ExitRequested` would let them start a UI build during quit.
// ADR-0338 decision 10: the drafts are written before the daemon is stopped — the close question's [Save] needs the daemon.
// A held quit keeps further Quit clicks ignored (`hold_clicks`) until the person answers it or cancels.
fn quit_in_order(
    drafts_held: impl FnOnce() -> bool,
    hold_clicks: impl FnOnce(),
    mark_exiting: impl FnOnce(),
    client: Option<&dyn TrayDaemonClient>,
) -> Result<Option<StopOutcome>, DraftsHeld> {
    if drafts_held() {
        hold_clicks();
        return Err(DraftsHeld);
    }
    mark_exiting();
    Ok(stop_before_exit(client))
}

/// What the tray's daemon on / off and quit ask of the daemon client — a seam so their order is tested without a runtime or a daemon (ADR-0012); the real one is the `Arc<DaemonClient>` impl, each call blocking or firing as the [`DaemonClient`] method it names.
pub(crate) trait TrayDaemonClient {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome;
    fn attach_in_background(&self);
    /// Quit's half before its stop — [`DaemonClient::end_unpublished_for_quit`].
    fn end_unpublished(&self);
}

impl TrayDaemonClient for Arc<DaemonClient> {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
        self.stop_daemon_blocking(plan, origin)
    }

    fn attach_in_background(&self) {
        self.ensure_in_background();
    }

    fn end_unpublished(&self) {
        self.end_unpublished_for_quit();
    }
}

// The daemon half of [`quit_app`] — `None` = no client, nothing stopped (R10).
// ADR-0445 decision 4: the admission closes and a spawned, unpublished daemon is ended before the stop reads `daemon.json` — a start
//   spawning after that read would outlive the app.
fn stop_before_exit(client: Option<&dyn TrayDaemonClient>) -> Option<StopOutcome> {
    let Some(client) = client else {
        tracing::warn!("[tray] quit_app: no daemon client — exiting without stopping the daemon");
        return None;
    };
    client.end_unpublished();
    let outcome = client.stop(StopPlan::Exit, StopOrigin::AppExit);
    tracing::info!(?outcome, "[tray] quit_app: daemon stop done — exiting");
    Some(outcome)
}

// Probe daemon alive ([`probe_daemon_liveness`]) and feed the single publish entry point ([`publish_daemon_liveness`]), which does duplicate blocking (set only on change) · emit · suppression-window decision in one place (ADR-0028), so the observer and every refresh pass the same gate (LivenessState). `daemon_status` is a daemon.json + PID liveness decision (fast, non-blocking); periodic detection of external/crash death is the observer's job (`spawn_daemon_observer`) — this is for updates right after an action · initial setup.
pub fn refresh_tray_icon(app: &AppHandle) {
    probe_daemon_liveness(app, &crate::discovery::default_data_dir());
}

/// One probe of `data_dir`'s daemon into [`publish_daemon_liveness`] — the read instant is taken before `daemon_status` reads, so a
///   probe that read before a newer applied observation is dropped ([`Liveness::observe`]).
pub(crate) fn probe_daemon_liveness(app: &AppHandle, data_dir: &std::path::Path) {
    let read_at = Instant::now();
    let status = crate::discovery::daemon_status(data_dir);
    publish_daemon_liveness(app, status.alive, status.daemon(), read_at);
}

// One probe's observation (`daemon` = the daemon its record named, `read_at` = when its read began) — tray `set_icon` + `emit("daemon-status-changed")` only when alive/down changed; an alive observation of a daemon a stop end suppresses is discarded (blocks the M-1 race — [`Liveness::observe`]).
// No `set_icon`/emit while holding the lock (ADR-0006 lock order): only the change · suppression decisions run inside; after dropping it the push is posted to the main thread ([`show_liveness`]).
fn publish_daemon_liveness(
    app: &AppHandle,
    observed_alive: bool,
    daemon: Option<ProcessIdentity>,
    read_at: Instant,
) {
    let changed =
        sync::lock(&app.state::<LivenessState>().0).observe(observed_alive, daemon, read_at);
    if changed.is_some() {
        show_liveness(app);
    }
}

/// One step the daemon-op watch takes for a watch value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchStep {
    /// "A start found this daemon" ([`Liveness::found`]).
    Alive(StartFound),
    /// "This daemon is down", with when its stop end was published ([`Liveness::stopped`]).
    Down(ProcessIdentity, Instant),
    /// Probe the liveness ([`refresh_tray_icon`]).
    Probe,
    /// Render the menu.
    Render,
}

/// The daemon-op watch's reader — remembers the last stop end and the last found daemon it applied. A new one has applied none, so
///   one already in the watch when its thread starts is applied once.
pub(crate) struct OpWatch {
    applied: u64,
    applied_found: u64,
}

impl OpWatch {
    pub(crate) fn new() -> Self {
        Self {
            applied: 0,
            applied_found: 0,
        }
    }

    /// The steps for one watch value, in order: the found daemon not applied yet → [`WatchStep::Alive`], the stop end not applied
    ///   yet — `Closed` / `Killed` with an identity → [`WatchStep::Down`], any other end → [`WatchStep::Probe`], and after skipped
    ///   ends the latest, then a probe that settles what the skipped ones would have shown — then [`WatchStep::Render`] for every
    ///   value (an operation starting or ending changes the daemon item).
    // ADR-0444 decision 8: the push comes before this watch's own render of the same value, so that render reads the liveness the
    //   value produced. Another render (posted earlier, run between the start's `Idle` and this `Alive`) reads the find from the
    //   client's watch instead (`core::shown_alive`).
    // The found daemon goes before a stop end of the same value: a stop of that daemon then wins (it is the later fact, or the daemon
    //   was dying when found), and a stop of another daemon is ignored while the found one shows alive (`Liveness::stopped`).
    pub(crate) fn steps(&mut self, state: OpState) -> Vec<WatchStep> {
        let mut steps = Vec::new();
        if let Some(found) = state
            .last_found
            .filter(|found| found.seq > self.applied_found)
        {
            self.applied_found = found.seq;
            steps.push(WatchStep::Alive(found));
        }
        if let Some((end, coalesced)) = next_stop_end(self.applied, state.last_stop) {
            self.applied = end.seq;
            match (end.outcome, end.stopped) {
                (StopOutcome::Closed | StopOutcome::Killed, Some(stopped)) => {
                    steps.push(WatchStep::Down(stopped, end.at));
                    if coalesced {
                        steps.push(WatchStep::Probe);
                    }
                }
                _ => steps.push(WatchStep::Probe),
            }
        }
        steps.push(WatchStep::Render);
        steps
    }
}

pub(crate) fn run_watch_step(app: &AppHandle, step: WatchStep) {
    match step {
        WatchStep::Alive(found) => {
            let changed = sync::lock(&app.state::<LivenessState>().0).found(found);
            if changed.is_some() {
                show_liveness(app);
            }
        }
        WatchStep::Down(stopped, at) => {
            let changed = sync::lock(&app.state::<LivenessState>().0).stopped(stopped, at);
            if changed.is_some() {
                show_liveness(app);
            }
        }
        WatchStep::Probe => refresh_tray_icon(app),
        WatchStep::Render => super::post_render(app),
    }
}

/// Which stop end a watch reader applies next, given the last sequence it applied: `None` = nothing new; `Some((end, coalesced))` —
///   `coalesced` when the watch skipped ends between them (only the latest is applied, then a probe — ADR-0444).
fn next_stop_end(applied: u64, last: Option<StopEnd>) -> Option<(StopEnd, bool)> {
    let end = last.filter(|end| end.seq > applied)?;
    Some((end, end.seq > applied + 1))
}

/// The shown liveness changed — posts the icon and the emit, and the menu render (ADR-0444 decision 4: a liveness change is an item
///   change).
// ADR-0444: the posted job reads the liveness when it runs, never the value decided here — two threads (the observer, the op watch)
//   decide under the lock and post after it, so their posts can land in reverse order; reading at run time ends on the last decision.
fn show_liveness(app: &AppHandle) {
    let handle = app.clone();
    let posted = app.run_on_main_thread(move || {
        let Some(alive) = handle
            .try_state::<LivenessState>()
            .and_then(|liveness| liveness.alive())
        else {
            return;
        };
        set_tray_icon_state(&handle, core::icon_state_for(alive));
        if let Err(e) = handle.emit("daemon-status-changed", alive) {
            tracing::warn!("[tray] daemon-status-changed emit failed: {e}");
        }
        tracing::debug!(alive, "[tray] daemon liveness push");
    });
    if let Err(e) = posted {
        tracing::warn!("[tray] run_on_main_thread(liveness push) failed: {e}");
    }
    super::post_render(app);
}

// Replace the tray icon with the given [`IconState`] (no PID probe) — main thread only (the liveness push's job); both icon sets are cloned from TrayIcons state (cheap).
fn set_tray_icon_state(app: &AppHandle, state: IconState) {
    let icons = app.state::<TrayIcons>();
    let img = match state {
        IconState::Active => icons.active.clone(),
        IconState::Inactive => icons.inactive.clone(),
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Err(e) = tray.set_icon(Some(img)) {
            tracing::warn!("[tray] set_icon failed: {e}");
        }
    }
}

/// Serializes the 「Start at sign-in」 writes — the tray toggle's read and write, and invoke `set_autostart`'s write.
// ADR-0444 decision 6: without it a toggle could read, an LLM `set_autostart` write, and the toggle write the inverse of a value that
//   no longer holds.
#[derive(Default)]
pub struct AutostartLock(Mutex<()>);

/// The start-at-sign-in entry — a seam so the toggle is tested without the registry (ADR-0012).
trait AutostartEntry {
    fn is_enabled(&self) -> Result<bool, String>;
    fn set(&self, enable: bool) -> Result<(), String>;
}

/// The entry setup decided ([`SignIn`] — the per-install value, or the plugin's on other systems).
// ADR-0455: every read and write of the entry — tray render, tray toggle, invoke — goes through here; nothing calls the plugin
//   directly.
struct ManagedAutostart<'a>(&'a AppHandle);

impl ManagedAutostart<'_> {
    fn with<T>(&self, use_entry: impl FnOnce(&SignIn) -> Result<T, String>) -> Result<T, String> {
        let entry = self
            .0
            .try_state::<SignIn>()
            .ok_or_else(|| "the sign-in entry is not set up".to_owned())?;
        use_entry(&entry)
    }
}

impl AutostartEntry for ManagedAutostart<'_> {
    fn is_enabled(&self) -> Result<bool, String> {
        self.with(SignIn::is_enabled)
    }

    fn set(&self, enable: bool) -> Result<(), String> {
        self.with(|entry| entry.set(enable, crate::ui_language::current(self.0)))
    }
}

/// Whether start at sign-in is on — the tray render and invoke `get_autostart`.
pub(crate) fn autostart_enabled(app: &AppHandle) -> Result<bool, String> {
    ManagedAutostart(app).is_enabled()
}

/// Reads whether the entry is registered and writes the inverse — the new value.
fn invert_autostart(entry: &dyn AutostartEntry) -> Result<bool, String> {
    let enabled = entry.is_enabled()?;
    entry.set(!enabled)?;
    Ok(!enabled)
}

/// One check-item click after its write (`written` — its serialization already released): re-render (the mark muda flipped is put
///   back to the effective value, on success and on failure), then one box for a failed write.
fn after_check_write<T>(
    written: Result<T, String>,
    render: impl FnOnce(),
    fail_box: impl FnOnce(&str),
) -> Option<T> {
    render();
    match written {
        Ok(value) => Some(value),
        Err(cause) => {
            fail_box(&cause);
            None
        }
    }
}

/// Tray 「Start at sign-in」 (ADR-0027 §55 · ADR-0444 decision 6): under [`AutostartLock`], read the registry entry and write its
///   inverse — never the clicked mark, which muda already flipped. Main thread (the menu handler); the render runs after the lock is
///   released, and a failed write shows one box (ADR-0446 rule a).
pub fn toggle_autostart(app: &AppHandle) {
    let written = {
        let lock = app.try_state::<AutostartLock>();
        let _one_at_a_time = lock.as_ref().map(|lock| sync::lock(&lock.0));
        invert_autostart(&ManagedAutostart(app))
    };
    let enabled = after_check_write(
        written,
        || super::post_render(app),
        |cause| {
            tracing::warn!("[tray] autostart toggle failed: {cause}");
            show_setting_failure(app, core::MenuAction::ToggleAutostart, cause);
        },
    );
    if let Some(enabled) = enabled {
        tracing::info!(enabled, "[tray] autostart toggled");
    }
}

/// invoke `set_autostart` — the LLM / cdp write of the same entry, under the tray toggle's lock; the tray's mark follows.
pub(crate) fn set_autostart(app: &AppHandle, enable: bool) -> Result<(), String> {
    let written = {
        let lock = app.try_state::<AutostartLock>();
        let _one_at_a_time = lock.as_ref().map(|lock| sync::lock(&lock.0));
        ManagedAutostart(app).set(enable)
    };
    super::post_render(app);
    written
}

/// Tray 「Start daemon on launch」 (ADR-0444 decision 6): one settings toggle on a blocking worker — the service reads the effective
///   value and writes its inverse inside its write serialization (the write waits for the disk) — then the render, and one box for
///   a failed write. The settings hook renders too on a change; the render here also covers a failed write.
pub(crate) fn toggle_start_on_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (Some(settings), Some(themes)) = (
            app.try_state::<Arc<SettingsService>>(),
            app.try_state::<Arc<EffectiveThemes>>(),
        ) else {
            // Both are managed in the builder (`lib.rs`) — reaching here means that registration is gone.
            tracing::error!(
                "[tray] no settings service or theme state — the start-on-launch toggle is skipped"
            );
            super::post_render(&app);
            return;
        };
        let events = crate::commands::settings::TauriSettingsEvents::new(
            app.clone(),
            crate::commands::settings::theme_control(app.clone(), themes.inner().clone()),
        );
        let written = toggle_and_notify(&settings, &events, DAEMON_START_ON_LAUNCH)
            .map_err(|e| e.to_string());
        let outcome = after_check_write(
            written,
            || super::post_render(&app),
            |cause| {
                tracing::warn!("[tray] start-on-launch toggle failed: {cause}");
                show_setting_failure(&app, core::MenuAction::ToggleStartOnLaunch, cause);
            },
        );
        if let Some(outcome) = outcome {
            tracing::info!(value = %outcome.value, "[tray] start-on-launch toggled");
        }
    });
}

/// Whether a tray Start failure opens a box: unless a UI window is on screen (`ui_open` = the `UiHost` phase has a UI, `any_shown` =
///   [`ShownWindows`] holds a window) — then band ① in it carries the cause.
// ADR-0444 decision 7 · ADR-0446 rule a: a person's click with no window to show the band (none built, `Failed`, all hidden, or
//   built but not painted yet) gets a native box.
fn start_failure_shows_box(ui_open: bool, any_shown: bool) -> bool {
    !(ui_open && any_shown)
}

/// A tray Start that failed with `cause` — call it after the start returned (its token and the start serialization are released, so
///   a box left open holds neither). Reads in-memory state only, never an OS window getter (this runs on a worker).
pub(crate) fn report_start_failure(app: &AppHandle, cause: &str) {
    let ui_open = ui_host::require_ui(app).is_ok();
    let any_shown = app
        .try_state::<ShownWindows>()
        .is_some_and(|windows| windows.any());
    if start_failure_shows_box(ui_open, any_shown) {
        tracing::info!("[tray] start failure box shown");
        let lang = crate::ui_language::current(app);
        show_tray_box(
            app,
            ui_text::start_failed_title(lang),
            ui_text::start_failed_body(lang, cause),
        );
    } else {
        tracing::info!("[tray] start failure left to band ① of the shown window");
    }
}

fn show_setting_failure(app: &AppHandle, item: core::MenuAction, cause: &str) {
    let lang = crate::ui_language::current(app);
    // Only the check items get here; their label follows no state, so any view names them.
    let any = core::MenuView {
        ui: core::UiView::Absent,
        copy_open: false,
        daemon: core::DaemonItem::Start,
        sign_in: false,
        start_on_launch: false,
    };
    let label = ui_text::tray_label(lang, item, any);
    show_tray_box(
        app,
        ui_text::setting_failed_title(lang),
        ui_text::setting_failed_body(lang, label, cause),
    );
}

// ADR-0444 decision 7 · ADR-0281: `show`, never `blocking_show` — the plugin hands the box to the main thread and a thread of its own
//   waits for it, so no caller (the menu handler on the main thread, a worker) is held while it is open.
fn show_tray_box(app: &AppHandle, title: &str, body: String) {
    app.dialog()
        .message(body)
        .title(title)
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::daemon_client::op::{DaemonOp, StartFound};

    // R10: without a client quit skips the stop; with one it stops through the real client from a blocking thread (an unconnected client finds no daemon to stop). The plan it picks is `quit_stops_on_the_exit_plan`'s.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn quit_stops_through_the_client_and_skips_without_one() {
        assert_eq!(stop_before_exit(None), None);
        let client = Arc::new(DaemonClient::unconnected(tokio::runtime::Handle::current()));
        let outcome = tokio::task::spawn_blocking(move || stop_before_exit(Some(&client)))
            .await
            .unwrap();
        assert_eq!(outcome, Some(StopOutcome::NoTarget));
    }

    /// A client that writes its stop into a log shared with the exiting mark.
    struct OrderClient<'a>(&'a RefCell<Vec<String>>);

    impl TrayDaemonClient for OrderClient<'_> {
        fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
            self.0
                .borrow_mut()
                .push(format!("stop:{plan:?}:{origin:?}"));
            StopOutcome::NoTarget
        }

        fn attach_in_background(&self) {
            self.0.borrow_mut().push("attach".into());
        }

        fn end_unpublished(&self) {
            self.0.borrow_mut().push("end_unpublished".into());
        }
    }

    // ADR-0445 decision 4: the unpublished daemon is ended before the stop reads `daemon.json`. Covers the helper's order only. That `quit_app` passes `UiHost::mark_exiting` in is not observed by any test or GUI scene (G13 checks the daemon shutdown, not this flag) — code review only.
    #[test]
    fn quit_in_order_marks_exiting_before_the_daemon_stop() {
        let log = RefCell::new(Vec::new());
        let quit = quit_in_order(
            || {
                log.borrow_mut().push("drafts".into());
                false
            },
            || log.borrow_mut().push("hold".into()),
            || log.borrow_mut().push("exiting".into()),
            Some(&OrderClient(&log)),
        );
        assert_eq!(quit, Ok(Some(StopOutcome::NoTarget)));
        assert_eq!(
            log.into_inner(),
            ["drafts", "exiting", "end_unpublished", "stop:Exit:AppExit"]
        );

        let marked = Cell::new(false);
        assert_eq!(
            quit_in_order(|| false, || (), || marked.set(true), None),
            Ok(None)
        );
        assert!(marked.get(), "set even with no client");
    }

    // ADR-0338 decision 10: a failed final draft write holds the quit before the exiting flag and the daemon stop, and holds
    //   tray Quit clicks until it is answered.
    #[test]
    fn a_quit_held_by_the_drafts_holds_the_clicks_and_stops_nothing() {
        let log = RefCell::new(Vec::new());
        let quit = quit_in_order(
            || true,
            || log.borrow_mut().push("hold".into()),
            || log.borrow_mut().push("exiting".into()),
            Some(&OrderClient(&log)),
        );
        assert_eq!(quit, Err(DraftsHeld));
        assert_eq!(log.into_inner(), ["hold"]);
    }

    #[test]
    fn quit_stops_on_the_exit_plan() {
        let client = super::super::tests::FakeClient::new(StopOutcome::Timeout);
        assert_eq!(
            stop_before_exit(Some(&client)),
            Some(StopOutcome::Timeout),
            "the outcome does not change the exit"
        );
        assert_eq!(client.calls(), ["end_unpublished", "stop:Exit:AppExit"]);
    }

    // ── The liveness push with identities (ADR-0444) ──

    const A_DAEMON: ProcessIdentity = ProcessIdentity {
        pid: 10,
        start_time: 100,
    };
    const B_DAEMON: ProcessIdentity = ProcessIdentity {
        pid: 20,
        start_time: 200,
    };

    #[test]
    fn a_stop_end_for_a_daemon_the_tray_does_not_show_is_ignored() {
        let now = Instant::now();
        let mut st = Liveness::default();
        assert_eq!(st.observe(true, Some(B_DAEMON), now), Some(true));
        assert_eq!(st.stopped(A_DAEMON, now), None, "A's end while B is shown");
        assert_eq!(
            st.observe(true, Some(B_DAEMON), now),
            None,
            "B still shows, unsuppressed"
        );
    }

    #[test]
    fn a_stop_end_for_the_shown_daemon_is_down_and_suppresses_only_that_daemon() {
        let now = Instant::now();
        let mut st = Liveness::default();
        assert_eq!(st.observe(true, Some(A_DAEMON), now), Some(true));
        assert_eq!(st.stopped(A_DAEMON, now), Some(false));
        assert_eq!(
            st.observe(true, Some(A_DAEMON), now + Duration::from_secs(1)),
            None,
            "a dying A's alive probe inside the window"
        );
        assert_eq!(
            st.observe(true, Some(B_DAEMON), now + Duration::from_secs(1)),
            Some(true),
            "B passes at once"
        );
        assert_eq!(
            st.observe(true, Some(A_DAEMON), now + Duration::from_secs(2)),
            None,
            "B's pass ended A's suppression — A alive is no change"
        );
    }

    #[test]
    fn the_suppression_of_a_stopped_daemon_ends_with_its_window() {
        let now = Instant::now();
        let mut st = Liveness::default();
        st.observe(true, Some(A_DAEMON), now);
        st.stopped(A_DAEMON, now);
        assert_eq!(
            st.observe(true, Some(A_DAEMON), now + STOP_GRACE),
            Some(true)
        );
    }

    #[test]
    fn a_stop_end_applied_twice_changes_nothing_the_second_time() {
        let now = Instant::now();
        let mut st = Liveness::default();
        st.observe(true, Some(A_DAEMON), now);
        assert_eq!(st.stopped(A_DAEMON, now), Some(false));
        assert_eq!(st.stopped(A_DAEMON, now), None);
    }

    #[test]
    fn a_stop_end_with_no_live_daemon_shown_publishes_down() {
        let now = Instant::now();
        let mut st = Liveness::default();
        assert_eq!(st.stopped(A_DAEMON, now), Some(false), "nothing probed yet");
    }

    fn end(seq: u64) -> StopEnd {
        StopEnd {
            seq,
            outcome: StopOutcome::Closed,
            stopped: Some(A_DAEMON),
            at: base(),
        }
    }

    #[test]
    fn each_stop_end_is_applied_once_and_after_a_gap_only_the_latest_then_a_probe() {
        assert_eq!(next_stop_end(0, None), None, "no end yet");
        assert_eq!(next_stop_end(0, Some(end(1))), Some((end(1), false)));
        assert_eq!(
            next_stop_end(1, Some(end(1))),
            None,
            "the same sequence twice"
        );
        assert_eq!(
            next_stop_end(1, Some(end(3))),
            Some((end(3), true)),
            "two ends coalesced by the watch"
        );
    }

    fn ended(seq: u64, outcome: StopOutcome, stopped: Option<ProcessIdentity>) -> OpState {
        OpState {
            op: crate::daemon_client::op::DaemonOp::Idle,
            last_stop: Some(StopEnd {
                seq,
                outcome,
                stopped,
                at: base(),
            }),
            last_found: None,
        }
    }

    // ADR-0444 decision 8: Closed / Killed with an identity push that daemon down, any other end probes, skipped ends give the latest
    //   then a probe — and every value ends with the render, after the push.
    #[test]
    fn the_op_watch_maps_each_stop_end_and_renders_after_it() {
        use WatchStep::{Down, Probe, Render};
        let mut watch = OpWatch::new();
        let closed = ended(1, StopOutcome::Closed, Some(A_DAEMON));
        assert_eq!(watch.steps(closed), [Down(A_DAEMON, base()), Render]);
        assert_eq!(watch.steps(closed), [Render], "the same end twice");
        assert_eq!(
            watch.steps(ended(2, StopOutcome::Killed, Some(B_DAEMON))),
            [Down(B_DAEMON, base()), Render]
        );
        for (seq, outcome, stopped) in [
            (3, StopOutcome::Timeout, Some(A_DAEMON)),
            (4, StopOutcome::NoTarget, None),
            (5, StopOutcome::Closed, None),
        ] {
            assert_eq!(
                watch.steps(ended(seq, outcome, stopped)),
                [Probe, Render],
                "{outcome:?} {stopped:?}"
            );
        }
        assert_eq!(
            watch.steps(ended(7, StopOutcome::Closed, Some(A_DAEMON))),
            [Down(A_DAEMON, base()), Probe, Render],
            "an end skipped by the watch"
        );
        let starting = OpState {
            op: crate::daemon_client::op::DaemonOp::Starting,
            last_stop: ended(7, StopOutcome::Closed, Some(A_DAEMON)).last_stop,
            last_found: None,
        };
        assert_eq!(watch.steps(starting), [Render], "an operation change only");
    }

    /// One instant shared by a test's values, so their order is fixed.
    fn base() -> Instant {
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now)
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn found_at(op: DaemonOp, seq: u64, daemon: ProcessIdentity) -> OpState {
        OpState {
            op,
            last_stop: None,
            last_found: Some(StartFound {
                seq,
                daemon,
                at: base() + secs(1),
            }),
        }
    }

    // ADR-0444: each found daemon is applied once, before a stop end of the same value.
    #[test]
    fn the_op_watch_applies_each_found_daemon_once_and_before_a_stop_end() {
        use WatchStep::{Alive, Down, Render};
        let mut watch = OpWatch::new();
        let found = found_at(DaemonOp::Starting, 1, A_DAEMON);
        assert_eq!(
            watch.steps(found),
            [Alive(found.last_found.unwrap()), Render]
        );
        assert_eq!(
            watch.steps(OpState {
                op: DaemonOp::Idle,
                ..found
            }),
            [Render],
            "the same find once the start ended"
        );
        let both = OpState {
            last_stop: Some(StopEnd {
                seq: 1,
                outcome: StopOutcome::Closed,
                stopped: Some(B_DAEMON),
                at: base(),
            }),
            ..found_at(DaemonOp::Idle, 2, B_DAEMON)
        };
        assert_eq!(
            watch.steps(both),
            [
                Alive(both.last_found.unwrap()),
                Down(B_DAEMON, base()),
                Render
            ]
        );
    }

    /// The daemon item each render shows for a run of watch values, the liveness steps applied as `run_watch_step` applies them
    ///   (a probe reads nothing here — no daemon record changes in these runs).
    fn rendered_items(values: &[OpState]) -> Vec<super::core::DaemonItem> {
        let mut liveness = Liveness::default();
        liveness.observe(false, None, base());
        let mut watch = OpWatch::new();
        let mut items = Vec::new();
        for &value in values {
            for step in watch.steps(value) {
                match step {
                    WatchStep::Alive(found) => {
                        liveness.found(found);
                    }
                    WatchStep::Down(daemon, at) => {
                        liveness.stopped(daemon, at);
                    }
                    WatchStep::Probe => {}
                    WatchStep::Render => items.push(super::core::daemon_item(
                        liveness.last.map(|seen| seen.alive),
                        value.op,
                    )),
                }
            }
        }
        items
    }

    // ADR-0444: a start that found its daemon goes 「Starting」 → 「Stop」 — no enabled 「Start」 between, also when the watch skipped
    //   the value that carried the find while `Starting` showed.
    #[test]
    fn a_successful_start_renders_starting_then_stop_with_no_enabled_start_between() {
        use super::core::DaemonItem::{Starting, Stop};
        let begun = OpState {
            op: DaemonOp::Starting,
            last_stop: None,
            last_found: None,
        };
        let found = found_at(DaemonOp::Starting, 1, A_DAEMON);
        let over = found_at(DaemonOp::Idle, 1, A_DAEMON);
        assert_eq!(
            rendered_items(&[begun, found, over]),
            [Starting, Starting, Stop]
        );
        assert_eq!(
            rendered_items(&[begun, over]),
            [Starting, Stop],
            "the find coalesced into the value that ends the start"
        );
    }

    // ADR-0444: the find counts as applied even when the found daemon is suppressed (a dying daemon found after its stop end) — the
    //   render then shows the liveness, down, not the find.
    #[test]
    fn a_found_daemon_is_observed_alive_and_its_find_applied_even_when_suppressed() {
        let now = Instant::now();
        let mut st = Liveness::default();
        st.observe(false, None, now);
        let find = |seq| StartFound {
            seq,
            daemon: A_DAEMON,
            at: now,
        };
        assert_eq!(st.found(find(1)), Some(true));
        assert_eq!(st.applied_find, 1);
        assert_eq!(st.stopped(A_DAEMON, now), Some(false));
        assert_eq!(st.found(find(2)), None, "A is inside its stop grace");
        assert_eq!(st.applied_find, 2);
        assert_eq!(st.last.map(|seen| seen.alive), Some(false));
    }

    // ADR-0444: a probe that read `daemon.json` before the start's daemon published (down), applied after the find, is dropped — the
    //   item stays 「Stop」; a probe read after the find still reports down.
    #[test]
    fn a_down_probe_read_before_a_find_and_applied_after_it_is_dropped() {
        let t0 = Instant::now();
        let mut st = Liveness::default();
        st.observe(false, None, t0);
        let probe_read = t0 + secs(1);
        let find = StartFound {
            seq: 1,
            daemon: A_DAEMON,
            at: t0 + secs(2),
        };
        assert_eq!(st.found(find), Some(true));
        assert_eq!(st.observe(false, None, probe_read), None, "the stale probe");
        assert_eq!(st.last.map(|seen| seen.alive), Some(true));
        assert_eq!(st.observe(false, None, t0 + secs(3)), Some(false));
    }

    // ADR-0444: a start found A, A exited and the observer saw B; the queued find of A applies after — B stays shown, so B's stop end
    //   marks the tray down at once.
    #[test]
    fn a_find_older_than_the_shown_daemon_keeps_it_and_its_stop_end_marks_down() {
        let t0 = Instant::now();
        let mut st = Liveness::default();
        st.observe(false, None, t0);
        let find = StartFound {
            seq: 1,
            daemon: A_DAEMON,
            at: t0 + secs(1),
        };
        assert_eq!(st.observe(true, Some(B_DAEMON), t0 + secs(2)), Some(true));
        assert_eq!(st.found(find), None, "the find is older than B's read");
        assert_eq!(st.last.and_then(|seen| seen.daemon), Some(B_DAEMON));
        assert_eq!(st.applied_find, 1);
        assert_eq!(st.stopped(B_DAEMON, t0 + secs(3)), Some(false));
    }

    // ADR-0444: the watch read A's stop end, then a start found B before the watch applied that end — the end carries the instant it
    //   was published, so the later find of B still shows B alive.
    #[test]
    fn a_find_published_after_a_stop_end_but_applied_after_it_shows_the_found_daemon() {
        let t0 = Instant::now();
        let mut st = Liveness::default();
        st.observe(true, Some(A_DAEMON), t0);
        let find = StartFound {
            seq: 1,
            daemon: B_DAEMON,
            at: t0 + secs(2),
        };
        assert_eq!(st.stopped(A_DAEMON, t0 + secs(1)), Some(false));
        assert_eq!(st.found(find), Some(true));
        assert_eq!(st.last.and_then(|seen| seen.daemon), Some(B_DAEMON));
    }

    #[test]
    fn a_failed_start_renders_starting_then_start() {
        use super::core::DaemonItem::{Start, Starting};
        let begun = OpState {
            op: DaemonOp::Starting,
            last_stop: None,
            last_found: None,
        };
        let over = OpState {
            op: DaemonOp::Idle,
            ..begun
        };
        assert_eq!(rendered_items(&[begun, over]), [Starting, Start]);
    }

    // An end that landed after the watch subscribed but before its thread read it is applied once.
    #[test]
    fn an_end_already_in_the_watch_when_its_reader_starts_is_applied_once() {
        let mut watch = OpWatch::new();
        let present = ended(1, StopOutcome::Closed, Some(A_DAEMON));
        assert_eq!(watch.steps(present)[0], WatchStep::Down(A_DAEMON, base()));
        assert_eq!(watch.steps(present), [WatchStep::Render]);
    }

    // ADR-0444: the liveness push's main-thread job reads `LivenessState::alive` when it runs — whatever order the observer's and the op
    //   watch's posts land in, it shows the last decision (here: A's stop end, then B seen alive).
    #[test]
    fn the_liveness_a_push_reads_is_the_last_decision() {
        let now = Instant::now();
        let state = LivenessState::default();
        sync::lock(&state.0).observe(true, Some(A_DAEMON), now);
        assert_eq!(sync::lock(&state.0).stopped(A_DAEMON, now), Some(false));
        assert_eq!(
            sync::lock(&state.0).observe(true, Some(B_DAEMON), now),
            Some(true)
        );
        assert_eq!(
            state.alive(),
            Some(true),
            "A's late post would read B alive, not its own down"
        );
    }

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
    // ── The check items and the tray Start failure (ADR-0444) ──

    /// An autostart entry in memory — `fail_read` / `fail_write` make that call fail.
    #[derive(Default)]
    struct Entry {
        enabled: Cell<bool>,
        writes: RefCell<Vec<bool>>,
        fail_read: bool,
        fail_write: bool,
    }

    impl AutostartEntry for Entry {
        fn is_enabled(&self) -> Result<bool, String> {
            if self.fail_read {
                return Err("read failed".into());
            }
            Ok(self.enabled.get())
        }

        fn set(&self, enable: bool) -> Result<(), String> {
            self.writes.borrow_mut().push(enable);
            if self.fail_write {
                return Err("write failed".into());
            }
            self.enabled.set(enable);
            Ok(())
        }
    }

    // ADR-0444 decision 6: the toggle writes the inverse of the entry it read, so two clicks end where they started — whatever mark
    //   muda flipped (the mark is not an input).
    #[test]
    fn the_sign_in_toggle_writes_the_inverse_of_the_entry_it_read() {
        let entry = Entry::default();
        assert_eq!(invert_autostart(&entry), Ok(true));
        assert_eq!(invert_autostart(&entry), Ok(false));
        assert_eq!(entry.writes.into_inner(), [true, false]);

        let unreadable = Entry {
            fail_read: true,
            ..Entry::default()
        };
        assert!(invert_autostart(&unreadable).is_err());
        assert!(
            unreadable.writes.into_inner().is_empty(),
            "no write without a read"
        );

        let unwritable = Entry {
            fail_write: true,
            ..Entry::default()
        };
        assert_eq!(invert_autostart(&unwritable), Err("write failed".into()));
    }

    // ADR-0444 decision 6 · ADR-0446 rule a: after every check write the menu is rendered (it puts back the effective value), and a
    //   failed write shows one box, after the render.
    #[test]
    fn a_check_write_renders_after_success_and_failure_and_a_failure_shows_one_box() {
        let log = RefCell::new(Vec::new());
        let ok = after_check_write(
            Ok::<_, String>(true),
            || log.borrow_mut().push("render".to_string()),
            |cause| log.borrow_mut().push(format!("box:{cause}")),
        );
        assert_eq!(ok, Some(true));
        assert_eq!(*log.borrow(), ["render"]);

        log.borrow_mut().clear();
        let failed = after_check_write(
            Err::<bool, _>("disk full".to_string()),
            || log.borrow_mut().push("render".to_string()),
            |cause| log.borrow_mut().push(format!("box:{cause}")),
        );
        assert_eq!(failed, None);
        assert_eq!(*log.borrow(), ["render", "box:disk full"]);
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
            ("commands/window_ctl.rs", 1),
            ("first_paint.rs", 1),
            ("lib.rs", 1),
            ("state/placement.rs", 3),
            ("tray/actions.rs", 2),
        ]
        .map(|(file, count)| (file.to_owned(), count));
        assert_eq!(feeds, expected);
    }

    // ADR-0444 decision 7: during a UI build no window is on screen until its first paint, though the build already marked the windows
    //   visible for usage — a failure then shows a box. Visibility comes only from completed shows and hides.
    #[test]
    fn a_tray_start_failure_before_first_paint_shows_a_box() {
        let shown = ShownWindows::default();
        let ui_open = true; // Building
        assert!(start_failure_shows_box(ui_open, shown.any()));
        shown.note(MAIN_WINDOW_LABEL, true); // the first paint's show returned
        assert!(!start_failure_shows_box(ui_open, shown.any()));
    }

    #[test]
    fn a_tray_start_failure_goes_to_the_band_only_while_a_window_is_shown() {
        assert!(start_failure_shows_box(false, false), "no UI");
        assert!(
            start_failure_shows_box(false, true),
            "Failed — no usable window"
        );
        assert!(!start_failure_shows_box(true, true));

        let shown = ShownWindows::default();
        shown.note(MAIN_WINDOW_LABEL, true);
        shown.note("slot-popup-1", true);
        shown.note(MAIN_WINDOW_LABEL, false);
        assert!(shown.any(), "a pop-out is still shown");
        assert!(!start_failure_shows_box(true, shown.any()));
        shown.note("slot-popup-1", false); // all hidden (main's X hides them all)
        assert!(start_failure_shows_box(true, shown.any()));
    }
}
