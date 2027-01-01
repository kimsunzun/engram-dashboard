use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::terminal::{TerminalManager, TerminalState};
use engram_dashboard_agent::types::AgentStatus as CoreStatus;
use engram_dashboard_protocol::RequestId;

use super::replies::{reply, send_error};
use super::{ConnectionCore, DispatchFlow, OutboundSink};
use crate::phone::admission::AdmissionBook;

/// The daemon's one `StopDaemon` latch: `AgentConnections` owns it and hands a clone to every core it builds. Set by the first
/// `StopDaemon` that passes the force policy; every `StopDaemon` after that, on any connection, only joins.
// ADR-0350 decision 4
#[derive(Default)]
pub struct StopLatch {
    stopping: AtomicBool,
    phones: AdmissionBook,
    #[cfg(test)]
    pub(crate) shutdowns_spawned: std::sync::atomic::AtomicUsize,
}

impl StopLatch {
    pub(crate) fn new(phones: AdmissionBook) -> Self {
        Self {
            phones,
            ..Self::default()
        }
    }

    fn is_set(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Sets the latch; `true` = this call did, so its caller shuts the daemon down. ★Phones are cut in this step★: ending the agents takes
    /// seconds, and the network layer hears of the stop only after it — a phone could start another agent meanwhile. The PC app's connections
    /// are not touched.
    // ADR-0552
    fn set(&self) -> bool {
        let first = !self.stopping.swap(true, Ordering::SeqCst);
        if first {
            self.phones.close();
        }
        first
    }
}

/// The end of every program this daemon runs — ★both managers, at every place where the daemon stops★, or the ends of the one left out look like
///   the user's. ★That does not replace [`TerminalManager::begin_stop`] where the stop is decided★: this runs later, in its own time.
// ADR-0603
pub(crate) async fn end_all_programs(manager: Arc<AgentManager>, terminals: Arc<TerminalManager>) {
    let agents = tokio::task::spawn_blocking(move || manager.shutdown_all());
    let terminals = tokio::task::spawn_blocking(move || terminals.shutdown_all());
    for (what, ended) in [("agents", agents.await), ("terminals", terminals.await)] {
        if let Err(e) = ended {
            tracing::warn!(what, "shutdown_all join failed: {e}");
        }
    }
}

impl ConnectionCore {
    pub(super) fn handle_stop_daemon(
        &self,
        force: bool,
        kill_agents: bool,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        // ADR-0350 decision 4: while a stop runs, any `StopDaemon` (any connection, any `force`) only joins — checked before the
        //   force policy, so a joiner is not refused for the agents the running stop is ending.
        if self.stop.is_set() {
            reply(sink, request_id, Ok(()));
            return DispatchFlow::Close;
        }

        // ── M4: force policy ──────────────────────────────────────────────────
        // A refusal leaves the latch unset. A force=false refusal prevents accidentally killing every live PTY session. Only what truly runs counts (not Exited/Killed/Failed/Exiting).
        let agents = self.manager.list_agents();
        let agents = agents
            .iter()
            .filter(|a| matches!(a.status, CoreStatus::Running));
        let terminals = self.owners.terminals.list().terminals;
        let terminals = terminals
            .iter()
            .filter(|t| matches!(t.state, TerminalState::Running { .. }));
        let active_count = agents.count() + terminals.count();
        if !force && active_count > 0 {
            send_error(
                sink,
                Some(request_id),
                format!(
                    "active agents or terminals present ({active_count}); use force=true to stop the daemon"
                ),
            );
            return DispatchFlow::Continue;
        }

        // `kill_agents` is ignored in v1 (always kill): every child sits in a KILL_ON_JOB_CLOSE Job this daemon holds and dies with it, so detach is
        // impossible in the current Job model. The flag stays in protocol for a future detach.
        let _ = kill_agents;
        // The shutdown runs in its own task: the network layer (`link::server`) aborts this connection's dispatch task when the client closes,
        // and an awaited `shutdown_all` would never reach `shutdown_tx` — the daemon survived with its agents killed (TRD S21 trd-3-2-u5 §3-4).
        // Two requests that both passed the force policy race here; the loser joins. `run()`'s `select!` watches `shutdown_tx`.
        if self.stop.set() {
            // ADR-0603: before the `Ack` and before anything is waited for.
            self.owners.terminals.begin_stop();
            #[cfg(test)]
            self.stop.shutdowns_spawned.fetch_add(1, Ordering::SeqCst);
            let programs = end_all_programs(self.manager.clone(), self.owners.terminals.clone());
            let shutdown_tx = self.shutdown_tx.clone();
            tokio::spawn(async move {
                programs.await;
                let _ = shutdown_tx.send(true);
            });
        }

        // `Close` flushes queued frames before closing (`link::server` → `close_after_flush`), so this Ack goes out first — still best
        // effort: bounded by the 2 s flush and refused if the outbound queue is full.
        reply(sink, request_id, Ok(()));
        DispatchFlow::Close
    }
}
