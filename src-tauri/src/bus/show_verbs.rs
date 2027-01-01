use std::sync::Arc;

use engram_dashboard_command::{CommandError, CommandFuture, CommandHandler, ErrorCode};

use super::args::{agent_arg, optional_text, text, uuid_arg_from, LAYOUT_IDS};
use super::handlers::without_nulls;
use super::layout_rows::layout_of;
use super::library_verbs::{library_number, library_state_row, view_error};
use super::pick::{Assignee, Choice, SlotPick};
use super::refusals::{not_applied, target_error};
use super::slot_verbs::{slot_content, SlotContentWrite};
use super::{
    AgentPresetsOpenArgs, AgentPresetsOpenOk, AgentPresetsShowBlockedArgs,
    AgentPresetsShowBlockedOk, BlockedOutcome, FocusKind, LibraryViewOpenArgs, LibraryViewOpenOk,
    LibraryViewRevealArgs, LibraryViewRevealOk, PresetsShown, ShellPorts, SlotContentKind,
    SlotFocusLastArgs, SlotFocusLastOk, SlotOpenUniqueArgs, SlotOpenUniqueOk,
};
use crate::agent_presets_window;
use crate::launch_block::{BlockedShown, ShowBlockedRefusal, ShowRefusal};
use crate::layout::apply::{self, ShowSlotError, SlotShown, TargetError};
use crate::layout::find_focus::Wanted;
use crate::layout::library_view;
use crate::layout::{LayoutState, SlotContent};
use crate::light_window::{Asker, LightShown};

/// The handler of `agentPresets.showBlocked` — async (daemon reads), so not [`blocking_handler`]; the body runs inside the
/// future, as in [`SpawnInto`].
pub(super) struct ShowBlocked {
    pub(super) ports: Arc<ShellPorts>,
}

impl CommandHandler for ShowBlocked {
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        Box::pin(async move {
            let args: AgentPresetsShowBlockedArgs = serde_json::from_value(args)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let ok = verb_show_blocked(&ports, args).await?;
            serde_json::to_value(ok).map_err(|e| CommandError::internal(e.to_string()))
        })
    }
}

// ADR-0302 decision 5: an LLM's show request never takes the foreground (`focus` false); no anchor — the bus has no row rectangle,
//   so the window opens over the middle of main.
async fn verb_show_blocked(
    ports: &ShellPorts,
    args: AgentPresetsShowBlockedArgs,
) -> Result<AgentPresetsShowBlockedOk, CommandError> {
    let agent = agent_arg("agent", &args.agent)?;
    let shown = ports
        .launch_blocks
        .show(&agent.to_string(), &Asker::default())
        .await
        .map_err(show_blocked_error)?;
    Ok(AgentPresetsShowBlockedOk {
        shown: match shown.shown {
            BlockedShown::Opened => BlockedOutcome::Opened,
            BlockedShown::Reused => BlockedOutcome::Reused,
            BlockedShown::NotBlocked => BlockedOutcome::NotBlocked,
            BlockedShown::NoWindow => BlockedOutcome::NoWindow,
        },
        reasons: serde_json::Value::Array(shown.reasons),
    })
}

/// The handler of `agentPresets.open`: without an area the agent's preset window — async, as [`ShowBlocked`] — else `in_area`
/// ([`verb_agent_presets_open`]).
// ADR-0591
pub(super) struct OpenPresets {
    pub(super) ports: Arc<ShellPorts>,
    pub(super) in_area: Arc<dyn CommandHandler>,
}

impl CommandHandler for OpenPresets {
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        let in_area = Arc::clone(&self.in_area);
        Box::pin(async move {
            let asked: AgentPresetsOpenArgs = serde_json::from_value(args.clone())
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            // Any of them, so that half an area (`window` alone) is refused there and opens no window.
            let area = [
                &asked.view_id,
                &asked.slot_id,
                &asked.slot_of,
                &asked.at,
                &asked.window,
            ];
            if area.iter().any(|field| field.is_some()) {
                return in_area.call(args).await;
            }
            let ok = verb_open_presets_window(&ports, &asked.agent).await?;
            serde_json::to_value(ok)
                .map(without_nulls)
                .map_err(|e| CommandError::internal(e.to_string()))
        })
    }
}

// ADR-0302 decision 5: no foreground for an LLM; no anchor, so the window opens over the middle of main.
async fn verb_open_presets_window(
    ports: &ShellPorts,
    agent: &str,
) -> Result<AgentPresetsOpenOk, CommandError> {
    let agent = agent_arg("agent", text("agent", agent)?)?;
    let show =
        agent_presets_window::show(&ports.light_windows, &ports.state, agent, &Asker::default())
            .await?;
    Ok(AgentPresetsOpenOk {
        shown: match show.shown {
            LightShown::Opened => PresetsShown::Opened,
            LightShown::Reused => PresetsShown::Reused,
        },
        window: show.window,
        window_id: None,
        view_id: None,
        slot_id: None,
        pending: None,
        layout: None,
    })
}

/// A show refusal as a bus error — the code and args of [`ShowBlockedRefusal`]'s mapping (the human invoke answers the same).
fn show_blocked_error(refusal: ShowRefusal) -> CommandError {
    let parts = ShowBlockedRefusal::from(refusal);
    let code = ErrorCode::from_wire(&parts.code).unwrap_or(ErrorCode::Internal);
    let error = CommandError::of(code, parts.message);
    match parts.args {
        Some(args) if !args.is_empty() => error.with_args(args),
        _ => error,
    }
}

// ── Unique slots · find-and-focus (ADR-0428) ──

/// The area picked by slot_id (+ view_id) | slot_of | at (+ window), or `None` when none of the three is given.
fn optional_pick(
    view_id: Option<&str>,
    slot_id: Option<&str>,
    slot_of: Option<&str>,
    at: Option<&str>,
    window: Option<&str>,
) -> Result<Option<SlotPick>, CommandError> {
    if slot_id.is_none() && slot_of.is_none() && at.is_none() {
        if view_id.is_some() || window.is_some() {
            return Err(CommandError::invalid_argument(
                "view_id goes with slot_id and window with at — give the area too, or neither",
            ));
        }
        return Ok(None);
    }
    SlotPick::read(view_id, slot_id, slot_of, at, window).map(Some)
}

fn show_error(state: &LayoutState, error: ShowSlotError, said: Option<&Choice>) -> CommandError {
    match (error, said) {
        (ShowSlotError::View(error), _) => view_error(error),
        (ShowSlotError::Target(error), Some(said)) => target_error(state, error, said),
        (ShowSlotError::Target(TargetError::Apply(detail)), None) => not_applied(detail),
        (ShowSlotError::Target(error), None) => not_applied(error.to_string()),
        // Shown, not raised — the change stands, so not CONFLICT (as `settings.open`).
        (ShowSlotError::NotRaised(text), _) => CommandError::internal(text),
    }
}

fn now_ms() -> u64 {
    u64::try_from(engram_dashboard_base::time::now_epoch_ms()).unwrap_or(0)
}

pub(super) fn verb_slot_open_unique(
    ports: &ShellPorts,
    args: SlotOpenUniqueArgs,
) -> Result<SlotOpenUniqueOk, CommandError> {
    let pick = optional_pick(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    if matches!(args.content, SlotContentKind::Empty) {
        return Err(CommandError::invalid_argument(
            "content=Empty is never unique — use layout.setSlotContent or slot.close",
        ));
    }
    let agent = optional_text("agent", args.agent.as_deref())?
        .map(|word| agent_arg("agent", word).map(|id| Assignee { arg: "agent", id }))
        .transpose()?;
    let write = slot_content(
        args.content,
        agent,
        None,
        None,
        args.settings_tab.as_deref(),
        args.number,
    )?;
    let content = match write {
        SlotContentWrite::Replace(content) => content,
        // Usage is unique by kind; a new one shows both companies (layout.setSlotContent sets them).
        SlotContentWrite::Usage { .. } => SlotContent::Usage {
            show_claude: true,
            show_codex: true,
        },
    };
    let target = pick.as_ref().map(|p| p.target(ports)).transpose()?;
    let shown = apply::open_unique(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.view_events.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        content,
        target.as_ref(),
        now_ms(),
    )
    .map_err(|e| show_error(&ports.state, e, pick.as_ref().map(|p| &p.said)))?;
    Ok(SlotOpenUniqueOk {
        reused: shown.reused,
        window: shown.window.window,
        window_id: shown.window.window_id,
        view_id: shown.view.to_string(),
        slot_id: shown.slot.to_string(),
        pending: shown.pending,
        layout: layout_of(shown.rows),
    })
}

pub(super) fn verb_slot_focus_last(
    ports: &ShellPorts,
    args: SlotFocusLastArgs,
) -> Result<SlotFocusLastOk, CommandError> {
    let kind = match args.kind {
        FocusKind::Library => crate::layout::find_focus::FocusKind::Library,
        FocusKind::AgentPresets => crate::layout::find_focus::FocusKind::AgentPresets,
        FocusKind::ReferenceGraph => crate::layout::find_focus::FocusKind::ReferenceGraph,
    };
    let library = args.number.map(library_number).transpose()?;
    if library.is_some() && !matches!(args.kind, FocusKind::Library) {
        return Err(CommandError::invalid_argument(
            "number only goes with kind=Library",
        ));
    }
    let agent = optional_text("agent", args.agent.as_deref())?
        .map(|given| agent_arg("agent", given))
        .transpose()?;
    if agent.is_some() && !matches!(args.kind, FocusKind::AgentPresets) {
        return Err(CommandError::invalid_argument(
            "agent only goes with kind=AgentPresets",
        ));
    }
    let exclude = optional_text("exclude", args.exclude.as_deref())?
        .map(|raw| uuid_arg_from("exclude", raw, LAYOUT_IDS))
        .transpose()?;
    let exact = optional_text("slot_id", args.slot_id.as_deref())?
        .map(|raw| uuid_arg_from("slot_id", raw, LAYOUT_IDS))
        .transpose()?;
    let prefer_unlocked = args.prefer_unlocked.unwrap_or(false);
    if prefer_unlocked && !matches!(args.kind, FocusKind::Library) {
        return Err(CommandError::invalid_argument(
            "prefer_unlocked only goes with kind=Library",
        ));
    }
    let wanted = Wanted {
        kind,
        library,
        agent: agent.map(|id| id.to_string()),
        prefer_unlocked,
    };
    let shown = apply::focus_last(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.view_events.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        &wanted,
        exclude,
        exact,
        now_ms(),
    )
    .map_err(|e| show_error(&ports.state, e, None))?;
    Ok(match shown {
        None => SlotFocusLastOk {
            found: false,
            window: None,
            window_id: None,
            view_id: None,
            slot_id: None,
            pending: false,
            layout: Vec::new(),
        },
        Some(shown) => SlotFocusLastOk {
            found: true,
            window: Some(shown.window.window),
            window_id: Some(shown.window.window_id),
            view_id: Some(shown.view.to_string()),
            slot_id: Some(shown.slot.to_string()),
            pending: shown.pending,
            layout: layout_of(shown.rows),
        },
    })
}

pub(super) fn verb_library_open(
    ports: &ShellPorts,
    args: LibraryViewOpenArgs,
) -> Result<LibraryViewOpenOk, CommandError> {
    let number = library_number(args.number)?;
    let pick = optional_pick(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.as_ref().map(|p| p.target(ports)).transpose()?;
    let shown = apply::open_unique(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.view_events.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        SlotContent::Library { number },
        target.as_ref(),
        now_ms(),
    )
    .map_err(|e| show_error(&ports.state, e, pick.as_ref().map(|p| &p.said)))?;
    let state = library_state_row(ports, number)?;
    let SlotShown {
        window,
        view,
        slot,
        reused,
        pending,
        rows,
    } = shown;
    Ok(LibraryViewOpenOk {
        reused,
        window: window.window,
        window_id: window.window_id,
        view_id: view.to_string(),
        slot_id: slot.to_string(),
        pending,
        state,
        layout: layout_of(rows),
    })
}

pub(super) fn verb_library_reveal(
    ports: &ShellPorts,
    args: LibraryViewRevealArgs,
) -> Result<LibraryViewRevealOk, CommandError> {
    let number = args.number.map(library_number).transpose()?;
    let path = library_view::virtual_path("path", &args.path).map_err(view_error)?;
    let (number, shown) = apply::reveal_in_library(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.view_events.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        number,
        &path,
        args.preset.unwrap_or(false),
        now_ms(),
    )
    .map_err(|e| show_error(&ports.state, e, None))?;
    let state = library_state_row(ports, number)?;
    Ok(LibraryViewRevealOk {
        number: u32::from(number),
        reused: shown.reused,
        window: shown.window.window,
        window_id: shown.window.window_id,
        view_id: shown.view.to_string(),
        slot_id: shown.slot.to_string(),
        pending: shown.pending,
        state,
        layout: layout_of(shown.rows),
    })
}

/// `agentPresets.open` with an area.
pub(super) fn verb_agent_presets_open(
    ports: &ShellPorts,
    args: AgentPresetsOpenArgs,
) -> Result<AgentPresetsOpenOk, CommandError> {
    let agent = agent_arg("agent", text("agent", &args.agent)?)?;
    let pick = optional_pick(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.as_ref().map(|p| p.target(ports)).transpose()?;
    let shown = apply::open_agent_presets(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.view_events.as_ref(),
        ports.windows.as_ref(),
        ports.control.as_ref(),
        agent.to_string(),
        target.as_ref(),
        now_ms(),
    )
    .map_err(|e| show_error(&ports.state, e, pick.as_ref().map(|p| &p.said)))?;
    Ok(AgentPresetsOpenOk {
        shown: PresetsShown::Opened,
        window: shown.window.window,
        window_id: Some(shown.window.window_id),
        view_id: Some(shown.view.to_string()),
        slot_id: Some(shown.slot.to_string()),
        pending: Some(shown.pending),
        layout: Some(layout_of(shown.rows)),
    })
}
