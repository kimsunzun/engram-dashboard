//! Invoke `window_control` — the human path (web buttons · registry) and the bus verbs land on the same service (`layout::window_ctl`) (ADR-0081 · TRD S26-window-chrome §6-2 · §6-4). The window ports arrive as state; the PC's Tauri implementation of the window state port is `pc::windows::window_ctl`.

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};
use ts_rs::TS;

use crate::commands::layout::RouterSubs;
use crate::daemon_client::DaemonClient;
use crate::layout::window_arg;
use crate::layout::window_ctl::{
    self, Activation, Applied, CloseOutcome, HideOrigin, ShowAll, WindowAction, WindowControl,
};
use crate::layout::{LayoutState, SubscriptionSync, ViewManager, WindowHost, MAIN_WINDOW_LABEL};
use crate::output_router::OutputRouter;

/// The invoke face of [`ShowAll`] (invoke `show_main_ui` · invoke `window_control` `show_all`): bus `window.showAll`'s answer as `(focused, ui)`, and its error's text as `Err`.
pub(crate) fn show_all_invoke(shown: ShowAll) -> Result<(bool, String), String> {
    crate::bus::show_all_reply(shown)
        .map(|ok| (ok.focused, ok.ui))
        .map_err(|error| error.message().to_owned())
}

// ── invoke `window_control` (TRD S26-window-chrome §6-4) ─────────────────────────
/// The action of invoke `window_control` — the meaning is the same as the same-named bus verb (`window.minimize` · `window.maximize` ·
/// `window.unmaximize` · `window.raise` · `window.hideAll` · `window.showAll` · `window.close`). The wire value is snake_case
/// (like `hide_all`). `toggle_full_screen` = the F11 key: `window.enterFullScreen` or `window.exitFullScreen`, by what the window is when the action runs.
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
    // ADR-0580
    ToggleFullScreen,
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
        WindowControlAction::ToggleFullScreen => act(WindowAction::ToggleFullScreen),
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

// The empty subscription port passed to main close · `if_empty` close — neither branch calls it. If it was called, it means the subscription is stale, so it is logged.
struct NoSubs;

impl SubscriptionSync for NoSubs {
    fn resync(&self, _mgr: &mut ViewManager) {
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
    use crate::layout::window_ctl::NoAnswer;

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

    #[test]
    fn the_action_and_the_outcome_spell_the_wire_names() {
        let actions: Vec<WindowControlAction> = serde_json::from_value(json!([
            "minimize",
            "maximize",
            "unmaximize",
            "raise",
            "hide_all",
            "show_all",
            "close",
            "toggle_full_screen"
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
                WindowControlAction::ToggleFullScreen,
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
