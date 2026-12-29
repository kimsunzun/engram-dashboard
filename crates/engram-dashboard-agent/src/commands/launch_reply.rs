use engram_dashboard_command::CommandError;

use super::args::{reject_blanks, Blank};
use super::host::{AgentCommandHost, StartedAgent};
use super::resolve::{resolve, state_of};
use super::runtime_status::{runtime_entry_row, RuntimeStatusHost};
use super::{
    AgentNoticesShownArgs, AgentNoticesShownOk, AgentSpawnOk, LaunchNoticeRow, SpawnRuntimeRow,
};
use crate::launch::{notice_text, LaunchBlocked, Notice};
use crate::types::AgentStatus;

/// The screen's acknowledgement of a launch's notices. No roster notification: the notice record is not on the roster
/// rows.
// ADR-0491
pub(super) fn verb_notices_shown(
    host: &dyn AgentCommandHost,
    args: AgentNoticesShownArgs,
) -> Result<AgentNoticesShownOk, CommandError> {
    let target = args.target.as_str();
    reject_blanks(&[("target", Some(target), Blank::NeedsValue)])?;
    let id = resolve(host, target)?.id;
    Ok(AgentNoticesShownOk {
        recorded: host.notices_shown(id, &args.token),
    })
}

pub(super) fn started_payload(
    started: StartedAgent,
    created: bool,
    runtime: &dyn RuntimeStatusHost,
) -> AgentSpawnOk {
    AgentSpawnOk {
        agent_id: started.id.to_string(),
        name: started.name,
        state: state_of(Some(&started.status)).to_string(),
        created,
        notices: started.notices.into_iter().map(launch_notice_row).collect(),
        runtime: spawn_runtime_row(&started.status, runtime),
        attached: None,
        skipped: Vec::new(),
    }
}

/// A preparing agent's adapter with its state in the store's current snapshot — `None` for any other status, or when the
/// snapshot no longer lists that adapter.
// ADR-0475
fn spawn_runtime_row(
    status: &AgentStatus,
    runtime: &dyn RuntimeStatusHost,
) -> Option<SpawnRuntimeRow> {
    let AgentStatus::Preparing { runtime: wanted } = status else {
        return None;
    };
    let snapshot = runtime.runtime_snapshot();
    let state = snapshot.adapters.iter().find_map(|(key, state)| {
        (key.plugin() == wanted.plugin && key.adapter() == wanted.adapter).then_some(state)
    })?;
    Some(SpawnRuntimeRow {
        plugin: wanted.plugin.clone(),
        adapter: wanted.adapter.clone(),
        revision: snapshot.revision,
        state: runtime_entry_row(state).state,
    })
}

/// A launch notice as the declared row — its text by [`notice_text`].
pub fn launch_notice_row(notice: Notice) -> LaunchNoticeRow {
    LaunchNoticeRow {
        text: notice_text(&notice),
        code: notice.code,
        args: notice.args,
        line: notice.line,
    }
}

/// The start of every `agent.spawn` refusal of a launch before any process (a block or a race — `CONFLICT`). Such a
/// message ends with its own next step, so a surface adds no recovery tail of its own (daemon `control::agent`).
pub const LAUNCH_REFUSAL: &str = "launch refused";

/// Why a launch raced — the cause only; the next step belongs to the message that carries it.
pub(super) const LAUNCH_RACED_CAUSE: &str = "its launch inputs (presets or their library files, command or env) changed while it was being prepared";

/// Why a launch lost its reservation to a working-folder change — the cause only, as [`LAUNCH_RACED_CAUSE`].
// ADR-0386
pub(super) const WORKING_FOLDER_CHANGING_CAUSE: &str =
    "its working folder is being changed (agent.setWorkspace)";

/// The cause of a launch block, without a next step — English, like the rest of this surface. The reasons
/// themselves travel in the error's args ([`LaunchBlocked::to_args`]), so `LaunchBlocked`'s `Display` is not
/// used here.
pub(super) fn launch_blocked_reason(blocked: &LaunchBlocked) -> String {
    format!(
        "its launch is blocked — {} reason(s) in args.reasons (a broken or unreadable item, a conflict, a library mount that cannot be read, or a working folder that is not there)",
        blocked.reasons.len()
    )
}
