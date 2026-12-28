use super::*;

use std::sync::mpsc::channel;
use std::sync::Barrier;

const SMALL: Marks = Marks {
    high_bytes: 100,
    low_bytes: 20,
    high_frames: 10,
    low_frames: 2,
};

/// The line that makes the default shell write `file` out once.
pub(crate) fn show_file(file: &std::path::Path) -> String {
    let path = file.display();
    if cfg!(windows) {
        format!("type \"{path}\"\r\n")
    } else {
        format!("cat '{path}'\n")
    }
}

type Heard = Arc<Mutex<Vec<(u64, bool)>>>;

fn heard_backlog(marks: Marks) -> (Arc<OutputBacklog>, Heard) {
    let backlog = OutputBacklog::new(marks);
    let heard = Heard::default();
    let log = heard.clone();
    backlog.report_to(move |step, behind| log.lock().unwrap().push((step, behind)));
    (backlog, heard)
}

fn heard(log: &Heard) -> Vec<(u64, bool)> {
    log.lock().unwrap().clone()
}

/// What the gate makes of the reports: the one with the highest step counts, whatever order they arrive in.
fn latest(log: &Heard) -> Option<(u64, bool)> {
    heard(log).into_iter().max()
}

#[test]
fn a_frame_is_counted_until_its_permit_drops() {
    let backlog = OutputBacklog::new(SMALL);
    let first = backlog.count(7);
    let second = backlog.count(5);
    assert_eq!(backlog.counted(), (12, 2));
    drop(first);
    assert_eq!(backlog.counted(), (5, 1));
    drop(second);
    assert_eq!(backlog.counted(), (0, 0));
}

#[test]
fn bytes_alone_turn_it_behind_past_the_high_mark_and_free_at_exactly_the_low_mark() {
    let (backlog, log) = heard_backlog(SMALL);
    let stays = backlog.count(20);
    let goes = backlog.count(80);
    assert_eq!(heard(&log), [], "at the high mark it is not behind yet");
    let one = backlog.count(1);
    assert_eq!(heard(&log), [(1, true)]);
    drop(goes);
    assert_eq!(heard(&log), [(1, true)], "21 bytes are above the low mark");
    drop(one);
    assert_eq!(heard(&log), [(1, true), (2, false)], "20 bytes are at it");
    drop(stays);
    assert_eq!(heard(&log).len(), 2, "free is said once");
}

#[test]
fn frames_alone_turn_it_behind_past_the_high_mark_and_free_at_exactly_the_low_mark() {
    let (backlog, log) = heard_backlog(SMALL);
    let mut permits: Vec<_> = (0..10).map(|_| backlog.count(1)).collect();
    assert_eq!(heard(&log), [], "at the high mark it is not behind yet");
    permits.push(backlog.count(1));
    assert_eq!(heard(&log), [(1, true)]);
    permits.truncate(3);
    assert_eq!(heard(&log), [(1, true)], "3 frames are above the low mark");
    permits.truncate(2);
    assert_eq!(heard(&log), [(1, true), (2, false)], "2 frames are at it");
}

#[test]
fn it_stays_behind_until_both_measures_are_low() {
    let (backlog, log) = heard_backlog(SMALL);
    let big = backlog.count(101);
    let small: Vec<_> = (0..3).map(|_| backlog.count(1)).collect();
    drop(big);
    assert_eq!(heard(&log), [(1, true)], "3 bytes, but still 3 frames");
    drop(small);
    assert_eq!(heard(&log), [(1, true), (2, false)]);

    let small: Vec<_> = (0..11).map(|_| backlog.count(1)).collect();
    let big = backlog.count(50);
    drop(small);
    assert_eq!(
        heard(&log).last(),
        Some(&(3, true)),
        "1 frame, but 50 bytes"
    );
    drop(big);
    assert_eq!(heard(&log).last(), Some(&(4, false)));
}

/// The report runs with the lock released — a report that looks back at the backlog would hang otherwise.
#[test]
fn the_lock_is_free_while_a_transition_is_reported() {
    let backlog = OutputBacklog::new(SMALL);
    let looked_at = Arc::downgrade(&backlog);
    let (tx, rx) = channel();
    backlog.report_to(move |_, _| {
        let backlog = looked_at.upgrade().expect("the caller holds it");
        let _ = tx.send(backlog.state.try_lock().is_ok());
    });
    drop(backlog.count(101));
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, true]);
}

/// The writer drains to zero while the pump is turning the latch. Whatever way the two fall, the report with the last step says free.
#[test]
fn a_drain_to_zero_that_races_the_latch_never_leaves_it_behind() {
    const ROUNDS: usize = 2_000;
    let (backlog, log) = heard_backlog(SMALL);
    let (tx, rx) = channel::<BacklogPermit>();
    let turn = Arc::new(Barrier::new(2));
    let writer = std::thread::spawn({
        let turn = turn.clone();
        move || {
            for _ in 0..ROUNDS {
                let first = rx.recv().expect("the first frame");
                turn.wait();
                drop(first);
                drop(rx.recv().expect("the second frame"));
                turn.wait();
            }
        }
    });
    for round in 0..ROUNDS {
        tx.send(backlog.count(100)).unwrap();
        turn.wait();
        tx.send(backlog.count(21)).unwrap();
        turn.wait();
        assert_eq!(backlog.counted(), (0, 0), "round {round}");
        assert!(
            !latest(&log).is_some_and(|(_, behind)| behind),
            "round {round}: nothing is queued and it is still behind: {:?}",
            latest(&log)
        );
    }
    writer.join().unwrap();
    let mut heard = heard(&log);
    heard.sort_unstable();
    for (at, (step, behind)) in heard.iter().enumerate() {
        assert_eq!(*step, at as u64 + 1, "a step is missing or doubled");
        assert_eq!(*behind, at % 2 == 0, "step {step} does not alternate");
    }
}

#[test]
fn a_poisoned_lock_is_taken_as_it_is_and_the_drop_does_not_panic() {
    let (backlog, log) = heard_backlog(SMALL);
    let permit = backlog.count(101);
    let poisoned = backlog.clone();
    let _ = std::thread::spawn(move || {
        let _held = poisoned.state.lock().unwrap();
        panic!("test - poison the backlog");
    })
    .join();
    assert!(backlog.state.is_poisoned(), "premise");
    drop(permit);
    assert_eq!(backlog.counted(), (0, 0));
    assert_eq!(heard(&log), [(1, true), (2, false)]);
}

/// The measurement behind [`MARKS`] — a real terminal agent that writes without end against a client that reads as fast as
///   it can, 10 s per setting, one after the other. Prints throughput and pauses per second; the smallest marks that lose no more than a
///   few percent are the ones to keep.
///
/// Run by hand, in release and with nothing else running:
///   `cargo test --release -p engram-dashboard-daemon --lib measure_the_marks -- --ignored --nocapture`
// ADR-0562
#[ignore = "a load measurement of 30 s, run by hand"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn measure_the_marks_of_a_paused_terminal() {
    use crate::agent_conn::FrameOutputSink;
    use crate::link::server::tests::{live_link, next_data};
    use engram_dashboard_agent::profile::{AgentLaunch, AgentProfile, SpawnMode};
    use engram_dashboard_agent::types::InputOrigin;
    use std::time::Duration;
    use tokio_tungstenite::tungstenite::Message;

    const SPAN: Duration = Duration::from_secs(10);
    const WARM_UP_LIMIT: Duration = Duration::from_secs(10);
    let text = std::env::temp_dir().join(format!("engram-marks-{}.txt", uuid::Uuid::new_v4()));
    std::fs::write(
        &text,
        format!("{}\r\n", "0123456789abcdef".repeat(6)).repeat(10_000),
    )
    .unwrap();
    let agents = crate::start_test_server().await.unwrap();

    for (name, numerator) in [("half", 1), ("trial", 2), ("double", 4)] {
        let of = |mark: usize| mark * numerator / 2;
        let marks = Marks {
            high_bytes: of(MARKS.high_bytes),
            low_bytes: of(MARKS.low_bytes),
            high_frames: of(MARKS.high_frames),
            low_frames: of(MARKS.low_frames),
        };
        let (mut client, frames, link) = live_link().await;
        let within = Duration::from_secs(10);

        let profile = AgentProfile::new(
            "marks".into(),
            AgentLaunch::Program {
                program: engram_dashboard_platform::shell::default_shell().into(),
                args: vec![],
            },
            std::env::temp_dir(),
            vec![],
            false,
        );
        agents
            .manager
            .spawn_agent(&profile, SpawnMode::Fresh)
            .expect("spawn")
            .into_started()
            .expect("this call really launches");
        let sink = Arc::new(FrameOutputSink::with_marks(frames, marks));
        agents.manager.subscribe(profile.id, sink.clone()).unwrap();
        let path = text.display();
        let endless = if cfg!(windows) {
            format!("for /L %i in (1,0,2) do @type \"{path}\"\r\n")
        } else {
            format!("while :; do cat '{path}'; done\n")
        };
        agents
            .manager
            .write_stdin(profile.id, endless.as_bytes(), InputOrigin::User)
            .unwrap();

        // The start of the shell is left out; a shell that never gets going fails here instead of running on.
        let warm_up = std::time::Instant::now();
        while sink.backlog().steps() == 0 && sink.backlog().counted().0 < 4_096 {
            assert!(
                warm_up.elapsed() < WARM_UP_LIMIT,
                "{name}: no backlog built up within {WARM_UP_LIMIT:?} - the writer is slower than the client"
            );
            next_data(&mut client, within)
                .await
                .expect("the link lives");
        }
        let (start, first_step) = (std::time::Instant::now(), sink.backlog().steps());
        let (mut bytes, mut frames) = (0, 0u64);
        while start.elapsed() < SPAN {
            match next_data(&mut client, within).await {
                Some(Message::Binary(b)) => bytes += b.len(),
                other => panic!("must be binary: {other:?}"),
            }
            frames += 1;
        }
        let seconds = start.elapsed().as_secs_f64();
        eprintln!(
            "{name}: {:.2} MB/s, {:.0} frames/s, {:.1} pauses/s",
            bytes as f64 / 1e6 / seconds,
            frames as f64 / seconds,
            (sink.backlog().steps() - first_step) as f64 / 2.0 / seconds,
        );
        agents.manager.kill_agent(profile.id).unwrap();
        drop(client);
        link.await.unwrap();
    }
    agents.shutdown().await;
    std::fs::remove_file(text).unwrap();
}
