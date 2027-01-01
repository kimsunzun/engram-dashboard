//! Window placement — writes `Moved` and `Resized` into the model ([`record`]) and applies the saved placement to windows ([`restore_windows`] — boot steps 8 and 9 create the static window (main) at that placement · TRD S21-storage §4 · §6-3 · §6-5; the window port of runtime restore acceptance [`TauriRestoreWindows`] — §6-7 ② ④).
//! - Position = physical outer position · size = logical inner size; why, and what picks the monitor = the header of [`crate::state::landing`].
//! - Call window getters and setters before any lock (or after releasing it) and only write values inside a lock: no OS calls under the layout lock (§6-3 · `layout/apply.rs` header 「lock discipline」).
//! - Does not panic — it is called from the window event handler, and the hook turns a shell panic into a shell exit at once (ADR-0292).

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use engram_dashboard_base::sync;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, WebviewWindow,
    WebviewWindowBuilder, Window,
};

use crate::layout::labels::is_popup_label;
use crate::layout::zoom::Zoom;
use crate::layout::{
    LayoutState, MoveFailed, MoveStep, WindowAttrs, WindowBounds, WindowPlace, WindowPlacement,
    MAIN_WINDOW_LABEL,
};
use crate::pc::windows::popout::POPOUT_DEFAULT_SIZE;
use crate::state::landing::{
    land, land_popout, resolve_place, saved_bounds, usable_size, Asking, Desk, Display, Fallback,
    Landing, MonitorArea, PhysicalRect, SettingsWindows,
};
use crate::state::restore::RestoreWindows;
use crate::theme::ThemeControl;
use crate::webview_env::{Backdrop, WebviewEnv};

/// Boot step 9 — open a window for each popout in the model (in label issue order) through `windows`. A window that could not be opened is removed from the model (the next periodic save carries that); returns the removed labels. `windows` is called outside the lock (creating and closing a window = OS calls). Once per UI build (`ui_host` — the boot or the first show after a tray-only boot, and again after Close windows unloaded the UI, ADR-0460: no unload overlaps a build, so the removal never meets an unload); runtime restore (P3c1) takes a different path.
/// - Commands run during the build (ADR-0447 decision 3), so the list read at the start is not trusted: a label whose OS window is already open (a command opened it while main was being built) is skipped, and after each open the label is confirmed in the model under the lock — a window whose label left the model meanwhile is closed (after the lock is released).
/// - `exiting`: once the app is exiting, an open failure is an exit failure, so it must not remove a saved popout from the layout the saver writes at exit. Read before each open (best effort — a Quit can land during an open; the popouts not opened yet stay in the model) and again under the layout lock right before the removal (the guarantee). Once setup has handed the build inputs, every setter of the flag holds the layout lock (`ui_host::UiHost::mark_exiting`; before that no build, so no removal, can run), so the flag cannot change between that check and the removal: a Quit before it removes nothing, a removal before it was a real open failure. `exiting` reads a leaf lock, so it may be called under the layout lock.
// ADR-0443 decision 9
pub fn open_restored_popouts(
    layout: &LayoutState,
    exiting: &dyn Fn() -> bool,
    windows: &mut impl PopoutWindows,
) -> Vec<String> {
    let mut popouts: Vec<(String, WindowAttrs)> = match layout.0.lock() {
        Ok(mgr) => mgr
            .windows
            .iter()
            .filter(|(label, _)| label.as_str() != MAIN_WINDOW_LABEL)
            .map(|(label, window)| (label.clone(), window.attrs))
            .collect(),
        Err(_) => {
            tracing::error!(
                module = "state",
                "the layout lock is poisoned, so the restored popout windows could not be opened"
            );
            return Vec::new();
        }
    };
    // Same prefix · same run marker (one issuer) + a decimal sequence number, so (length, characters) order is issue order — they pile up in the saved order.
    popouts.sort_by_key(|(label, _)| (label.len(), label.clone()));

    let mut failed: Vec<String> = Vec::new();
    for (label, attrs) in popouts {
        if exiting() {
            tracing::info!(
                module = "state",
                label,
                "app exiting — the remaining restored popouts are not opened"
            );
            break;
        }
        // ADR-0447 decision 3: a window a command opened during the build — opening it again would fail and drop it from the model, orphaning that window.
        if windows.is_open(&label) {
            tracing::info!(
                module = "state",
                label,
                "the restored popout already has an OS window — not opened again"
            );
            continue;
        }
        if let Err(e) = windows.open(&label, attrs) {
            tracing::warn!(
                module = "state",
                label,
                error = %e,
                "could not open the restored popout window — removing it from the model"
            );
            failed.push(label);
            continue;
        }
        // ADR-0447 decision 3: a command may remove the label while it is opened (`window.close`, `tab.close` of its last tab, a dock that empties it) and its port `close` may run before this window exists — confirm the label after the open, or the window stays outside the model.
        let in_model = match layout.0.lock() {
            Ok(mgr) => mgr.windows.contains_key(&label),
            Err(_) => {
                tracing::error!(
                    module = "state",
                    label,
                    "the layout lock is poisoned, so the opened restored popout was not confirmed in the model — its window stays"
                );
                true
            }
        };
        if !in_model {
            tracing::info!(
                module = "state",
                label,
                "the restored popout left the model while it was opened — closing its window"
            );
            windows.close(&label);
        }
    }
    if failed.is_empty() {
        return failed;
    }
    match layout.0.lock() {
        Ok(mut mgr) => {
            if exiting() {
                drop(mgr);
                tracing::info!(
                    module = "state",
                    ?failed,
                    "app exiting — the popouts that could not be opened stay in the model"
                );
                return Vec::new();
            }
            for label in &failed {
                let _ = mgr.drop_window_gone(label);
            }
        }
        Err(_) => tracing::error!(
            module = "state",
            ?failed,
            "the layout lock is poisoned, so the popout that could not be opened could not be removed from the model"
        ),
    }
    failed
}

/// The OS window side of boot step 9 ([`open_restored_popouts`]) — a seam so step 9 is measured without windows (ADR-0012). All three are called outside the layout lock.
pub trait PopoutWindows {
    /// Whether the label's OS window is up now.
    fn is_open(&self, label: &str) -> bool;
    fn open(&mut self, label: &str, attrs: WindowAttrs) -> Result<(), String>;
    /// Withdraws the label's window — its `Destroyed` cleanup takes the layout lock.
    fn close(&mut self, label: &str);
}

struct TauriPopouts<'a> {
    app: &'a AppHandle,
    settings: SettingsWindows,
}

impl PopoutWindows for TauriPopouts<'_> {
    fn is_open(&self, label: &str) -> bool {
        self.app.get_webview_window(label).is_some()
    }

    fn open(&mut self, label: &str, attrs: WindowAttrs) -> Result<(), String> {
        // It is in the model already, so its first events are recorded while it is still being placed.
        sized_by_shell(self.app, label, || {
            open_popout(self.app, label, attrs, &self.settings)
        })
    }

    fn close(&mut self, label: &str) {
        crate::pc::windows::popout::destroy_window(self.app, label);
    }
}

/// The end of boot step 9 — open the restored popout windows ([`open_restored_popouts`], its return value too) and then push the effective theme to all windows once (§5-6): after opening, new popouts are in the receiving window list and unopenable ones are already out of the model. The caller holds no lock.
fn open_popouts_then_push_themes(
    layout: &LayoutState,
    windows: &mut impl PopoutWindows,
    themes: &ThemeControl,
    exiting: &dyn Fn() -> bool,
) -> Vec<String> {
    let failed = open_restored_popouts(layout, exiting, windows);
    themes.push();
    failed
}

/// The maximize desire to apply when that window becomes visible — one per label (true = maximize · false = original size · a later write overrides an earlier one).
/// - Writers: the paths applying placement · maximize to main (boot ⑧ [`restore_windows`] · runtime restore acceptance [`TauriRestoreWindows`] — while main is hidden, until it is shown; if visible, until applied on the spot — [`DeferredMaximize::apply_now`]) · maximized popouts created hidden (boot restore [`open_popout`] · runtime restore acceptance `RestoreWindows::open_hidden` — always true here) · window-state commands on a non-visible window (`window.maximize` · `window.unmaximize` — [`defer_maximize`] · TRD S26-window-chrome §5-2). Clearers: the path that applied it successfully · every show path (the first-paint show [`show_placed`] · the no-focus show in `first_paint` · the tray show · the show that does not steal focus — all through [`apply_deferred_maximize`]) · a window-state command on a window already at that size ([`drop_deferred_maximize`]) · runtime restore applying a non-maximized copy (main) · window destruction ([`forget_deferred_maximize`]).
/// - Maximizing a hidden window makes tao emit `SW_MAXIMIZE` (shows and activates) and only then hide it again with `SW_HIDE` (tao 0.35.3 `platform_impl/windows/window_state.rs` `apply_diff`) — a hidden main would flash and take focus. Unmaximize is recorded as a desire for the same reason (TRD §5-2).
/// - While a desire exists (any value) that window's placement is not recorded ([`record`]): a `Moved` · `Resized` arriving while hidden reads the restore-applied normal placement as "not maximized", and recording it lowers the model's maximize marker (finishing before the window is shown, the next boot loses the maximize). So with only the desire left, recording that window's placement and pushing `window:frame` stop (a zoom command still pushes: the page needs the factor).
/// - The UI build always creates main and popouts hidden ([`restore_windows`]) and the desire stays until the first-paint show. For runtime restore acceptance on a hidden main (the LLM's answer after a tray hide) it stays until shown.
/// - The lock is a leaf — while holding it, no window call · log · other lock.
#[derive(Debug, Default)]
pub struct DeferredMaximize(Mutex<Wishes>);

#[derive(Debug, Default)]
struct Wishes {
    next_rev: u64,
    by_label: BTreeMap<String, Wish>,
}

// `rev` = the revision that wrote this desire. The side applying outside the lock clears only if the revision it read is unchanged — looking at the value alone would erase a desire of the same value written again in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wish {
    maximized: bool,
    rev: u64,
}

impl DeferredMaximize {
    fn wishes(&self) -> MutexGuard<'_, Wishes> {
        sync::lock(&self.0)
    }

    fn defer(&self, label: &str, maximized: bool) -> Wish {
        let mut wishes = self.wishes();
        let wish = Wish {
            maximized,
            rev: wishes.next_rev,
        };
        wishes.next_rev = wishes.next_rev.wrapping_add(1);
        wishes.by_label.insert(label.to_string(), wish);
        wish
    }

    fn wish(&self, label: &str) -> Option<Wish> {
        self.wishes().by_label.get(label).copied()
    }

    fn is_pending(&self, label: &str) -> bool {
        self.wish(label).is_some()
    }

    fn take(&self, label: &str) -> Option<bool> {
        self.wishes()
            .by_label
            .remove(label)
            .map(|wish| wish.maximized)
    }

    // Clear only if the desire read is still there, so a desire newly written by another thread (runtime restore acceptance · window-state command) while applying is not erased.
    fn take_if_unchanged(&self, label: &str, seen: Wish) -> bool {
        let mut wishes = self.wishes();
        let unchanged = wishes.by_label.get(label) == Some(&seen);
        if unchanged {
            wishes.by_label.remove(label);
        }
        unchanged
    }

    /// If there is a desire, apply it with `set(desire)` and clear it only if applied — `true` = applied and cleared this time (the caller records the placement). If it could not be applied keep it: clearing would record the normal placement as "not maximized", erasing the model's maximize with no way to apply it again; kept, the next show applies it again. `set` is called outside the lock — a desire written again in between (even the same value) is kept and `false` returned.
    fn apply(&self, label: &str, set: impl FnOnce(bool) -> bool) -> bool {
        let Some(seen) = self.wish(label) else {
            return false;
        };
        set(seen.maximized) && self.take_if_unchanged(label, seen)
    }

    /// Apply maximize to a visible window now — write a true desire, call `place` (normal placement) and `maximize`, and clear it only if applied; `true` = applied. If it could not be applied keep it: [`record`] then does not record that window as "not maximized" (the placement record after runtime restore acceptance included) and the next show applies it again (same reason as [`Self::apply`]). `place` · `maximize` are called outside the lock.
    /// - Write it before `place` so the `Moved` · `Resized` emitted by applying the placement do not record the normal placement as "not maximized".
    /// - Call `maximize` even if a show applied and cleared the desire in between: the position setter after that lowered the maximize (F8); if it could not be applied, write it again for that reason.
    fn apply_now(
        &self,
        label: &str,
        place: impl FnOnce(),
        maximize: impl FnOnce() -> bool,
    ) -> bool {
        let seen = self.defer(label, true);
        place();
        let applied = maximize();
        if applied {
            self.take_if_unchanged(label, seen);
        } else {
            self.defer(label, true);
        }
        applied
    }
}

/// Boot steps 8 and 9 — create the static window (main) the config declares at the saved placement (its maximize is deferred until shown — [`DeferredMaximize`]), open the restored popout windows (one that cannot be opened is removed from the model unless `exiting` — [`open_restored_popouts`]), and push the effective theme to all windows once (§5-6). The caller holds no lock; the subscription recompute that follows (⑩) is the caller's — the model after this function is the final window set.
/// - Call it after the run marker (⑤) (I6): if the app dies while creating windows the next boot reads it as abnormal. The UI build always comes after the boot step plugins (setup, or later from a show), so it holds.
/// - Main and popouts are created hidden and shown by the first-paint gate (`crate::pc::windows::first_paint`), like a visible boot, whoever started the build.
/// - `Err` = main could not be created — stop right there (no popouts · no theme push); the caller decides what follows (a boot ends the app — user decision 2026-10-07; a runtime build ends `Failed` — `ui_host`).
/// - Called by each UI build (`ui_host`): assumes main does not exist yet — a rebuild after Close windows starts only once main's `Destroyed` ran and freed its label (ADR-0460), else creating it fails.
// ADR-0443
pub(crate) fn restore_windows(
    app: &AppHandle,
    env: &WebviewEnv,
    layout: &LayoutState,
    themes: &ThemeControl,
    exiting: &dyn Fn() -> bool,
) -> Result<(), MainWindowFailed> {
    let monitors = monitors(app);
    let (main, settings) = match layout.0.lock() {
        Ok(mgr) => (
            mgr.window_attrs(MAIN_WINDOW_LABEL).ok(),
            SettingsWindows::of(&mgr),
        ),
        Err(_) => {
            tracing::debug!(
                module = "state",
                "the layout lock is poisoned, so the main window position is not applied"
            );
            (None, SettingsWindows::default())
        }
    };
    open_boot_windows(
        static_window(main, &monitors),
        |window| open_static(app, env, window),
        layout,
        &mut TauriPopouts { app, settings },
        themes,
        exiting,
    )
    .map(drop)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MainWindowFailed;

/// The static window (main) boot ⑧ creates — the saved attributes laid on top of the config's declaration (TRD S21-storage §4). `at` = the saved normal placement and its monitor (`None` = open with the config's placement · size).
#[derive(Debug, Clone, Copy, PartialEq)]
struct StaticWindow {
    at: Option<(WindowBounds, Landing)>,
    maximized: bool,
    zoom: Zoom,
}

/// `main` = the model's main field (`None` = unreadable — open as configured). A placement overlapping no monitor is discarded ([`land`]).
fn static_window(main: Option<WindowAttrs>, monitors: &[MonitorArea]) -> StaticWindow {
    let main = main.unwrap_or_default();
    StaticWindow {
        at: main.bounds.and_then(|bounds| {
            land(MAIN_WINDOW_LABEL, bounds, monitors, Fallback::DefaultPlace).map(|at| (bounds, at))
        }),
        maximized: main.maximized,
        zoom: main.zoom,
    }
}

/// The order of boot ⑧ ⑨ — create main (`open_static` — `Err` = could not be created) and then open popouts and push themes ([`open_popouts_then_push_themes`], the `Ok` value too); main first so it is in the receiving window list too. If main cannot be created, stop there with `Err`.
fn open_boot_windows(
    main: StaticWindow,
    open_static: impl FnOnce(StaticWindow) -> Result<(), String>,
    layout: &LayoutState,
    popouts: &mut impl PopoutWindows,
    themes: &ThemeControl,
    exiting: &dyn Fn() -> bool,
) -> Result<Vec<String>, MainWindowFailed> {
    if let Err(e) = open_static(main) {
        tracing::error!(
            module = "state",
            label = MAIN_WINDOW_LABEL,
            error = %e,
            "could not create the main window"
        );
        return Err(MainWindowFailed);
    }
    Ok(open_popouts_then_push_themes(
        layout, popouts, themes, exiting,
    ))
}

// Create main and apply the saved placement — the same path as runtime restore acceptance ([`place_main`] — defers the maximize of a hidden main).
fn open_static(app: &AppHandle, env: &WebviewEnv, window: StaticWindow) -> Result<(), String> {
    let StaticWindow {
        at,
        maximized,
        zoom,
    } = window;
    let built = build_static(app, env, MAIN_WINDOW_LABEL, at.map(first_place))?;
    apply_zoom(&built, zoom);
    // If the saved size is narrower than the minimum width, the first minimum-size report widens and pulls it in (TRD S26-window-chrome §7-7 · D14).
    crate::pc::chrome::mark_opening(app, MAIN_WINDOW_LABEL);
    place_main(app, &built.as_ref().window(), || {}, at, maximized);
    queue_model_zoom(app, MAIN_WINDOW_LABEL, |_, _| {});
    // Shown at first paint after applying the placement (maximize deferred).
    crate::pc::windows::first_paint::hold_window(&built);
    Ok(())
}

// Create the window from the config's declaration — `at` = the first placement to give the builder (the caller sets the exact placement after creating — same reason as for popouts · `at` of `build_runtime_window`). The webview environment is attached by the common finishing step — a window that skips it differs in environment from the others.
// ADR-0054
fn build_static(
    app: &AppHandle,
    env: &WebviewEnv,
    label: &str,
    at: Option<(LogicalPosition<f64>, LogicalSize<f64>)>,
) -> Result<WebviewWindow, String> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == label)
        .ok_or_else(|| "the config has no declaration for that window".to_owned())?;
    let mut builder = WebviewWindowBuilder::from_config(app, config).map_err(|e| e.to_string())?;
    if let Some((position, size)) = at {
        builder = builder
            .position(position.x, position.y)
            .inner_size(size.width, size.height);
    }
    // Always created hidden — shown at first paint after applying the placement (`crate::pc::windows::first_paint`).
    builder = builder.visible(false);
    // ADR-0225: no `focused(false)` here although the window starts hidden — it is shown at first paint, and that show must be the activating `SW_SHOW` so the deferred maximize applies without a normal-size frame ([`show_placed`]).
    // [unverified — GUI] wry 0.55.1 may give a new `focused` webview focus through `MoveFocus` while it is still hidden — main is now always built that way, also by a runtime build an LLM `window.showAll` started while another app holds the foreground.
    let built =
        crate::pc::windows::caption_style::finish(env, builder, Backdrop::for_window(app, label))
            .build()
            .map_err(|e| e.to_string())?;
    confirm_created(built.is_visible().map_err(|e| e.to_string()), || {
        tauri::webview_version().map_err(|e| e.to_string())
    })?;
    Ok(built)
}

// Even if `build()` returns `Ok` the runtime may not have created the window — tauri-runtime-wry 2.11.3 only logs a window creation failure on the main thread (no WebView runtime — including `WebviewRuntimeNotInstalled` from `create_webview`) (handling of `Message::CreateWindow`) and Tauri still returns that window (QA measured 2026-10-07 with the runtime hidden via `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`). That window is not in the runtime window table, so the getter's reply channel is closed — `answer` = one getter call on the created window; the reason gets the answer of the same lookup (`webview_version`) the runtime uses to decide "installed".
fn confirm_created(
    answer: Result<bool, String>,
    webview_version: impl FnOnce() -> Result<String, String>,
) -> Result<(), String> {
    let Err(e) = answer else {
        return Ok(());
    };
    Err(match webview_version() {
        Err(runtime) => format!(
            "the window was not created because the WebView runtime was not found: {runtime}"
        ),
        Ok(_) => format!("the window was not created — the runtime does not know that window: {e}"),
    })
}

/// Open one restored popout window — the saved placement ([`land_popout`]; none = the label's default) · maximize · the first placement record. The window must already be in the model (the record writes into that entry).
fn open_popout(
    app: &AppHandle,
    label: &str,
    attrs: WindowAttrs,
    settings: &SettingsWindows,
) -> Result<(), String> {
    let saved = land_popout(label, attrs.bounds, settings, &desk(app));
    let built = crate::pc::windows::popout::build_runtime_window(
        app,
        label,
        saved.map(first_place),
        attrs.zoom,
    )?;
    // If the saved size is narrower than the minimum width, the first minimum-size report widens and pulls it in (TRD S26-window-chrome §7-7 · D14).
    crate::pc::chrome::mark_opening(app, label);
    let window = built.as_ref().window();
    if let Some((bounds, at)) = saved {
        place(&window, bounds, at);
    }
    // It is a hidden window, so the maximize is deferred to the first-paint show ([`DeferredMaximize`] · [`show_placed`]).
    if attrs.maximized {
        match app.try_state::<DeferredMaximize>() {
            Some(deferred) => {
                deferred.defer(label, true);
            }
            None => tracing::warn!(
                module = "state",
                label,
                "the deferred maximize table is not registered, so that window's maximize is not applied"
            ),
        }
    }
    record(&window);
    queue_model_zoom(app, label, |_, _| {});
    crate::pc::windows::first_paint::hold_window(&built);
    Ok(())
}

// The popout builder's first placement — the logical position · size resolved with the chosen monitor's scale factor; the exact placement is set by [`place`] after creation (the `at` argument of `build_runtime_window`).
pub(crate) fn first_place(
    (bounds, at): (WindowBounds, Landing),
) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    (
        LogicalPosition::new(f64::from(at.x) / at.scale, f64::from(at.y) / at.scale),
        LogicalSize::new(bounds.w(), bounds.h()),
    )
}

/// Gives the window's page `zoom` (`WindowAttrs::zoom`). Every path that brings up a window of the tab model calls it while the window is hidden: main ([`open_static`]), each built pop-out (`popout::build_window`), a prewarmed one taken into use (`popout::place_claimed`). The runtime answers `Ok` also when the engine refused.
// ADR-0578
pub(crate) fn apply_zoom(window: &WebviewWindow, zoom: Zoom) {
    if let Err(e) = window.set_zoom(zoom.factor()) {
        tracing::warn!(module = "state", label = window.label(), percent = zoom.percent(), error = %e, "could not apply the window zoom");
    }
}

/// Queues one main-thread job: window `label` gets the zoom its entry in the model has when the job runs, then `then` is called — nothing if the window or its entry is missing. Do not call it holding any lock (on the main thread it runs on the spot).
/// - Read inside the job, so of two zoom changes the later one stands whichever job runs last.
/// - A path that brings up or places a window already in the model calls it after its own [`apply_zoom`], before the window is held or shown: a zoom set meanwhile found no window yet, or was overwritten by the one that path had copied before. A window that enters the model after its build needs none: its zoom cannot be set earlier, and a new one whose entry gets another zoom than it was built with is told by `WindowHost::apply_zoom`.
// ADR-0578
pub(crate) fn queue_model_zoom(
    app: &AppHandle,
    label: &str,
    then: impl FnOnce(&Window, WindowAttrs) + Send + 'static,
) {
    let handle = app.clone();
    let owned = label.to_owned();
    let queued = app.run_on_main_thread(move || {
        let Some(webview) = handle.get_webview_window(&owned) else {
            return;
        };
        let attrs = handle
            .try_state::<LayoutState>()
            .and_then(|layout| layout.0.lock().ok()?.window_attrs(&owned).ok());
        let Some(attrs) = attrs else {
            return;
        };
        apply_zoom(&webview, attrs.zoom);
        then(&webview.as_ref().window(), attrs);
    });
    if let Err(e) = queued {
        tracing::warn!(module = "state", label, error = %e, "window zoom — could not hand to the main thread");
    }
}

/// [`queue_model_zoom`], and its page is told (`window:frame`). A minimized window's page is told when it comes back ([`record`]).
// ADR-0578
pub(crate) fn apply_model_zoom(app: &AppHandle, label: &str) {
    queue_model_zoom(app, label, |window, attrs| {
        let minimized = window.is_minimized().unwrap_or(false);
        crate::pc::commands::tab_drop::push_window_frame(window, minimized, attrs);
    });
}

pub(crate) fn place(window: &Window, bounds: WindowBounds, at: Landing) {
    let label = window.label();
    // Position first, size after: tao resolves a logical size with the scale factor the window has at that moment (`set_inner_size`), and that scale factor changes in WM_DPICHANGED handling — setting the size after resolves it with the arrival monitor's scale factor. tauri-plugin-window-state changed to this order too, because the version setting size first made the size jump on a monitor with a different scale factor (plugins-workspace #2583).
    // [unverified — GUI] whether WM_DPICHANGED is handled inside the position setter (including whether it reaches a hidden window); if it comes late, tao re-measures the size then and on Windows 11 the OS-suggested rectangle is applied as is, so it may be off by a few px from the saved position · size.
    if let Err(e) = window.set_position(PhysicalPosition::new(at.x, at.y)) {
        tracing::warn!(module = "state", label, error = %e, "could not apply the saved window position");
    }
    if let Err(e) = window.set_size(LogicalSize::new(bounds.w(), bounds.h())) {
        tracing::warn!(module = "state", label, error = %e, "could not apply the saved window size");
    }
}

// Call it after applying the normal placement — tao's position setter lowers the maximize marker (F8). `false` = could not be applied.
fn maximize(window: &Window) -> bool {
    match window.maximize() {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(module = "state", label = window.label(), error = %e, "could not apply the saved maximize");
            false
        }
    }
}

// Apply the original-size desire — `false` = could not be applied.
fn unmaximize(window: &Window) -> bool {
    match window.unmaximize() {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(module = "state", label = window.label(), error = %e, "could not apply the original size desire");
            false
        }
    }
}

/// Takes a visible window that is not minimized into full screen, inside one main-thread job: `Moved` and `Resized` come after the job and read the window as it is then, so [`record`] writes nothing of the steps in between.
// ADR-0580
pub(crate) fn enter_full_screen(window: &Window) -> tauri::Result<()> {
    // Entered from maximized the normal place is lost for good (measured).
    if window.is_maximized()? {
        window.unmaximize()?;
    }
    window.set_fullscreen(true)?;
    // Else tauri's resize strip takes the presses on the top 4 px.
    window.set_resizable(false)
}

/// Leaves full screen: the place and size from before it, maximized again if `maximized`. Only for a window that is not minimized; inside one main-thread job, as [`enter_full_screen`]. The minimum size a report brought meanwhile is applied by the `Resized` that follows (`crate::pc::chrome::on_resized`).
// ADR-0580
pub(crate) fn leave_full_screen(window: &Window, maximized: bool) -> tauri::Result<()> {
    // It shows a hidden window; the setter after it hides that one again (tao 0.35.3 `SetWindowPlacement`, then `apply_diff` — source reading).
    window.set_fullscreen(false)?;
    window.set_resizable(true)?;
    if maximized {
        window.maximize()?;
    }
    Ok(())
}

/// Before window `window` is placed anew: if it is in full screen, leaves it to its normal place (a minimized one is unminimized for that), as a main-thread job that is not waited for — the setters after it take effect after it, as after [`crate::pc::chrome::lift_min`]. Do not call it holding any lock.
// ADR-0580
fn leave_full_screen_first(app: &AppHandle, window: &Window) {
    let owned = window.clone();
    let queued = app.run_on_main_thread(move || {
        let leave = || {
            if !owned.is_fullscreen()? {
                return Ok(());
            }
            // Left while minimized, the window is shown without its normal style: tao 0.35.3 `apply_diff` writes none then.
            if owned.is_minimized()? {
                owned.unminimize()?;
            }
            leave_full_screen(&owned, false)
        };
        if let Err(e) = leave() {
            tracing::warn!(module = "state", label = owned.label(), error = %e, "could not leave full screen before placing the window");
        }
    });
    if let Err(e) = queued {
        tracing::warn!(module = "state", label = window.label(), error = %e, "leave full screen — could not hand to the main thread");
    }
}

// ── Placement application that returns results — the docking window port's part (TRD S21-slot-docking edition 5.8 §1-2 「apply service」) ──────────
// [`place`] only logs failures — boot · restore have nothing more to do there. Docking must know which step could not be applied, to withdraw the new window or answer that the move failed, so each setter returns a result; same order, position → size (reason = [`place`]).

/// The two window setters — a seam cut so [`move_steps`] can be tested without a window. Position = physical outer top-left · size = logical inner (module header).
pub(crate) trait Setters {
    fn set_position(&self, x: i32, y: i32) -> Result<(), String>;
    fn set_size(&self, w: f64, h: f64) -> Result<(), String>;
}

impl Setters for Window {
    fn set_position(&self, x: i32, y: i32) -> Result<(), String> {
        Window::set_position(self, PhysicalPosition::new(x, y)).map_err(|e| e.to_string())
    }

    fn set_size(&self, w: f64, h: f64) -> Result<(), String> {
        Window::set_size(self, LogicalSize::new(w, h)).map_err(|e| e.to_string())
    }
}

/// Position → size — ★stop at the first failure★ and return that step. A step that is `None` is skipped.
pub(crate) fn move_steps(
    window: &impl Setters,
    pos: Option<(i32, i32)>,
    size: Option<(f64, f64)>,
) -> Result<(), MoveFailed> {
    if let Some((x, y)) = pos {
        window.set_position(x, y).map_err(|error| MoveFailed {
            step: MoveStep::Position,
            error,
        })?;
    }
    if let Some((w, h)) = size {
        window.set_size(w, h).map_err(|error| MoveFailed {
            step: MoveStep::Size,
            error,
        })?;
    }
    Ok(())
}

/// The Tauri implementation of the window port `move_window` (contract = `layout::apply::WindowHost`). A position overlapping no monitor skips that step — a window that is up is not moved to the default placement.
pub(crate) fn move_window(
    app: &AppHandle,
    label: &str,
    at: &WindowPlace,
) -> Result<(), MoveFailed> {
    let Some(window) = app.get_webview_window(label) else {
        return Err(MoveFailed {
            step: MoveStep::Position,
            error: "no window to move".to_string(),
        });
    };
    let window = window.as_ref().window();
    let size = usable_size(at.size);
    let pos = match at.pos {
        Some(_) => {
            let landing_size = size
                .or_else(|| kept_size(app, &window, label))
                .unwrap_or(POPOUT_DEFAULT_SIZE);
            resolve_place(label, at, landing_size, &monitors(app), Fallback::StayPut)
                .map(|(_, landing)| (landing.x, landing.y))
        }
        None => None,
    };
    sized_by_shell(app, label, || {
        if pos.is_some() || size.is_some() {
            leave_full_screen_first(app, &window);
        }
        move_steps(&window, pos, size)
    })
}

/// Runs `give`, in which the shell gives window `label` a size, and reads what the window got: none of it counts as a person's resize (`crate::layout::settings_window`). Only a settings window is marked and read. ★Every setter that gives a pop-out already in the model another size runs in here★ (a new one's first read counts as the shell's by itself); undoing a maximize and leaving full screen do not, for they return to a size already known. What the window got is not read while its maximize is deferred ([`record`]): the next read at normal state counts then. Do not call it holding any lock.
// ADR-0587
pub(crate) fn sized_by_shell<T>(app: &AppHandle, label: &str, give: impl FnOnce() -> T) -> T {
    let mark = |on: bool| {
        app.try_state::<LayoutState>()
            .is_some_and(|layout| sync::lock(&layout.0).set_shell_sizing(label, on))
    };
    let settings = mark(true);
    let given = give();
    if settings {
        // Off the main thread the setters are only queued; this read waits for them.
        if let Some(window) = app.get_webview_window(label) {
            record(&window.as_ref().window());
        }
    }
    mark(false);
    given
}

// The size (logical) used to measure overlap for a move that chose no size — the window's size after the move. The popout default size would decide a smaller window overlaps and place it off-screen. The model's normal-placement size comes first (a maximized window's getter gives the maximized size, but the position setter lowers the maximize and it returns to normal size — F8); not in the model → the current inner size. The layout lock only reads the value and releases it at once — the getter is outside it (module header).
fn kept_size(app: &AppHandle, window: &Window, label: &str) -> Option<(f64, f64)> {
    if let Some(layout) = app.try_state::<LayoutState>() {
        let modeled = sync::lock(&layout.0)
            .window_attrs(label)
            .ok()
            .and_then(|attrs| attrs.bounds);
        if let Some(bounds) = modeled {
            return Some((bounds.w(), bounds.h()));
        }
    }
    let scale = window.scale_factor().ok()?;
    let size = window.inner_size().ok()?;
    saved_bounds(0, 0, size.width, size.height, scale).map(|b| (b.w(), b.h()))
}

// Apply the normal placement and maximize to main — contract: `RestoreWindows::place_main` (boot ⑧ takes the same path). `prepare` = what moves or resizes the window ahead of the placement; it runs once the maximize desire is written, else its `Moved` · `Resized` are recorded over the copy's place and maximize (ADR-0580). If visibility cannot be read treat it as visible — if deferred on a visible window, the maximize does not happen until the show path is called again.
fn place_main(
    app: &AppHandle,
    window: &Window,
    prepare: impl FnOnce(),
    at: Option<(WindowBounds, Landing)>,
    maximized: bool,
) {
    let place_at = || {
        prepare();
        if let Some((bounds, at)) = at {
            place(window, bounds, at);
        }
    };
    let deferred = app.try_state::<DeferredMaximize>();
    if !maximized {
        // Clear the desire first so the `Moved` · `Resized` emitted by the placement application below are recorded ([`record`]); whatever value the earlier desire had, the copy wins.
        if deferred.is_some_and(|deferred| deferred.take(MAIN_WINDOW_LABEL).is_some()) {
            tracing::debug!(
                module = "state",
                "the copy's main is not maximized, so the recorded maximize desire is cleared"
            );
        }
        place_at();
        // [unverified — GUI] if a hidden main is maximized, tao's unmaximize (`SW_RESTORE`) shows and hides the window (same path as maximize — [`DeferredMaximize`]).
        if matches!(window.is_maximized(), Ok(true)) {
            if let Err(e) = window.unmaximize() {
                tracing::warn!(module = "state", error = %e, "could not undo main's maximize to match the copy");
            }
        }
        return;
    }
    let hidden = matches!(window.is_visible(), Ok(false));
    match deferred {
        Some(deferred) if hidden => {
            let seen = deferred.defer(MAIN_WINDOW_LABEL, true);
            place_at();
            // If after reading visibility the tray 「Show」 cut in and already applied the deferred maximize, the position setter after that lowered it (F8) — for a main that became visible apply it here and clear the deferral; if that show comes after this, the deferral stays and that side applies it. If it could not be applied keep the deferral (same reason as [`DeferredMaximize::apply`]).
            if matches!(window.is_visible(), Ok(true)) && maximize(window) {
                deferred.take_if_unchanged(MAIN_WINDOW_LABEL, seen);
            }
        }
        Some(deferred) => {
            deferred.apply_now(MAIN_WINDOW_LABEL, place_at, || maximize(window));
        }
        None => {
            place_at();
            maximize(window);
        }
    }
}

/// Called by the show path after it shows the window and also unminimizes it (`unminimize`) — if that window has a maximize desire, apply it (true = maximize · false = original size; out of full screen first — ADR-0580) and record the current placement ([`DeferredMaximize`]); this fills in the placement not recorded while the desire existed. If it could not be applied keep the desire and do not record ([`DeferredMaximize::apply`]); no desire → no-op.
/// Do not call it before the unminimize: tao 0.35.3 lowers the maximize flag of a minimized window, so applying the original size does nothing but clear the desire, and the later unminimize (`SW_RESTORE`) goes back to the pre-minimize maximize and loses the desire (TRD S26-window-chrome §6-2 ⓑ).
// TRD S26-window-chrome §5-2 「every show branch applies the deferred maximize」
pub fn apply_deferred_maximize(window: &Window) {
    if window
        .app_handle()
        .try_state::<DeferredMaximize>()
        .is_some_and(|deferred| {
            deferred.apply(window.label(), |maximized| {
                if matches!(window.is_fullscreen(), Ok(true)) {
                    return leave_full_screen(window, maximized)
                        .inspect_err(|e| {
                            tracing::warn!(module = "state", label = window.label(), error = %e, "could not leave full screen for the deferred size");
                        })
                        .is_ok();
                }
                if maximized {
                    maximize(window)
                } else {
                    unmaximize(window)
                }
            })
        })
    {
        record(window);
    }
}

/// Write the maximize state a window-state command (`window.maximize` · `window.unmaximize`) on a non-visible window wants — it overrides what was written earlier; the path that shows that window applies it with [`apply_deferred_maximize`] (TRD S26-window-chrome §5-2). Table not registered → nothing.
pub(crate) fn defer_maximize(app: &AppHandle, label: &str, maximized: bool) {
    match app.try_state::<DeferredMaximize>() {
        Some(deferred) => {
            deferred.defer(label, maximized);
        }
        None => tracing::warn!(
            module = "state",
            label,
            "the deferred maximize table is not registered, so that window's maximize desire is not recorded"
        ),
    }
}

/// Clear the maximize desire that was written (no-op if none) — called by the window-state command for a window whose OS window already is or is about to be at that size (TRD S26-window-chrome §5-2 「if it is already that size, clear the desire」).
pub(crate) fn drop_deferred_maximize(app: &AppHandle, label: &str) {
    if let Some(deferred) = app.try_state::<DeferredMaximize>() {
        deferred.take(label);
    }
}

/// Show for the first time a window built hidden with its placement applied — the first-paint show (`crate::pc::windows::first_paint`). With a true maximize desire, show it straight as maximized without a normal-size frame (platform `restore_placement` — the current normal placement is set as the placement to return to) and record the placement; if that show fails (including outside Windows), maximize after a normal show — the tray show's path, so a normal-size frame is seen once. With a false desire, show normally then apply the original size ([`apply_deferred_maximize`]). Call it on the main thread. It shows and activates.
/// A window to be shown maximized must be built with the focus-taking builder (`focused(true)`): Tauri `show` (raw Win32 show, then matching the tao visibility flag) emits `SW_SHOWNOACTIVATE` for a window built without focus (tao 0.35.3 `window_state.rs` `apply_diff` — the code clearing that marker only reaches the copy, so it stays · source reading), which can undo the maximize like `SW_SHOWNORMAL` [unverified]. Every window shown by this path (main of a visible boot · restored popouts · popouts the window port built as active) was built with the focus-taking builder.
pub(crate) fn show_placed(window: &Window) {
    let label = window.label();
    let app = window.app_handle();
    let deferred = app.try_state::<DeferredMaximize>();
    let seen = deferred
        .as_ref()
        .and_then(|deferred| deferred.wish(label))
        .filter(|wish| wish.maximized);
    if let Some(seen) = seen {
        match show_maximized(window) {
            Ok(()) => {
                crate::pc::windows::ui_windows::note_shown(app, label, true);
                // Match the tao visibility flag — left false, the next flag setter hides the window and the tray hide does nothing (with no changed flag tao 0.35.3 `apply_diff` returns early · source reading).
                if let Err(e) = window.show() {
                    tracing::warn!(module = "state", label, error = %e, "could not sync the visible flag of a window shown maximized");
                }
                if deferred.is_some_and(|deferred| deferred.take_if_unchanged(label, seen)) {
                    record(window);
                }
                return;
            }
            Err(e) => tracing::warn!(
                module = "state",
                label,
                "could not show it maximized right away — showing it normal, then maximizing: {e}"
            ),
        }
    }
    if let Err(e) = window.show() {
        tracing::warn!(module = "state", label, error = %e, "could not show the hidden window");
        return;
    }
    crate::pc::windows::ui_windows::note_shown(app, label, true);
    apply_deferred_maximize(window);
}

// Take the hidden window's current outer rectangle (physical screen coordinates) as the normal placement and show it maximized.
fn show_maximized(window: &Window) -> Result<(), String> {
    let at = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let normal = engram_dashboard_platform::window::PhysRect {
        x: at.x,
        y: at.y,
        width: i32::try_from(size.width).map_err(|e| e.to_string())?,
        height: i32::try_from(size.height).map_err(|e| e.to_string())?,
    };
    engram_dashboard_platform::window::restore_placement(window, normal, true, true)
        .map_err(|e| e.to_string())
}

/// The window was destroyed (`WindowEvent::Destroyed`) — clear its deferred maximize. A popout label is not reused so a left one would not apply to another window, but uncleared the set grows with every window created hidden and withdrawn.
pub fn forget_deferred_maximize(app: &AppHandle, label: &str) {
    if app
        .try_state::<DeferredMaximize>()
        .is_some_and(|deferred| deferred.take(label).is_some())
    {
        tracing::debug!(
            module = "state",
            label,
            "the window was destroyed before the deferred maximize was applied"
        );
    }
}

/// The OS window port for runtime restore acceptance — the Tauri implementation (TRD S21-storage §6-7 ② ④). It does not use the boot-only [`restore_windows`] · [`open_restored_popouts`]; it shares only placement decision ([`crate::state::landing::locate`]) and application ([`place`]).
pub struct TauriRestoreWindows {
    app: AppHandle,
}

impl TauriRestoreWindows {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn window(&self, label: &str) -> Option<Window> {
        let window = self.app.get_webview_window(label);
        if window.is_none() {
            tracing::debug!(
                module = "state",
                label,
                "no window, so the restored position · visibility are not applied"
            );
        }
        window.map(|window| window.as_ref().window())
    }
}

impl RestoreWindows for TauriRestoreWindows {
    fn app_has_focus(&self) -> bool {
        foreground_is_ours(&self.app)
    }

    fn monitors(&self) -> Vec<MonitorArea> {
        monitors(&self.app)
    }

    fn desk(&self) -> Desk {
        desk(&self.app)
    }

    fn open_hidden(
        &self,
        label: &str,
        at: Option<(WindowBounds, Landing)>,
        maximized: bool,
        zoom: Zoom,
    ) -> Result<(), String> {
        let deferred = if maximized {
            let deferred = self.app.try_state::<DeferredMaximize>();
            match deferred {
                Some(deferred) => {
                    let seen = deferred.defer(label, true);
                    Some((deferred, seen))
                }
                None => {
                    tracing::debug!(
                        module = "state",
                        label,
                        "the deferred maximize table is not registered, so that window's maximize is not applied"
                    );
                    None
                }
            }
        } else {
            None
        };
        let built = match crate::pc::windows::popout::build_runtime_window(
            &self.app,
            label,
            at.map(first_place),
            zoom,
        ) {
            Ok(built) => built,
            Err(e) => {
                if let Some((deferred, _)) = deferred {
                    deferred.take(label);
                }
                return Err(e);
            }
        };
        // Whether to show is decided after putting it into the model ([`RestoreWindows::set_shown`]) — first-paint notifications that arrived before that are held.
        crate::pc::windows::first_paint::hold_window_unarmed(&built);
        // If the copy's size is narrower than the minimum width, the first minimum-size report widens and pulls it in (TRD S26-window-chrome §7-7 · D14).
        crate::pc::chrome::mark_opening(&self.app, label);
        let window = built.as_ref().window();
        if let Some((bounds, at)) = at {
            place(&window, bounds, at);
            // If after creating it the tray 「Show」 cut in and already applied the deferred maximize, the position setter just now lowered it (F8) — apply it again to a window that became visible (same reason as `place_main`); if that show comes after this, the deferral stays and that side applies it.
            if maximized && matches!(window.is_visible(), Ok(true)) && maximize(&window) {
                if let Some((deferred, seen)) = &deferred {
                    deferred.take_if_unchanged(label, *seen);
                }
            }
        }
        Ok(())
    }

    fn visibility(&self, label: &str) -> Option<bool> {
        let window = self.app.get_webview_window(label)?;
        Some(window.is_visible().unwrap_or_else(|e| {
            tracing::debug!(
                module = "state",
                label,
                error = %e,
                "could not read whether the window is visible — treating it as visible"
            );
            true
        }))
    }

    fn place_main(&self, at: Option<(WindowBounds, Landing)>, maximized: bool, zoom: Zoom) {
        if let Some(webview) = self.app.get_webview_window(MAIN_WINDOW_LABEL) {
            apply_zoom(&webview, zoom);
        }
        if let Some(window) = self.window(MAIN_WINDOW_LABEL) {
            // If the copy's main width is narrower than the minimum width, widen and pull it in (TRD S26-window-chrome §7-7 · D14 · PRD AC34 「copy accept」): main is not rebuilt, so its page does not report again while its minimum stays (another zoom changes it) and the OS minimum size it already has grows a narrow placement keeping the left end fixed — so lift that minimum size before the placement; the opening mark after the placement widens and pulls in with the value it already holds, then applies again. Hand off the lift job before the placement setter — both take effect in the order handed to the main-thread queue (`crate::pc::chrome::lift_min`).
            let prepare = || {
                leave_full_screen_first(&self.app, &window);
                crate::pc::chrome::lift_min(&self.app, MAIN_WINDOW_LABEL);
            };
            place_main(&self.app, &window, prepare, at, maximized);
            crate::pc::chrome::mark_opening(&self.app, MAIN_WINDOW_LABEL);
            queue_model_zoom(&self.app, MAIN_WINDOW_LABEL, |_, _| {});
        }
    }

    fn set_shown(&self, label: &str, shown: bool) {
        let Some(window) = self.window(label) else {
            return;
        };
        crate::pc::windows::ui_windows::with_usage_visibility(&self.app, |usage| {
            crate::pc::windows::ui_windows::for_each_ui_window(
                [label],
                shown,
                usage,
                |_| false,
                |_| {},
                |label| {
                    // The show comes after first paint — that show applies the deferred maximize too ([`show_placed`]).
                    if shown {
                        crate::pc::windows::first_paint::reveal_held(&self.app, label);
                        return true;
                    }
                    crate::pc::windows::first_paint::cancel_hold(&self.app, label);
                    match window.hide() {
                        Ok(()) => {
                            crate::pc::windows::ui_windows::note_shown(&self.app, label, false);
                            true
                        }
                        Err(e) => {
                            tracing::warn!(module = "state", label, error = %e, "could not hide the restored window");
                            false
                        }
                    }
                },
            );
        });
    }

    fn record_placement(&self, label: &str) {
        if let Some(window) = self.window(label) {
            record(&window);
        }
    }

    fn focus(&self, label: &str) {
        if let Some(window) = self.window(label) {
            if let Err(e) = window.set_focus() {
                tracing::debug!(module = "state", label, error = %e, "could not give focus to the window after the restore");
            }
        }
    }

    fn destroy(&self, label: &str) -> Result<(), String> {
        crate::pc::windows::popout::try_destroy_window(&self.app, label)
    }

    fn require_built(&self) -> Result<(), String> {
        crate::pc::windows::ui_host::require_built(&self.app)
    }
}

// Does our process hold the foreground window now — only then does tao's focus-giving stand without a fake Alt (`force_window_active` fires Alt only when `SetForegroundWindow` is refused — tao 0.35.3).
// On Windows do not use the window's focus getter (`is_focused`): wry 0.55.1 hands focus to the webview on every `WM_SETFOCUS` of the window (`MoveFocus`), so the window at once gets `WM_KILLFOCUS` and tao 0.35.3's value (`is_active && is_focused`) is `false` while the webview holds keyboard focus; tauri-runtime-wry 2.11.3 therefore makes the window's focus events from the webview's GotFocus · LostFocus rather than tao. [unverified — GUI; source reading]
// On other OSes that getter is used as is — when the OS layer says it has no means to answer (`None`) [unverified — that branch does not run on Windows]. The OS branch lives in the OS-layer crate (ADR-0266 — no `#[cfg(windows)]` in the shell).
pub(crate) fn foreground_is_ours(app: &AppHandle) -> bool {
    engram_dashboard_platform::window::foreground_is_current_process().unwrap_or_else(|| {
        app.webview_windows()
            .values()
            .any(|window| matches!(window.is_focused(), Ok(true)))
    })
}

fn whole_monitor(m: &tauri::Monitor) -> MonitorArea {
    MonitorArea {
        x: m.position().x,
        y: m.position().y,
        w: m.size().width,
        h: m.size().height,
        scale: m.scale_factor(),
    }
}

pub(crate) fn monitors(app: &AppHandle) -> Vec<MonitorArea> {
    match app.available_monitors() {
        Ok(list) => list.iter().map(whole_monitor).collect(),
        Err(e) => {
            tracing::warn!(
                module = "state",
                error = %e,
                "could not read the monitor list — discarding all saved window positions"
            );
            Vec::new()
        }
    }
}

/// The monitors with their work areas, and the border of our windows. The border is read from any of them at normal size, for its logical size is the same in each; with none (every one maximized or in full screen) it is 0, and the visible window then stands half a border off. Call it holding no lock.
pub(crate) fn desk(app: &AppHandle) -> Desk {
    let list = app.available_monitors().unwrap_or_else(|e| {
        tracing::warn!(module = "state", error = %e, "could not read the monitor list — a settings window opens at the default position");
        Vec::new()
    });
    let primary = app.primary_monitor().ok().flatten();
    Desk {
        primary: primary
            .and_then(|primary| list.iter().position(|m| m.position() == primary.position()))
            .unwrap_or(0),
        displays: list
            .iter()
            .map(|m| {
                let work = m.work_area();
                Display {
                    monitor: whole_monitor(m),
                    work: MonitorArea {
                        x: work.position.x,
                        y: work.position.y,
                        w: work.size.width,
                        h: work.size.height,
                        scale: m.scale_factor(),
                    },
                }
            })
            .collect(),
        frame: app
            .webview_windows()
            .into_iter()
            .filter(|(label, _)| label == MAIN_WINDOW_LABEL || is_popup_label(label))
            .find_map(|(_, window)| frame_of(&window.as_ref().window()))
            .unwrap_or_default(),
    }
}

fn frame_of(window: &Window) -> Option<(f64, f64)> {
    let normal = !window.is_minimized().ok()?
        && !window.is_maximized().ok()?
        && !window.is_fullscreen().ok()?;
    let scale = window.scale_factor().ok()?;
    let (outer, inner) = (window.outer_size().ok()?, window.inner_size().ok()?);
    let border = |outer: u32, inner: u32| f64::from(outer.saturating_sub(inner)) / scale;
    (normal && scale > 0.0).then(|| {
        (
            border(outer.width, inner.width),
            border(outer.height, inner.height),
        )
    })
}

/// Window `over` as a settings window is asked from it; `normal` = its normal place in the model. Call it holding no lock.
pub(crate) fn asking(app: &AppHandle, over: Option<&str>, normal: Option<WindowBounds>) -> Asking {
    let unseen = normal.map_or(Asking::Nowhere, Asking::Unseen);
    let Some(window) = over.and_then(|label| app.get_webview_window(label)) else {
        return unseen;
    };
    let read = || {
        if !window.is_visible()? || window.is_minimized()? {
            return Ok(unseen);
        }
        let (at, size) = (window.outer_position()?, window.outer_size()?);
        let rect = PhysicalRect {
            x: f64::from(at.x),
            y: f64::from(at.y),
            w: f64::from(size.width),
            h: f64::from(size.height),
        };
        Ok::<_, tauri::Error>(if window.is_maximized()? || window.is_fullscreen()? {
            Asking::Filling(rect)
        } else {
            Asking::Shown(rect)
        })
    };
    read().unwrap_or_else(|e| {
        tracing::warn!(module = "state", label = window.label(), error = %e, "could not read the window the settings are asked from — using its last normal position");
        unseen
    })
}

/// One set of window getters. `None` if the minimized · maximized · full screen state cannot be read (do not record — the placement during minimize would be recorded as the normal placement). Call it holding no lock.
fn read(window: &Window) -> Option<WindowPlacement> {
    let label = window.label();
    let flags = window
        .is_minimized()
        .and_then(|minimized| Ok((minimized, window.is_maximized()?, window.is_fullscreen()?)));
    let (minimized, maximized, fullscreen) = match flags {
        Ok(flags) => flags,
        Err(e) => {
            tracing::debug!(
                module = "state",
                label,
                error = %e,
                "could not read whether the window is minimized · maximized · full screen — not recording this position"
            );
            return None;
        }
    };
    let (scale, bounds) = (|| {
        let scale = window.scale_factor()?;
        let at = window.outer_position()?;
        let size = window.inner_size()?;
        let bounds = saved_bounds(at.x, at.y, size.width, size.height, scale);
        Ok::<_, tauri::Error>((scale, bounds))
    })()
    .unwrap_or_else(|e| {
        tracing::debug!(
            module = "state",
            label,
            error = %e,
            "could not read the window position · size — not recording this position"
        );
        (1.0, None)
    });
    Some(WindowPlacement {
        minimized,
        maximized,
        fullscreen,
        scale,
        bounds,
    })
}

/// Record one window's current placement in that label's entry of the layout model. A label not in the model (a late event after close · a new window before it entered the model) is dropped — a popout label is not reused, so it is never wrongly recorded on another window (`PopupCounter`); a window whose maximize is deferred is not recorded either ([`DeferredMaximize`]). The rules (minimize · maximize · full screen) are in `observe` of [`WindowAttrs`]. If recorded, after releasing the lock push that window's window fact (`window:frame`) only when it changes (`pc::commands::tab_drop::push_window_frame`).
pub fn record(window: &Window) {
    let label = window.label();
    let app = window.app_handle();
    if app
        .try_state::<DeferredMaximize>()
        .is_some_and(|deferred| deferred.is_pending(label))
    {
        tracing::debug!(
            module = "state",
            label,
            "the maximize is deferred until shown, so this position is not recorded"
        );
        return;
    }
    let Some(seen) = read(window) else {
        return;
    };
    let Some(layout) = app.try_state::<LayoutState>() else {
        tracing::debug!(
            module = "state",
            label,
            "the layout state is not registered, so the window position is not recorded"
        );
        return;
    };
    // Called on every event while a window is being dragged — the poisoned-lock log is kept at debug (the other writer of that lock already logs it loudly).
    let Ok(mut mgr) = layout.0.lock() else {
        tracing::debug!(
            module = "state",
            label,
            "the layout lock is poisoned, so the window position is not recorded"
        );
        return;
    };
    let attrs = match mgr.observe_window_placement(label, seen) {
        Ok(()) => mgr.window_attrs(label).ok(),
        Err(e) => {
            tracing::debug!(module = "state", label, error = %e, "the position of a window not in the model — discarding it");
            None
        }
    };
    // Push after releasing the layout lock — pushing window facts calls getters.
    // TRD S21-slot-docking §3-8
    drop(mgr);
    if let Some(attrs) = attrs {
        crate::pc::commands::tab_drop::push_window_frame(window, seen.minimized, attrs);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::layout::ViewManager;
    use crate::settings::SettingsService;
    use crate::state::landing::tests::{landing, rect, PRIMARY, RIGHT};
    use crate::theme::{EffectiveThemes, ThemeWindows, UiSettingsPayload, DEFAULT_THEME};
    use crate::ui_theme::UiTheme;

    // ── ⑨ Opening restored popouts ──

    fn layout_with_popouts(labels: &[&str]) -> LayoutState {
        let mut mgr = ViewManager::new();
        for label in labels {
            mgr.create_window(label).unwrap();
        }
        LayoutState(Arc::new(std::sync::Mutex::new(mgr)))
    }

    #[test]
    fn popouts_open_in_issue_order_with_their_attributes() {
        let layout = layout_with_popouts(&["slot-popup-10", "slot-popup-2"]);
        let normal = rect(-1920.0, 40.0, 720.0, 500.0);
        {
            let mut mgr = layout.0.lock().unwrap();
            for (maximized, at) in [(false, normal), (true, rect(-1928.0, -8.0, 1920.0, 1040.0))] {
                let seen = WindowPlacement {
                    minimized: false,
                    maximized,
                    fullscreen: false,
                    scale: 1.0,
                    bounds: Some(at),
                };
                mgr.observe_window_placement("slot-popup-2", seen).unwrap();
            }
            mgr.set_window_zoom("slot-popup-2", Zoom::nearest(250))
                .unwrap();
        }

        let mut opened = Vec::new();
        let removed = open_restored_popouts(
            &layout,
            &|| false,
            &mut popouts(|label, attrs| {
                assert!(layout.0.try_lock().is_ok(), "opened outside the lock");
                opened.push((label.to_string(), attrs));
                Ok(())
            }),
        );

        assert!(removed.is_empty());
        let labels: Vec<&str> = opened.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["slot-popup-2", "slot-popup-10"]);
        assert_eq!(opened[0].1.bounds, Some(normal));
        assert!(opened[0].1.maximized);
        assert_eq!(opened[0].1.zoom.percent(), 250);
        assert_eq!(opened[1].1, WindowAttrs::default());
    }

    #[test]
    fn a_popout_that_fails_to_open_is_removed_from_the_model() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2"]);
        {
            let mut mgr = layout.0.lock().unwrap();
            for (label, id) in [("slot-popup-1", 1), ("slot-popup-2", 2)] {
                let view = mgr.windows[label].active;
                let slot = crate::layout::tree::first_slot_id(&mgr.views[&view].layout);
                let content = crate::layout::SlotContent::Terminal {
                    terminal_id: uuid::Uuid::from_u128(id),
                    shell: engram_dashboard_protocol::ShellKind::Cmd,
                };
                mgr.set_slot_content(view, slot, content).unwrap();
            }
            mgr.note_closed_terminals();
        }
        let version = layout.0.lock().unwrap().version;

        let removed = open_restored_popouts(
            &layout,
            &|| false,
            &mut popouts(|label, _| {
                if label == "slot-popup-1" {
                    Err("window creation failed (test)".into())
                } else {
                    Ok(())
                }
            }),
        );

        assert_eq!(removed, ["slot-popup-1"]);
        let mut mgr = layout.0.lock().unwrap();
        let mut windows = mgr.list_windows();
        windows.sort();
        assert_eq!(windows, [MAIN_WINDOW_LABEL, "slot-popup-2"]);
        assert!(
            mgr.version > version,
            "the removal is a layout change, so the writer picks it up"
        );
        // ADR-0603: the resync that follows the build closes no terminal — nobody closed the window.
        assert!(!mgr.note_closed_terminals());
        // `Destroyed` never arrives for a window that could not be opened — the number is released right away and the next new window gets it (TRD S26-window-chrome §4-1).
        assert!(mgr.closing_numbers().is_empty());
        mgr.create_window("slot-popup-3").unwrap();
        assert_eq!(mgr.windows["slot-popup-3"].number, 2);
        mgr.assert_number_invariants();
    }

    // ADR-0443 decision 9: a build cut by quit must not drop the saved popouts from the layout the saver writes at exit. The flag turns true only once the removal holds the layout lock — the Quit that lands after every open and before the removal.
    #[test]
    fn exiting_set_after_the_opens_keeps_the_failed_popouts_in_the_model() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2"]);
        let version = layout.0.lock().unwrap().version;
        let exiting = || layout.0.try_lock().is_err();

        let removed = open_restored_popouts(
            &layout,
            &exiting,
            &mut popouts(|_, _| Err("window creation failed during exit (test)".into())),
        );

        assert!(removed.is_empty());
        let mgr = layout.0.lock().unwrap();
        let mut windows = mgr.list_windows();
        windows.sort();
        assert_eq!(windows, [MAIN_WINDOW_LABEL, "slot-popup-1", "slot-popup-2"]);
        assert_eq!(mgr.version, version, "no layout change");
    }

    // ADR-0443 decision 9: Quit during ⑨ — no popout is opened after the flag is set, and the unopened ones stay in the model.
    #[test]
    fn exiting_set_during_an_open_stops_the_remaining_opens() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2", "slot-popup-3"]);
        let quit = std::sync::atomic::AtomicBool::new(false);
        let mut opened = Vec::new();

        let removed = open_restored_popouts(
            &layout,
            &|| quit.load(std::sync::atomic::Ordering::SeqCst),
            &mut popouts(|label, _| {
                opened.push(label.to_string());
                quit.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }),
        );

        assert!(removed.is_empty());
        assert_eq!(opened, ["slot-popup-1"]);
        let mut windows = layout.0.lock().unwrap().list_windows();
        windows.sort();
        assert_eq!(
            windows,
            [
                MAIN_WINDOW_LABEL,
                "slot-popup-1",
                "slot-popup-2",
                "slot-popup-3"
            ]
        );
    }

    /// A step-9 window side from the test's `open` closure: labels in `up` already have an OS window, closes are recorded.
    struct Popouts<F> {
        open: F,
        up: Vec<String>,
        closed: Vec<String>,
    }

    fn popouts<F: FnMut(&str, WindowAttrs) -> Result<(), String>>(open: F) -> Popouts<F> {
        Popouts {
            open,
            up: Vec::new(),
            closed: Vec::new(),
        }
    }

    impl<F: FnMut(&str, WindowAttrs) -> Result<(), String>> PopoutWindows for Popouts<F> {
        fn is_open(&self, label: &str) -> bool {
            self.up.iter().any(|l| l == label)
        }

        fn open(&mut self, label: &str, attrs: WindowAttrs) -> Result<(), String> {
            (self.open)(label, attrs)
        }

        fn close(&mut self, label: &str) {
            self.closed.push(label.to_string());
        }
    }

    // ADR-0447 decision 3: a command during the build opened this label's window before step 9 read its list — opening it again fails (the label exists), and today's removal would orphan that window.
    #[test]
    fn a_popout_whose_window_is_already_open_is_not_opened_again_and_stays_in_the_model() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2"]);
        let version = layout.0.lock().unwrap().version;
        let mut opened = Vec::new();
        let mut windows = popouts(|label: &str, _| {
            opened.push(label.to_string());
            if label == "slot-popup-1" {
                Err(format!(
                    "a webview with label {label} already exists (test)"
                ))
            } else {
                Ok(())
            }
        });
        windows.up.push("slot-popup-1".to_string());

        let removed = open_restored_popouts(&layout, &|| false, &mut windows);

        assert!(removed.is_empty(), "{removed:?}");
        assert!(windows.closed.is_empty(), "{:?}", windows.closed);
        drop(windows);
        assert_eq!(opened, ["slot-popup-2"]);
        let mgr = layout.0.lock().unwrap();
        let mut labels = mgr.list_windows();
        labels.sort();
        assert_eq!(labels, [MAIN_WINDOW_LABEL, "slot-popup-1", "slot-popup-2"]);
        assert_eq!(mgr.version, version, "no layout change");
    }

    /// Records closes and checks each comes outside the layout lock; `open` removes `leaves` from the model before it returns — a command's close that ran before the window existed.
    struct LeavesWhileOpening<'a> {
        layout: &'a LayoutState,
        leaves: &'a str,
        closed: Vec<String>,
        version_after_removal: Option<u64>,
    }

    impl PopoutWindows for LeavesWhileOpening<'_> {
        fn is_open(&self, _label: &str) -> bool {
            false
        }

        fn open(&mut self, label: &str, _attrs: WindowAttrs) -> Result<(), String> {
            if label == self.leaves {
                let mut mgr = self.layout.0.lock().unwrap();
                mgr.drop_window_gone(label).unwrap();
                self.version_after_removal = Some(mgr.version);
            }
            Ok(())
        }

        fn close(&mut self, label: &str) {
            assert!(
                self.layout.0.try_lock().is_ok(),
                "closed outside the layout lock — its `Destroyed` cleanup takes it"
            );
            self.closed.push(label.to_string());
        }
    }

    // ADR-0447 decision 3: a saved popout removed from the model while step 9 opens it (`window.close` during the build) must not leave its window outside the model.
    #[test]
    fn a_popout_removed_from_the_model_while_it_opens_gets_its_window_closed() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2"]);
        let mut windows = LeavesWhileOpening {
            layout: &layout,
            leaves: "slot-popup-1",
            closed: Vec::new(),
            version_after_removal: None,
        };

        let removed = open_restored_popouts(&layout, &|| false, &mut windows);

        assert!(removed.is_empty(), "{removed:?}");
        assert_eq!(windows.closed, ["slot-popup-1"]);
        let mgr = layout.0.lock().unwrap();
        let mut labels = mgr.list_windows();
        labels.sort();
        assert_eq!(labels, [MAIN_WINDOW_LABEL, "slot-popup-2"]);
        assert_eq!(
            Some(mgr.version),
            windows.version_after_removal,
            "step 9 itself changes nothing in the model"
        );
    }

    #[test]
    fn a_model_without_popouts_opens_nothing() {
        let layout = LayoutState::new();
        let removed = open_restored_popouts(
            &layout,
            &|| false,
            &mut popouts(|label, _| panic!("no popout to open: {label}")),
        );
        assert!(removed.is_empty());
    }

    /// The live webview list (`live`) and what was sent — the test's `open` puts the popouts it opened on the list.
    #[derive(Default)]
    struct Screen {
        live: Mutex<Vec<String>>,
        sent: Mutex<Vec<(String, String)>>,
    }

    impl ThemeWindows for Screen {
        fn labels(&self) -> Vec<String> {
            self.live.lock().unwrap().clone()
        }

        fn send(&self, label: &str, payload: UiSettingsPayload) -> Result<(), String> {
            self.sent
                .lock()
                .unwrap()
                .push((label.to_string(), payload.theme));
            Ok(())
        }
    }

    /// Boot restore pushes each window's effective theme — a window with its own theme (main · popout) gets that value, a popout without one the global value; a popout is pushed after it is opened, so it is in the receiving window list.
    #[test]
    fn boot_restore_pushes_each_window_its_effective_theme_after_opening_popouts() {
        let layout = layout_with_popouts(&["slot-popup-1", "slot-popup-2"]);
        {
            let mut mgr = layout.0.lock().unwrap();
            mgr.set_window_theme(MAIN_WINDOW_LABEL, Some(UiTheme::Light))
                .unwrap();
            mgr.set_window_theme("slot-popup-1", Some(UiTheme::EInk))
                .unwrap();
        }
        let screen = Arc::new(Screen::default());
        screen
            .live
            .lock()
            .unwrap()
            .push(MAIN_WINDOW_LABEL.to_string());
        // Settings with write not opened — the global theme is the default, and loading does not create a folder that does not exist.
        let settings = Arc::new(SettingsService::load_from_dir(
            &std::env::temp_dir().join("engram-placement-no-settings"),
        ));
        let themes = ThemeControl::new(
            Arc::new(EffectiveThemes::new(settings, layout.clone())),
            screen.clone(),
        );

        let removed = open_popouts_then_push_themes(
            &layout,
            &mut popouts(|label, _| {
                screen.live.lock().unwrap().push(label.to_string());
                Ok(())
            }),
            &themes,
            &|| false,
        );

        assert!(removed.is_empty());
        let expected: Vec<(String, String)> = [
            (MAIN_WINDOW_LABEL, "light"),
            ("slot-popup-1", "e-ink"),
            ("slot-popup-2", DEFAULT_THEME.as_wire()),
        ]
        .iter()
        .map(|(label, theme)| (label.to_string(), theme.to_string()))
        .collect();
        assert_eq!(*screen.sent.lock().unwrap(), expected);
    }

    // ── ⑧ Static window ──

    fn attrs(bounds: Option<WindowBounds>, maximized: bool) -> WindowAttrs {
        WindowAttrs {
            bounds,
            maximized,
            ..WindowAttrs::default()
        }
    }

    #[test]
    fn the_static_window_opens_at_its_saved_place() {
        let main = rect(1700.0, 100.0, 400.0, 300.0);
        let statics = static_window(
            Some(WindowAttrs {
                zoom: Zoom::nearest(125),
                ..attrs(Some(main), true)
            }),
            &[PRIMARY, RIGHT],
        );
        assert_eq!(
            statics,
            StaticWindow {
                at: landing(1700, 100, 1.5).map(|at| (main, at)),
                maximized: true,
                zoom: Zoom::nearest(125),
            }
        );
    }

    #[test]
    fn a_static_window_saved_off_every_monitor_opens_at_the_config_place() {
        let off = rect(-3000.0, 100.0, 800.0, 600.0);
        let statics = static_window(Some(attrs(Some(off), false)), &[PRIMARY]);
        assert_eq!(
            statics,
            StaticWindow {
                at: None,
                maximized: false,
                zoom: Zoom::default(),
            }
        );
    }

    #[test]
    fn an_unread_main_opens_as_the_config_declares() {
        assert_eq!(
            static_window(None, &[PRIMARY]),
            StaticWindow {
                at: None,
                maximized: false,
                zoom: Zoom::default(),
            }
        );
    }

    // A config-declared window is created by boot ⑧, not Tauri — letting Tauri create it would skip the webview finishing step (ADR-0054) and ⑧'s creation of the same label would fail; a window only declared that ⑧ does not know is created by no one.
    #[test]
    fn every_config_window_is_left_to_the_boot_and_the_boot_knows_them_all() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
        let declared: Vec<tauri::utils::config::WindowConfig> = conf["app"]["windows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|window| serde_json::from_value(window.clone()).unwrap())
            .collect();
        for window in &declared {
            assert!(
                !window.create,
                "\"create\" of window {} is not false",
                window.label
            );
        }
        let declared: Vec<&str> = declared
            .iter()
            .map(|window| window.label.as_str())
            .collect();
        assert_eq!(declared, [MAIN_WINDOW_LABEL]);
    }

    /// Test bench for boot ⑧ ⑨ — a model holding the popouts `popouts` · the live webview list · the theme pushed to that list.
    fn boot_rig(popouts: &[&str]) -> (LayoutState, Arc<Screen>, ThemeControl) {
        let layout = layout_with_popouts(popouts);
        let screen = Arc::new(Screen::default());
        let settings = Arc::new(SettingsService::load_from_dir(
            &std::env::temp_dir().join("engram-placement-no-settings"),
        ));
        let themes = ThemeControl::new(
            Arc::new(EffectiveThemes::new(settings, layout.clone())),
            screen.clone(),
        );
        (layout, screen, themes)
    }

    fn main_window() -> StaticWindow {
        static_window(None, &[])
    }

    fn pushed(screen: &Screen) -> Vec<String> {
        screen
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// ★main comes before the popouts · theme push★ — so main also receives the boot theme.
    #[test]
    fn boot_opens_main_before_popouts_and_pushes_themes_to_all() {
        let (layout, screen, themes) = boot_rig(&["slot-popup-1"]);

        let removed = open_boot_windows(
            main_window(),
            |_| {
                screen
                    .live
                    .lock()
                    .unwrap()
                    .push(MAIN_WINDOW_LABEL.to_string());
                Ok(())
            },
            &layout,
            &mut popouts(|label, _| {
                screen.live.lock().unwrap().push(label.to_string());
                Ok(())
            }),
            &themes,
            &|| false,
        );

        assert_eq!(removed, Ok(Vec::new()));
        assert_eq!(
            *screen.live.lock().unwrap(),
            [MAIN_WINDOW_LABEL, "slot-popup-1"],
            "main is created first"
        );
        assert_eq!(pushed(&screen), [MAIN_WINDOW_LABEL, "slot-popup-1"]);
    }

    /// If main cannot be created, end the app (user decision 2026-10-07) — stop right there and do not create more windows for an app about to end.
    #[test]
    fn a_main_that_fails_to_open_stops_the_boot() {
        let (layout, screen, themes) = boot_rig(&["slot-popup-1"]);

        let outcome = open_boot_windows(
            main_window(),
            |_| Err("window creation failed (test)".into()),
            &layout,
            &mut popouts(|label, _| panic!("does not open popouts: {label}")),
            &themes,
            &|| false,
        );

        assert_eq!(outcome, Err(MainWindowFailed));
        assert!(pushed(&screen).is_empty(), "does not push the theme");
    }

    // ── Checking the created window ──

    #[test]
    fn a_window_that_answers_its_getter_was_created() {
        assert_eq!(
            confirm_created(Ok(false), || panic!("does not ask the runtime again")),
            Ok(())
        );
    }

    #[test]
    fn a_window_the_runtime_does_not_know_was_not_created() {
        let missing = || Err("failed to receive message from webview".to_owned());

        let without_runtime =
            confirm_created(missing(), || Err("no runtime (test)".into())).unwrap_err();
        assert!(
            without_runtime.contains("no runtime (test)"),
            "{without_runtime}"
        );

        let with_runtime = confirm_created(missing(), || Ok("141.0".into())).unwrap_err();
        assert!(
            with_runtime.contains("failed to receive message"),
            "{with_runtime}"
        );
    }

    // ── Deferred maximize ──

    #[test]
    fn a_deferred_maximize_is_applied_once() {
        let deferred = DeferredMaximize::default();
        assert!(!deferred.is_pending(MAIN_WINDOW_LABEL));
        assert_eq!(
            deferred.take(MAIN_WINDOW_LABEL),
            None,
            "not applied when nothing is deferred"
        );

        deferred.defer(MAIN_WINDOW_LABEL, true);
        assert!(
            deferred.is_pending(MAIN_WINDOW_LABEL),
            "main's position is not recorded while it stands"
        );
        assert_eq!(deferred.take(MAIN_WINDOW_LABEL), Some(true));
        assert!(!deferred.is_pending(MAIN_WINDOW_LABEL));
        assert_eq!(
            deferred.take(MAIN_WINDOW_LABEL),
            None,
            "the next show does not maximize again"
        );
    }

    // A desire is one per label — a later value overrides an earlier one and applying receives that value. An original-size desire also stops placement recording while it stands (`record` — regardless of value).
    #[test]
    fn a_later_wish_overwrites_an_earlier_one_and_is_applied_with_its_value() {
        let deferred = DeferredMaximize::default();
        deferred.defer("slot-popup-5", true);
        deferred.defer("slot-popup-5", false);
        assert!(deferred.is_pending("slot-popup-5"), "original size desire");
        let mut applied = Vec::new();
        assert!(deferred.apply("slot-popup-5", |maximized| {
            applied.push(maximized);
            true
        }));
        assert_eq!(applied, [false]);
        assert!(!deferred.is_pending("slot-popup-5"));
    }

    // If the other side writes a new desire while applying, keep that desire — the next show applies it.
    #[test]
    fn a_wish_written_while_applying_is_kept() {
        let deferred = DeferredMaximize::default();
        deferred.defer("slot-popup-5", true);
        assert!(!deferred.apply("slot-popup-5", |_| {
            deferred.defer("slot-popup-5", false);
            true
        }));
        assert_eq!(
            deferred.wish("slot-popup-5").map(|wish| wish.maximized),
            Some(false)
        );
    }

    // Even if the same value is written again while applying, that desire is new — clearing by value alone would erase it.
    #[test]
    fn a_same_value_wish_rewritten_while_applying_is_kept() {
        let deferred = DeferredMaximize::default();
        deferred.defer("slot-popup-5", true);
        assert!(!deferred.apply("slot-popup-5", |_| {
            deferred.defer("slot-popup-5", true);
            true
        }));
        assert_eq!(
            deferred.wish("slot-popup-5").map(|wish| wish.maximized),
            Some(true)
        );
    }

    // A desire that came back as true → false → true is also a new desire written during applying (ABA).
    #[test]
    fn a_wish_that_returns_to_the_applied_value_while_applying_is_kept() {
        let deferred = DeferredMaximize::default();
        deferred.defer("slot-popup-5", true);
        assert!(!deferred.apply("slot-popup-5", |_| {
            deferred.defer("slot-popup-5", false);
            deferred.defer("slot-popup-5", true);
            true
        }));
        assert!(deferred.is_pending("slot-popup-5"));
        assert!(
            deferred.apply("slot-popup-5", |maximized| maximized),
            "the next show applies the remaining desire"
        );
        assert!(!deferred.is_pending("slot-popup-5"));
    }

    #[test]
    fn a_deferred_maximize_that_fails_to_apply_stays_pending_for_the_next_show() {
        let deferred = DeferredMaximize::default();
        assert!(
            !deferred.apply("slot-popup-5", |_| panic!(
                "not applied when nothing is deferred"
            )),
            "nothing is deferred"
        );

        deferred.defer("slot-popup-5", true);
        assert!(
            !deferred.apply("slot-popup-5", |_| false),
            "if it could not be applied, the position is not recorded"
        );
        assert!(
            deferred.is_pending("slot-popup-5"),
            "a deferral that could not be applied remains — meanwhile the normal position is not recorded as 「not maximized」"
        );

        assert!(
            deferred.apply("slot-popup-5", |_| true),
            "the next show applies it again"
        );
        assert!(!deferred.is_pending("slot-popup-5"));
        assert!(
            !deferred.apply("slot-popup-5", |_| panic!("applied only once")),
            "once applied, it is not applied again"
        );
    }

    #[test]
    fn a_visible_window_keeps_its_deferral_until_the_maximize_lands() {
        let deferred = DeferredMaximize::default();
        assert!(!deferred.apply_now(
            MAIN_WINDOW_LABEL,
            || assert!(
                deferred.is_pending(MAIN_WINDOW_LABEL),
                "main's position is not recorded while the position is being applied"
            ),
            || false,
        ));
        assert!(
            deferred.is_pending(MAIN_WINDOW_LABEL),
            "if it could not be applied, it remains — the position record after the restore does not record main as 「not maximized」"
        );

        assert!(
            deferred.apply(MAIN_WINDOW_LABEL, |_| true),
            "the next show applies it again"
        );
        assert!(!deferred.is_pending(MAIN_WINDOW_LABEL));

        assert!(deferred.apply_now(MAIN_WINDOW_LABEL, || {}, || true));
        assert!(
            !deferred.is_pending(MAIN_WINDOW_LABEL),
            "if applied, it is cleared — main's position is recorded again"
        );
    }

    #[test]
    fn a_show_that_takes_the_deferral_mid_placement_does_not_stop_the_maximize() {
        let deferred = DeferredMaximize::default();
        let mut maximized = false;
        assert!(!deferred.apply_now(
            MAIN_WINDOW_LABEL,
            // The tray 「Show」 cut in, applied the deferred maximize and cleared it — the position setter after that lowers that maximize (F8).
            || assert!(deferred.apply(MAIN_WINDOW_LABEL, |_| true)),
            || {
                maximized = true;
                false
            },
        ));
        assert!(maximized, "calls the apply even though it was cleared");
        assert!(
            deferred.is_pending(MAIN_WINDOW_LABEL),
            "if it could not be applied, the cleared deferral is set up again"
        );
    }

    #[test]
    fn deferred_maximizes_are_kept_per_window() {
        let deferred = DeferredMaximize::default();
        deferred.defer("slot-popup-3", true);
        deferred.defer("slot-popup-4", false);

        assert!(
            !deferred.is_pending(MAIN_WINDOW_LABEL),
            "other windows are recorded as is"
        );
        assert_eq!(
            deferred.take("slot-popup-3"),
            Some(true),
            "applies only the one shown window"
        );
        assert!(!deferred.is_pending("slot-popup-3"));
        assert!(
            deferred.is_pending("slot-popup-4"),
            "the deferral of a still hidden window remains"
        );
        assert_eq!(
            deferred.take("slot-popup-4"),
            Some(false),
            "window destruction is the same clearing — the table is empty after clearing"
        );
        assert!(deferred.wishes().by_label.is_empty());
    }

    // ── Placement application that returns results (the docking window port) ──

    /// Setter fake — records the steps called, and the steps in `fail` fail.
    #[derive(Default)]
    struct FakeSetters {
        calls: Mutex<Vec<String>>,
        fail: Vec<MoveStep>,
    }

    impl FakeSetters {
        fn failing(fail: &[MoveStep]) -> Self {
            FakeSetters {
                fail: fail.to_vec(),
                ..FakeSetters::default()
            }
        }

        fn call(&self, step: MoveStep, what: String) -> Result<(), String> {
            self.calls.lock().unwrap().push(what);
            if self.fail.contains(&step) {
                return Err(format!("{step:?} failed (test)"));
            }
            Ok(())
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Setters for FakeSetters {
        fn set_position(&self, x: i32, y: i32) -> Result<(), String> {
            self.call(MoveStep::Position, format!("position {x},{y}"))
        }

        fn set_size(&self, w: f64, h: f64) -> Result<(), String> {
            self.call(MoveStep::Size, format!("size {w}x{h}"))
        }
    }

    #[test]
    fn moving_sets_the_position_before_the_size() {
        let window = FakeSetters::default();
        assert_eq!(
            move_steps(&window, Some((10, -20)), Some((300.0, 200.5))),
            Ok(())
        );
        assert_eq!(window.calls(), ["position 10,-20", "size 300x200.5"]);
    }

    #[test]
    fn moving_stops_at_the_first_failed_step() {
        let window = FakeSetters::failing(&[MoveStep::Position]);
        let err = move_steps(&window, Some((10, 20)), Some((300.0, 200.0))).unwrap_err();
        assert_eq!(err.step, MoveStep::Position);
        assert!(err.error.contains("Position"), "{err:?}");
        assert_eq!(window.calls(), ["position 10,20"], "the size is not called");

        let window = FakeSetters::failing(&[MoveStep::Size]);
        let err = move_steps(&window, Some((10, 20)), Some((300.0, 200.0))).unwrap_err();
        assert_eq!(err.step, MoveStep::Size);
        assert_eq!(window.calls().len(), 2);
    }

    #[test]
    fn moving_skips_a_step_without_a_value() {
        let window = FakeSetters::failing(&[MoveStep::Position]);
        assert_eq!(move_steps(&window, None, Some((300.0, 200.0))), Ok(()));
        assert_eq!(window.calls(), ["size 300x200"]);

        let window = FakeSetters::default();
        assert_eq!(move_steps(&window, None, None), Ok(()));
        assert!(window.calls().is_empty());
    }
}
