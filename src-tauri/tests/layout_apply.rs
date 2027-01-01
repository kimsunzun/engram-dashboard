//! Integration test of the layout apply service (`layout::apply`) — zero windows · daemon · Tauri (ADR-0012).
//! Lives in `tests/` because it measures wiring that needs a real socket / `AppHandle`, so the harness cuts those with ports; pure units go in `#[cfg(test)]` beside the module (run with
// hangul-ok-begin
//! `--test lib_unit`, ADR-0174, `.claude/skill-bindings/qa.md` 「모듈별 명령」), wiring goes here.
// hangul-ok-end
//! Run: `cargo test -p engram-dashboard --test layout_apply`, without `-- --test-threads=4`
// hangul-ok-begin
//! (no child process; rule = `.claude/skill-bindings/qa.md` 「모듈별 명령」). CI runs it with the package's other targets (`rust-shell` in `.github/workflows/ci.yml`).
// hangul-ok-end
//! Label issuing uses the real `PopupCounter` (only a probe shell around it) and subscription resync the real `OutputRouter` — fakes would verify the fake, not label monotonicity · routing. The other three ports (notification · OS window · spawn) are recording fakes.
//!
//! ## Lock position probe
//! The invariant is which port is called inside the lock and which outside; counting calls cannot catch a moved position. Each fake port checks `try_lock` at the place it is called:
//! - `LayoutEvents` · `WindowHost` · `LabelSource` · `AgentSpawner` → not `WouldBlock` (outside the lock; a poisoned lock counts as outside). `WindowHost::close` inside the lock is a production commit deadlock (`w.destroy()` → `Destroyed` → re-acquiring the lock).
//! - `SubscriptionSync::resync` → `is_err()` (inside the lock); outside brings back the F1/F2 stale-unsubscribe defect.
//!
//! `try_lock` gives `WouldBlock` without blocking even when the same thread holds the lock, so this needs no threads or timing — but it presumes a single-threaded test (another thread holding the lock could pass `is_err()` falsely). The real Tauri adapter needs a window (GUI measurement).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, TryLockError};
use std::time::Duration;

use engram_dashboard_command::ErrorCode;
use engram_dashboard_lib::layout::SpawnChoice;
use uuid::Uuid;

use engram_dashboard_lib::commands::reference_graph::open_refusal;
use engram_dashboard_lib::layout::apply::{
    self, AgentSpawner, DockDest, DockOutcome, DockRequest, LabelSource, LayoutEvents, MoveFailed,
    MoveStep, NewWindow, NotOpened, OpenTerminalError, SpareClaim, SpawnRefusal, SpawnedAgent,
    SubscriptionSync, TabBarSpot, TargetDest, TargetDockError, TargetDockRequest, TargetError,
    TerminalAsk, TerminalHost, TerminalPlace, WindowHost, WindowPlace, WindowTabsPayload,
    ONE_WINDOW, TELL_AGAIN_AFTER,
};
use engram_dashboard_lib::layout::bands::{attach_share, PointCss, SizeCss};
use engram_dashboard_lib::layout::dock::{DockAnchor, DockSide, DOCK_NEW_SHARE};
use engram_dashboard_lib::layout::geometry::{Insets, PxRect};
use engram_dashboard_lib::layout::labels::{popup_label, PopupCounter};
use engram_dashboard_lib::layout::manager::{DockError, DockMove, DockTo, FocusPolicy};
use engram_dashboard_lib::layout::rows::{rows_of_views, LayoutRow, RowFilter, SlotKind};
use engram_dashboard_lib::layout::settings_window::SETTINGS_WINDOW_SIZE;
use engram_dashboard_lib::layout::target::{
    self as target, LocateError, Located, Target, TargetBy,
};
use engram_dashboard_lib::layout::terminals::CloseScope;
use engram_dashboard_lib::layout::window_ctl::{
    self, Activation, Applied, CloseOutcome, HideOrigin, OsWindowState, ShowAll, UnloadAll,
    WindowAction, WindowControl,
};
use engram_dashboard_lib::layout::zoom::{self, Zoom};
use engram_dashboard_lib::layout::{
    tree, LayoutError, LayoutNode, LayoutState, SlotContent, SpatialToken, SplitDir,
    SplitRatioOutcome, UiMetrics, ViewManager, ViewSnapshot, WindowBounds, WindowPlacement,
    MAIN_WINDOW_LABEL,
};
use engram_dashboard_lib::output_router::{cleanup_window_core, DropCause, OutputRouter};
use engram_dashboard_lib::tab_drop::plan::{
    self as drop_plan, InputNow, PhysPoint, Plan, SourceFrame, TopAt,
};
use engram_dashboard_lib::tab_drop::wire::{DropAnchor, DropTo, NewWindowBy, TabDrop};
use engram_dashboard_lib::terminals::Terminals;
use engram_dashboard_lib::ui_text::Lang;
use engram_dashboard_protocol::{ShellKind, TerminalId, TerminalInfo, TerminalState};

// ── lock position probe ───────────────────────────────────────────────────────

struct Probe(LayoutState);

impl Probe {
    fn new(state: &LayoutState) -> Self {
        Probe(state.clone())
    }

    fn assert_outside(&self, who: &str) {
        assert!(
            !matches!(self.0 .0.try_lock(), Err(TryLockError::WouldBlock)),
            "{who} must be called after the lock is dropped (inside the lock, window destroy · emit deadlocks or re-enters)"
        );
    }

    fn assert_inside(&self, who: &str) {
        assert!(
            self.0 .0.try_lock().is_err(),
            "{who} must be called while holding the lock (outside it, a re-add between computation and firing releases a stale one — F1/F2)"
        );
    }
}

// ── fake ports ────────────────────────────────────────────────────────────────

/// Order across the window port and the notification port (one shared record; TRD S21-slot-docking §8-1 ⑬). Window port: `"open:<label>"` · `"open_at:<label>"` · `"close:<label>"` · `"place:<label>"` · prewarm `"claim:<label>"` (only when handed over) · `"committed:<label>"` · `"release:<label>"`; notification: `"layout"` · `"tabs:<label>"`.
#[derive(Clone, Default)]
struct Journal(Arc<Mutex<Vec<String>>>);

impl Journal {
    fn note(&self, entry: String) {
        self.0.lock().unwrap().push(entry);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

struct Recorder {
    probe: Probe,
    layout: Mutex<Vec<ViewSnapshot>>,
    tabs: Mutex<Vec<WindowTabsPayload>>,
    order: Mutex<Vec<&'static str>>,
    journal: Journal,
    /// Runs once outside the lock at the first tab notification — another path changed the model after the new window entered it, before the commit.
    on_tabs: Mutex<Option<DuringOpen>>,
}

impl Recorder {
    fn new(state: &LayoutState, journal: Journal) -> Self {
        Recorder {
            probe: Probe::new(state),
            layout: Mutex::new(Vec::new()),
            tabs: Mutex::new(Vec::new()),
            order: Mutex::new(Vec::new()),
            journal,
            on_tabs: Mutex::new(None),
        }
    }

    fn take_order(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.order.lock().unwrap())
    }
}

impl LayoutEvents for Recorder {
    fn layout_updated(&self, snapshot: &ViewSnapshot) {
        self.probe.assert_outside("LayoutEvents::layout_updated");
        self.layout.lock().unwrap().push(snapshot.clone());
        self.order.lock().unwrap().push("layout");
        self.journal.note("layout".to_string());
    }

    fn window_tabs_updated(&self, tabs: &WindowTabsPayload) {
        self.probe
            .assert_outside("LayoutEvents::window_tabs_updated");
        self.tabs.lock().unwrap().push(tabs.clone());
        self.order.lock().unwrap().push("tabs");
        self.journal.note(format!("tabs:{}", tabs.label));
        if let Some(hook) = self.on_tabs.lock().unwrap().take() {
            hook(&self.probe.0);
        }
    }
}

struct Subs {
    probe: Probe,
    router: OutputRouter,
    resyncs: AtomicUsize,
    unsubscribed: Mutex<Vec<Uuid>>,
}

impl Subs {
    fn new(state: &LayoutState) -> Self {
        Subs {
            probe: Probe::new(state),
            router: OutputRouter::new(),
            resyncs: AtomicUsize::new(0),
            unsubscribed: Mutex::new(Vec::new()),
        }
    }
}

impl SubscriptionSync for Subs {
    fn resync(&self, mgr: &mut ViewManager) {
        self.probe.assert_inside("SubscriptionSync::resync");
        self.resyncs.fetch_add(1, Ordering::Relaxed);
        mgr.note_closed_terminals();
        let delta = self.router.rebuild(mgr);
        self.unsubscribed
            .lock()
            .unwrap()
            .extend(delta.to_unsubscribe);
    }
}

/// Interjection `open` calls once outside the lock — another command changed the model during the window build (phase B). `move_window`'s `during_move` has the same shape.
type DuringOpen = Box<dyn FnOnce(&LayoutState) + Send>;

struct Host {
    probe: Probe,
    fail_open: bool,
    opened: Mutex<Vec<String>>,
    closed: Mutex<Vec<String>>,
    placed: Mutex<Vec<String>>,
    during_open: Mutex<Option<DuringOpen>>,
    /// Runs once at the next `is_open` — a write slipping into phase B of a move into an existing window.
    during_is_open: Mutex<Option<DuringOpen>>,
    opened_at: Mutex<Vec<(String, WindowPlace, bool)>>,
    /// The percentage given with each `open` · `open_at`.
    zoomed: Mutex<Vec<u32>>,
    moves: Mutex<Vec<(String, WindowPlace)>>,
    steps: Mutex<Vec<MoveStep>>,
    fail_steps: Mutex<Vec<MoveStep>>,
    /// Runs once outside the lock before `move_window` calls the setters — another path changed the source while moving.
    during_move: Mutex<Option<DuringOpen>>,
    journal: Journal,
    /// Label of the hidden prewarmed window to hand over (empties on handover, returns on take-back; TRD S21-slot-docking §8-1 ⑬). The pool state machine is not imitated — only call order and the claim ticket.
    spare: Mutex<Option<String>>,
    /// Claim ticket currently handed over — commit · take-back must return an equal one exactly once.
    claimed: Mutex<Option<SpareClaim>>,
    claims_asked: AtomicUsize,
    generation: AtomicU32,
    /// Label the test removed from the model between entering it and the commit — `record_placement` does not require a model entry.
    vanished: Mutex<Vec<String>>,
    /// If true, `close` only records — a window removed from the model while its OS window remains (TRD S26-window-chrome §2-3).
    close_does_nothing: AtomicBool,
    /// No UI exists — as the real port: `require_ui` · `open` · `open_at` · `move_window` refuse with [`NO_UI`] and `claim_spare` asks no pool. Each refusal is journaled as `refused:<method>`.
    no_ui: AtomicBool,
    /// As a phone's port: `can_open` is false and `open` · `open_at` refuse with [`ONE_WINDOW`], journaled as `refused:<method>`.
    one_window: AtomicBool,
    /// What `place_over` answers, and what it was asked.
    over: Mutex<Option<WindowPlace>>,
    asked_over: Mutex<Vec<AskedOver>>,
    /// The places `on_a_monitor` denies.
    off_monitors: Mutex<Vec<WindowBounds>>,
}

type AskedOver = (Option<String>, Option<WindowBounds>, (f64, f64));

/// The refusal text this fake port answers with no UI.
const NO_UI: &str =
    "the Engram UI is not open (test port) — open it with window.showAll, then retry";

impl Host {
    fn new(state: &LayoutState, fail_open: bool, journal: Journal) -> Self {
        Host {
            probe: Probe::new(state),
            journal,
            fail_open,
            opened: Mutex::new(Vec::new()),
            closed: Mutex::new(Vec::new()),
            placed: Mutex::new(Vec::new()),
            during_open: Mutex::new(None),
            during_is_open: Mutex::new(None),
            opened_at: Mutex::new(Vec::new()),
            zoomed: Mutex::new(Vec::new()),
            moves: Mutex::new(Vec::new()),
            steps: Mutex::new(Vec::new()),
            fail_steps: Mutex::new(Vec::new()),
            during_move: Mutex::new(None),
            spare: Mutex::new(None),
            claimed: Mutex::new(None),
            claims_asked: AtomicUsize::new(0),
            generation: AtomicU32::new(0),
            vanished: Mutex::new(Vec::new()),
            close_does_nothing: AtomicBool::new(false),
            no_ui: AtomicBool::new(false),
            one_window: AtomicBool::new(false),
            over: Mutex::new(None),
            asked_over: Mutex::new(Vec::new()),
            off_monitors: Mutex::new(Vec::new()),
        }
    }

    fn ui(&self, method: &str) -> Result<(), String> {
        if !self.no_ui.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.journal.note(format!("refused:{method}"));
        Err(NO_UI.to_string())
    }

    fn windows(&self, method: &str) -> Result<(), String> {
        if !self.one_window.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.journal.note(format!("refused:{method}"));
        Err(ONE_WINDOW.to_string())
    }

    // Blows up if the same claim ticket or a different one is received.
    fn take_claim(&self, claim: &SpareClaim, who: &str) {
        let held = self.claimed.lock().unwrap().take();
        assert_eq!(
            held.as_ref(),
            Some(claim),
            "{who} must receive the handed-over entrust ticket as is, exactly once"
        );
    }

    fn opening(&self, kind: &str, label: &str) -> Result<(), String> {
        assert!(
            !self.probe.0 .0.lock().unwrap().windows.contains_key(label),
            "{kind}({label}) must be called before the window enters the model"
        );
        self.journal.note(format!("{kind}:{label}"));
        if let Some(hook) = self.during_open.lock().unwrap().take() {
            hook(&self.probe.0);
        }
        self.opened.lock().unwrap().push(label.to_string());
        if self.fail_open {
            // Port contract: if the handed-over prewarmed window could not be dropped, it withdraws that window and gives `Err`.
            let mut claimed = self.claimed.lock().unwrap();
            if claimed.as_ref().is_some_and(|c| c.label == label) {
                *claimed = None;
            }
            return Err("window creation failed (test)".to_string());
        }
        Ok(())
    }

    fn fail_step(&self, step: MoveStep) {
        self.fail_steps.lock().unwrap().push(step);
    }

    fn steps(&self) -> Vec<MoveStep> {
        self.steps.lock().unwrap().clone()
    }

    fn setter(&self, step: MoveStep) -> Result<(), MoveFailed> {
        self.steps.lock().unwrap().push(step);
        if self.fail_steps.lock().unwrap().contains(&step) {
            return Err(MoveFailed {
                step,
                error: format!("{step:?} setter failed (test)"),
            });
        }
        Ok(())
    }
}

impl WindowHost for Host {
    fn can_open(&self) -> bool {
        self.probe.assert_outside("WindowHost::can_open");
        !self.one_window.load(Ordering::Relaxed)
    }

    // Must come before entering the model: all three new-window places open the window first (TRD S21-slot-docking §3-9 · ADR-0299).
    fn open(&self, label: &str, zoom: Zoom) -> Result<(), String> {
        self.probe.assert_outside("WindowHost::open");
        self.ui("open")?;
        self.windows("open")?;
        self.zoomed.lock().unwrap().push(zoom.percent());
        self.opening("open", label)
    }

    fn open_at(
        &self,
        label: &str,
        at: &WindowPlace,
        activate: bool,
        zoom: Zoom,
    ) -> Result<(), String> {
        self.probe.assert_outside("WindowHost::open_at");
        self.ui("open_at")?;
        self.windows("open_at")?;
        self.zoomed.lock().unwrap().push(zoom.percent());
        self.opened_at
            .lock()
            .unwrap()
            .push((label.to_string(), *at, activate));
        self.opening("open_at", label)
    }

    fn claim_spare(&self) -> Option<SpareClaim> {
        self.probe.assert_outside("WindowHost::claim_spare");
        self.ui("claim_spare").ok()?;
        self.claims_asked.fetch_add(1, Ordering::Relaxed);
        let label = self.spare.lock().unwrap().take()?;
        let claim = SpareClaim {
            label: label.clone(),
            generation: self.generation.fetch_add(1, Ordering::Relaxed) + 1,
        };
        *self.claimed.lock().unwrap() = Some(claim.clone());
        self.journal.note(format!("claim:{label}"));
        Some(claim)
    }

    fn committed(&self, claim: &SpareClaim) {
        self.probe.assert_outside("WindowHost::committed");
        self.take_claim(claim, "committed");
        self.journal.note(format!("committed:{}", claim.label));
    }

    fn release_spare(&self, claim: &SpareClaim) {
        self.probe.assert_outside("WindowHost::release_spare");
        self.take_claim(claim, "release_spare");
        self.journal.note(format!("release:{}", claim.label));
        *self.spare.lock().unwrap() = Some(claim.label.clone());
    }

    // Contract = port docs: position → size, stops at the first failure; an empty field skips that step.
    fn move_window(&self, label: &str, at: &WindowPlace) -> Result<(), MoveFailed> {
        self.probe.assert_outside("WindowHost::move_window");
        self.ui("move_window").map_err(|error| MoveFailed {
            step: MoveStep::Position,
            error,
        })?;
        self.moves.lock().unwrap().push((label.to_string(), *at));
        if let Some(hook) = self.during_move.lock().unwrap().take() {
            hook(&self.probe.0);
        }
        if at.pos.is_some() {
            self.setter(MoveStep::Position)?;
        }
        if at.size.is_some() {
            self.setter(MoveStep::Size)?;
        }
        Ok(())
    }

    fn close(&self, label: &str) {
        self.probe.assert_outside("WindowHost::close");
        self.journal.note(format!("close:{label}"));
        if self.close_does_nothing.load(Ordering::Relaxed) {
            return;
        }
        self.closed.lock().unwrap().push(label.to_string());
    }

    fn place_over(
        &self,
        over: Option<&str>,
        normal: Option<WindowBounds>,
        size: (f64, f64),
    ) -> Option<WindowPlace> {
        self.probe.assert_outside("WindowHost::place_over");
        self.asked_over
            .lock()
            .unwrap()
            .push((over.map(str::to_string), normal, size));
        *self.over.lock().unwrap()
    }

    fn on_a_monitor(&self, normal: WindowBounds) -> bool {
        self.probe.assert_outside("WindowHost::on_a_monitor");
        !self.off_monitors.lock().unwrap().contains(&normal)
    }

    // Must come after entering the model: production writes the placement into that label's model entry, so calling first discards the first placement.
    fn record_placement(&self, label: &str) {
        self.probe.assert_outside("WindowHost::record_placement");
        assert!(
            self.probe.0 .0.lock().unwrap().windows.contains_key(label)
                || self.vanished.lock().unwrap().iter().any(|l| l == label),
            "record_placement({label}) must be called after the window enters the model"
        );
        self.journal.note(format!("place:{label}"));
        self.placed.lock().unwrap().push(label.to_string());
    }

    fn apply_zoom(&self, label: &str) {
        self.probe.assert_outside("WindowHost::apply_zoom");
        self.journal.note(format!("zoom:{label}"));
    }

    // True for main (a static config window this fake never opened but always up in the real app; returning a popup slot to main uses it); otherwise only windows this fake opened and did not close.
    fn is_open(&self, label: &str) -> bool {
        self.probe.assert_outside("WindowHost::is_open");
        if let Some(hook) = self.during_is_open.lock().unwrap().take() {
            hook(&self.probe.0);
        }
        label == MAIN_WINDOW_LABEL
            || (self.opened.lock().unwrap().iter().any(|l| l == label)
                && !self.closed.lock().unwrap().iter().any(|l| l == label))
    }

    fn require_ui(&self) -> Result<(), String> {
        self.probe.assert_outside("WindowHost::require_ui");
        self.ui("require_ui")
    }
}

// Wraps the real issuer rather than replacing it: the inner one keeps label monotonicity and this shell only adds a view of the call position. Today's implementation is pure, so only this probe pins that place — a state-touching one would deadlock with `Destroyed → cleanup_popup_window → state.0.lock()`.
struct Labels {
    probe: Probe,
    inner: PopupCounter,
}

impl LabelSource for Labels {
    fn next_label(&self) -> String {
        self.probe.assert_outside("LabelSource::next_label");
        LabelSource::next_label(&self.inner)
    }
}

struct Spawner {
    probe: Probe,
    reply: Result<SpawnedAgent, SpawnRefusal>,
    calls: AtomicUsize,
    cwds: Mutex<Vec<String>>,
    /// Did the chosen backend reach the port — the call count alone cannot tell.
    backends: Mutex<Vec<Option<SpawnChoice>>>,
    during: Mutex<Option<DuringOpen>>,
}

impl Spawner {
    fn ok(state: &LayoutState, agent: Uuid) -> Self {
        Spawner::new(
            state,
            Ok(SpawnedAgent {
                id: agent.to_string(),
                notices: Vec::new(),
                runtime: None,
                notice_token: None,
                notices_changed: false,
            }),
        )
    }

    fn failing(state: &LayoutState) -> Self {
        Spawner::new(
            state,
            Err("spawn failed: daemon refused".to_string().into()),
        )
    }

    fn new(state: &LayoutState, reply: Result<SpawnedAgent, SpawnRefusal>) -> Self {
        Spawner {
            probe: Probe::new(state),
            reply,
            calls: AtomicUsize::new(0),
            cwds: Mutex::new(Vec::new()),
            backends: Mutex::new(Vec::new()),
            during: Mutex::new(None),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl AgentSpawner for Spawner {
    fn spawn_by_cwd<'a>(
        &'a self,
        cwd: String,
        backend: Option<SpawnChoice>,
    ) -> Pin<Box<dyn Future<Output = Result<SpawnedAgent, SpawnRefusal>> + Send + 'a>> {
        Box::pin(async move {
            // An await inside the lock would make the command future lose `Send` and not compile; this probe checks the same wall as the sibling port.
            self.probe.assert_outside("AgentSpawner::spawn_by_cwd");
            if let Some(hook) = self.during.lock().unwrap().take() {
                hook(&self.probe.0);
            }
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.cwds.lock().unwrap().push(cwd);
            self.backends.lock().unwrap().push(backend);
            self.reply.clone()
        })
    }
}

// ── harness ───────────────────────────────────────────────────────────────────

struct World {
    state: LayoutState,
    subs: Subs,
    ev: Recorder,
    host: Host,
    // Real issuer (probe wrapped): the prefix `slot-popup-` pairs with the capabilities/popup.json glob; monotonicity prevents a closed-label re-build error.
    labels: Labels,
    journal: Journal,
}

impl World {
    fn new() -> Self {
        World::build(false)
    }

    fn failing_host() -> Self {
        World::build(true)
    }

    fn build(fail_open: bool) -> Self {
        LazyLock::force(&ASK_ALWAYS);
        let state = LayoutState::new();
        let journal = Journal::default();
        World {
            subs: Subs::new(&state),
            ev: Recorder::new(&state, journal.clone()),
            host: Host::new(&state, fail_open, journal.clone()),
            labels: Labels {
                probe: Probe::new(&state),
                inner: PopupCounter::default(),
            },
            journal,
            state,
        }
    }

    fn main_active(&self) -> Uuid {
        apply::list_tabs(&self.state, MAIN_WINDOW_LABEL)
            .expect("the main window always exists")
            .active
    }

    fn snapshot(&self, view: Uuid) -> ViewSnapshot {
        apply::get_view(&self.state, view).expect("view exists")
    }

    fn slots(&self, view: Uuid) -> Vec<Uuid> {
        self.snapshot(view)
            .slot_spatial
            .iter()
            .map(|s| s.slot_id)
            .collect()
    }

    fn empty_slot(&self, view: Uuid) -> Uuid {
        tree::first_empty_slot_id(&self.snapshot(view).layout).expect("an empty slot exists")
    }

    fn resyncs(&self) -> usize {
        self.subs.resyncs.load(Ordering::Relaxed)
    }

    fn layout_events(&self) -> usize {
        self.ev.layout.lock().unwrap().len()
    }

    fn tab_events(&self) -> usize {
        self.ev.tabs.lock().unwrap().len()
    }

    fn last_tabs(&self) -> WindowTabsPayload {
        self.ev
            .tabs
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("tab notification")
    }

    fn unsubscribed(&self) -> Vec<Uuid> {
        self.subs.unsubscribed.lock().unwrap().clone()
    }

    fn popup(&self) -> String {
        apply::create_window(&self.state, &self.subs, &self.ev, &self.host, &self.labels)
            .expect("window creation")
            .window
    }

    // One hidden prewarmed window for the port to hand over; takes a label from the issuer as in production. Returns that label.
    fn prewarm(&self) -> String {
        let label = LabelSource::next_label(&self.labels.inner);
        *self.host.spare.lock().unwrap() = Some(label.clone());
        label
    }

    fn claim_outstanding(&self) -> bool {
        self.host.claimed.lock().unwrap().is_some()
    }

    fn claims_asked(&self) -> usize {
        self.host.claims_asked.load(Ordering::Relaxed)
    }

    // A path that opens no new window must not ask for a prewarmed one — an unfinished handover blocks the one-field pool (TRD S21-slot-docking §3-9 I27). `asked` = asks before the call.
    fn assert_spare_not_asked(&self, spare: &str, asked: usize) {
        assert_eq!(
            self.claims_asked(),
            asked,
            "a path that is not a new window asked for a prewarmed window"
        );
        assert_eq!(
            self.host.spare.lock().unwrap().as_deref(),
            Some(spare),
            "the prewarmed window stays without being handed over"
        );
    }
}

fn poison(state: &LayoutState) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = state.0.lock().unwrap();
        panic!("lock poisoned (test)");
    }));
    assert!(state.0.is_poisoned());
}

// ── verifying the probe itself ────────────────────────────────────────────────

// Evidence the probe bites both ways. The "outside" probe was verified by moving service code inside the lock and watching it fail (WindowHost · LayoutEvents); for the "inside" probe no compilable counterexample exists (`resync` takes `&mut ViewManager`, so the type already guards it), so this proves the probe is not a dead assertion — what remains is catching the port shape changing (e.g. an owned snapshot callable without a guard).
#[test]
fn probe_fires_on_both_sides_of_the_lock() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let state = LayoutState::new();
    let probe = Probe::new(&state);

    probe.assert_outside("lock not held");
    assert!(
        catch_unwind(AssertUnwindSafe(|| probe.assert_inside("false claim"))).is_err(),
        "claiming 「inside」 while the lock is not held must make the probe blow up"
    );

    let guard = state.0.lock().unwrap();
    probe.assert_inside("lock held");
    assert!(
        catch_unwind(AssertUnwindSafe(|| probe.assert_outside("false claim"))).is_err(),
        "claiming 「outside」 while the lock is held must make the probe blow up"
    );
    drop(guard);
}

// Pin that the fake imitates the port contract (moving stops at the first failure; an empty field is skipped) — docking tests rely on its step record · failure planting.
#[test]
fn the_fake_window_host_keeps_the_port_contract() {
    let w = World::new();
    let label = w.popup();
    let at = WindowPlace {
        pos: Some((10, 20)),
        size: Some((300.0, 200.0)),
    };

    w.host.fail_step(MoveStep::Position);
    let err = w.host.move_window(&label, &at).unwrap_err();
    assert_eq!(err.step, MoveStep::Position);
    assert_eq!(
        w.host.steps(),
        [MoveStep::Position],
        "the size step is not called after the first failure"
    );
    let size_only = WindowPlace {
        pos: None,
        size: Some((300.0, 200.0)),
    };
    *w.host.during_move.lock().unwrap() = Some(Box::new(|state: &LayoutState| {
        assert!(
            state.0.try_lock().is_ok(),
            "the interjection is outside the lock"
        );
    }));
    w.host.move_window(&label, &size_only).unwrap();
    assert_eq!(
        w.host.steps()[1..],
        [MoveStep::Size],
        "an empty field skips that step"
    );
    assert_eq!(w.host.moves.lock().unwrap().len(), 2);

    w.host
        .open_at("slot-popup-99", &at, false, Zoom::default())
        .unwrap();
    assert!(
        w.host.is_open("slot-popup-99"),
        "open_at also counts as an opened window"
    );
    assert_eq!(
        w.host.opened_at.lock().unwrap().last(),
        Some(&("slot-popup-99".to_string(), at, false))
    );
}

// ── create_tab ───────────────────────────────────────────────────────────────

#[test]
fn create_tab_adds_tab_and_notifies() {
    let w = World::new();
    let id = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();

    let tabs = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(tabs.active, id, "the new tab is active");
    assert_eq!(tabs.tabs.len(), 2);
    assert_eq!(w.layout_events(), 1);
    assert_eq!(w.tab_events(), 1);
    assert_eq!(w.resyncs(), 1);
}

#[test]
fn create_tab_unknown_window_is_err_without_notify() {
    let w = World::new();
    let err = apply::create_tab(&w.state, &w.subs, &w.ev, "no-such", None).unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
    assert_eq!(w.layout_events(), 0);
    assert_eq!(w.tab_events(), 0);
    assert_eq!(w.resyncs(), 0, "mutation failure = no re-sync");
}

// ── create_window ────────────────────────────────────────────────────────────

#[test]
fn create_window_registers_model_and_opens_os_window() {
    let w = World::new();
    let version = w.version();
    let label = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
        .unwrap()
        .window;

    assert_eq!(&*w.host.opened.lock().unwrap(), &[label.clone()]);
    assert_eq!(
        &*w.host.placed.lock().unwrap(),
        &[label.clone()],
        "first place record once"
    );
    assert!(apply::list_windows(&w.state).unwrap().contains(&label));
    assert_eq!(
        apply::list_tabs(&w.state, &label).unwrap().tabs.len(),
        1,
        "one empty tab"
    );
    // One tab list of a new window — material for the OS title (TRD S26-window-chrome §2-4 ② · §4-4). The web pulls the layout at mount.
    assert_eq!(w.layout_events(), 0);
    assert_eq!(w.tab_events(), 1);
    let notified = w.last_tabs();
    assert_eq!(notified, apply::list_tabs(&w.state, &label).unwrap());
    assert_eq!(notified.title, "Empty slot - Engram:2");
    assert!(notified.version > version, "notified with a new version");
}

// TRD S21-slot-docking §8-1 ⑬ — fresh-build order: `open` → into the model → tab notification → `record_placement`. Opening before entering the model is measured by the fake `open`; the rejected-put branch (tombstone) is measured by the `pc::windows::popout` unit test (the tombstone setter is not reachable from this crate).
#[test]
fn create_window_opens_then_inserts_then_records_the_placement() {
    let w = World::new();
    *w.host.during_open.lock().unwrap() = Some(Box::new(|state: &LayoutState| {
        assert!(
            !state
                .0
                .lock()
                .unwrap()
                .windows
                .contains_key(&popup_label(1)),
            "while opening, the model does not know that window"
        );
    }));

    let label = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
        .unwrap()
        .window;

    assert_eq!(
        w.journal.take(),
        [
            format!("open:{label}"),
            format!("tabs:{label}"),
            format!("place:{label}")
        ]
    );
    assert_eq!(w.resyncs(), 1, "one insertion");
}

#[test]
fn create_window_open_failure_leaves_the_model_untouched() {
    let w = World::failing_host();
    let version = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    let err = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).unwrap_err();
    assert!(err.contains("window creation failed"), "err={err}");

    let label = w.host.opened.lock().unwrap()[0].clone();
    assert!(
        !apply::list_windows(&w.state).unwrap().contains(&label),
        "a window that failed to open does not enter the model — no ghost windows"
    );
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .version,
        version
    );
    assert_eq!(w.resyncs(), 0);
    assert_eq!(
        w.journal.take(),
        [format!("open:{label}")],
        "no close · no place record"
    );
}

// ── create_window: prewarmed window (TRD S21-slot-docking §8-1 ⑬ · ADR-0299) ──

#[test]
fn create_window_opens_the_prewarmed_window_inserts_then_commits_before_the_placement() {
    let w = World::new();
    let spare = w.prewarm();

    let label = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
        .unwrap()
        .window;

    assert_eq!(label, spare, "opens with the handed-over window's label");
    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{label}"),
            format!("open:{label}"),
            format!("tabs:{label}"),
            format!("committed:{label}"),
            format!("place:{label}"),
        ]
    );
    assert!(apply::list_windows(&w.state).unwrap().contains(&label));
    assert!(!w.claim_outstanding());
    let next = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
        .unwrap()
        .window;
    assert_eq!(
        next,
        popup_label(2),
        "with no window to hand over, the issuer's new label"
    );
}

// If the handed-over window's `open` is `Err`, the window port has already withdrawn that window — no commit, no take-back, and the model is unchanged.
#[test]
fn create_window_whose_prewarmed_window_fails_to_open_neither_commits_nor_releases() {
    let w = World::failing_host();
    let spare = w.prewarm();

    let err = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).unwrap_err();

    assert!(err.contains("window creation failed"), "err={err}");
    assert_eq!(
        w.journal.take(),
        [format!("claim:{spare}"), format!("open:{spare}")]
    );
    assert!(!apply::list_windows(&w.state).unwrap().contains(&spare));
    assert_eq!(w.resyncs(), 0);
}

// If putting into the model is rejected (a window of the same label stood in the model while opening), the handed-over window is not closed but taken back.
#[test]
fn create_window_insert_refusal_gives_the_prewarmed_window_back() {
    let w = World::new();
    let spare = w.prewarm();
    let taken = spare.clone();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state.0.lock().unwrap().create_window(&taken).unwrap();
    }));

    assert!(apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).is_err());

    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{spare}"),
            format!("open:{spare}"),
            format!("release:{spare}"),
        ],
        "no close · confirm · place record"
    );
    assert!(!w.claim_outstanding());
}

// Even if the lock is poisoned after opening and it cannot be put in, no opened window remains — a newly built window is closed, and a handed-over window is taken back.
#[test]
fn create_window_on_a_poisoned_lock_withdraws_the_window_it_opened() {
    for prewarmed in [false, true] {
        let w = World::new();
        let spare = prewarmed.then(|| w.prewarm());
        *w.host.during_open.lock().unwrap() = Some(Box::new(poison));

        assert!(apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).is_err());

        let journal = w.journal.take();
        let expected = match spare {
            Some(label) => vec![
                format!("claim:{label}"),
                format!("open:{label}"),
                format!("release:{label}"),
            ],
            None => vec![
                format!("open:{}", popup_label(1)),
                format!("close:{}", popup_label(1)),
            ],
        };
        assert_eq!(journal, expected, "prewarmed={prewarmed}");
        assert!(w.host.placed.lock().unwrap().is_empty());
    }
}

// Passes through the real `PopupCounter`: the prefix pairs with the capabilities/popup.json glob (another label skips the Destroyed cleanup gate and leaks routing · subscriptions · Channels), and monotonicity prevents a closed-label re-build error. `layout/labels.rs` has its own unit test of this contract; this one measures a different layer (through the service).
#[test]
fn create_window_issues_monotonic_popup_labels_from_real_counter() {
    let w = World::new();
    let a = w.popup();
    let b = w.popup();
    assert_eq!(a, popup_label(1));
    assert_eq!(b, popup_label(2));

    apply::close_window(&w.state, &w.subs, &w.host, &a).unwrap();
    let c = w.popup();
    assert_eq!(c, popup_label(3), "a closed label is not reused");
    assert!(apply::list_windows(&w.state).unwrap().contains(&c));
}

// ── window number (TRD S26-window-chrome §4-1 · §10-2) ──

fn number_of(w: &World, label: &str) -> u32 {
    apply::list_tabs(&w.state, label).unwrap().number
}

// First tab notification of a new window carries number · title with that number · the version just written (TRD S26-window-chrome §10-2). `tab` = the active tab's visible name.
fn assert_new_window_announced(w: &World, label: &str, tab: &str) {
    let notified = w.notified_tabs_of(label);
    let number = number_of(w, label);
    assert_eq!(notified.number, number);
    assert_eq!(notified.title, format!("{tab} - Engram:{number}"));
    assert_eq!(
        notified.version,
        w.version(),
        "{label} — the version that inserted the new window"
    );
}

// The identity in the new-window answer equals that window's tab list — persistent id · number (TRD S26-window-chrome §5-3 · §10-2).
fn assert_answer_names(w: &World, answer: &NewWindow) {
    let tabs = apply::list_tabs(&w.state, &answer.window).unwrap();
    assert_eq!(
        (answer.window_id.as_str(), answer.number),
        (tabs.window_id.as_str(), tabs.number),
        "{} — persistent id · number of the answer",
        answer.window
    );
}

// The three new-window places (prewarmed or newly built) get the smallest free number; the tab list payload carries number · title · persistent id, and the answer the persistent id · number.
#[test]
fn every_new_window_path_numbers_the_window_and_the_tabs_payload_carries_it() {
    let w = World::new();
    let main = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!((main.number, main.window_id.as_str()), (1, "main"));
    assert_eq!(main.title, "Empty slot - Engram:1");

    let mut labels = Vec::new();
    for prewarmed in [true, false] {
        let spare = prewarmed.then(|| w.prewarm());
        let created = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).unwrap();
        assert_new_window_announced(&w, &created.window, "Empty slot");
        assert_answer_names(&w, &created);
        if let Some(spare) = spare {
            assert_eq!(
                created.window, spare,
                "answers with the prewarmed window's label"
            );
        }
        labels.push(created.window);

        let spare = prewarmed.then(|| w.prewarm());
        let (view, slot, _) = w.view_with_filled_slot();
        let moved = apply::move_slot_to_window(
            &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
        )
        .unwrap();
        assert_new_window_announced(&w, &moved.window, "Agent");
        assert_answer_names(
            &w,
            &NewWindow {
                window: moved.window.clone(),
                window_id: moved.window_id.clone(),
                number: moved.number,
            },
        );
        if let Some(spare) = spare {
            assert_eq!(
                moved.window, spare,
                "answers with the prewarmed window's label"
            );
        }
        labels.push(moved.window);

        let spare = prewarmed.then(|| w.prewarm());
        let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
        let out = w
            .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Keep)
            .unwrap();
        assert_eq!(out.prewarmed, prewarmed);
        assert_new_window_announced(&w, &out.window, "Empty slot");
        let opened = out
            .identity
            .clone()
            .expect("the new-window path carries that window's identity");
        assert_eq!(opened.window, out.window);
        assert_answer_names(&w, &opened);
        if let Some(spare) = spare {
            assert_eq!(
                out.window, spare,
                "answers with the prewarmed window's label"
            );
        }
        labels.push(out.window);
    }

    let numbers: Vec<u32> = labels.iter().map(|l| number_of(&w, l)).collect();
    assert_eq!(numbers, [2, 3, 4, 5, 6, 7]);
    let mut ids: Vec<String> = labels
        .iter()
        .map(|l| apply::list_tabs(&w.state, l).unwrap().window_id)
        .collect();
    assert!(ids.iter().all(|id| Uuid::parse_str(id).is_ok()), "{ids:?}");
    ids.sort();
    ids.dedup();
    assert_eq!(
        ids.len(),
        labels.len(),
        "the persistent id differs per window"
    );
}

// While a closed popout's OS window still exists (the fake `close` emits no `Destroyed`) its number is not reused; once the `Destroyed` number release frees it, the next new window gets it (AC20 ②). Only `release_window_number` of the cleanup-less branch is callable from outside; the cleanup branch (`drop_window_in_model`) is measured by the shell unit test.
#[test]
fn a_closed_popouts_number_waits_for_its_destroyed() {
    let w = World::new();
    let a = w.popup();
    let b = w.popup();
    let only = apply::list_tabs(&w.state, &b).unwrap().active;
    apply::close_window(&w.state, &w.subs, &w.host, &a).unwrap();
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, &b, only).unwrap();
    assert_eq!(&*w.host.closed.lock().unwrap(), &[a.clone(), b.clone()]);

    let c = w.popup();
    assert_eq!(
        number_of(&w, &c),
        4,
        "skips the numbers of the two closing windows"
    );

    engram_dashboard_lib::layout::release_window_number(&w.state, &b, || false);
    let d = w.popup();
    assert_eq!(number_of(&w, &d), 3);
    engram_dashboard_lib::layout::release_window_number(&w.state, &a, || false);
    let e = w.popup();
    assert_eq!(number_of(&w, &e), 2);
}

// ── switch_tab ───────────────────────────────────────────────────────────────

#[test]
fn switch_tab_changes_active_tab() {
    let w = World::new();
    let first = w.main_active();
    let second = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();

    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first).unwrap();
    assert_eq!(w.main_active(), first);
    assert_ne!(w.main_active(), second);
    assert_eq!(
        w.last_tabs().active,
        first,
        "the tab notification carries the active tab"
    );
}

#[test]
fn switch_tab_foreign_view_is_err() {
    let w = World::new();
    let label = w.popup();
    let foreign = apply::list_tabs(&w.state, &label).unwrap().active;
    let before = w.main_active();

    let err = apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, foreign).unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
    assert_eq!(
        w.main_active(),
        before,
        "cannot switch to another window's tab — active unchanged"
    );
}

// ── switch_tab_if (drag revert — TRD S21-slot-docking §4-6) ───────────────────

#[test]
fn switch_tab_if_switches_when_active_matches() {
    let w = World::new();
    let first = w.main_active();
    let dragged = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    assert_eq!(
        w.main_active(),
        dragged,
        "precondition: the new tab is active"
    );
    w.ev.take_order();
    let resyncs = w.resyncs();

    let switched =
        apply::switch_tab_if(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first, dragged).unwrap();
    assert!(switched);
    assert_eq!(w.main_active(), first);
    assert_eq!(
        w.last_tabs().active,
        first,
        "the tab notification carries the active tab"
    );
    assert_eq!(w.resyncs(), resyncs + 1);
    assert_notified(&w, "switch_tab_if");
}

// Before the revert arrives, the user · LLM picked another tab — it does not overwrite that choice and touches nothing.
#[test]
fn switch_tab_if_mismatch_is_noop_without_notification() {
    let w = World::new();
    let first = w.main_active();
    let dragged = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let chosen = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    assert_eq!(
        w.main_active(),
        chosen,
        "precondition: a tab other than the dragged one is active"
    );
    w.ev.take_order();
    let (resyncs, layouts, tabs) = (w.resyncs(), w.layout_events(), w.tab_events());
    let version = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    let switched =
        apply::switch_tab_if(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first, dragged).unwrap();
    assert!(!switched);
    assert_eq!(w.main_active(), chosen, "the chosen tab stays");
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .version,
        version
    );
    assert_eq!(
        (w.resyncs(), w.layout_events(), w.tab_events()),
        (resyncs, layouts, tabs),
        "no re-sync · no notification"
    );
    assert!(w.ev.take_order().is_empty(), "no notification either");
}

#[test]
fn switch_tab_if_errors_like_switch_tab() {
    let w = World::new();
    let label = w.popup();
    let foreign = apply::list_tabs(&w.state, &label).unwrap().active;
    let active = w.main_active();

    let err = apply::switch_tab_if(&w.state, &w.subs, &w.ev, "no-such-window", active, active)
        .unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
    // A tab of another window is an error whether the condition matches or not.
    for expect in [active, foreign] {
        let err =
            apply::switch_tab_if(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, foreign, expect)
                .unwrap_err();
        assert!(err.contains("view not found"), "err={err}");
    }
    assert_eq!(w.main_active(), active, "active unchanged");
}

// ── close_tab ────────────────────────────────────────────────────────────────

#[test]
fn close_tab_keeps_main_alive_with_fresh_tab() {
    let w = World::new();
    let only = w.main_active();

    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, only).unwrap();

    let tabs = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(tabs.tabs.len(), 1, "main has at least 1 tab (invariant 4)");
    assert_ne!(tabs.active, only, "replaced by a new empty tab");
    assert!(
        w.host.closed.lock().unwrap().is_empty(),
        "main OS window kept"
    );
    assert_eq!(w.tab_events(), 1);
}

#[test]
fn close_tab_last_popup_tab_closes_os_window_without_notify() {
    let w = World::new();
    let label = w.popup();
    let view = apply::list_tabs(&w.state, &label).unwrap().active;
    let events_before = w.layout_events() + w.tab_events();

    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, &label, view).unwrap();

    assert_eq!(&*w.host.closed.lock().unwrap(), &[label.clone()]);
    assert!(!apply::list_windows(&w.state).unwrap().contains(&label));
    assert_eq!(
        w.layout_events() + w.tab_events(),
        events_before,
        "after the window vanishes, its tab notification is not fired"
    );
}

#[test]
fn close_tab_unknown_view_is_err() {
    let w = World::new();
    let err = apply::close_tab(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        MAIN_WINDOW_LABEL,
        Uuid::new_v4(),
    )
    .unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
    assert!(w.host.closed.lock().unwrap().is_empty());
}

// ── close_window ─────────────────────────────────────────────────────────────

#[test]
fn close_window_drops_model_closes_os_window_and_unsubscribes() {
    let w = World::new();
    let label = w.popup();
    let view = apply::list_tabs(&w.state, &label).unwrap().active;
    let slot = w.empty_slot(view);
    let agent = Uuid::new_v4();
    apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, agent.to_string()).unwrap();

    apply::close_window(&w.state, &w.subs, &w.host, &label).unwrap();

    assert!(!apply::list_windows(&w.state).unwrap().contains(&label));
    assert_eq!(&*w.host.closed.lock().unwrap(), &[label]);
    assert_eq!(
        w.unsubscribed(),
        vec![agent],
        "an agent that remains in no window is unsubscribed"
    );
}

#[test]
fn close_window_main_is_rejected_and_os_window_untouched() {
    let w = World::new();
    let err = apply::close_window(&w.state, &w.subs, &w.host, MAIN_WINDOW_LABEL).unwrap_err();
    assert!(
        err.contains("the main window cannot be closed"),
        "err={err}"
    );
    assert!(
        w.host.closed.lock().unwrap().is_empty(),
        "on refusal, no OS window close"
    );
    assert!(apply::list_windows(&w.state)
        .unwrap()
        .contains(&MAIN_WINDOW_LABEL.to_string()));
}

// ── 0-tab self-close (TRD S26-window-chrome §5-5 · §10-2) ──

fn window_id_of(w: &World, label: &str) -> String {
    apply::list_tabs(&w.state, label).unwrap().window_id
}

// For a popout that was removed only from the model while its OS window remained because close did nothing, close-if-empty closes it by that persistent id (the 0-tab branch of AC24).
#[test]
fn close_if_empty_closes_a_popout_that_left_the_model_with_its_os_window_open() {
    let w = World::new();
    let label = w.popup();
    let id = window_id_of(&w, &label);
    w.host.close_does_nothing.store(true, Ordering::Relaxed);
    apply::close_window(&w.state, &w.subs, &w.host, &label).unwrap();
    w.host.close_does_nothing.store(false, Ordering::Relaxed);
    assert!(w.host.is_open(&label), "the OS window remained");
    assert!(!apply::list_windows(&w.state).unwrap().contains(&label));

    assert_eq!(
        window_ctl::close_if_empty(&w.state, &w.host, &id),
        Ok(CloseOutcome::Closed)
    );
    assert_eq!(&*w.host.closed.lock().unwrap(), &[label]);
}

// A window with tabs (a window a tab came into in the meantime) is not closed, and since it picks only by persistent id, it does not touch a new window that got the same number either (AC32).
#[test]
fn close_if_empty_keeps_a_window_with_tabs_and_never_reaches_a_new_window() {
    let w = World::new();
    let kept = w.popup();
    apply::create_tab(&w.state, &w.subs, &w.ev, &kept, None).unwrap();
    assert_eq!(
        window_ctl::close_if_empty(&w.state, &w.host, &window_id_of(&w, &kept)),
        Ok(CloseOutcome::Kept)
    );

    let left = w.popup();
    let left_id = window_id_of(&w, &left);
    w.host.close_does_nothing.store(true, Ordering::Relaxed);
    apply::close_window(&w.state, &w.subs, &w.host, &left).unwrap();
    w.host.close_does_nothing.store(false, Ordering::Relaxed);
    engram_dashboard_lib::layout::release_window_number(&w.state, &left, || false);
    let newcomer = w.popup();
    assert_eq!(
        number_of(&w, &newcomer),
        3,
        "a new window received that number again — pick by persistent id, not by number"
    );
    assert_eq!(
        window_ctl::close_if_empty(&w.state, &w.host, &window_id_of(&w, &newcomer)),
        Ok(CloseOutcome::Kept)
    );
    assert!(w.host.closed.lock().unwrap().is_empty());
    assert_eq!(
        window_ctl::close_if_empty(&w.state, &w.host, &left_id),
        Ok(CloseOutcome::Kept),
        "a window whose number was released (that OS window's `Destroyed` has passed) has nothing to close"
    );
}

// ── split_slot / close_slot ──────────────────────────────────────────────────

#[test]
fn split_slot_returns_new_slot_and_notifies() {
    let w = World::new();
    let view = w.main_active();
    let before = w.slots(view).len();
    let target = w.empty_slot(view);

    let new_id =
        apply::split_slot(&w.state, &w.subs, &w.ev, view, target, SplitDir::TopBottom).unwrap();

    let slots = w.slots(view);
    assert_eq!(slots.len(), before + 1);
    assert!(slots.contains(&new_id));
    assert_eq!(w.layout_events(), 1);
    assert_eq!(w.tab_events(), 1);
}

#[test]
fn split_slot_unknown_slot_is_err() {
    let w = World::new();
    let view = w.main_active();
    let err = apply::split_slot(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        Uuid::new_v4(),
        SplitDir::TopBottom,
    )
    .unwrap_err();
    assert!(err.contains("slot not found"), "err={err}");
    assert_eq!(w.layout_events(), 0);
}

#[test]
fn close_slot_removes_slot_and_unsubscribes_vanished_agent() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let agent = Uuid::new_v4();
    apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, agent.to_string()).unwrap();
    assert!(
        w.unsubscribed().is_empty(),
        "no unsubscribe right after assignment"
    );

    apply::close_slot(&w.state, &w.subs, &w.ev, view, slot).unwrap();

    assert!(!w.slots(view).contains(&slot));
    assert_eq!(w.unsubscribed(), vec![agent]);
}

#[test]
fn close_slot_unknown_view_is_err() {
    let w = World::new();
    let view = w.main_active();
    let slots_before = w.slots(view);

    let err =
        apply::close_slot(&w.state, &w.subs, &w.ev, Uuid::new_v4(), Uuid::new_v4()).unwrap_err();

    assert!(err.contains("view not found"), "err={err}");
    assert_eq!(w.slots(view), slots_before, "no partial change");
    assert_eq!(w.resyncs(), 0);
    assert_eq!(w.layout_events() + w.tab_events(), 0);
}

// ── focus_slot (ADR-0066 routing unchanged) ───────────────────────────────────

#[test]
fn focus_slot_notifies_without_routing_resync() {
    let w = World::new();
    let view = w.main_active();
    let target = w.empty_slot(view);
    apply::split_slot(&w.state, &w.subs, &w.ev, view, target, SplitDir::LeftRight).unwrap();
    assert_ne!(w.snapshot(view).focused_slot_id, Some(target));
    let (layout_before, tabs_before, resyncs_before) =
        (w.layout_events(), w.tab_events(), w.resyncs());

    apply::focus_slot(&w.state, &w.ev, view, target).unwrap();

    assert_eq!(w.snapshot(view).focused_slot_id, Some(target));
    assert_eq!(w.layout_events(), layout_before + 1);
    assert_eq!(w.tab_events(), tabs_before + 1);
    assert_eq!(
        w.resyncs(),
        resyncs_before,
        "focus does not change output routing"
    );
}

// ── One slot over the whole tab (ADR-0574) — the rows of the table of writes that are not in `ViewManager` ─────

impl World {
    // main's tab = [a | b], both empty, `a` fills it.
    fn filled(&self) -> (Uuid, Uuid, Uuid) {
        let view = self.main_active();
        let a = self.empty_slot(view);
        let b = self.split(view, a, SplitDir::LeftRight);
        assert_eq!(
            apply::toggle_slot_expand(&self.state, &self.ev, view, a),
            Ok(true)
        );
        self.forget();
        (view, a, b)
    }

    fn expanded(&self, view: Uuid) -> bool {
        self.snapshot(view).expanded
    }
}

#[test]
fn the_toggle_fills_the_tab_and_shows_all_slots_again_with_one_notice_each() {
    let w = World::new();
    let (view, a, b) = w.filled();
    let resyncs = w.resyncs();
    let toggle = |slot| apply::toggle_slot_expand(&w.state, &w.ev, view, slot);

    assert_eq!(toggle(a), Ok(false));
    assert_eq!((w.layout_events(), w.tab_events()), (1, 1));
    assert!(!w.last_tabs().tabs[0].expanded);
    assert_eq!(w.snapshot(view).focused_slot_id, Some(a));

    assert_eq!(toggle(b), Ok(true));
    assert_eq!((w.layout_events(), w.tab_events()), (2, 2));
    assert!(w.last_tabs().tabs[0].expanded);
    assert_eq!(w.snapshot(view).focused_slot_id, Some(b));
    assert_eq!(w.resyncs(), resyncs, "output routing is unchanged");
}

#[test]
fn the_toggle_does_nothing_on_a_control_slot_and_in_a_tab_of_one_slot() {
    let w = World::new();
    let view = w.main_active();
    let a = w.empty_slot(view);
    let toggle = |slot| apply::toggle_slot_expand(&w.state, &w.ev, view, slot);
    assert_eq!(toggle(a), Ok(false));
    let tree = w.split(view, a, SplitDir::LeftRight);
    w.write_raw(view, tree, SlotContent::AgentList);
    w.forget();
    let version = w.snapshot(view).version;
    assert_eq!(toggle(tree), Ok(false));
    assert!(toggle(Uuid::new_v4())
        .unwrap_err()
        .contains("slot not found"));
    assert_eq!((w.layout_events(), w.tab_events()), (0, 0));
    assert_eq!(w.snapshot(view).version, version);

    // On the control slot of a tab that another slot fills: that one stays.
    assert_eq!(toggle(a), Ok(true));
    assert_eq!(toggle(tree), Ok(false));
    assert!(w.expanded(view));
}

#[test]
fn collapse_slot_notifies_only_when_a_slot_filled_the_tab() {
    let w = World::new();
    let (view, ..) = w.filled();
    apply::collapse_slot(&w.state, &w.ev, view).unwrap();
    assert!(!w.expanded(view));
    assert_eq!((w.layout_events(), w.tab_events()), (1, 1));
    apply::collapse_slot(&w.state, &w.ev, view).unwrap();
    assert_eq!((w.layout_events(), w.tab_events()), (1, 1));
}

#[test]
fn moving_a_slot_out_ends_the_expansion_and_a_move_whose_close_was_skipped_does_not() {
    let w = World::new();
    let (view, _, b) = w.filled();
    let out = |slot| {
        apply::move_slot_to_window(
            &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
        )
        .unwrap()
    };
    let moved = out(b);
    assert!(!w.expanded(view));
    assert!(!w.expanded(moved.tab));

    let w = World::new();
    let (view, a, _) = w.filled();
    // The filled slot gets an agent while the window is built: it no longer holds what was moved, so it is not closed.
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .assign_agent(view, a, SOME_AGENT.to_string())
            .unwrap();
    }));
    apply::move_slot_to_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels, view, a, None)
        .unwrap();
    assert_eq!(w.slots(view).len(), 2);
    assert!(w.expanded(view));
}

#[test]
fn the_flags_of_a_hidden_usage_slot_keep_the_expansion() {
    let w = World::new();
    let view = w.main_active();
    let a = w.empty_slot(view);
    let b = w.split(view, a, SplitDir::LeftRight);
    let show = |claude| {
        apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, b, Some(claude), None).unwrap()
    };
    show(true);
    apply::toggle_slot_expand(&w.state, &w.ev, view, a).unwrap();
    show(false);
    assert!(w.expanded(view));
}

#[test]
fn showing_the_settings_that_are_open_ends_the_expansion_that_hides_them() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let view = w.main_active();
    let a = w.empty_slot(view);
    let b = w.split(view, a, SplitDir::LeftRight);
    w.write_raw(view, b, settings("general"));
    // The tab it shows already, and none: neither writes the slot.
    for tab in [Some("general"), None] {
        apply::toggle_slot_expand(&w.state, &w.ev, view, a).unwrap();
        assert!(w.expanded(view));
        w.forget();
        let opened = w.open_settings(&raises, tab).unwrap();
        assert_eq!((opened.slot, opened.reused), (b, true));
        assert!(!w.expanded(view), "{tab:?}");
        assert!(!w.last_layout().expanded, "the notice says so too");
        assert!(!w.last_tabs().tabs[0].expanded);
    }
}

#[test]
fn focus_slot_unknown_slot_is_err() {
    let w = World::new();
    let view = w.main_active();
    let before = w.snapshot(view).focused_slot_id;
    let err = apply::focus_slot(&w.state, &w.ev, view, Uuid::new_v4()).unwrap_err();
    assert!(err.contains("slot not found"), "err={err}");
    assert_eq!(
        w.snapshot(view).focused_slot_id,
        before,
        "no partial change"
    );
}

// ── rename_tab (ADR-0057 tab notification only) ───────────────────────────────

#[test]
fn rename_tab_notifies_tabs_only() {
    let w = World::new();
    let view = w.main_active();

    apply::rename_tab(&w.state, &w.ev, view, "new name".to_string()).unwrap();

    assert_eq!(w.layout_events(), 0, "the name is not in the view snapshot");
    assert_eq!(w.tab_events(), 1);
    assert_eq!(w.resyncs(), 0);
    let named = w.last_tabs();
    assert_eq!(
        named.tabs.iter().find(|t| t.id == view).map(|t| &t.name),
        Some(&"new name".to_string())
    );
}

// AC36 — the model rejects an empty name (even if the boundary does not filter it) · no notification · name unchanged.
#[test]
fn rename_tab_refuses_a_blank_name_without_notifying() {
    let w = World::new();
    let view = w.main_active();
    let before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();

    for blank in ["", "   ", "\t\n"] {
        assert!(apply::rename_tab(&w.state, &w.ev, view, blank.to_string()).is_err());
    }

    assert_eq!(w.tab_events(), 0);
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap(),
        before
    );
}

#[test]
fn rename_tab_unknown_view_is_err() {
    let w = World::new();
    let err = apply::rename_tab(&w.state, &w.ev, Uuid::new_v4(), "x".to_string()).unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
    assert_eq!(w.tab_events(), 0);
}

// ── agent_names_updated (TRD S26-window-chrome §4-3 — tab notification only · only changed windows · new version) ──

#[test]
fn agent_names_updated_announces_only_the_window_whose_tab_name_changed() {
    let w = World::new();
    let view = w.main_active();
    let agent = Uuid::new_v4().to_string();
    apply::assign_agent(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        w.empty_slot(view),
        agent.clone(),
    )
    .unwrap();
    let popup = w.popup();
    let (layouts, tabs, resyncs) = (w.layout_events(), w.tab_events(), w.resyncs());
    let version = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    apply::agent_names_updated(&w.state, &w.ev, &[(agent.clone(), "myproj".into())]).unwrap();

    assert_eq!(w.tab_events(), tabs + 1, "only the one changed window");
    let sent = w.last_tabs();
    assert_eq!(sent.label, MAIN_WINDOW_LABEL);
    assert_eq!(sent.tabs[0].name, "myproj");
    assert!(
        sent.version > version,
        "a new version number — the web discards the same version"
    );
    assert_eq!(
        w.layout_events(),
        layouts,
        "the name is not in the view snapshot"
    );
    assert_eq!(w.resyncs(), resyncs, "output routing unchanged");
    assert_eq!(
        apply::list_tabs(&w.state, &popup).unwrap().version,
        sent.version
    );
}

#[test]
fn agent_names_updated_without_a_visible_change_announces_nothing() {
    let w = World::new();
    let view = w.main_active();
    let agent = Uuid::new_v4().to_string();
    apply::assign_agent(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        w.empty_slot(view),
        agent.clone(),
    )
    .unwrap();
    apply::agent_names_updated(&w.state, &w.ev, &[(agent.clone(), "myproj".into())]).unwrap();
    let tabs = w.tab_events();
    let version = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    apply::agent_names_updated(
        &w.state,
        &w.ev,
        &[
            (agent, "myproj".into()),
            (Uuid::new_v4().to_string(), "not on screen".into()),
        ],
    )
    .unwrap();
    apply::agent_names_updated(&w.state, &w.ev, &[]).unwrap();

    assert_eq!(w.tab_events(), tabs);
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .version,
        version,
        "version unchanged too"
    );
}

#[test]
fn agent_names_updated_on_a_poisoned_lock_is_err_without_notify() {
    let w = World::new();
    poison(&w.state);
    assert!(apply::agent_names_updated(&w.state, &w.ev, &[("a1".into(), "x".into())]).is_err());
    assert_eq!(w.tab_events(), 0);
}

// ── assign_agent / set_slot_content ──────────────────────────────────────────

#[test]
fn assign_agent_binds_slot_and_resyncs() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let agent = Uuid::new_v4();

    apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, agent.to_string()).unwrap();

    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::Agent {
            agent_id: agent.to_string()
        })
    );
    assert_eq!(w.resyncs(), 1);
    assert_eq!(w.layout_events(), 1);
}

#[test]
fn assign_agent_unknown_slot_is_err() {
    let w = World::new();
    let view = w.main_active();
    let err = apply::assign_agent(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        Uuid::new_v4(),
        Uuid::new_v4().to_string(),
    )
    .unwrap_err();
    assert!(err.contains("slot not found"), "err={err}");
    assert_eq!(w.resyncs(), 0);
}

#[test]
fn set_slot_content_replaces_content() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);

    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::AgentList).unwrap();

    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::AgentList)
    );
    assert_eq!(w.layout_events(), 1);
}

/// `referenceGraph.show` with no viewer open puts one into the empty slot of main's active tab and says where.
#[test]
fn open_reference_graph_fills_an_empty_slot_of_mains_active_tab() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);

    let opened = apply::open_reference_graph(&w.state, &w.subs, &w.ev, None).unwrap();

    assert_eq!(
        (opened.window.as_str(), opened.slot, opened.opened),
        (MAIN_WINDOW_LABEL, slot, true)
    );
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::ReferenceGraph)
    );
    assert_eq!(w.layout_events(), 1);
}

/// Two first `show` calls that both saw no viewer: the second open finds the first one's viewer under the lock and
/// answers it (`opened: false`) instead of opening another in main's second empty slot.
#[test]
fn a_second_open_answers_the_viewer_the_first_opened_instead_of_opening_another() {
    let w = World::new();
    let view = w.main_active();
    let first = w.empty_slot(view);
    let second =
        apply::split_slot(&w.state, &w.subs, &w.ev, view, first, SplitDir::LeftRight).unwrap();
    let events = w.layout_events();

    let a = apply::open_reference_graph(&w.state, &w.subs, &w.ev, None).unwrap();
    let b = apply::open_reference_graph(&w.state, &w.subs, &w.ev, None).unwrap();

    assert!(a.opened);
    assert_eq!(
        (b.window.as_str(), b.slot, b.opened),
        (MAIN_WINDOW_LABEL, a.slot, false)
    );
    let layout = w.snapshot(view).layout;
    let graphs = [first, second]
        .into_iter()
        .filter(|s| tree::find_slot(&layout, *s) == Some(&SlotContent::ReferenceGraph))
        .count();
    assert_eq!(graphs, 1, "one viewer");
    assert_eq!(
        w.layout_events(),
        events + 1,
        "the second open changes nothing"
    );
}

/// An open past the request's deadline changes nothing — the caller has already been answered `TIMEOUT`.
#[test]
fn open_reference_graph_past_its_deadline_changes_nothing() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);

    let err =
        apply::open_reference_graph(&w.state, &w.subs, &w.ev, Some(std::time::Instant::now()))
            .unwrap_err();

    assert_eq!(open_refusal(err.clone()).code(), ErrorCode::Internal);
    let err = err.to_string();
    assert!(err.contains("deadline"), "err={err}");
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::Empty)
    );
    assert_eq!(w.layout_events(), 0);
}

/// No empty slot in main's active tab: a typed refusal (ADR-0503 d7) with the way out (`layout.setSlotContent` into an occupied
/// area); the Tauri adapter answers it as CONFLICT with the reason the screen words, the text unchanged.
#[test]
fn open_reference_graph_without_an_empty_slot_names_layout_set_slot_content() {
    let w = World::new();
    let (_view, _slot, _content) = w.view_with_filled_slot();

    let refused = apply::open_reference_graph(&w.state, &w.subs, &w.ev, None).unwrap_err();

    assert!(
        matches!(refused, apply::OpenGraphError::NoEmptySlot(_)),
        "{refused:?}"
    );
    let err = refused.to_string();
    let answer = open_refusal(refused);
    assert_eq!(answer.code(), ErrorCode::Conflict);
    assert_eq!(answer.message(), err);
    assert_eq!(
        answer.args().and_then(|args| args.get("reason")),
        Some(&serde_json::json!("no-empty-slot"))
    );
    assert!(err.contains("no empty slot"), "err={err}");
    assert!(
        err.contains("layout.setSlotContent <area> --content ReferenceGraph"),
        "err={err}"
    );
    assert_eq!(w.layout_events(), 1, "only the fill above");
}

// ── settings slot (ADR-0462) ──

/// The window state port `open_settings` raises a reused settings window through — records `"<label>:<action>"` and checks it is
/// called outside the lock (the real one runs a main-thread job that takes the same lock).
struct Raises {
    probe: Probe,
    calls: Mutex<Vec<String>>,
    /// What `apply` answers.
    answer: Mutex<Applied>,
    /// What `state` answers.
    os: Mutex<Option<OsWindowState>>,
}

impl Raises {
    fn new(state: &LayoutState) -> Self {
        Raises {
            probe: Probe::new(state),
            calls: Mutex::new(Vec::new()),
            answer: Mutex::new(Applied::default()),
            os: Mutex::new(None),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl WindowControl for Raises {
    fn apply(&self, label: &str, action: WindowAction) -> Result<Applied, String> {
        self.probe.assert_outside("WindowControl::apply");
        self.calls
            .lock()
            .unwrap()
            .push(format!("{label}:{action:?}"));
        Ok(*self.answer.lock().unwrap())
    }

    fn show_all(&self, _how: Activation) -> ShowAll {
        unreachable!("open_settings never shows every window")
    }

    fn hide_all(&self, _origin: HideOrigin) {
        unreachable!("open_settings never hides windows")
    }

    fn unload_all(&self) -> UnloadAll {
        unreachable!("open_settings never unloads windows")
    }

    fn apply_zoom(&self, _label: &str) {
        unreachable!("open_settings never zooms a window that is up")
    }

    fn state(&self, _label: &str) -> Option<OsWindowState> {
        self.probe.assert_outside("WindowControl::state");
        *self.os.lock().unwrap()
    }
}

fn settings(tab: &str) -> SlotContent {
    SlotContent::Settings {
        tab: tab.to_string(),
    }
}

impl World {
    fn open_settings(
        &self,
        raises: &Raises,
        tab: Option<&str>,
    ) -> Result<apply::SettingsOpened, apply::OpenSettingsError> {
        self.open_settings_from(raises, None, tab)
    }

    fn open_settings_from(
        &self,
        raises: &Raises,
        from: Option<&str>,
        tab: Option<&str>,
    ) -> Result<apply::SettingsOpened, apply::OpenSettingsError> {
        apply::open_settings(
            &self.state,
            &self.subs,
            &self.ev,
            &self.host,
            &self.labels,
            raises,
            from,
            tab,
        )
    }

    fn see_window(&self, label: &str, bounds: WindowBounds, maximized: bool) {
        let seen = WindowPlacement {
            minimized: false,
            maximized,
            fullscreen: false,
            scale: 1.0,
            bounds: Some(bounds),
        };
        let mut mgr = self.state.0.lock().unwrap();
        mgr.observe_window_placement(label, seen).unwrap();
    }

    /// Writes straight into the model, past the write check (as a saved file can hold it).
    fn write_raw(&self, view: Uuid, slot: Uuid, content: SlotContent) {
        self.state
            .0
            .lock()
            .unwrap()
            .set_slot_content(view, slot, content)
            .unwrap();
    }
}

/// No settings slot: the window opens before it enters the model (with its one settings slot), the notices go out after the lock,
/// then the placement is recorded — the order of `create_window` — and nothing is raised.
#[test]
fn open_settings_opens_a_popout_then_inserts_its_settings_slot() {
    let w = World::new();
    let raises = Raises::new(&w.state);

    let opened = w.open_settings(&raises, Some("pc_connection")).unwrap();

    let label = opened.window.window.clone();
    assert!(!opened.reused);
    assert!(!opened.pending);
    assert_eq!(
        w.journal.take(),
        vec![
            format!("open:{label}"),
            "layout".to_string(),
            format!("tabs:{label}"),
            format!("place:{label}"),
        ]
    );
    let tabs = apply::list_tabs(&w.state, &label).unwrap();
    assert_eq!((tabs.tabs.len(), tabs.active), (1, opened.view));
    assert_eq!(w.slots(opened.view), vec![opened.slot]);
    assert_eq!(
        tree::find_slot(&w.snapshot(opened.view).layout, opened.slot),
        Some(&settings("pc_connection"))
    );
    assert_eq!(
        opened
            .rows
            .iter()
            .map(|row| row.content)
            .collect::<Vec<_>>(),
        vec![SlotKind::Settings]
    );
    assert!(w.resyncs() >= 1);
    assert!(raises.calls().is_empty());
}

/// A settings slot exists (in an inactive tab of main): it is reused — its tab set, its layout tab shown, its window raised after
/// the lock — and no window is opened.
#[test]
fn open_settings_reuses_the_settings_slot_and_raises_its_window_after_the_lock() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let first = w.main_active();
    let slot = w.empty_slot(first);
    w.write_raw(first, slot, settings("from_the_future"));
    let second = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    assert_eq!(w.main_active(), second);
    w.journal.take();

    let opened = w.open_settings(&raises, Some("pc_connection")).unwrap();

    assert!(opened.reused);
    assert!(!opened.pending);
    assert_eq!(
        (opened.window.window.as_str(), opened.view, opened.slot),
        (MAIN_WINDOW_LABEL, first, slot)
    );
    assert_eq!(w.main_active(), first);
    assert_eq!(
        tree::find_slot(&w.snapshot(first).layout, slot),
        Some(&settings("pc_connection"))
    );
    assert_eq!(raises.calls(), vec![format!("{MAIN_WINDOW_LABEL}:Raise")]);
    assert_eq!(
        w.journal.take(),
        vec!["layout".to_string(), format!("tabs:{MAIN_WINDOW_LABEL}")],
        "no window opens"
    );
}

/// A reused settings window still waiting for its first paint is not raised: `pending` carries that into the answer instead of a
/// plain success.
#[test]
fn open_settings_reports_a_reused_window_waiting_for_its_first_paint_as_pending() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    w.write_raw(view, slot, settings("pc_connection"));
    *raises.answer.lock().unwrap() = Applied {
        pending: true,
        ..Applied::default()
    };

    let opened = w.open_settings(&raises, None).unwrap();

    assert!(opened.reused);
    assert!(opened.pending);
    assert_eq!(raises.calls(), vec![format!("{MAIN_WINDOW_LABEL}:Raise")]);
}

/// Another call made a settings slot while this one built its window: that slot is shown, and the new window goes back.
#[test]
fn a_settings_slot_made_while_the_window_was_built_is_reused_and_the_new_window_goes_back() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .set_slot_content(view, slot, settings("pc_connection"))
            .unwrap();
    }));

    let opened = w.open_settings(&raises, None).unwrap();

    assert!(opened.reused);
    assert_eq!((opened.view, opened.slot), (view, slot));
    let label = w.host.opened.lock().unwrap()[0].clone();
    assert_eq!(w.host.closed.lock().unwrap().as_slice(), &[label.clone()]);
    assert!(!w.state.0.lock().unwrap().windows.contains_key(&label));
    assert_eq!(raises.calls(), vec![format!("{MAIN_WINDOW_LABEL}:Raise")]);
}

fn rect_at(x: f64, y: f64, w: f64, h: f64) -> WindowBounds {
    WindowBounds::new(x, y, w, h).unwrap()
}

/// ADR-0587: the port is asked for a place over the window that asked (none = main) with that window's normal place and the size a
/// new settings window gets, and the window opens there.
#[test]
fn a_new_settings_window_opens_where_the_port_places_it_over_the_asking_window() {
    let main_at = rect_at(2000.0, 50.0, 1280.0, 800.0);
    let popup_at = rect_at(100.0, 60.0, 720.0, 500.0);
    let place = WindowPlace {
        pos: Some((-40, 7)),
        size: Some((970.0, 640.0)),
    };
    for from_popup in [false, true] {
        let w = World::new();
        let raises = Raises::new(&w.state);
        let popup = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
            .unwrap()
            .window;
        w.see_window(MAIN_WINDOW_LABEL, main_at, false);
        w.see_window(&popup, popup_at, false);
        *w.host.over.lock().unwrap() = Some(place);

        let from = from_popup.then_some(popup.as_str());
        let opened = w.open_settings_from(&raises, from, None).unwrap();

        let (over, normal) = if from_popup {
            (popup.as_str(), popup_at)
        } else {
            (MAIN_WINDOW_LABEL, main_at)
        };
        assert_eq!(
            *w.host.asked_over.lock().unwrap(),
            [(Some(over.to_string()), Some(normal), SETTINGS_WINDOW_SIZE)]
        );
        assert_eq!(
            *w.host.opened_at.lock().unwrap(),
            [(opened.window.window, place, true)]
        );
    }
}

/// The place and the size asked for are the same at every default zoom; the window opens at that zoom, moves along with one changed
/// while it is built, and what its larger minimum there makes of it is not a person's size.
// ADR-0587 · ADR-0589
#[test]
fn a_placed_settings_window_opens_at_the_default_zoom_in_its_own_size() {
    let place = WindowPlace {
        pos: Some((-40, 7)),
        size: Some(SETTINGS_WINDOW_SIZE),
    };
    for (default, meanwhile) in [(100, None), (25, None), (500, None), (110, Some(150))] {
        let case = format!("default {default}, then {meanwhile:?}");
        let w = World::new();
        let raises = Raises::new(&w.state);
        change_default_zoom(&w.state, default);
        *w.host.over.lock().unwrap() = Some(place);
        if let Some(percent) = meanwhile {
            *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
                change_default_zoom(state, percent)
            }));
        }

        let label = w.open_settings(&raises, None).unwrap().window.window;

        let asked: Vec<_> = w.host.asked_over.lock().unwrap().drain(..).collect();
        assert_eq!(
            asked,
            [(
                Some(MAIN_WINDOW_LABEL.to_string()),
                None,
                SETTINGS_WINDOW_SIZE
            )],
            "{case}"
        );
        assert_eq!(
            *w.host.opened_at.lock().unwrap(),
            [(label.clone(), place, true)],
            "{case}"
        );
        assert_eq!(*w.host.zoomed.lock().unwrap(), [default], "{case}");
        assert_eq!(w.percent(&label), meanwhile.unwrap_or(default), "{case}");
        let settled: Vec<String> = w
            .journal
            .take()
            .into_iter()
            .filter(|step| step.ends_with(&format!(":{label}")))
            .filter(|step| step.starts_with("zoom:") || step.starts_with("place:"))
            .collect();
        let expected: Vec<String> = meanwhile
            .map(|_| format!("zoom:{label}"))
            .into_iter()
            .chain([format!("place:{label}")])
            .collect();
        assert_eq!(settled, expected, "{case}");

        // As `placement::sized_by_shell` does around the minimum the page reports at 175%.
        w.see_window(&label, rect_at(10.0, 10.0, 970.0, 750.0), false);
        let shell_sizing = |on| w.state.0.lock().unwrap().set_shell_sizing(&label, on);
        assert!(shell_sizing(true));
        w.see_window(&label, rect_at(10.0, 10.0, 1015.0, 840.0), false);
        shell_sizing(false);
        let new_size = || w.state.0.lock().unwrap().new_settings_window_size();
        assert_eq!(new_size(), SETTINGS_WINDOW_SIZE, "{case}");
        w.see_window(&label, rect_at(10.0, 10.0, 1100.0, 900.0), false);
        assert_eq!(new_size(), (1100.0, 900.0), "{case}");
    }
}

/// ADR-0587: a person's size is what the next settings window asks for; the one it was cut to is not.
#[test]
fn a_reopened_settings_window_asks_for_the_size_a_person_gave_the_last_one() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let open_and_close = |resizes: &[(f64, f64)]| {
        let label = w.open_settings(&raises, None).unwrap().window.window;
        for &(width, height) in resizes {
            w.see_window(&label, rect_at(10.0, 10.0, width, height), false);
        }
        let mut mgr = w.state.0.lock().unwrap();
        mgr.close_window(&label).unwrap();
    };
    open_and_close(&[(970.0, 600.0)]);
    open_and_close(&[(970.0, 600.0), (1100.0, 700.0)]);
    open_and_close(&[]);
    let asked: Vec<_> = w
        .host
        .asked_over
        .lock()
        .unwrap()
        .iter()
        .map(|(_, _, size)| *size)
        .collect();
    assert_eq!(
        asked,
        [SETTINGS_WINDOW_SIZE, SETTINGS_WINDOW_SIZE, (1100.0, 700.0)]
    );
}

/// ADR-0587: a pressed gear moves an open settings window only if its place is on no monitor, and never one that is maximized, in
/// full screen or minimized.
#[test]
fn a_reused_settings_window_is_placed_anew_only_when_it_is_on_no_monitor() {
    let place = WindowPlace {
        pos: Some((300, 90)),
        size: Some((970.0, 750.0)),
    };
    let normal = OsWindowState {
        visible: true,
        ..OsWindowState::default()
    };
    let at = rect_at(-9000.0, 10.0, 970.0, 750.0);
    let cases = [
        ("on no monitor", true, Some(normal), false, true),
        ("on a monitor", false, Some(normal), false, false),
        (
            "minimized",
            true,
            Some(OsWindowState {
                minimized: true,
                ..normal
            }),
            false,
            false,
        ),
        (
            "maximized",
            true,
            Some(OsWindowState {
                maximized: true,
                ..normal
            }),
            false,
            false,
        ),
        (
            "to be maximized when shown",
            true,
            Some(OsWindowState::default()),
            true,
            false,
        ),
        (
            "full screen",
            true,
            Some(OsWindowState {
                fullscreen: true,
                ..normal
            }),
            false,
            false,
        ),
        ("no OS window", true, None, false, false),
    ];
    for (case, off, os, maximized, moves) in cases {
        let w = World::new();
        let raises = Raises::new(&w.state);
        let label = w.open_settings(&raises, None).unwrap().window.window;
        w.see_window(&label, at, false);
        if maximized {
            let mut mgr = w.state.0.lock().unwrap();
            mgr.set_window_maximized(&label, true).unwrap();
        }
        *w.host.over.lock().unwrap() = Some(place);
        if off {
            w.host.off_monitors.lock().unwrap().push(at);
        }
        *raises.os.lock().unwrap() = os;
        w.journal.take();

        let again = w.open_settings(&raises, None).unwrap();

        assert!(again.reused, "{case}");
        assert_eq!(raises.calls(), [format!("{label}:Raise")], "{case}");
        let moved = w.host.moves.lock().unwrap().clone();
        let expected = if moves {
            vec![(label.clone(), place)]
        } else {
            Vec::new()
        };
        assert_eq!(moved, expected, "{case}");
        let recorded = w.journal.take().contains(&format!("place:{label}"));
        assert_eq!(recorded, moves, "{case}");
    }
}

/// ADR-0587: settings docked in main are no settings window, wherever main is.
#[test]
fn settings_docked_in_main_are_never_placed() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let view = w.main_active();
    w.write_raw(view, w.empty_slot(view), settings("general"));
    let at = rect_at(-9000.0, 10.0, 1280.0, 800.0);
    w.see_window(MAIN_WINDOW_LABEL, at, false);
    w.host.off_monitors.lock().unwrap().push(at);
    *w.host.over.lock().unwrap() = Some(WindowPlace {
        pos: Some((0, 0)),
        size: None,
    });
    *raises.os.lock().unwrap() = Some(OsWindowState::default());

    assert!(w.open_settings(&raises, None).unwrap().reused);

    assert!(w.host.moves.lock().unwrap().is_empty());
    assert!(w.host.asked_over.lock().unwrap().is_empty());
}

/// Two presses at once: the second waits for the first's window and shows it — it never opens one of its own. The first is held
/// in its window build until the second is on its way; repeated, since what the second does next is not observable.
// ADR-0587
#[test]
fn two_calls_at_once_open_one_settings_window() {
    struct OneAfterTheOther {
        calls: Mutex<usize>,
        came: std::sync::Condvar,
        opened: Mutex<Vec<String>>,
        closed: AtomicUsize,
    }

    impl WindowHost for OneAfterTheOther {
        fn can_open(&self) -> bool {
            *self.calls.lock().unwrap() += 1;
            self.came.notify_all();
            true
        }
        fn open(&self, label: &str, _zoom: Zoom) -> Result<(), String> {
            self.opened.lock().unwrap().push(label.to_string());
            let calls = self.calls.lock().unwrap();
            let hang_guard = std::time::Duration::from_secs(20);
            let (_calls, waited) = self
                .came
                .wait_timeout_while(calls, hang_guard, |calls| *calls < 2)
                .unwrap();
            assert!(!waited.timed_out(), "the second call never came");
            Ok(())
        }
        fn open_at(&self, _: &str, _: &WindowPlace, _: bool, _: Zoom) -> Result<(), String> {
            unreachable!("place_over answers None")
        }
        fn close(&self, _label: &str) {
            self.closed.fetch_add(1, Ordering::Relaxed);
        }
        fn is_open(&self, _label: &str) -> bool {
            true
        }
        fn move_window(&self, _: &str, _: &WindowPlace) -> Result<(), MoveFailed> {
            unreachable!("nothing is moved")
        }
        fn claim_spare(&self) -> Option<SpareClaim> {
            None
        }
        fn committed(&self, _claim: &SpareClaim) {}
        fn release_spare(&self, _claim: &SpareClaim) {}
        fn require_ui(&self) -> Result<(), String> {
            Ok(())
        }
    }

    struct Quiet;
    impl LayoutEvents for Quiet {
        fn layout_updated(&self, _snapshot: &ViewSnapshot) {}
        fn window_tabs_updated(&self, _tabs: &WindowTabsPayload) {}
    }
    impl SubscriptionSync for Quiet {
        fn resync(&self, _mgr: &mut ViewManager) {}
    }
    impl WindowControl for Quiet {
        fn apply(&self, _label: &str, _action: WindowAction) -> Result<Applied, String> {
            Ok(Applied::default())
        }
        fn show_all(&self, _how: Activation) -> ShowAll {
            unreachable!("open_settings never shows every window")
        }
        fn hide_all(&self, _origin: HideOrigin) {}
        fn unload_all(&self) -> UnloadAll {
            unreachable!("open_settings never unloads windows")
        }
        fn state(&self, _label: &str) -> Option<OsWindowState> {
            None
        }
        fn apply_zoom(&self, _label: &str) {}
    }

    for _ in 0..50 {
        let state = LayoutState::new();
        let labels = PopupCounter::default();
        let host = OneAfterTheOther {
            calls: Mutex::new(0),
            came: std::sync::Condvar::new(),
            opened: Mutex::new(Vec::new()),
            closed: AtomicUsize::new(0),
        };
        let press = || {
            apply::open_settings(&state, &Quiet, &Quiet, &host, &labels, &Quiet, None, None)
                .unwrap()
        };
        let (one, two) = std::thread::scope(|s| {
            let (one, two) = (s.spawn(press), s.spawn(press));
            (one.join().unwrap(), two.join().unwrap())
        });
        assert_eq!(host.opened.lock().unwrap().len(), 1);
        assert_eq!(host.closed.load(Ordering::Relaxed), 0);
        assert_eq!((one.view, one.slot), (two.view, two.slot));
        assert_ne!(one.reused, two.reused);
    }
}

/// ADR-0447: with no UI nothing is opened or written — the refusal comes before either path.
#[test]
fn open_settings_with_no_ui_opens_and_writes_nothing() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    w.write_raw(view, slot, settings("from_the_future"));
    w.host.no_ui.store(true, Ordering::Relaxed);
    let version = w.state.0.lock().unwrap().version;

    let error = w.open_settings(&raises, Some("pc_connection")).unwrap_err();

    assert_eq!(
        error,
        apply::OpenSettingsError::NotApplied(NO_UI.to_string())
    );
    assert_eq!(w.journal.take(), vec!["refused:require_ui".to_string()]);
    assert_eq!(w.state.0.lock().unwrap().version, version);
    assert!(raises.calls().is_empty());
}

/// A window that could not open leaves the model as it was.
#[test]
fn open_settings_whose_window_fails_to_open_leaves_the_model_untouched() {
    let w = World::failing_host();
    let raises = Raises::new(&w.state);
    let windows = w.state.0.lock().unwrap().windows.len();

    let error = w.open_settings(&raises, None).unwrap_err();

    assert!(
        matches!(error, apply::OpenSettingsError::NotApplied(_)),
        "{error:?}"
    );
    assert_eq!(w.state.0.lock().unwrap().windows.len(), windows);
    assert_eq!(w.layout_events(), 0);
}

/// ADR-0462: the Tauri write (`set_slot_content`) takes only an openable settings tab — the same check as the bus.
#[test]
fn set_slot_content_refuses_a_settings_tab_that_is_not_openable() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);

    let error =
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, settings("shortcuts"))
            .unwrap_err();

    assert!(error.contains("pc_connection"), "{error}");
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::Empty)
    );
    assert_eq!(w.layout_events(), 0);
    apply::set_slot_content(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        slot,
        settings("pc_connection"),
    )
    .unwrap();
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&settings("pc_connection"))
    );
}

#[test]
fn set_slot_content_unknown_view_is_err() {
    let w = World::new();
    let err = apply::set_slot_content(
        &w.state,
        &w.subs,
        &w.ev,
        Uuid::new_v4(),
        Uuid::new_v4(),
        SlotContent::AgentList,
    )
    .unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
    assert_eq!(w.layout_events(), 0);
}

// ── set_usage_slot (TRD S21 usage-limit-slot §1-7) ──────────────────────────

fn usage_of(w: &World, view: Uuid, slot: Uuid) -> Option<SlotContent> {
    tree::find_slot(&w.snapshot(view).layout, slot).cloned()
}

/// A slot that was not usage — the area taken out is `true`. Overwriting an agent slot releases that subscription (the resync runs inside the lock).
#[test]
fn set_usage_slot_over_other_content_defaults_missing_flags_to_true() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let agent = Uuid::new_v4();
    apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, agent.to_string()).unwrap();
    let before = w.resyncs();

    apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, slot, None, Some(false)).unwrap();

    assert_eq!(
        usage_of(&w, view, slot),
        Some(SlotContent::Usage {
            show_claude: true,
            show_codex: false
        })
    );
    assert_eq!(w.resyncs(), before + 1);
    assert_eq!(w.unsubscribed(), vec![agent]);
    assert_eq!(w.layout_events(), 2);
}

/// If it is already usage, the area taken out is at its current value as is — toggling one area does not revert another.
#[test]
fn set_usage_slot_keeps_the_current_value_of_a_missing_flag() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    apply::set_usage_slot(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        slot,
        Some(false),
        Some(true),
    )
    .unwrap();

    apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, slot, None, Some(false)).unwrap();
    assert_eq!(
        usage_of(&w, view, slot),
        Some(SlotContent::Usage {
            show_claude: false,
            show_codex: false
        })
    );

    apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, slot, Some(true), None).unwrap();
    assert_eq!(
        usage_of(&w, view, slot),
        Some(SlotContent::Usage {
            show_claude: true,
            show_codex: false
        })
    );
}

#[test]
fn set_usage_slot_unknown_slot_is_err_without_resync() {
    let w = World::new();
    let view = w.main_active();
    let err = apply::set_usage_slot(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        Uuid::new_v4(),
        Some(true),
        Some(true),
    )
    .unwrap_err();
    assert!(err.contains("slot not found"), "err={err}");
    assert_eq!(w.resyncs(), 0);
    assert_eq!(w.layout_events(), 0);
}

#[test]
fn set_usage_slot_unknown_view_is_err_without_notify() {
    let w = World::new();
    let err = apply::set_usage_slot(
        &w.state,
        &w.subs,
        &w.ev,
        Uuid::new_v4(),
        Uuid::new_v4(),
        None,
        Some(true),
    )
    .unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
    assert_eq!(w.resyncs(), 0);
    assert_eq!(w.layout_events(), 0);
}

/// When two toggles in a popup come in a row before the broadcast — only one area is written each, so the end is the same in whichever order they arrive.
#[test]
fn set_usage_slot_single_field_writes_from_both_vendors_land_in_either_order() {
    type Write = (Option<bool>, Option<bool>);
    let codex_on: Write = (None, Some(true));
    let claude_off: Write = (Some(false), None);
    for order in [[codex_on, claude_off], [claude_off, codex_on]] {
        let w = World::new();
        let view = w.main_active();
        let slot = w.empty_slot(view);
        apply::set_usage_slot(
            &w.state,
            &w.subs,
            &w.ev,
            view,
            slot,
            Some(true),
            Some(false),
        )
        .unwrap();
        for (claude, codex) in order {
            apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, slot, claude, codex).unwrap();
        }
        assert_eq!(
            usage_of(&w, view, slot),
            Some(SlotContent::Usage {
                show_claude: false,
                show_codex: true
            }),
            "order={order:?}"
        );
        assert_eq!(w.layout_events(), 3);
    }
}

// ── move_slot_to_window ──────────────────────────────────────────────────────

impl World {
    fn view_with_filled_slot(&self) -> (Uuid, Uuid, SlotContent) {
        let view = self.main_active();
        let slot = self.empty_slot(view);
        let content = SlotContent::Agent {
            agent_id: Uuid::new_v4().to_string(),
        };
        apply::set_slot_content(
            &self.state,
            &self.subs,
            &self.ev,
            view,
            slot,
            content.clone(),
        )
        .unwrap();
        (view, slot, content)
    }

    // The only gauge that measures rollback: `views` also counts owner-less temporary Views, whereas on the failure path no window entry exists, so counting windows stays green even with rollback deleted.
    fn view_count(&self) -> usize {
        self.state.0.lock().unwrap().views.len()
    }
}

#[test]
fn move_slot_to_window_detaches_content_into_a_new_window() {
    let w = World::new();
    let (view, slot, content) = w.view_with_filled_slot();

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert_eq!(&*w.host.opened.lock().unwrap(), &[moved.window.clone()]);
    assert_eq!(
        &*w.host.placed.lock().unwrap(),
        &[moved.window.clone()],
        "a new window records its first place after entering the model"
    );
    assert!(
        !w.slots(view).contains(&slot),
        "the original slot is closed (MOVE)"
    );
    let landed = apply::list_tabs(&w.state, &moved.window).unwrap();
    assert_eq!(
        landed.active, moved.tab,
        "the new tab is that window's active tab"
    );
    let landed_slot = w.slots(moved.tab)[0];
    assert_eq!(
        tree::find_slot(&w.snapshot(moved.tab).layout, landed_slot),
        Some(&content),
        "the content is carried to the new tab as is"
    );
}

/// If the notification does not go out the screen draws the old layout: this command changes two windows (source lost content, target gained a tab), so two tab bar notifications — missing the target's leaves a new window with an empty tab bar.
#[test]
fn move_slot_to_window_notifies_both_windows() {
    let w = World::new();
    let (view, slot, _) = w.view_with_filled_slot();
    let layout_before = w.layout_events();
    let tabs_before = w.tab_events();

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert_eq!(
        w.layout_events() - layout_before,
        1,
        "one new layout of the original view"
    );
    let tab_payloads = w.ev.tabs.lock().unwrap();
    let sent: Vec<&str> = tab_payloads[tabs_before..]
        .iter()
        .map(|t| t.label.as_str())
        .collect();
    assert_eq!(
        sent,
        vec![MAIN_WINDOW_LABEL, moved.window.as_str()],
        "the tab bars update in the order original window → target window"
    );
}

// Moving to an existing window answers that window's persistent id · number (TRD S26-window-chrome §3-2).
#[test]
fn move_slot_to_window_into_an_existing_window_answers_that_windows_id_and_number() {
    let w = World::new();
    let popout = w.popup();
    let (view, slot, _) = w.view_with_filled_slot();
    let moved = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(popout.clone()),
    )
    .unwrap();
    let tabs = apply::list_tabs(&w.state, &popout).unwrap();
    assert_eq!(
        (
            moved.window.as_str(),
            moved.window_id.as_str(),
            moved.number
        ),
        (popout.as_str(), tabs.window_id.as_str(), 2)
    );

    let (view, slot) = {
        let back = moved.tab;
        (back, w.slots(back)[0])
    };
    let home = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(MAIN_WINDOW_LABEL.to_string()),
    )
    .unwrap();
    assert_eq!(
        (home.window.as_str(), home.window_id.as_str(), home.number),
        (MAIN_WINDOW_LABEL, "main", 1)
    );
}

// TRD S21-slot-docking §8-1 ⑬ — fresh-build order: stage A (temporary View) → `open` → stage C → notification → `record_placement` (the first placement record comes after the notification).
#[test]
fn move_slot_to_window_into_a_new_window_records_the_placement_after_the_notifications() {
    let w = World::new();
    let (view, slot, _) = w.view_with_filled_slot();
    let views_before = w.view_count();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        assert_eq!(
            state.0.lock().unwrap().views.len(),
            views_before + 1,
            "the phase A temporary View stands before opening"
        );
    }));
    w.journal.take();

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    let label = moved.window;
    assert_eq!(
        w.journal.take(),
        [
            format!("open:{label}"),
            "layout".to_string(),
            format!("tabs:{MAIN_WINDOW_LABEL}"),
            format!("tabs:{label}"),
            format!("place:{label}"),
        ]
    );
}

// ── move_slot_to_window: prewarmed window (TRD S21-slot-docking §8-1 ⑬ · ADR-0299) ──

#[test]
fn move_slot_to_window_opens_the_prewarmed_window_and_commits_after_the_notifications() {
    let w = World::new();
    let (view, slot, content) = w.view_with_filled_slot();
    let spare = w.prewarm();
    let views_before = w.view_count();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        assert_eq!(
            state.0.lock().unwrap().views.len(),
            views_before + 1,
            "the phase A temporary View stands before opening"
        );
    }));
    w.journal.take();

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert_eq!(
        moved.window, spare,
        "opens with the handed-over window's label"
    );
    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{spare}"),
            format!("open:{spare}"),
            "layout".to_string(),
            format!("tabs:{MAIN_WINDOW_LABEL}"),
            format!("tabs:{spare}"),
            format!("committed:{spare}"),
            format!("place:{spare}"),
        ]
    );
    let tab = &apply::list_tabs(&w.state, &spare).unwrap().tabs[0];
    assert_eq!(
        (tab.name.as_str(), tab.named),
        ("Agent", false),
        "the new window's tab is auto-named — the name of the moved area (an agent not in the ledger)"
    );
    let moved_layout = w.snapshot(moved.tab).layout;
    assert_eq!(
        tree::find_slot(&moved_layout, tree::first_slot_id(&moved_layout)),
        Some(&content)
    );
}

// If stage A rejects (a nonexistent slot), there is no opened window — only the handed-over window is taken back.
#[test]
fn move_slot_to_window_refused_before_the_open_gives_the_prewarmed_window_back() {
    let w = World::new();
    let view = w.main_active();
    let spare = w.prewarm();
    w.journal.take();

    let err = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        Uuid::new_v4(),
        None,
    )
    .unwrap_err();

    assert!(err.contains("slot not found"), "err={err}");
    assert_eq!(
        w.journal.take(),
        [format!("claim:{spare}"), format!("release:{spare}")]
    );
    assert!(w.host.opened.lock().unwrap().is_empty());
}

// If the handed-over window's `open` is `Err`, the window port has withdrawn that window — only the temporary View is reverted, and there is no commit · take-back.
#[test]
fn move_slot_to_window_whose_prewarmed_window_fails_to_open_rolls_back_without_a_release() {
    let w = World::failing_host();
    let (view, slot, content) = w.view_with_filled_slot();
    let spare = w.prewarm();
    let views_before = w.view_count();
    w.journal.take();

    assert!(apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .is_err());

    assert_eq!(
        w.journal.take(),
        [format!("claim:{spare}"), format!("open:{spare}")]
    );
    assert_eq!(
        w.view_count(),
        views_before,
        "the temporary View was reaped"
    );
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content)
    );
}

// If stage C rejects (a window of the same label stood in the model while opening), the handed-over window is not closed but taken back.
#[test]
fn move_slot_to_window_refused_at_the_attach_gives_the_prewarmed_window_back() {
    let w = World::new();
    let (view, slot, content) = w.view_with_filled_slot();
    let spare = w.prewarm();
    let taken = spare.clone();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state.0.lock().unwrap().create_window(&taken).unwrap();
    }));
    w.journal.take();

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap_err();

    assert!(err.contains("tab insertion failed"), "err={err}");
    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{spare}"),
            format!("open:{spare}"),
            format!("release:{spare}"),
        ]
    );
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content)
    );
}

// Even if the window drops out of the model while notifying (first tab notification) before the commit, the commit passes the claim ticket on — closing it is the window port's job (TRD §3-9 · I27 · I31).
#[test]
fn move_slot_to_window_commits_the_claim_even_if_the_window_left_the_model_before_it() {
    let w = World::new();
    let (view, slot, _) = w.view_with_filled_slot();
    let spare = w.prewarm();
    let gone = spare.clone();
    *w.ev.on_tabs.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state.0.lock().unwrap().close_window(&gone).unwrap();
    }));
    w.host.vanished.lock().unwrap().push(spare.clone());
    w.journal.take();

    apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    let journal = w.journal.take();
    assert_eq!(
        journal[journal.len() - 2..],
        [format!("committed:{spare}"), format!("place:{spare}")]
    );
    assert!(!w.window_exists(&spare));
    assert!(
        w.host.closed.lock().unwrap().is_empty(),
        "the apply service does not close"
    );
}

// A poisoned lock at stage C leaves no opened window: a new one is closed, a handed-over one taken back (the temporary View cannot be withdrawn — as in `rollback_detached`).
#[test]
fn move_slot_to_window_on_a_poisoned_lock_withdraws_the_window_it_opened() {
    for prewarmed in [false, true] {
        let w = World::new();
        let (view, slot, _) = w.view_with_filled_slot();
        let spare = prewarmed.then(|| w.prewarm());
        *w.host.during_open.lock().unwrap() = Some(Box::new(poison));
        w.journal.take();

        assert!(apply::move_slot_to_window(
            &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
        )
        .is_err());

        let expected = match spare {
            Some(label) => vec![
                format!("claim:{label}"),
                format!("open:{label}"),
                format!("release:{label}"),
            ],
            None => vec![
                format!("open:{}", popup_label(1)),
                format!("close:{}", popup_label(1)),
            ],
        };
        assert_eq!(w.journal.take(), expected, "prewarmed={prewarmed}");
        assert!(w.host.placed.lock().unwrap().is_empty());
    }
}

/// The subscription is not cut while switching windows: the agent leaves the source slot and appears in the target tab at the same moment; a resync computed before attach or run after close would catch 1→0 and kill a live subscription.
#[test]
fn move_slot_to_window_keeps_the_agent_subscribed_across_the_move() {
    let w = World::new();
    let (view, slot, _) = w.view_with_filled_slot();

    apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert!(
        w.unsubscribed().is_empty(),
        "still visible in the window it moved to, so there is nothing to unsubscribe: {:?}",
        w.unsubscribed()
    );
}

#[test]
fn move_slot_to_window_into_an_existing_window_adds_a_tab() {
    let w = World::new();
    let target = w.popup();
    let tabs_before = apply::list_tabs(&w.state, &target).unwrap().tabs.len();
    let placed_before = w.host.placed.lock().unwrap().len();
    let (view, slot, _) = w.view_with_filled_slot();
    let spare = w.prewarm();
    let asked = w.claims_asked();

    let moved = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(target.clone()),
    )
    .unwrap();

    assert_eq!(moved.window, target, "does not open a new window");
    assert_eq!(
        w.host.placed.lock().unwrap().len(),
        placed_before,
        "the place of an existing window is recorded by the event"
    );
    let tabs = apply::list_tabs(&w.state, &target).unwrap();
    assert_eq!(tabs.tabs.len(), tabs_before + 1);
    assert_eq!(tabs.active, moved.tab);
    w.assert_spare_not_asked(&spare, asked);
}

// ADR-0228
#[test]
fn move_slot_to_window_moves_an_empty_slot_and_promotes_its_sibling() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let sibling = apply::split_slot(&w.state, &w.subs, &w.ev, view, slot, SplitDir::LeftRight)
        .expect("split");

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert_eq!(&*w.host.opened.lock().unwrap(), &[moved.window.clone()]);
    assert_eq!(
        w.slots(view),
        vec![sibling],
        "the original slot is closed and the sibling inherits the place"
    );
    let landed = apply::list_tabs(&w.state, &moved.window).unwrap();
    assert_eq!(landed.active, moved.tab);
    let landed_slots = w.slots(moved.tab);
    assert_eq!(landed_slots.len(), 1);
    assert_eq!(
        tree::find_slot(&w.snapshot(moved.tab).layout, landed_slots[0]),
        Some(&SlotContent::Empty),
        "the new tab is a single empty area"
    );
    assert!(w.unsubscribed().is_empty(), "{:?}", w.unsubscribed());
}

#[test]
fn move_slot_to_window_of_a_lone_empty_slot_leaves_a_fresh_empty_slot() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);

    apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    let left = w.slots(view);
    assert_eq!(left.len(), 1);
    assert_ne!(
        left[0], slot,
        "it is a newly standing area, not the moved one"
    );
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, left[0]),
        Some(&SlotContent::Empty)
    );
}

// The rejection names the real cause — calling a nonexistent area/tab an "empty slot" makes the caller fix the wrong thing.
#[test]
fn move_slot_to_window_refuses_a_missing_slot_or_view_with_the_real_cause() {
    let w = World::new();
    let view = w.main_active();
    let ghost = Uuid::new_v4();
    let views_before = w.view_count();

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, ghost, None,
    )
    .unwrap_err();
    assert!(err.contains("slot not found"), "err={err}");
    assert!(!err.contains("empty slot"), "err={err}");

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, ghost, ghost, None,
    )
    .unwrap_err();
    assert!(err.contains("view not found"), "err={err}");

    assert!(
        w.host.opened.lock().unwrap().is_empty(),
        "does not open a window either"
    );
    assert_eq!(w.view_count(), views_before, "leaves no temporary View");
}

/// If the empty area being moved is filled during the window build the source is not closed (even with an `Empty` comparison base, "close only if as moved" holds) — else the content filled meanwhile stays on no screen.
#[test]
fn move_slot_to_window_keeps_an_empty_source_that_was_filled_during_the_window_build() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .set_slot_content(view, slot, SlotContent::AgentList)
            .unwrap();
    }));

    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();

    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::AgentList),
        "the content filled in the meantime is not deleted"
    );
    let landed_slot = w.slots(moved.tab)[0];
    assert_eq!(
        tree::find_slot(&w.snapshot(moved.tab).layout, landed_slot),
        Some(&SlotContent::Empty),
        "the target tab stays as moved (an empty area)"
    );
}

/// Measures that the temporary View is actually reclaimed: counting windows stays green with the whole rollback deleted while owner-less Views pile up in `views` with every retry (the ④ endpoint of the `apply/slot_move.rs` owner-less tmp_view invariant).
#[test]
fn move_slot_to_window_rolls_back_when_the_window_cannot_be_built() {
    let w = World::failing_host();
    let (view, slot, content) = w.view_with_filled_slot();
    let views_before = w.view_count();
    let resyncs_before = w.resyncs();

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap_err();

    assert!(err.contains("window creation failed"), "err={err}");
    assert!(
        w.host.placed.lock().unwrap().is_empty(),
        "a window that failed to open is not recorded"
    );
    assert_eq!(
        w.view_count(),
        views_before,
        "the temporary View was not reclaimed — a ghost View would pile up for every failed pop-out"
    );
    assert_eq!(
        w.resyncs() - resyncs_before,
        2,
        "phase A re-sync + rollback re-sync = 2 (1 if the rollback is missing)"
    );
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content),
        "on build failure the source slot stays — the user does not lose content"
    );
}

/// Sets up the state only `is_open` can filter: the target window is alive in the model but its OS window vanished (`Destroyed` cleanup not yet run). The model re-validation of `insert_tab_into` lets it through, so without `is_open` the content becomes a tab of a screenless window and the source slot closes onto no screen.
#[test]
fn move_slot_to_window_rejects_a_target_whose_os_window_is_gone() {
    let w = World::new();
    let target = w.popup();
    w.host.closed.lock().unwrap().push(target.clone());
    let (view, slot, content) = w.view_with_filled_slot();
    let views_before = w.view_count();
    let tabs_before = apply::list_tabs(&w.state, &target).unwrap().tabs.len();

    let err = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(target.clone()),
    )
    .unwrap_err();

    assert!(err.contains("target window not found"), "err={err}");
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content),
        "a refusal must be a no-op — closing the source slot would leave the content on no screen"
    );
    assert_eq!(
        apply::list_tabs(&w.state, &target).unwrap().tabs.len(),
        tabs_before,
        "no tab is pushed into a window with no screen"
    );
    assert_eq!(
        w.view_count(),
        views_before,
        "the temporary View is reclaimed too"
    );
}

#[test]
fn move_slot_to_window_rejects_an_unknown_target_label() {
    let w = World::new();
    let (view, slot, content) = w.view_with_filled_slot();
    let views_before = w.view_count();

    let err = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some("no-such".to_string()),
    )
    .unwrap_err();

    assert!(err.contains("target window not found"), "err={err}");
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content),
        "a refusal must be a no-op"
    );
    assert_eq!(w.view_count(), views_before, "temporary View reclaimed");
}

// ── spawn_into ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn spawn_into_creates_tab_and_places_agent() {
    let w = World::new();
    let agent = Uuid::new_v4();
    let spawner = Spawner::ok(&w.state, agent);

    let id = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap()
    .id;

    assert_eq!(id, agent.to_string());
    assert_eq!(spawner.calls(), 1);
    assert_eq!(&*spawner.cwds.lock().unwrap(), &["C:/tmp".to_string()]);
    let placed = w.main_active();
    let slots = w.slots(placed);
    assert_eq!(slots.len(), 1, "new tab = one empty root");
    assert_eq!(
        tree::find_slot(&w.snapshot(placed).layout, slots[0]),
        Some(&SlotContent::Agent {
            agent_id: agent.to_string()
        })
    );
    assert_eq!(w.layout_events(), 1);
}

/// ★The shell keeps no id list of its own★ — an unknown id goes to the daemon as typed, which refuses it with the
/// unknown-harness wording before anything starts (ADR-0441: one authority; a shell list could go stale). Its refusal
/// comes back as is and nothing is placed.
#[tokio::test]
async fn spawn_into_forwards_an_unknown_backend_to_the_daemon() {
    let w = World::new();
    let refusal = "unknown harness 'codx' (unknown variant `codx`, expected `claude` or `codex`). Not spawned.";
    let spawner = Spawner::new(&w.state, Err(refusal.to_string().into()));

    let err = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        Some("codx".to_string()),
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert_eq!(err.message, refusal, "the daemon's text comes back as is");
    assert_eq!(
        &*spawner.backends.lock().unwrap(),
        &[Some(SpawnChoice {
            harness: "codx".into(),
            mode: None
        })],
        "the word reached the daemon as typed"
    );
    assert_eq!(w.resyncs(), 0, "nothing placed");
}

/// A word goes to the port as typed — the daemon folds and checks it (ADR-0441). The shell does not look at policy
/// either (the daemon's `SpawnByCwd` handling does, ADR-0279).
#[tokio::test]
async fn spawn_into_forwards_a_known_backend() {
    for word in ["claude", " claude ", "codex", " Codex "] {
        let w = World::new();
        let agent = Uuid::new_v4();
        let spawner = Spawner::ok(&w.state, agent);

        let id = apply::spawn_into(
            &w.state,
            &w.subs,
            &w.ev,
            &spawner,
            MAIN_WINDOW_LABEL,
            None,
            None,
            Some(word.to_string()),
            "C:/tmp".to_string(),
        )
        .await
        .unwrap()
        .id;

        assert_eq!(id, agent.to_string());
        assert_eq!(
            &*spawner.backends.lock().unwrap(),
            &[Some(SpawnChoice {
                harness: word.to_string(),
                mode: None
            })],
            "{word}"
        );
    }
}

#[tokio::test]
async fn spawn_into_accepts_blank_backend_as_unspecified() {
    let w = World::new();
    let agent = Uuid::new_v4();
    let spawner = Spawner::ok(&w.state, agent);
    let tabs_before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .tabs
        .len();

    let id = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        Some("   ".to_string()),
        "C:/tmp".to_string(),
    )
    .await
    .unwrap()
    .id;

    // A blank backend passed as "unspecified" is told from the rejection path only after the layout step too (rejection: zero spawns, zero layouts).
    assert_eq!(spawner.calls(), 1);
    // The shell invents no default — unspecified goes to the port as unspecified (rejecting the absence is the daemon's job, one source for the "fill which field" message).
    assert_eq!(&*spawner.backends.lock().unwrap(), &[None]);
    assert_eq!(id, agent.to_string());
    let placed = w.main_active();
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .tabs
            .len(),
        tabs_before + 1,
        "tab=None → a new tab"
    );
    let slots = w.slots(placed);
    assert_eq!(
        tree::find_slot(&w.snapshot(placed).layout, slots[0]),
        Some(&SlotContent::Agent {
            agent_id: agent.to_string()
        })
    );
}

#[tokio::test]
async fn spawn_into_rejects_slot_without_tab_before_spawning() {
    let w = World::new();
    let spawner = Spawner::ok(&w.state, Uuid::new_v4());

    let err = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        Some(Uuid::new_v4()),
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert!(err.message.contains("Not spawned"), "err={err}");
    assert_eq!(spawner.calls(), 0, "orphan-tab guard = pre-spawn");
}

#[tokio::test]
async fn spawn_into_reports_live_agent_when_placement_fails() {
    let w = World::new();
    let main = w.main_active();
    let taken = w.empty_slot(main);
    w.put_agent(main, taken);
    let agent = Uuid::new_v4();
    let spawner = Spawner::ok(&w.state, agent);

    let err = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        Some(main),
        Some(taken),
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert_eq!(
        spawner.calls(),
        1,
        "the spawn already happened (no hard rollback)"
    );
    assert!(
        err.message.contains(&agent.to_string()),
        "the living agent id is embedded in the error to prevent an invisible agent: err={err}"
    );
}

/// A given tab places the agent in that tab's window; for another window or a nonexistent tab nothing launches, so an agent with no place does not survive (TRD S28 §7).
#[tokio::test]
async fn spawn_into_takes_the_window_from_the_tab_and_refuses_a_foreign_one_before_spawning() {
    let w = World::new();
    let label = w.popup();
    let foreign_tab = apply::list_tabs(&w.state, &label).unwrap().active;

    for (window, tab) in [
        (MAIN_WINDOW_LABEL, foreign_tab),
        (MAIN_WINDOW_LABEL, Uuid::new_v4()),
    ] {
        let never = Spawner::ok(&w.state, Uuid::new_v4());
        let version = w.version();
        let err = apply::spawn_into(
            &w.state,
            &w.subs,
            &w.ev,
            &never,
            window,
            Some(tab),
            None,
            None,
            "C:/tmp".to_string(),
        )
        .await
        .unwrap_err();
        assert_eq!(never.calls(), 0, "{tab}: does not spawn");
        assert!(err.message.contains("Not spawned"), "err={err}");
        assert_eq!(w.version(), version);
    }

    let agent = Uuid::new_v4();
    let spawner = Spawner::ok(&w.state, agent);
    let placed = apply::spawn_into_placed(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        None,
        Some(foreign_tab),
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap();
    assert_eq!(placed.out.id, agent.to_string());
    assert_eq!(
        (placed.at.window.as_str(), placed.at.view),
        (label.as_str(), foreign_tab)
    );
    assert_eq!(placed.rows.len(), 1, "the placed tab's row");
    assert_invariants(&w);
}

#[tokio::test]
async fn spawn_into_propagates_spawn_failure_untouched() {
    let w = World::new();
    let spawner = Spawner::failing(&w.state);

    let err = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert_eq!(
        err,
        SpawnRefusal::from("spawn failed: daemon refused".to_string())
    );
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .tabs
            .len(),
        1,
        "if the spawn fails, no tab is made either"
    );
    assert_eq!(w.resyncs(), 0);
}

/// A daemon refusal of a known word makes one trip to the daemon and returns as is with no layout (ADR-0279 · ADR-0441): the shell passes the word through only the port net, returns the port's `Err` message untouched and leaves the layout. `spawn_into_propagates_spawn_failure_untouched` has no word, so it cannot measure that. The message imitates the daemon's mode refusal; the shell does not read it.
#[tokio::test]
async fn spawn_into_passes_a_daemon_refusal_through_without_placing() {
    let w = World::new();
    let refusal = "agent harness 'codex' does not launch in Terminal mode now (it launches in: StreamJson). Not spawned.";
    let spawner = Spawner::new(&w.state, Err(refusal.to_string().into()));

    let err = apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        Some("codex".to_string()),
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert_eq!(
        spawner.calls(),
        1,
        "the shell does not check the harness and asks the daemon"
    );
    assert_eq!(
        &*spawner.backends.lock().unwrap(),
        &[Some(SpawnChoice {
            harness: "codex".into(),
            mode: None
        })],
        "the chosen word reached the port"
    );
    assert_eq!(err.message, refusal, "the daemon text comes back as is");
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .tabs
            .len(),
        1,
        "on refusal no tab is made either"
    );
    assert_eq!(w.resyncs(), 0);
}

/// ★The daemon's structured refusal reaches the caller whole★ (ADR-0348) — the block reasons and the created-asleep id
/// travel next to the text, and the agent the daemon left asleep is not placed (it did not start).
#[tokio::test]
async fn spawn_into_passes_the_structured_daemon_refusal_through_without_placing() {
    let w = World::new();
    let asleep = Uuid::new_v4();
    let refusal = SpawnRefusal {
        message: format!("INTERNAL: agent 'a' ({asleep}) was created but did not start"),
        launch_blocked: serde_json::json!({ "reasons": [{ "kind": "missing" }] })
            .as_object()
            .cloned(),
        created_agent_id: Some(asleep),
        live_agent_id: None,
        notices: Vec::new(),
    };
    let spawner = Spawner::new(&w.state, Err(refusal.clone()));

    let err = apply::spawn_into_placed(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        None,
        None,
        None,
        Some("claude".to_string()),
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();

    assert_eq!(err, refusal);
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .tabs
            .len(),
        1,
        "the asleep agent is not placed"
    );
    assert_eq!(w.resyncs(), 0);
}

/// The notices of a spawn ride on its outcome — placed, or refused at placement (M11: the daemon may have recorded them
/// as shown, so a placement failure must not drop them).
// ADR-0348
#[tokio::test]
async fn the_spawn_notices_reach_the_caller_placed_or_not() {
    let notices = vec![serde_json::json!({ "code": "skipped-field", "args": {}, "text": "t" })];
    let started = |agent: Uuid| SpawnedAgent {
        id: agent.to_string(),
        notices: notices.clone(),
        runtime: None,
        notice_token: None,
        notices_changed: false,
    };

    let w = World::new();
    let agent = Uuid::new_v4();
    let spawner = Spawner::new(&w.state, Ok(started(agent)));
    let placed = apply::spawn_into_placed(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        None,
        None,
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap();
    assert_eq!(placed.out, started(agent));

    let w = World::new();
    let main = w.main_active();
    let taken = w.empty_slot(main);
    w.put_agent(main, taken);
    let agent = Uuid::new_v4();
    let spawner = Spawner::new(&w.state, Ok(started(agent)));
    let err = apply::spawn_into_placed(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        None,
        Some(main),
        Some(taken),
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap_err();
    assert!(err.message.contains(&agent.to_string()), "{err}");
    assert_eq!(err.notices, notices, "placement failed after the spawn");
    assert_eq!(
        err.live_agent_id,
        Some(agent.to_string()),
        "the running agent, by id"
    );
    assert_eq!((err.launch_blocked, err.created_agent_id), (None, None));
}

// ── set_split_ratio (ADR-0227 — the layout notification only on Applied) ──────

impl World {
    fn split_view(&self) -> (Uuid, Uuid) {
        let view = self.main_active();
        let slot = self.empty_slot(view);
        apply::split_slot(
            &self.state,
            &self.subs,
            &self.ev,
            view,
            slot,
            SplitDir::LeftRight,
        )
        .unwrap();
        (view, self.snapshot(view).split_rects[0].split_id)
    }

    fn last_layout(&self) -> ViewSnapshot {
        self.ev
            .layout
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("layout notification")
    }
}

#[test]
fn set_split_ratio_applied_notifies_the_layout_once_with_the_new_ratio_and_rects() {
    let w = World::new();
    let (view, split) = w.split_view();
    let (layout_before, tabs_before, resyncs_before) =
        (w.layout_events(), w.tab_events(), w.resyncs());

    let got = apply::set_split_ratio(&w.state, &w.ev, view, split, 0.3).unwrap();

    assert_eq!(got.outcome, SplitRatioOutcome::Applied);
    assert_eq!(got.ratio, 0.3);
    assert_eq!(
        w.layout_events(),
        layout_before + 1,
        "exactly 1 layout notification"
    );
    assert_eq!(w.tab_events(), tabs_before, "0 tab notifications");
    assert_eq!(
        w.resyncs(),
        resyncs_before,
        "routing unchanged — no re-sync"
    );

    let snap = w.last_layout();
    assert_eq!(snap.view_id, view);
    assert_eq!(
        got.version, snap.version,
        "returned version == notified snapshot version"
    );
    let LayoutNode::Split { ratio, .. } = &snap.layout else {
        panic!("should be a split tree: {:?}", snap.layout)
    };
    assert_eq!(*ratio, 0.3);
    let rect = snap
        .split_rects
        .iter()
        .find(|r| r.split_id == split)
        .expect("split rectangle");
    assert_eq!(
        rect.at, 0.3,
        "the rectangle is computed with the new ratio too"
    );
    let left = snap
        .slot_rects
        .iter()
        .find(|r| r.x0 == 0.0)
        .expect("left area");
    assert_eq!(left.x1, 0.3, "a = the left area is 30%");
}

#[test]
fn set_split_ratio_unchanged_or_too_small_notifies_nothing() {
    let w = World::new();
    let (view, split) = w.split_view();
    let events_before = (w.layout_events(), w.tab_events());
    let version = w.snapshot(view).version;

    let same = apply::set_split_ratio(&w.state, &w.ev, view, split, 0.5).unwrap();
    assert_eq!(same.outcome, SplitRatioOutcome::Unchanged);
    assert_eq!(same.ratio, 0.5);

    apply::report_window_canvas(&w.state, MAIN_WINDOW_LABEL, 300, 300).unwrap();
    let mut big_min = one_px_border();
    big_min.min_pane_px = 200;
    apply::report_ui_metrics(&w.state, MAIN_WINDOW_LABEL, big_min).unwrap();
    let small = apply::set_split_ratio(&w.state, &w.ev, view, split, 0.3).unwrap();
    assert_eq!(small.outcome, SplitRatioOutcome::TooSmall);
    assert_eq!(small.ratio, 0.5, "the current value as is");

    assert_eq!(
        (w.layout_events(), w.tab_events()),
        events_before,
        "an unchanged outcome announces nothing"
    );
    assert_eq!(w.snapshot(view).version, version, "version unchanged");
}

#[test]
fn set_split_ratio_unknown_split_is_err_without_notify() {
    let w = World::new();
    let (view, split) = w.split_view();
    let events_before = (w.layout_events(), w.tab_events());

    let err = apply::set_split_ratio(&w.state, &w.ev, view, Uuid::new_v4(), 0.3).unwrap_err();
    assert!(err.contains("split not found"), "err={err}");
    let err = apply::set_split_ratio(&w.state, &w.ev, view, split, f64::NAN).unwrap_err();
    assert!(err.contains("ratio refused"), "err={err}");

    assert_eq!((w.layout_events(), w.tab_events()), events_before);
}

/// A port that interjects another write right where it receives the notification — a lock released and the global counter re-read would make the returned version off by this write.
struct Meddler {
    inner: Recorder,
    state: LayoutState,
}

impl LayoutEvents for Meddler {
    fn layout_updated(&self, snapshot: &ViewSnapshot) {
        self.inner.layout_updated(snapshot);
        let mut mgr = self.state.0.lock().unwrap();
        mgr.rename_tab(snapshot.view_id, "interleaved write".to_string())
            .unwrap();
    }

    fn window_tabs_updated(&self, tabs: &WindowTabsPayload) {
        self.inner.window_tabs_updated(tabs);
    }
}

#[test]
fn set_split_ratio_returns_the_notified_snapshots_version_not_a_later_one() {
    let w = World::new();
    let (view, split) = w.split_view();
    let meddler = Meddler {
        inner: Recorder::new(&w.state, Journal::default()),
        state: w.state.clone(),
    };

    let got = apply::set_split_ratio(&w.state, &meddler, view, split, 0.3).unwrap();

    let notified = meddler
        .inner
        .layout
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("notification 1");
    assert_eq!(got.version, notified.version);
    assert!(
        w.snapshot(view).version > got.version,
        "precondition: the interleaved write raised the global counter"
    );
}

fn assert_notified(w: &World, write: &str) {
    assert!(
        !w.ev.take_order().is_empty(),
        "{write}: there must be a notification"
    );
}

#[tokio::test]
async fn every_notifying_write_notifies() {
    let w = World::new();
    let main = w.main_active();
    let slot = w.empty_slot(main);

    let tab = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    assert_notified(&w, "create_tab");
    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, main).unwrap();
    assert_notified(&w, "switch_tab");
    let added =
        apply::split_slot(&w.state, &w.subs, &w.ev, main, slot, SplitDir::LeftRight).unwrap();
    assert_notified(&w, "split_slot");
    apply::focus_slot(&w.state, &w.ev, main, slot).unwrap();
    assert_notified(&w, "focus_slot");
    let split = w.snapshot(main).split_rects[0].split_id;
    let ratio = apply::set_split_ratio(&w.state, &w.ev, main, split, 0.3).unwrap();
    assert_eq!(ratio.outcome, SplitRatioOutcome::Applied);
    assert_notified(&w, "set_split_ratio");
    apply::rename_tab(&w.state, &w.ev, main, "name".to_string()).unwrap();
    assert_notified(&w, "rename_tab");
    apply::assign_agent(
        &w.state,
        &w.subs,
        &w.ev,
        main,
        slot,
        Uuid::new_v4().to_string(),
    )
    .unwrap();
    assert_notified(&w, "assign_agent");
    apply::set_slot_content(
        &w.state,
        &w.subs,
        &w.ev,
        main,
        added,
        SlotContent::AgentList,
    )
    .unwrap();
    assert_notified(&w, "set_slot_content");
    apply::set_usage_slot(&w.state, &w.subs, &w.ev, main, added, Some(false), None).unwrap();
    assert_notified(&w, "set_usage_slot");
    apply::close_slot(&w.state, &w.subs, &w.ev, main, added).unwrap();
    assert_notified(&w, "close_slot");
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, tab).unwrap();
    assert_notified(&w, "close_tab");
    apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, main, slot, None,
    )
    .unwrap();
    assert_notified(&w, "move_slot_to_window");
    let spawner = Spawner::ok(&w.state, Uuid::new_v4());
    apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap();
    assert_notified(&w, "spawn_into");
}

#[test]
fn writes_that_change_nothing_notify_nothing() {
    let w = World::new();
    let (view, split) = w.split_view();
    let label = w.popup();
    let popup_tab = apply::list_tabs(&w.state, &label).unwrap().active;
    let focused = w.snapshot(view).focused_slot_id.unwrap();
    w.ev.take_order();
    let version = w.version();

    apply::focus_slot(&w.state, &w.ev, view, focused).unwrap();
    let wrote = apply::focus_slot_at(
        &w.state,
        &w.ev,
        &Target::Slot {
            view: None,
            slot: focused,
        },
    )
    .unwrap();
    assert_eq!(wrote.at.slot, Some(focused));
    assert_eq!(
        wrote.rows.iter().map(|row| row.focused).collect::<Vec<_>>(),
        [false, true],
        "the answer keeps the tab's rows, with the split-off slot focused"
    );
    assert_eq!(w.version(), version, "an unchanged focus writes no state");
    apply::create_tab(&w.state, &w.subs, &w.ev, "no-such", None).unwrap_err();
    apply::rename_tab(&w.state, &w.ev, Uuid::new_v4(), "x".to_string()).unwrap_err();
    apply::focus_slot(&w.state, &w.ev, view, Uuid::new_v4()).unwrap_err();
    let same = apply::set_split_ratio(&w.state, &w.ev, view, split, 0.5).unwrap();
    assert_eq!(same.outcome, SplitRatioOutcome::Unchanged);
    apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        Uuid::new_v4(),
        None,
    )
    .unwrap_err();
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, &label, popup_tab).unwrap();

    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
}

// ── OS window title (TRD S26-window-chrome §2-4 ② · §4-4 · §10-2) ──

// Current title per window — picked up by lookup.
fn titles(w: &World) -> BTreeMap<String, String> {
    apply::list_windows(&w.state)
        .unwrap()
        .into_iter()
        .map(|label| {
            let title = apply::list_tabs(&w.state, &label).unwrap().title;
            (label, title)
        })
        .collect()
}

// The picture before one write — [`TitleCheck::after`] measures invariant 2: every window whose title changed (including a new one) was announced by that write with a larger tab-list version, and its last notification carries the current title.
struct TitleCheck {
    titles: BTreeMap<String, String>,
    version: u64,
    seen: usize,
}

impl TitleCheck {
    fn before(w: &World) -> Self {
        TitleCheck {
            titles: titles(w),
            version: w.version(),
            seen: w.ev.tabs.lock().unwrap().len(),
        }
    }

    // `changes` = which window's title this write changes — a pair so that running only non-title writes does not pass vacuously.
    fn after(self, w: &World, write: &str, changes: bool) {
        let after = titles(w);
        let sent = w.ev.tabs.lock().unwrap()[self.seen..].to_vec();
        let changed: Vec<&String> = after
            .iter()
            .filter(|(label, title)| self.titles.get(*label) != Some(*title))
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            !changed.is_empty(),
            changes,
            "{write}: windows whose title changed {changed:?}"
        );
        for label in changed {
            let last = sent
                .iter()
                .rev()
                .find(|t| &t.label == label)
                .unwrap_or_else(|| {
                    panic!("{write}: did not announce {label}, whose title changed")
                });
            assert_eq!(last.title, after[label], "{write}: {label}");
            assert!(
                last.version > self.version,
                "{write}: announced {label} with an old version"
            );
        }
    }
}

fn title_write<T>(w: &World, write: &str, changes: bool, run: impl FnOnce() -> T) -> T {
    let check = TitleCheck::before(w);
    let out = run();
    check.after(w, write, changes);
    out
}

// Every write that changes a title (window · tab · slot · name ledger · move · docking · spawn) announces that window with a new version.
#[tokio::test]
async fn every_write_that_changes_a_window_title_announces_that_window_at_a_new_version() {
    let w = World::new();
    let first = w.main_active();
    let slot = w.empty_slot(first);
    let agent = Uuid::new_v4().to_string();
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "Empty slot - Engram:1");

    let popup = title_write(&w, "create_window", true, || {
        apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
            .unwrap()
            .window
    });
    let work = title_write(&w, "create_tab", true, || {
        apply::create_tab(
            &w.state,
            &w.subs,
            &w.ev,
            MAIN_WINDOW_LABEL,
            Some("work".to_string()),
        )
        .unwrap()
    });
    title_write(&w, "switch_tab", true, || {
        apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first).unwrap()
    });
    title_write(&w, "switch_tab_if", true, || {
        apply::switch_tab_if(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, work, first).unwrap()
    });
    title_write(&w, "switch_tab", true, || {
        apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first).unwrap()
    });
    title_write(&w, "assign_agent", true, || {
        apply::assign_agent(&w.state, &w.subs, &w.ev, first, slot, agent.clone()).unwrap()
    });
    title_write(&w, "agent_names_updated", true, || {
        apply::agent_names_updated(&w.state, &w.ev, &[(agent.clone(), "myproj".to_string())])
            .unwrap()
    });
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "myproj - Engram:1");
    let added = title_write(&w, "split_slot", true, || {
        apply::split_slot(&w.state, &w.subs, &w.ev, first, slot, SplitDir::LeftRight).unwrap()
    });
    title_write(&w, "focus_slot", true, || {
        apply::focus_slot(&w.state, &w.ev, first, slot).unwrap()
    });
    title_write(&w, "set_slot_content", true, || {
        apply::set_slot_content(
            &w.state,
            &w.subs,
            &w.ev,
            first,
            slot,
            SlotContent::AgentList,
        )
        .unwrap()
    });
    title_write(&w, "set_usage_slot", true, || {
        apply::set_usage_slot(&w.state, &w.subs, &w.ev, first, slot, Some(false), None).unwrap()
    });
    title_write(&w, "close_slot", true, || {
        apply::close_slot(&w.state, &w.subs, &w.ev, first, slot).unwrap()
    });
    assert_eq!(w.snapshot(first).focused_slot_id, Some(added));
    title_write(&w, "rename_tab", true, || {
        apply::rename_tab(&w.state, &w.ev, first, "name".to_string()).unwrap()
    });
    title_write(&w, "close_tab", true, || {
        apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, first).unwrap()
    });
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "work - Engram:1");
    let work_slot = w.empty_slot(work);
    title_write(&w, "move_slot_to_window(new window)", true, || {
        apply::move_slot_to_window(
            &w.state, &w.subs, &w.ev, &w.host, &w.labels, work, work_slot, None,
        )
        .unwrap()
    });
    let (view, filled, _) = w.view_with_filled_slot();
    title_write(&w, "move_slot_to_window(existing window)", true, || {
        apply::move_slot_to_window(
            &w.state,
            &w.subs,
            &w.ev,
            &w.host,
            &w.labels,
            view,
            filled,
            Some(popup.clone()),
        )
        .unwrap()
    });
    title_write(&w, "dock_tab(tab bar)", true, || {
        w.dock(
            work,
            DockDest::TabBar {
                window: popup.clone(),
                index: None,
                after: None,
            },
            FocusPolicy::Reveal,
        )
        .unwrap()
    });
    assert_eq!(titles(&w)[popup.as_str()], "work - Engram:2");
    title_write(&w, "dock_tab(new window)", true, || {
        w.dock(work, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
            .unwrap()
    });
    let spawner = Spawner::ok(&w.state, Uuid::new_v4());
    let check = TitleCheck::before(&w);
    apply::spawn_into(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        None,
        None,
        None,
        "C:/tmp".to_string(),
    )
    .await
    .unwrap();
    check.after(&w, "spawn_into", true);
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "Agent - Engram:1");
    title_write(&w, "language_changed", true, || {
        apply::language_changed(&w.state, &w.ev, Lang::Ko).unwrap()
    });
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "에이전트 - Engram:1"); // hangul-ok: the Korean UI table
}

// ADR-0373 — a language change renames automatic tabs, so it is a title write: a new version, every affected window announced.
#[test]
fn a_language_change_with_auto_named_tabs_bumps_and_announces_every_affected_window() {
    let w = World::new();
    let popup = w.popup();
    w.forget();
    let version = w.version();

    apply::language_changed(&w.state, &w.ev, Lang::Ko).unwrap();

    let mut sent: Vec<(String, String, u64)> =
        w.ev.tabs
            .lock()
            .unwrap()
            .iter()
            .map(|t| (t.label.clone(), t.title.clone(), t.version))
            .collect();
    sent.sort();
    assert_eq!(
        sent,
        [
            (
                MAIN_WINDOW_LABEL.to_string(),
                "빈 칸 - Engram:1".to_string(), // hangul-ok: the Korean UI table
                version + 1
            ),
            (popup, "빈 칸 - Engram:2".to_string(), version + 1), // hangul-ok: the Korean UI table
        ]
    );
    assert_eq!(w.version(), version + 1, "one bump for the whole change");
    assert_eq!(w.layout_events(), 0, "tab notifications only");

    w.forget();
    apply::language_changed(&w.state, &w.ev, Lang::Ko).unwrap();
    assert_eq!(w.tab_events(), 0, "the same language changes nothing");
    assert_eq!(w.version(), version + 1);
}

#[test]
fn a_language_change_with_only_named_tabs_does_not_bump() {
    let w = World::new();
    let main = w.main_active();
    apply::rename_tab(&w.state, &w.ev, main, "work".to_string()).unwrap();
    w.forget();
    let version = w.version();

    apply::language_changed(&w.state, &w.ev, Lang::Ko).unwrap();

    assert_eq!(w.tab_events(), 0);
    assert_eq!(w.version(), version);
    assert_eq!(titles(&w)[MAIN_WINDOW_LABEL], "work - Engram:1");
}

// One time at boot — announces all windows at the current version as it is and changes neither the version nor the model (TRD S26-window-chrome §4-4 ③).
#[test]
fn sync_titles_announces_every_window_once_at_the_current_version() {
    let w = World::new();
    let popup = w.popup();
    w.forget();
    let version = w.version();

    apply::sync_titles(&w.state, &w.ev).unwrap();

    let mut sent: Vec<(String, String, u64)> =
        w.ev.tabs
            .lock()
            .unwrap()
            .iter()
            .map(|t| (t.label.clone(), t.title.clone(), t.version))
            .collect();
    sent.sort();
    assert_eq!(
        sent,
        [
            (
                MAIN_WINDOW_LABEL.to_string(),
                "Empty slot - Engram:1".to_string(),
                version
            ),
            (popup, "Empty slot - Engram:2".to_string(), version),
        ]
    );
    assert_eq!(w.layout_events(), 0);
    assert_eq!(w.version(), version, "does not raise the version");
    assert_eq!(
        w.resyncs(),
        1,
        "no re-sync — the earlier 1 belongs to window creation"
    );
}

#[test]
fn sync_titles_on_a_poisoned_lock_is_err_without_notify() {
    let w = World::new();
    poison(&w.state);

    assert!(apply::sync_titles(&w.state, &w.ev).is_err());
    assert_eq!(w.tab_events(), 0);
}

// ── two measurement reports (ADR-0227) ────────────────────────────────────────
//
// These take no notification · resync ports, so "zero notifications" is guarded by the signature; measured here: the version is unchanged and no sibling command's notification goes out with success or failure.

fn one_px_border() -> UiMetrics {
    UiMetrics {
        frame_insets: Insets {
            t: 1.0,
            r: 1.0,
            b: 1.0,
            l: 1.0,
        },
        min_pane_px: 30,
    }
}

#[test]
fn canvas_and_metrics_reports_notify_nothing_and_keep_version() {
    let w = World::new();
    let before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    apply::report_window_canvas(&w.state, MAIN_WINDOW_LABEL, 1200, 800).unwrap();
    apply::report_ui_metrics(&w.state, MAIN_WINDOW_LABEL, one_px_border()).unwrap();

    assert_eq!(w.layout_events(), 0, "0 layout notifications");
    assert_eq!(w.tab_events(), 0, "0 tab notifications");
    assert_eq!(w.resyncs(), 0, "routing unchanged — no re-sync");
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .version,
        before,
        "a measurement report does not raise version"
    );

    let view = w.main_active();
    let slot = w.slots(view)[0];
    let px = w
        .state
        .0
        .lock()
        .unwrap()
        .slot_px(view, slot)
        .unwrap()
        .expect("both canvas and metrics reported");
    assert_eq!(
        px.frame,
        PxRect {
            x0: 0,
            y0: 0,
            x1: 1200,
            y1: 800
        }
    );
}

#[test]
fn rejected_reports_notify_nothing_and_keep_version() {
    let w = World::new();
    let before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .version;

    let err = apply::report_window_canvas(&w.state, "no-such", 1200, 800).unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
    let err = apply::report_ui_metrics(&w.state, "no-such", one_px_border()).unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
    let mut bad = one_px_border();
    bad.frame_insets.l = f64::NAN;
    let err = apply::report_ui_metrics(&w.state, MAIN_WINDOW_LABEL, bad).unwrap_err();
    assert!(err.contains("ui metrics refused"), "err={err}");
    apply::report_window_canvas(&w.state, MAIN_WINDOW_LABEL, 0, 800).unwrap();

    assert_eq!(w.layout_events() + w.tab_events(), 0);
    assert_eq!(w.resyncs(), 0);
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .version,
        before
    );
}

// ── four read-only ───────────────────────────────────────────────────────────

#[test]
fn get_view_unknown_is_err() {
    let w = World::new();
    let err = apply::get_view(&w.state, Uuid::new_v4()).unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
}

#[test]
fn list_tabs_returns_tabs_active_and_version() {
    let w = World::new();
    let before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let after = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();

    assert_eq!(after.label, MAIN_WINDOW_LABEL);
    assert_eq!(after.tabs.len(), before.tabs.len() + 1);
    assert!(
        after.version > before.version,
        "version increases with every change"
    );
}

#[test]
fn list_tabs_unknown_window_is_err() {
    let w = World::new();
    let err = apply::list_tabs(&w.state, "no-such").unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
}

#[test]
fn list_windows_lists_main_and_runtime_windows() {
    let w = World::new();
    assert_eq!(
        apply::list_windows(&w.state).unwrap(),
        vec![MAIN_WINDOW_LABEL.to_string()]
    );
    let label = w.popup();
    let mut got = apply::list_windows(&w.state).unwrap();
    got.sort();
    assert_eq!(got, vec![MAIN_WINDOW_LABEL.to_string(), label]);
}

#[test]
fn resolve_spatial_finds_neighbor_of_focused_slot() {
    let w = World::new();
    let view = w.main_active();
    let left = w.empty_slot(view);
    let right =
        apply::split_slot(&w.state, &w.subs, &w.ev, view, left, SplitDir::LeftRight).unwrap();
    assert_eq!(w.snapshot(view).focused_slot_id, Some(right));

    let got = apply::resolve_spatial(&w.state, "left", None, Some(view)).unwrap();
    assert_eq!(got, Some(left));
}

#[test]
fn resolve_spatial_without_view_uses_window_active_tab() {
    let w = World::new();
    let view = w.main_active();
    let by_view = apply::resolve_spatial(&w.state, "top-left", None, Some(view)).unwrap();

    // window unspecified → main's active tab.
    let by_default = apply::resolve_spatial(&w.state, "top-left", None, None).unwrap();
    let by_label =
        apply::resolve_spatial(&w.state, "top-left", Some(MAIN_WINDOW_LABEL), None).unwrap();

    assert_eq!(by_default, by_view);
    assert_eq!(by_label, by_view);
    assert!(by_view.is_some());
}

#[test]
fn resolve_spatial_unknown_token_is_err() {
    let w = World::new();
    let err = apply::resolve_spatial(&w.state, "sideways", None, None).unwrap_err();
    assert!(err.contains("unknown spatial token"), "err={err}");
}

#[test]
fn resolve_spatial_unknown_view_is_err() {
    let w = World::new();
    let err = apply::resolve_spatial(&w.state, "left", None, Some(Uuid::new_v4())).unwrap_err();
    assert!(err.contains("view not found"), "err={err}");
}

#[test]
fn resolve_spatial_unknown_window_is_err() {
    let w = World::new();
    let err = apply::resolve_spatial(&w.state, "left", Some("no-such"), None).unwrap_err();
    assert!(err.contains("window not found"), "err={err}");
}

// ── a lookup sees the value just written (read-your-writes — TRD S20 §7) ──────

#[test]
fn reads_observe_writes_immediately() {
    let w = World::new();
    let tab = apply::create_tab(
        &w.state,
        &w.subs,
        &w.ev,
        MAIN_WINDOW_LABEL,
        Some("T".into()),
    )
    .unwrap();
    let label = w.popup();
    let slot = w.empty_slot(tab);
    let agent = Uuid::new_v4();
    apply::assign_agent(&w.state, &w.subs, &w.ev, tab, slot, agent.to_string()).unwrap();
    apply::rename_tab(&w.state, &w.ev, tab, "R".to_string()).unwrap();
    apply::focus_slot(&w.state, &w.ev, tab, slot).unwrap();

    let snap = apply::get_view(&w.state, tab).unwrap();
    assert_eq!(snap.focused_slot_id, Some(slot));
    assert_eq!(
        tree::find_slot(&snap.layout, slot),
        Some(&SlotContent::Agent {
            agent_id: agent.to_string()
        })
    );
    let tabs = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(tabs.active, tab);
    assert_eq!(
        tabs.tabs.iter().find(|t| t.id == tab).map(|t| &t.name),
        Some(&"R".to_string())
    );
    assert!(apply::list_windows(&w.state).unwrap().contains(&label));
    assert_eq!(
        apply::resolve_spatial(&w.state, "right", None, Some(tab)).unwrap(),
        None,
        "a new tab is a single slot — no right neighbour"
    );
}

// ── dock_tab (TRD S21-slot-docking §3-3) ──────────────────────
//
// Not measured here: a new window's place straddling no monitor going to the default place (Tauri window port → `lib_unit` test of `resolve_place` in `state::landing`); the new window closed before attaching with a tombstone, and a window closing during the reuse move (model part of the close request → `pc::windows::popout` tests in `lib_unit`).

// ADR-0057 ①–④ — the ownership pair matches on both sides · one owner window per View · the active one is a tab of that window · main tabs ≥ 1.
fn assert_invariants(w: &World) {
    let mgr = w.state.0.lock().unwrap();
    let mut tabs = 0;
    for (label, wt) in &mgr.windows {
        assert!(
            wt.tabs.contains(&wt.active),
            "③ the active tab of {label} is not that window's tab"
        );
        for view in &wt.tabs {
            assert_eq!(mgr.view_owner.get(view), Some(label), "① tab {view}");
            assert!(
                mgr.views.contains_key(view),
                "① the View of tab {view} is missing"
            );
        }
        tabs += wt.tabs.len();
    }
    assert_eq!(
        mgr.views.len(),
        tabs,
        "② a View with no window, or a tab of two windows"
    );
    assert_eq!(mgr.view_owner.len(), tabs, "① leftover ownership pairs");
    assert!(
        mgr.windows
            .get(MAIN_WINDOW_LABEL)
            .is_some_and(|w| !w.tabs.is_empty()),
        "④ main tabs >= 1"
    );
}

const AT: WindowPlace = WindowPlace {
    pos: Some((300, 200)),
    size: None,
};

fn bounds(x: f64, y: f64, w: f64, h: f64) -> Option<WindowBounds> {
    WindowBounds::new(x, y, w, h)
}

// At every notification, whether the window is still not closed — measures that closing an empty source popout comes after the notification bundle.
struct ClosesAfter<'a> {
    inner: &'a Recorder,
    host: &'a Host,
}

impl ClosesAfter<'_> {
    fn not_closed_yet(&self) {
        assert!(
            self.host.closed.lock().unwrap().is_empty(),
            "an emptied source pop-out is closed after all notifications are out"
        );
    }
}

impl LayoutEvents for ClosesAfter<'_> {
    fn layout_updated(&self, snapshot: &ViewSnapshot) {
        self.not_closed_yet();
        self.inner.layout_updated(snapshot);
    }

    fn window_tabs_updated(&self, tabs: &WindowTabsPayload) {
        self.not_closed_yet();
        self.inner.window_tabs_updated(tabs);
    }
}

impl World {
    fn version(&self) -> u64 {
        self.state.0.lock().unwrap().version
    }

    fn layout_of(&self, view: Uuid) -> LayoutNode {
        self.snapshot(view).layout
    }

    fn owner(&self, view: Uuid) -> Option<String> {
        self.state.0.lock().unwrap().owner_of(view).cloned()
    }

    fn tabs_of(&self, label: &str) -> Vec<Uuid> {
        apply::list_tabs(&self.state, label)
            .map(|t| t.tabs.iter().map(|m| m.id).collect())
            .unwrap_or_default()
    }

    fn window_exists(&self, label: &str) -> bool {
        self.state.0.lock().unwrap().windows.contains_key(label)
    }

    fn popup_with(&self, n: usize) -> (String, Vec<Uuid>) {
        let label = self.popup();
        let mut tabs = vec![apply::list_tabs(&self.state, &label).unwrap().active];
        for _ in 1..n {
            tabs.push(apply::create_tab(&self.state, &self.subs, &self.ev, &label, None).unwrap());
        }
        (label, tabs)
    }

    fn observe(&self, label: &str, maximized: bool, bounds: Option<WindowBounds>) {
        self.state
            .0
            .lock()
            .unwrap()
            .observe_window_placement(
                label,
                WindowPlacement {
                    minimized: false,
                    maximized,
                    fullscreen: false,
                    scale: 1.0,
                    bounds,
                },
            )
            .unwrap();
    }

    // Empties the record the preparation writes left so later assertions see one docking. The opened-window list (`opened`) is kept — this fake's `is_open` · revert look at it.
    fn forget(&self) {
        self.ev.take_order();
        self.ev.layout.lock().unwrap().clear();
        self.ev.tabs.lock().unwrap().clear();
        let h = &self.host;
        h.closed.lock().unwrap().clear();
        h.placed.lock().unwrap().clear();
        h.opened_at.lock().unwrap().clear();
        h.moves.lock().unwrap().clear();
        h.steps.lock().unwrap().clear();
        self.journal.take();
    }

    fn dock(&self, view: Uuid, to: DockDest, focus: FocusPolicy) -> Result<DockOutcome, DockError> {
        self.dock_via(&self.ev, view, to, focus)
    }

    fn dock_via(
        &self,
        events: &dyn LayoutEvents,
        view: Uuid,
        to: DockDest,
        focus: FocusPolicy,
    ) -> Result<DockOutcome, DockError> {
        apply::dock_tab(
            &self.state,
            &self.subs,
            events,
            &self.host,
            &self.labels,
            DockRequest {
                view,
                to,
                focus,
                mv: DockMove::default(),
            },
        )
    }

    fn notified_views(&self) -> Vec<Uuid> {
        self.ev
            .layout
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.view_id)
            .collect()
    }

    fn notified_windows(&self) -> Vec<String> {
        self.ev
            .tabs
            .lock()
            .unwrap()
            .iter()
            .map(|t| t.label.clone())
            .collect()
    }

    fn notified_tabs_of(&self, label: &str) -> WindowTabsPayload {
        self.ev
            .tabs
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.label == label)
            .cloned()
            .unwrap_or_else(|| panic!("{label} tab notification"))
    }

    fn assert_notified_at_current_version(&self) {
        let version = self.version();
        for s in self.ev.layout.lock().unwrap().iter() {
            assert_eq!(s.version, version, "snapshot {}", s.view_id);
        }
        for t in self.ev.tabs.lock().unwrap().iter() {
            assert_eq!(t.version, version, "tab list {}", t.label);
        }
    }
}

// ── dock_tab: seam · tab bar ──

#[test]
fn dock_tab_seam_moves_the_tab_under_one_lock_and_notifies_after_it() {
    let w = World::new();
    let target = w.main_active();
    let (label, tabs) = w.popup_with(2);
    let source = tabs[1];
    let slot = w.empty_slot(source);
    let agent = Uuid::new_v4();
    apply::assign_agent(&w.state, &w.subs, &w.ev, source, slot, agent.to_string()).unwrap();
    let resyncs = w.resyncs();
    w.forget();

    let out = w
        .dock(
            source,
            DockDest::Seam {
                target,
                anchor: DockAnchor::Outer,
                side: DockSide::Left,
                share: DOCK_NEW_SHARE,
            },
            FocusPolicy::Reveal,
        )
        .unwrap();

    assert_eq!(
        out,
        DockOutcome {
            changed: true,
            tab: target,
            views: vec![target, tabs[0]],
            window: MAIN_WINDOW_LABEL.to_string(),
            slot_ids: vec![slot],
            emptied: None,
            main_refilled: None,
            reused: false,
            prewarmed: false,
            identity: Some(NewWindow {
                window: MAIN_WINDOW_LABEL.to_string(),
                window_id: MAIN_WINDOW_LABEL.to_string(),
                number: 1,
            }),
            rows: Vec::new(),
        }
    );
    assert_eq!(
        w.resyncs(),
        resyncs + 1,
        "one re-sync — inside the lock (probe)"
    );
    assert_eq!(
        w.subs.router.targets(agent).to_vec(),
        [MAIN_WINDOW_LABEL.to_string()],
        "the moved agent's output goes to the target window"
    );
    assert!(w.unsubscribed().is_empty(), "the subscription is not cut");
    assert!(
        w.slots(target).contains(&slot),
        "inserted into the target tab"
    );
    assert_eq!(w.owner(source), None, "the source View is erased");
    assert_eq!(
        w.notified_views(),
        [target, tabs[0]],
        "target layout + the new active layout of the source window"
    );
    assert_eq!(w.notified_windows(), [MAIN_WINDOW_LABEL, label.as_str()]);
    assert_eq!(w.notified_tabs_of(&label).active, tabs[0]);
    w.assert_notified_at_current_version();
    assert_notified(&w, "dock_tab(seam)");
    assert!(w.host.closed.lock().unwrap().is_empty());
    assert_invariants(&w);
}

#[test]
fn dock_tab_tab_bar_moves_the_tab_and_notifies_both_windows() {
    let w = World::new();
    let main_tab = w.main_active();
    let (label, tabs) = w.popup_with(2);
    let source = tabs[1];
    let resyncs = w.resyncs();
    let spare = w.prewarm();
    let asked = w.claims_asked();
    w.forget();

    let out = w
        .dock(
            source,
            DockDest::TabBar {
                window: MAIN_WINDOW_LABEL.to_string(),
                index: Some(0),
                after: None,
            },
            FocusPolicy::Reveal,
        )
        .unwrap();

    w.assert_spare_not_asked(&spare, asked);
    assert!(!out.prewarmed);
    assert_eq!(out.window, MAIN_WINDOW_LABEL);
    assert_eq!(out.emptied, None);
    assert_eq!(w.resyncs(), resyncs + 1);
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [source, main_tab]);
    assert_eq!(w.owner(source).as_deref(), Some(MAIN_WINDOW_LABEL));
    let main = w.notified_tabs_of(MAIN_WINDOW_LABEL);
    assert_eq!(main.active, source, "Reveal — the moved tab is shown");
    assert_eq!(
        main.tabs.iter().map(|m| m.id).collect::<Vec<_>>(),
        [source, main_tab]
    );
    assert_eq!(w.notified_tabs_of(&label).active, tabs[0]);
    assert_eq!(w.notified_views(), [source, tabs[0]]);
    w.assert_notified_at_current_version();
    assert_notified(&w, "dock_tab(tab_bar)");
    assert_invariants(&w);
}

#[test]
fn dock_tab_closes_an_emptied_source_popout_once_after_its_notifications() {
    let w = World::new();
    let target = w.main_active();
    let (label, tabs) = w.popup_with(1);
    let source = tabs[0];
    w.forget();
    let events = ClosesAfter {
        inner: &w.ev,
        host: &w.host,
    };

    let out = w
        .dock_via(
            &events,
            source,
            DockDest::Seam {
                target,
                anchor: DockAnchor::Outer,
                side: DockSide::Right,
                share: DOCK_NEW_SHARE,
            },
            FocusPolicy::Reveal,
        )
        .unwrap();

    assert_eq!(
        out.emptied,
        Some(label.clone()),
        "even when closing, the erased entry is returned"
    );
    assert_eq!(&*w.host.closed.lock().unwrap(), &[label.clone()], "once");
    assert!(!w.window_exists(&label), "erased from the model first");
    assert_eq!(
        w.notified_windows(),
        [MAIN_WINDOW_LABEL],
        "there is no tab list for the erased window"
    );
    assert_notified(&w, "dock_tab(empty source)");
    assert_invariants(&w);
}

#[test]
fn dock_tab_refusals_change_nothing_and_notify_nothing() {
    let w = World::new();
    let (_, tabs) = w.popup_with(2);
    let source = tabs[1];
    let bogus = Uuid::new_v4();
    let cases = [
        (
            source,
            DockDest::Seam {
                target: source,
                anchor: DockAnchor::Outer,
                side: DockSide::Top,
                share: DOCK_NEW_SHARE,
            },
            DockError::SelfTarget,
        ),
        (
            source,
            DockDest::TabBar {
                window: "no-such".into(),
                index: None,
                after: None,
            },
            DockError::WindowNotFound("no-such".into()),
        ),
        (
            bogus,
            DockDest::NewWindow { at: AT },
            DockError::TabNotFound(bogus),
        ),
    ];
    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();

    for (view, to, want) in cases {
        assert_eq!(w.dock(view, to, FocusPolicy::Reveal), Err(want));
    }

    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs, "failure = no re-sync");
    assert_eq!(w.ev.take_order(), Vec::<&str>::new(), "0 notifications");
    assert!(
        w.host.opened_at.lock().unwrap().is_empty(),
        "does not open a new window either"
    );
    assert!(w.host.closed.lock().unwrap().is_empty());
    assert_invariants(&w);
}

#[test]
fn dock_tab_onto_the_same_place_is_ok_and_silent() {
    let w = World::new();
    let (label, tabs) = w.popup_with(2);
    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();

    let out = w
        .dock(
            tabs[1],
            DockDest::TabBar {
                window: label.clone(),
                index: Some(1),
                after: None,
            },
            FocusPolicy::Keep,
        )
        .unwrap();

    assert_eq!(out.window, label);
    assert!(!out.changed, "the outcome says unchanged");
    assert_eq!(out.views, [tabs[1]]);
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(
        w.ev.take_order(),
        Vec::<&str>::new(),
        "an unchanged outcome is not announced"
    );
}

#[test]
fn dock_tab_of_mains_last_tab_announces_the_fresh_empty_tab() {
    for mode in ["tab_bar", "new_window"] {
        let w = World::new();
        let only = w.main_active();
        let (label, _) = w.popup_with(1);
        w.forget();
        let to = match mode {
            "tab_bar" => DockDest::TabBar {
                window: label.clone(),
                index: None,
                after: None,
            },
            _ => DockDest::NewWindow { at: AT },
        };

        let out = w.dock(only, to, FocusPolicy::Keep).unwrap();

        let main = w.tabs_of(MAIN_WINDOW_LABEL);
        assert_eq!(main.len(), 1, "{mode}: one empty tab in main");
        let fresh = main[0];
        assert_ne!(fresh, only);
        assert_eq!(out.main_refilled, Some(fresh), "{mode}");
        let payload = w.notified_tabs_of(MAIN_WINDOW_LABEL);
        assert_eq!(payload.active, fresh, "the empty tab is main's active tab");
        assert_eq!(
            payload.tabs.iter().map(|m| m.id).collect::<Vec<_>>(),
            [fresh]
        );
        assert!(
            w.notified_views().contains(&fresh),
            "the empty tab's layout is carried too — with only the tab id there is no layout to draw"
        );
        assert_eq!(
            out.views,
            [only, fresh],
            "{mode}: the outcome's changed tabs = the moved tab + the empty tab newly set up in main"
        );
        w.assert_notified_at_current_version();
        assert_notified(&w, "dock_tab(main's last tab)");
        assert_invariants(&w);
    }
}

// ── dock_tab: next active · attach share (ADR-0295) ──

impl World {
    fn dock_req(&self, req: DockRequest) -> Result<DockOutcome, DockError> {
        apply::dock_tab(
            &self.state,
            &self.subs,
            &self.ev,
            &self.host,
            &self.labels,
            req,
        )
    }
}

#[test]
fn dock_tab_hands_the_source_window_to_the_given_successor() {
    for (pick, want) in [(Some(0), 0), (None, 2)] {
        let w = World::new();
        let (label, tabs) = w.popup_with(3);
        apply::switch_tab(&w.state, &w.subs, &w.ev, &label, tabs[1]).unwrap();
        w.forget();

        w.dock_req(DockRequest {
            view: tabs[1],
            to: DockDest::TabBar {
                window: MAIN_WINDOW_LABEL.into(),
                index: None,
                after: None,
            },
            focus: FocusPolicy::Reveal,
            mv: DockMove {
                successor: pick.map(|i: usize| tabs[i]),
                ..DockMove::default()
            },
        })
        .unwrap();

        assert_eq!(w.notified_tabs_of(&label).active, tabs[want], "{pick:?}");
        assert!(
            w.notified_views().contains(&tabs[want]),
            "{pick:?}: the new active tab's layout is carried too"
        );
        assert_notified(&w, "dock_tab(next active)");
        assert_invariants(&w);
    }
}

#[test]
fn dock_tab_seam_wraps_the_target_with_the_requested_share() {
    let w = World::new();
    let target = w.main_active();
    let (_, tabs) = w.popup_with(2);

    w.dock(
        tabs[1],
        DockDest::Seam {
            target,
            anchor: DockAnchor::Outer,
            side: DockSide::Right,
            share: 0.25,
        },
        FocusPolicy::Keep,
    )
    .unwrap();

    match w.layout_of(target) {
        LayoutNode::Split { ratio, .. } => assert_eq!(ratio, 0.75, "incoming share 1/4 · right"),
        other => panic!("should be a new split: {other:?}"),
    }
}

#[test]
fn dock_tab_seam_with_a_share_outside_its_range_changes_nothing() {
    let w = World::new();
    let target = w.main_active();
    let (_, tabs) = w.popup_with(2);
    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();

    let out = w.dock(
        tabs[1],
        DockDest::Seam {
            target,
            anchor: DockAnchor::Outer,
            side: DockSide::Left,
            share: f64::NAN,
        },
        FocusPolicy::Reveal,
    );

    assert_eq!(out, Err(DockError::InvalidShare("NaN".into())));
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert_invariants(&w);
}

// ── dock_tab: new window ──

#[test]
fn dock_tab_new_window_opens_then_attaches_and_records_the_placement() {
    let w = World::new();
    let first = w.main_active();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let resyncs = w.resyncs();
    w.forget();

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    let label = out.window.clone();
    assert!(!out.reused);
    assert!(!out.prewarmed);
    assert_eq!(out.emptied, None);
    assert_eq!(
        &*w.host.opened_at.lock().unwrap(),
        &[(label.clone(), AT, true)],
        "main source = no size (pop-out default)"
    );
    assert_eq!(&*w.host.placed.lock().unwrap(), &[label.clone()]);
    assert!(w.host.closed.lock().unwrap().is_empty());
    assert_eq!(w.tabs_of(&label), [source]);
    assert_eq!(w.owner(source).as_deref(), Some(label.as_str()));
    assert_eq!(w.resyncs(), resyncs + 1);
    assert_eq!(w.notified_views(), [source, first]);
    assert_eq!(w.notified_windows(), [label.as_str(), MAIN_WINDOW_LABEL]);
    // TRD S21-slot-docking §8-1 ⑬ — order `open_at` → `dock` → notification → `record_placement`.
    assert_eq!(
        w.journal.take(),
        [
            format!("open_at:{label}"),
            "layout".to_string(),
            "layout".to_string(),
            format!("tabs:{label}"),
            format!("tabs:{MAIN_WINDOW_LABEL}"),
            format!("place:{label}"),
        ]
    );
    w.assert_notified_at_current_version();
    assert_notified(&w, "dock_tab(new window)");
    assert_invariants(&w);
}

#[test]
fn dock_tab_new_window_activates_only_when_revealing() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    w.forget();

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Keep)
        .unwrap();

    assert_eq!(
        &*w.host.opened_at.lock().unwrap(),
        &[(out.window, AT, false)],
        "Keep = does not take focus"
    );
    assert_eq!(
        w.host.claims_asked.load(Ordering::Relaxed),
        1,
        "even with Keep a prewarmed window is asked for (TRD §3-9 I4)"
    );
    assert!(!out.prewarmed);
}

#[test]
fn dock_tab_new_window_takes_the_source_popouts_normal_size_unless_given_one() {
    let w = World::new();
    let (label, tabs) = w.popup_with(3);
    w.observe(&label, false, bounds(50.0, 60.0, 640.0, 480.0));
    w.forget();

    w.dock(tabs[2], DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();
    let given = WindowPlace {
        pos: AT.pos,
        size: Some((400.0, 300.0)),
    };
    w.dock(
        tabs[1],
        DockDest::NewWindow { at: given },
        FocusPolicy::Reveal,
    )
    .unwrap();

    let sizes: Vec<_> = w
        .host
        .opened_at
        .lock()
        .unwrap()
        .iter()
        .map(|(_, at, _)| (at.pos, at.size))
        .collect();
    assert_eq!(
        sizes,
        [
            (AT.pos, Some((640.0, 480.0))),
            (AT.pos, Some((400.0, 300.0)))
        ]
    );
}

/// Takes the zoom of windows that are up — the one thing a changed default asks of the window control.
struct Zooms(Probe);

impl WindowControl for Zooms {
    fn apply(&self, _label: &str, _action: WindowAction) -> Result<Applied, String> {
        unreachable!("a changed default zoom only zooms")
    }

    fn show_all(&self, _how: Activation) -> ShowAll {
        unreachable!("a changed default zoom only zooms")
    }

    fn hide_all(&self, _origin: HideOrigin) {
        unreachable!("a changed default zoom only zooms")
    }

    fn unload_all(&self) -> UnloadAll {
        unreachable!("a changed default zoom only zooms")
    }

    fn apply_zoom(&self, _label: &str) {
        self.0.assert_outside("WindowControl::apply_zoom");
    }

    fn state(&self, _label: &str) -> Option<OsWindowState> {
        None
    }
}

fn change_default_zoom(state: &LayoutState, percent: u32) {
    let stored = || {
        // Of two hooks that run in the wrong order the one that reads last wins only if it reads under the lock.
        assert!(
            state.0.try_lock().is_err(),
            "the setting is read under the layout lock"
        );
        Zoom::nearest(percent.into())
    };
    zoom::change_default_zoom(state, &Zooms(Probe::new(state)), stored).unwrap();
}

impl World {
    fn percent(&self, label: &str) -> u32 {
        let mgr = self.state.0.lock().unwrap();
        mgr.window_attrs(label).unwrap().zoom.percent()
    }
}

// ADR-0578 · ADR-0589: the OS window opens with the zoom its entry in the model gets.
#[test]
fn a_window_made_of_another_ones_tab_or_slot_starts_with_its_zoom_and_any_other_at_the_default() {
    for (prewarmed, default) in [(false, 100), (true, 100), (false, 125), (true, 125)] {
        for percent in [25, 90, 100, 110, 500] {
            let w = World::new();
            change_default_zoom(&w.state, default);
            let (from, tabs) = w.popup_with(3);
            w.state
                .0
                .lock()
                .unwrap()
                .set_window_zoom(&from, Zoom::nearest(percent.into()))
                .unwrap();
            let slot = w.slots(tabs[0])[0];
            w.host.zoomed.lock().unwrap().clear();
            let prewarm = || {
                if prewarmed {
                    w.prewarm();
                }
            };

            prewarm();
            let torn = w
                .dock(tabs[2], DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
                .unwrap()
                .window;
            prewarm();
            let popped = apply::move_slot_to_window(
                &w.state, &w.subs, &w.ev, &w.host, &w.labels, tabs[0], slot, None,
            )
            .unwrap()
            .window;
            prewarm();
            let plain = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
                .unwrap()
                .window;
            prewarm();
            let raises = Raises::new(&w.state);
            let settings = w.open_settings(&raises, None).unwrap().window.window;

            let made = [&torn, &popped, &plain, &settings].map(|label| w.percent(label));
            assert_eq!(
                made,
                [percent, percent, default, default],
                "prewarmed {prewarmed}"
            );
            assert_eq!(*w.host.zoomed.lock().unwrap(), made);
            assert_eq!(w.percent(&from), percent);
        }
    }
}

// The window is built between two locks. One opened at the default is moved with the rest when the default changes meanwhile; one opened at another zoom keeps it.
// ADR-0589
#[test]
fn a_default_zoom_that_changes_while_a_window_opens_takes_the_new_window_along() {
    for source_at in [110, 175] {
        for place in ["tab", "slot", "empty", "settings"] {
            let w = World::new();
            change_default_zoom(&w.state, 110);
            let (from, tabs) = w.popup_with(3);
            w.state
                .0
                .lock()
                .unwrap()
                .set_window_zoom(&from, Zoom::nearest(source_at))
                .unwrap();
            let slot = w.slots(tabs[0])[0];
            w.host.zoomed.lock().unwrap().clear();
            *w.host.during_open.lock().unwrap() = Some(Box::new(|state: &LayoutState| {
                change_default_zoom(state, 150)
            }));

            let made = match place {
                "tab" => {
                    w.dock(tabs[2], DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
                        .unwrap()
                        .window
                }
                "slot" => {
                    apply::move_slot_to_window(
                        &w.state, &w.subs, &w.ev, &w.host, &w.labels, tabs[0], slot, None,
                    )
                    .unwrap()
                    .window
                }
                "empty" => {
                    apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels)
                        .unwrap()
                        .window
                }
                _ => {
                    let raises = Raises::new(&w.state);
                    w.open_settings(&raises, None).unwrap().window.window
                }
            };

            let keeps = source_at == 175 && ["tab", "slot"].contains(&place);
            let (opened, percent) = if keeps { (175, 175) } else { (110, 150) };
            let case = format!("{place}, source at {source_at}");
            assert_eq!(*w.host.zoomed.lock().unwrap(), [opened], "{case}");
            assert_eq!(w.percent(&made), percent, "{case}");
            let told = w
                .journal
                .0
                .lock()
                .unwrap()
                .contains(&format!("zoom:{made}"));
            assert_eq!(told, !keeps, "{case}: the OS window gets the new zoom");
        }
    }
}

// The window is built between two locks: a zoom step of the source meanwhile must not leave the new one with two zooms.
#[test]
fn a_zoom_step_of_the_source_while_the_new_window_opens_is_not_the_new_windows() {
    let w = World::new();
    let source = w.new_tab(MAIN_WINDOW_LABEL);
    w.state
        .0
        .lock()
        .unwrap()
        .set_window_zoom(MAIN_WINDOW_LABEL, Zoom::nearest(125))
        .unwrap();
    *w.host.during_open.lock().unwrap() = Some(Box::new(|state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_window_zoom(MAIN_WINDOW_LABEL, Zoom::nearest(200))
            .unwrap();
    }));

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    let mgr = w.state.0.lock().unwrap();
    let percent = |label| mgr.window_attrs(label).unwrap().zoom.percent();
    assert_eq!(percent(&out.window), 125);
    assert_eq!(*w.host.zoomed.lock().unwrap(), [125]);
    assert_eq!(percent(MAIN_WINDOW_LABEL), 200);
}

#[test]
fn dock_tab_new_window_open_failure_changes_nothing() {
    let w = World::failing_host();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert!(matches!(out, Err(DockError::WindowOpen(_))), "{out:?}");
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.owner(source).as_deref(), Some(MAIN_WINDOW_LABEL));
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert!(
        w.host.closed.lock().unwrap().is_empty(),
        "a window that failed to open has nothing to close"
    );
    assert!(w.host.placed.lock().unwrap().is_empty());
    assert_invariants(&w);
}

#[test]
fn dock_tab_new_window_closes_the_opened_window_when_phase_c_refuses() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    w.forget();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .close_tab(MAIN_WINDOW_LABEL, source)
            .unwrap();
    }));
    let resyncs = w.resyncs();

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert_eq!(out, Err(DockError::TabNotFound(source)));
    let opened: Vec<String> = w
        .host
        .opened_at
        .lock()
        .unwrap()
        .iter()
        .map(|(label, _, _)| label.clone())
        .collect();
    assert_eq!(opened.len(), 1);
    assert_eq!(
        &*w.host.closed.lock().unwrap(),
        &opened,
        "reaps the window just opened"
    );
    assert!(!w.window_exists(&opened[0]));
    assert_eq!(
        w.owner(source),
        None,
        "a closed tab does not attach to the new window"
    );
    assert!(w.host.placed.lock().unwrap().is_empty());
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert_invariants(&w);
}

// ── dock_tab: new window — prewarmed window (TRD S21-slot-docking §8-1 ⑬ · ADR-0299) ──

// Prewarm order `claim_spare` → `open_at` → `dock` → notification → `committed` → `record_placement`.
#[test]
fn dock_tab_new_window_opens_the_prewarmed_window_and_commits_after_the_notifications() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let spare = w.prewarm();
    w.forget();

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    assert_eq!(
        out.window, spare,
        "opens with the handed-over window's label"
    );
    assert!(out.prewarmed && !out.reused);
    assert_eq!(
        &*w.host.opened_at.lock().unwrap(),
        &[(spare.clone(), AT, true)]
    );
    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{spare}"),
            format!("open_at:{spare}"),
            "layout".to_string(),
            "layout".to_string(),
            format!("tabs:{spare}"),
            format!("tabs:{MAIN_WINDOW_LABEL}"),
            format!("committed:{spare}"),
            format!("place:{spare}"),
        ]
    );
    assert_eq!(w.tabs_of(&spare), [source]);
    assert!(!w.claim_outstanding());
    assert_invariants(&w);
}

// `Keep` also uses a prewarmed window — not activating is received by the handed-over `open_at` (TRD §3-9 I4).
#[test]
fn dock_tab_new_window_uses_the_prewarmed_window_without_focus_too() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let spare = w.prewarm();
    w.forget();

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Keep)
        .unwrap();

    assert!(out.prewarmed);
    assert_eq!(&*w.host.opened_at.lock().unwrap(), &[(spare, AT, false)]);
}

// If the handed-over window's `open_at` is `Err`, the window port has withdrawn that window — it is `WindowOpen` and there is no commit · take-back.
#[test]
fn dock_tab_new_window_whose_prewarmed_window_fails_to_open_changes_nothing() {
    let w = World::failing_host();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let version = w.version();
    let spare = w.prewarm();
    w.forget();

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert!(matches!(out, Err(DockError::WindowOpen(_))), "{out:?}");
    assert_eq!(
        w.journal.take(),
        [format!("claim:{spare}"), format!("open_at:{spare}")]
    );
    assert_eq!(w.version(), version);
    assert!(!w.claim_outstanding(), "the window port reaped it");
}

// If the decision before attaching changes (the source tab closed while opening), the handed-over window is not closed but taken back.
#[test]
fn dock_tab_new_window_refused_at_the_attach_gives_the_prewarmed_window_back() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let spare = w.prewarm();
    w.forget();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .close_tab(MAIN_WINDOW_LABEL, source)
            .unwrap();
    }));

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert_eq!(out, Err(DockError::TabNotFound(source)));
    assert_eq!(
        w.journal.take(),
        [
            format!("claim:{spare}"),
            format!("open_at:{spare}"),
            format!("release:{spare}"),
        ],
        "no close · notification · place record"
    );
    assert_eq!(w.owner(source), None);
    assert_invariants(&w);
}

// Even if that window drops out of the model while notifying (the first tab notification) · before the commit, the commit passes the claim ticket on as it is (TRD §3-9 · I27 · I31).
#[test]
fn dock_tab_new_window_commits_the_claim_even_if_the_window_left_the_model_before_it() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let spare = w.prewarm();
    let gone = spare.clone();
    *w.ev.on_tabs.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state.0.lock().unwrap().close_window(&gone).unwrap();
    }));
    w.host.vanished.lock().unwrap().push(spare.clone());
    w.forget();

    let out = w
        .dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    assert!(out.prewarmed);
    let journal = w.journal.take();
    assert_eq!(
        journal[journal.len() - 2..],
        [format!("committed:{spare}"), format!("place:{spare}")]
    );
    assert!(!w.window_exists(&spare));
    assert!(
        w.host.closed.lock().unwrap().is_empty(),
        "the apply service does not close"
    );
}

// ── dock_tab: reuse ──

impl World {
    fn lone_popout(&self) -> (String, Uuid) {
        let (label, tabs) = self.popup_with(1);
        self.observe(&label, false, bounds(40.0, 30.0, 800.0, 600.0));
        (label, tabs[0])
    }
}

#[test]
fn dock_tab_reuse_moves_the_source_window_once_and_keeps_the_model() {
    let w = World::new();
    let (label, view) = w.lone_popout();
    let slot = w.empty_slot(view);
    let source = apply::list_tabs(&w.state, &label).unwrap();
    let version = w.version();
    let resyncs = w.resyncs();
    let spare = w.prewarm();
    let asked = w.claims_asked();
    w.forget();

    let out = w
        .dock(view, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    w.assert_spare_not_asked(&spare, asked);
    assert_eq!(
        out,
        DockOutcome {
            changed: false,
            tab: view,
            views: vec![view],
            window: label.clone(),
            slot_ids: vec![slot],
            emptied: None,
            main_refilled: None,
            reused: true,
            prewarmed: false,
            identity: Some(NewWindow {
                window: label.clone(),
                window_id: source.window_id,
                number: source.number,
            }),
            rows: Vec::new(),
        }
    );
    assert_eq!(&*w.host.moves.lock().unwrap(), &[(label.clone(), AT)]);
    assert!(w.host.opened_at.lock().unwrap().is_empty(), "no new window");
    assert_eq!(&*w.host.placed.lock().unwrap(), &[label.clone()], "once");
    assert_eq!(w.version(), version, "model change 0");
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new(), "nothing to announce");
    assert_eq!(w.owner(view).as_deref(), Some(label.as_str()));
    assert_invariants(&w);
}

#[test]
fn dock_tab_a_lone_popout_without_a_normal_place_is_reused_too() {
    let w = World::new();
    let (label, tabs) = w.popup_with(1);
    let view = tabs[0];
    assert_eq!(
        w.state
            .0
            .lock()
            .unwrap()
            .window_attrs(&label)
            .unwrap()
            .bounds,
        None,
        "precondition: the normal place has not been seen yet"
    );
    let version = w.version();
    w.forget();

    let out = w
        .dock(view, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
        .unwrap();

    assert!(out.reused);
    assert_eq!(out.window, label);
    assert_eq!(out.emptied, None);
    assert_eq!(&*w.host.moves.lock().unwrap(), &[(label.clone(), AT)]);
    assert!(w.host.opened_at.lock().unwrap().is_empty(), "no new window");
    assert!(w.host.closed.lock().unwrap().is_empty());
    assert_eq!(&*w.host.placed.lock().unwrap(), &[label.clone()]);
    assert_eq!(w.version(), version);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert_invariants(&w);
}

#[test]
fn dock_tab_reuse_finishes_the_drop_even_if_the_source_changes_during_the_move() {
    // User decision (2026-10-16): once the drag stands it stays where dropped; writes during the move are neither re-decided nor reverted — it ends with the model that write left. (what, the interjecting write, whether that window remains in the model)
    type Meddle = fn(&mut ViewManager, &str, Uuid, Uuid);
    let cases: [(&str, Meddle, bool); 3] = [
        (
            "slot added to the source tab",
            |mgr, _, view, slot| {
                mgr.split_slot(view, slot, SplitDir::TopBottom).unwrap();
            },
            true,
        ),
        (
            "tab added to that pop-out",
            |mgr, label, _, _| {
                mgr.create_tab(label, None).unwrap();
            },
            true,
        ),
        (
            "source tab closed (the window vanishes with it)",
            |mgr, label, view, _| {
                mgr.close_tab(label, view).unwrap();
            },
            false,
        ),
    ];
    for (what, meddle, kept) in cases {
        let w = World::new();
        let (label, view) = w.lone_popout();
        let slot = w.empty_slot(view);
        w.forget();
        let hooked = label.clone();
        *w.host.during_move.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
            meddle(&mut state.0.lock().unwrap(), &hooked, view, slot);
        }));

        let out = w
            .dock(view, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal)
            .unwrap_or_else(|e| panic!("{what}: {e}"));

        assert!(out.reused, "{what}");
        assert_eq!(out.window, label, "{what}");
        assert_eq!(
            out.identity.as_ref().map(|w| w.window.as_str()),
            kept.then_some(label.as_str()),
            "{what}: a window closed while moving has no identity"
        );
        assert_eq!(w.host.moves.lock().unwrap().len(), 1, "{what}");
        assert!(w.host.opened_at.lock().unwrap().is_empty(), "{what}");
        assert!(
            w.host.closed.lock().unwrap().is_empty(),
            "{what}: not reaped"
        );
        assert_eq!(w.window_exists(&label), kept, "{what}");
        let placed = w.host.placed.lock().unwrap().clone();
        assert_eq!(
            placed,
            if kept { vec![label.clone()] } else { vec![] },
            "{what}: only a window remaining in the model records its place"
        );
        assert_eq!(w.ev.take_order(), Vec::<&str>::new(), "{what}");
        assert_invariants(&w);
    }
}

#[test]
fn dock_tab_reuse_move_failure_is_window_open_and_undoes_nothing() {
    let at = WindowPlace {
        pos: AT.pos,
        size: Some((500.0, 400.0)),
    };
    for (failing, called) in [
        (MoveStep::Position, vec![MoveStep::Position]),
        (MoveStep::Size, vec![MoveStep::Position, MoveStep::Size]),
    ] {
        let w = World::new();
        let (label, view) = w.lone_popout();
        let version = w.version();
        w.forget();
        w.host.fail_step(failing);
        let captured = Captured::default();

        let out = tracing::subscriber::with_default(captured.clone(), || {
            w.dock(view, DockDest::NewWindow { at }, FocusPolicy::Reveal)
        });

        assert!(
            matches!(out, Err(DockError::WindowOpen(_))),
            "{failing:?}: {out:?}"
        );
        let lines = captured.0.lock().unwrap().clone();
        let ends: Vec<&Line> = lines
            .iter()
            .filter(|l| l.message.contains("could not move the source window"))
            .collect();
        assert_eq!(ends.len(), 1, "{failing:?}: one end line — {lines:?}");
        assert_eq!(ends[0].level, tracing::Level::WARN, "{failing:?}");
        let step = format!("{failing:?}");
        assert_eq!(ends[0].field("step"), Some(step.as_str()));
        assert_eq!(ends[0].field("label"), Some(label.as_str()));
        assert_eq!(
            w.host.steps(),
            called,
            "{failing:?}: stops at the first failure"
        );
        assert_eq!(
            w.host.moves.lock().unwrap().len(),
            1,
            "{failing:?}: does not move again"
        );
        assert!(w.host.placed.lock().unwrap().is_empty());
        assert!(w.host.closed.lock().unwrap().is_empty());
        assert_eq!(w.version(), version);
        assert_eq!(w.owner(view).as_deref(), Some(label.as_str()));
        assert_invariants(&w);
    }
}

// ── dock_tab: end log ──

#[derive(Debug, Clone)]
struct Line {
    level: tracing::Level,
    message: String,
    fields: Vec<(String, String)>,
}

/// Collects all events emitted on this thread (same shape as the same-named fake of the `settings` tests); creation sets up [`ASK_ALWAYS`].
#[derive(Clone)]
struct Captured(std::sync::Arc<Mutex<Vec<Line>>>);

impl Default for Captured {
    fn default() -> Self {
        LazyLock::force(&ASK_ALWAYS);
        Self(std::sync::Arc::default())
    }
}

// T-200: tracing-core 0.1.36 answers a callsite's first registration from the registering thread's default alone if only one dispatcher was alive at the last dispatcher registration (`Dispatchers::rebuilder` → `JustOne`), and that answer can land after a capture's registration rebuilt the callsite — a test thread outside the capture that hits a shared place such as "docking applied" first then pins "no interest" and the capture comes up empty. As the global default this subscriber is such a thread's default and answers "ask every time"; it is installed before any test runs layout code (`World::build`, `Captured::default`), since a registration during the install still finds no default. `probe_fires_on_both_sides_of_the_lock` builds no `World` and reaches neither line the captures check.
static ASK_ALWAYS: LazyLock<()> = LazyLock::new(|| {
    tracing::subscriber::set_global_default(AskAlways)
        .expect("no other global subscriber in this test binary")
});

struct AskAlways;

impl tracing::Subscriber for AskAlways {
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        false
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {}
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

impl Line {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

struct Fields<'a>(&'a mut Line);

impl tracing::field::Visit for Fields<'_> {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0
            .fields
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.0.message = text;
        } else {
            self.0.fields.push((field.name().to_string(), text));
        }
    }
}

impl tracing::Subscriber for Captured {
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line {
            level: *event.metadata().level(),
            message: String::new(),
            fields: Vec::new(),
        };
        event.record(&mut Fields(&mut line));
        self.0.lock().unwrap().push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn dock_tab_onto_the_same_place_logs_that_nothing_changed() {
    let w = World::new();
    let (label, tabs) = w.popup_with(2);
    let captured = Captured::default();

    tracing::subscriber::with_default(captured.clone(), || {
        w.dock(
            tabs[1],
            DockDest::TabBar {
                window: label.clone(),
                index: Some(1),
                after: None,
            },
            FocusPolicy::Keep,
        )
        .unwrap();
        w.dock(
            tabs[1],
            DockDest::TabBar {
                window: label.clone(),
                index: Some(0),
                after: None,
            },
            FocusPolicy::Keep,
        )
        .unwrap();
    });

    let lines = captured.0.lock().unwrap().clone();
    let applied: Vec<(tracing::Level, Option<&str>)> = lines
        .iter()
        .filter(|l| l.message.contains("docking applied"))
        .map(|l| (l.level, l.field("changed")))
        .collect();
    assert_eq!(
        applied,
        [
            (tracing::Level::INFO, Some("false")),
            (tracing::Level::INFO, None)
        ],
        "only an unchanged outcome records it"
    );
}

// ── drop command — find the target again at drop time (ADR-0297 · TRD S21-slot-docking §3-3 · §8-1 ⑦) ─────────────────────
//
// `tab_drop` carries what was decided with the web store; even if the store lags, if what the drop pointed to (dragged tab · target tab · target area · tab bar window) exists now the same `dock_tab` applies it to the current state, else rejects. The request is built with production's pure decision (`tab_drop::plan::plan`).

const FLAT_FRAME: SourceFrame = SourceFrame {
    insets: Insets {
        t: 0.0,
        r: 0.0,
        b: 0.0,
        l: 0.0,
    },
    scale: 1.0,
};

fn dropped_at(x: i32, y: i32) -> InputNow {
    InputNow {
        cursor: Some(PhysPoint { x, y }),
        primary_down: false,
        escape_down: false,
        top: TopAt::Unknown,
        scale: 1.0,
    }
}

impl World {
    fn active_of(&self, label: &str) -> Uuid {
        apply::list_tabs(&self.state, label).unwrap().active
    }

    fn tab_drop(&self, drop: &TabDrop, caller: &str) -> Result<DockOutcome, DockError> {
        match drop_plan::plan(drop, caller, &dropped_at(500, 400), &FLAT_FRAME) {
            Plan::Dock(req) => self.dock_req(req),
            other => panic!("should be a docking request: {other:?}"),
        }
    }

    fn tab_bar_drop(&self, view: Uuid, from: &str, initial: Option<Uuid>, index: u32) -> TabDrop {
        TabDrop {
            drag: Uuid::new_v4(),
            view,
            from: from.into(),
            initial,
            to: DropTo::TabBar { index },
        }
    }

    fn seam_drop(
        &self,
        view: Uuid,
        from: &str,
        initial: Option<Uuid>,
        target: Uuid,
        anchor: DropAnchor,
    ) -> TabDrop {
        TabDrop {
            drag: Uuid::new_v4(),
            view,
            from: from.into(),
            initial,
            to: DropTo::Seam {
                target,
                anchor,
                side: DockSide::Right,
                share: 0.5,
            },
        }
    }

    fn new_window_drop(&self, view: Uuid, from: &str) -> TabDrop {
        TabDrop {
            drag: Uuid::new_v4(),
            view,
            from: from.into(),
            initial: None,
            to: DropTo::NewWindow {
                by: NewWindowBy::Drop,
                size: None,
                grab: PointCss { x: 0.0, y: 0.0 },
            },
        }
    }

    fn assert_refused(&self, got: Result<DockOutcome, DockError>, want: DockError, what: &str) {
        let version = self.version();
        assert_eq!(got, Err(want), "{what}");
        assert_eq!(self.version(), version, "{what}: model unchanged");
    }
}

#[test]
fn a_drop_whose_tab_left_its_source_window_moves_it_from_where_it_is_now() {
    let setup = || {
        let w = World::new();
        let m0 = w.main_active();
        let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
        let popout = w.popup();
        let p = w.active_of(&popout);
        w.dock(
            t,
            DockDest::TabBar {
                window: popout.clone(),
                index: None,
                after: None,
            },
            FocusPolicy::Keep,
        )
        .unwrap();
        w.forget();
        (w, m0, t, popout, p)
    };

    let (w, m0, t, popout, p) = setup();
    let out = w
        .tab_drop(
            &w.tab_bar_drop(t, MAIN_WINDOW_LABEL, Some(m0), 0),
            MAIN_WINDOW_LABEL,
        )
        .expect("tab bar");
    assert_eq!(out.window, MAIN_WINDOW_LABEL);
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [t, m0]);
    assert_eq!(
        w.tabs_of(&popout),
        [p],
        "removed from the current window (pop-out)"
    );
    assert_invariants(&w);

    let (w, _, t, popout, p) = setup();
    let out = w
        .tab_drop(
            &w.seam_drop(t, MAIN_WINDOW_LABEL, None, p, DropAnchor::Outer),
            &popout,
        )
        .expect("seam");
    assert_eq!(out.window, popout);
    assert_eq!(w.tabs_of(&popout), [p]);
    assert_eq!(w.owner(t), None, "t attached to p and vanished");
    assert_invariants(&w);

    let (w, _, t, popout, p) = setup();
    let out = w
        .tab_drop(&w.new_window_drop(t, MAIN_WINDOW_LABEL), &popout)
        .expect("new window");
    assert!(!out.reused, "the pop-out has two tabs, so a new window");
    assert_eq!(w.owner(t).as_deref(), Some(out.window.as_str()));
    assert_eq!(w.tabs_of(&popout), [p]);
    assert_eq!(w.host.opened_at.lock().unwrap().len(), 1);
    assert_invariants(&w);
}

// `initial` is the selection of the window the drag started in (main) — the window the dragged tab went to in the meantime (the popout) follows the shell succession even if `initial` is there.
#[test]
fn a_drop_whose_tab_left_its_source_window_leaves_that_window_to_the_shell_succession() {
    let w = World::new();
    let i = w.main_active();
    let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let drop = w.tab_bar_drop(t, MAIN_WINDOW_LABEL, Some(i), 0);
    let popout = w.popup();
    let p = w.active_of(&popout);
    for (tab, index) in [(i, Some(0)), (t, None)] {
        w.dock(
            tab,
            DockDest::TabBar {
                window: popout.clone(),
                index,
                after: None,
            },
            FocusPolicy::Reveal,
        )
        .unwrap();
    }
    assert_eq!(w.tabs_of(&popout), [i, p, t], "precondition");
    assert_eq!(w.active_of(&popout), t, "precondition");
    w.tab_drop(&drop, MAIN_WINDOW_LABEL).expect("accepts");
    assert_eq!(w.tabs_of(&popout), [i, p]);
    assert_eq!(
        w.active_of(&popout),
        p,
        "succession (left neighbour) — not initial"
    );
    assert_eq!(w.active_of(MAIN_WINDOW_LABEL), t);
    assert_invariants(&w);
}

#[test]
fn a_drop_whose_tab_is_gone_is_refused_before_opening_anything() {
    let w = World::new();
    let m0 = w.main_active();
    let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let drops = [
        w.tab_bar_drop(t, MAIN_WINDOW_LABEL, Some(m0), 0),
        w.seam_drop(t, MAIN_WINDOW_LABEL, Some(m0), m0, DropAnchor::Outer),
        w.new_window_drop(t, MAIN_WINDOW_LABEL),
    ];
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, t).unwrap();
    w.forget();
    for drop in &drops {
        w.assert_refused(
            w.tab_drop(drop, MAIN_WINDOW_LABEL),
            DockError::TabNotFound(t),
            &format!("{:?}", drop.to),
        );
    }
    assert!(
        w.host.opened_at.lock().unwrap().is_empty(),
        "refused before opening the window"
    );
    assert!(w.host.moves.lock().unwrap().is_empty());
    assert_eq!(w.ev.take_order(), Vec::<&str>::new(), "no notification");
}

#[test]
fn a_tab_bar_drop_lands_in_the_tab_list_as_it_is_now_and_clamps_to_its_end() {
    let w = World::new();
    let m0 = w.main_active();
    let a = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let (popout, tabs) = w.popup_with(2);
    let t = tabs[1];
    let drop = w.tab_bar_drop(t, &popout, Some(tabs[0]), 1);
    let c = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    w.tab_drop(&drop, MAIN_WINDOW_LABEL).expect("accepts");
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [m0, t, a, c]);
    assert_eq!(
        w.active_of(MAIN_WINDOW_LABEL),
        t,
        "the dropped tab is shown"
    );
    assert_invariants(&w);

    let w = World::new();
    let m0 = w.main_active();
    let a = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let b = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let (popout, tabs) = w.popup_with(2);
    let t = tabs[1];
    let drop = w.tab_bar_drop(t, &popout, Some(tabs[0]), 3);
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, b).unwrap();
    w.tab_drop(&drop, MAIN_WINDOW_LABEL).expect("accepts");
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [m0, a, t]);
    assert_eq!(w.tabs_of(&popout), [tabs[0]]);
    assert_invariants(&w);

    let w = World::new();
    let m0 = w.main_active();
    let a = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let b = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let drop = w.tab_bar_drop(t, MAIN_WINDOW_LABEL, Some(m0), 3);
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, a).unwrap();
    w.tab_drop(&drop, MAIN_WINDOW_LABEL).expect("accepts");
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [m0, b, t]);
    assert_invariants(&w);
}

#[test]
fn a_tab_bar_drop_into_a_window_that_closed_is_refused() {
    let w = World::new();
    let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let popout = w.popup();
    let drop = w.tab_bar_drop(t, MAIN_WINDOW_LABEL, None, 0);
    apply::close_window(&w.state, &w.subs, &w.host, &popout).unwrap();
    w.forget();
    w.assert_refused(
        w.tab_drop(&drop, &popout),
        DockError::WindowNotFound(popout.clone()),
        "closed window",
    );
    assert_eq!(w.owner(t).as_deref(), Some(MAIN_WINDOW_LABEL));
}

#[test]
fn a_seam_drop_lands_in_the_target_layout_as_it_is_now() {
    let setup = || {
        let w = World::new();
        let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
        let popout = w.popup();
        let q = w.active_of(&popout);
        let s = w.empty_slot(q);
        (w, t, popout, q, s)
    };

    // The reference area was split in the meantime — that area remains, so it attaches to that area.
    let (w, t, popout, q, s) = setup();
    let moved = w.slots(t);
    let drop = w.seam_drop(t, MAIN_WINDOW_LABEL, None, q, DropAnchor::Slot { id: s });
    let n = apply::split_slot(&w.state, &w.subs, &w.ev, q, s, SplitDir::TopBottom).unwrap();
    apply::rename_tab(&w.state, &w.ev, q, "new name".into()).unwrap();
    let out = w.tab_drop(&drop, &popout).expect("accepts");
    assert_eq!(out.window, popout);
    let slots = w.slots(q);
    assert!(
        [s, n].iter().chain(&moved).all(|x| slots.contains(x)),
        "two split areas + the attached area: {slots:?}"
    );
    assert_eq!(slots.len(), 2 + moved.len());
    assert_eq!(w.owner(t), None);
    assert_invariants(&w);

    // Outer side — attaches to the whole target tab that was split in the meantime.
    let (w, t, popout, q, s) = setup();
    let drop = w.seam_drop(t, MAIN_WINDOW_LABEL, None, q, DropAnchor::Outer);
    apply::split_slot(&w.state, &w.subs, &w.ev, q, s, SplitDir::LeftRight).unwrap();
    assert!(w.tab_drop(&drop, &popout).is_ok());
    assert_invariants(&w);

    // The reference area vanished in the meantime — rejected.
    let (w, t, popout, q, s) = setup();
    let n = apply::split_slot(&w.state, &w.subs, &w.ev, q, s, SplitDir::TopBottom).unwrap();
    let drop = w.seam_drop(t, MAIN_WINDOW_LABEL, None, q, DropAnchor::Slot { id: n });
    apply::close_slot(&w.state, &w.subs, &w.ev, q, n).unwrap();
    w.assert_refused(
        w.tab_drop(&drop, &popout),
        DockError::SlotNotFound(n),
        "no reference area",
    );

    // The target tab vanished in the meantime — rejected.
    let (w, t, popout, q, _) = setup();
    let other = apply::create_tab(&w.state, &w.subs, &w.ev, &popout, None).unwrap();
    let drop = w.seam_drop(t, MAIN_WINDOW_LABEL, None, q, DropAnchor::Outer);
    apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, &popout, q).unwrap();
    w.assert_refused(
        w.tab_drop(&drop, &popout),
        DockError::TabNotFound(q),
        "no target tab",
    );
    assert_eq!(w.tabs_of(&popout), [other]);
}

#[test]
fn a_seam_drop_onto_a_tab_that_moved_to_another_window_docks_where_that_tab_is_now() {
    let w = World::new();
    let t = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let q = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let drop = w.seam_drop(t, MAIN_WINDOW_LABEL, None, q, DropAnchor::Outer);
    let popout = w.popup();
    w.dock(
        q,
        DockDest::TabBar {
            window: popout.clone(),
            index: None,
            after: None,
        },
        FocusPolicy::Keep,
    )
    .unwrap();
    let out = w.tab_drop(&drop, MAIN_WINDOW_LABEL).expect("accepts");
    assert_eq!(out.window, popout);
    assert_eq!(w.active_of(&popout), q, "the target tab is shown");
    assert_eq!(w.owner(t), None);
    assert_invariants(&w);
}

// main = [i, d] — pressing d (active = d) shows the remaining tab i during the drag, and the user drops at i's seam (same window).
#[test]
fn a_same_window_seam_applies_whichever_tab_the_window_shows_now() {
    let setup = || {
        let w = World::new();
        let i = w.main_active();
        let d = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
        assert_eq!(
            w.active_of(MAIN_WINDOW_LABEL),
            d,
            "the pressed tab is active"
        );
        (w, i, d)
    };

    let (w, i, d) = setup();
    let drop = w.seam_drop(d, MAIN_WINDOW_LABEL, Some(i), i, DropAnchor::Outer);
    assert!(w.tab_drop(&drop, MAIN_WINDOW_LABEL).is_ok());
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [i]);
    assert_invariants(&w);

    let (w, i, d) = setup();
    let drop = w.seam_drop(d, MAIN_WINDOW_LABEL, Some(i), i, DropAnchor::Outer);
    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, i).unwrap();
    let out = w.tab_drop(&drop, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(out.window, MAIN_WINDOW_LABEL);
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [i], "d attached to i's seam");

    let (w, i, d) = setup();
    let x = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, d).unwrap();
    let drop = w.seam_drop(d, MAIN_WINDOW_LABEL, Some(i), i, DropAnchor::Outer);
    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, x).unwrap();
    assert!(w.tab_drop(&drop, MAIN_WINDOW_LABEL).is_ok());
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [i, x]);
    assert_eq!(w.active_of(MAIN_WINDOW_LABEL), i);
    assert_invariants(&w);
}

#[test]
fn a_lone_popout_new_window_drop_reuses_the_window_and_keeps_its_size() {
    let w = World::new();
    let (label, view) = w.lone_popout();
    let version = w.version();
    w.forget();
    let drop = TabDrop {
        drag: Uuid::new_v4(),
        view,
        from: label.clone(),
        initial: Some(view),
        to: DropTo::NewWindow {
            by: NewWindowBy::Drop,
            size: None,
            grab: PointCss { x: 30.0, y: 12.0 },
        },
    };
    let out = w.tab_drop(&drop, &label).unwrap();
    assert!(out.reused);
    assert_eq!(out.window, label);
    assert_eq!(
        &*w.host.moves.lock().unwrap(),
        &[(
            label.clone(),
            WindowPlace {
                pos: Some((470, 388)),
                size: None,
            }
        )],
        "moves to the dragged place and does not pick a size"
    );
    assert!(w.host.opened_at.lock().unwrap().is_empty(), "no new window");
    assert_eq!(w.version(), version, "model change 0");
    assert_invariants(&w);
}

// ── target version — resolved inside the same lock that changes the target (TRD S28 §5-2 · ADR-0307) ─────────────────────────────

impl World {
    fn put(&self, view: Uuid, slot: Uuid, agent: Uuid) {
        apply::assign_agent(
            &self.state,
            &self.subs,
            &self.ev,
            view,
            slot,
            agent.to_string(),
        )
        .unwrap();
    }

    fn put_agent(&self, view: Uuid, slot: Uuid) -> Uuid {
        let agent = Uuid::new_v4();
        self.put(view, slot, agent);
        agent
    }

    fn split(&self, view: Uuid, slot: Uuid, dir: SplitDir) -> Uuid {
        apply::split_slot(&self.state, &self.subs, &self.ev, view, slot, dir).unwrap()
    }

    fn new_tab(&self, label: &str) -> Uuid {
        apply::create_tab(&self.state, &self.subs, &self.ev, label, None).unwrap()
    }

    fn name(&self, agent: Uuid, name: &str) {
        apply::agent_names_updated(
            &self.state,
            &self.ev,
            &[(agent.to_string(), name.to_string())],
        )
        .unwrap();
    }

    fn locate(&self, target: &Target) -> Result<Located, LocateError> {
        target::locate(&self.state.0.lock().unwrap(), target)
    }

    fn content(&self, view: Uuid, slot: Uuid) -> SlotContent {
        self.state
            .0
            .lock()
            .unwrap()
            .slot_content(view, slot)
            .unwrap()
    }

    fn first_slot(&self, view: Uuid) -> Uuid {
        tree::first_slot_id(&self.snapshot(view).layout)
    }

    fn dock_t(
        &self,
        tab: Target,
        to: TargetDest,
        focus: FocusPolicy,
    ) -> Result<DockOutcome, TargetDockError> {
        apply::dock_target(
            &self.state,
            &self.subs,
            &self.ev,
            &self.host,
            &self.labels,
            TargetDockRequest {
                tab,
                to,
                focus,
                mv: DockMove::default(),
            },
        )
    }
}

fn at(window: &str, view: Uuid, slot: Option<Uuid>) -> Located {
    Located {
        window: window.to_string(),
        view,
        slot,
    }
}

fn tab_bar(window: Option<&str>, index: Option<usize>) -> TargetDest {
    TargetDest::TabBar(TabBarSpot::At {
        window: window.map(str::to_string),
        index,
    })
}

fn after(agent: Uuid) -> TargetDest {
    TargetDest::TabBar(TabBarSpot::After(Target::TabOf(agent)))
}

const NO_PLACE: WindowPlace = WindowPlace {
    pos: None,
    size: None,
};

// ── target version: resolving ──

#[test]
fn locate_finds_a_tab_and_a_slot_by_id() {
    let w = World::new();
    let main = w.main_active();
    let left = w.empty_slot(main);
    let (label, tabs) = w.popup_with(1);
    let pop_slot = w.empty_slot(tabs[0]);

    assert_eq!(
        w.locate(&Target::Tab(tabs[0])),
        Ok(at(&label, tabs[0], None))
    );
    assert_eq!(
        w.locate(&Target::Slot {
            view: Some(main),
            slot: left
        }),
        Ok(at(MAIN_WINDOW_LABEL, main, Some(left)))
    );
    assert_eq!(
        w.locate(&Target::Slot {
            view: None,
            slot: pop_slot
        }),
        Ok(at(&label, tabs[0], Some(pop_slot))),
        "finds that tab · window from the area id alone"
    );

    let bogus = Uuid::new_v4();
    let misses = [
        (Target::Tab(bogus), LocateError::TabNotFound(bogus)),
        (
            Target::Slot {
                view: Some(bogus),
                slot: left,
            },
            LocateError::TabNotFound(bogus),
        ),
        (
            Target::Slot {
                view: Some(main),
                slot: pop_slot,
            },
            LocateError::SlotNotInTab {
                slot: pop_slot,
                tab: main,
            },
        ),
        (
            Target::Slot {
                view: None,
                slot: bogus,
            },
            LocateError::SlotNotFound(bogus),
        ),
    ];
    for (target, want) in misses {
        let got = w.locate(&target).unwrap_err();
        assert_eq!(got, want);
        assert_eq!(got.by(), TargetBy::Id, "{want}");
        assert!(got.candidates().is_empty());
    }
}

#[test]
fn locate_by_agent_takes_one_place_and_refuses_several_or_none_with_candidates() {
    let w = World::new();
    // main tab a = [m0 one | m1 twice | m2 twice] · main tab b = [b0 spread] · popout = [p0 spread]
    let a = w.main_active();
    let m0 = w.empty_slot(a);
    let m1 = w.split(a, m0, SplitDir::LeftRight);
    let m2 = w.split(a, m1, SplitDir::TopBottom);
    let one = w.put_agent(a, m0);
    let twice = w.put_agent(a, m1);
    w.put(a, m2, twice);
    let b = w.new_tab(MAIN_WINDOW_LABEL);
    let b0 = w.empty_slot(b);
    let spread = w.put_agent(b, b0);
    let (label, tabs) = w.popup_with(1);
    let p0 = w.empty_slot(tabs[0]);
    w.put(tabs[0], p0, spread);
    w.name(one, "alpha");
    w.name(twice, "beta");

    assert_eq!(
        w.locate(&Target::SlotOf(one)),
        Ok(at(MAIN_WINDOW_LABEL, a, Some(m0)))
    );
    assert_eq!(
        w.locate(&Target::TabOf(one)),
        Ok(at(MAIN_WINDOW_LABEL, a, None))
    );
    assert_eq!(
        w.locate(&Target::TabOf(twice)),
        Ok(at(MAIN_WINDOW_LABEL, a, None)),
        "two areas inside one tab means one tab"
    );

    let LocateError::AgentAmbiguous { agent, places } =
        w.locate(&Target::SlotOf(twice)).unwrap_err()
    else {
        panic!("two areas are ambiguous");
    };
    assert_eq!(agent, twice);
    assert_eq!(places.iter().map(|p| p.slot).collect::<Vec<_>>(), [m1, m2]);

    let spread_err = w.locate(&Target::TabOf(spread)).unwrap_err();
    assert_eq!(spread_err.by(), TargetBy::Agent);
    let LocateError::AgentAmbiguous { places, .. } = &spread_err else {
        panic!("two tabs are ambiguous: {spread_err}");
    };
    assert_eq!(
        places
            .iter()
            .map(|p| (p.window.as_str(), p.number, p.view, p.tab_index, p.slot))
            .collect::<Vec<_>>(),
        [
            (MAIN_WINDOW_LABEL, 1, b, 1, b0),
            (label.as_str(), 2, tabs[0], 0, p0)
        ],
        "window number order → tab row order"
    );
    let candidates = spread_err.candidates();
    assert_eq!(candidates.len(), 2);
    assert!(candidates[0].contains(&b0.to_string()) && candidates[0].contains(MAIN_WINDOW_LABEL));
    assert!(candidates[1].contains(&p0.to_string()) && candidates[1].contains(&label));

    let ghost = Uuid::new_v4();
    let missing = w.locate(&Target::SlotOf(ghost)).unwrap_err();
    assert_eq!(
        missing,
        LocateError::AgentNotShown {
            agent: ghost,
            shown: vec!["alpha".into(), "beta".into(), spread.to_string()],
        },
        "shown agents — without overlap · the id if there is no name"
    );
    assert_eq!(missing.by(), TargetBy::Agent);
    assert_eq!(missing.candidates().len(), 3);
}

#[test]
fn not_shown_candidates_stop_at_five() {
    let w = World::new();
    let main = w.main_active();
    let mut slot = w.empty_slot(main);
    for i in 0..6 {
        let agent = w.put_agent(main, slot);
        w.name(agent, &format!("a{i}"));
        if i < 5 {
            slot = w.split(main, slot, SplitDir::LeftRight);
        }
    }
    let LocateError::AgentNotShown { shown, .. } =
        w.locate(&Target::TabOf(Uuid::new_v4())).unwrap_err()
    else {
        panic!("a nonexistent agent");
    };
    assert_eq!(shown, ["a0", "a1", "a2", "a3", "a4"]);
}

#[test]
fn locate_by_spatial_word_reads_the_visible_tab_of_the_window() {
    let w = World::new();
    let main = w.main_active();
    let left = w.empty_slot(main);
    let right = w.split(main, left, SplitDir::LeftRight); // focus = right

    let word = |token, window: Option<&str>| {
        w.locate(&Target::At {
            token,
            window: window.map(str::to_string),
        })
    };
    assert_eq!(
        word(SpatialToken::TopRight, None),
        Ok(at(MAIN_WINDOW_LABEL, main, Some(right)))
    );
    assert_eq!(
        word(SpatialToken::Left, None),
        Ok(at(MAIN_WINDOW_LABEL, main, Some(left))),
        "direction relative to the focus area"
    );
    let miss = word(SpatialToken::Right, None).unwrap_err();
    assert_eq!(
        miss,
        LocateError::NoSlotAt {
            token: SpatialToken::Right,
            window: MAIN_WINDOW_LABEL.into()
        }
    );
    assert_eq!(miss.by(), TargetBy::Spatial);

    let fresh = w.new_tab(MAIN_WINDOW_LABEL);
    assert_eq!(
        word(SpatialToken::TopRight, None).unwrap().view,
        fresh,
        "resolved in the visible tab, not a hidden one"
    );
    let label = w.popup();
    let popout_tab = w.active_of(&label);
    assert_eq!(
        word(SpatialToken::TopLeft, Some(&label)).unwrap(),
        at(&label, popout_tab, Some(w.first_slot(popout_tab)))
    );
    let gone = word(SpatialToken::TopLeft, Some("no-such")).unwrap_err();
    assert_eq!(gone, LocateError::WindowNotFound("no-such".into()));
    assert_eq!(gone.by(), TargetBy::Spatial);
}

// Sequential, so it cannot catch the regression "resolve in one lock, move in another". That beside-area · tab-row docking resolves and moves in one lock is kept by structure: the resolving closure receives the lock's `&ViewManager` only as an argument (`dock_in_place` of `apply/docking.rs`). What really races between locks is only new-window docking (two locks; the two tests below — window port · window move interjection). No test-only interjection door exists in production code: where that door sits is exactly the gap measured, so regressed code could move it too.
#[test]
fn a_tab_the_agent_left_after_its_name_was_resolved_is_never_moved() {
    let w = World::new();
    let (label, tabs) = w.popup_with(2);
    let slot = w.empty_slot(tabs[0]);
    // After the daemon resolved the name to this id and before applying, another write changed that area to another agent; applying by the resolved tab id would move tabs[0], which the agent left.
    let resolved = w.put_agent(tabs[0], slot);
    w.put(tabs[0], slot, Uuid::new_v4());
    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();

    let err = w
        .dock_t(
            Target::TabOf(resolved),
            tab_bar(Some(MAIN_WINDOW_LABEL), None),
            FocusPolicy::Keep,
        )
        .unwrap_err();

    assert!(
        matches!(&err, TargetDockError::Subject(LocateError::AgentNotShown { agent, .. }) if *agent == resolved),
        "{err:?}"
    );
    assert_eq!(
        w.tabs_of(&label),
        tabs,
        "the tab that agent left stays in place"
    );
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());

    // If that agent moved to another tab, the tab it is in now is moved — not the old tab resolved earlier.
    w.put(tabs[1], w.empty_slot(tabs[1]), resolved);
    let out = w
        .dock_t(
            Target::TabOf(resolved),
            tab_bar(Some(MAIN_WINDOW_LABEL), None),
            FocusPolicy::Keep,
        )
        .unwrap();
    assert_eq!(out.tab, tabs[1]);
    assert_eq!(w.tabs_of(&label), [tabs[0]]);
    assert_eq!(w.owner(tabs[1]).as_deref(), Some(MAIN_WINDOW_LABEL));
    assert_invariants(&w);
}

#[test]
fn a_detach_whose_target_changes_while_the_window_opens_withdraws_it_and_moves_nothing() {
    // (prewarmed window handover, the tab given by id closed) — otherwise that agent moves to another tab.
    for (prewarmed, closes) in [(false, false), (true, false), (false, true)] {
        let w = World::new();
        let main = w.main_active();
        let first = w.new_tab(MAIN_WINDOW_LABEL);
        let slot = w.empty_slot(main);
        let other = w.empty_slot(first);
        let agent = w.put_agent(main, slot);
        let spare = prewarmed.then(|| w.prewarm());
        let target = if closes {
            Target::Tab(first)
        } else {
            Target::TabOf(agent)
        };
        *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
            let mut mgr = state.0.lock().unwrap();
            if closes {
                mgr.close_tab(MAIN_WINDOW_LABEL, first).unwrap();
            } else {
                mgr.set_slot_content(main, slot, SlotContent::Empty)
                    .unwrap();
                mgr.assign_agent(first, other, agent.to_string()).unwrap();
            }
        }));
        let resyncs = w.resyncs();
        w.forget();

        let out = w.dock_t(target, TargetDest::NewWindow { at: AT }, FocusPolicy::Keep);

        assert_eq!(out, Err(TargetDockError::Moved), "{prewarmed} {closes}");
        let opened: Vec<String> = w
            .host
            .opened_at
            .lock()
            .unwrap()
            .iter()
            .map(|(label, _, _)| label.clone())
            .collect();
        assert_eq!(opened.len(), 1);
        assert!(
            !w.window_exists(&opened[0]),
            "the opened window does not enter the model"
        );
        let journal = w.journal.take();
        match &spare {
            Some(spare) => {
                assert!(journal.contains(&format!("release:{spare}")), "{journal:?}");
                assert!(!w.claim_outstanding());
            }
            None => assert_eq!(
                &*w.host.closed.lock().unwrap(),
                &opened,
                "reaps the window just opened"
            ),
        }
        let want = if closes {
            vec![main]
        } else {
            vec![main, first]
        };
        assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), want, "nothing was moved");
        assert_eq!(w.resyncs(), resyncs);
        assert_eq!(w.ev.take_order(), Vec::<&str>::new());
        assert!(w.host.placed.lock().unwrap().is_empty());
        assert_invariants(&w);
    }
}

#[test]
fn a_reused_detach_whose_agent_leaves_while_the_window_moves_answers_moved() {
    let w = World::new();
    let main = w.main_active();
    let main_slot = w.empty_slot(main);
    let (label, lone) = w.lone_popout();
    let lone_slot = w.empty_slot(lone);
    let agent = w.put_agent(lone, lone_slot);
    // While moving the window, that agent moves to a main tab — the tab of the reused window is no longer that agent's tab.
    *w.host.during_move.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_slot_content(lone, lone_slot, SlotContent::Empty)
            .unwrap();
        mgr.assign_agent(main, main_slot, agent.to_string())
            .unwrap();
    }));
    let resyncs = w.resyncs();
    w.forget();

    let out = w.dock_t(
        Target::TabOf(agent),
        TargetDest::NewWindow { at: NO_PLACE },
        FocusPolicy::Keep,
    );

    assert_eq!(out, Err(TargetDockError::Moved));
    assert_eq!(&*w.host.moves.lock().unwrap(), &[(label.clone(), NO_PLACE)]);
    assert!(w.host.opened_at.lock().unwrap().is_empty(), "no new window");
    assert_eq!(w.tabs_of(&label), [lone], "the reused window stays as is");
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [main]);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert_invariants(&w);
}

#[test]
fn a_detach_by_agent_opens_a_window_for_its_tab_without_taking_focus() {
    let w = World::new();
    let main = w.main_active();
    let t = w.new_tab(MAIN_WINDOW_LABEL);
    let agent = w.put_agent(t, w.empty_slot(t));
    w.forget();

    let out = w
        .dock_t(
            Target::TabOf(agent),
            TargetDest::NewWindow { at: NO_PLACE },
            FocusPolicy::Keep,
        )
        .unwrap();

    assert!(out.changed && !out.reused);
    assert_eq!(out.tab, t);
    assert_eq!(w.owner(t), Some(out.window.clone()));
    assert_eq!(
        out.views,
        [t, main],
        "the new window's tab + the tab newly visible in main"
    );
    let opened = w.host.opened_at.lock().unwrap().clone();
    assert_eq!(
        opened,
        [(out.window.clone(), NO_PLACE, false)],
        "opens without activation"
    );
    assert_invariants(&w);
}

// ── target version: tab row position ──

#[test]
fn a_tab_bar_move_after_an_agents_tab_lands_right_behind_it() {
    let w = World::new();
    let s = w.main_active();
    let a = w.new_tab(MAIN_WINDOW_LABEL);
    let x = w.new_tab(MAIN_WINDOW_LABEL);
    let agent = w.put_agent(a, w.empty_slot(a));

    let out = w
        .dock_t(Target::Tab(s), after(agent), FocusPolicy::Keep)
        .unwrap();
    assert!(out.changed);
    assert_eq!(out.window, MAIN_WINDOW_LABEL);
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [a, s, x]);

    w.dock_t(Target::Tab(x), after(agent), FocusPolicy::Keep)
        .unwrap();
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [a, x, s]);

    let out = w
        .dock_t(Target::Tab(x), after(agent), FocusPolicy::Keep)
        .unwrap();
    assert!(!out.changed);

    let (label, ptabs) = w.popup_with(2);
    let there = w.put_agent(ptabs[0], w.empty_slot(ptabs[0]));
    let out = w
        .dock_t(Target::Tab(s), after(there), FocusPolicy::Keep)
        .unwrap();
    assert_eq!(out.window, label);
    assert_eq!(w.tabs_of(&label), [ptabs[0], s, ptabs[1]]);
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [a, x]);
    assert_invariants(&w);
}

#[test]
fn a_tab_bar_move_after_its_own_or_an_ambiguous_tab_is_refused_unchanged() {
    let w = World::new();
    let s = w.main_active();
    let other = w.new_tab(MAIN_WINDOW_LABEL);
    let mine = w.put_agent(s, w.empty_slot(s));
    let spread = w.put_agent(other, w.empty_slot(other));
    let (_, ptabs) = w.popup_with(1);
    w.put(ptabs[0], w.empty_slot(ptabs[0]), spread);
    let version = w.version();
    w.forget();

    assert_eq!(
        w.dock_t(Target::Tab(s), after(mine), FocusPolicy::Keep),
        Err(TargetDockError::Dock(DockError::SelfTarget)),
        "insert after itself"
    );
    let err = w
        .dock_t(Target::Tab(s), after(spread), FocusPolicy::Keep)
        .unwrap_err();
    assert!(
        matches!(
            err,
            TargetDockError::Dest(LocateError::AgentAmbiguous { .. })
        ),
        "{err:?}"
    );
    assert_eq!(
        w.dock(
            s,
            DockDest::TabBar {
                window: MAIN_WINDOW_LABEL.into(),
                index: None,
                after: Some(ptabs[0]),
            },
            FocusPolicy::Keep,
        ),
        Err(DockError::TabNotFound(ptabs[0])),
        "id edition — a reference that is not that window's tab"
    );
    assert_eq!(w.version(), version);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
    assert_invariants(&w);
}

#[test]
fn a_target_dock_that_changes_nothing_says_so() {
    let w = World::new();
    let (label, tabs) = w.popup_with(2);
    let version = w.version();

    let out = w
        .dock_t(
            Target::Tab(tabs[1]),
            tab_bar(None, Some(1)),
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(!out.changed, "the same window, the same place");
    assert_eq!(out.window, label);
    assert_eq!(out.views, [tabs[1]]);
    assert_eq!(w.version(), version);

    let (lone_label, lone) = w.lone_popout();
    let version = w.version();
    let out = w
        .dock_t(
            Target::Tab(lone),
            TargetDest::NewWindow { at: NO_PLACE },
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(
        out.reused && !out.changed,
        "a pop-out that is already alone"
    );
    assert_eq!(out.window, lone_label);
    assert_eq!(w.version(), version);

    let out = w
        .dock_t(
            Target::Tab(tabs[1]),
            tab_bar(None, Some(0)),
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(out.changed);
    assert_eq!(w.tabs_of(&label), [tabs[1], tabs[0]]);
}

// ── target version: attaching beside an area · default share ──

#[test]
fn a_seam_dock_without_a_share_takes_the_mouse_formula_or_half_when_unmeasured() {
    // Splits the target tab left/right first so the area frame (left half) and the whole canvas give different shares — tells whether a beside-area drop counted by the area frame and a whole-tab drop by the canvas. Original size = source window canvas (width 200).
    let slot_frame = PxRect {
        x0: 0,
        y0: 0,
        x1: 500,
        y1: 600,
    };
    let canvas = PxRect {
        x0: 0,
        y0: 0,
        x1: 1000,
        y1: 600,
    };
    let original = SizeCss { w: 200.0, h: 150.0 };
    // (measured?, whole tab, share)
    for (measured, whole, want) in [
        (true, false, 0.4),
        (true, true, 0.2),
        (false, false, target::UNMEASURED_SHARE),
        (false, true, target::UNMEASURED_SHARE),
    ] {
        let w = World::new();
        let target_tab = w.main_active();
        let beside = w.empty_slot(target_tab);
        w.split(target_tab, beside, SplitDir::LeftRight);
        let host_agent = w.put_agent(target_tab, beside);
        let original_split = apply::list_splits(&w.state, target_tab).unwrap()[0].id;
        let (label, tabs) = w.popup_with(2);
        let source = tabs[1];
        if measured {
            apply::report_window_canvas(&w.state, MAIN_WINDOW_LABEL, 1000, 600).unwrap();
            apply::report_window_canvas(&w.state, &label, 200, 150).unwrap();
        }

        let out = w
            .dock_t(
                Target::Tab(source),
                TargetDest::Seam {
                    beside: Target::SlotOf(host_agent),
                    whole,
                    side: DockSide::Left,
                    share: None,
                },
                FocusPolicy::Keep,
            )
            .unwrap();

        assert_eq!(
            out.tab, target_tab,
            "resulting tab = the surviving target tab"
        );
        assert_eq!(w.owner(source), None);
        let added: Vec<f64> = apply::list_splits(&w.state, target_tab)
            .unwrap()
            .into_iter()
            .filter(|s| s.id != original_split)
            .map(|s| s.ratio)
            .collect();
        assert_eq!(added, [want], "{measured} {whole}");
        if measured {
            let frame = if whole { canvas } else { slot_frame };
            assert_eq!(attach_share(original, DockSide::Left, frame), want);
        }
        assert_invariants(&w);
    }
}

// ADR-0578: each canvas is in its own page's pixels — a tab as wide on the screen takes the same share, whatever the zoom of either window.
#[test]
fn the_default_share_compares_two_windows_of_different_zoom_in_window_pixels() {
    let page = |window_px: f64, zoom: Zoom| (window_px / zoom.factor()).round() as u32;
    let zooms = [25, 90, 100, 110, 500].map(Zoom::nearest);
    for to in zooms {
        for from in zooms {
            let w = World::new();
            let target_tab = w.main_active();
            let (label, tabs) = w.popup_with(2);
            {
                let mut mgr = w.state.0.lock().unwrap();
                mgr.set_window_zoom(MAIN_WINDOW_LABEL, to).unwrap();
                mgr.set_window_zoom(&label, from).unwrap();
            }
            // On the screen 3000 × 2400 and 900 × 600.
            let (main, popup) = (
                (page(3000.0, to), page(2400.0, to)),
                (page(900.0, from), page(600.0, from)),
            );
            apply::report_window_canvas(&w.state, MAIN_WINDOW_LABEL, main.0, main.1).unwrap();
            apply::report_window_canvas(&w.state, &label, popup.0, popup.1).unwrap();

            w.dock_t(
                Target::Tab(tabs[1]),
                TargetDest::Seam {
                    beside: Target::Tab(target_tab),
                    whole: true,
                    side: DockSide::Left,
                    share: None,
                },
                FocusPolicy::Keep,
            )
            .unwrap();

            let share = apply::list_splits(&w.state, target_tab).unwrap()[0].ratio;
            assert!((share - 0.3).abs() < 0.002, "{from:?} into {to:?}: {share}");
        }
    }
}

#[test]
fn a_seam_dock_beside_a_tab_needs_whole_and_beside_its_own_slot_is_self() {
    let w = World::new();
    let target_tab = w.main_active();
    let (_, tabs) = w.popup_with(2);
    let source_slot = w.empty_slot(tabs[1]);
    let version = w.version();
    let seam = |beside, whole| TargetDest::Seam {
        beside,
        whole,
        side: DockSide::Right,
        share: Some(DOCK_NEW_SHARE),
    };

    assert_eq!(
        w.dock_t(
            Target::Tab(tabs[1]),
            seam(Target::Tab(target_tab), false),
            FocusPolicy::Keep
        ),
        Err(TargetDockError::NotASlot)
    );
    assert_eq!(
        w.dock_t(
            Target::Tab(tabs[1]),
            seam(
                Target::Slot {
                    view: None,
                    slot: source_slot
                },
                false
            ),
            FocusPolicy::Keep
        ),
        Err(TargetDockError::Dock(DockError::SelfTarget))
    );
    assert_eq!(w.version(), version);
    w.dock_t(
        Target::Tab(tabs[1]),
        seam(Target::Tab(target_tab), true),
        FocusPolicy::Keep,
    )
    .unwrap();
    assert!(w.slots(target_tab).contains(&source_slot));
    assert_invariants(&w);
}

// ── target version: area · tab writes ──

#[test]
fn slot_writes_by_target_resolve_inside_their_own_lock() {
    let w = World::new();
    let main = w.main_active();
    let left = w.empty_slot(main);
    let agent = w.put_agent(main, left);
    w.forget();

    let split = apply::split_slot_at(
        &w.state,
        &w.subs,
        &w.ev,
        &Target::SlotOf(agent),
        SplitDir::LeftRight,
    )
    .unwrap();
    let (found, right) = (split.at, split.out);
    assert_eq!(found, at(MAIN_WINDOW_LABEL, main, Some(left)));
    assert_eq!(w.slots(main), [left, right]);
    assert_notified(&w, "split_slot_at");

    apply::focus_slot_at(
        &w.state,
        &w.ev,
        &Target::At {
            token: SpatialToken::TopLeft,
            window: None,
        },
    )
    .unwrap();
    assert_eq!(w.snapshot(main).focused_slot_id, Some(left));
    assert_notified(&w, "focus_slot_at");

    let right_only = Target::Slot {
        view: None,
        slot: right,
    };
    apply::set_slot_content_at(
        &w.state,
        &w.subs,
        &w.ev,
        &right_only,
        SlotContent::AgentList,
    )
    .unwrap();
    assert_eq!(w.content(main, right), SlotContent::AgentList);
    apply::set_usage_slot_at(&w.state, &w.subs, &w.ev, &right_only, Some(false), None).unwrap();
    assert_eq!(
        w.content(main, right),
        SlotContent::Usage {
            show_claude: false,
            show_codex: true
        }
    );
    let other = Uuid::new_v4();
    apply::assign_agent_at(
        &w.state,
        &w.subs,
        &w.ev,
        &Target::At {
            token: SpatialToken::TopRight,
            window: None,
        },
        other.to_string(),
    )
    .unwrap();
    assert_eq!(
        w.content(main, right),
        SlotContent::Agent {
            agent_id: other.to_string()
        }
    );

    let version = w.version();
    let resyncs = w.resyncs();
    w.forget();
    assert_eq!(
        apply::close_slot_at(&w.state, &w.subs, &w.ev, &Target::TabOf(agent)),
        Err(TargetError::NotASlot),
        "a target that points at a tab for an area write"
    );
    let ghost = Uuid::new_v4();
    assert!(matches!(
        apply::close_slot_at(&w.state, &w.subs, &w.ev, &Target::SlotOf(ghost)),
        Err(TargetError::Locate(LocateError::AgentNotShown { .. }))
    ));
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());

    let closed = apply::close_slot_at(&w.state, &w.subs, &w.ev, &Target::SlotOf(other)).unwrap();
    assert_eq!(closed.at.slot, Some(right));
    assert_eq!(w.slots(main), [left]);
    assert_invariants(&w);
}

#[test]
fn tab_writes_by_target_take_the_window_from_the_tab() {
    let w = World::new();
    let main = w.main_active();
    let t = w.new_tab(MAIN_WINDOW_LABEL);
    let agent = w.put_agent(main, w.empty_slot(main));
    let label = w.popup();
    w.forget();

    let found =
        apply::switch_tab_at(&w.state, &w.subs, &w.ev, None, &Target::TabOf(agent)).unwrap();
    assert_eq!(found, at(MAIN_WINDOW_LABEL, main, None));
    assert_eq!(w.active_of(MAIN_WINDOW_LABEL), main);
    assert_notified(&w, "switch_tab_at");
    assert!(
        matches!(
            apply::switch_tab_at(
                &w.state,
                &w.subs,
                &w.ev,
                Some(label.as_str()),
                &Target::TabOf(agent)
            ),
            Err(TargetError::Apply(_))
        ),
        "if a window is given it must be a tab of that window"
    );

    apply::rename_tab_at(&w.state, &w.ev, &Target::TabOf(agent), "work".into()).unwrap();
    let names = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(names.tabs[0].name, "work");

    let closed = apply::close_tab_at(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        None,
        &Target::TabOf(agent),
    )
    .unwrap();
    assert_eq!(closed.at.view, main);
    assert_eq!(closed.out, Some(t), "the tab now visible in that window");
    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [t]);

    let only = w.active_of(&label);
    let closed =
        apply::close_tab_at(&w.state, &w.subs, &w.ev, &w.host, None, &Target::Tab(only)).unwrap();
    assert_eq!(
        closed.out, None,
        "if it is the last tab the window closes with it"
    );
    assert_eq!(&*w.host.closed.lock().unwrap(), &[label.clone()]);
    assert_invariants(&w);
}

// ── the id edition and the target edition of one write ──

type IdWrite = fn(&World, Uuid, Uuid) -> Result<(), String>;
type TargetWrite = fn(&World, &Target) -> Result<Vec<LayoutRow>, TargetError>;

const SOME_AGENT: Uuid = Uuid::from_u128(7);

// (name, id edition, target edition → its rows, re-syncs of one write). Focus moves no routing, so 0 (ADR-0066).
const AREA_WRITES: [(&str, IdWrite, TargetWrite, usize); 6] = [
    (
        "split_slot",
        |w, view, slot| {
            apply::split_slot(&w.state, &w.subs, &w.ev, view, slot, SplitDir::LeftRight).map(drop)
        },
        |w, target| {
            apply::split_slot_at(&w.state, &w.subs, &w.ev, target, SplitDir::LeftRight)
                .map(|wrote| wrote.rows)
        },
        1,
    ),
    (
        "close_slot",
        |w, view, slot| apply::close_slot(&w.state, &w.subs, &w.ev, view, slot),
        |w, target| apply::close_slot_at(&w.state, &w.subs, &w.ev, target).map(|wrote| wrote.rows),
        1,
    ),
    (
        "focus_slot",
        |w, view, slot| apply::focus_slot(&w.state, &w.ev, view, slot),
        |w, target| apply::focus_slot_at(&w.state, &w.ev, target).map(|wrote| wrote.rows),
        0,
    ),
    (
        "assign_agent",
        |w, view, slot| {
            apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, SOME_AGENT.to_string())
        },
        |w, target| {
            apply::assign_agent_at(&w.state, &w.subs, &w.ev, target, SOME_AGENT.to_string())
                .map(|wrote| wrote.rows)
        },
        1,
    ),
    (
        "set_slot_content",
        |w, view, slot| {
            apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::AgentList)
        },
        |w, target| {
            apply::set_slot_content_at(&w.state, &w.subs, &w.ev, target, SlotContent::AgentList)
                .map(|wrote| wrote.rows)
        },
        1,
    ),
    (
        "set_usage_slot",
        |w, view, slot| {
            apply::set_usage_slot(&w.state, &w.subs, &w.ev, view, slot, Some(false), None)
        },
        |w, target| {
            apply::set_usage_slot_at(&w.state, &w.subs, &w.ev, target, Some(false), None)
                .map(|wrote| wrote.rows)
        },
        1,
    ),
];

fn rows_now(w: &World, view: Uuid) -> Vec<LayoutRow> {
    rows_of_views(&w.state.0.lock().unwrap(), &[view])
}

// The id edition answers the model's own error, not the target resolver's (`LocateError` names the same miss with other words).
#[test]
fn id_writes_refuse_with_the_models_error_text() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let ghost = Uuid::new_v4();
    let no_view = Err(LayoutError::ViewNotFound(ghost).to_string());
    let no_slot = Err(LayoutError::SlotNotFound(ghost).to_string());
    let no_window = Err(LayoutError::WindowNotFound("no-such".to_string()).to_string());

    for (name, by_id, _, _) in AREA_WRITES {
        assert_eq!(by_id(&w, ghost, slot), no_view, "{name}: unknown view");
        assert_eq!(by_id(&w, view, ghost), no_slot, "{name}: unknown slot");
    }
    let switch = |window: &str, view| apply::switch_tab(&w.state, &w.subs, &w.ev, window, view);
    let close =
        |window: &str, view| apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, window, view);
    assert_eq!(switch(MAIN_WINDOW_LABEL, ghost), no_view);
    assert_eq!(switch("no-such", view), no_window);
    assert_eq!(close(MAIN_WINDOW_LABEL, ghost), no_view);
    assert_eq!(close("no-such", view), no_window);
    assert_eq!(
        apply::rename_tab(&w.state, &w.ev, ghost, "x".to_string()),
        no_view
    );

    assert_eq!(w.resyncs(), 0);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
}

#[test]
fn both_editions_on_a_poisoned_lock_refuse_with_its_text_after_the_content_check() {
    let w = World::new();
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let area = Target::Slot { view: None, slot };
    let tab = Target::Tab(view);
    poison(&w.state);
    let text = w.state.0.lock().map(drop).unwrap_err().to_string();
    let by_id = Err(text.clone());
    let refused = TargetError::Apply(text);

    for (name, id_edition, target_edition, _) in AREA_WRITES {
        assert_eq!(id_edition(&w, view, slot), by_id, "{name}");
        assert_eq!(
            target_edition(&w, &area),
            Err(refused.clone()),
            "{name} by target"
        );
    }
    assert_eq!(
        apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, view),
        by_id
    );
    assert_eq!(
        apply::switch_tab_at(&w.state, &w.subs, &w.ev, None, &tab),
        Err(refused.clone())
    );
    assert_eq!(
        apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, view),
        by_id
    );
    assert_eq!(
        apply::close_tab_at(&w.state, &w.subs, &w.ev, &w.host, None, &tab),
        Err(refused.clone())
    );
    assert_eq!(
        apply::rename_tab(&w.state, &w.ev, view, "x".to_string()),
        by_id
    );
    assert_eq!(
        apply::rename_tab_at(&w.state, &w.ev, &tab, "x".to_string()),
        Err(refused)
    );

    // The poisoned lock would answer first if the check came after it.
    let unopenable = settings("shortcuts");
    let why = unopenable.check_write().unwrap_err();
    assert_eq!(
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, unopenable.clone()),
        Err(why.clone())
    );
    assert_eq!(
        apply::set_slot_content_at(&w.state, &w.subs, &w.ev, &area, unopenable),
        Err(TargetError::Apply(why))
    );

    assert_eq!(w.resyncs(), 0);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
}

#[test]
fn both_editions_of_an_area_write_announce_and_resync_alike() {
    for (name, id_edition, target_edition, resyncs) in AREA_WRITES {
        for by_target in [false, true] {
            let case = format!("{name} by_target={by_target}");
            let w = World::new();
            let view = w.main_active();
            let slot = w.empty_slot(view);
            w.split(view, slot, SplitDir::LeftRight);
            w.new_tab(MAIN_WINDOW_LABEL);
            w.forget();
            let before = w.resyncs();

            if by_target {
                let rows = target_edition(&w, &Target::Slot { view: None, slot }).unwrap();
                assert!(!rows.is_empty(), "{case}");
                assert_eq!(rows, rows_now(&w, view), "{case}: the tab as written");
            } else {
                id_edition(&w, view, slot).unwrap();
            }

            assert_eq!(w.ev.take_order(), ["layout", "tabs"], "{case}");
            assert_eq!(w.notified_views(), [view], "{case}");
            assert_eq!(w.notified_windows(), [MAIN_WINDOW_LABEL], "{case}");
            w.assert_notified_at_current_version();
            assert_eq!(w.resyncs(), before + resyncs, "{case}");
        }
    }
}

// How a tab write names its tab: `None` = the id edition, `Some(window)` = the target edition with that window argument.
const TAB_EDITIONS: [Option<Option<&str>>; 3] = [None, Some(None), Some(Some(MAIN_WINDOW_LABEL))];

#[test]
fn both_editions_of_a_tab_write_announce_and_resync_alike() {
    for edition in TAB_EDITIONS {
        let w = World::new();
        let first = w.main_active();
        let second = w.new_tab(MAIN_WINDOW_LABEL);
        w.forget();
        let before = w.resyncs();

        match edition {
            None => apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first).unwrap(),
            Some(window) => assert_eq!(
                apply::switch_tab_at(&w.state, &w.subs, &w.ev, window, &Target::Tab(first)),
                Ok(at(MAIN_WINDOW_LABEL, first, None))
            ),
        }
        assert_eq!(w.active_of(MAIN_WINDOW_LABEL), first);
        assert_eq!(w.ev.take_order(), ["layout", "tabs"], "switch {edition:?}");
        assert_eq!(w.notified_views(), [first], "switch {edition:?}");
        assert_eq!(w.resyncs(), before + 1, "switch {edition:?}");
        w.forget();

        // ADR-0057: the name is only in the tab list, and routing does not change.
        match edition {
            None => apply::rename_tab(&w.state, &w.ev, first, "work".to_string()).unwrap(),
            Some(_) => assert_eq!(
                apply::rename_tab_at(&w.state, &w.ev, &Target::Tab(first), "work".to_string()),
                Ok(at(MAIN_WINDOW_LABEL, first, None))
            ),
        }
        assert_eq!(w.ev.take_order(), ["tabs"], "rename {edition:?}");
        assert_eq!(w.resyncs(), before + 1, "rename {edition:?}");
        w.forget();

        match edition {
            None => apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, first)
                .unwrap(),
            Some(window) => {
                let target = Target::Tab(first);
                let closed =
                    apply::close_tab_at(&w.state, &w.subs, &w.ev, &w.host, window, &target)
                        .unwrap();
                assert_eq!(closed.at, at(MAIN_WINDOW_LABEL, first, None));
                assert_eq!(closed.out, Some(second));
                assert!(!closed.rows.is_empty());
                assert_eq!(closed.rows, rows_now(&w, second), "the tab now visible");
            }
        }
        assert_eq!(w.ev.take_order(), ["layout", "tabs"], "close {edition:?}");
        assert_eq!(w.notified_views(), [second], "close {edition:?}");
        assert_eq!(w.resyncs(), before + 2, "close {edition:?}");
        assert!(w.host.closed.lock().unwrap().is_empty());
    }
}

#[test]
fn both_editions_closing_a_popouts_last_tab_only_close_its_os_window() {
    for by_target in [false, true] {
        let w = World::new();
        let (label, tabs) = w.popup_with(1);
        w.forget();
        let before = w.resyncs();

        if by_target {
            let target = Target::Tab(tabs[0]);
            let closed =
                apply::close_tab_at(&w.state, &w.subs, &w.ev, &w.host, None, &target).unwrap();
            assert_eq!(closed.at, at(&label, tabs[0], None));
            assert_eq!((closed.out, closed.rows), (None, Vec::new()));
        } else {
            apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, &label, tabs[0]).unwrap();
        }

        assert_eq!(w.ev.take_order(), Vec::<&str>::new());
        assert_eq!(
            &*w.host.closed.lock().unwrap(),
            std::slice::from_ref(&label)
        );
        assert_eq!(w.resyncs(), before + 1);
    }
}

#[test]
fn a_tab_write_by_target_with_another_window_is_refused_by_that_window() {
    let w = World::new();
    let main = w.main_active();
    let label = w.popup();
    w.forget();
    let before = w.resyncs();
    let window = Some(label.as_str());
    let target = Target::Tab(main);
    let refused = TargetError::Apply(LayoutError::ViewNotFound(main).to_string());

    assert_eq!(
        apply::switch_tab_at(&w.state, &w.subs, &w.ev, window, &target),
        Err(refused.clone())
    );
    assert_eq!(
        apply::close_tab_at(&w.state, &w.subs, &w.ev, &w.host, window, &target),
        Err(refused)
    );

    assert_eq!(w.tabs_of(MAIN_WINDOW_LABEL), [main]);
    assert_eq!(w.resyncs(), before);
    assert_eq!(w.ev.take_order(), Vec::<&str>::new());
}

#[test]
fn a_slot_popout_by_agent_moves_that_slot_and_a_miss_gives_the_prewarmed_window_back() {
    let w = World::new();
    let main = w.main_active();
    let left = w.empty_slot(main);
    let right = w.split(main, left, SplitDir::LeftRight);
    let agent = w.put_agent(main, right);

    let popped = apply::move_slot_to_window_at(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        &Target::SlotOf(agent),
        None,
    )
    .unwrap();
    let (found, moved) = (popped.at, popped.out);
    assert_eq!(found, at(MAIN_WINDOW_LABEL, main, Some(right)));
    assert_eq!(w.slots(main), [left]);
    assert_eq!(w.owner(moved.tab), Some(moved.window.clone()));
    assert_eq!(
        w.content(moved.tab, w.first_slot(moved.tab)),
        SlotContent::Agent {
            agent_id: agent.to_string()
        }
    );

    let spare = w.prewarm();
    let opened = w.host.opened.lock().unwrap().len();
    let err = apply::move_slot_to_window_at(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        &Target::SlotOf(Uuid::new_v4()),
        None,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        TargetError::Locate(LocateError::AgentNotShown { .. })
    ));
    assert_eq!(
        w.host.opened.lock().unwrap().len(),
        opened,
        "does not open a window"
    );
    assert!(!w.claim_outstanding());
    assert_eq!(
        w.host.spare.lock().unwrap().as_deref(),
        Some(spare.as_str())
    );
    assert_invariants(&w);
}

#[tokio::test]
async fn spawn_into_at_places_the_agent_in_the_slot_the_word_picks() {
    let w = World::new();
    let main = w.main_active();
    let left = w.empty_slot(main);
    let right = w.split(main, left, SplitDir::LeftRight);
    let agent = Uuid::new_v4();
    let spawner = Spawner::ok(&w.state, agent);

    let placed = apply::spawn_into_at(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        SpatialToken::TopRight,
        None,
        None,
        "C:/work".into(),
    )
    .await
    .unwrap();
    let (id, found) = (placed.out.id, placed.at);
    assert_eq!(id, agent.to_string());
    assert_eq!(found, at(MAIN_WINDOW_LABEL, main, Some(right)));
    assert_eq!(
        w.content(main, right),
        SlotContent::Agent {
            agent_id: agent.to_string()
        }
    );

    // Filters before the spawn — occupied area · a word that picks no area (the right of focus = right) · a nonexistent window.
    for (token, window) in [
        (SpatialToken::TopRight, MAIN_WINDOW_LABEL),
        (SpatialToken::Right, MAIN_WINDOW_LABEL),
        (SpatialToken::TopLeft, "no-such"),
    ] {
        let never = Spawner::ok(&w.state, Uuid::new_v4());
        let version = w.version();
        let err = apply::spawn_into_at(
            &w.state,
            &w.subs,
            &w.ev,
            &never,
            window,
            token,
            None,
            None,
            "C:/work".into(),
        )
        .await
        .unwrap_err();
        assert_eq!(never.calls(), 0, "{token:?} {window}: does not spawn");
        assert!(matches!(err, apply::SpawnAtError::Unplaced(_)), "{err}");
        assert!(err.to_string().contains("Not spawned"), "{err}");
        assert_eq!(w.version(), version);
    }

    // That area was filled during the spawn — it resolves again under the layout lock and rejects, leaving the live id.
    let raced = Spawner::ok(&w.state, Uuid::new_v4());
    let filler = Uuid::new_v4();
    *raced.during.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state
            .0
            .lock()
            .unwrap()
            .assign_agent(main, left, filler.to_string())
            .unwrap();
    }));
    let call = apply::spawn_into_at(
        &w.state,
        &w.subs,
        &w.ev,
        &raced,
        MAIN_WINDOW_LABEL,
        SpatialToken::TopLeft,
        None,
        None,
        "C:/work".into(),
    );
    assert_send(&call);
    let err = call.await.unwrap_err();
    assert_eq!(raced.calls(), 1, "the spawn happened");
    assert!(
        matches!(err, apply::SpawnAtError::Failed(_)) && err.to_string().contains("is alive"),
        "an occupied area — leaves the living id: {err}"
    );
    assert_eq!(
        w.content(main, left),
        SlotContent::Agent {
            agent_id: filler.to_string()
        },
        "does not overwrite the filled area"
    );
}

// A future the handler waits for across threads — a lock guard held across an await stops compilation here.
fn assert_send<T: Send>(_: &T) {}

// ── target version: layout rows ──

type RowShape = (
    String,
    u32,
    u32,
    bool,
    Uuid,
    SlotKind,
    Option<String>,
    bool,
    [f64; 4],
);

fn row_shape(r: &LayoutRow) -> RowShape {
    (
        r.window.clone(),
        r.window_number,
        r.tab_index,
        r.tab_active,
        r.slot,
        r.content,
        r.agent.clone(),
        r.focused,
        [r.x, r.y, r.w, r.h],
    )
}

#[test]
fn layout_rows_list_every_slot_in_window_tab_tree_order_with_normalized_boxes() {
    let w = World::new();
    let main = w.main_active();
    let l = w.empty_slot(main);
    let r = w.split(main, l, SplitDir::LeftRight); // focus = r
    let second = w.new_tab(MAIN_WINDOW_LABEL); // empty tab · visible tab
    let s = w.empty_slot(second);
    let (label, ptabs) = w.popup_with(1);
    let top = w.empty_slot(ptabs[0]);
    let bottom = w.split(ptabs[0], top, SplitDir::TopBottom); // focus = bottom
    let agent = w.put_agent(main, l);
    w.put(ptabs[0], bottom, agent); // the same agent in two windows
    w.name(agent, "alpha");
    let main_label = MAIN_WINDOW_LABEL.to_string();
    let alpha = Some("alpha".to_string());

    let rows = apply::layout_rows(&w.state, &RowFilter::default()).unwrap();

    let want: Vec<RowShape> = vec![
        (
            main_label.clone(),
            1,
            0,
            false,
            l,
            SlotKind::Agent,
            alpha.clone(),
            false,
            [0.0, 0.0, 0.5, 1.0],
        ),
        (
            main_label.clone(),
            1,
            0,
            false,
            r,
            SlotKind::Empty,
            None,
            true,
            [0.5, 0.0, 0.5, 1.0],
        ),
        (
            main_label.clone(),
            1,
            1,
            true,
            s,
            SlotKind::Empty,
            None,
            true,
            [0.0, 0.0, 1.0, 1.0],
        ),
        (
            label.clone(),
            2,
            0,
            true,
            top,
            SlotKind::Empty,
            None,
            false,
            [0.0, 0.0, 1.0, 0.5],
        ),
        (
            label.clone(),
            2,
            0,
            true,
            bottom,
            SlotKind::Agent,
            alpha.clone(),
            true,
            [0.0, 0.5, 1.0, 0.5],
        ),
    ];
    assert_eq!(
        rows.iter().map(row_shape).collect::<Vec<_>>(),
        want,
        "window number → tab row → tree preorder · left-right and top-bottom are told apart by coordinates"
    );
    for row in &rows {
        let listed = apply::list_tabs(&w.state, &row.window).unwrap();
        let meta = &listed.tabs[row.tab_index as usize];
        assert_eq!(row.tab, meta.id);
        assert_eq!(
            row.tab_name, meta.name,
            "tab name = the visible name of the tab row"
        );
        assert_eq!(row.window_id, listed.window_id);
    }
    assert_eq!(rows[0].agent_id, Some(agent.to_string()));
    assert_eq!(rows[1].agent_id, None);

    let only_popout = apply::layout_rows(
        &w.state,
        &RowFilter {
            window: Some(label.clone()),
            agent: None,
        },
    )
    .unwrap();
    assert_eq!(
        only_popout.iter().map(|r| r.slot).collect::<Vec<_>>(),
        [top, bottom]
    );
    let of_agent = apply::layout_rows(
        &w.state,
        &RowFilter {
            window: None,
            agent: Some(agent),
        },
    )
    .unwrap();
    assert_eq!(
        of_agent.iter().map(|r| r.slot).collect::<Vec<_>>(),
        [l, bottom]
    );

    let picked = rows_of_views(
        &w.state.0.lock().unwrap(),
        &[ptabs[0], main, Uuid::new_v4()],
    );
    assert_eq!(
        picked.iter().map(|r| r.slot).collect::<Vec<_>>(),
        [l, r, top, bottom],
        "only the given tabs · order is the model's order"
    );
}

#[test]
fn a_dock_outcomes_views_give_the_changed_tabs_rows() {
    let w = World::new();
    let target_tab = w.main_active();
    let beside = w.empty_slot(target_tab);
    let (label, tabs) = w.popup_with(2);
    let moved_slot = w.empty_slot(tabs[1]);
    let left_behind = w.empty_slot(tabs[0]);

    let out = w
        .dock_t(
            Target::Tab(tabs[1]),
            TargetDest::Seam {
                beside: Target::Slot {
                    view: None,
                    slot: beside,
                },
                whole: false,
                side: DockSide::Bottom,
                share: Some(DOCK_NEW_SHARE),
            },
            FocusPolicy::Keep,
        )
        .unwrap();

    assert_eq!(
        out.views,
        [target_tab, tabs[0]],
        "target tab + the tab newly visible in the source window"
    );
    let rows = rows_of_views(&w.state.0.lock().unwrap(), &out.views);
    assert_eq!(
        rows.iter()
            .map(|r| (r.window.as_str(), r.slot))
            .collect::<Vec<_>>(),
        [
            (MAIN_WINDOW_LABEL, beside),
            (MAIN_WINDOW_LABEL, moved_slot),
            (label.as_str(), left_behind)
        ]
    );
    assert!(rows[1].y > rows[0].y, "attached below");
    assert_eq!(
        out.rows, rows,
        "the outcome's rows = those tabs' rows (when there is no interleaved write)"
    );
}

/// The outcome rows (`DockOutcome::rows`) carry only the target version — the new-window · reuse branches are also that tab's rows, and the id version (mouse) leaves them empty.
#[test]
fn a_target_dock_carries_the_rows_of_its_views_and_the_id_dock_does_not() {
    let w = World::new();
    let main = w.main_active();
    let (label, tabs) = w.popup_with(2);

    let out = w
        .dock_t(
            Target::Tab(tabs[1]),
            TargetDest::NewWindow { at: NO_PLACE },
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(!out.reused);
    assert_eq!(
        out.rows
            .iter()
            .map(|r| (r.window.clone(), r.tab))
            .collect::<Vec<_>>(),
        [(label, tabs[0]), (out.window.clone(), tabs[1])],
        "new-window branch — the moved tab + the row of the tab newly visible in the source window (window number order)"
    );

    let (lone_label, lone) = w.lone_popout();
    let out = w
        .dock_t(
            Target::Tab(lone),
            TargetDest::NewWindow { at: NO_PLACE },
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(out.reused);
    assert_eq!(
        out.rows
            .iter()
            .map(|r| (r.window.clone(), r.tab))
            .collect::<Vec<_>>(),
        [(lone_label, lone)],
        "reuse branch — that tab's row"
    );

    let out = w
        .dock(
            tabs[0],
            DockDest::TabBar {
                window: MAIN_WINDOW_LABEL.to_string(),
                index: None,
                after: Some(main),
            },
            FocusPolicy::Keep,
        )
        .unwrap();
    assert!(out.changed);
    assert!(out.rows.is_empty(), "the id edition carries no rows");
}

#[tokio::test]
async fn spawn_into_at_does_not_place_elsewhere_when_the_word_picks_another_slot_after_the_spawn() {
    // [a | b | c] · focus = b → `left` = a. If focus goes to c during the spawn, `left` = b (also an empty area) but it is not placed there.
    let w = World::new();
    let main = w.main_active();
    let a = w.empty_slot(main);
    let b = w.split(main, a, SplitDir::LeftRight);
    let c = w.split(main, b, SplitDir::LeftRight);
    apply::focus_slot(&w.state, &w.ev, main, b).unwrap();
    let spawner = Spawner::ok(&w.state, Uuid::new_v4());
    *spawner.during.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        state.0.lock().unwrap().set_focused_slot(main, c).unwrap();
    }));

    let err = apply::spawn_into_at(
        &w.state,
        &w.subs,
        &w.ev,
        &spawner,
        MAIN_WINDOW_LABEL,
        SpatialToken::Left,
        None,
        None,
        "C:/work".into(),
    )
    .await
    .unwrap_err();

    assert_eq!(spawner.calls(), 1, "the spawn happened");
    assert!(
        matches!(err, apply::SpawnAtError::Failed(_)) && err.to_string().contains("is alive"),
        "{err}"
    );
    for slot in [a, b, c] {
        assert_eq!(w.content(main, slot), SlotContent::Empty, "{slot}");
    }
}

#[test]
fn a_reused_detach_whose_tab_left_and_whose_window_closed_answers_moved_by_target_and_ok_by_id() {
    // While moving the window, that tab moves to main and the popout that was alone becomes empty and closes — the tab is resolved as is but there is no reused window.
    for by_target in [true, false] {
        let w = World::new();
        let (label, lone) = w.lone_popout();
        *w.host.during_move.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
            let mut mgr = state.0.lock().unwrap();
            let docked = mgr
                .dock(
                    lone,
                    DockTo::TabBar {
                        window: MAIN_WINDOW_LABEL.into(),
                        index: None,
                        after: None,
                    },
                    FocusPolicy::Keep,
                    DockMove::default(),
                )
                .unwrap();
            assert!(
                docked.emptied.is_some(),
                "a lone pop-out becomes empty and leaves the model"
            );
        }));
        w.forget();

        if by_target {
            assert_eq!(
                w.dock_t(
                    Target::Tab(lone),
                    TargetDest::NewWindow { at: NO_PLACE },
                    FocusPolicy::Keep
                ),
                Err(TargetDockError::Moved),
                "target edition — does not name a nonexistent window in the outcome"
            );
        } else {
            let out = w
                .dock(
                    lone,
                    DockDest::NewWindow { at: NO_PLACE },
                    FocusPolicy::Keep,
                )
                .unwrap();
            assert!(
                out.reused,
                "the id edition stays as is — success + no identity"
            );
            assert_eq!(out.window, label);
            assert_eq!(out.identity, None);
        }
        assert!(!w.window_exists(&label));
        assert_eq!(w.owner(lone).as_deref(), Some(MAIN_WINDOW_LABEL));
        assert!(
            w.host.placed.lock().unwrap().is_empty(),
            "a closed window is not recorded"
        );
        assert_invariants(&w);
    }
}

// ── No UI (ADR-0447) — the port refuses and the model stays as it was ─────────────────────────

impl World {
    fn without_ui(&self) {
        self.host.no_ui.store(true, Ordering::Relaxed);
    }
}

#[test]
fn with_no_ui_create_window_is_refused_and_changes_nothing() {
    let w = World::new();
    let spare = w.prewarm();
    let (version, resyncs) = (w.version(), w.resyncs());
    w.forget();
    w.without_ui();

    let err = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).unwrap_err();

    assert_eq!(err, NO_UI);
    assert_eq!(w.journal.take(), ["refused:claim_spare", "refused:open"]);
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(apply::list_windows(&w.state).unwrap(), [MAIN_WINDOW_LABEL]);
    assert_eq!(
        w.host.spare.lock().unwrap().as_deref(),
        Some(spare.as_str()),
        "the pool was not asked"
    );
}

// `move_slot` asks once at its start: no label, no claim, no phase A (its resync and temporary View), no open or existence check.
#[test]
fn with_no_ui_a_slot_move_is_refused_before_phase_a_into_a_new_or_an_existing_window() {
    for existing in [false, true] {
        let w = World::new();
        let target = existing.then(|| w.popup());
        let (view, slot, content) = w.view_with_filled_slot();
        let spare = w.prewarm();
        let (version, views, resyncs) = (w.version(), w.view_count(), w.resyncs());
        w.forget();
        w.without_ui();

        let err = apply::move_slot_to_window(
            &w.state,
            &w.subs,
            &w.ev,
            &w.host,
            &w.labels,
            view,
            slot,
            target.clone(),
        )
        .unwrap_err();

        assert_eq!(
            err, NO_UI,
            "not \"target window not found\" — existing={existing}"
        );
        assert_eq!(
            w.journal.take(),
            ["refused:require_ui"],
            "existing={existing}"
        );
        assert_eq!(
            w.resyncs(),
            resyncs,
            "phase A did not run — existing={existing}"
        );
        assert_eq!(
            w.view_count(),
            views,
            "no temporary View — existing={existing}"
        );
        assert_eq!(w.version(), version, "existing={existing}");
        assert_eq!(
            tree::find_slot(&w.snapshot(view).layout, slot),
            Some(&content),
            "existing={existing}"
        );
        assert_eq!(
            w.host.spare.lock().unwrap().as_deref(),
            Some(spare.as_str()),
            "existing={existing}"
        );
    }
}

#[test]
fn with_no_ui_a_docking_new_window_is_refused_and_changes_nothing() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let (version, resyncs) = (w.version(), w.resyncs());
    w.forget();
    w.without_ui();

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert!(
        matches!(&out, Err(DockError::WindowOpen(e)) if e == NO_UI),
        "{out:?}"
    );
    assert_eq!(w.journal.take(), ["refused:claim_spare", "refused:open_at"]);
    assert_eq!(w.version(), version);
    assert_eq!(w.resyncs(), resyncs);
    assert_eq!(w.owner(source).as_deref(), Some(MAIN_WINDOW_LABEL));
    assert_invariants(&w);
}

#[test]
fn with_no_ui_a_reuse_dock_is_refused_before_the_window_moves() {
    let w = World::new();
    let (label, view) = w.lone_popout();
    let version = w.version();
    w.forget();
    w.without_ui();

    let out = w.dock(view, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert!(
        matches!(&out, Err(DockError::WindowOpen(e)) if e.contains(NO_UI)),
        "{out:?}"
    );
    assert_eq!(w.journal.take(), ["refused:move_window"]);
    assert!(w.host.steps().is_empty(), "no setter ran");
    assert!(w.host.placed.lock().unwrap().is_empty());
    assert_eq!(w.version(), version);
    assert_eq!(w.owner(view).as_deref(), Some(label.as_str()));
    assert_invariants(&w);
}

// ── A host that opens no window (ADR-0558) — settings becomes a tab of main, the rest is refused before the model changes ──

impl World {
    fn with_one_window(&self) {
        self.host.one_window.store(true, Ordering::Relaxed);
    }
}

#[test]
fn with_one_window_open_settings_makes_a_tab_in_main_and_the_next_call_shows_it_again() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    let first = w.main_active();
    w.with_one_window();
    w.forget();

    let opened = w.open_settings(&raises, None).unwrap();

    assert_eq!(opened.window.window, MAIN_WINDOW_LABEL);
    assert!(!opened.reused);
    assert_ne!(opened.view, first, "a tab of its own");
    assert_eq!(w.main_active(), opened.view, "the visible one");
    assert_eq!(w.slots(opened.view), vec![opened.slot]);
    assert_eq!(
        tree::find_slot(&w.snapshot(opened.view).layout, opened.slot),
        Some(&settings("pc_connection"))
    );
    assert_eq!(
        opened
            .rows
            .iter()
            .map(|row| row.content)
            .collect::<Vec<_>>(),
        vec![SlotKind::Settings]
    );
    assert_eq!(
        w.journal.take(),
        vec!["layout".to_string(), format!("tabs:{MAIN_WINDOW_LABEL}")],
        "no window is asked for"
    );
    assert_eq!(apply::list_windows(&w.state).unwrap(), [MAIN_WINDOW_LABEL]);

    apply::switch_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, first).unwrap();
    let again = w.open_settings(&raises, None).unwrap();

    assert!(again.reused);
    assert_eq!((again.view, again.slot), (opened.view, opened.slot));
    assert_eq!(w.main_active(), opened.view);
    assert_eq!(
        apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
            .unwrap()
            .tabs
            .len(),
        2,
        "no second settings tab"
    );
    assert_invariants(&w);
}

#[test]
fn with_one_window_an_unknown_settings_tab_or_no_ui_still_changes_nothing() {
    let w = World::new();
    let raises = Raises::new(&w.state);
    w.with_one_window();
    let version = w.version();

    let unknown = w.open_settings(&raises, Some("shortcuts")).unwrap_err();
    assert!(
        matches!(unknown, apply::OpenSettingsError::UnknownTab(_)),
        "{unknown:?}"
    );
    w.without_ui();
    assert_eq!(
        w.open_settings(&raises, None).unwrap_err(),
        apply::OpenSettingsError::NotApplied(NO_UI.to_string())
    );
    assert_eq!(w.version(), version);
}

#[test]
fn with_one_window_create_window_is_refused_before_a_window_is_asked_for() {
    let w = World::new();
    w.with_one_window();
    let (version, resyncs) = (w.version(), w.resyncs());
    w.forget();

    let err = apply::create_window(&w.state, &w.subs, &w.ev, &w.host, &w.labels).unwrap_err();

    assert_eq!(err, ONE_WINDOW);
    assert!(w.journal.take().is_empty(), "no claim, no open");
    assert_eq!((w.version(), w.resyncs()), (version, resyncs));
    assert_eq!(apply::list_windows(&w.state).unwrap(), [MAIN_WINDOW_LABEL]);
}

// Phase A writes the temporary View into the model; a refusal after it would show in the resync count.
#[test]
fn with_one_window_a_slot_move_without_a_target_is_refused_before_phase_a() {
    let w = World::new();
    let (view, slot, content) = w.view_with_filled_slot();
    w.with_one_window();
    let (version, views, resyncs) = (w.version(), w.view_count(), w.resyncs());
    w.forget();

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap_err();

    assert_eq!(err, ONE_WINDOW);
    assert!(w.journal.take().is_empty(), "no claim, no open");
    assert_eq!(w.resyncs(), resyncs, "phase A did not run");
    assert_eq!((w.version(), w.view_count()), (version, views));
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&content)
    );

    let moved = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(MAIN_WINDOW_LABEL.to_string()),
    )
    .expect("into the window there is");
    assert_eq!(moved.window, MAIN_WINDOW_LABEL);
    assert_invariants(&w);
}

#[test]
fn with_one_window_a_docking_new_window_is_refused_and_docking_in_main_is_not() {
    let w = World::new();
    let source = apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    w.with_one_window();
    let (version, resyncs) = (w.version(), w.resyncs());
    w.forget();

    let out = w.dock(source, DockDest::NewWindow { at: AT }, FocusPolicy::Reveal);

    assert!(
        matches!(&out, Err(DockError::WindowOpen(e)) if e == ONE_WINDOW),
        "{out:?}"
    );
    assert!(w.journal.take().is_empty(), "no claim, no open");
    assert_eq!((w.version(), w.resyncs()), (version, resyncs));

    let in_main = w
        .dock(
            source,
            DockDest::TabBar {
                window: MAIN_WINDOW_LABEL.to_string(),
                index: Some(0),
                after: None,
            },
            FocusPolicy::Reveal,
        )
        .expect("a place in main");
    assert!(in_main.changed);
    assert_invariants(&w);
}

// ── Library{n} uniqueness on the move path (ADR-0428) ──────────────────────────

impl World {
    /// Main's visible tab split in two; the first area shows Library 1. Returns (tab, library area, other area).
    fn library_and_spare(&self) -> (Uuid, Uuid, Uuid) {
        let view = self.main_active();
        let slot = self.empty_slot(view);
        let other = apply::split_slot(
            &self.state,
            &self.subs,
            &self.ev,
            view,
            slot,
            SplitDir::LeftRight,
        )
        .unwrap();
        apply::set_slot_content(
            &self.state,
            &self.subs,
            &self.ev,
            view,
            slot,
            SlotContent::Library { number: 1 },
        )
        .unwrap();
        (view, slot, other)
    }

    /// The live areas showing Library 1 (in a window — the pop-out's temporary view is none).
    fn library_one_holders(&self) -> Vec<Uuid> {
        let mgr = self.state.0.lock().unwrap();
        let wanted = engram_dashboard_lib::layout::find_focus::Wanted {
            library: Some(1),
            ..engram_dashboard_lib::layout::find_focus::Wanted::kind(
                engram_dashboard_lib::layout::find_focus::FocusKind::Library,
            )
        };
        mgr.candidates(&wanted, None)
            .into_iter()
            .map(|c| c.slot)
            .collect()
    }
}

#[test]
fn a_second_library_slot_for_one_number_is_refused_at_the_public_write() {
    let w = World::new();
    let (view, slot, other) = w.library_and_spare();
    let err = apply::set_slot_content(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        other,
        SlotContent::Library { number: 1 },
    )
    .unwrap_err();
    assert!(err.contains("Library 1 is already open"), "{err}");
    apply::set_slot_content(
        &w.state,
        &w.subs,
        &w.ev,
        view,
        slot,
        SlotContent::Library { number: 1 },
    )
    .expect("writing the number again into its own area is no conflict");
    assert_eq!(w.library_one_holders(), vec![slot]);
}

#[test]
fn a_library_pop_out_and_dock_back_keeps_one_holder_throughout() {
    let w = World::new();
    let (view, slot, _) = w.library_and_spare();
    // Phase B (the window is being made, the copy in a view in no window): the source is still the one holder.
    let during: Arc<Mutex<Option<Vec<Uuid>>>> = Arc::default();
    let seen = Arc::clone(&during);
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mgr = state.0.lock().unwrap();
        let wanted = engram_dashboard_lib::layout::find_focus::Wanted {
            library: Some(1),
            ..engram_dashboard_lib::layout::find_focus::Wanted::kind(
                engram_dashboard_lib::layout::find_focus::FocusKind::Library,
            )
        };
        *seen.lock().unwrap() = Some(
            mgr.candidates(&wanted, None)
                .into_iter()
                .map(|c| c.slot)
                .collect(),
        );
    }));
    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();
    assert_eq!(
        during.lock().unwrap().clone(),
        Some(vec![slot]),
        "during: the source alone"
    );
    let holders = w.library_one_holders();
    assert_eq!(holders.len(), 1, "out: one holder");
    assert_eq!(
        w.state.0.lock().unwrap().slot_window(holders[0]).as_deref(),
        Some(moved.window.as_str())
    );
    assert!(!w.slots(view).contains(&slot), "the source area closed");
    w.state
        .0
        .lock()
        .unwrap()
        .dock(
            moved.tab,
            DockTo::TabBar {
                window: MAIN_WINDOW_LABEL.to_string(),
                index: None,
                after: None,
            },
            FocusPolicy::Keep,
            DockMove::default(),
        )
        .unwrap();
    let back = w.library_one_holders();
    assert_eq!(back, holders, "back: the same one holder, now in main");
    assert_eq!(
        w.state.0.lock().unwrap().slot_window(back[0]).as_deref(),
        Some(MAIN_WINDOW_LABEL)
    );
}

#[test]
fn a_library_number_opened_elsewhere_while_the_window_is_made_rolls_the_pop_out_back() {
    let w = World::new();
    let (view, slot, other) = w.library_and_spare();
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_slot_content(view, slot, SlotContent::Empty)
            .unwrap();
        mgr.set_slot_content(view, other, SlotContent::Library { number: 1 })
            .expect("the number is free once the source let it go");
    }));
    let views_before = w.view_count();

    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap_err();

    assert!(err.contains("Library 1 changed"), "{err}");
    assert_eq!(
        w.library_one_holders(),
        vec![other],
        "one holder — the area that took it"
    );
    assert_eq!(w.view_count(), views_before, "the temporary view went back");
    let opened = w.host.opened.lock().unwrap().clone();
    assert_eq!(
        &*w.host.closed.lock().unwrap(),
        &opened,
        "the window opened for the move was withdrawn"
    );
    assert!(w.host.placed.lock().unwrap().is_empty());
}

#[test]
fn a_failed_window_open_keeps_the_library_in_its_source_area() {
    let w = World::failing_host();
    let (view, slot, _) = w.library_and_spare();
    let views_before = w.view_count();
    let err = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap_err();
    assert!(err.contains("window creation failed"), "{err}");
    assert_eq!(w.library_one_holders(), vec![slot]);
    assert_eq!(
        tree::find_slot(&w.snapshot(view).layout, slot),
        Some(&SlotContent::Library { number: 1 })
    );
    assert_eq!(w.view_count(), views_before);
}

// A library pop-out docked back by a seam into main's tab: one holder, the same slot, and the same content generation — a focus
// report sent with it still counts.
#[test]
fn a_library_popped_out_and_seam_docked_back_keeps_one_holder_and_its_generation() {
    let w = World::new();
    let (view, slot, _) = w.library_and_spare();
    let moved = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, slot, None,
    )
    .unwrap();
    let holder = w.library_one_holders()[0];
    let generation = w.state.0.lock().unwrap().content_generation(holder);
    w.dock(
        moved.tab,
        DockDest::Seam {
            target: view,
            anchor: DockAnchor::Outer,
            side: DockSide::Left,
            share: DOCK_NEW_SHARE,
        },
        FocusPolicy::Reveal,
    )
    .unwrap();
    assert_eq!(w.library_one_holders(), vec![holder]);
    let mut mgr = w.state.0.lock().unwrap();
    assert_eq!(mgr.slot_window(holder).as_deref(), Some(MAIN_WINDOW_LABEL));
    assert!(
        !mgr.list_windows().contains(&moved.window),
        "the emptied pop-out left"
    );
    assert_eq!(mgr.content_generation(holder), generation);
    assert_eq!(
        mgr.report_focus(holder, generation, 10, MAIN_WINDOW_LABEL),
        Ok(())
    );
}

// Into an existing window: the number opened elsewhere during phase B rolls the move back — the copy goes, the target window stays.
#[test]
fn a_library_number_opened_elsewhere_during_a_move_into_an_existing_window_rolls_back_and_keeps_the_window(
) {
    let w = World::new();
    let (view, slot, other) = w.library_and_spare();
    let popup = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, view, other, None,
    )
    .unwrap();
    let popup_slot = w.slots(popup.tab)[0];
    let target = popup.window.clone();
    let popup_tab = popup.tab;
    *w.host.during_is_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_slot_content(view, slot, SlotContent::Empty)
            .unwrap();
        mgr.set_slot_content(popup_tab, popup_slot, SlotContent::Library { number: 1 })
            .expect("the number is free once the source let it go");
    }));
    let views_before = w.view_count();
    let closed_before = w.host.closed.lock().unwrap().clone();

    let err = apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        view,
        slot,
        Some(target.clone()),
    )
    .unwrap_err();

    assert!(err.contains("Library 1 changed"), "{err}");
    assert_eq!(w.library_one_holders(), vec![popup_slot]);
    assert_eq!(w.view_count(), views_before, "the temporary view went back");
    assert_eq!(
        *w.host.closed.lock().unwrap(),
        closed_before,
        "no window withdrawn"
    );
    assert!(w.state.0.lock().unwrap().list_windows().contains(&target));
    assert_eq!(
        w.slots(popup_tab),
        vec![popup_slot],
        "the target tab is untouched"
    );
}

// ── plain terminals (ADR-0603) ────────────────────────────────────────────────
// "Closed or not": what each write tells the daemon. The comparison, the notes, their sending (`follow_terminals`) and the list are the real ones;
// only the daemon is a fake. The clock is tokio's paused one: `World::told` runs the loop until it has nothing left to do at that moment.

/// The daemon as the shell reaches it, recording what it is asked. It keeps what the real one keeps of a terminal (agent crate `terminal/manager.rs`):
/// whether the app shows it, and which ones a phone shows; the last one to close it ends it, and an id it does not have is refused.
struct Daemon {
    probe: Probe,
    terminals: Terminals,
    linked: AtomicBool,
    /// The marker of the connection, raised by [`Self::reconnects`].
    link: AtomicU64,
    rev: AtomicUsize,
    /// Every open terminal → whether the app shows it.
    open: Mutex<BTreeMap<TerminalId, bool>>,
    on_a_phone: Mutex<BTreeSet<TerminalId>>,
    asked: Mutex<Vec<String>>,
    /// The next open or show ends so instead of being answered.
    fails: Mutex<Option<NotOpened>>,
    /// How many of the next closes are refused.
    refuses: AtomicUsize,
    /// Runs while the daemon is asked to open or show.
    during: Mutex<Option<DuringOpen>>,
    /// Runs while a close is on its way.
    during_close: Mutex<Option<DuringOpen>>,
    /// When each close came in, by the paused clock.
    closed_at: Mutex<Vec<tokio::time::Instant>>,
}

fn terminal_row(id: TerminalId, shell: ShellKind) -> TerminalInfo {
    TerminalInfo {
        id,
        shell,
        cwd: "C:/work".into(),
        cols: 80,
        rows: 24,
        opened_at: 0,
        state: TerminalState::Running { epoch: 1 },
    }
}

impl Daemon {
    fn new(state: &LayoutState) -> Self {
        Daemon {
            probe: Probe::new(state),
            terminals: Terminals::default(),
            linked: AtomicBool::new(true),
            link: AtomicU64::new(1),
            rev: AtomicUsize::new(0),
            open: Mutex::default(),
            on_a_phone: Mutex::default(),
            asked: Mutex::default(),
            fails: Mutex::default(),
            refuses: AtomicUsize::new(0),
            during: Mutex::default(),
            during_close: Mutex::default(),
            closed_at: Mutex::default(),
        }
    }

    fn next_rev(&self) -> u64 {
        self.rev.fetch_add(1, Ordering::Relaxed) as u64 + 1
    }

    /// The daemon's list is these now, and the shell has heard it.
    fn lists(&self, ids: &[TerminalId]) {
        {
            let mut open = self.open.lock().unwrap();
            open.retain(|id, _| ids.contains(id));
            for id in ids {
                open.entry(*id).or_insert(true);
            }
        }
        self.pushes_its_list();
    }

    fn pushes_its_list(&self) {
        let open = self.open.lock().unwrap().clone();
        let rows: Vec<_> = open
            .keys()
            .map(|id| terminal_row(*id, ShellKind::Cmd))
            .collect();
        self.terminals
            .listed(self.link.load(Ordering::Relaxed), self.next_rev(), &rows)
            .expect("the newest list");
    }

    /// Another connection is open, with its own count of revisions and its first list.
    fn reconnects(&self) {
        self.link.fetch_add(1, Ordering::Relaxed);
        self.rev.store(0, Ordering::Relaxed);
        self.linked.store(true, Ordering::Relaxed);
        self.pushes_its_list();
    }

    fn app_shows(&self, id: TerminalId) -> Option<bool> {
        self.open.lock().unwrap().get(&id).copied()
    }

    /// Ends the terminal unless somebody else shows it.
    fn takes_close(&self, id: TerminalId, by_the_app: bool) {
        if by_the_app {
            if let Some(shows) = self.open.lock().unwrap().get_mut(&id) {
                *shows = false;
            }
        } else {
            self.on_a_phone.lock().unwrap().remove(&id);
        }
        let shown =
            self.app_shows(id) == Some(true) || self.on_a_phone.lock().unwrap().contains(&id);
        if !shown && self.open.lock().unwrap().remove(&id).is_some() {
            self.pushes_its_list();
        }
    }

    fn take_asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    fn answer(
        &self,
        asked: String,
        row: TerminalInfo,
        opens: bool,
    ) -> Result<TerminalInfo, NotOpened> {
        self.probe.assert_outside("TerminalHost");
        self.asked.lock().unwrap().push(asked);
        if let Some(hook) = self.during.lock().unwrap().take() {
            hook(&self.probe.0);
        }
        if let Some(failure) = self.fails.lock().unwrap().take() {
            return Err(failure);
        }
        if !opens && self.app_shows(row.id).is_none() {
            return Err(NotOpened::Refused("terminal not found".into()));
        }
        self.open.lock().unwrap().insert(row.id, true);
        let link = self.link.load(Ordering::Relaxed);
        self.terminals.opened(row.id, link, self.next_rev());
        Ok(row)
    }
}

type TerminalAnswer<'a> =
    Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + 'a>>;

impl TerminalHost for Daemon {
    fn terminals(&self) -> &Terminals {
        &self.terminals
    }

    fn open(
        &self,
        id: TerminalId,
        shell: ShellKind,
        cwd: Option<String>,
        start: bool,
    ) -> TerminalAnswer<'_> {
        Box::pin(async move {
            let started = if start { " started" } else { "" };
            let asked = format!(
                "open {shell:?} {}{started}",
                cwd.as_deref().unwrap_or("home")
            );
            self.answer(asked, terminal_row(id, shell), true)
        })
    }

    fn show(&self, id: TerminalId) -> TerminalAnswer<'_> {
        Box::pin(async move { self.answer(show_of(id), terminal_row(id, ShellKind::Cmd), false) })
    }

    fn link(&self) -> Option<u64> {
        let linked = self.linked.load(Ordering::Relaxed);
        linked.then(|| self.link.load(Ordering::Relaxed))
    }

    fn close(
        &self,
        id: TerminalId,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            self.probe.assert_outside("TerminalHost::close");
            self.asked.lock().unwrap().push(format!("close {id}"));
            let now = tokio::time::Instant::now();
            self.closed_at.lock().unwrap().push(now);
            if let Some(hook) = self.during_close.lock().unwrap().take() {
                hook(&self.probe.0);
            }
            match self
                .refuses
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            {
                Ok(_) => Err("the lane is full".into()),
                Err(_) => {
                    self.takes_close(id, true);
                    Ok(())
                }
            }
        })
    }
}

fn close_of(id: TerminalId) -> String {
    format!("close {id}")
}

fn show_of(id: TerminalId) -> String {
    format!("show {id}")
}

impl World {
    /// Runs the loop for `during` of the paused clock; `opened` = the changes of the opened connection.
    async fn follow_for(
        &self,
        daemon: &Daemon,
        opened: tokio::sync::watch::Receiver<()>,
        during: Duration,
    ) {
        let following = apply::follow_terminals(&self.state, &self.subs, &self.ev, daemon, opened);
        let _ = tokio::time::timeout(during, following).await;
    }

    /// What the daemon is told until the loop rests.
    async fn told(&self, daemon: &Daemon) -> Vec<String> {
        let (_opened, changes) = tokio::sync::watch::channel(());
        self.follow_for(daemon, changes, Duration::from_millis(1))
            .await;
        daemon.take_asked()
    }

    /// Opens one through the service into the first empty slot of `view`, with the list that has it.
    async fn terminal_in(&self, daemon: &Daemon, view: Uuid) -> (TerminalId, Uuid) {
        let place = TerminalPlace::In {
            window: None,
            tab: Some(view),
            slot: None,
        };
        let opened = self
            .open_terminal(daemon, place, new_terminal())
            .await
            .unwrap();
        let id = opened.out.id;
        daemon.lists(&[id]);
        assert_eq!(self.told(daemon).await, ["open Cmd home"]);
        (id, opened.at.slot.unwrap())
    }

    async fn open_terminal(
        &self,
        daemon: &Daemon,
        place: TerminalPlace<'_>,
        ask: TerminalAsk,
    ) -> Result<apply::Wrote<TerminalInfo>, OpenTerminalError> {
        apply::open_terminal(&self.state, &self.subs, &self.ev, daemon, place, ask).await
    }

    fn noted(&self) -> Vec<TerminalId> {
        self.state.0.lock().unwrap().closed_terminals()
    }
}

fn new_terminal() -> TerminalAsk {
    TerminalAsk::New {
        shell: ShellKind::Cmd,
        cwd: None,
        start: false,
    }
}

fn terminal(id: TerminalId) -> SlotContent {
    SlotContent::Terminal {
        terminal_id: id,
        shell: ShellKind::Cmd,
    }
}

/// A terminal in a pop-out of two tabs, the write that takes it off the screen, and the one close that follows.
async fn closes_after(name: &str, write: impl FnOnce(&World, &str, Uuid, Uuid)) {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let (label, tabs) = w.popup_with(2);
    let (id, slot) = w.terminal_in(&daemon, tabs[0]).await;

    write(&w, &label, tabs[0], slot);

    assert_eq!(w.noted(), [id], "{name}: noted in the write's lock");
    assert_eq!(w.told(&daemon).await, [close_of(id)], "{name}");
    assert!(w.noted().is_empty(), "{name}: accepted");
    assert!(w.told(&daemon).await.is_empty(), "{name}: told once");
}

#[tokio::test(start_paused = true)]
async fn a_closed_slot_tab_or_window_closes_its_terminal() {
    closes_after("close_slot", |w, _, view, slot| {
        apply::close_slot(&w.state, &w.subs, &w.ev, view, slot).unwrap();
    })
    .await;
    closes_after("close_tab", |w, label, view, _| {
        apply::close_tab(&w.state, &w.subs, &w.ev, &w.host, label, view).unwrap();
    })
    .await;
    closes_after("close_window", |w, label, _, _| {
        apply::close_window(&w.state, &w.subs, &w.host, label).unwrap();
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_emptied_or_filled_slot_closes_its_terminal() {
    for content in [
        SlotContent::Empty,
        SlotContent::AgentList,
        SlotContent::Library { number: 1 },
    ] {
        let name = format!("{content:?}");
        closes_after(&name, |w, _, view, slot| {
            apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, content).unwrap();
        })
        .await;
    }
    closes_after("assign_agent", |w, _, view, slot| {
        let agent = Uuid::new_v4().to_string();
        apply::assign_agent(&w.state, &w.subs, &w.ev, view, slot, agent).unwrap();
    })
    .await;
}

/// Alt+F4 and the taskbar: the pop-out leaves the model in its close request, and its `Destroyed` finds nothing more.
#[tokio::test(start_paused = true)]
async fn a_window_the_system_closes_closes_its_terminal() {
    closes_after("the system's close", |w, label, _, _| {
        let mut mgr = w.state.0.lock().unwrap();
        for cause in [DropCause::CloseRequested, DropCause::Destroyed] {
            cleanup_window_core(&mut mgr, &w.subs.router, label, cause);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_moved_popped_out_docked_or_torn_off_terminal_is_not_closed() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let (label, tabs) = w.popup_with(2);
    let (id, slot) = w.terminal_in(&daemon, tabs[0]).await;
    let main = w.main_active();

    // Popped out into a window of its own. While that window is being made the slot stands in a view of no window; a write in between, that also
    //   takes the source away, must not read as the terminal's end.
    let source = tabs[0];
    *w.host.during_open.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_slot_content(source, slot, SlotContent::Empty)
            .unwrap();
        mgr.note_closed_terminals();
        assert!(mgr.closed_terminals().is_empty());
    }));
    let popped = apply::move_slot_to_window(
        &w.state, &w.subs, &w.ev, &w.host, &w.labels, tabs[0], slot, None,
    )
    .unwrap();
    assert!(w.told(&daemon).await.is_empty(), "slot popped out");

    // Its tab docked beside main's, onto a tab bar, and torn off again.
    for to in [
        DockDest::TabBar {
            window: label.clone(),
            index: Some(0),
            after: None,
        },
        DockDest::NewWindow { at: AT },
        DockDest::Seam {
            target: main,
            anchor: DockAnchor::Outer,
            side: DockSide::Left,
            share: DOCK_NEW_SHARE,
        },
    ] {
        w.dock(popped.tab, to.clone(), FocusPolicy::Reveal).unwrap();
        assert!(w.told(&daemon).await.is_empty(), "{to:?}");
    }

    // One slot out of the tab that holds more, into an existing window.
    let slot = w
        .slots(main)
        .into_iter()
        .find(|slot| w.content(main, *slot) == terminal(id))
        .expect("docked into main's tab");
    apply::move_slot_to_window(
        &w.state,
        &w.subs,
        &w.ev,
        &w.host,
        &w.labels,
        main,
        slot,
        Some(label),
    )
    .unwrap();
    assert!(w.told(&daemon).await.is_empty(), "slot moved");
    assert!(w.noted().is_empty());
}

/// One terminal in two slots ends with the second.
#[tokio::test(start_paused = true)]
async fn a_terminal_two_slots_show_is_closed_with_the_last_one() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, first) = w.terminal_in(&daemon, view).await;
    let second =
        apply::split_slot(&w.state, &w.subs, &w.ev, view, first, SplitDir::LeftRight).unwrap();
    let place = TerminalPlace::In {
        window: None,
        tab: Some(view),
        slot: Some(second),
    };
    w.open_terminal(&daemon, place, TerminalAsk::Listed(id))
        .await
        .unwrap();
    assert_eq!(w.told(&daemon).await, [show_of(id)]);

    apply::close_slot(&w.state, &w.subs, &w.ev, view, first).unwrap();
    assert!(w.told(&daemon).await.is_empty());
    apply::close_slot(&w.state, &w.subs, &w.ev, view, second).unwrap_or_else(|_| {
        // The tab's only slot stays; emptied it shows nothing either.
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, second, SlotContent::Empty)
            .unwrap();
    });
    assert_eq!(w.told(&daemon).await, [close_of(id)]);
}

#[tokio::test(start_paused = true)]
async fn a_close_without_a_connection_goes_out_with_the_next_one() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    daemon.linked.store(false, Ordering::Relaxed);
    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();

    let (opened, changes) = tokio::sync::watch::channel(());
    let hour = Duration::from_secs(3600);
    let connects = async {
        tokio::time::sleep(hour).await;
        assert!(daemon.take_asked().is_empty(), "not sent into the void");
        assert_eq!(w.noted(), [id]);
        daemon.reconnects();
        opened.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(daemon.take_asked(), [close_of(id)]);
    };
    tokio::join!(
        w.follow_for(&daemon, changes, hour + Duration::from_secs(1)),
        connects
    );
    assert!(w.noted().is_empty());
}

/// Closed while the link is down and picked again before it is back: the note goes with the write that shows it.
#[tokio::test(start_paused = true)]
async fn a_terminal_closed_and_shown_again_before_the_reconnect_is_not_closed() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    daemon.linked.store(false, Ordering::Relaxed);
    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(w.noted(), [id]);

    // Back, but the pick is quicker than the note: none goes out while it is under way.
    daemon.reconnects();
    let place = TerminalPlace::In {
        window: None,
        tab: Some(view),
        slot: Some(slot),
    };
    let picked = daemon.terminals.opening(id).unwrap();
    assert!(w.told(&daemon).await.is_empty(), "a pick is under way");
    w.open_terminal(&daemon, place, TerminalAsk::Listed(id))
        .await
        .unwrap();
    drop(picked);

    assert!(w.noted().is_empty());
    assert_eq!(w.told(&daemon).await, [show_of(id)]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_close_is_sent_again_until_it_is_accepted() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    daemon.refuses.store(2, Ordering::Relaxed);
    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();

    let (_opened, changes) = tokio::sync::watch::channel(());
    w.follow_for(&daemon, changes, 10 * TELL_AGAIN_AFTER).await;

    assert_eq!(daemon.take_asked(), vec![close_of(id); 3]);
    let at = daemon.closed_at.lock().unwrap().clone();
    assert_eq!(
        (at[1] - at[0], at[2] - at[1]),
        (TELL_AGAIN_AFTER, TELL_AGAIN_AFTER)
    );
    assert!(w.noted().is_empty());
}

/// Shown again and closed again while the first close is on its way: the answer to the first does not take the second note.
#[tokio::test(start_paused = true)]
async fn an_accepted_close_leaves_a_later_note_of_the_same_terminal() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    let set = |content| {
        let mut mgr = w.state.0.lock().unwrap();
        mgr.set_slot_content(view, slot, content).unwrap();
        mgr.note_closed_terminals();
    };
    set(SlotContent::Empty);
    let first = w.state.0.lock().unwrap().close_note(id).expect("noted");
    set(terminal(id));
    assert_eq!(w.state.0.lock().unwrap().close_note(id), None);
    set(SlotContent::Empty);

    w.state.0.lock().unwrap().close_accepted(first);

    assert_eq!(w.told(&daemon).await, [close_of(id)]);
}

/// The two ways of opening differ in what an answer that never comes means.
#[tokio::test(start_paused = true)]
async fn an_open_without_an_answer_is_closed_again_and_a_pick_without_one_is_not() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let place = TerminalPlace::In {
        window: None,
        tab: Some(view),
        slot: Some(slot),
    };
    let lost = || Some(NotOpened::NoAnswer("the link was lost".into()));
    w.forget();

    *daemon.fails.lock().unwrap() = lost();
    let error = w
        .open_terminal(&daemon, place, new_terminal())
        .await
        .unwrap_err();
    assert!(matches!(error, OpenTerminalError::NotPlaced(_)), "{error}");
    let [id] = w.noted()[..] else {
        panic!("the id the shell made is noted: {:?}", w.noted());
    };
    assert_eq!(
        w.told(&daemon).await,
        ["open Cmd home".to_string(), close_of(id)]
    );

    let listed = Uuid::new_v4();
    daemon.lists(&[listed]);
    *daemon.fails.lock().unwrap() = lost();
    let error = w
        .open_terminal(&daemon, place, TerminalAsk::Listed(listed))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("runs on"), "{error}");
    assert_eq!(w.told(&daemon).await, [show_of(listed)]);

    assert_eq!(w.content(view, slot), SlotContent::Empty);
    assert_eq!(w.layout_events() + w.tab_events(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_refused_open_changes_nothing_and_an_occupied_or_missing_place_is_not_asked_for() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    w.forget();
    let before = w.snapshot(view);
    let main = TerminalPlace::In {
        window: None,
        tab: Some(view),
        slot: Some(slot),
    };

    *daemon.fails.lock().unwrap() = Some(NotOpened::Refused("64 terminals are open".into()));
    let refused = w
        .open_terminal(&daemon, main, new_terminal())
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "64 terminals are open. Nothing was opened."
    );
    assert_eq!(w.told(&daemon).await, ["open Cmd home"], "and no close");

    // Refused: it is not opened anew, and only the newest list says that it is gone.
    let picked = Uuid::new_v4();
    let pick = || w.open_terminal(&daemon, main, TerminalAsk::Listed(picked));
    daemon.lists(&[picked]);
    *daemon.fails.lock().unwrap() = Some(NotOpened::Refused("the lane is full".into()));
    assert_eq!(
        pick().await.unwrap_err().to_string(),
        format!("terminal {picked} could not be shown (the lane is full). Nothing was opened.")
    );
    daemon.open.lock().unwrap().clear();
    daemon.pushes_its_list();
    let refused = pick().await.unwrap_err();
    assert!(
        matches!(&refused, OpenTerminalError::Refused(text) if text.contains("not open any more (terminal not found")),
        "{refused}"
    );
    assert_eq!(
        w.told(&daemon).await,
        [show_of(picked), show_of(picked)],
        "and nothing opened"
    );
    assert_eq!(w.snapshot(view), before);

    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::AgentList).unwrap();
    for place in [
        main,
        TerminalPlace::In {
            window: None,
            tab: Some(view),
            slot: None,
        },
        TerminalPlace::In {
            window: None,
            tab: Some(Uuid::new_v4()),
            slot: None,
        },
        TerminalPlace::In {
            window: None,
            tab: None,
            slot: Some(slot),
        },
        TerminalPlace::At {
            window: MAIN_WINDOW_LABEL,
            at: SpatialToken::TopLeft,
        },
    ] {
        let refused = w.open_terminal(&daemon, place, new_terminal()).await;
        assert!(refused.is_err(), "{place:?}");
    }
    assert!(w.told(&daemon).await.is_empty(), "the daemon was not asked");
}

/// The slot is filled while the daemon opens: the new terminal is closed again, and a picked one goes on.
#[tokio::test(start_paused = true)]
async fn a_terminal_whose_slot_was_taken_meanwhile_is_closed_only_if_it_is_new() {
    for new in [true, false] {
        let w = World::new();
        let daemon = Daemon::new(&w.state);
        let view = w.main_active();
        let slot = w.empty_slot(view);
        let listed = Uuid::new_v4();
        daemon.lists(&[listed]);
        *daemon.during.lock().unwrap() = Some(Box::new(move |state| {
            let mut mgr = state.0.lock().unwrap();
            mgr.set_slot_content(view, slot, SlotContent::AgentList)
                .unwrap();
        }));
        let place = TerminalPlace::In {
            window: None,
            tab: Some(view),
            slot: Some(slot),
        };
        let ask = if new {
            new_terminal()
        } else {
            TerminalAsk::Listed(listed)
        };

        let error = w.open_terminal(&daemon, place, ask).await.unwrap_err();

        assert!(matches!(error, OpenTerminalError::NotPlaced(_)), "{error}");
        let told = w.told(&daemon).await;
        assert_eq!(told.len(), if new { 2 } else { 1 }, "{told:?}");
        assert_eq!(w.content(view, slot), SlotContent::AgentList);
    }
}

#[tokio::test(start_paused = true)]
async fn an_opened_terminal_is_placed_and_told_in_one_write() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let before = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL)
        .unwrap()
        .tabs
        .len();
    w.forget();

    let new_tab = TerminalPlace::In {
        window: None,
        tab: None,
        slot: None,
    };
    let opened = w
        .open_terminal(
            &daemon,
            new_tab,
            TerminalAsk::New {
                shell: ShellKind::PowerShell,
                cwd: Some("C:/repo".into()),
                start: true,
            },
        )
        .await
        .unwrap();

    assert_eq!(daemon.take_asked(), ["open PowerShell C:/repo started"]);
    let tabs = apply::list_tabs(&w.state, MAIN_WINDOW_LABEL).unwrap();
    assert_eq!(tabs.tabs.len(), before + 1);
    assert_eq!(tabs.active, opened.at.view);
    assert_eq!(w.last_tabs().title, "PowerShell - Engram:1");
    assert_eq!(opened.rows.len(), 1);
    assert_eq!(opened.rows[0].content, SlotKind::Terminal);
    assert_eq!(opened.rows[0].terminal, Some(opened.out.id));
    assert_eq!((w.layout_events(), w.tab_events()), (1, 1));
    assert_eq!(
        w.subs.router.targets(opened.out.id).as_ref(),
        [MAIN_WINDOW_LABEL],
        "its output goes to the window that shows it"
    );
}

/// A list without the id empties its slots, in every window; that is no close. An older list, and none at all, says nothing.
#[tokio::test(start_paused = true)]
async fn a_slot_whose_terminal_the_newest_list_lacks_is_emptied() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    w.forget();
    assert!(
        daemon.terminals.listed(1, 1, &[]).is_none(),
        "older than the one held"
    );
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(w.content(view, slot), terminal(id));

    // The daemon restarted: revisions start anew with the connection, and the row is there.
    daemon.reconnects();
    assert_eq!(w.told(&daemon).await, [show_of(id)]);
    assert_eq!(w.content(view, slot), terminal(id));

    daemon.lists(&[]);
    assert!(w.told(&daemon).await.is_empty(), "gone is no close");
    assert_eq!(w.content(view, slot), SlotContent::Empty);
    assert!(w.noted().is_empty());
    assert_eq!((w.layout_events(), w.tab_events()), (1, 1));
}

/// The list that came while the open was under way lacks the id, and so does the newest one until the list of the open is here.
#[tokio::test(start_paused = true)]
async fn a_slot_is_not_emptied_before_the_list_that_has_its_terminal() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    daemon.lists(&[]);
    let place = TerminalPlace::In {
        window: None,
        tab: Some(view),
        slot: None,
    };
    let opened = w
        .open_terminal(&daemon, place, new_terminal())
        .await
        .unwrap();
    let (id, slot) = (opened.out.id, opened.at.slot.unwrap());

    assert_eq!(w.told(&daemon).await, ["open Cmd home"]);
    assert_eq!(w.content(view, slot), terminal(id));

    daemon.lists(&[]);
    w.told(&daemon).await;
    assert_eq!(
        w.content(view, slot),
        SlotContent::Empty,
        "a list later than the open lacks it: it ended"
    );
}

/// A restored slot, or any other that names a terminal the daemon has no more, is emptied without a new list.
#[tokio::test(start_paused = true)]
async fn a_slot_that_comes_to_show_a_gone_terminal_is_emptied() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let slot = w.empty_slot(view);
    let gone = Uuid::new_v4();
    let show = || {
        let mut mgr = w.state.0.lock().unwrap();
        mgr.set_slot_content(view, slot, terminal(gone)).unwrap();
        mgr.note_closed_terminals();
    };
    show();
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(w.content(view, slot), terminal(gone), "no list, no word");

    daemon.lists(&[]);
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(w.content(view, slot), SlotContent::Empty);
    show();
    daemon.terminals.wake();
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(w.content(view, slot), SlotContent::Empty);
}

#[tokio::test(start_paused = true)]
async fn the_question_names_what_no_other_slot_shows() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let (label, tabs) = w.popup_with(2);
    let (a, slot_a) = w.terminal_in(&daemon, tabs[0]).await;
    let slot_b = apply::split_slot(
        &w.state,
        &w.subs,
        &w.ev,
        tabs[0],
        slot_a,
        SplitDir::LeftRight,
    )
    .unwrap();
    let b = Uuid::new_v4();
    let main = w.main_active();
    let main_slot = w.empty_slot(main);
    {
        let mut mgr = w.state.0.lock().unwrap();
        mgr.set_slot_content(tabs[0], slot_b, terminal(b)).unwrap();
        mgr.set_slot_content(main, main_slot, terminal(b)).unwrap();
    }
    let mut both = vec![a, b];
    both.sort();
    assert_eq!(
        apply::shown_terminals(&w.state),
        Ok(both),
        "in every window, each once"
    );
    let leaving = |scope: CloseScope| apply::terminals_leaving(&w.state, &scope);
    let slot = |view_id, slot_id| CloseScope::Slot {
        view_id,
        slot_id,
        library: None,
    };

    assert_eq!(leaving(slot(tabs[0], slot_a)), Ok(vec![a]));
    assert_eq!(leaving(slot(tabs[0], slot_b)), Ok(vec![]), "main shows it");
    assert_eq!(leaving(CloseScope::Tab { view_id: tabs[0] }), Ok(vec![a]));
    assert_eq!(leaving(CloseScope::Tab { view_id: tabs[1] }), Ok(vec![]));
    assert_eq!(leaving(CloseScope::Window { window: label }), Ok(vec![a]));
    let main_window = CloseScope::Window {
        window: MAIN_WINDOW_LABEL.into(),
    };
    assert_eq!(leaving(main_window), Ok(vec![]), "closing main hides it");
    assert!(leaving(slot(tabs[0], Uuid::new_v4())).is_err());

    // A Library is put there only while no slot of any window has its number.
    let library_slot = w.empty_slot(tabs[1]);
    let content = SlotContent::Library { number: 2 };
    apply::set_slot_content(&w.state, &w.subs, &w.ev, tabs[1], library_slot, content).unwrap();
    for (number, goes) in [(2, vec![]), (3, vec![a])] {
        let filled = CloseScope::Slot {
            view_id: tabs[0],
            slot_id: slot_a,
            library: Some(number),
        };
        assert_eq!(leaving(filled), Ok(goes), "Library {number}");
    }
    assert!(leaving(CloseScope::Window {
        window: "slot-popup-99".into()
    })
    .is_err());
}

// ADR-0574
#[tokio::test(start_paused = true)]
async fn a_terminal_can_fill_its_tab_and_is_written_only_by_opening_one() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    let other =
        apply::split_slot(&w.state, &w.subs, &w.ev, view, slot, SplitDir::LeftRight).unwrap();
    assert_eq!(
        apply::toggle_slot_expand(&w.state, &w.ev, view, slot),
        Ok(true)
    );

    let refused =
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, other, terminal(id)).unwrap_err();
    assert!(refused.contains("terminal.open"), "{refused}");
}

/// Closed on the PC while a phone keeps it, then back in a slot by a restore or an older saved screen: the daemon hears that the app shows it again,
/// so the phone's close does not end it in the PC's slot.
#[tokio::test(start_paused = true)]
async fn a_terminal_that_comes_back_to_the_screen_is_told_as_shown_before_the_phone_closes_it() {
    for new_connection in [false, true] {
        let w = World::new();
        let daemon = Daemon::new(&w.state);
        let view = w.main_active();
        let (id, slot) = w.terminal_in(&daemon, view).await;
        daemon.on_a_phone.lock().unwrap().insert(id);
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();
        assert_eq!(w.told(&daemon).await, [close_of(id)]);
        assert_eq!(daemon.app_shows(id), Some(false), "the phone keeps it");

        {
            let mut mgr = w.state.0.lock().unwrap();
            mgr.set_slot_content(view, slot, terminal(id)).unwrap();
            w.subs.resync(&mut mgr);
        }
        if new_connection {
            daemon.reconnects();
        }
        assert_eq!(w.told(&daemon).await, [show_of(id)], "{new_connection}");
        assert!(w.told(&daemon).await.is_empty(), "once");

        daemon.takes_close(id, false);
        assert_eq!(daemon.app_shows(id), Some(true));
        assert!(w.told(&daemon).await.is_empty());
        assert_eq!(w.content(view, slot), terminal(id));
    }
}

/// The word that a slot shows it waits for the close that is on its way, so the close is not the last one.
#[tokio::test(start_paused = true)]
async fn a_close_under_way_is_followed_by_the_word_that_the_terminal_is_shown_again() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    daemon.on_a_phone.lock().unwrap().insert(id);
    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();
    *daemon.during_close.lock().unwrap() = Some(Box::new(move |state: &LayoutState| {
        let mut mgr = state.0.lock().unwrap();
        mgr.set_slot_content(view, slot, terminal(id)).unwrap();
        mgr.note_closed_terminals();
    }));

    assert_eq!(w.told(&daemon).await, [close_of(id), show_of(id)]);
    assert_eq!(daemon.app_shows(id), Some(true));
}

#[tokio::test(start_paused = true)]
async fn a_lost_word_that_a_terminal_is_shown_is_sent_again_and_closes_nothing() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    daemon.reconnects();
    *daemon.fails.lock().unwrap() = Some(NotOpened::NoAnswer("the link was lost".into()));

    let (_opened, changes) = tokio::sync::watch::channel(());
    w.follow_for(&daemon, changes, 3 * TELL_AGAIN_AFTER).await;

    assert_eq!(daemon.take_asked(), [show_of(id), show_of(id)]);
    assert_eq!(w.content(view, slot), terminal(id));
}

/// A pop-out that went without anybody closing it: its terminals run on. One a person closed before, in the same run, is still a close.
// ADR-0300
#[tokio::test(start_paused = true)]
async fn a_window_that_is_simply_gone_closes_no_terminal() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let (label, tabs) = w.popup_with(2);
    let (id, _) = w.terminal_in(&daemon, tabs[0]).await;
    {
        let mut mgr = w.state.0.lock().unwrap();
        cleanup_window_core(&mut mgr, &w.subs.router, &label, DropCause::Destroyed);
        assert!(!mgr.windows.contains_key(&label));
    }
    assert!(w.told(&daemon).await.is_empty());
    assert_eq!(daemon.app_shows(id), Some(true), "it runs on");

    // And so for who releases its number without the rest of the cleanup.
    let (label, tabs) = w.popup_with(1);
    let slot = w.empty_slot(tabs[0]);
    let place = TerminalPlace::In {
        window: None,
        tab: Some(tabs[0]),
        slot: Some(slot),
    };
    w.open_terminal(&daemon, place, TerminalAsk::Listed(id))
        .await
        .unwrap();
    engram_dashboard_lib::layout::release_window_number(&w.state, &label, || false);
    apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    assert_eq!(w.told(&daemon).await, [show_of(id)], "and no close");
}

/// An end in a hidden slot leaves the one that fills the tab as it is; the end of that one shows all slots again.
// ADR-0574
#[tokio::test(start_paused = true)]
async fn a_terminal_that_ends_undoes_the_expansion_of_its_own_slot_only() {
    for own in [false, true] {
        let w = World::new();
        let daemon = Daemon::new(&w.state);
        let view = w.main_active();
        let (_, slot) = w.terminal_in(&daemon, view).await;
        let beside =
            apply::split_slot(&w.state, &w.subs, &w.ev, view, slot, SplitDir::LeftRight).unwrap();
        let fills = if own { slot } else { beside };
        assert_eq!(
            apply::toggle_slot_expand(&w.state, &w.ev, view, fills),
            Ok(true)
        );

        daemon.lists(&[]);
        w.told(&daemon).await;

        assert_eq!(w.content(view, slot), SlotContent::Empty);
        assert_eq!(w.expanded(view), !own, "own={own}");
    }
}

/// The page picks the slot for an agent from its last picture; what is there by then decides, under the lock.
#[tokio::test(start_paused = true)]
async fn an_agent_opened_from_the_tree_leaves_a_terminal_that_took_the_slot() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let view = w.main_active();
    let (id, slot) = w.terminal_in(&daemon, view).await;
    w.forget();
    let open = |let_go| {
        let agent = Uuid::new_v4().to_string();
        apply::assign_agent_beside_terminals(&w.state, &w.subs, &w.ev, view, slot, agent, let_go)
    };

    for let_go in [None, Some(Uuid::new_v4())] {
        let refused = open(let_go).unwrap_err();
        assert!(refused.contains("holds a terminal"), "{refused}");
    }
    assert_eq!(w.content(view, slot), terminal(id));
    assert_eq!(w.layout_events() + w.tab_events(), 0);
    assert!(w.told(&daemon).await.is_empty());

    for taken in [SlotContent::Empty, SlotContent::AgentList] {
        apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, taken).unwrap();
        open(None).expect("anything else gives way, as before");
    }

    apply::set_slot_content(&w.state, &w.subs, &w.ev, view, slot, SlotContent::Empty).unwrap();
    w.told(&daemon).await;
    let (let_go, _) = w.terminal_in(&daemon, view).await;
    open(Some(let_go)).expect("the one the person let go");
    assert_eq!(w.told(&daemon).await, [close_of(let_go)]);
}

#[tokio::test(start_paused = true)]
async fn a_tab_is_taken_back_only_while_it_is_empty() {
    let w = World::new();
    let daemon = Daemon::new(&w.state);
    let new_tab = || apply::create_tab(&w.state, &w.subs, &w.ev, MAIN_WINDOW_LABEL, None).unwrap();
    let take_back =
        |tab| apply::close_empty_tab(&w.state, &w.subs, &w.ev, &w.host, MAIN_WINDOW_LABEL, tab);
    let (empty, filled) = (new_tab(), new_tab());
    let (id, slot) = w.terminal_in(&daemon, filled).await;

    assert_eq!(take_back(empty), Ok(true));
    assert_eq!(take_back(filled), Ok(false));
    assert!(take_back(empty).is_err(), "it is gone");

    assert_eq!(w.content(filled, slot), terminal(id));
    assert!(w.told(&daemon).await.is_empty());
}
