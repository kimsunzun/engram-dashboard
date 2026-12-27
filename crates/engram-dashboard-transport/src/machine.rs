//! State machine of one connection — ★pure layer★: input = (current time, event), output = list of actions; ★no future, runtime or I/O★, so backoff and the budget decision are measured
//! **without really waiting** (the gate keeps that purity — canonical = `lib.rs` header). ★The crate's only sans-IO device★ (not compiler-enforced within one crate; precedent: the purity gate
//! of `src-tauri/src/daemon_client/replay_flight.rs`, ADR-0175 decision 3). ★It does **not execute** actions★ — opening, closing and waiting on links is the [`crate::peer`] supervisor's;
//! what grows here is only [`Action`] · [`Input`] variants.

use std::time::{Duration, Instant};

use crate::frame::CloseCode;
use crate::link::{LinkError, RejectKind};
use crate::mask::mask_reason;
use crate::policy::Policy;

/// Connection generation: monotonic, never reused, +1 on each entry to the operating phase. ★It does not rewind when the same label is re-put on the registry★ — [`Machine::new`] takes a
/// **floor value** (the old supervisor's last generation), else the consumer's 「ignore below the max generation」 defense **discards the new connection**. ★Not the stream's incarnation marker★
/// ([`crate::StreamMark::generation`], u32): this is **which of our connections**, that is **which incarnation of the peer's stream** — width and comparison rule differ (here ordering matters,
/// there only match/mismatch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Generation(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerState {
    Idle,
    Dialing,
    Handshaking,
    Live,
    Backoff,
    GaveUp(GaveUpReason),
    /// Explicit exit — it does not connect again.
    Closed,
}

impl PeerState {
    pub fn is_live(self) -> bool {
        matches!(self, PeerState::Live)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, PeerState::GaveUp(_) | PeerState::Closed)
    }
}

/// Why it gave up — ★the input for the shell's popup eligibility★ (ADR-0180 decision 2): both are 「never recovers unless the user acts」, but what the user can do differs, so the screen splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaveUpReason {
    /// Received a terminal rejection ([`RejectKind::Terminal`], or any with [`Policy::retry_refused`] off) — it connected and was rejected, or the dialer knew it before dialing
    /// ([`crate::DialFailure::Refused`]). Retrying gives the same result.
    Rejected,
    /// Used up the reconnect budget.
    BudgetExhausted,
}

/// Why it disconnected (the old code had one lump 「disconnected」).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectCause {
    /// The peer exited normally.
    PeerClosed,
    /// The reading side ended — a link read error, or a decode failure under the disconnect-on-decode-failure policy. ★Distinguishing it from [`DisconnectCause::WriteFailed`] is the point★ —
    /// the daemon adapter finishes remaining commands on the read end and disconnects at once on the write end (TRD 3 §3-0 ①).
    ReadFailed,
    /// The writing side ended — a frame · keepalive write produced an error (a deadline overrun is [`DisconnectCause::WriteDeadline`]).
    WriteFailed,
    /// The peer was quiet for `idle_timeout`; also an accepted peer not finishing the handshake by the auth deadline (the `cause` of `TransportEvent::Closed`).
    Idle,
    /// Exceeded `write_deadline` pushing one frame — for an accepted peer's handshake write, it exceeded the auth deadline.
    WriteDeadline,
    /// The queue was full and the policy was [`crate::QueueFullPolicy::Disconnect`].
    QueueFull,
    /// We closed it explicitly — for an accepted peer, our handshake rejecting it is this too.
    Explicit,
}

impl DisconnectCause {
    /// The close code to carry when disconnecting for this reason.
    pub fn close_code(self) -> CloseCode {
        match self {
            DisconnectCause::Idle => CloseCode::KEEPALIVE_TIMEOUT,
            DisconnectCause::WriteDeadline => CloseCode::WRITE_DEADLINE,
            DisconnectCause::QueueFull => CloseCode::QUEUE_FULL,
            _ => CloseCode::GOING_AWAY,
        }
    }
}

/// Why a connection could not stand. ★What splits the budget is 「is it a terminal rejection」, not the branch★ (ADR-0180 decision 5 · TRD 3 §3-0 ⑤): only [`RejectKind::Terminal`] spends
/// no budget and gives up at once; the rest spend budget and redial, except that with [`Policy::retry_refused`] off a [`RejectKind::Retryable`] one gives up at once as well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectFailure {
    /// The link did not open → spends budget. ★The text may be peer-given★ (a consumer [`crate::Dialer`] may carry the response), so it is masked ([`mask_reason`]) in events.
    Unreachable(LinkError),
    /// The peer (or this side's handshake · the dialer) said it will not accept. `kind` splits the budget; `code` = the rejection close code (the dialer's [`crate::DialFailure::Refused`] code).
    /// ★`reason` may be peer-given — neither decide on it nor show it as popup text★ (TRD 3 §3-0 ⑤ · §5 19): screen text is the consumer's fixed message chosen by `code`; this is for details ·
    /// logs (mark it 「data the peer gave」 on an LLM surface); masked ([`mask_reason`]) in events.
    Rejected {
        kind: RejectKind,
        code: CloseCode,
        reason: String,
    },
}

impl ConnectFailure {
    /// Masks the text before carrying it in an event — both the rejection text and the could-not-connect text.
    fn masked(self) -> Self {
        match self {
            ConnectFailure::Rejected { kind, code, reason } => ConnectFailure::Rejected {
                kind,
                code,
                reason: mask_reason(&reason),
            },
            ConnectFailure::Unreachable(err) => ConnectFailure::Unreachable(LinkError {
                message: mask_reason(&err.message),
                ..err
            }),
        }
    }
}

/// What the supervisor task feeds into the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// It was put on the registry.
    Start,
    /// The link opened — now the handshake.
    Dialed,
    /// The handshake finished. ★The supervisor draws the generation from the **per-label shared counter** and carries it★ — a machine-side +1 could emit one number from an old and a new supervisor (D1).
    Connected(Generation),
    /// The dial or the handshake failed.
    ConnectFailed(ConnectFailure),
    /// Lost the link while operating.
    LinkLost(DisconnectCause),
    /// The backoff wait ended.
    BackoffElapsed,
    /// ★「do it again now」★ — resets the budget and tries at once (ADR-0180 decision 7).
    ReconnectNow,
    /// ★「redial now if waiting out a backoff」★ — from [`PeerState::Backoff`] it resets the 「cannot connect」 budget (so the backoff starts over from the
    /// base) and dials at once; the 「connects but does not last」 count stays — unlike [`Input::ReconnectNow`], this is no user's retry. From every other
    /// state nothing — a live link, an attempt in progress and a given-up peer stay as they are, no waiter is failed. For a consumer that learns its
    /// network changed and cannot see whether a backoff ended in the meantime: the check happens here, where the state is.
    ReconnectIfWaiting,
    /// ★「redial now unless live」★ — for a consumer that learns its path to the peer changed. While trying ([`PeerState::Dialing`] · [`PeerState::Handshaking`] · [`PeerState::Backoff`]) as
    /// [`Input::ReconnectNow`]. A live link stays, unless it is connection `stale`: that one is cut without waiting for delivery ([`Action::AbortLink`]) and dialed anew. A given-up peer stays
    /// parked: whether a refusal is asked again is the consumer's rule. The check happens here, where the state is.
    // ADR-0554
    ReconnectUnlessLive { stale: Option<Generation> },
    /// Explicit exit.
    Close,
}

/// An event the machine tells the supervisor to raise upward ([`crate::peer`] adds a source marker → [`crate::TransportEvent`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineEvent {
    Connected {
        generation: Generation,
    },
    Disconnected {
        generation: Generation,
        cause: DisconnectCause,
    },
    ConnectFailed {
        /// ★The **retry** budget used so far★ (1-based; the first attempt is not a retry): `retry_in` `Some` = 「the `attempt`th retry after that long」, `None` = 「used up `attempt`/`of`」.
        attempt: u32,
        of: u32,
        cause: ConnectFailure,
        /// `None` = it waits no more: the budget is used up, or a refusal with [`Policy::retry_refused`] off (a terminal rejection does not raise this — it goes as [`MachineEvent::Rejected`] · [`MachineEvent::GaveUp`]).
        retry_in: Option<Duration>,
    },
    /// ★Only a terminal rejection ([`RejectKind::Terminal`])★ — a retried one is the `cause` of [`MachineEvent::ConnectFailed`]. `reason` is masked ([`ConnectFailure::Rejected`]).
    Rejected {
        code: CloseCode,
        reason: String,
    },
    GaveUp {
        reason: GaveUpReason,
    },
}

/// What the machine instructs. The supervisor task carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Opens a link. `deadline` wraps **dial and handshake together** (as the old `HANDSHAKE_TIMEOUT`).
    Dial { deadline: Instant },
    /// Runs the handshake over the open link. `deadline` is exactly the one [`Action::Dial`] set.
    Handshake { deadline: Instant },
    /// Closes and discards the current link. The close code to carry is `close`.
    DropLink { code: CloseCode },
    /// As [`Action::DropLink`], without waiting for what was written to be delivered ([`crate::LinkTx::abort`]) — nobody may be left at the other end.
    AbortLink { code: CloseCode },
    /// Waits until this time and then feeds in [`Input::BackoffElapsed`].
    Wait { until: Instant },
    /// Wakes all waiting requests with this reason.
    FailPending(DisconnectCause),
    /// The event to raise upward.
    Emit(MachineEvent),
}

#[derive(Debug)]
pub struct Machine {
    state: PeerState,
    generation: u64,
    /// ★Budget spent on failing to connect★ — backoff waits reserved since the last success (or [`Input::ReconnectNow`], or [`Input::ReconnectIfWaiting`] in
    /// a backoff); 0 on a successful connection.
    retries: u32,
    /// ★Consecutive count of connecting and soon disconnecting★ — connections in a row not filling `live_dwell`; one long-lived connection resets it to 0.
    /// ★Two axes because one merged axis must break★: refilling fully on every connect lets a peer that drops right after connecting loop forever without reaching
    /// [`GaveUpReason::BudgetExhausted`] (no popup); not refilling can give up **without ever retrying** (daemon restart burns the budget in 4 s, then one drop 10 s after connecting gives up at once) —
    /// that state is 「connects if tried once more」, not 「never recovers unless the user acts」, so it has no popup eligibility (ADR-0180 decision 2).
    flaps: u32,
    policy: Policy,
    /// The dial+handshake deadline of the current attempt — held here because the two stretches share one budget.
    connect_deadline: Instant,
    /// The time the current connection entered the operating phase. Eligibility to refill the budget is measured by it.
    live_since: Option<Instant>,
    /// Time axis of the jitter scale — `Instant` hides its representation, so the difference from a reference point is used.
    epoch: Instant,
    /// A seed that makes each peer get a different scale. The caller draws it from `PeerId`.
    jitter_seed: u64,
}

impl Machine {
    /// `generation_floor` = where this peer's generation continues (an old supervisor of the same label left it); 0 for a first-time peer.
    pub fn new(policy: Policy, jitter_seed: u64, created: Instant, generation_floor: u64) -> Self {
        Self {
            state: PeerState::Idle,
            generation: generation_floor,
            retries: 0,
            flaps: 0,
            connect_deadline: created,
            live_since: None,
            policy,
            epoch: created,
            jitter_seed,
        }
    }

    pub fn state(&self) -> PeerState {
        self.state
    }

    pub fn generation(&self) -> Generation {
        Generation(self.generation)
    }

    /// Budget spent on failing to connect.
    pub fn attempt(&self) -> u32 {
        self.retries
    }

    /// Consecutive count of connecting and soon disconnecting.
    pub fn flaps(&self) -> u32 {
        self.flaps
    }

    pub fn on(&mut self, now: Instant, input: Input) -> Vec<Action> {
        if self.state == PeerState::Closed {
            return Vec::new();
        }
        match input {
            Input::Close => {
                let was_live = self.state.is_live();
                let generation = Generation(self.generation);
                self.state = PeerState::Closed;
                self.live_since = None;
                // Wake the waiters first — DropLink can be delayed by `write_deadline`, and a stale answer could go out to a caller asking the reason.
                let mut acts = vec![Action::FailPending(DisconnectCause::Explicit)];
                if was_live {
                    acts.push(Action::Emit(MachineEvent::Disconnected {
                        generation,
                        cause: DisconnectCause::Explicit,
                    }));
                }
                acts.push(Action::DropLink {
                    code: CloseCode::GOING_AWAY,
                });
                acts
            }
            Input::Start => match self.state {
                PeerState::Idle => {
                    self.retries = 0;
                    self.flaps = 0;
                    self.dial(now)
                }
                _ => Vec::new(),
            },
            Input::ReconnectNow => {
                // ★Waiters must be woken here★ — if the next dial burns the budget and lands on GaveUp the machine never looks at a deadline again and the slot waits forever
                //   (Close · LinkLost · rejection all emit FailPending; only this branch did not).
                let was_live = self.state.is_live();
                let generation = Generation(self.generation);
                self.retries = 0;
                self.flaps = 0;
                self.live_since = None;
                let mut acts = vec![Action::FailPending(DisconnectCause::Explicit)];
                if was_live {
                    acts.push(Action::Emit(MachineEvent::Disconnected {
                        generation,
                        cause: DisconnectCause::Explicit,
                    }));
                }
                acts.push(Action::DropLink {
                    code: CloseCode::GOING_AWAY,
                });
                acts.extend(self.dial(now));
                acts
            }
            Input::ReconnectUnlessLive { stale } => match self.state {
                PeerState::Dialing | PeerState::Handshaking | PeerState::Backoff => {
                    self.on(now, Input::ReconnectNow)
                }
                PeerState::Live if stale == Some(Generation(self.generation)) => {
                    let mut acts = self.on(now, Input::ReconnectNow);
                    for act in &mut acts {
                        if let Action::DropLink { code } = act {
                            *act = Action::AbortLink { code: *code };
                        }
                    }
                    acts
                }
                _ => Vec::new(),
            },
            Input::BackoffElapsed => match self.state {
                PeerState::Backoff => self.dial(now),
                _ => Vec::new(),
            },
            Input::ReconnectIfWaiting => match self.state {
                // `Backoff` holds no link and no waiter (both went at the loss or failure that led here), so there is nothing to fail or drop.
                PeerState::Backoff => {
                    self.retries = 0;
                    self.dial(now)
                }
                _ => Vec::new(),
            },
            Input::Dialed => match self.state {
                PeerState::Dialing => {
                    self.state = PeerState::Handshaking;
                    vec![Action::Handshake {
                        deadline: self.connect_deadline,
                    }]
                }
                _ => Vec::new(),
            },
            Input::Connected(generation) => match self.state {
                PeerState::Handshaking => {
                    // ★A successful connection refills the 「cannot connect」 budget★ — that axis measures reachability; a peer dropping right after connecting is caught by `flaps` below.
                    self.retries = 0;
                    self.live_since = Some(now);
                    self.generation = generation.0;
                    self.state = PeerState::Live;
                    vec![Action::Emit(MachineEvent::Connected { generation })]
                }
                _ => Vec::new(),
            },
            Input::ConnectFailed(cause) => match self.state {
                PeerState::Dialing | PeerState::Handshaking => self.on_connect_failed(now, cause),
                _ => Vec::new(),
            },
            Input::LinkLost(cause) => match self.state {
                PeerState::Live => {
                    let generation = Generation(self.generation);
                    match self.live_since.take() {
                        // One long-lasting connection clears the 「drops quickly」 record.
                        Some(since)
                            if now.saturating_duration_since(since) >= self.policy.live_dwell =>
                        {
                            self.flaps = 0;
                        }
                        Some(_) => self.flaps = self.flaps.saturating_add(1),
                        None => {}
                    }
                    let mut acts = vec![
                        Action::FailPending(cause),
                        Action::Emit(MachineEvent::Disconnected { generation, cause }),
                        Action::DropLink {
                            code: cause.close_code(),
                        },
                    ];
                    acts.extend(self.schedule_retry(now, None));
                    acts
                }
                _ => Vec::new(),
            },
        }
    }

    fn dial(&mut self, now: Instant) -> Vec<Action> {
        self.state = PeerState::Dialing;
        self.connect_deadline = now + self.policy.connect_timeout;
        vec![Action::Dial {
            deadline: self.connect_deadline,
        }]
    }

    fn on_connect_failed(&mut self, now: Instant, cause: ConnectFailure) -> Vec<Action> {
        match cause {
            ConnectFailure::Rejected {
                kind: RejectKind::Terminal,
                code,
                reason,
            } => {
                self.state = PeerState::GaveUp(GaveUpReason::Rejected);
                self.live_since = None;
                vec![
                    Action::FailPending(DisconnectCause::PeerClosed),
                    Action::Emit(MachineEvent::Rejected {
                        code,
                        reason: mask_reason(&reason),
                    }),
                    Action::Emit(MachineEvent::GaveUp {
                        reason: GaveUpReason::Rejected,
                    }),
                    Action::DropLink {
                        code: CloseCode::HANDSHAKE_REJECTED,
                    },
                ]
            }
            // [`Policy::retry_refused`]: this consumer asks no refusal again.
            refused @ ConnectFailure::Rejected { .. } if !self.policy.retry_refused => {
                self.state = PeerState::GaveUp(GaveUpReason::Rejected);
                self.live_since = None;
                vec![
                    Action::DropLink {
                        code: CloseCode::GOING_AWAY,
                    },
                    Action::Emit(MachineEvent::ConnectFailed {
                        attempt: self.retries,
                        of: self.policy.reconnect.max_attempts,
                        cause: refused.masked(),
                        retry_in: None,
                    }),
                    Action::Emit(MachineEvent::GaveUp {
                        reason: GaveUpReason::Rejected,
                    }),
                ]
            }
            // A rejection that is retried takes the same path as failing to connect — it spends budget (TRD 3 §3-0 ⑤).
            retry => {
                let mut acts = vec![Action::DropLink {
                    code: CloseCode::GOING_AWAY,
                }];
                acts.extend(self.schedule_retry(now, Some(retry.masked())));
                acts
            }
        }
    }

    fn schedule_retry(&mut self, now: Instant, cause: Option<ConnectFailure>) -> Vec<Action> {
        let of = self.policy.reconnect.max_attempts;
        // ★Either axis running out gives up★ — `retries` = 「cannot connect」, `flaps` = 「connects but does not last」. `flaps` clears only on the user's
        //   retry (or a long-lived link); `retries` also on a success and on `ReconnectIfWaiting` in a backoff (the consumer's network changed).
        if self.retries >= of || self.flaps >= of {
            self.state = PeerState::GaveUp(GaveUpReason::BudgetExhausted);
            let mut acts = Vec::new();
            if let Some(cause) = cause {
                acts.push(Action::Emit(MachineEvent::ConnectFailed {
                    attempt: self.retries,
                    of,
                    cause,
                    retry_in: None,
                }));
            }
            acts.push(Action::Emit(MachineEvent::GaveUp {
                reason: GaveUpReason::BudgetExhausted,
            }));
            return acts;
        }
        let delay = self
            .policy
            .reconnect
            .delay(self.retries, self.jitter_nudge(now));
        let attempt = self.retries + 1;
        self.retries = attempt;
        self.state = PeerState::Backoff;
        let mut acts = Vec::new();
        if let Some(cause) = cause {
            acts.push(Action::Emit(MachineEvent::ConnectFailed {
                attempt,
                of,
                cause,
                retry_in: Some(delay),
            }));
        }
        acts.push(Action::Wait { until: now + delay });
        acts
    }

    /// A jitter scale in [0,1). ★No new dependency★ — it mixes the per-peer seed and generation into the clock's low-order nanoseconds (as `agent`'s `profile.rs` uses uuid v4 bytes). Not
    /// cryptographic; ★deterministic under a manual clock★ (wanted by the harness), so jitter *variance* is observable only on a real socket.
    fn jitter_nudge(&self, now: Instant) -> f64 {
        let nanos = now.saturating_duration_since(self.epoch).subsec_nanos() as u64;
        let mixed = nanos
            ^ self.jitter_seed.rotate_left(17)
            ^ self.generation.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (mixed % 1_000_000) as f64 / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mask::REASON_MAX_BYTES;

    fn policy() -> Policy {
        Policy {
            reconnect: crate::policy::ReconnectPolicy {
                jitter: 0.0,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn machine() -> (Machine, Instant) {
        let t0 = Instant::now();
        (Machine::new(policy(), 0, t0, 0), t0)
    }

    fn unreachable() -> ConnectFailure {
        ConnectFailure::Unreachable(LinkError::new("refused"))
    }

    fn waits(acts: &[Action], t0: Instant) -> Vec<Duration> {
        acts.iter()
            .filter_map(|a| match a {
                Action::Wait { until } => Some(until.duration_since(t0)),
                _ => None,
            })
            .collect()
    }

    /// Mimics the supervisor — ★the generation is assigned **from outside**★ (D1).
    fn connect(m: &mut Machine, now: Instant) -> Vec<Action> {
        let minted = Generation(m.generation().0 + 1);
        m.on(now, Input::Connected(minted))
    }

    fn go_live(m: &mut Machine, t0: Instant) {
        m.on(t0, Input::Start);
        m.on(t0, Input::Dialed);
        connect(m, t0);
    }

    fn events(acts: &[Action]) -> Vec<&MachineEvent> {
        acts.iter()
            .filter_map(|a| match a {
                Action::Emit(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn start_dials_with_the_connect_budget_attached() {
        let (mut m, t0) = machine();
        let acts = m.on(t0, Input::Start);
        assert_eq!(m.state(), PeerState::Dialing);
        assert_eq!(
            acts,
            vec![Action::Dial {
                deadline: t0 + Duration::from_secs(10)
            }]
        );
    }

    #[test]
    fn reaching_live_mints_the_next_generation() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        assert_eq!(m.state(), PeerState::Dialing);
        m.on(t0, Input::Dialed);
        assert_eq!(m.state(), PeerState::Handshaking);
        assert_eq!(m.generation(), Generation(0));
        let acts = connect(&mut m, t0);
        assert_eq!(m.state(), PeerState::Live);
        assert_eq!(m.generation(), Generation(1));
        assert_eq!(
            events(&acts),
            vec![&MachineEvent::Connected {
                generation: Generation(1)
            }]
        );
    }

    #[test]
    fn unreachable_burns_budget_and_the_schedule_is_500_1000_2000() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);

        let a1 = m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(m.state(), PeerState::Backoff);
        assert_eq!(waits(&a1, t0), vec![Duration::from_millis(500)]);

        m.on(t0, Input::BackoffElapsed);
        let a2 = m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(waits(&a2, t0), vec![Duration::from_millis(1000)]);

        m.on(t0, Input::BackoffElapsed);
        let a3 = m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(waits(&a3, t0), vec![Duration::from_millis(2000)]);
        assert_eq!(m.attempt(), 3);
    }

    #[test]
    fn a_fourth_failure_exhausts_the_three_attempt_budget() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        for _ in 0..3 {
            m.on(t0, Input::ConnectFailed(unreachable()));
            m.on(t0, Input::BackoffElapsed);
        }
        let acts = m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(m.state(), PeerState::GaveUp(GaveUpReason::BudgetExhausted));
        assert!(waits(&acts, t0).is_empty());
        assert!(events(&acts).iter().any(|e| matches!(
            e,
            MachineEvent::GaveUp {
                reason: GaveUpReason::BudgetExhausted
            }
        )));
    }

    #[test]
    fn the_last_failure_still_reports_its_cause() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        for _ in 0..3 {
            m.on(t0, Input::ConnectFailed(unreachable()));
            m.on(t0, Input::BackoffElapsed);
        }
        let acts = m.on(t0, Input::ConnectFailed(unreachable()));
        let reported = events(&acts).into_iter().find_map(|e| match e {
            MachineEvent::ConnectFailed {
                attempt,
                of,
                retry_in,
                ..
            } => Some((*attempt, *of, *retry_in)),
            _ => None,
        });
        assert_eq!(
            reported,
            Some((3, 3, None)),
            "even when the budget runs out, why it could not attach must not be dropped"
        );
    }

    #[test]
    fn rejection_spends_no_budget_and_gives_up_at_once() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::Dialed);
        let acts = m.on(
            t0,
            Input::ConnectFailed(ConnectFailure::Rejected {
                kind: RejectKind::Terminal,
                code: CloseCode::HANDSHAKE_REJECTED,
                reason: "version 3 != 4".into(),
            }),
        );
        assert_eq!(m.state(), PeerState::GaveUp(GaveUpReason::Rejected));
        assert_eq!(m.attempt(), 0, "a reject does not use budget");
        assert!(waits(&acts, t0).is_empty());
        let evs = events(&acts);
        assert!(evs.iter().any(
            |e| matches!(e, MachineEvent::Rejected { reason, .. } if reason.contains("version"))
        ));
        assert!(evs.iter().any(|e| matches!(
            e,
            MachineEvent::GaveUp {
                reason: GaveUpReason::Rejected
            }
        )));
    }

    fn retryable(reason: &str) -> ConnectFailure {
        ConnectFailure::Rejected {
            kind: RejectKind::Retryable,
            code: CloseCode::HANDSHAKE_RETRYABLE,
            reason: reason.into(),
        }
    }

    #[test]
    fn a_retryable_rejection_spends_budget_and_redials_like_unreachability() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::Dialed);
        let acts = m.on(t0, Input::ConnectFailed(retryable("stale token")));
        assert_eq!(m.state(), PeerState::Backoff);
        assert_eq!(m.attempt(), 1, "uses budget");
        assert_eq!(waits(&acts, t0), vec![Duration::from_millis(500)]);
        let evs = events(&acts);
        assert!(
            !evs.iter().any(|e| matches!(
                e,
                MachineEvent::Rejected { .. } | MachineEvent::GaveUp { .. }
            )),
            "a reject that redials does not give up: {evs:?}"
        );
        assert!(evs.iter().any(|e| matches!(
            e,
            MachineEvent::ConnectFailed {
                cause: ConnectFailure::Rejected {
                    kind: RejectKind::Retryable,
                    ..
                },
                retry_in: Some(_),
                ..
            }
        )));
        assert!(matches!(
            m.on(t0 + Duration::from_millis(500), Input::BackoffElapsed)
                .as_slice(),
            [Action::Dial { .. }]
        ));
    }

    #[test]
    fn retryable_rejections_end_in_budget_exhaustion_not_in_a_rejection() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        let mut acts = Vec::new();
        for _ in 0..4 {
            m.on(t0, Input::Dialed);
            acts = m.on(t0, Input::ConnectFailed(retryable("stale token")));
            m.on(t0, Input::BackoffElapsed);
        }
        assert_eq!(m.state(), PeerState::GaveUp(GaveUpReason::BudgetExhausted));
        assert!(events(&acts).iter().any(|e| matches!(
            e,
            MachineEvent::GaveUp {
                reason: GaveUpReason::BudgetExhausted
            }
        )));
    }

    #[test]
    fn both_rejection_paths_mask_the_reason_before_it_leaves_the_machine() {
        let noisy = format!(
            "x\u{1b}]0;pwn\u{7}\n\u{2028}\u{e0041}{}",
            "y".repeat(REASON_MAX_BYTES)
        );
        let reason_of = |kind: RejectKind| {
            let (mut m, t0) = machine();
            m.on(t0, Input::Start);
            m.on(t0, Input::Dialed);
            let acts = m.on(
                t0,
                Input::ConnectFailed(ConnectFailure::Rejected {
                    kind,
                    code: kind.close_code(),
                    reason: noisy.clone(),
                }),
            );
            events(&acts)
                .into_iter()
                .find_map(|e| match e {
                    MachineEvent::Rejected { reason, .. }
                    | MachineEvent::ConnectFailed {
                        cause: ConnectFailure::Rejected { reason, .. },
                        ..
                    } => Some(reason.clone()),
                    _ => None,
                })
                .expect("an event carrying the reject wording")
        };
        for kind in [RejectKind::Terminal, RejectKind::Retryable] {
            assert_eq!(reason_of(kind), mask_reason(&noisy), "{kind:?}");
        }
    }

    #[test]
    fn an_unreachable_message_is_masked_on_every_connect_failed_event() {
        // A failure to connect where a consumer dialer carried the peer's response text — masks both the retry event and the budget-exhausted event.
        let noisy = format!(
            "502 from proxy\r\n\u{2028}\u{e0069}\u{200b}\u{1b}[2J{}",
            "z".repeat(REASON_MAX_BYTES)
        );
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let acts = m.on(
                t0,
                Input::ConnectFailed(ConnectFailure::Unreachable(LinkError::new(noisy.clone()))),
            );
            seen.extend(events(&acts).into_iter().filter_map(|e| match e {
                MachineEvent::ConnectFailed {
                    cause: ConnectFailure::Unreachable(err),
                    retry_in,
                    ..
                } => Some((err.message.clone(), retry_in.is_some())),
                _ => None,
            }));
            m.on(t0, Input::BackoffElapsed);
        }
        assert_eq!(m.state(), PeerState::GaveUp(GaveUpReason::BudgetExhausted));
        assert_eq!(
            seen.iter().map(|(_, retry)| *retry).collect::<Vec<_>>(),
            vec![true, true, true, false]
        );
        for (message, _) in seen {
            assert_eq!(message, mask_reason(&noisy));
        }
    }

    #[test]
    fn rejection_and_unreachability_land_in_different_states_from_the_same_attempt_count() {
        let (mut rejected, t0) = machine();
        rejected.on(t0, Input::Start);
        rejected.on(t0, Input::Dialed);
        rejected.on(
            t0,
            Input::ConnectFailed(ConnectFailure::Rejected {
                kind: RejectKind::Terminal,
                code: CloseCode::HANDSHAKE_REJECTED,
                reason: "no".into(),
            }),
        );

        let (mut unreach, _) = machine();
        unreach.on(t0, Input::Start);
        unreach.on(t0, Input::ConnectFailed(unreachable()));

        assert_eq!(rejected.state(), PeerState::GaveUp(GaveUpReason::Rejected));
        assert_eq!(unreach.state(), PeerState::Backoff);
    }

    #[test]
    fn losing_a_live_link_fails_the_waiters_and_retries() {
        let (mut m, t0) = machine();
        go_live(&mut m, t0);
        let acts = m.on(t0, Input::LinkLost(DisconnectCause::Idle));
        assert_eq!(m.state(), PeerState::Backoff);
        assert_eq!(
            acts.first(),
            Some(&Action::FailPending(DisconnectCause::Idle)),
            "wakes the waiters first"
        );
        assert!(acts.contains(&Action::DropLink {
            code: CloseCode::KEEPALIVE_TIMEOUT
        }));
        assert_eq!(
            events(&acts),
            vec![&MachineEvent::Disconnected {
                generation: Generation(1),
                cause: DisconnectCause::Idle
            }]
        );
        assert_eq!(waits(&acts, t0), vec![Duration::from_millis(500)]);
    }

    // ── N8: the budget fills by 「it lasted」, not by 「it connected」 ──
    #[test]
    fn a_connection_that_holds_for_the_dwell_refills_the_budget() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::ConnectFailed(unreachable()));
        m.on(t0, Input::BackoffElapsed);
        m.on(t0, Input::Dialed);
        connect(&mut m, t0);
        assert_eq!(
            m.attempt(),
            0,
            "★once attached, the 「cannot connect」 budget refills★"
        );

        let held = t0 + Policy::default().live_dwell;
        let acts = m.on(held, Input::LinkLost(DisconnectCause::PeerClosed));
        assert_eq!(
            m.flaps(),
            0,
            "a connection that lasted long clears the 「drops quickly」 record"
        );
        assert_eq!(waits(&acts, held), vec![Duration::from_millis(500)]);
    }

    #[test]
    fn a_flapping_peer_burns_its_budget_and_reaches_gave_up() {
        let (mut m, t0) = machine();
        let mut now = t0;
        m.on(now, Input::Start);
        // Repeats disconnecting as soon as it connects — never once fills the dwell.
        for flap in 1..=3u32 {
            m.on(now, Input::Dialed);
            connect(&mut m, now);
            assert_eq!(m.state(), PeerState::Live, "flap={flap}");
            now += Duration::from_millis(10);
            m.on(now, Input::LinkLost(DisconnectCause::PeerClosed));
            assert_eq!(m.flaps(), flap);
            if flap < 3 {
                assert_eq!(
                    m.state(),
                    PeerState::Backoff,
                    "★must try retrying before giving up★"
                );
                m.on(now, Input::BackoffElapsed);
            }
        }
        assert_eq!(
            m.state(),
            PeerState::GaveUp(GaveUpReason::BudgetExhausted),
            "★if this is not reached, the popup of ADR-0180 decision 7 never shows★"
        );
    }

    // ── B4: a peer that could not connect for a long time and finally connected must be tried once more ──
    #[test]
    fn a_peer_that_reconnected_after_a_long_outage_still_gets_a_retry() {
        let (mut m, t0) = machine();
        let mut now = t0;
        m.on(now, Input::Start);
        // The daemon restart is long and burns the whole 「cannot connect」 budget.
        for _ in 0..3 {
            m.on(now, Input::ConnectFailed(unreachable()));
            assert_eq!(m.state(), PeerState::Backoff);
            m.on(now, Input::BackoffElapsed);
        }
        assert_eq!(m.attempt(), 3);
        // Then it finally connects.
        m.on(now, Input::Dialed);
        connect(&mut m, now);
        assert_eq!(m.state(), PeerState::Live);
        assert_eq!(
            m.attempt(),
            0,
            "once attached, the 「cannot connect」 budget refills"
        );

        // It fails to fill dwell (30s) and disconnects once.
        now += Duration::from_secs(10);
        let acts = m.on(now, Input::LinkLost(DisconnectCause::PeerClosed));
        assert_eq!(
            m.state(),
            PeerState::Backoff,
            "★one more dial would attach — giving up here would show the popup in a state not entitled to it★"
        );
        assert_eq!(waits(&acts, now), vec![Duration::from_millis(500)]);
    }

    #[test]
    fn a_short_lived_connection_does_not_refill_the_budget() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::ConnectFailed(unreachable()));
        m.on(t0, Input::BackoffElapsed);
        m.on(t0, Input::Dialed);
        connect(&mut m, t0);
        let brief = t0 + Duration::from_secs(1);
        m.on(brief, Input::LinkLost(DisconnectCause::PeerClosed));
        assert_eq!(
            m.flaps(),
            1,
            "a 1-second connection counts as 「drops quickly」"
        );
    }

    // ── C1: whichever branch drops the connection, wake the waiters ──
    #[test]
    fn every_branch_that_abandons_a_link_wakes_the_waiters() {
        let abandons = [
            Input::Close,
            Input::ReconnectNow,
            Input::LinkLost(DisconnectCause::Idle),
            Input::ConnectFailed(ConnectFailure::Rejected {
                kind: RejectKind::Terminal,
                code: CloseCode::HANDSHAKE_REJECTED,
                reason: "no".into(),
            }),
        ];
        for input in abandons {
            let (mut m, t0) = machine();
            m.on(t0, Input::Start);
            m.on(t0, Input::Dialed);
            if !matches!(input, Input::ConnectFailed(_)) {
                connect(&mut m, t0);
            }
            let acts = m.on(t0, input.clone());
            assert!(
                acts.iter().any(|a| matches!(a, Action::FailPending(_))),
                "{input:?} leaves the waiters abandoned"
            );
        }
    }

    #[test]
    fn reconnect_now_from_live_says_so_before_it_redials() {
        let (mut m, t0) = machine();
        go_live(&mut m, t0);
        let acts = m.on(t0, Input::ReconnectNow);
        assert_eq!(
            acts.first(),
            Some(&Action::FailPending(DisconnectCause::Explicit)),
            "waking the waiters must come before closing the link for the reason to be current"
        );
        assert!(events(&acts).iter().any(|e| matches!(
            e,
            MachineEvent::Disconnected {
                cause: DisconnectCause::Explicit,
                ..
            }
        )));
        assert_eq!(m.state(), PeerState::Dialing);
    }

    /// Live, then lost at once (a flap), then a failed redial: `Backoff` with both budget axes in use.
    fn bruised(m: &mut Machine, t0: Instant) {
        go_live(m, t0);
        m.on(t0, Input::LinkLost(DisconnectCause::ReadFailed));
        m.on(t0, Input::BackoffElapsed);
        m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(m.state(), PeerState::Backoff);
        assert_eq!((m.attempt(), m.flaps()), (2, 1));
    }

    #[test]
    fn reconnect_if_waiting_dials_at_once_from_a_backoff_and_resets_only_the_retry_budget() {
        let (mut m, t0) = machine();
        bruised(&mut m, t0);
        let acts = m.on(t0, Input::ReconnectIfWaiting);
        assert_eq!(
            acts,
            vec![Action::Dial {
                deadline: t0 + Duration::from_secs(10)
            }],
            "no waiter to fail and no link to drop in a backoff"
        );
        assert_eq!(m.state(), PeerState::Dialing);
        assert_eq!(m.attempt(), 0);
        assert_eq!(m.flaps(), 1, "a network change is no user's retry");
        let next = m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(
            waits(&next, t0),
            vec![Duration::from_millis(500)],
            "the next backoff starts over from the base"
        );
    }

    #[test]
    fn reconnect_if_waiting_changes_nothing_outside_a_backoff() {
        let t0 = Instant::now();
        let dialing = |m: &mut Machine| {
            bruised(m, t0);
            m.on(t0, Input::BackoffElapsed);
        };
        let handshaking = |m: &mut Machine| {
            dialing(m);
            m.on(t0, Input::Dialed);
        };
        let live = |m: &mut Machine| {
            handshaking(m);
            connect(m, t0);
        };
        let gave_up = |m: &mut Machine| {
            handshaking(m);
            m.on(
                t0,
                Input::ConnectFailed(ConnectFailure::Rejected {
                    kind: RejectKind::Terminal,
                    code: CloseCode::HANDSHAKE_REJECTED,
                    reason: "not paired".into(),
                }),
            );
        };
        let cases: [(&str, PeerState, &dyn Fn(&mut Machine)); 5] = [
            ("idle", PeerState::Idle, &|_| {}),
            ("dialing", PeerState::Dialing, &dialing),
            ("handshaking", PeerState::Handshaking, &handshaking),
            ("live", PeerState::Live, &live),
            (
                "gave up",
                PeerState::GaveUp(GaveUpReason::Rejected),
                &gave_up,
            ),
        ];
        for (name, state, setup) in cases {
            let mut m = Machine::new(policy(), 0, t0, 0);
            setup(&mut m);
            assert_eq!(m.state(), state, "{name}");
            if name != "idle" {
                assert_eq!(m.flaps(), 1, "{name}: a budget in use");
            }
            let before = (m.state(), m.attempt(), m.flaps(), m.generation());
            let acts = m.on(t0 + Duration::from_secs(1), Input::ReconnectIfWaiting);
            assert!(acts.is_empty(), "{name}: {acts:?}");
            assert_eq!(
                (m.state(), m.attempt(), m.flaps(), m.generation()),
                before,
                "{name}"
            );
        }
    }

    #[test]
    fn reconnect_unless_live_restarts_what_is_trying_and_cuts_only_the_stale_link() {
        let t0 = Instant::now();
        let restart = |setup: &dyn Fn(&mut Machine), stale| {
            let mut m = Machine::new(policy(), 0, t0, 0);
            setup(&mut m);
            let before = m.state();
            let acts = m.on(t0, Input::ReconnectUnlessLive { stale });
            (before, acts, m)
        };
        let backoff = |m: &mut Machine| bruised(m, t0);
        let dialing = |m: &mut Machine| {
            bruised(m, t0);
            m.on(t0, Input::BackoffElapsed);
        };
        let handshaking = |m: &mut Machine| {
            dialing(m);
            m.on(t0, Input::Dialed);
        };
        for (state, setup) in [
            (PeerState::Backoff, &backoff as &dyn Fn(&mut Machine)),
            (PeerState::Dialing, &dialing),
            (PeerState::Handshaking, &handshaking),
        ] {
            let (before, acts, m) = restart(setup, None);
            assert_eq!(before, state);
            assert!(
                matches!(acts.last(), Some(Action::Dial { .. })),
                "{state:?}"
            );
            assert_eq!((m.state(), m.attempt()), (PeerState::Dialing, 0));
        }

        let live = |m: &mut Machine| go_live(m, t0);
        for stale in [None, Some(Generation(2))] {
            let (_, acts, m) = restart(&live, stale);
            assert!(acts.is_empty() && m.state() == PeerState::Live, "{stale:?}");
        }
        let (_, acts, m) = restart(&live, Some(Generation(1)));
        assert!(
            matches!(
                acts.as_slice(),
                [
                    Action::FailPending(DisconnectCause::Explicit),
                    Action::Emit(MachineEvent::Disconnected { .. }),
                    Action::AbortLink { .. },
                    Action::Dial { .. },
                ]
            ),
            "{acts:?}"
        );
        assert_eq!(m.state(), PeerState::Dialing);

        let refused = |m: &mut Machine| {
            handshaking(m);
            m.on(
                t0,
                Input::ConnectFailed(ConnectFailure::Rejected {
                    kind: RejectKind::Terminal,
                    code: CloseCode::NOT_ADDED,
                    reason: "not added".into(),
                }),
            );
        };
        let (before, acts, m) = restart(&refused, None);
        assert_eq!(before, PeerState::GaveUp(GaveUpReason::Rejected));
        assert!(acts.is_empty() && m.state() == before);
    }

    // ── D1: the generation is not built by the machine but assigned to it ──
    #[test]
    fn the_machine_adopts_the_generation_it_is_handed() {
        let t0 = Instant::now();
        let mut m = Machine::new(policy(), 0, t0, 40);
        assert_eq!(
            m.generation(),
            Generation(40),
            "the floor value is the first reported value"
        );
        m.on(t0, Input::Start);
        m.on(t0, Input::Dialed);
        let acts = m.on(t0, Input::Connected(Generation(41)));
        assert_eq!(m.generation(), Generation(41));
        assert_eq!(
            events(&acts),
            vec![&MachineEvent::Connected {
                generation: Generation(41)
            }],
            "★if the machine did +1 on its own, two supervisors with the same label would emit the same number★"
        );
    }

    #[test]
    fn reconnect_now_clears_the_budget_from_a_gave_up_state() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        for _ in 0..3 {
            m.on(t0, Input::ConnectFailed(unreachable()));
            m.on(t0, Input::BackoffElapsed);
        }
        m.on(t0, Input::ConnectFailed(unreachable()));
        assert!(m.state().is_terminal());

        let acts = m.on(t0, Input::ReconnectNow);
        assert_eq!(m.state(), PeerState::Dialing);
        assert_eq!(m.attempt(), 0);
        assert!(acts.contains(&Action::Dial {
            deadline: t0 + Duration::from_secs(10)
        }));
    }

    #[test]
    fn reconnect_now_also_works_out_of_a_rejection() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::Dialed);
        m.on(
            t0,
            Input::ConnectFailed(ConnectFailure::Rejected {
                kind: RejectKind::Terminal,
                code: CloseCode::HANDSHAKE_REJECTED,
                reason: "no".into(),
            }),
        );
        m.on(t0, Input::ReconnectNow);
        assert_eq!(m.state(), PeerState::Dialing);
    }

    #[test]
    fn close_is_final_and_swallows_everything_after_it() {
        let (mut m, t0) = machine();
        go_live(&mut m, t0);
        let acts = m.on(t0, Input::Close);
        assert_eq!(m.state(), PeerState::Closed);
        assert!(acts.contains(&Action::FailPending(DisconnectCause::Explicit)));

        assert!(m.on(t0, Input::ReconnectNow).is_empty());
        assert!(m.on(t0, Input::Start).is_empty());
        assert!(m.on(t0, Input::Connected(Generation(1))).is_empty());
        assert_eq!(m.state(), PeerState::Closed);
    }

    #[test]
    fn closing_before_ever_being_live_emits_no_disconnect() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        let acts = m.on(t0, Input::Close);
        assert!(events(&acts).is_empty());
    }

    #[test]
    fn inputs_that_do_not_belong_to_the_current_state_are_ignored() {
        let (mut m, t0) = machine();
        assert!(m.on(t0, Input::Dialed).is_empty());
        assert!(m.on(t0, Input::Connected(Generation(1))).is_empty());
        assert!(m.on(t0, Input::BackoffElapsed).is_empty());
        assert!(m.on(t0, Input::LinkLost(DisconnectCause::Idle)).is_empty());
        assert_eq!(m.state(), PeerState::Idle);
    }

    #[test]
    fn backoff_is_capped_and_jitter_stays_inside_its_band() {
        let t0 = Instant::now();
        let policy = Policy {
            reconnect: crate::policy::ReconnectPolicy {
                max_attempts: 40,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut m = Machine::new(policy.clone(), 0xDEAD_BEEF, t0, 0);
        m.on(t0, Input::Start);
        let mut seen = Vec::new();
        for step in 0..40u32 {
            let now = t0 + Duration::from_millis(step as u64);
            let acts = m.on(now, Input::ConnectFailed(unreachable()));
            for w in waits(&acts, now) {
                seen.push(w);
            }
            m.on(now, Input::BackoffElapsed);
        }
        assert_eq!(seen.len(), 40);
        for w in &seen {
            assert!(*w <= policy.reconnect.cap, "{w:?}");
        }
        assert!(seen[20] >= policy.reconnect.cap.mul_f64(0.8));
    }

    #[test]
    fn the_handshake_inherits_the_deadline_the_dial_was_given() {
        let (mut m, t0) = machine();
        let dial = m.on(t0, Input::Start);
        let deadline = match dial.as_slice() {
            [Action::Dial { deadline }] => *deadline,
            other => panic!("{other:?}"),
        };
        let shake = m.on(t0 + Duration::from_secs(3), Input::Dialed);
        assert_eq!(shake, vec![Action::Handshake { deadline }]);
    }

    #[test]
    fn a_dial_that_never_lands_never_reaches_the_handshake() {
        let (mut m, t0) = machine();
        m.on(t0, Input::Start);
        m.on(t0, Input::ConnectFailed(unreachable()));
        assert_eq!(m.state(), PeerState::Backoff);
        assert!(m.on(t0, Input::Connected(Generation(1))).is_empty());
    }

    #[test]
    fn different_peers_get_different_jitter_from_the_same_instant() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_nanos(123_456);
        let mut a = Machine::new(Policy::default(), 1, t0, 0);
        let mut b = Machine::new(Policy::default(), 2, t0, 0);
        a.on(t0, Input::Start);
        b.on(t0, Input::Start);
        let wa = waits(&a.on(now, Input::ConnectFailed(unreachable())), now);
        let wb = waits(&b.on(now, Input::ConnectFailed(unreachable())), now);
        assert_ne!(wa, wb);
    }
}
