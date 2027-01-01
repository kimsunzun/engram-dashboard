use std::sync::Arc;

use engram_dashboard_base::path::normalize_spelling;
use engram_dashboard_command::{CommandError, CommandFuture, CommandHandler};
use engram_dashboard_protocol::{ShellKind, TerminalState};

use super::args::{optional_text, optional_window_label, spatial_token, uuid_arg_from, LAYOUT_IDS};
use super::handlers::without_nulls;
use super::layout_rows::layout_of;
use super::pick::Choice;
use super::refusals::{locate_error, not_applied};
use super::{ShellPorts, TerminalOpenArgs, TerminalOpenOk, TerminalShell};
use crate::layout::apply::{self, OpenTerminalError, TargetError, TerminalAsk, TerminalPlace};
use crate::layout::MAIN_WINDOW_LABEL;

/// The handler of `terminal.open` — async and in the future's body, as `agent.spawnInto`'s (`spawn_verb.rs`): it waits for the daemon midway.
// ADR-0603
pub(super) struct OpenTerminal {
    pub(super) ports: Arc<ShellPorts>,
}

impl CommandHandler for OpenTerminal {
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        Box::pin(async move {
            let args: TerminalOpenArgs = serde_json::from_value(args)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let ok = verb_terminal_open(&ports, args).await?;
            let mut answer =
                serde_json::to_value(ok).map_err(|e| CommandError::internal(e.to_string()))?;
            // Only the rows, whose fields are left out rather than null; `failed` is null when the shell runs.
            if let Some(layout) = answer.get_mut("layout") {
                *layout = without_nulls(layout.take());
            }
            Ok(answer)
        })
    }
}

async fn verb_terminal_open(
    ports: &ShellPorts,
    args: TerminalOpenArgs,
) -> Result<TerminalOpenOk, CommandError> {
    let window = optional_window_label(ports, "window", args.window.as_deref())?;
    let shell = args.shell.map(|shell| match shell {
        TerminalShell::PowerShell => ShellKind::PowerShell,
        TerminalShell::Cmd => ShellKind::Cmd,
    });
    let cwd = optional_text("cwd", args.cwd.as_deref())?.map(normalize_spelling);
    let terminal = optional_text("terminal", args.terminal.as_deref())?
        .map(|raw| uuid_arg_from("terminal", raw, "terminal.list"))
        .transpose()?;
    let ask =
        TerminalAsk::of(shell, cwd, terminal, true).map_err(CommandError::invalid_argument)?;
    let layout_id = |field: &str, given: Option<&str>| {
        given
            .map(|raw| uuid_arg_from(field, raw, LAYOUT_IDS))
            .transpose()
    };
    let tab = layout_id("view_id", args.view_id.as_deref())?;
    let slot = layout_id("slot_id", args.slot_id.as_deref())?;
    let word = optional_text("at", args.at.as_deref())?;
    let at = word.map(|word| spatial_token("at", word)).transpose()?;
    let place = match at {
        Some(_) if tab.is_some() || slot.is_some() => {
            return Err(CommandError::invalid_argument(
                "at picks a slot in window's shown tab — give it without view_id and slot_id",
            ))
        }
        Some(at) => TerminalPlace::At {
            window: window.as_deref().unwrap_or(MAIN_WINDOW_LABEL),
            at,
        },
        None => TerminalPlace::In {
            window: window.as_deref(),
            tab,
            slot,
        },
    };
    let placed = apply::open_terminal(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.terminals.as_ref(),
        place,
        ask,
    )
    .await
    .map_err(|error| match (error, word, at) {
        (OpenTerminalError::Unplaced(TargetError::Locate(error)), Some(word), Some(token)) => {
            let said = Choice::spatial("at", "slot_id", None, word, token);
            let refused = locate_error(&ports.state, &said, error);
            CommandError::of(
                refused.code(),
                format!("{} — nothing was opened", refused.message()),
            )
        }
        (error, ..) => not_applied(error.to_string()),
    })?;
    Ok(TerminalOpenOk {
        terminal: placed.out.id.to_string(),
        layout: layout_of(placed.rows),
        failed: match placed.out.state {
            TerminalState::Failed { reason } => Some(reason),
            _ => None,
        },
    })
}
