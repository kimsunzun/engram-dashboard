//! The draft store's rules over fake ports — a fake daemon (`preset.save` seam, with connection generations), an event recorder, a
//! disk that can fail (and run a step in the middle of a write) and a manual clock.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use serde_json::{json, Map, Value};
use tokio::sync::oneshot;

use super::admission::{MAX_FILE_REV_CHARS, MAX_LIST_ITEMS, MAX_MAP_PATHS, MAX_REV};
use super::entry::{key_for, name_of};
use super::quit::QUIT_SAVE_WAIT;
use super::rewrite::key as path_key;
use super::*;

const D: &str = "daemon-1";
const D2: &str = "daemon-2";
const P: &str = "lib/presets/a.yaml";
const MAIN: &str = "main";
const POP: &str = "slot-popup-1";

// ── Fakes ───────────────────────────────────────────────────────────────────────────────────

struct FakeDaemon {
    id: Mutex<Result<String, DaemonFailure>>,
    id_reads: Mutex<u32>,
    /// The generation of the live connection.
    link: Mutex<u64>,
    /// Runs inside the next id read, before it answers — a reconnect in the middle of it.
    during_id_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    get: Mutex<Result<Map<String, Value>, DaemonFailure>>,
    gets: Mutex<Vec<String>>,
    saves: Mutex<Vec<Map<String, Value>>>,
    /// Answers in order; empty = `Ok("saved-N")`.
    answers: Mutex<VecDeque<Result<String, DaemonFailure>>>,
    /// A save that waits for the test to answer it.
    held: Mutex<Option<oneshot::Receiver<Result<String, DaemonFailure>>>>,
    sent: tokio::sync::Notify,
}

impl Default for FakeDaemon {
    fn default() -> Self {
        FakeDaemon {
            id: Mutex::new(Ok(D.to_owned())),
            id_reads: Mutex::new(0),
            link: Mutex::new(1),
            during_id_read: Mutex::new(None),
            get: Mutex::new(Err(DaemonFailure::NoAnswer("no get answer set".to_owned()))),
            gets: Mutex::new(Vec::new()),
            saves: Mutex::new(Vec::new()),
            answers: Mutex::new(VecDeque::new()),
            held: Mutex::new(None),
            sent: tokio::sync::Notify::new(),
        }
    }
}

impl FakeDaemon {
    fn saves(&self) -> Vec<Map<String, Value>> {
        self.saves.lock().unwrap().clone()
    }

    fn hold_next_save(&self) -> oneshot::Sender<Result<String, DaemonFailure>> {
        let (tx, rx) = oneshot::channel();
        *self.held.lock().unwrap() = Some(rx);
        tx
    }

    /// A new connection, to the daemon `id`.
    fn reconnect(&self, id: &str) -> u64 {
        *self.id.lock().unwrap() = Ok(id.to_owned());
        let mut link = self.link.lock().unwrap();
        *link += 1;
        *link
    }

    fn live(&self) -> u64 {
        *self.link.lock().unwrap()
    }
}

impl DraftDaemon for FakeDaemon {
    fn daemon_id(&self) -> BoxFuture<'_, Result<(u64, String), DaemonFailure>> {
        *self.id_reads.lock().unwrap() += 1;
        let answer = self.id.lock().unwrap().clone().map(|id| (self.live(), id));
        if let Some(step) = self.during_id_read.lock().unwrap().take() {
            step();
        }
        Box::pin(async move { answer })
    }

    fn preset_get<'a>(
        &'a self,
        link: u64,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Map<String, Value>, DaemonFailure>> {
        let answer = if link == self.live() {
            self.gets.lock().unwrap().push(path.to_owned());
            self.get.lock().unwrap().clone()
        } else {
            Err(DaemonFailure::LinkChanged)
        };
        Box::pin(async move { answer })
    }

    fn preset_save(
        &self,
        link: u64,
        args: Map<String, Value>,
    ) -> BoxFuture<'_, Result<String, DaemonFailure>> {
        if link != self.live() {
            return Box::pin(async { Err(DaemonFailure::LinkChanged) });
        }
        let n = {
            let mut saves = self.saves.lock().unwrap();
            saves.push(args);
            saves.len()
        };
        self.sent.notify_one();
        let held = self.held.lock().unwrap().take();
        let answer = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(format!("saved-{n}")));
        Box::pin(async move {
            match held {
                Some(rx) => rx
                    .await
                    .unwrap_or_else(|_| Err(DaemonFailure::NoAnswer("dropped".to_owned()))),
                None => answer,
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Updated(Vec<String>, DraftNotice),
    Changed(DraftsChanged),
    Unwritten(bool),
    QuitHeld(QuitHeld),
    QuitUnblocked(u64),
}

#[derive(Default)]
struct FakeEvents(Mutex<Vec<Heard>>);

impl FakeEvents {
    fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    /// The windows each `updated` notice went to, in order.
    fn updated(&self) -> Vec<(Vec<String>, DraftNotice)> {
        self.take()
            .into_iter()
            .filter_map(|heard| match heard {
                Heard::Updated(windows, notice) => Some((windows, notice)),
                _ => None,
            })
            .collect()
    }

    fn unblocked(&self) -> Vec<u64> {
        self.take()
            .into_iter()
            .filter_map(|heard| match heard {
                Heard::QuitUnblocked(hold) => Some(hold),
                _ => None,
            })
            .collect()
    }
}

impl DraftEvents for FakeEvents {
    fn updated(&self, windows: &[String], notice: &DraftNotice) {
        self.0
            .lock()
            .unwrap()
            .push(Heard::Updated(windows.to_vec(), notice.clone()));
    }
    fn changed(&self, change: &DraftsChanged) {
        self.0.lock().unwrap().push(Heard::Changed(change.clone()));
    }
    fn unwritten(&self, notice: &DraftsUnwritten) {
        self.0.lock().unwrap().push(Heard::Unwritten(notice.failed));
    }
    fn quit_held(&self, held: &QuitHeld) {
        self.0.lock().unwrap().push(Heard::QuitHeld(held.clone()));
    }
    fn quit_unblocked(&self, hold: u64) {
        self.0.lock().unwrap().push(Heard::QuitUnblocked(hold));
    }
}

type Step = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct FakeDisk {
    files: Mutex<BTreeMap<String, String>>,
    fail_writes: AtomicBool,
    /// Names whose writes fail.
    fail_names: Mutex<BTreeSet<String>>,
    fail_removes: AtomicBool,
    fail_folder: AtomicBool,
    /// Names whose read fails.
    unreadable: Mutex<BTreeSet<String>>,
    /// Every write tried, by name, with the clock reading when it ran.
    attempts: Mutex<Vec<(String, Instant)>>,
    /// The clock the attempts are stamped with.
    clock: Mutex<Option<Clock>>,
    /// Runs inside the next write, before it lands — a command arriving during the file I/O.
    during_write: Mutex<Option<Step>>,
}

impl FakeDisk {
    fn file(&self, daemon_id: &str, path: &str) -> Option<disk::DraftFile> {
        let files = self.files.lock().unwrap();
        files
            .get(&name_of(&key_for(daemon_id, path)))
            .map(|text| disk::decode(text).expect("a file the store wrote reads back"))
    }

    fn names(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }

    fn put(&self, file: &disk::DraftFile) {
        self.put_as(name_of(&key_for(&file.daemon_id, &file.path)), file);
    }

    fn put_as(&self, name: String, file: &disk::DraftFile) {
        self.files
            .lock()
            .unwrap()
            .insert(name, String::from_utf8(disk::encode(file)).unwrap());
    }

    fn attempts(&self) -> Vec<String> {
        self.attempts
            .lock()
            .unwrap()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }
}

impl DraftDisk for FakeDisk {
    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let at = self
            .clock
            .lock()
            .unwrap()
            .as_ref()
            .map_or_else(Instant::now, |clock| clock());
        self.attempts.lock().unwrap().push((name.to_owned(), at));
        if let Some(step) = self.during_write.lock().unwrap().take() {
            step();
        }
        if self.fail_writes.load(Ordering::SeqCst) || self.fail_names.lock().unwrap().contains(name)
        {
            return Err(io::Error::other("disk full"));
        }
        self.files
            .lock()
            .unwrap()
            .insert(name.to_owned(), String::from_utf8(bytes.to_vec()).unwrap());
        Ok(())
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        if self.fail_removes.load(Ordering::SeqCst) {
            return Err(io::Error::other("locked"));
        }
        self.files.lock().unwrap().remove(name);
        Ok(())
    }

    fn read_all(&self) -> io::Result<Vec<(String, io::Result<String>)>> {
        if self.fail_folder.load(Ordering::SeqCst) {
            return Err(io::Error::other("folder locked"));
        }
        let unreadable = self.unreadable.lock().unwrap().clone();
        Ok(self
            .files
            .lock()
            .unwrap()
            .iter()
            .map(|(name, text)| {
                let text = if unreadable.contains(name) {
                    Err(io::Error::other("file locked"))
                } else {
                    Ok(text.clone())
                };
                (name.clone(), text)
            })
            .collect())
    }
}

struct Rig {
    drafts: Arc<PresetDrafts>,
    daemon: Arc<FakeDaemon>,
    events: Arc<FakeEvents>,
    disk: Arc<FakeDisk>,
    now: Arc<Mutex<Instant>>,
}

fn rig() -> Rig {
    let now = Arc::new(Mutex::new(Instant::now()));
    let clock_now = now.clone();
    rig_with(Arc::new(move || *clock_now.lock().unwrap()), now)
}

fn rig_with(clock: Clock, now: Arc<Mutex<Instant>>) -> Rig {
    let daemon = Arc::new(FakeDaemon::default());
    let events = Arc::new(FakeEvents::default());
    let disk = Arc::new(FakeDisk::default());
    *disk.clock.lock().unwrap() = Some(clock.clone());
    let drafts = Arc::new(PresetDrafts::new(
        daemon.clone(),
        events.clone(),
        disk.clone(),
        clock,
    ));
    Rig {
        drafts,
        daemon,
        events,
        disk,
        now,
    }
}

impl Rig {
    fn advance(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }

    fn at(&self) -> Instant {
        *self.now.lock().unwrap()
    }

    /// A view of `window` opened `path` and read `lists` (file `rev` `file_rev`).
    fn loaded(
        &self,
        window: &str,
        path: &str,
        lists: Map<String, Value>,
        file_rev: &str,
    ) -> DraftSnapshot {
        self.loaded_of(D, window, path, lists, file_rev)
    }

    fn loaded_of(
        &self,
        daemon_id: &str,
        window: &str,
        path: &str,
        lists: Map<String, Value>,
        file_rev: &str,
    ) -> DraftSnapshot {
        let opened = self.drafts.open(window, daemon_id, path).unwrap();
        self.drafts
            .refresh(
                window,
                daemon_id,
                path,
                opened.rev,
                lists,
                file_rev.to_owned(),
            )
            .unwrap()
            .entry
    }

    /// The entry, read through a probe view that is counted and closed again; `None` = no draft is held.
    fn snapshot(&self, path: &str) -> DraftSnapshot {
        let snapshot = self.drafts.open("probe", D, path).unwrap();
        self.drafts.close("probe", D, path).unwrap();
        snapshot
    }

    fn held(&self, path: &str) -> bool {
        self.snapshot(path).current.is_some()
    }
}

fn obj(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

/// Lists in the stored shape: `skills` as `{path, backend}`, `presets` as `{path}`, `folders` as strings.
fn lists(skills: &[&str], presets: &[&str], folders: &[&str]) -> Map<String, Value> {
    obj(json!({
        "skills": skills.iter().map(|path| json!({ "path": path, "backend": null })).collect::<Vec<_>>(),
        "presets": presets.iter().map(|path| json!({ "path": path })).collect::<Vec<_>>(),
        "folders": folders,
    }))
}

fn skills(paths: &[&str]) -> Map<String, Value> {
    lists(paths, &[], &[])
}

fn current_skills(snapshot: &DraftSnapshot) -> Vec<String> {
    paths_of(snapshot.current.as_ref().unwrap())
}

fn baseline_skills(snapshot: &DraftSnapshot) -> Vec<String> {
    paths_of(snapshot.baseline.as_ref().unwrap())
}

fn paths_of(lists: &Map<String, Value>) -> Vec<String> {
    lists["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap().to_owned())
        .collect()
}

fn outcome(answer: &SaveAnswer) -> &SaveOutcome {
    &answer.outcome
}

/// The hold a quit asks about.
fn asked(step: QuitStep) -> QuitHeld {
    match step {
        QuitStep::Held(held) => held,
        other => panic!("the quit was not held asking: {other:?}"),
    }
}

fn draft_file(
    daemon_id: &str,
    path: &str,
    rev: u64,
    current: &[&str],
    baseline: &[&str],
) -> disk::DraftFile {
    disk::DraftFile {
        version: 1,
        daemon_id: daemon_id.into(),
        path: path.into(),
        rev,
        current: skills(current),
        baseline: skills(baseline),
        base_rev: Some("r1".into()),
        baseline_unknown: false,
    }
}

// ── Views, refresh and the mirror ───────────────────────────────────────────────────────────────

#[test]
fn open_registers_a_view_and_refresh_does_not() {
    let r = rig();
    let opened = r.drafts.open(MAIN, D, P).unwrap();
    assert_eq!(opened.current, None, "a new entry is not loaded");
    r.loaded(POP, P, skills(&["lib/s1"]), "r1");
    r.events.take();
    // MAIN's open alone registered its view: an edit from POP reaches it.
    r.drafts.write(POP, D, P, skills(&["lib/s2"])).unwrap();
    assert_eq!(r.events.updated()[0].0, [MAIN]);
    // Refreshes add no view: after MAIN's one close, MAIN no longer hears POP's edits.
    for _ in 0..2 {
        r.drafts
            .refresh(MAIN, D, P, opened.rev, skills(&["lib/s1"]), "r1".into())
            .unwrap();
    }
    r.drafts.close(MAIN, D, P).unwrap();
    r.drafts.write(POP, D, P, skills(&["lib/s3"])).unwrap();
    assert!(r.events.updated().is_empty());
}

#[tokio::test]
async fn a_refresh_whose_seen_rev_predates_a_save_leaves_the_newer_baseline() {
    let r = rig();
    let opened = r.drafts.open(MAIN, D, P).unwrap();
    r.drafts
        .refresh(MAIN, D, P, opened.rev, skills(&["lib/s1"]), "r1".into())
        .unwrap();
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.save(Some(MAIN), D, P).await.unwrap();

    // A read started before the save answers late with the old file.
    let late = r
        .drafts
        .refresh(MAIN, D, P, opened.rev, skills(&["lib/s1"]), "r1".into())
        .unwrap();
    assert_eq!(baseline_skills(&late.entry), ["lib/s2"]);
    assert_eq!(late.entry.base_rev.as_deref(), Some("saved-1"));
    assert!(!late.entry.dirty);
}

#[test]
fn a_refresh_never_replaces_a_dirty_entrys_lists_and_hints_when_the_file_changed() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    let rev = r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let same_file = r
        .drafts
        .refresh(MAIN, D, P, rev, skills(&["lib/s1"]), "r1".into())
        .unwrap();
    assert!(!same_file.hint);
    let changed = r
        .drafts
        .refresh(MAIN, D, P, rev, skills(&["lib/s9"]), "r9".into())
        .unwrap();
    assert_eq!(current_skills(&changed.entry), ["lib/s2"]);
    assert_eq!(baseline_skills(&changed.entry), ["lib/s1"]);
    assert!(changed.hint, "original changed meanwhile");
}

#[test]
fn a_write_raises_rev_and_reaches_other_windows_but_not_a_sender_holding_only_that_view() {
    let r = rig();
    let loaded = r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.open(POP, D, P).unwrap();
    r.events.take();

    let rev = r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    assert!(rev > loaded.rev);
    let heard = r.events.updated();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, [POP]);
    assert_eq!(heard[0].1.entry.rev, rev);
    assert_eq!(current_skills(&heard[0].1.entry), ["lib/s2"]);

    // A second view in the sender's window hears it too.
    r.drafts.open(MAIN, D, P).unwrap();
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    assert_eq!(r.events.updated()[0].0, [MAIN, POP]);
}

#[test]
fn dirty_is_json_equality() {
    let r = rig();
    let base =
        obj(json!({ "skills": [{ "path": "lib/s1", "backend": null }], "folders": ["C:/x"] }));
    r.loaded(MAIN, P, base, "r1");
    // The same value spelled in another key order is the same draft.
    let reordered: Map<String, Value> =
        serde_json::from_str(r#"{"folders":["C:/x"],"skills":[{"backend":null,"path":"lib/s1"}]}"#)
            .unwrap();
    r.drafts.write(MAIN, D, P, reordered.clone()).unwrap();
    assert!(!r.snapshot(P).dirty);
    r.drafts
        .write(MAIN, D, P, obj(json!({ "skills": [{ "path": "lib/s1", "backend": "claude" }], "folders": ["C:/x"] })))
        .unwrap();
    assert!(r.snapshot(P).dirty);
    r.drafts.write(MAIN, D, P, reordered).unwrap();
    assert!(
        !r.snapshot(P).dirty,
        "back to the baseline = clean, without a save"
    );
}

#[test]
fn a_write_before_the_first_refresh_is_refused() {
    let r = rig();
    r.drafts.open(MAIN, D, P).unwrap();
    let refused = r.drafts.write(MAIN, D, P, skills(&["lib/s1"])).unwrap_err();
    assert_eq!(refused.code, NOT_LOADED);
}

// ── Save ──────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_save_sends_only_the_differing_fields_as_stored() {
    let r = rig();
    r.loaded(MAIN, P, lists(&["lib/s1"], &["lib/p1"], &["C:/x"]), "r1");
    r.drafts
        .write(
            MAIN,
            D,
            P,
            lists(&["lib/s1", "lib/s2"], &["lib/p1"], &["C:/x"]),
        )
        .unwrap();
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(outcome(&answer), &SaveOutcome::Saved { same: true });
    assert_eq!(
        r.daemon.saves(),
        [obj(json!({
            "path": P,
            "skills": [{ "path": "lib/s1", "backend": null }, { "path": "lib/s2", "backend": null }],
        }))]
    );
    let entry = answer.entry.unwrap();
    assert!(!entry.dirty);
    assert_eq!(entry.base_rev.as_deref(), Some("saved-1"));
}

#[tokio::test]
async fn success_sets_the_baseline_to_the_sent_lists_and_keeps_a_write_made_meanwhile_dirty() {
    let r = rig();
    r.loaded(MAIN, P, lists(&["lib/s1"], &["lib/p1"], &[]), "r1");
    r.drafts
        .write(MAIN, D, P, lists(&["lib/s2"], &["lib/p1"], &[]))
        .unwrap();
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = tokio::spawn(async move { drafts.save(Some(MAIN), D, P).await });
    r.daemon.sent.notified().await;

    // An edit lands while the save is out — another list this time.
    r.drafts
        .write(MAIN, D, P, lists(&["lib/s2"], &["lib/p2"], &[]))
        .unwrap();
    answer_save.send(Ok("r2".to_owned())).unwrap();
    let answer = saving.await.unwrap().unwrap();
    assert_eq!(outcome(&answer), &SaveOutcome::Saved { same: false });
    let entry = answer.entry.unwrap();
    assert!(entry.dirty, "the edit made during the save stays unsaved");
    assert_eq!(
        entry.baseline.unwrap(),
        lists(&["lib/s2"], &["lib/p1"], &[])
    );

    r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(
        r.daemon.saves()[1],
        obj(json!({ "path": P, "presets": [{ "path": "lib/p2" }] })),
        "the next save sends only what changed after the sent lists"
    );
}

#[tokio::test]
async fn busy_while_saving() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = tokio::spawn(async move { drafts.save(Some(MAIN), D, P).await });
    r.daemon.sent.notified().await;

    assert!(r.snapshot(P).saving);
    let second = r.drafts.save(Some(POP), D, P).await.unwrap();
    assert_eq!(outcome(&second), &SaveOutcome::Busy);
    let listed = r.drafts.list(D).unwrap();
    assert_eq!(
        listed.drafts,
        [DraftListRow {
            path: P.into(),
            saving: true
        }]
    );

    answer_save.send(Ok("r2".to_owned())).unwrap();
    saving.await.unwrap().unwrap();
    assert!(!r.snapshot(P).saving);
    assert_eq!(r.daemon.saves().len(), 1);
}

#[tokio::test]
async fn a_clean_draft_saves_nothing() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(outcome(&answer), &SaveOutcome::Clean);
    assert!(r.daemon.saves().is_empty());
}

#[tokio::test]
async fn a_refused_save_keeps_the_draft_dirty() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.daemon
        .answers
        .lock()
        .unwrap()
        .push_back(Err(DaemonFailure::Refused {
            code: "NOT_FOUND".into(),
            message: "not-found".into(),
            args: None,
        }));
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert!(matches!(outcome(&answer), SaveOutcome::Refused { code, .. } if code == "NOT_FOUND"));
    let entry = answer.entry.unwrap();
    assert!(entry.dirty && !entry.saving && !entry.baseline_unknown);
}

#[tokio::test]
async fn no_answer_sets_baseline_unknown_and_the_next_save_sends_every_field() {
    let r = rig();
    r.loaded(MAIN, P, lists(&["lib/s1"], &["lib/p1"], &["C:/x"]), "r1");
    r.drafts
        .write(MAIN, D, P, lists(&["lib/s2"], &["lib/p1"], &["C:/x"]))
        .unwrap();
    r.daemon
        .answers
        .lock()
        .unwrap()
        .push_back(Err(DaemonFailure::NoAnswer("timed out".into())));
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(
        outcome(&answer),
        &SaveOutcome::NoAnswer {
            message: "timed out".into()
        }
    );
    let entry = answer.entry.unwrap();
    assert!(entry.dirty && entry.baseline_unknown);
    assert_eq!(r.daemon.saves().len(), 1, "nothing is resent on its own");

    r.drafts.save(Some(MAIN), D, P).await.unwrap();
    let mut every = lists(&["lib/s2"], &["lib/p1"], &["C:/x"]);
    every.insert("path".into(), json!(P));
    assert_eq!(r.daemon.saves()[1], every);
    assert!(!r.snapshot(P).baseline_unknown);
}

#[tokio::test]
async fn daemon_changed_is_refused_before_sending() {
    let r = rig();
    *r.daemon.id.lock().unwrap() = Ok("daemon-2".into());
    r.drafts.link_up(r.daemon.live()).await;
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(
        outcome(&answer),
        &SaveOutcome::DaemonChanged {
            connected: "daemon-2".into()
        }
    );
    assert!(r.daemon.saves().is_empty());
    assert!(answer.entry.unwrap().dirty);
    assert_eq!(
        *r.daemon.id_reads.lock().unwrap(),
        1,
        "the connect-time read only"
    );
}

#[tokio::test]
async fn an_unknown_connected_id_is_read_again_at_the_save_and_refused_only_when_that_read_fails() {
    let r = rig();
    *r.daemon.id.lock().unwrap() = Err(DaemonFailure::NoAnswer("down".into()));
    r.drafts.link_up(r.daemon.live()).await;
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let refused = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert!(matches!(
        outcome(&refused),
        SaveOutcome::DaemonUnknown { .. }
    ));
    assert!(r.daemon.saves().is_empty());

    *r.daemon.id.lock().unwrap() = Ok(D.into());
    let saved = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(outcome(&saved), &SaveOutcome::Saved { same: true });
    assert_eq!(*r.daemon.id_reads.lock().unwrap(), 3);
    // The read at the save is kept: the next save does not read again.
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(*r.daemon.id_reads.lock().unwrap(), 3);
}

#[tokio::test]
async fn a_lost_link_forgets_the_connected_id() {
    let r = rig();
    r.drafts.link_up(r.daemon.live()).await;
    r.drafts.link_down();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    *r.daemon.id.lock().unwrap() = Ok("daemon-2".into());
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert!(matches!(
        outcome(&answer),
        SaveOutcome::DaemonChanged { .. }
    ));
}

#[tokio::test]
async fn an_unrefreshed_viewless_entry_whose_file_changed_is_skipped_in_save_all_with_its_reason() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.close(MAIN, D, P).unwrap();
    *r.daemon.get.lock().unwrap() = Ok(obj(json!({
        "rev": "r7",
        "skills": [{ "path": "lib/other", "backend": null, "line": 3, "state": null, "fields": null }],
    })));
    let answers = r.drafts.save_all(D).await.unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(
        outcome(&answers[0]),
        &SaveOutcome::ChangedMeanwhile {
            file_rev: "r7".into()
        }
    );
    assert!(r.daemon.saves().is_empty());
    assert_eq!(*r.daemon.gets.lock().unwrap(), [P]);
    assert!(answers[0].entry.as_ref().unwrap().dirty);
}

#[tokio::test]
async fn a_restored_viewless_draft_saves_through_save_all() {
    let r = rig();
    r.disk.put(&disk::DraftFile {
        version: 1,
        daemon_id: D.into(),
        path: P.into(),
        rev: 41,
        current: skills(&["lib/s2"]),
        baseline: skills(&["lib/s1"]),
        base_rev: Some("r1".into()),
        baseline_unknown: false,
    });
    *r.daemon.get.lock().unwrap() = Ok(obj(json!({ "rev": "r1", "skills": [] })));
    let listed = r.drafts.list(D).unwrap();
    assert_eq!(
        listed.drafts,
        [DraftListRow {
            path: P.into(),
            saving: false
        }]
    );
    let answers = r.drafts.save_all(D).await.unwrap();
    assert_eq!(outcome(&answers[0]), &SaveOutcome::Saved { same: true });
    assert_eq!(r.daemon.saves().len(), 1);
}

#[test]
fn a_restored_draft_continues_its_rev() {
    let r = rig();
    r.disk.put(&disk::DraftFile {
        version: 1,
        daemon_id: D.into(),
        path: P.into(),
        rev: 41,
        current: skills(&["lib/s2"]),
        baseline: skills(&["lib/s1"]),
        base_rev: Some("r1".into()),
        baseline_unknown: true,
    });
    let opened = r.drafts.open(MAIN, D, P).unwrap();
    assert_eq!(opened.rev, 41);
    assert!(opened.dirty && opened.baseline_unknown);
    assert!(r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap() > 41);
    assert!(r.drafts.open(MAIN, D, "lib/presets/new.yaml").unwrap().rev > 41);
}

#[test]
fn another_daemons_draft_is_not_listed_and_stays_on_disk() {
    let r = rig();
    let theirs = disk::DraftFile {
        version: 1,
        daemon_id: "daemon-2".into(),
        path: P.into(),
        rev: 5,
        current: skills(&["lib/s2"]),
        baseline: skills(&["lib/s1"]),
        base_rev: None,
        baseline_unknown: false,
    };
    r.disk.put(&theirs);
    assert!(r.drafts.list(D).unwrap().drafts.is_empty());
    assert!(r.drafts.checkpoint(true).is_empty());
    assert_eq!(r.disk.file("daemon-2", P), Some(theirs));
}

#[test]
fn revert_sets_current_to_the_baseline() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.open(POP, D, P).unwrap();
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.events.take();
    let answer = r.drafts.revert(Some(MAIN), D, P).unwrap();
    assert!(answer.reverted);
    assert_eq!(current_skills(&answer.entry), ["lib/s1"]);
    assert!(!answer.entry.dirty);
    let heard = r.events.take();
    assert!(heard.contains(&Heard::Changed(DraftsChanged {
        daemon_id: D.into(),
        path: P.into(),
        dirty: false,
        saving: false,
    })));
    assert!(heard
        .iter()
        .any(|heard| matches!(heard, Heard::Updated(windows, _) if windows == &[POP.to_owned()])));
    assert!(
        !r.drafts.revert(Some(MAIN), D, P).unwrap().reverted,
        "a clean draft has nothing to revert"
    );
}

#[tokio::test]
async fn save_all_saves_in_path_order_and_one_failure_leaves_the_others_saved() {
    let r = rig();
    for path in ["lib/c.yaml", "lib/a.yaml", "lib/b.yaml"] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    r.daemon.answers.lock().unwrap().extend([
        Ok("ra".to_owned()),
        Err(DaemonFailure::Refused {
            code: "CONFLICT".into(),
            message: "library-unavailable".into(),
            args: None,
        }),
    ]);
    let answers = r.drafts.save_all(D).await.unwrap();
    let sent: Vec<String> = r
        .daemon
        .saves()
        .iter()
        .map(|args| args["path"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(sent, ["lib/a.yaml", "lib/b.yaml", "lib/c.yaml"]);
    assert_eq!(outcome(&answers[0]), &SaveOutcome::Saved { same: true });
    assert!(matches!(outcome(&answers[1]), SaveOutcome::Refused { .. }));
    assert_eq!(outcome(&answers[2]), &SaveOutcome::Saved { same: true });
    let listed: Vec<String> = r
        .drafts
        .list(D)
        .unwrap()
        .drafts
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(listed, ["lib/b.yaml"]);
}

#[test]
fn discard_all_reverts_every_dirty_draft_of_that_daemon() {
    let r = rig();
    for path in ["lib/a.yaml", "lib/b.yaml"] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    r.loaded_of(D2, MAIN, "lib/a.yaml", skills(&["lib/s1"]), "r1");
    r.drafts
        .write(MAIN, D2, "lib/a.yaml", skills(&["lib/s2"]))
        .unwrap();
    let answers = r.drafts.discard_all(D).unwrap();
    assert_eq!(answers.len(), 2);
    assert!(r.drafts.list(D).unwrap().drafts.is_empty());
    assert_eq!(current_skills(&r.snapshot("lib/a.yaml")), ["lib/s1"]);
    assert_eq!(
        r.drafts.list(D2).unwrap().drafts.len(),
        1,
        "another daemon's draft stays"
    );
}

// ── Structural replies ────────────────────────────────────────────────────────────────────────

fn row(from: &str, to: &str, exact: bool) -> MapRow {
    MapRow {
        from: from.into(),
        to: to.into(),
        exact,
    }
}

fn apply(
    r: &Rig,
    mapping: Vec<MapRow>,
    removed: &[&str],
    written: &[&str],
    trashed: &[&str],
) -> ApplyMapAnswer {
    let own = |paths: &[&str]| paths.iter().map(|path| path.to_string()).collect();
    r.drafts
        .apply_map(D, mapping, own(removed), vec![], own(written), own(trashed))
        .unwrap()
}

#[test]
fn rows_apply_in_reply_order_and_exact_false_maps_what_lies_under() {
    let r = rig();
    r.loaded(
        MAIN,
        P,
        skills(&["lib/a/one", "lib/a/two/x", "lib/ab", "lib/z"]),
        "r1",
    );
    apply(
        &r,
        vec![
            row("lib/a", "lib/b", false),
            row("lib/b/one", "lib/c", true),
            row("lib/z", "lib/y", true),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(
        current_skills(&r.snapshot(P)),
        ["lib/c", "lib/b/two/x", "lib/ab", "lib/y"],
        "each row maps what the rows before made; a name that only starts the same is not under"
    );
}

#[test]
fn an_exact_row_maps_only_the_path_itself() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/a", "lib/a/inner"]), "r1");
    apply(&r, vec![row("lib/a", "lib/b", true)], &[], &[], &[]);
    assert_eq!(current_skills(&r.snapshot(P)), ["lib/b", "lib/a/inner"]);
}

#[test]
fn folder_strings_are_left_alone() {
    let r = rig();
    r.loaded(
        MAIN,
        P,
        lists(&["lib/a/s"], &[], &["lib/a", "lib/a/x"]),
        "r1",
    );
    apply(&r, vec![row("lib/a", "lib/b", false)], &["lib/a"], &[], &[]);
    let current = r.snapshot(P).current.unwrap();
    assert_eq!(current["folders"], json!(["lib/a", "lib/a/x"]));
}

#[test]
fn two_same_paths_in_a_rewritten_list_keep_the_first_place() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/new", "lib/x", "lib/old"]), "r1");
    apply(&r, vec![row("lib/old", "lib/new", true)], &[], &[], &[]);
    assert_eq!(current_skills(&r.snapshot(P)), ["lib/new", "lib/x"]);
}

#[test]
fn a_list_the_rewrite_does_not_touch_keeps_its_duplicates() {
    let r = rig();
    r.loaded(MAIN, P, lists(&["lib/s", "lib/s"], &["lib/old"], &[]), "r1");
    apply(&r, vec![row("lib/old", "lib/new", true)], &[], &[], &[]);
    assert_eq!(current_skills(&r.snapshot(P)), ["lib/s", "lib/s"]);
}

#[test]
fn items_equal_to_or_under_a_removed_path_go() {
    let r = rig();
    r.loaded(
        MAIN,
        P,
        skills(&["lib/gone", "lib/gone/inner", "lib/gone2", "lib/kept"]),
        "r1",
    );
    apply(&r, vec![], &["lib/gone"], &[], &[]);
    assert_eq!(current_skills(&r.snapshot(P)), ["lib/gone2", "lib/kept"]);
}

// ADR-0339: the replies of `library.delete` and `library.rename` with `detach_refs` over a skill's SKILL.md or a hook's
//   hooks.json — the preset file loses the folder's line and the file's own and keeps the other files' lines.
#[test]
fn a_lone_marker_that_went_takes_its_folder_and_itself_from_the_lists_and_leaves_its_neighbours() {
    for marker in ["m/review/SKILL.md", "m/review/hooks.json"] {
        for mapping in [vec![], vec![row(marker, "m/review/other.txt", false)]] {
            let r = rig();
            let whole = ["m/review", marker, "m/review/ref.md", "m/kept"];
            for path in [P, "lib/presets/unwritten.yaml"] {
                r.loaded(MAIN, path, skills(&whole), "r1");
                r.drafts
                    .write(
                        MAIN,
                        D,
                        path,
                        skills(&[&whole[..], &["m/review-old"]].concat()),
                    )
                    .unwrap();
            }
            let answer = r
                .drafts
                .apply_map(
                    D,
                    mapping,
                    vec![marker.into()],
                    vec!["m/review".into()],
                    vec![P.into()],
                    vec![],
                )
                .unwrap();
            assert_eq!(answer.map.removed, [marker]);
            assert_eq!(answer.map.removed_exact, ["m/review"]);
            let entry = r.snapshot(P);
            assert_eq!(
                current_skills(&entry),
                ["m/review/ref.md", "m/kept", "m/review-old"],
                "{marker}"
            );
            assert_eq!(
                baseline_skills(&entry),
                ["m/review/ref.md", "m/kept"],
                "{marker}: as its file"
            );
            let unwritten = r.snapshot("lib/presets/unwritten.yaml");
            assert_eq!(current_skills(&unwritten), current_skills(&entry));
            assert_eq!(baseline_skills(&unwritten), whole, "as its file");
        }
    }
}

#[test]
fn written_rewrites_current_and_baseline_of_open_and_viewless_drafts_else_current_only() {
    let r = rig();
    let rewritten = "lib/presets/w.yaml";
    let untouched = "lib/presets/u.yaml";
    let viewless = "lib/presets/v.yaml";
    for path in [rewritten, untouched, viewless] {
        r.loaded(MAIN, path, skills(&["lib/s1", "lib/e"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s1"])).unwrap();
    }
    r.drafts.close(MAIN, D, viewless).unwrap();
    apply(
        &r,
        vec![row("lib/s1", "lib/s2", true)],
        &[],
        &[rewritten, viewless],
        &[],
    );

    for path in [rewritten, viewless] {
        let entry = r.snapshot(path);
        assert_eq!(current_skills(&entry), ["lib/s2"], "{path}");
        assert_eq!(baseline_skills(&entry), ["lib/s2", "lib/e"], "{path}");
        assert!(entry.dirty, "{path}: dirty as before");
    }
    let entry = r.snapshot(untouched);
    assert_eq!(current_skills(&entry), ["lib/s2"]);
    assert_eq!(
        baseline_skills(&entry),
        ["lib/s1", "lib/e"],
        "its file still names the old path"
    );
}

#[test]
fn a_clean_draft_whose_file_was_rewritten_stays_clean() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    apply(&r, vec![row("lib/s1", "lib/s2", true)], &[], &[P], &[]);
    let entry = r.snapshot(P);
    assert!(!entry.dirty);
    assert_eq!(current_skills(&entry), ["lib/s2"]);
    assert!(r.drafts.list(D).unwrap().drafts.is_empty());
}

#[test]
fn the_key_after_mapping_decides_written() {
    let r = rig();
    r.loaded(MAIN, "lib/old/p.yaml", skills(&["lib/old/s"]), "r1");
    apply(
        &r,
        vec![row("lib/old", "lib/new", false)],
        &[],
        &["lib/new/p.yaml"],
        &[],
    );
    let entry = r.snapshot("lib/new/p.yaml");
    assert_eq!(baseline_skills(&entry), ["lib/new/s"]);
    assert!(!entry.dirty);
}

#[test]
fn a_moved_key_takes_its_file_and_view_counts() {
    let r = rig();
    let to = "lib/presets/b.yaml";
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.checkpoint(true);
    assert!(r.disk.file(D, P).is_some());
    r.events.take();

    let answer = apply(&r, vec![row(P, to, true)], &[], &[], &[]);
    assert_eq!(
        answer.map.moved,
        [MovedKey {
            from: P.into(),
            to: to.into()
        }]
    );
    assert_eq!(
        r.drafts
            .write(MAIN, D, P, skills(&["lib/x"]))
            .unwrap_err()
            .code,
        DRAFT_GONE
    );
    let heard = r.events.take();
    for (path, dirty) in [(P, false), (to, true)] {
        assert!(
            heard.contains(&Heard::Changed(DraftsChanged {
                daemon_id: D.into(),
                path: path.into(),
                dirty,
                saving: false,
            })),
            "{path}"
        );
    }
    // The file moves at the next checkpoint (due at once).
    assert_eq!(r.drafts.next_checkpoint(), Some(r.at()));
    r.drafts.checkpoint(false);
    assert!(r.disk.file(D, P).is_none());
    assert_eq!(
        current_skills_of_file(&r.disk.file(D, to).unwrap()),
        ["lib/s2"]
    );
    // MAIN's view moved with the key: an edit from another window reaches it there.
    r.drafts.open(POP, D, to).unwrap();
    r.events.take();
    r.drafts.write(POP, D, to, skills(&["lib/s3"])).unwrap();
    assert_eq!(r.events.updated()[0].0, [MAIN]);
}

fn current_skills_of_file(file: &disk::DraftFile) -> Vec<String> {
    paths_of(&file.current)
}

#[test]
fn a_move_onto_a_key_another_draft_holds_leaves_the_mover_at_its_old_key() {
    let r = rig();
    let taken = "lib/presets/b.yaml";
    r.loaded(MAIN, P, skills(&["lib/presets/a.yaml"]), "r1");
    r.loaded(MAIN, taken, skills(&["lib/s"]), "r1");
    let answer = apply(&r, vec![row(P, taken, true)], &[], &[], &[]);
    assert_eq!(answer.stranded, [P]);
    assert!(answer.map.moved.is_empty());
    let stranded = r.snapshot(P);
    assert_eq!(current_skills(&stranded), [taken]);
    assert!(stranded.dirty, "stays at its old key, dirty and listed");
    assert_eq!(current_skills(&r.snapshot(taken)), ["lib/s"]);
}

#[test]
fn displaced_drafts_are_forgotten_before_rekeying_and_the_incoming_draft_is_kept() {
    for destination_has_a_draft in [true, false] {
        let r = rig();
        let src = "lib/in/a.yaml";
        let dst = "lib/presets/a.yaml";
        r.loaded(POP, src, skills(&["lib/s1"]), "r1");
        r.drafts
            .write(POP, D, src, skills(&["lib/incoming"]))
            .unwrap();
        if destination_has_a_draft {
            r.loaded(MAIN, dst, skills(&["lib/s1"]), "r1");
            r.drafts.write(MAIN, D, dst, skills(&["lib/own"])).unwrap();
            r.drafts.checkpoint(true);
        }
        r.events.take();
        let answer = apply(&r, vec![row(src, dst, true)], &[], &[], &[dst]);
        assert_eq!(
            answer.map.moved,
            [MovedKey {
                from: src.into(),
                to: dst.into()
            }]
        );
        assert!(answer.stranded.is_empty());
        assert_eq!(
            current_skills(&r.snapshot(dst)),
            ["lib/incoming"],
            "{destination_has_a_draft}"
        );
        if destination_has_a_draft {
            // The displaced view is told, with the replacement's entry.
            let told = r
                .events
                .updated()
                .into_iter()
                .find(|(windows, _)| windows == &[MAIN.to_owned()])
                .expect("the displaced view hears it");
            assert_eq!(told.1.map.unwrap().displaced, [dst]);
            assert_eq!(current_skills(&told.1.entry), ["lib/incoming"]);
            r.drafts.checkpoint(false);
            assert_eq!(
                current_skills_of_file(&r.disk.file(D, dst).unwrap()),
                ["lib/incoming"]
            );
        }
    }
}

#[test]
fn a_displaced_view_with_nothing_in_its_place_is_told_and_reopens_an_empty_entry() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/own"])).unwrap();
    r.events.take();
    apply(&r, vec![], &[], &[], &[P]);
    let told = r.events.updated();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, [MAIN]);
    assert_eq!(told[0].1.entry.current, None);
    assert_eq!(told[0].1.map.as_ref().unwrap().displaced, [P]);
    let reopened = r.drafts.open(MAIN, D, P).unwrap();
    assert_eq!(reopened.current, None, "the displaced draft is gone");
}

#[test]
fn a_displaced_view_reopened_on_the_replacement_receives_its_edits() {
    let r = rig();
    let src = "lib/in/a.yaml";
    r.loaded(POP, src, skills(&["lib/s1"]), "r1");
    r.drafts
        .write(POP, D, src, skills(&["lib/incoming"]))
        .unwrap();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    apply(&r, vec![row(src, P, true)], &[], &[], &[P]);
    r.drafts.open(MAIN, D, P).unwrap();
    r.events.take();
    r.drafts.write(POP, D, P, skills(&["lib/edited"])).unwrap();
    assert_eq!(r.events.updated()[0].0, [MAIN]);
}

#[test]
fn the_map_reaches_every_view_of_that_daemon_and_the_sender_gets_it_in_the_answer() {
    let r = rig();
    let other = "lib/presets/o.yaml";
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.loaded(POP, other, skills(&["lib/unrelated"]), "r1");
    // A view of another daemon's draft hears nothing of this daemon's map.
    r.loaded_of(D2, "slot-popup-2", P, skills(&["lib/s1"]), "r1");
    r.events.take();
    let answer = apply(&r, vec![row("lib/s1", "lib/s2", true)], &[], &[], &[]);
    assert_eq!(answer.map.mapping, [row("lib/s1", "lib/s2", true)]);
    let heard = r.events.updated();
    let windows: Vec<&[String]> = heard
        .iter()
        .map(|(windows, _)| windows.as_slice())
        .collect();
    assert_eq!(windows, [[MAIN.to_owned()], [POP.to_owned()]]);
    for (_, notice) in &heard {
        assert_eq!(notice.map.as_ref().unwrap().op, answer.map.op);
    }
    let again = apply(&r, vec![row("lib/s2", "lib/s3", true)], &[], &[], &[]);
    assert!(again.map.op > answer.map.op, "one op id per operation");
}

#[test]
fn a_refresh_after_the_rewrite_takes_the_file_rev_without_the_hint_only_when_the_file_holds_just_the_rewrite(
) {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1", "lib/e"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s1"])).unwrap();
    let before_rewrite = r.snapshot(P).rev;
    apply(&r, vec![row("lib/s1", "lib/s2", true)], &[], &[P], &[]);
    let after_rewrite = r.snapshot(P).rev;

    // A read started before the rewrite neither moves base_rev nor uses up the pass.
    let early = r
        .drafts
        .refresh(
            MAIN,
            D,
            P,
            before_rewrite,
            skills(&["lib/s2", "lib/e"]),
            "r2".into(),
        )
        .unwrap();
    assert!(early.hint);
    // A read after it that holds more than the rewrite shows the hint and uses up the pass.
    let other = r
        .drafts
        .refresh(MAIN, D, P, after_rewrite, skills(&["lib/zz"]), "r3".into());
    assert!(other.unwrap().hint);
    let late = r
        .drafts
        .refresh(
            MAIN,
            D,
            P,
            after_rewrite,
            skills(&["lib/s2", "lib/e"]),
            "r2".into(),
        )
        .unwrap();
    assert!(late.hint, "the pass was used up by the read before");

    // Fresh rewrite: the first read after it holding just the rewrite takes its rev quietly.
    apply(&r, vec![row("lib/s2", "lib/s4", true)], &[], &[P], &[]);
    let after = r.snapshot(P).rev;
    let quiet = r
        .drafts
        .refresh(MAIN, D, P, after, skills(&["lib/s4", "lib/e"]), "r4".into())
        .unwrap();
    assert!(!quiet.hint);
    assert_eq!(quiet.entry.base_rev.as_deref(), Some("r4"));
    assert!(quiet.entry.dirty, "its lists stay");
}

#[tokio::test]
async fn save_all_saves_a_viewless_draft_whose_file_holds_just_a_structural_rewrite_also_after_a_restart(
) {
    for restart in [false, true] {
        let r = rig();
        r.loaded(MAIN, P, lists(&["lib/s1", "lib/e"], &[], &["C:/x"]), "r1");
        r.drafts
            .write(MAIN, D, P, lists(&["lib/s1"], &[], &["C:/x"]))
            .unwrap();
        r.drafts.close(MAIN, D, P).unwrap();
        apply(&r, vec![row("lib/s1", "lib/s2", true)], &[], &[P], &[]);
        let r = if restart {
            r.drafts.checkpoint(true);
            let fresh = rig();
            *fresh.disk.files.lock().unwrap() = r.disk.files.lock().unwrap().clone();
            fresh
        } else {
            r
        };
        // The file as preset.get reads it: rows carry more fields, folders come back as objects.
        *r.daemon.get.lock().unwrap() = Ok(obj(json!({
            "rev": "r2",
            "skills": [
                { "path": "lib/s2", "backend": null, "line": 1, "state": null, "fields": null },
                { "path": "lib/e", "backend": null, "line": 2, "state": null, "fields": null },
            ],
            "presets": [],
            "folders": [{ "path": "C:/x", "line": 3, "status": "ok", "status_why": null }],
            "description": null,
        })));
        let answers = r.drafts.save_all(D).await.unwrap();
        assert_eq!(
            outcome(&answers[0]),
            &SaveOutcome::Saved { same: true },
            "restart {restart}"
        );
        assert_eq!(
            r.daemon.saves(),
            [obj(
                json!({ "path": P, "skills": [{ "path": "lib/s2", "backend": null }] })
            )],
            "restart {restart}"
        );
    }
}

#[test]
fn trashed_drops_drafts_at_or_under_the_paths_with_their_files_and_keeps_the_rest() {
    let r = rig();
    let kept = "lib/presets/kept.yaml";
    for path in [
        "lib/del/a.yaml",
        "lib/del/sub/b.yaml",
        kept,
        "lib/delx.yaml",
    ] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    r.drafts.checkpoint(true);
    let answer = apply(&r, vec![], &[], &[], &["lib/del"]);
    assert_eq!(
        answer.map.displaced,
        ["lib/del/a.yaml", "lib/del/sub/b.yaml"]
    );
    r.drafts.checkpoint(false);
    assert!(r.disk.file(D, "lib/del/a.yaml").is_none());
    assert!(r.disk.file(D, "lib/del/sub/b.yaml").is_none());
    assert!(r.disk.file(D, kept).is_some());
    let listed: Vec<String> = r
        .drafts
        .list(D)
        .unwrap()
        .drafts
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(
        listed,
        ["lib/delx.yaml", kept],
        "a failed item (not passed) keeps its draft"
    );
    assert_eq!(
        r.drafts
            .save(Some(MAIN), D, "lib/del/a.yaml")
            .await_now()
            .unwrap_err()
            .code,
        DRAFT_GONE
    );
}

/// Runs a future that never waits (its port answers at once) to its end.
trait AwaitNow: std::future::Future + Sized {
    fn await_now(self) -> Self::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(self)
    }
}
impl<F: std::future::Future> AwaitNow for F {}

#[test]
fn a_windows_destroy_drops_its_view_counts() {
    let r = rig();
    let clean = "lib/presets/clean.yaml";
    r.loaded(POP, clean, skills(&["lib/s1"]), "r1");
    r.loaded(POP, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(POP, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.window_destroyed(POP);
    assert_eq!(
        r.drafts
            .write(POP, D, clean, skills(&["lib/x"]))
            .unwrap_err()
            .code,
        DRAFT_GONE,
        "a clean draft with no view went"
    );
    // The dirty one stays, now with no view: its save checks the file first.
    *r.daemon.get.lock().unwrap() = Ok(obj(json!({ "rev": "r1", "skills": [] })));
    r.drafts.save(None, D, P).await_now().unwrap();
    assert_eq!(*r.daemon.gets.lock().unwrap(), [P]);
}

// ── Persistence ───────────────────────────────────────────────────────────────────────────────

#[test]
fn a_checkpoint_waits_for_the_delay_after_the_last_change() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    assert_eq!(
        r.drafts.next_checkpoint(),
        None,
        "a clean draft writes nothing"
    );
    let start = r.at();
    let rev = r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    assert_eq!(r.drafts.next_checkpoint(), Some(start + CHECKPOINT_DELAY));
    r.advance(CHECKPOINT_DELAY - Duration::from_millis(1));
    r.drafts.checkpoint(false);
    assert!(r.disk.file(D, P).is_none());
    r.advance(Duration::from_millis(1));
    r.drafts.checkpoint(false);
    let written = r.disk.file(D, P).unwrap();
    assert_eq!(written.rev, rev);
    assert_eq!(written.current, skills(&["lib/s2"]));
    assert_eq!(written.baseline, skills(&["lib/s1"]));
    assert_eq!(written.base_rev.as_deref(), Some("r1"));
    assert_eq!(r.drafts.next_checkpoint(), None);
}

#[test]
fn continuous_editing_is_written_at_the_maximum_interval() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    let start = r.at();
    let step = Duration::from_millis(500);
    let mut n = 0;
    while r.at() + step < start + CHECKPOINT_MAX_INTERVAL {
        n += 1;
        r.drafts
            .write(MAIN, D, P, skills(&[&format!("lib/w{n}")]))
            .unwrap();
        r.advance(step);
        r.drafts.checkpoint(false);
        assert!(
            r.disk.file(D, P).is_none(),
            "not yet at {:?}",
            r.at() - start
        );
    }
    r.drafts.write(MAIN, D, P, skills(&["lib/last"])).unwrap();
    assert_eq!(
        r.drafts.next_checkpoint(),
        Some(start + CHECKPOINT_MAX_INTERVAL)
    );
    r.advance(start + CHECKPOINT_MAX_INTERVAL - r.at());
    r.drafts.checkpoint(false);
    assert_eq!(r.disk.file(D, P).unwrap().current, skills(&["lib/last"]));
}

#[test]
fn a_draft_turned_clean_loses_its_file() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.checkpoint(true);
    assert!(r.disk.file(D, P).is_some());
    r.drafts.revert(Some(MAIN), D, P).unwrap();
    r.advance(CHECKPOINT_DELAY);
    r.drafts.checkpoint(false);
    assert!(r.disk.names().is_empty());
}

#[test]
fn quit_writes_every_pending_draft_at_once() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    assert_eq!(r.drafts.hold_quit(), QuitStep::Go);
    assert_eq!(r.disk.file(D, P).unwrap().current, skills(&["lib/s2"]));
    assert_eq!(r.drafts.quit_held(), None);
}

// ADR-0557: what a phone does when its app is suspended.
#[test]
fn a_checkpoint_of_everything_writes_before_the_delay_and_the_store_stays_open() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();

    assert!(r.drafts.checkpoint(true).is_empty(), "nothing is left over");

    assert_eq!(r.disk.file(D, P).unwrap().current, skills(&["lib/s2"]));
    assert_eq!(r.drafts.quit_held(), None);
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    r.advance(CHECKPOINT_DELAY);
    r.drafts.checkpoint(false);
    assert_eq!(r.disk.file(D, P).unwrap().current, skills(&["lib/s3"]));
}

#[test]
fn a_failed_write_keeps_the_draft_and_raises_unwritten_until_a_write_succeeds() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.disk.fail_writes.store(true, Ordering::SeqCst);
    r.advance(CHECKPOINT_DELAY);
    r.events.take();
    r.drafts.checkpoint(false);
    assert_eq!(r.events.take(), [Heard::Unwritten(true)]);
    assert!(r.drafts.list(D).unwrap().unwritten);
    assert!(r.snapshot(P).dirty, "the draft stays in memory");
    assert_eq!(
        r.drafts.next_checkpoint(),
        Some(r.at() + CHECKPOINT_MAX_INTERVAL),
        "tried again at the tick"
    );
    r.advance(CHECKPOINT_MAX_INTERVAL);
    let tried = r.disk.attempts().len();
    r.drafts.checkpoint(false);
    assert_eq!(r.disk.attempts().len(), tried + 1, "the retry ran");
    assert!(
        r.events.take().is_empty(),
        "one signal while it keeps failing"
    );

    r.disk.fail_writes.store(false, Ordering::SeqCst);
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    assert_eq!(
        r.drafts.next_checkpoint(),
        Some(r.at() + CHECKPOINT_DELAY),
        "the next change tries again sooner"
    );
    r.advance(CHECKPOINT_DELAY);
    r.events.take();
    r.drafts.checkpoint(false);
    assert_eq!(r.events.take(), [Heard::Unwritten(false)]);
    assert!(!r.drafts.list(D).unwrap().unwritten);
    assert!(r.disk.file(D, P).is_some());
}

#[test]
fn a_failed_final_write_holds_the_quit_and_a_failed_save_there_keeps_it_held() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.disk.fail_writes.store(true, Ordering::SeqCst);
    let held = asked(r.drafts.hold_quit());
    assert_eq!(
        held.drafts,
        [HeldDraft {
            daemon_id: D.into(),
            path: P.into(),
            saving: false,
        }]
    );
    assert!(r.events.take().contains(&Heard::QuitHeld(held.clone())));
    assert_eq!(r.drafts.quit_held(), Some(held.clone()));

    // [Save] in the question fails: the draft stays dirty, the quit stays held.
    r.daemon
        .answers
        .lock()
        .unwrap()
        .push_back(Err(DaemonFailure::NoAnswer("link lost".into())));
    let failed = r.drafts.save(Some(MAIN), D, P).await_now().unwrap();
    assert!(matches!(outcome(&failed), SaveOutcome::NoAnswer { .. }));
    assert!(r.events.unblocked().is_empty());
    assert_eq!(r.drafts.quit_held(), Some(held.clone()));

    // Saved: the quit of this hold goes on, once, and its final write has nothing left to hold it.
    r.drafts.save(Some(MAIN), D, P).await_now().unwrap();
    assert_eq!(r.events.unblocked(), [held.hold]);
    assert_eq!(r.drafts.quit_held(), None);
    assert!(r.drafts.take_resume(held.hold));
    assert!(!r.drafts.take_resume(held.hold), "once");
    assert_eq!(r.drafts.hold_quit(), QuitStep::Go);
}

#[test]
fn a_held_quit_goes_on_only_once_every_held_draft_is_answered() {
    let r = rig();
    for path in ["lib/a.yaml", "lib/b.yaml"] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    r.disk.fail_writes.store(true, Ordering::SeqCst);
    let held = asked(r.drafts.hold_quit());
    assert_eq!(held.drafts.len(), 2, "both pending drafts are named");
    r.events.take();
    r.drafts.revert(Some(MAIN), D, "lib/a.yaml").unwrap();
    assert!(
        r.events.unblocked().is_empty(),
        "one draft still unanswered"
    );
    apply(&r, vec![], &[], &[], &["lib/b.yaml"]);
    assert_eq!(r.events.unblocked(), [held.hold]);
    r.drafts
        .write(MAIN, D, "lib/a.yaml", skills(&["lib/s3"]))
        .unwrap();
    assert!(r.events.unblocked().is_empty(), "once");
}

// ADR-0451: [Cancel] ends only the hold it names; one that comes after the answers stops the quit already posted.
#[test]
fn cancel_ends_only_the_hold_it_names_and_stops_a_posted_quit() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.disk.fail_writes.store(true, Ordering::SeqCst);
    let first = asked(r.drafts.hold_quit());
    assert!(
        !r.drafts.cancel_quit(first.hold + 1),
        "another hold's [Cancel]"
    );
    assert!(r.drafts.cancel_quit(first.hold));
    assert!(
        !r.drafts.cancel_quit(first.hold),
        "a repeated [Cancel] changes nothing"
    );
    assert_eq!(r.drafts.quit_held(), None);

    // The answers release the hold and post its quit; a [Cancel] that arrives before the posted quit runs stops it.
    let second = asked(r.drafts.hold_quit());
    assert!(second.hold > first.hold);
    r.events.take();
    r.drafts.revert(Some(MAIN), D, P).unwrap();
    assert_eq!(r.events.unblocked(), [second.hold]);
    assert!(r.drafts.cancel_quit(second.hold));
    assert!(
        !r.drafts.take_resume(second.hold),
        "the posted quit does not go on"
    );
}

// ADR-0338 decision 10: a change that lands while the final writes run is written too before the quit goes on, and the store
//   takes no change after that.
#[test]
fn a_change_landing_during_the_final_write_is_written_before_the_quit_goes_on() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.loaded(MAIN, "lib/b.yaml", skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts
        .write(MAIN, D, "lib/b.yaml", skills(&["lib/b2"]))
        .unwrap();
    let drafts = r.drafts.clone();
    *r.disk.during_write.lock().unwrap() = Some(Box::new(move || {
        drafts.write(MAIN, D, P, skills(&["lib/late"])).unwrap();
    }));
    assert_eq!(r.drafts.hold_quit(), QuitStep::Go);
    assert_eq!(r.disk.file(D, P).unwrap().current, skills(&["lib/late"]));
    assert_eq!(
        r.disk.file(D, "lib/b.yaml").unwrap().current,
        skills(&["lib/b2"])
    );
    let refused = r
        .drafts
        .write(MAIN, D, P, skills(&["lib/after"]))
        .unwrap_err();
    assert_eq!(refused.code, QUITTING);
}

// ── The fix round's regressions ────────────────────────────────────────────────────────────────

#[test]
fn a_draft_turned_clean_during_its_first_write_loses_that_file() {
    for back_to_baseline in [false, true] {
        let r = rig();
        r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
        let drafts = r.drafts.clone();
        *r.disk.during_write.lock().unwrap() = Some(Box::new(move || {
            if back_to_baseline {
                drafts.write(MAIN, D, P, skills(&["lib/s1"])).unwrap();
            } else {
                drafts.revert(Some(MAIN), D, P).unwrap();
            }
        }));
        r.advance(CHECKPOINT_DELAY);
        r.drafts.checkpoint(false);
        assert!(
            r.disk.file(D, P).is_some(),
            "the write landed after the revert"
        );
        let due = r
            .drafts
            .next_checkpoint()
            .expect("its removal is scheduled");
        r.advance(due - r.at());
        r.drafts.checkpoint(false);
        assert!(
            r.disk.names().is_empty(),
            "back_to_baseline {back_to_baseline}"
        );
    }
}

#[test]
fn the_quit_removes_a_file_left_by_a_draft_turned_clean_during_its_write() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let drafts = r.drafts.clone();
    *r.disk.during_write.lock().unwrap() = Some(Box::new(move || {
        drafts.revert(Some(MAIN), D, P).unwrap();
    }));
    assert_eq!(r.drafts.hold_quit(), QuitStep::Go);
    assert!(r.disk.names().is_empty());
}

#[tokio::test]
async fn an_identity_read_across_a_reconnect_is_not_used() {
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let (drafts, daemon) = (r.drafts.clone(), r.daemon.clone());
    *r.daemon.during_id_read.lock().unwrap() = Some(Box::new(move || {
        daemon.reconnect(D2);
        drafts.link_down();
    }));
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(outcome(&answer), &SaveOutcome::LinkChanged);
    assert!(r.daemon.saves().is_empty());
    assert!(answer.entry.unwrap().dirty);
}

#[tokio::test]
async fn a_reconnect_between_the_check_and_the_send_refuses_the_save() {
    let r = rig();
    r.drafts.link_up(r.daemon.live()).await;
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    // The watch never showed the drop: the store still holds the old connection's id.
    r.daemon.reconnect(D2);
    let answer = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(outcome(&answer), &SaveOutcome::LinkChanged);
    assert!(
        r.daemon.saves().is_empty(),
        "nothing reached the new daemon"
    );
    assert!(!answer.entry.unwrap().baseline_unknown, "nothing was sent");
    // The stale id is gone: the next save reads the connected daemon and refuses.
    let again = r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(
        outcome(&again),
        &SaveOutcome::DaemonChanged {
            connected: D2.into()
        }
    );
}

#[tokio::test]
async fn a_viewless_check_read_on_a_replaced_connection_refuses_the_save() {
    let r = rig();
    r.drafts.link_up(r.daemon.live()).await;
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.close(MAIN, D, P).unwrap();
    r.daemon.reconnect(D);
    let answers = r.drafts.save_all(D).await.unwrap();
    assert_eq!(outcome(&answers[0]), &SaveOutcome::LinkChanged);
    assert!(r.daemon.gets.lock().unwrap().is_empty());
    assert!(r.daemon.saves().is_empty());
}

#[tokio::test]
async fn a_link_up_read_answered_on_another_connection_is_not_kept() {
    let r = rig();
    let first = r.daemon.live();
    r.daemon.reconnect(D);
    r.drafts.link_up(first).await;
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.save(Some(MAIN), D, P).await.unwrap();
    assert_eq!(
        *r.daemon.id_reads.lock().unwrap(),
        2,
        "the save read the id again"
    );
}

#[test]
fn a_moved_drafts_old_file_stays_until_its_new_file_is_written() {
    let r = rig();
    let to = "lib/presets/b.yaml";
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.checkpoint(true);
    r.disk
        .fail_names
        .lock()
        .unwrap()
        .insert(name_of(&key_for(D, to)));
    apply(&r, vec![row(P, to, true)], &[], &[], &[]);
    r.drafts.checkpoint(true);
    assert!(r.disk.file(D, to).is_none());
    assert_eq!(
        r.disk.file(D, P).unwrap().current,
        skills(&["lib/s2"]),
        "the only backup is kept"
    );
    r.disk.fail_names.lock().unwrap().clear();
    r.drafts.checkpoint(true);
    assert!(r.disk.file(D, P).is_none());
    assert_eq!(r.disk.file(D, to).unwrap().path, to);
}

#[test]
fn a_restored_file_under_an_old_name_stays_until_the_proper_one_is_written() {
    let r = rig();
    r.disk.put_as(
        "0000000000000000.json".into(),
        &draft_file(D, P, 7, &["lib/s2"], &["lib/s1"]),
    );
    r.disk
        .fail_names
        .lock()
        .unwrap()
        .insert(name_of(&key_for(D, P)));
    assert_eq!(r.drafts.list(D).unwrap().drafts.len(), 1);
    r.drafts.checkpoint(true);
    assert_eq!(r.disk.names(), ["0000000000000000.json"]);
    r.disk.fail_names.lock().unwrap().clear();
    r.drafts.checkpoint(true);
    assert_eq!(r.disk.names(), [name_of(&key_for(D, P))]);
}

#[test]
fn a_failed_folder_read_is_tried_again_on_the_next_command() {
    let r = rig();
    r.disk.put(&draft_file(D, P, 7, &["lib/s2"], &["lib/s1"]));
    r.disk.fail_folder.store(true, Ordering::SeqCst);
    assert!(r.drafts.list(D).unwrap().drafts.is_empty());
    r.disk.fail_folder.store(false, Ordering::SeqCst);
    let listed: Vec<String> = r
        .drafts
        .list(D)
        .unwrap()
        .drafts
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(listed, [P]);
}

#[test]
fn a_draft_made_while_its_file_was_unreadable_does_not_write_over_it() {
    let r = rig();
    let kept = draft_file(D, P, 7, &["lib/kept"], &["lib/s1"]);
    r.disk.put(&kept);
    let name = name_of(&key_for(D, P));
    r.disk.unreadable.lock().unwrap().insert(name.clone());
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/new"])).unwrap();
    r.drafts.checkpoint(true);
    assert!(!r.disk.attempts().contains(&name));
    assert!(r.drafts.list(D).unwrap().unwritten, "shown, not silent");
    // Readable again: the file is still left alone — the draft made meanwhile does not replace it.
    r.disk.unreadable.lock().unwrap().clear();
    r.drafts.checkpoint(true);
    assert!(!r.disk.attempts().contains(&name));
    assert_eq!(r.disk.file(D, P), Some(kept));
}

#[test]
fn a_file_of_a_newer_version_or_out_of_range_is_left_on_disk_and_not_written_over() {
    for (text, why) in [
        (r#"{"version":99}"#.to_owned(), "newer"),
        (
            String::from_utf8(disk::encode(&draft_file(
                D,
                P,
                MAX_REV + 1,
                &["lib/s2"],
                &["lib/s1"],
            )))
            .unwrap(),
            "rev out of range",
        ),
    ] {
        let r = rig();
        let name = name_of(&key_for(D, P));
        r.disk
            .files
            .lock()
            .unwrap()
            .insert(name.clone(), text.clone());
        r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, P, skills(&["lib/new"])).unwrap();
        r.drafts.checkpoint(true);
        assert!(!r.disk.attempts().contains(&name), "{why}");
        assert_eq!(r.disk.files.lock().unwrap()[&name], text, "{why}");
    }
}

#[tokio::test]
async fn a_restored_file_with_a_bad_path_is_left_on_disk_and_save_all_goes_on() {
    let r = rig();
    r.disk.put_as(
        "bad.json".into(),
        &draft_file(D, "lib/../x.yaml", 3, &["lib/s2"], &["lib/s1"]),
    );
    r.disk.put(&draft_file(D, P, 4, &["lib/s2"], &["lib/s1"]));
    *r.daemon.get.lock().unwrap() = Ok(obj(json!({ "rev": "r1", "skills": [] })));
    let listed: Vec<String> = r
        .drafts
        .list(D)
        .unwrap()
        .drafts
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(listed, [P]);
    let answers = r.drafts.save_all(D).await.unwrap();
    assert_eq!(outcome(&answers[0]), &SaveOutcome::Saved { same: true });
    r.drafts.checkpoint(true);
    assert!(r.disk.names().contains(&"bad.json".to_owned()));
}

#[test]
fn an_unrelated_successful_write_does_not_clear_the_warning() {
    let r = rig();
    for path in ["lib/a.yaml", "lib/b.yaml"] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    r.disk
        .fail_names
        .lock()
        .unwrap()
        .insert(name_of(&key_for(D, "lib/a.yaml")));
    r.drafts.checkpoint(true);
    assert!(r.disk.file(D, "lib/b.yaml").is_some());
    assert!(r.drafts.list(D).unwrap().unwritten);
    r.drafts
        .write(MAIN, D, "lib/b.yaml", skills(&["lib/b3"]))
        .unwrap();
    r.drafts.checkpoint(true);
    assert!(
        r.drafts.list(D).unwrap().unwritten,
        "a's draft still has no file"
    );
    r.events.take();
    r.drafts.revert(Some(MAIN), D, "lib/a.yaml").unwrap();
    assert!(
        !r.drafts.list(D).unwrap().unwritten,
        "nothing unwritten is left"
    );
    assert!(r.events.take().contains(&Heard::Unwritten(false)));
}

#[tokio::test]
async fn a_viewless_draft_that_turns_clean_goes() {
    for how in ["discard", "save"] {
        let r = rig();
        r.disk.put(&draft_file(D, P, 7, &["lib/s2"], &["lib/s1"]));
        *r.daemon.get.lock().unwrap() = Ok(obj(json!({ "rev": "r1", "skills": [] })));
        assert_eq!(r.drafts.list(D).unwrap().drafts.len(), 1);
        match how {
            "discard" => {
                r.drafts.discard_all(D).unwrap();
            }
            _ => {
                r.drafts.save_all(D).await.unwrap();
            }
        }
        assert!(!r.held(P), "{how}: the entry went");
        r.drafts.checkpoint(true);
        assert!(r.disk.names().is_empty(), "{how}: with its file");
    }
}

#[test]
fn two_spellings_of_one_preset_are_one_draft_where_the_platform_folds_case() {
    let r = rig();
    let upper = "lib/presets/A.yaml";
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let other = r.drafts.open(POP, D, upper).unwrap();
    if path_key(upper) == path_key(P) {
        assert_eq!(other.path, P, "the first spelling is kept");
        assert_eq!(current_skills(&other), ["lib/s2"]);
    } else {
        assert_eq!(other.current, None, "case-sensitive: another preset");
    }
}

#[test]
fn a_chained_move_keeps_both_drafts() {
    let r = rig();
    let (a, b, c) = ("lib/a.yaml", "lib/b.yaml", "lib/c.yaml");
    r.loaded(MAIN, a, skills(&["lib/from-a"]), "r1");
    r.loaded(MAIN, b, skills(&["lib/from-b"]), "r1");
    let answer = apply(&r, vec![row(b, c, true), row(a, b, true)], &[], &[], &[]);
    assert!(answer.stranded.is_empty());
    assert_eq!(current_skills(&r.snapshot(c)), ["lib/from-b"]);
    assert_eq!(current_skills(&r.snapshot(b)), ["lib/from-a"]);
    assert!(!r.held(a));
}

#[test]
fn a_draft_holds_lists_only_and_sizes_are_capped() {
    let r = rig();
    r.drafts.open(MAIN, D, P).unwrap();
    for bad in [
        obj(json!({ "path": [] })),
        obj(json!({ "base_rev": [] })),
        obj(json!({ "skills": "lib/s" })),
        obj(json!({ "skills": [1] })),
        obj(json!({ "skills": [{ "path": 1 }] })),
        obj(json!({ "skills": vec![json!("lib/s"); MAX_LIST_ITEMS + 1] })),
    ] {
        let refused = r
            .drafts
            .refresh(MAIN, D, P, 0, bad.clone(), "r1".into())
            .unwrap_err();
        assert_eq!(refused.code, INVALID_ARGUMENT, "{bad:?}");
    }
    let long_rev = "r".repeat(MAX_FILE_REV_CHARS + 1);
    assert_eq!(
        r.drafts
            .refresh(MAIN, D, P, 0, skills(&[]), long_rev)
            .unwrap_err()
            .code,
        INVALID_ARGUMENT
    );
    let too_many = vec!["lib/x".to_owned(); MAX_MAP_PATHS + 1];
    assert_eq!(
        r.drafts
            .apply_map(D, vec![], too_many.clone(), vec![], vec![], vec![])
            .unwrap_err()
            .code,
        INVALID_ARGUMENT
    );
    assert_eq!(
        r.drafts
            .apply_map(D, vec![], vec![], too_many, vec![], vec![])
            .unwrap_err()
            .code,
        INVALID_ARGUMENT
    );
}

#[tokio::test(start_paused = true)]
async fn the_checkpoint_loop_writes_at_the_delay_and_a_change_moves_it() {
    let base = Instant::now();
    let start = tokio::time::Instant::now();
    let clock: Clock = Arc::new(move || base + (tokio::time::Instant::now() - start));
    let r = rig_with(clock.clone(), Arc::new(Mutex::new(base)));
    tokio::spawn(r.drafts.clone().run_checkpoints());
    let opened = r.drafts.open(MAIN, D, P).unwrap();
    r.drafts
        .refresh(MAIN, D, P, opened.rev, skills(&["lib/s1"]), "r1".into())
        .unwrap();
    let (wrote, mut writes) = tokio::sync::mpsc::unbounded_channel();
    let arm = |r: &Rig| {
        let wrote = wrote.clone();
        *r.disk.during_write.lock().unwrap() = Some(Box::new(move || {
            wrote.send(()).unwrap();
        }));
    };

    arm(&r);
    let first = clock();
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    writes.recv().await.unwrap();
    assert_eq!(
        r.disk.attempts.lock().unwrap()[0].1,
        first + CHECKPOINT_DELAY
    );

    // A change before the next write is due moves it to a delay after that change.
    arm(&r);
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let last = clock();
    r.drafts.write(MAIN, D, P, skills(&["lib/s4"])).unwrap();
    writes.recv().await.unwrap();
    assert_eq!(
        r.disk.attempts.lock().unwrap()[1].1,
        last + CHECKPOINT_DELAY
    );
}

// ── Pure parts ────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_read_view_projects_onto_the_stored_shape() {
    let stored = obj(json!({
        "skills": [{ "path": "lib/s", "backend": null }],
        "presets": [{ "path": "lib/p" }],
        "folders": ["C:/x"],
        "hooks": [],
    }));
    let read = obj(json!({
        "rev": "r1",
        "skills": [{ "path": "lib/s", "backend": null, "line": 1, "state": null }],
        "presets": [{ "path": "lib/p", "backend": null, "line": 2, "state": null }],
        "folders": [{ "path": "C:/x", "line": 3, "status": "ok", "status_why": null }],
        "hooks": [],
        "description": "not a list the draft stores",
    }));
    assert_eq!(rewrite::project_read(&read, &stored), stored);
    let more = obj(
        json!({ "hooks": [{ "path": "lib/h", "backend": null }], "skills": [], "presets": [], "folders": [] }),
    );
    assert_ne!(
        rewrite::project_read(&more, &stored),
        stored,
        "an empty stored list equals only an empty read"
    );
}

// ── Review round 2 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn a_draft_renamed_back_takes_its_old_file_as_its_backup_again() {
    let r = rig();
    let to = "lib/presets/b.yaml";
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    r.drafts.checkpoint(true);
    r.disk
        .fail_names
        .lock()
        .unwrap()
        .insert(name_of(&key_for(D, to)));
    apply(&r, vec![row(P, to, true)], &[], &[], &[]);
    r.drafts.checkpoint(true);
    r.disk.fail_names.lock().unwrap().clear();
    apply(&r, vec![row(to, P, true)], &[], &[], &[]);
    r.drafts.write(MAIN, D, P, skills(&["lib/s3"])).unwrap();
    r.drafts.checkpoint(true);
    assert_eq!(
        r.disk.file(D, P).unwrap().current,
        skills(&["lib/s3"]),
        "written over in place"
    );
    assert!(!r.drafts.list(D).unwrap().unwritten);
    assert_eq!(r.disk.names(), [name_of(&key_for(D, P))]);
}

#[test]
fn a_draft_opened_while_its_file_was_unreadable_is_restored_into_once_readable() {
    let r = rig();
    let name = name_of(&key_for(D, P));
    r.disk.put(&draft_file(D, P, 7, &["lib/kept"], &["lib/s1"]));
    r.disk.unreadable.lock().unwrap().insert(name.clone());
    let opened = r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    assert!(!opened.dirty);
    r.disk.unreadable.lock().unwrap().clear();
    r.events.take();
    let listed: Vec<String> = r
        .drafts
        .list(D)
        .unwrap()
        .drafts
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(listed, [P], "the backup is back");
    let told = r.events.updated();
    assert_eq!(told[0].0, [MAIN], "its view is told");
    assert_eq!(current_skills(&told[0].1.entry), ["lib/kept"]);
    assert!(
        told[0].1.entry.rev > opened.rev,
        "above what the view holds"
    );
    r.drafts.checkpoint(true);
    assert!(r.disk.attempts().contains(&name), "its own file again");
}

#[test]
fn a_draft_edited_while_its_file_was_unreadable_keeps_the_file_apart() {
    let r = rig();
    let name = name_of(&key_for(D, P));
    let kept = draft_file(D, P, 7, &["lib/kept"], &["lib/s1"]);
    r.disk.put(&kept);
    r.disk.unreadable.lock().unwrap().insert(name.clone());
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/new"])).unwrap();
    r.drafts.write(MAIN, D, P, skills(&["lib/s1"])).unwrap();
    r.disk.unreadable.lock().unwrap().clear();
    r.drafts.checkpoint(true);
    assert_eq!(
        current_skills(&r.snapshot(P)),
        ["lib/s1"],
        "not restored into an edited draft"
    );
    assert_eq!(r.disk.file(D, P), Some(kept));
}

// FIX 2 (r3): the quit never waits on the main thread for a save — the hold is unasked while the save is out, and the quit
//   runs again (judging the files after the save) once it settles.
#[test]
fn the_quit_waits_for_a_save_in_flight_unasked_and_runs_again_once_it_settles() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let r = rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = rt.spawn(async move { drafts.save(Some(MAIN), D, P).await });
    rt.block_on(r.daemon.sent.notified());
    r.events.take();

    // Answers at once with the save still out: nothing asked, nothing released, the store still open.
    let QuitStep::Waiting(hold) = r.drafts.hold_quit() else {
        panic!("a save in flight keeps the quit unasked");
    };
    assert_eq!(r.drafts.quit_held(), None, "not asked");
    assert!(r
        .events
        .take()
        .iter()
        .all(|heard| !matches!(heard, Heard::QuitHeld(_) | Heard::QuitUnblocked(_))));
    assert!(
        !r.drafts.take_resume(hold),
        "not released while the save is out"
    );

    answer_save.send(Ok("r2".to_owned())).unwrap();
    rt.block_on(saving).unwrap().unwrap();
    assert_eq!(
        r.events.unblocked(),
        [hold],
        "the settled save releases the hold"
    );
    assert!(r.drafts.take_resume(hold));
    assert_eq!(r.drafts.hold_quit(), QuitStep::Go);
    assert!(
        r.disk.names().is_empty(),
        "no stale dirty file is left for the next start"
    );
}

/// A rig on tokio's paused clock — the store's clock follows it, so `QUIT_SAVE_WAIT` passes in virtual time.
fn paused_rig() -> Rig {
    let base = Instant::now();
    let start = tokio::time::Instant::now();
    rig_with(
        Arc::new(move || base + (tokio::time::Instant::now() - start)),
        Arc::new(Mutex::new(base)),
    )
}

// FIX 2 (r3): a save still out at the wait limit is asked about as still saving; [Don't save] while it is out does not release
//   the hold — only the save settling with the draft clean does.
#[tokio::test(start_paused = true)]
async fn a_save_still_out_at_the_wait_limit_is_asked_about_as_still_saving() {
    let r = paused_rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = tokio::spawn(async move { drafts.save(Some(MAIN), D, P).await });
    r.daemon.sent.notified().await;
    let QuitStep::Waiting(hold) = r.drafts.hold_quit() else {
        panic!("a save in flight keeps the quit unasked");
    };
    r.events.take();
    let drafts = r.drafts.clone();
    let waiting = tokio::spawn(async move { drafts.wait_out_saves(hold).await });

    tokio::time::sleep(QUIT_SAVE_WAIT - Duration::from_millis(1)).await;
    assert!(r.events.unblocked().is_empty(), "the wait has not run out");
    waiting.await.unwrap();
    assert_eq!(
        r.events.unblocked(),
        [hold],
        "the wait ran out: the quit runs again"
    );
    assert!(r.drafts.take_resume(hold));
    let held = asked(r.drafts.hold_quit());
    assert_eq!(
        held.drafts,
        [HeldDraft {
            daemon_id: D.into(),
            path: P.into(),
            saving: true,
        }]
    );
    assert!(r.events.take().contains(&Heard::QuitHeld(held.clone())));
    assert_eq!(r.drafts.quit_held(), Some(held.clone()));

    // [Don't save] while the save is out: clean, but still saving — the hold stays.
    r.drafts.revert(Some(MAIN), D, P).unwrap();
    assert!(r.events.unblocked().is_empty(), "still saving");
    assert_eq!(r.drafts.quit_held(), Some(held.clone()));

    answer_save
        .send(Err(DaemonFailure::NoAnswer("timed out".into())))
        .unwrap();
    saving.await.unwrap().unwrap();
    assert_eq!(r.events.unblocked(), [held.hold], "settled and clean");
}

// FIX 2 (r3): [Cancel] ends a wait for saves, and so does a newer hold; neither lets the ended hold's quit go on.
#[tokio::test(start_paused = true)]
async fn cancel_or_a_newer_hold_ends_a_wait_for_saves() {
    let r = paused_rig();
    r.loaded(MAIN, P, skills(&["lib/s1"]), "r1");
    r.drafts.write(MAIN, D, P, skills(&["lib/s2"])).unwrap();
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = tokio::spawn(async move { drafts.save(Some(MAIN), D, P).await });
    r.daemon.sent.notified().await;

    let QuitStep::Waiting(first) = r.drafts.hold_quit() else {
        panic!("a save in flight keeps the quit unasked");
    };
    let drafts = r.drafts.clone();
    let waiting = tokio::spawn(async move { drafts.wait_out_saves(first).await });
    let QuitStep::Waiting(second) = r.drafts.hold_quit() else {
        panic!("still waiting");
    };
    waiting.await.unwrap();
    assert!(second > first);

    let drafts = r.drafts.clone();
    let waiting = tokio::spawn(async move { drafts.wait_out_saves(second).await });
    assert!(r.drafts.cancel_quit(second));
    waiting.await.unwrap();
    // Neither wait ends in its quit: not at the limit, nor when the save settles.
    tokio::time::sleep(QUIT_SAVE_WAIT).await;
    answer_save.send(Ok("r2".to_owned())).unwrap();
    saving.await.unwrap().unwrap();
    assert!(r.events.unblocked().is_empty());
    assert!(!r.drafts.take_resume(first) && !r.drafts.take_resume(second));
    assert_eq!(r.drafts.quit_held(), None);
}

// FIX 2 (r3): a failed backup is asked about at once, with a draft still saving listed as saving beside it.
#[test]
fn a_failed_backup_is_asked_at_once_beside_a_draft_still_saving() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let r = rig();
    let (a, b) = ("lib/a.yaml", "lib/b.yaml");
    for path in [a, b] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&["lib/s2"])).unwrap();
    }
    let answer_save = r.daemon.hold_next_save();
    let drafts = r.drafts.clone();
    let saving = rt.spawn(async move { drafts.save(Some(MAIN), D, a).await });
    rt.block_on(r.daemon.sent.notified());
    r.disk
        .fail_names
        .lock()
        .unwrap()
        .insert(name_of(&key_for(D, b)));

    let held = asked(r.drafts.hold_quit());
    assert_eq!(
        held.drafts,
        [
            HeldDraft {
                daemon_id: D.into(),
                path: a.into(),
                saving: true,
            },
            HeldDraft {
                daemon_id: D.into(),
                path: b.into(),
                saving: false,
            },
        ]
    );
    // The save settling clean leaves the other draft held.
    r.events.take();
    answer_save.send(Ok("r2".to_owned())).unwrap();
    rt.block_on(saving).unwrap().unwrap();
    assert!(r.events.unblocked().is_empty(), "b is still unanswered");
    r.drafts.revert(Some(MAIN), D, b).unwrap();
    assert_eq!(r.events.unblocked(), [held.hold]);
}

#[test]
fn a_chained_move_tells_each_key_its_final_state_once() {
    let r = rig();
    let (a, b, c) = ("lib/a.yaml", "lib/b.yaml", "lib/c.yaml");
    for path in [a, b] {
        r.loaded(MAIN, path, skills(&["lib/s1"]), "r1");
        r.drafts.write(MAIN, D, path, skills(&[path])).unwrap();
    }
    r.events.take();
    apply(&r, vec![row(b, c, true), row(a, b, true)], &[], &[], &[]);
    let changed: Vec<(String, bool)> = r
        .events
        .take()
        .into_iter()
        .filter_map(|heard| match heard {
            Heard::Changed(change) => Some((change.path, change.dirty)),
            _ => None,
        })
        .collect();
    assert_eq!(
        changed,
        [(a.to_owned(), false), (c.to_owned(), true)],
        "b stays dirty throughout: no clear of b after its new draft came"
    );
}

#[test]
fn an_object_row_without_a_string_path_is_refused() {
    let r = rig();
    r.drafts.open(MAIN, D, P).unwrap();
    let refused = r
        .drafts
        .refresh(
            MAIN,
            D,
            P,
            0,
            obj(json!({ "skills": [{ "backend": null }] })),
            "r1".into(),
        )
        .unwrap_err();
    assert_eq!(refused.code, INVALID_ARGUMENT);
}
