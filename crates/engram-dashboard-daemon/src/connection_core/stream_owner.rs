use std::sync::Arc;

use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::session::Session;
use engram_dashboard_agent::terminal::{TerminalId, TerminalManager};
use engram_dashboard_agent::types::{
    AgentId, InputOrigin, OutputChunk, OutputSink, PtyError, SinkId, SubscribeReply,
};

/// Finds whose output, input and size an id is — ★the only place that decides between an agent and a plain terminal★, asked by `Subscribe` ·
///   `Unsubscribe` · `GetSnapshot` · `Resize` · `WriteStdin`. The ids are random and of one kind, so nothing but the two managers can tell.
// ADR-0603
#[derive(Clone)]
pub(super) struct StreamOwners {
    pub(super) manager: Arc<AgentManager>,
    pub(super) terminals: Arc<TerminalManager>,
}

/// Each call goes through its owner's own way: an agent keeps its latch, its turn count and its refusals.
pub(super) enum StreamOwner<'a> {
    /// Also for an id nobody knows: the refusal is then the agents'.
    Agent(&'a AgentManager, AgentId),
    Terminal(&'a TerminalManager, TerminalId),
}

impl StreamOwners {
    pub(super) fn of(&self, id: AgentId) -> StreamOwner<'_> {
        let terminal = TerminalId(id);
        if self.terminals.holds(terminal) {
            StreamOwner::Terminal(&self.terminals, terminal)
        } else {
            StreamOwner::Agent(&self.manager, id)
        }
    }
}

impl StreamOwner<'_> {
    /// Contract = [`AgentManager::subscribe_from`]: `on_ready` is not called when there is nothing to subscribe to.
    pub(super) fn subscribe_from(
        &self,
        sink: Arc<dyn OutputSink>,
        after_seq: Option<u64>,
        requested_epoch: Option<u32>,
        on_ready: impl FnOnce(&SubscribeReply),
    ) -> Result<SubscribeReply, PtyError> {
        match self {
            Self::Agent(manager, id) => {
                manager.subscribe_from(*id, sink, after_seq, requested_epoch, on_ready)
            }
            Self::Terminal(terminals, id) => Ok(run_of(terminals, *id)?.subscribe_from(
                sink,
                after_seq,
                requested_epoch,
                false,
                on_ready,
            )),
        }
    }

    pub(super) fn unsubscribe(&self, sink_id: SinkId) -> Result<(), PtyError> {
        match self {
            Self::Agent(manager, id) => manager.unsubscribe(*id, sink_id),
            Self::Terminal(terminals, id) => {
                run_of(terminals, *id)?.unsubscribe(sink_id);
                Ok(())
            }
        }
    }

    pub(super) fn snapshot(&self) -> Result<Vec<OutputChunk>, PtyError> {
        match self {
            Self::Agent(manager, id) => manager.get_snapshot(*id),
            Self::Terminal(terminals, id) => Ok(run_of(terminals, *id)?.snapshot()),
        }
    }

    /// What a person typed at a viewer.
    // ADR-0231
    pub(super) fn write_stdin(&self, data: &[u8]) -> Result<(), PtyError> {
        match self {
            Self::Agent(manager, id) => manager.write_stdin(*id, data, InputOrigin::User),
            Self::Terminal(terminals, id) => run_of(terminals, *id)?.write_raw(data),
        }
    }

    /// `true` = the size changed. Can block — only off the async workers (`ConnectionCore::resize_off_the_worker`).
    pub(super) fn resize(&self, cols: u16, rows: u16) -> Result<bool, PtyError> {
        match self {
            Self::Agent(manager, id) => manager.resize(*id, cols, rows),
            Self::Terminal(terminals, id) => terminals.resize(*id, cols, rows),
        }
    }
}

fn run_of(terminals: &TerminalManager, id: TerminalId) -> Result<Arc<Session>, PtyError> {
    terminals
        .get(id)
        .ok_or_else(|| PtyError::Unsupported(format!("terminal {id} is not running")))
}
