//! Whether an activation came up — read once per launch and only reported here: recording it and ending a failed session are the
//!   caller's (`activation.rs`).

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::AgentManager;
use crate::backend::{self, AgentHarness, CallCtx};
use crate::failure::AgentFailureKind;
use crate::launch::Notice;
use crate::session::AgentSession;
use crate::transport::{LinkResolution, LinkSink};
use crate::types::{AgentId, AgentStatus, TerminationIntent};

#[cfg(test)]
mod tests;

/// Within this time after a resume spawn, an abnormal exit (code≠0/Failed/Killed) **or a diagnostic stream saying it failed** decides a
/// resume failure (H-1.7 "early exit window"); a successful resume is a TUI and stays up.
///
/// ★Do not enlarge it to wait for death★ (measured: claude emits the diagnostic at +2.2s, exits at +6.4s): activation **blocks** for this
/// window, so every healthy resume would slow down. The decision ground is 「death or evidence」 instead (`EarlyVerdict`).
// ADR-0172
pub(crate) const EARLY_EXIT_WINDOW: Duration = Duration::from_secs(3);

/// A liveness backstop used only when the link **never produces the connection outcome**.
///
/// ★Not a decision window — the decision is the connection itself★: resume success is 「the agent signaled it is ready to take input」
/// (ACP: handshake completion) and a refusal is answered at once, so [`AgentManager::early_activation_verdict`] returns the
/// moment the outcome exists. Do not bring back the old 15-second connection decision window.
/// ★The one reason this value remains★: the link's handshake budget (`acp/`) bounds waiting for **responses**, not
/// **writes** — a peer that does not read our stdin hangs `write_all` and leaves the link in `Connecting`, so `activate_profile` would block
/// **forever** (one daemon dispatch worker). So this is 「giving up」, not 「deciding」: reaching it is a failure and **triggers the
/// teardown** [`AgentManager::tear_down_failed_activation`] (that kill also releases the hung write).
/// ★It must be larger than the link's handshake cap★ — else a reasonless give-up covers a refusal with a reason (measured by the test rig);
/// so it is that cap plus 3 s.
pub(crate) const LINK_RESOLUTION_BACKSTOP: Duration =
    crate::acp::ACP_HANDSHAKE_BUDGET.saturating_add(Duration::from_secs(3));

/// Hard cap on the output tail the failure classification looks into (`OutputCore::terminal_tail` keeps it exactly); the exit text is in the last few lines. Classification input only — not
/// shown on screen or logs.
// ADR-0172
const FAILURE_TAIL_BYTES: usize = 4096;

/// The early decision outcome of a resume attempt — split by 「what evidence stood」, not 「did it die」.
///
/// ★Why `Diagnosed` exists (measured — do not revert)★: real claude, for `--resume <empty sid>`, **emits the diagnostic at +2.2s and dies
/// at +6.4s**; waiting only for death passes the early-exit window (3s) and **decides the failure a success, clearing even the earlier
/// record**. With the evidence in hand it does not wait for the corpse. Enlarging the window is not the answer (activation **blocks** for it).
// ADR-0172
#[derive(Debug)]
pub(super) enum EarlyVerdict {
    /// It entered a terminal state within the window. `evidence` = the console tail + diagnostic text captured at that moment (best-effort,
    /// an empty value is normal).
    Terminal {
        status: AgentStatus,
        evidence: String,
    },
    /// **Still alive**, but the diagnostic stream already said a known failure — settled without waiting for death.
    Diagnosed(AgentFailureKind),
    /// It passed the window and no evidence stood = activation holds. ★**Weak** success evidence★ — only 「did not die within N seconds」;
    /// links without a connection axis (shell · terminal mode) have only this.
    Alive,
    /// The agent **signaled it is ready to take input** = activation holds. Split from `Alive` because ① this is a positive signal (the
    /// link's handshake completed) with nothing to wait for, and ② this optimistic success **does not clear** the last-failure record (the clearing
    /// rule is in `AgentManager::resume_no_fallback`). `notices` = the link's run notices ([`LinkResolution::Ready`]).
    // ADR-0420
    Ready { notices: Vec<Notice> },
    /// The link **could not set up the connection** — the process may be alive. Split from `Terminal` (died): same failure disposition but a
    /// different reason sentence and classification input, and **no corpse** — console and diagnostic tails are empty, the only evidence is `reason`.
    LinkFailed { reason: String },
}

/// One connection outcome the link delivered — ★carries **together** which incarnation it belongs to★: sent separately, the outcome of a
/// collected incarnation would be applied to the successor just launched (that cleanup **kills a live session**). Consumers compare the
/// marker **only for match/mismatch** — "newer" is never derived from ordering (ADR-0163/0164).
#[derive(Debug, Clone)]
pub(super) struct LinkVerdict {
    pub(super) epoch: u32,
    pub(super) resolution: LinkResolution,
}

/// Builds the delivery port handed to the link — the incarnation marker is stamped **here** and passed into the channel. ★The link does not
/// know the incarnation★ (as [`super::session_handle::session_id_sink`]; ADR-0004 keeps that out of the backend). ★Swallowing a send failure is intended★ — the
/// receiver already left (decision finished, or a Fresh spawn nobody waits on).
pub(super) fn link_verdict_sink(tx: Sender<LinkVerdict>, incarnation: u32) -> LinkSink {
    Arc::new(move |resolution: LinkResolution| {
        let _ = tx.send(LinkVerdict {
            epoch: incarnation,
            resolution,
        });
    })
}

impl AgentManager {
    /// After spawn, decides the resume outcome within the window — **death or evidence** (`EarlyVerdict`).
    ///
    /// ★Evidence is not looked at before death (loop order — load-bearing)★: each poll checks state first, then diagnostics; reversed, a **user exit** inside the window
    /// would be caught as `Diagnosed`, bypassing "what the user interrupted is not a failure" (`resume_no_fallback`).
    /// ★Only the stderr stream settles by diagnostics — not the console ring★: on resume the ring receives **the redrawn conversation body**, so a conversation that once
    /// mentioned that text would **stamp a successful activation as failure** (this repository's sessions do). stderr is claude's own diagnostic channel; the console tail
    /// is evidence only **after death**.
    /// ★Take the session Arc **once outside the loop** (do not revert)★: `finish` wakes the reaper right after the terminal state and the reaper first removes the session
    /// from the roster, while the loop polls every 100ms — a per-iteration `get_session` misses the tail almost always and classification always falls to the contextual
    /// default. Holding the Arc keeps the same `OutputCore` readable after it leaves the roster.
    /// ★The first lookup failure is not "no session"★: the child may have died and been collected between `spawn_agent` returning and here; the tail is missed and the
    /// classification falls to the retryable contextual default (fail-open) — causes are not told apart.
    /// ★The two evidence kinds are exclusive, passed merged★: PTY sessions merge stderr into the console ring, pipe sessions keep it in the diagnostic buffer; both empty →
    /// contextual default. `harness` (the activation's) is received because what the text means is harness knowledge (ADR-0004).
    // ADR-0172
    pub(super) fn early_activation_verdict(
        &self,
        id: AgentId,
        harness: &dyn AgentHarness,
        // The activation's launch budget — the resume-failure classification answers within it.
        call: &CallCtx,
        window: Duration,
        // ★This branch is only for links without a connection axis, so it does not use the backstop★ — the argument keeps the two decisions' call shape the same; being unused is the contract.
        _link_backstop: Duration,
    ) -> EarlyVerdict {
        let session = match self.get_session(id) {
            Ok(s) => s,
            // Not in the roster = not on it yet or already collected → treated as exited.
            // ★This `AgentStatus::Failed` is **not published**★ — a local value never reaching `StatusSink`, used only in the reason string
            //   `format!("resume exited early ({status:?})")` and the `matches!(status, AgentStatus::Killed)` decision. What publishes `Failed`:
            //   [`crate::types::TerminalReason::Error`].
            Err(_) => {
                return EarlyVerdict::Terminal {
                    status: AgentStatus::Failed {
                        message: "session gone".into(),
                    },
                    evidence: String::new(),
                }
            }
        };
        // ★Only links **without** a connection axis come here★ (shell · terminal mode); the axis side waits for delivery in [`AgentManager::link_activation_verdict`]. **Byte for byte** as before
        //   round 2 (one window, outcome `Alive`).
        let deadline = Instant::now() + window;
        // One log line per activation, not one per 100 ms poll.
        let mut unanswered_logged = false;
        loop {
            let status = session.status();
            if matches!(
                status,
                AgentStatus::Exited { .. } | AgentStatus::Killed | AgentStatus::Failed { .. }
            ) {
                return EarlyVerdict::Terminal {
                    status,
                    evidence: Self::terminal_evidence(&session),
                };
            }
            match backend::live_resume_failure_kind(harness, &session.diagnostic_tail(), call) {
                Ok(Some(kind)) => return EarlyVerdict::Diagnosed(kind),
                Ok(None) => {}
                Err(why) => {
                    if !std::mem::replace(&mut unanswered_logged, true) {
                        tracing::warn!(
                            agent = %id,
                            "live resume_failure_kind unanswered; not settled: {}",
                            crate::launch::escape_controls(&why.to_string())
                        );
                    }
                }
            }
            if Instant::now() >= deadline {
                return EarlyVerdict::Alive;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Moves the user's cancellation into the decision — ★`Killed` is **set here**★. ★Not published★: a local value never reaching `StatusSink`, used only in the caller's
    /// reason string and the `matches!(status, AgentStatus::Killed)` decision (same as `early_activation_verdict`'s `"session gone"`).
    /// ★It means 「the user decided to interrupt」, not 「already dead」★ (`session.kill()` may still be running); the caller only uses it to 「not record a failure」.
    /// ★The reason of the intercepted delivery is **not carried here — nowhere to carry it**★: `spawn_fresh_settled` · `resume_no_fallback` record nothing and do not read
    /// `evidence` in the `Killed` branch, and the text already remains (the link logs it in its failure branch before `deliver_link`, not
    /// suppressed by the exit latch). ★Nor dump the tail to the log★: up to 4 KiB of possible conversation body
    /// per user turn-off, for nothing.
    fn cancelled_verdict(session: &AgentSession) -> EarlyVerdict {
        EarlyVerdict::Terminal {
            status: AgentStatus::Killed,
            evidence: Self::terminal_evidence(session),
        }
    }

    /// Terminal evidence — console tail + diagnostic (stderr) tail. The two streams fill exclusively depending on the link.
    fn terminal_evidence(session: &AgentSession) -> String {
        let tail = session.terminal_tail(FAILURE_TAIL_BYTES);
        let mut evidence = String::from_utf8_lossy(&tail).into_owned();
        let diagnostics = session.diagnostic_tail();
        if !diagnostics.is_empty() {
            evidence.push('\n');
            evidence.push_str(&diagnostics);
        }
        evidence
    }

    /// The activation decision of a link that sets up a connection — ★it does not **read** state but waits for the outcome to be **delivered**★.
    ///
    /// ★Why separate★: read-based and delivery-based decisions cannot share a loop — mixing revives 「the gap between reading and acting」 (the four defects this round
    /// closed) — and backends without the axis must not change by a line.
    /// It looks at four things — ★the first **before the other three**★: 1. **the user cancellation latch** (`kill_agent` sets it **before** bringing the link down;
    /// visible before delivery, channel loss and state — else cancellation masquerades as failure or success); 2. **the delivered outcome** (not withdrawn once sent;
    /// accepted only for this spawn's marker); 3. **the terminal state** (a latch, set once); 4. **the backstop** (liveness for paths where the link **cannot** produce an
    /// outcome — [`LINK_RESOLUTION_BACKSTOP`]).
    /// ★★The terminal **does not** beat delivery — only cancellation does★★: a delivered `Ready` means the peer **signaled** ready, and dying later is 「a separate event」
    /// (ADR-0201); the caller **re-takes the state** and returns it (`Ready` branch of `spawn_fresh_settled` · Resume branch of `activate_profile`). Cancellation is
    /// **a person deciding** the outcome.
    /// ★Accepts `epoch` **only on match**★ (why it never mismatches today and stays: `as_verdict`). ★Right before the backstop it **re-checks delivery**★ — on overlap delivery
    /// wins, else a connection that just held would be recorded as failure and die (defect ②).
    pub(super) fn link_activation_verdict(
        &self,
        id: AgentId,
        epoch: u32,
        link_rx: &Receiver<LinkVerdict>,
        backstop: Duration,
    ) -> EarlyVerdict {
        /// Moves one delivery into a decision — a differing marker is **dropped** (another incarnation's outcome).
        ///
        /// ★This guard **does not fire in production today — kept knowingly**★: the mailbox is made per spawn ([`AgentManager::spawn_agent_watching_link`]) with the marker baked
        /// into the port closure, so every message in this `rx` carries the awaited marker; what blocks mismatches is **channel freshness**, not this `if`. It stays because a
        /// shared channel (one supervisor over several spawns, a reused port) would make it the only wall. Do not claim it prevents a collected incarnation's outcome reaching
        /// the successor — it only fires in the test rig (`a_verdict_from_another_incarnation_is_discarded`).
        fn as_verdict(v: LinkVerdict, epoch: u32) -> Option<EarlyVerdict> {
            if v.epoch != epoch {
                tracing::debug!(
                    delivered = v.epoch,
                    expected = epoch,
                    "another incarnation's connection outcome arrived — dropping it"
                );
                return None;
            }
            Some(match v.resolution {
                LinkResolution::Ready { notices } => EarlyVerdict::Ready { notices },
                LinkResolution::Failed { reason } => EarlyVerdict::LinkFailed { reason },
            })
        }

        /// ★★Did the user interrupt this incarnation — **the latch looked at before delivery**★★.
        ///
        /// ★It cannot be seen through the terminal state★: `kill_agent` goes `set_intent(UserKill)` → `enter_exiting()` → `session.kill()` and `Killed` stands only when the
        /// pump wakes after; the in-between state is `Exiting` (**not terminal**), and a link disappearing then would be recorded by the `Disconnected` branch as 「connection
        /// failure」. The latch is **always visible before** those observations (`AgentSession::termination_intent`).
        fn user_cancelled(session: &AgentSession) -> bool {
            matches!(session.termination_intent(), TerminationIntent::UserKill)
        }

        let session = match self.get_session(id) {
            Ok(s) => s,
            Err(_) => {
                return EarlyVerdict::Terminal {
                    status: AgentStatus::Failed {
                        message: "session gone".into(),
                    },
                    evidence: String::new(),
                }
            }
        };
        let deadline = Instant::now() + backstop;
        loop {
            // ★The wait is sliced **to look at the terminal latch together**★ — delivery wakes it at once, so the slice adds no success latency.
            let slice = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(100));
            match link_rx.recv_timeout(slice) {
                Ok(v) => {
                    // ★★User cancellation **beats delivery**★★: if the user interrupts right after the handshake and `Ready` is queued, taking that `Ready` would **report a dead agent as
                    //   success** (`restore_one` `Resumed`, `activate_profile` `Ok`); the latch first falls to 「what the user turned off」, so record and report stay honest.
                    // ★The dropped delivery's reason is **not carried**★ — the receiver does not read `evidence` in `Killed` and the link already logged it (`cancelled_verdict`).
                    if user_cancelled(&session) {
                        return Self::cancelled_verdict(&session);
                    }
                    if let Some(verdict) = as_verdict(v, epoch) {
                        return verdict;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    // ★★The latch is looked at **before the state** — do not revert the order★★: a common cause of the link disappearing is **the user kill itself** — it suppresses delivery,
                    //   ends the writer, the sending end drops and this branch wakes while `session.kill()` is still in `child.kill()`/`wait()` and the state is `Exiting` (**not terminal**).
                    //   State-only reading recorded **the user's cancellation as a resume failure**, what the suppression meant to prevent.
                    // ★No grace period, intended★: on the kill path the latch stands **before** the link disappears, and for a non-kill disappearance a grace period gives the same failure.
                    if user_cancelled(&session) {
                        return Self::cancelled_verdict(&session);
                    }
                    // The link disappeared without delivery — the only fact left is the terminal state.
                    let status = session.status();
                    if matches!(
                        status,
                        AgentStatus::Exited { .. }
                            | AgentStatus::Killed
                            | AgentStatus::Failed { .. }
                    ) {
                        return EarlyVerdict::Terminal {
                            status,
                            evidence: Self::terminal_evidence(&session),
                        };
                    }
                    return EarlyVerdict::LinkFailed {
                        reason: "the link disappeared without delivering the connection outcome"
                            .to_string(),
                    };
                }
                Err(RecvTimeoutError::Timeout) => {}
            }

            // ★A user kill also comes here★ — the same discipline as the two branches above, and it does not wait for the terminal transition.
            if user_cancelled(&session) {
                return Self::cancelled_verdict(&session);
            }

            // ★The terminal is a latch, so reading it is safe★ — `OutputCore` sets it only once and does not revert it.
            let status = session.status();
            if matches!(
                status,
                AgentStatus::Exited { .. } | AgentStatus::Killed | AgentStatus::Failed { .. }
            ) {
                let mut evidence = Self::terminal_evidence(&session);
                // Even if the terminal outran delivery, the reason is kept — that text is in neither tail.
                if let Ok(v) = link_rx.try_recv() {
                    if v.epoch == epoch {
                        if let LinkResolution::Failed { reason } = v.resolution {
                            if !evidence.is_empty() {
                                evidence.push('\n');
                            }
                            evidence.push_str(&reason);
                        }
                    }
                }
                return EarlyVerdict::Terminal { status, evidence };
            }

            if Instant::now() >= deadline {
                // ★Before giving up, look at the mailbox **one last time**★ — defect ② closes here.
                if let Ok(v) = link_rx.try_recv() {
                    if let Some(verdict) = as_verdict(v, epoch) {
                        return verdict;
                    }
                }
                return EarlyVerdict::LinkFailed {
                    reason: format!(
                        "the link did not produce the connection outcome within {} seconds — the other side neither answers nor accepts our writes (the handshake cap applies only to waiting for responses)",
                        backstop.as_secs()
                    ),
                };
            }
        }
    }
}
