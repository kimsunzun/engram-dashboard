use engram_dashboard_command::CommandError;

use super::args::{agent_arg, optional_text, optional_window_arg, window_label};
use super::{LayoutGetArgs, LayoutGetOk, LayoutRow, ShellPorts, SlotKind};
use crate::layout::apply;
use crate::layout::rows::{self, RowFilter};

// ADR-0307: the rows an answer carries are read in the lock that builds the outcome (rule: `pick.rs` head).

pub(super) fn verb_layout_get(
    ports: &ShellPorts,
    args: LayoutGetArgs,
) -> Result<LayoutGetOk, CommandError> {
    let window = optional_window_arg("window", args.window.as_deref())?;
    let agent = optional_text("agent", args.agent.as_deref())?
        .map(|given| agent_arg("agent", given))
        .transpose()?;
    let with_ids = args.ids.unwrap_or(false);
    let window = window
        .as_deref()
        .map(|given| window_label(ports, "window", given))
        .transpose()?;
    // The only failure of this read is lock poisoning — not the state's fault (CONFLICT).
    let rows = apply::layout_rows(&ports.state, &RowFilter { window, agent })
        .map_err(CommandError::internal)?;
    Ok(LayoutGetOk {
        rows: rows.into_iter().map(|row| row_of(row, with_ids)).collect(),
    })
}

// The rows of the tab the write changed, without ids (rule §4 · areas are called by name · word).
pub(super) fn layout_of(rows: Vec<rows::LayoutRow>) -> Vec<LayoutRow> {
    rows.into_iter().map(|row| row_of(row, false)).collect()
}

// With ids = false the four layout ids are emptied and left out of the answer ([`without_nulls`]).
fn row_of(row: rows::LayoutRow, ids: bool) -> LayoutRow {
    LayoutRow {
        window: row.window,
        window_number: row.window_number,
        tab_index: row.tab_index,
        tab_name: row.tab_name,
        tab_active: row.tab_active,
        content: match row.content {
            rows::SlotKind::Empty => SlotKind::Empty,
            rows::SlotKind::Agent => SlotKind::Agent,
            rows::SlotKind::AgentList => SlotKind::AgentList,
            rows::SlotKind::Usage => SlotKind::Usage,
            rows::SlotKind::ReferenceGraph => SlotKind::ReferenceGraph,
            rows::SlotKind::Settings => SlotKind::Settings,
            rows::SlotKind::Library => SlotKind::Library,
            rows::SlotKind::AgentPresets => SlotKind::AgentPresets,
            rows::SlotKind::Terminal => SlotKind::Terminal,
            rows::SlotKind::Unknown => SlotKind::Unknown,
        },
        agent: row.agent,
        library: row.library,
        presets_of: row.presets_of,
        terminal: row.terminal.map(|id| id.to_string()),
        focused: row.focused,
        expanded: row.expanded,
        x: row.x,
        y: row.y,
        w: row.w,
        h: row.h,
        window_id: ids.then_some(row.window_id),
        tab: ids.then(|| row.tab.to_string()),
        slot_id: ids.then(|| row.slot.to_string()),
        agent_id: row.agent_id.filter(|_| ids),
    }
}
