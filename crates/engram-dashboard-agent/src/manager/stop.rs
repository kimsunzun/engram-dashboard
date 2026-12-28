//! A stop with conditions: the check whether an agent works, the incarnation the caller means, and the kill, in one call — so nothing the
//!   caller read earlier decides over an agent that has changed since.
// ADR-0576

use super::AgentManager;
use crate::session::AgentSession;
use crate::types::{AgentId, PtyError};

#[cfg(test)]
mod tests;

/// What [`AgentManager::stop_agent`] asks before it stops. The default asks nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StopCondition {
    /// Leave an agent that works alone.
    pub unless_working: bool,
    /// Stop this incarnation only (compared as equal or not, [`crate::turn`]).
    pub epoch: Option<u32>,
}

/// `epoch` = the incarnation that was left running, a pending launch's included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    /// Stopped — or, for a request with an epoch, that incarnation had already ended.
    Stopped,
    /// It works, and the caller asked to leave it alone then.
    Working { epoch: u32 },
    /// Another incarnation than the one asked for stands for the agent.
    Replaced { epoch: u32 },
}

impl AgentManager {
    /// Stops `agent_id` unless `condition` says otherwise; what is left alone is not touched. How the stop itself goes: [`Self::kill_agent`].
    /// ★The pending table is read before the sessions★ (ADR-0475), with an epoch too: without one a waiting launch is removed here and an opening
    ///   one is marked cancelled for its opener; with one a pending launch is another incarnation. So the request finds the entry or the
    ///   session, never neither. A pending launch never counts as working.
    /// `Err(NotFound)` = nothing to stop, only without an epoch.
    // ADR-0576
    pub fn stop_agent(
        &self,
        agent_id: AgentId,
        condition: StopCondition,
    ) -> Result<StopOutcome, PtyError> {
        let session = match condition.epoch {
            None => {
                if self.stop_pending(agent_id) {
                    return Ok(StopOutcome::Stopped);
                }
                self.get_session(agent_id)?
            }
            Some(asked) => {
                if let Some(epoch) = self.pending_epoch(agent_id) {
                    return Ok(StopOutcome::Replaced { epoch });
                }
                let session = match self.get_session(agent_id) {
                    Err(PtyError::NotFound(_)) => return Ok(StopOutcome::Stopped),
                    found => found?,
                };
                if session.epoch != asked {
                    return Ok(StopOutcome::Replaced {
                        epoch: session.epoch,
                    });
                }
                session
            }
        };
        if condition.unless_working && self.is_working(&session) {
            return Ok(StopOutcome::Working {
                epoch: session.epoch,
            });
        }
        self.kill_session(&session);
        Ok(StopOutcome::Stopped)
    }

    /// Whether a stop of this incarnation loses work: its turn runs, or an input waits to be sent and the queue is not stopped by an error.
    ///   One that has ended or gives no turn signal (a terminal) does not work.
    /// ★The reads stand in this order — waiting inputs, link, turn table — each lock released before the next★: a link puts an agent in a turn
    ///   before it takes the input off the list, and folds the handshake's hold before it leaves the handshake. Reversed, an input handed
    ///   over between two reads is seen by neither, or that hold is taken for a turn.
    // ADR-0006
    // ADR-0576
    pub(super) fn is_working(&self, session: &AgentSession) -> bool {
        let waiting = !session.queued_inputs().lock().is_empty();
        let handshake = session.in_handshake();
        let Some(turn) = self.turns.get(session.id, session.epoch) else {
            return false;
        };
        (waiting && !turn.last_end_failed) || (turn.in_turn && !handshake)
    }
}
