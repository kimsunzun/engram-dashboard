use std::sync::Arc;

use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::runtime::snapshot::RuntimeSnapshot as CoreRuntimeSnapshot;
use engram_dashboard_agent::terminal::{TerminalList, TerminalSink};
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_protocol::AgentEvent;

use super::agent_list_event;
use super::wire::{core_profiles_to_wire, runtime_snapshot_to_wire, terminal_list_event};
use crate::conn_port::FrameFanout;

/// `None` = serialization failed (already logged here).
pub(crate) fn event_json(ev: &AgentEvent) -> Option<String> {
    match serde_json::to_string(ev) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::error!("AgentEvent serialization failed: {e}");
            None
        }
    }
}

/// One event to every connection; one that cannot be serialized is logged by [`event_json`] and not sent.
pub(crate) fn broadcast_event(fanout: &dyn FrameFanout, ev: &AgentEvent) {
    if let Some(text) = event_json(ev) {
        fanout.broadcast_text(text);
    }
}

/// The fanout port requires a non-blocking implementation, so it is safe to call from any context (pump/cleanup).
pub(crate) fn broadcast_lease_changed(fanout: &dyn FrameFanout, agent_id: AgentId, held: bool) {
    broadcast_event(fanout, &AgentEvent::InputLeaseChanged { agent_id, held });
}

/// The real adapter of the roster notification port the `control/agent` route calls (ADR-0132).
///
/// It lives here because which event goes in which wire shape is knowledge this module owns; `control/` knows only "the roster changed"
/// (ADR-0236 dropped the ADR-0130 leaf property).
/// ★No mismatched pair★: the constructor binds only a fanout and a manager **from one assembly** — the production
///   construction points are `DaemonWiring::roster_broadcast` (the rule in that struct's comment) and the WS
///   `SpawnByCwd` arm, which builds one from the core's own `fanout` + `manager` (the same assembly).
/// One notification = `ProfileListUpdated` then `AgentListUpdated`: the port does not know which verb called, and the agent list must
/// always go so a bus · CLI `agent.rename` of a live agent reaches the shell's tab auto name (TRD S26-window-chrome §4-3).
pub struct RosterFanout {
    fanout: Arc<dyn FrameFanout>,
    manager: Arc<AgentManager>,
}

impl RosterFanout {
    pub fn new(fanout: Arc<dyn FrameFanout>, manager: Arc<AgentManager>) -> Self {
        Self { fanout, manager }
    }
}

impl crate::control::agent::RosterBroadcast for RosterFanout {
    fn roster_changed(&self) {
        broadcast_profile_list(self.fanout.as_ref(), &self.manager);
        broadcast_agent_list(self.fanout.as_ref(), &self.manager);
    }
}

/// The agent crate's roster port — the same two frames as [`crate::control::agent::RosterBroadcast`].
// ADR-0348
// Named by path, not imported — two `roster_changed` methods in scope would make a plain `.roster_changed()` ambiguous.
impl engram_dashboard_agent::commands::RosterChanged for RosterFanout {
    fn roster_changed(&self) {
        crate::control::agent::RosterBroadcast::roster_changed(self);
    }
}

/// The library's changed port over the all-connection fanout (ADR-0426): each call sends one bare
/// [`AgentEvent::LibraryChanged`] to every connection, as [`RosterFanout`] sends the roster — not to subscribed connections
/// only, as the usage sheet goes. The fanout never blocks (`FrameFanout` duty 1), which the port's contract needs: it is
/// called on the library writer's thread.
pub fn library_changed_port(fanout: Arc<dyn FrameFanout>) -> Box<dyn Fn() + Send + Sync> {
    Box::new(move || broadcast_event(fanout.as_ref(), &AgentEvent::LibraryChanged {}))
}

/// The harness registry's change listener over the all-connection fanout (ADR-0441): each change sends one
/// [`AgentEvent::HarnessesChanged`] with the registry's revision to every connection. Called on the thread that changed the
/// state (the module loader, a plugin thread) — the fanout never blocks.
pub fn harnesses_changed_port(
    fanout: Arc<dyn FrameFanout>,
) -> impl Fn(u64) + Send + Sync + 'static {
    move |revision| broadcast_event(fanout.as_ref(), &AgentEvent::HarnessesChanged { revision })
}

/// The runtime store's listener over the all-connection fanout (ADR-0469): each push sends one
/// [`AgentEvent::RuntimeChanged`] with the snapshot to every connection. Called on the store's `runtime-notify` thread — the
/// fanout never blocks.
pub fn runtime_changed_port(
    fanout: Arc<dyn FrameFanout>,
) -> impl Fn(&CoreRuntimeSnapshot) + Send + Sync + 'static {
    move |snapshot| {
        broadcast_event(
            fanout.as_ref(),
            &AgentEvent::RuntimeChanged {
                snapshot: runtime_snapshot_to_wire(snapshot),
            },
        );
    }
}

/// Tells every connection the terminal list whenever it changed. ★A sink of its own★: a terminal's end is no news for mail, the usage book or the
///   other PCs, which the agents' status chain feeds. Called under the terminal manager's lock — the fanout never blocks.
// ADR-0603
pub struct TerminalListFanout(pub Arc<dyn FrameFanout>);

impl TerminalSink for TerminalListFanout {
    fn list_changed(&self, list: &TerminalList) {
        broadcast_event(self.0.as_ref(), &terminal_list_event(list));
    }
}

pub(super) fn broadcast_profile_list(fanout: &dyn FrameFanout, manager: &Arc<AgentManager>) {
    let ev = AgentEvent::ProfileListUpdated {
        profiles: core_profiles_to_wire(manager.agent_snapshots()),
    };
    broadcast_event(fanout, &ev);
}

pub(super) fn broadcast_agent_list(fanout: &dyn FrameFanout, manager: &Arc<AgentManager>) {
    broadcast_event(fanout, &agent_list_event(manager));
}
