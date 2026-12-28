use engram_dashboard_command::CommandError;

use super::args::{optional_text, optional_window_arg, share_arg, text, window_label};
use super::docking::{dock_by_target, DockSaid};
use super::layout_rows::layout_of;
use super::pick::{after_choice, beside_choice, tab_choice, view_choice, ChoiceBy};
use super::refusals::{not_applied, target_error};
use super::{
    DockSide, ShellPorts, TabCloseArgs, TabCloseOk, TabCreateArgs, TabCreateOk, TabDetachArgs,
    TabDetachOk, TabDockArgs, TabDockOk, TabListArgs, TabListOk, TabMoveArgs, TabMoveOk,
    TabRenameArgs, TabRenameOk, TabRow, TabSwitchArgs, TabSwitchOk,
};
use crate::layout::apply::{self, TabBarSpot, TargetDest, WindowPlace};
use crate::layout::dock;

// ── Verbs ────────────────────────────────────────────────────────────────────

pub(super) fn verb_tab_create(
    ports: &ShellPorts,
    args: TabCreateArgs,
) -> Result<TabCreateOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    let name = optional_text("name", args.name.as_deref())?.map(str::trim);
    let view_id = apply::create_tab(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        &window,
        name.map(str::to_string),
    )
    .map_err(not_applied)?;
    Ok(TabCreateOk {
        view_id: view_id.to_string(),
    })
}

pub(super) fn verb_tab_list(
    ports: &ShellPorts,
    args: TabListArgs,
) -> Result<TabListOk, CommandError> {
    let window = window_label(ports, "window", &args.window)?;
    let tabs = apply::list_tabs(&ports.state, &window).map_err(not_applied)?;
    Ok(TabListOk {
        window: tabs.label,
        tabs: tabs
            .tabs
            .into_iter()
            .map(|meta| TabRow {
                id: meta.id.to_string(),
                name: meta.name,
                named: meta.named,
                expanded: meta.expanded,
            })
            .collect(),
        active: tabs.active.to_string(),
        version: tabs.version,
    })
}

// The verbs below take a target: argument check without a lock, then resolve and change it inside one lock, rows taken there too (rule: `pick.rs` head).
// ADR-0307

pub(super) fn verb_tab_move(
    ports: &ShellPorts,
    args: TabMoveArgs,
) -> Result<TabMoveOk, CommandError> {
    // Accepted and refused so that a call confusing it with the `window` of `tab.dock` does not silently become an in-place reorder.
    if args.window.is_some() {
        return Err(CommandError::invalid_argument(
            "tab.move's destination is to_window — it takes no window argument",
        ));
    }
    let subject = tab_choice(args.tab.as_deref(), args.tab_of.as_deref())?;
    let to_window = optional_window_arg("to_window", args.to_window.as_deref())?;
    let after = after_choice(args.after_tab.as_deref(), args.after_tab_of.as_deref())?;
    let index = args.index.map(|i| usize::try_from(i).unwrap_or(usize::MAX));
    match (&to_window, &after, index) {
        (Some(_), Some(after), _) => {
            return Err(CommandError::invalid_argument(format!(
                "give only one of to_window, after_tab, after_tab_of — they all say where the tab goes, got to_window and {}",
                after.arg
            )))
        }
        (None, Some(after), Some(_)) => {
            return Err(CommandError::invalid_argument(format!(
                "index does not apply with {} — the tab goes right after that tab",
                after.arg
            )))
        }
        (None, None, None) => {
            return Err(CommandError::invalid_argument(
                "say where the tab goes: to_window, after_tab, after_tab_of, or index (a place in its own window's tab bar, from 0)",
            ))
        }
        _ => {}
    }
    let tab = subject.tab_target()?;
    let spot = match &after {
        Some(after) => TabBarSpot::After(after.tab_target()?),
        None => TabBarSpot::At {
            window: to_window
                .as_deref()
                .map(|given| window_label(ports, "to_window", given))
                .transpose()?,
            index,
        },
    };
    let said = DockSaid {
        command: "tab.move",
        subject,
        dest: after,
    };
    let m = dock_by_target(ports, tab, TargetDest::TabBar(spot), &said)?;
    Ok(TabMoveOk {
        changed: m.changed,
        window: m.window,
        window_id: m.window_id,
        number: m.number,
        tab: m.tab,
        tab_index: m.tab_index,
        layout: m.layout,
    })
}

pub(super) fn verb_tab_dock(
    ports: &ShellPorts,
    args: TabDockArgs,
) -> Result<TabDockOk, CommandError> {
    let subject = tab_choice(args.tab.as_deref(), args.tab_of.as_deref())?;
    let beside = beside_choice(
        args.beside_slot.as_deref(),
        args.beside.as_deref(),
        args.beside_at.as_deref(),
    )?;
    let window = optional_window_arg("window", args.window.as_deref())?;
    if window.is_some() && !matches!(beside.by, ChoiceBy::At(_)) {
        return Err(CommandError::invalid_argument(
            "window only goes with beside_at — it names the window whose shown tab the word is read in",
        ));
    }
    let share = args.share.map(share_arg).transpose()?;
    let whole = args.whole.unwrap_or(false);
    let side = match args.side {
        DockSide::Left => dock::DockSide::Left,
        DockSide::Right => dock::DockSide::Right,
        DockSide::Top => dock::DockSide::Top,
        DockSide::Bottom => dock::DockSide::Bottom,
    };
    let tab = subject.tab_target()?;
    let window = window
        .as_deref()
        .map(|given| window_label(ports, "window", given))
        .transpose()?;
    let to = TargetDest::Seam {
        beside: beside.slot_target(whole, window)?,
        whole,
        side,
        share,
    };
    let said = DockSaid {
        command: "tab.dock",
        subject,
        dest: Some(beside),
    };
    let m = dock_by_target(ports, tab, to, &said)?;
    Ok(TabDockOk {
        changed: m.changed,
        window: m.window,
        window_id: m.window_id,
        number: m.number,
        tab: m.tab,
        tab_index: m.tab_index,
        layout: m.layout,
    })
}

pub(super) fn verb_tab_detach(
    ports: &ShellPorts,
    args: TabDetachArgs,
) -> Result<TabDetachOk, CommandError> {
    let subject = tab_choice(args.tab.as_deref(), args.tab_of.as_deref())?;
    let tab = subject.tab_target()?;
    // No position or size is picked: a new window takes the label default position and the apply service's size, and a lone popout (reuse) moves to the received position — so leave them empty for that window to stay in place. (TRD S28 §4-3)
    let to = TargetDest::NewWindow {
        at: WindowPlace {
            pos: None,
            size: None,
        },
    };
    let said = DockSaid {
        command: "tab.detach",
        subject,
        dest: None,
    };
    let m = dock_by_target(ports, tab, to, &said)?;
    Ok(TabDetachOk {
        changed: m.changed,
        window: m.window,
        window_id: m.window_id,
        number: m.number,
        tab: m.tab,
        tab_index: m.tab_index,
        layout: m.layout,
    })
}

// ── Widened tab verbs — tab = view_id | tab_of · window (known from the tab if omitted) ── (TRD S28 §7)

pub(super) fn verb_tab_switch(
    ports: &ShellPorts,
    args: TabSwitchArgs,
) -> Result<TabSwitchOk, CommandError> {
    let tab = view_choice(args.view_id.as_deref(), args.tab_of.as_deref())?;
    let window = optional_window_arg("window", args.window.as_deref())?;
    let target = tab.tab_target()?;
    let window = window
        .as_deref()
        .map(|given| window_label(ports, "window", given))
        .transpose()?;
    apply::switch_tab_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        window.as_deref(),
        &target,
    )
    .map_err(|error| target_error(&ports.state, error, &tab))?;
    Ok(TabSwitchOk {})
}

pub(super) fn verb_tab_close(
    ports: &ShellPorts,
    args: TabCloseArgs,
) -> Result<TabCloseOk, CommandError> {
    let tab = view_choice(args.view_id.as_deref(), args.tab_of.as_deref())?;
    let window = optional_window_arg("window", args.window.as_deref())?;
    let target = tab.tab_target()?;
    let window = window
        .as_deref()
        .map(|given| window_label(ports, "window", given))
        .transpose()?;
    let closed = apply::close_tab_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.windows.as_ref(),
        window.as_deref(),
        &target,
    )
    .map_err(|error| target_error(&ports.state, error, &tab))?;
    Ok(TabCloseOk {
        layout: layout_of(closed.rows),
    })
}

pub(super) fn verb_tab_rename(
    ports: &ShellPorts,
    args: TabRenameArgs,
) -> Result<TabRenameOk, CommandError> {
    let tab = view_choice(args.view_id.as_deref(), args.tab_of.as_deref())?;
    let name = text("name", &args.name)?.trim().to_string();
    let target = tab.tab_target()?;
    apply::rename_tab_at(&ports.state, ports.events.as_ref(), &target, name)
        .map_err(|error| target_error(&ports.state, error, &tab))?;
    Ok(TabRenameOk {})
}
