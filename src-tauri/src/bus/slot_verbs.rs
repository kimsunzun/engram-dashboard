use engram_dashboard_command::CommandError;
use uuid::Uuid;

use super::args::{
    optional_text, optional_window_arg, optional_window_label, text, uuid_arg, uuid_arg_from,
    window_label,
};
use super::layout_rows::layout_of;
use super::pick::{Assignee, SlotPick};
use super::refusals::{not_applied, target_error};
use super::{
    LayoutSetSlotContentArgs, LayoutSetSlotContentOk, RatioOutcome, ShellPorts,
    SlotAssignAgentArgs, SlotAssignAgentOk, SlotCloseArgs, SlotCloseOk, SlotCollapseArgs,
    SlotCollapseOk, SlotContentKind, SlotExpandArgs, SlotExpandOk, SlotFocusArgs, SlotFocusOk,
    SlotPopoutArgs, SlotPopoutOk, SlotResolveSpatialArgs, SlotResolveSpatialOk, SlotSplitArgs,
    SlotSplitOk, SplitDirection, SplitListArgs, SplitListOk, SplitRow, SplitSetRatioArgs,
    SplitSetRatioOk,
};
use crate::layout::apply;
use crate::layout::types::{check_library_number, TERMINAL_NEEDS_OPENING};
use crate::layout::{SettingsTabId, SlotContent, SplitDir};

// ADR-0227
pub(super) fn verb_split_set_ratio(
    ports: &ShellPorts,
    args: SplitSetRatioArgs,
) -> Result<SplitSetRatioOk, CommandError> {
    let view = uuid_arg("view_id", &args.view_id)?;
    let split = uuid_arg_from("split_id", &args.split_id, "split.list")?;
    // JSON cannot carry NaN · ±∞, so deserialization usually bounces it first; this is the net for when that breaks. Unfiltered here, the manager's same refusal would go out as `CONFLICT` and read like "the state's fault".
    if !args.ratio.is_finite() {
        return Err(CommandError::invalid_argument(format!(
            "ratio must be a finite number, got {}",
            args.ratio
        )));
    }
    let applied =
        apply::set_split_ratio(&ports.state, ports.events.as_ref(), view, split, args.ratio)
            .map_err(not_applied)?;
    Ok(SplitSetRatioOk {
        ratio: applied.ratio,
        outcome: match applied.outcome {
            crate::layout::types::SplitRatioOutcome::Applied => RatioOutcome::Applied,
            crate::layout::types::SplitRatioOutcome::Unchanged => RatioOutcome::Unchanged,
            crate::layout::types::SplitRatioOutcome::TooSmall => RatioOutcome::TooSmall,
        },
    })
}

// ADR-0227
pub(super) fn verb_split_list(
    ports: &ShellPorts,
    args: SplitListArgs,
) -> Result<SplitListOk, CommandError> {
    let view = uuid_arg("view_id", &args.view_id)?;
    let splits = apply::list_splits(&ports.state, view).map_err(not_applied)?;
    let ids = |slots: Vec<Uuid>| -> Vec<String> { slots.iter().map(Uuid::to_string).collect() };
    Ok(SplitListOk {
        splits: splits
            .into_iter()
            .map(|s| SplitRow {
                split_id: s.id.to_string(),
                dir: match s.dir {
                    SplitDir::LeftRight => SplitDirection::LeftRight,
                    SplitDir::TopBottom => SplitDirection::TopBottom,
                },
                ratio: s.ratio,
                a_slots: ids(s.a_slots),
                b_slots: ids(s.b_slots),
            })
            .collect(),
    })
}

pub(super) fn verb_resolve_spatial(
    ports: &ShellPorts,
    args: SlotResolveSpatialArgs,
) -> Result<SlotResolveSpatialOk, CommandError> {
    let token = text("token", &args.token)?;
    let window = optional_window_label(ports, "window", args.window.as_deref())?;
    let view = args
        .view_id
        .as_deref()
        .map(|raw| uuid_arg("view_id", raw))
        .transpose()?;
    let slot = apply::resolve_spatial(&ports.state, token, window.as_deref(), view)
        .map_err(not_applied)?;
    Ok(SlotResolveSpatialOk {
        slot_id: slot.map(|id| id.to_string()),
    })
}

// ── Widened area verbs — area = slot_id (+view_id) | slot_of | at (+window) ── (TRD S28 §7)
// Argument check without a lock, then resolve and change the target inside one lock, rows taken there too (rule: `pick.rs` head).
// ADR-0307

pub(super) fn verb_slot_focus(
    ports: &ShellPorts,
    args: SlotFocusArgs,
) -> Result<SlotFocusOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.target(ports)?;
    let focused = apply::focus_slot_at(&ports.state, ports.events.as_ref(), &target)
        .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotFocusOk {
        layout: layout_of(focused.rows),
    })
}

// ADR-0574
pub(super) fn verb_slot_expand(
    ports: &ShellPorts,
    args: SlotExpandArgs,
) -> Result<SlotExpandOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.target(ports)?;
    let expanded = apply::expand_slot_at(&ports.state, ports.events.as_ref(), &target)
        .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotExpandOk {
        layout: layout_of(expanded.rows),
    })
}

// ADR-0574
pub(super) fn verb_slot_collapse(
    ports: &ShellPorts,
    args: SlotCollapseArgs,
) -> Result<SlotCollapseOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.target(ports)?;
    let collapsed = apply::collapse_slot_at(&ports.state, ports.events.as_ref(), &target)
        .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotCollapseOk {
        layout: layout_of(collapsed.rows),
    })
}

pub(super) fn verb_slot_split(
    ports: &ShellPorts,
    args: SlotSplitArgs,
) -> Result<SlotSplitOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let dir = match args.dir {
        SplitDirection::LeftRight => SplitDir::LeftRight,
        SplitDirection::TopBottom => SplitDir::TopBottom,
    };
    let target = pick.target(ports)?;
    let split = apply::split_slot_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        &target,
        dir,
    )
    .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotSplitOk {
        slot_id: split.out.to_string(),
        layout: layout_of(split.rows),
    })
}

pub(super) fn verb_slot_close(
    ports: &ShellPorts,
    args: SlotCloseArgs,
) -> Result<SlotCloseOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let target = pick.target(ports)?;
    let closed = apply::close_slot_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        &target,
    )
    .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotCloseOk {
        layout: layout_of(closed.rows),
    })
}

pub(super) fn verb_slot_popout(
    ports: &ShellPorts,
    args: SlotPopoutArgs,
) -> Result<SlotPopoutOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let to_window = optional_window_arg("to_window", args.to_window.as_deref())?;
    let target = pick.target(ports)?;
    let to_window = to_window
        .as_deref()
        .map(|given| window_label(ports, "to_window", given))
        .transpose()?;
    let popped = apply::move_slot_to_window_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.windows.as_ref(),
        ports.labels.as_ref(),
        &target,
        to_window,
    )
    .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    // ★Not called `view_id`★: this command's arguments already have `view_id` (the **original** tab to detach from); the same name in the answer would mean the opposite side, and a caller feeding the answer back would pick the new tab instead of the original. `new_` keeps that the value is a view id, so it plugs into `view_id` of `tab.rename` · `tab.switch`. The service-side name is `tab` (frontend wire).
    Ok(SlotPopoutOk {
        window: popped.out.window,
        new_view_id: popped.out.tab.to_string(),
        window_id: popped.out.window_id,
        number: popped.out.number,
        layout: layout_of(popped.rows),
    })
}

pub(super) fn verb_slot_assign_agent(
    ports: &ShellPorts,
    args: SlotAssignAgentArgs,
) -> Result<SlotAssignAgentOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let agent = Assignee::read(args.agent_id.as_deref(), args.assign.as_deref())?.ok_or_else(
        || {
            CommandError::invalid_argument(
                "the agent to put in the slot is missing — give one of assign (its name or id), agent_id",
            )
        },
    )?;
    let target = pick.target(ports)?;
    let assigned = apply::assign_agent_at(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        &target,
        agent.id.to_string(),
    )
    .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(SlotAssignAgentOk {
        layout: layout_of(assigned.rows),
    })
}

pub(super) fn verb_set_slot_content(
    ports: &ShellPorts,
    args: LayoutSetSlotContentArgs,
) -> Result<LayoutSetSlotContentOk, CommandError> {
    let pick = SlotPick::read(
        args.view_id.as_deref(),
        args.slot_id.as_deref(),
        args.slot_of.as_deref(),
        args.at.as_deref(),
        args.window.as_deref(),
    )?;
    let agent = Assignee::read(args.agent_id.as_deref(), args.assign.as_deref())?;
    let write = slot_content(
        args.content,
        agent,
        args.show_claude,
        args.show_codex,
        args.settings_tab.as_deref(),
        args.number,
    )?;
    let target = pick.target(ports)?;
    let (state, subs, events) = (&ports.state, ports.subs.as_ref(), ports.events.as_ref());
    let written = match write {
        SlotContentWrite::Replace(content) => {
            apply::set_slot_content_at(state, subs, events, &target, content)
        }
        SlotContentWrite::Usage {
            show_claude,
            show_codex,
        } => apply::set_usage_slot_at(state, subs, events, &target, show_claude, show_codex),
    }
    .map_err(|error| target_error(&ports.state, error, &pick.said))?;
    Ok(LayoutSetSlotContentOk {
        layout: layout_of(written.rows),
    })
}

/// What one bus call writes into a slot. `Usage` must fill omitted fields with the slot's current values, so it becomes a [`SlotContent`] only inside the ViewManager lock (`apply::set_usage_slot_at`).
pub(super) enum SlotContentWrite {
    Replace(SlotContent),
    Usage {
        show_claude: Option<bool>,
        show_codex: Option<bool>,
    },
}

/// Tag + side fields → what to write into the slot. ★A mismatched combination is bounced, not silently fixed★: `Agent` without an agent would become an empty slot, `Empty` with an agent would make the caller think it is attached, non-`Usage` with `show_*` would make the caller think a company was turned on, and non-`Settings` with `settings_tab` would make the caller think a settings tab opened.
pub(super) fn slot_content(
    kind: SlotContentKind,
    agent: Option<Assignee>,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
    settings_tab: Option<&str>,
    number: Option<u32>,
) -> Result<SlotContentWrite, CommandError> {
    let shows = show_claude.is_some() || show_codex.is_some();
    let settings_tab = optional_text("settings_tab", settings_tab)?;
    if settings_tab.is_some() && !matches!(kind, SlotContentKind::Settings) {
        return Err(CommandError::invalid_argument(
            "settings_tab only applies to content=Settings, so drop this field",
        ));
    }
    if number.is_some() && !matches!(kind, SlotContentKind::Library) {
        return Err(CommandError::invalid_argument(
            "number only applies to content=Library, so drop this field",
        ));
    }
    let write = match (kind, agent) {
        (SlotContentKind::Agent, Some(agent)) => SlotContentWrite::Replace(SlotContent::Agent {
            agent_id: agent.id.to_string(),
        }),
        (SlotContentKind::Agent, None) => {
            return Err(CommandError::invalid_argument(
                "content=Agent needs assign (the agent's name or id) or agent_id — use slot.assignAgent if you only want to attach a running agent",
            ))
        }
        // ADR-0428
        (SlotContentKind::AgentPresets, Some(agent)) => {
            SlotContentWrite::Replace(SlotContent::AgentPresets {
                agent_id: agent.id.to_string(),
            })
        }
        (SlotContentKind::AgentPresets, None) => {
            return Err(CommandError::invalid_argument(
                "content=AgentPresets needs the agent whose presets it edits (its name or id)",
            ))
        }
        (_, Some(agent)) => {
            return Err(CommandError::invalid_argument(format!(
                "{} only applies to content=Agent or AgentPresets, so drop this field",
                agent.arg
            )))
        }
        // ADR-0428: the number is checked here; another area showing it is the manager's CONFLICT.
        (SlotContentKind::Library, None) => {
            let number = number.ok_or_else(|| {
                CommandError::invalid_argument("content=Library needs number (1–4)")
            })?;
            SlotContentWrite::Replace(SlotContent::Library {
                number: check_library_number(number).map_err(CommandError::invalid_argument)?,
            })
        }
        (SlotContentKind::Usage, None) => {
            return Ok(SlotContentWrite::Usage {
                show_claude,
                show_codex,
            })
        }
        (SlotContentKind::Empty, None) => SlotContentWrite::Replace(SlotContent::Empty),
        (SlotContentKind::AgentList, None) => SlotContentWrite::Replace(SlotContent::AgentList),
        (SlotContentKind::ReferenceGraph, None) => {
            SlotContentWrite::Replace(SlotContent::ReferenceGraph)
        }
        // ADR-0603
        (SlotContentKind::Terminal, None) => {
            return Err(CommandError::invalid_argument(TERMINAL_NEEDS_OPENING))
        }
        // ADR-0462: only an openable tab is written (the refusal lists them).
        (SlotContentKind::Settings, None) => {
            let tab = settings_tab
                .map_or(Ok(SettingsTabId::DEFAULT), SettingsTabId::parse)
                .map_err(CommandError::invalid_argument)?;
            SlotContentWrite::Replace(SlotContent::Settings {
                tab: tab.id().to_string(),
            })
        }
    };
    if shows {
        return Err(CommandError::invalid_argument(
            "show_claude/show_codex only apply to content=Usage, so drop these fields",
        ));
    }
    Ok(write)
}
