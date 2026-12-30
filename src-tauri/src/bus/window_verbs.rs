use std::sync::Arc;

use engram_dashboard_command::{CommandError, CommandFuture, CommandHandler, ErrorCode};

use super::args::{text, window_arg_error, window_label};
use super::refusals::not_applied;
use super::{
    LightWindowKind, LightWindowRow, ShellPorts, WindowCloseArgs, WindowCloseOk,
    WindowCloseOutcome, WindowCreateOk, WindowGetThemeArgs, WindowGetThemeOk, WindowGetZoomArgs,
    WindowGetZoomOk, WindowListOk, WindowRow, WindowSetThemeArgs, WindowSetThemeOk,
    WindowSetZoomArgs, WindowSetZoomOk, WindowShowAllOk, WindowUnloadAllOk,
};
use crate::layout::apply;
use crate::layout::window_arg::WindowArgError;
use crate::layout::window_ctl::{
    self, Applied, CloseOutcome, HideOrigin, ShowAll, UnloadAll, WindowAction, WindowCtlError,
    QUITTING,
};
use crate::layout::zoom::{self, ZoomError};
use crate::light_window::{is_light_label, CommandClose, LightWindowKey, ListedLightWindow};
use crate::theme::{ThemeError, WindowTheme};
use crate::ui_theme::UiTheme;

pub(super) fn verb_window_create(ports: &ShellPorts) -> Result<WindowCreateOk, CommandError> {
    let created = apply::create_window(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.windows.as_ref(),
        ports.labels.as_ref(),
    )
    .map_err(not_applied)?;
    Ok(WindowCreateOk {
        window: created.window,
        window_id: created.window_id,
        number: created.number,
    })
}

/// The handler of `window.close`: a light window closes through its page, which is waited for a moment — async, so here — every other
/// window goes to `tab_windows` ([`verb_window_close`]).
// ADR-0591 decision 7
pub(super) struct CloseWindow {
    pub(super) ports: Arc<ShellPorts>,
    pub(super) tab_windows: Arc<dyn CommandHandler>,
}

impl CommandHandler for CloseWindow {
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        let tab_windows = Arc::clone(&self.tab_windows);
        Box::pin(async move {
            let asked: WindowCloseArgs = serde_json::from_value(args.clone())
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let label = asked.window.trim();
            if !is_light_label(label) {
                return tab_windows.call(args).await;
            }
            let ok = close_light_window(&ports, label, asked.if_empty.unwrap_or(false)).await?;
            serde_json::to_value(ok).map_err(|e| CommandError::internal(e.to_string()))
        })
    }
}

async fn close_light_window(
    ports: &ShellPorts,
    label: &str,
    if_empty: bool,
) -> Result<WindowCloseOk, CommandError> {
    if if_empty {
        return Err(CommandError::invalid_argument(
            "if_empty is for a window with tabs — a light window has none; leave it out",
        ));
    }
    let outcome = match ports.light_windows.close(label).await {
        CommandClose::Closed => WindowCloseOutcome::Closed,
        CommandClose::Closing => WindowCloseOutcome::Closing,
        // A closed one, or one of an earlier run (ADR-0302 decision 9): refused as any other missing window.
        CommandClose::Unknown => {
            return Err(window_arg_error(WindowArgError::NotFound(label.to_owned())))
        }
    };
    Ok(WindowCloseOk { outcome })
}

// Checks `if_empty` before handing the window argument to the resolver — the window on that path is usually already gone from the model (order = `window_ctl::close`).
pub(super) fn verb_window_close(
    ports: &ShellPorts,
    args: WindowCloseArgs,
) -> Result<WindowCloseOk, CommandError> {
    let window = text("window", &args.window)?;
    let outcome = window_ctl::close(
        &ports.state,
        ports.subs.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        window,
        args.if_empty.unwrap_or(false),
        HideOrigin::Command,
    )
    .map_err(window_ctl_error)?;
    Ok(WindowCloseOk {
        outcome: match outcome {
            CloseOutcome::Closed => WindowCloseOutcome::Closed,
            CloseOutcome::HiddenAll => WindowCloseOutcome::HiddenAll,
            CloseOutcome::Kept => WindowCloseOutcome::Kept,
        },
    })
}

pub(super) fn verb_window_list(ports: &ShellPorts) -> Result<WindowListOk, CommandError> {
    let rows = window_ctl::list(&ports.state, ports.control.as_ref()).map_err(not_applied)?;
    Ok(WindowListOk {
        windows: rows.iter().map(|row| row.window.clone()).collect(),
        details: rows
            .into_iter()
            .map(|row| WindowRow {
                window_id: row.window_id,
                window: row.window,
                number: row.number,
                main: row.main,
                visible: row.os.visible,
                minimized: row.os.minimized,
                maximized: row.os.maximized,
                fullscreen: row.os.fullscreen,
                focused: row.os.focused,
                zoom_level: i32::from(row.zoom_level),
            })
            .collect(),
        light_windows: ports
            .light_windows
            .list()
            .into_iter()
            .map(light_window_row)
            .collect(),
    })
}

fn light_window_row(open: ListedLightWindow) -> LightWindowRow {
    let (kind, agent) = match open.key {
        LightWindowKey::LaunchBlocked(agent) => (LightWindowKind::LaunchBlocked, Some(agent)),
        LightWindowKey::AgentPresets(agent) => (LightWindowKind::AgentPresets, Some(agent)),
        LightWindowKey::ReferenceGraph => (LightWindowKind::ReferenceGraph, None),
    };
    LightWindowRow {
        window: open.window,
        kind,
        agent,
        owner: open.owner,
    }
}

pub(super) fn verb_window_act(
    ports: &ShellPorts,
    window: &str,
    action: WindowAction,
) -> Result<Applied, CommandError> {
    let window = text("window", window)?;
    window_ctl::act(&ports.state, ports.control.as_ref(), window, action).map_err(window_ctl_error)
}

fn window_ctl_error(error: WindowCtlError) -> CommandError {
    match error {
        WindowCtlError::Arg(error) => window_arg_error(error),
        WindowCtlError::NotApplied(detail) => not_applied(detail),
    }
}

pub(super) fn verb_window_get_theme(
    ports: &ShellPorts,
    args: WindowGetThemeArgs,
) -> Result<WindowGetThemeOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    let theme = ports.themes.get(&window).map_err(theme_error)?;
    let (theme, effective) = theme_reply(theme);
    Ok(WindowGetThemeOk { theme, effective })
}

pub(super) fn verb_window_set_theme(
    ports: &ShellPorts,
    args: WindowSetThemeArgs,
) -> Result<WindowSetThemeOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    // An absence coming in over the wire cannot get this far (the declaration macro bounces it with `missing field`) — this branch is for
    //   paths where code builds the arguments itself and calls (the same as `parent` of `agent.move`).
    let Some(given) = args.theme.as_ref() else {
        return Err(CommandError::invalid_argument(
            "setTheme needs theme: dark, light or e-ink — or null to clear the window's own theme",
        ));
    };
    let theme = given.as_deref().map(theme_arg).transpose()?;
    let written = ports.themes.set(&window, theme).map_err(theme_error)?;
    let (theme, effective) = theme_reply(written);
    Ok(WindowSetThemeOk { theme, effective })
}

/// `(theme, effective)` of the answer — the two window theme commands emit the same shape.
fn theme_reply(theme: WindowTheme) -> (Option<String>, String) {
    (
        theme.own.map(|own| own.as_wire().to_string()),
        theme.effective.as_wire().to_string(),
    )
}

/// Case-insensitive — the same leniency as reading the choices of `settings.set theme.default`.
fn theme_arg(raw: &str) -> Result<UiTheme, CommandError> {
    UiTheme::from_wire(&raw.to_ascii_lowercase()).ok_or_else(|| {
        CommandError::invalid_argument(format!(
            "theme must be dark, light or e-ink — or null (on the CLI: none, lowercase) to clear the window's own theme, got {raw:?}"
        ))
    })
}

/// The window theme service's error kinds into codes: an unknown window is the same `CONFLICT` as the neighboring `window.*` commands; a write that could not be sent to that window is `INTERNAL` (the value is already written, so `CONFLICT` "cannot be applied in the current state" would be false).
fn theme_error(error: ThemeError) -> CommandError {
    let message = error.to_string();
    match error {
        ThemeError::UnknownWindow(_) => CommandError::of(ErrorCode::Conflict, message),
        ThemeError::Poisoned | ThemeError::Undelivered { .. } => CommandError::internal(message),
    }
}

pub(super) fn verb_window_get_zoom(
    ports: &ShellPorts,
    args: WindowGetZoomArgs,
) -> Result<WindowGetZoomOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    let zoom = zoom::window_zoom(&ports.state, &window).map_err(zoom_error)?;
    Ok(WindowGetZoomOk {
        level: i32::from(zoom.level),
        percent: zoom.percent,
        default_level: i32::from(zoom.default_level),
    })
}

pub(super) fn verb_window_set_zoom(
    ports: &ShellPorts,
    args: WindowSetZoomArgs,
) -> Result<WindowSetZoomOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    let zoom = zoom::set_window_zoom(
        &ports.state,
        ports.control.as_ref(),
        &window,
        i64::from(args.level),
    )
    .map_err(zoom_error)?;
    Ok(WindowSetZoomOk {
        level: i32::from(zoom.level),
        percent: zoom.percent,
        default_level: i32::from(zoom.default_level),
    })
}

fn zoom_error(error: ZoomError) -> CommandError {
    let message = error.to_string();
    match error {
        ZoomError::Window(_) => not_applied(message),
        ZoomError::Poisoned => CommandError::internal(message),
    }
}

/// The `window.showAll` answer (invoke `show_main_ui` · `window_control` `show_all` answer the same — `commands::window_ctl::show_all_invoke`): `ui` = shown · building. Refusals: `Failed` = `CONFLICT` with the restart sentence and `args.ui` = failed · `Quitting` = `CONFLICT` · no answer from the show job = `TIMEOUT` past the deadline (it may still run), else `INTERNAL` (it never ran).
pub(crate) fn show_all_reply(shown: ShowAll) -> Result<WindowShowAllOk, CommandError> {
    let (focused, ui) = match shown {
        ShowAll::Shown { focused } => (focused, "shown"),
        ShowAll::Building => (false, "building"),
        ShowAll::Failed => {
            let mut args = serde_json::Map::new();
            args.insert("ui".to_owned(), "failed".into());
            return Err(CommandError::of(
                ErrorCode::Conflict,
                crate::ui_text::ui_failed_body(crate::ui_text::Lang::En),
            )
            .with_args(args));
        }
        ShowAll::Quitting => return Err(CommandError::of(ErrorCode::Conflict, QUITTING)),
        ShowAll::NoAnswer(no_answer) => {
            let code = match no_answer.timed_out {
                true => ErrorCode::Timeout,
                false => ErrorCode::Internal,
            };
            return Err(CommandError::of(code, no_answer.text));
        }
    };
    Ok(WindowShowAllOk {
        focused,
        ui: ui.to_owned(),
    })
}

/// The `window.unloadAll` answer: `state` = unloading · absent. Refusals (nothing was closed): the crash-copy question is open · the UI is still opening · it could not open in this session · quitting = `CONFLICT`; no answer from the close job = `TIMEOUT` past the deadline (it may still run), else `INTERNAL` (it never ran).
// ADR-0460 decision 6: answered at once from the main thread's decision, like `window.showAll` — no wait for the windows to go.
pub(super) fn unload_all_reply(answer: UnloadAll) -> Result<WindowUnloadAllOk, CommandError> {
    let refused = |text: &str| Err(CommandError::of(ErrorCode::Conflict, text));
    let state = match answer {
        UnloadAll::Unloading => "unloading",
        UnloadAll::Absent => "absent",
        UnloadAll::CrashCopyOpen => return refused("the crash copy's restore question is unanswered — answer it first (restore.status · restore.answer); nothing was closed"),
        UnloadAll::Building => return refused("the Engram UI is still opening; nothing was closed — retry once window.showAll answers ui shown"),
        UnloadAll::Failed => return refused("the Engram UI could not be opened in this session; there is nothing to close"),
        UnloadAll::Quitting => return refused("Engram is quitting; nothing was closed"),
        UnloadAll::NoAnswer(no_answer) => {
            let code = match no_answer.timed_out {
                true => ErrorCode::Timeout,
                false => ErrorCode::Internal,
            };
            return Err(CommandError::of(code, no_answer.text));
        }
    };
    Ok(WindowUnloadAllOk {
        state: state.to_owned(),
    })
}
