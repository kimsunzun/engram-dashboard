//! The Tauri adapter of the window state port (`layout::window_ctl::WindowControl`) and invoke `window_control` — the human path (web buttons · registry) and the bus verbs land on the same service (`layout::window_ctl`) (ADR-0081 · TRD S26-window-chrome §6-2 · §6-4). The older invokes `show_main_ui` · `hide_main_ui` do two of its actions. The web's minimum window size report invoke `report_window_min_width` is placed here too (ledger = `crate::chrome` · §7-7).
//! - One action = one main-thread job (§5-2): `apply` · `hide_all` · `unload_all` (and `show_all` once the UI is built) of [`TauriWindowControl`] read · decide · apply inside one `run_on_main_thread` job and wait for its answer; the first-paint show is also on the main thread, so it cannot interleave. The one-window operation inside the job is [`TauriOps`].
//! - The caller must not hold the layout lock — the job takes the same lock briefly (`layout::window_ctl` head).
//! - No OS `cfg` here — per-OS differences live in platform `window` (ADR-0266 · TRD §8-3).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, State, WebviewWindow, Window};
use ts_rs::TS;

use crate::commands::layout::RouterSubs;
use crate::daemon_client::DaemonClient;
use crate::layout::window_arg;
use crate::layout::window_ctl::{
    self, Activation, Applied, CloseOutcome, HideOrigin, NoAnswer, OsWindowState, ShowAll,
    UnloadAll, WindowAction, WindowControl, WindowOps,
};
use crate::layout::{LayoutState, SubscriptionSync, ViewManager, WindowHost, MAIN_WINDOW_LABEL};
use crate::output_router::OutputRouter;
use crate::ui_host::{RequestFound, UiPhase};
use crate::ui_windows::AskedBy;

/// The deadline for one main-thread job's answer. A window-state job is a few window getter · setter calls, so short, but if the main thread is meanwhile building a window (WebView2 build — about 1 s in a debug build, measured in U4d′ of `docs/process/step-log.md`) it is delayed that much; several times that is allowed. Even after the deadline the handed-over job is not cancelled — only the answer is discarded, and the job runs when the main thread is freed.
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(5);

/// The Tauri real implementation of [`WindowControl`] — answers after the deadline: `apply` = `Err` · `show_all` = [`ShowAll::NoAnswer`] · `hide_all` = no-op (one log line). May be called from the main thread — the handed-over job runs on the spot (`layout::window_ctl::WindowControl` docs).
// ADR-0302
pub(crate) struct TauriWindowControl {
    app: AppHandle,
}

impl TauriWindowControl {
    pub(crate) fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl WindowControl for TauriWindowControl {
    // ADR-0447: `apply` and `apply_unmodeled` ask `ui_host::require_ui` first — with no UI they refuse with its text instead of "no OS window is open".
    fn apply(&self, label: &str, action: WindowAction) -> Result<Applied, String> {
        crate::ui_host::require_ui(&self.app)?;
        let label = label.to_owned();
        on_main_thread(&self.app, "window state action", move |app| {
            let layout = app
                .try_state::<LayoutState>()
                .ok_or_else(|| "layout state is not registered".to_owned())?;
            window_ctl::run_action(&TauriOps::new(app), &layout, &label, action)
        })?
    }

    // Only `Built` waits — for today's show job on the main thread, so `Shown` is answered only after the show ran (`show_ran`); the other phases answer at once (`show_step`).
    fn show_all(&self, how: Activation) -> ShowAll {
        match show_step(crate::ui_host::request_llm_show(&self.app, how)) {
            ShowStep::Answer(answer) => answer,
            ShowStep::PostShow => {
                let app = self.app.clone();
                if let Err(e) = self.app.run_on_main_thread(move || {
                    crate::ui_windows::show_main_ui(&app, how, AskedBy::Command);
                }) {
                    tracing::warn!(
                        module = "window_ctl",
                        "show all windows — could not hand to the main thread: {e}"
                    );
                }
                ShowAll::Building
            }
            ShowStep::RunShow => {
                show_ran(on_main_thread(&self.app, "show all windows", move |app| {
                    let found = crate::ui_windows::show_main_ui(app, how, AskedBy::Command);
                    ShowJob {
                        found,
                        focused: found == RequestFound::Phase(UiPhase::Built)
                            && app
                                .get_webview_window(MAIN_WINDOW_LABEL)
                                .is_some_and(|main| is_foreground(&main.as_ref().window())),
                    }
                }))
            }
        }
    }

    // ADR-0460 decision 6: the decision is taken on the main thread (where the tray's Close windows runs too) and answered at once; `Absent` is not waited for.
    fn unload_all(&self) -> UnloadAll {
        match on_main_thread(&self.app, "close windows", crate::ui_host::unload_ui) {
            Ok(answer) => answer,
            Err(no_answer) => {
                tracing::warn!(
                    module = "window_ctl",
                    timed_out = no_answer.timed_out,
                    "{}",
                    no_answer.text
                );
                UnloadAll::NoAnswer(no_answer)
            }
        }
    }

    fn hide_all(&self, origin: HideOrigin) {
        if let Err(e) = on_main_thread(&self.app, "hide all windows", move |app| {
            crate::ui_windows::hide_main_ui(app, origin.into())
        }) {
            tracing::warn!(module = "window_ctl", "{}", e.text);
        }
    }

    // Read from any thread — window getters ask the main thread and get the answer, and the front-window · first-paint-wait decision is thread-independent.
    fn state(&self, label: &str) -> Option<OsWindowState> {
        read_state(&self.app, label)
    }

    // Pop-out labels only — main is always in the model, and any other label is not built by the shell. Prewarm pool windows are excluded: they wait hidden for the next new window, so closing one or recording a wish on it would carry over to the taken-in window.
    fn is_unmodeled(&self, label: &str) -> bool {
        crate::layout::labels::is_popup_label(label)
            && self.app.get_webview_window(label).is_some()
            && !crate::commands::spare::is_spare_window(&self.app, label)
    }

    fn apply_unmodeled(&self, label: &str, action: WindowAction) -> Result<Applied, String> {
        crate::ui_host::require_ui(&self.app)?;
        let label = label.to_owned();
        on_main_thread(&self.app, "out-of-model window state action", move |app| {
            window_ctl::run_unmodeled_action(&TauriOps::new(app), &label, action)
        })?
    }
}

/// How the real show-all goes on from what its request found ([`crate::ui_host::request_llm_show`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum ShowStep {
    /// Answer at once with nothing to show: `Absent` (the request started the build, whose windows show at first paint) · `Unloading` (the show is remembered and starts the build when the windows are gone) · `Failed` · quitting.
    Answer(ShowAll),
    /// `Building`: post today's show on the windows that exist and answer `Building` without waiting for it.
    PostShow,
    /// `Built`: run today's show as one main-thread job and answer from the phase that job found (`show_ran`).
    RunShow,
}

// ADR-0443: no pre-UI show waits for the build. While quitting the request built nothing, so nothing is claimed.
fn show_step(found: RequestFound) -> ShowStep {
    match found {
        RequestFound::Phase(UiPhase::Absent | UiPhase::Unloading) => {
            ShowStep::Answer(ShowAll::Building)
        }
        RequestFound::Phase(UiPhase::Building) => ShowStep::PostShow,
        RequestFound::Phase(UiPhase::Built) => ShowStep::RunShow,
        RequestFound::Phase(UiPhase::Failed) => ShowStep::Answer(ShowAll::Failed),
        RequestFound::Exiting => ShowStep::Answer(ShowAll::Quitting),
    }
}

/// What today's show job saw on the main thread: `found` = what the job's own `ui_host::gate_seen` found; `focused` = main is the foreground window after a show that found `Built` (false otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShowJob {
    found: RequestFound,
    focused: bool,
}

/// The answer of a show whose request found `Built`, from the phase its job found — the phase can move between the request and the job; no answer (deadline, or the job never ran) is [`ShowAll::NoAnswer`], logged.
// ADR-0460: Close windows can begin before the job (the show is remembered), or finish and an open start the rebuild (the show runs on the windows that exist, main maybe not yet) — both answer "building", never "shown".
fn show_ran(ran: Result<ShowJob, NoAnswer>) -> ShowAll {
    match ran {
        Ok(ShowJob {
            found: RequestFound::Phase(UiPhase::Built),
            focused,
        }) => ShowAll::Shown { focused },
        Ok(ShowJob {
            found: RequestFound::Phase(UiPhase::Absent | UiPhase::Building | UiPhase::Unloading),
            ..
        }) => ShowAll::Building,
        Ok(ShowJob {
            found: RequestFound::Phase(UiPhase::Failed),
            ..
        }) => ShowAll::Failed,
        Ok(ShowJob {
            found: RequestFound::Exiting,
            ..
        }) => ShowAll::Quitting,
        Err(no_answer) => {
            tracing::warn!(
                module = "window_ctl",
                timed_out = no_answer.timed_out,
                "{}",
                no_answer.text
            );
            ShowAll::NoAnswer(no_answer)
        }
    }
}

/// The invoke face of [`ShowAll`] (invoke `show_main_ui` · invoke `window_control` `show_all`): bus `window.showAll`'s answer as `(focused, ui)`, and its error's text as `Err`.
pub(crate) fn show_all_invoke(shown: ShowAll) -> Result<(bool, String), String> {
    crate::layout::commands::show_all_reply(shown)
        .map(|ok| (ok.focused, ok.ui))
        .map_err(|error| error.message().to_owned())
}

// Run `job` as one main-thread job and wait for its answer. Who owns the answer is decided by [`handoff`]; an answer discarded after the deadline is logged by the job side with one line.
fn on_main_thread<T: Send + std::fmt::Debug + 'static>(
    app: &AppHandle,
    what: &str,
    job: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Result<T, NoAnswer> {
    let (slot, waiter) = handoff();
    let handle = app.clone();
    let job_what = what.to_owned();
    let dispatched = Instant::now();
    app.run_on_main_thread(move || {
        let result = job(&handle);
        if let Err(dropped) = slot.deliver(result) {
            tracing::debug!(
                module = "window_ctl",
                what = %job_what,
                elapsed_ms = dispatched.elapsed().as_millis() as u64,
                result = ?dropped,
                "the main-thread job finished but the caller had already retired at the deadline — the reply was discarded"
            );
        }
    })
    .map_err(|e| NoAnswer {
        timed_out: false,
        text: format!("{what} — could not hand to the main thread: {e}"),
    })?;
    answer_of(what, waiter.wait(MAIN_THREAD_WAIT))
}

fn answer_of<T>(what: &str, waited: Waited<T>) -> Result<T, NoAnswer> {
    match waited {
        Waited::Answered(result) => Ok(result),
        Waited::Abandoned => Err(NoAnswer {
            timed_out: true,
            text: format!(
                "{what} — the main thread did not answer within {} s (the handed-over job may run later)",
                MAIN_THREAD_WAIT.as_secs()
            ),
        }),
        Waited::NotRun => Err(NoAnswer {
            timed_out: false,
            text: format!("{what} — the main thread did not run that job"),
        }),
    }
}

// Decide who owns one answer with a single compare-and-swap: if the job sets `DELIVERED` first the receiver always receives it even past the deadline; if the receiver sets `ABANDONED` first the job discards the answer and logs it. Do not read a successful send as receipt — the receiver holds the channel until the function ends even after the deadline, so a send right after the deadline succeeded and was still discarded.
const WAITING: u8 = 0;
const DELIVERED: u8 = 1;
const ABANDONED: u8 = 2;

// The channel has a buffer of one — called on the main thread the job runs on the spot (tauri-runtime-wry 2.11.3 `send_user_message`) and sends before receiving, so capacity 0 would block that send forever.
fn handoff<T>() -> (Slot<T>, Waiter<T>) {
    let (tx, rx) = mpsc::sync_channel(1);
    let state = Arc::new(AtomicU8::new(WAITING));
    (
        Slot {
            tx,
            state: state.clone(),
        },
        Waiter { rx, state },
    )
}

struct Slot<T> {
    tx: SyncSender<T>,
    state: Arc<AtomicU8>,
}

impl<T> Slot<T> {
    // `Err` = the receiver has already withdrawn, so the answer is returned.
    fn deliver(self, value: T) -> Result<(), T> {
        if !self.commit() {
            return Err(value);
        }
        self.tx.send(value).map_err(|mpsc::SendError(value)| value)
    }

    fn commit(&self) -> bool {
        self.state
            .compare_exchange(WAITING, DELIVERED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

struct Waiter<T> {
    rx: Receiver<T>,
    state: Arc<AtomicU8>,
}

#[derive(Debug, PartialEq, Eq)]
enum Waited<T> {
    Answered(T),
    Abandoned,
    NotRun,
}

impl<T> Waiter<T> {
    fn wait(self, wait: Duration) -> Waited<T> {
        match self.rx.recv_timeout(wait) {
            Ok(value) => Waited::Answered(value),
            Err(RecvTimeoutError::Disconnected) => Waited::NotRun,
            Err(RecvTimeoutError::Timeout) => {
                let abandoned = self
                    .state
                    .compare_exchange(WAITING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok();
                if abandoned {
                    return Waited::Abandoned;
                }
                // The job decided to send — it is coming soon. If it decided and still could not send (the channel itself was dropped), it is the same as not having run.
                self.rx.recv().map_or(Waited::NotRun, Waited::Answered)
            }
        }
    }
}

/// Is that window the OS foreground window now — platform `window::is_foreground`, falling back to Tauri `is_focused` when the OS has no means (`None`). `is_focused` is not used on Windows because it is false while the webview holds keyboard focus (TRD S26-window-chrome §6-2 「foreground window decision」 · head of `state::placement::foreground_is_ours`). Unreadable → false. Works from any thread.
pub(crate) fn is_foreground(window: &Window) -> bool {
    engram_dashboard_platform::window::is_foreground(window)
        .unwrap_or_else(|| matches!(window.is_focused(), Ok(true)))
}

/// A snapshot of one window's OS state — `None` = that label's OS window does not exist or visible · minimized · maximized could not be read. Field meanings: [`OsWindowState`].
fn read_state(app: &AppHandle, label: &str) -> Option<OsWindowState> {
    let window = app.get_webview_window(label)?;
    let read = || -> tauri::Result<(bool, bool, bool)> {
        Ok((
            window.is_visible()?,
            window.is_minimized()?,
            window.is_maximized()?,
        ))
    };
    let (visible, minimized, maximized) = read()
        .map_err(|e| {
            tracing::debug!(module = "window_ctl", label, error = %e, "could not read the window state");
        })
        .ok()?;
    Some(OsWindowState {
        visible,
        minimized,
        maximized: maximized && !minimized,
        focused: is_foreground(&window.as_ref().window()),
        awaiting_first_paint: crate::first_paint::is_held(app, label),
    })
}

/// The Tauri real implementation of [`WindowOps`] (TRD S26-window-chrome §6-2) — calls Tauri windows · platform `window` · the first-paint gate · the deferred-maximize table. Used only inside a main-thread job: a raw Win32 raise (`first_paint::raise_without_activation`) needs the main thread, and reading · decision · applying must not interleave with the first-paint show (§5-2). Do not hand off to the main thread again inside it — the handed-off job runs only after the current job ends, outside this job's turn.
pub(crate) struct TauriOps<'a> {
    app: &'a AppHandle,
}

impl<'a> TauriOps<'a> {
    pub(crate) fn new(app: &'a AppHandle) -> Self {
        Self { app }
    }

    fn window(&self, label: &str) -> Option<WebviewWindow> {
        self.app.get_webview_window(label)
    }

    fn call(
        &self,
        label: &str,
        verb: &str,
        run: impl FnOnce(&WebviewWindow) -> tauri::Result<()>,
    ) -> Result<(), String> {
        let window = self
            .window(label)
            .ok_or_else(|| format!("window not found: {label} — no OS window is open"))?;
        run(&window).map_err(|e| format!("{verb} failed for {label}: {e}"))
    }
}

impl WindowOps for TauriOps<'_> {
    fn read(&self, label: &str) -> Option<OsWindowState> {
        read_state(self.app, label)
    }

    fn minimize(&self, label: &str) -> Result<(), String> {
        self.call(label, "minimize", |w| w.minimize())
    }

    fn maximize(&self, label: &str) -> Result<(), String> {
        self.call(label, "maximize", |w| w.maximize())
    }

    fn unmaximize(&self, label: &str) -> Result<(), String> {
        self.call(label, "restore size", |w| w.unmaximize())
    }

    fn defer_maximized(&self, label: &str, maximized: bool) {
        crate::state::placement::defer_maximize(self.app, label, maximized);
    }

    fn drop_deferred(&self, label: &str) {
        crate::state::placement::drop_deferred_maximize(self.app, label);
    }

    fn raise_without_activation(&self, label: &str) {
        if let Some(window) = self.window(label) {
            crate::first_paint::raise_without_activation(&window.as_ref().window());
        }
    }

    fn show(&self, label: &str) -> Result<(), String> {
        self.call(label, "show", |w| w.show())?;
        crate::ui_windows::note_shown(self.app, label, true);
        Ok(())
    }

    fn unminimize(&self, label: &str) -> Result<(), String> {
        self.call(label, "unminimize", |w| w.unminimize())
    }

    fn apply_deferred(&self, label: &str) {
        if let Some(window) = self.window(label) {
            crate::state::placement::apply_deferred_maximize(&window.as_ref().window());
        }
    }

    fn foreground_is_ours(&self) -> bool {
        crate::state::placement::foreground_is_ours(self.app)
    }

    fn set_focus(&self, label: &str) {
        let focused = match self.window(label) {
            Some(window) => window.set_focus().map_err(|e| e.to_string()),
            None => Err("window not found".to_owned()),
        };
        if let Err(e) = focused {
            tracing::debug!(
                module = "window_ctl",
                label,
                "could not focus the window brought to the front: {e}"
            );
        }
    }

    fn show_all_no_steal(&self) {
        crate::ui_windows::show_main_ui_no_steal(self.app, self, AskedBy::Command);
    }
}

// ── invoke `window_control` (TRD S26-window-chrome §6-4) ─────────────────────────
/// The action of invoke `window_control` — the meaning is the same as the same-named bus verb (`window.minimize` · `window.maximize` ·
/// `window.unmaximize` · `window.raise` · `window.hideAll` · `window.showAll` · `window.close`). The wire value is snake_case
/// (like `hide_all`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum WindowControlAction {
    Minimize,
    Maximize,
    Unmaximize,
    Raise,
    HideAll,
    ShowAll,
    Close,
}

/// The outcome of `close` — the meaning is the same as `outcome` of bus `window.close`: `closed` = a pop-out was closed · `hidden_all` = it was main, so it was not
/// closed and all windows were hidden · `kept` = it was `if_empty` but that window has tabs or was already closed, so it was left as is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum WindowCloseResult {
    Closed,
    HiddenAll,
    Kept,
}

/// The answer of invoke `window_control` — the meaning of the fields is the same as the bus answer, and a field that the action does not carry is false · `null`.
///
/// - `deferred` = it was an invisible window, so the wished maximize state was recorded (applied when shown) — `maximize` · `unmaximize`.
/// - `pending` = it was a window before first paint, so nothing was done (it will be visible soon) — `raise`.
/// - `shown_all` = it was a hidden window, so all windows were shown first — `raise`.
/// - `focused` = after finishing, that window (main for `show_all`) is the OS foreground window — the fact as it is (if another app is foreground, it is only
///   raised to the top and false) — `raise` · `show_all`.
/// - `close` = the outcome of `close` — `null` for other actions.
/// - `ui` = `show_all` only — `shown` · `building` (the UI is being built and its windows show when they paint; call again); absent for other actions. A refusal of bus `window.showAll` (the UI cannot open in this session · quitting · the show job gave no answer) is `Err` with its text instead.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct WindowControlOutcome {
    pub deferred: bool,
    pub pending: bool,
    pub shown_all: bool,
    pub focused: bool,
    pub close: Option<WindowCloseResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ui: Option<String>,
}

impl From<Applied> for WindowControlOutcome {
    fn from(applied: Applied) -> Self {
        Self {
            deferred: applied.deferred,
            pending: applied.pending,
            shown_all: applied.shown_all,
            focused: applied.focused,
            close: None,
            ui: None,
        }
    }
}

impl From<CloseOutcome> for WindowCloseResult {
    fn from(outcome: CloseOutcome) -> Self {
        match outcome {
            CloseOutcome::Closed => Self::Closed,
            CloseOutcome::HiddenAll => Self::HiddenAll,
            CloseOutcome::Kept => Self::Kept,
        }
    }
}

/// One window-state action (async — it waits for a main-thread job, so it runs on the blocking pool) — `invoke('window_control', { window, action, ifEmpty?, origin? })` (Tauri accepts camelCase JS argument names); the same service as the bus verbs (ADR-0081).
/// - `window` = the window argument (window_id or a same-run label — TRD §4-5). `hide_all` · `show_all` do not distinguish the window (all windows) — the value is only checked for numeric rejection.
/// - `if_empty` = only for `close` (`true` → `window` is that window's window_id and bypasses the resolver · TRD §5-5); `true` on another action is `Err`.
/// - `origin` = who started a hide (`hide_all` · `close` of main); omitted = [`HideOrigin::Command`]. Only the registry's human path names `user` (ADR-0456).
/// - Order (TRD §5-4): ① a digits-only argument is `Err` for any action (even with `if_empty`) ② `if_empty` ③ argument resolution.
/// - `Err` = that message (same as the bus `INVALID_ARGUMENT` · `CONFLICT` messages).
#[tauri::command]
pub async fn window_control(
    app: AppHandle,
    host: State<'_, Arc<dyn WindowHost>>,
    port: State<'_, Arc<dyn WindowControl>>,
    window: String,
    action: WindowControlAction,
    if_empty: Option<bool>,
    origin: Option<HideOrigin>,
) -> Result<WindowControlOutcome, String> {
    let (host, port) = (host.inner().clone(), port.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        control(
            &app,
            &*host,
            &*port,
            &window,
            action,
            if_empty.unwrap_or(false),
            // A page can send `user` itself (cdp eval reaches this invoke) — accepted: the only effect is the first-hide notice showing
            //   once. The registry's `run` drops a forged human mark, so `__engramCmd` and the bus cannot (ADR-0456).
            origin.unwrap_or(HideOrigin::Command),
        )
    })
    .await
    .map_err(|e| format!("window state action did not finish: {e}"))?
}

fn control(
    app: &AppHandle,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    window: &str,
    action: WindowControlAction,
    if_empty: bool,
    origin: HideOrigin,
) -> Result<WindowControlOutcome, String> {
    window_arg::reject_number(window).map_err(|e| e.to_string())?;
    if if_empty && action != WindowControlAction::Close {
        return Err("if_empty applies only to close".to_owned());
    }
    let state = app
        .try_state::<LayoutState>()
        .ok_or_else(|| "layout state is not registered".to_owned())?;
    let act = |action| {
        window_ctl::act(&state, control, window, action)
            .map(WindowControlOutcome::from)
            .map_err(|e| e.to_string())
    };
    match action {
        WindowControlAction::Minimize => act(WindowAction::Minimize),
        WindowControlAction::Maximize => act(WindowAction::Maximize),
        WindowControlAction::Unmaximize => act(WindowAction::Unmaximize),
        WindowControlAction::Raise => act(WindowAction::Raise),
        WindowControlAction::HideAll => {
            control.hide_all(origin);
            Ok(WindowControlOutcome::default())
        }
        WindowControlAction::ShowAll => {
            let (focused, ui) = show_all_invoke(control.show_all(Activation::NoSteal))?;
            Ok(WindowControlOutcome {
                focused,
                ui: Some(ui),
                ..WindowControlOutcome::default()
            })
        }
        WindowControlAction::Close => {
            // main close (= hide all windows) and `if_empty` close (`close_if_empty` takes no subscription port) do not recount subscriptions — they run even without a daemon client.
            let no_subs = if_empty
                || window_ctl::resolve(&state, window)
                    .is_ok_and(|label| label == MAIN_WINDOW_LABEL);
            let outcome = if no_subs {
                window_ctl::close(&state, &NoSubs, host, control, window, if_empty, origin)
            } else {
                let router = app
                    .try_state::<Arc<OutputRouter>>()
                    .ok_or_else(|| "output router is not registered".to_owned())?;
                let client = app
                    .try_state::<Arc<DaemonClient>>()
                    .ok_or_else(|| "daemon client is not registered".to_owned())?;
                window_ctl::close(
                    &state,
                    &RouterSubs {
                        router: &router,
                        client: &client,
                    },
                    host,
                    control,
                    window,
                    if_empty,
                    origin,
                )
            }
            .map_err(|e| e.to_string())?;
            Ok(WindowControlOutcome {
                close: Some(outcome.into()),
                ..WindowControlOutcome::default()
            })
        }
    }
}

/// Revive main and all pop-out windows — a show that does not steal focus, the same as bus `window.showAll` (ADR-0229 · TRD
/// S26-window-chrome §6-2 「which branch is whose」): a window before first paint is skipped, and focus is given only to main when our app is already the foreground.
/// With no UI (a tray-only launch, or after Close windows) it starts the UI build instead, whose windows show and take the foreground at first paint like a launch (ADR-0443).
/// Answers as bus `window.showAll` does (`layout::commands::show_all_reply`): `{ focused, ui }` with `ui` = `shown` · `building` (call again); `Err` = that command's error text (the UI cannot open in this session · Engram is quitting · the show job gave no answer).
/// Stays sync: it no longer waits for a build, and the show it runs is a main-thread job anyway.
/// ★Do not revert it to the tray left-click (press branch)★ — this is a surface called by the LLM · cdp, and the press branch would become a second way to steal
/// another app's foreground.
#[tauri::command]
pub fn show_main_ui(app: AppHandle) -> Result<ShowMainUiReply, String> {
    let (focused, ui) =
        show_all_invoke(TauriWindowControl::new(app).show_all(Activation::NoSteal))?;
    Ok(ShowMainUiReply { focused, ui })
}

/// The answer of invoke `show_main_ui` — the fields of bus `window.showAll`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ShowMainUiReply {
    pub focused: bool,
    pub ui: String,
}

/// Hide main and all pop-out windows — the same action as main X (ADR-0229), but a command's: it never shows the first-hide notice (ADR-0456).
#[tauri::command]
pub fn hide_main_ui(app: AppHandle) {
    crate::ui_windows::hide_main_ui(&app, AskedBy::Command);
}
// ADR-0451: no quit invoke — Quit stops the daemon, so only the tray 「Quit」 item (a person) runs it; a page (LLM · cdp) cannot.

/// The window webview reports the minimum window size counted from its own title row (integer CSS px = logical px · normal-state based) — `invoke('report_window_min_width', { width, height, seq, epoch })` (TRD S26-window-chrome §7-7).
/// - No window label argument — the injected [`Window`] is the sole authority (same rule as `report_window_canvas`). Not a bus command: a measurement report, not a value for the LLM to forge (ADR-0227).
/// - `seq` rises on every send within that web page (retries included); `epoch` = wall-clock ms at which that page loaded (`Math.floor(performance.timeOrigin)` — a later reload is larger). An older `epoch` than accepted, or the same `epoch` with a sequence not newer than accepted, is not recorded and `Ok` — an old attempt the web left on a deadline (including from the page before a reload) arriving late cannot overwrite the last sent value.
/// - Width or height outside 1~4096 → `Err`, that window's previous value kept.
/// - Do not make it async — it must run on the main thread so `Destroyed` cannot come between the window check and the recording (`crate::chrome`).
// ADR-0303
#[tauri::command]
pub fn report_window_min_width(
    app: AppHandle,
    window: Window,
    width: u32,
    height: u32,
    seq: u32,
    epoch: u64,
) -> Result<(), String> {
    crate::chrome::report_min_size(
        &app,
        window.label(),
        width,
        height,
        crate::chrome::MinOrder { epoch, seq },
    )
}

// The empty subscription port passed to main close · `if_empty` close — neither branch calls it. If it was called, it means the subscription is stale, so it is logged.
struct NoSubs;

impl SubscriptionSync for NoSubs {
    fn resync(&self, _mgr: &ViewManager) {
        tracing::warn!(
            module = "window_ctl",
            "subscription recount was called on a main · if_empty close — the daemon subscriptions were not recounted"
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // ── show all — the immediate answer ──

    // ADR-0443: the step per found phase — only `Built` runs today's show as a main-thread job; `Absent` (the request started the build), `Failed` and quitting answer at once, `Building` posts. That the real port waits for the job in `RunShow` is GUI-only (it needs an `AppHandle`).
    #[test]
    fn the_show_step_runs_the_show_only_in_built_and_answers_quitting_while_exiting() {
        assert_eq!(
            show_step(RequestFound::Phase(UiPhase::Absent)),
            ShowStep::Answer(ShowAll::Building)
        );
        assert_eq!(
            show_step(RequestFound::Phase(UiPhase::Building)),
            ShowStep::PostShow
        );
        assert_eq!(
            show_step(RequestFound::Phase(UiPhase::Built)),
            ShowStep::RunShow
        );
        assert_eq!(
            show_step(RequestFound::Phase(UiPhase::Unloading)),
            ShowStep::Answer(ShowAll::Building),
            "unloading: remembered, built when the windows are gone"
        );
        assert_eq!(
            show_step(RequestFound::Phase(UiPhase::Failed)),
            ShowStep::Answer(ShowAll::Failed)
        );
        assert_eq!(
            show_step(RequestFound::Exiting),
            ShowStep::Answer(ShowAll::Quitting),
            "quitting: no build, no show — not \"building\""
        );
    }

    fn job_found(found: RequestFound) -> ShowJob {
        ShowJob {
            found,
            focused: false,
        }
    }

    // T-160: `Shown` only when the show job ran — a deadline or a job that never ran is no answer, not `Shown` with `focused` false.
    #[test]
    fn a_built_show_answers_shown_only_when_its_job_ran() {
        for focused in [true, false] {
            assert_eq!(
                show_ran(Ok(ShowJob {
                    found: RequestFound::Phase(UiPhase::Built),
                    focused,
                })),
                ShowAll::Shown { focused }
            );
        }
        for timed_out in [true, false] {
            let no_answer = NoAnswer {
                timed_out,
                text: "show all windows — x".to_owned(),
            };
            assert_eq!(
                show_ran(Err(no_answer.clone())),
                ShowAll::NoAnswer(no_answer)
            );
        }
    }

    // A show that found `Built` and queued its job, then Quit set the exiting flag before the job ran: the job's gate skips the show (`ui_host` test `a_show_queued_in_built_is_skipped_by_its_job_once_quit_set_the_flag`), and the answer is the quitting refusal, not "shown".
    #[test]
    fn a_built_show_whose_job_was_skipped_after_quit_answers_quitting() {
        assert_eq!(
            show_ran(Ok(job_found(RequestFound::Exiting))),
            ShowAll::Quitting
        );
        assert_eq!(
            show_all_invoke(show_ran(Ok(job_found(RequestFound::Exiting)))),
            Err("Engram is quitting; nothing was shown".to_owned())
        );
    }

    // ADR-0460: Close windows began between the request and its job — the job's gate remembered the show, which builds once the windows are gone.
    #[test]
    fn a_built_show_whose_job_was_skipped_by_an_unload_answers_building() {
        assert_eq!(
            show_ran(Ok(job_found(RequestFound::Phase(UiPhase::Unloading)))),
            ShowAll::Building
        );
    }

    // ADR-0460: Close windows finished and an open started the rebuild before the job ran (`ui_host` test `a_show_queued_in_built_finds_building_once_close_windows_and_an_open_started_a_rebuild`) — the job's show ran on the windows that exist, main maybe not yet, so the answer is "building", not "shown"; a job that found `Absent` started that build itself.
    #[test]
    fn a_built_show_whose_job_found_a_rebuild_answers_building_not_shown() {
        for phase in [UiPhase::Building, UiPhase::Absent] {
            assert_eq!(
                show_ran(Ok(ShowJob {
                    found: RequestFound::Phase(phase),
                    focused: true,
                })),
                ShowAll::Building,
                "{phase:?}"
            );
        }
    }

    // ADR-0460: the rebuild after Close windows failed before the job ran — the job answers that failure.
    #[test]
    fn a_built_show_whose_job_found_a_failed_rebuild_answers_failed() {
        assert_eq!(
            show_ran(Ok(job_found(RequestFound::Phase(UiPhase::Failed)))),
            ShowAll::Failed
        );
    }

    #[test]
    fn a_job_past_the_deadline_is_a_timeout_and_one_that_never_ran_is_not() {
        assert_eq!(answer_of("job", Waited::Answered(7)), Ok(7));
        let late = answer_of::<i32>("job", Waited::Abandoned).unwrap_err();
        assert!(late.timed_out);
        assert!(late.text.starts_with("job — "), "{}", late.text);
        let never = answer_of::<i32>("job", Waited::NotRun).unwrap_err();
        assert!(!never.timed_out);
        assert!(never.text.starts_with("job — "), "{}", never.text);
    }

    #[test]
    fn the_invoke_show_answers_focused_and_ui_or_the_restart_sentence() {
        assert_eq!(
            show_all_invoke(ShowAll::Shown { focused: true }),
            Ok((true, "shown".to_owned()))
        );
        assert_eq!(
            show_all_invoke(ShowAll::Building),
            Ok((false, "building".to_owned()))
        );
        assert_eq!(
            show_all_invoke(ShowAll::Failed),
            Err(
                "The Engram window could not be opened in this session. Restart Engram.".to_owned()
            )
        );
        assert_eq!(
            show_all_invoke(ShowAll::Quitting),
            Err("Engram is quitting; nothing was shown".to_owned())
        );
        assert_eq!(
            show_all_invoke(ShowAll::NoAnswer(NoAnswer {
                timed_out: true,
                text: "show all windows — late".to_owned(),
            })),
            Err("show all windows — late".to_owned()),
            "no answer from the show job is an error, not \"shown\""
        );
    }

    // ── handing over the answer ──

    #[test]
    fn an_answer_delivered_in_time_is_received() {
        let (slot, waiter) = handoff();
        assert_eq!(slot.deliver(7), Ok(()));
        assert_eq!(waiter.wait(Duration::ZERO), Waited::Answered(7));
    }

    #[test]
    fn an_answer_after_the_caller_gave_up_comes_back_to_the_job() {
        let (slot, waiter) = handoff::<i32>();
        assert_eq!(waiter.wait(Duration::ZERO), Waited::Abandoned);
        assert_eq!(slot.deliver(7), Err(7));
    }

    #[test]
    fn a_job_committed_before_the_timeout_is_still_received() {
        let (slot, waiter) = handoff();
        assert!(slot.commit());
        let sender = std::thread::spawn(move || slot.tx.send(7).unwrap());
        assert_eq!(waiter.wait(Duration::ZERO), Waited::Answered(7));
        sender.join().unwrap();
    }

    #[test]
    fn a_job_committed_but_dropped_unsent_reads_as_not_run() {
        let (slot, waiter) = handoff::<i32>();
        assert!(slot.commit());
        let dropper = std::thread::spawn(move || drop(slot));
        assert_eq!(waiter.wait(Duration::ZERO), Waited::NotRun);
        dropper.join().unwrap();
    }

    #[test]
    fn a_job_dropped_uncommitted_reads_as_not_run() {
        let (slot, waiter) = handoff::<i32>();
        drop(slot);
        assert_eq!(waiter.wait(Duration::from_secs(5)), Waited::NotRun);
    }

    #[test]
    fn the_action_and_the_outcome_spell_the_wire_names() {
        let actions: Vec<WindowControlAction> = serde_json::from_value(json!([
            "minimize",
            "maximize",
            "unmaximize",
            "raise",
            "hide_all",
            "show_all",
            "close"
        ]))
        .unwrap();
        assert_eq!(
            actions,
            [
                WindowControlAction::Minimize,
                WindowControlAction::Maximize,
                WindowControlAction::Unmaximize,
                WindowControlAction::Raise,
                WindowControlAction::HideAll,
                WindowControlAction::ShowAll,
                WindowControlAction::Close,
            ]
        );
        assert_eq!(
            serde_json::to_value(WindowControlOutcome {
                shown_all: true,
                focused: true,
                ..WindowControlOutcome::default()
            })
            .unwrap(),
            json!({ "deferred": false, "pending": false, "shown_all": true, "focused": true, "close": null })
        );
        assert_eq!(
            serde_json::to_value(WindowControlOutcome {
                ui: Some("building".to_owned()),
                ..WindowControlOutcome::default()
            })
            .unwrap()["ui"],
            json!("building"),
            "only show_all carries ui — absent for the other actions (above)"
        );
        assert_eq!(
            serde_json::to_value(WindowControlOutcome {
                close: Some(CloseOutcome::HiddenAll.into()),
                ..WindowControlOutcome::default()
            })
            .unwrap()["close"],
            json!("hidden_all")
        );
    }

    // ADR-0456: the registry's human path sends `user`; an omitted origin is a command's (`window_control`).
    #[test]
    fn the_hide_origin_spells_the_wire_names() {
        let origins: Vec<HideOrigin> = serde_json::from_value(json!(["user", "command"])).unwrap();
        assert_eq!(origins, [HideOrigin::User, HideOrigin::Command]);
        assert!(serde_json::from_value::<HideOrigin>(json!("User")).is_err());
    }
}
