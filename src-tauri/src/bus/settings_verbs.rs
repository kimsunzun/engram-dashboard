use engram_dashboard_command::{CommandError, ErrorCode, RetryMode};

use super::args::{optional_text, text};
use super::layout_rows::layout_of;
use super::refusals::not_applied;
use super::{
    SettingRow, SettingSchemaRow, SettingsGetArgs, SettingsGetOk, SettingsOpenArgs, SettingsOpenOk,
    SettingsResetArgs, SettingsResetOk, SettingsSchemaArgs, SettingsSchemaOk, SettingsSetArgs,
    SettingsSetOk, ShellPorts,
};
use crate::layout::apply::{self, OpenSettingsError};
use crate::settings::{reset_and_notify, set_and_notify, SettingsError, SettingsService};

pub(super) fn verb_settings_get(
    ports: &ShellPorts,
    args: SettingsGetArgs,
) -> Result<SettingsGetOk, CommandError> {
    let key = optional_text("key", args.key.as_deref())?;
    let snapshot = ports.settings.get(key).map_err(settings_error)?;
    Ok(SettingsGetOk {
        rev: snapshot.rev,
        items: snapshot
            .items
            .into_iter()
            .map(|item| SettingRow {
                key: item.key,
                value: item.value,
                is_default: item.is_default,
            })
            .collect(),
    })
}

/// Writes to disk (`sync_all`) and, for `theme.default`, pushes the effective theme of every window, so it is plugged in with [`offloaded_handler`] ([`verb_settings_reset`] too).
pub(super) fn verb_settings_set(
    ports: &ShellPorts,
    args: SettingsSetArgs,
) -> Result<SettingsSetOk, CommandError> {
    let key = text("key", &args.key)?;
    // ADR-0493: "" is an id-set's canonical "none", so only that kind skips the unset-variable guard.
    let value = if SettingsService::takes_empty_value(key) {
        args.value.as_str()
    } else {
        text("value", &args.value)?
    };
    let outcome = set_and_notify(&ports.settings, ports.settings_events.as_ref(), key, value)
        .map_err(settings_error)?;
    Ok(SettingsSetOk {
        rev: outcome.rev,
        key: outcome.key,
        value: outcome.value,
        changed: outcome.changed,
    })
}

pub(super) fn verb_settings_reset(
    ports: &ShellPorts,
    args: SettingsResetArgs,
) -> Result<SettingsResetOk, CommandError> {
    let key = text("key", &args.key)?;
    let outcome = reset_and_notify(&ports.settings, ports.settings_events.as_ref(), key)
        .map_err(settings_error)?;
    Ok(SettingsResetOk {
        rev: outcome.rev,
        reset: outcome.reset,
    })
}

pub(super) fn verb_settings_schema(
    ports: &ShellPorts,
    args: SettingsSchemaArgs,
) -> Result<SettingsSchemaOk, CommandError> {
    let key = optional_text("key", args.key.as_deref())?;
    let items = ports.settings.schema(key).map_err(settings_error)?;
    Ok(SettingsSchemaOk {
        items: items
            .into_iter()
            .map(|item| SettingSchemaRow {
                key: item.key,
                kind: item.kind.to_string(),
                default: item.default,
                choices: item.choices,
                min: item.min,
                max: item.max,
                description: item.description,
            })
            .collect(),
    })
}

// ADR-0462: the same apply function as the ⚙ button (Tauri `open_settings`).
pub(super) fn verb_settings_open(
    ports: &ShellPorts,
    args: SettingsOpenArgs,
) -> Result<SettingsOpenOk, CommandError> {
    // A blank tab goes to the shared parser too, whose refusal lists the tabs (as on the Tauri path).
    let opened = apply::open_settings(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.windows.as_ref(),
        ports.labels.as_ref(),
        ports.control.as_ref(),
        None,
        args.tab.as_deref(),
    )
    .map_err(|error| match error {
        OpenSettingsError::UnknownTab(text) => CommandError::invalid_argument(text),
        OpenSettingsError::NotApplied(text) => not_applied(text),
        // The tab is already written and shown — `CONFLICT` would say nothing was applied (the `theme_error` precedent).
        OpenSettingsError::NotRaised(text) => CommandError::internal(text),
    })?;
    Ok(SettingsOpenOk {
        window: opened.window.window,
        window_id: opened.window.window_id,
        number: opened.window.number,
        view_id: opened.view.to_string(),
        slot_id: opened.slot.to_string(),
        reused: opened.reused,
        pending: opened.pending,
        layout: layout_of(opened.rows),
    })
}

/// The settings service's error kinds into codes of the same name (the service already splits the kinds, unlike the single `CONFLICT` of the layout commands). (TRD S21-storage §5-2)
fn settings_error(error: SettingsError) -> CommandError {
    match error {
        SettingsError::NotFound(message) => CommandError::not_found(message),
        SettingsError::InvalidArgument(message) => CommandError::invalid_argument(message),
        // ADR-0493: the unknown ids travel as `args` (code + args), never only inside the text.
        SettingsError::UnknownIds {
            message,
            key,
            unknown,
            unknown_count,
            known,
        } => {
            let mut args = serde_json::Map::new();
            args.insert("key".to_owned(), key.into());
            args.insert("unknown".to_owned(), unknown.into());
            args.insert("unknown_count".to_owned(), unknown_count.into());
            args.insert("known".to_owned(), known.into());
            CommandError::invalid_argument(message).with_args(args)
        }
        // ADR-0291 R2: a file written by a newer version was not overwritten; retrying gives the same until the file changes (`never`). `INTERNAL` would read like a transient failure.
        SettingsError::Conflict(message) => CommandError::of(ErrorCode::Conflict, message),
        // ADR-0291 R17: the file is re-read on every write, so an unreadable one is usually a briefly held lock: `CONFLICT` · `after-condition` (same split as the daemon roster store · agent `store_command_error`). The daemon lowers that directive to `never` when relaying (as in `restore_error`), so "a bit later again" is carried by the text and the help.
        SettingsError::Unreadable(message) => {
            CommandError::with_retry(ErrorCode::Conflict, message, RetryMode::AfterCondition)
        }
        SettingsError::Internal(message) => CommandError::internal(message),
    }
}
