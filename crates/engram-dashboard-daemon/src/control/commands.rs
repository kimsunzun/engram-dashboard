//! The table of commands the daemon can execute directly — the only place real dependencies come in (rule T-1).
//!
//! Three surfaces call this table through the one [`call_daemon_command`], so none skips its checks: the family route
//! (`/control/agent`, `agent.rs`) · the full-name route (`/control/call`, `catalog.rs`) · command bus delivery stage 1 (`command_delivery`).
//! The entrance makes four checks — the arguments (ADR-0157), the input lease of [`INPUT_AFFECTING`] commands (ADR-0231), the
//! shell-only gate: a [`SHELL_ONLY`] command is refused to the two routes, which carry no connection (ADR-0419), and what a phone may
//! run (`phone::rights` — ADR-0553).
//! If the table is not plugged into the slot, the two routes are 503 and delivery is a stage-1 miss.
//! Declarations are not here: the contracts of every agent-crate family (`agent.*` · `library.*` · …) belong to agent (ADR-0155 decision 1); this file plugs the
//! daemon's real things (manager · roster notification fanout · usage · library · harness · runtime services) into them. The daemon's own `host.*`
//! table (`host_folders`) is always in it. Its `peer.*` table is
//! declared beside its producer (`link::peer::commands`) and joined here ([`DaemonTable::with_peer`]); its approval gate runs inside
//! [`call_daemon_command`], from the typed [`Caller`] (ADR-0394). The `terminal.*` table is joined the same way
//! ([`DaemonTable::with_terminals`]), because a close asks for its caller once more after it waited (`terminals.rs`).
// ADR-0155

use std::sync::Arc;

use crate::conn_port::ConnId;
use engram_dashboard_agent::commands::{
    make_table, resolve_in, AgentCommandHost, AgentOutputFormat, AgentRosterRow, LibraryAddMountOk,
    LibraryCommandHost, LibraryCopyOk, LibraryDeletePlanOk, LibraryEmptyTrashOk, LibraryFoldersOk,
    LibraryKind, LibraryListOk, LibraryListTrashOk, LibraryNewFileKind, LibraryOnConflict,
    LibraryRefreshOk, LibraryRelinkOk, LibraryRemoveMountOk, LibraryRenameMountOk,
    LibraryRestoreDefaultOk, LibraryRestoreDeletedDefaultsOk, LibraryRestoreOk, LibraryStatusOk,
    ListedBundleArg, PresetAddOk, PresetCheckOk, PresetPreviewFolderOk, PresetSection,
    PresetSetHarnessOk, PresetView, ProblemRow, RefreshErrorRow, RosterChanged, RuntimeStatusHost,
    TrashAddressRow, UsageCommandHost, UsageVendorRow, INPUT_AFFECTING, SHELL_ONLY,
};
use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_agent::library_commands::{
    AgentAttachPortAnswer, AgentPresetsPortView, DeletePortAnswer, GraphFocus, LibraryReadView,
    MovePortAnswer, NewAgentPresets, PortClass, PortRefusal, PresetCandidates, PresetDraftInput,
    PresetEntries, ReferenceGraphPortView, RosterSummaryPortRow,
};
use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::profile::AgentProfile;
use engram_dashboard_agent::terminal::TerminalManager;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_asset_library::format::read::ITEM_PATH_INVALID;
use engram_dashboard_asset_library::host::judge_new_presets_with_no_library;
use engram_dashboard_asset_library::path::LibPath;
use engram_dashboard_asset_library::LIBRARY_UNAVAILABLE;
use engram_dashboard_command::{
    CommandDecl, CommandError, CommandFuture, CommandSpec, CommandTable, DeadlineClass, Effect,
    ErrorCode,
};
use futures_util::FutureExt as _;

use crate::command_delivery::{Caller, LocalCommands};
use crate::connection_core::INPUT_LOCKED_REFUSAL;
use crate::host_folders::HostCommands;
use crate::link::peer::commands::{PeerCall, PeerCaller, PeerCommands, Requester};
use crate::phone::rights;

use super::mcp_server::{CommandTableSlot, RosterBroadcastSlot};
use super::terminals::TerminalCommands;

/// Plugs the daemon's real things into agent's command table.
///
/// The blocking contract comes along: handler bodies write to disk under the profile lock and poll for resume early exit (agent `make_table`
/// doc), so call only through [`call_daemon_command`], on the blocking pool.
/// `broadcast` is a slot, not a value (load-bearing): the roster notification fanout is derived from the connection registry and assembled after
/// this table, so a value taken now would freeze "no notification" for the process lifetime — the tree showing the old roster, with no error and no
/// log (agent `RosterChanged` port doc). The slot defers the read to call time. This closes only the assembly order: a request arriving before
/// the slot fills still answers ok without notifying, while an assembly fills it late.
/// `lease` must be the one copy the WS connections hold (production: the `MultiViewState` given to the accept loop; `clone()` shares state).
/// A new `MultiViewState::new()` is wrong — an empty table makes bus and CLI input-affecting commands silently ignore the lease.
/// `usage` must be the service the connection layer subscribes and ⟳s on (production: `DaemonWiring.usage`), or the bus and the screen read
/// different books. Non-production assemblies plug in [`NoUsageLimits`].
/// `library` must be the service `manager` launches through (production: `DaemonWiring.library`), or the bus edits one
/// library and launches read another. Assemblies without one plug in [`NoLibrary`].
/// `harnesses` = the daemon's harness registry (production: [`DaemonHarnesses`](crate::harnesses::DaemonHarnesses) — the same
/// port the manager resolves through); assemblies that scan no plugin folder plug in the native-only
/// [`NativeHarnesses`](engram_dashboard_agent::backend::native::NativeHarnesses).
// ADR-0155
// ADR-0231
// ADR-0386
// ADR-0439
pub fn make_daemon_table(
    manager: Arc<AgentManager>,
    broadcast: Arc<RosterBroadcastSlot>,
    lease: Arc<dyn InputLease>,
    usage: Arc<dyn UsageCommandHost>,
    library: Arc<dyn LibraryCommandHost>,
    harnesses: Arc<dyn HarnessLookup>,
    runtime: Arc<dyn RuntimeStatusHost>,
) -> DaemonTable {
    DaemonTable {
        table: make_table(
            manager.clone(),
            Arc::new(LateRosterBroadcast(broadcast)),
            usage,
            library,
            harnesses,
            runtime,
        ),
        roster: manager,
        lease,
        host: HostCommands::new(),
        peer: None,
        terminals: None,
    }
}

/// The daemon command table — agent's table, the daemon's own `host.*` table, plus the material for checking input-affecting commands ([`INPUT_AFFECTING`]) (roster · lease port) as one value,
/// and the daemon's own `peer.*` table with its approval gate when the assembly runs the peer link ([`DaemonTable::with_peer`]).
///
/// One value, since separate plugging would allow a table with an empty lease port, skipping the lease without a signal; all three enter the slot together.
/// A further joined table must show in `specs`, `decls` and `holder` alike, or the name authority ([`LocalCommands::claim`]) and the executing table disagree.
/// No door takes out an inner [`CommandTable`]: a second entrance skipping [`call_daemon_command`] would drop the checks (ADR-0157 arguments · ADR-0231 lease ·
/// ADR-0394 approval gate · ADR-0419 shell-only gate).
// ADR-0231
pub struct DaemonTable {
    table: CommandTable,
    /// The roster that resolves target tokens — the host the verb bodies use, so the checked agent = the executing agent.
    roster: Arc<dyn AgentCommandHost>,
    lease: Arc<dyn InputLease>,
    host: HostCommands,
    /// `peer.*` — absent in assemblies without the peer link (smoke bins · harnesses), where those names are not this daemon's.
    peer: Option<PeerCommands>,
    /// `terminal.*` — absent in the same way where no terminal can be open.
    // ADR-0603
    terminals: Option<TerminalCommands>,
}

impl DaemonTable {
    /// Joins the `peer.*` table (production: `lib.rs` `run`). Its names never collide with `agent.*`·`usage.*` (another family).
    pub(crate) fn with_peer(mut self, peer: PeerCommands) -> Self {
        self.peer = Some(peer);
        self
    }

    /// Joins the `terminal.*` table. `terminals` must be the manager the connections open them in.
    // ADR-0603
    pub fn with_terminals(mut self, terminals: Arc<TerminalManager>) -> Self {
        self.terminals = Some(TerminalCommands::new(terminals));
        self
    }

    pub fn specs(&self) -> impl Iterator<Item = &'static CommandSpec> + '_ {
        self.table
            .specs()
            .chain(self.host.specs())
            .chain(self.peer.iter().flat_map(|peer| peer.specs()))
            .chain(
                self.terminals
                    .iter()
                    .flat_map(|terminals| terminals.specs()),
            )
    }

    pub fn decls(&self) -> Vec<CommandDecl> {
        let mut decls = self.table.decls();
        decls.extend(self.host.decls());
        if let Some(peer) = &self.peer {
            decls.extend(peer.decls());
        }
        if let Some(terminals) = &self.terminals {
            decls.extend(terminals.decls());
        }
        decls
    }

    /// The inner table that holds `name` — `None` = not this daemon's name.
    fn holder(&self, name: &str) -> Option<Holder<'_>> {
        if self.table.contains(name) {
            return Some(Holder::Agent(&self.table));
        }
        if self.host.contains(name) {
            return Some(Holder::Host(&self.host));
        }
        if let Some(terminals) = self.terminals.as_ref().filter(|t| t.contains(name)) {
            return Some(Holder::Terminals(terminals));
        }
        self.peer
            .as_ref()
            .filter(|peer| peer.contains(name))
            .map(Holder::Peer)
    }
}

enum Holder<'a> {
    Agent(&'a CommandTable),
    Host(&'a HostCommands),
    Peer(&'a PeerCommands),
    Terminals(&'a TerminalCommands),
}

/// The input lease port — may a command that moves a live agent's input reach that agent.
///
/// `caller` = the calling connection; `None` = a connectionless caller (the two CLI routes), not a lease holder — passes if nobody holds it,
/// refused otherwise. Must be the same decision as WS `WriteStdin`·`Interrupt`·`CancelQueuedInput` (production: `MultiViewState`). The lock ends within the call.
// ADR-0231
pub trait InputLease: Send + Sync {
    fn permits(&self, agent_id: AgentId, caller: Option<ConnId>) -> bool;
}

/// The lease port of assemblies accepting no WS connections (smoke bins · control route harnesses) — always passes.
/// Do not plug it where the WS accept loop runs: bus and CLI input-affecting commands would ignore the viewer's lease.
// ADR-0231
pub struct NoInputLeases;

impl InputLease for NoInputLeases {
    fn permits(&self, _agent_id: AgentId, _caller: Option<ConnId>) -> bool {
        true
    }
}

/// The usage port of assemblies without a usage service (smoke bins · harnesses): `usage.*` answers `NOT_FOUND` by value.
/// Do not plug it into production (it plugs the connection layer's service — [`make_daemon_table`]).
pub struct NoUsageLimits;

impl UsageCommandHost for NoUsageLimits {
    fn get(&self, _harness: &str) -> Option<UsageVendorRow> {
        None
    }

    fn refresh(&self, _harness: &str) -> Option<UsageVendorRow> {
        None
    }
}

/// The library port of assemblies without a library service (the test server · smoke bins · harnesses): every
/// `library.*`, `preset.*` and agent-preset command answers `CONFLICT` `library-unavailable`, except
/// `library.refresh`, which answers the report a refresh that could not scan gives (one `errors` row with no path) — a
/// refresh refuses only a `folder` that is not a library path (`INVALID_ARGUMENT` `item-path-invalid`, as the real
/// service does) — and the `agent.new {presets}` judgement, which applies the attach rule with no catalog (a library
/// preset refuses the whole call `library-unavailable`; a given `root_generation` is not compared — there is no root).
/// Do not plug it into production (it plugs the service the manager launches through — [`make_daemon_table`]).
// ADR-0386
pub struct NoLibrary;

/// Why [`NoLibrary`] answers nothing.
const NO_LIBRARY: &str = "this daemon runs no library service";

impl NoLibrary {
    fn refused<T>() -> Result<T, PortRefusal> {
        Err(PortRefusal::Refused {
            class: PortClass::Unavailable,
            reason: Reason {
                code: LIBRARY_UNAVAILABLE.to_owned(),
                args: serde_json::json!({ "message": NO_LIBRARY }),
                line: None,
            },
        })
    }
}

impl LibraryCommandHost for NoLibrary {
    fn status(&self) -> Result<LibraryStatusOk, PortRefusal> {
        Self::refused()
    }
    fn add_mount(
        &self,
        _name: &str,
        _path: &str,
        _create: bool,
    ) -> Result<LibraryAddMountOk, PortRefusal> {
        Self::refused()
    }
    fn remove_mount(&self, _mount: &str) -> Result<LibraryRemoveMountOk, PortRefusal> {
        Self::refused()
    }
    fn relocate_mount(
        &self,
        _mount: &str,
        _path: &str,
        _create: bool,
    ) -> Result<LibraryStatusOk, PortRefusal> {
        Self::refused()
    }
    fn rename_mount(
        &self,
        _mount: &str,
        _to: &str,
        _yes: bool,
        _root_generation: Option<u64>,
        _plan_digest: Option<&str>,
    ) -> Result<LibraryRenameMountOk, PortRefusal> {
        Self::refused()
    }
    // ADR-0400 decision 18: no library, nothing to re-check.
    fn change_number(&self) -> Option<u64> {
        None
    }
    fn folders(&self) -> Result<LibraryFoldersOk, PortRefusal> {
        Self::refused()
    }
    fn refresh(&self, folder: Option<&str>) -> Result<LibraryRefreshOk, PortRefusal> {
        if let Some(text) = folder {
            if let Err(why) = LibPath::parse(text) {
                return Err(PortRefusal::Refused {
                    class: PortClass::InvalidArgument,
                    reason: Reason {
                        code: ITEM_PATH_INVALID.to_owned(),
                        args: serde_json::json!({ "path": escape_controls(text), "why": why.to_string() }),
                        line: None,
                    },
                });
            }
        }
        Ok(LibraryRefreshOk {
            changed: 0,
            problems: Vec::new(),
            no_kind: Vec::new(),
            skipped_links: Vec::new(),
            errors: vec![RefreshErrorRow {
                path: None,
                why: NO_LIBRARY.to_owned(),
            }],
        })
    }
    fn list(
        &self,
        _folder: Option<&str>,
        _query: Option<&str>,
        _kinds: &[LibraryKind],
    ) -> Result<LibraryListOk, PortRefusal> {
        Self::refused()
    }
    fn read(&self, _path: &str, _text: bool) -> Result<LibraryReadView, PortRefusal> {
        Self::refused()
    }
    fn skill_members(
        &self,
        _folder: &str,
        _cursor: Option<&str>,
    ) -> Result<engram_dashboard_agent::commands::LibrarySkillMembersOk, PortRefusal> {
        Self::refused()
    }
    fn skill_member(
        &self,
        _folder: &str,
        _path: &str,
    ) -> Result<engram_dashboard_agent::commands::LibrarySkillMemberOk, PortRefusal> {
        Self::refused()
    }
    fn reference_graph(
        &self,
        _focus: Option<GraphFocus<'_>>,
        _agents: &[AgentId],
    ) -> Result<ReferenceGraphPortView, PortRefusal> {
        Self::refused()
    }
    fn new_folder(
        &self,
        _parent: Option<&str>,
        _name: &str,
        _root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        Self::refused()
    }
    fn new_file(
        &self,
        _folder: Option<&str>,
        _name: &str,
        _kind: LibraryNewFileKind,
        _root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        Self::refused()
    }
    fn relink(
        &self,
        _from: &str,
        _to: &str,
        _root_generation: Option<u64>,
    ) -> Result<LibraryRelinkOk, PortRefusal> {
        Self::refused()
    }
    fn preset_get(&self, _path: &str) -> Result<PresetView, PortRefusal> {
        Self::refused()
    }
    fn preset_check(
        &self,
        _path: &str,
        _draft: &PresetDraftInput,
        _candidates: Option<&PresetCandidates>,
    ) -> Result<PresetCheckOk, PortRefusal> {
        Self::refused()
    }
    fn preset_add(
        &self,
        _path: &str,
        _entries: &PresetEntries,
        _harness: Option<&str>,
        _after: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<PresetAddOk, PortRefusal> {
        Self::refused()
    }
    fn preset_remove(
        &self,
        _path: &str,
        _entries: &PresetEntries,
        _root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        Self::refused()
    }
    fn preset_reorder(
        &self,
        _path: &str,
        _section: PresetSection,
        _order: &[String],
        _base_rev: &str,
        _root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        Self::refused()
    }
    fn preset_set_harness(
        &self,
        _path: &str,
        _items: &[String],
        _harness: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<PresetSetHarnessOk, PortRefusal> {
        Self::refused()
    }
    fn preset_save(
        &self,
        _path: &str,
        _draft: &PresetDraftInput,
        _base_rev: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        Self::refused()
    }
    fn preview_folder(
        &self,
        _folder: &str,
        _harness: Option<&str>,
        _mode: Option<AgentOutputFormat>,
    ) -> Result<PresetPreviewFolderOk, PortRefusal> {
        Self::refused()
    }
    fn agent_presets(&self, _agent: AgentId) -> Result<AgentPresetsPortView, PortRefusal> {
        Self::refused()
    }
    fn roster_summary(
        &self,
        _agents: &[AgentId],
    ) -> Result<Vec<RosterSummaryPortRow>, PortRefusal> {
        Self::refused()
    }
    fn launch_blocks(&self, _agent: AgentId) -> Result<Vec<ProblemRow>, PortRefusal> {
        Self::refused()
    }
    fn attach_preset(
        &self,
        _agent: AgentId,
        _presets: &[String],
        _after: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<AgentAttachPortAnswer, PortRefusal> {
        Self::refused()
    }
    fn detach_preset(
        &self,
        _agent: AgentId,
        _presets: &[String],
        _yes: bool,
        _root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        Self::refused()
    }
    fn reorder_presets(
        &self,
        _agent: AgentId,
        _order: &[String],
        _base_rev: &str,
        _root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        Self::refused()
    }
    // ADR-0386
    fn judge_new_presets(
        &self,
        profile: &AgentProfile,
        presets: &[String],
        _root_generation: Option<u64>,
    ) -> Result<NewAgentPresets, PortRefusal> {
        judge_new_presets_with_no_library(profile, presets, NO_LIBRARY)
    }
    #[allow(clippy::too_many_arguments)]
    fn move_items(
        &self,
        _paths: &[String],
        _to_folder: &str,
        _on_conflict: Option<LibraryOnConflict>,
        _yes: bool,
        _detach_refs: bool,
        _plan_digest: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<MovePortAnswer, PortRefusal> {
        Self::refused()
    }
    fn rename(
        &self,
        _path: &str,
        _name: &str,
        _yes: bool,
        _detach_refs: bool,
        _plan_digest: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<MovePortAnswer, PortRefusal> {
        Self::refused()
    }
    fn copy_items(
        &self,
        _paths: &[String],
        _to_folder: &str,
        _on_conflict: Option<LibraryOnConflict>,
        _root_generation: Option<u64>,
    ) -> Result<LibraryCopyOk, PortRefusal> {
        Self::refused()
    }
    fn delete(
        &self,
        _paths: &[String],
        _yes: bool,
        _detach_refs: bool,
        _plan_digest: Option<&str>,
        _root_generation: Option<u64>,
    ) -> Result<DeletePortAnswer, PortRefusal> {
        Self::refused()
    }
    fn plan_delete(
        &self,
        _paths: &[String],
        _root_generation: Option<u64>,
    ) -> Result<LibraryDeletePlanOk, PortRefusal> {
        Self::refused()
    }
    fn list_trash(&self) -> Result<LibraryListTrashOk, PortRefusal> {
        Self::refused()
    }
    fn restore(
        &self,
        _rows: &[TrashAddressRow],
        _keep_both: bool,
        _root_generation: Option<u64>,
    ) -> Result<LibraryRestoreOk, PortRefusal> {
        Self::refused()
    }
    fn restore_default(
        &self,
        _path: &str,
        _root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDefaultOk, PortRefusal> {
        Self::refused()
    }
    fn restore_deleted_defaults(
        &self,
        _root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDeletedDefaultsOk, PortRefusal> {
        Self::refused()
    }
    fn empty_trash(
        &self,
        _bundles: &[ListedBundleArg],
        _rows: &[TrashAddressRow],
    ) -> Result<LibraryEmptyTrashOk, PortRefusal> {
        Self::refused()
    }
}

/// The only place that calls this table — the three surfaces come in here.
///
/// `None` = not a name of this table; the caller decides: the family route says "unknown verb", the full-name route asks the roster to tell "unknown
/// name" from "someone else's name" (`catalog::handle_call`), delivery moves to its next stage.
///
/// The entrance check is this one (ADR-0157): what a person or LLM just typed arrives here, so undeclared fields and missing required fields are
/// named and bounced (a silent `parnet` typo turns `move … --parent lead` into detaching to root). Do not add a path calling [`CommandTable::call`]
/// directly — that surface would run unchecked, the failure ADR-0157 blocks.
/// Someone else's names are not checked: no declaration to compare against, so `check_args` lets them through (additive evolution across hops — TRD §4-③).
///
/// Blocking (caller contract): handlers poll ~3 s for an early exit in resume mode, and rename/hierarchy moves save to disk under the profile
/// lock (agent `make_table` doc). Call on the blocking pool: the two routes via `spawn_blocking` in `control_agent_handler` · `control_call_handler`
/// (`mcp_server`), delivery via `command_delivery::spawn_local`.
/// No name contains panics (ADR-0293): the table call (argument coercion · future creation) and body driving are outside the containment mark, so
/// in production the hook logs and ends the daemon (test builds without the hook fold a body panic to `INTERNAL`). Containing a name again is a
/// new decision with two conditions: the body must have no effect (a contained panic folds to `INTERNAL`; with effects it must be
/// `OUTCOME_UNKNOWN` · `command_delivery::fold_local`), and do not split by declared effect (`usage.get` is `Read` yet changes the shared usage book).
/// `entrance` is a log label: a contract violation below (an async handler) shows as one error reply, so the log must say which surface.
/// The input lease check is this one too (ADR-0231): [`INPUT_AFFECTING`] commands go through `admit_input` after the argument check; placing it
/// elsewhere (`DaemonLocalCommands::run`) would skip `/control/agent`. `caller` = who calls ([`Caller`]): the bus a live connection — this PC's app,
/// or a phone — the two CLI routes the agent token's identity.
/// The approval gate of `peer.*` is this one too (ADR-0394): after the argument check, the peer table's gate decides from the typed caller
/// whether the call runs, becomes a pending request answered at once, or is refused (agents never answer an approval). Placed anywhere
/// else, one entrance would apply trust changes for agents.
/// So is the shell-only gate (ADR-0419): a [`SHELL_ONLY`] name from a caller without a connection (an agent) is refused before the argument
/// check and the host is never called ([`shell_only_refusal`]).
/// So are a phone's two checks: its right to the name before anything else (`phone::rights` — ADR-0553; delivery has asked it once already, to keep
/// a refused command off its shared table), and its admission's mark right before the body (ADR-0552) — the checks in between read the roster,
/// which can wait on a dead network share, and no body may start after the mark.
// ADR-0155
// ADR-0157
// ADR-0231
// ADR-0293
// ADR-0394
// ADR-0419
// ADR-0552
// ADR-0553
pub fn call_daemon_command(
    table: &DaemonTable,
    name: &str,
    args: &mut serde_json::Value,
    entrance: &'static str,
    caller: Caller,
) -> Option<Result<serde_json::Value, CommandError>> {
    // Names not in the table are split off before the check: `check_args` lets unknown names through, so reversing the order would pass someone else's name as "no argument problem" all the way down.
    let holder = table.holder(name)?;
    if let Caller::Phone(..) = &caller {
        if let Err(refusal) = rights::may_run(name) {
            return Some(Err(refusal));
        }
    }
    let future = match holder {
        Holder::Agent(inner) => {
            // ADR-0419: only a person's connection may run a shell-only name — `Caller::Shell`, or a phone, which its own table let through above. `/control/call` (`catalog::handle_call`) and `/control/agent` pass
            //   `Caller::Agent`; socket stage 1 passes the sending connection.
            //   `CommandBus::invoke` refuses the daemon's own names before stage 1. A new door that passes `Caller::Shell` for a non-shell
            //   caller (a seat for these commands on the control route — tracking T-133) opens this gate: keep it shut there on purpose.
            //   Each door has a test.
            if caller.lease_holder().is_none() && SHELL_ONLY.contains(&name) {
                return Some(Err(shell_only_refusal(name)));
            }
            if let Err(rejection) = inner.check_args(name, args) {
                return Some(Err(rejection));
            }
            if let Err(refusal) = admit_input(table, name, args, caller.lease_holder()) {
                return Some(Err(refusal));
            }
            if let Err(cut) = may_start(name, &caller) {
                return Some(Err(cut));
            }
            // Passed `holder` above and the table is immutable during this call, so `None` is not reached.
            inner.call(name, args)?
        }
        // No name of it is input-affecting or shell-only.
        Holder::Host(host) => {
            match may_start(name, &caller).and_then(|()| host.call(name, args, &caller)) {
                Ok(future) => future,
                Err(refusal) => return Some(Err(refusal)),
            }
        }
        // As the host table. A close asks `may_start` once more when its turn has come.
        Holder::Terminals(terminals) => {
            match may_start(name, &caller).and_then(|()| terminals.call(name, args, &caller)) {
                Ok(future) => future,
                Err(refusal) => return Some(Err(refusal)),
            }
        }
        // The peer table runs its own gate before any handler; it holds no input-affecting name, so there is no lease to check.
        Holder::Peer(peer) => {
            let gate = peer_caller(table, &caller);
            if let Err(rejection) = peer.check_args(name, args, &gate) {
                return Some(Err(rejection));
            }
            if let Err(cut) = may_start(name, &caller) {
                return Some(Err(cut));
            }
            match peer.call(name, args, &gate) {
                Ok(PeerCall::Run(future)) => future,
                Ok(PeerCall::Answered(answer)) => return Some(Ok(answer)),
                Err(refusal) => return Some(Err(refusal)),
            }
        }
    };
    Some(drive_to_completion(future, name, entrance))
}

/// The last look before a body: `Err` = the phone that asked was cut meanwhile. Each arm of [`call_daemon_command`] asks it after its own checks.
// ADR-0552
pub(super) fn may_start(name: &str, caller: &Caller) -> Result<(), CommandError> {
    if !caller.is_cut() {
        return Ok(());
    }
    Err(CommandError::of(
        ErrorCode::Conflict,
        format!("{name}: this phone's access was taken away before the command started, so nothing was run"),
    ))
}

/// The typed caller as the peer gate sees it — the agent named by its token's id, with its current roster name for the question text.
// ADR-0394
fn peer_caller(table: &DaemonTable, caller: &Caller) -> PeerCaller {
    match caller {
        Caller::Shell(_) => PeerCaller::Human,
        Caller::Phone(..) => PeerCaller::Phone,
        Caller::Agent(identity) => PeerCaller::Agent(Requester {
            name: table
                .roster
                .roster()
                .into_iter()
                .find(|row| row.id == identity.agent_id)
                .map(|row| row.canonical_name),
            id: identity.agent_id.to_string(),
        }),
    }
}

/// The lease check of input-affecting commands — on pass, replaces `args.target` with the resolved id.
///
/// Resolve `target` once (same [`resolve_in`] · roster as the verb body) → check the lease with that id → put that id in the body. Do not drop the
/// last step: if the body re-resolved the name, a rename in between would make the checked and executing agents differ (the resolver matches ids exactly before names).
/// A resolution failure (missing `NOT_FOUND` · same name `CONFLICT`) is returned as is — flowing into the body would run an agent with the same name created meanwhile, unchecked.
/// Refusal = `CONFLICT` + the same text as WS ([`INPUT_LOCKED_REFUSAL`]); connectionless entrances (`caller == None`) append [`CONNECTIONLESS_LEASE_TAIL`], the head unchanged.
/// A `target` that is not a string or is whitespace-only passes on untouched: the body bounces it by value (type mismatch · empty value) pointing at the field to fix; resolving here would blur a blank into "no such agent".
/// Check-then-act residue: another connection can take the lease between check and body — the same window as WS (`check_input` then the manager call).
// ADR-0231
fn admit_input(
    table: &DaemonTable,
    name: &str,
    args: &mut serde_json::Value,
    caller: Option<ConnId>,
) -> Result<(), CommandError> {
    if !INPUT_AFFECTING.contains(&name) {
        return Ok(());
    }
    let Some(token) = args
        .get("target")
        .and_then(serde_json::Value::as_str)
        .filter(|token| !token.trim().is_empty())
    else {
        return Ok(());
    };
    let agent = resolve_in(&table.roster.roster(), token)?;
    if !table.lease.permits(agent.id, caller) {
        // A new lease-only error code must also be added to the "releasing failures" of `command_delivery::retains_the_id`, or a retry with the same number after the lease is released is swallowed as `ALREADY_APPLIED` (today `CONFLICT` releases).
        let refusal = match caller {
            Some(_) => INPUT_LOCKED_REFUSAL.to_string(),
            None => format!("{INPUT_LOCKED_REFUSAL}{CONNECTIONLESS_LEASE_TAIL}"),
        };
        return Err(CommandError::of(ErrorCode::Conflict, refusal));
    }
    args["target"] = serde_json::Value::String(agent.id.to_string());
    Ok(())
}

/// The code a [`SHELL_ONLY`] command answers off the socket (`args` = `{}`).
// ADR-0419
const SHELL_ONLY_CODE: &str = "shell-only";

/// The refusal of a [`SHELL_ONLY`] command from a caller with no connection — `UNSUPPORTED` (retry never), `args` = `{code, args}` as a
/// library refusal spells it (ADR-0379), `code` [`SHELL_ONLY_CODE`].
/// Its words are about the trash: `library.emptyTrash` is the one shell-only name, so a second one needs its own. Nothing is kept for a
/// retry: the refusal happens only where there is no seat. `catalog::refused` adds the catalog hint only to `INVALID_ARGUMENT` and
/// `UNKNOWN_COMMAND`, so none follows these words — the catalog does not list the name.
// ADR-0419
fn shell_only_refusal(name: &str) -> CommandError {
    let args = serde_json::Map::from_iter([
        ("code".to_owned(), serde_json::json!(SHELL_ONLY_CODE)),
        ("args".to_owned(), serde_json::json!({})),
    ]);
    CommandError::of(
        ErrorCode::Unsupported,
        format!(
            "{name}: emptying the trash and deleting for good are done by the user in the library screen — an agent or the CLI cannot run this command"
        ),
    )
    .with_args(args)
}

/// The lease refusal tail of connectionless entrances (the two CLI routes): WS's "acquire first" needs a connection, so this says who holds it and what to wait for.
// ADR-0231
const CONNECTIONLESS_LEASE_TAIL: &str =
    " — a connected viewer holds this agent's input; retry after it releases";

/// Finishes the future the table gave on this thread.
///
/// No executor: all handlers are `blocking_handler`, so the body runs to the end on the first poll (a tool-crate contract), and the caller is already on the blocking pool.
/// If the contract breaks (an async handler gets in, first poll `Pending`) it is exposed as `OUTCOME_UNKNOWN`, not a made-up answer. Not `INTERNAL`
/// (`retry: never` = certainly failed at this hop): the first poll may have applied part of the work, so the certainty is "unknown" and a retry must
/// carry the same request_id (TRD §4-④; the tool crate's delivery panic uses the same code).
/// Instrumented because the type does not enforce the contract and the symptom is one error reply.
fn drive_to_completion(
    future: CommandFuture,
    name: &str,
    entrance: &'static str,
) -> Result<serde_json::Value, CommandError> {
    future.now_or_never().unwrap_or_else(|| {
        tracing::error!(
            entrance,
            command = name,
            "the command did not finish on the first poll — this entrance drives only blocking handlers (an async handler got into the table)"
        );
        Err(CommandError::of(
            ErrorCode::OutcomeUnknown,
            format!(
                "'{name}' did not finish on its first poll — this entrance only drives blocking handlers, so part of it may already have been applied"
            ),
        ))
    })
}

/// The daemon adapter of delivery stage 1 — reads the table slot when called ([`LocalCommands`] doc). An empty slot is "not my command" (smoke bins · early wiring): stage 1 misses and the name rides the roster.
pub struct DaemonLocalCommands(Arc<CommandTableSlot>);

impl DaemonLocalCommands {
    pub fn new(table: Arc<CommandTableSlot>) -> Self {
        Self(table)
    }
}

impl LocalCommands for DaemonLocalCommands {
    /// `claim` and `run` look at the same immutable table (the slot is a `OnceLock`), so "claimed as mine, then empty-handed" cannot happen — the basis on
    /// which the port made that state a contract violation ([`LocalCommands::claim`]); another implementation must keep it.
    ///
    /// The `effect` passed on is correctness material, not an advertising field: delivery decides from it whether to hold the number against re-execution
    /// (`retains_the_id` in `command_delivery`), so a verb declared `Read` whose body changes state silently loses double-application protection. This
    /// cannot be caught here; whoever adds a verb must write `#[effect(...)]` as a contract.
    fn claim(&self, name: &str) -> Option<(Effect, DeadlineClass)> {
        self.0
            .get()?
            .specs()
            .find(|spec| spec.name == name)
            .map(|spec| (spec.effect, spec.deadline))
    }

    /// The entrance label and caller are received and passed on, not made up: two entrances call this adapter — socket dispatch (`bus`, the calling
    /// shell connection) and `/control/call` (`cli`, the agent token's identity — `catalog::handle_call`). A hardcoded label would merge their accidents
    /// under one tag, and a hardcoded caller would make the lease decision and the approval gate entrance-independent (test:
    /// `the_entrance_label_is_forwarded_not_hardcoded`).
    fn run(
        &self,
        name: &str,
        args: &mut serde_json::Value,
        entrance: &'static str,
        caller: Caller,
    ) -> Option<Result<serde_json::Value, CommandError>> {
        call_daemon_command(self.0.get()?, name, args, entrance, caller)
    }

    fn decls(&self) -> Vec<CommandDecl> {
        self.0.get().map(|table| table.decls()).unwrap_or_default()
    }

    /// The roster of the host where verb bodies and the lease check (`admit_input`) resolve targets; empty until the table is plugged in — the fact that this daemon knows no agents then.
    // ADR-0308
    fn agent_roster(&self) -> Vec<AgentRosterRow> {
        self.0
            .get()
            .map(|table| table.roster.roster())
            .unwrap_or_default()
    }
}

/// The daemon adapter of the roster notification port — reads the slot when called (reason: [`make_daemon_table`] doc). An empty slot is a skipped notification; assemblies with no client exist ([`RosterBroadcastSlot`]).
struct LateRosterBroadcast(Arc<RosterBroadcastSlot>);

impl RosterChanged for LateRosterBroadcast {
    fn roster_changed(&self) {
        match self.0.get() {
            Some(broadcast) => broadcast.roster_changed(),
            None => tracing::debug!(
                "roster change notification skipped — fanout port not set (an assembly where no client can attach)"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use engram_dashboard_agent::profile::{
        AgentProfile, ProfileRegistry, ProfileStore, StoreError, StoredProfiles,
    };
    use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
    use engram_dashboard_agent::types::{
        AgentId, AgentInfo, AgentStatus, StatusSink, CLI_AGENT_VERBS,
    };
    use engram_dashboard_command::CommandError;
    use serde_json::json;

    use super::super::agent::RosterBroadcast;
    use super::super::registry::BoundIdentity;
    use super::*;

    /// An agent on a control route — the caller of the two CLI routes.
    const AGENT: BoundIdentity = BoundIdentity {
        agent_id: uuid::Uuid::nil(),
        epoch: 0,
    };

    fn agent() -> Caller {
        Caller::Agent(AGENT)
    }
    use crate::usage_service::clock::OsUsageClock;
    use crate::usage_service::fakes::{self, ProbeGate};

    #[derive(Default)]
    struct MemProfileStore {
        saved: Mutex<Vec<AgentProfile>>,
    }
    impl ProfileStore for MemProfileStore {
        fn save(&self, profiles: &StoredProfiles) -> Result<(), StoreError> {
            *self.saved.lock().expect("store poisoned") = profiles.profiles.clone();
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            self.saved.lock().expect("store poisoned").clone().into()
        }
    }

    struct NoopSink;
    impl StatusSink for NoopSink {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    #[derive(Default)]
    struct CountingBroadcast {
        calls: Mutex<usize>,
    }
    impl CountingBroadcast {
        fn calls(&self) -> usize {
            *self.calls.lock().expect("counter poisoned")
        }
    }
    impl RosterBroadcast for CountingBroadcast {
        fn roster_changed(&self) {
            *self.calls.lock().expect("counter poisoned") += 1;
        }
    }

    /// A manager with neither disk nor PTY — real processes in the table harness would break T-1.
    fn manager() -> Arc<AgentManager> {
        Arc::new(AgentManager::new(
            Arc::new(NoopSink),
            Arc::new(ProfileRegistry::new(Arc::new(MemProfileStore::default()))),
            Arc::new(SessionTracker::new(
                TrackerConfig {
                    enabled: false,
                    poll_interval: Duration::from_secs(1),
                },
                Arc::new(|_, _| {}),
            )),
        ))
    }

    fn call(
        table: &DaemonTable,
        name: &str,
        mut args: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        call_daemon_command(table, name, &mut args, "test", agent()).expect("a name in the table")
    }

    /// A verb that adds one roster entry — the cheapest place to hang a notification (no launch, no harness).
    fn register_one(table: &DaemonTable) {
        call(
            table,
            "agent.new",
            json!({ "cwd": "C:/work/probe", "harness": "Claude" }),
        )
        .expect("registration succeeded");
    }

    /// The expected value is derived from the CLI verb list — hand-written, it would pass the old list when agent gains verbs; a verb without a declaration stays uncallable by the CLI.
    /// Names without a CLI verb are only those listed below: the two pending-list verbs, interrupt (`agent.interrupt` — ADR-0237) and
    /// multi-word resolution (`agent.resolve` — ADR-0307) are outside `CLI_AGENT_VERBS`, called via the bus and generic calls (`engram <name> …`). A
    /// table name not in the list grew without deciding on a CLI verb, so this stops. `usage.*`, `library.*` and `preset.*` are not the `agent`
    /// family and never reach `/control/agent`; they, the four agent-preset commands, `agent.setWorkspace` and
    /// `agent.duplicate` are reached by full name (ADR-0386), as are the new-agent preset pair (ADR-0490) and the two
    /// roster reads `agent.rosterSummary` · `agent.launchBlocks` — except the shell-only `library.emptyTrash`, which only the
    /// socket runs (ADR-0419).
    // ADR-0231
    #[test]
    fn the_daemon_table_holds_every_cli_agent_verb() {
        const BUS_ONLY: [&str; 54] = [
            "agent.attachPreset",
            "agent.cancelQueuedInput",
            "agent.detachPreset",
            "agent.duplicate",
            "agent.interrupt",
            "agent.launchBlocks",
            "agent.listQueuedInputs",
            "agent.newAgentPreset",
            "agent.noticesShown",
            "agent.presets",
            "agent.reorderPresets",
            "agent.resolve",
            "agent.rosterSummary",
            "agent.setNewAgentPreset",
            "agent.setWorkspace",
            "harness.list",
            "host.folders",
            "library.addMount",
            "library.copy",
            "library.delete",
            "library.deletePlan",
            "library.emptyTrash",
            "library.folders",
            "library.list",
            "library.listTrash",
            "library.move",
            "library.newFile",
            "library.newFolder",
            "library.read",
            "library.referenceGraph",
            "library.refresh",
            "library.relink",
            "library.relocateMount",
            "library.removeMount",
            "library.rename",
            "library.renameMount",
            "library.restore",
            "library.restoreDefault",
            "library.restoreDeletedDefaults",
            "library.skillMember",
            "library.skillMembers",
            "library.status",
            "preset.add",
            "preset.check",
            "preset.get",
            "preset.harnessTags",
            "preset.previewFolder",
            "preset.remove",
            "preset.reorder",
            "preset.save",
            "preset.setHarness",
            "runtime.status",
            "usage.get",
            "usage.refresh",
        ];
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        let mut held: Vec<&str> = table.specs().map(|spec| spec.name).collect();
        held.sort_unstable();
        let mut wanted: Vec<String> = CLI_AGENT_VERBS
            .iter()
            .map(|verb| format!("agent.{verb}"))
            .chain(BUS_ONLY.iter().map(|name| name.to_string()))
            .collect();
        wanted.sort();
        assert_eq!(
            held, wanted,
            "the table's names must be CLI verbs + bus-only names (those written in the list)"
        );
    }

    /// `agent.setWorkspace` and `agent.duplicate` run on the real manager through the daemon table: the folder changes
    /// and the name stays; the copy takes the next name of the family and sits asleep beside the original.
    // ADR-0386
    #[test]
    fn the_daemon_table_changes_a_working_folder_and_duplicates_an_agent() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/probe", "harness": "Claude" }),
        )
        .expect("registration succeeded");
        // The spelling the manager stores (`normalize_spelling`: `\` → `/`).
        let folder = std::env::temp_dir().to_string_lossy().replace('\\', "/");

        let set = call(
            &table,
            "agent.setWorkspace",
            json!({ "target": "probe", "cwd": folder }),
        )
        .expect("an asleep agent that never conversed");
        assert_eq!(set["name"], "probe");
        assert_eq!(set["cwd"], json!(folder));

        let copy = call(&table, "agent.duplicate", json!({ "target": "probe" })).expect("copied");
        assert_eq!(copy["name"], "probe(1)");
        assert_eq!(copy["state"], "sleeping");

        let listed = call(&table, "agent.list", json!({})).expect("query succeeded");
        let cwds: Vec<&serde_json::Value> = listed["agents"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| &row["cwd"])
            .collect();
        assert_eq!(cwds, vec![&json!(folder), &json!(folder)], "{listed}");
    }

    /// Assemblies with no client to attach exist (smoke bins · harnesses) — a roster-changing verb panicking there would stop the daemon from starting.
    #[test]
    fn a_missing_broadcast_slot_does_not_panic_the_table() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        register_one(&table);

        let out = call(&table, "agent.list", json!({})).expect("query succeeded");
        assert_eq!(
            out["agents"].as_array().map(Vec::len),
            Some(1),
            "the registration itself finishes even without a notification: {out}"
        );
    }

    // ── the common entrance of the two surfaces ──────────────────────────────────────────────────────

    fn table_slot() -> Arc<CommandTableSlot> {
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        )));
        slot
    }

    /// The two surfaces get the same check — if only one checked, a typo blocked there would pass through the other as a different action (ADR-0157). Same arguments into both, same bounce expected.
    #[test]
    fn the_control_route_and_the_bus_share_one_argument_check() {
        let slot = table_slot();
        let bus = DaemonLocalCommands::new(slot.clone());
        let table = slot.get().expect("table").clone();
        let typo = json!({ "cwdd": "C:/work/x" });

        let direct = call_daemon_command(&table, "agent.new", &mut typo.clone(), "cli", agent())
            .expect("a name of this table")
            .expect_err("an unknown field is bounced");
        let over_bus = bus
            .run("agent.new", &mut typo.clone(), "bus", Caller::Shell(2))
            .expect("a name of this table")
            .expect_err("an unknown field is bounced");

        assert_eq!(direct.code(), ErrorCode::InvalidArgument);
        assert_eq!(over_bus.code(), direct.code());
        assert_eq!(
            over_bus.message(),
            direct.message(),
            "same check, same wording"
        );
        assert!(direct.message().contains("cwdd"), "{}", direct.message());
    }

    /// Someone else's names are returned untouched — touching arguments on a miss would hand the real owner half-made arguments (unknown fields cross hops as is — TRD §4-③).
    #[test]
    fn a_name_this_daemon_does_not_hold_is_a_miss_that_leaves_the_arguments_alone() {
        let bus = DaemonLocalCommands::new(table_slot());
        let mut args = json!({ "window": "main", "unknown": 1 });

        assert!(bus.claim("tab.create").is_none());
        assert!(bus
            .run("tab.create", &mut args, "bus", Caller::Shell(2))
            .is_none());
        assert_eq!(args, json!({ "window": "main", "unknown": 1 }));
    }

    /// With the table not plugged in yet (smoke bins · early wiring) stage 1 is a miss as a whole — neither panic nor empty reply.
    #[test]
    fn an_unfilled_table_slot_is_a_stage_one_miss() {
        let bus = DaemonLocalCommands::new(Arc::new(CommandTableSlot::new()));

        assert!(bus.claim("agent.list").is_none());
        assert!(bus
            .run("agent.list", &mut json!({}), "bus", Caller::Shell(2))
            .is_none());
        assert!(bus.decls().is_empty());
        assert!(
            bus.agent_roster().is_empty(),
            "with no table there are no known agents either"
        );
    }

    /// The roster resolving agent reference fields of someone else's commands = the roster where verbs resolve targets (ADR-0308 · ADR-0132); diverging, one name resolves to different agents in bus relay and `agent.*`.
    #[test]
    fn agent_references_resolve_against_the_verbs_own_roster() {
        let slot = table_slot();
        let bus = DaemonLocalCommands::new(slot.clone());
        register_one(slot.get().expect("table"));

        let rows = bus.agent_roster();
        assert_eq!(rows.len(), 1, "the agent just registered is visible");
        let listed = call(slot.get().expect("table"), "agent.list", json!({})).expect("list");
        assert_eq!(
            listed["agents"][0]["id"],
            rows[0].id.to_string(),
            "the same rows as the roster the verb sees"
        );
    }

    /// The discovery list carries what is really plugged into the table — advertising a declared-only name would pass delivery stage 1 and return "unknown command".
    #[test]
    fn the_advertised_names_are_the_ones_the_table_actually_holds() {
        let slot = table_slot();
        let bus = DaemonLocalCommands::new(slot.clone());

        let mut advertised: Vec<String> = bus.decls().into_iter().map(|d| d.name).collect();
        advertised.sort();
        let mut held: Vec<String> = slot
            .get()
            .expect("table")
            .specs()
            .map(|spec| spec.name.to_string())
            .collect();
        held.sort();
        assert_eq!(advertised, held);
        assert!(advertised.iter().all(|name| bus.claim(name).is_some()));
    }

    // ── entrance label forwarding ─────────────────────────────────────────────────────

    /// A handler whose first poll does not finish — breaks the blocking contract on purpose: only that branch lets `entrance` reach an observable place (the `error!` of
    /// [`drive_to_completion`]); a hardcoded label would give no signal otherwise.
    struct NeverFinishes;

    impl engram_dashboard_command::CommandHandler for NeverFinishes {
        fn call(&self, _args: serde_json::Value) -> engram_dashboard_command::CommandFuture {
            Box::pin(std::future::pending())
        }
    }

    /// A test-only declaration — `CommandTable::insert` accepts only names this crate declared.
    static PENDING_SPEC: engram_dashboard_command::CommandSpec =
        engram_dashboard_command::CommandSpec {
            name: "fixture.pending",
            effect: Effect::Write,
            since: 1,
            summary: "a test handler that does not finish on the first poll",
            args_schema: "{}",
            ok_schema: "{}",
            errors: &[],
            args_type: "FixturePendingArgs",
            ok_type: "FixturePendingOk",
            agent_args: &[],
            deadline: engram_dashboard_command::DeadlineClass::Ordinary,
        };

    static PENDING_DECLARED: &[&engram_dashboard_command::CommandSpec] = &[&PENDING_SPEC];

    fn pending_table_slot() -> Arc<CommandTableSlot> {
        let mut table = CommandTable::new(PENDING_DECLARED);
        table
            .insert(PENDING_SPEC.name, Arc::new(NeverFinishes))
            .expect("insert the test handler");
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(DaemonTable {
            table,
            roster: manager(),
            lease: Arc::new(NoInputLeases),
            host: HostCommands::new(),
            peer: None,
            terminals: None,
        }));
        slot
    }

    /// The adapter passes on the entrance label it received — no hardcoded constant.
    ///
    /// Sibling tests pass the label as an argument and look only at the result, so a `run` hardcoding `"bus"` would pass them. Here several values go in and arrive
    /// as is in the log field (production has one value today — `LocalCommands::run` doc — so there is no other observation surface).
    /// The contract-violation branch is the only place the label comes out; it also pins the code `OUTCOME_UNKNOWN` (`INTERNAL` would diverge the re-query convention).
    #[test]
    fn the_entrance_label_is_forwarded_not_hardcoded() {
        for entrance in ["bus", "control", "a-third-door"] {
            let (code, lines) = crate::log_capture::capture_loud(|| {
                let adapter = DaemonLocalCommands::new(pending_table_slot());
                adapter
                    .run(PENDING_SPEC.name, &mut json!({}), entrance, agent())
                    .expect("a name of this table")
                    .expect_err("if the first poll does not finish, it does not make up an outcome")
                    .code()
            });

            assert_eq!(code, ErrorCode::OutcomeUnknown);
            let wanted = format!("entrance=\"{entrance}\"");
            assert!(
                lines.iter().any(|line| line.contains(&wanted)),
                "the received label must be written as is ({entrance}): {lines:?}"
            );
        }
    }

    /// Pins that assembly order cannot kill notifications: the table is made with the slot empty and filled later; an adapter capturing the value at assembly
    /// would give 0. That regression is signalless at runtime (only the tree shows the old roster).
    #[test]
    fn the_notifier_reads_the_slot_when_called_not_when_the_table_is_built() {
        let slot = Arc::new(RosterBroadcastSlot::new());
        let table = make_daemon_table(
            manager(),
            slot.clone(),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        let broadcast = Arc::new(CountingBroadcast::default());
        slot.set(broadcast.clone());
        register_one(&table);

        assert_eq!(
            broadcast.calls(),
            1,
            "a fanout filled after the table assembly must get the notification too"
        );
    }

    // ── input lease check (ADR-0231) ─────────────────────────────────────────────────

    const CANCEL: &str = "agent.cancelQueuedInput";

    /// A port answering as if one connection held one agent's lease — records the (agent, caller) asked.
    struct HeldBy {
        agent: AgentId,
        holder: ConnId,
        asked: Mutex<Vec<(AgentId, Option<ConnId>)>>,
    }

    impl HeldBy {
        fn new(agent: AgentId, holder: ConnId) -> Arc<Self> {
            Arc::new(Self {
                agent,
                holder,
                asked: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> Vec<(AgentId, Option<ConnId>)> {
            self.asked.lock().expect("lease poisoned").clone()
        }
    }

    impl InputLease for HeldBy {
        fn permits(&self, agent_id: AgentId, caller: Option<ConnId>) -> bool {
            self.asked
                .lock()
                .expect("lease poisoned")
                .push((agent_id, caller));
            agent_id != self.agent || caller == Some(self.holder)
        }
    }

    /// Stands in the cancel verb's body and records the arguments received — what the check passes to the body.
    struct RecordsArgs(Arc<Mutex<Vec<serde_json::Value>>>);

    impl engram_dashboard_command::CommandHandler for RecordsArgs {
        fn call(&self, args: serde_json::Value) -> CommandFuture {
            self.0.lock().expect("recorder poisoned").push(args);
            Box::pin(std::future::ready(Ok(json!({ "outcome": "requested" }))))
        }
    }

    /// A manager with `names` registered in the roster, and their ids — not launched (the check looks only at the roster).
    fn manager_with(names: &[&str]) -> (Arc<AgentManager>, Vec<AgentId>) {
        let manager = manager();
        let real = make_daemon_table(
            manager.clone(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        let ids = names
            .iter()
            .map(|name| {
                let ok = call(
                    &real,
                    "agent.new",
                    json!({ "cwd": format!("C:/work/{name}"), "name": name, "harness": "Claude" }),
                )
                .expect("registration succeeded");
                ok["agent_id"]
                    .as_str()
                    .and_then(|id| id.parse().ok())
                    .expect("id")
            })
            .collect();
        (manager, ids)
    }

    /// A table with a recording handler in the cancel verb's place — the declaration is agent's real one (real schema for the argument check); the roster is the real manager (same resolver view as production).
    fn gated_slot(
        manager: Arc<AgentManager>,
        lease: Arc<dyn InputLease>,
    ) -> (Arc<CommandTableSlot>, Arc<Mutex<Vec<serde_json::Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut table = CommandTable::new(engram_dashboard_agent::commands::COMMAND_SPECS);
        table
            .insert(CANCEL, Arc::new(RecordsArgs(seen.clone())))
            .expect("declared name");
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(DaemonTable {
            table,
            roster: manager,
            lease,
            host: HostCommands::new(),
            peer: None,
            terminals: None,
        }));
        (slot, seen)
    }

    fn cancel_args(target: &str) -> serde_json::Value {
        json!({ "target": target, "input_id": "q1" })
    }

    fn command_args(value: serde_json::Value) -> super::super::agent::CommandArgs {
        serde_json::from_value(value).expect("argument object")
    }

    /// A control route's envelope → (code, wording). On success, `("OK", payload)`.
    fn flatten(result: super::super::ingress::ControlQueryResult) -> (String, String) {
        match result {
            super::super::ingress::ControlQueryResult::Ok(payload) => {
                ("OK".to_string(), payload.to_string())
            }
            super::super::ingress::ControlQueryResult::Error { code, hint, .. } => {
                (code.to_string(), hint)
            }
        }
    }

    /// Issues the same cancel through three entrances — (code, wording) in order (bus · `/control/call` · `/control/agent`).
    fn cancel_through_three_entrances(
        slot: &Arc<CommandTableSlot>,
        target: &str,
        bus_caller: ConnId,
    ) -> Vec<(String, String)> {
        let bus = DaemonLocalCommands::new(slot.clone());
        let over_bus = match bus
            .run(
                CANCEL,
                &mut cancel_args(target),
                "bus",
                Caller::Shell(bus_caller),
            )
            .expect("a name of this table")
        {
            Ok(payload) => ("OK".to_string(), payload.to_string()),
            Err(e) => (e.code().as_str().to_string(), e.message().to_string()),
        };
        let over_call = match super::super::catalog::handle_call(
            &bus,
            &crate::command_roster::CommandRoster::new(),
            super::super::catalog::CallRequest {
                name: CANCEL.to_string(),
                args: command_args(cancel_args(target)),
                request_id: None,
            },
            AGENT,
        ) {
            super::super::catalog::CallOutcome::Answered(result) => flatten(result),
            super::super::catalog::CallOutcome::Relay { .. } => {
                panic!("the daemon's own names are not relayed")
            }
        };
        let over_agent = flatten(super::super::agent::handle_agent(
            slot.get().expect("table"),
            super::super::agent::AgentRequest {
                verb: "cancelQueuedInput".to_string(),
                args: command_args(cancel_args(target)),
            },
            AGENT,
        ));
        vec![over_bus, over_call, over_agent]
    }

    /// The three entrances refuse a non-holder the same way, since the check is one common entrance; one letting through would let someone else shake the viewer's input. The bus carries the calling
    /// connection, the two connectionless routes `None` — `/control/call` is trial 14's path (TRD §7-1).
    #[test]
    fn the_three_entrances_refuse_a_non_holder_alike() {
        let (manager, ids) = manager_with(&["alpha"]);
        let alpha = ids[0];
        let lease = HeldBy::new(alpha, 7);
        let (slot, seen) = gated_slot(manager, lease.clone());

        let answers = cancel_through_three_entrances(&slot, "alpha", 2);

        for (code, text) in &answers {
            assert_eq!(code, "CONFLICT", "{answers:?}");
            assert!(
                text.starts_with(INPUT_LOCKED_REFUSAL),
                "the same refusal wording as WS: {answers:?}"
            );
        }
        // The bus (with a connection) gets the WS text as is; the two connectionless ones get a tail saying what to wait for, without roster guidance.
        assert_eq!(answers[0].1, INPUT_LOCKED_REFUSAL, "{answers:?}");
        for (_, text) in &answers[1..] {
            assert!(text.contains(CONNECTIONLESS_LEASE_TAIL), "{answers:?}");
            assert!(!text.contains("to see the roster"), "{answers:?}");
        }
        assert!(
            seen.lock().expect("recorder poisoned").is_empty(),
            "a refused cancel does not reach the body"
        );
        assert_eq!(
            lease.asked(),
            vec![(alpha, Some(2)), (alpha, None), (alpha, None)],
            "the lease is checked once each with the resolved id · bus = the calling connection · the two CLI routes = None"
        );
    }

    /// The body receives the checked id, not the name — re-resolving would let a rename diverge checked and cancelled agents. With nobody holding the lease a `None` caller passes, and the holder passes with its own connection.
    #[test]
    fn the_verb_body_receives_the_resolved_id_from_every_entrance() {
        let (manager, ids) = manager_with(&["alpha", "beta"]);
        let (alpha, beta) = (ids[0], ids[1]);
        let (slot, seen) = gated_slot(manager, HeldBy::new(beta, 7));

        let answers = cancel_through_three_entrances(&slot, "alpha", 2);
        assert!(
            answers.iter().all(|(code, _)| code == "OK"),
            "nobody holds this agent's lease: {answers:?}"
        );
        let by_holder = DaemonLocalCommands::new(slot.clone())
            .run(CANCEL, &mut cancel_args("beta"), "bus", Caller::Shell(7))
            .expect("a name of this table");
        assert!(by_holder.is_ok(), "the holder passes: {by_holder:?}");

        let seen = seen.lock().expect("recorder poisoned");
        let targets: Vec<&str> = seen
            .iter()
            .map(|args| args["target"].as_str().expect("string target"))
            .collect();
        let (alpha, beta) = (alpha.to_string(), beta.to_string());
        assert_eq!(
            targets,
            vec![
                alpha.as_str(),
                alpha.as_str(),
                alpha.as_str(),
                beta.as_str()
            ]
        );
        assert!(
            seen.iter().all(|args| args["input_id"] == "q1"),
            "other fields are left untouched: {seen:?}"
        );
    }

    /// A target that does not resolve ends before the lease check with the body's answer (NOT_FOUND) — flowing into the body would run a same-named agent created meanwhile, unchecked.
    #[test]
    fn an_unresolved_target_is_answered_before_the_lease_is_consulted() {
        let (manager, ids) = manager_with(&["alpha"]);
        let lease = HeldBy::new(ids[0], 7);
        let (slot, seen) = gated_slot(manager, lease.clone());

        let err = DaemonLocalCommands::new(slot)
            .run(CANCEL, &mut cancel_args("ghost"), "bus", Caller::Shell(2))
            .expect("a name of this table")
            .expect_err("missing agent");

        assert_eq!(err.code(), ErrorCode::NotFound, "{}", err.message());
        assert!(lease.asked().is_empty(), "does not look at the lease");
        assert!(seen.lock().expect("recorder poisoned").is_empty());
    }

    /// A non-string or whitespace-only `target` is bounced by value by the verb: with the real table, the check passes it on untouched and the real body executes nothing (resolving in the check would blur a blank into "no such agent").
    #[test]
    fn a_blank_or_non_string_target_is_left_for_the_verb_to_refuse() {
        let (manager, ids) = manager_with(&["alpha"]);
        let lease = HeldBy::new(ids[0], 7);
        let table = make_daemon_table(
            manager,
            Arc::new(RosterBroadcastSlot::new()),
            lease.clone(),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        for target in [json!("   "), json!(5)] {
            let err = call_daemon_command(
                &table,
                CANCEL,
                &mut json!({ "target": target, "input_id": "q1" }),
                "bus",
                Caller::Shell(2),
            )
            .expect("a name of this table")
            .expect_err("bounce");
            assert_eq!(
                err.code(),
                ErrorCode::InvalidArgument,
                "{target}: {}",
                err.message()
            );
        }
        assert!(
            lease.asked().is_empty(),
            "the check does not resolve these two"
        );
    }

    /// Queries and other verbs do not look at the lease (list is a read; roster verbs do not move input): a non-holder's query gets the verb's own answer (a sleeping agent = NOT_FOUND), not a lease refusal.
    #[test]
    fn listing_and_roster_verbs_do_not_consult_the_lease() {
        let (manager, ids) = manager_with(&["alpha"]);
        let lease = HeldBy::new(ids[0], 7);
        let table = make_daemon_table(
            manager,
            Arc::new(RosterBroadcastSlot::new()),
            lease.clone(),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        let listed = call_daemon_command(
            &table,
            "agent.listQueuedInputs",
            &mut json!({ "target": "alpha" }),
            "cli",
            agent(),
        )
        .expect("a name of this table")
        .expect_err("a sleeping agent holds no list");
        assert_eq!(listed.code(), ErrorCode::NotFound, "{}", listed.message());
        call_daemon_command(
            &table,
            "agent.rename",
            &mut json!({ "target": "alpha", "name": "gamma" }),
            "cli",
            agent(),
        )
        .expect("a name of this table")
        .expect("roster verbs are unrelated to the lease");

        assert!(lease.asked().is_empty(), "{:?}", lease.asked());
    }

    /// The door through which the shell resolves agent names reaches delivery stage 1 (TRD S28 §5-1): the shell sends `agent.resolve` in a bus envelope and the daemon answers from the production roster; unplugged, the shell would get "unknown command" and mistake it for an old daemon.
    // ADR-0307
    #[test]
    fn the_bus_answers_agent_resolve_from_the_roster() {
        let (manager, ids) = manager_with(&["alpha", "beta"]);
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(make_daemon_table(
            manager,
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        )));
        let bus = DaemonLocalCommands::new(slot);

        assert_eq!(
            bus.claim("agent.resolve"),
            Some((Effect::Read, DeadlineClass::Ordinary))
        );
        // ADR-0369: the seat of the daemon's own launch verb is sized from its declaration.
        assert_eq!(
            bus.claim("agent.spawn"),
            Some((Effect::Write, DeadlineClass::Launch))
        );
        let out = bus
            .run(
                "agent.resolve",
                &mut json!({ "targets": ["beta", ids[0].to_string()] }),
                "bus",
                Caller::Shell(2),
            )
            .expect("a name of this table")
            .expect("both resolve");
        assert_eq!(
            out,
            json!({ "agents": [
                { "target": "beta", "id": ids[1].to_string(), "name": "beta", "live": false },
                { "target": ids[0].to_string(), "id": ids[0].to_string(), "name": "alpha", "live": false },
            ]})
        );
    }

    /// The check relies on input-affecting commands having a required string `target`: if optional, a request missing it would reach the body and, once the body picks a default target, execute without the lease. A name not in the table is guarded by nothing.
    #[test]
    fn every_input_affecting_command_is_held_and_takes_a_required_string_target() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        for name in INPUT_AFFECTING {
            let spec = table
                .specs()
                .find(|spec| spec.name == *name)
                .unwrap_or_else(|| panic!("an input-affecting command not in the table: {name}"));
            let schema: serde_json::Value =
                serde_json::from_str(spec.args_schema).expect("declaration schema");
            assert!(
                schema["required"]
                    .as_array()
                    .is_some_and(|required| required.iter().any(|f| f == "target")),
                "{name}: target must be required — {schema}"
            );
            assert_eq!(
                schema["properties"]["target"]["type"], "string",
                "{name}: target must be a string — {schema}"
            );
        }
    }

    // ── usage (`usage.*` — TRD S21 usage-limit-slot §1-4 「bus」) ─────────────────────────────────────

    fn usage_table(usage: Arc<dyn UsageCommandHost>) -> DaemonTable {
        make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            usage,
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        )
    }

    /// Signals a blocked query came in — if never, it fails at the 10 s deadline instead of hanging.
    fn wait_entered(gate: &mut ProbeGate) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match gate.entered.try_recv() {
                Ok(()) => return,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                    if std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("the query must start: {e:?}"),
            }
        }
    }

    /// A waiting bus request answers with a row, not `OUTCOME_UNKNOWN` (TRD §3 #17): the common entrance drives only handlers finishing on the first poll ([`drive_to_completion`]); while blocked there is no
    /// answer (it waits on the calling thread), once released the value comes as `Fresh`. Also checks the bus word (`Claude`) reaches the usage key's cell.
    #[test]
    fn a_waiting_bus_request_answers_a_row_through_the_common_entrance() {
        let key = engram_dashboard_agent::backend::usage_vendor_key("claude").expect("a usage key");
        let (probe, mut gate) = fakes::gated_probe(key, 37.5, 1_900_000_000);
        // The wait cap is long: asserting "no answer yet" would fail falsely if the production cap (5 s) ended first on a slow runner.
        let service = fakes::service_with_wait(
            vec![probe],
            Arc::new(OsUsageClock::new()),
            Duration::from_secs(60),
        );
        let table = Arc::new(usage_table(service));
        let (answered, answer) = std::sync::mpsc::channel();
        let caller = Arc::clone(&table);
        // Imitates a blocking pool thread — the entrance is called from a thread outside the runtime.
        let worker = std::thread::spawn(move || {
            let mut args = json!({ "harness": "Claude" });
            let outcome =
                call_daemon_command(&caller, "usage.get", &mut args, "bus", Caller::Shell(1))
                    .expect("a name of this table");
            let _ = answered.send(outcome);
        });

        wait_entered(&mut gate);
        assert!(
            answer.recv_timeout(Duration::from_millis(200)).is_err(),
            "the answer waits for the query end"
        );
        gate.release.send(()).expect("blocked query");
        let row = answer
            .recv_timeout(Duration::from_secs(10))
            .expect("the answer comes after the query end")
            .expect("a row, not OUTCOME_UNKNOWN");
        worker.join().expect("calling thread");

        assert_eq!(row["harness"], "claude", "the folded harness id (ADR-0441)");
        assert_eq!(
            row["served"], "Fresh",
            "it is the value the waited query brought: {row}"
        );
        assert_eq!(row["in_flight"], false);
        assert_eq!(row["state"], "Ready");
        assert_eq!(row["windows"][0]["window"], "FiveHour");
        assert_eq!(row["windows"][0]["used_pct"], 37.5);
        assert_eq!(row["windows"][0]["left_pct"], 62);
    }

    /// An assembly without a library service answers every `library.*` and `preset.*` command `CONFLICT`
    /// `library-unavailable` by value, and `library.refresh` the report of a refresh that could not scan — one `errors`
    /// row with no path.
    // ADR-0386
    #[test]
    fn a_table_without_a_library_answers_library_unavailable_and_an_empty_refresh() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        let refusing = [
            ("library.status", json!({})),
            (
                "library.addMount",
                json!({ "name": "team", "path": "C:/lib" }),
            ),
            ("library.removeMount", json!({ "mount": "team" })),
            (
                "library.relocateMount",
                json!({ "mount": "team", "path": "C:/lib" }),
            ),
            (
                "library.renameMount",
                json!({ "mount": "team", "to": "shared" }),
            ),
            ("library.folders", json!({})),
            ("library.list", json!({})),
            ("library.read", json!({ "path": "a.md" })),
            (
                "library.skillMembers",
                json!({ "folder": "team/skills/review" }),
            ),
            (
                "library.skillMember",
                json!({ "folder": "team/skills/review", "path": "team/skills/review/a.md" }),
            ),
            ("library.newFolder", json!({ "name": "x" })),
            (
                "library.newFile",
                json!({ "name": "x", "kind": "Markdown" }),
            ),
            ("library.relink", json!({ "from": "a.md", "to": "b.md" })),
            ("preset.get", json!({ "path": "p.yaml" })),
            (
                "preset.check",
                json!({
                    "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [],
                }),
            ),
            ("preset.add", json!({ "path": "p.yaml", "items": ["a.md"] })),
            (
                "preset.remove",
                json!({ "path": "p.yaml", "folders": ["C:/f"] }),
            ),
            (
                "preset.reorder",
                json!({ "path": "p.yaml", "section": "skills", "order": [], "base_rev": "r" }),
            ),
            (
                "preset.setHarness",
                json!({ "path": "p.yaml", "items": ["a.md"] }),
            ),
            (
                "preset.save",
                json!({
                    "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [],
                }),
            ),
            ("preset.previewFolder", json!({ "folder": "C:/f" })),
        ];
        for (name, args) in refusing {
            let err = call(&table, name, args).expect_err("no library");
            assert_eq!(err.code(), ErrorCode::Conflict, "{name}");
            assert_eq!(
                err.args().and_then(|args| args.get("code")),
                Some(&json!(LIBRARY_UNAVAILABLE)),
                "{name}"
            );
        }
        let empty = json!({
            "changed": 0, "problems": [], "no_kind": [], "skipped_links": [],
            "errors": [{ "path": null, "why": NO_LIBRARY }],
        });
        for args in [json!({}), json!({ "folder": "rules/team" })] {
            let report = call(&table, "library.refresh", args.clone()).expect("a report");
            assert_eq!(report, empty, "{args}");
        }
    }

    /// Without a library, an agent-preset command on an agent that exists answers `CONFLICT` `library-unavailable` by
    /// value, as every library command does.
    // ADR-0386
    #[test]
    fn a_table_without_a_library_refuses_the_agent_preset_commands_library_unavailable() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        let created = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/probe", "harness": "Claude" }),
        )
        .expect("registration succeeded");
        let target = created["agent_id"].clone();
        let refusing = [
            ("agent.presets", json!({ "target": target })),
            (
                "agent.attachPreset",
                json!({ "target": target, "presets": ["built-in/presets/default.yaml"] }),
            ),
            (
                "agent.detachPreset",
                json!({ "target": target, "presets": ["p.yaml"] }),
            ),
            (
                "agent.reorderPresets",
                json!({ "target": target, "order": [], "base_rev": "r" }),
            ),
        ];
        for (name, args) in refusing {
            let err = call(&table, name, args).expect_err("no library");
            assert_eq!(err.code(), ErrorCode::Conflict, "{name}");
            assert_eq!(
                err.args().and_then(|args| args.get("code")),
                Some(&json!(LIBRARY_UNAVAILABLE)),
                "{name}"
            );
        }
    }

    /// Without a library, `agent.new {presets}` applies the attach rule with no catalog: a library preset refuses the
    /// whole call `CONFLICT` `library-unavailable` and creates nothing; `built-in/presets/default.yaml` alone creates the agent with
    /// the Default slot on — the list is judged over an agent with nothing attached (ADR-0490 decision 5) — and a given
    /// `root_generation` is not compared (there is no root).
    // ADR-0386
    #[test]
    fn a_table_without_a_library_judges_new_agent_presets_by_the_attach_rule() {
        let manager = manager();
        let table = make_daemon_table(
            manager.clone(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );

        let err = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/probe", "harness": "Claude", "presets": ["built-in/presets/default.yaml", "p.yaml"] }),
        )
        .expect_err("a library preset with no library");
        assert_eq!(err.code(), ErrorCode::Conflict);
        assert_eq!(
            err.args().and_then(|args| args.get("code")),
            Some(&json!(LIBRARY_UNAVAILABLE))
        );
        assert!(manager.roster().is_empty(), "nothing created");

        let created = call(
            &table,
            "agent.new",
            json!({
                "cwd": "C:/work/probe", "harness": "Claude", "presets": ["built-in/presets/default.yaml"],
                "root_generation": 123_456,
            }),
        )
        .expect("the Default slot alone needs no library");
        assert_eq!(created["skipped"], json!([]));
        let roster = manager.agent_snapshots();
        assert_eq!(roster.len(), 1);
        assert!(roster[0].default_preset && roster[0].presets.is_empty());
    }

    /// Without a library, a refresh `folder` that is not a library path is still refused as the real service refuses
    /// it — `INVALID_ARGUMENT` `item-path-invalid`, not an empty report.
    // ADR-0386
    #[test]
    fn a_table_without_a_library_refuses_an_unparsable_refresh_folder() {
        let table = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        for folder in ["../x", "/abs", "a:b", "rules/"] {
            let err = call(&table, "library.refresh", json!({ "folder": folder }))
                .expect_err("not a library path");
            assert_eq!(err.code(), ErrorCode::InvalidArgument, "{folder}");
            assert_eq!(
                err.args().and_then(|args| args.get("code")),
                Some(&json!(ITEM_PATH_INVALID)),
                "{folder}"
            );
        }
    }

    /// An assembly without a usage service fails `usage.*` by value (no panic) — the same code as the same absence on wire ⟳.
    #[test]
    fn a_table_without_usage_limits_answers_not_found_by_value() {
        let table = usage_table(Arc::new(NoUsageLimits));
        for name in ["usage.get", "usage.refresh"] {
            let err =
                call(&table, name, json!({ "harness": "Claude" })).expect_err("there is no cell");
            assert_eq!(err.code(), ErrorCode::NotFound, "{name}");
            assert!(
                err.message()
                    .contains("this daemon keeps no usage limits for harness 'claude'"),
                "{name}: {err}"
            );
        }
    }

    /// Every name's body runs outside the containment mark (ADR-0293), including the two queries ADR-0292 used to contain (`agent.list` · `agent.listQueuedInputs`) — containing them again turns this red.
    /// Without the hook the body net folds a body panic to `INTERNAL` (production: the hook ends the daemon); the body is the same `blocking_handler` as production.
    // ADR-0293
    #[test]
    fn no_command_body_runs_under_the_containment_mark() {
        let mut table = CommandTable::new(engram_dashboard_agent::commands::COMMAND_SPECS);
        for name in ["agent.listQueuedInputs", "usage.get", "agent.rename"] {
            table
                .insert(
                    name,
                    engram_dashboard_command::blocking_handler(|_: serde_json::Value| {
                        Ok::<_, CommandError>(engram_dashboard_base::panic::is_contained())
                    }),
                )
                .expect("declared name");
        }
        table
            .insert(
                "agent.list",
                engram_dashboard_command::blocking_handler(
                    |_: serde_json::Value| -> Result<bool, CommandError> {
                        panic!(
                            "body panic · marked {}",
                            engram_dashboard_base::panic::is_contained()
                        )
                    },
                ),
            )
            .expect("declared name");
        let table = DaemonTable {
            table,
            roster: manager(),
            lease: Arc::new(NoInputLeases),
            host: HostCommands::new(),
            peer: None,
            terminals: None,
        };

        for (name, mut args) in [
            ("agent.listQueuedInputs", json!({ "target": "alpha" })),
            ("usage.get", json!({ "harness": "Claude" })),
            ("agent.rename", json!({ "target": "alpha", "name": "beta" })),
        ] {
            let contained = call_daemon_command(&table, name, &mut args, "test", agent())
                .expect("a name of this table")
                .expect("the body's answer");
            assert_eq!(contained, json!(false), "{name}");
        }

        let err = engram_dashboard_command::testing::with_quiet_panic_hook(|| {
            call_daemon_command(&table, "agent.list", &mut json!({}), "test", agent())
                .expect("a name of this table")
                .expect_err("body panic")
        });
        assert_eq!(err.code(), ErrorCode::Internal);
        assert_eq!(
            err.message(),
            "command handler panicked: body panic · marked false"
        );
    }

    // ── the `peer.*` table and its approval gate (ADR-0394) ──────────────────────────────────────────────

    /// A daemon table with the `peer.*` table over fake trust operations; the app's UI is built (subscribed), so no dialog opens.
    fn peer_table(
        manager: Arc<AgentManager>,
    ) -> (
        Arc<CommandTableSlot>,
        Arc<crate::link::peer::testing::FakeOps>,
    ) {
        use crate::ask_user::fakes::{FakeApp, FakeDialogs};
        use crate::link::peer::approvals::Approvals;
        use crate::link::peer::testing::{source, FakeOps};

        let ops = Arc::new(FakeOps::default());
        let (dialogs, _shown) = FakeDialogs::new();
        let app = Arc::new(FakeApp::default());
        app.set_present(true);
        let approvals = Approvals::start(
            source(ops.clone()),
            dialogs,
            app,
            Arc::new(crate::ask_user::fakes::FakeLanguage::default()),
            Arc::new(engram_dashboard_transport::testing::ManualClock::new()),
            &crate::ask_user::fakes::runtime(),
        );
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(
            make_daemon_table(
                manager,
                Arc::new(RosterBroadcastSlot::new()),
                Arc::new(NoInputLeases),
                Arc::new(NoUsageLimits),
                Arc::new(NoLibrary),
                Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
                Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                    "no runtime store in this assembly",
                )),
            )
            .with_peer(PeerCommands::new(approvals)),
        ));
        (slot, ops)
    }

    fn add_args(byte: u8, name: &str) -> serde_json::Value {
        json!({ "id": crate::link::peer::testing::pc(byte).to_text(), "name": name })
    }

    /// ADR-0394 d2: human vs agent comes from the typed caller of each entrance — the bus's live shell connection applies, the full-name
    ///   route's agent token only requests, and the entrance label decides nothing (a `"test"` label with an agent caller is an agent).
    #[test]
    fn the_peer_gate_reads_the_typed_caller_of_each_entrance() {
        let (slot, ops) = peer_table(manager());
        let bus = DaemonLocalCommands::new(slot.clone());

        let over_bus = bus
            .run(
                "peer.add",
                &mut add_args(0x11, "office"),
                "bus",
                Caller::Shell(3),
            )
            .expect("a name of this table")
            .expect("a human's add applies");
        assert_eq!(over_bus["outcome"], "applied");

        let over_call = match super::super::catalog::handle_call(
            &bus,
            &crate::command_roster::CommandRoster::new(),
            super::super::catalog::CallRequest {
                name: "peer.add".to_string(),
                args: command_args(add_args(0x22, "laptop")),
                request_id: None,
            },
            AGENT,
        ) {
            super::super::catalog::CallOutcome::Answered(result) => flatten(result),
            super::super::catalog::CallOutcome::Relay { .. } => {
                panic!("the daemon's own names are not relayed")
            }
        };
        assert_eq!(over_call.0, "OK", "{over_call:?}");
        assert!(
            over_call.1.contains("\"outcome\":\"requested\""),
            "{over_call:?}"
        );

        let table = slot.get().expect("table").clone();
        let labelled_test = call_daemon_command(
            &table,
            "peer.regenerateKey",
            &mut json!({}),
            "test",
            agent(),
        )
        .expect("a name of this table")
        .expect("an agent's gated call is answered");
        assert_eq!(labelled_test["outcome"], "requested");

        let request = labelled_test["request"]
            .as_str()
            .expect("request id")
            .to_string();
        let refused = call_daemon_command(
            &table,
            "peer.approve",
            &mut json!({ "request": request }),
            "bus",
            agent(),
        )
        .expect("a name of this table")
        .expect_err("agents cannot approve");
        assert_eq!(refused.code(), ErrorCode::Conflict);
        let approved = call_daemon_command(
            &table,
            "peer.approve",
            &mut json!({ "request": request }),
            "test",
            Caller::Shell(3),
        )
        .expect("a name of this table")
        .expect("a human approves");
        assert_eq!(approved["outcome"], "applied");
        assert_eq!(ops.calls(), ["add office", "regenerate"]);
    }

    // ── a phone (ADR-0552, ADR-0553) ─────────────────────────────────────────────────

    fn phone() -> (crate::phone::admission::AdmissionBook, Caller) {
        let book = crate::phone::admission::AdmissionBook::new();
        let admission = book.admit(crate::link::peer::testing::pc(0x77));
        (book, Caller::Phone(9, admission))
    }

    /// The rights table is asked at this entrance: what lets others in or changes the network never reaches the peer table, and a person's
    ///   commands — the shell-only one included — run.
    #[test]
    fn a_phone_is_stopped_before_the_peer_gate_and_passes_the_shell_only_one() {
        let (slot, ops) = peer_table(manager());
        let bus = DaemonLocalCommands::new(slot);
        let (_book, phone) = phone();
        for (name, args) in [
            ("peer.add", add_args(0x11, "office")),
            ("peer.approve", json!({ "request": "r1" })),
            ("peer.deny", json!({ "request": "r1" })),
            ("peer.setNetwork", json!({ "enabled": false })),
            ("peer.regenerateKey", json!({})),
        ] {
            let refused = bus
                .run(name, &mut args.clone(), "bus", phone.clone())
                .expect("a name of this table")
                .expect_err(name);
            assert_eq!(refused.code(), ErrorCode::Unsupported, "{name}");
        }
        assert!(ops.calls().is_empty(), "{:?}", ops.calls());

        bus.run("peer.list", &mut json!({}), "bus", phone.clone())
            .expect("a name of this table")
            .expect("a phone reads the list");
        let emptied = bus
            .run(
                "library.emptyTrash",
                &mut json!({ "bundles": [], "rows": [] }),
                "bus",
                phone,
            )
            .expect("a name of this table")
            .expect_err("this assembly has no library");
        assert_ne!(
            emptied.code(),
            ErrorCode::Unsupported,
            "it passed both gates: {emptied}"
        );
    }

    /// A lease port that takes the phone's rights away while it is asked — the checks before the body take time.
    struct CutsWhileAsked(crate::phone::admission::AdmissionBook);

    impl InputLease for CutsWhileAsked {
        fn permits(&self, _agent: AgentId, _caller: Option<ConnId>) -> bool {
            self.0.cut_all(crate::phone::admission::PhoneCut::NotAdded);
            true
        }
    }

    /// The last look is right before the body, after the checks.
    #[test]
    fn a_phone_cut_during_the_checks_does_not_reach_the_body() {
        let (manager, _ids) = manager_with(&["alpha"]);
        let (book, phone) = phone();
        let (slot, seen) = gated_slot(manager, Arc::new(CutsWhileAsked(book)));
        let refused = DaemonLocalCommands::new(slot)
            .run(CANCEL, &mut cancel_args("alpha"), "bus", phone)
            .expect("a name of this table")
            .expect_err("cut");
        assert_eq!(refused.code(), ErrorCode::Conflict);
        assert!(seen.lock().unwrap().is_empty(), "the body did not run");
    }

    /// Every arm of the runner looks at the mark itself, right before its body.
    #[test]
    fn no_arm_of_the_runner_starts_a_body_for_a_cut_phone() {
        let (manager, _ids) = manager_with(&["alpha"]);
        let (agent_slot, seen) = gated_slot(manager.clone(), Arc::new(NoInputLeases));
        let (peer_slot, _ops) = peer_table(manager);
        for (arm, slot, name, args) in [
            ("agent", &agent_slot, CANCEL, cancel_args("alpha")),
            ("host", &agent_slot, "host.folders", json!({})),
            ("peer", &peer_slot, "peer.list", json!({})),
        ] {
            let bus = DaemonLocalCommands::new(slot.clone());
            let run = |caller: Caller| {
                bus.run(name, &mut args.clone(), "bus", caller)
                    .expect("a name of this table")
            };
            let (book, phone) = phone();
            run(phone.clone()).unwrap_or_else(|e| panic!("{arm}: a phone may run it: {e}"));

            book.cut_all(crate::phone::admission::PhoneCut::NotAdded);

            let refused = run(phone).expect_err(arm);
            assert_eq!(refused.code(), ErrorCode::Conflict, "{arm}");
            assert!(refused.message().contains("nothing was run"), "{arm}");
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "the agent body ran once");
    }

    /// `host.folders` is the daemon's own name and answers through the same entrance as its siblings (the control route's `engram` included).
    #[test]
    fn host_folders_answers_an_agent_and_a_phone() {
        let slot = table_slot();
        let bus = DaemonLocalCommands::new(slot);
        let (_book, phone) = phone();
        for caller in [agent(), phone] {
            let listed = bus
                .run("host.folders", &mut json!({}), "bus", caller)
                .expect("a name of this table")
                .expect("the start list");
            assert!(
                listed["entries"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty()),
                "{listed}"
            );
        }
        assert!(bus.decls().iter().any(|decl| decl.name == "host.folders"));
    }

    /// The `peer.*` names are the daemon's own: discovery lists them, delivery claims them (with their declared effect), and the entrance
    ///   check bounces an unknown field before the gate.
    #[test]
    fn the_peer_table_joins_the_daemon_table() {
        let (slot, ops) = peer_table(manager());
        let bus = DaemonLocalCommands::new(slot.clone());
        assert_eq!(
            bus.claim("peer.list").map(|(effect, _)| effect),
            Some(Effect::Read)
        );
        assert_eq!(
            bus.claim("peer.add").map(|(effect, _)| effect),
            Some(Effect::Write)
        );
        assert!(bus
            .decls()
            .iter()
            .any(|decl| decl.name == "peer.setNetwork"));
        assert_eq!(
            bus.claim("agent.list").map(|(effect, _)| effect),
            Some(Effect::Read),
            "agent.* stays"
        );

        let table = slot.get().expect("table").clone();
        let typo = call_daemon_command(
            &table,
            "peer.add",
            &mut json!({ "id": "x", "nmae": "x" }),
            "cli",
            agent(),
        )
        .expect("a name of this table")
        .expect_err("an unknown field is bounced");
        assert_eq!(typo.code(), ErrorCode::InvalidArgument);
        assert!(ops.calls().is_empty());

        let without_peer = make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::new(NoLibrary),
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        );
        assert!(
            call_daemon_command(&without_peer, "peer.list", &mut json!({}), "cli", agent())
                .is_none(),
            "an assembly without the peer link does not hold peer.*"
        );
    }

    /// A request names the agent from its token — the roster name comes along for the question text.
    #[test]
    fn a_request_names_the_calling_agent() {
        let (manager, ids) = manager_with(&["alpha"]);
        let (slot, _ops) = peer_table(manager);
        let table = slot.get().expect("table").clone();
        let alpha = Caller::Agent(BoundIdentity {
            agent_id: ids[0],
            epoch: 0,
        });
        call_daemon_command(
            &table,
            "peer.add",
            &mut add_args(0x11, "office"),
            "cli",
            alpha.clone(),
        )
        .expect("a name of this table")
        .expect("requested");
        let listed = call_daemon_command(&table, "peer.list", &mut json!({}), "cli", alpha)
            .expect("a name of this table")
            .expect("listed");
        assert_eq!(listed["requests"][0]["agent_id"], ids[0].to_string());
        // Quoted as the dialog quotes it (ADR-0394 d6).
        assert_eq!(listed["requests"][0]["agent_name"], "\"alpha\"");
    }

    /// ADR-0419: with no library service every file and trash command answers `library-unavailable` (`Unavailable` —
    /// CONFLICT on the bus), as the other library commands do.
    #[test]
    fn no_library_answers_every_file_command_library_unavailable() {
        fn code<T: std::fmt::Debug>(answer: Result<T, PortRefusal>) -> (PortClass, String) {
            match answer {
                Err(PortRefusal::Refused { class, reason }) => (class, reason.code),
                other => panic!("expected a refusal: {other:?}"),
            }
        }
        let paths = ["library/a.md".to_owned()];
        let row = TrashAddressRow {
            mount: "library".to_owned(),
            bundle: "20261123T081500Z-abc123".to_owned(),
            path: "a.md".to_owned(),
        };
        let unavailable = (PortClass::Unavailable, LIBRARY_UNAVAILABLE.to_owned());
        let library = NoLibrary;
        assert_eq!(
            code(library.move_items(&paths, "library/b", None, false, false, None, None)),
            unavailable
        );
        assert_eq!(
            code(library.rename("library/a.md", "b.md", false, false, None, None)),
            unavailable
        );
        assert_eq!(
            code(library.copy_items(&paths, "library/b", None, None)),
            unavailable
        );
        assert_eq!(
            code(library.delete(&paths, false, false, None, None)),
            unavailable
        );
        assert_eq!(code(library.plan_delete(&paths, None)), unavailable);
        assert_eq!(code(library.list_trash()), unavailable);
        assert_eq!(
            code(library.restore(&[row.clone()], false, None)),
            unavailable
        );
        assert_eq!(code(library.empty_trash(&[], &[row])), unavailable);
    }

    // ── the shell-only gate (ADR-0419) ───────────────────────────────────────────────────────────────────────────

    /// The library host of the gate tests: `NoLibrary`'s answers, and how many times `empty_trash` was called — the
    /// proof that a refused shell-only call never reaches the host.
    #[derive(Default)]
    struct CountingLibrary {
        emptied: std::sync::atomic::AtomicUsize,
    }

    impl CountingLibrary {
        fn emptied(&self) -> usize {
            self.emptied.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl LibraryCommandHost for CountingLibrary {
        fn status(&self) -> Result<LibraryStatusOk, PortRefusal> {
            NoLibrary.status()
        }
        fn add_mount(
            &self,
            name: &str,
            path: &str,
            create: bool,
        ) -> Result<LibraryAddMountOk, PortRefusal> {
            NoLibrary.add_mount(name, path, create)
        }
        fn remove_mount(&self, mount: &str) -> Result<LibraryRemoveMountOk, PortRefusal> {
            NoLibrary.remove_mount(mount)
        }
        fn relocate_mount(
            &self,
            mount: &str,
            path: &str,
            create: bool,
        ) -> Result<LibraryStatusOk, PortRefusal> {
            NoLibrary.relocate_mount(mount, path, create)
        }
        fn rename_mount(
            &self,
            mount: &str,
            to: &str,
            yes: bool,
            root_generation: Option<u64>,
            plan_digest: Option<&str>,
        ) -> Result<LibraryRenameMountOk, PortRefusal> {
            NoLibrary.rename_mount(mount, to, yes, root_generation, plan_digest)
        }
        fn change_number(&self) -> Option<u64> {
            NoLibrary.change_number()
        }
        fn folders(&self) -> Result<LibraryFoldersOk, PortRefusal> {
            NoLibrary.folders()
        }
        fn refresh(&self, folder: Option<&str>) -> Result<LibraryRefreshOk, PortRefusal> {
            NoLibrary.refresh(folder)
        }
        fn list(
            &self,
            folder: Option<&str>,
            query: Option<&str>,
            kinds: &[LibraryKind],
        ) -> Result<LibraryListOk, PortRefusal> {
            NoLibrary.list(folder, query, kinds)
        }
        fn read(&self, path: &str, text: bool) -> Result<LibraryReadView, PortRefusal> {
            NoLibrary.read(path, text)
        }
        fn skill_members(
            &self,
            folder: &str,
            cursor: Option<&str>,
        ) -> Result<engram_dashboard_agent::commands::LibrarySkillMembersOk, PortRefusal> {
            NoLibrary.skill_members(folder, cursor)
        }
        fn skill_member(
            &self,
            folder: &str,
            path: &str,
        ) -> Result<engram_dashboard_agent::commands::LibrarySkillMemberOk, PortRefusal> {
            NoLibrary.skill_member(folder, path)
        }
        fn reference_graph(
            &self,
            focus: Option<GraphFocus<'_>>,
            agents: &[AgentId],
        ) -> Result<ReferenceGraphPortView, PortRefusal> {
            NoLibrary.reference_graph(focus, agents)
        }
        fn new_folder(
            &self,
            parent: Option<&str>,
            name: &str,
            root_generation: Option<u64>,
        ) -> Result<String, PortRefusal> {
            NoLibrary.new_folder(parent, name, root_generation)
        }
        fn new_file(
            &self,
            folder: Option<&str>,
            name: &str,
            kind: LibraryNewFileKind,
            root_generation: Option<u64>,
        ) -> Result<String, PortRefusal> {
            NoLibrary.new_file(folder, name, kind, root_generation)
        }
        fn relink(
            &self,
            from: &str,
            to: &str,
            root_generation: Option<u64>,
        ) -> Result<LibraryRelinkOk, PortRefusal> {
            NoLibrary.relink(from, to, root_generation)
        }
        fn preset_get(&self, path: &str) -> Result<PresetView, PortRefusal> {
            NoLibrary.preset_get(path)
        }
        fn preset_check(
            &self,
            path: &str,
            draft: &PresetDraftInput,
            candidates: Option<&PresetCandidates>,
        ) -> Result<PresetCheckOk, PortRefusal> {
            NoLibrary.preset_check(path, draft, candidates)
        }
        fn preset_add(
            &self,
            path: &str,
            entries: &PresetEntries,
            harness: Option<&str>,
            after: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<PresetAddOk, PortRefusal> {
            NoLibrary.preset_add(path, entries, harness, after, root_generation)
        }
        fn preset_remove(
            &self,
            path: &str,
            entries: &PresetEntries,
            root_generation: Option<u64>,
        ) -> Result<PresetView, PortRefusal> {
            NoLibrary.preset_remove(path, entries, root_generation)
        }
        fn preset_reorder(
            &self,
            path: &str,
            section: PresetSection,
            order: &[String],
            base_rev: &str,
            root_generation: Option<u64>,
        ) -> Result<PresetView, PortRefusal> {
            NoLibrary.preset_reorder(path, section, order, base_rev, root_generation)
        }
        fn preset_set_harness(
            &self,
            path: &str,
            items: &[String],
            harness: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<PresetSetHarnessOk, PortRefusal> {
            NoLibrary.preset_set_harness(path, items, harness, root_generation)
        }
        fn preset_save(
            &self,
            path: &str,
            draft: &PresetDraftInput,
            base_rev: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<PresetView, PortRefusal> {
            NoLibrary.preset_save(path, draft, base_rev, root_generation)
        }
        fn preview_folder(
            &self,
            folder: &str,
            harness: Option<&str>,
            mode: Option<AgentOutputFormat>,
        ) -> Result<PresetPreviewFolderOk, PortRefusal> {
            NoLibrary.preview_folder(folder, harness, mode)
        }
        fn agent_presets(&self, agent: AgentId) -> Result<AgentPresetsPortView, PortRefusal> {
            NoLibrary.agent_presets(agent)
        }
        fn roster_summary(
            &self,
            agents: &[AgentId],
        ) -> Result<Vec<RosterSummaryPortRow>, PortRefusal> {
            NoLibrary.roster_summary(agents)
        }
        fn launch_blocks(&self, agent: AgentId) -> Result<Vec<ProblemRow>, PortRefusal> {
            NoLibrary.launch_blocks(agent)
        }
        fn attach_preset(
            &self,
            agent: AgentId,
            presets: &[String],
            after: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<AgentAttachPortAnswer, PortRefusal> {
            NoLibrary.attach_preset(agent, presets, after, root_generation)
        }
        fn detach_preset(
            &self,
            agent: AgentId,
            presets: &[String],
            yes: bool,
            root_generation: Option<u64>,
        ) -> Result<AgentPresetsPortView, PortRefusal> {
            NoLibrary.detach_preset(agent, presets, yes, root_generation)
        }
        fn reorder_presets(
            &self,
            agent: AgentId,
            order: &[String],
            base_rev: &str,
            root_generation: Option<u64>,
        ) -> Result<AgentPresetsPortView, PortRefusal> {
            NoLibrary.reorder_presets(agent, order, base_rev, root_generation)
        }
        fn judge_new_presets(
            &self,
            profile: &AgentProfile,
            presets: &[String],
            root_generation: Option<u64>,
        ) -> Result<NewAgentPresets, PortRefusal> {
            NoLibrary.judge_new_presets(profile, presets, root_generation)
        }
        #[allow(clippy::too_many_arguments)]
        fn move_items(
            &self,
            paths: &[String],
            to_folder: &str,
            on_conflict: Option<LibraryOnConflict>,
            yes: bool,
            detach_refs: bool,
            plan_digest: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<MovePortAnswer, PortRefusal> {
            NoLibrary.move_items(
                paths,
                to_folder,
                on_conflict,
                yes,
                detach_refs,
                plan_digest,
                root_generation,
            )
        }
        fn rename(
            &self,
            path: &str,
            name: &str,
            yes: bool,
            detach_refs: bool,
            plan_digest: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<MovePortAnswer, PortRefusal> {
            NoLibrary.rename(path, name, yes, detach_refs, plan_digest, root_generation)
        }
        fn copy_items(
            &self,
            paths: &[String],
            to_folder: &str,
            on_conflict: Option<LibraryOnConflict>,
            root_generation: Option<u64>,
        ) -> Result<LibraryCopyOk, PortRefusal> {
            NoLibrary.copy_items(paths, to_folder, on_conflict, root_generation)
        }
        fn delete(
            &self,
            paths: &[String],
            yes: bool,
            detach_refs: bool,
            plan_digest: Option<&str>,
            root_generation: Option<u64>,
        ) -> Result<DeletePortAnswer, PortRefusal> {
            NoLibrary.delete(paths, yes, detach_refs, plan_digest, root_generation)
        }
        fn plan_delete(
            &self,
            paths: &[String],
            root_generation: Option<u64>,
        ) -> Result<LibraryDeletePlanOk, PortRefusal> {
            NoLibrary.plan_delete(paths, root_generation)
        }
        fn list_trash(&self) -> Result<LibraryListTrashOk, PortRefusal> {
            NoLibrary.list_trash()
        }
        fn restore(
            &self,
            rows: &[TrashAddressRow],
            keep_both: bool,
            root_generation: Option<u64>,
        ) -> Result<LibraryRestoreOk, PortRefusal> {
            NoLibrary.restore(rows, keep_both, root_generation)
        }
        fn restore_default(
            &self,
            path: &str,
            root_generation: Option<u64>,
        ) -> Result<LibraryRestoreDefaultOk, PortRefusal> {
            NoLibrary.restore_default(path, root_generation)
        }
        fn restore_deleted_defaults(
            &self,
            root_generation: Option<u64>,
        ) -> Result<LibraryRestoreDeletedDefaultsOk, PortRefusal> {
            NoLibrary.restore_deleted_defaults(root_generation)
        }
        fn empty_trash(
            &self,
            bundles: &[ListedBundleArg],
            rows: &[TrashAddressRow],
        ) -> Result<LibraryEmptyTrashOk, PortRefusal> {
            self.emptied
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            NoLibrary.empty_trash(bundles, rows)
        }
    }

    /// A daemon table over a [`CountingLibrary`], in its slot.
    fn counting_slot() -> (Arc<CommandTableSlot>, Arc<CountingLibrary>) {
        let library = Arc::new(CountingLibrary::default());
        let slot = Arc::new(CommandTableSlot::new());
        slot.set(Arc::new(make_daemon_table(
            manager(),
            Arc::new(RosterBroadcastSlot::new()),
            Arc::new(NoInputLeases),
            Arc::new(NoUsageLimits),
            Arc::clone(&library) as Arc<dyn LibraryCommandHost>,
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
            Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                "no runtime store in this assembly",
            )),
        )));
        (slot, library)
    }

    /// With no calling connection a shell-only name is refused `UNSUPPORTED` `shell-only` with the screen sentence,
    /// before the argument check (an unknown field does not change the answer), and the host is never called — on the
    /// unit entrance, on `/control/call` (`catalog::handle_call`) and on `/control/agent` (which cannot even name it);
    /// with a connection (socket stage 1) the same call reaches the host once.
    // ADR-0419
    #[test]
    fn a_shell_only_command_never_reaches_the_host_without_a_connection_and_does_with_one() {
        let (slot, library) = counting_slot();
        let table = slot.get().expect("table").clone();
        for args in [json!({ "rows": [] }), json!({ "nope": 1 })] {
            let err = call_daemon_command(
                &table,
                "library.emptyTrash",
                &mut args.clone(),
                "cli",
                agent(),
            )
            .expect("a name of this table")
            .expect_err("refused");
            assert_eq!(err.code(), ErrorCode::Unsupported, "{args}");
            assert_eq!(err.retry(), engram_dashboard_command::RetryMode::Never);
            assert_eq!(
                err.args(),
                Some(&serde_json::Map::from_iter([
                    ("code".to_owned(), json!("shell-only")),
                    ("args".to_owned(), json!({})),
                ])),
                "{args}"
            );
            assert!(
                err.message()
                    .contains("done by the user in the library screen"),
                "{}",
                err.message()
            );
        }
        assert_eq!(library.emptied(), 0, "the unit entrance called the host");

        let socket = DaemonLocalCommands::new(Arc::clone(&slot));
        let request: super::super::catalog::CallRequest =
            serde_json::from_value(json!({ "name": "library.emptyTrash", "args": { "rows": [] } }))
                .expect("a call body");
        let outcome = super::super::catalog::handle_call(
            &socket,
            &crate::command_roster::CommandRoster::new(),
            request,
            AGENT,
        );
        assert!(
            matches!(
                &outcome,
                super::super::catalog::CallOutcome::Answered(
                    super::super::ingress::ControlQueryResult::Error { code, .. }
                ) if *code == "UNSUPPORTED"
            ),
            "{outcome:?}"
        );
        let request: super::super::agent::AgentRequest =
            serde_json::from_value(json!({ "verb": "library.emptyTrash", "rows": [] }))
                .expect("a verb body");
        let answer = super::super::agent::handle_agent(&table, request, AGENT);
        assert!(
            matches!(
                &answer,
                super::super::ingress::ControlQueryResult::Error { code, .. } if *code == "UNKNOWN_COMMAND"
            ),
            "{answer:?}"
        );
        assert_eq!(library.emptied(), 0, "a control route called the host");

        socket
            .run(
                "library.emptyTrash",
                &mut json!({ "rows": [] }),
                "bus",
                Caller::Shell(2),
            )
            .expect("a name of this table")
            .expect_err("NoLibrary answers no library");
        assert_eq!(library.emptied(), 1, "the socket reaches the host");
    }

    /// The other door that holds a connection number for a connectionless caller — `CommandBus::invoke`, whose fake
    /// caller would make `caller` `Some` — refuses the daemon's own names before stage 1, so it never runs a shell-only
    /// command. If it ever runs them, the gate must stay shut there.
    // ADR-0419
    #[tokio::test]
    async fn the_relay_door_never_runs_a_shell_only_command() {
        let (bus, _sweeper) = crate::command_delivery::CommandBus::new(
            crate::command_roster::CommandRoster::new(),
            crate::command_delivery::CommandDeliveries::new(),
            Arc::new(DaemonLocalCommands::new(table_slot())),
        );
        for name in SHELL_ONLY {
            let reply = bus
                .invoke(
                    engram_dashboard_command::RequestId::new(),
                    name.to_string(),
                    json!({ "rows": [] }),
                    AGENT,
                )
                .await;
            let err = reply.outcome.expect_err("refused");
            assert_eq!(err.code(), ErrorCode::Internal, "{name}");
            assert!(
                err.message().contains("nothing was run"),
                "{name}: {}",
                err.message()
            );
        }
    }
}
