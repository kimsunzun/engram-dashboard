use engram_dashboard_command::{CommandError, ErrorCode};

use super::args::optional_text;
use super::{
    AgentPresetsSetCollapseArgs, AgentPresetsSetCollapseOk, LayoutPorts, LibraryViewGetArgs,
    LibraryViewGetOk, LibraryViewNavigateArgs, LibraryViewNavigateOk, LibraryViewRow,
    LibraryViewSelectArgs, LibraryViewSelectOk, LibraryViewSetCollapseArgs,
    LibraryViewSetCollapseOk, LibraryViewSetLayoutArgs, LibraryViewSetLayoutOk,
    LibraryViewSetLockArgs, LibraryViewSetLockOk, PresetsArea,
};
use crate::layout::library_view::{self, LayoutChange, LibraryViewState, ViewRefused};
use crate::layout::types::check_library_number;

pub(super) fn view_error(error: ViewRefused) -> CommandError {
    match error {
        ViewRefused::Invalid(text) => CommandError::invalid_argument(text),
        ViewRefused::Full { text, args } => {
            CommandError::of(ErrorCode::Conflict, text).with_args(args)
        }
        ViewRefused::Coded { text, code } => {
            let mut args = serde_json::Map::new();
            args.insert("code".to_string(), code.into());
            CommandError::invalid_argument(text).with_args(args)
        }
        ViewRefused::Held { text, args } => {
            CommandError::of(ErrorCode::Conflict, text).with_args(args)
        }
    }
}

/// The shared header toggles set so far, open ones first.
fn collapse_ids(mgr: &crate::layout::ViewManager) -> (Vec<String>, Vec<String>) {
    let (open, closed): (Vec<_>, Vec<_>) =
        mgr.library_collapse().iter().partition(|(_, open)| **open);
    (
        open.into_iter().map(|(id, _)| id.clone()).collect(),
        closed.into_iter().map(|(id, _)| id.clone()).collect(),
    )
}

pub(super) fn library_number(raw: u32) -> Result<u8, CommandError> {
    check_library_number(raw).map_err(CommandError::invalid_argument)
}

fn library_row(mgr: &crate::layout::ViewManager, number: u8) -> LibraryViewRow {
    let LibraryViewState {
        folder,
        selection,
        selection_kinds,
        expanded,
        show_builtin,
        widths,
        sort_column,
        sort_descending,
        filter,
        locked,
    } = mgr.library_view(number);
    let history = mgr.library_history(number);
    LibraryViewRow {
        number: u32::from(number),
        open: mgr.library_slot(number).is_some(),
        folder,
        selection,
        selection_kinds,
        expanded,
        show_builtin,
        widths,
        sort_column,
        sort_descending,
        filter,
        locked,
        can_back: history.can_back(),
        can_forward: history.can_forward(),
    }
}

// ── Library view state ──
// ADR-0428

/// One library view-state write under the layout lock; its notices go out after the lock is released. Answers that number's row.
fn library_write(
    ports: &LayoutPorts,
    number: u8,
    write: impl FnOnce(&mut crate::layout::ViewManager) -> Result<library_view::ViewNews, ViewRefused>,
) -> Result<LibraryViewRow, CommandError> {
    let (row, news) = {
        let mut mgr = ports
            .state
            .0
            .lock()
            .map_err(|e| CommandError::internal(e.to_string()))?;
        let news = write(&mut mgr).map_err(view_error)?;
        (library_row(&mgr, number), news)
    };
    library_view::tell(ports.view_events.as_ref(), &news);
    Ok(row)
}

pub(super) fn library_state_row(
    ports: &LayoutPorts,
    number: u8,
) -> Result<LibraryViewRow, CommandError> {
    let mgr = ports
        .state
        .0
        .lock()
        .map_err(|e| CommandError::internal(e.to_string()))?;
    Ok(library_row(&mgr, number))
}

pub(super) fn verb_library_navigate(
    ports: &LayoutPorts,
    args: LibraryViewNavigateArgs,
) -> Result<LibraryViewNavigateOk, CommandError> {
    let number = library_number(args.number)?;
    let folder = optional_text("folder", args.folder.as_deref())?;
    library_write(ports, number, |mgr| mgr.library_navigate(number, folder))
        .map(|state| LibraryViewNavigateOk { state })
}

pub(super) fn verb_library_step(
    ports: &LayoutPorts,
    number: u32,
    forward: bool,
) -> Result<(bool, LibraryViewRow), CommandError> {
    let number = library_number(number)?;
    let mut moved = false;
    let state = library_write(ports, number, |mgr| {
        let news = mgr.library_step(number, forward)?;
        moved = news.is_some();
        Ok(news.unwrap_or_default())
    })?;
    Ok((moved, state))
}

pub(super) fn verb_library_select(
    ports: &LayoutPorts,
    args: LibraryViewSelectArgs,
) -> Result<LibraryViewSelectOk, CommandError> {
    let number = library_number(args.number)?;
    let kinds = args.kinds.unwrap_or_default();
    library_write(ports, number, |mgr| {
        mgr.library_select(number, &args.paths, &kinds)
    })
    .map(|state| LibraryViewSelectOk { state })
}

pub(super) fn verb_library_set_lock(
    ports: &LayoutPorts,
    args: LibraryViewSetLockArgs,
) -> Result<LibraryViewSetLockOk, CommandError> {
    let number = library_number(args.number)?;
    let path = optional_text("path", args.path.as_deref())?;
    library_write(ports, number, |mgr| {
        mgr.library_set_lock(number, args.locked, path)
    })
    .map(|state| LibraryViewSetLockOk { state })
}

pub(super) fn verb_library_set_layout(
    ports: &LayoutPorts,
    args: LibraryViewSetLayoutArgs,
) -> Result<LibraryViewSetLayoutOk, CommandError> {
    let number = library_number(args.number)?;
    let sort_column = optional_text("sort_column", args.sort_column.as_deref())?
        .map(|column| (!column.trim().eq_ignore_ascii_case("none")).then(|| column.to_string()));
    let change = LayoutChange {
        widths: args.widths,
        sort_column,
        sort_descending: args.sort_descending,
        filter: args.filter,
        expanded: args.expanded,
        show_builtin: args.show_builtin,
    };
    library_write(ports, number, |mgr| mgr.library_set_layout(number, change))
        .map(|state| LibraryViewSetLayoutOk { state })
}

pub(super) fn verb_library_get(
    ports: &LayoutPorts,
    args: LibraryViewGetArgs,
) -> Result<LibraryViewGetOk, CommandError> {
    let number = library_number(args.number)?;
    let mgr = ports
        .state
        .0
        .lock()
        .map_err(|e| CommandError::internal(e.to_string()))?;
    let holder = mgr.library_holder(number, None);
    let (open_ids, closed_ids) = collapse_ids(&mgr);
    Ok(LibraryViewGetOk {
        state: library_row(&mgr, number),
        window_id: holder
            .as_ref()
            .and_then(|c| mgr.windows.get(&c.window))
            .map(|w| w.window_id.clone()),
        slot_id: holder.map(|c| c.slot.to_string()),
        open_ids,
        closed_ids,
    })
}

pub(super) fn verb_library_set_collapse(
    ports: &LayoutPorts,
    args: LibraryViewSetCollapseArgs,
) -> Result<LibraryViewSetCollapseOk, CommandError> {
    let ((open_ids, closed_ids), news) = {
        let mut mgr = ports
            .state
            .0
            .lock()
            .map_err(|e| CommandError::internal(e.to_string()))?;
        let news = mgr
            .library_set_collapse(&args.id, args.open)
            .map_err(view_error)?;
        (collapse_ids(&mgr), news)
    };
    library_view::tell(ports.view_events.as_ref(), &news);
    Ok(LibraryViewSetCollapseOk {
        open_ids,
        closed_ids,
    })
}

pub(super) fn verb_agent_presets_set_collapse(
    ports: &LayoutPorts,
    args: AgentPresetsSetCollapseArgs,
) -> Result<AgentPresetsSetCollapseOk, CommandError> {
    let (now, news) = {
        let mut mgr = ports
            .state
            .0
            .lock()
            .map_err(|e| CommandError::internal(e.to_string()))?;
        let news = mgr
            .set_agent_presets_collapse(
                matches!(args.area, PresetsArea::WorkingFolder),
                args.collapsed,
            )
            .map_err(view_error)?;
        (mgr.agent_presets_collapse(), news)
    };
    library_view::tell(ports.view_events.as_ref(), &news);
    Ok(AgentPresetsSetCollapseOk {
        working_folder: now.working_folder,
        presets: now.presets,
    })
}
