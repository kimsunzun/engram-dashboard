//! Tray actions — the side effects behind the tray's own items and icon: the daemon liveness it shows and the watch that feeds it, the check-item toggles, and the tray's failure boxes (impure: Tauri/discovery; the pure decisions are in core.rs).
//! What the tray shares with other callers is not here: the windows are `crate::pc::windows::ui_windows`, quitting `crate::pc::app_exit`, the start-at-sign-in entry `crate::pc::sign_in::autostart`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::ProcessIdentity;

use tauri::{AppHandle, Emitter, Manager};

use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use super::core::{self, IconState};
use super::TrayIcons;
use crate::pc::daemon::op::{OpState, StartFound, StopEnd};
use crate::pc::daemon::shutdown::StopOutcome;
use crate::pc::ui_text;
use crate::pc::windows::ui_host;
use crate::pc::windows::ui_windows::ShownWindows;
use crate::settings::{toggle_and_notify, SettingsService, DAEMON_START_ON_LAUNCH};
use crate::theme::EffectiveThemes;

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

// Probe daemon alive ([`probe_daemon_liveness`]) and feed the single publish entry point ([`publish_daemon_liveness`]), which does duplicate blocking (set only on change) · emit · suppression-window decision in one place (ADR-0028), so the observer and every refresh pass the same gate (LivenessState). `daemon_status` is a daemon.json + PID liveness decision (fast, non-blocking); periodic detection of external/crash death is the observer's job (`spawn_daemon_observer`) — this is for updates right after an action · initial setup.
pub fn refresh_tray_icon(app: &AppHandle) {
    probe_daemon_liveness(app, &crate::pc::discovery::default_data_dir());
}

/// One probe of `data_dir`'s daemon into [`publish_daemon_liveness`] — the read instant is taken before `daemon_status` reads, so a
///   probe that read before a newer applied observation is dropped ([`Liveness::observe`]).
pub(crate) fn probe_daemon_liveness(app: &AppHandle, data_dir: &std::path::Path) {
    let read_at = Instant::now();
    let status = crate::pc::discovery::daemon_status(data_dir);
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
    //   `daemon_op` watch instead (`core::shown_alive`).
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

/// Tray 「Start at sign-in」 (ADR-0027 §55 · ADR-0444 decision 6): inverts the entry as read (`sign_in::autostart`) — never the
///   clicked mark, which muda already flipped. Main thread (the menu handler); the render runs after the entry's lock is released,
///   and a failed write shows one box (ADR-0446 rule a).
pub fn toggle_autostart(app: &AppHandle) {
    let enabled = after_check_write(
        crate::pc::sign_in::autostart::toggle_autostart(app),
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
            // Both are managed in the builder (`Shell::manage`) — reaching here means that registration is gone.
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
    use std::cell::RefCell;

    use super::*;
    use crate::layout::MAIN_WINDOW_LABEL;
    use crate::pc::daemon::op::DaemonOp;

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
            op: crate::pc::daemon::op::DaemonOp::Idle,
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
            op: crate::pc::daemon::op::DaemonOp::Starting,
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

    // ── The check items and the tray Start failure (ADR-0444) ──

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
