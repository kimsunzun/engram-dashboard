//! The light windows themselves (`crate::light_window`) — built through the one runtime builder, owned by a tab window, in the pop-outs' frame.
// ADR-0591 · ADR-0460

use std::sync::Arc;
use std::time::Instant;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};

use crate::layout::tab_name::presets_label;
use crate::layout::window_ctl::{self, OsWindowState, WindowAction, WindowControl, WindowOps};
use crate::layout::LayoutState;
use crate::light_window::{
    is_light_label, place_light_window, CloseAsk, CloseRequest, LedgerStep, LightPlace,
    LightWindowHost, LightWindowKey, LightWindows, OpenLightWindow, PortFuture, TitleStep,
    EVT_LIGHT_CLOSE, LIGHT_WINDOW_MIN, LIGHT_WINDOW_URL,
};
use crate::output_channel::WindowChannelRegistry;
use crate::pc::windows::window_ctl::{TauriOps, TauriWindowControl};
use crate::pc::windows::{first_paint, placement};
use crate::ui_text::Lang;

pub(crate) struct TauriLightWindows {
    app: AppHandle,
    control: TauriWindowControl,
}

impl TauriLightWindows {
    pub(crate) fn new(app: AppHandle) -> Self {
        Self {
            control: TauriWindowControl::new(app.clone()),
            app,
        }
    }
}

fn os_title(lang: Lang, key: &LightWindowKey, name: &str) -> String {
    match key {
        // The words of the preset slot's tab, and the app name last as in the other titles (PRD SD42). Both hold the agent's preset editor, and the block window says why the start
        // was refused in its content only (user 2027-01-02): what tells them apart is the key.
        LightWindowKey::LaunchBlocked(_) | LightWindowKey::AgentPresets(_) => {
            format!("{} - Engram", presets_label(lang, Some(name)))
        }
    }
}

/// Moves the built, still hidden window to `place` exactly: the builder unfolds a logical place with the scale of the first fitting monitor
/// (head of `popout::build_runtime_window`), and it places the outer corner, which lies outside what is seen by an invisible resize
/// border (`crate::pc::chrome`).
fn settle(window: &WebviewWindow, place: LightPlace) -> Result<(), String> {
    placement::move_steps(
        &window.as_ref().window(),
        Some((place.x, place.y)),
        Some((place.w, place.h)),
    )
    .map_err(|failed| failed.error)?;
    let read = || -> tauri::Result<_> { Ok((window.outer_position()?, window.inner_position()?)) };
    let (outer, inner) = read().map_err(|e| e.to_string())?;
    let seen_at = PhysicalPosition::new(outer.x + place.x - inner.x, outer.y + place.y - inner.y);
    if seen_at != outer {
        window.set_position(seen_at).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl LightWindowHost for TauriLightWindows {
    fn require_ui(&self) -> Result<(), String> {
        crate::pc::windows::ui_host::require_ui(&self.app)
    }

    fn zoom_level(&self, window: &str) -> i8 {
        self.app
            .try_state::<LayoutState>()
            .and_then(|layout| {
                let mgr = layout.0.lock().ok()?;
                mgr.window_attrs(window).ok().map(|attrs| attrs.zoom_level)
            })
            .unwrap_or_default()
    }

    fn agent_name(&self, agent: &str) -> Option<String> {
        let layout = self.app.try_state::<LayoutState>()?;
        crate::agent_presets_window::name_of(&layout, agent)
    }

    fn owner_state(&self, owner: &str) -> Option<OsWindowState> {
        self.control.state(owner)
    }

    fn raise_owner(&self, owner: &str) -> Result<(), String> {
        self.control.apply(owner, WindowAction::Raise).map(|_| ())
    }

    fn open(&self, request: &OpenLightWindow) -> Result<(), String> {
        let opened = Instant::now();
        let owner = self
            .app
            .get_webview_window(&request.owner)
            .ok_or_else(|| format!("the window it belongs to is not open: {}", request.owner))?;
        // The anchor stands only with a readable frame of its window; else the owner's frame, without an anchor.
        let (anchor, frame) = request
            .anchor
            .as_ref()
            .and_then(|(label, anchor)| {
                placement::client_frame(&self.app, label).map(|frame| (Some(*anchor), Some(frame)))
            })
            .unwrap_or_else(|| (None, placement::client_frame(&self.app, &request.owner)));
        let size = request.key.first_size();
        let place = place_light_window(
            anchor,
            frame,
            &placement::desk(&self.app),
            size,
            request.zoom_level,
        );
        let first_scale = frame.map_or(1.0, |frame| frame.scale);
        let title = os_title(
            crate::ui_language::current(&self.app),
            &request.key,
            &request.name,
        );
        let window = crate::pc::windows::popout::build_runtime_webview(
            &self.app,
            &request.label,
            LIGHT_WINDOW_URL.to_owned(),
            |builder| {
                let builder = builder
                    .title(title)
                    // Also keeps a double press on the title row from maximizing it (Tauri `internal_toggle_maximize`).
                    .maximizable(false)
                    .minimizable(false)
                    .focused(request.focus)
                    // An owned window on Windows: above its owner, minimized and destroyed with it, never above other apps. ADR-0591
                    .parent(&owner)
                    .map_err(|e| format!("it could not take its owner: {e}"))?;
                Ok(match place {
                    Some(at) => builder
                        .inner_size(at.w, at.h)
                        .position(f64::from(at.x) / first_scale, f64::from(at.y) / first_scale),
                    None => {
                        let (w, h) = size.logical();
                        builder.inner_size(w, h)
                    }
                })
            },
        )?;
        // ADR-0578: at once, while the window is hidden, so its page never draws at another size.
        placement::apply_zoom(&window, request.zoom_level);
        if let Some(Err(e)) = place.map(|at| settle(&window, at)) {
            tracing::warn!(
                label = request.label,
                error = e,
                "light window: exact place not applied"
            );
        }
        let (min_w, min_h) = LIGHT_WINDOW_MIN;
        if let Err(e) = crate::pc::chrome::set_min_size(&window.as_ref().window(), min_w, min_h) {
            tracing::warn!(
                label = request.label,
                error = e,
                "light window: smallest size not applied"
            );
        }
        // Shown at its page's first paint: activated for a person, raised without activation for an LLM (ADR-0302 decision 5).
        first_paint::hold_built(&window, request.focus, opened);
        Ok(())
    }

    // Awaits the main thread: `LightTurn::raise` is its only caller, and no caller of that runs on the main thread or blocks it.
    fn raise<'a>(&'a self, label: &'a str, focus: bool, held: LedgerStep) -> PortFuture<'a, bool> {
        Box::pin(async move {
            let (done, raised) = tokio::sync::oneshot::channel();
            let app = self.app.clone();
            let label = label.to_owned();
            if let Err(e) = self.app.run_on_main_thread(move || {
                let _ = done.send(held() && raise_on_main(&app, &label, focus));
            }) {
                tracing::warn!(error = %e, "light window: raise not posted to the main thread");
                return false;
            }
            // Dropped unrun = the event loop ended: nothing was raised.
            raised.await.unwrap_or(false)
        })
    }

    fn retitle(&self, label: &str, named: TitleStep) {
        let app = self.app.clone();
        let own = label.to_owned();
        if let Err(e) = self.app.run_on_main_thread(move || {
            let (Some((key, name)), Some(window)) = (named(), app.get_webview_window(&own)) else {
                return;
            };
            let title = os_title(crate::ui_language::current(&app), &key, &name);
            // Every agent list asks for a retitle, and most change nothing.
            if window.title().is_ok_and(|shown| shown == title) {
                return;
            }
            if let Err(e) = window.set_title(&title) {
                tracing::warn!(label = own, error = %e, "light window: title not applied");
            }
        }) {
            tracing::warn!(label, error = %e, "light window: title not posted to the main thread");
        }
    }

    fn ask_close(&self, label: &str, ask: CloseAsk) {
        if let Err(e) = self.app.emit_to(label, EVT_LIGHT_CLOSE, ask) {
            tracing::warn!(label, error = %e, "light window: {EVT_LIGHT_CLOSE} emit failed");
        }
    }

    fn destroy(&self, label: &str, leaves: LedgerStep) {
        let app = self.app.clone();
        let own = label.to_owned();
        if let Err(e) = self.app.run_on_main_thread(move || {
            if leaves() {
                crate::pc::windows::popout::destroy_window(&app, &own);
            }
        }) {
            tracing::warn!(label, error = %e, "light window: destroy not posted to the main thread");
        }
    }
}

/// [`LightWindowHost::raise`]'s OS part. Main thread only.
fn raise_on_main(app: &AppHandle, label: &str, focus: bool) -> bool {
    if app.get_webview_window(label).is_none() {
        return false;
    }
    // Still waiting for its first paint: the first-paint gate shows it — a person's request turns an LLM's raise-only
    //   reveal into an activating one, so the person's focus survives.
    if first_paint::is_held(app, label) {
        if focus {
            first_paint::activate_on_reveal(app, label);
        }
        return true;
    }
    let ops = TauriOps::new(app);
    // It can be hidden with its owner on screen: a hide of all windows, after which only the owner was shown again.
    window_ctl::show_one_no_steal(&ops, label, false);
    if focus {
        // Whatever holds the foreground: a person asked for this window.
        ops.set_focus(label);
    }
    true
}

/// [`LightWindows::retitle_all`]; before the ledger is managed there is no light window.
pub(crate) fn retitle_all(app: &AppHandle) {
    if let Some(windows) = app.try_state::<Arc<LightWindows>>() {
        windows.retitle_all();
    }
}

/// Asks light window `label` to close — ×, Esc and the system's close (Alt+F4, the `CloseRequested` arm of `pc::run`). Main thread.
pub(crate) fn request_close(app: &AppHandle, label: &str) {
    let asked = app
        .try_state::<Arc<LightWindows>>()
        .map(|windows| windows.request_close(label));
    // Not in the ledger: no page of it can settle anything any more, and it must still close.
    if matches!(asked, None | Some(CloseRequest::Unknown)) {
        crate::pc::windows::popout::destroy_window(app, label);
    }
}

/// The `Focused` arm's part (`pc::run`): what the title row of a page loaded from now on starts from. Main thread, no lock held.
// ADR-0599
pub(crate) fn on_focus_changed(window: &tauri::Window, focused: bool) {
    let (app, label) = (window.app_handle(), window.label());
    if !is_light_label(label) {
        return;
    }
    let shown = window.is_visible().unwrap_or(false);
    if !focus_counts(focused, first_paint::is_held(app, label), shown) {
        return;
    }
    if let Some(windows) = app.try_state::<Arc<LightWindows>>() {
        windows.focus_changed(label, focused);
    }
}

/// Until its first paint shows the window, who asked for it says whether it comes up with the focus. After that it can lose the focus hidden (with its owner), but not get it.
fn focus_counts(focused: bool, held: bool, shown: bool) -> bool {
    !held && (shown || !focused)
}

/// The `Destroyed` arm's part (`pc::run`): a gone light window leaves the ledger, so the next show of its key opens anew, and its output Channel is withdrawn (its page's daemon link registers one — `subscribe_output`; only the pop-outs'
/// cleanup withdraws theirs).
pub(crate) fn on_window_destroyed(app: &AppHandle, label: &str) {
    forget_light_window(
        label,
        app.try_state::<Arc<LightWindows>>()
            .as_deref()
            .map(Arc::as_ref),
        app.try_state::<WindowChannelRegistry>().as_deref(),
    );
}

/// [`on_window_destroyed`] apart from Tauri; a state not managed (an extreme init failure) is skipped.
fn forget_light_window(
    label: &str,
    windows: Option<&LightWindows>,
    channels: Option<&WindowChannelRegistry>,
) {
    if !is_light_label(label) {
        return;
    }
    if let Some(windows) = windows {
        windows.forget(label);
    }
    if let Some(channels) = channels {
        crate::output_channel::unregister_window(channels, label);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use tauri::ipc::Channel;

    use super::*;

    fn registry_with(labels: &[&str]) -> WindowChannelRegistry {
        let registry: WindowChannelRegistry = Arc::new(Mutex::new(HashMap::new()));
        for label in labels {
            crate::output_channel::register_window(
                &registry,
                (*label).to_owned(),
                Channel::new(|_| Ok(())),
            );
        }
        registry
    }

    fn registered(registry: &WindowChannelRegistry) -> Vec<String> {
        let mut labels: Vec<String> = registry.lock().unwrap().keys().cloned().collect();
        labels.sort_unstable();
        labels
    }

    #[test]
    fn a_focus_event_counts_once_the_first_paint_has_shown_the_window() {
        for (focused, held, shown, counts) in [
            (true, false, true, true),
            (false, false, true, true),
            (false, false, false, true),
            (true, false, false, false),
            (true, true, false, false),
            (false, true, false, false),
        ] {
            assert_eq!(
                focus_counts(focused, held, shown),
                counts,
                "focused {focused}, held {held}, shown {shown}"
            );
        }
    }

    #[test]
    fn a_destroyed_light_window_withdraws_its_output_channel_and_only_its_own() {
        let registry = registry_with(&["light-1", "light-2", "main"]);
        forget_light_window("light-1", None, Some(&registry));
        assert_eq!(registered(&registry), ["light-2", "main"]);
    }

    #[test]
    fn another_window_destroyed_leaves_the_channels_to_its_own_cleanup() {
        let registry = registry_with(&["main", "slot-popup-3"]);
        for label in ["main", "slot-popup-3"] {
            forget_light_window(label, None, Some(&registry));
        }
        assert_eq!(registered(&registry), ["main", "slot-popup-3"]);
    }

    // PRD SD42 and `LightWindowFrame.tsx`: the OS title is the title row's words and the app's name.
    #[test]
    fn the_os_title_names_the_presets_and_the_agent_for_both_kinds() {
        for key in [LightWindowKey::LaunchBlocked, LightWindowKey::AgentPresets] {
            let title = |lang, name| os_title(lang, &key("id".into()), name);
            assert_eq!(title(Lang::En, "reviewer"), "Presets - reviewer - Engram");
            assert_eq!(
                title(Lang::Ko, "reviewer"),
                "프리셋 - reviewer - Engram" // hangul-ok: the Korean UI table
            );
            assert_eq!(
                title(Lang::En, ""),
                "Presets - Agent - Engram",
                "a name the shell does not know"
            );
        }
    }
}
