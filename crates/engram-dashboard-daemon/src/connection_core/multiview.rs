use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::AgentId;

use crate::conn_port::ConnId;

// ── multi-viewer negotiation state (MultiViewState) ───────────────────────────────────────────────
//
// Several connections may attach to one agent at once. Two policies live on the daemon side (the core receives only the final size
// and whether to pass): resize negotiation (tmux smallest: the PTY fits the min cols/rows of all the agent's viewports) and the
// input lease (Zellij explicit lease: one connection holds one agent's input authority).
//
// Concurrency: Arc<Mutex>. ★No manager.resize/await call while holding the lock★ — compute, release, then call the manager (core §10 lock order).

#[derive(Clone, Default)]
pub struct MultiViewState {
    inner: Arc<Mutex<MultiViewInner>>,
}

#[derive(Default)]
struct MultiViewInner {
    viewports: HashMap<AgentId, HashMap<String, (u16, u16)>>,
    leases: HashMap<AgentId, ConnId>,
}

pub(super) enum LeasePass {
    Allow,
    Denied,
}

impl MultiViewState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `None` = no registered viewport (theoretically always `Some`, one was just inserted).
    pub(super) fn set_viewport(
        &self,
        agent_id: AgentId,
        viewport_id: String,
        cols: u16,
        rows: u16,
    ) -> Option<(u16, u16)> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        g.viewports
            .entry(agent_id)
            .or_default()
            .insert(viewport_id, (cols, rows));
        smallest(g.viewports.get(&agent_id))
    }

    /// Returns (agent_id, `Some(min)` = smallest of the remaining viewports / `None` = no viewport now).
    pub fn remove_conn_viewports(
        &self,
        owned: &[(AgentId, String)],
    ) -> Vec<(AgentId, Option<(u16, u16)>)> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        let mut affected: Vec<AgentId> = Vec::new();
        for (agent_id, viewport_id) in owned {
            if let Some(m) = g.viewports.get_mut(agent_id) {
                m.remove(viewport_id);
                if m.is_empty() {
                    g.viewports.remove(agent_id);
                }
                if !affected.contains(agent_id) {
                    affected.push(*agent_id);
                }
            }
        }
        affected
            .into_iter()
            .map(|a| (a, smallest(g.viewports.get(&a))))
            .collect()
    }

    /// Ok(true)=newly acquired (state change), Ok(false)=this conn already holds (idempotent), Err=another conn holds.
    pub(super) fn acquire(&self, agent_id: AgentId, conn_id: ConnId) -> Result<bool, ()> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            None => {
                g.leases.insert(agent_id, conn_id);
                Ok(true)
            }
            Some(&holder) if holder == conn_id => Ok(false),
            Some(_) => Err(()),
        }
    }

    /// Ok(true)=released (state change), Ok(false)=it was empty to begin with, Err=another conn holds
    /// (only the holder can release).
    pub(super) fn release(&self, agent_id: AgentId, conn_id: ConnId) -> Result<bool, ()> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            Some(&holder) if holder == conn_id => {
                g.leases.remove(&agent_id);
                Ok(true)
            }
            None => Ok(false),
            Some(_) => Err(()),
        }
    }

    pub(super) fn check_input(&self, agent_id: AgentId, conn_id: ConnId) -> LeasePass {
        self.lease_pass(agent_id, Some(conn_id))
    }

    /// The only place of the input lease decision — WS (`check_input`) and the bus·CLI (`InputLease`) both come here.
    /// `caller == None` is a caller with no connection, so it cannot be the holder (refused if anyone holds it).
    // ADR-0231
    fn lease_pass(&self, agent_id: AgentId, caller: Option<ConnId>) -> LeasePass {
        let g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            None => LeasePass::Allow,
            Some(&holder) if Some(holder) == caller => LeasePass::Allow,
            Some(_) => LeasePass::Denied,
        }
    }

    /// Prevents a zombie lock. The returned agents now have an empty lease and are the targets for broadcasting InputLeaseChanged{held:false}.
    pub fn release_all_for_conn(&self, conn_id: ConnId) -> Vec<AgentId> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        let freed: Vec<AgentId> = g
            .leases
            .iter()
            .filter(|(_, &h)| h == conn_id)
            .map(|(a, _)| *a)
            .collect();
        for a in &freed {
            g.leases.remove(a);
        }
        freed
    }
}

// ADR-0231: the lease port of the command table's common entrance — decision is the same `lease_pass` as WS.
impl crate::control::commands::InputLease for MultiViewState {
    fn permits(&self, agent_id: AgentId, caller: Option<ConnId>) -> bool {
        matches!(self.lease_pass(agent_id, caller), LeasePass::Allow)
    }
}

fn smallest(views: Option<&HashMap<String, (u16, u16)>>) -> Option<(u16, u16)> {
    let m = views?;
    let mut it = m.values();
    let &(mut c, mut r) = it.next()?;
    for &(vc, vr) in it {
        c = c.min(vc);
        r = r.min(vr);
    }
    Some((c, r))
}
