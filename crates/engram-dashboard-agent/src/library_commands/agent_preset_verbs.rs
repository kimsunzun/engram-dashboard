//! Handlers of the agent-preset commands, the roster summary and launch blocks, and "Preset attached to new agents". The
//! agent named in an answer = `answers.rs`, a refusal's code = `refusals.rs`.
//! What an answer is made of (no second body, nothing read back) = head of `library_commands.rs`.
// ADR-0384

use std::collections::HashMap;

use engram_dashboard_command::CommandError;

use super::answers::named;
use super::port::{LibraryCommandHost, PortClass, RosterSummaryPortRow};
use super::refusals::{coded_error, refusal_error};
use crate::commands::{
    new_agent_preset_row, reject_blanks, resolve, store_refusal, AgentAttachPresetArgs,
    AgentAttachPresetOk, AgentCommandHost, AgentDetachPresetArgs, AgentDetachPresetOk,
    AgentLaunchBlocksArgs, AgentLaunchBlocksOk, AgentNewAgentPresetOk, AgentPresetsArgs,
    AgentPresetsOk, AgentReorderPresetsArgs, AgentReorderPresetsOk, AgentRosterSummaryOk,
    AgentSetNewAgentPresetArgs, AgentSetNewAgentPresetOk, Blank, NewAgentPresetRow, RosterChanged,
    RosterSummaryRow,
};
use crate::launch::Reason;
use crate::profile::{
    is_default_preset_path, AgentLaunch as CoreAgentLaunch, AgentProfile, NewAgentPreset,
    DEFAULT_PRESET_PATH,
};
use crate::types::AgentId;

/// The skip code of a preset that is not in the library (asset-library `gate::NOT_FOUND`).
const SKIP_NOT_FOUND: &str = "not-found";

pub(super) fn verb_agent_presets(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: AgentPresetsArgs,
) -> Result<AgentPresetsOk, CommandError> {
    reject_blanks(&[("target", Some(args.target.as_str()), Blank::NeedsValue)])?;
    let agent = resolve(host, &args.target)?;
    library
        .agent_presets(agent.id)
        .map(|view| named(view, agent.name).into())
        .map_err(|refusal| refusal_error("agent.presets", refusal))
}

/// `agent.rosterSummary` — every agent of one roster read, named from it; an id the library no longer finds is
/// dropped by the port.
pub(super) fn verb_roster_summary(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
) -> Result<AgentRosterSummaryOk, CommandError> {
    let roster = host.roster();
    let ids: Vec<AgentId> = roster.iter().map(|row| row.id).collect();
    let rows = library
        .roster_summary(&ids)
        .map_err(|refusal| refusal_error("agent.rosterSummary", refusal))?;
    let names: HashMap<AgentId, String> = roster
        .into_iter()
        .map(|row| (row.id, row.canonical_name))
        .collect();
    let agents = rows
        .into_iter()
        .filter_map(|row| {
            let name = names.get(&row.agent_id)?.clone();
            let RosterSummaryPortRow {
                agent_id,
                backend,
                mode,
                takes_presets,
                severity,
                reasons,
                skipped,
                omissions,
                last_refusal,
            } = row;
            Some(RosterSummaryRow {
                agent_id: agent_id.to_string(),
                name,
                harness: backend,
                mode,
                takes_presets,
                severity,
                reasons,
                skipped,
                omissions,
                last_refusal,
            })
        })
        .collect();
    Ok(AgentRosterSummaryOk { agents })
}

pub(super) fn verb_launch_blocks(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: AgentLaunchBlocksArgs,
) -> Result<AgentLaunchBlocksOk, CommandError> {
    reject_blanks(&[("target", Some(args.target.as_str()), Blank::NeedsValue)])?;
    let agent = resolve(host, &args.target)?;
    let reasons = library
        .launch_blocks(agent.id)
        .map_err(|refusal| refusal_error("agent.launchBlocks", refusal))?;
    Ok(AgentLaunchBlocksOk {
        agent_id: agent.id.to_string(),
        name: agent.name,
        reasons,
    })
}

/// The `agent.newAgentPreset` fields of `setting`: the preset new agents get (`None` = nothing) and whether it was set.
// ADR-0490
pub(super) fn setting_answer(setting: &NewAgentPreset) -> AgentNewAgentPresetOk {
    let NewAgentPresetRow { preset, set } = new_agent_preset_row(setting);
    AgentNewAgentPresetOk { preset, set }
}

impl From<AgentNewAgentPresetOk> for AgentSetNewAgentPresetOk {
    fn from(AgentNewAgentPresetOk { preset, set }: AgentNewAgentPresetOk) -> Self {
        Self { preset, set }
    }
}

/// `agent.setNewAgentPreset` — the default preset's path is stored as the Default slot unjudged (a preference kept
/// while its file is missing; whether it is there is judged at each creation); another path is judged as
/// `agent.attachPreset` judges it, over an agent with nothing attached; one it would skip refuses with the skip's code.
// ADR-0490
// ADR-0520 decision 6
pub(super) fn verb_set_new_agent_preset(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    notify: &dyn RosterChanged,
    args: AgentSetNewAgentPresetArgs,
) -> Result<AgentSetNewAgentPresetOk, CommandError> {
    const COMMAND: &str = "agent.setNewAgentPreset";
    let Some(preset) = args.preset else {
        return Err(CommandError::invalid_argument(
            "preset is required — a preset path (built-in/presets/default.yaml or a library preset), or null for none",
        ));
    };
    // ADR-0400 decision 18: the write lands only while the library's change number is still the one the path was judged
    //   at — a rename between them rewrites the setting before this write or moves the number, and the path is judged
    //   again.
    loop {
        let (next, change) = match &preset {
            None => (NewAgentPreset::None, None),
            Some(path) if is_default_preset_path(path) => {
                (NewAgentPreset::Path(DEFAULT_PRESET_PATH.to_owned()), None)
            }
            Some(path) => {
                reject_blanks(&[(
                    "preset",
                    Some(path.as_str()),
                    Blank::OrElse("a preset path, or null for none"),
                )])?;
                let judged = library
                    .judge_new_presets(&nothing_attached(), std::slice::from_ref(path), None)
                    .map_err(|refusal| refusal_error(COMMAND, refusal))?;
                if let Some(skip) = judged.skipped.into_iter().next() {
                    let class = match skip.code.as_str() {
                        SKIP_NOT_FOUND => PortClass::NotFound,
                        _ => PortClass::InvalidArgument,
                    };
                    let reason = Reason {
                        code: skip.code,
                        args: skip.args,
                        line: skip.line,
                    };
                    return Err(coded_error(COMMAND, class, &reason, false));
                }
                let attachments = judged.attachments;
                let next = match (
                    attachments.default_preset,
                    attachments.presets.into_iter().next(),
                ) {
                    (true, _) => NewAgentPreset::Path(DEFAULT_PRESET_PATH.to_owned()),
                    (false, Some(attached)) => NewAgentPreset::Path(attached.path),
                    (false, None) => {
                        return Err(CommandError::internal(
                            "the preset was neither attached nor skipped by its judgement",
                        ))
                    }
                };
                (next, judged.change)
            }
        };
        let still = || change.is_none_or(|at| library.change_number() == Some(at));
        let written = host
            .set_new_agent_preset(next.clone(), &still)
            .map_err(|error| {
                store_refusal("set", &error, |reason| {
                    format!("could not set the preset attached to new agents: {reason} — it is unchanged")
                })
            })?;
        if let Some(changed) = written {
            // The registry-level value lives in the profile file: its change is a roster change for every client
            //   (the profile-list trigger), as the screen's settings tab refreshes on it — a value it already held is none.
            if changed {
                notify.roster_changed();
            }
            return Ok(setting_answer(&next).into());
        }
        tracing::debug!(
            judged_at = change,
            "agent.setNewAgentPreset: the library changed between the judgement and the write; judging again"
        );
    }
}

/// The agent a setting's preset is judged over — no harness (a program launch, whose word no tag names), nothing attached.
fn nothing_attached() -> AgentProfile {
    let mut profile = AgentProfile::new(
        String::new(),
        CoreAgentLaunch::program(String::new(), Vec::new()),
        std::path::PathBuf::new(),
        Vec::new(),
        false,
    );
    profile.default_preset = false;
    profile
}

pub(super) fn verb_attach_preset(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: AgentAttachPresetArgs,
) -> Result<AgentAttachPresetOk, CommandError> {
    let after = args.after.as_deref();
    reject_blanks(&[
        ("target", Some(args.target.as_str()), Blank::NeedsValue),
        ("after", after, Blank::OrOmit),
    ])?;
    let agent = resolve(host, &args.target)?;
    library
        .attach_preset(agent.id, &args.presets, after, args.root_generation)
        .map(|answer| AgentAttachPresetOk {
            applied: answer.applied,
            skipped: answer.skipped,
            view: named(answer.view, agent.name),
        })
        .map_err(|refusal| refusal_error("agent.attachPreset", refusal))
}

pub(super) fn verb_detach_preset(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: AgentDetachPresetArgs,
) -> Result<AgentDetachPresetOk, CommandError> {
    reject_blanks(&[("target", Some(args.target.as_str()), Blank::NeedsValue)])?;
    let agent = resolve(host, &args.target)?;
    library
        .detach_preset(
            agent.id,
            &args.presets,
            args.yes.unwrap_or(false),
            args.root_generation,
        )
        .map(|view| named(view, agent.name).into())
        .map_err(|refusal| refusal_error("agent.detachPreset", refusal))
}

pub(super) fn verb_reorder_presets(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: AgentReorderPresetsArgs,
) -> Result<AgentReorderPresetsOk, CommandError> {
    reject_blanks(&[
        ("target", Some(args.target.as_str()), Blank::NeedsValue),
        ("base_rev", Some(args.base_rev.as_str()), Blank::NeedsValue),
    ])?;
    let agent = resolve(host, &args.target)?;
    library
        .reorder_presets(agent.id, &args.order, &args.base_rev, args.root_generation)
        .map(|view| named(view, agent.name).into())
        .map_err(|refusal| refusal_error("agent.reorderPresets", refusal))
}
