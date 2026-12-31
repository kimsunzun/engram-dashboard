//! AgentTransport — one agent's data channel + resource control seam. A transport only produces bytes/events for
//!   `OutputCore::emit`/`finish`; fanout · terminal transition · subscription are OutputCore's, and the transport owns only its own
//!   resources' lifetime. Zero tauri imports.

use std::sync::Arc;
use std::time::Duration;

use crate::launch::Notice;
use crate::output_core::OutputCore;
use crate::types::{InputEvent, PtyError, TransportCaps, TurnInput, Withdraw};

pub mod api;
pub mod input_queue;
pub(crate) mod process_group;
pub mod pty;
pub(crate) mod spare_windows;
pub(crate) mod spawn;
// ADR-0579
#[cfg(any(test, feature = "test-support"))]
pub mod step_child;

/// Test seam for a crate outside this one that checks what reaches a child of the piped spawn path — the one the chat link
///   over ACP spawns its adapter with. The child, in a group of its own, ends when the returned value drops.
#[cfg(feature = "test-support")]
pub fn spawn_piped_for_tests(spec: &crate::types::CommandSpec) -> Result<PipedForTests, PtyError> {
    spawn::spawn_piped(spec, "test").map(PipedForTests)
}

/// What [`spawn_piped_for_tests`] hands over — the child, its pipes and its group, ended on drop.
#[cfg(feature = "test-support")]
pub struct PipedForTests(#[allow(dead_code)] spawn::PipedChild);

// ★No seam that flows PTY output bytes into a backend's closure (ADR-0217/ADR-0218)★ — it puts someone else's code above the pump (the
//   only PTY reader): a lock there becomes child backpressure, a panic a 「healthy session reported as Failed」. What the output says of
//   the program is read by the host's own code, by rules the backend names (`mechanisms/working_report.rs`).
// ADR-0217
// ADR-0218
// ADR-0579

pub trait AgentTransport: Send + Sync {
    /// Start the output pump/stream → connect to the core. Called once right after spawn.
    fn start(&self, core: Arc<OutputCore>);

    /// ★Acceptance means **「received」, not 「gone」**★: `Ok` = all accepted with order fixed, `Err` = not accepted (a partial acceptance is
    ///   never `Ok`). Every implementation puts it into a bounded queue drained by a dedicated writer, so **this call does not wait
    ///   for the OS write** — the
    ///   point of this seam (a child not reading stdin does not hang the caller).
    /// ★Price: a write that fails after acceptance cannot return to this caller★ — it appears as **the next call's `Err`**, the log, and
    ///   usually the terminal transition. Contract · cap · handling: the [`input_queue`] module header (console family) and the ACP
    ///   link's `send_input` doc (`acp/link.rs`).
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError>;

    /// Hand over one turn with its origin — the session calls it only under `MidTurnPolicy::TransportOwned`; acceptance meaning as
    ///   [`AgentTransport::send_input`].
    /// ★Default = the `send_input(Raw)` body★ — paths that do not classify turns (PTY) do not implement it. Adding an `InputEvent`
    ///   variant was rejected: it would break those paths' irrefutable pattern (`let InputEvent::Raw(b) = input`).
    // ADR-0231
    fn send_turn(&self, turn: TurnInput) -> Result<(), PtyError> {
        self.send_input(InputEvent::Raw(turn.body))
    }

    /// Withdraw one pending input — the route for the session's cancel under `MidTurnPolicy::TransportOwned`. List events (withdrawal ·
    ///   cancel request) are emitted **by the path** — only it knows whether it holds the item or handed it over. ★Default = `NotHeld`★ (a
    ///   path holding nothing).
    // ADR-0231
    fn withdraw(&self, _id: &str) -> Withdraw {
        Withdraw::NotHeld
    }

    /// Ids of pending inputs held as acceptance unknown — handed over where it is unknown whether the vendor received them (the list query
    ///   overlays them as `unconfirmed`); that transition has no list event, so the registry keeps `Queued`.
    /// ★Path state at the query moment★ — not atomic with the registry snapshot; the caller calls it **after** releasing the registry lock
    ///   (locks never overlap — ADR-0006).
    /// ★Default = empty list; no path overrides it today (ADR-0235)★. This verb and the list word `unconfirmed` stay dormant.
    // ADR-0231
    fn unconfirmed_inputs(&self) -> Vec<String> {
        Vec::new()
    }

    /// Whether the link is in a handshake now — its first one, or a restart's. The turn table then says "in a turn" for mail while no turn runs
    ///   (`manager/spawn.rs`, the handshake hold); what asks whether the agent works (`AgentManager::is_working`) looks here besides.
    /// ★A link that has one folds that hold before this turns false★. Path state at the query moment, asked with no lock held. Default =
    ///   `false` (a path without a handshake).
    // ADR-0576
    fn in_handshake(&self) -> bool {
        false
    }

    /// Whether a stop loses work that this link knows of and the turn table may not. Path state at the query moment, asked with no lock
    ///   held. Default = `false` (a path that knows of none).
    /// - ACP: an input it has accepted — a person's or mail — that it will send or that has no response yet, but not one behind a queue an
    ///   error halted. ★The link answers from its own state★: the waiting list has no mail and gets an input a moment after the link took
    ///   it, and the turn table keeps an error after the next prompt lifted the halt.
    /// - PTY: the program in the terminal says that it works. ★Only here★ — mail and the turn table see nothing of it; what the same output says
    ///   of its start goes to the turn table and holds mail (ADR-0590). It is advice: without a report the answer is no, and a report can be
    ///   late (a slow viewer holds the pump).
    // ADR-0576
    // ADR-0579
    fn holds_work(&self) -> bool {
        false
    }

    /// ★Wait until the input accepted up to this call **has actually gone out**★ — `Ok` = gone out.
    ///
    /// ★Why★: [`AgentTransport::send_input`]'s `Ok` is 「received」, not 「gone」; one caller **must not put that difference on the delivery
    ///   receipt** — mail delivery (ADR-0088's "transmission failure" vs "model ignored" would flip). Only it passes this verb.
    /// ★★The keystroke path must not call this★★: waiting would bring back the head-of-line blocking the queue removed. Before adding a
    ///   call site, answer whether it is **already a path that accepts blocking**.
    /// ★Default `Unsupported` is intended — never disguised as `Ok`★: a path with no means to confirm write completion returning `Ok`
    ///   would be that flip; it is more honest to **say** it has none, and the caller treats it as 「knowledge at the same level as before」
    ///   (judged at the call site).
    fn flush_input(&self, _timeout: Duration) -> Result<(), PtyError> {
        Err(PtyError::Unsupported(
            "flush_input (this link has no means of confirming write completion)".into(),
        ))
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError>;

    /// ≠kill. Stops only the work in progress — the process stays alive.
    fn interrupt(&self) -> Result<(), PtyError>;

    /// A notice that this path will retire soon — called with no lock at the first step where the manager decides to end this incarnation
    ///   (before revoking permissions · `Exiting` · [`Self::shutdown`]); a path with background work can stop it.
    /// ★Does not reap resources — that is [`Self::shutdown`]'s job (ADR-0001 kill causality unchanged)★. Must not block (the kill path
    ///   stands behind it) and must be idempotent.
    /// ★Emits no externally observable outcome here (state transition · connection outcome delivery · input rejection)★ — this notice
    ///   comes **before** the user's termination intent ([`crate::session::AgentSession::termination_intent`]) stands; an outcome seen
    ///   first would make the
    ///   activation decision read the user's cancel as a failure.
    /// ★Not every ending path calls this first★ — a path needing to know also sets the same in [`Self::shutdown`]. Default = no-op.
    fn begin_retire(&self) {}

    /// Forced resource termination (idempotent). Waiting for pump termination is not done here (it is core.join_pump's job).
    fn shutdown(&self);

    fn capabilities(&self) -> TransportCaps;
}

/// The place where this path **delivers** the connection outcome. `None` = there is no connection to establish (a PTY is usable
///   once the process is up).
///
/// ★★Not put in a cell to **wait to be read** — the reason this port exists★★: the old shape kept connection state in a cell the
///   supervisor **read** in a loop, and the gap caused four defects — the path moving between read and act left the supervisor deciding on
///   a vanished fact
///   (① cleanup of a reaped incarnation kills a live successor ② `Ready` after reading `Establishing` still ends in deadline failure ③ a
///   `Down` from a user kill recorded as a resume failure ④ `Up` remaining after stdout EOF read as success). A **delivered** value is
///   never withdrawn.
/// ★The incarnation marker is **stamped by the assembly point**★ — the port is `Fn(LinkResolution)` and the path does not know the
///   incarnation (as [`SessionIdSink`]); consumers read the marker **only as match/mismatch** (ADR-0163/0164 — deriving 「newer」 by
///   magnitude brings ① back).
/// ★★The contract is **at most once** (zero-or-once), not 「exactly once」★★: **Once** — when the connection yields an outcome, never after.
///   **Zero** — the user turned this incarnation off; a handshake released by kill is not 「the peer answered」 (delivering it would record
///   the user's cancel
///   as a resume failure — defect ③).
/// ★★**The receiver must handle 「zero」**★★: this spot once said 「exactly once」 and 「not called if turned off」 together; a consumer
///   trusting the former — the channel-gone branch of [`crate::manager::AgentManager::link_activation_verdict`] — read the dropped sending
///   end as 「no outcome」 and
///   **recorded the user's cancel as an activation failure**; that branch now checks the termination-intent latch **first**.
/// ★Only the message is suppressed, **not the channel-gone**★: the holder is a single writer thread whose end drops the sender, which
///   cannot be suppressed — so 「zero」 is observable as **channel-gone**, not an outcome.
/// ★Delivery does not **drive** termination★ — the path still kills nothing and does not call `finish` (the ADR-0199 line): stating an
///   outcome ≠ enforcing it.
pub type LinkSink = Arc<dyn Fn(LinkResolution) + Send + Sync>;

/// How the connection ended — ★only two values and both are **confirmed**★ (「not yet」 is not delivered).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkResolution {
    /// The peer **signaled that it is ready to receive input** = activation established (user decision).
    /// `notices` = run notices the link raised while setting up (ACP: the handshake's notices) — the manager appends
    ///   them to the launch's notices, outside the notice fingerprint, so they are given on every launch they occur
    ///   (ADR-0341 decision 5 as amended by ADR-0420). Empty for most links and launches.
    // ADR-0420
    Ready { notices: Vec<Notice> },
    /// The connection could not be established. `reason` = human-readable and the input to backend classification — this path's failure
    ///   text is a JSON-RPC error on stdout, in neither the console tail nor the stderr diagnostic tail.
    Failed { reason: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ControlCaps, InputCaps, InputOrigin, OutputCaps};
    use std::sync::Mutex;

    struct RawOnly(Mutex<Vec<Vec<u8>>>);
    impl AgentTransport for RawOnly {
        fn start(&self, _core: Arc<OutputCore>) {}
        fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
            let InputEvent::Raw(bytes) = input;
            self.0.lock().unwrap().push(bytes);
            Ok(())
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
            Ok(())
        }
        fn interrupt(&self) -> Result<(), PtyError> {
            Ok(())
        }
        fn shutdown(&self) {}
        fn capabilities(&self) -> TransportCaps {
            TransportCaps {
                input: InputCaps {
                    raw: true,
                    message: false,
                    attachment: false,
                },
                output: OutputCaps {
                    terminal_bytes: true,
                    structured: false,
                    markdown: false,
                    tool_events: false,
                    usage: false,
                },
                control: ControlCaps {
                    resize: false,
                    interrupt: false,
                    cancel: false,
                    graceful_shutdown: false,
                },
            }
        }
    }

    #[test]
    fn the_default_send_turn_hands_the_body_to_send_input_byte_for_byte() {
        let t = RawOnly(Mutex::new(Vec::new()));
        for origin in [InputOrigin::User, InputOrigin::Mail] {
            t.send_turn(TurnInput {
                id: "id-1".into(),
                body: b"echo hi\r\n\x03".to_vec(),
                origin,
            })
            .unwrap();
        }
        assert_eq!(
            *t.0.lock().unwrap(),
            vec![b"echo hi\r\n\x03".to_vec(), b"echo hi\r\n\x03".to_vec()],
            "the default implementation passes only the body as is, regardless of origin — id and origin are not mixed into the bytes"
        );
    }

    #[test]
    fn the_default_withdraw_holds_nothing() {
        let t = RawOnly(Mutex::new(Vec::new()));
        assert_eq!(t.withdraw("id-1"), Withdraw::NotHeld);
        assert!(t.0.lock().unwrap().is_empty(), "withdrawing writes nothing");
    }

    #[test]
    fn the_default_transport_holds_no_unconfirmed_input() {
        let t = RawOnly(Mutex::new(Vec::new()));
        assert!(t.unconfirmed_inputs().is_empty());
    }

    #[test]
    fn the_default_transport_is_never_in_a_handshake_and_holds_no_work() {
        let t = RawOnly(Mutex::new(Vec::new()));
        assert!(!t.in_handshake() && !t.holds_work());
    }
}

/// A fake shared by the containment tests of the pumps — a subscriber panicking on the first frame
///   raises a panic contained inside the pump body and records the marker then and when `finish` announces the state.
// ADR-0292
#[cfg(test)]
pub(crate) mod pump_marks {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use engram_dashboard_base::panic::is_contained;

    use crate::output_core::{OutputCore, TurnWiring};
    use crate::types::{
        AgentId, AgentInfo, AgentStatus, OutputFrame, OutputSink, SinkError, SinkId, StatusSink,
    };

    #[derive(Default)]
    pub(crate) struct Marks {
        fired: AtomicBool,
        at_send: Mutex<Vec<bool>>,
        at_status: Mutex<Vec<(AgentStatus, bool)>>,
    }

    impl StatusSink for Marks {
        fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
            self.at_status
                .lock()
                .unwrap()
                .push((status, is_contained()));
        }
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    struct PanicAtFirstSend(Arc<Marks>, SinkId);

    impl OutputSink for PanicAtFirstSend {
        fn send(&self, _frame: OutputFrame<'_>) -> Result<(), SinkError> {
            if self.0.fired.swap(true, Ordering::SeqCst) {
                return Ok(());
            }
            self.0.at_send.lock().unwrap().push(is_contained());
            panic!("subscriber panic inside emit");
        }
        fn sink_id(&self) -> SinkId {
            self.1
        }
    }

    pub(crate) fn core(marks: &Arc<Marks>) -> Arc<OutputCore> {
        let core = Arc::new(OutputCore::new(
            AgentId::new_v4(),
            1,
            marks.clone(),
            TurnWiring::detached(),
        ));
        core.subscribe(Arc::new(PanicAtFirstSend(marks.clone(), SinkId::new_v4())));
        core
    }

    /// The pump body panicked inside the marker, that panic was folded into one `Failed`, and `finish` announced outside the marker.
    pub(crate) fn assert_contained_body_and_unmarked_finish(marks: &Marks) {
        assert_eq!(
            *marks.at_send.lock().unwrap(),
            vec![true],
            "the pump body did not run inside the marker"
        );
        match marks.at_status.lock().unwrap().as_slice() {
            [(AgentStatus::Failed { message }, marked)] => {
                assert!(message.starts_with("pump panicked: "), "{message}");
                assert!(
                    message.contains("subscriber panic inside emit"),
                    "{message}"
                );
                assert!(
                    !marked,
                    "finish ran inside the marker — if a panic in it is contained, `Running` remains"
                );
            }
            other => panic!("a contained panic must be Failed once: {other:?}"),
        }
    }
}
