//! Unit tests of [`super`] — the admission, the record classification and the token count without a link. The start entry on a
//!   link (serialization, attach, retries, cause) is tested with the driver's harness (`connection/tests.rs` 「the one start」).

use super::*;

use std::sync::mpsc;

use engram_dashboard_protocol::PROTOCOL_VERSION;
use engram_dashboard_transport::testing::ManualClock;

use crate::daemon_client::link::test_log::capture;

const OURS: ProcessIdentity = ProcessIdentity {
    pid: 4242,
    start_time: 777,
};

fn record(pid: u32, start_time: u64) -> RecordRead {
    RecordRead::Bytes(
        DaemonInfo {
            pid,
            host: "127.0.0.1".into(),
            port: 5123,
            protocol_version: PROTOCOL_VERSION,
            start_time,
            owner_account: String::new(),
        }
        .to_json_pretty()
        .unwrap(),
    )
}

// ADR-0445 — Quit's reading of `daemon.json` for one spawned identity.
#[test]
fn a_record_names_our_daemon_only_by_its_pid_and_start_time_or_a_zero_start_time() {
    let cases = [
        (
            record(OURS.pid, OURS.start_time),
            RecordVerdict::NamesIt,
            "our pid and start time",
        ),
        (
            record(OURS.pid, 0),
            RecordVerdict::NamesIt,
            "our pid, start time 0 — published by that daemon",
        ),
        (
            record(OURS.pid, OURS.start_time + 1),
            RecordVerdict::DoesNotName,
            "a stale record of a reused pid",
        ),
        (
            record(OURS.pid + 1, OURS.start_time),
            RecordVerdict::DoesNotName,
            "another daemon",
        ),
        (RecordRead::Absent, RecordVerdict::DoesNotName, "no file"),
        (
            RecordRead::Bytes(Vec::new()),
            RecordVerdict::DoesNotName,
            "an empty file",
        ),
        (
            RecordRead::Bytes(br#"{"pid":4242,"host":"#.to_vec()),
            RecordVerdict::DoesNotName,
            "a partial write",
        ),
        (
            RecordRead::Busy,
            RecordVerdict::Unreadable,
            "a sharing violation (a third party)",
        ),
        (
            RecordRead::Failed("access denied".into()),
            RecordVerdict::Unreadable,
            "a real I/O error",
        ),
    ];
    for (read, verdict, what) in cases {
        assert_eq!(classify_record(&read, OURS), verdict, "{what}");
    }
}

struct Processes {
    gone: Vec<u32>,
}

impl TargetProcess for Processes {
    fn presence(&self, pid: u32, _start_time: u64) -> Presence {
        if self.gone.contains(&pid) {
            Presence::Gone
        } else {
            Presence::Alive
        }
    }

    fn terminate_if_same(&self, _pid: u32, _start_time: u64) -> std::io::Result<bool> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// A runtime that runs only while the test drives it, and an admission on it with a manual clock.
fn admission() -> (tokio::runtime::Runtime, ManualClock, Arc<LaunchAdmission>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let clock = ManualClock::new();
    let admission = Arc::new(LaunchAdmission::new(rt.handle().clone(), clock.handle()));
    (rt, clock, admission)
}

fn launch_with(
    admission: &LaunchAdmission,
    answer: Result<Option<ProcessIdentity>, DiscoveryError>,
) -> (Result<Option<ProcessIdentity>, DiscoveryError>, usize) {
    let mut calls = 0;
    let mut answer = Some(answer);
    let result = admission.launch(&mut || {
        calls += 1;
        answer.take().expect("one call")
    });
    (result, calls)
}

#[test]
fn an_admitted_launch_records_its_identity_and_a_launch_without_one_records_nothing() {
    let (_rt, _clock, admission) = admission();
    let (spawned, calls) = launch_with(&admission, Ok(Some(OURS)));
    assert_eq!((spawned.unwrap(), calls), (Some(OURS), 1));
    let (none, _) = launch_with(&admission, Ok(None));
    assert_eq!(none.unwrap(), None);
    let (failed, _) = launch_with(&admission, Err(DiscoveryError::SpawnFailed { rv: 9 }));
    assert!(failed.is_err());
    assert_eq!(
        admission.unpublished(),
        [OURS],
        "\"none\" and failures are never kill targets"
    );
    assert_eq!(admission.close(), 0, "every call counted down");
}

#[test]
fn a_closed_admission_refuses_without_calling_the_launch() {
    let (_rt, _clock, admission) = admission();
    admission.close();
    let (refused, calls) = launch_with(&admission, Ok(Some(OURS)));
    assert!(
        matches!(refused, Err(DiscoveryError::LaunchClosed)),
        "{refused:?}"
    );
    assert_eq!(calls, 0);
    assert!(admission.unpublished().is_empty());
}

// The count drops only after the identity is recorded, so a Quit that waited sees the identity.
#[test]
fn a_launch_in_flight_is_counted_until_its_identity_is_recorded() {
    let (_rt, _clock, admission) = admission();
    let (began_tx, began) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let launching = {
        let admission = admission.clone();
        std::thread::spawn(move || {
            admission.launch(&mut || {
                began_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(Some(OURS))
            })
        })
    };
    began.recv().unwrap();
    assert_eq!(admission.close(), 1, "one call in flight");
    let quit = {
        let admission = admission.clone();
        std::thread::spawn(move || {
            admission.wait_launches_ended();
            admission.unpublished()
        })
    };
    std::thread::sleep(Duration::from_millis(20));
    assert!(!quit.is_finished(), "Quit waits for the call");
    release.send(()).unwrap();
    assert_eq!(quit.join().unwrap(), [OURS]);
    assert_eq!(launching.join().unwrap().unwrap(), Some(OURS));
}

#[test]
fn a_spawned_identity_leaves_the_list_when_the_record_names_it_or_its_process_is_gone() {
    let (_rt, _clock, admission) = admission();
    let other = ProcessIdentity {
        pid: 5151,
        start_time: 1,
    };
    let _ = launch_with(&admission, Ok(Some(OURS)));
    let _ = launch_with(&admission, Ok(Some(other)));
    let alive = Processes { gone: vec![] };
    admission.settle(&RecordRead::Absent, &alive);
    assert_eq!(
        admission.unpublished(),
        [OURS, other],
        "not published, alive"
    );
    admission.settle(&RecordRead::Busy, &alive);
    assert_eq!(
        admission.unpublished(),
        [OURS, other],
        "unreadable is not published"
    );
    admission.settle(&record(OURS.pid, OURS.start_time), &alive);
    assert_eq!(admission.unpublished(), [other], "the record names ours");
    admission.settle(
        &RecordRead::Absent,
        &Processes {
            gone: vec![other.pid],
        },
    );
    assert!(admission.unpublished().is_empty(), "the other is gone");
}

// ADR-0445 — the daemon a connected link reached settles the spawned identities it names (its pid with our start time, or with
//   none recorded) and no other.
#[test]
fn a_connected_daemon_settles_only_the_identities_it_names() {
    let (_rt, _clock, admission) = admission();
    let reused = ProcessIdentity {
        pid: OURS.pid,
        start_time: OURS.start_time + 1,
    };
    let other = ProcessIdentity {
        pid: 5151,
        start_time: 1,
    };
    let _ = launch_with(&admission, Ok(Some(OURS)));
    let _ = launch_with(&admission, Ok(Some(other)));
    admission.attached(reused);
    admission.attached(ProcessIdentity {
        pid: 9,
        start_time: OURS.start_time,
    });
    assert_eq!(
        admission.unpublished(),
        [OURS, other],
        "another start time or another pid names neither"
    );
    admission.attached(ProcessIdentity {
        pid: OURS.pid,
        start_time: 0,
    });
    assert_eq!(
        admission.unpublished(),
        [other],
        "our pid, no start time recorded"
    );
    admission.attached(other);
    assert!(admission.unpublished().is_empty());
}

// ADR-0445 — the attach and the launch's return settle in either order: a daemon that attached while its launch call was still in
//   flight is not recorded as not published when the call returns.
#[test]
fn a_daemon_attached_before_or_after_its_launch_returned_is_not_left_unpublished() {
    for attach_first in [true, false] {
        let (_rt, _clock, admission) = admission();
        let (began_tx, began) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let launching = {
            let admission = admission.clone();
            std::thread::spawn(move || {
                admission.launch(&mut || {
                    began_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    Ok(Some(OURS))
                })
            })
        };
        began.recv().unwrap();
        if attach_first {
            admission.attached(OURS);
        }
        release.send(()).unwrap();
        assert_eq!(launching.join().unwrap().unwrap(), Some(OURS));
        if !attach_first {
            assert_eq!(admission.unpublished(), [OURS], "not attached yet");
            admission.attached(OURS);
        }
        assert!(
            admission.unpublished().is_empty(),
            "attached first: {attach_first}"
        );
    }
}

// ADR-0445 — an attach is remembered only while a launch call is in flight (the memory stays bounded): with none in flight it
//   settles nothing a later launch returns.
#[test]
fn an_attach_is_remembered_only_while_a_launch_call_is_in_flight() {
    let (_rt, _clock, admission) = admission();
    admission.attached(OURS);
    let _ = launch_with(&admission, Ok(Some(OURS)));
    assert_eq!(
        admission.unpublished(),
        [OURS],
        "an attach with no launch in flight is not kept for a later launch"
    );
}

// ADR-0445 — a launch call still pending after 10 s logs one warning; there is no cutoff.
#[test]
fn a_launch_pending_past_10_s_logs_one_warning() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    capture(lines.clone(), || {
        let (rt, clock, admission) = admission();
        let (began_tx, began) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let launching = {
            let admission = admission.clone();
            std::thread::spawn(move || {
                admission.launch(&mut || {
                    began_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    Ok(None)
                })
            })
        };
        began.recv().unwrap();
        let warned = || {
            lines
                .lock()
                .unwrap()
                .iter()
                .filter(|line| line.contains("daemon launch call still pending"))
                .count()
        };
        rt.block_on(async {
            let settle = || async {
                for _ in 0..20 {
                    tokio::task::yield_now().await;
                }
            };
            settle().await;
            clock.advance(Duration::from_secs(9));
            settle().await;
            assert_eq!(warned(), 0, "not before 10 s");
            clock.advance(Duration::from_secs(1));
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while warned() == 0 {
                assert!(std::time::Instant::now() < deadline, "no warning");
                tokio::task::yield_now().await;
            }
            clock.advance(Duration::from_secs(60));
            settle().await;
        });
        assert_eq!(warned(), 1, "once");
        release.send(()).unwrap();
        assert!(launching.join().unwrap().is_ok(), "no cutoff");
    });
}

#[test]
fn a_launch_that_returns_in_time_logs_no_warning() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    capture(lines.clone(), || {
        let (rt, clock, admission) = admission();
        let _ = launch_with(&admission, Ok(None));
        rt.block_on(async {
            clock.advance(Duration::from_secs(11));
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        });
        assert!(
            !lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("daemon launch call still pending")),
            "{:?}",
            lines.lock().unwrap()
        );
    });
}

/// The process table for Quit's kill: `gone` pids are gone; every kill is recorded.
#[derive(Default)]
struct KillLog {
    gone: Vec<u32>,
    kills: Mutex<Vec<ProcessIdentity>>,
}

impl TargetProcess for KillLog {
    fn presence(&self, pid: u32, _start_time: u64) -> Presence {
        if self.gone.contains(&pid) {
            Presence::Gone
        } else {
            Presence::Alive
        }
    }

    fn terminate_if_same(&self, pid: u32, start_time: u64) -> std::io::Result<bool> {
        self.kills
            .lock()
            .unwrap()
            .push(ProcessIdentity { pid, start_time });
        Ok(true)
    }
}

struct OneRead(RecordRead);

impl RecordReader for OneRead {
    fn read(&self) -> RecordRead {
        self.0.clone()
    }

    fn read_token(&self) -> Option<engram_dashboard_protocol::Secret> {
        None
    }
}

// ADR-0445 decision 4 step 2 — Quit's re-read of `daemon.json` for a spawned, unpublished daemon still up: killed (identity-checked)
//   unless the record names it; a real I/O error kills nothing.
#[test]
fn quit_ends_a_spawned_daemon_the_record_does_not_name_and_only_that() {
    let other = record(OURS.pid + 1, 5);
    let cases = [
        (other, true, "a record naming another daemon"),
        (RecordRead::Absent, true, "no file"),
        (RecordRead::Bytes(Vec::new()), true, "an empty file"),
        (
            RecordRead::Bytes(br#"{"pid":4242,"host":"#.to_vec()),
            true,
            "a partial record",
        ),
        (
            record(OURS.pid, OURS.start_time),
            false,
            "a record naming it",
        ),
        (record(OURS.pid, 0), false, "our pid with start time 0"),
        (
            RecordRead::Failed("access denied".into()),
            false,
            "a real I/O error",
        ),
        (RecordRead::Busy, false, "os error 32 from a third party"),
    ];
    for (read, killed, what) in cases {
        let (_rt, _clock, admission) = admission();
        let _ = launch_with(&admission, Ok(Some(OURS)));
        let processes = KillLog::default();
        admission.end_unpublished(&OneRead(read), &processes);
        let kills = processes.kills.lock().unwrap().clone();
        let expected: &[ProcessIdentity] = if killed { &[OURS] } else { &[] };
        assert_eq!(kills, expected, "{what}");
        let (refused, calls) = launch_with(&admission, Ok(Some(OURS)));
        assert!(
            matches!(refused, Err(DiscoveryError::LaunchClosed)) && calls == 0,
            "{what}: the admission is closed"
        );
    }
}

#[test]
fn quit_kills_nothing_that_is_gone_or_was_never_identified() {
    let (_rt, _clock, admission) = admission();
    let _ = launch_with(&admission, Ok(Some(OURS)));
    let _ = launch_with(&admission, Ok(None));
    let processes = KillLog {
        gone: vec![OURS.pid],
        ..KillLog::default()
    };
    admission.end_unpublished(&OneRead(RecordRead::Absent), &processes);
    assert!(processes.kills.lock().unwrap().is_empty());
}

// ADR-0445 decision 4 step 1 — Quit closes the admission, then waits for the launch call in flight (one log line first) and judges
//   the identity it recorded.
#[test]
fn quit_waits_for_a_launch_in_flight_and_then_ends_its_daemon() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    capture(lines.clone(), || {
        let (_rt, _clock, admission) = admission();
        let (began_tx, began) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let launching = {
            let admission = admission.clone();
            std::thread::spawn(move || {
                admission.launch(&mut || {
                    began_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    Ok(Some(OURS))
                })
            })
        };
        began.recv().unwrap();
        let released = Arc::new(AtomicBool::new(false));
        let releaser = {
            let released = released.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                released.store(true, Ordering::SeqCst);
                release.send(()).unwrap();
            })
        };
        // On this thread, so its log line is captured.
        let processes = KillLog::default();
        admission.end_unpublished(&OneRead(RecordRead::Absent), &processes);
        assert!(released.load(Ordering::SeqCst), "Quit waited for the call");
        assert_eq!(*processes.kills.lock().unwrap(), [OURS]);
        releaser.join().unwrap();
        assert!(launching.join().unwrap().is_ok());
    });
    let waited = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.contains("quit: waiting for daemon launch calls in flight"))
        .count();
    assert_eq!(waited, 1);
}

#[test]
fn starting_lasts_while_any_token_lives() {
    use crate::daemon_client::op::DaemonOp;
    let ops = Arc::new(DaemonOps::new());
    let op = ops.subscribe();
    let first = StartToken::new(&ops);
    let second = first.share();
    assert_eq!(op.borrow().op, DaemonOp::Starting);
    drop(first);
    assert_eq!(op.borrow().op, DaemonOp::Starting, "one token still lives");
    drop(second);
    assert_eq!(op.borrow().op, DaemonOp::Idle);
}
