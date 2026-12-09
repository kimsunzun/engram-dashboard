//! The one "ask the user" seam — every question a human must answer goes through here: trust requests, the trusted-list accept question,
//!   the incoming-PC cards, later kinds. ★It knows nothing of what is asked★: the asker writes every word of the question, in each UI
//!   language, and applies the answer; this module only routes, paces and shows.
//!
//! Route (ADR-0468, amending ADR-0410): the app while it takes questions ([`AppRoute`] — production = the connection layer's
//!   `peer_state::PeerStateHub`, which says yes while any connection is subscribed) → else the OS's native approval dialog (platform
//!   `approval`, behind [`Dialogs`]) → else the question waits until the app answers it or the asker withdraws it (expiry). On the app
//!   route every open question is the app's to list, and one at a time is the app's to show as its popup ([`AskUser::app_showing`]).
//!   The app does not answer through this module: it answers through the asker's commands, and the asker then [`AskUser::withdraw`]s the
//!   question.
//!
//! Rules (who guarantees what):
//! - ★Two pickers, one pacing★ (ADR-0468 d3): the dialog thread picks for the OS dialog, the app picker for the app's one slot. At most
//!   one question per kind is picked to show per [`DIALOG_RATE`] across both routes — the kind's clock is charged when either picks
//!   one (a dialog that then fails to show, no desktop or an error, included; its retry waits on that charge); the rest queue, oldest
//!   first.
//! - The dialog thread: one dialog at a time, on this module's own thread — never on the daemon's async tasks (the platform call blocks
//!   until the user ends it). The asker's answer callback runs on that thread, outside this module's lock — never after
//!   [`AskUser::stop`] began.
//! - The app picker: its own tokio task and rate timer, so it picks while the dialog thread blocks, and whatever the dialog's state (no
//!   desktop, failing). Its question stays shown until it is answered, withdrawn or the route drops, or a dialog shows it (the dialog
//!   thread takes it from the app slot when it picks it). It never picks the question a dialog shows; that one becomes eligible for the
//!   app when its dialog ends without consuming it (no desktop, an error). Every change of the app-shown question calls the asker's
//!   shown-set callback, outside this module's lock — on that task, or on the dialog thread when a dialog takes the app's question.
//! - While the app takes the questions no new dialog opens, however long a question waits there (ADR-0410 d2 — one buried behind other
//!   windows is the user's to find); a dialog already open stays — whichever answer comes first wins, because the asker consumes its
//!   question atomically. When the app stops taking them (the app calls [`AskUser::route_changed`], which goes through this module's
//!   lock so neither picker can read the old route and then miss the wake-up), the app slot is released and open questions go to the
//!   dialog — the one the app showed when its kind's clock allows, up to [`DIALOG_RATE`] later (accepted, ADR-0468 d5).
//! - A dialog shows the oldest question it may show and says how many others it could show wait; its answer applies to the question
//!   shown only.
//! - ★An [`QuestionClass::AppOnly`] question never goes to the OS dialog★ (ADR-0468 d4): it is paced and shown on the app route like
//!   the others and stays open, also while the route is down, until the asker withdraws it.
//! - A dialog whose question is withdrawn (answered in the app, expired, no longer asked) is dismissed; where the platform cannot close
//!   it, it is left stale and its answer is ignored.
//! - No desktop (session 0, a non-interactive window station): no dialog is tried again this run; questions wait for the app. A dialog
//!   that cannot be shown is retried after [`DIALOG_RATE`]; the first failure of a run is a warning, the ones after it until a dialog
//!   shows are not.
//! - Closing the dialog without choosing counts as its default choice, deny.
//! - The language is read when a dialog is about to show ([`LanguageSource`] — the user's `ui.language` as the shell last told the
//!   daemon; English until it does), so a change applies to the next dialog.

// ADR-0394, ADR-0372, ADR-0410, ADR-0468

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::approval::{
    ask_approval, ApprovalAnswer, ApprovalQuestion, DialogCloser,
};
use engram_dashboard_transport::Clock;
use tokio::sync::Notify;

// ADR-0467: with no agent deny cooldown left, this per-kind rate alone bounds how often an agent loop puts a question in front of the
//   user (`agent.new` evades a per-agent guard, ADR-0394) — so both pickers charge and read the one clock per kind (ADR-0468 d3). The
//   app's request list shows every request at once: agent requests capped by `MAX_PENDING`, plus the system questions and cards.
/// At most one question per kind is picked to show — OS dialog or app popup — this often.
pub(crate) const DIALOG_RATE: Duration = Duration::from_secs(60);
/// [`AskUser::stop`] waits at most this for the dialog thread to end (it may be applying an answer the user gave just before).
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The asker's id for a question — unique among the questions it has open.
pub(crate) type QuestionId = u64;

/// A UI language of the daemon's own text — the values of the shell's `ui.language` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Lang {
    #[default]
    En,
    Ko,
}

impl Lang {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub(crate) fn from_code(code: &str) -> Option<Lang> {
        [Lang::En, Lang::Ko]
            .into_iter()
            .find(|lang| lang.code() == code.trim())
    }
}

/// The language the user reads now. ★Called on the dialog thread, outside this module's lock★.
pub(crate) trait LanguageSource: Send + Sync {
    fn language(&self) -> Lang;
}

/// One language's text of a question. Agent-supplied strings must already be quoted and made visible (the asker's job).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuestionText {
    pub(crate) title: String,
    pub(crate) heading: String,
    pub(crate) body: String,
    /// The three choice labels; `&` marks an access key in the dialog (write `&&` for a literal `&`).
    pub(crate) approve: String,
    pub(crate) deny: String,
    pub(crate) deny_and_stop: String,
}

/// Where a question may be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum QuestionClass {
    /// The app, or the OS dialog when the app does not take questions.
    #[default]
    Any,
    /// The app only — never the OS dialog ([`Shared::next`] skips it; the app picker shows it like the others); open until the asker
    ///   withdraws it.
    // ADR-0468 decision 4
    AppOnly,
}

/// One question, every word written by the asker in each UI language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Question {
    /// The rate-limit key — one pick to show per kind per [`DIALOG_RATE`], on either route.
    pub(crate) kind: &'static str,
    pub(crate) class: QuestionClass,
    pub(crate) en: QuestionText,
    pub(crate) ko: QuestionText,
}

impl Question {
    pub(crate) fn text(&self, lang: Lang) -> &QuestionText {
        match lang {
            Lang::En => &self.en,
            Lang::Ko => &self.ko,
        }
    }
}

/// A human's answer to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Approve,
    Deny,
    /// The third choice — its meaning is the asker's (deny and don't ask this agent again; for some questions another action).
    DenyAndStop,
}

/// The app's route: whether the app takes these questions right now (ADR-0468 d1). ★Called under this module's lock — answer from a
///   value at hand, never block or call back into the asker★.
pub(crate) trait AppRoute: Send + Sync {
    fn takes_questions(&self) -> bool;
}

/// No app route — every question goes to the dialog (or waits where there is no desktop). Tests only; production plugs in the
///   connection layer's peer-state hub (`peer_state`).
#[cfg(test)]
pub(crate) struct NoAppRoute;

#[cfg(test)]
impl AppRoute for NoAppRoute {
    fn takes_questions(&self) -> bool {
        false
    }
}

/// The OS dialog — production = [`OsDialogs`]; tests answer through a fake.
pub(crate) trait Dialogs: Send + Sync {
    /// Shows `question` and blocks until it ends; `closer` ends it from another thread.
    fn ask(&self, question: &ApprovalQuestion<'_>, closer: &Closer) -> io::Result<ApprovalAnswer>;
}

/// The platform's native approval dialog.
pub(crate) struct OsDialogs;

impl Dialogs for OsDialogs {
    fn ask(&self, question: &ApprovalQuestion<'_>, closer: &Closer) -> io::Result<ApprovalAnswer> {
        ask_approval(question, &closer.platform)
    }
}

/// Ends one dialog from another thread.
#[derive(Debug, Default)]
pub(crate) struct Closer {
    platform: DialogCloser,
    dismissed: AtomicBool,
}

impl Closer {
    fn dismiss(&self) -> io::Result<()> {
        self.dismissed.store(true, Ordering::Release);
        self.platform.dismiss()
    }

    /// Whether the question was withdrawn while its dialog was asked for — a fake dialog's view of [`DialogCloser::dismiss`] (the
    ///   platform dialog reads its own closer).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn is_dismissed(&self) -> bool {
        self.dismissed.load(Ordering::Acquire)
    }
}

/// The asker's callback for a human's answer from the dialog — runs on this module's thread, outside its lock.
pub(crate) type OnAnswer = Box<dyn Fn(QuestionId, Answer) + Send + Sync>;

/// The asker's callback for a change of the question the app shows ([`AskUser::app_showing`]) — runs on the app picker's task, or on the
///   dialog thread when a dialog takes the app's question, outside this module's lock. ★Signal only★: it must not block or take the
///   asker's lock (ADR-0468 d3). After a stop began it can still run at most once per picker — the app picker's pass or the dialog
///   thread's pick under way when the stop came; as a signal, that late ring changes nothing.
pub(crate) type OnShown = Box<dyn Fn() + Send + Sync>;

/// The seam (module head). Cheap to clone.
#[derive(Clone)]
pub(crate) struct AskUser {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// Wakes the dialog thread.
    wake: Condvar,
    /// Wakes the app picker — a permit is kept when it is not waiting, so a wake-up between its pass and its wait is not lost.
    app_wake: Notify,
    /// Signalled when the dialog thread has ended.
    ended: Condvar,
    dialogs: Arc<dyn Dialogs>,
    app: Arc<dyn AppRoute>,
    language: Arc<dyn LanguageSource>,
    clock: Arc<dyn Clock>,
    on_answer: OnAnswer,
    on_shown: OnShown,
}

#[derive(Default)]
struct State {
    /// Open questions, oldest first (ids grow).
    open: BTreeMap<QuestionId, Question>,
    /// The question an OS dialog shows and its closer.
    shown: Option<(QuestionId, Arc<Closer>)>,
    /// The question the app shows — its one slot, apart from the dialog's.
    app_shown: Option<QuestionId>,
    /// When a question of each kind was last picked to show, on either route — whether its dialog then showed or not.
    last_shown: HashMap<&'static str, Instant>,
    no_desktop: bool,
    /// A dialog failed to show and no dialog has shown since — later failures are not warned again.
    failing: bool,
    stopped: bool,
    /// The dialog thread is not running (ended, or never started).
    ended: bool,
    /// Wake-ups signalled so far ([`Shared::signal`]).
    wakes: u64,
    /// The `wakes` count the app picker's last finished pass covered — tests read it as "the app picker has seen every change".
    #[cfg_attr(not(test), allow(dead_code))]
    app_seen: u64,
    /// The `wakes` count the dialog thread covered when it last began to wait — the same, for the dialog thread.
    #[cfg_attr(not(test), allow(dead_code))]
    dialog_seen: u64,
}

enum Next {
    Show {
        id: QuestionId,
        question: Question,
        waiting: usize,
        closer: Arc<Closer>,
        /// The app showed it until this pick — the shown-set callback is due.
        app_released: bool,
    },
    WaitFor(Duration),
    Idle,
}

impl AskUser {
    /// Starts the dialog thread, and the app picker on `runtime`. If the thread cannot start, questions wait for the app (logged).
    pub(crate) fn start(
        dialogs: Arc<dyn Dialogs>,
        app: Arc<dyn AppRoute>,
        language: Arc<dyn LanguageSource>,
        clock: Arc<dyn Clock>,
        runtime: &tokio::runtime::Handle,
        on_answer: OnAnswer,
        on_shown: OnShown,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            app_wake: Notify::new(),
            ended: Condvar::new(),
            dialogs,
            app,
            language,
            clock,
            on_answer,
            on_shown,
        });
        // Ends when a stop begins.
        runtime.spawn(shared.clone().pick_for_app());
        let worker = shared.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("ask-user".to_string())
            .spawn(move || worker.run())
        {
            tracing::error!(
                "the approval dialog thread could not start — questions wait for the app: {e}"
            );
            lock(&shared.state).ended = true;
        }
        Self { shared }
    }

    /// Opens a question. Re-asking an open id replaces its text (a dialog already showing it keeps the old text).
    pub(crate) fn ask(&self, id: QuestionId, question: Question) {
        let mut state = lock(&self.shared.state);
        state.open.insert(id, question);
        self.shared.signal(&mut state);
    }

    /// Closes a question that needs no answer any more — answered in the app, expired, or no longer asked. Its dialog, if open, is
    ///   dismissed.
    pub(crate) fn withdraw(&self, id: QuestionId) {
        let mut state = lock(&self.shared.state);
        state.open.remove(&id);
        if let Some((shown, closer)) = &state.shown {
            if *shown == id {
                if let Err(e) = closer.dismiss() {
                    tracing::warn!(
                        question = id,
                        "an approval dialog whose question was answered elsewhere could not be closed — it stays open as stale and its answer is ignored: {e}"
                    );
                }
            }
        }
        self.shared.signal(&mut state);
    }

    /// The app started or stopped taking the questions — routes the open questions again (the app slot is released and they go to the
    ///   dialog when it stopped). Recorded under the lock, so neither picker can read the old route and then miss this wake-up.
    pub(crate) fn route_changed(&self) {
        let mut state = lock(&self.shared.state);
        self.shared.signal(&mut state);
    }

    /// The question the app shows now — the popup (module head). Takes this module's lock; the asker may call it under its own (the
    ///   asker's lock first, then this module's).
    pub(crate) fn app_showing(&self) -> Option<QuestionId> {
        lock(&self.shared.state).app_shown
    }

    /// Ends the dialog thread: an open dialog is dismissed, no answer is handed on from now, and this waits up to [`STOP_WAIT`] for the
    ///   thread (it may be applying an answer the user gave just before). Not to be called from the answer callback.
    pub(crate) fn stop(&self) {
        self.stop_now();
        let state = lock(&self.shared.state);
        let (state, waited) = self
            .shared
            .ended
            .wait_timeout_while(state, STOP_WAIT, |state| !state.ended)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if waited.timed_out() && !state.ended {
            tracing::warn!(
                wait_ms = STOP_WAIT.as_millis() as u64,
                "the approval dialog thread did not end in time — left behind"
            );
        }
    }

    /// [`AskUser::stop`] without the wait — for a drop that may run on the dialog thread itself.
    pub(crate) fn stop_now(&self) {
        let mut state = lock(&self.shared.state);
        state.stopped = true;
        if let Some((_, closer)) = &state.shown {
            let _ = closer.dismiss();
        }
        self.shared.signal(&mut state);
    }

    /// Whether a dialog failed to show and none has shown since (tests).
    #[cfg(test)]
    pub(crate) fn is_failing(&self) -> bool {
        lock(&self.shared.state).failing
    }

    /// Whether a stop has begun (tests).
    #[cfg(test)]
    pub(crate) fn is_stopping(&self) -> bool {
        lock(&self.shared.state).stopped
    }

    /// The question a dialog shows now (tests).
    #[cfg(test)]
    pub(crate) fn showing(&self) -> Option<QuestionId> {
        lock(&self.shared.state).shown.as_ref().map(|(id, _)| *id)
    }

    /// The app picker has finished a pass after every change so far — its question, its callback and its timer are as that pass left
    ///   them (tests).
    #[cfg(test)]
    pub(crate) fn app_settled(&self) -> bool {
        let state = lock(&self.shared.state);
        state.app_seen == state.wakes
    }

    /// The dialog thread is waiting, having looked at every change so far — no dialog shows, and none will until the next change or its
    ///   rate wait (tests).
    #[cfg(test)]
    pub(crate) fn dialog_settled(&self) -> bool {
        let state = lock(&self.shared.state);
        state.dialog_seen == state.wakes && state.shown.is_none()
    }
}

impl Shared {
    fn run(self: Arc<Self>) {
        self.serve();
        lock(&self.state).ended = true;
        self.ended.notify_all();
    }

    fn serve(&self) {
        let mut state = lock(&self.state);
        loop {
            if state.stopped {
                return;
            }
            match self.next(&mut state) {
                Next::Show {
                    id,
                    question,
                    waiting,
                    closer,
                    app_released,
                } => {
                    drop(state);
                    if app_released {
                        (self.on_shown)();
                    }
                    let lang = self.language.language();
                    let text = question.text(lang);
                    let body = with_waiting(&text.body, waiting, lang);
                    let shown = ApprovalQuestion {
                        title: &text.title,
                        heading: &text.heading,
                        body: &body,
                        approve: &text.approve,
                        deny: &text.deny,
                        deny_and_stop: &text.deny_and_stop,
                    };
                    let result = self.dialogs.ask(&shown, &closer);
                    state = lock(&self.state);
                    state.shown = None;
                    // ADR-0468 d3: every release of the dialog slot wakes the app picker — answered, withdrawn, no desktop or an error;
                    //   a question the dialog left open (it skipped it while the dialog showed it) is eligible for it again.
                    self.signal(&mut state);
                    if state.stopped {
                        // A click that landed just before the stop is not handed on — the daemon is shutting down.
                        return;
                    }
                    if result.is_ok() {
                        state.failing = false;
                    }
                    let answer = match result {
                        Ok(ApprovalAnswer::Approve) => Some(Answer::Approve),
                        // ADR-0394 d6: deny is the default — closing without a choice is a deny.
                        Ok(ApprovalAnswer::Deny | ApprovalAnswer::Closed) => Some(Answer::Deny),
                        Ok(ApprovalAnswer::DenyAndStop) => Some(Answer::DenyAndStop),
                        Ok(ApprovalAnswer::Dismissed) => None,
                        Ok(ApprovalAnswer::NoDesktop) => {
                            tracing::info!("no desktop to show an approval dialog on — questions wait for the app this run");
                            state.no_desktop = true;
                            None
                        }
                        Err(e) => {
                            // ADR-0346 d5: a failure that repeats is not logged again until a dialog shows.
                            if state.failing {
                                tracing::debug!(
                                    question = id,
                                    "the approval dialog still cannot be shown: {e}"
                                );
                            } else {
                                tracing::warn!(
                                    question = id,
                                    retry_in_secs = DIALOG_RATE.as_secs(),
                                    "the approval dialog could not be shown — the question waits (retried; repeats are not logged until a dialog shows): {e}"
                                );
                                state.failing = true;
                            }
                            None
                        }
                    };
                    // A withdrawn question's late click is ignored — the asker consumed it elsewhere.
                    if let Some(answer) = answer.filter(|_| state.open.remove(&id).is_some()) {
                        drop(state);
                        (self.on_answer)(id, answer);
                        state = lock(&self.state);
                    }
                }
                Next::WaitFor(wait) => {
                    state.dialog_seen = state.wakes;
                    state = wait_timeout(&self.wake, state, wait);
                }
                Next::Idle => {
                    state.dialog_seen = state.wakes;
                    state = wait(&self.wake, state);
                }
            }
        }
    }

    /// What the dialog thread does next — decided under the lock (the app route is read here too).
    fn next(&self, state: &mut State) -> Next {
        if state.shown.is_some() || state.no_desktop || state.open.is_empty() {
            return Next::Idle;
        }
        // `route_changed` wakes this thread on every change of the app's answer.
        if self.app.takes_questions() {
            return Next::Idle;
        }
        let now = self.clock.now();
        // ADR-0468 decision 4: an app-only question is never the dialog's.
        let dialog_may_show = |question: &Question| question.class == QuestionClass::Any;
        let pick = oldest_due(
            state
                .open
                .iter()
                .filter(|(_, question)| dialog_may_show(question)),
            &state.last_shown,
            now,
        );
        let (id, question) = match pick {
            Ok((id, question)) => (id, question.clone()),
            Err(Some(at)) => return Next::WaitFor(at.saturating_duration_since(now)),
            Err(None) => return Next::Idle,
        };
        let waiting = state.open.values().filter(|q| dialog_may_show(q)).count() - 1;
        let closer = Arc::new(Closer::default());
        state.last_shown.insert(question.kind, now);
        state.shown = Some((id, closer.clone()));
        // ADR-0468 d3: a question is never in both slots — the route went off before the app picker's next pass, and a reconnect's
        //   snapshot must not read it as the popup while its dialog shows.
        let app_released = state.app_shown == Some(id);
        if app_released {
            state.app_shown = None;
        }
        Next::Show {
            id,
            question,
            waiting,
            closer,
            app_released,
        }
    }

    /// Wakes both pickers — under the lock, so a picker that read the state before this change is still to wait (the dialog thread's
    ///   condvar) or finds a permit (the app picker's `Notify`).
    fn signal(&self, state: &mut State) {
        state.wakes += 1;
        self.wake.notify_all();
        self.app_wake.notify_one();
    }

    /// The app picker (module head): a pass after every wake-up — a question asked or withdrawn, an answer, a route change, a release of
    ///   the dialog slot — and at the next rate deadline of a question it holds back; until a stop begins.
    // ADR-0468 d3: its own task and timer — not behind the dialog thread, which blocks in `Dialogs::ask` and stops trying after no desktop.
    async fn pick_for_app(self: Arc<Self>) {
        loop {
            let (changed, due, seen) = {
                let mut state = lock(&self.state);
                if state.stopped {
                    return;
                }
                let seen = state.wakes;
                let now = self.clock.now();
                let (changed, due) = self.app_pick(&mut state, now);
                (
                    changed,
                    due.map(|at| at.saturating_duration_since(now)),
                    seen,
                )
            };
            if changed {
                (self.on_shown)();
            }
            // Armed before the pass counts as done, so a test that saw it done may move the clock past the deadline.
            let timer = due.map(|wait| self.clock.sleep(wait));
            lock(&self.state).app_seen = seen;
            match timer {
                Some(timer) => {
                    tokio::select! {
                        _ = self.app_wake.notified() => {}
                        _ = timer => {}
                    }
                }
                None => self.app_wake.notified().await,
            }
        }
    }

    /// The app slot for now — under the lock (the app route is read here too). Returns whether the app-shown question changed, and when
    ///   the first question held back by its kind's rate is due while the slot is free.
    fn app_pick(&self, state: &mut State, now: Instant) -> (bool, Option<Instant>) {
        let before = state.app_shown;
        // `route_changed` wakes this picker on every change of the app's answer.
        if !self.app.takes_questions() {
            state.app_shown = None;
            return (before.is_some(), None);
        }
        // ADR-0468 d3: never the question a dialog shows — the dialog keeps it open while it blocks; the release wakes this picker.
        let dialog = state.shown.as_ref().map(|(id, _)| *id);
        // A question a dialog took is out of the app slot already (`Shared::next`).
        if let Some(id) = before {
            if state.open.contains_key(&id) {
                return (false, None);
            }
            state.app_shown = None;
        }
        let pick = oldest_due(
            state.open.iter().filter(|(id, _)| Some(**id) != dialog),
            &state.last_shown,
            now,
        );
        let due = match pick {
            Ok((id, question)) => {
                let kind = question.kind;
                state.last_shown.insert(kind, now);
                state.app_shown = Some(id);
                None
            }
            Err(due) => due,
        };
        (state.app_shown != before, due)
    }
}

/// The oldest of `candidates` whose kind was last picked to show at least [`DIALOG_RATE`] ago — else when the first one held
///   back is due (none held back: `None`). The one pacing both pickers share (ADR-0468 d3).
fn oldest_due<'a>(
    candidates: impl Iterator<Item = (&'a QuestionId, &'a Question)>,
    last_shown: &HashMap<&'static str, Instant>,
    now: Instant,
) -> Result<(QuestionId, &'a Question), Option<Instant>> {
    let mut earliest: Option<Instant> = None;
    for (&id, question) in candidates {
        match last_shown.get(question.kind) {
            Some(last) if *last + DIALOG_RATE > now => {
                let at = *last + DIALOG_RATE;
                earliest = Some(earliest.map_or(at, |e| e.min(at)));
            }
            _ => return Ok((id, question)),
        }
    }
    Err(earliest)
}

/// The body with the count of other open questions — they are shown one at a time.
fn with_waiting(body: &str, waiting: usize, lang: Lang) -> String {
    let line = match (lang, waiting) {
        (_, 0) => return body.to_string(),
        (Lang::En, 1) => {
            "1 more request is waiting — requests are shown one at a time.".to_string()
        }
        (Lang::En, n) => {
            format!("{n} more requests are waiting — requests are shown one at a time.")
        }
        (Lang::Ko, n) => format!("요청 {n}건이 더 기다립니다 — 요청은 하나씩 보여 줍니다."), // hangul-ok
    };
    format!("{body}\n\n{line}")
}

fn wait<'a>(wake: &Condvar, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
    // The state is plain fields written in single steps; a panic elsewhere cannot leave it half-written.
    wake.wait(state)
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wait_timeout<'a>(
    wake: &Condvar,
    state: MutexGuard<'a, State>,
    timeout: Duration,
) -> MutexGuard<'a, State> {
    wake.wait_timeout(state, timeout)
        .map(|(state, _)| state)
        .unwrap_or_else(|poisoned| poisoned.into_inner().0)
}

#[cfg(test)]
pub(crate) mod fakes;
#[cfg(test)]
mod tests;
