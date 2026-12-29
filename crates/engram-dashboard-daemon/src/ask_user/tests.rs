//! The seam's routing with a fake dialog and a fake app route: what goes to the dialog or the app and when, what comes back, and what
//!   is withdrawn.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use engram_dashboard_platform::approval::ApprovalAnswer;
use engram_dashboard_transport::testing::ManualClock;
use engram_dashboard_transport::SystemClock;

use super::fakes::{
    eventually, next_dialog, no_dialog, runtime, FakeApp, FakeDialogs, FakeLanguage, Shown,
    PATIENCE, QUIET,
};
use super::*;

fn text(heading: &str, lang: &str) -> QuestionText {
    QuestionText {
        title: "Engram — test".to_string(),
        heading: heading.to_string(),
        body: format!("body of {heading} ({lang})"),
        approve: Some(format!("Allow ({lang})")),
        deny: "Deny".to_string(),
        third: Some("Another way".to_string()),
    }
}

/// An agent's question.
fn question(kind: &'static str, heading: &str) -> Question {
    Question {
        kind,
        by_agent: true,
        dialog_only_tells: false,
        en: text(heading, "en"),
        ko: text(heading, "ko"),
    }
}

struct Rig {
    ask: AskUser,
    dialogs: Arc<FakeDialogs>,
    shown: Receiver<Shown>,
    answers: Receiver<(QuestionId, Answer)>,
    app: Arc<FakeApp>,
    language: Arc<FakeLanguage>,
    /// Calls of the shown-set callback so far.
    shown_set: Arc<AtomicUsize>,
    /// Set: the next shown-set callback, once counted, tells the first and waits on the second — the picker that rang it is held.
    shown_hold: ShownHold,
}

type ShownHold = Arc<Mutex<Option<(mpsc::Sender<()>, Receiver<()>)>>>;

impl Rig {
    fn shown_set(&self) -> usize {
        self.shown_set.load(Ordering::SeqCst)
    }
}

fn rig_with(clock: Arc<dyn Clock>) -> Rig {
    rig_on(clock, &runtime())
}

/// [`rig_with`], with the app picker on `runtime`.
fn rig_on(clock: Arc<dyn Clock>, runtime: &tokio::runtime::Handle) -> Rig {
    let (dialogs, shown) = FakeDialogs::new();
    let app = Arc::new(FakeApp::default());
    let language = Arc::new(FakeLanguage::default());
    let (tx, answers) = mpsc::channel();
    let tx = Mutex::new(tx);
    let shown_set = Arc::new(AtomicUsize::new(0));
    let rings = shown_set.clone();
    let shown_hold = ShownHold::default();
    let held = shown_hold.clone();
    let ask = AskUser::start(
        dialogs.clone(),
        app.clone(),
        language.clone(),
        clock,
        runtime,
        Box::new(move |id, answer| {
            let _ = tx.lock().unwrap().send((id, answer));
        }),
        Box::new(move || {
            rings.fetch_add(1, Ordering::SeqCst);
            let hold = held.lock().unwrap().take();
            if let Some((reached, release)) = hold {
                let _ = reached.send(());
                let _ = release.recv();
            }
        }),
    );
    Rig {
        ask,
        dialogs,
        shown,
        answers,
        app,
        language,
        shown_set,
        shown_hold,
    }
}

fn rig() -> Rig {
    rig_with(Arc::new(SystemClock))
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.ask.stop();
    }
}

fn next_answer(rig: &Rig) -> (QuestionId, Answer) {
    rig.answers
        .recv_timeout(PATIENCE)
        .expect("an answer should have come back")
}

fn no_answer(rig: &Rig) {
    if let Ok(answer) = rig.answers.recv_timeout(QUIET) {
        panic!("no answer should come back, but {answer:?} did");
    }
}

/// The checkpoint for the app route: the app picker has passed over every change so far (its timer armed, its callback called).
fn app_settled(rig: &Rig) {
    eventually("the app picker passed over every change", || {
        rig.ask.app_settled()
    });
}

/// The checkpoint for both routes: the app picker as above, and the dialog thread waiting with no dialog shown.
fn settled(rig: &Rig) {
    app_settled(rig);
    eventually("the dialog thread passed over every change", || {
        rig.ask.dialog_settled()
    });
}

/// The app starts taking the questions, and says so.
fn attach(rig: &Rig) {
    rig.app.set_present(true);
    rig.ask.route_changed();
}

/// The app stops taking the questions, and says so.
fn detach(rig: &Rig) {
    rig.app.set_present(false);
    rig.ask.route_changed();
}

#[test]
fn without_the_app_a_question_goes_to_the_dialog_and_each_choice_comes_back() {
    let rig = rig();
    for (id, click, wanted) in [
        (1, ApprovalAnswer::Approve, Answer::Approve),
        (2, ApprovalAnswer::Deny, Answer::Deny),
        (3, ApprovalAnswer::Third, Answer::Third),
    ] {
        // One kind per question, so the per-kind dialog rate does not hold the next one back.
        let kind: &'static str = ["a", "b", "c"][id as usize - 1];
        rig.ask.ask(id, question(kind, &format!("q{id}")));
        let shown = next_dialog(&rig.shown);
        assert_eq!(shown.heading, format!("q{id}"));
        assert_eq!(shown.title, "Engram — test");
        assert_eq!(
            shown.labels,
            [
                "Allow (en)".to_string(),
                "Deny".to_string(),
                "Another way".to_string()
            ]
        );
        shown.answer(click);
        assert_eq!(next_answer(&rig), (id, wanted));
    }
}

/// A question whose yes is given in the app only reaches the dialog without that button, and no answer of the dialog is a yes.
#[test]
fn a_question_without_a_yes_is_never_approved_by_the_dialog() {
    let rig = rig();
    let mut later_only = question("a", "q1");
    later_only.en.approve = None;
    later_only.en.third = None;
    rig.ask.ask(1, later_only);
    let shown = next_dialog(&rig.shown);
    assert_eq!(shown.labels, ["Deny"]);
    shown.answer(ApprovalAnswer::Approve);
    assert_eq!(next_answer(&rig), (1, Answer::Deny));
}

/// ADR-0549 d3: a question without a third answer reaches the dialog with two buttons.
#[test]
fn a_question_with_two_answers_shows_two_buttons() {
    let rig = rig();
    let mut two = question("a", "q1");
    two.en.third = None;
    rig.ask.ask(1, two);
    assert_eq!(next_dialog(&rig.shown).labels, ["Allow (en)", "Deny"]);
}

/// ADR-0394 d6: deny is the default — closing the dialog without a choice is a deny.
#[test]
fn closing_the_dialog_without_a_choice_is_a_deny() {
    let rig = rig();
    rig.ask.ask(1, question("a", "q1"));
    next_dialog(&rig.shown).answer(ApprovalAnswer::Closed);
    assert_eq!(next_answer(&rig), (1, Answer::Deny));
}

/// ADR-0468 d5: the app showed the question, which charged its kind's clock — the dialog takes it a minute after that showing.
#[test]
fn while_the_app_shows_the_slot_no_dialog_opens_and_hiding_it_reroutes_to_the_dialog() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.app.set_present(true);
    rig.ask.ask(1, question("a", "q1"));
    no_dialog(&rig.shown);
    app_settled(&rig);
    clock.advance(DIALOG_RATE);

    rig.app.set_present(false);
    rig.ask.route_changed();
    let shown = next_dialog(&rig.shown);
    assert_eq!(shown.heading, "q1", "the open question moved to the dialog");
    shown.answer(ApprovalAnswer::Approve);
    assert_eq!(next_answer(&rig), (1, Answer::Approve));
}

/// Answered in the app (the asker withdraws it) while the dialog is open → the dialog is dismissed and nothing comes back from it.
#[test]
fn a_withdrawn_question_dismisses_its_dialog_and_gives_no_answer() {
    let rig = rig();
    rig.ask.ask(1, question("a", "q1"));
    let _shown = next_dialog(&rig.shown);
    rig.ask.withdraw(1);
    no_answer(&rig);
    assert_eq!(rig.dialogs.dismissed(), 1, "the open dialog was dismissed");
    assert_eq!(rig.ask.showing(), None);
}

/// A dialog the platform could not close stays as stale; a click on it after the question was withdrawn is ignored.
#[test]
fn a_click_on_a_stale_dialog_is_ignored() {
    let rig = rig();
    rig.dialogs.ignoring_dismiss();
    rig.ask.ask(1, question("a", "q1"));
    let shown = next_dialog(&rig.shown);
    rig.ask.withdraw(1);
    shown.answer(ApprovalAnswer::Approve);
    no_answer(&rig);
}

/// One dialog at a time; it says how many others wait, and its answer applies to the question shown only.
#[test]
fn one_dialog_at_a_time_counts_the_others_and_answers_only_the_one_shown() {
    let rig = rig();
    rig.ask.ask(1, question("a", "q1"));
    let first = next_dialog(&rig.shown);
    rig.ask.ask(2, question("b", "q2"));
    rig.ask.ask(3, question("c", "q3"));
    no_dialog(&rig.shown);

    first.answer(ApprovalAnswer::Approve);
    assert_eq!(next_answer(&rig), (1, Answer::Approve));
    let second = next_dialog(&rig.shown);
    assert_eq!(second.heading, "q2", "oldest first");
    assert!(
        second
            .body
            .ends_with("1 more request is waiting — requests are shown one at a time."),
        "{}",
        second.body
    );
    second.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig), (2, Answer::Deny));
    let third = next_dialog(&rig.shown);
    assert_eq!(third.body, "body of q3 (en)", "nothing else waits");
    third.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig), (3, Answer::Deny));
}

#[test]
fn the_waiting_count_reads_in_the_plural() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.app.set_present(true);
    for id in 1..=3 {
        rig.ask.ask(id, question("a", &format!("q{id}")));
    }
    // The app showed the first, which charged the kind's clock (ADR-0468 d5).
    app_settled(&rig);
    clock.advance(DIALOG_RATE);
    rig.app.set_present(false);
    rig.ask.route_changed();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown
            .body
            .ends_with("2 more requests are waiting — requests are shown one at a time."),
        "{}",
        shown.body
    );
}

/// At most one new dialog per kind per minute; another kind is not held back.
#[test]
fn one_new_dialog_per_kind_per_minute() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.ask.ask(1, question("add", "q1"));
    next_dialog(&rig.shown).answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig).0, 1);

    rig.ask.ask(2, question("add", "q2"));
    no_dialog(&rig.shown);
    rig.ask.ask(3, question("setNetwork", "q3"));
    let other_kind = next_dialog(&rig.shown);
    assert_eq!(
        other_kind.heading, "q3",
        "another kind is not rate-limited by the first"
    );
    other_kind.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig).0, 3);
    no_dialog(&rig.shown);

    clock.advance(DIALOG_RATE);
    rig.ask.route_changed();
    assert_eq!(
        next_dialog(&rig.shown).heading,
        "q2",
        "a minute later the queued one shows"
    );
}

/// No desktop: nothing is tried again this run; questions wait (for the app or their expiry).
#[test]
fn without_a_desktop_questions_wait_and_no_dialog_is_tried_again() {
    let rig = rig();
    rig.dialogs.without_desktop();
    rig.ask.ask(1, question("a", "q1"));
    let deadline = std::time::Instant::now() + PATIENCE;
    while rig.dialogs.asked() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the dialog was never tried"
        );
        std::thread::yield_now();
    }
    rig.ask.ask(2, question("b", "q2"));
    rig.ask.route_changed();
    no_answer(&rig);
    assert_eq!(rig.dialogs.asked(), 1, "no second try after no desktop");
}

#[test]
fn stopping_dismisses_the_open_dialog() {
    let rig = rig();
    rig.ask.ask(1, question("a", "q1"));
    let _shown = next_dialog(&rig.shown);
    rig.ask.stop();
    let deadline = std::time::Instant::now() + PATIENCE;
    while rig.dialogs.dismissed() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the dialog stayed open"
        );
        std::thread::yield_now();
    }
    no_answer(&rig);
}

/// ADR-0372: the dialog speaks the language the shell last set — read when the dialog shows, so a change reaches the next one; the
///   waiting count follows it too.
#[test]
fn a_dialog_speaks_the_language_the_shell_set() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.language.set(Lang::Ko);
    rig.app.set_present(true);
    rig.ask.ask(1, question("a", "q1"));
    rig.ask.ask(2, question("b", "q2"));
    // The app showed the first, which charged its kind's clock (ADR-0468 d5).
    app_settled(&rig);
    clock.advance(DIALOG_RATE);
    rig.app.set_present(false);
    rig.ask.route_changed();
    let shown = next_dialog(&rig.shown);
    assert!(shown.body.starts_with("body of q1 (ko)"), "{}", shown.body);
    assert_eq!(shown.labels[0], "Allow (ko)");
    assert!(shown.body.ends_with("\u{c694}\u{ccad} 1\u{ac74}\u{c774} \u{b354} \u{ae30}\u{b2e4}\u{b9bd}\u{b2c8}\u{b2e4} \u{2014} \u{c694}\u{ccad}\u{c740} \u{d558}\u{b098}\u{c529} \u{bcf4}\u{c5ec} \u{c90d}\u{b2c8}\u{b2e4}."), "{}", shown.body);
    rig.language.set(Lang::En);
    shown.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig).0, 1);

    let next = next_dialog(&rig.shown);
    assert_eq!(next.body, "body of q2 (en)");
}

/// The route change goes through the lock: however the hide and the dialog thread's check interleave, the hidden slot's questions
///   reach the dialog (a lost wake-up would leave them waiting).
#[test]
fn hiding_the_slot_always_reaches_the_dialog() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    for round in 0..50u64 {
        rig.app.set_present(true);
        rig.ask.ask(round, question("a", &format!("q{round}")));
        rig.ask.route_changed();
        rig.app.set_present(false);
        // Each round's question is a new one of the same kind, shown by the last dialog and maybe by the app while it took the
        //   questions (never after: the route is off) — let the rate limit pass.
        clock.advance(DIALOG_RATE);
        rig.ask.route_changed();
        let shown = next_dialog(&rig.shown);
        assert_eq!(shown.heading, format!("q{round}"));
        rig.ask.withdraw(round);
        let deadline = std::time::Instant::now() + PATIENCE;
        while rig.ask.showing().is_some() {
            assert!(std::time::Instant::now() < deadline, "the dialog stayed");
            std::thread::yield_now();
        }
    }
}

/// A click that lands just before the stop is not handed on — nothing is applied while the daemon shuts down.
#[test]
fn an_answer_after_stop_is_not_handed_on() {
    let rig = rig();
    rig.dialogs.ignoring_dismiss();
    rig.ask.ask(1, question("a", "q1"));
    let shown = next_dialog(&rig.shown);
    let ask = rig.ask.clone();
    let stopping = std::thread::spawn(move || ask.stop());
    // The stop is under way (it set the flag before it waits), then the user clicks.
    let deadline = std::time::Instant::now() + PATIENCE;
    while !rig.ask.is_stopping() {
        assert!(std::time::Instant::now() < deadline, "stop never began");
        std::thread::yield_now();
    }
    shown.answer(ApprovalAnswer::Approve);
    stopping.join().unwrap();
    no_answer(&rig);
}

/// ADR-0346 d5: a dialog that keeps failing to show is retried each minute, warned about once, and the flag clears when one shows.
#[test]
fn a_dialog_that_keeps_failing_is_retried_and_warned_once() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.dialogs.failing(2);
    rig.ask.ask(1, question("a", "q1"));
    let deadline = std::time::Instant::now() + PATIENCE;
    while rig.dialogs.asked() < 1 || !rig.ask.is_failing() {
        assert!(std::time::Instant::now() < deadline, "never tried");
        std::thread::yield_now();
    }
    no_dialog(&rig.shown);
    clock.advance(DIALOG_RATE);
    rig.ask.route_changed();
    while rig.dialogs.asked() < 2 {
        assert!(std::time::Instant::now() < deadline, "not retried");
        std::thread::yield_now();
    }
    assert!(rig.ask.is_failing(), "still failing — no second warning");
    clock.advance(DIALOG_RATE);
    rig.ask.route_changed();
    let shown = next_dialog(&rig.shown);
    shown.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig), (1, Answer::Deny));
    assert!(
        !rig.ask.is_failing(),
        "a dialog showed — the next failure warns again"
    );
}

/// ADR-0410: no backstop — while the app takes the questions, one nobody answers there still never opens a dialog; closing the
///   last slot sends it to the dialog.
#[test]
fn a_question_left_unanswered_in_the_app_waits_there() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.app.set_present(true);
    rig.ask.ask(1, question("a", "q1"));
    no_dialog(&rig.shown);
    // The app showed it before the clock moves (its showing charged the kind's clock).
    app_settled(&rig);

    clock.advance(DIALOG_RATE * 10);
    rig.ask.route_changed();
    no_dialog(&rig.shown);

    rig.app.set_present(false);
    rig.ask.route_changed();
    assert_eq!(next_dialog(&rig.shown).heading, "q1");
}

// ── the app route's own pick (ADR-0468 d3) ──

/// No desktop ends the dialog for the run, not the app: with the route on the app a question is still shown there.
#[test]
fn without_a_desktop_the_app_still_shows_a_question() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.dialogs.without_desktop();
    rig.ask.ask(1, question("a", "q1"));
    eventually("the dialog found no desktop", || {
        rig.dialogs.asked() == 1 && rig.ask.dialog_settled()
    });
    attach(&rig);
    rig.ask.ask(2, question("b", "q2"));
    app_settled(&rig);
    assert_eq!(
        rig.ask.app_showing(),
        Some(1),
        "the dialog's try holds nothing back here"
    );
    assert_eq!(rig.dialogs.asked(), 1, "no dialog is tried again");
}

/// The app picker does not wait for the dialog thread: while a dialog blocks on one question, a question asked on the app route is
///   shown there — and never the one the dialog shows, even once its kind's clock allows it.
#[test]
fn while_a_dialog_blocks_the_app_shows_other_questions_never_the_dialogs() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.ask.ask(1, question("a", "q1"));
    let _dialog = next_dialog(&rig.shown);
    attach(&rig);
    rig.ask.ask(2, question("b", "q2"));
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(2));
    assert_eq!(rig.ask.showing(), Some(1), "the dialog still blocks");

    rig.ask.withdraw(2);
    clock.advance(DIALOG_RATE);
    rig.ask.ask(3, question("c", "q3"));
    app_settled(&rig);
    assert_eq!(
        rig.ask.app_showing(),
        Some(3),
        "q1 is older and its kind's clock allows it, but its dialog shows it"
    );
}

/// The app picker's own timer shows the next question when the pause after a set is up — with no other wake-up, while the dialog
///   thread blocks in a dialog.
#[test]
fn the_app_pickers_timer_shows_the_next_question_while_a_dialog_blocks() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.ask.ask(1, question("a", "q1"));
    let _dialog = next_dialog(&rig.shown);
    attach(&rig);
    rig.ask.ask(2, question("b", "q2"));
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(2));
    rig.ask.withdraw(2);
    rig.ask.ask(3, question("b", "q3"));
    app_settled(&rig);
    assert_eq!(
        rig.ask.app_showing(),
        None,
        "the set before it ended under a minute ago"
    );
    assert_eq!(clock.sleepers(), 1, "the picker's timer is armed");

    clock.advance(AGENT_PAUSE);
    eventually("the timer showed the next question", || {
        rig.ask.app_showing() == Some(3)
    });
    assert_eq!(rig.ask.showing(), Some(1), "the dialog thread still blocks");
}

/// A [`ManualClock`] that counts the timers made on it — tells a timer kept across a wake-up from one dropped and made again.
#[derive(Default)]
struct CountingClock {
    inner: ManualClock,
    sleeps: AtomicUsize,
}

impl CountingClock {
    fn sleeps(&self) -> usize {
        self.sleeps.load(Ordering::SeqCst)
    }
}

impl Clock for CountingClock {
    fn now(&self) -> Instant {
        self.inner.now()
    }

    fn sleep(&self, d: Duration) -> futures_util::future::BoxFuture<'static, ()> {
        self.sleeps.fetch_add(1, Ordering::SeqCst);
        self.inner.sleep(d)
    }
}

/// Two changes that land before the woken app picker runs leave it a wake-up its next pass already covered: that pass's rate timer
///   stays armed, so a test that saw the pass done may move the clock past the deadline. The picker runs on a runtime this test drives,
///   so both changes land before it runs.
#[test]
fn a_wake_up_the_app_pickers_pass_already_covered_keeps_its_rate_timer() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the test runtime starts");
    let settle = || runtime.block_on(engram_dashboard_transport::testing::settle());
    let clock = Arc::new(CountingClock::default());
    let rig = rig_on(clock.clone(), runtime.handle());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    settle();
    assert_eq!(rig.ask.app_showing(), Some(1));
    rig.ask.withdraw(1);
    rig.ask.ask(2, question("a", "q2"));
    settle();
    assert_eq!(
        rig.ask.app_showing(),
        None,
        "the set before it ended under a minute ago"
    );
    let sleeps = clock.sleeps();

    // Neither changes the pick; the first wakes the waiting picker, the second finds it woken and leaves a permit.
    rig.ask.route_changed();
    rig.ask.route_changed();
    settle();
    assert!(rig.ask.app_settled());
    assert_eq!(
        clock.sleeps(),
        sleeps + 1,
        "one pass covered both changes and its timer was kept, not dropped and made again"
    );
    assert_eq!(clock.inner.sleepers(), 1, "the picker's timer is armed");

    clock.inner.advance(AGENT_PAUSE);
    settle();
    assert_eq!(
        rig.ask.app_showing(),
        Some(2),
        "the timer showed the next question"
    );
}

/// Handoff: the app arrives while a dialog shows a question, and that dialog ends without an answer (no desktop, or an error) — the
///   question becomes the app's at once: the dialog's clock does not count there (ADR-0586 d7).
#[test]
fn a_question_whose_dialog_ends_unanswered_goes_to_the_app_at_once() {
    for ending in ["no desktop", "an error"] {
        let clock = Arc::new(ManualClock::new());
        let rig = rig_with(clock.clone());
        rig.ask.ask(1, question("a", "q1"));
        let dialog = next_dialog(&rig.shown);
        attach(&rig);
        app_settled(&rig);
        assert_eq!(
            rig.ask.app_showing(),
            None,
            "{ending}: the dialog's question is not the app's"
        );

        match ending {
            "no desktop" => dialog.answer(ApprovalAnswer::NoDesktop),
            _ => dialog.fail(),
        }
        eventually("the dialog ended", || rig.ask.showing().is_none());
        app_settled(&rig);
        assert_eq!(rig.ask.app_showing(), Some(1), "{ending}");
        no_answer(&rig);
    }
}

/// ADR-0468 d3: the shown-set callback rings on every change of the app-shown question — shown, shown by the timer, withdrawn
///   (answered in the app), released with the route — and not on a pass that changes nothing shown.
#[test]
fn the_shown_set_callback_rings_when_the_app_shown_question_changes() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    app_settled(&rig);
    assert_eq!(
        (rig.ask.app_showing(), rig.shown_set()),
        (Some(1), 1),
        "shown"
    );

    rig.ask.ask(2, question("a", "q2"));
    app_settled(&rig);
    assert_eq!(
        rig.shown_set(),
        1,
        "a question held back changes nothing shown"
    );

    rig.ask.withdraw(1);
    app_settled(&rig);
    assert_eq!(
        (rig.ask.app_showing(), rig.shown_set()),
        (None, 2),
        "withdrawn; q2 came after the set began"
    );

    clock.advance(AGENT_PAUSE);
    // The timer's pass counts no wake-up, so `app_settled` cannot mark it done — the callback itself is waited for.
    eventually("the callback rang for the timer's pick", || {
        rig.shown_set() == 3
    });
    assert_eq!(rig.ask.app_showing(), Some(2), "shown by the timer");

    detach(&rig);
    app_settled(&rig);
    assert_eq!(
        (rig.ask.app_showing(), rig.shown_set()),
        (None, 4),
        "released with the route"
    );
}

/// One app slot: a second question waits while the first is shown; it is shown once the first is withdrawn.
#[test]
fn the_app_shows_one_question_at_a_time() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    // Both are open before the app picker's first pick: it reads the route as off until then (the dialog thread reads it on).
    rig.app.gone_for_the_app_picker(true);
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    rig.ask.ask(2, question("b", "q2"));
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), None);
    rig.app.gone_for_the_app_picker(false);
    rig.ask.route_changed();
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(1), "oldest first");
    // Another pass over the same state keeps the shown one.
    rig.ask.route_changed();
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(1), "the slot stays occupied");

    rig.ask.withdraw(1);
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(2));
}

/// ADR-0468 d5: the question the app showed reaches the OS dialog after the route drops only when its kind's clock allows — a minute
///   after the app showed it.
#[test]
fn a_question_the_app_showed_reaches_the_dialog_a_minute_after_that_showing() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(1));

    detach(&rig);
    settled(&rig);
    assert_eq!(rig.dialogs.asked(), 0, "its kind was shown a moment ago");
    clock.advance(DIALOG_RATE - Duration::from_secs(1));
    rig.ask.route_changed();
    settled(&rig);
    assert_eq!(rig.dialogs.asked(), 0, "a second before its minute is up");

    clock.advance(Duration::from_secs(1));
    rig.ask.route_changed();
    assert_eq!(next_dialog(&rig.shown).heading, "q1");
}

/// A route flap: off long enough for the dialog thread to take the question the app shows, back on before the app picker's next pass —
///   the dialog thread's pick takes it out of the app slot (no popup while its dialog is open), and the app picker's pass keeps it out.
#[test]
fn the_app_gives_up_its_question_when_a_dialog_takes_it_on_a_route_flap() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    app_settled(&rig);
    assert_eq!(rig.ask.app_showing(), Some(1));

    clock.advance(DIALOG_RATE);
    rig.app.gone_for_the_dialog(true);
    rig.ask.route_changed();
    let dialog = next_dialog(&rig.shown);
    assert_eq!(dialog.heading, "q1", "the dialog took the app's question");
    // A pass that reads the route on, with the dialog showing it.
    rig.ask.route_changed();
    app_settled(&rig);
    assert_eq!(rig.ask.showing(), Some(1));
    assert_eq!(
        rig.ask.app_showing(),
        None,
        "the app does not show what a dialog shows"
    );
}

/// ADR-0468 d3: a dialog that takes the question the app shows takes it out of the app slot in the same step and rings the shown-set
///   callback itself — the app picker is held across the handoff, so no pass of it clears the slot.
#[test]
fn a_dialog_taking_the_apps_question_clears_the_app_slot_while_the_app_picker_is_held() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    let (reached_tx, reached) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *rig.shown_hold.lock().unwrap() = Some((reached_tx, release_rx));
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    reached
        .recv_timeout(PATIENCE)
        .expect("the app picker showed q1 and is held in its callback");
    assert_eq!(rig.ask.app_showing(), Some(1));

    clock.advance(DIALOG_RATE);
    rig.app.gone_for_the_dialog(true);
    rig.ask.route_changed();
    let dialog = next_dialog(&rig.shown);
    assert_eq!(dialog.heading, "q1", "the dialog took the app's question");
    assert_eq!(
        rig.ask.app_showing(),
        None,
        "not the popup while its dialog shows"
    );
    assert_eq!(
        rig.shown_set(),
        2,
        "the dialog thread rang the callback before it showed the dialog"
    );
    release.send(()).unwrap();
}

/// The shown-set callback runs outside the seam's lock: a callback that reads the seam (`app_showing` takes the lock) gets its answer
///   instead of blocking the picker. A regression fails the bounded wait; the seam is then left as it is, never stopped (a stop would
///   wait on the stuck lock).
#[test]
fn the_shown_set_callback_may_read_the_seam() {
    let (dialogs, _shown) = FakeDialogs::new();
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let seam: Arc<std::sync::OnceLock<AskUser>> = Arc::new(std::sync::OnceLock::new());
    let (tx, seen) = mpsc::channel();
    let tx = Mutex::new(tx);
    // Weak: the seam owns this callback, so a strong reference would keep both alive after the stop.
    let reader = Arc::downgrade(&seam);
    let ask = AskUser::start(
        dialogs,
        app,
        Arc::new(FakeLanguage::default()),
        Arc::new(ManualClock::new()),
        &runtime(),
        Box::new(|_, _| {}),
        Box::new(move || {
            if let Some(ask) = reader
                .upgrade()
                .as_deref()
                .and_then(std::sync::OnceLock::get)
            {
                let _ = tx.lock().unwrap().send(ask.app_showing());
            }
        }),
    );
    let _ = seam.set(ask.clone());
    ask.ask(1, question("a", "q1"));
    assert_eq!(
        seen.recv_timeout(PATIENCE),
        Ok(Some(1)),
        "the callback read the seam"
    );
    ask.stop();
}

// ── the app's sets and pause, and the dialog that only tells (ADR-0586 d6 – d8) ──

/// A question no agent can make.
fn system(kind: &'static str, heading: &str) -> Question {
    Question {
        by_agent: false,
        ..question(kind, heading)
    }
}

/// A question whose dialog only says where to answer it.
fn telling(kind: &'static str, heading: &str) -> Question {
    let mut question = Question {
        dialog_only_tells: true,
        ..system(kind, heading)
    };
    question.en.approve = None;
    question.en.third = None;
    question.en.deny = "OK".to_string();
    question
}

fn showing(rig: &Rig) -> Option<QuestionId> {
    app_settled(rig);
    rig.ask.app_showing()
}

/// The questions open when one comes up follow each other at once, whatever their kinds; nothing is added; then none for the pause, of any kind.
#[test]
fn a_set_is_what_waited_when_it_began_and_a_pause_follows_it() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.app.gone_for_the_app_picker(true);
    attach(&rig);
    for (id, kind) in [(1, "a"), (2, "a"), (3, "b")] {
        rig.ask.ask(id, question(kind, "q"));
    }
    rig.app.gone_for_the_app_picker(false);
    rig.ask.route_changed();
    assert_eq!(showing(&rig), Some(1));
    rig.ask.ask(4, question("c", "late"));
    for next in [Some(2), Some(3), None] {
        rig.ask.withdraw(next.map_or(3, |id| id - 1));
        assert_eq!(showing(&rig), next);
    }
    rig.ask.ask(5, question("d", "of a kind never shown"));
    clock.advance(AGENT_PAUSE - Duration::from_secs(1));
    rig.ask.route_changed();
    assert_eq!(showing(&rig), None, "a second before the pause is up");
    clock.advance(Duration::from_secs(1));
    eventually("the next set begins", || rig.ask.app_showing() == Some(4));
    rig.ask.withdraw(4);
    assert_eq!(showing(&rig), Some(5), "of that set");
}

/// A question no agent can make waits for the slot only: it comes up in the pause, and in a set at its turn, and begins no pause itself.
#[test]
fn a_system_question_waits_for_no_set_and_no_pause() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    assert_eq!(showing(&rig), Some(1));
    rig.ask.ask(2, question("a", "q2"));
    rig.ask.ask(3, system("s", "q3"));
    assert_eq!(showing(&rig), Some(1), "one at a time");
    rig.ask.withdraw(1);
    assert_eq!(showing(&rig), Some(3), "in the pause");
    rig.ask.withdraw(3);
    assert_eq!(showing(&rig), None);
    rig.ask.ask(4, system("s", "q4"));
    assert_eq!(
        showing(&rig),
        Some(4),
        "at once, though its kind was just shown"
    );
    clock.advance(AGENT_PAUSE);
    rig.ask.withdraw(4);
    assert_eq!(showing(&rig), Some(2), "a system question begins no pause");
}

/// A question taken back unanswered begins no pause; one of the set answered before it does.
#[test]
fn a_recall_begins_no_pause() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    assert_eq!(showing(&rig), Some(1));
    rig.ask.recall(1);
    assert_eq!(showing(&rig), None);
    rig.ask.ask(2, question("a", "q1 again"));
    assert_eq!(showing(&rig), Some(2), "at once");
    rig.ask.withdraw(2);
    rig.ask.ask(3, question("a", "q3"));
    rig.ask.recall(3);
    rig.ask.ask(4, question("a", "q3 again"));
    assert_eq!(showing(&rig), None, "the pause of the answer before");
    let rig = rig_with(clock);
    rig.ask.ask(1, question("a", "q1"));
    let _dialog = next_dialog(&rig.shown);
    rig.ask.recall(1);
    eventually("its dialog is dismissed", || rig.dialogs.dismissed() == 1);
    no_answer(&rig);
}

/// The pause is kept over a route change; a set is not, so what it left waits with the rest.
#[test]
fn a_route_change_ends_the_set_and_not_the_pause() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.dialogs.without_desktop();
    rig.ask.ask(1, question("a", "q1"));
    rig.ask.ask(2, question("b", "q2"));
    attach(&rig);
    assert_eq!(showing(&rig), Some(1));
    rig.ask.withdraw(1);
    assert_eq!(showing(&rig), Some(2));
    detach(&rig);
    assert_eq!(showing(&rig), None);
    attach(&rig);
    assert_eq!(showing(&rig), None);
    clock.advance(AGENT_PAUSE);
    eventually("the pause is up", || rig.ask.app_showing() == Some(2));
}

/// A question of the set that a dialog took on a route flap and that is answered there does not keep the set running: later ones come up.
#[test]
fn a_question_answered_in_a_dialog_leaves_the_set() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    attach(&rig);
    rig.ask.ask(1, question("a", "q1"));
    assert_eq!(showing(&rig), Some(1));
    clock.advance(DIALOG_RATE);
    rig.app.gone_for_the_dialog(true);
    rig.ask.route_changed();
    let dialog = next_dialog(&rig.shown);
    rig.app.gone_for_the_dialog(false);
    dialog.answer(ApprovalAnswer::Deny);
    assert_eq!(next_answer(&rig), (1, Answer::Deny));
    rig.ask.ask(2, question("b", "q2"));
    assert_eq!(showing(&rig), Some(2));
}

/// The dialog that only tells: one button and its own sentence, whatever else waits; however it is closed, nothing is answered, the question
///   stays open, and no dialog comes for its kind again — under another id either. Other kinds go on.
#[test]
fn a_dialog_that_only_tells_answers_nothing_and_comes_once() {
    for closing in [
        ApprovalAnswer::Deny,
        ApprovalAnswer::Closed,
        ApprovalAnswer::Approve,
        ApprovalAnswer::Third,
    ] {
        let clock = Arc::new(ManualClock::new());
        let rig = rig_with(clock.clone());
        // Both open before the dialog picks.
        attach(&rig);
        rig.ask.ask(1, telling("list", "q1"));
        rig.ask.ask(2, question("b", "q2"));
        assert_eq!(showing(&rig), Some(1));
        clock.advance(DIALOG_RATE);
        detach(&rig);
        let told = next_dialog(&rig.shown);
        assert_eq!(told.labels, ["OK"]);
        assert_eq!(told.body, "body of q1 (en)", "no count of the others");
        told.answer(closing);
        let next = next_dialog(&rig.shown);
        assert_eq!(next.heading, "q2");
        assert_eq!(next.body, "body of q2 (en)", "the told one is not to come");
        next.answer(ApprovalAnswer::Deny);
        assert_eq!(next_answer(&rig), (2, Answer::Deny), "the only answer");
        rig.ask.withdraw(1);
        rig.ask.ask(3, telling("list", "q3"));
        clock.advance(DIALOG_RATE * 10);
        rig.ask.route_changed();
        settled(&rig);
        assert_eq!(rig.dialogs.asked(), 2, "not for this kind again");
        attach(&rig);
        assert_eq!(showing(&rig), Some(3), "open for the app, at once");
    }
}

/// The app that takes the questions dismisses a dialog that only tells — it can come again when the app goes without an answer — and leaves one
///   that takes an answer.
#[test]
fn the_app_dismisses_only_a_dialog_that_only_tells() {
    let clock = Arc::new(ManualClock::new());
    let rig = rig_with(clock.clone());
    rig.ask.ask(1, telling("list", "q1"));
    let _told = next_dialog(&rig.shown);
    attach(&rig);
    eventually("it was dismissed", || rig.dialogs.dismissed() == 1);
    assert_eq!(showing(&rig), Some(1));
    clock.advance(DIALOG_RATE);
    detach(&rig);
    assert_eq!(next_dialog(&rig.shown).heading, "q1");

    let rig = rig_with(clock);
    rig.ask.ask(1, system("adopt", "q1"));
    let dialog = next_dialog(&rig.shown);
    attach(&rig);
    app_settled(&rig);
    assert_eq!(rig.ask.showing(), Some(1), "it stays");
    dialog.answer(ApprovalAnswer::Approve);
    assert_eq!(next_answer(&rig), (1, Answer::Approve));
    assert_eq!(rig.dialogs.dismissed(), 0);
}
