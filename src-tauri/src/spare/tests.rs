//! Prewarmed window state machine tests (TRD S21-slot-docking §8-1 ⑫) — measured with a fake first-paint gate · number issuer · commit port · build. Deadlines are injected — no test waits the real 1 s (only the deadline tests, a few ms).

use super::*;

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{OnceLock, Weak};
use std::thread;

use pool::Slot;

use crate::layout::geometry::Insets;
use crate::layout::manager::ViewId;
use crate::layout::CanvasPx;

// A wait upper bound a correct test never reaches — a missing wake-up turns red after waiting this long. The wake is measured with `LONG / 2`: a condition variable deadline on Windows releases a few ms early, so `< LONG` let even a mutant without the wake-up pass (measured 2026-10-21).
const LONG: Duration = Duration::from_secs(10);
const SAFETY: Duration = Duration::from_millis(7);

// ── fake first-paint gate · number issuer · commit port ──

#[derive(Debug, Clone, PartialEq)]
enum GateCall {
    Hold(String),
    Cancel(String),
    Reveal {
        label: String,
        generation: u32,
        activate: bool,
        held: bool,
    },
}

// Setting · withdrawing a placement must be inside the pool lock, and placing outside the pool lock — measured at every call (if it deviates, it is red on the spot).
#[derive(Default)]
struct FakeGate {
    spare: OnceLock<Weak<SpareState>>,
    calls: Mutex<Vec<GateCall>>,
    held: Mutex<BTreeMap<String, Option<(u32, bool)>>>,
}

impl FakeGate {
    fn pool_locked(&self) -> bool {
        let spare = self
            .spare
            .get()
            .and_then(Weak::upgrade)
            .expect("the pool is alive");
        let locked = spare.pool.try_lock().is_err();
        locked
    }

    fn calls(&self) -> Vec<GateCall> {
        self.calls.lock().unwrap().clone()
    }

    fn is_held(&self, label: &str) -> bool {
        self.held.lock().unwrap().contains_key(label)
    }

    // The entry ③ placed — adoption number · activation.
    fn raised(&self, label: &str) -> Option<(u32, bool)> {
        self.held.lock().unwrap().get(label).copied().flatten()
    }

    // UI hide — a caller outside the pool withdraws that label's placement regardless of the predicate.
    fn hide(&self, label: &str) {
        self.held.lock().unwrap().remove(label);
    }
}

impl PaintGate for FakeGate {
    fn hold_unarmed(&self, label: &str) {
        assert!(
            self.pool_locked(),
            "the raise is set inside the same pool lock as the entrust"
        );
        self.held
            .lock()
            .unwrap()
            .entry(label.to_owned())
            .or_insert(None);
        self.calls
            .lock()
            .unwrap()
            .push(GateCall::Hold(label.to_owned()));
    }

    fn cancel(&self, label: &str) {
        assert!(
            self.pool_locked(),
            "the raise is withdrawn inside the pool lock where the state changes"
        );
        self.held.lock().unwrap().remove(label);
        self.calls
            .lock()
            .unwrap()
            .push(GateCall::Cancel(label.to_owned()));
    }

    fn reveal_if_held(
        &self,
        label: &str,
        generation: u32,
        activate: bool,
        _opened: Option<Instant>,
    ) -> bool {
        assert!(!self.pool_locked(), "③ is outside the pool lock");
        let held = match self.held.lock().unwrap().get_mut(label) {
            Some(entry) => {
                *entry = Some((generation, activate));
                true
            }
            None => false,
        };
        self.calls.lock().unwrap().push(GateCall::Reveal {
            label: label.to_owned(),
            generation,
            activate,
            held,
        });
        held
    }
}

#[derive(Default)]
struct Labels(AtomicU32);

impl Labels {
    fn issued(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }
}

impl LabelSource for Labels {
    fn next_label(&self) -> String {
        format!("slot-popup-{}", self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum PortCall {
    Adopted { label: String, generation: u32 },
    Deadline { label: String, after: Duration },
    Destroy(String),
}

struct FakePort {
    spare: Arc<SpareState>,
    layout: LayoutState,
    calls: Mutex<Vec<PortCall>>,
    destroy: Mutex<VecDeque<Result<(), String>>>,
}

impl FakePort {
    fn new(spare: &Arc<SpareState>, layout: &LayoutState) -> Self {
        Self {
            spare: spare.clone(),
            layout: layout.clone(),
            calls: Mutex::default(),
            destroy: Mutex::default(),
        }
    }

    fn destroy_results(self, results: Vec<Result<(), String>>) -> Self {
        *self.destroy.lock().unwrap() = results.into();
        self
    }

    fn calls(&self) -> Vec<PortCall> {
        self.calls.lock().unwrap().clone()
    }

    fn outside_locks(&self, what: &str) {
        assert!(
            self.spare.pool.try_lock().is_ok(),
            "{what} — outside the pool lock"
        );
        assert!(
            self.layout.0.try_lock().is_ok(),
            "{what} — outside the layout lock"
        );
    }
}

impl CommitPort for FakePort {
    fn adopted(&self, label: &str, generation: u32) {
        self.outside_locks("adoption event");
        self.calls.lock().unwrap().push(PortCall::Adopted {
            label: label.to_owned(),
            generation,
        });
    }

    fn reveal_deadline(&self, label: &str, after: Duration) {
        self.outside_locks("safety deadline");
        self.calls.lock().unwrap().push(PortCall::Deadline {
            label: label.to_owned(),
            after,
        });
    }

    fn destroy(&self, label: &str) -> Result<(), String> {
        self.outside_locks("close");
        self.calls
            .lock()
            .unwrap()
            .push(PortCall::Destroy(label.to_owned()));
        self.destroy.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
}

// ── setup ──

// The show-wait net is `LONG`, which by default is never reached — if short, a test that measures the show-wait is caught in the net on a slow run.
fn fresh_with(build_wait: Duration) -> (Arc<SpareState>, Arc<FakeGate>) {
    fresh_seams(build_wait, LONG)
}

fn fresh_seams(
    build_wait: Duration,
    reveal_backstop: Duration,
) -> (Arc<SpareState>, Arc<FakeGate>) {
    let gate = Arc::new(FakeGate::default());
    let spare = Arc::new(SpareState::new(SpareSeams {
        gate: gate.clone(),
        build_wait,
        reveal_safety: SAFETY,
        reveal_backstop,
    }));
    gate.spare.set(Arc::downgrade(&spare)).unwrap();
    (spare, gate)
}

fn fresh() -> (Arc<SpareState>, Arc<FakeGate>) {
    fresh_with(LONG)
}

fn built(spare: &SpareState, labels: &Labels) -> String {
    match spare.build(labels, |_| Ok(())) {
        SpareBuild::Built { label } => label,
        other => panic!("must build: {other:?}"),
    }
}

fn claimed(spare: &SpareState, labels: &Labels) -> SpareClaim {
    built(spare, labels);
    spare.claim().claim.expect("hands over the built window")
}

// Puts the new window entry of the handed-over window into the model (what dropping · popout does before commit).
fn model_with(label: &str) -> (LayoutState, ViewId) {
    let layout = LayoutState::new();
    let view = layout.0.lock().unwrap().create_window(label).unwrap();
    (layout, view)
}

fn model_measures(layout: &LayoutState, view: ViewId) -> Option<(CanvasPx, UiMetrics)> {
    layout.0.lock().unwrap().px_context(view).unwrap()
}

fn metrics(min_pane_px: u32) -> UiMetrics {
    UiMetrics {
        frame_insets: Insets {
            t: 1.0,
            r: 1.0,
            b: 1.0,
            l: 1.0,
        },
        min_pane_px,
    }
}

fn adopt(spare: &Arc<SpareState>, claim: &SpareClaim) -> CommitOutcome {
    let (layout, _) = model_with(&claim.label);
    spare.commit(&layout, claim, &FakePort::new(spare, &layout))
}

// A build that waits for `go` inside the build stage — meanwhile the field is `Building`.
struct HeldBuild {
    go: mpsc::Sender<()>,
    done: thread::JoinHandle<SpareBuild>,
    label: String,
}

impl HeldBuild {
    fn start(spare: &Arc<SpareState>, labels: &Arc<Labels>, result: Result<(), String>) -> Self {
        let (go, wait) = mpsc::channel::<()>();
        let (started, entered) = mpsc::channel::<String>();
        let done = {
            let spare = spare.clone();
            let labels = labels.clone();
            thread::spawn(move || {
                spare.build(&*labels, |label| {
                    started.send(label.to_owned()).unwrap();
                    wait.recv().unwrap();
                    result
                })
            })
        };
        let label = entered.recv_timeout(LONG).expect("entered the build step");
        Self { go, done, label }
    }

    fn finish(self) -> SpareBuild {
        self.go.send(()).unwrap();
        self.done.join().unwrap()
    }
}

fn claim_in_background(spare: &Arc<SpareState>) -> thread::JoinHandle<ClaimReply> {
    let spare = spare.clone();
    thread::spawn(move || spare.claim())
}

fn wait_for_waiters(spare: &SpareState, n: u32) {
    let until = Instant::now() + LONG;
    while spare.pool().waiting() != n {
        assert!(Instant::now() < until, "{n} entrusts did not stand");
        thread::yield_now();
    }
}

// ── handover (I2 · I16 · I17) ──

#[test]
fn a_built_spare_is_handed_out_once_with_a_receive_only_hold() {
    let (spare, gate) = fresh();
    let label = built(&spare, &Labels::default());
    assert!(
        gate.calls().is_empty(),
        "no raise for a prewarmed window that was not handed over"
    );
    let reply = spare.claim();
    assert_eq!(
        reply.claim.as_ref().map(|c| c.label.as_str()),
        Some(label.as_str())
    );
    assert!(!reply.build);
    assert_eq!(reply.waited, None);
    assert_eq!(gate.calls(), [GateCall::Hold(label.clone())]);
    assert!(
        spare.is_spare(&label),
        "before confirmation it is a pool window"
    );
    let second = spare.claim();
    assert_eq!((second.claim, second.build), (None, false));
}

#[test]
fn an_empty_pool_hands_out_nothing_and_asks_for_a_build_unless_exiting() {
    let (spare, _) = fresh();
    let reply = spare.claim();
    assert_eq!((reply.claim, reply.build), (None, true));
    spare.begin_exit();
    let reply = spare.claim();
    assert_eq!((reply.claim, reply.build), (None, false));
}

#[test]
fn exiting_hands_out_nothing_even_with_a_built_spare() {
    let (spare, gate) = fresh();
    built(&spare, &Labels::default());
    spare.begin_exit();
    let reply = spare.claim();
    assert_eq!((reply.claim, reply.build), (None, false));
    assert!(gate.calls().is_empty());
}

#[test]
fn a_claim_waits_for_a_building_spare_and_takes_it() {
    let (spare, gate) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let label = building.label.clone();
    assert!(spare.is_spare(&label));
    let claimer = claim_in_background(&spare);
    wait_for_waiters(&spare, 1);
    assert!(gate.calls().is_empty(), "no raise for a window being built");
    assert_eq!(
        building.finish(),
        SpareBuild::Built {
            label: label.clone()
        }
    );
    let reply = claimer.join().unwrap();
    assert_eq!(reply.claim.map(|c| c.label), Some(label));
    assert!(reply.waited.is_some());
}

#[test]
fn a_claim_gives_up_on_a_building_spare_at_the_wait_limit() {
    let (spare, _) = fresh_with(Duration::from_millis(20));
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let reply = spare.claim();
    assert_eq!(
        (reply.claim, reply.build),
        (None, false),
        "the build is already running"
    );
    assert!(reply.waited.unwrap() >= Duration::from_millis(20));
    assert_eq!(spare.pool().waiting(), 0);
    assert!(matches!(building.finish(), SpareBuild::Built { .. }));
    assert!(
        spare.claim().claim.is_some(),
        "after being built it is handed over"
    );
}

#[test]
fn two_claims_waiting_on_one_build_get_it_exactly_once() {
    let (spare, gate) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let a = claim_in_background(&spare);
    let b = claim_in_background(&spare);
    wait_for_waiters(&spare, 2);
    building.finish();
    let replies = [a.join().unwrap(), b.join().unwrap()];
    assert_eq!(replies.iter().filter(|r| r.claim.is_some()).count(), 1);
    assert!(
        replies.iter().all(|r| !r.build),
        "the remaining side meets the handed-over window and does not build"
    );
    assert_eq!(gate.calls().len(), 1, "one raise too");
}

#[test]
fn a_failed_build_wakes_a_waiting_claim_before_the_limit() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Err("build failure".to_owned()));
    let claimer = claim_in_background(&spare);
    wait_for_waiters(&spare, 1);
    assert!(matches!(building.finish(), SpareBuild::Failed { .. }));
    let reply = claimer.join().unwrap();
    assert_eq!(reply.claim, None);
    assert!(reply.build, "it is empty, so rebuild (I16)");
    assert!(
        reply.waited.unwrap() < LONG / 2,
        "ended by a wake-up, not by the deadline"
    );
}

#[test]
fn a_building_spare_lost_while_a_claim_waits_wakes_it_before_the_limit() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let claimer = claim_in_background(&spare);
    wait_for_waiters(&spare, 1);
    assert!(spare.on_destroyed(&building.label, true), "rebuilds");
    let reply = claimer.join().unwrap();
    assert_eq!(reply.claim, None);
    assert!(
        reply.waited.unwrap() < LONG / 2,
        "ended by a wake-up, not by the deadline"
    );
    let label = building.label.clone();
    assert_eq!(building.finish(), SpareBuild::Vanished { label });
}

#[test]
fn exiting_wakes_a_waiting_claim() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let claimer = claim_in_background(&spare);
    wait_for_waiters(&spare, 1);
    spare.begin_exit();
    let reply = claimer.join().unwrap();
    assert_eq!((reply.claim, reply.build), (None, false));
    assert!(
        reply.waited.unwrap() < LONG / 2,
        "ended by a wake-up, not by the deadline"
    );
    building.finish();
}

// The awaited build A vanishes or fails and another build B took the place before the woken handover re-took the lock (being built · built). That gap is pinned with the pool lock — the woken handover looks at the field again only after this lock is released.
#[test]
fn a_claim_whose_awaited_build_ended_does_not_follow_its_replacement() {
    for (ending, replacement_built) in [
        ("destroyed", false),
        ("destroyed", true),
        ("failed", false),
        ("failed", true),
    ] {
        let (spare, _) = fresh();
        let labels = Arc::new(Labels::default());
        let a = HeldBuild::start(&spare, &labels, Ok(()));
        let claimer = claim_in_background(&spare);
        wait_for_waiters(&spare, 1);
        {
            let mut pool = spare.pool();
            let ended = match ending {
                "destroyed" => matches!(
                    pool.destroyed(&a.label, Instant::now()),
                    Gone::Removed { .. }
                ),
                _ => pool.build_failed(&a.label),
            };
            assert!(ended);
            pool.reserve().unwrap();
            assert!(pool.assign("slot-popup-b".to_owned()));
            if replacement_built {
                assert!(pool.mark_built("slot-popup-b"));
            }
            spare.changed.notify_all();
        }
        let reply = claimer.join().unwrap();
        let case = format!("{ending} · B built = {replacement_built}");
        assert_eq!(reply.claim, None, "{case} — does not take B");
        assert!(!reply.build, "{case} — B is already in the field");
        assert!(
            reply.waited.unwrap() < LONG / 2,
            "{case} — does not wait on B"
        );
        a.finish();
    }
}

#[test]
fn a_building_spare_dropped_for_a_listen_failure_wakes_a_waiting_claim() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    let claimer = claim_in_background(&spare);
    wait_for_waiters(&spare, 1);
    assert!(matches!(
        spare.on_listen(&building.label, false),
        Listen::Removed { claimed: false, .. }
    ));
    let reply = claimer.join().unwrap();
    assert_eq!(reply.claim, None);
    assert!(
        reply.waited.unwrap() < LONG / 2,
        "ended by a wake-up, not by the deadline"
    );
    building.finish();
}

// ── build (I13 · I25) ──

#[test]
fn one_build_at_a_time_and_a_refused_build_takes_no_number() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let building = HeldBuild::start(&spare, &labels, Ok(()));
    assert_eq!(
        spare.build(&*labels, |_| panic!("a refused build does not build")),
        SpareBuild::Refused(NoBuild::Occupied)
    );
    assert_eq!(
        labels.issued(),
        1,
        "a refused build does not receive a number"
    );
    building.finish();
    assert_eq!(
        spare.build(&*labels, |_| panic!("a built window exists")),
        SpareBuild::Refused(NoBuild::Occupied)
    );
    assert_eq!(labels.issued(), 1);
}

// A show-wait the safety deadline could not end — the next handover does that completion and kicks off a build. The three late completions after that are no-ops.
#[test]
fn a_claim_completes_a_pending_reveal_older_than_the_backstop_and_asks_for_a_build() {
    let backstop = Duration::from_millis(5);
    let (spare, _) = fresh_seams(LONG, backstop);
    let labels = Labels::default();
    let claim = claimed(&spare, &labels);
    adopt(&spare, &claim);
    thread::sleep(backstop * 4);
    let reply = spare.claim();
    assert_eq!((reply.claim, reply.build), (None, true));
    assert_eq!(spare.awaiting_reveal(), None);
    assert!(!spare.on_shown(&claim.label));
    assert!(!spare.on_reveal_overdue(&claim.label));
    assert!(!spare.on_destroyed(&claim.label, true));
    assert!(matches!(
        spare.build(&labels, |_| Ok(())),
        SpareBuild::Built { .. }
    ));
}

#[test]
fn a_second_claim_after_commit_step_one_neither_takes_nor_builds() {
    let (spare, _) = fresh();
    let labels = Labels::default();
    let claim = claimed(&spare, &labels);
    let (layout, _) = model_with(&claim.label);
    let step = spare.commit_locked(&mut layout.0.lock().unwrap(), &claim);
    let reply = spare.claim();
    assert_eq!(
        (reply.claim, reply.build),
        (None, false),
        "waits to be shown (I25)"
    );
    assert_eq!(
        spare.build(&labels, |_| panic!("the show completion builds")),
        SpareBuild::Refused(NoBuild::AwaitingReveal)
    );
    assert_eq!(labels.issued(), 1);
    let _ = step.finish(&spare, &FakePort::new(&spare, &layout));
}

#[test]
fn the_rebuild_after_a_reveal_happens_once_per_label() {
    type Done = fn(&SpareState, &str) -> bool;
    let done: [(&str, Done); 3] = [
        ("shown", SpareState::on_shown),
        ("overdue", SpareState::on_reveal_overdue),
        ("destroyed", |spare, label| spare.on_destroyed(label, true)),
    ];
    for (first, run_first) in done {
        let (spare, _) = fresh();
        let labels = Labels::default();
        let claim = claimed(&spare, &labels);
        adopt(&spare, &claim);
        assert!(
            run_first(&spare, &claim.label),
            "{first} comes first and builds"
        );
        for (later, run_later) in done {
            assert!(
                !run_later(&spare, &claim.label),
                "{later} after {first} is a no-op"
            );
        }
        assert_eq!(spare.reveal_generation(&claim.label), None);
        assert!(matches!(
            spare.build(&labels, |_| Ok(())),
            SpareBuild::Built { .. }
        ));
    }
}

#[test]
fn a_reveal_build_and_an_empty_claim_build_overlapping_make_one_spare() {
    let (spare, _) = fresh();
    let labels = Arc::new(Labels::default());
    let claim = claimed(&spare, &labels);
    adopt(&spare, &claim);
    assert!(spare.on_shown(&claim.label));
    assert!(
        spare.claim().build,
        "it is empty and there is no wait to be shown either"
    );
    let first = HeldBuild::start(&spare, &labels, Ok(()));
    assert_eq!(
        spare.build(&*labels, |_| panic!("only one stands")),
        SpareBuild::Refused(NoBuild::Occupied)
    );
    first.finish();
    assert_eq!(labels.issued(), 2, "one handed-over window + one rebuilt");
}

#[test]
fn a_completion_for_another_label_leaves_the_pending_reveal_alone() {
    let (spare, _) = fresh();
    let claim = claimed(&spare, &Labels::default());
    adopt(&spare, &claim);
    type Done = fn(&SpareState, &str) -> bool;
    let done: [Done; 3] = [
        SpareState::on_shown,
        SpareState::on_reveal_overdue,
        |spare, label| spare.on_destroyed(label, true),
    ];
    for run in done {
        assert!(!run(&spare, "slot-popup-9"));
        assert_eq!(
            spare.reveal_generation(&claim.label),
            Some(claim.generation)
        );
    }
}

#[test]
fn a_reveal_completion_while_exiting_clears_without_building() {
    let (spare, _) = fresh();
    let claim = claimed(&spare, &Labels::default());
    adopt(&spare, &claim);
    spare.begin_exit();
    assert!(!spare.on_shown(&claim.label));
    assert_eq!(spare.awaiting_reveal(), None);
}

// ── take-back · claim ticket (I27) ──

#[test]
fn a_release_with_the_current_ticket_returns_the_spare_hidden_and_claimable() {
    let (spare, gate) = fresh();
    let first = claimed(&spare, &Labels::default());
    assert!(spare.release(&first));
    assert!(matches!(spare.pool().slot(), Slot::Built { label, .. } if *label == first.label));
    assert!(spare.is_spare(&first.label), "stays in the pool hidden");
    let second = spare.claim().claim.expect("hands over again");
    assert_eq!(second.label, first.label);
    assert_ne!(second.generation, first.generation);
    assert_eq!(
        gate.calls(),
        [
            GateCall::Hold(first.label.clone()),
            GateCall::Cancel(first.label.clone()),
            GateCall::Hold(first.label.clone()),
        ]
    );
    assert!(
        gate.is_held(&first.label),
        "the earlier hand-back's withdrawal does not erase the re-handed-over raise"
    );
}

#[test]
fn a_late_release_or_commit_from_an_older_ticket_is_ignored() {
    let (spare, gate) = fresh();
    let a = claimed(&spare, &Labels::default());
    assert!(spare.release(&a));
    let b = spare.claim().claim.expect("B takes it again");
    let (layout, _) = model_with(&a.label);
    let port = FakePort::new(&spare, &layout);
    let calls_before = gate.calls();
    assert!(!spare.release(&a), "A's late hand-back");
    assert_eq!(
        spare.commit(&layout, &a, &port),
        CommitOutcome::Stale,
        "A's late confirmation"
    );
    assert_eq!(gate.calls(), calls_before, "does not touch B's raise");
    assert!(gate.is_held(&b.label));
    assert!(port.calls().is_empty());
    assert!(matches!(
        spare.pool().slot(),
        Slot::Claimed { generation, .. } if *generation == b.generation
    ));
    assert_eq!(
        spare.commit(&layout, &b, &port),
        CommitOutcome::Adopted { revealed: true }
    );
}

#[test]
fn a_commit_with_a_ticket_of_another_generation_does_nothing() {
    let (spare, gate) = fresh();
    let claim = claimed(&spare, &Labels::default());
    let (layout, _) = model_with(&claim.label);
    let port = FakePort::new(&spare, &layout);
    let forged = SpareClaim {
        generation: claim.generation.wrapping_add(1),
        ..claim.clone()
    };
    assert_eq!(spare.commit(&layout, &forged, &port), CommitOutcome::Stale);
    assert!(!spare.release(&forged));
    assert!(port.calls().is_empty());
    assert!(gate.is_held(&claim.label));
    assert!(spare.is_spare(&claim.label));
}

// ── open (I4 · I20) ──

#[test]
fn a_claimed_label_is_opened_in_place_and_a_lost_one_is_refused() {
    let (spare, gate) = fresh();
    let claim = claimed(&spare, &Labels::default());
    assert_eq!(spare.opening("slot-popup-99", true), Opening::Fresh);
    assert_eq!(spare.opening(&claim.label, true), Opening::Claimed);
    assert!(
        spare.on_destroyed(&claim.label, true),
        "rebuilds when the handed-over window vanishes"
    );
    assert_eq!(
        gate.calls().last(),
        Some(&GateCall::Cancel(claim.label.clone()))
    );
    assert_eq!(
        spare.opening(&claim.label, true),
        Opening::Unavailable,
        "does not build anew under the label of the vanished handed-over window"
    );
}

#[test]
fn the_activate_choice_of_the_open_reaches_the_reveal() {
    for activate in [false, true] {
        let (spare, gate) = fresh();
        let claim = claimed(&spare, &Labels::default());
        assert_eq!(spare.opening(&claim.label, activate), Opening::Claimed);
        adopt(&spare, &claim);
        assert_eq!(
            gate.raised(&claim.label),
            Some((claim.generation, activate))
        );
    }
}

// ── commit (I6 · I21 · I26 · I31) ──

#[test]
fn commit_carries_the_measures_then_reveals_then_announces_outside_both_locks() {
    let (spare, gate) = fresh();
    let label = built(&spare, &Labels::default());
    let (layout, view) = model_with(&label);
    spare.report_canvas(&layout, &label, 800, 600).unwrap();
    spare.report_metrics(&layout, &label, metrics(50)).unwrap();
    assert_eq!(
        model_measures(&layout, view),
        None,
        "a report before confirmation is recorded in the pool"
    );
    let claim = spare.claim().claim.unwrap();
    let port = FakePort::new(&spare, &layout);
    assert_eq!(
        spare.commit(&layout, &claim, &port),
        CommitOutcome::Adopted { revealed: true }
    );
    assert_eq!(
        model_measures(&layout, view),
        Some((CanvasPx { w: 800, h: 600 }, metrics(50)))
    );
    assert_eq!(
        gate.calls().last(),
        Some(&GateCall::Reveal {
            label: label.clone(),
            generation: claim.generation,
            activate: true,
            held: true,
        })
    );
    assert_eq!(
        port.calls(),
        [
            PortCall::Adopted {
                label: label.clone(),
                generation: claim.generation
            },
            PortCall::Deadline {
                label: label.clone(),
                after: SAFETY
            },
        ]
    );
    assert!(!spare.is_spare(&label), "it is a model window now");
    assert_eq!(spare.reveal_generation(&label), Some(claim.generation));
}

#[test]
fn a_report_during_the_commit_lands_on_top_and_one_before_it_is_carried() {
    let (spare, _) = fresh();
    let label = built(&spare, &Labels::default());
    let (layout, view) = model_with(&label);
    spare.report_canvas(&layout, &label, 800, 600).unwrap();
    spare.report_metrics(&layout, &label, metrics(50)).unwrap();
    let claim = spare.claim().claim.unwrap();

    let mut mgr = layout.0.lock().unwrap();
    let step = spare.commit_locked(&mut mgr, &claim);
    // Inside the layout lock section of the commit — the pool does not accept that label any more, and a report that arrives now waits for this lock.
    assert_eq!(
        spare.record_measure(&label, Measure::Canvas { w: 1, h: 1 }),
        None
    );
    let reporter = {
        let (spare, layout, label) = (spare.clone(), layout.clone(), label.clone());
        thread::spawn(move || {
            spare.report_canvas(&layout, &label, 1024, 768).unwrap();
            spare.report_metrics(&layout, &label, metrics(60)).unwrap();
        })
    };
    assert_eq!(
        mgr.px_context(view).unwrap(),
        Some((CanvasPx { w: 800, h: 600 }, metrics(50))),
        "a report that arrived before confirmation = the value the confirmation carried over"
    );
    drop(mgr);
    // End the report thread first so that the outside-the-lock check of ③ does not wrongly take that thread's lock.
    reporter.join().unwrap();
    let _ = step.finish(&spare, &FakePort::new(&spare, &layout));
    assert_eq!(
        model_measures(&layout, view),
        Some((CanvasPx { w: 1024, h: 768 }, metrics(60))),
        "a report that arrived during confirmation is not overwritten by the old value"
    );
}

#[test]
fn commit_for_a_label_gone_from_the_model_closes_it_outside_both_locks() {
    let (spare, gate) = fresh();
    let labels = Labels::default();
    let claim = claimed(&spare, &labels);
    let layout = LayoutState::new();
    let port = FakePort::new(&spare, &layout);
    assert_eq!(spare.commit(&layout, &claim, &port), CommitOutcome::Closed);
    assert_eq!(port.calls(), [PortCall::Destroy(claim.label.clone())]);
    assert_eq!(
        gate.calls().last(),
        Some(&GateCall::Cancel(claim.label.clone()))
    );
    assert_eq!(spare.awaiting_reveal(), None);
    assert!(!spare.release(&claim), "not taken back");
    assert!(
        spare.is_spare(&claim.label),
        "it is a pool window until that Destroyed removes it"
    );
    let reply = spare.claim();
    assert_eq!(
        (reply.claim, reply.build),
        (None, false),
        "nobody can take it meanwhile"
    );
    assert!(
        spare.on_destroyed(&claim.label, true),
        "that Destroyed rebuilds"
    );
    assert!(matches!(
        spare.build(&labels, |_| Ok(())),
        SpareBuild::Built { .. }
    ));
}

#[test]
fn a_close_that_fails_is_tried_once_more_and_a_second_failure_frees_the_slot() {
    let fail = || Err::<(), _>("could not close".to_owned());
    for (results, outcome, still_spare) in [
        (vec![fail(), Ok(())], CommitOutcome::Closed, true),
        (vec![fail(), fail()], CommitOutcome::CloseFailed, false),
    ] {
        let (spare, _) = fresh();
        let claim = claimed(&spare, &Labels::default());
        let layout = LayoutState::new();
        let port = FakePort::new(&spare, &layout).destroy_results(results);
        assert_eq!(spare.commit(&layout, &claim, &port), outcome);
        assert_eq!(
            port.calls(),
            [
                PortCall::Destroy(claim.label.clone()),
                PortCall::Destroy(claim.label.clone())
            ]
        );
        assert_eq!(spare.is_spare(&claim.label), still_spare);
        assert_eq!(
            spare.claim().build,
            !still_spare,
            "if empty, the next entrust builds"
        );
    }
}

// ── hide · tray show (I17) ──

#[test]
fn a_hide_between_claim_and_reveal_keeps_the_window_hidden() {
    for hide_after_step_one in [false, true] {
        let (spare, gate) = fresh();
        let claim = claimed(&spare, &Labels::default());
        let (layout, _) = model_with(&claim.label);
        if !hide_after_step_one {
            gate.hide(&claim.label);
        }
        let step = spare.commit_locked(&mut layout.0.lock().unwrap(), &claim);
        if hide_after_step_one {
            gate.hide(&claim.label);
        }
        assert_eq!(
            step.finish(&spare, &FakePort::new(&spare, &layout)),
            CommitOutcome::Adopted { revealed: false },
            "hide after ① = {hide_after_step_one}"
        );
        assert_eq!(gate.raised(&claim.label), None, "not raised");
        assert_eq!(
            spare.reveal_generation(&claim.label),
            Some(claim.generation),
            "the safety deadline raises a rebuild"
        );
    }
}

#[test]
fn a_tray_show_rehangs_the_hold_of_a_claimed_window_only() {
    let (spare, gate) = fresh();
    let label = built(&spare, &Labels::default());
    assert_eq!(spare.on_tray_show(&label), TrayShow::Untouched);
    assert!(gate.calls().is_empty());
    let claim = spare.claim().claim.unwrap();
    gate.hide(&label);
    assert_eq!(spare.on_tray_show(&label), TrayShow::Rehold);
    assert!(gate.is_held(&label));
    assert_eq!(
        adopt(&spare, &claim),
        CommitOutcome::Adopted { revealed: true }
    );
    assert_eq!(spare.on_tray_show(&label), TrayShow::Adopted);
}

// ── listening failure (I28) ──

#[test]
fn a_window_that_failed_to_listen_leaves_the_pool_without_an_immediate_rebuild() {
    let (spare, _) = fresh();
    let label = built(&spare, &Labels::default());
    assert_eq!(
        spare.on_listen(&label, false),
        Listen::Removed {
            claimed: false,
            disabled_now: false
        }
    );
    assert!(!spare.is_spare(&label));
    assert!(
        !spare.on_destroyed(&label, true),
        "removed first, so that Destroyed does not build"
    );
    assert!(
        spare.claim().build,
        "the empty branch of the next entrust builds"
    );
}

#[test]
fn three_listen_failures_in_a_row_turn_the_pool_off() {
    let (spare, _) = fresh();
    let labels = Labels::default();
    for nth in 1..=3 {
        let label = built(&spare, &labels);
        assert_eq!(
            spare.on_listen(&label, false),
            Listen::Removed {
                claimed: false,
                disabled_now: nth == 3
            }
        );
    }
    let reply = spare.claim();
    assert_eq!((reply.claim, reply.build), (None, false));
    assert_eq!(
        spare.build(&labels, |_| panic!("turned off")),
        SpareBuild::Refused(NoBuild::Disabled)
    );
    assert_eq!(labels.issued(), 3);
}

#[test]
fn a_window_that_listens_resets_the_failure_count() {
    let (spare, _) = fresh();
    let labels = Labels::default();
    for _ in 0..2 {
        let label = built(&spare, &labels);
        spare.on_listen(&label, false);
    }
    let label = built(&spare, &labels);
    assert_eq!(spare.on_listen(&label, true), Listen::Kept);
    assert!(spare.is_spare(&label));
    assert!(matches!(
        spare.on_listen(&label, false),
        Listen::Removed {
            disabled_now: false,
            ..
        }
    ));
    let label = built(&spare, &labels);
    assert!(matches!(
        spare.on_listen(&label, false),
        Listen::Removed {
            disabled_now: false,
            ..
        }
    ));
    built(&spare, &labels);
    assert!(
        spare.claim().claim.is_some(),
        "the count restarted from 0, so it was not turned off"
    );
}

#[test]
fn a_listen_failure_of_a_claimed_window_drops_its_hold_and_its_label() {
    let (spare, gate) = fresh();
    let claim = claimed(&spare, &Labels::default());
    assert_eq!(
        spare.on_listen(&claim.label, false),
        Listen::Removed {
            claimed: true,
            disabled_now: false
        }
    );
    assert!(!gate.is_held(&claim.label));
    assert_eq!(spare.opening(&claim.label, true), Opening::Unavailable);
    assert_eq!(adopt(&spare, &claim), CommitOutcome::Stale);
}

#[test]
fn a_window_outside_the_pool_is_not_counted() {
    let (spare, _) = fresh();
    for _ in 0..3 {
        assert_eq!(spare.on_listen("main", false), Listen::NotPool);
    }
    built(&spare, &Labels::default());
    assert!(spare.claim().claim.is_some());
}

// The listening result first looks at whether it is the field's window — if a 「it listened」 of a window outside the pool resets the count, consecutive failures never turn the pool off.
#[test]
fn a_listen_success_from_a_window_outside_the_pool_does_not_reset_the_count() {
    let (spare, _) = fresh();
    let labels = Labels::default();
    for _ in 0..2 {
        let label = built(&spare, &labels);
        spare.on_listen(&label, false);
    }
    assert_eq!(spare.on_listen("main", true), Listen::NotPool);
    let label = built(&spare, &labels);
    assert_eq!(
        spare.on_listen(&label, false),
        Listen::Removed {
            claimed: false,
            disabled_now: true
        }
    );
}

// ── role · adoption number (I26) ──

#[test]
fn the_adoption_number_is_reported_only_while_the_reveal_is_pending() {
    let (spare, _) = fresh();
    let claim = claimed(&spare, &Labels::default());
    assert_eq!(spare.window_role(&claim.label, || true), WindowRole::Spare);
    assert_eq!(spare.reveal_generation(&claim.label), None);
    adopt(&spare, &claim);
    assert_eq!(spare.window_role(&claim.label, || true), WindowRole::Model);
    assert_eq!(
        spare.reveal_generation(&claim.label),
        Some(claim.generation)
    );
    assert_eq!(
        spare.awaiting_reveal(),
        Some((claim.label.clone(), claim.generation))
    );
    assert_eq!(spare.reveal_generation("slot-popup-99"), None);
    spare.on_shown(&claim.label);
    assert_eq!(spare.reveal_generation(&claim.label), None);
}

// ── the answer of `window_role{adoptable}` (I26 · I28) ──

fn reply(role: WindowRole, generation: Option<u32>, close: bool) -> RoleAnswer {
    RoleAnswer {
        reply: WindowRoleReply { role, generation },
        close,
    }
}

#[test]
fn a_pool_window_that_could_not_listen_is_unknown_and_closed_without_asking_the_model() {
    let (spare, _) = fresh();
    let label = built(&spare, &Labels::default());
    let answer = spare.answer_role(&label, false, || {
        panic!("a removed window does not consult the model")
    });
    assert_eq!(answer, reply(WindowRole::Unknown, None, true));
    assert!(!spare.is_spare(&label));
    assert!(
        !spare.on_destroyed(&label, true),
        "that close's Destroyed does not build"
    );
}

#[test]
fn a_claimed_window_that_could_not_listen_is_unknown_even_if_the_model_has_it() {
    let (spare, gate) = fresh();
    let claim = claimed(&spare, &Labels::default());
    assert_eq!(
        spare.answer_role(&claim.label, false, || true),
        reply(WindowRole::Unknown, None, true)
    );
    assert!(!gate.is_held(&claim.label));
    assert_eq!(adopt(&spare, &claim), CommitOutcome::Stale);
}

#[test]
fn a_pool_window_that_listens_stays_spare() {
    let (spare, _) = fresh();
    let label = built(&spare, &Labels::default());
    assert_eq!(
        spare.answer_role(&label, true, || panic!(
            "a pool window does not consult the model"
        )),
        reply(WindowRole::Spare, None, false)
    );
    assert!(spare.is_spare(&label));
}

// A model window does not need this event — even if it could not set up listening, it is neither closed nor counted.
#[test]
fn a_model_window_is_model_whether_or_not_it_listens() {
    let (spare, _) = fresh();
    let labels = Labels::default();
    for adoptable in [true, false] {
        assert_eq!(
            spare.answer_role("main", adoptable, || true),
            reply(WindowRole::Model, None, false)
        );
        assert_eq!(
            spare.answer_role("slot-popup-9", adoptable, || false),
            reply(WindowRole::Unknown, None, false)
        );
    }
    for _ in 0..3 {
        spare.answer_role("main", false, || true);
    }
    built(&spare, &labels);
    assert!(
        spare.claim().claim.is_some(),
        "a window outside the pool is not counted as a failure"
    );
}

// A page that missed the adoption event (late mount · reload) receives that number as the answer while waiting to be shown — even if it could not set up listening.
#[test]
fn an_adopted_window_awaiting_its_reveal_gets_its_adoption_number() {
    let (spare, _) = fresh();
    let claim = claimed(&spare, &Labels::default());
    adopt(&spare, &claim);
    for adoptable in [true, false] {
        assert_eq!(
            spare.answer_role(&claim.label, adoptable, || true),
            reply(WindowRole::Model, Some(claim.generation), false)
        );
    }
    spare.on_shown(&claim.label);
    assert_eq!(
        spare.answer_role(&claim.label, true, || true),
        reply(WindowRole::Model, None, false)
    );
}

#[test]
fn the_role_answer_asks_the_model_with_the_pool_unlocked() {
    let (spare, _) = fresh();
    let answer = spare.answer_role("main", true, || {
        assert!(
            spare.pool.try_lock().is_ok(),
            "does not ask while holding the pool lock"
        );
        true
    });
    assert_eq!(answer, reply(WindowRole::Model, None, false));
}

// ── an unexpected `Destroyed` ──

#[test]
fn a_spare_lost_in_any_state_is_rebuilt_unless_exiting() {
    for exiting in [false, true] {
        let stop = |spare: &SpareState| {
            if exiting {
                spare.begin_exit();
            }
        };
        // built
        let (spare, _) = fresh();
        let label = built(&spare, &Labels::default());
        stop(&spare);
        assert_eq!(spare.on_destroyed(&label, true), !exiting);
        assert!(!spare.is_spare(&label));
        // handed over
        let (spare, _) = fresh();
        let claim = claimed(&spare, &Labels::default());
        stop(&spare);
        assert_eq!(spare.on_destroyed(&claim.label, true), !exiting);
        // closing
        let (spare, _) = fresh();
        let claim = claimed(&spare, &Labels::default());
        let layout = LayoutState::new();
        let _ = spare.commit(&layout, &claim, &FakePort::new(&spare, &layout));
        stop(&spare);
        assert_eq!(spare.on_destroyed(&claim.label, true), !exiting);
        // being built
        let (spare, _) = fresh();
        let labels = Arc::new(Labels::default());
        let building = HeldBuild::start(&spare, &labels, Ok(()));
        stop(&spare);
        assert_eq!(spare.on_destroyed(&building.label, true), !exiting);
        building.finish();
    }
    let (spare, _) = fresh();
    assert!(
        !spare.on_destroyed("main", true),
        "a window unrelated to the pool"
    );
}

// ADR-0447: with no UI (unloading, absent, failed) a lost spare leaves the pool with no rebuild and no "rebuilding" WARN.
#[test]
fn a_spare_lost_with_no_ui_is_removed_without_a_rebuild_or_a_warn() {
    for ui_present in [false, true] {
        let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
        crate::daemon_client::link::test_log::capture(lines.clone(), || {
            // built
            let (spare, _) = fresh();
            let label = built(&spare, &Labels::default());
            assert_eq!(spare.on_destroyed(&label, ui_present), ui_present, "built");
            assert!(!spare.is_spare(&label));
            // handed over
            let (spare, _) = fresh();
            let claim = claimed(&spare, &Labels::default());
            assert_eq!(
                spare.on_destroyed(&claim.label, ui_present),
                ui_present,
                "handed over"
            );
            assert!(!spare.is_spare(&claim.label));
            // closing
            let (spare, _) = fresh();
            let claim = claimed(&spare, &Labels::default());
            let layout = LayoutState::new();
            let _ = spare.commit(&layout, &claim, &FakePort::new(&spare, &layout));
            assert_eq!(
                spare.on_destroyed(&claim.label, ui_present),
                ui_present,
                "closing"
            );
            assert!(!spare.is_spare(&claim.label));
            // being built
            let (spare, _) = fresh();
            let labels = Arc::new(Labels::default());
            let building = HeldBuild::start(&spare, &labels, Ok(()));
            assert_eq!(
                spare.on_destroyed(&building.label, ui_present),
                ui_present,
                "being built"
            );
            assert!(!spare.is_spare(&building.label));
            building.finish();
            // adopted, awaiting its show
            let (spare, _) = fresh();
            let claim = claimed(&spare, &Labels::default());
            adopt(&spare, &claim);
            assert_eq!(
                spare.on_destroyed(&claim.label, ui_present),
                ui_present,
                "adopted"
            );
            assert_eq!(
                spare.awaiting_reveal(),
                None,
                "the show wait ends either way"
            );
        });
        let lines = lines.lock().unwrap();
        let count = |level: &str, text: &str| {
            lines
                .iter()
                .filter(|l| l.starts_with(&format!("level={level} ")) && l.contains(text))
                .count()
        };
        // Built, handed over and being built are the three that would rebuild; closing and adopted log DEBUG either way.
        assert_eq!(
            (count("WARN", "vanished"), count("DEBUG", "UI not present")),
            if ui_present { (3, 0) } else { (0, 3) },
            "ui_present={ui_present}: {lines:?}"
        );
    }
}

// ── window role · receiving measurements ──

#[test]
fn the_exit_mark_stays_once_set() {
    let (spare, _) = fresh();
    assert!(!spare.exiting());
    spare.begin_exit();
    spare.begin_exit();
    assert!(spare.exiting());
}

#[test]
fn a_pool_window_is_spare_without_asking_the_model() {
    let (spare, _) = fresh();
    let label = built(&spare, &Labels::default());
    let role = spare.window_role(&label, || {
        panic!("a pool window does not consult the model");
    });
    assert_eq!(role, WindowRole::Spare);
}

#[test]
fn a_window_outside_the_pool_is_model_or_unknown() {
    let (spare, _) = fresh();
    assert_eq!(spare.window_role("main", || true), WindowRole::Model);
    assert_eq!(
        spare.window_role("slot-popup-9", || false),
        WindowRole::Unknown
    );
}

#[test]
fn the_model_question_runs_with_the_pool_unlocked() {
    let (spare, _) = fresh();
    let role = spare.window_role("main", || {
        assert!(
            spare.pool.try_lock().is_ok(),
            "does not ask while holding the pool lock"
        );
        true
    });
    assert_eq!(role, WindowRole::Model);
}

#[test]
fn a_report_for_a_window_outside_the_pool_goes_to_the_model() {
    let (spare, _) = fresh();
    let (layout, view) = model_with("slot-popup-7");
    spare
        .report_canvas(&layout, "slot-popup-7", 640, 480)
        .unwrap();
    spare
        .report_metrics(&layout, "slot-popup-7", metrics(40))
        .unwrap();
    assert_eq!(
        model_measures(&layout, view),
        Some((CanvasPx { w: 640, h: 480 }, metrics(40)))
    );
    assert!(spare
        .report_canvas(&layout, "slot-popup-8", 640, 480)
        .is_err());
}
