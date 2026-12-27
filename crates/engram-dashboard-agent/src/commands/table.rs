use std::sync::Arc;

use engram_dashboard_command::{blocking_handler, CommandError, CommandTable};

use super::harness_choice::verb_harness_list;
use super::host::{AgentCommandHost, RosterChanged};
use super::launch_reply::verb_notices_shown;
use super::new_agent::{verb_new, verb_new_program};
use super::roster_edits::{verb_duplicate, verb_move, verb_rename, verb_set_workspace};
use super::roster_queries::{verb_list, verb_resolve};
use super::runtime_status::{runtime_status_ok, RuntimeStatusHost};
use super::spawn::verb_spawn;
use super::turn_input::{verb_cancel_queued_input, verb_interrupt, verb_list_queued_inputs};
use super::usage_limits::{verb_usage_get, verb_usage_refresh, UsageCommandHost};
use super::{
    AgentCancelQueuedInputArgs, AgentDuplicateArgs, AgentInterruptArgs, AgentListArgs,
    AgentListQueuedInputsArgs, AgentMoveArgs, AgentNewArgs, AgentNewProgramArgs,
    AgentNoticesShownArgs, AgentRenameArgs, AgentResolveArgs, AgentSetWorkspaceArgs,
    AgentSpawnArgs, HarnessListArgs, RuntimeStatusArgs, UsageGetArgs, UsageRefreshArgs,
    COMMAND_SPECS,
};
use crate::harness_lookup::HarnessLookup;
use crate::library_commands::LibraryCommandHost;

/// Assembles the `agent.*` table — ★the only place real handlers come in★ (rule T-1).
///
/// ★blocking contract★: handler bodies write to disk holding the profile lock and poll for resume early exit (`AgentManager::activate_profile`); polling on an async runtime thread would block it, so the assembly must call it behind `spawn_blocking` — both
///   surfaces (the daemon's `/control/agent` route and command bus delivery) come through that one common entry, which sits on the blocking pool.
/// ★`notify` is an argument★: a roster-changing verb must notify (port doc) but the real thing is the daemon's; passing it makes it **impossible to omit** (a trait default would silently not be called).
/// ★`usage` is an argument for the same reason★: the daemon owns the real `usage.*`; assemblies outside production (smoke bins · tests) pass a port without fields, where `usage.*` answers `NOT_FOUND`.
/// ★`library` likewise★: production passes asset-library's service; other assemblies pass a port that answers
///   `library-unavailable` (daemon `NoLibrary`).
/// ★`harnesses` likewise★: production passes the daemon's harness registry; other assemblies pass the native-only port
///   ([`crate::backend::native::NativeHarnesses`]). The creation doors check ids through it.
/// ★`runtime` likewise★: production passes the daemon's runtime store; other assemblies pass [`NoRuntime`](super::NoRuntime).
/// Command growth changes the declaration block and one line here, not the assembly (the executable).
// ADR-0155
// ADR-0386
// ADR-0439
// ADR-0469
pub fn make_table(
    host: Arc<dyn AgentCommandHost>,
    notify: Arc<dyn RosterChanged>,
    usage: Arc<dyn UsageCommandHost>,
    library: Arc<dyn LibraryCommandHost>,
    harnesses: Arc<dyn HarnessLookup>,
    runtime: Arc<dyn RuntimeStatusHost>,
) -> CommandTable {
    let mut table = CommandTable::new(COMMAND_SPECS);

    let list = Arc::clone(&host);
    let resolve = Arc::clone(&host);
    let spawn = (
        Arc::clone(&host),
        Arc::clone(&notify),
        Arc::clone(&harnesses),
        Arc::clone(&runtime),
        Arc::clone(&library),
    );
    let new = (
        Arc::clone(&host),
        Arc::clone(&notify),
        Arc::clone(&library),
        Arc::clone(&harnesses),
    );
    let new_program = (Arc::clone(&host), Arc::clone(&notify));
    let rename = (Arc::clone(&host), Arc::clone(&notify));
    let move_ = (Arc::clone(&host), Arc::clone(&notify));
    let set_workspace = (Arc::clone(&host), Arc::clone(&notify));
    let duplicate = (
        Arc::clone(&host),
        Arc::clone(&notify),
        Arc::clone(&harnesses),
    );
    let notices_shown = Arc::clone(&host);
    let list_queued = Arc::clone(&host);
    let cancel_queued = Arc::clone(&host);
    let interrupt = Arc::clone(&host);
    let usage_get = (Arc::clone(&usage), Arc::clone(&harnesses));
    let usage_refresh = (usage, Arc::clone(&harnesses));

    // ★Blow up at assembly★: the three insert rejects (name outside the declared set · duplicate insertion · declared schema text not
    //   JSON) are **build-decided values**, never runtime-varying; the `TableError` carried with the panic tells which, so messages below
    //   do not assert the reason.
    table
        .insert(
            "agent.list",
            blocking_handler(move |_: AgentListArgs| verb_list(list.as_ref())),
        )
        .expect("could not plug agent.list into the table");
    table
        .insert(
            "agent.resolve",
            blocking_handler(move |args: AgentResolveArgs| verb_resolve(resolve.as_ref(), args)),
        )
        .expect("could not plug agent.resolve into the table");
    table
        .insert(
            "agent.spawn",
            blocking_handler(move |args: AgentSpawnArgs| {
                verb_spawn(
                    spawn.0.as_ref(),
                    spawn.1.as_ref(),
                    spawn.2.as_ref(),
                    spawn.3.as_ref(),
                    spawn.4.as_ref(),
                    args,
                )
            }),
        )
        .expect("could not plug agent.spawn into the table");
    table
        .insert(
            "agent.new",
            blocking_handler(move |args: AgentNewArgs| {
                verb_new(
                    new.0.as_ref(),
                    new.1.as_ref(),
                    new.2.as_ref(),
                    new.3.as_ref(),
                    args,
                )
            }),
        )
        .expect("could not plug agent.new into the table");
    table
        .insert(
            "agent.newProgram",
            blocking_handler(move |args: AgentNewProgramArgs| {
                verb_new_program(new_program.0.as_ref(), new_program.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.newProgram into the table");
    table
        .insert(
            "agent.rename",
            blocking_handler(move |args: AgentRenameArgs| {
                verb_rename(rename.0.as_ref(), rename.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.rename into the table");
    table
        .insert(
            "agent.move",
            blocking_handler(move |args: AgentMoveArgs| {
                verb_move(move_.0.as_ref(), move_.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.move into the table");
    // ADR-0386: blocking — the folder stat waits on bounded IO (up to the read budget).
    table
        .insert(
            "agent.setWorkspace",
            blocking_handler(move |args: AgentSetWorkspaceArgs| {
                verb_set_workspace(set_workspace.0.as_ref(), set_workspace.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.setWorkspace into the table");
    table
        .insert(
            "agent.duplicate",
            blocking_handler(move |args: AgentDuplicateArgs| {
                verb_duplicate(
                    duplicate.0.as_ref(),
                    duplicate.1.as_ref(),
                    duplicate.2.as_ref(),
                    args,
                )
            }),
        )
        .expect("could not plug agent.duplicate into the table");
    // ADR-0491: blocking — the record saves the roster file.
    table
        .insert(
            "agent.noticesShown",
            blocking_handler(move |args: AgentNoticesShownArgs| {
                verb_notices_shown(notices_shown.as_ref(), args)
            }),
        )
        .expect("could not plug agent.noticesShown into the table");
    table
        .insert(
            "agent.listQueuedInputs",
            blocking_handler(move |args: AgentListQueuedInputsArgs| {
                verb_list_queued_inputs(list_queued.as_ref(), args)
            }),
        )
        .expect("could not plug agent.listQueuedInputs into the table");
    table
        .insert(
            "agent.cancelQueuedInput",
            blocking_handler(move |args: AgentCancelQueuedInputArgs| {
                verb_cancel_queued_input(cancel_queued.as_ref(), args)
            }),
        )
        .expect("could not plug agent.cancelQueuedInput into the table");
    table
        .insert(
            "agent.interrupt",
            blocking_handler(move |args: AgentInterruptArgs| {
                verb_interrupt(interrupt.as_ref(), args)
            }),
        )
        .expect("could not plug agent.interrupt into the table");
    // ★Both are `blocking_handler` (TRD §3 #17)★ — the bodies wait for the query to end, but as async the daemon entry would cut them off
    //   at the first
    //   poll with `OUTCOME_UNKNOWN`. The waiting ends inside the port (a std channel).
    table
        .insert(
            "usage.get",
            blocking_handler(move |args: UsageGetArgs| {
                verb_usage_get(usage_get.0.as_ref(), usage_get.1.as_ref(), args)
            }),
        )
        .expect("could not plug usage.get into the table");
    table
        .insert(
            "usage.refresh",
            blocking_handler(move |args: UsageRefreshArgs| {
                verb_usage_refresh(usage_refresh.0.as_ref(), usage_refresh.1.as_ref(), args)
            }),
        )
        .expect("could not plug usage.refresh into the table");
    let tag_ids = Arc::clone(&harnesses);
    table
        .insert(
            "harness.list",
            blocking_handler(move |args: HarnessListArgs| {
                Ok::<_, CommandError>(verb_harness_list(harnesses.as_ref(), args))
            }),
        )
        .expect("could not plug harness.list into the table");
    table
        .insert(
            "runtime.status",
            blocking_handler(move |_: RuntimeStatusArgs| {
                Ok::<_, CommandError>(runtime_status_ok(&runtime.runtime_snapshot()))
            }),
        )
        .expect("could not plug runtime.status into the table");
    crate::library_commands::insert(&mut table, &host, library, &notify, &tag_ids);

    table
}
