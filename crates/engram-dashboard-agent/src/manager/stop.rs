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
                if session.epoch() != asked {
                    return Ok(StopOutcome::Replaced {
                        epoch: session.epoch(),
                    });
                }
                session
            }
        };
        if condition.unless_working && self.is_working(&session) {
            return Ok(StopOutcome::Working {
                epoch: session.epoch(),
            });
        }
        self.kill_session(&session);
        Ok(StopOutcome::Stopped)
    }

    /// Whether a stop of this incarnation loses work: its turn runs, or its link knows of work — an accepted input that no error stopped, or
    ///   a terminal's program that says it works ([`crate::transport::AgentTransport::holds_work`]). One that has ended, or a terminal that
    ///   says nothing (a plain shell), does not work.
    /// ★The link is read before the turn table★, each lock released before the next: it folds a handshake's hold before it leaves the handshake, so
    ///   the other way round that hold is taken for a turn, and an input handed over between two reads can be seen by neither.
    /// ★Not from the waiting list or the table's error mark★: those are mail's facts and miss work the link has (`holds_work`).
    // ADR-0006
    // ADR-0576
    // ADR-0579
    pub(super) fn is_working(&self, session: &AgentSession) -> bool {
        let held = session.holds_work();
        let handshake = session.in_handshake();
        let Some(turn) = self.turns.get(session.id(), session.epoch()) else {
            return false;
        };
        held || (turn.in_turn && !handshake)
    }
}
