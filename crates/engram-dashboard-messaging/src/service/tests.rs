use super::addressing::{
    build_to_attr, resolve_token, AddressToken, Addressing, Resolution, ResolvedRecipient,
};
use super::contracts::{
    log_contract_retirements, open_reservation, retirement_reports, Reservation, RetirementLog,
};
use super::hints::park_hint_busy;
use super::notices::NOTICE_SENDER_LABEL;
use super::parking::{park_into, ParkPayload, ParkRequest, ParkSideEffects, PARK_PAYLOAD_VERSION};
use super::remote::clip_reason;
use super::*;
use crate::envelope::{DeliveryObservation, Entrance, EnvelopeFormat};
use crate::ledger::OpenOutcome;
use crate::mailbox::ParkKind;
use crate::tid;
use crate::SenderIdentity;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

/// Delivery observation is a no-op here — production has no observer installed either; asserting observation records is the daemon integration harness's job (ADR-0088).
struct FakeControlPlane;
impl ControlPlanePort for FakeControlPlane {
    fn envelope_format(&self) -> EnvelopeFormat {
        EnvelopeFormat::default()
    }
    fn record_delivery(&self, _obs: DeliveryObservation) {}
}

struct FakeDeliveryPort {
    /// ★Why an Arc★: the test clones the handle and swaps the roster **during inject** (inside `on_inject`) to reproduce the TOCTOU "recipient restarted after the snapshot, before the write"
    ///   deterministically (capturing the port in the hook would be a self-referential cycle).
    roster: Arc<StdMutex<Vec<LiveAgent>>>,
    injected: StdMutex<Vec<(PeerId, Vec<u8>)>>,
    call_count: StdMutex<usize>,
    fail_at_call: StdMutex<Vec<usize>>,
    /// ★Why an Arc, not a Box★: injection can happen again inside the hook (e.g. a deferred flush echoes and delivers on the spot); calling a Box under a lock guard would re-enter this
    ///   non-reentrant mutex and **deadlock**, so it is a cloneable Arc called with the lock released.
    on_inject: StdMutex<Option<Arc<dyn Fn(usize) + Send + Sync>>>,
    /// The live_agents lookup count — the axis the "one snapshot per send" (ADR-0111 decision 2) regression counts (fix 8).
    roster_calls: StdMutex<usize>,
    /// Once set, it returns this roster from **after the first lookup** — for reproducing finding 3 TOCTOU self-heal.
    roster_after_first: StdMutex<Option<Vec<LiveAgent>>>,
    /// ★One-shot roster lookup hook (reproduces the fix 5 race)★ — used once and emptied, so a send made inside the hook does not recurse.
    on_roster: StdMutex<Option<Box<dyn Fn() + Send>>>,
    /// ★The asleep (id, name) list (profile exists, no session — spec §5 branch 3)★. Duplicates are not folded (two of one name = same name in the asleep layer).
    dormant: StdMutex<Vec<DormantAgent>>,
    /// ★The ids for which `is_agent_live` returns true (delete-cleanup gate scenario — review fix D1)★: simulates cases not caught by name (terminal-mode session, renamed profile).
    /// ★Scripted separately from the roster (intended)★: the gate asks with that narrow verb; deriving it from the roster would make the fake build the wiring itself and hide the real one.
    live_ids: StdMutex<Vec<PeerId>>,
    /// The listed PCs and their directory copies handed out in the snapshot (S37 remote branch).
    pcs: StdMutex<Vec<RemotePc>>,
}

impl FakeDeliveryPort {
    fn new() -> Self {
        Self {
            roster: Arc::new(StdMutex::new(Vec::new())),
            injected: StdMutex::new(Vec::new()),
            call_count: StdMutex::new(0),
            fail_at_call: StdMutex::new(Vec::new()),
            on_inject: StdMutex::new(None),
            roster_calls: StdMutex::new(0),
            roster_after_first: StdMutex::new(None),
            on_roster: StdMutex::new(None),
            dormant: StdMutex::new(Vec::new()),
            live_ids: StdMutex::new(Vec::new()),
            pcs: StdMutex::new(Vec::new()),
        }
    }
    fn set_pcs(&self, pcs: Vec<RemotePc>) {
        *self.pcs.lock().unwrap() = pcs;
    }
    /// Puts `tid(name)` as the id per name — launching `live` with the same name means that agent woke up.
    fn set_dormant(&self, names: &[&str]) {
        *self.dormant.lock().unwrap() = names
            .iter()
            .map(|n| DormantAgent {
                id: tid(n),
                name: n.to_string(),
            })
            .collect();
    }
    /// For when the id must be chosen directly, like same-name twins.
    fn set_dormant_agents(&self, agents: &[(PeerId, &str)]) {
        *self.dormant.lock().unwrap() = agents
            .iter()
            .map(|(id, n)| DormantAgent {
                id: *id,
                name: n.to_string(),
            })
            .collect();
    }
    fn set_live_ids(&self, ids: &[PeerId]) {
        *self.live_ids.lock().unwrap() = ids.to_vec();
    }
    fn arm_on_next_roster(&self, f: Box<dyn Fn() + Send>) {
        *self.on_roster.lock().unwrap() = Some(f);
    }
    fn roster_call_count(&self) -> usize {
        *self.roster_calls.lock().unwrap()
    }
    fn set_roster(&self, roster: Vec<LiveAgent>) {
        *self.roster.lock().unwrap() = roster;
    }
    /// Unlike `live_agents` it does not touch the call counter or hook — an injection-boundary decision, not a roster **lookup** (production also reads the session map directly).
    fn effective_roster(&self) -> Vec<LiveAgent> {
        match self.roster_after_first.lock().unwrap().as_ref() {
            Some(r) => r.clone(),
            None => self.roster.lock().unwrap().clone(),
        }
    }
    /// Returns Err at the given inject call indexes (0-based).
    fn fail_at(&self, indices: &[usize]) {
        *self.fail_at_call.lock().unwrap() = indices.to_vec();
    }
    fn set_on_inject(&self, f: Arc<dyn Fn(usize) + Send + Sync>) {
        *self.on_inject.lock().unwrap() = Some(f);
    }
    fn roster_calls(&self) -> usize {
        *self.roster_calls.lock().unwrap()
    }
    fn injected_bodies(&self) -> Vec<String> {
        self.injected
            .lock()
            .unwrap()
            .iter()
            .map(|(_, b)| String::from_utf8_lossy(b).to_string())
            .collect()
    }
    fn injected_targets(&self) -> Vec<PeerId> {
        self.injected
            .lock()
            .unwrap()
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }
}

impl FakeDeliveryPort {
    fn inject_inner(
        &self,
        to_id: PeerId,
        expected: u32,
        bytes: &[u8],
    ) -> Result<InjectReceipt, InjectError> {
        let idx = {
            let mut c = self.call_count.lock().unwrap();
            let i = *c;
            *c += 1;
            i
        };
        let hook = self.on_inject.lock().unwrap().clone();
        if let Some(f) = hook {
            f(idx);
        }
        let now_epoch = self
            .effective_roster()
            .iter()
            .find(|a| a.id == to_id)
            .map(|a| a.epoch);
        match now_epoch {
            None => return Err(InjectError::Failed(format!("no session for {to_id}"))),
            Some(epoch) if epoch != expected => return Err(InjectError::Replaced),
            Some(_) => {}
        }
        if self.fail_at_call.lock().unwrap().contains(&idx) {
            return Err(InjectError::Failed("fake inject fail".to_string()));
        }
        self.injected.lock().unwrap().push((to_id, bytes.to_vec()));
        Ok(InjectReceipt {
            bytes_requested: bytes.len(),
            bytes_written: bytes.len(),
            msg_uuid: uuid::Uuid::new_v4(),
            epoch: expected,
        })
    }
}

impl DeliveryPort for FakeDeliveryPort {
    fn inject(
        &self,
        to_id: PeerId,
        epoch: u32,
        bytes: &[u8],
    ) -> Result<InjectReceipt, InjectError> {
        self.inject_inner(to_id, epoch, bytes)
    }

    fn live_agents(&self) -> Vec<LiveAgent> {
        let call = {
            let mut c = self.roster_calls.lock().unwrap();
            let i = *c;
            *c += 1;
            i
        };
        let hook = self.on_roster.lock().unwrap().take();
        if let Some(f) = hook {
            f();
        }
        if call >= 1 {
            if let Some(r) = self.roster_after_first.lock().unwrap().as_ref() {
                return r.clone();
            }
        }
        self.roster.lock().unwrap().clone()
    }
    /// ★The entrance decision-source snapshot (ADR-0116)★ — mirrors the production adapter: `roster` is the same value as `live_agents()` (predicate = state only), `dormant` a separate source.
    ///   Reading `self.roster` directly would not raise the lookup counter and blind the "one snapshot per send" regression.
    fn addressing_sources(&self) -> AddressingSources {
        AddressingSources {
            roster: self.live_agents(),
            dormant: self.dormant.lock().unwrap().clone(),
            pcs: self.pcs.lock().unwrap().clone(),
        }
    }

    fn is_agent_live(&self, id: PeerId) -> bool {
        self.live_ids.lock().unwrap().contains(&id)
    }
}

/// ★Replier identity (A6)★ — a reply must be sent with that recipient's own identity to close its own contract (id-first matching, ledger `close_on_reply`); a fixed `ident()` leaned on
///   name matching, which was a path that closed someone else's contract.
fn reply_from(id: PeerId) -> SenderIdentity {
    SenderIdentity {
        peer_id: id,
        epoch: 0,
        node: None,
    }
}

/// The sender must also be in the roster for the `@all` exclusion rule to apply.
fn live_sender(name: &str) -> (SenderIdentity, LiveAgent) {
    let (id, agent) = live(name);
    (
        SenderIdentity {
            peer_id: id,
            epoch: agent.epoch,
            node: None,
        },
        agent,
    )
}

/// ★Test-only single-recipient shim★ — folds the 1-row `handle_send` response into the old outcome vocabulary so the existing "1 recipient" regression tests (parking, flush, gate, contract) survive the
///   ADR-0111 overhaul. ★It does not hide★: absence, duplicate name and mailbox full are now row failures → `Err(SendFail::…)`, so a test expecting "park if absent" still fails.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SendOutcome {
    Delivered,
    Parked { hint: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SendFail {
    Row(FailCode),
    Reject(SendReject),
}

impl MessagingService {
    #[allow(clippy::too_many_arguments)]
    fn handle_single_send(
        &self,
        msg_id: &str,
        from: SenderIdentity,
        sender_name: &str,
        to: &str,
        body: &str,
        entrance: Entrance,
        meta: &SendMeta,
    ) -> Result<SendOutcome, SendFail> {
        let rows = self
            .handle_send(
                msg_id,
                from,
                sender_name,
                &[to.to_string()],
                body,
                entrance,
                meta,
            )
            .map_err(SendFail::Reject)?;
        assert_eq!(rows.len(), 1, "a single-recipient send has exactly 1 row");
        let row = &rows[0];
        match row.status {
            SendStatus::Delivered => Ok(SendOutcome::Delivered),
            SendStatus::Pending => Ok(SendOutcome::Parked {
                hint: row.hint.clone().unwrap_or_default(),
            }),
            SendStatus::Failed => Err(SendFail::Row(
                row.code.expect("a failure row requires code"),
            )),
        }
    }
}

impl MessagingService {
    /// ★Legacy parking seam (test-only)★ — creates the **state** "mail is queued for that name". Absence is now a failure row (ADR-0111 decision 1), so the old absent-parking entry is gone; those tests
    ///   subject the queue's behavior (flush order, gate, TTL, re-parking, in-flight accounting), so only the entry is replaced and everything after it runs the real code.
    /// ★It does not obscure "absence is failure"★: that contract is covered by the tests calling `handle_send` directly (absence → failure row + no parking record).
    #[allow(clippy::too_many_arguments)]
    fn park_absent_for_test(
        &self,
        msg_id: &str,
        from: SenderIdentity,
        sender_name: &str,
        to: &str,
        body: &str,
        entrance: Entrance,
        meta: &SendMeta,
    ) -> Result<SendOutcome, SendFail> {
        // First through the same wiring guard as production (the bypass does not loosen that contract).
        debug_assert!(
            !(meta.request && meta.reply_to.is_some()),
            "ingress is the only validator — request and reply_to are mutually exclusive (spec §6)"
        );
        debug_assert!(
            meta.to_attr.is_none(),
            "the envelope to is fixed once by handle_send after the acceptance decision of every recipient (spec §1)"
        );
        // ★Look at the roster **first** (load-bearing)★: running the production path then reverting on the failure row would leave the bounce's ledger terminal (`failed`) overlapping the queue item
        //   (a lookup would return 2 rows). Bypass the entry only when absence is certain.
        let live_only = AddressingSources {
            roster: self.port.live_agents(),
            dormant: Vec::new(),
            pcs: Vec::new(),
        };
        let absent = !matches!(
            resolve_token(to, &live_only, ResolveScope::All),
            Resolution::Live(_)
        );
        match absent {
            true => {
                // The id collision check is at the production place (first side-effect point) — the bypass is also a zero-side-effect bounce.
                {
                    let st = self.state.lock().expect("messaging state poisoned");
                    if st.ledger.msg_id_in_use(msg_id) {
                        return Err(SendFail::Reject(SendReject::IdCollision));
                    }
                }
                // The old absent parking opened a contract too (spec §3); opened here to keep the tests on that axis (overdue notice, outstanding lookup) alive.
                if meta.request {
                    let mut st = self.state.lock().expect("messaging state poisoned");
                    let reply_by = meta.reply_by.zip(meta.reply_by_raw.clone());
                    // ★Always hand the retirement mark to commit★: otherwise the marked victim stays in the list (ledger `occupies_slot`) and the limit is never reached — the cap fixture loops forever (as `commit_contract`).
                    // ★Receiving id = `tid(to)`★ — an agent later launched as `live(to)` with the same name is that absent recipient itself (`live` doc; same as the asleep id in production).
                    let to_id = tid(to);
                    let retired = match st.ledger.open_request(
                        msg_id,
                        sender_name,
                        from.peer_id,
                        to,
                        to_id,
                        reply_by,
                        Instant::now(),
                    ) {
                        OpenOutcome::OpenedAfterMarking(rc) => Some(rc),
                        OpenOutcome::Full => return Err(SendFail::Row(FailCode::RequestCapacity)),
                        _ => None,
                    };
                    st.ledger.commit_open(
                        Some((msg_id, to_id)),
                        retired
                            .as_ref()
                            .map(|r| (r.request_id.as_str(), r.recipient_id)),
                    );
                }
                let mut effects = ParkSideEffects::default();
                {
                    let mut st = self.state.lock().expect("messaging state poisoned");
                    park_into(
                        &mut st,
                        ParkRequest {
                            msg_id,
                            sender_name,
                            from,
                            entrance,
                            recipient: tid(to),
                            recipient_name: to,
                            body,
                            kind: ParkKind::Message,
                            meta,
                            expected_rows: 1,
                        },
                        Instant::now(),
                        &mut effects,
                    )
                    .map_err(|_| SendFail::Row(FailCode::MailboxFull))?;
                }
                effects.log(to);
                if let Some(in_reply_to) = &meta.reply_to {
                    self.close_reply_contract(in_reply_to, sender_name, from.peer_id);
                }
                Ok(SendOutcome::Parked {
                    hint: format!("(legacy park seam) queued for '{to}'"),
                })
            }
            false => self.handle_single_send(msg_id, from, sender_name, to, body, entrance, meta),
        }
    }
}

fn svc() -> (Arc<MessagingService>, Arc<FakeDeliveryPort>) {
    let port = Arc::new(FakeDeliveryPort::new());
    let registry = Arc::new(FakeControlPlane);
    let svc = Arc::new(MessagingService::new(port.clone(), registry));
    (svc, port)
}

fn ident() -> SenderIdentity {
    SenderIdentity {
        peer_id: PeerId::new_v4(),
        epoch: 0,
        node: None,
    }
}

/// A live agent — id is `tid(name)`, so the same name again is the **same agent** (restarted, woke from asleep). For distinct same-name agents use `live_distinct` (ADR-0309 — the mail key is an id; mixing
///   the two folds the test into one entity and it passes vacuously).
fn live(name: &str) -> (PeerId, LiveAgent) {
    live_with_id(tid(name), name)
}

/// A live agent — random id. For same-name twins · 「a different agent with the same name」 scenarios.
fn live_distinct(name: &str) -> (PeerId, LiveAgent) {
    live_with_id(PeerId::new_v4(), name)
}

fn live_with_id(id: PeerId, name: &str) -> (PeerId, LiveAgent) {
    (
        id,
        LiveAgent {
            id,
            name: name.to_string(),
            epoch: 0,
            turn_signal: true,
        },
    )
}

/// The `live_distinct` version of `live_sender`.
fn live_sender_distinct(name: &str) -> (SenderIdentity, LiveAgent) {
    let (id, agent) = live_distinct(name);
    (
        SenderIdentity {
            peer_id: id,
            epoch: agent.epoch,
            node: None,
        },
        agent,
    )
}

/// ★A live agent with no turn signal (terminal/console — ADR-0116 decision 7)★ — **in** the roster (membership is not a condition), injected immediately unless it starts (ADR-0590).
fn live_no_turn_signal(name: &str) -> (PeerId, LiveAgent) {
    let (id, mut a) = live(name);
    a.turn_signal = false;
    (id, a)
}

// ── C2 idle gate test harness ─────────────────────────────────────────────────
struct FakeGate {
    busy: StdMutex<std::collections::HashSet<(PeerId, u32)>>,
    calls: StdMutex<usize>,
    idle_after_call: StdMutex<Option<usize>>,
}
impl FakeGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            busy: StdMutex::new(std::collections::HashSet::new()),
            calls: StdMutex::new(0),
            idle_after_call: StdMutex::new(None),
        })
    }
    fn set_busy(&self, id: PeerId, epoch: u32) {
        self.busy.lock().unwrap().insert((id, epoch));
    }
    fn clear(&self) {
        self.busy.lock().unwrap().clear();
    }
    /// Answers busy only until the first `n` lookups and idle after that (= the situation where the turn ended in the meantime).
    fn arm_idle_after_call(&self, n: usize) {
        *self.idle_after_call.lock().unwrap() = Some(n);
    }
    fn call_count(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}
impl super::super::busy::BusyGate for FakeGate {
    fn is_busy(&self, id: PeerId, epoch: u32) -> bool {
        let idx = {
            let mut c = self.calls.lock().unwrap();
            let i = *c;
            *c += 1;
            i
        };
        if let Some(n) = *self.idle_after_call.lock().unwrap() {
            if idx >= n {
                return false;
            }
        }
        self.busy.lock().unwrap().contains(&(id, epoch))
    }

    /// This gate scripts turns only; the start of a program is scripted with `ScriptedTurnFacts`.
    fn starting(&self, _id: PeerId, _epoch: u32) -> bool {
        false
    }
}

/// ★Doorbell unwired (C2)★ = the inline flush fallback (FlushTrigger comment) — synchronous self-healing keeps assertions deterministic; the doorbell wiring itself is `svc_gated_with_doorbell`.
fn svc_gated() -> (Arc<MessagingService>, Arc<FakeDeliveryPort>, Arc<FakeGate>) {
    let port = Arc::new(FakeDeliveryPort::new());
    let gate = FakeGate::new();
    let registry = Arc::new(FakeControlPlane);
    let svc = Arc::new(MessagingService::new_gated(
        port.clone(),
        registry,
        gate.clone(),
    ));
    (svc, port, gate)
}

/// Simulates the production shape that **hands flush to another thread** — nobody consumes here, so "no injection on the sending thread" can be asserted.
struct FakeTrigger {
    seen: StdMutex<Vec<PeerId>>,
}
impl FakeTrigger {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            seen: StdMutex::new(Vec::new()),
        })
    }
    fn seen(&self) -> Vec<PeerId> {
        self.seen.lock().unwrap().clone()
    }
    /// Per-section assertions — take out and empty so earlier sections' doorbells do not mix in.
    fn take(&self) -> Vec<PeerId> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}
impl FlushTrigger for FakeTrigger {
    fn request_flush(&self, id: PeerId) {
        self.seen.lock().unwrap().push(id);
    }
}

/// Gate + **doorbell** wired assembly (a production mirror — fix 11).
fn svc_gated_with_doorbell() -> (
    Arc<MessagingService>,
    Arc<FakeDeliveryPort>,
    Arc<FakeGate>,
    Arc<FakeTrigger>,
) {
    let port = Arc::new(FakeDeliveryPort::new());
    let gate = FakeGate::new();
    let bell = FakeTrigger::new();
    let registry = Arc::new(FakeControlPlane);
    let svc = Arc::new(
        MessagingService::new_gated(port.clone(), registry, gate.clone())
            .with_flush_trigger(bell.clone()),
    );
    (svc, port, gate, bell)
}

#[test]
fn deliver_ok_marks_delivered_and_injects_wrapped() {
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("no reject");
    assert_eq!(out, SendOutcome::Delivered);
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Delivered],
        "immediate inject = delivered (ADR-0104)"
    );
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="bob">hi</message>"#.to_string()],
        "inject = envelope in the current format (xml)"
    );
}

#[test]
fn inject_failure_parks_pending() {
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    port.fail_at(&[0]);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Cli,
            &SendMeta::default(),
        )
        .expect("parking is not a bounce");
    assert!(
        matches!(out, SendOutcome::Parked { .. }),
        "inject failure → parking"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending],
        "an inject failure is a pending ledger entry too (no loss)"
    );
    assert_eq!(svc.parked_len(tid("alice")), 1);
}

#[test]
fn inject_failure_parks_pending_without_a_turn_signal() {
    // ★Blocks 2 regressions★: ① turning this class's injection failure into a failure row/loss (ADR-0116 decision 7) ② a new send overtaking the backlog so built (ADR-0121 decision 2). ② holds because of the
    //   **enqueue order** (ADR-0125), not sealed decision points.
    // ★No-isolation occasion ㉠ (spec §7 ④)★: what opens m1's injection-failed share is the synchronous drain of the **following send** — not the doorbell, not its own retry (pressing its own doorbell because
    //   of its own injection failure is forbidden — spec §5); m2 alone must make m1 go out.
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);
    port.fail_at(&[0]);

    let out = send_body(&svc, "m1", from, "alice", &["tui"], "old letter")
        .expect("parking is not a bounce");
    assert_eq!(
        (out[0].status, out[0].code),
        (SendStatus::Pending, None),
        "inject failure → parking (neither a failure row nor a silent loss): {out:?}"
    );
    assert_eq!(svc.parked_len(tid("tui")), 1);
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending],
        "the ledger must stay pending too (no loss)"
    );

    let second =
        send_body(&svc, "m2", from, "alice", &["tui"], "new letter").expect("row response");
    assert_eq!(
        second[0].status,
        SendStatus::Delivered,
        "the drain after queueing sent it together with the old one = delivered (the result of going through the queue, not a direct send): {second:?}"
    );
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="alice">old letter</message>"#.to_string(),
            r#"<message from="alice">new letter</message>"#.to_string()
        ],
        "went out in one batch in the order old (m1) → new (m2) (oldest first — the drain of the following send opened it)"
    );
    assert_eq!(
        svc.parked_len(tid("tui")),
        0,
        "nothing stranded — the batch emptied the queue"
    );
    assert_eq!(
        (svc.ledger_statuses("m1"), svc.ledger_statuses("m2")),
        (
            vec![DeliveryStatus::Delivered],
            vec![DeliveryStatus::Delivered]
        ),
        "both delivered at the actual inject time"
    );
}

#[test]
fn a_mid_batch_injection_failure_stops_there_and_leaves_the_rest_pending() {
    // ★Latter half of ADR-0121 decision 2★: partial success is not reverted to total failure — `delivered → failed` is illegal on the ledger graph (`fail_pending` guard), so this assertion observes
    //   "the ledger rows keep the graph".
    // ★Why the backlog is made with the gate (ADR-0125)★: every send drains in its own call, so an unconsumed doorbell alone does not pile up the queue; the drain must be unable to send — formally the
    //   idle gate (a recipient with a turn signal set busy).
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (recv_id, recv) = live("recv"); // Has a turn signal = a gate target.
    port.set_roster(vec![me, recv]);
    gate.set_busy(recv_id, 0);

    for (id, body) in [("m1", "one"), ("m2", "two"), ("m3", "three")] {
        let out = send_body(&svc, id, from, "alice", &["recv"], body).expect("row response");
        assert_eq!(
            out[0].status,
            SendStatus::Pending,
            "{id} is queued and the drain is caught by the gate: {out:?}"
        );
    }
    assert_eq!(
        svc.parked_msg_ids(tid("recv")),
        vec!["m1", "m2", "m3"],
        "queueing order = queue order (oldest first)"
    );

    gate.clear();
    port.fail_at(&[1]);
    svc.flush_for(recv_id);

    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="alice">one</message>"#.to_string()],
        "the batch stops at the failure point — the items after it were not written"
    );
    assert_eq!(
        svc.parked_msg_ids(tid("recv")),
        vec!["m2", "m3"],
        "everything after the failure point returns to the queue keeping its age order (no TTL extension)"
    );
    assert_eq!(
        (
            svc.ledger_statuses("m1"),
            svc.ledger_statuses("m2"),
            svc.ledger_statuses("m3")
        ),
        (
            vec![DeliveryStatus::Delivered],
            vec![DeliveryStatus::Pending],
            vec![DeliveryStatus::Pending]
        ),
        "the front part stays delivered (not reverted) and the rest stays pending"
    );
}

#[test]
fn an_overlapping_drain_retreats_with_pending_and_the_letter_still_goes_out_in_order() {
    // ★spec §7 ⑦, ADR-0125 §Impact unverified ②★ — seat reservation is gone but the two properties it sealed remain: **no order inversion** and **no isolation (`parked_len == 0`)**.
    // Interleaving (routine since the drain runs inside the send call): ① m1 enqueues, drains and stops inside inject (batch in flight) ② m2 arrives for the same recipient → enqueued, its drain **backs off at step 0**
    // ③ m1's inject fails, the batch is re-parked, settlement echoes the backed-off side's doorbell. Without the guard ② would drain again and reach the recipient before m1's remainder.
    // ★Determinism★: the hook runs on the same thread inside the fake port's `inject` — no sleep or thread timing.
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);

    // An assertion inside the hook would leak a panic by unwinding and blur the cause, so only the result is brought out.
    let observed = Arc::new(StdMutex::new(None::<RecipientResult>));
    let observed_h = observed.clone();
    let svc_h = svc.clone();
    let armed = Arc::new(StdMutex::new(true));
    let armed_h = armed.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 || !std::mem::replace(&mut *armed_h.lock().unwrap(), false) {
            return;
        }
        let second =
            send_body(&svc_h, "m2", from, "alice", &["tui"], "new letter").expect("row response");
        *observed_h.lock().unwrap() = Some(second[0].clone());
    }));
    port.fail_at(&[0]);

    let first = send_body(&svc, "m1", from, "alice", &["tui"], "old letter")
        .expect("parking is not a bounce");
    assert_eq!(first[0].status, SendStatus::Pending, "{first:?}");
    let loser = observed
        .lock()
        .unwrap()
        .clone()
        .expect("concurrent send row");
    assert_eq!(
        loser.status,
        SendStatus::Pending,
        "the side that backed off from an overlapping drain answers pending **conservatively** (it does not know whether its letter was injected)"
    );
    assert!(
        loser.hint.unwrap_or_default().contains("at the same time"),
        "that pending must be ㉯ (cannot confirm) — answering with the ㉮ (left in the queue) reason is misread as 'did not go' (spec §6)"
    );
    // Reaching here without a manual flush is because the receipt holder echoes the backed-off side's doorbell (spec §7 ④ ㉡).
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="alice">old letter</message>"#.to_string(),
            r#"<message from="alice">new letter</message>"#.to_string()
        ],
        "delivery order = queueing order (m1 → m2). Without the overlap guard, m2 overtakes m1"
    );
    assert_eq!(
        svc.parked_len(tid("tui")),
        0,
        "nothing stranded — the queue was emptied"
    );
    assert_eq!(
        (svc.ledger_statuses("m1"), svc.ledger_statuses("m2")),
        (
            vec![DeliveryStatus::Delivered],
            vec![DeliveryStatus::Delivered]
        ),
        "even if the response is pending, the ledger is delivered at the actual inject time (the two axes differ — spec §6)"
    );
}

#[test]
fn a_concurrent_burst_loses_nothing_and_keeps_each_senders_own_order() {
    // ★A **soak test**, not a seal of the overlap guard★: it asserts nothing about global delivery order matching enqueue order (the cross-thread enqueue order is the scheduler's and unobservable), and deleting the
    //   guard turns it red only probabilistically. The deterministic seal is `an_overlapping_drain_...` (hook) and the two deferral-echo hook tests — do not delete those and rely on this. Several threads draining one
    //   recipient is routine, so it checks the assertions below survive real contention.
    // ★The cap is deliberately left alone★ — the total stays under 100 so contention does not leak into `MAILBOX_FULL` (that axis is `the_cap_gate_applies_to_a_live_idle_recipient_too`).
    const SENDERS: usize = 4;
    const PER_SENDER: usize = 20;

    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);

    let handles: Vec<_> = (0..SENDERS)
        .map(|k| {
            let svc_h = svc.clone();
            std::thread::spawn(move || {
                (0..PER_SENDER)
                    .map(|n| {
                        let tag = format!("t{k}-{n}");
                        let out = send_body(&svc_h, &tag, from, "alice", &["tui"], &tag)
                            .expect("row response");
                        out[0].status
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let statuses: Vec<SendStatus> = handles
        .into_iter()
        .flat_map(|h| h.join().expect("sender thread"))
        .collect();

    assert!(
        statuses
            .iter()
            .all(|s| matches!(s, SendStatus::Delivered | SendStatus::Pending)),
        "a race does not create failure rows (the identity axis is unrelated to races): {statuses:?}"
    );
    assert_eq!(
        svc.parked_len(tid("tui")),
        0,
        "nothing stranded — the queue was emptied in the end"
    );

    let bodies = port.injected_bodies();
    assert_eq!(
        bodies.len(),
        SENDERS * PER_SENDER,
        "0 lost · 0 duplicated — every letter went out exactly once"
    );
    let order: Vec<(usize, usize)> = bodies
        .iter()
        .map(|b| {
            let start = b.find('>').expect("opening tag") + 1;
            let end = b.rfind('<').expect("closing tag");
            let (k, n) = b[start..end]
                .trim_start_matches('t')
                .split_once('-')
                .expect("tag notation");
            (
                k.parse().expect("sender"),
                n.parse().expect("sequence number"),
            )
        })
        .collect();
    for k in 0..SENDERS {
        let seen: Vec<usize> = order
            .iter()
            .filter(|(s, _)| *s == k)
            .map(|(_, n)| *n)
            .collect();
        assert_eq!(
            seen.len(),
            PER_SENDER,
            "all of sender {k}'s letters must go out"
        );
        assert!(
            seen.windows(2).all(|w| w[0] < w[1]),
            "the order sender {k} queued was reversed in delivery — the batch skipped the head of the queue: {seen:?}"
        );
    }
}

#[test]
fn the_cap_gate_applies_to_a_live_idle_recipient_too() {
    // ★ADR-0125 §Impact, spec §5 — wider cap surface★: every send passes the enqueue gate, so even a live recipient can get `MAILBOX_FULL` — a design consequence, not a regression. Do not revive the old
    //   contract (empty queue + idle → even the 101st injected immediately).
    // ★The narrow span is pinned too (spec §5 correction)★: an idle recipient's drain empties the queue, so the cap is never hit (①); only when the queue exceeds the cap before the drain catches up does it differ —
    //   made deterministic here with the idle gate (②③).
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("boss");
    let (r_id, recv) = live("recv");
    port.set_roster(vec![me, recv]);

    // ① An idle recipient — the drain empties the queue every time.
    for i in 0..200 {
        let out = send(&svc, &format!("idle{i}"), from, "boss", &["recv"]).expect("row response");
        assert_eq!(
            out[0].status,
            SendStatus::Delivered,
            "the cap does not apply to an idle recipient (#{i}): {out:?}"
        );
    }
    assert_eq!(
        svc.parked_len(tid("recv")),
        0,
        "the queue is empty, so the cap denominator is 0 too"
    );

    // ② Only in the span where the drain cannot run (in a turn) does the queue fill up to the cap.
    gate.set_busy(r_id, 0);
    for i in 0..100 {
        let out = send(&svc, &format!("busy{i}"), from, "boss", &["recv"]).expect("row response");
        assert_eq!(
            out[0].status,
            SendStatus::Pending,
            "in a turn = stays in the queue (#{i})"
        );
    }
    assert_eq!(svc.parked_len(tid("recv")), 100);

    // ③ The next send is caught by the cap gate **even though the recipient is live**.
    let over = send(&svc, "over", from, "boss", &["recv"]).expect("row response");
    assert_eq!(
        (over[0].status, over[0].code),
        (SendStatus::Failed, Some(FailCode::MailboxFull)),
        "a live recipient also passes the cap gate (direct-send bypass removed — ADR-0125): {over:?}"
    );
    assert_eq!(
        svc.parked_len(tid("recv")),
        100,
        "bounced items do not enter the queue"
    );
    assert_eq!(svc.ledger_statuses("over"), vec![DeliveryStatus::Failed]);
}

#[test]
fn a_drain_that_deferred_a_flush_repays_it_even_when_its_own_inject_fails() {
    // ★The receipt holder repays the deferral wake-up (spec §5 invariant, ADR-0121, ADR-0125)★: unless it echoes the `deferred_flush` marker while settling, the wake-up evaporates and the re-parked share is
    //   bound until the next event or TTL. Holding the receipt is routine (drain runs on the sending thread), so this is the main path.
    // ★Not a self-retry★: what is repaid is a wake-up another caller requested; a lone failure with no marker still presses no doorbell (guarded by `inject_failure_parks_pending_without_a_turn_signal`'s
    //   `parked_len == 1`).
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);

    let svc_h = svc.clone();
    let armed = Arc::new(StdMutex::new(true));
    let armed_h = armed.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 || !std::mem::replace(&mut *armed_h.lock().unwrap(), false) {
            return;
        }
        svc_h.flush_for(tui_id);
    }));
    port.fail_at(&[0]);

    send_body(&svc, "m1", from, "alice", &["tui"], "old letter").expect("park");

    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="alice">old letter</message>"#.to_string()],
        "the flush that backed off must be rung again after settlement and pick up the re-parked items"
    );
    assert_eq!(svc.parked_len(tid("tui")), 0);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn a_successful_drain_also_repays_the_flush_it_deferred() {
    // ★The success branch of the same contract★: a batch receipt is in flight until settlement even on success, so the duty to repay a backed-off flush is the same; dropping only this branch makes delivery depend
    //   on another doorbell happening (a recipient with no turn signal has no turn-end doorbell — `deferred_flush`).
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);

    let svc_h = svc.clone();
    let armed = Arc::new(StdMutex::new(true));
    let armed_h = armed.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 || !std::mem::replace(&mut *armed_h.lock().unwrap(), false) {
            return;
        }
        // Parks by a **path that does not press the doorbell**, so the following flush backs off.
        svc_h
            .park_absent_for_test(
                "m0",
                ident(),
                "s",
                "tui",
                "extra",
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("park");
        svc_h.flush_for(tui_id);
    }));

    send_body(&svc, "m1", from, "alice", &["tui"], "my letter").expect("row response");

    assert_eq!(
        svc.parked_len(tid("tui")),
        0,
        "the success branch must also pay back the deferral mark — otherwise m0 stays stuck in the queue until the next event"
    );
    assert_eq!(svc.ledger_statuses("m0"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn the_flush_gate_asks_the_same_predicate_the_send_path_asks() {
    // ★ADR-0121 §Impact — the gate predicate is defined in one place★: if the send side skips the gate for this class while the flush side backs off on it, the order guarantee means no one opens the queued letter
    //   (delivery stops). Sealed here: both call the same predicate (`gate_busy_reason`).
    // ★Assert with the gate set busy★: the no-turn-signal class must not look at it — if `flush_for` reverts to calling the gate directly (`busy.busy_reason`/`busy.is_busy`) the batch is skipped and this goes red.
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);
    gate.set_busy(tui_id, 0);

    port.fail_at(&[0]);
    let out = send(&svc, "m1", from, "alice", &["tui"]).expect("row response");
    assert_eq!(out[0].status, SendStatus::Pending, "{out:?}");
    assert_eq!(svc.parked_len(tid("tui")), 1);

    port.fail_at(&[]);
    svc.flush_for(tui_id);
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Delivered],
        "the batch of a recipient without a turn signal goes out even if the gate says busy (the same predicate as the send side)"
    );
    assert_eq!(svc.parked_len(tid("tui")), 0);
}

#[test]
fn flush_on_appearance_delivers_oldest_first_individually_wrapped() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for (i, m) in ["m0", "m1", "m2"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "sndr",
            "late",
            &format!("body{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    assert_eq!(svc.parked_len(tid("late")), 3);
    // finding 2: `flush_for` re-verifies unique reachability with the execution-time roster — so raise it before the flush.
    let (late_id, late) = live("late");
    port.set_roster(vec![late]);
    svc.flush_for(late_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="sndr">body0</message>"#.to_string(),
            r#"<message from="sndr">body1</message>"#.to_string(),
            r#"<message from="sndr">body2</message>"#.to_string(),
        ],
        "flush = bulk inject of individual envelopes, oldest first (ADR-0104)"
    );
    assert_eq!(svc.ledger_statuses("m0"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.ledger_statuses("m2"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.parked_len(tid("late")), 0, "queue empty after flush");
}

#[test]
fn flush_partial_failure_reparks_remaining_no_loss() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for (i, m) in ["m0", "m1", "m2"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "late",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    let (late_id, late) = live("late");
    port.set_roster(vec![late]);
    port.fail_at(&[1]);
    svc.flush_for(late_id);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">b0</message>"#.to_string()],
        "only the one before the failure (b0) injected"
    );
    assert_eq!(
        svc.ledger_statuses("m0"),
        vec![DeliveryStatus::Delivered],
        "b0 delivered"
    );
    assert_eq!(
        svc.parked_len(tid("late")),
        2,
        "failed + unattempted items re-parked (lossless)"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending],
        "b1 re-parked pending"
    );
    assert_eq!(
        svc.ledger_statuses("m2"),
        vec![DeliveryStatus::Pending],
        "b2 re-parked pending"
    );
    port.fail_at(&[]);
    svc.flush_for(late_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
            r#"<message from="s">b2</message>"#.to_string(),
        ],
        "re-flush of re-parked items also keeps oldest-first (b1→b2)"
    );
    assert_eq!(svc.parked_len(tid("late")), 0, "queue empty after re-flush");
}

#[test]
fn flush_repark_with_full_queue_loses_nothing_and_preserves_order() {
    // ★finding 1 (BLOCK) regression★: re-parking after a flush inject failure must not lose an admitted item even if a **concurrent park** between drain and inject refilled the queue to the cap (no silent loss),
    //   and the older re-parked share must go ahead of the new one (no FIFO inversion). Park-based re-parking was lost to MailboxFull.
    let (svc, port) = svc();
    let (late_id, late) = live("late");
    port.set_roster(vec![]);
    for (i, m) in ["m0", "m1", "m2"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "late",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    // The hook's concurrent sends must be **absent** to be parked, so at idx 0 it briefly empties the roster — `flush_for`'s reachability re-verification has already passed.
    let svc_hook = svc.clone();
    let port_hook = port.clone();
    let late_for_hook = late.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx == 0 {
            port_hook.set_roster(vec![]);
            for i in 0..MAILBOX_CAP_FOR_TEST {
                let _ = svc_hook.park_absent_for_test(
                    &format!("c{i}"),
                    ident(),
                    "s",
                    "late",
                    &format!("c{i}"),
                    Entrance::Mcp,
                    &SendMeta::default(),
                );
            }
            // Restores unique reachability again so the 2nd flush re-verification passes.
            port_hook.set_roster(vec![late_for_hook.clone()]);
        }
    }));
    port.set_roster(vec![late.clone()]);
    port.fail_at(&[1]);
    svc.flush_for(late_id);

    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">b0</message>"#.to_string()],
        "only the one before the failure (b0) injected"
    );
    // ★Zero loss — but not above the cap either (F1 expected value 102 → 99)★: the old expectation (concurrent park fills to 100 and the 2 re-parked sit on top) is the hole that grew the queue every cycle.
    //   Now the drained batch's 3 items stay in the denominator as in-flight, so concurrent park is accepted 97 times and the 2 re-parked come back: 97 + 2 = 99 ≤ cap.
    assert_eq!(
        svc.parked_len(tid("late")),
        MAILBOX_CAP_FOR_TEST - 1,
        "the re-parked items (b1,b2) are not lost, and the total does not exceed the cap (97 concurrent park + 2 re-parked)"
    );
    assert!(
        svc.ledger_statuses("c99").is_empty(),
        "a concurrent send bounced because of in-flight does not remain in the ledger either (bounce = not stored at all)"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending],
        "b1 re-parked pending (not a ghost)"
    );
    assert_eq!(
        svc.ledger_statuses("m2"),
        vec![DeliveryStatus::Pending],
        "b2 re-parked pending (not a ghost)"
    );
    // ★Order★
    port.set_on_inject(Arc::new(|_| {}));
    port.fail_at(&[]);
    svc.flush_for(late_id);
    let bodies = port.injected_bodies();
    assert_eq!(bodies[0], r#"<message from="s">b0</message>"#);
    assert_eq!(
        bodies[1], r#"<message from="s">b1</message>"#,
        "re-parked items must come before new concurrent park items (prevents FIFO inversion)"
    );
    assert_eq!(bodies[2], r#"<message from="s">b2</message>"#);
    assert_eq!(
        bodies[3], r#"<message from="s">c0</message>"#,
        "new concurrent park items come after the re-parked items"
    );
    assert_eq!(svc.parked_len(tid("late")), 0, "queue empty after re-flush");
}

/// A mirror of mailbox's private `MAILBOX_CAP` — the values must be fixed together.
const MAILBOX_CAP_FOR_TEST: usize = 100;

/// A mirror of mailbox's private `PARK_TTL` — the values must be fixed together (ADR-0105).
const PARK_TTL_FOR_TEST: Duration = Duration::from_secs(24 * 60 * 60);

#[test]
fn cap_exceeded_rejects_mailbox_full() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for i in 0..100 {
        svc.park_absent_for_test(
            &format!("m{i}"),
            ident(),
            "s",
            "full",
            "x",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("parking within the cap");
    }
    assert_eq!(svc.parked_len(tid("full")), 100);
    let rej = svc
        .park_absent_for_test(
            "over",
            ident(),
            "s",
            "full",
            "x",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect_err("exceeding the cap is bounced");
    assert_eq!(rej, SendFail::Row(FailCode::MailboxFull));
    assert_eq!(
        svc.parked_len(tid("full")),
        100,
        "a bounced one does not enter the queue"
    );
    // It is made visible to the sender at once as a bounce, so it is not left in the ledger.
    assert!(
        svc.ledger_statuses("over").is_empty(),
        "a cap bounce is not recorded in the ledger"
    );
}

#[test]
fn sweep_expires_parked_and_records_in_ledger() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "ghost",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Pending]);
    // The parking time is `Instant::now()` inside handle_single_send, so give a now well in the future of that.
    let now = Instant::now() + PARK_TTL_FOR_TEST + Duration::from_secs(1);
    svc.sweep(now);
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Expired],
        "sweep = pending→expired ledger transition"
    );
    assert_eq!(
        svc.parked_len(tid("ghost")),
        0,
        "expired items removed from the queue"
    );
}

#[test]
fn flush_absent_queue_is_noop() {
    let (svc, port) = svc();
    let (id, a) = live("nobody");
    port.set_roster(vec![a]); // finding 2: to pass the flush_for re-verification (the queue is empty so it is a no-op anyway).
    svc.flush_for(id);
    assert!(port.injected_bodies().is_empty());
}

#[test]
fn flush_skips_when_target_died_at_execution_time() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "gone",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(tid("gone")), 1);
    let (stale_id, _gone) = live("gone");
    svc.flush_for(stale_id);
    assert_eq!(
        svc.parked_len(tid("gone")),
        1,
        "absent at execution time → flush skip (kept parked)"
    );
    assert!(
        port.injected_bodies().is_empty(),
        "no inject to a dead target (finding 2)"
    );
}

/// ★A new incarnation of the same id receives it (ADR-0111 decision 6 → ADR-0309 decision 1)★: a letter parked for a busy incarnation (epoch 0) goes to the new incarnation (same id, epoch 1); the gate is
///   asked by (id, epoch), so the old incarnation's busy mark does not block it.
#[test]
fn parked_mail_goes_to_the_next_incarnation_of_the_same_id() {
    let (svc, port, gate) = svc_gated();
    let (id, old) = live_distinct("recv");
    port.set_roster(vec![old.clone()]);
    gate.set_busy(id, 0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(id), 1);

    port.set_roster(vec![LiveAgent { epoch: 1, ..old }]);
    svc.flush_for(id);

    assert_eq!(
        svc.parked_len(id),
        0,
        "queue emptied by delivery to the new incarnation"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
    assert_eq!(port.injected_targets(), vec![id]);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()],
    );
}

#[test]
fn park_payload_roundtrip_survives_newline_in_body() {
    let from = SenderIdentity {
        peer_id: PeerId::new_v4(),
        epoch: 3,
        node: None,
    };
    let p = ParkPayload {
        sender_name: "qa-alpha".to_string(),
        from,
        entrance: Entrance::Mcp,
        body: "line1\nline2".to_string(),
        meta: SendMeta::default(),
    };
    let d = ParkPayload::decode(&p.encode());
    assert_eq!(d.sender_name, "qa-alpha");
    assert_eq!(d.body, "line1\nline2");
    assert_eq!(d.from.peer_id, from.peer_id);
    assert_eq!(d.from.epoch, 3);
    assert!(matches!(d.entrance, Entrance::Mcp));
    assert_eq!(
        d.meta,
        SendMeta::default(),
        "a notice must have empty contract meta"
    );
}

#[test]
fn park_payload_roundtrip_preserves_contract_meta_with_newlines() {
    // ★C3★: reply_to is **agent input**, so newlines and multibyte characters can be mixed in.
    let from = SenderIdentity {
        peer_id: PeerId::new_v4(),
        epoch: 7,
        node: None,
    };
    let meta = SendMeta {
        request: true,
        reply_by_raw: Some("10m".to_string()),
        reply_by: Some(Duration::from_secs(600)),
        reply_to: None,
        to_attr: None,
    };
    let p = ParkPayload {
        sender_name: "발신자-한글".to_string(), // hangul-ok
        from,
        entrance: Entrance::Daemon,
        body: "본문\n둘째 줄".to_string(), // hangul-ok
        meta: meta.clone(),
    };
    let d = ParkPayload::decode(&p.encode());
    assert_eq!(
        d.sender_name,
        "발신자-한글", // hangul-ok
        "multi-byte sender boundary (byte-length prefix)"
    );
    assert_eq!(d.body, "본문\n둘째 줄"); // hangul-ok
    assert!(matches!(d.entrance, Entrance::Daemon));
    assert!(d.meta.request, "request flag restored");
    assert_eq!(
        d.meta.reply_by_raw.as_deref(),
        Some("10m"),
        "notation restored"
    );
    assert_eq!(
        d.meta.reply_by, None,
        "the parsed value is intentionally not restored"
    );
    assert_eq!(d.meta.reply_to, None);

    let reply = ParkPayload {
        sender_name: "s".to_string(),
        from,
        entrance: Entrance::Cli,
        body: "b".to_string(),
        meta: SendMeta {
            request: false,
            reply_by_raw: None,
            reply_by: None,
            reply_to: Some("m-abc\nxyz".to_string()),
            to_attr: None,
        },
    };
    let d = ParkPayload::decode(&reply.encode());
    assert_eq!(d.meta.reply_to.as_deref(), Some("m-abc\nxyz"));
    assert_eq!(d.body, "b");
    assert!(!d.meta.request);
}

// ── C2: idle gate (spec §5 injection timing · ADR-0104 decision 3) ────────────────────────────────

#[test]
fn busy_recipient_parks_pending_without_inject() {
    // The state vocabulary is shared with injection-failure parking; only the hint distinguishes the reason.
    let (svc, port, gate) = svc_gated();
    let (alice_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    gate.set_busy(alice_id, 0);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("busy parking is not a bounce");
    match out {
        SendOutcome::Parked { hint } => {
            assert!(
                hint.contains("mid-turn"),
                "the hint states the busy reason: {hint}"
            )
        }
        other => panic!("a busy recipient must be parked: {other:?}"),
    }
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending],
        "busy parking = pending ledger (delivered only at the actual inject time — ADR-0104)"
    );
    assert_eq!(
        svc.parked_len(tid("alice")),
        1,
        "waiting in that id's queue"
    );
    assert!(
        port.injected_bodies().is_empty(),
        "does not push to stdin during a turn (no bypassing the CLI queue)"
    );
}

// ── ADR-0231: the parking hint states the real busy reason (production gate `BusyPolicy` + planted facts) ─────────────

struct SilentNotifier;
impl super::super::busy::IdleNotifier for SilentNotifier {
    fn notify_idle(&self, _id: PeerId) {}
}

/// The same `BusyPolicy` as production on planted facts — a reason cannot be produced with `FakeGate` (bool only).
fn park_hint_under_policy(
    seed: impl FnOnce(&super::super::busy::ScriptedTurnFacts, PeerId),
) -> String {
    let facts = super::super::busy::ScriptedTurnFacts::new();
    let policy = Arc::new(super::super::busy::BusyPolicy::new(
        facts.clone(),
        Arc::new(SilentNotifier),
    ));
    let port = Arc::new(FakeDeliveryPort::new());
    let svc = MessagingService::new_gated(port.clone(), Arc::new(FakeControlPlane), policy);
    let (alice_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    seed(&facts, alice_id);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("busy parking is not a bounce");
    assert!(
        port.injected_bodies().is_empty(),
        "does not push to a busy recipient"
    );
    match out {
        SendOutcome::Parked { hint } => hint,
        other => panic!("a busy recipient must be parked: {other:?}"),
    }
}

#[test]
fn a_recipient_halted_after_a_failed_turn_is_not_called_mid_turn() {
    // QA: a "mid-turn" hint went to a recipient stopped after an error turn (not in a turn).
    let hint = park_hint_under_policy(|f, id| {
        f.set_last_end_failed(id, 0, true, Instant::now());
    });
    assert_eq!(
        hint,
        park_hint_busy("alice", BusyReason::HaltedAfterError),
        "{hint}"
    );
    assert!(!hint.contains("mid-turn"), "{hint}");
}

#[test]
fn halted_after_error_wins_over_a_running_turn_and_waiting_input() {
    let hint = park_hint_under_policy(|f, id| {
        let now = Instant::now();
        f.set_in_turn(id, 0, now);
        f.set_inputs_pending(id, 0, true, now);
        f.set_last_end_failed(id, 0, true, now);
    });
    assert_eq!(hint, park_hint_busy("alice", BusyReason::HaltedAfterError));
}

#[test]
fn waiting_user_input_outside_a_turn_says_so() {
    let hint = park_hint_under_policy(|f, id| {
        f.set_inputs_pending(id, 0, true, Instant::now());
    });
    assert_eq!(hint, park_hint_busy("alice", BusyReason::InputsPending));
    assert!(hint.contains("user input waiting"), "{hint}");
}

#[test]
fn a_running_turn_keeps_the_mid_turn_hint_even_with_waiting_input() {
    let hint = park_hint_under_policy(|f, id| {
        let now = Instant::now();
        f.set_in_turn(id, 0, now);
        f.set_inputs_pending(id, 0, true, now);
    });
    assert_eq!(hint, park_hint_busy("alice", BusyReason::InTurn));
    assert!(hint.contains("mid-turn"), "{hint}");
}

#[test]
fn an_idle_recipient_gets_it_within_the_same_send_call() {
    let (svc, port, _gate) = svc_gated();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("no reject");
    assert_eq!(out, SendOutcome::Delivered);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="bob">hi</message>"#.to_string()]
    );
    assert_eq!(
        svc.parked_len(tid("alice")),
        0,
        "the drain emptied the queue"
    );
}

#[test]
fn unobserved_recipient_is_treated_idle_and_injected() {
    let (svc, port, gate) = svc_gated();
    let (alice_id, alice) = live("alice"); // Roster epoch = 0
    port.set_roster(vec![alice]);
    gate.set_busy(alice_id, 1); // Only an old/different incarnation is reported as busy
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "bob",
            "alice",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("no reject");
    assert_eq!(
        out,
        SendOutcome::Delivered,
        "unobserved (id, epoch) falls back to idle → immediate inject"
    );
}

#[test]
fn multiple_parked_during_busy_flush_as_one_batch_oldest_first_on_idle() {
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    for (i, m) in ["m0", "m1", "m2"].iter().enumerate() {
        let out = svc
            .park_absent_for_test(
                m,
                ident(),
                "s",
                "recv",
                &format!("b{i}"),
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("park");
        assert!(matches!(out, SendOutcome::Parked { .. }));
    }
    assert_eq!(svc.parked_len(tid("recv")), 3);
    assert!(port.injected_bodies().is_empty(), "0 injects during a turn");

    gate.clear();
    svc.flush_for_agent(recv_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
            r#"<message from="s">b2</message>"#.to_string(),
        ],
        "bulk inject of individual envelopes, oldest first, on entering idle (ADR-0104)"
    );
    assert_eq!(svc.ledger_statuses("m0"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.ledger_statuses("m2"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.parked_len(tid("recv")), 0);
}

#[test]
fn busy_park_self_heals_when_turn_ends_during_park() {
    // ★busy-park TOCTOU self-healing (as C1 finding 3)★: if the turn ends between the gate check (busy) and park, the idle trigger already passed the empty queue (lost wakeup).
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    gate.arm_idle_after_call(1);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "s",
            "recv",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    assert!(
        matches!(out, SendOutcome::Parked { .. }),
        "the send response is parking (pending) — self-heal is the delivery after that"
    );
    assert_eq!(gate.call_count(), 2, "check + recheck after park = 2 times");
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Delivered],
        "if idle right after park, delivered immediately by the self-heal flush (pending→delivered)"
    );
    assert_eq!(
        svc.parked_len(tid("recv")),
        0,
        "queue emptied by the self-heal flush"
    );
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()]
    );
}

#[test]
fn busy_park_does_not_self_heal_while_still_busy() {
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(tid("recv")), 1, "still busy → kept parked");
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Pending]);
    assert!(port.injected_bodies().is_empty());
}

#[test]
fn flush_skips_while_busy_then_delivers_whole_batch_when_idle() {
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![]);
    for (i, m) in ["m0", "m1", "m2"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "recv",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    let calls_before = gate.call_count();
    svc.flush_for(recv_id);
    assert!(
        port.injected_bodies().is_empty(),
        "a flush during a turn does not start a batch (pre-drain gate)"
    );
    assert_eq!(svc.parked_len(tid("recv")), 3, "kept parked");
    assert_eq!(
        gate.call_count() - calls_before,
        1,
        "the gate is queried once per batch (pre-drain)"
    );
    gate.clear();
    let calls_before = gate.call_count();
    svc.flush_for(recv_id);
    assert_eq!(
        port.injected_bodies().len(),
        3,
        "if idle, the batch runs to completion (no mid-batch recheck — no dribbling)"
    );
    assert_eq!(
        gate.call_count() - calls_before,
        1,
        "even a 3-item batch queries the gate only once"
    );
    assert_eq!(svc.parked_len(tid("recv")), 0);
}

#[test]
fn flush_skip_while_busy_still_ledgers_expired_items() {
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv.clone()]);
    gate.set_busy(recv_id, 0);
    for (i, m) in ["m0", "m1"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "recv",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    assert_eq!(svc.parked_len(tid("recv")), 2);
    svc.flush_for(recv_id);
    assert_eq!(
        svc.parked_len(tid("recv")),
        2,
        "a skip does not touch the queue"
    );
    assert_eq!(svc.ledger_statuses("m0"), vec![DeliveryStatus::Pending]);
    gate.clear();
    svc.flush_for(recv_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
        ]
    );
}

/// Targeting one twin by exact id parks it in that id's queue and it goes only to that agent — overlapping names do not mix queues (ADR-0309 decision 1); twin B's turn end does not open A's letter.
#[test]
fn exact_id_send_to_a_busy_twin_parks_on_that_id_and_reaches_only_it() {
    let (svc, port, gate) = svc_gated();
    let (id_a, dup_a) = live_distinct("dup");
    let (id_b, dup_b) = live_distinct("dup");
    port.set_roster(vec![dup_a, dup_b]);
    gate.set_busy(id_a, 0);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "s",
            &id_a.to_string(),
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    assert!(matches!(out, SendOutcome::Parked { .. }));
    assert_eq!(svc.parked_len(id_a), 1, "queue key = the targeted id");
    assert_eq!(svc.parked_len(id_b), 0, "twin B's queue is empty");

    svc.flush_for_agent(id_b);
    assert!(
        port.injected_bodies().is_empty(),
        "B's turn end does not release A's letter"
    );

    gate.clear();
    svc.flush_for_agent(id_a);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()],
    );
    assert_eq!(
        port.injected_targets(),
        vec![id_a],
        "delivered to that targeted agent"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.parked_len(id_a), 0);
}

/// ★B2 — the busy-parking side (ADR-0309 decisions 1·5)★: a letter parked for busy X does not go to Y if X disappears and a **different agent with the same name** Y (different id) comes up; if X (same id) returns
///   as a new incarnation, X receives it even with Y up.
#[test]
fn a_namesake_with_another_id_never_receives_the_parked_mail_the_original_id_does() {
    let (svc, port, gate) = svc_gated();
    let (x_id, x) = live_distinct("recv");
    port.set_roster(vec![x.clone()]);
    gate.set_busy(x_id, 0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(x_id), 1);
    gate.clear();

    let (y_id, y) = live_distinct("recv");
    port.set_roster(vec![y.clone()]);
    svc.flush_for(y_id);
    svc.flush_for_agent(y_id);
    svc.flush_for(x_id);
    assert!(
        port.injected_bodies().is_empty(),
        "while X is absent, same-named Y does not receive X's letter (B2)"
    );
    assert_eq!(svc.parked_len(x_id), 1, "stays in X's queue");
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Pending]);

    port.set_roster(vec![y, LiveAgent { epoch: 1, ..x }]);
    svc.flush_for(x_id);
    assert_eq!(
        port.injected_targets(),
        vec![x_id],
        "X, back up, receives it"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn a_new_send_never_overtakes_an_existing_queue() {
    // ★fix 5 regression (FIFO consistency)★ — a new send does not overtake the existing queue.
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    for (i, m) in ["m0", "m1"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "recv",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    gate.clear();
    let out = svc
        .park_absent_for_test(
            "m2",
            ident(),
            "s",
            "recv",
            "b2",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("no reject");
    assert_eq!(
        out,
        SendOutcome::Delivered,
        "after queueing, that call's drain sent it together with the old one = delivered: {out:?}"
    );
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
            r#"<message from="s">b2</message>"#.to_string(),
        ],
        "the order the recipient sees = queueing order (a new send does not overtake the queue)"
    );
    assert_eq!(svc.parked_len(tid("recv")), 0);
}

#[test]
fn an_empty_queue_and_an_idle_recipient_still_ends_as_delivered() {
    let (svc, port, _gate) = svc_gated();
    let (_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    let out = svc
        .park_absent_for_test(
            "m1",
            ident(),
            "s",
            "recv",
            "hi",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("no reject");
    assert_eq!(
        out,
        SendOutcome::Delivered,
        "even with an empty queue + idle it goes through queueing, and if the same call's drain sends it, delivered"
    );
    assert_eq!(port.injected_bodies().len(), 1);
    assert_eq!(
        svc.parked_len(tid("recv")),
        0,
        "the drain emptied that item"
    );
    assert_eq!(
        svc.in_flight_len(tid("recv")),
        0,
        "no missed receipt settlement — if one remains, that recipient lane is blocked forever"
    );
}

#[test]
fn an_idle_sends_letter_is_observably_taken_out_of_the_queue_not_bypassed() {
    // ★The **counterfactual seal** of spec §7 ① (review blind MEDIUM)★ — kills "with an empty queue + idle, a shortcut skipping enqueue goes straight to `port.inject` and answers `Delivered`".
    //   `an_empty_queue_and_an_idle_recipient_still_ends_as_delivered` and `an_idle_recipient_gets_it_within_the_same_send_call` see only the outcome, which the shortcut also produces, so they cannot guard this.
    // ★Observation point★: the `on_inject` hook = outside the lock, drain holding the receipt, **mid-injection**; the ledger row being `pending` is also where unspecified (ii) "does the row pass through pending" is settled.
    let (svc, port, _gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (_r, recv) = live("recv");
    port.set_roster(vec![me, recv]);

    // A panic inside the hook would leak by unwinding and blur the cause, so only the observation is brought out.
    let seen: Arc<StdMutex<Option<(usize, usize, Vec<DeliveryStatus>)>>> =
        Arc::new(StdMutex::new(None));
    let seen_h = seen.clone();
    let svc_h = svc.clone();
    port.set_on_inject(Arc::new(move |_| {
        *seen_h.lock().unwrap() = Some((
            svc_h.in_flight_len(tid("recv")),
            svc_h.parked_len(tid("recv")),
            svc_h.ledger_statuses("m1"),
        ));
    }));

    let out = send(&svc, "m1", from, "alice", &["recv"]).expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Delivered,
        "premise: this counterfactual means something only on the empty queue + idle branch: {out:?}"
    );

    let (in_flight, queued, statuses) = seen.lock().unwrap().clone().expect("the hook ran");
    assert_eq!(
        in_flight, 1,
        "★if the direct-send branch revives, this becomes 0★ — a letter being injected must be accounted for as a share taken out of the queue"
    );
    assert_eq!(
        queued, 0,
        "it was taken out, so it is not in the queue (pins that ① is not 'not taken out yet')"
    );
    assert_eq!(
        statuses,
        vec![DeliveryStatus::Pending],
        "★the row queueing left inside the lock★ — with a direct send, at this point there would be no row at all or it would already be delivered"
    );

    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
    assert_eq!(svc.parked_len(tid("recv")), 0);
    assert_eq!(
        svc.in_flight_len(tid("recv")),
        0,
        "no missed receipt settlement"
    );
}

// ADR-0142: a session left held gets no mail again, and nothing else shows it.
#[test]
fn the_recipient_session_is_held_while_a_letter_is_injected_and_released_after() {
    let (svc, port, _gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (_r, recv) = live("recv");
    port.set_roster(vec![me, recv]);
    let seen: Arc<StdMutex<Vec<usize>>> = Arc::new(StdMutex::new(Vec::new()));
    let (seen_h, svc_h) = (seen.clone(), svc.clone());
    port.set_on_inject(Arc::new(move |_| {
        seen_h.lock().unwrap().push(svc_h.in_flight_target_count());
    }));

    send(&svc, "m1", from, "alice", &["recv"]).expect("row response");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![1],
        "held during the one injection"
    );
    assert_eq!(svc.in_flight_target_count(), 0, "released after it");
}

// ── round-7 high → ADR-0125: does not overtake an in-progress batch ──────────────────────────────────

#[test]
fn a_send_arriving_mid_batch_is_appended_and_delivered_after_it() {
    let (svc, port, gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    for (i, m) in ["m0", "m1"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "recv",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    gate.clear();

    // A new send comes in **at the very moment** the first item (b0) is written to the recipient's stdin.
    let svc_hook = svc.clone();
    let outcome: Arc<StdMutex<Option<SendOutcome>>> = Arc::new(StdMutex::new(None));
    let outcome_hook = outcome.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 {
            return;
        }
        let out = svc_hook
            .park_absent_for_test(
                "m2",
                ident(),
                "s",
                "recv",
                "b2",
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("no reject");
        *outcome_hook.lock().unwrap() = Some(out);
    }));

    svc.flush_for(recv_id);

    assert!(
        matches!(
            outcome.lock().unwrap().as_ref(),
            Some(SendOutcome::Parked { .. })
        ),
        "if a batch is being injected, a new send is queued at the tail and its drain backs off (response pending): {:?}",
        outcome.lock().unwrap()
    );
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
            r#"<message from="s">b2</message>"#.to_string(),
        ],
        "the order the recipient sees = queueing order (a new send does not overtake the batch in progress)"
    );
    assert_eq!(
        svc.parked_len(tid("recv")),
        0,
        "the share that backed off is eventually delivered too (nothing stranded)"
    );
    assert_eq!(
        svc.in_flight_len(tid("recv")),
        0,
        "no receipt settlement leak"
    );
    assert_eq!(svc.ledger_statuses("m2"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn a_second_flush_defers_while_a_batch_is_in_flight_and_the_settlement_re_rings() {
    let (svc, port, gate, bell) = svc_gated_with_doorbell();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    for (i, m) in ["m0", "m1"].iter().enumerate() {
        svc.park_absent_for_test(
            m,
            ident(),
            "s",
            "recv",
            &format!("b{i}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    gate.clear();

    let svc_hook = svc.clone();
    let port_hook = port.clone();
    let bell_hook = bell.clone();
    let probe: Arc<StdMutex<(usize, usize)>> = Arc::new(StdMutex::new((0, 0)));
    let probe_hook = probe.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 {
            return;
        }
        let before = port_hook.injected_bodies().len();
        svc_hook
            .park_absent_for_test(
                "m2",
                ident(),
                "s",
                "recv",
                "b2",
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("no reject");
        svc_hook.flush_for(recv_id);
        let after = port_hook.injected_bodies().len();
        *probe_hook.lock().unwrap() = (after - before, bell_hook.seen().len());
    }));

    svc.flush_for(recv_id);

    let (overlapped_injects, bells_at_hook) = *probe.lock().unwrap();
    assert_eq!(
        overlapped_injects, 0,
        "an overlapping flush neither drains nor injects (deferral)"
    );
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
        ],
        "this assembly has no doorbell consumer, so the joined items are still in the queue"
    );
    assert_eq!(
        svc.parked_msg_ids(tid("recv")),
        vec!["m2".to_string()],
        "deferred items do not vanish (lossless)"
    );
    assert_eq!(
        svc.in_flight_len(tid("recv")),
        0,
        "no receipt settlement leak"
    );
    assert_eq!(
        bell.seen().len(),
        bells_at_hook + 1,
        "finishing settlement rings the deferred flush again exactly once (no lost wakeup)"
    );
    // ★Only one id deferred here, so the echo is also 1 (as in the single-slot days)★ — that the marker is a set is enforced by the stale-id test below (round-8).
    assert_eq!(
        bell.seen().last().copied(),
        Some(recv_id),
        "re-ring target = the doorbell id of the queue the deferring side was about to open"
    );
    svc.flush_for(recv_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">b0</message>"#.to_string(),
            r#"<message from="s">b1</message>"#.to_string(),
            r#"<message from="s">b2</message>"#.to_string(),
        ],
    );
    assert_eq!(svc.parked_len(tid("recv")), 0);
}

#[test]
fn busy_park_rings_doorbell_instead_of_flushing_on_sender_thread() {
    let (svc, port, gate, bell) = svc_gated_with_doorbell();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    gate.set_busy(recv_id, 0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(
        bell.seen(),
        vec![recv_id],
        "1 doorbell request (unconditional enqueue)"
    );
    assert!(
        port.injected_bodies().is_empty(),
        "does not inject on the sender thread (consumption is the flush lane)"
    );
    assert_eq!(svc.parked_len(tid("recv")), 1, "kept parked");
    gate.clear();
    svc.flush_for_agent(recv_id);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

// ── Even after a rename, that id's letter goes to that agent (ADR-0309 decisions 1 · 5) ────────────────────────
/// Park for busy live X → X renames mid-turn → the turn-end flush opens that id's queue; the queue key is an id, so a rename cannot orphan it (round-3 finding 2 — formerly blocked by sweeping the name queue with an id hint).
#[test]
fn a_rename_mid_turn_still_delivers_the_mail_parked_on_that_id() {
    let (svc, port, gate) = svc_gated();
    let (id, agent) = live_distinct("old-name");
    port.set_roster(vec![agent]);
    gate.set_busy(id, 0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "old-name",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(id), 1, "parked in that agent id's queue");

    port.set_roster(vec![LiveAgent {
        id,
        name: "new-name".to_string(),
        epoch: 0,
        turn_signal: true,
    }]);
    gate.clear();
    svc.flush_for_agent(id);

    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()],
        "after a rename, the turn-end flush opens that id's queue"
    );
    assert_eq!(port.injected_targets(), vec![id]);
    assert_eq!(svc.parked_len(id), 0, "queue empty");
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

/// ★B1★ A letter entrusted to asleep X (name a) still goes to X after it renames to b while asleep and wakes as b (a name queue stranded it in queue a until TTL `expired`).
#[test]
fn mail_parked_for_a_dormant_agent_reaches_it_after_a_rename_while_asleep() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let x_id = PeerId::new_v4();
    port.set_roster(vec![me.clone()]);
    port.set_dormant_agents(&[(x_id, "a")]);
    let out = send_body(&svc, "m1", from, "alice", &["a"], "hi").expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Pending,
        "asleep recipient → parking: {out:?}"
    );
    assert_eq!(svc.parked_len(x_id), 1, "queue key = the id of asleep X");

    // Rename to b while asleep → wake up as b and appearance flush.
    port.set_dormant_agents(&[]);
    port.set_roster(vec![me, live_with_id(x_id, "b").1]);
    svc.flush_for(x_id);

    assert_eq!(port.injected_targets(), vec![x_id]);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="alice">hi</message>"#.to_string()],
        "the renamed X receives it (B1)"
    );
    assert_eq!(svc.parked_len(x_id), 0);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

/// ★B2★ After X renames a → b while asleep, another profile Y waking as a and flushing does not receive X's letter; X receives it when it wakes. A name-lookup branch would hand Y someone else's letter.
#[test]
fn a_new_holder_of_the_old_name_does_not_take_mail_parked_for_the_renamed_agent() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let x_id = PeerId::new_v4();
    port.set_roster(vec![me.clone()]);
    port.set_dormant_agents(&[(x_id, "a")]);
    let out = send_body(&svc, "m1", from, "alice", &["a"], "hi").expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Pending,
        "asleep recipient → parking: {out:?}"
    );

    port.set_dormant_agents(&[(x_id, "b")]);
    let (y_id, y) = live_distinct("a");
    port.set_roster(vec![me.clone(), y.clone()]);
    svc.flush_for(y_id);
    svc.flush_for_agent(y_id);
    svc.flush_for(x_id);
    assert!(
        port.injected_bodies().is_empty(),
        "Y, who newly has the old name, does not receive X's letter (B2)"
    );
    assert_eq!(svc.parked_len(x_id), 1, "stays in X's queue");
    assert_eq!(svc.parked_len(y_id), 0);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Pending]);

    port.set_dormant_agents(&[]);
    port.set_roster(vec![me, y, live_with_id(x_id, "b").1]);
    svc.flush_for(x_id);
    assert_eq!(
        port.injected_targets(),
        vec![x_id],
        "when X wakes, X receives it"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

// ── Same-name twins have separate queues — one side's busy · injection failure does not hold the other's letter (ADR-0309 decision 1) ──
/// Name-queue days: letters targeting twins by exact id mixed into one queue and a batch needed a per-target gate and restore (round-3 finding 3). The queue key is an id, so a batch's target is always one;
///   pinned: each twin has its own queue and order.
#[test]
fn same_named_twins_keep_separate_queues_so_one_busy_or_failing_never_holds_the_other() {
    let (svc, port, gate) = svc_gated();
    let (id_a, dup_a) = live_distinct("dup");
    let (id_b, dup_b) = live_distinct("dup");
    port.set_roster(vec![dup_a, dup_b]);
    gate.set_busy(id_a, 0);
    gate.set_busy(id_b, 0);
    for (to, msg_id) in [(id_a, "m0"), (id_b, "m1"), (id_a, "m2"), (id_b, "m3")] {
        svc.park_absent_for_test(
            msg_id,
            ident(),
            "s",
            &to.to_string(),
            &format!("body-{msg_id}"),
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("park");
    }
    assert_eq!(
        svc.parked_msg_ids(id_a),
        vec!["m0", "m2"],
        "accumulates only in the targeted id's queue"
    );
    assert_eq!(svc.parked_msg_ids(id_b), vec!["m1", "m3"]);

    // A is free · B is busy. A's first injection fails.
    gate.clear();
    gate.set_busy(id_b, 0);
    port.fail_at(&[0]);
    svc.flush_for(id_a);
    assert!(
        port.injected_bodies().is_empty(),
        "A's batch stopped at the first item"
    );
    assert_eq!(
        svc.parked_msg_ids(id_a),
        vec!["m0", "m2"],
        "failed items return to A's queue, oldest first as they were"
    );
    assert_eq!(
        svc.parked_msg_ids(id_b),
        vec!["m1", "m3"],
        "A's failure does not touch B's queue"
    );

    port.fail_at(&[]);
    svc.flush_for(id_a);
    assert_eq!(
        port.injected_bodies(),
        vec![
            r#"<message from="s">body-m0</message>"#.to_string(),
            r#"<message from="s">body-m2</message>"#.to_string(),
        ],
        "A's share goes out even if B is busy"
    );
    assert_eq!(port.injected_targets(), vec![id_a, id_a]);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Pending]);
    assert_eq!(svc.ledger_statuses("m3"), vec![DeliveryStatus::Pending]);

    svc.flush_for(id_b);
    assert_eq!(
        port.injected_bodies().len(),
        2,
        "does not go into B, which is in a turn"
    );

    gate.clear();
    svc.flush_for(id_b);
    assert_eq!(
        port.injected_bodies()[2..],
        [
            r#"<message from="s">body-m1</message>"#.to_string(),
            r#"<message from="s">body-m3</message>"#.to_string(),
        ],
        "B's share is oldest-first too"
    );
    assert_eq!(port.injected_targets()[2..], [id_b, id_b]);
    assert_eq!(svc.parked_total_for_test(), 0);
}

// ── round-3 finding 4: the busy cap sweep releases an unwakeable busy and delivers the waiting mail ────────────
struct RecordingIdle {
    seen: StdMutex<Vec<PeerId>>,
}
impl super::super::busy::IdleNotifier for RecordingIdle {
    fn notify_idle(&self, id: PeerId) {
        self.seen.lock().unwrap().push(id);
    }
}

#[test]
fn stale_busy_sweep_unblocks_parked_mail() {
    use super::super::busy::{BusyPolicy, ScriptedTurnFacts, BUSY_MAX_TURN};
    let port = Arc::new(FakeDeliveryPort::new());
    let notifier = Arc::new(RecordingIdle {
        seen: StdMutex::new(Vec::new()),
    });
    let facts = ScriptedTurnFacts::new();
    let gate = Arc::new(BusyPolicy::new(facts.clone(), notifier.clone()));
    let svc = Arc::new(MessagingService::new_gated(
        port.clone(),
        Arc::new(FakeControlPlane),
        gate.clone(),
    ));
    let (id, agent) = live("recv");
    port.set_roster(vec![agent]);

    // Time is injected — avoids waiting a real 30 minutes.
    let t0 = Instant::now();
    facts.set_in_turn(id, 0, t0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(tid("recv")), 1, "parked because busy");
    assert!(
        port.injected_bodies().is_empty(),
        "no inject since in a turn (normal)"
    );

    assert_eq!(
        gate.sweep_stale_busy(t0 + BUSY_MAX_TURN + Duration::from_secs(1)),
        1,
        "wakes the leftovers past the cap"
    );
    assert_eq!(
        notifier.seen.lock().unwrap().clone(),
        vec![id],
        "waiting mail goes out only if woken (flipping only the decision leaves no next trigger)"
    );
    // In production the flush lane consumes that doorbell — here the consumption is performed directly.
    svc.flush_for_agent(id);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()],
        "delivered after the cap sweep (TTL blackhole resolved)"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

/// A doorbell with an empty list, or a turn end whose stall was released — either way the flush lane asks about busy again and drains the parking; until then even the 30-minute cap does not release it.
// ADR-0231
#[test]
fn parked_mail_waits_out_the_list_and_the_halt_then_the_doorbell_delivers() {
    use super::super::busy::{BusyPolicy, ScriptedTurnFacts, BUSY_MAX_TURN};
    let port = Arc::new(FakeDeliveryPort::new());
    let notifier = Arc::new(RecordingIdle {
        seen: StdMutex::new(Vec::new()),
    });
    let facts = ScriptedTurnFacts::new();
    let gate = Arc::new(BusyPolicy::new(facts.clone(), notifier.clone()));
    let svc = Arc::new(MessagingService::new_gated(
        port.clone(),
        Arc::new(FakeControlPlane),
        gate.clone(),
    ));
    let (id, agent) = live("recv");
    port.set_roster(vec![agent]);

    let t0 = Instant::now();
    facts.set_idle(id, 0, t0);
    facts.set_inputs_pending(id, 0, true, t0);
    facts.set_last_end_failed(id, 0, true, t0);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(
        svc.parked_len(tid("recv")),
        1,
        "parked because of the list·stop"
    );

    assert_eq!(
        gate.sweep_stale_busy(t0 + BUSY_MAX_TURN + Duration::from_secs(1)),
        0,
        "the cap does not wake the list·stop"
    );
    svc.flush_for_agent(id);
    assert!(
        port.injected_bodies().is_empty(),
        "does not go in while the list remains"
    );

    facts.set_inputs_pending(id, 0, false, t0);
    svc.flush_for_agent(id);
    assert!(
        port.injected_bodies().is_empty(),
        "even with an empty list, does not go in if stopped after an error"
    );

    facts.set_last_end_failed(id, 0, false, t0);
    svc.flush_for_agent(id);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()],
        "the doorbell after release lets the parked items flow"
    );
}

#[test]
fn flush_for_agent_is_noop_without_parked_and_opens_its_own_id_queue() {
    let (svc, port, _gate) = svc_gated();
    let (recv_id, recv) = live("recv");
    port.set_roster(vec![recv]);
    svc.flush_for_agent(recv_id);
    assert!(port.injected_bodies().is_empty(), "no-op without parking");
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "recv",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    let (_again, recv2) = live("recv");
    let recv2 = LiveAgent {
        id: recv_id,
        ..recv2
    };
    port.set_roster(vec![recv2]);
    svc.flush_for_agent(recv_id);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn flush_for_agent_unknown_id_is_noop() {
    let (svc, port, _gate) = svc_gated();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "ghost",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    svc.flush_for_agent(PeerId::new_v4());
    assert_eq!(
        svc.parked_len(tid("ghost")),
        1,
        "flushing a nonexistent id is a harmless no-op"
    );
    assert!(port.injected_bodies().is_empty());
}
// ── C3: reply contract (request/reply/notice — spec §2·§3 · ADR-0103 decisions 2/3) ─────────────────

fn req_meta(raw: &str, secs: u64) -> SendMeta {
    SendMeta {
        request: true,
        reply_by_raw: Some(raw.to_string()),
        reply_by: Some(Duration::from_secs(secs)),
        reply_to: None,
        to_attr: None,
    }
}

fn reply_meta(in_reply_to: &str) -> SendMeta {
    SendMeta {
        request: false,
        reply_by_raw: None,
        reply_by: None,
        reply_to: Some(in_reply_to.to_string()),
        to_attr: None,
    }
}

#[test]
fn notice_uses_the_senders_own_notation_not_a_normalized_one() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "m-60m",
        reply_from(tid("alice")),
        "alice",
        "ghost",
        "do it",
        Entrance::Mcp,
        &req_meta("60m", 3600),
    )
    .expect("parked");
    svc.sweep(Instant::now() + Duration::from_secs(3601));
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-60m deadline (60m) exceeded — no reply from ghost</notice>"
                .to_string()
        ],
        "the notation written in the envelope as is (no normalizing to 1h)"
    );
}

#[test]
fn delivered_request_opens_contract_and_renders_request_envelope() {
    // ★Golden★: the request envelope attribute order is fixed by spec §1.
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    let out = svc
        .park_absent_for_test(
            "m-req1",
            ident(),
            "qa-alpha",
            "alice",
            "write the code and reply",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("delivered");
    assert_eq!(out, SendOutcome::Delivered);
    assert_eq!(
        port.injected_bodies(),
        vec![concat!(
            r#"<message from="qa-alpha" id="m-req1" type="request" reply-by="10m">"#,
            "write the code and reply</message>"
        )
        .to_string()],
        "request envelope golden (attribute order·kebab-case)"
    );
    assert_eq!(
        svc.open_request_count(),
        1,
        "a delivered request opens a contract"
    );
    assert_eq!(
        svc.ledger_statuses("m-req1"),
        vec![DeliveryStatus::Delivered]
    );
}

#[test]
fn parked_request_opens_contract_too_and_keeps_envelope_on_flush() {
    // ★spec §3 step 2★: envelope attributes must be the same when delivered late — else the receiver does not know the id to reply to and only the sender gets a timeout notice.
    let (svc, port) = svc();
    port.set_roster(vec![]);
    let out = svc
        .park_absent_for_test(
            "m-req2",
            ident(),
            "qa-alpha",
            "bob",
            "do it and let me know",
            Entrance::Mcp,
            &req_meta("1h", 3600),
        )
        .expect("parked");
    assert!(matches!(out, SendOutcome::Parked { .. }));
    assert_eq!(
        svc.open_request_count(),
        1,
        "a parked request opens a contract too"
    );
    assert_eq!(svc.ledger_statuses("m-req2"), vec![DeliveryStatus::Pending]);

    let (bob_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    svc.flush_for(bob_id);
    assert_eq!(
        port.injected_bodies(),
        vec![concat!(
            r#"<message from="qa-alpha" id="m-req2" type="request" reply-by="1h">"#,
            "do it and let me know</message>"
        )
        .to_string()],
        "park→flush delivery is the same request envelope too (C3 ParkPayload meta preserved)"
    );
    assert_eq!(
        svc.ledger_statuses("m-req2"),
        vec![DeliveryStatus::Delivered]
    );
}

#[test]
fn reply_envelope_carries_in_reply_to_immediate_and_flushed() {
    // ★Golden (reply)★: send argument reply_to → receive attribute in-reply-to (spec §1); no id/type (a reply is not something to reply to).
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "m-rep1",
        ident(),
        "qa-bravo",
        "alice",
        "all written",
        Entrance::Mcp,
        &reply_meta("m-7f3k"),
    )
    .expect("delivered");
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="qa-bravo" in-reply-to="m-7f3k">all written</message>"#.to_string()],
    );

    let (svc2, port2) = super::tests::svc();
    port2.set_roster(vec![]);
    svc2.park_absent_for_test(
        "m-rep2",
        ident(),
        "qa-bravo",
        "carol",
        "late reply",
        Entrance::Cli,
        &reply_meta("m-7f3k"),
    )
    .expect("parked");
    let (carol_id, carol) = live("carol");
    port2.set_roster(vec![carol]);
    svc2.flush_for(carol_id);
    assert_eq!(
        port2.injected_bodies(),
        vec![r#"<message from="qa-bravo" in-reply-to="m-7f3k">late reply</message>"#.to_string()],
        "a park→flush reply keeps in-reply-to too"
    );
}

#[test]
fn plain_send_envelope_is_unchanged_by_c3() {
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "m1",
        ident(),
        "s",
        "alice",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("delivered");
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="s">hi</message>"#.to_string()]
    );
    assert_eq!(
        svc.open_request_count(),
        0,
        "a notice does not open a contract"
    );
}

#[test]
fn correct_reply_id_closes_contract_and_marks_replied() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    let (b_id, bob) = live("bob");
    port.set_roster(vec![alice, bob]);
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivered");
    assert_eq!(svc.open_request_count(), 1);

    svc.park_absent_for_test(
        "m-rep",
        reply_from(b_id),
        "bob",
        "alice",
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("delivered");
    assert_eq!(
        svc.open_request_count(),
        0,
        "a reply with the exact id closes the contract"
    );
    assert_eq!(
        svc.ledger_statuses("m-req"),
        vec![DeliveryStatus::Replied],
        "the original record transitions to Replied"
    );
}

#[test]
fn wrong_reply_id_still_delivers_but_closes_nothing() {
    // ★spec §2 strict matching★: bouncing a wrong id would retry an already-delivered message (duplicate) — so no close, delivery and response shape stay.
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![alice, bob]);
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivered");

    let out = svc
        .park_absent_for_test(
            "m-rep",
            ident(),
            "bob",
            "alice",
            "reply with a wrong id",
            Entrance::Mcp,
            &reply_meta("m-nope"),
        )
        .expect("the reply must be delivered normally");
    assert_eq!(out, SendOutcome::Delivered);
    assert_eq!(
        svc.open_request_count(),
        1,
        "a wrong id cannot close the contract"
    );
    assert_eq!(
        svc.ledger_statuses("m-req"),
        vec![DeliveryStatus::Delivered],
        "the original is still unreplied"
    );
    assert_eq!(
        port.injected_bodies().len(),
        2,
        "both the request + the reply were actually injected"
    );
}

#[test]
fn second_reply_to_closed_request_is_noop_and_still_delivers() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    let (b_id, bob) = live("bob");
    port.set_roster(vec![alice, bob]);
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivered");
    svc.park_absent_for_test(
        "m-r1",
        reply_from(b_id),
        "bob",
        "alice",
        "first",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("delivered");
    svc.park_absent_for_test(
        "m-r2",
        reply_from(b_id),
        "bob",
        "alice",
        "second",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("the second reply must be delivered too");
    assert_eq!(svc.open_request_count(), 0);
    assert_eq!(port.injected_bodies().len(), 3, "all 3 injected");
}

#[test]
fn parked_request_reply_closes_contract_even_before_delivery() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "ghost",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("parked");
    assert_eq!(svc.open_request_count(), 1);
    svc.park_absent_for_test(
        "m-rep",
        reply_from(tid("ghost")),
        "ghost",
        "alice",
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("delivered");
    assert_eq!(svc.open_request_count(), 0, "the contract closes");
    assert_eq!(
        svc.ledger_statuses("m-req"),
        vec![DeliveryStatus::Pending],
        "the history stays not-injected (illegal edge — observed only as an anomaly)"
    );
}

#[test]
fn reply_by_timeout_delivers_notice_to_sender_exactly_once() {
    // ★spec §3 step 4 · §1 notice template★: overdue → a notice **to the sender**.
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "m-7f3k",
        reply_from(tid("alice")),
        "alice",
        "qa-bravo",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("recipient absent → parking (the contract opens)");
    assert!(
        port.injected_bodies().is_empty(),
        "absent, so no inject yet"
    );

    svc.sweep(Instant::now() + Duration::from_secs(601));
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-7f3k deadline (10m) exceeded — no reply from qa-bravo</notice>"
                .to_string()
        ],
        "notice golden (no from attribute = not something to reply to)"
    );

    svc.sweep(Instant::now() + Duration::from_secs(1200));
    assert_eq!(port.injected_bodies().len(), 1, "the notice exactly once");
}

#[test]
fn replied_request_never_produces_a_timeout_notice() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    let (b_id, bob) = live("bob");
    port.set_roster(vec![alice, bob]);
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("1m", 60),
    )
    .expect("delivered");
    svc.park_absent_for_test(
        "m-rep",
        reply_from(b_id),
        "bob",
        "alice",
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("delivered");
    svc.sweep(Instant::now() + Duration::from_secs(600));
    assert_eq!(
        port.injected_bodies().len(),
        2,
        "a replied contract has no notice (only request + reply, 2 items)"
    );
}

#[test]
fn request_without_reply_by_never_times_out() {
    let (svc, port) = svc();
    let (_a, alice) = live("alice");
    port.set_roster(vec![alice]);
    let meta = SendMeta {
        request: true,
        reply_by_raw: None,
        reply_by: None,
        reply_to: None,
        to_attr: None,
    };
    svc.park_absent_for_test(
        "m-req",
        ident(),
        "alice",
        "ghost",
        "do it",
        Entrance::Mcp,
        &meta,
    )
    .expect("parked");
    svc.sweep(Instant::now() + Duration::from_secs(100_000));
    assert!(
        port.injected_bodies().is_empty(),
        "a request without a deadline has no timeout"
    );
    assert_eq!(svc.open_request_count(), 1, "the contract stays open");
}

#[test]
fn timeout_notice_parks_in_its_own_lane_when_sender_is_absent_and_is_ledgered() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for i in 0..100 {
        svc.park_absent_for_test(
            &format!("m{i}"),
            ident(),
            "s",
            "alice",
            "x",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("within the cap");
    }
    assert_eq!(
        svc.park_absent_for_test(
            "over",
            ident(),
            "s",
            "alice",
            "x",
            Entrance::Mcp,
            &SendMeta::default()
        ),
        Err(SendFail::Row(FailCode::MailboxFull)),
        "a message is bounced at the cap (control group)"
    );

    svc.park_absent_for_test(
        "m-req",
        reply_from(tid("alice")),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("1m", 60),
    )
    .expect("parked");
    svc.sweep(Instant::now() + Duration::from_secs(61));

    assert_eq!(
        svc.parked_len(tid("alice")),
        101,
        "a message backlog does not block notices (100 messages + 1 notice — different lanes)"
    );
    let noticed: Vec<_> = svc
        .ledger_snapshot()
        .into_iter()
        .filter(|(_, from, _, _)| from == NOTICE_SENDER_LABEL)
        .collect();
    assert_eq!(
        noticed.len(),
        1,
        "a notice remains in the ledger too (no silent loss)"
    );
    assert_eq!(noticed[0].2, "alice", "notice recipient = request sender");
    assert_eq!(
        noticed[0].3,
        DeliveryStatus::Pending,
        "pending since parked"
    );
}

#[test]
fn the_notice_lane_is_bounded_and_retires_its_oldest_to_the_ledger() {
    /// A mirror of mailbox's private `NOTICE_CAP` (value in sync).
    const NOTICE_CAP_FOR_TEST: usize = 64;
    let (svc, port) = svc();
    port.set_roster(vec![]); // Both alice (sender) and bob (recipient) are absent.
    for i in 0..(NOTICE_CAP_FOR_TEST + 1) {
        svc.park_absent_for_test(
            &format!("req{i}"),
            reply_from(tid("alice")),
            "alice",
            "bob",
            "do it",
            Entrance::Mcp,
            &req_meta("1m", 60),
        )
        .expect("parked");
    }
    svc.sweep(Instant::now() + Duration::from_secs(61));

    assert_eq!(
        svc.parked_len(tid("alice")),
        NOTICE_CAP_FOR_TEST,
        "notices stop at their own lane cap (old implementation = cap+1 — unbounded)"
    );
    let noticed: Vec<_> = svc
        .ledger_snapshot()
        .into_iter()
        .filter(|(_, from, _, _)| from == NOTICE_SENDER_LABEL)
        .collect();
    assert_eq!(
        noticed.len(),
        NOTICE_CAP_FOR_TEST + 1,
        "a pushed-out notice remains in the ledger too (0 silent loss — reclaim, not bounce)"
    );
    assert_eq!(
        noticed[0].3,
        DeliveryStatus::Skipped,
        "the oldest notice is reclaimed as skipped (new notices are never bounced)"
    );
    assert!(
        noticed[1..]
            .iter()
            .all(|(_, _, _, s)| *s == DeliveryStatus::Pending),
        "the rest stay in the queue as pending"
    );
}

#[test]
fn parked_notice_flushes_as_notice_tag_and_marks_delivered() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m-9x",
        reply_from(tid("alice")),
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("1m", 60),
    )
    .expect("parked");
    svc.sweep(Instant::now() + Duration::from_secs(61));
    assert!(
        port.injected_bodies().is_empty(),
        "sender absent too → notice parked"
    );

    let (alice_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.flush_for(alice_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-9x deadline (1m) exceeded — no reply from bob</notice>"
                .to_string()
        ],
        "flush delivery is a notice tag too (no from)"
    );
    let noticed: Vec<_> = svc
        .ledger_snapshot()
        .into_iter()
        .filter(|(_, from, _, _)| from == NOTICE_SENDER_LABEL)
        .collect();
    assert_eq!(
        noticed[0].3,
        DeliveryStatus::Delivered,
        "delivered at the actual inject time"
    );
}

#[test]
fn timeout_notice_parks_when_sender_is_mid_turn() {
    // The ban on injecting mid-turn (keeping batch control) applies to a notice too.
    let (svc, port, gate) = svc_gated();
    let (alice_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    gate.set_busy(alice_id, 0);
    svc.park_absent_for_test(
        "m-b1",
        reply_from(tid("alice")),
        "alice",
        "ghost",
        "do it",
        Entrance::Mcp,
        &req_meta("1m", 60),
    )
    .expect("parked");
    svc.sweep(Instant::now() + Duration::from_secs(61));
    assert!(
        port.injected_bodies().is_empty(),
        "if the sender is in a turn, the notice is not injected either"
    );
    assert_eq!(
        svc.parked_len(tid("alice")),
        1,
        "the notice parked addressed to alice"
    );

    gate.clear();
    svc.flush_for(alice_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-b1 deadline (1m) exceeded — no reply from ghost</notice>"
                .to_string()
        ],
        "delivered by the turn-end flush"
    );
}

// ── C3 review round fix ────────────────────────────────────────────────────────────

#[test]
fn timeout_notice_reaches_a_renamed_sender_by_its_id() {
    // ★fix 2 regression★: a notice is notified and never fires again — unable to reach a renamed sender it would be stranded forever; the queue key is the sender id, so it arrives regardless of rename (ADR-0309).
    let (svc, port) = svc();
    let alice_id = PeerId::new_v4();
    let old = LiveAgent {
        id: alice_id,
        name: "alice".to_string(),
        epoch: 0,
        turn_signal: true,
    };
    port.set_roster(vec![old]);
    svc.park_absent_for_test(
        "m-req",
        SenderIdentity {
            peer_id: alice_id,
            epoch: 0,
            node: None,
        },
        "alice",
        "ghost",
        "do it",
        Entrance::Mcp,
        &req_meta("1m", 60),
    )
    .expect("parked (recipient absent)");

    let renamed = LiveAgent {
        id: alice_id,
        name: "alice-v2".to_string(),
        epoch: 0,
        turn_signal: true,
    };
    port.set_roster(vec![renamed]);

    svc.sweep(Instant::now() + Duration::from_secs(61));
    // Doorbell unwired = inline flush fallback, so delivery finishes inside the sweep.
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-req deadline (1m) exceeded — no reply from ghost</notice>"
                .to_string()
        ],
        "must be delivered to a renamed sender too (queue key = sender id)"
    );
    assert_eq!(port.injected_targets(), vec![alice_id]);
    assert_eq!(
        svc.parked_len(alice_id),
        0,
        "the queue is empty = it actually went out"
    );
}

/// ★The sweep does not read the roster (ADR-0309 — protects the sweep task)★: a notice parks in the sender id's queue and presses the doorbell by that id; injection belongs to the flush lane (`deliver_notice`).
///   (Name-resolving days took one roster snapshot per tick — the predecessor of the test counting that cost.)
#[test]
fn sweep_parks_notices_by_sender_id_and_rings_without_reading_the_roster() {
    let (svc, port, _gate, bell) = svc_gated_with_doorbell();
    port.set_roster(vec![]);
    let senders: Vec<SenderIdentity> = (0..3).map(|_| ident()).collect();
    for (i, from) in senders.iter().enumerate() {
        svc.park_absent_for_test(
            &format!("m-r{i}"),
            *from,
            &format!("sender{i}"),
            "ghost",
            "do it",
            Entrance::Mcp,
            &req_meta("1m", 60),
        )
        .expect("parked");
    }
    bell.take();
    let before = port.roster_call_count();

    svc.sweep(Instant::now() + Duration::from_secs(61));

    assert_eq!(
        port.roster_call_count() - before,
        0,
        "the sweep does not read the roster regardless of the due count"
    );
    let mut rung = bell.take();
    rung.sort();
    let mut expected: Vec<PeerId> = senders.iter().map(|s| s.peer_id).collect();
    expected.sort();
    assert_eq!(
        rung, expected,
        "one doorbell with that sender id per notice"
    );
    for s in &senders {
        assert_eq!(
            svc.parked_len(s.peer_id),
            1,
            "the notice is parked in the sender id's queue"
        );
    }
    assert!(
        port.injected_bodies().is_empty(),
        "the sweep does not inject"
    );

    // The lane consumes that doorbell.
    port.set_roster(vec![live_with_id(senders[0].peer_id, "sender0").1]);
    svc.flush_for_agent(senders[0].peer_id);
    assert_eq!(
        port.injected_bodies(),
        vec![
            "<notice>[engram] request m-r0 deadline (1m) exceeded — no reply from ghost</notice>"
                .to_string()
        ],
    );
}

/// ★A reply arriving after the due computation and before notice parking drops that notice (review fix 5)★. The race point = the earlier notice's inline flush taking the roster (`arm_on_next_roster`) — both dues
///   are already `notified` and the second notice is not yet parked. The sweep itself does not read the roster, so the gap exists only with two dues.
#[test]
fn timeout_notice_is_skipped_when_reply_lands_before_parking() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for (msg_id, sender) in [("m-req0", "alice"), ("m-req1", "carol")] {
        svc.park_absent_for_test(
            msg_id,
            ident(),
            sender,
            "bob",
            "do it",
            Entrance::Mcp,
            &req_meta("1m", 60),
        )
        .expect("parked");
    }

    let svc2 = svc.clone();
    port.arm_on_next_roster(Box::new(move || {
        svc2.park_absent_for_test(
            "m-rep",
            reply_from(tid("bob")),
            "bob",
            "carol",
            "done",
            Entrance::Mcp,
            &reply_meta("m-req1"),
        )
        .expect("parked (carol absent)");
    }));

    svc.sweep(Instant::now() + Duration::from_secs(61));
    let notice_recipients: Vec<String> = svc
        .ledger_snapshot()
        .into_iter()
        .filter(|(_, from, _, _)| from == NOTICE_SENDER_LABEL)
        .map(|(_, _, to, _)| to)
        .collect();
    assert_eq!(
        notice_recipients,
        vec!["alice".to_string()],
        "the notice of m-req1, whose reply arrived first, is cancelled; the earlier m-req0 notice stays"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req1", tid("bob")),
        Some("replied"),
        "m-req1 was closed by the reply"
    );
    assert_eq!(svc.open_request_count(), 1, "only m-req0 is open");
}

#[test]
fn plain_send_with_colliding_id_is_rejected_without_side_effects() {
    let (svc, port) = svc();
    let (_id, alice) = live("alice");
    port.set_roster(vec![alice]);
    svc.park_absent_for_test(
        "dup",
        ident(),
        "s",
        "alice",
        "1",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("delivered");
    let before = svc.ledger_snapshot().len();
    let injected_before = port.injected_bodies().len();

    assert_eq!(
        svc.park_absent_for_test(
            "dup",
            ident(),
            "s",
            "alice",
            "2",
            Entrance::Mcp,
            &SendMeta::default()
        ),
        Err(SendFail::Reject(SendReject::IdCollision)),
        "a notice is bounced on an id collision too"
    );
    assert_eq!(
        svc.park_absent_for_test(
            "dup",
            ident(),
            "s",
            "alice",
            "3",
            Entrance::Mcp,
            &reply_meta("m-other"),
        ),
        Err(SendFail::Reject(SendReject::IdCollision)),
        "a reply is bounced on an id collision too"
    );
    assert_eq!(
        svc.ledger_snapshot().len(),
        before,
        "no ledger record increase"
    );
    assert_eq!(
        port.injected_bodies().len(),
        injected_before,
        "no inject (0 side effects)"
    );
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "ingress is the only validator")]
fn mutually_exclusive_contract_fields_trip_the_debug_assert() {
    // ★fix 11★: this function is pub, so a wiring that violates mutual exclusion blows up in debug (the bounce wording is canonical in ingress, so validation is not duplicated).
    let (svc, port) = svc();
    port.set_roster(vec![]);
    let bad = SendMeta {
        request: true,
        reply_by_raw: None,
        reply_by: None,
        reply_to: Some("m-1".to_string()),
        to_attr: None,
    };
    let _ = svc.park_absent_for_test("m-x", ident(), "s", "bob", "x", Entrance::Mcp, &bad);
}

// ── ParkPayload robustness (fix 4) ─────────────────────────────────────────────────────

#[test]
fn park_payload_decode_falls_back_on_corrupt_input_without_panicking() {
    let good = ParkPayload {
        sender_name: "qa".to_string(),
        from: SenderIdentity {
            peer_id: PeerId::new_v4(),
            epoch: 3,
            node: None,
        },
        entrance: Entrance::Mcp,
        body: "hi\nsecond line".to_string(),
        meta: req_meta("10m", 600),
    };
    let encoded = good.encode();
    // Control: a normal payload.
    let ok = ParkPayload::decode(&encoded);
    assert_eq!(ok.body, "hi\nsecond line");
    assert_eq!(ok.sender_name, "qa");
    assert!(ok.meta.request);

    // The tag is always at the very front so it is cut by position — the old `replacen('1', …)` hit a wrong spot when the version char changed and silently became a valid payload.
    let unknown_version = {
        let mut s = encoded.clone();
        s.replace_range(0..PARK_PAYLOAD_VERSION.len(), "9");
        s
    };
    // v2 layout: ver·sender_len·rb_len·rt_len·grp_len·uuid·epoch·entrance·flags 9 lines + the rest.
    for corrupt in [
        // No header at all.
        "just a body".to_string(),
        // The version tag is an unknown value (format drift).
        unknown_version,
        // A length field is not a number.
        "2\nx\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\n-\nbody".to_string(),
        // The sum of lengths is larger than the remaining string (truncation).
        "2\n99\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\n-\nshort".to_string(),
        // ★Cut mid char boundary★: the first Hangul syllable U+D55C is 3 bytes in UTF-8 but sender_len=1, so it splits the character.
        "2\n1\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\n-\n한글".to_string(), // hangul-ok
        // A case where the reply_to length makes the boundary misaligned (the second cut point).
        "2\n0\n1\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\n-\n한글".to_string(), // hangul-ok
        // ★The group label cut point (C4 — the fourth cut point)★.
        "2\n0\n0\n0\n1\n00000000-0000-0000-0000-000000000000\n0\nmcp\n-\n한글".to_string(), // hangul-ok
        // Too few header lines.
        "2\n0\n0\n0\n".to_string(),
        // ★An out-of-vocabulary entrance (fix 3)★.
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nsmtp\n-\nbody".to_string(),
        // The entrance field is empty (format drift).
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\n\n-\nbody".to_string(),
        // Case differences are also out of vocabulary.
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nMCP\n-\nbody".to_string(),
        // ★An out-of-vocabulary flag (fix 3)★.
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\nR\nbody".to_string(),
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\n\nbody".to_string(),
        "2\n0\n0\n0\n0\n00000000-0000-0000-0000-000000000000\n0\nmcp\nr-\nbody".to_string(),
    ] {
        let p = ParkPayload::decode(&corrupt);
        assert_eq!(
            p.body, corrupt,
            "a broken payload falls back to the whole as body (no silent loss): {corrupt:?}"
        );
        assert!(
            !p.meta.request,
            "the fallback does not claim contract attributes"
        );
    }
}

#[test]
fn one_corrupt_parked_item_does_not_abort_the_flush_batch() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    for (id, body) in [("m-a", "first"), ("m-b", "second"), ("m-c", "third")] {
        svc.park_absent_for_test(
            id,
            ident(),
            "qa",
            "bob",
            body,
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("parked");
    }
    svc.corrupt_parked_payload_for_test(tid("bob"), 1);

    let (bob_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    svc.flush_for(bob_id);

    let bodies = port.injected_bodies();
    assert_eq!(bodies.len(), 3, "one broken item does not cut the batch");
    assert!(bodies[0].contains("first") && bodies[2].contains("third"));
    assert!(
        bodies[1].contains("CORRUPT"),
        "a broken item goes out even as a fallback envelope (no silent loss): {}",
        bodies[1]
    );
}

// ── Daemon self-send id collision check (round-final fix 2) ────────────────────────────────

#[test]
fn daemon_notice_id_goes_through_the_same_collision_check_as_sends() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "m-taken",
        ident(),
        "alice",
        "bob",
        "x",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("parked");

    // ① The first draw collides. (`pop()` takes from the back, so the list is in the reverse of draw order.)
    let mut two = vec!["m-fresh".to_string(), "m-taken".to_string()];
    let drawn = svc.draw_daemon_msg_id_with(|| two.pop().expect("draw"));
    assert_eq!(
        drawn.id, "m-fresh",
        "the colliding id is discarded and a new id is used"
    );
    assert_eq!(
        drawn.collided.as_deref(),
        Some("m-taken"),
        "the colliding one is the investigation clue — the log prints that value"
    );
    assert!(!drawn.still_colliding);

    // ② The second one collides too.
    let mut both = vec!["m-taken".to_string(), "m-taken".to_string()];
    let drawn = svc.draw_daemon_msg_id_with(|| both.pop().expect("draw"));
    assert_eq!(
        drawn.id, "m-taken",
        "observational pollution is better than losing a notice"
    );
    assert!(
        drawn.still_colliding,
        "if even the re-draw collides, a signal (log target)"
    );

    // ③ Control: no collision.
    let mut once = vec!["m-new".to_string()];
    let drawn = svc.draw_daemon_msg_id_with(|| once.pop().expect("draw must happen only once"));
    assert_eq!(drawn.id, "m-new");
    assert!(drawn.collided.is_none());
}

/// ★H3★: a victim under provisional retirement may be in neither tracking nor history (when the history was already pushed out), and if
/// the same id is newly issued in that window, the restore loses the original. So the reservation set must take part in the issuance check.
#[test]
fn the_mint_path_regenerates_when_it_draws_a_provisionally_retired_id() {
    // ★After ADR-0125 the window opens differently★: the reservation window is inside the enqueue lock and `draw_daemon_msg_id_with` takes the same lock, so the `on_inject` hook cannot see it; the reservation guard
    //   is opened with the production verb and the test runs outside it.
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    port.set_roster(vec![boss]);
    fill_open_request_cap_evictable(&svc, boss_from);
    let cap = svc.occupied_slots_for_test();
    assert!(cap > 0, "filled up to the cap");
    assert!(
        svc.msg_id_in_use_for_test("cap0"),
        "premise: a fixture contract to become the victim exists"
    );

    // After the reservation (retirement mark) · before commit — while this guard is alive is the provisional window.
    let res = reserve_marked_contract(&svc, boss_from, "m-provisional");
    // ★C2★: the old `msg_id_in_use("cap0")` assertion also held because of a history-ring row, so it stayed green with reservation visibility removed — the window is observed directly by the tracking count (cap + 1 → cap).
    assert_eq!(
        svc.open_request_count(),
        cap + 1,
        "provisional window: the marked victim and the new contract must be tracked at the same time"
    );
    let mut two = vec!["m-fresh".to_string(), "cap0".to_string()];
    let drawn = svc.draw_daemon_msg_id_with(|| two.pop().expect("draw"));
    let in_use = svc.msg_id_in_use_for_test("cap0");
    let drawn_id = drawn.id.clone();

    let mut log = RetirementLog::default();
    {
        let mut st = svc.state.lock().expect("lock");
        res.commit(&mut st, &mut log);
    }
    assert_eq!(
        svc.open_request_count(),
        cap,
        "after commit (outcome settled), the victim is physically removed and it returns to the cap"
    );
    assert!(
        in_use,
        "cap0, provisionally retiring, must be 'in use' in the issuance check (H3)"
    );
    assert_eq!(
        drawn_id, "m-fresh",
        "so the issuance path discards that id and switches to a new id"
    );
}

#[test]
fn id_collision_rejects_without_side_effects() {
    let (svc, port) = svc();
    port.set_roster(vec![]);
    svc.park_absent_for_test(
        "dup",
        ident(),
        "alice",
        "bob",
        "1",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("parked");
    let before = svc.ledger_snapshot().len();
    let again = svc.park_absent_for_test(
        "dup",
        ident(),
        "alice",
        "bob",
        "2",
        Entrance::Mcp,
        &req_meta("10m", 600),
    );
    assert_eq!(again, Err(SendFail::Reject(SendReject::IdCollision)));
    assert_eq!(
        svc.ledger_snapshot().len(),
        before,
        "no ledger record increase"
    );
    assert_eq!(svc.parked_len(tid("bob")), 1, "no parking increase");
    assert!(port.injected_bodies().is_empty());
}

// ── D: ledger lookup surface (message_state / open_items_for) ─────────────────────────────────

#[test]
fn message_state_marks_an_open_request_as_awaiting_reply_until_the_answer_lands() {
    let (svc, port) = svc();
    let (from, _s) = live_sender("alice");
    let (b_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    let t0 = Instant::now();
    svc.park_absent_for_test(
        "m-req",
        from,
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("request");
    let view = svc.message_state("m-req", t0).expect("query");
    assert!(view.awaiting_reply, "waiting before the reply");
    assert_eq!(view.rows.len(), 1);
    assert_eq!(view.rows[0].status, "delivered");

    let bob_from = reply_from(b_id);
    let (_a, alice_agent) = live("alice");
    port.set_roster(vec![alice_agent]);
    svc.park_absent_for_test(
        "m-ans",
        bob_from,
        "bob",
        "alice",
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("reply");
    let view = svc.message_state("m-req", t0).expect("query");
    assert!(
        !view.awaiting_reply,
        "no longer waiting after the reply arrives"
    );
    assert_eq!(view.rows[0].status, "replied");
}

#[test]
fn message_state_ages_are_measured_from_the_ledger_instants() {
    let (svc, port) = svc();
    let (from, _s) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![bob]);
    let t0 = Instant::now();
    svc.park_absent_for_test(
        "m1",
        from,
        "alice",
        "bob",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("send");
    let view = svc
        .message_state("m1", t0 + Duration::from_secs(90))
        .expect("query");
    assert!(
        (85..=95).contains(&view.rows[0].age_secs),
        "elapsed since send ≈ 90 seconds: {}",
        view.rows[0].age_secs
    );
    let view = svc
        .message_state("m1", t0 - Duration::from_secs(10))
        .expect("query");
    assert_eq!(view.rows[0].age_secs, 0);
}

#[test]
fn open_items_tags_each_direction_and_ignores_other_peoples_business() {
    let (svc, port) = svc();
    // A fixture where one logical agent's sender identity and its roster entry share **the same PeerId** (review B1).
    let (alice_from, alice_agent) = live_sender("alice");
    let (bob_from, bob_agent) = live_sender("bob");
    let (carol_from, _carol_agent) = live_sender("carol");
    port.set_roster(vec![bob_agent.clone()]);
    let t0 = Instant::now();

    svc.park_absent_for_test(
        "m-park",
        alice_from,
        "alice",
        "ghost",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    svc.park_absent_for_test(
        "m-out",
        alice_from,
        "alice",
        "bob",
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("request");
    port.set_roster(vec![alice_agent]);
    svc.park_absent_for_test(
        "m-in",
        carol_from,
        "carol",
        "alice",
        "do this",
        Entrance::Mcp,
        &req_meta("30m", 1800),
    )
    .expect("received request");
    port.set_roster(vec![bob_agent]);
    svc.park_absent_for_test(
        "m-other",
        carol_from,
        "carol",
        "bob",
        "you do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("someone else's request");

    let items = svc.open_items_for(alice_from.peer_id, t0);
    let tags: Vec<(&str, &str)> = items
        .iter()
        .map(|i| (i.direction.as_str(), i.id.as_str()))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("awaiting_their_reply", "m-out"),
            ("outbound_pending", "m-park"),
            ("reply_owed_by_me", "m-in"),
        ],
        "the three directions are told apart by tag and others' contracts are left out: {items:?}"
    );
    assert_eq!(
        items[0].reply_by.as_deref(),
        Some("10m"),
        "original deadline notation"
    );
    assert_eq!(items[2].from, "carol", "the one I must answer");
    assert!(items.iter().all(|i| !i.timed_out));
    let bob_items = svc.open_items_for(bob_from.peer_id, t0);
    let bob_tags: Vec<(&str, &str)> = bob_items
        .iter()
        .map(|i| (i.direction.as_str(), i.id.as_str()))
        .collect();
    assert_eq!(
        bob_tags,
        vec![
            ("reply_owed_by_me", "m-other"),
            ("reply_owed_by_me", "m-out"),
        ],
        "bob only the two he must answer: {bob_items:?}"
    );
}

#[test]
fn open_items_drops_answered_contracts_but_keeps_timed_out_ones() {
    let (svc, port) = svc();
    let (alice_from, _s) = live_sender("alice");
    let (b_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    let t0 = Instant::now();
    svc.park_absent_for_test(
        "m-a",
        alice_from,
        "alice",
        "bob",
        "1",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("req a");
    svc.park_absent_for_test(
        "m-b",
        alice_from,
        "alice",
        "bob",
        "2",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("req b");
    let bob_from = reply_from(b_id);
    let (_a, alice_agent) = live("alice");
    port.set_roster(vec![alice_agent]);
    svc.park_absent_for_test(
        "m-ans",
        bob_from,
        "bob",
        "alice",
        "done",
        Entrance::Mcp,
        &reply_meta("m-a"),
    )
    .expect("reply");
    svc.sweep(t0 + Duration::from_secs(601));

    let items = svc.open_items_for(alice_from.peer_id, t0 + Duration::from_secs(601));
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["m-b"],
        "only the replied contract is left out: {items:?}"
    );
    assert!(
        items[0].timed_out,
        "the deadline-exceeded fact shows as a flag but it stays in the list"
    );
}

#[test]
fn a_request_addressed_by_exact_id_only_obligates_that_twin() {
    let (svc, port) = svc();
    let (boss_from, _boss) = live_sender("boss");
    let (twin_a_from, twin_a) = live_sender_distinct("worker");
    let (twin_b_from, twin_b) = live_sender_distinct("worker"); // Same name, different PeerId.
    port.set_roster(vec![twin_a.clone(), twin_b.clone()]);
    let t0 = Instant::now();

    svc.park_absent_for_test(
        "m-req",
        boss_from,
        "boss",
        &twin_a.id.to_string(),
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("exact-id request");

    let a_items = svc.open_items_for(twin_a_from.peer_id, t0);
    assert_eq!(
        a_items
            .iter()
            .map(|i| (i.direction.as_str(), i.id.as_str()))
            .collect::<Vec<_>>(),
        vec![("reply_owed_by_me", "m-req")],
        "targeted twin A bears the duty: {a_items:?}"
    );
    let b_items = svc.open_items_for(twin_b_from.peer_id, t0);
    assert!(
        b_items.is_empty(),
        "twin B, who never received it, must not get the duty (B1): {b_items:?}"
    );
    let boss_items = svc.open_items_for(boss_from.peer_id, t0);
    assert_eq!(
        boss_items
            .iter()
            .map(|i| i.direction.as_str())
            .collect::<Vec<_>>(),
        vec!["awaiting_their_reply"]
    );
}

/// ★Sent waiting items are found by sender id — they stay after a rename and the row shows the send-time name (ADR-0309 decisions 4·5, TRD S29 B3)★. By-name comparison lost the pre-rename items and showed them to an agent that took the old name.
#[test]
fn a_renamed_sender_still_sees_its_parked_outbound_mail_under_the_send_time_name() {
    let (svc, port) = svc();
    let (alice_from, alice) = live_sender("alice");
    port.set_roster(vec![alice]);
    port.set_dormant(&["bob"]);
    svc.handle_send(
        "m-out",
        alice_from,
        "alice",
        &["bob".to_string()],
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(
        svc.parked_len(tid("bob")),
        1,
        "premise: parked addressed to asleep bob"
    );

    // alice renames — same id, new name. The old name was taken by another agent.
    let (_, renamed) = live_with_id(alice_from.peer_id, "alice2");
    let (other_id, other) = live_distinct("alice");
    port.set_roster(vec![renamed, other]);
    let items = svc.open_items_for(alice_from.peer_id, Instant::now());
    assert_eq!(
        items
            .iter()
            .map(|i| (
                i.direction.as_str(),
                i.id.as_str(),
                i.from.as_str(),
                i.to.as_str()
            ))
            .collect::<Vec<_>>(),
        vec![("outbound_pending", "m-out", "alice", "bob")],
        "the waiting item sent before the rename remains and the row has the name at send time: {items:?}"
    );
    assert!(
        svc.open_items_for(other_id, Instant::now()).is_empty(),
        "not visible to another agent that newly has the old name"
    );
}

/// ★Fills the open-contract limit with **non-retirable** contracts (A7 — reproduces `REQUEST_CAPACITY`)★.
fn fill_open_request_cap(svc: &Arc<MessagingService>, from: SenderIdentity) {
    fill_open_request_cap_with(svc, from, &req_meta("10m", 600));
}

/// ★Fills to the limit **leaving one slot** with non-retirable contracts (H2 — A3's real window)★: if the caller fills it with 1 retirable contract, the only retirable candidate the second recipient of the next send
///   can see is the first recipient's contract that send just opened (the only batch where self-erosion occurs).
fn fill_open_request_cap_leaving_one_free(svc: &Arc<MessagingService>, from: SenderIdentity) {
    fill_open_request_cap(svc, from);
    let last = svc
        .open_items_for(from.peer_id, Instant::now())
        .into_iter()
        .filter(|i| i.direction == Direction::AwaitingTheirReply)
        .last()
        .expect("there are filled contracts");
    svc.close_contract_for_test(&last.id, tid(&last.to));
    assert!(
        svc.occupied_slots_for_test() > 0,
        "premise: filled up near the cap"
    );
}

/// ★Fills the limit with **retirable** contracts (A2/A3 — reproduces victim exchange)★: with no deadline (the daemon owes no notice) a contract is a retirement candidate.
fn fill_open_request_cap_evictable(svc: &Arc<MessagingService>, from: SenderIdentity) {
    fill_open_request_cap_with(
        svc,
        from,
        &SendMeta {
            request: true,
            ..SendMeta::default()
        },
    );
}

/// ★Do not duplicate the constant (A7)★ — growth stops at the limit, so the fixture follows a changed limit. ★Not `open_request_count` (= `!closed`)★: a victim marked for retirement frees a slot but stays in that
///   count and grows without bound (the loop never ends).
fn fill_open_request_cap_with(svc: &Arc<MessagingService>, from: SenderIdentity, meta: &SendMeta) {
    let mut i = 0usize;
    loop {
        let before = svc.occupied_slots_for_test();
        svc.park_absent_for_test(
            &format!("cap{i}"),
            from,
            "boss",
            &format!("victim{i}"),
            "q",
            Entrance::Mcp,
            meta,
        )
        .ok();
        i += 1;
        if svc.occupied_slots_for_test() == before {
            break;
        }
        assert!(
            i < 100_000,
            "the cap is not observed — fixture premise collapsed"
        );
    }
}

/// ★The reply duty stays with the agent (id) that received the request — a different agent with the same name moves neither the letter nor the duty (ADR-0309 decisions 1·5·7)★. A device re-stamping the duty onto the
///   landing side or a name-lookup branch lets B take over A's duty and A sees "nothing to answer".
#[test]
fn the_reply_obligation_stays_with_the_addressed_agent_not_a_namesake() {
    let (svc, port, gate) = svc_gated();
    let (boss_from, boss) = live_sender("boss");
    let (a_from, a_agent) = live_sender_distinct("worker");
    port.set_roster(vec![a_agent.clone()]);
    gate.set_busy(a_agent.id, 0);
    let t0 = Instant::now();

    svc.park_absent_for_test(
        "m-req",
        boss_from,
        "boss",
        &a_agent.id.to_string(),
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("busy recipient → parked request");
    assert_eq!(svc.parked_len(a_agent.id), 1, "premise: parked");

    let (b_from, b_agent) = live_sender_distinct("worker");
    port.set_roster(vec![boss, b_agent.clone()]);
    gate.clear();
    svc.flush_for(b_agent.id);
    assert!(
        port.injected_bodies().is_empty(),
        "same-named B does not receive a letter addressed to A (B2)"
    );
    assert_eq!(svc.parked_len(a_agent.id), 1, "stays in A's queue");

    let b_items = svc.open_items_for(b_from.peer_id, t0);
    assert!(
        b_items.is_empty(),
        "same-named B, who never received the request, must not get the duty: {b_items:?}"
    );
    let a_items = svc.open_items_for(a_from.peer_id, t0);
    assert_eq!(
        a_items
            .iter()
            .map(|i| (i.direction.as_str(), i.id.as_str()))
            .collect::<Vec<_>>(),
        vec![("reply_owed_by_me", "m-req")],
        "the duty stays on targeted A's id: {a_items:?}"
    );
    svc.handle_send(
        "m-rep",
        b_from,
        "worker",
        &["boss".to_string()],
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("row response");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", a_agent.id),
        Some("awaiting_reply"),
        "B's reply cannot close A's contract"
    );
    let boss_items = svc.open_items_for(boss_from.peer_id, t0);
    assert_eq!(
        boss_items
            .iter()
            .map(|i| (i.direction.as_str(), i.id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("awaiting_their_reply", "m-req"),
            ("outbound_pending", "m-req"),
        ],
        "boss waits for the reply, and the letter, not yet received by A, also shows as waiting: {boss_items:?}"
    );
}

#[test]
fn a_reply_racing_its_own_injection_still_finds_the_contract() {
    // ★A reply arriving concurrently with injection also finds the contract★ — the contract holds the receiving id from the moment it opens, independent of injection order (ADR-0309); the receiver is the same agent
    //   restarted (`live_sender("worker")` twice = same id). ★Deterministic race★: `on_inject` is called right before the write, so sending a reply inside it exactly simulates a concurrent reply (no sleep or thread).
    let (svc, port, gate) = svc_gated();
    let (boss_from, boss) = live_sender("boss");
    let (a_from, a_agent) = live_sender("worker");
    port.set_roster(vec![boss.clone(), a_agent.clone()]);
    gate.set_busy(a_agent.id, 0);
    let t0 = Instant::now();

    svc.park_absent_for_test(
        "m-req",
        boss_from,
        "boss",
        &a_agent.id.to_string(),
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("busy recipient → parked request");
    assert_eq!(
        svc.parked_len(tid("worker")),
        1,
        "premise: parked in that id's queue"
    );
    assert_eq!(svc.open_request_count(), 1, "premise: 1 contract open");

    // A new incarnation of the same agent (same id).
    let b_agent = LiveAgent {
        epoch: 1,
        ..a_agent.clone()
    };
    let b_id = b_agent.id;
    port.set_roster(vec![boss.clone(), b_agent.clone()]);
    gate.clear();

    // idx 0 = flush's injection; the reply's own is idx 1, so it is filtered out — re-entering would recurse infinitely.
    {
        let svc2 = svc.clone();
        port.set_on_inject(Arc::new(move |idx| {
            if idx != 0 {
                return;
            }
            svc2.handle_send(
                "m-reply",
                reply_from(b_id),
                "worker",
                &["boss".to_string()],
                "all done",
                Entrance::Mcp,
                &reply_meta("m-req"),
            )
            .expect("the reply send must succeed");
        }));
    }
    svc.flush_for(b_id);

    let bodies = port.injected_bodies();
    assert_eq!(
        bodies.len(),
        2,
        "1 flush delivery + 1 reply (premise — the reply actually went out): {bodies:?}"
    );
    // The reply is recorded before the outer write, so the order assertion is by presence, not by index.
    assert!(
        bodies.iter().any(|b| b.contains(r#"in-reply-to="m-req""#)),
        "the reply envelope must have actually gone out: {bodies:?}"
    );
    assert!(
        bodies.iter().any(|b| b.contains(r#"type="request""#)),
        "the parked request must have been delivered too: {bodies:?}"
    );

    assert_eq!(
        svc.open_request_count(),
        0,
        "the reply that arrived during the inject must have closed the contract"
    );
    assert!(
        svc.open_items_for(b_id, t0).is_empty(),
        "the replying side has no remaining duty either"
    );
    assert!(
        svc.open_items_for(boss_from.peer_id, t0).is_empty(),
        "the sender no longer waits either"
    );

    svc.sweep(t0 + Duration::from_secs(700));
    assert_eq!(
        port.injected_bodies().len(),
        2,
        "a closed contract has no deadline notice: {:?}",
        port.injected_bodies()
    );
    assert_eq!(
        svc.parked_len(tid("boss")),
        0,
        "the notice does not leak into parking either"
    );
    let _ = a_from;
}

#[test]
fn message_state_reports_whether_its_row_list_can_be_trusted_as_complete() {
    let (svc, port) = svc();
    let (from, _s) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![bob]);
    let t0 = Instant::now();
    svc.park_absent_for_test(
        "m1",
        from,
        "alice",
        "bob",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("send");
    let view = svc.message_state("m1", t0).expect("query");
    assert!(
        !view.may_be_truncated,
        "before evict, rows can be asserted to be everything"
    );
}

#[test]
fn open_items_is_empty_when_nothing_is_outstanding() {
    let (svc, port) = svc();
    let (from, _s) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![bob]);
    svc.park_absent_for_test(
        "m1",
        from,
        "alice",
        "bob",
        "hi",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("delivery complete");
    assert!(
        svc.open_items_for(from.peer_id, Instant::now()).is_empty(),
        "a delivered notice is not outstanding"
    );
}

// ══════════════════════════════════════════════════════════════════════════════════════════
// S18 send overhaul acceptance criteria (spec §7) — ADR-0111/0112/0114
// ★Canonical for★: absence · duplicate name = per-recipient failure row · multi-recipient fan-out (one snapshot, one path) · `@all` = everyone but me · partial progress · envelope `to` freeze · multi-request N contracts ·
//   binding/reclaim abolished. Loosening an assertion here is a **contract change** (needs user ratification).
// ══════════════════════════════════════════════════════════════════════════════════════════

fn rows(v: &[RecipientResult]) -> Vec<(String, SendStatus, Option<FailCode>)> {
    v.iter().map(|r| (r.to.clone(), r.status, r.code)).collect()
}

fn send(
    svc: &Arc<MessagingService>,
    msg_id: &str,
    from: SenderIdentity,
    sender_name: &str,
    to: &[&str],
) -> Result<Vec<RecipientResult>, SendReject> {
    send_body(svc, msg_id, from, sender_name, to, "body")
}

/// A notification send with a given body — for asserting **injection order in bytes** (identical bodies cannot be told apart in a batch).
fn send_body(
    svc: &Arc<MessagingService>,
    msg_id: &str,
    from: SenderIdentity,
    sender_name: &str,
    to: &[&str],
    body: &str,
) -> Result<Vec<RecipientResult>, SendReject> {
    let list: Vec<String> = to.iter().map(|t| t.to_string()).collect();
    svc.handle_send(
        msg_id,
        from,
        sender_name,
        &list,
        body,
        Entrance::Mcp,
        &SendMeta::default(),
    )
}

#[test]
fn an_absent_recipient_is_a_failed_row_that_never_parks_but_always_ledgers() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);

    let out =
        send(&svc, "m1", from, "alice", &["ghost"]).expect("row response (not a whole bounce)");
    assert_eq!(
        rows(&out),
        vec![(
            "ghost".to_string(),
            SendStatus::Failed,
            Some(FailCode::RecipientNotFound)
        )],
        "the answer to a send to 1 absent recipient is 1 failed row, not an error (one path — spec §5)"
    );
    assert!(
        out[0].hint.is_some(),
        "a failure row requires code + hint (spec §6)"
    );

    assert_eq!(
        svc.parked_total_for_test(),
        0,
        "not put in the parking queue"
    );
    assert!(
        svc.ledger_statuses("m1")
            .iter()
            .all(|s| *s != DeliveryStatus::Pending),
        "the ledger must have no pending record (never parked)"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Failed],
        "only 1 terminal `failed` row remains"
    );

    let view = svc
        .message_state("m1", Instant::now())
        .expect("a failure row can be queried too");
    assert_eq!(view.rows.len(), out.len());
    assert!(
        !view.may_be_truncated,
        "the expected row count equals the remaining row count"
    );
    assert_eq!(view.rows[0].status, "failed");
}

#[test]
fn one_roster_snapshot_drives_the_whole_fan_out_and_at_all_uses_the_direct_path() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob.clone(), carol.clone()]);

    let via_all = send(&svc, "m-all", from, "alice", &["@all"]).expect("ok");
    let via_names = send(&svc, "m-names", from, "alice", &["bob", "carol"]).expect("ok");
    assert_eq!(
        rows(&via_all),
        rows(&via_names),
        "the `@all` expansion result and direct targeting must have **the same outcome** (one path — ADR-0111 decision 4)"
    );
    assert_eq!(
        rows(&via_all)
            .iter()
            .map(|(t, s, _)| (t.clone(), *s))
            .collect::<Vec<_>>(),
        vec![
            ("bob".to_string(), SendStatus::Delivered),
            ("carol".to_string(), SendStatus::Delivered),
        ]
    );

    let before = port.roster_calls();
    let _ = send(&svc, "m-snap", from, "alice", &["@all", "bob"]).expect("ok");
    assert_eq!(
        port.roster_calls() - before,
        1,
        "the roster is queried once per send regardless of the recipient count (ADR-0111 decision 2)"
    );
}

#[test]
fn at_all_excludes_the_sender_but_explicit_self_naming_still_delivers() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);

    assert_eq!(
        send(&svc, "m1", from, "alice", &["@all"]),
        Err(SendReject::GroupEmpty),
        "if only the sender is alive, @all has a final set of 0 → whole bounce"
    );
    assert!(
        svc.ledger_snapshot().is_empty(),
        "a whole bounce has 0 side effects (no ledger record)"
    );

    let out = send(&svc, "m2", from, "alice", &["@all", "alice"]).expect("not a bounce");
    assert_eq!(
        rows(&out),
        vec![("alice".to_string(), SendStatus::Delivered, None)],
        "a directly targeted self-send survives (the exclusion applies **only to expansion** — spec §4)"
    );

    port.set_dormant(&["sleepy"]);
    let all = send(&svc, "m3", from, "alice", &["@all"])
        .expect("not a bounce if there is an asleep name");
    assert_eq!(
        rows(&all),
        vec![("sleepy".to_string(), SendStatus::Pending, None)],
        "@all expands asleep names and parks them (the sender is still excluded): {all:?}"
    );
    assert_eq!(
        send(&svc, "m4", from, "alice", &["@here"]),
        Err(SendReject::GroupEmpty),
        "@here does not see asleep names, so still a whole bounce"
    );
}

#[test]
fn an_explicit_dormant_token_and_at_all_fold_into_one_row() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![me, bob]);
    port.set_dormant(&["sleepy"]);

    let out = send(&svc, "m1", from, "alice", &["sleepy", "@all"]).expect("not a bounce");
    assert_eq!(
        rows(&out),
        vec![
            ("sleepy".to_string(), SendStatus::Pending, None),
            ("bob".to_string(), SendStatus::Delivered, None),
        ],
        "an asleep name leaves **1 row** only, at the explicit targeting spot (the expanded part is absorbed): {out:?}"
    );
    assert_eq!(
        svc.parked_len(tid("sleepy")),
        1,
        "parking must be 1 item too (no double delivery)"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Pending, DeliveryStatus::Delivered],
        "ledger row count = response row count (2 rows)"
    );
}

#[test]
fn at_all_delivers_to_each_live_twin_in_its_own_row() {
    // ★Expansion resolves directly by registry id (ADR-0309 decision 3, TRD S29 §4 X1)★ — two live sessions with one name are different recipients; re-resolving by name folds them into one `RECIPIENT_AMBIGUOUS` row and neither receives it.
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (d1, dup1) = live_distinct("dup");
    let (d2, dup2) = live_distinct("dup");
    let (z, zed) = live("zed");
    port.set_roster(vec![me, dup1, dup2, zed]);

    let out = send(&svc, "m1", from, "alice", &["@all"]).expect("ok");
    assert_eq!(
        rows(&out),
        vec![
            ("dup".to_string(), SendStatus::Delivered, None),
            ("dup".to_string(), SendStatus::Delivered, None),
            ("zed".to_string(), SendStatus::Delivered, None),
        ],
        "twins each get a row · both delivered"
    );
    assert_eq!(port.injected_targets(), vec![d1, d2, z]);
}

#[test]
fn mixed_to_folds_duplicates_once_and_row_order_is_deterministic() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    let (_c, carol) = live("carol");
    let (_z, zed) = live("zed");
    port.set_roster(vec![me, bob, carol, zed]);

    let out = send(&svc, "m1", from, "alice", &["zed", "@all"]).expect("ok");
    assert_eq!(
        out.iter().map(|r| r.to.as_str()).collect::<Vec<_>>(),
        vec!["zed", "bob", "carol"],
        "the explicit token (zed) first → then the expansion results alphabetically (bob, carol). zed is only one line"
    );
    assert_eq!(
        out.len(),
        3,
        "writing a name already in @all again does not add rows"
    );
    assert_eq!(
        port.injected_bodies().len(),
        3,
        "1 delivery to an overlapping recipient"
    );
}

#[test]
fn a_name_typo_fails_only_its_own_row_while_live_recipients_still_receive() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![me, bob]);

    let out =
        send(&svc, "m1", from, "alice", &["nonexistent-name", "bob"]).expect("partial progress");
    assert_eq!(
        rows(&out),
        vec![
            (
                "nonexistent-name".to_string(),
                SendStatus::Failed,
                Some(FailCode::RecipientNotFound)
            ),
            ("bob".to_string(), SendStatus::Delivered, None),
        ]
    );
    assert_eq!(
        port.injected_bodies().len(),
        1,
        "goes to the live recipient as is"
    );

    let before = port.injected_bodies().len();
    assert!(matches!(
        send(&svc, "m2", from, "alice", &["@typo", "bob"]),
        Err(SendReject::GroupNotFound { .. })
    ));
    assert_eq!(
        port.injected_bodies().len(),
        before,
        "a whole bounce has 0 deliveries"
    );
}

#[test]
fn partial_progress_mixes_delivered_pending_and_failed_in_one_send() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (b_id, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);
    gate.set_busy(b_id, 0);

    let out = svc
        .handle_send(
            "m1",
            from,
            "alice",
            &["bob".to_string(), "carol".to_string(), "ghost".to_string()],
            "body",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("partial progress is Ok");
    assert_eq!(
        rows(&out),
        vec![
            ("bob".to_string(), SendStatus::Pending, None),
            ("carol".to_string(), SendStatus::Delivered, None),
            (
                "ghost".to_string(),
                SendStatus::Failed,
                Some(FailCode::RecipientNotFound)
            ),
        ]
    );

    let all_failed = send(&svc, "m2", from, "alice", &["ghost1", "ghost2"]).expect("Ok shape");
    assert!(
        all_failed.iter().all(|r| r.status == SendStatus::Failed),
        "all rows failed"
    );
    assert_eq!(all_failed.len(), 2);
}

#[test]
fn a_full_mailbox_fails_only_that_row_without_any_reclaim_attempt() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (f_id, full) = live("full");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, full, carol]);
    gate.set_busy(f_id, 0);

    for i in 0..100 {
        let out = send(&svc, &format!("f{i}"), from, "alice", &["full"]).expect("within the cap");
        assert_eq!(out[0].status, SendStatus::Pending, "#{i}");
    }
    assert_eq!(svc.parked_len(tid("full")), 100);
    let oldest_before = svc.parked_msg_ids(tid("full"))[0].clone();

    let out = send(&svc, "over", from, "alice", &["full", "carol"]).expect("partial progress");
    assert_eq!(
        rows(&out),
        vec![
            (
                "full".to_string(),
                SendStatus::Failed,
                Some(FailCode::MailboxFull)
            ),
            ("carol".to_string(), SendStatus::Delivered, None),
        ],
        "one full recipient does not block the rest of the delivery (no escalation to a whole bounce)"
    );
    assert_eq!(svc.parked_len(tid("full")), 100, "queue length unchanged");
    assert_eq!(
        svc.parked_msg_ids(tid("full"))[0],
        oldest_before,
        "the oldest item is still there = **no reclaim attempt** (ADR-0114 decision 1)"
    );
    assert_eq!(
        svc.ledger_statuses("over"),
        vec![DeliveryStatus::Failed, DeliveryStatus::Delivered],
        "a failed recipient leaves a terminal ledger row too"
    );
}

#[test]
fn a_multi_recipient_request_opens_one_independent_contract_per_recipient() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (b_id, bob) = live("bob");
    let (c_id, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);

    let out = svc
        .handle_send(
            "m-req",
            from,
            "alice",
            &["bob".to_string(), "carol".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("ok");
    assert!(out.iter().all(|r| r.status == SendStatus::Delivered));
    assert_eq!(svc.open_request_count(), 2, "1 contract per recipient");

    let bob_from = SenderIdentity {
        peer_id: b_id,
        epoch: 0,
        node: None,
    };
    svc.handle_send(
        "m-rep",
        bob_from,
        "bob",
        &["alice".to_string()],
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("reply delivery");
    assert_eq!(
        svc.open_request_count(),
        1,
        "no reply-all — carol's contract stays open"
    );

    svc.sweep(Instant::now() + Duration::from_secs(601));
    let notices: Vec<_> = svc
        .ledger_snapshot()
        .into_iter()
        .filter(|(_, from, _, _)| from == NOTICE_SENDER_LABEL)
        .collect();
    assert_eq!(
        notices.len(),
        1,
        "a replied contract has no notice: {notices:?}"
    );
    let _ = c_id;
}

#[test]
fn the_envelope_to_attribute_is_frozen_at_send_time_and_survives_the_flush() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (b_id, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);
    gate.set_busy(b_id, 0);

    let out = svc
        .handle_send(
            "m1",
            from,
            "alice",
            &["@all".to_string(), "ghost".to_string()],
            "everyone stand by",
            Entrance::Mcp,
            &SendMeta::default(),
        )
        .expect("ok");
    assert_eq!(
        rows(&out),
        vec![
            (
                "ghost".to_string(),
                SendStatus::Failed,
                Some(FailCode::RecipientNotFound)
            ),
            ("bob".to_string(), SendStatus::Pending, None),
            ("carol".to_string(), SendStatus::Delivered, None),
        ]
    );
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="alice" to="@all">everyone stand by</message>"#.to_string()],
        "2 accepted → to exposed · @addresses kept as tokens without expanding · failed tokens excluded"
    );

    gate.clear();
    svc.flush_for(b_id);
    assert_eq!(
        port.injected_bodies().len(),
        2,
        "the parked item was delivered by the flush"
    );
    assert_eq!(
        port.injected_bodies()[1],
        r#"<message from="alice" to="@all">everyone stand by</message>"#,
        "the notation at send time as is (the park payload carries the frozen value up to the flush)"
    );

    drop(svc);
    let (svc2, port2) = super::tests::svc();
    let (from2, me2) = live_sender("alice");
    let (_z, zed) = live("zed");
    port2.set_roster(vec![me2, zed]);
    send(&svc2, "m2", from2, "alice", &["zed"]).expect("ok");
    assert_eq!(
        port2.injected_bodies(),
        vec![r#"<message from="alice">body</message>"#.to_string()],
        "1 accepted → to attribute omitted"
    );
}

#[test]
fn the_to_attribute_lists_tokens_in_input_notation_order() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);

    send(&svc, "m1", from, "alice", &["@all", "carol"]).expect("ok");
    assert!(
        port.injected_bodies()[0].contains(r#"to="@all,carol""#),
        "in the order the sender wrote (@all first, then the explicit name): {:?}",
        port.injected_bodies()
    );
}

// ── Revived regressions (the load-bearing axes the old C4 suite held) ────────────────────────────────

#[test]
fn the_cap_denominator_counts_the_batch_that_left_the_queue_during_a_flush() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (r_id, recv) = live("recv");
    port.set_roster(vec![me, recv]);
    gate.set_busy(r_id, 0);
    for i in 0..100 {
        send(&svc, &format!("p{i}"), from, "alice", &["recv"]).expect("parking within the cap");
    }
    assert_eq!(svc.parked_len(tid("recv")), 100);

    gate.clear();
    let during: Arc<StdMutex<Vec<SendStatus>>> = Arc::new(StdMutex::new(Vec::new()));
    let (svc_h, from_h, seen_h) = (svc.clone(), from, during.clone());
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 {
            return;
        }
        let out = svc_h
            .handle_send(
                "concurrent",
                from_h,
                "alice",
                &["recv".to_string()],
                "b",
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("row response");
        seen_h.lock().unwrap().push(out[0].status);
    }));
    svc.flush_for(r_id);

    assert_eq!(
        during.lock().unwrap().as_slice(),
        &[SendStatus::Failed],
        "new inflow while a batch is out is caught by the denominator (queue + in-flight) and bounced (F1)"
    );
    assert_eq!(
        svc.ledger_statuses("concurrent"),
        vec![DeliveryStatus::Failed],
        "a bounce also remains in the ledger as a failure row (ADR-0111 — the reverse of the old 'bounces are not recorded in the ledger')"
    );
}

#[test]
fn a_second_flush_defers_while_a_batch_is_in_flight_and_the_settlement_re_rings_the_doorbell() {
    let (svc, port, gate, bell) = svc_gated_with_doorbell();
    let (from, me) = live_sender("alice");
    let (r_id, recv) = live("recv");
    port.set_roster(vec![me, recv]);
    gate.set_busy(r_id, 0);
    for i in 0..2 {
        send(&svc, &format!("p{i}"), from, "alice", &["recv"]).expect("park");
    }
    gate.clear();
    bell.take(); // The parking doorbell is out of interest here — only the deferral/retake axis is looked at.

    let svc_h = svc.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx == 0 {
            svc_h.flush_for(r_id);
        }
    }));
    svc.flush_for(r_id);

    assert_eq!(
        port.injected_bodies().len(),
        2,
        "no overlapping runs, so the batch runs only once, yet everything goes out"
    );
    assert!(
        bell.take().contains(&r_id),
        "a deferred wake-up **must be rung again** at settlement (no lost wakeup)"
    );
}

// ══════════════════════════════════════════════════════════════════════════════════════════
// /review code deep — fix round 1 regression net (A2·A3·A5·A6·A7·A8 · C2·C4)
//   ★A1 (reply contract handling) was replaced by the ratified rule★ (ADR-0116 decision 2, ADR-0118) — guarded by the two tests below (confirmed unreachable → `reply_failed` / transient → stays open + retry closes it).
// ══════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn a_reply_to_a_requester_that_exists_nowhere_fails_the_contract_and_stops_the_timeout() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss.clone(), worker]);

    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    assert_eq!(svc.open_request_count(), 1);
    let slots_before = svc.occupied_slots_for_test();

    // The requester (boss) is dead and **has no profile either** — it becomes a name in no source.
    port.set_roster(vec![LiveAgent {
        id: w_id,
        name: "worker".to_string(),
        epoch: 0,
        turn_signal: true,
    }]);
    let worker_from = SenderIdentity {
        peer_id: w_id,
        epoch: 0,
        node: None,
    };
    let rows_out = svc
        .handle_send(
            "m-rep",
            worker_from,
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rows_out[0].code,
        Some(FailCode::RecipientNotFound),
        "a reply does not go to a nonexistent requester"
    );
    assert_eq!(
        svc.open_request_count(),
        0,
        "a reply confirmed unreachable **terminates** the contract as reply_failed (ADR-0116 decision 2)"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("reply_failed"),
        "the terminal word is not replied — it does not claim the reply went through (spec §6 axis distinction)"
    );
    assert_eq!(
        svc.occupied_slots_for_test(),
        slots_before - 1,
        "left out of the 512 count (ADR-0118 decision 4 — so zombies do not eat the cap)"
    );
    let owed = svc.open_items_for(w_id, Instant::now());
    assert!(
        !owed.iter().any(|i| i.id == "m-req"),
        "a terminated contract must not be in the outstanding list: {owed:?}"
    );
    assert_eq!(
        svc.ledger_statuses("m-req"),
        vec![DeliveryStatus::Delivered]
    );
    svc.sweep(Instant::now() + Duration::from_secs(601));
    assert!(
        !svc.ledger_snapshot()
            .iter()
            .any(|(_, from, _, _)| from == NOTICE_SENDER_LABEL),
        "no deadline-exceeded notice must go out for a terminated contract"
    );
}

#[test]
fn a_reply_that_failed_for_a_transient_reason_keeps_the_contract_open_and_a_retry_closes_it() {
    let (svc, port, gate) = svc_gated();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    let boss_id = boss_from.peer_id;
    port.set_roster(vec![boss.clone(), worker.clone()]);

    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");

    gate.set_busy(boss_id, 0);
    for i in 0..100 {
        send(&svc, &format!("fill{i}"), boss_from, "boss", &["boss"]).expect("park");
    }
    let worker_from = SenderIdentity {
        peer_id: w_id,
        epoch: 0,
        node: None,
    };
    let rows_out = svc
        .handle_send(
            "m-rep",
            worker_from,
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rows_out[0].code,
        Some(FailCode::MailboxFull),
        "the mailbox is full, so this reply is a failure row"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("awaiting_reply"),
        "a failure for a temporary reason is a **no-op** — the contract stays open (ADR-0118 decision 2)"
    );

    svc.flush_for(boss_id);
    gate.clear();
    svc.flush_for(boss_id);
    let retry = svc
        .handle_send(
            "m-rep2",
            worker_from,
            "worker",
            &["boss".to_string()],
            "done (retry)",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        retry[0].status,
        SendStatus::Delivered,
        "the retry is delivered: {retry:?}"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("replied"),
        "a successful retry closes the contract on the normal path (the reason for staying open)"
    );
}

#[test]
fn an_ambiguous_reply_target_also_leaves_the_contract_open() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss.clone(), worker]);
    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");

    let (_b2, boss_twin) = live_distinct("boss");
    let (_w2, worker_again) = live("worker");
    port.set_roster(vec![boss, boss_twin, worker_again]);
    let worker_from = SenderIdentity {
        peer_id: w_id,
        epoch: 0,
        node: None,
    };
    let rows_out = svc
        .handle_send(
            "m-rep",
            worker_from,
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rows_out[0].code,
        Some(FailCode::RecipientAmbiguous),
        "cannot deliver to a same-named requester: {rows_out:?}"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("awaiting_reply"),
        "a same-name failure is a **no-op** — the contract stays open (once the user sorts out the names, a retry closes it)"
    );
    assert_eq!(
        svc.open_request_count(),
        1,
        "not left out of the 512 count (not a termination)"
    );
}

#[test]
fn a_planned_retirement_that_vanished_before_commit_is_not_reported() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    port.set_roster(vec![me]);
    fill_open_request_cap_evictable(&svc, from);
    let _ = retirement_reports::drain();

    let res = reserve_marked_contract(&svc, from, "m-phantom");
    let (vid, vto) = {
        let r = res
            .retired
            .as_ref()
            .expect("premise: the victim was marked");
        (r.request_id.clone(), r.recipient_id)
    };

    {
        let mut st = svc.state.lock().expect("lock");
        let now = Instant::now();
        // ① Push the victim's history row out of the ring (still open, so not an evict cleanup target); the ring capacity constant is not duplicated — it loops until that row vanishes.
        let mut i = 0usize;
        while !st.ledger.records_for(&vid).is_empty() {
            st.ledger.record(
                &format!("flood{i}"),
                "boss",
                tid("boss"),
                "sink",
                Some(tid("sink")),
                "x",
                DeliveryStatus::Delivered,
                now,
            );
            i += 1;
            assert!(
                i < 100_000,
                "the ring rotation is not observed — fixture premise collapsed"
            );
        }
        // ② Close and ③ one more row → the purge on the evict path cleans up that contract that is "finished and has no history".
        st.ledger.close_for_test(&vid, vto, now);
        st.ledger.record(
            "flood-last",
            "boss",
            tid("boss"),
            "sink",
            Some(tid("sink")),
            "x",
            DeliveryStatus::Delivered,
            now,
        );
    }
    assert!(
        !svc.contract_tracked_for_test(&vid, vto),
        "premise: the victim vanished before commit (purge) — if this premise breaks, the assertions below are meaningless"
    );

    let mut log = RetirementLog::default();
    {
        let mut st = svc.state.lock().expect("lock");
        res.commit(&mut st, &mut log);
    }
    assert!(
        log.real.is_empty(),
        "if the commit actually removed nothing, it is not counted as a retirement: {:?}",
        log.real
    );
    assert_eq!(
        log.phantom.len(),
        1,
        "it remains as an anomaly (ghost plan) instead"
    );
    log_contract_retirements("m-phantom", &log.real);
    let reports = retirement_reports::drain();
    assert!(
        reports.is_empty(),
        "if the commit actually removed nothing, there must be no retirement report either (no ghost retirement): {reports:?}"
    );
    assert!(
        svc.contract_tracked_for_test("m-phantom", tid("ghost-worker")),
        "the reservation's own contract must be alive"
    );
    assert_eq!(svc.marked_retirements_for_test(), 0, "no mark remains");
}

#[test]
fn a_retirement_is_actually_reported_and_only_when_it_happened() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    let (_w, worker) = live("worker");
    port.set_roster(vec![me, worker]);
    fill_open_request_cap_evictable(&svc, from);
    let _ = retirement_reports::drain();

    // ① A send where retirement really happens (an idle recipient = the immediate-delivery branch).
    let out = svc
        .handle_send(
            "m-retire",
            from,
            "boss",
            &["worker".to_string()],
            "do it",
            Entrance::Mcp,
            &SendMeta {
                request: true,
                ..SendMeta::default()
            },
        )
        .expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Delivered,
        "premise: the immediate delivery branch"
    );
    let reports = retirement_reports::drain();
    assert_eq!(
        reports.len(),
        1,
        "1 retirement must be reported in exactly 1 line — if the metering is before the outcome loop, it is 0 lines: {reports:?}"
    );
    assert!(
        !reports[0].0.is_empty() && reports[0].0 != "m-retire",
        "the report must point at **the old contract that was evicted** (not the new send): {reports:?}"
    );
    assert!(
        !svc.contract_tracked_for_test(&reports[0].0, reports[0].1),
        "the reported contract must have actually vanished (must not report something that did not happen)"
    );

    // ② A send that ends in failure (fill the limit with **non-retirable** ones → RequestCapacity — needs a new service so ①'s retirable contract is not picked as a victim).
    let (svc, port) = super::tests::svc();
    let (from, me) = live_sender("boss");
    let (_w2, worker2) = live("worker");
    port.set_roster(vec![me, worker2]);
    fill_open_request_cap(&svc, from);
    let _ = retirement_reports::drain();
    let out2 = svc
        .handle_send(
            "m-nope",
            from,
            "boss",
            &["worker".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response");
    assert_eq!(
        out2[0].code,
        Some(FailCode::RequestCapacity),
        "premise: failure row due to cap saturation: {out2:?}"
    );
    assert!(
        retirement_reports::drain().is_empty(),
        "reporting a retirement that did not happen sends the operator chasing a ghost retirement"
    );
}

#[test]
fn a_request_that_ends_as_a_failed_row_retires_nobody() {
    {
        let (svc, port, gate) = svc_gated();
        let (from, me) = live_sender("boss");
        let (t_id, target) = live("worker");
        let (_l, lead) = live("lead");
        port.set_roster(vec![me, target, lead]);
        // Fills only the worker queue to the cap — it is a notification so it is unrelated to the contract axis.
        gate.set_busy(t_id, 0);
        for i in 0..100 {
            send(&svc, &format!("filler{i}"), from, "boss", &["worker"]).expect("park");
        }
        fill_open_request_cap_evictable(&svc, from);
        let occupied_before = svc.occupied_slots_for_test();
        let tracking_before = svc.tracking_len_for_test();
        assert_eq!(
            svc.marked_retirements_for_test(),
            0,
            "premise: no mark remains"
        );
        let _ = retirement_reports::drain();

        let out = svc
            .handle_send(
                "m-late",
                from,
                "boss",
                &["lead".to_string(), "worker".to_string()],
                "do it",
                Entrance::Mcp,
                &req_meta("10m", 600),
            )
            .expect("row response");
        let worker_row = out.iter().find(|r| r.to == "worker").expect("worker row");
        assert_eq!(
            worker_row.code,
            Some(FailCode::MailboxFull),
            "a recipient with a full mailbox must end as a failure row at the cap gate: {out:?}"
        );
        let lead_row = out.iter().find(|r| r.to == "lead").expect("lead row");
        assert_eq!(
            lead_row.status,
            SendStatus::Delivered,
            "premise: the earlier recipient is accepted normally and actually retires its own victim: {out:?}"
        );
        assert_eq!(
            svc.marked_retirements_for_test(),
            0,
            "a request that ended in failure **retires nobody** — no mark may remain"
        );
        assert_eq!(
            svc.occupied_slots_for_test(),
            occupied_before,
            "the cap denominator must be unchanged (the success offsets −victim +new) — if the failure's mark remains, the denominator shrinks forever"
        );
        assert_eq!(
            svc.tracking_len_for_test(),
            tracking_before,
            "no provisional contract may remain either — if one does, tracking grows unbounded"
        );
        assert!(!svc.contract_tracked_for_test("m-late", tid("worker")));
        assert!(
            svc.contract_tracked_for_test("m-late", tid("lead")),
            "a failed recipient's rollback must not take away the contract of a successful recipient of the same send"
        );
        let reports = retirement_reports::drain();
        assert_eq!(
            reports.len(),
            1,
            "only 1 retirement, for the accepted recipient: {reports:?}"
        );
        assert_ne!(
            reports[0].1,
            tid("worker"),
            "a failure row is not the subject of a retirement"
        );
    }

    // ── pass A branch (separate assertion) — when the queue is already full at the decision stage ─────────────────────
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("boss");
    let (f_id, full) = live("full");
    port.set_roster(vec![me, full]);
    gate.set_busy(f_id, 0);
    for i in 0..100 {
        send(&svc, &format!("p{i}"), from, "boss", &["full"]).expect("park");
    }
    fill_open_request_cap_evictable(&svc, from);
    let occupied_before = svc.occupied_slots_for_test();
    let out = svc
        .handle_send(
            "m-passa",
            from,
            "boss",
            &["full".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response");
    assert_eq!(out[0].code, Some(FailCode::MailboxFull));
    assert_eq!(
        svc.marked_retirements_for_test(),
        0,
        "a pass A failure does not establish a retirement either"
    );
    assert_eq!(svc.occupied_slots_for_test(), occupied_before);
}

#[test]
fn a_send_never_cannibalizes_a_contract_it_opened_itself() {
    // ★The fixture shape is load-bearing★: filling the limit only with contracts **older** than this send means victim selection (`min_by_key(created_at)`) cannot pick this send's own contract and the test is vacuous.
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    let (_a, w1) = live("w1");
    let (_b, w2) = live("w2");
    port.set_roster(vec![me, w1, w2]);

    fill_open_request_cap_leaving_one_free(&svc, from);
    svc.park_absent_for_test(
        "spare",
        from,
        "boss",
        "spare-victim",
        "q",
        Entrance::Mcp,
        &SendMeta {
            request: true,
            ..SendMeta::default()
        },
    )
    .expect("fills the 1 spare spot with a retirable contract");

    let out = svc
        .handle_send(
            "m-two",
            from,
            "boss",
            &["w1".to_string(), "w2".to_string()],
            "do it",
            Entrance::Mcp,
            &SendMeta {
                request: true,
                ..SendMeta::default()
            },
        )
        .expect("row response");
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[0].status,
        SendStatus::Delivered,
        "the first recipient gets the spare victim and is accepted: {out:?}"
    );
    assert!(
        svc.contract_tracked_for_test("m-two", tid("w1")),
        "★key★: the first recipient's contract must be alive — the second recipient of the same send must not eat it"
    );
    match out[1].status {
        SendStatus::Failed => assert_eq!(
            out[1].code,
            Some(FailCode::RequestCapacity),
            "the second recipient's failure reason is only the cap (since it cannot eat its own send): {out:?}"
        ),
        _ => assert!(
            svc.contract_tracked_for_test("m-two", tid("w2")),
            "an accepted recipient must have its own contract: {out:?}"
        ),
    }
    // Cross-check by sender attribution — number of accepted recipients == number of contracts opened by this send (attribution instead of the total).
    let admitted = out
        .iter()
        .filter(|r| r.status != SendStatus::Failed)
        .count();
    let mine = svc
        .open_items_for(from.peer_id, Instant::now())
        .into_iter()
        .filter(|i| i.direction == Direction::AwaitingTheirReply && i.id == "m-two")
        .count();
    assert_eq!(
        mine, admitted,
        "each accepted recipient must have one contract (self-cannibalization would leave it short)"
    );
}

#[test]
fn an_unsettled_reservation_panics_in_debug_and_rolls_itself_back() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    port.set_roster(vec![me]);
    fill_open_request_cap_evictable(&svc, from);
    let occupied_before = svc.occupied_slots_for_test();
    let tracking_before = svc.tracking_len_for_test();

    {
        let mut st = svc.state.lock().expect("lock");
        let retired = match st.ledger.open_request(
            "m-drop",
            "boss",
            from.peer_id,
            "ghost-worker",
            tid("ghost-worker"),
            None,
            Instant::now(),
        ) {
            OpenOutcome::OpenedAfterMarking(rc) => Some(rc),
            other => panic!("premise: a mark must be attached by cap pressure — {other:?}"),
        };
        assert_eq!(st.ledger.marked_retirement_count_for_test(), 1, "1 mark");
        let res = open_reservation(&mut st, &svc, "m-drop", tid("ghost-worker"), retired);
        drop(st); // Release the lock so that Drop's try_lock succeeds.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let hit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _unsettled = res;
        }));
        std::panic::set_hook(hook);
        assert!(
            hit.is_err(),
            "vanishing without settlement must blow up immediately in a debug build (H1 — the test catches the forgotten branch)"
        );
    }

    assert!(
        !svc.contract_tracked_for_test("m-drop", tid("ghost-worker")),
        "Drop must remove the provisional contract"
    );
    assert_eq!(
        svc.marked_retirements_for_test(),
        0,
        "Drop must release the victim mark too — if it remains, the cap denominator shrinks forever"
    );
    assert_eq!(svc.occupied_slots_for_test(), occupied_before);
    assert_eq!(svc.tracking_len_for_test(), tracking_before);
}

#[test]
fn a_parked_recipient_keeps_the_contract_its_own_send_opened() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("boss");
    let (w1_id, w1) = live("w1");
    let (_b, w2) = live("w2");
    port.set_roster(vec![me, w1, w2]);
    gate.set_busy(w1_id, 0);

    fill_open_request_cap_leaving_one_free(&svc, from);
    svc.park_absent_for_test(
        "spare",
        from,
        "boss",
        "spare-victim",
        "q",
        Entrance::Mcp,
        &SendMeta {
            request: true,
            ..SendMeta::default()
        },
    )
    .expect("fills the 1 spare spot with a retirable contract");

    let out = svc
        .handle_send(
            "m-park",
            from,
            "boss",
            &["w1".to_string(), "w2".to_string()],
            "do it",
            Entrance::Mcp,
            &SendMeta {
                request: true,
                ..SendMeta::default()
            },
        )
        .expect("row response");
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[0].status,
        SendStatus::Pending,
        "premise: the first recipient is in a turn, so it is parked (running this branch is the purpose of this test): {out:?}"
    );
    assert_eq!(svc.parked_len(tid("w1")), 1, "actually put in the queue");
    assert!(
        svc.contract_tracked_for_test("m-park", tid("w1")),
        "★key★: the parked recipient's contract must be alive — the second recipient of the same send must not eat it"
    );
    assert!(
        !svc.contract_tracked_for_test("spare", tid("spare-victim")),
        "the parking branch must also settle with a **commit** and physically remove the marked victim (with rollback/no settlement the mark remains and the cap denominator shrinks forever)"
    );
    assert_eq!(
        svc.marked_retirements_for_test(),
        0,
        "once settlement is done, no mark can remain"
    );
    match out[1].status {
        SendStatus::Failed => assert_eq!(
            out[1].code,
            Some(FailCode::RequestCapacity),
            "the second recipient's failure reason is only the cap (since it cannot eat its own send): {out:?}"
        ),
        _ => assert!(
            svc.contract_tracked_for_test("m-park", tid("w2")),
            "an accepted recipient must have its own contract: {out:?}"
        ),
    }
    let admitted = out
        .iter()
        .filter(|r| r.status != SendStatus::Failed)
        .count();
    let mine = svc
        .open_items_for(from.peer_id, Instant::now())
        .into_iter()
        .filter(|i| i.direction == Direction::AwaitingTheirReply && i.id == "m-park")
        .count();
    assert_eq!(
        mine, admitted,
        "one contract per accepted recipient — if the parked contract stays provisional, it comes up short here"
    );
}

/// Makes one provisional reservation **with the mark attached** under limit pressure (the caller settles it or not). F1's two hard paths (`try_lock` failure, unwinding) assume the reservation already exists;
/// going through the send path would finish settlement inside it and make reproduction impossible.
fn reserve_marked_contract<'a>(
    svc: &'a Arc<MessagingService>,
    from: SenderIdentity,
    msg_id: &str,
) -> Reservation<'a> {
    let mut st = svc.state.lock().expect("lock");
    let retired = match st.ledger.open_request(
        msg_id,
        "boss",
        from.peer_id,
        "ghost-worker",
        tid("ghost-worker"),
        None,
        Instant::now(),
    ) {
        OpenOutcome::OpenedAfterMarking(rc) => Some(rc),
        other => panic!("premise: a mark must be attached by cap pressure — {other:?}"),
    };
    assert_eq!(st.ledger.marked_retirement_count_for_test(), 1, "1 mark");
    let res = open_reservation(&mut st, svc, msg_id, tid("ghost-worker"), retired);
    drop(st);
    res
}

fn catch_quietly(f: impl FnOnce()) -> std::thread::Result<()> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    std::panic::set_hook(hook);
    r
}

#[test]
fn a_sweep_during_a_slow_injection_never_touches_the_live_reservation() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![me, worker]);
    fill_open_request_cap_evictable(&svc, from);
    let occupied_before = svc.occupied_slots_for_test();
    let _ = retirement_reports::drain();

    {
        let svc2 = svc.clone();
        port.set_on_inject(Arc::new(move |idx| {
            if idx != 0 {
                return;
            }
            // Why the time is given as **one hour later**: it means no time threshold could have saved this send.
            svc2.sweep(Instant::now() + Duration::from_secs(3600));
        }));
    }
    let out = svc
        .handle_send(
            "m-slow",
            from,
            "boss",
            &["worker".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Delivered,
        "premise: took the inject branch: {out:?}"
    );

    assert!(
        svc.contract_tracked_for_test("m-slow", tid("worker")),
        "the sweep must not reclaim a reservation whose owner is alive (R1)"
    );
    let sender_side: Vec<String> = svc
        .open_items_for(from.peer_id, Instant::now())
        .into_iter()
        .filter(|i| i.id == "m-slow")
        .map(|i| i.direction.as_str().to_string())
        .collect();
    assert_eq!(
        sender_side,
        vec!["awaiting_their_reply".to_string()],
        "the sender must wait for the reply: {sender_side:?}"
    );
    let recipient_side: Vec<String> = svc
        .open_items_for(w_id, Instant::now())
        .into_iter()
        .filter(|i| i.id == "m-slow")
        .map(|i| i.direction.as_str().to_string())
        .collect();
    assert_eq!(
        recipient_side,
        vec!["reply_owed_by_me".to_string()],
        "the recipient must see the duty to answer: {recipient_side:?}"
    );

    let reports = retirement_reports::drain();
    assert_eq!(
        reports.len(),
        1,
        "1 retirement = 1 report line: {reports:?}"
    );
    assert_eq!(svc.marked_retirements_for_test(), 0, "no mark remains");
    assert_eq!(
        svc.occupied_slots_for_test(),
        occupied_before,
        "the cap arithmetic is unchanged too (1 retired − 1 new)"
    );

    svc.handle_send(
        "m-reply",
        reply_from(w_id),
        "worker",
        &["boss".to_string()],
        "all done",
        Entrance::Mcp,
        &reply_meta("m-slow"),
    )
    .expect("reply send");
    // The observation surface of closing = **the outstanding lookup** (the tracking item itself remains until cleaned up together with the history).
    assert!(
        svc.open_items_for(from.peer_id, Instant::now())
            .iter()
            .all(|i| i.id != "m-slow"),
        "the reply must close the contract — it disappears from the sender's outstanding items (with the old hole it was NoMatch and stayed forever)"
    );
    assert!(
        svc.open_items_for(w_id, Instant::now())
            .iter()
            .all(|i| i.id != "m-slow"),
        "the replier's duty must disappear too"
    );
    assert_eq!(
        svc.ledger_statuses("m-slow"),
        vec![DeliveryStatus::Replied],
        "the history must close as `Replied` too — the refutation of the permanent `Delivered` the probe saw (a lie in the audit record)"
    );
}

#[test]
fn a_reservation_dropped_while_another_thread_holds_the_lock_is_reclaimed_by_the_sweep() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    port.set_roster(vec![me]);
    fill_open_request_cap_evictable(&svc, from);
    let occupied_before = svc.occupied_slots_for_test();
    let tracking_before = svc.tracking_len_for_test();

    let guard = reserve_marked_contract(&svc, from, "m-locked");

    // Another thread **holds the lock while waiting** → drop the guard in that window (reproduces production lock contention).
    let (locked_tx, locked_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let holder = {
        let svc2 = svc.clone();
        std::thread::spawn(move || {
            let _st = svc2.state.lock().expect("lock");
            locked_tx.send(()).expect("signal");
            release_rx.recv().expect("release signal");
        })
    };
    locked_rx.recv().expect("lock held confirmed");
    let hit = catch_quietly(|| drop(guard));
    if cfg!(debug_assertions) {
        assert!(
            hit.is_err(),
            "a missed settlement must be red in debug (H1)"
        );
    }
    release_tx.send(()).expect("release");
    holder.join().expect("holder");

    assert!(
        svc.contract_tracked_for_test("m-locked", tid("ghost-worker")),
        "try_lock failed, so Drop could do nothing — if this premise breaks, the guarantee assertions below become meaningless"
    );
    assert_eq!(svc.marked_retirements_for_test(), 1, "the mark remains too");

    svc.sweep(Instant::now() + Duration::from_secs(30));
    assert!(
        !svc.contract_tracked_for_test("m-locked", tid("ghost-worker")),
        "the sweep must reclaim the provisional contract (F1 guarantee layer)"
    );
    assert_eq!(
        svc.marked_retirements_for_test(),
        0,
        "the victim mark must be released too — if it remains, the cap denominator shrinks forever"
    );
    assert_eq!(svc.occupied_slots_for_test(), occupied_before);
    assert_eq!(svc.tracking_len_for_test(), tracking_before);
}

#[test]
fn a_reservation_dropped_while_unwinding_neither_aborts_nor_leaks() {
    // There is no assertion that abort did not happen — the very fact that this test runs to the end is the evidence.
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    port.set_roster(vec![me]);
    fill_open_request_cap_evictable(&svc, from);
    let occupied_before = svc.occupied_slots_for_test();
    let tracking_before = svc.tracking_len_for_test();

    let hit = catch_quietly(|| {
        let _guard = reserve_marked_contract(&svc, from, "m-unwind");
        panic!("boom");
    });
    let payload = *hit
        .expect_err("the panic must propagate")
        .downcast::<&str>()
        .expect("the payload is the original panic as is");
    assert_eq!(
        payload, "boom",
        "if Drop replaced the original panic with its own panic, the cause would vanish"
    );

    assert!(
        !svc.contract_tracked_for_test("m-unwind", tid("ghost-worker")),
        "even during unwinding, the rollback is performed on a best-effort basis"
    );
    assert_eq!(svc.marked_retirements_for_test(), 0);
    assert_eq!(svc.occupied_slots_for_test(), occupied_before);
    assert_eq!(svc.tracking_len_for_test(), tracking_before);
}

#[test]
fn a_parked_reply_still_closes_the_contract() {
    let (svc, port, gate) = svc_gated();
    let (boss_from, boss) = live_sender("boss");
    let boss_id = boss.id;
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss, worker]);

    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    assert_eq!(svc.open_request_count(), 1);

    gate.set_busy(boss_id, 0);
    let rows_out = svc
        .handle_send(
            "m-rep",
            reply_from(w_id),
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rows_out[0].status,
        SendStatus::Pending,
        "parked for a requester in a turn: {rows_out:?}"
    );
    assert_eq!(
        svc.open_request_count(),
        0,
        "★a parked reply closes the contract too (M5)★ — it was accepted, so it will be delivered soon"
    );
    svc.sweep(Instant::now() + Duration::from_secs(601));
    assert!(
        !svc.ledger_snapshot()
            .iter()
            .any(|(_, from, _, _)| from == NOTICE_SENDER_LABEL),
        "a closed contract has no false deadline notice"
    );
}

#[test]
fn the_to_attribute_rules_hold_for_every_token_shape() {
    // ★Why white-box★: "an `@` token's expansion is **all failures**" cannot be made black-box while `@all` is the only source (its key is the live roster, incompatible with the 2-or-more-accepted condition for an
    //   envelope); a future source (folder group) will use the rule, so the decision function is pinned directly.
    let tok_name = |row: usize| AddressToken::Name { row };
    let tok_group = |l: &str, rows: &[usize]| AddressToken::Group {
        label: l.to_string(),
        rows: rows.to_vec(),
    };
    // This function looks at acceptance only via `admitted`, so the resolution result carries only the name (an unresolved row = the notation).
    let rcpt = |k: &str| ResolvedRecipient {
        display: k.to_string(),
        to: Resolution::NotFound,
    };

    // ① Name token: carries acceptance and drops failure.
    let addr = Addressing {
        recipients: vec![rcpt("bob"), rcpt("ghost")],
        tokens: vec![tok_name(0), tok_name(1)],
    };
    assert_eq!(build_to_attr(&addr, &[true, false]), "bob");

    // ② M4: a notation duplicate is written **only once** (the position that appeared first is kept).
    let addr = Addressing {
        recipients: vec![rcpt("bob"), rcpt("carol")],
        tokens: vec![tok_name(0), tok_name(0), tok_name(1)],
    };
    assert_eq!(
        build_to_attr(&addr, &[true, true]),
        "bob,carol",
        "writing the same value twice makes the receiving LLM misread the head count (M4)"
    );

    // ③ M6: the expansion of an `@` token is **all failures**.
    let addr = Addressing {
        recipients: vec![rcpt("carol"), rcpt("dup")],
        tokens: vec![tok_name(0), tok_group("@all", &[1])],
    };
    assert_eq!(
        build_to_attr(&addr, &[true, false]),
        "carol",
        "an @token whose expansion entirely failed contributed nothing to this send (M6)"
    );

    // ④ It stays if even one is accepted (A5 — including absorption).
    let addr = Addressing {
        recipients: vec![rcpt("bob"), rcpt("carol")],
        tokens: vec![tok_name(0), tok_name(1), tok_group("@all", &[0, 1])],
    };
    assert_eq!(
        build_to_attr(&addr, &[true, true]),
        "bob,carol,@all",
        "even if the expansion is entirely absorbed by an earlier explicit target, it is not a failure (A5)"
    );

    // ⑤ M4 (group axis): the same label is not written twice.
    let addr = Addressing {
        recipients: vec![rcpt("bob")],
        tokens: vec![tok_group("@all", &[0]), tok_group("@all", &[0])],
    };
    assert_eq!(build_to_attr(&addr, &[true]), "@all");

    // ⑥ Even when targeted by id, the registry name is written in the envelope (ADR-0309 decision 2 — the edge is names).
    let (_b, bob) = live("bob");
    let addr = Addressing {
        recipients: vec![
            ResolvedRecipient {
                display: bob.id.to_string(),
                to: Resolution::Live(bob),
            },
            rcpt("carol"),
        ],
        tokens: vec![tok_name(0), tok_name(1)],
    };
    assert_eq!(build_to_attr(&addr, &[true, true]), "bob,carol");
}

#[test]
fn a_duplicate_name_token_is_written_once_in_the_envelope() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);
    let out = send(&svc, "m1", from, "alice", &["bob", "bob", "carol"]).expect("ok");
    assert_eq!(out.len(), 2, "a duplicated notation does not create rows");
    assert!(
        port.injected_bodies()[0].contains(r#"to="bob,carol""#),
        "the envelope to without duplicates too: {:?}",
        port.injected_bodies()
    );
}

#[test]
fn two_exact_ids_of_same_named_twins_both_get_a_row() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (d1, dup1) = live_distinct("dup");
    let (d2, dup2) = live_distinct("dup");
    port.set_roster(vec![me, dup1, dup2]);

    // ① Two exact ids — the row key is the id so different entities do not contend for a row (ADR-0309 · TRD S29 §4 X2).
    let (id1, id2) = (d1.to_string(), d2.to_string());
    let out = send(&svc, "m1", from, "alice", &[&id1, &id2]).expect("ok");
    assert_eq!(
        rows(&out),
        vec![
            (id1.clone(), SendStatus::Delivered, None),
            (id2.clone(), SendStatus::Delivered, None),
        ],
        "each token its own row · both delivered: {out:?}"
    );
    assert_eq!(
        port.injected_targets(),
        vec![d1, d2],
        "one letter to each twin"
    );

    // ② A name + two exact ids (3 tokens) — the name row is ambiguous by the name resolution rule as is, and the id rows are each delivered.
    let (svc2, port2) = super::tests::svc();
    let (from2, me2) = live_sender("alice");
    let (e1, t1) = live_distinct("dup");
    let (e2, t2) = live_distinct("dup");
    port2.set_roster(vec![me2, t1, t2]);
    let out2 = send(
        &svc2,
        "m2",
        from2,
        "alice",
        &["dup", &e1.to_string(), &e2.to_string()],
    )
    .expect("ok");
    assert_eq!(
        rows(&out2),
        vec![
            (
                "dup".to_string(),
                SendStatus::Failed,
                Some(FailCode::RecipientAmbiguous)
            ),
            (e1.to_string(), SendStatus::Delivered, None),
            (e2.to_string(), SendStatus::Delivered, None),
        ],
        "{out2:?}"
    );
    assert_eq!(port2.injected_targets(), vec![e1, e2]);
}

#[test]
fn a_repeated_identical_id_token_yields_exactly_one_row() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (d1, dup1) = live_distinct("dup");
    let (d2, dup2) = live_distinct("dup");
    port.set_roster(vec![me, dup1, dup2]);
    let (id1, id2) = (d1.to_string(), d2.to_string());

    let out = send(&svc, "m1", from, "alice", &[&id1, &id2, &id2, &id1, &id2]).expect("ok");
    assert_eq!(
        rows(&out),
        vec![
            (id1.clone(), SendStatus::Delivered, None),
            (id2.clone(), SendStatus::Delivered, None),
        ],
        "repeated tokens fold and there is one row per twin: {out:?}"
    );
    // Ledger transitions are found by `(msg_id, receiving id)` — if two rows used one key, one would remain in pending.
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Delivered, DeliveryStatus::Delivered]
    );
    assert_eq!(
        port.injected_targets(),
        vec![d1, d2],
        "delivery is one letter per twin"
    );
}

/// ★A repeat of an unresolved token also folds into one row★ — with no id the row key is the notation (`same_row`), so a not-found or ambiguous token with one notation leaves one failure row and one ledger row.
#[test]
fn a_repeated_unresolved_token_yields_exactly_one_failed_row() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);
    let out = send(&svc, "m1", from, "alice", &["ghost", "ghost"]).expect("ok");
    assert_eq!(
        rows(&out),
        vec![(
            "ghost".to_string(),
            SendStatus::Failed,
            Some(FailCode::RecipientNotFound)
        )],
        "a repeated nonexistent name is one failure row: {out:?}"
    );
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Failed]);

    let (svc2, port2) = super::tests::svc();
    let (from2, me2) = live_sender("alice");
    let (_d1, dup1) = live_distinct("dup");
    let (_d2, dup2) = live_distinct("dup");
    port2.set_roster(vec![me2, dup1, dup2]);
    let out2 = send(&svc2, "m2", from2, "alice", &["dup", "dup"]).expect("ok");
    assert_eq!(
        rows(&out2),
        vec![(
            "dup".to_string(),
            SendStatus::Failed,
            Some(FailCode::RecipientAmbiguous)
        )],
        "a repeated ambiguous name is one failure row: {out2:?}"
    );
    assert_eq!(svc2.ledger_statuses("m2"), vec![DeliveryStatus::Failed]);
    assert!(port2.injected_targets().is_empty(), "injects to no one");
}

/// ★The id first, then the name (same order as the control entrance `resolve_in`)★ — a UUID-shaped name cannot hijack someone else's id target; an id shape not in the registry resolves as that name.
#[test]
fn a_uuid_shaped_token_is_read_as_an_id_first_and_as_a_name_otherwise() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (bob_id, bob) = live("bob");
    let (_i, mut impostor) = live_distinct("placeholder");
    impostor.name = bob_id.to_string();
    let free_uuid = PeerId::new_v4().to_string();
    let (named_id, mut named) = live_distinct("placeholder");
    named.name = free_uuid.clone();
    port.set_roster(vec![me, bob, impostor, named]);

    let bob_token = bob_id.to_string();
    let out = send(&svc, "m1", from, "alice", &[&bob_token, &free_uuid]).expect("ok");
    assert_eq!(
        rows(&out),
        vec![
            (bob_token.clone(), SendStatus::Delivered, None),
            (free_uuid.clone(), SendStatus::Delivered, None),
        ],
        "{out:?}"
    );
    assert_eq!(
        port.injected_targets(),
        vec![bob_id, named_id],
        "bob's id to bob (not to an impostor with the same name) · a UUID not in the registry to the owner of that name"
    );
}

#[test]
fn a_cap_saturated_request_fails_that_row_and_delivers_nothing_to_it() {
    let (svc, port) = svc();
    let (from, me) = live_sender("boss");
    let (_w, worker) = live("worker");
    port.set_roster(vec![me, worker]);
    fill_open_request_cap(&svc, from);
    let injected_before = port.injected_bodies().len();

    let out = svc
        .handle_send(
            "m-over",
            from,
            "boss",
            &["worker".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response (not a whole bounce — a row failure)");
    assert_eq!(
        rows(&out),
        vec![(
            "worker".to_string(),
            SendStatus::Failed,
            Some(FailCode::RequestCapacity)
        )]
    );
    assert_eq!(
        port.injected_bodies().len(),
        injected_before,
        "a recipient whose contract could not be opened **is not delivered to either** (no untracked request)"
    );
    assert_eq!(
        svc.ledger_statuses("m-over"),
        vec![DeliveryStatus::Failed],
        "only a terminal failed remains in the ledger, not delivered"
    );
    assert_eq!(svc.parked_len(tid("worker")), 0, "no parking either");
}

#[test]
fn the_to_attribute_keeps_a_token_whose_expansion_was_fully_absorbed_by_explicit_names() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    let (_c, carol) = live("carol");
    port.set_roster(vec![me, bob, carol]);

    let out = send(&svc, "m1", from, "alice", &["bob", "carol", "@all"]).expect("ok");
    assert_eq!(out.len(), 2, "rows absorbed to 2");
    assert!(
        port.injected_bodies()[0].contains(r#"to="bob,carol,@all""#),
        "an absorbed @all token must also remain in input notation order: {:?}",
        port.injected_bodies()
    );
}

#[test]
fn an_exact_id_token_and_an_ambiguous_name_in_the_same_to_list_get_separate_rows() {
    // ★A name row is not absorbed into an id row (ADR-0309, TRD S29 §4 X2)★ — an unresolved name points at no twin, so it is not the same row as an id-resolved one; reversed order gives the same outcome.
    for order in 0..2 {
        let (svc, port) = svc();
        let (from, me) = live_sender("alice");
        let (d1, dup1) = live_distinct("dup");
        let (_d2, dup2) = live_distinct("dup");
        port.set_roster(vec![me, dup1, dup2]);
        let id = d1.to_string();
        let list: Vec<&str> = if order == 0 {
            vec!["dup", id.as_str()]
        } else {
            vec![id.as_str(), "dup"]
        };
        let out = send(&svc, "m1", from, "alice", &list).expect("ok");
        let ambiguous = (
            "dup".to_string(),
            SendStatus::Failed,
            Some(FailCode::RecipientAmbiguous),
        );
        let delivered = (id.clone(), SendStatus::Delivered, None);
        let expected = if order == 0 {
            vec![ambiguous, delivered]
        } else {
            vec![delivered, ambiguous]
        };
        assert_eq!(rows(&out), expected, "order={order}");
        assert_eq!(port.injected_targets(), vec![d1], "order={order}");
    }
}

#[test]
fn can_admits_prediction_always_matches_what_park_actually_does() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (r_id, recv) = live("recv");
    port.set_roster(vec![me, recv]);
    gate.set_busy(r_id, 0);
    for i in 0..100 {
        assert_eq!(
            svc.can_admit_for_test(tid("recv")),
            true,
            "prediction #{i}: still room"
        );
        send(&svc, &format!("p{i}"), from, "alice", &["recv"]).expect("park");
    }
    assert!(
        !svc.can_admit_for_test(tid("recv")),
        "cap reached prediction"
    );
    assert_eq!(
        send(&svc, "over", from, "alice", &["recv"]).expect("row")[0].code,
        Some(FailCode::MailboxFull),
        "the actual park is bounced too — matches the prediction"
    );

    gate.clear();
    let (svc_h, from_h) = (svc.clone(), from);
    let seen: Arc<StdMutex<Vec<(bool, bool)>>> = Arc::new(StdMutex::new(Vec::new()));
    let seen_h = seen.clone();
    port.set_on_inject(Arc::new(move |idx| {
        if idx != 0 {
            return;
        }
        let predicted = svc_h.can_admit_for_test(tid("recv"));
        let actual = svc_h
            .handle_send(
                "during",
                from_h,
                "alice",
                &["recv".to_string()],
                "b",
                Entrance::Mcp,
                &SendMeta::default(),
            )
            .expect("row")[0]
            .code
            .is_none();
        seen_h.lock().unwrap().push((predicted, actual));
    }));
    svc.flush_for(r_id);
    let obs = seen.lock().unwrap().clone();
    assert_eq!(obs.len(), 1);
    assert_eq!(
        obs[0].0, obs[0].1,
        "prediction == actual in the in-flight window too (if the denominators diverge, it blows up here)"
    );
}

// ══════════════════════════════════════════════════════════════════════════════════════════
// S18.6 entrance 3 branches — asleep parking · immediate injection with no turn signal · delete cleanup (spec §7, ADR-0116/0117/0118)
// ══════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn a_dormant_recipient_is_parked_without_a_wake_and_flushed_on_restore() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);
    port.set_dormant(&["sleepy"]);

    let out = send(&svc, "m-dorm", from, "alice", &["sleepy"]).expect("not a bounce");
    assert_eq!(
        (out[0].status, out[0].code),
        (SendStatus::Pending, None),
        "asleep is acceptance (parking) — not a failure row: {out:?}"
    );
    assert!(
        out[0].hint.as_deref().unwrap_or("").contains("saved agent"),
        "the hint must say 'a saved agent, delivered on restore': {:?}",
        out[0].hint
    );
    assert_eq!(
        svc.ledger_statuses("m-dorm"),
        vec![DeliveryStatus::Pending],
        "the parking record remains in the ledger (no silent loss)"
    );
    assert_eq!(
        svc.parked_len(tid("sleepy")),
        1,
        "parked in that id's queue"
    );
    assert!(
        port.injected_bodies().is_empty(),
        "does not try to inject into an asleep counterpart (no wake triggered)"
    );

    let (late_id, late) = live("sleepy");
    port.set_roster(vec![late]);
    port.set_dormant(&[]);
    svc.flush_for(late_id);
    assert_eq!(
        port.injected_bodies(),
        vec![r#"<message from="alice">body</message>"#.to_string()],
        "delivered by flush on restore"
    );
    assert_eq!(
        svc.ledger_statuses("m-dorm"),
        vec![DeliveryStatus::Delivered]
    );
    assert_eq!(svc.parked_len(tid("sleepy")), 0);
}

#[test]
fn at_here_never_expands_to_a_dormant_name_but_direct_naming_parks_it() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![me, bob]);
    port.set_dormant(&["sleepy"]);

    let here = send(&svc, "m-here", from, "alice", &["@here"]).expect("not a bounce");
    assert_eq!(
        here.iter().map(|r| r.to.clone()).collect::<Vec<_>>(),
        vec!["bob".to_string()],
        "an asleep name must not be in the @here expansion: {here:?}"
    );
    assert_eq!(
        svc.parked_len(tid("sleepy")),
        0,
        "@here does not create asleep queues"
    );

    let mixed = send(&svc, "m-mix", from, "alice", &["sleepy", "@here"]).expect("not a bounce");
    assert_eq!(
        rows(&mixed),
        vec![
            ("sleepy".to_string(), SendStatus::Pending, None),
            ("bob".to_string(), SendStatus::Delivered, None),
        ],
        "the asleep row is pending, the live row delivered: {mixed:?}"
    );
}

#[test]
fn at_all_expands_to_the_whole_roster_including_dormant_names() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_b, bob) = live("bob");
    port.set_roster(vec![me, bob]);
    port.set_dormant(&["sleepy"]);

    let all = send(&svc, "m-all", from, "alice", &["@all"]).expect("not a bounce");
    assert_eq!(
        rows(&all),
        vec![
            ("bob".to_string(), SendStatus::Delivered, None),
            ("sleepy".to_string(), SendStatus::Pending, None),
        ],
        "live members delivered, asleep members parked (accepted): {all:?}"
    );
    assert_eq!(
        svc.parked_len(tid("sleepy")),
        1,
        "the asleep share accumulates in that id's queue"
    );

    let (late_id, late) = live("sleepy");
    port.set_roster(vec![late]);
    port.set_dormant(&[]);
    svc.flush_for(late_id);
    assert_eq!(
        svc.ledger_statuses("m-all"),
        vec![DeliveryStatus::Delivered, DeliveryStatus::Delivered],
        "the asleep share is delivered too when it appears"
    );
}

#[test]
fn neither_broadcast_vocabulary_ever_reaches_the_sender() {
    // ★The sender is removed by id only (ADR-0309, TRD S29 §4 X3)★ — a different agent merely sharing the sender's name (live twin, asleep same-name profile) receives the broadcast.
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (twin_id, twin) = live_distinct("alice");
    let (bob_id, bob) = live("bob");
    port.set_roster(vec![me, twin, bob]);
    let sleeper = PeerId::new_v4();
    port.set_dormant_agents(&[(sleeper, "alice"), (tid("sleepy"), "sleepy")]);

    let all = send(&svc, "m-all", from, "alice", &["@all"]).expect("not a bounce");
    assert_eq!(
        rows(&all),
        vec![
            ("alice".to_string(), SendStatus::Delivered, None),
            ("alice".to_string(), SendStatus::Pending, None),
            ("bob".to_string(), SendStatus::Delivered, None),
            ("sleepy".to_string(), SendStatus::Pending, None),
        ],
        "the live twin delivered · the asleep same-named one parked under that id · no sender row: {all:?}"
    );
    assert_eq!(
        svc.parked_len(sleeper),
        1,
        "the asleep same-named share in that id's queue"
    );

    let here = send(&svc, "m-here", from, "alice", &["@here"]).expect("not a bounce");
    assert_eq!(
        rows(&here),
        vec![
            ("alice".to_string(), SendStatus::Delivered, None),
            ("bob".to_string(), SendStatus::Delivered, None),
        ],
        "{here:?}"
    );

    assert_eq!(
        port.injected_targets(),
        vec![twin_id, bob_id, twin_id, bob_id],
        "nothing is written to the sender's stdin"
    );
    assert_eq!(
        svc.parked_len(from.peer_id),
        0,
        "no parking addressed to the sender id either"
    );
}

#[test]
fn a_dormant_request_opens_a_contract_whose_deadline_notice_still_fires() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);
    port.set_dormant(&["sleepy"]);

    let out = svc
        .handle_send(
            "m-req",
            from,
            "alice",
            &["sleepy".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("1m", 60),
        )
        .expect("not a bounce");
    assert_eq!(out[0].status, SendStatus::Pending);
    assert_eq!(
        svc.open_request_count(),
        1,
        "asleep parking opens a contract too"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("sleepy")),
        Some("awaiting_reply")
    );

    svc.sweep(Instant::now() + Duration::from_secs(61));
    assert!(
        svc.ledger_snapshot()
            .iter()
            .any(|(_, f, to, _)| f == NOTICE_SENDER_LABEL && to == "alice"),
        "an asleep contract must get a deadline notice too: {:?}",
        svc.ledger_snapshot()
    );
}

#[test]
fn two_dormant_profiles_sharing_a_name_block_the_park_as_ambiguous() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me]);
    let (t1, t2) = (PeerId::new_v4(), PeerId::new_v4());
    port.set_dormant_agents(&[(t1, "twin"), (t2, "twin")]);

    let out = send(&svc, "m1", from, "alice", &["twin"]).expect("row response");
    assert_eq!(
        (out[0].status, out[0].code),
        (SendStatus::Failed, Some(FailCode::RecipientAmbiguous)),
        "a same name in the asleep layer is a failure row, not parking: {out:?}"
    );
    assert_eq!(
        svc.parked_total_for_test(),
        0,
        "there must be no path that silently accepts"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Failed],
        "a failure row remains as a ledger terminal too"
    );

    // `@all` expands by id, not by name — it parks for each of the two profiles (ADR-0309 · TRD S29 §4 X1).
    let all = send(&svc, "m2", from, "alice", &["@all"]).expect("row response");
    assert_eq!(
        rows(&all),
        vec![
            ("twin".to_string(), SendStatus::Pending, None),
            ("twin".to_string(), SendStatus::Pending, None),
        ],
        "{all:?}"
    );
    assert_eq!((svc.parked_len(t1), svc.parked_len(t2)), (1, 1));
}

#[test]
fn a_live_agent_wins_over_a_dormant_namesake() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_d, dup) = live("dup");
    port.set_roster(vec![me, dup]);
    // An asleep same-name is a **different** agent from the live dup.
    let sleeper = PeerId::new_v4();
    port.set_dormant_agents(&[(sleeper, "dup")]);

    let out = send(&svc, "m1", from, "alice", &["dup"]).expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Delivered,
        "the live one wins: {out:?}"
    );
    assert_eq!(port.injected_bodies().len(), 1);
    assert_eq!(svc.parked_total_for_test(), 0);

    // That is only a rule of name targeting — `@all` expands by id so an asleep same-name also gets its share (ADR-0309 · TRD S29 §4 X1).
    let all = send(&svc, "m2", from, "alice", &["@all"]).expect("row response");
    assert_eq!(
        rows(&all),
        vec![
            ("dup".to_string(), SendStatus::Delivered, None),
            ("dup".to_string(), SendStatus::Pending, None),
        ],
        "{all:?}"
    );
    assert_eq!(svc.parked_len(sleeper), 1);
}

/// ★An asleep agent can also be called by its exact id (ADR-0309 decision 3, TRD S29 §4 B6)★ — the ledger keeps the registry name, not the notation (id).
#[test]
fn a_dormant_agent_addressed_by_its_exact_id_is_parked_and_delivered_on_wake() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me.clone()]);
    port.set_dormant(&["sleepy"]);
    let token = tid("sleepy").to_string();

    let out = send(&svc, "m1", from, "alice", &[&token]).expect("row response");
    assert_eq!(
        rows(&out),
        vec![(token.clone(), SendStatus::Pending, None)],
        "{out:?}"
    );
    assert_eq!(svc.parked_len(tid("sleepy")), 1);
    assert_eq!(
        svc.ledger_endpoint_keys("m1"),
        vec!["sleepy".to_string()],
        "the ledger's recipient = the registry name"
    );

    let (late_id, late) = live("sleepy");
    port.set_roster(vec![me, late]);
    port.set_dormant(&[]);
    svc.flush_for(late_id);
    assert_eq!(svc.ledger_statuses("m1"), vec![DeliveryStatus::Delivered]);
    assert_eq!(port.injected_targets(), vec![late_id]);
}

/// ★The id spelling is read like the control entrance (`resolve_in`) (TRD S29 §4 B7)★ — uppercase, braces, no hyphens, `urn:uuid:` are ids too; one agent written as name and as a differently-spelled id is one row.
#[test]
fn every_uuid_spelling_addresses_live_and_dormant_recipients() {
    let spellings = |id: PeerId| {
        vec![
            id.to_string().to_uppercase(),
            id.braced().to_string(),
            id.simple().to_string(),
            id.urn().to_string(),
        ]
    };
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (bob_id, bob) = live("bob");
    port.set_roster(vec![me, bob]);
    port.set_dormant(&["sleepy"]);
    let sleepy_id = tid("sleepy");

    for (i, (live_token, dormant_token)) in spellings(bob_id)
        .into_iter()
        .zip(spellings(sleepy_id))
        .enumerate()
    {
        let out = send(
            &svc,
            &format!("m{i}"),
            from,
            "alice",
            &[&live_token, &dormant_token, "bob"],
        )
        .expect("row response");
        assert_eq!(
            rows(&out),
            vec![
                (live_token.clone(), SendStatus::Delivered, None),
                (dormant_token.clone(), SendStatus::Pending, None),
            ],
            "{out:?}"
        );
    }
    assert_eq!(port.injected_targets(), vec![bob_id; 4]);
    assert_eq!(svc.parked_len(sleepy_id), 4);
}

#[test]
fn a_live_agent_without_a_turn_signal_is_injected_with_no_gate() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me.clone(), tui]);
    gate.set_busy(tui_id, 0); // This value must not be visible to the class with no turn signal.

    let out = svc
        .handle_send(
            "m1",
            from,
            "alice",
            &["tui".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response");
    assert_eq!(
        (out[0].status, out[0].code),
        (SendStatus::Delivered, None),
        "a delivery target even without a turn signal (turn facts do not gate it, and it is not starting): {out:?}"
    );
    assert_eq!(port.injected_bodies().len(), 1, "actually injected");
    assert_eq!(
        svc.parked_len(tid("tui")),
        0,
        "a kind that has no busy parking"
    );
    assert_eq!(
        svc.ledger_statuses("m1"),
        vec![DeliveryStatus::Delivered],
        "delivered = the actual inject time"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m1", tid("tui")),
        Some("awaiting_reply"),
        "delivered, so the contract opens normally too"
    );

    let second = send(&svc, "m2", from, "alice", &["tui"]).expect("row response");
    assert_eq!(second[0].status, SendStatus::Delivered);
    assert_eq!(port.injected_bodies().len(), 2, "both are injected");

    let all = send(&svc, "m3", from, "alice", &["@all"]).expect("row response");
    assert_eq!(
        all.iter().map(|r| r.to.clone()).collect::<Vec<_>>(),
        vec!["tui".to_string()],
        "@all also expands live sessions without a turn signal: {all:?}"
    );

    port.set_roster(vec![me]);
    let gone = send(&svc, "m4", from, "alice", &["tui"]).expect("row response");
    assert_eq!(
        gone[0].code,
        Some(FailCode::RecipientNotFound),
        "if it is in neither the roster nor the profiles, then it is the not-found code: {gone:?}"
    );
}

#[test]
fn the_ambiguous_hint_escalates_to_the_user_instead_of_teaching_exact_ids() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (_a, dup1) = live_distinct("dup");
    let (_b, dup2) = live_distinct("dup");
    port.set_roster(vec![me, dup1, dup2]);
    port.set_dormant_agents(&[(PeerId::new_v4(), "twin"), (PeerId::new_v4(), "twin")]);

    let live_row = send(&svc, "m1", from, "alice", &["dup"]).expect("row")[0]
        .hint
        .clone()
        .unwrap_or_default();
    let dormant_row = send(&svc, "m2", from, "alice", &["twin"]).expect("row")[0]
        .hint
        .clone()
        .unwrap_or_default();
    for (layer, hint) in [("live", &live_row), ("dormant", &dormant_row)] {
        assert!(
            hint.contains("not supported")
                && hint.contains("do NOT resend")
                && hint.contains("tell the user"),
            "the {layer} hint must speak of user escalation: {hint}"
        );
        assert!(
            !hint.contains("exact agent id") && !hint.contains("exact id"),
            "the {layer} hint still has exact-id resend guidance: {hint}"
        );
    }
}

#[test]
fn a_reply_to_a_dormant_requester_is_accepted_and_stays_replied_after_the_deletion() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss, worker.clone()]);

    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");

    port.set_roster(vec![worker.clone()]);
    port.set_dormant(&["boss"]);
    let worker_from = SenderIdentity {
        peer_id: w_id,
        epoch: 0,
        node: None,
    };
    let rep = svc
        .handle_send(
            "m-rep",
            worker_from,
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rep[0].status,
        SendStatus::Pending,
        "the reply to an asleep requester is parked: {rep:?}"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("replied"),
        "parking is acceptance too — once stuck in, the contract is complete (ADR-0116 decision 2)"
    );

    port.set_dormant(&[]);
    let cleanup = svc.handle_profile_deleted(boss_from.peer_id, "boss");
    assert_eq!(cleanup.failed_parked, 1, "the parked reply is terminated");
    assert_eq!(
        svc.ledger_statuses("m-rep"),
        vec![DeliveryStatus::Failed],
        "the delivery axis records the failure truthfully"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("replied"),
        "★not reverted★ — the contract stays replied (ADR-0116 decision 2 · no reverting terminals)"
    );
}

#[test]
fn deleting_a_profile_fails_its_parked_mail_and_the_contracts_it_was_waiting_on() {
    let (svc, port) = svc();
    let (gone_from, _gone_live) = live_sender("gone");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![worker.clone()]);
    port.set_dormant(&["gone"]);
    let worker_from = SenderIdentity {
        peer_id: w_id,
        epoch: 0,
        node: None,
    };

    svc.handle_send(
        "m-out",
        gone_from,
        "gone",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    svc.handle_send(
        "m-in",
        worker_from,
        "worker",
        &["gone".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("not a bounce");
    assert_eq!(svc.parked_len(tid("gone")), 1);

    port.set_dormant(&[]);
    let out = svc.handle_profile_deleted(gone_from.peer_id, "gone");
    assert!(!out.skipped_live);
    assert_eq!(out.failed_parked, 1, "parked items terminated");
    assert_eq!(
        out.failed_contracts, 1,
        "only the requester-side contract terminated"
    );
    assert_eq!(svc.parked_len(tid("gone")), 0, "disappears from the queue");

    assert_eq!(svc.ledger_statuses("m-in"), vec![DeliveryStatus::Failed]);
    let view = svc
        .message_state("m-in", Instant::now())
        .expect("queryable");
    assert_eq!(view.rows[0].code, Some("RECIPIENT_DELETED"));
    assert!(
        view.rows[0]
            .hint
            .as_deref()
            .unwrap_or("")
            .contains("do not resend automatically"),
        "the query hint must state the next action: {:?}",
        view.rows[0].hint
    );

    assert_eq!(
        svc.contract_outcome_for_test("m-out", tid("worker")),
        Some("reply_failed"),
        "contracts whose requester is that name are terminated as failed"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-in", tid("gone")),
        Some("awaiting_reply"),
        "contracts whose replier side was deleted are kept (the deadline notice path survives)"
    );
}

#[test]
fn deleting_a_profile_whose_session_is_still_live_cleans_nothing() {
    let (svc, port, gate) = svc_gated();
    let (from, me) = live_sender("alice");
    let (r_id, recv) = live("recv");
    port.set_roster(vec![me, recv]);
    gate.set_busy(r_id, 0);
    svc.handle_send(
        "m-req",
        from,
        "alice",
        &["recv".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("park");
    assert_eq!(svc.parked_len(tid("recv")), 1);

    port.set_roster(vec![
        live_sender("alice").1,
        LiveAgent {
            id: r_id,
            name: "recv-after-delete".to_string(),
            epoch: 0,
            turn_signal: true,
        },
    ]);
    port.set_live_ids(&[r_id]);
    let out = svc.handle_profile_deleted(r_id, "recv");
    assert!(
        out.skipped_live,
        "skipped if that profile's session is alive"
    );
    assert_eq!(out.failed_parked, 0);
    assert_eq!(svc.parked_len(tid("recv")), 1, "parked items preserved");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("recv")),
        Some("awaiting_reply"),
        "contract stays open"
    );

    gate.clear();
    svc.flush_for(r_id);
    assert_eq!(
        svc.ledger_statuses("m-req"),
        vec![DeliveryStatus::Delivered]
    );
}

#[test]
fn deleting_a_profile_whose_live_session_has_no_turn_signal_cleans_nothing() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    let (tui_id, tui) = live_no_turn_signal("tui");
    port.set_roster(vec![me, tui]);
    port.fail_at(&[0]);

    let out = svc
        .handle_send(
            "m-req",
            from,
            "alice",
            &["tui".to_string()],
            "do it",
            Entrance::Mcp,
            &req_meta("10m", 600),
        )
        .expect("row response");
    assert_eq!(
        out[0].status,
        SendStatus::Pending,
        "an inject failure is absorbed into parking (no silent loss): {out:?}"
    );
    assert_eq!(svc.parked_len(tid("tui")), 1);

    port.set_live_ids(&[tui_id]);
    let cleaned = svc.handle_profile_deleted(tui_id, "tui");
    assert!(
        cleaned.skipped_live,
        "a live session even without a turn signal — if the gate misses it, mail that would be delivered dies"
    );
    assert_eq!(svc.parked_len(tid("tui")), 1, "parked items preserved");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("tui")),
        Some("awaiting_reply"),
        "contract stays open"
    );
}

/// ★With a live same-name, the deleted profile's share is cleaned and the same-name's share left (ADR-0309 decision 6, TRD S29 B4)★ — cleanup sweeps by id, so equal names enter neither decision nor target selection;
///   reviving the name-axis gate would skip the cleanup wholesale and leave the deleted side's parked items and contracts until TTL.
#[test]
fn deleting_a_dormant_profile_cleans_its_share_even_with_a_live_namesake() {
    let (svc, port, gate) = svc_gated();
    let (alice_from, alice) = live_sender("alice");
    // The profile P to delete (name boss) — while awake it placed a request to alice and went asleep.
    let p = PeerId::new_v4();
    let (_, p_live) = live_with_id(p, "boss");
    port.set_roster(vec![alice.clone(), p_live]);
    svc.handle_send(
        "m-p-req",
        SenderIdentity {
            peer_id: p,
            epoch: 0,
            node: None,
        },
        "boss",
        &["alice".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    port.set_roster(vec![alice.clone()]);
    port.set_dormant_agents(&[(p, "boss")]);
    svc.handle_send(
        "m-to-p",
        alice_from,
        "alice",
        &["boss".to_string()],
        "to asleep P",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(
        svc.parked_len(p),
        1,
        "premise: parked addressed to asleep P"
    );

    // A different agent Q with the same name is up (the live layer beats the asleep layer) — Q also places a request, and parking
    //   piles up for the busy Q as well.
    let (q, q_live) = live_distinct("boss");
    port.set_roster(vec![alice.clone(), q_live]);
    svc.handle_send(
        "m-q-req",
        SenderIdentity {
            peer_id: q,
            epoch: 0,
            node: None,
        },
        "boss",
        &["alice".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    gate.set_busy(q, 0);
    svc.handle_send(
        "m-to-q",
        alice_from,
        "alice",
        &["boss".to_string()],
        "to live Q",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(q), 1, "premise: parked addressed to busy Q");

    // Delete P — the name passed in is the same as the live same-name's name.
    port.set_dormant_agents(&[]);
    port.set_live_ids(&[q]);
    let out = svc.handle_profile_deleted(p, "boss");

    assert!(
        !out.skipped_live,
        "a live same-named one does not block the cleanup: {out:?}"
    );
    assert_eq!(
        out.failed_parked, 1,
        "only items parked for P terminated: {out:?}"
    );
    assert_eq!(
        out.failed_contracts, 1,
        "only contracts whose requester is P terminated: {out:?}"
    );
    assert_eq!(svc.parked_len(p), 0);
    assert_eq!(svc.ledger_statuses("m-to-p"), vec![DeliveryStatus::Failed]);
    assert_eq!(
        svc.contract_outcome_for_test("m-p-req", tid("alice")),
        Some("reply_failed")
    );

    assert_eq!(
        svc.parked_len(q),
        1,
        "the live same-named one's parked items stay"
    );
    assert_eq!(
        svc.ledger_statuses("m-to-q"),
        vec![DeliveryStatus::Pending],
        "★no false reasons★ — mail of Q, which was not deleted, must not die as RECIPIENT_DELETED"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-q-req", tid("alice")),
        Some("awaiting_reply"),
        "open contracts whose requester is the live same-named one are kept (ADR-0118 decision 2)"
    );

    gate.clear();
    svc.flush_for(q);
    assert_eq!(
        svc.ledger_statuses("m-to-q"),
        vec![DeliveryStatus::Delivered]
    );
}

/// ★A profile renamed while asleep and then deleted: the share under the old name is swept by id, and a live agent that newly took the old name is untouched (ADR-0309 decision 6, TRD S29 B4)★. The name passed in is the
///   new name just before removal, so a name pick would miss X's old-name contract and kill Y's share.
#[test]
fn deleting_a_renamed_dormant_profile_cleans_by_id_and_spares_the_new_holder_of_its_old_name() {
    let (svc, port, gate) = svc_gated();
    let (carol_from, carol) = live_sender("carol");
    // X (name a) — while awake it placed a request to carol and went asleep, and then parking piles up for the asleep X.
    let x = PeerId::new_v4();
    let (_, x_live) = live_with_id(x, "a");
    port.set_roster(vec![carol.clone(), x_live]);
    svc.handle_send(
        "m-x-req",
        SenderIdentity {
            peer_id: x,
            epoch: 0,
            node: None,
        },
        "a",
        &["carol".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    port.set_roster(vec![carol.clone()]);
    port.set_dormant_agents(&[(x, "a")]);
    svc.handle_send(
        "m-to-x",
        carol_from,
        "carol",
        &["a".to_string()],
        "to asleep X",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(
        svc.parked_len(x),
        1,
        "premise: parked addressed to asleep X"
    );

    // X renames to b while asleep, and a different agent Y is up as a — Y also places a request and parking piles up for the busy Y.
    let (y, y_live) = live_distinct("a");
    port.set_dormant_agents(&[(x, "b")]);
    port.set_roster(vec![carol.clone(), y_live]);
    svc.handle_send(
        "m-y-req",
        SenderIdentity {
            peer_id: y,
            epoch: 0,
            node: None,
        },
        "a",
        &["carol".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");
    gate.set_busy(y, 0);
    svc.handle_send(
        "m-to-y",
        carol_from,
        "carol",
        &["a".to_string()],
        "to live Y",
        Entrance::Mcp,
        &SendMeta::default(),
    )
    .expect("park");
    assert_eq!(svc.parked_len(y), 1, "premise: parked addressed to busy Y");

    // Delete X — the name passed in is the pre-removal name b.
    port.set_dormant_agents(&[]);
    port.set_live_ids(&[y]);
    let out = svc.handle_profile_deleted(x, "b");

    assert!(!out.skipped_live, "{out:?}");
    assert_eq!(
        out.failed_parked, 1,
        "X's parked items accumulated under the old name: {out:?}"
    );
    assert_eq!(
        out.failed_contracts, 1,
        "X's contract opened under the old name: {out:?}"
    );
    assert_eq!(svc.parked_len(x), 0);
    let view = svc
        .message_state("m-to-x", Instant::now())
        .expect("queryable");
    assert_eq!(view.rows[0].code, Some("RECIPIENT_DELETED"));
    assert_eq!(
        view.rows[0].to, "a",
        "the row shows the name at send time (decision 4)"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-x-req", tid("carol")),
        Some("reply_failed")
    );

    assert_eq!(
        svc.parked_len(y),
        1,
        "the parked items of Y, the new owner of the old name, stay"
    );
    assert_eq!(svc.ledger_statuses("m-to-y"), vec![DeliveryStatus::Pending]);
    assert_eq!(
        svc.contract_outcome_for_test("m-y-req", tid("carol")),
        Some("awaiting_reply"),
        "open contracts whose requester is Y are kept"
    );

    gate.clear();
    svc.flush_for(y);
    assert_eq!(
        svc.ledger_statuses("m-to-y"),
        vec![DeliveryStatus::Delivered]
    );
}

#[test]
fn a_reply_accepted_as_a_park_closes_the_contract_in_the_same_critical_section() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss, worker.clone()]);
    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");

    port.set_roster(vec![worker]);
    port.set_dormant(&["boss"]);

    let in_lock = Arc::new(StdMutex::new(Vec::<Option<&'static str>>::new()));
    let seen = in_lock.clone();
    svc.set_accept_hook_for_test(Arc::new(move |ledger| {
        seen.lock()
            .unwrap()
            .push(ledger.contract_outcome_for_test("m-req", tid("worker")));
    }));

    let rep = svc
        .handle_send(
            "m-rep",
            SenderIdentity {
                peer_id: w_id,
                epoch: 0,
                node: None,
            },
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rep[0].status,
        SendStatus::Pending,
        "the reply was accepted by parking"
    );
    assert_eq!(
        *in_lock.lock().unwrap(),
        vec![Some("replied")],
        "★it must already be closed within the very lock that recorded the acceptance★ — if this is `awaiting_reply`, the close slipped into another lock, and if a deletion cleanup gets into that window it becomes 'accepted but reply failed' (review fix D2)"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("replied"),
        "accepted = complete — the contract closed in that critical section"
    );

    port.set_dormant(&[]);
    let cleaned = svc.handle_profile_deleted(boss_from.peer_id, "boss");
    assert_eq!(
        cleaned.failed_parked, 1,
        "the parked reply is truthfully terminated as failed"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("worker")),
        Some("replied"),
        "the contract axis is not reverted (ADR-0116 decision 2)"
    );
}

#[test]
fn a_reply_that_goes_out_in_its_own_call_closes_the_contract_in_the_enqueue_lock() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    let (w_id, worker) = live("worker");
    port.set_roster(vec![boss, worker]);
    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["worker".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("delivery");

    let in_lock = Arc::new(StdMutex::new(Vec::<Option<&'static str>>::new()));
    let seen = in_lock.clone();
    svc.set_accept_hook_for_test(Arc::new(move |ledger| {
        seen.lock()
            .unwrap()
            .push(ledger.contract_outcome_for_test("m-req", tid("worker")));
    }));

    let rep = svc
        .handle_send(
            "m-rep",
            SenderIdentity {
                peer_id: w_id,
                epoch: 0,
                node: None,
            },
            "worker",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rep[0].status,
        SendStatus::Delivered,
        "that call's drain sent it, so delivered (the path is queue-then-drain)"
    );
    assert_eq!(
        *in_lock.lock().unwrap(),
        vec![Some("replied")],
        "★it must already be closed within the queueing lock★ — if observed as `awaiting_reply`, the close slipped outside that lock (review fix D2 · ADR-0125 made the settlement point a single one)"
    );
}

/// ★A contract addressed to an asleep recipient holds that profile id from the moment it opens (ADR-0309 decision 1, TRD S29 B5)★ — so after a rename and wake under the new name "my duty to answer" remains and that reply closes it.
#[test]
fn a_dormant_contract_carries_the_profile_id_from_the_moment_it_opens() {
    let (svc, port) = svc();
    let (from, me) = live_sender("alice");
    port.set_roster(vec![me.clone()]);
    // An id not derived from the name — checks that the contract holds the entrance source's id as is.
    let sleepy_id = PeerId::new_v4();
    port.set_dormant_agents(&[(sleepy_id, "sleepy")]);
    svc.handle_send(
        "m-req",
        from,
        "alice",
        &["sleepy".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("park");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", sleepy_id),
        Some("awaiting_reply"),
        "the key of a contract addressed to an asleep recipient = that profile id"
    );

    let (_, renamed) = live_with_id(sleepy_id, "renamed");
    port.set_roster(vec![me, renamed]);
    port.set_dormant(&[]);
    let items = svc.open_items_for(sleepy_id, Instant::now());
    assert_eq!(
        items
            .iter()
            .map(|i| (i.direction.as_str(), i.id.as_str()))
            .collect::<Vec<_>>(),
        vec![("reply_owed_by_me", "m-req")],
        "the duty stays on that id even after a rename: {items:?}"
    );
    let rep = svc
        .handle_send(
            "m-rep",
            reply_from(sleepy_id),
            "renamed",
            &["alice".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(rep[0].status, SendStatus::Delivered, "{rep:?}");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", sleepy_id),
        Some("replied"),
        "a reply after the rename also closes that contract"
    );
}

#[test]
fn a_namesake_cannot_close_a_dormant_contract_it_never_received() {
    let (svc, port) = svc();
    let (boss_from, boss) = live_sender("boss");
    port.set_roster(vec![boss.clone()]);
    port.set_dormant(&["twin"]);
    svc.handle_send(
        "m-req",
        boss_from,
        "boss",
        &["twin".to_string()],
        "do it",
        Entrance::Mcp,
        &req_meta("10m", 600),
    )
    .expect("park");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("twin")),
        Some("awaiting_reply")
    );

    let (twin_a, a) = live_distinct("twin");
    let (_twin_b, b) = live_distinct("twin");
    port.set_roster(vec![boss.clone(), a, b]);
    port.set_dormant(&[]);
    let rep = svc
        .handle_send(
            "m-rep",
            SenderIdentity {
                peer_id: twin_a,
                epoch: 0,
                node: None,
            },
            "twin",
            &["boss".to_string()],
            "done",
            Entrance::Mcp,
            &reply_meta("m-req"),
        )
        .expect("row response");
    assert_eq!(
        rep[0].status,
        SendStatus::Delivered,
        "reply **delivery** is not blocked (only the contract side is a no-op — spec §3 item 7-②): {rep:?}"
    );
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("twin")),
        Some("awaiting_reply"),
        "a same-named one that never received it cannot close the contract (no name fallback matching — ADR-0309 decision 7)"
    );

    // ★Even if only one agent has that name, a different agent cannot close it (ADR-0309 decision 5)★ — reviving the name fallback would close it here.
    let (other, other_agent) = live_distinct("twin");
    port.set_roster(vec![boss.clone(), other_agent]);
    svc.handle_send(
        "m-rep-other",
        reply_from(other),
        "twin",
        &["boss".to_string()],
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("row response");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("twin")),
        Some("awaiting_reply"),
        "another agent with the same name is not the subject of the duty"
    );

    let (solo, solo_agent) = live("twin");
    port.set_roster(vec![boss, solo_agent]);
    svc.handle_send(
        "m-rep2",
        SenderIdentity {
            peer_id: solo,
            epoch: 0,
            node: None,
        },
        "twin",
        &["boss".to_string()],
        "done",
        Entrance::Mcp,
        &reply_meta("m-req"),
    )
    .expect("row response");
    assert_eq!(
        svc.contract_outcome_for_test("m-req", tid("twin")),
        Some("replied"),
        "closed when the very agent that was asleep (same id) wakes and answers"
    );
}

#[test]
fn every_fail_code_has_a_frozen_wire_string() {
    // ★Mutation probe D9-d★: swapping the strings of `FailCode::as_str` left every messaging test green (only 2 daemon tests caught it) — sealed directly in the kernel.
    for (code, wire) in [
        (FailCode::RecipientNotFound, "RECIPIENT_NOT_FOUND"),
        (FailCode::RecipientAmbiguous, "RECIPIENT_AMBIGUOUS"),
        (FailCode::MailboxFull, "MAILBOX_FULL"),
        (FailCode::RequestCapacity, "REQUEST_CAPACITY"),
        (FailCode::RecipientDeleted, "RECIPIENT_DELETED"),
        (FailCode::PeerOffline, "PEER_OFFLINE"),
        (FailCode::RemoteLimit, "REMOTE_LIMIT"),
        (FailCode::RemoteRefused, "REMOTE_REFUSED"),
        (FailCode::NameTooLong, "NAME_TOO_LONG"),
        (FailCode::BodyTooLarge, "BODY_TOO_LARGE"),
    ] {
        assert_eq!(code.as_str(), wire, "the wire string of {code:?} changed");
        // Lets the compiler catch a missing variant (when a new code comes, this match breaks).
        match code {
            FailCode::RecipientNotFound
            | FailCode::RecipientAmbiguous
            | FailCode::MailboxFull
            | FailCode::RequestCapacity
            | FailCode::RecipientDeleted
            | FailCode::PeerOffline
            | FailCode::RemoteLimit
            | FailCode::RemoteRefused
            | FailCode::NameTooLong
            | FailCode::BodyTooLarge => {}
        }
    }
    // `FailCode::ALL` (used to read a stored code back) must list every variant once.
    assert_eq!(FailCode::ALL.len(), 10);
    for c in FailCode::ALL {
        assert_eq!(FailCode::from_wire(c.as_str()), Some(c));
    }
}

// ── Remote mail (S37 U3a — ADR-0390 · ADR-0391 · ADR-0393) ──────────────────────────────

#[derive(Default)]
struct FakeRemote {
    sent: StdMutex<Vec<OutboundMail>>,
    overdue: StdMutex<Vec<(NodeRef, String)>>,
    local_ids: StdMutex<Vec<PeerId>>,
}

impl RemoteDeliveryPort for FakeRemote {
    fn enqueue(&self, mail: OutboundMail) {
        self.sent.lock().unwrap().push(mail);
    }
    fn send_reply_overdue(&self, node: NodeRef, request_id: &str) {
        self.overdue
            .lock()
            .unwrap()
            .push((node, request_id.to_string()));
    }
    fn is_local_agent_id(&self, id: PeerId) -> bool {
        self.local_ids.lock().unwrap().contains(&id)
    }
}

impl FakeRemote {
    fn sent(&self) -> Vec<OutboundMail> {
        self.sent.lock().unwrap().clone()
    }
}

const LIMITS: RemoteLimits = RemoteLimits {
    mails_per_minute: 600,
    max_body_bytes: 64 * 1024,
};

fn svc_remote_with(
    limits: RemoteLimits,
) -> (
    Arc<MessagingService>,
    Arc<FakeDeliveryPort>,
    Arc<FakeRemote>,
) {
    let port = Arc::new(FakeDeliveryPort::new());
    let remote = Arc::new(FakeRemote::default());
    let svc = Arc::new(
        MessagingService::new(port.clone(), Arc::new(FakeControlPlane))
            .with_remote(remote.clone(), limits),
    );
    (svc, port, remote)
}

fn svc_remote() -> (
    Arc<MessagingService>,
    Arc<FakeDeliveryPort>,
    Arc<FakeRemote>,
) {
    svc_remote_with(LIMITS)
}

fn node(b: u8) -> NodeRef {
    NodeRef::from_bytes([b; 32])
}

/// The id an agent `agent` on PC `pc` carries in that PC's directory copy.
fn rid(pc: &str, agent: &str) -> PeerId {
    tid(&format!("{pc}/{agent}"))
}

/// A listed PC; `dir = None` = its directory is unknown this run.
fn pc(b: u8, name: &str, link: PcLink, dir: Option<&[&str]>) -> RemotePc {
    RemotePc {
        node: node(b),
        name: name.to_string(),
        link,
        directory: dir.map(|agents| {
            agents
                .iter()
                .map(|a| DirectoryEntry {
                    id: rid(name, a),
                    name: a.to_string(),
                })
                .collect()
        }),
    }
}

fn send_as(
    svc: &MessagingService,
    from: SenderIdentity,
    sender: &str,
    id: &str,
    to: &[&str],
    meta: &SendMeta,
) -> Vec<RecipientResult> {
    let to: Vec<String> = to.iter().map(|s| s.to_string()).collect();
    svc.handle_send(id, from, sender, &to, "hi", Entrance::Mcp, meta)
        .expect("no bounce")
}

/// A live sender `alice` in the roster plus `extra` live agents; returns alice's identity.
fn with_alice(port: &FakeDeliveryPort, extra: Vec<LiveAgent>) -> SenderIdentity {
    let (alice, alice_agent) = live_sender("alice");
    let mut roster = vec![alice_agent];
    roster.extend(extra);
    port.set_roster(roster);
    alice
}

fn inbound(id: &str, from_name: &str, rows: &[(u32, &str)]) -> InboundMail {
    InboundMail {
        id: id.to_string(),
        from_agent_id: rid("away", from_name),
        from_name: from_name.to_string(),
        rows: rows
            .iter()
            .map(|(tag, to)| InboundRow {
                tag: *tag,
                to: to.to_string(),
            })
            .collect(),
        body: "hello from away".to_string(),
    }
}

fn refusal_code(r: Result<Vec<RemoteRowResult>, RemoteRefusal>) -> (FailCode, String) {
    let e = r.expect_err("the frame must be refused");
    (e.code, e.reason)
}

#[test]
fn name_at_pc_wins_over_a_local_agent_literally_named_that_token_and_does_not_consult_the_copy() {
    let (svc, port, remote) = svc_remote();
    let (_, literal) = live("bob@home");
    let alice = with_alice(&port, vec![literal]);
    // The copy of "Home" does not list bob — `name@pc` goes there anyway (the receiver answers authoritatively); the PC name matches ignoring case.
    port.set_pcs(vec![pc(1, "Home", PcLink::Connected, Some(&[]))]);

    let rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob@home"],
        &SendMeta::default(),
    );

    assert_eq!(rows[0].status, SendStatus::Pending);
    assert!(
        port.injected_bodies().is_empty(),
        "the local literal namesake must not get it"
    );
    let sent = remote.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].node, node(1));
    assert_eq!(
        sent[0].rows,
        vec![OutboundRow {
            tag: 0,
            to: "bob".to_string()
        }]
    );
    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::RemotePending]
    );
}

#[test]
fn a_local_name_or_id_wins_over_a_remote_agent_of_the_same_name() {
    let (svc, port, remote) = svc_remote();
    let (bob_id, bob) = live("bob");
    let alice = with_alice(&port, vec![bob]);
    // The copy lists a "bob" and even lists the local bob's id.
    let mut home = pc(1, "home", PcLink::Connected, Some(&["bob"]));
    home.directory.as_mut().unwrap().push(DirectoryEntry {
        id: bob_id,
        name: "bob".to_string(),
    });
    port.set_pcs(vec![home]);

    let by_name = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());
    let by_id = send_as(
        &svc,
        alice,
        "alice",
        "m-2",
        &[&bob_id.to_string()],
        &SendMeta::default(),
    );

    assert_eq!(by_name[0].status, SendStatus::Delivered);
    assert_eq!(by_id[0].status, SendStatus::Delivered);
    assert!(remote.sent().is_empty());
}

#[test]
fn a_remote_id_goes_to_the_copy_that_lists_it_and_two_copies_listing_it_are_ambiguous() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    let shared = PeerId::new_v4();
    let mut work = pc(2, "work", PcLink::Connected, Some(&["carol"]));
    let mut lab = pc(3, "lab", PcLink::Connected, Some(&[]));
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob"])),
        work.clone(),
        lab.clone(),
    ]);

    let one = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &[&rid("home", "bob").to_string()],
        &SendMeta::default(),
    );
    assert_eq!(one[0].status, SendStatus::Pending);
    assert_eq!(remote.sent()[0].node, node(1));
    assert_eq!(remote.sent()[0].rows[0].to, rid("home", "bob").to_string());

    for (copy, name) in [(&mut work, "dave"), (&mut lab, "eve")] {
        copy.directory.as_mut().unwrap().push(DirectoryEntry {
            id: shared,
            name: name.to_string(),
        });
    }
    port.set_pcs(vec![work, lab]);
    let two = send_as(
        &svc,
        alice,
        "alice",
        "m-2",
        &[&shared.to_string()],
        &SendMeta::default(),
    );
    assert_eq!(two[0].code, Some(FailCode::RecipientAmbiguous));
    assert!(two[0]
        .hint
        .as_deref()
        .unwrap()
        .contains("dave@work, eve@lab"));
    assert_eq!(remote.sent().len(), 1, "an ambiguous id sends nothing");
}

#[test]
fn a_bare_name_in_one_connected_copy_goes_to_that_pc() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob"])),
        pc(2, "work", PcLink::Connected, Some(&["carol"])),
    ]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());

    assert_eq!(rows[0].status, SendStatus::Pending);
    let sent = remote.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].node, node(1));
    assert_eq!(sent[0].rows[0].to, "bob");
    assert_eq!(sent[0].sender_name, "alice");
    assert_eq!(sent[0].from, alice);
}

#[test]
fn a_pc_without_a_live_link_fails_peer_offline_at_once_with_the_cause_and_sends_nothing() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Offline, Some(&["bob"])),
        pc(2, "work", PcLink::Refused, Some(&[])),
        pc(3, "lab", PcLink::VersionMismatch, None),
    ]);

    let rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "carol@work", "eve@lab"],
        &SendMeta::default(),
    );

    assert!(rows.iter().all(|r| r.code == Some(FailCode::PeerOffline)));
    assert!(rows[0]
        .hint
        .as_deref()
        .unwrap()
        .contains("'home' is offline"));
    assert!(rows[1]
        .hint
        .as_deref()
        .unwrap()
        .contains("does not list this PC's ID"));
    assert!(rows[2]
        .hint
        .as_deref()
        .unwrap()
        .contains("incompatible Engram version"));
    assert!(remote.sent().is_empty());
    assert_eq!(svc.ledger_statuses("m-1"), vec![DeliveryStatus::Failed; 3]);
}

#[test]
fn a_bare_name_on_two_pcs_is_ambiguous_with_sorted_candidates_even_when_one_is_disconnected() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "work", PcLink::Connected, Some(&["bob"])),
        pc(2, "home", PcLink::Offline, Some(&["bob"])),
    ]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());

    assert_eq!(rows[0].status, SendStatus::Failed);
    assert_eq!(rows[0].code, Some(FailCode::RecipientAmbiguous));
    assert!(rows[0]
        .hint
        .as_deref()
        .unwrap()
        .contains("(bob@home, bob@work)"));
    assert!(remote.sent().is_empty());
}

#[test]
fn a_pc_whose_directory_is_unknown_is_not_counted_so_the_bare_name_goes_to_the_known_pc() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob"])),
        pc(2, "work", PcLink::Connected, None),
    ]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());

    assert_eq!(rows[0].status, SendStatus::Pending);
    assert_eq!(remote.sent()[0].node, node(1));
}

#[test]
fn not_found_anywhere_names_the_pcs_whose_directory_is_unknown() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob"])),
        pc(2, "work", PcLink::Offline, None),
    ]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["zed"], &SendMeta::default());

    assert_eq!(rows[0].code, Some(FailCode::RecipientNotFound));
    let hint = rows[0].hint.as_deref().unwrap();
    assert!(
        hint.contains("not known yet") && hint.contains("work"),
        "{hint}"
    );
    assert!(!hint.contains("home"), "a known PC was searched: {hint}");
    assert!(remote.sent().is_empty());
}

#[test]
fn group_addresses_never_expand_to_remote_agents() {
    let (svc, port, remote) = svc_remote();
    let (_, carol) = live("carol");
    let alice = with_alice(&port, vec![carol]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["@all"], &SendMeta::default());

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].to, "carol");
    assert!(remote.sent().is_empty());
}

#[test]
fn rows_naming_one_pc_and_token_fold_into_one_and_one_mail_goes_per_pc() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob", "dan"])),
        pc(2, "work", PcLink::Connected, Some(&["carol"])),
    ]);

    let rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "carol", "bob@home", "dan"],
        &SendMeta::default(),
    );

    assert_eq!(rows.len(), 3, "bob and bob@home are one row");
    let sent = remote.sent();
    assert_eq!(sent.len(), 2);
    let home = sent.iter().find(|m| m.node == node(1)).unwrap();
    assert_eq!(
        home.rows,
        vec![
            OutboundRow {
                tag: 0,
                to: "bob".to_string()
            },
            OutboundRow {
                tag: 2,
                to: "dan".to_string()
            },
        ]
    );
    let work = sent.iter().find(|m| m.node == node(2)).unwrap();
    assert_eq!(work.rows[0].tag, 1);
}

/// ADR-0390: the receiver refuses a mail of more than 64 rows whole, so the rows past the first 64 to one PC fail here with their own
///   wording (split the send), and the first 64 still go.
#[test]
fn rows_past_sixty_four_to_one_pc_fail_remote_limit_and_the_rest_go() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&[])),
        pc(2, "work", PcLink::Connected, Some(&[])),
    ]);
    let mut names: Vec<String> = (0..=MAX_REMOTE_ROWS)
        .map(|n| format!("a{n}@home"))
        .collect();
    names.push("w@work".to_string());
    let to: Vec<&str> = names.iter().map(String::as_str).collect();

    let rows = send_as(&svc, alice, "alice", "m-1", &to, &SendMeta::default());

    let sent = remote.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].rows.len(), MAX_REMOTE_ROWS);
    assert_eq!(
        sent[1].rows.len(),
        1,
        "another PC is not counted against it"
    );
    let over = &rows[MAX_REMOTE_ROWS];
    assert_eq!(over.status, SendStatus::Failed);
    assert_eq!(over.code, Some(FailCode::RemoteLimit));
    assert!(
        over.hint
            .as_deref()
            .is_some_and(|h| h.contains("separate send")),
        "{over:?}"
    );
    assert!(rows[..MAX_REMOTE_ROWS]
        .iter()
        .all(|r| r.status == SendStatus::Pending));
}

#[test]
fn a_sender_whose_name_breaks_the_remote_name_rule_fails_name_too_long_and_sends_nothing() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let long = "a".repeat(REMOTE_NAME_MAX_BYTES + 1);

    let rows = send_as(&svc, alice, &long, "m-1", &["bob"], &SendMeta::default());
    let ctrl = send_as(
        &svc,
        alice,
        "al\u{7}ice",
        "m-2",
        &["bob"],
        &SendMeta::default(),
    );

    assert_eq!(rows[0].code, Some(FailCode::NameTooLong));
    assert_eq!(ctrl[0].code, Some(FailCode::NameTooLong));
    assert!(remote.sent().is_empty());
    assert!(remote_name_ok(&"a".repeat(REMOTE_NAME_MAX_BYTES)));
}

#[test]
fn verdicts_move_remote_pending_rows_only_by_tag_and_node() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan", "eve", "fay"]),
    )]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "dan", "eve", "fay"],
        &SendMeta::default(),
    );
    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::RemotePending; 4]
    );
    // The local sweep never moves a remote row (swept inside the verdict horizon, so the rows can still take their verdict).
    svc.sweep(Instant::now() + Duration::from_secs(5 * 60));
    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::RemotePending; 4]
    );

    // Another node's verdict for the same tag is ignored.
    svc.handle_remote_verdict(
        "m-1",
        node(9),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::UnknownRecipient,
        }],
    );
    assert_eq!(svc.ledger_statuses("m-1")[0], DeliveryStatus::RemotePending);

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[
            RemoteRowVerdict {
                tag: 0,
                outcome: RemoteOutcome::Delivered {
                    recipient_id: rid("home", "bob"),
                },
            },
            RemoteRowVerdict {
                tag: 1,
                outcome: RemoteOutcome::Held {
                    recipient_id: rid("home", "dan"),
                },
            },
            RemoteRowVerdict {
                tag: 2,
                outcome: RemoteOutcome::Refused {
                    code: Some("NOT_A_CODE".to_string()),
                    reason: None,
                },
            },
            RemoteRowVerdict {
                tag: 3,
                outcome: RemoteOutcome::Unconfirmed,
            },
        ],
    );
    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![
            DeliveryStatus::Delivered,
            DeliveryStatus::RemoteHeld,
            DeliveryStatus::Failed,
            DeliveryStatus::RemotePending,
        ]
    );
    let view = svc.message_state("m-1", Instant::now()).unwrap();
    assert_eq!(
        view.rows[2].code,
        Some("REMOTE_REFUSED"),
        "an unknown verdict code maps to REMOTE_REFUSED"
    );
    assert_eq!(view.rows[1].status, "pending");
    assert_eq!(view.rows[3].status, "pending");

    // A second verdict for a settled row changes nothing.
    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::UnknownRecipient,
        }],
    );
    assert_eq!(svc.ledger_statuses("m-1")[0], DeliveryStatus::Delivered);
    assert!(remote.sent().len() == 1);
}

#[test]
fn a_verdict_is_matched_by_tag_after_the_pc_is_renamed_mid_request() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob@home"],
        &SendMeta::default(),
    );
    port.set_pcs(vec![pc(1, "attic", PcLink::Connected, Some(&["bob"]))]);

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );

    assert_eq!(svc.ledger_statuses("m-1"), vec![DeliveryStatus::Delivered]);
}

#[test]
fn a_verdict_before_the_seal_is_in_the_answer_and_gives_no_notice() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan", "eve"]),
    )]);
    let mut rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "dan", "eve"],
        &SendMeta::default(),
    );
    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[
            RemoteRowVerdict {
                tag: 0,
                outcome: RemoteOutcome::Held {
                    recipient_id: rid("home", "bob"),
                },
            },
            RemoteRowVerdict {
                tag: 1,
                outcome: RemoteOutcome::Refused {
                    code: Some("REMOTE_LIMIT".to_string()),
                    reason: Some("too\nmany".to_string()),
                },
            },
            RemoteRowVerdict {
                tag: 2,
                outcome: RemoteOutcome::NotSent(FailCode::PeerOffline),
            },
        ],
    );

    // Every row settled: returns without waiting even with a far deadline.
    svc.await_remote_answer("m-1", &mut rows, Instant::now() + Duration::from_secs(3600));

    assert_eq!(rows[0].status, SendStatus::Pending);
    assert!(rows[0]
        .hint
        .as_deref()
        .unwrap()
        .contains("Held on PC 'home'"));
    assert_eq!(rows[1].code, Some(FailCode::RemoteLimit));
    let hint = rows[1].hint.as_deref().unwrap();
    assert!(
        hint.contains("PC 'home' says: \"too\\nmany\""),
        "reason labelled with the PC, control characters escaped: {hint}"
    );
    assert_eq!(rows[2].code, Some(FailCode::PeerOffline));
    assert!(
        port.injected_bodies().is_empty(),
        "no notice for rows already in the answer"
    );
    assert_eq!(svc.parked_len(alice.peer_id), 0);
}

#[test]
fn a_row_without_a_verdict_at_the_deadline_is_unconfirmed_and_a_later_verdict_comes_as_exactly_one_notice(
) {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan"]),
    )]);
    let mut rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "dan"],
        &SendMeta::default(),
    );

    // The deadline has passed: seal at once.
    svc.await_remote_answer("m-1", &mut rows, Instant::now());
    for r in &rows {
        assert_eq!(r.status, SendStatus::Pending, "unconfirmed is never failed");
        assert!(r
            .hint
            .as_deref()
            .unwrap()
            .contains("may or may not have arrived"));
    }

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[
            RemoteRowVerdict {
                tag: 0,
                outcome: RemoteOutcome::Refused {
                    code: Some("MAILBOX_FULL".to_string()),
                    reason: Some("secret peer words".to_string()),
                },
            },
            RemoteRowVerdict {
                tag: 1,
                outcome: RemoteOutcome::Unconfirmed,
            },
        ],
    );

    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::Failed, DeliveryStatus::RemotePending]
    );
    let notices = port.injected_bodies();
    assert_eq!(
        notices.len(),
        1,
        "one notice for the late verdict: {notices:?}"
    );
    assert!(notices[0].contains("[engram] mail m-1"));
    assert!(notices[0].contains("bob — failed (MAILBOX_FULL)"));
    assert!(notices[0].contains("dan — outcome unknown"));
    assert!(
        !notices[0].contains("secret peer words"),
        "a peer's reason never enters a notice"
    );

    // A repeated verdict produces no second notice.
    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );
    assert_eq!(port.injected_bodies().len(), 1);
}

#[test]
fn the_answer_waits_for_a_verdict_that_arrives_after_the_wait_started() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let mut rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());
    // The hook fires inside the wait (lock held) — the verdict thread starts only then, so it can only be seen through the wake-up.
    let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
    let started_tx = StdMutex::new(started_tx);
    assert!(svc
        .wait_hook
        .set(Box::new(move || {
            let _ = started_tx.lock().unwrap().send(());
        }))
        .is_ok());

    let svc2 = svc.clone();
    let verdict = std::thread::spawn(move || {
        started_rx.recv().unwrap();
        svc2.handle_remote_verdict(
            "m-1",
            node(1),
            &[RemoteRowVerdict {
                tag: 0,
                outcome: RemoteOutcome::Delivered {
                    recipient_id: rid("home", "bob"),
                },
            }],
        );
    });
    let started = Instant::now();
    svc.await_remote_answer("m-1", &mut rows, started + Duration::from_secs(30));
    let waited = started.elapsed();
    verdict.join().unwrap();

    assert_eq!(rows[0].status, SendStatus::Delivered);
    assert!(
        waited < Duration::from_secs(10),
        "woken by the verdict, not by the deadline: {waited:?}"
    );
    assert!(port.injected_bodies().is_empty());
}

#[test]
fn a_send_without_remote_rows_is_left_alone_by_the_answer_wait() {
    let (svc, port, _remote) = svc_remote();
    let (_, bob) = live("bob");
    let alice = with_alice(&port, vec![bob]);
    let mut rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());
    let before = rows.clone();

    svc.await_remote_answer("m-1", &mut rows, Instant::now() + Duration::from_secs(600));

    assert_eq!(rows, before);
}

#[test]
fn remote_rows_without_remote_wiring_fail_peer_offline() {
    let (svc, port) = svc();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);

    let rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());

    assert_eq!(rows[0].code, Some(FailCode::PeerOffline));
}

#[test]
fn remote_codes_map_onto_the_closed_set() {
    for (wire, code) in [
        (Some("REMOTE_LIMIT"), FailCode::RemoteLimit),
        (Some("RECIPIENT_AMBIGUOUS"), FailCode::RecipientAmbiguous),
        (Some("MAILBOX_FULL"), FailCode::MailboxFull),
        (Some("REQUEST_CAPACITY"), FailCode::RequestCapacity),
        (Some("REMOTE_REFUSED"), FailCode::RemoteRefused),
        (Some("RECIPIENT_DELETED"), FailCode::RemoteRefused),
        (Some("PEER_OFFLINE"), FailCode::RemoteRefused),
        (Some("whatever"), FailCode::RemoteRefused),
        (None, FailCode::RemoteRefused),
    ] {
        assert_eq!(FailCode::from_remote_code(wire), code, "{wire:?}");
    }
}

#[test]
fn the_peer_reason_is_capped_on_a_character_boundary() {
    let long = "é".repeat(REMOTE_REASON_MAX_BYTES);
    let clipped = clip_reason(&long);
    assert!(clipped.len() <= REMOTE_REASON_MAX_BYTES);
    assert_eq!(clipped.len(), REMOTE_REASON_MAX_BYTES);
    assert_eq!(clip_reason("a\u{1b}b"), "a\\u{1b}b");
}

// ── Remote entrance (receiving side) ──

#[test]
fn the_remote_entrance_answers_every_tag_and_folds_an_id_and_a_name_of_one_agent() {
    let (svc, port, _remote) = svc_remote();
    let (bob_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    port.set_dormant(&["sleepy"]);
    let mail = inbound(
        "r-1",
        "alice",
        &[
            (7, "bob"),
            (3, &bob_id.to_string()),
            (5, "sleepy"),
            (9, "nobody"),
        ],
    );

    let rows = svc
        .handle_remote_mail(node(4), "away", &mail, &SendMeta::default(), Instant::now())
        .expect("accepted");

    assert_eq!(
        rows,
        vec![
            RemoteRowResult {
                tag: 7,
                outcome: InboundOutcome::Delivered {
                    recipient_id: bob_id
                }
            },
            RemoteRowResult {
                tag: 3,
                outcome: InboundOutcome::Delivered {
                    recipient_id: bob_id
                }
            },
            RemoteRowResult {
                tag: 5,
                outcome: InboundOutcome::Held {
                    recipient_id: tid("sleepy")
                }
            },
            RemoteRowResult {
                tag: 9,
                outcome: InboundOutcome::UnknownRecipient
            },
        ]
    );
    let bodies = port.injected_bodies();
    assert_eq!(bodies.len(), 1, "two rows naming one agent deliver once");
    assert!(
        bodies[0].contains("alice@away"),
        "the sender shows as name@pc: {}",
        bodies[0]
    );
}

#[test]
fn the_remote_entrance_resolves_locally_only_and_never_forwards() {
    let (svc, port, remote) = svc_remote();
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let mail = inbound(
        "r-1",
        "alice",
        &[
            (0, "bob"),
            (1, "bob@home"),
            (2, &rid("home", "bob").to_string()),
        ],
    );

    let rows = svc
        .handle_remote_mail(node(4), "away", &mail, &SendMeta::default(), Instant::now())
        .expect("accepted");

    assert!(rows
        .iter()
        .all(|r| r.outcome == InboundOutcome::UnknownRecipient));
    assert!(remote.sent().is_empty());
}

#[test]
fn the_remote_entrance_refuses_an_invalid_frame_whole() {
    let (svc, port, remote) = svc_remote();
    let (bob_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    let now = Instant::now();
    let ok_meta = SendMeta::default();
    let check = |mail: InboundMail, meta: &SendMeta, needle: &str| {
        let (code, reason) =
            refusal_code(svc.handle_remote_mail(node(4), "away", &mail, meta, now));
        assert_eq!(code, FailCode::RemoteRefused, "{needle}");
        assert!(reason.contains(needle), "{reason} should mention {needle}");
    };

    check(inbound("r-1", "alice", &[]), &ok_meta, "no recipients");
    let many: Vec<(u32, &str)> = (0..=MAX_REMOTE_ROWS as u32).map(|t| (t, "bob")).collect();
    check(inbound("r-2", "alice", &many), &ok_meta, "more than 64");
    check(
        inbound("r-3", "alice", &[(1, "bob"), (1, "bob")]),
        &ok_meta,
        "duplicate row tag",
    );
    check(
        inbound("r-4", "alice", &[(1, " @all")]),
        &ok_meta,
        "group addresses",
    );
    check(
        inbound("r-5", "alice", &[(1, "@here")]),
        &ok_meta,
        "group addresses",
    );
    check(
        inbound("r-6", "alice", &[(1, "  ")]),
        &ok_meta,
        "empty recipient",
    );
    check(
        inbound("r-7", "alice", &[(1, "bob"), (2, &bob_id.to_string())]),
        &reply_meta("m-x"),
        "exactly one recipient",
    );
    check(inbound("r-8", "", &[(1, "bob")]), &ok_meta, "sender name");
    check(
        inbound("r-9", &"a".repeat(REMOTE_NAME_MAX_BYTES + 1), &[(1, "bob")]),
        &ok_meta,
        "sender name",
    );
    check(
        inbound("r-10", "al\nice", &[(1, "bob")]),
        &ok_meta,
        "sender name",
    );
    let mut nil = inbound("r-11", "alice", &[(1, "bob")]);
    nil.from_agent_id = PeerId::nil();
    check(nil, &ok_meta, "nil sender id");

    // R8: a sender id that is also an agent of this PC.
    let copied = inbound("r-12", "alice", &[(1, "bob")]);
    remote.local_ids.lock().unwrap().push(copied.from_agent_id);
    check(copied, &ok_meta, "copied data folder");

    assert!(
        port.injected_bodies().is_empty(),
        "a refused frame delivers nothing"
    );
    assert!(
        svc.ledger_snapshot().is_empty(),
        "a refused frame records nothing"
    );
}

#[test]
fn a_colliding_mail_id_is_refused_by_the_remote_entrance() {
    let (svc, port, _remote) = svc_remote();
    let (_, bob) = live("bob");
    let alice = with_alice(&port, vec![bob]);
    send_as(
        &svc,
        alice,
        "alice",
        "same-id",
        &["bob"],
        &SendMeta::default(),
    );

    let (code, _) = refusal_code(svc.handle_remote_mail(
        node(4),
        "away",
        &inbound("same-id", "carl", &[(0, "bob")]),
        &SendMeta::default(),
        Instant::now(),
    ));

    assert_eq!(code, FailCode::RemoteRefused);
}

#[test]
fn the_per_pc_backstop_refuses_over_the_limit_and_the_body_cap_with_remote_limit() {
    let (svc, port, _remote) = svc_remote_with(RemoteLimits {
        mails_per_minute: 3,
        max_body_bytes: 10,
    });
    let (_, bob) = live("bob");
    port.set_roster(vec![bob]);
    let t0 = Instant::now();
    let mail = |i: usize, from: &str| {
        let mut m = inbound(&format!("r-{i}"), from, &[(0, "bob")]);
        m.body = "short".to_string();
        m
    };
    // Different senders on the same PC share the PC's budget — no per-agent or per-pair limit below it.
    for (i, from) in ["alice", "carl", "dora"].iter().enumerate() {
        assert!(svc
            .handle_remote_mail(node(4), "away", &mail(i, from), &SendMeta::default(), t0)
            .is_ok());
    }
    let (code, reason) = refusal_code(svc.handle_remote_mail(
        node(4),
        "away",
        &mail(3, "alice"),
        &SendMeta::default(),
        t0 + Duration::from_secs(59),
    ));
    assert_eq!(code, FailCode::RemoteLimit);
    assert!(reason.contains("3 mails per minute"));
    // Another PC has its own budget; the window slides.
    assert!(svc
        .handle_remote_mail(node(5), "lab", &mail(4, "alice"), &SendMeta::default(), t0)
        .is_ok());
    assert!(svc
        .handle_remote_mail(
            node(4),
            "away",
            &mail(5, "alice"),
            &SendMeta::default(),
            t0 + Duration::from_secs(60)
        )
        .is_ok());

    let mut big = mail(6, "alice");
    big.body = "x".repeat(11);
    let (code, _) =
        refusal_code(svc.handle_remote_mail(node(6), "far", &big, &SendMeta::default(), t0));
    assert_eq!(code, FailCode::RemoteLimit);
}

#[test]
fn a_request_from_another_pc_keeps_the_requester_node_and_reports_overdue_to_it() {
    let (svc, port, remote) = svc_remote();
    let (bob_id, bob) = live("bob");
    port.set_roster(vec![bob]);
    let mail = inbound("r-1", "alice", &[(0, "bob")]);

    svc.handle_remote_mail(node(4), "away", &mail, &req_meta("5m", 300), Instant::now())
        .expect("accepted");
    assert_eq!(
        svc.contract_outcome_for_test("r-1", bob_id),
        Some("awaiting_reply")
    );
    svc.sweep(Instant::now() + Duration::from_secs(301));

    assert_eq!(
        *remote.overdue.lock().unwrap(),
        vec![(node(4), "r-1".to_string())]
    );
    // No local notice: the requester is not on this PC (only bob's request was injected).
    assert_eq!(port.injected_bodies().len(), 1);
}

/// B's side of a reply to a request from PC A: the contract closes at verdict time by ADR-0116 decision 2's rule, and no overdue report goes out
///   while the reply's verdict is in flight.
fn reply_to_remote_requester(
    outcome: RemoteOutcome,
) -> (Arc<MessagingService>, Arc<FakeRemote>, PeerId) {
    let (svc, port, remote) = svc_remote();
    let (bob, bob_agent) = live_sender("bob");
    port.set_roster(vec![bob_agent]);
    port.set_pcs(vec![pc(4, "away", PcLink::Connected, Some(&["alice"]))]);
    svc.handle_remote_mail(
        node(4),
        "away",
        &inbound("r-1", "alice", &[(0, "bob")]),
        &req_meta("1m", 60),
        Instant::now(),
    )
    .expect("accepted");

    let rows = send_as(
        &svc,
        bob,
        "bob",
        "m-reply",
        &["alice@away"],
        &reply_meta("r-1"),
    );
    assert_eq!(rows[0].status, SendStatus::Pending);
    assert_eq!(remote.sent()[0].meta.reply_to.as_deref(), Some("r-1"));
    assert_eq!(
        svc.contract_outcome_for_test("r-1", bob.peer_id),
        Some("awaiting_reply")
    );

    // Past the deadline while the reply's verdict is in flight: no overdue report.
    svc.sweep(Instant::now() + Duration::from_secs(61));
    assert!(remote.overdue.lock().unwrap().is_empty());

    svc.handle_remote_verdict("m-reply", node(4), &[RemoteRowVerdict { tag: 0, outcome }]);
    (svc, remote, bob.peer_id)
}

#[test]
fn a_reply_to_a_remote_requester_closes_as_replied_when_delivered_or_held() {
    let (svc, _, bob) = reply_to_remote_requester(RemoteOutcome::Delivered {
        recipient_id: rid("away", "alice"),
    });
    assert_eq!(svc.contract_outcome_for_test("r-1", bob), Some("replied"));
    let (svc, _, bob) = reply_to_remote_requester(RemoteOutcome::Held {
        recipient_id: rid("away", "alice"),
    });
    assert_eq!(svc.contract_outcome_for_test("r-1", bob), Some("replied"));
}

#[test]
fn a_reply_to_a_remote_requester_closes_as_reply_failed_on_unknown_recipient() {
    let (svc, _, bob) = reply_to_remote_requester(RemoteOutcome::UnknownRecipient);
    assert_eq!(
        svc.contract_outcome_for_test("r-1", bob),
        Some("reply_failed")
    );
}

#[test]
fn a_reply_to_a_remote_requester_stays_open_on_any_other_outcome_and_the_overdue_report_resumes() {
    let (svc, remote, bob) = reply_to_remote_requester(RemoteOutcome::Refused {
        code: Some("MAILBOX_FULL".to_string()),
        reason: None,
    });
    assert_eq!(
        svc.contract_outcome_for_test("r-1", bob),
        Some("awaiting_reply")
    );
    svc.sweep(Instant::now() + Duration::from_secs(62));
    assert_eq!(
        *remote.overdue.lock().unwrap(),
        vec![(node(4), "r-1".to_string())]
    );
}

#[test]
fn reply_overdue_is_rendered_by_the_requester_naming_the_pc_once_and_only_for_its_own_request_to_that_node(
) {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![
        pc(1, "home", PcLink::Connected, Some(&["bob"])),
        pc(2, "work", PcLink::Connected, Some(&["carol"])),
    ]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &["bob"],
        &req_meta("10m", 600),
    );
    send_as(
        &svc,
        alice,
        "alice",
        "m-plain",
        &["bob"],
        &SendMeta::default(),
    );
    svc.handle_remote_verdict(
        "m-req",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );

    let late = Instant::now() + Duration::from_secs(601);
    assert!(
        !svc.handle_reply_overdue(node(2), "m-req", late),
        "another node's report"
    );
    assert!(
        !svc.handle_reply_overdue(node(1), "m-plain", late),
        "not a request"
    );
    assert!(!svc.handle_reply_overdue(node(1), "m-unknown", late));
    assert!(svc.handle_reply_overdue(node(1), "m-req", late));
    assert!(
        !svc.handle_reply_overdue(node(1), "m-req", late),
        "only once"
    );

    let notices = port.injected_bodies();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("request m-req deadline (10m) exceeded — no reply from bob@home"),
        "{}",
        notices[0]
    );
}

#[test]
fn park_payload_roundtrip_keeps_the_remote_sender_node_and_entrance() {
    let from = SenderIdentity {
        peer_id: PeerId::new_v4(),
        epoch: 0,
        node: Some(node(0xab)),
    };
    let p = ParkPayload {
        sender_name: "alice@away".to_string(),
        from,
        entrance: Entrance::Remote,
        body: "b\nody".to_string(),
        meta: SendMeta::default(),
    };
    let back = ParkPayload::decode(&p.encode());
    assert_eq!(back.from, from);
    assert_eq!(back.entrance, Entrance::Remote);
    assert_eq!(back.sender_name, "alice@away");
    assert_eq!(back.body, "b\nody");
    assert_eq!(NodeRef::from_hex(&node(0xab).to_hex()), Some(node(0xab)));
    assert_eq!(NodeRef::from_hex("zz"), None);
}

// ── Review round 1 (U3a) ──

#[test]
fn a_settled_remote_row_never_takes_a_local_rows_transition() {
    let (svc, port, _remote) = svc_remote();
    let (carol_id, carol) = live("carol");
    let alice = with_alice(&port, vec![carol]);
    port.set_pcs(vec![pc(2, "pc2", PcLink::Connected, Some(&["carol"]))]);
    // carol's first injection fails, so her local row stays pending in the queue.
    port.fail_at(&[0]);
    let rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["carol", "carol@pc2"],
        &SendMeta::default(),
    );
    assert_eq!(rows[0].status, SendStatus::Pending);
    // PC2 reports the same agent id (a copied data folder, or a lying peer).
    svc.handle_remote_verdict(
        "m-1",
        node(2),
        &[RemoteRowVerdict {
            tag: 1,
            outcome: RemoteOutcome::Held {
                recipient_id: carol_id,
            },
        }],
    );

    svc.flush_for(carol_id);

    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::RemoteHeld, DeliveryStatus::Delivered],
        "carol's local row reaches delivered; the remote row is untouched"
    );
}

fn reply_from_home(svc: &MessagingService, agent: &str, request_id: &str) {
    let mail = InboundMail {
        id: format!("m-re-{agent}"),
        from_agent_id: rid("home", agent),
        from_name: agent.to_string(),
        rows: vec![InboundRow {
            tag: 0,
            to: "alice".to_string(),
        }],
        body: "answer".to_string(),
    };
    svc.handle_remote_mail(
        node(1),
        "home",
        &mail,
        &reply_meta(request_id),
        Instant::now(),
    )
    .expect("accepted");
}

fn overdue_notices(port: &FakeDeliveryPort) -> Vec<String> {
    port.injected_bodies()
        .into_iter()
        .filter(|b| b.contains("[engram] request"))
        .collect()
}

/// alice requests from bob@home and dan@home (10 min deadline).
fn request_to_bob_and_dan() -> (Arc<MessagingService>, Arc<FakeDeliveryPort>) {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan"]),
    )]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &["bob@home", "dan@home"],
        &req_meta("10m", 600),
    );
    (svc, port)
}

#[test]
fn an_overdue_report_names_only_the_agent_that_did_not_reply_once_and_not_before_the_deadline() {
    let (svc, port) = request_to_bob_and_dan();
    svc.handle_remote_verdict(
        "m-req",
        node(1),
        &[
            RemoteRowVerdict {
                tag: 0,
                outcome: RemoteOutcome::Delivered {
                    recipient_id: rid("home", "bob"),
                },
            },
            RemoteRowVerdict {
                tag: 1,
                outcome: RemoteOutcome::Delivered {
                    recipient_id: rid("home", "dan"),
                },
            },
        ],
    );
    reply_from_home(&svc, "bob", "m-req");
    let t = Instant::now();

    assert!(
        !svc.handle_reply_overdue(node(1), "m-req", t + Duration::from_secs(590)),
        "before the deadline"
    );
    assert!(svc.handle_reply_overdue(node(1), "m-req", t + Duration::from_secs(601)));
    assert!(
        !svc.handle_reply_overdue(node(1), "m-req", t + Duration::from_secs(601)),
        "a repeated report gives no second notice"
    );

    let notices = overdue_notices(&port);
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("no reply from dan@home"),
        "{}",
        notices[0]
    );
    assert!(!notices[0].contains("bob"), "bob replied: {}", notices[0]);
}

#[test]
fn an_overdue_report_with_several_unanswered_rows_names_the_pc_and_lists_them() {
    let (svc, port) = request_to_bob_and_dan();

    assert!(svc.handle_reply_overdue(node(1), "m-req", Instant::now() + Duration::from_secs(601)));

    let notices = overdue_notices(&port);
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0]
            .contains("an agent on home has not replied — not answered yet: bob@home, dan@home"),
        "{}",
        notices[0]
    );
}

#[test]
fn a_reply_that_arrived_for_an_unconfirmed_row_refuses_a_later_overdue_report() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &["bob@home"],
        &req_meta("10m", 600),
    );
    // No recipient id comes back: the final verdict call settles the row unconfirmed.
    svc.handle_remote_verdict("m-req", node(1), &[]);
    reply_from_home(&svc, "bob", "m-req");

    assert!(!svc.handle_reply_overdue(node(1), "m-req", Instant::now() + Duration::from_secs(601)));
    assert!(overdue_notices(&port).is_empty());
}

#[test]
fn a_late_verdict_still_gives_its_notice_after_the_history_ring_rolled_over() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let mut rows = send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());
    svc.await_remote_answer("m-1", &mut rows, Instant::now());
    // More rows than the history ring holds (unknown names — one failed row each).
    for i in 0..4100 {
        send_as(
            &svc,
            alice,
            "alice",
            &format!("m-f{i}"),
            &["zed"],
            &SendMeta::default(),
        );
    }
    assert!(
        svc.ledger_statuses("m-1").is_empty(),
        "the row left the ring"
    );

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );

    let notices = port.injected_bodies();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("bob — delivered"), "{}", notices[0]);
}

#[test]
fn the_final_verdict_call_settles_every_tag_it_left_out_as_unconfirmed() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan"]),
    )]);
    let mut rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob", "dan"],
        &SendMeta::default(),
    );

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );
    // Every row is settled, so the answer does not wait for the far deadline.
    let started = Instant::now();
    svc.await_remote_answer("m-1", &mut rows, started + Duration::from_secs(30));

    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(rows[0].status, SendStatus::Delivered);
    assert_eq!(rows[1].status, SendStatus::Pending);
    assert!(rows[1]
        .hint
        .as_deref()
        .unwrap()
        .contains("may or may not have arrived"));
    // A verdict for the left-out tag after that is ignored.
    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 1,
            outcome: RemoteOutcome::UnknownRecipient,
        }],
    );
    assert_eq!(svc.ledger_statuses("m-1")[1], DeliveryStatus::RemotePending);
}

#[test]
fn a_mixed_send_keeps_the_local_row_and_tags_the_remote_one_by_its_row_index() {
    let (svc, port, remote) = svc_remote();
    let (_, carol) = live("carol");
    let alice = with_alice(&port, vec![carol]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let mut rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["carol", "bob"],
        &SendMeta::default(),
    );
    let carol_row = rows[0].clone();
    assert_eq!(remote.sent()[0].rows[0].tag, 1);

    svc.handle_remote_verdict(
        "m-1",
        node(1),
        &[RemoteRowVerdict {
            tag: 1,
            outcome: RemoteOutcome::Held {
                recipient_id: rid("home", "bob"),
            },
        }],
    );
    svc.await_remote_answer("m-1", &mut rows, Instant::now());

    assert_eq!(rows[0], carol_row);
    assert_eq!(rows[0].status, SendStatus::Delivered);
    assert_eq!(rows[1].to, "bob");
    assert!(rows[1]
        .hint
        .as_deref()
        .unwrap()
        .contains("Held on PC 'home'"));
}

/// bob owes alice@away an answer and replies with the bare name "alice" while away's directory is `dir`.
fn bare_reply_to_remote_requester(dir: Option<&[&str]>) -> Option<&'static str> {
    let (svc, port, _remote) = svc_remote();
    let (bob, bob_agent) = live_sender("bob");
    port.set_roster(vec![bob_agent]);
    port.set_pcs(vec![pc(4, "away", PcLink::Connected, dir)]);
    svc.handle_remote_mail(
        node(4),
        "away",
        &inbound("r-1", "alice", &[(0, "bob")]),
        &req_meta("10m", 600),
        Instant::now(),
    )
    .expect("accepted");

    let rows = send_as(&svc, bob, "bob", "m-reply", &["alice"], &reply_meta("r-1"));
    assert_eq!(rows[0].code, Some(FailCode::RecipientNotFound));
    svc.contract_outcome_for_test("r-1", bob.peer_id)
}

#[test]
fn a_bare_name_reply_to_a_requester_on_a_pc_with_an_unknown_directory_leaves_the_contract_open() {
    assert_eq!(bare_reply_to_remote_requester(None), Some("awaiting_reply"));
    // With that PC's directory known, "not found" is real.
    assert_eq!(
        bare_reply_to_remote_requester(Some(&[])),
        Some("reply_failed")
    );
}

#[test]
fn the_remote_entrance_refuses_a_bad_mail_id_an_oversized_token_and_broken_contract_fields() {
    let (svc, port, _remote) = svc_remote();
    let (_, bob) = live("bob");
    port.set_roster(vec![bob]);
    let now = Instant::now();
    let refused = |mail: InboundMail, meta: SendMeta, needle: &str| {
        let (code, reason) =
            refusal_code(svc.handle_remote_mail(node(4), "away", &mail, &meta, now));
        assert_eq!(code, FailCode::RemoteRefused, "{needle}");
        assert!(reason.contains(needle), "{reason} should mention {needle}");
    };
    let ok = SendMeta::default();

    refused(inbound("", "alice", &[(0, "bob")]), ok.clone(), "mail id");
    let long_id = "m".repeat(MAX_REMOTE_MSG_ID_BYTES + 1);
    refused(
        inbound(&long_id, "alice", &[(0, "bob")]),
        ok.clone(),
        "mail id",
    );
    refused(
        inbound("m-1\nfake log line", "alice", &[(0, "bob")]),
        ok.clone(),
        "mail id",
    );
    let long_to = "b".repeat(REMOTE_NAME_MAX_BYTES + 1);
    refused(
        inbound("m-2", "alice", &[(0, &long_to)]),
        ok.clone(),
        "over 256 bytes",
    );

    let row = &[(0u32, "bob")][..];
    let mut both = req_meta("10m", 600);
    both.reply_to = Some("m-x".to_string());
    refused(inbound("m-3", "alice", row), both, "request and reply_to");
    let mut no_raw = req_meta("10m", 600);
    no_raw.reply_by_raw = None;
    refused(inbound("m-4", "alice", row), no_raw, "without its notation");
    let mut no_request = req_meta("10m", 600);
    no_request.request = false;
    refused(inbound("m-5", "alice", row), no_request, "without request");
    let too_long = req_meta("31d", 31 * 24 * 3600);
    refused(inbound("m-6", "alice", row), too_long, "over 30 days");
    let odd_raw = req_meta("1 0m\n", 600);
    refused(inbound("m-7", "alice", row), odd_raw, "short duration");
    refused(
        inbound("m-8", "alice", row),
        reply_meta("not an id!"),
        "reply_to",
    );
    let mut with_to = SendMeta::default();
    with_to.to_attr = Some("bob,carol".to_string());
    refused(inbound("m-9", "alice", row), with_to, "to_attr");

    assert!(port.injected_bodies().is_empty());
    assert!(svc.ledger_snapshot().is_empty());
    // The ordinary id family passes.
    assert!(remote_msg_id_ok("m-7f3k9q2d") && remote_msg_id_ok("r_1-X"));
}

// ── Review round 2 (U3a) ──

#[test]
fn a_reply_refused_here_does_not_count_as_answered_so_the_later_overdue_names_its_agent() {
    let (svc, port, _remote) = svc_remote();
    // alice is asleep, so mail parks for her; her mailbox is then filled.
    port.set_dormant(&["alice"]);
    let alice = SenderIdentity {
        peer_id: tid("alice"),
        epoch: 0,
        node: None,
    };
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &["bob@home"],
        &req_meta("10m", 600),
    );
    svc.handle_remote_verdict(
        "m-req",
        node(1),
        &[RemoteRowVerdict {
            tag: 0,
            outcome: RemoteOutcome::Delivered {
                recipient_id: rid("home", "bob"),
            },
        }],
    );
    let carl = ident();
    for i in 0..100 {
        send_as(
            &svc,
            carl,
            "carl",
            &format!("m-fill{i}"),
            &["alice"],
            &SendMeta::default(),
        );
    }

    let mail = InboundMail {
        id: "m-re-bob".to_string(),
        from_agent_id: rid("home", "bob"),
        from_name: "bob".to_string(),
        rows: vec![InboundRow {
            tag: 0,
            to: "alice".to_string(),
        }],
        body: "answer".to_string(),
    };
    let rows = svc
        .handle_remote_mail(node(1), "home", &mail, &reply_meta("m-req"), Instant::now())
        .expect("frame accepted");
    assert_eq!(
        rows[0].outcome,
        InboundOutcome::Refused(FailCode::MailboxFull)
    );

    // bob's PC keeps its contract open and reports overdue: accepted, and it can only be about bob.
    assert!(svc.handle_reply_overdue(node(1), "m-req", Instant::now() + Duration::from_secs(601)));
}

#[test]
fn the_local_sweep_never_moves_a_remote_history_row_even_past_the_park_ttl() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    send_as(&svc, alice, "alice", "m-1", &["bob"], &SendMeta::default());

    svc.sweep(Instant::now() + Duration::from_secs(48 * 3600));

    assert_eq!(
        svc.ledger_statuses("m-1"),
        vec![DeliveryStatus::RemotePending]
    );
}

#[test]
fn a_reply_from_an_agent_addressed_by_a_braced_id_is_recognised_and_aliases_are_listed_once() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(
        1,
        "home",
        PcLink::Connected,
        Some(&["bob", "dan"]),
    )]);
    let bob = rid("home", "bob");
    let braced = format!("{{{bob}}}");
    let dan = rid("home", "dan");
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &[&braced, "dan@home", &format!("{dan}@home")],
        &req_meta("10m", 600),
    );
    svc.handle_remote_verdict(
        "m-req",
        node(1),
        &[
            RemoteRowVerdict {
                tag: 1,
                outcome: RemoteOutcome::Delivered { recipient_id: dan },
            },
            RemoteRowVerdict {
                tag: 2,
                outcome: RemoteOutcome::Delivered { recipient_id: dan },
            },
        ],
    );
    // bob's row stays unconfirmed (no recipient id): his reply is matched by the braced id token.
    let mail = InboundMail {
        id: "m-re-bob".to_string(),
        from_agent_id: bob,
        from_name: "bob".to_string(),
        rows: vec![InboundRow {
            tag: 0,
            to: "alice".to_string(),
        }],
        body: "answer".to_string(),
    };
    svc.handle_remote_mail(node(1), "home", &mail, &reply_meta("m-req"), Instant::now())
        .expect("accepted");

    assert!(svc.handle_reply_overdue(node(1), "m-req", Instant::now() + Duration::from_secs(601)));
    let notices = overdue_notices(&port);
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("no reply from dan@home"),
        "{}",
        notices[0]
    );
    assert!(
        !notices[0].contains(&bob.to_string()),
        "bob replied: {}",
        notices[0]
    );
}

#[test]
fn a_row_the_receiver_would_refuse_fails_alone_and_the_other_rows_to_that_pc_still_go() {
    let (svc, port, remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    let long = format!("{}@home", "x".repeat(REMOTE_NAME_MAX_BYTES + 1));

    let rows = send_as(
        &svc,
        alice,
        "alice",
        "m-1",
        &["bob@home", &long],
        &SendMeta::default(),
    );

    assert_eq!(rows[0].status, SendStatus::Pending);
    assert_eq!(rows[1].code, Some(FailCode::RecipientNotFound));
    let sent = remote.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].rows,
        vec![OutboundRow {
            tag: 0,
            to: "bob".to_string()
        }]
    );
}

#[test]
fn contract_fields_the_receiver_would_refuse_fail_the_remote_rows_here_and_leave_local_rows_alone()
{
    let (svc, port, remote) = svc_remote();
    let (_, carol) = live("carol");
    let alice = with_alice(&port, vec![carol]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    // A notation the local entrance accepts (leading zeros) but over the remote cap.
    let odd = req_meta("0000000000000000010m", 600);

    let rows = send_as(&svc, alice, "alice", "m-1", &["carol", "bob@home"], &odd);

    assert_eq!(rows[0].status, SendStatus::Delivered);
    assert_eq!(rows[1].code, Some(FailCode::RemoteRefused));
    assert!(rows[1]
        .hint
        .as_deref()
        .unwrap()
        .contains("cannot go to PC 'home'"));
    assert!(remote.sent().is_empty());
}

#[test]
fn an_inbound_mail_reusing_a_remote_request_id_after_its_history_left_the_ring_is_refused() {
    let (svc, port, _remote) = svc_remote();
    let alice = with_alice(&port, vec![]);
    port.set_pcs(vec![pc(1, "home", PcLink::Connected, Some(&["bob"]))]);
    send_as(
        &svc,
        alice,
        "alice",
        "m-req",
        &["bob"],
        &req_meta("10m", 600),
    );
    for i in 0..4100 {
        send_as(
            &svc,
            alice,
            "alice",
            &format!("m-f{i}"),
            &["zed"],
            &SendMeta::default(),
        );
    }
    assert!(svc.ledger_statuses("m-req").is_empty());

    let (code, _) = refusal_code(svc.handle_remote_mail(
        node(1),
        "home",
        &inbound("m-req", "carl", &[(0, "alice")]),
        &SendMeta::default(),
        Instant::now(),
    ));

    assert_eq!(code, FailCode::RemoteRefused);
}

// ── A terminal that still starts (ADR-0590) ──

/// Notes every delivery observation: `true` = delivered.
#[derive(Default)]
struct ObservingControlPlane(StdMutex<Vec<bool>>);
impl ControlPlanePort for ObservingControlPlane {
    fn envelope_format(&self) -> EnvelopeFormat {
        EnvelopeFormat::default()
    }
    fn record_delivery(&self, obs: DeliveryObservation) {
        self.0.lock().unwrap().push(obs.is_delivered());
    }
}

/// The terminal `bob` over the production gate, with planted facts.
struct Starting {
    svc: Arc<MessagingService>,
    port: Arc<FakeDeliveryPort>,
    facts: Arc<super::super::busy::ScriptedTurnFacts>,
    policy: Arc<super::super::busy::BusyPolicy>,
    woken: Arc<RecordingIdle>,
    observed: Arc<ObservingControlPlane>,
    /// `None` = the inline fallback. Nobody consumes it but [`Starting::answer_bells`].
    bell: Option<Arc<FakeTrigger>>,
    bob: PeerId,
    alice: SenderIdentity,
}

fn bob_as(epoch: u32) -> LiveAgent {
    let (_, mut bob) = live_no_turn_signal("bob");
    bob.epoch = epoch;
    bob
}

impl Starting {
    fn new(doorbell: bool) -> Self {
        Self::over(doorbell, |facts| facts)
    }

    fn over(
        doorbell: bool,
        facts_of: impl FnOnce(
            Arc<super::super::busy::ScriptedTurnFacts>,
        ) -> Arc<dyn super::super::busy::TurnFacts>,
    ) -> Self {
        let port = Arc::new(FakeDeliveryPort::new());
        let facts = super::super::busy::ScriptedTurnFacts::new();
        let woken = Arc::new(RecordingIdle {
            seen: StdMutex::new(Vec::new()),
        });
        let policy = Arc::new(super::super::busy::BusyPolicy::new(
            facts_of(facts.clone()),
            woken.clone(),
        ));
        let observed = Arc::new(ObservingControlPlane::default());
        let mut svc = MessagingService::new_gated(port.clone(), observed.clone(), policy.clone());
        let bell = doorbell.then(FakeTrigger::new);
        if let Some(bell) = &bell {
            svc = svc.with_flush_trigger(bell.clone());
        }
        let (alice, _) = live_sender("alice");
        let this = Self {
            svc: Arc::new(svc),
            port,
            facts,
            policy,
            woken,
            observed,
            bell,
            bob: tid("bob"),
            alice,
        };
        this.runs_as(0);
        this
    }

    fn runs_as(&self, epoch: u32) {
        self.port.set_roster(vec![bob_as(epoch)]);
    }

    fn starts(&self, epoch: u32) {
        self.facts
            .set_starting(self.bob, epoch, true, Instant::now());
    }

    fn ready(&self, epoch: u32) {
        self.facts
            .set_starting(self.bob, epoch, false, Instant::now());
    }

    fn send(&self, id: &str) -> RecipientResult {
        let body = format!("body-{id}");
        let mut rows =
            send_body(&self.svc, id, self.alice, "alice", &["bob"], &body).expect("no bounce");
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }

    /// The flush lane: one drain per ring. Returns how often it was rung.
    fn answer_bells(&self) -> usize {
        let rung = self.bell.as_ref().map_or(Vec::new(), |bell| bell.take());
        for id in &rung {
            self.svc.flush_for_agent(*id);
        }
        rung.len()
    }

    fn statuses(&self, ids: &[&str]) -> Vec<DeliveryStatus> {
        ids.iter()
            .flat_map(|id| self.svc.ledger_statuses(id))
            .collect()
    }

    /// The ids of the letters written, in order ([`Starting::send`] puts the id into the body).
    fn written(&self) -> Vec<String> {
        self.port
            .injected_bodies()
            .iter()
            .map(|envelope| {
                let (_, body) = envelope.split_once("body-").expect("a letter of `send`");
                body.trim_end_matches("</message>").to_owned()
            })
            .collect()
    }
}

#[test]
fn letters_to_a_starting_terminal_wait_and_its_bell_delivers_them_once_oldest_first() {
    let t = Starting::new(true);
    t.starts(0);
    for id in ["m1", "m2", "m3"] {
        let row = t.send(id);
        assert_eq!(row.status, SendStatus::Pending, "{row:?}");
        assert_eq!(
            row.hint,
            Some(park_hint_busy("bob", BusyReason::Starting)),
            "{row:?}"
        );
    }
    t.answer_bells();
    assert!(t.written().is_empty(), "nothing goes in while it starts");
    assert_eq!(t.svc.parked_len(t.bob), 3);

    t.ready(0);
    t.svc.flush_for_agent(t.bob);
    t.svc.flush_for_agent(t.bob);
    assert_eq!(t.written(), ["m1", "m2", "m3"]);
    assert_eq!(
        t.statuses(&["m1", "m2", "m3"]),
        [DeliveryStatus::Delivered; 3]
    );
}

#[test]
fn the_starting_hint_says_what_can_last_and_names_no_vendor() {
    let hint = park_hint_busy("bob", BusyReason::Starting);
    for part in ["starting", "question", "24h", "eg_messages", "window title"] {
        assert!(hint.contains(part), "{part}: {hint}");
    }
    let lower = hint.to_lowercase();
    assert!(
        !lower.contains("claude") && !lower.contains("codex"),
        "{hint}"
    );
}

/// ★No clock ends a start★: with a question open, the submit of the letter answers it.
#[test]
fn the_30_minute_sweep_delivers_nothing_to_a_starting_terminal() {
    use super::super::busy::BUSY_MAX_TURN;
    // The second one also has a turn the sweep takes for wreckage and wakes.
    for stale_turn in [false, true] {
        let t = Starting::new(true);
        let t0 = Instant::now();
        t.facts.set_starting(t.bob, 0, true, t0);
        if stale_turn {
            t.facts.set_in_turn(t.bob, 0, t0);
        }
        t.send("m1");
        t.policy
            .sweep_stale_busy(t0 + BUSY_MAX_TURN + Duration::from_secs(1));
        let woken = t.woken.seen.lock().unwrap().clone();
        assert_eq!(woken.len(), usize::from(stale_turn));
        for id in woken {
            t.svc.flush_for_agent(id);
        }
        t.answer_bells();
        assert!(t.written().is_empty(), "stale turn: {stale_turn}");
        assert_eq!(t.statuses(&["m1"]), [DeliveryStatus::Pending]);
    }
}

#[test]
fn a_terminal_that_does_not_start_gets_its_letter_at_once_whatever_its_turn_facts_say() {
    let t = Starting::new(true);
    assert_eq!(t.send("m1").status, SendStatus::Delivered, "no fact at all");
    let now = Instant::now();
    t.facts.set_in_turn(t.bob, 0, now);
    t.facts.set_inputs_pending(t.bob, 0, true, now);
    t.facts.set_last_end_failed(t.bob, 0, true, now);
    assert_eq!(t.send("m2").status, SendStatus::Delivered);
    assert_eq!(t.written(), ["m1", "m2"]);
}

#[test]
fn a_bell_between_the_snapshot_and_the_park_does_not_strand_the_letter() {
    let t = Starting::new(true);
    t.starts(0);
    let (svc, facts, bob) = (t.svc.clone(), t.facts.clone(), t.bob);
    t.port.arm_on_next_roster(Box::new(move || {
        facts.set_starting(bob, 0, false, Instant::now());
        svc.flush_for_agent(bob);
    }));
    let row = t.send("m1");
    assert_eq!(
        row.status,
        SendStatus::Delivered,
        "the drain reads the fact, not the snapshot: {row:?}"
    );
    assert_eq!(t.written(), ["m1"]);
}

#[test]
fn a_bell_between_the_park_and_the_drain_delivers_once() {
    let t = Starting::new(true);
    t.starts(0);
    let (facts, bob) = (t.facts.clone(), t.bob);
    t.svc.set_accept_hook_for_test(Arc::new(move |_| {
        facts.set_starting(bob, 0, false, Instant::now());
    }));
    assert_eq!(t.send("m1").status, SendStatus::Delivered);
    t.svc.flush_for_agent(t.bob);
    assert_eq!(t.written(), ["m1"]);
}

/// Facts that end the start right after they said "starting", and let the bell's drain run in a thread from that moment on.
struct ReadyRightAfterTheAnswer {
    facts: Arc<super::super::busy::ScriptedTurnFacts>,
    svc: Arc<std::sync::OnceLock<Arc<MessagingService>>>,
    drain: Arc<StdMutex<Option<std::thread::JoinHandle<()>>>>,
}
impl super::super::busy::TurnFacts for ReadyRightAfterTheAnswer {
    fn turn_fact(&self, id: PeerId, epoch: u32) -> Option<super::super::busy::TurnFact> {
        let fact = self.facts.turn_fact(id, epoch);
        if fact.is_some_and(|f| f.starting) {
            self.facts.set_starting(id, epoch, false, Instant::now());
            let svc = self.svc.get().expect("set before the first send").clone();
            *self.drain.lock().unwrap() = Some(std::thread::spawn(move || svc.flush_for_agent(id)));
        }
        fact
    }
    fn in_turn_snapshot(&self) -> Vec<(PeerId, u32, Instant)> {
        self.facts.in_turn_snapshot()
    }
}

#[test]
fn a_bell_right_after_the_gate_said_starting_finds_the_letter_in_the_queue() {
    let slot = Arc::new(std::sync::OnceLock::new());
    let drain = Arc::new(StdMutex::new(None));
    let (svc, handle) = (slot.clone(), drain.clone());
    let t = Starting::over(true, move |facts| {
        Arc::new(ReadyRightAfterTheAnswer {
            facts,
            svc,
            drain: handle,
        })
    });
    assert!(slot.set(t.svc.clone()).is_ok());
    t.starts(0);
    assert_eq!(t.send("m1").status, SendStatus::Pending);
    let bell = drain.lock().unwrap().take().expect("the gate was asked");
    bell.join().expect("the bell's drain");
    // Without the ring of the send itself: that bell alone is enough.
    assert_eq!(t.written(), ["m1"]);
}

#[test]
fn an_agent_that_appeared_and_got_ready_before_a_dormant_park_gets_the_letter() {
    for doorbell in [true, false] {
        let t = Starting::new(doorbell);
        t.port.set_roster(Vec::new());
        t.port.set_dormant(&["bob"]);
        // From the second look on it runs, and both its bells are over.
        *t.port.roster_after_first.lock().unwrap() = Some(vec![bob_as(4)]);
        assert_eq!(t.send("m1").status, SendStatus::Pending);
        t.answer_bells();
        assert_eq!(t.written(), ["m1"], "doorbell: {doorbell}");
    }
}

#[test]
fn a_letter_to_an_agent_that_stays_asleep_rings_once_and_is_kept() {
    let t = Starting::new(true);
    t.port.set_roster(Vec::new());
    t.port.set_dormant(&["bob"]);
    assert_eq!(t.send("m1").status, SendStatus::Pending);
    assert_eq!(t.answer_bells(), 1);
    assert_eq!(t.answer_bells(), 0);
    assert!(t.written().is_empty());
    assert_eq!(t.svc.parked_len(t.bob), 1);
}

/// Restarts `bob` as an incarnation that starts, at the `nth` write.
fn restart_at_write(t: &Starting, nth: usize) {
    let (roster, facts, bob) = (t.port.roster.clone(), t.facts.clone(), t.bob);
    t.port.set_on_inject(Arc::new(move |call| {
        if call == nth {
            facts.set_starting(bob, 1, true, Instant::now());
            *roster.lock().unwrap() = vec![bob_as(1)];
        }
    }));
}

/// The end of a restart scene: the refused letters wait, the new incarnation's start holds them, and then they arrive in order.
fn assert_waits_for_incarnation_1(t: &Starting, written_before: &[&str], waiting: &[&str]) {
    let writes = *t.port.call_count.lock().unwrap();
    assert_eq!(t.written(), written_before, "nothing goes to the new one");
    assert_eq!(
        t.statuses(waiting),
        vec![DeliveryStatus::Pending; waiting.len()]
    );
    if t.bell.is_some() {
        assert_eq!(t.answer_bells(), 1, "its own bells can be over");
        assert_eq!(t.answer_bells(), 0, "a start does not ring");
    }
    assert_eq!(*t.port.call_count.lock().unwrap(), writes, "no second try");

    t.ready(1);
    t.svc.flush_for_agent(t.bob);
    let all: Vec<&str> = [written_before, waiting].concat();
    assert_eq!(t.written(), all);
    assert_eq!(
        *t.observed.0.lock().unwrap(),
        vec![true; all.len()],
        "a refusal is no delivery attempt"
    );
}

#[test]
fn an_incarnation_replaced_before_the_gate_gets_nothing_while_it_starts() {
    for doorbell in [true, false] {
        let t = Starting::new(doorbell);
        *t.port.roster_after_first.lock().unwrap() = Some(vec![bob_as(1)]);
        t.starts(1);
        let row = t.send("m1");
        assert_eq!(row.status, SendStatus::Pending);
        let hint = row.hint.expect("a pending row has a hint");
        assert!(
            hint.contains("stays queued") && !hint.contains("failed"),
            "{hint}"
        );
        assert_waits_for_incarnation_1(&t, &[], &["m1"]);
    }
}

#[test]
fn an_incarnation_replaced_between_the_gate_and_the_write_gets_nothing_while_it_starts() {
    for doorbell in [true, false] {
        let t = Starting::new(doorbell);
        restart_at_write(&t, 0);
        assert_eq!(t.send("m1").status, SendStatus::Pending);
        assert_waits_for_incarnation_1(&t, &[], &["m1"]);
    }
}

#[test]
fn an_incarnation_replaced_between_two_items_gets_the_rest_later_in_order() {
    for doorbell in [true, false] {
        let t = Starting::new(doorbell);
        t.starts(0);
        for id in ["m1", "m2", "m3"] {
            t.send(id);
        }
        t.answer_bells();
        restart_at_write(&t, 1);
        t.ready(0);
        t.svc.flush_for_agent(t.bob);
        assert_waits_for_incarnation_1(&t, &["m1"], &["m2", "m3"]);
    }
}

/// Each try stands for one real restart, also where the drain calls itself.
#[test]
fn the_retries_end_with_the_restarts_in_the_inline_fallback() {
    let t = Starting::new(false);
    let roster = t.port.roster.clone();
    t.port.set_on_inject(Arc::new(move |call| {
        if call < 3 {
            *roster.lock().unwrap() = vec![bob_as(call as u32 + 1)];
        }
    }));
    t.send("m1");
    assert_eq!(t.written(), ["m1"]);
    assert_eq!(*t.port.call_count.lock().unwrap(), 4);
    assert_eq!(*t.observed.0.lock().unwrap(), [true]);
}
