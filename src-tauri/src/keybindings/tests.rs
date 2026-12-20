use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::store::fake::MemFiles;
use super::store::{self, FsKeybindingsFiles, KeybindingsFiles, Read, MAX_BYTES};
use super::*;

#[derive(Default)]
struct Recorder(Mutex<Vec<KeybindingsSnapshot>>);

impl KeybindingsEvents for Recorder {
    fn changed(&self, snapshot: &KeybindingsSnapshot) {
        self.0.lock().unwrap().push(snapshot.clone());
    }
}

impl Recorder {
    fn all(&self) -> Vec<KeybindingsSnapshot> {
        self.0.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn last(&self) -> KeybindingsSnapshot {
        self.all().pop().expect("a change was announced")
    }
}

fn service(files: &MemFiles) -> KeybindingsService {
    let svc = KeybindingsService::load(Box::new(files.clone()));
    svc.enable_writes();
    svc
}

/// Writes `rows` as `{ row }` entries (every row new) and answers the snapshot.
fn write(
    svc: &KeybindingsService,
    events: &Recorder,
    expected_rev: u64,
    rows: Value,
) -> Result<KeybindingsSnapshot, KeybindingsWriteError> {
    let entries = rows
        .as_array()
        .expect("rows are an array")
        .iter()
        .map(|row| json!({ "row": row }))
        .collect();
    write_and_notify(svc, events, expected_rev, entries).map(|written| written.snapshot)
}

/// Writes raw entries ([`KeybindingsEntry`] shapes, or malformed ones).
fn write_entries(
    svc: &KeybindingsService,
    events: &Recorder,
    expected_rev: u64,
    entries: Value,
) -> Result<KeybindingsWritten, KeybindingsWriteError> {
    let entries = entries.as_array().expect("entries are an array").clone();
    write_and_notify(svc, events, expected_rev, entries)
}

/// `{ keep: 0 } … { keep: n-1 }`.
fn keeps(n: usize) -> Value {
    Value::Array((0..n).map(|keep| json!({ "keep": keep })).collect())
}

fn kind(outcome: Result<KeybindingsSnapshot, KeybindingsWriteError>) -> KeybindingsWriteErrorKind {
    outcome.expect_err("the write must be refused").kind
}

fn row(key: &str) -> Value {
    json!({"key": key, "command": "tab.next", "area": "global"})
}

fn file_of(rows: Value) -> String {
    json!({"$version": 1, "bindings": rows}).to_string()
}

/// A file of `len` bytes that is valid JSON with a `$version` 2 head when `newer` — used over the cap.
fn padded(len: usize, newer: bool) -> Vec<u8> {
    let head = if newer {
        "{\"$version\":2,\"bindings\":[],\"pad\":\""
    } else {
        "{\"$version\":1,\"bindings\":[],\"pad\":\""
    };
    let tail = "\"}";
    let mut text = head.to_string();
    text.push_str(&"x".repeat(len - head.len() - tail.len()));
    text.push_str(tail);
    assert_eq!(text.len(), len);
    text.into_bytes()
}

/// Rows whose written file is exactly `len` bytes when written over a missing file.
fn rows_written_as(len: usize) -> Value {
    let rows_with = |pad: usize| json!([{"key": "f1", "command": null, "area": "global", "pad": "x".repeat(pad)}]);
    let size = |rows: &Value| {
        let doc = store::envelope(None, rows.as_array().unwrap().clone());
        store::render(&doc).unwrap().len()
    };
    let base = size(&rows_with(0));
    let rows = rows_with(len - base);
    assert_eq!(size(&rows), len);
    rows
}

#[test]
fn the_service_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<KeybindingsService>();
}

// ── load ──

#[test]
fn loading_never_touches_the_disk() {
    for files in [
        MemFiles::default(),
        MemFiles::with_text(&file_of(json!([row("f1")]))),
        MemFiles::with_text("{broken"),
        MemFiles::with_text(r#"{"$version":2,"bindings":[]}"#),
        MemFiles::with_bytes(&padded(MAX_BYTES as usize + 1, false)),
    ] {
        let before = files.bytes();
        let svc = KeybindingsService::load(Box::new(files.clone()));
        svc.get();
        let disk = files.disk();
        assert_eq!(disk.bytes, before);
        assert_eq!((disk.writes, disk.copies, disk.discarded), (0, 0, 0));
    }
}

#[test]
fn load_classifies_each_file_state() {
    let cap = MAX_BYTES as usize;
    let rows = json!([row("ctrl+shift+y")]);
    let usable = file_of(rows.clone());
    let at_cap = padded(cap, false);
    let cases: Vec<(&str, Option<Vec<u8>>, KeybindingsFile, Value)> = vec![
        ("missing", None, KeybindingsFile::Missing, json!([])),
        (
            "usable",
            Some(usable.clone().into_bytes()),
            KeybindingsFile::Ok,
            rows.clone(),
        ),
        (
            "no version key",
            Some(json!({"bindings": rows}).to_string().into_bytes()),
            KeybindingsFile::Ok,
            rows.clone(),
        ),
        (
            "leading BOM",
            Some(format!("\u{feff}{usable}").into_bytes()),
            KeybindingsFile::Ok,
            rows.clone(),
        ),
        (
            "exactly the cap",
            Some(at_cap),
            KeybindingsFile::Ok,
            json!([]),
        ),
        (
            "newer",
            Some(br#"{"$version":2,"bindings":[{"key":"f1"}]}"#.to_vec()),
            KeybindingsFile::Newer,
            json!([]),
        ),
        (
            "not JSON",
            Some(b"{broken".to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "not an object",
            Some(b"[1]".to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "no bindings",
            Some(br#"{"$version":1}"#.to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "bindings not an array",
            Some(br#"{"$version":1,"bindings":{}}"#.to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "bad version",
            Some(br#"{"$version":"1","bindings":[]}"#.to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "not UTF-8",
            Some(b"{\"bindings\":[\"\xff\xfe\"]}".to_vec()),
            KeybindingsFile::Unusable,
            json!([]),
        ),
        (
            "one byte over the cap",
            Some(padded(cap + 1, false)),
            KeybindingsFile::Oversized,
            json!([]),
        ),
        (
            "over the cap with a newer head",
            Some(padded(cap + 1, true)),
            KeybindingsFile::Oversized,
            json!([]),
        ),
    ];
    for (name, bytes, file, rows) in cases {
        let files = MemFiles::default();
        files.disk().bytes = bytes;
        let snapshot = KeybindingsService::load(Box::new(files)).get();
        assert_eq!(snapshot.rev, 0, "{name}");
        assert_eq!(snapshot.file, file, "{name}");
        assert_eq!(Value::Array(snapshot.bindings), rows, "{name}");
    }

    let files = MemFiles::with_text(&usable);
    files.disk().fail_read = true;
    let snapshot = KeybindingsService::load(Box::new(files)).get();
    assert_eq!(snapshot.file, KeybindingsFile::Unreadable);
    assert!(snapshot.bindings.is_empty(), "no earlier read to keep");
}

#[test]
fn rows_are_kept_as_raw_values_in_file_order() {
    let rows = json!([
        {"key": "Control+Tab", "command": null, "future": {"deep": [1, 2]}},
        "not an object",
        5,
        {"key": "ctrl+r", "command": "no.such.command", "area": "TERMINAL"},
        {"key": "ctrl+r", "command": null, "area": "terminal"},
    ]);
    let files = MemFiles::with_text(&file_of(rows.clone()));
    let svc = service(&files);
    assert_eq!(Value::Array(svc.get().bindings), rows);

    let events = Recorder::default();
    let mut next = rows.as_array().unwrap().clone();
    next.push(row("f2"));
    let written = write(&svc, &events, 0, Value::Array(next.clone())).unwrap();
    assert_eq!(written.bindings, next);
    assert_eq!(files.json()["bindings"], Value::Array(next));
}

#[test]
fn writes_are_refused_until_enabled() {
    let files = MemFiles::with_text("{broken");
    let svc = KeybindingsService::load(Box::new(files.clone()));
    let events = Recorder::default();
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Internal
    );
    {
        let disk = files.disk();
        assert_eq!((disk.writes, disk.copies), (0, 0));
    }
    svc.enable_writes();
    assert_eq!(write(&svc, &events, 0, json!([row("f1")])).unwrap().rev, 1);
}

// ── writes ──

/// A first write on a file known to be missing writes at once.
#[test]
fn a_first_write_on_a_missing_file_creates_it() {
    let files = MemFiles::default();
    let svc = service(&files);
    let events = Recorder::default();

    let written = write(&svc, &events, 0, json!([row("f1")])).unwrap();

    assert_eq!(
        written,
        KeybindingsSnapshot {
            rev: 1,
            file: KeybindingsFile::Ok,
            bindings: vec![row("f1")],
        }
    );
    assert_eq!(events.all(), vec![written.clone()]);
    assert_eq!(svc.get(), written);
    assert_eq!(
        files.json(),
        json!({"$version": 1, "bindings": [row("f1")]})
    );
    assert!(files.bytes().unwrap().ends_with(b"\n"));
}

#[test]
fn a_write_keeps_the_other_top_level_keys_of_a_usable_file() {
    let files =
        MemFiles::with_text(r#"{"$schema":"x","bindings":[],"future":{"a":[1]},"$version":1}"#);
    let svc = service(&files);
    write(&svc, &Recorder::default(), 0, json!([row("f1")])).unwrap();
    assert_eq!(
        files.json(),
        json!({"$schema": "x", "$version": 1, "bindings": [row("f1")], "future": {"a": [1]}})
    );
}

#[test]
fn every_row_kept_in_order_is_a_confirmation() {
    let text = file_of(json!([row("f1"), row("f2")]));
    for (name, files, entries) in [
        ("usable", MemFiles::with_text(&text), keeps(2)),
        ("missing", MemFiles::default(), json!([])),
        ("unusable", MemFiles::with_text("{broken"), json!([])),
    ] {
        let before = files.bytes();
        let svc = service(&files);
        let events = Recorder::default();
        let answer = write_entries(&svc, &events, 0, entries).unwrap();
        assert_eq!(answer.recovery, None, "{name}");
        let answer = answer.snapshot;
        assert_eq!(answer, svc.get(), "{name}");
        assert_eq!(answer.rev, 0, "{name}");
        assert_eq!(events.count(), 0, "{name}");
        let disk = files.disk();
        assert_eq!(disk.bytes, before, "{name}: no file created or changed");
        assert_eq!((disk.writes, disk.copies), (0, 0), "{name}");
    }
}

#[test]
fn a_failed_disk_write_changes_nothing() {
    let text = file_of(json!([row("f1")]));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();
    files.disk().fail_write = true;

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Internal
    );
    assert_eq!(svc.get().rev, 0);
    assert_eq!(events.count(), 0);
    assert_eq!(files.bytes(), Some(text.into_bytes()));

    files.disk().fail_write = false;
    assert_eq!(write(&svc, &events, 0, json!([row("f2")])).unwrap().rev, 1);
}

#[test]
fn a_stale_rev_writes_nothing() {
    let files = MemFiles::default();
    let svc = service(&files);
    let events = Recorder::default();
    write(&svc, &events, 0, json!([row("f1")])).unwrap();
    let before = files.bytes();

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(files.bytes(), before);
    assert_eq!(files.disk().writes, 1);
    assert_eq!(
        events.count(),
        1,
        "nothing changed, so nothing is announced"
    );
    // A stale rev is compared first, also for a confirmation and for malformed entries.
    for entries in [keeps(1), json!([{ "keep": 9 }])] {
        assert_eq!(
            write_entries(&svc, &events, 0, entries).unwrap_err().kind,
            KeybindingsWriteErrorKind::Stale
        );
    }
    assert_eq!(write(&svc, &events, 1, json!([row("f2")])).unwrap().rev, 2);
}

#[test]
fn a_replacement_at_exactly_the_cap_is_written_and_one_byte_over_is_refused() {
    let cap = MAX_BYTES as usize;

    let files = MemFiles::default();
    let svc = service(&files);
    let events = Recorder::default();
    write(&svc, &events, 0, rows_written_as(cap)).unwrap();
    assert_eq!(files.bytes().unwrap().len(), cap);

    for (name, files) in [
        ("missing", MemFiles::default()),
        ("unusable", MemFiles::with_text("{broken")),
    ] {
        let svc = service(&files);
        let events = Recorder::default();
        let before = svc.get();
        assert_eq!(
            kind(write(&svc, &events, 0, rows_written_as(cap + 1))),
            KeybindingsWriteErrorKind::OversizedProposal,
            "{name}"
        );
        assert_eq!(svc.get(), before, "{name}: file state and rev unchanged");
        assert_eq!(events.count(), 0, "{name}");
        let disk = files.disk();
        assert_eq!(
            (disk.writes, disk.copies, disk.discarded),
            (0, 0, 0),
            "{name}"
        );
    }
}

#[test]
fn a_failed_recovery_copy_stage_fails_the_write_and_leaves_the_files() {
    let files = MemFiles::with_text("{broken");
    files.disk().corrupt = Some(b"an earlier copy".to_vec());
    let svc = service(&files);
    let events = Recorder::default();
    files.disk().fail_stage = true;

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Internal
    );
    let disk = files.disk();
    assert_eq!(disk.bytes.as_deref(), Some(&b"{broken"[..]));
    assert_eq!((disk.writes, disk.copies), (0, 0));
    assert_eq!(disk.corrupt.as_deref(), Some(&b"an earlier copy"[..]));
    drop(disk);
    assert_eq!(svc.get().rev, 0);
}

/// An unusable file with an earlier `.corrupt` copy — the start of every recovery-copy case below.
fn unusable_with_an_earlier_copy() -> (MemFiles, KeybindingsService, Recorder) {
    let files = MemFiles::with_text("{broken");
    files.disk().corrupt = Some(b"an earlier copy".to_vec());
    let svc = service(&files);
    (files, svc, Recorder::default())
}

#[test]
fn a_failed_rename_discards_the_staged_copy_and_keeps_the_earlier_one() {
    let (files, svc, events) = unusable_with_an_earlier_copy();
    files.disk().fail_rename = true;

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Internal
    );
    let disk = files.disk();
    assert_eq!(disk.corrupt.as_deref(), Some(&b"an earlier copy"[..]));
    assert_eq!(
        (disk.staged.is_none(), disk.staged_discarded, disk.copies),
        (true, 1, 0)
    );
    assert_eq!(disk.bytes.as_deref(), Some(&b"{broken"[..]));
}

#[test]
fn a_refusal_on_a_busy_retry_discards_the_staged_copy_and_keeps_the_earlier_one() {
    let (files, svc, events) = unusable_with_an_earlier_copy();
    files.busy_rename(|disk| disk.bytes = Some(b"{edited during the retry".to_vec()));

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let disk = files.disk();
    assert_eq!(disk.corrupt.as_deref(), Some(&b"an earlier copy"[..]));
    assert_eq!(
        (disk.staged.is_none(), disk.staged_discarded, disk.copies),
        (true, 1, 0)
    );
    assert_eq!(
        disk.bytes.as_deref(),
        Some(&b"{edited during the retry"[..])
    );
}

/// The new file is in place, so the write succeeds; the original bytes stay in the staged file, and the log says where.
#[test]
fn a_failed_copy_move_after_the_rename_keeps_the_staged_file_and_logs_it() {
    let (files, svc, events) = unusable_with_an_earlier_copy();
    files.disk().fail_commit = true;
    let lines = Arc::new(Mutex::new(Vec::new()));

    let written = crate::daemon_client::link::test_log::capture(lines.clone(), || {
        write_entries(&svc, &events, 0, json!([{ "row": row("f1") }]))
    })
    .unwrap();

    assert_eq!(
        written.recovery,
        Some(RecoveryCopy {
            path: "memory.corrupt.staged".to_string(),
            promoted: false,
        }),
        "the answer points at the staged file, not the older copy"
    );
    let written = written.snapshot;
    assert_eq!((written.rev, written.file), (1, KeybindingsFile::Ok));
    let disk = files.disk();
    assert_eq!(disk.staged.as_deref(), Some(&b"{broken"[..]));
    assert_eq!(disk.corrupt.as_deref(), Some(&b"an earlier copy"[..]));
    assert_eq!(disk.staged_discarded, 0);
    drop(disk);
    let lines = lines.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("level=WARN")
                && line.contains("staged=memory.corrupt.staged")),
        "{lines:?}"
    );
}

#[test]
fn an_accepted_overwrite_moves_the_staged_copy_over_the_earlier_one_after_the_rename() {
    let (files, svc, events) = unusable_with_an_earlier_copy();
    files.before_rename(|disk| {
        assert_eq!(
            disk.staged.as_deref(),
            Some(&b"{broken"[..]),
            "staged before the rename"
        );
        assert_eq!(
            disk.corrupt.as_deref(),
            Some(&b"an earlier copy"[..]),
            "not replaced before the rename"
        );
    });

    let written = write_entries(&svc, &events, 0, json!([{ "row": row("f1") }])).unwrap();
    assert_eq!(
        written.recovery,
        Some(RecoveryCopy {
            path: "memory.corrupt".to_string(),
            promoted: true,
        })
    );
    let disk = files.disk();
    assert_eq!(disk.corrupt.as_deref(), Some(&b"{broken"[..]));
    assert_eq!(
        (disk.staged.is_none(), disk.copies, disk.writes),
        (true, 1, 1)
    );
}

// ── busy rename retries (base `file` asks `skip` again before each) ──

#[test]
fn a_change_during_a_busy_rename_retry_is_refused_by_the_reply_table() {
    let edited = file_of(json!([row("f5")]));
    type Edit = Box<dyn FnOnce(&mut super::store::fake::Disk) + Send>;
    let cases: Vec<(&str, Edit, KeybindingsWriteErrorKind, KeybindingsFile)> = vec![
        (
            "hand edit",
            Box::new(move |disk| disk.bytes = Some(edited.into_bytes())),
            KeybindingsWriteErrorKind::Stale,
            KeybindingsFile::Ok,
        ),
        (
            "newer",
            Box::new(|disk| disk.bytes = Some(br#"{"$version":2,"bindings":[]}"#.to_vec())),
            KeybindingsWriteErrorKind::Newer,
            KeybindingsFile::Newer,
        ),
        (
            "unreadable",
            Box::new(|disk| disk.fail_read = true),
            KeybindingsWriteErrorKind::Unreadable,
            KeybindingsFile::Unreadable,
        ),
    ];
    for (name, edit, want, published) in cases {
        let files = MemFiles::with_text(&file_of(json!([row("f1")])));
        let svc = service(&files);
        let events = Recorder::default();
        files.busy_rename(|_| {});
        files.busy_rename(edit);

        assert_eq!(
            kind(write(&svc, &events, 0, json!([row("f2")]))),
            want,
            "{name}"
        );
        let disk = files.disk();
        assert_eq!(
            (disk.writes, disk.discarded),
            (0, 1),
            "{name}: the file is kept"
        );
        assert!(disk.busy_renames.is_empty(), "{name}: asked on every retry");
        drop(disk);
        assert_eq!(events.last().file, published, "{name}");
    }
}

#[test]
fn an_unchanged_file_on_busy_rename_retries_is_written() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    files.busy_rename(|_| {});
    files.busy_rename(|_| {});

    assert_eq!(
        write(&svc, &Recorder::default(), 0, json!([row("f2")]))
            .unwrap()
            .rev,
        1
    );
    let disk = files.disk();
    assert_eq!((disk.writes, disk.discarded), (1, 0));
    drop(disk);
    assert_eq!(files.json()["bindings"], json!([row("f2")]));
}

/// A seam that holds the rename without asking is an `Internal` answer, not a panic.
#[test]
fn a_rename_held_without_a_recorded_change_is_internal() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    files.disk().skip_without_asking = true;

    assert_eq!(
        kind(write(&svc, &Recorder::default(), 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Internal
    );
    assert_eq!(svc.get().rev, 0);
}

// ── values through JavaScript ──

/// What a webview hands back: every number becomes an f64, and `JSON.stringify` writes an integral one without a fraction.
fn through_javascript(value: &Value) -> Value {
    match value {
        Value::Number(n) => {
            let f = n.as_f64().expect("a JSON number");
            if f.fract() == 0.0 && f.abs() < 9.2e18 {
                json!(f as i64)
            } else {
                json!(f)
            }
        }
        Value::Array(items) => Value::Array(items.iter().map(through_javascript).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), through_javascript(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn kept_rows_keep_their_stored_values_through_javascript() {
    let odd = json!({"key": "f1", "command": "x", "args": {"big": 9007199254740993u64, "one": 1.0, "list": [2.0]}});
    let text = format!("{{\"$version\":1,\"bindings\":[{odd},{}]}}", row("f2"));
    assert!(text.contains("9007199254740993") && text.contains("1.0"));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();

    // get → write of all keeps = a confirmation.
    let confirmed = write_entries(&svc, &events, 0, keeps(2)).unwrap();
    assert_eq!((confirmed.snapshot.rev, files.disk().writes), (0, 0));

    // A set on another row keeps the untouched one value for value.
    let written = write_entries(
        &svc,
        &events,
        0,
        json!([{ "keep": 0 }, { "row": row("f3") }]),
    )
    .unwrap();
    assert_eq!(written.snapshot.bindings, vec![odd.clone(), row("f3")]);
    let on_disk = String::from_utf8(files.bytes().unwrap()).unwrap();
    assert!(on_disk.contains("9007199254740993"), "{on_disk}");
    assert!(
        on_disk.contains("\"one\": 1.0") && on_disk.contains("2.0"),
        "{on_disk}"
    );
    assert_eq!(files.json()["bindings"][0], odd);

    // The same row sent back through JavaScript as a `row` entry is written as given — an explicit replacement inherits nothing.
    let seen = through_javascript(&odd);
    assert_ne!(seen, odd, "the round trip does change the values");
    write_entries(
        &svc,
        &events,
        1,
        json!([{ "row": seen.clone() }, { "keep": 1 }]),
    )
    .unwrap();
    assert_eq!(files.json()["bindings"][0], seen);
}

/// Two rows that differ only in a number above 2^53 look the same to JavaScript; `keep` names which one by index.
#[test]
fn keep_indices_tell_rows_apart_that_javascript_cannot() {
    let a = json!({"key": "f1", "args": {"n": 9007199254740993u64}});
    let b = json!({"key": "f1", "args": {"n": 9007199254740992u64}});
    assert_eq!(through_javascript(&a), through_javascript(&b));
    let start = || {
        let files = MemFiles::with_text(&file_of(json!([a, b])));
        let svc = service(&files);
        (files, svc, Recorder::default())
    };

    let (files, svc, events) = start();
    write_entries(
        &svc,
        &events,
        0,
        json!([{ "keep": 0 }, { "keep": 1 }, { "row": row("f9") }]),
    )
    .unwrap();
    assert_eq!(files.json()["bindings"], json!([a, b, row("f9")]), "kept");

    let (files, svc, events) = start();
    let reordered = write_entries(&svc, &events, 0, json!([{ "keep": 1 }, { "keep": 0 }])).unwrap();
    assert_eq!(
        reordered.snapshot.rev, 1,
        "a reorder is a write, not a confirmation"
    );
    assert_eq!(files.json()["bindings"], json!([b, a]), "reordered");

    let (files, svc, events) = start();
    let replacement = json!({"key": "f1", "args": {"n": 9007199254740992u64}});
    write_entries(
        &svc,
        &events,
        0,
        json!([{ "keep": 0 }, { "row": replacement }]),
    )
    .unwrap();
    let on_disk = String::from_utf8(files.bytes().unwrap()).unwrap();
    assert!(
        on_disk.contains("9007199254740993") && on_disk.contains("9007199254740992"),
        "{on_disk}"
    );
    assert_eq!(
        files.json()["bindings"],
        json!([a, replacement]),
        "one replaced"
    );
}

#[test]
fn malformed_entries_are_invalid_and_change_nothing() {
    let text = file_of(json!([row("f1"), row("f2")]));
    for (name, entries) in [
        ("keep out of range", json!([{ "keep": 2 }])),
        ("keep used twice", json!([{ "keep": 0 }, { "keep": 0 }])),
        ("both keys", json!([{ "keep": 0, "row": row("f3") }])),
        ("neither key", json!([{}])),
        ("another key", json!([{ "rows": row("f3") }])),
        ("negative keep", json!([{ "keep": -1 }])),
        ("fractional keep", json!([{ "keep": 0.5 }])),
        ("keep as a string", json!([{ "keep": "0" }])),
        ("not an object", json!(["f1"])),
    ] {
        let files = MemFiles::with_text(&text);
        let svc = service(&files);
        let events = Recorder::default();
        let refused = write_entries(&svc, &events, 0, entries).unwrap_err();
        assert_eq!(refused.kind, KeybindingsWriteErrorKind::Invalid, "{name}");
        assert_eq!(
            (svc.get().rev, events.count(), files.disk().writes),
            (0, 0, 0),
            "{name}"
        );
        assert_eq!(files.bytes(), Some(text.clone().into_bytes()), "{name}");
    }
}

#[test]
fn a_changed_row_is_written_as_given() {
    let files = MemFiles::with_text(&file_of(json!([{"key": "f1", "args": {"n": 1.5}}])));
    let svc = service(&files);
    write(
        &svc,
        &Recorder::default(),
        0,
        json!([{"key": "f1", "args": {"n": 2}}]),
    )
    .unwrap();
    assert_eq!(
        files.json()["bindings"],
        json!([{"key": "f1", "args": {"n": 2}}])
    );
}

// ── a newer file the full decode refuses ──

fn deep(depth: usize) -> String {
    format!("{}{}", "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn a_newer_file_the_full_decode_refuses_is_still_newer() {
    let nested = deep(400);
    let newer_cases = [
        (
            "deep v2",
            format!("{{\"$version\":2,\"bindings\":[{nested}]}}").into_bytes(),
            2,
        ),
        (
            "version after the deep part",
            format!("{{\"bindings\":[{nested}],\"$version\":3}}").into_bytes(),
            3,
        ),
        (
            "escaped key",
            format!("{{\"\\u0024version\":4,\"bindings\":[{nested}]}}").into_bytes(),
            4,
        ),
        (
            "malformed later on",
            b"{\"$version\":2,\"bindings\":[1,,]}".to_vec(),
            2,
        ),
        (
            "not UTF-8",
            b"{\"$version\":5,\"bindings\":[\"\xff\"]}".to_vec(),
            5,
        ),
        (
            "BOM",
            [
                &b"\xEF\xBB\xBF"[..],
                format!("{{\"$version\":2,\"x\":{nested}}}").as_bytes(),
            ]
            .concat(),
            2,
        ),
    ];
    for (name, bytes, found) in newer_cases {
        let files = MemFiles::with_bytes(&bytes);
        let svc = service(&files);
        let events = Recorder::default();
        assert_eq!(svc.get().file, KeybindingsFile::Newer, "{name}");
        let refused = write(&svc, &events, 0, json!([row("f1")])).unwrap_err();
        assert_eq!(refused.kind, KeybindingsWriteErrorKind::Newer, "{name}");
        assert!(
            refused.message.contains(&format!("version {found}")),
            "{name}: {}",
            refused.message
        );
        let disk = files.disk();
        assert_eq!(disk.bytes.as_deref(), Some(&bytes[..]), "{name}");
        assert_eq!((disk.writes, disk.copies), (0, 0), "{name}");
    }

    let unusable_cases = [
        (
            "deep v1",
            format!("{{\"$version\":1,\"bindings\":[{nested}]}}"),
        ),
        ("deep, no version", format!("{{\"bindings\":[{nested}]}}")),
        (
            "deep, version a string",
            format!("{{\"$version\":\"2\",\"bindings\":[{nested}]}}"),
        ),
        (
            "malformed before the version",
            format!("{{\"bindings\":[{nested}}},\"$version\":2}}"),
        ),
        ("not an object", format!("[{nested}]")),
    ];
    for (name, text) in unusable_cases {
        let files = MemFiles::with_text(&text);
        assert_eq!(
            service(&files).get().file,
            KeybindingsFile::Unusable,
            "{name}"
        );
    }
}

/// The same classifier runs at both write checks.
#[test]
fn a_deep_newer_file_found_by_either_write_check_is_refused() {
    let deep_newer = format!("{{\"$version\":2,\"bindings\":[{}]}}", deep(400)).into_bytes();

    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    files.disk().bytes = Some(deep_newer.clone());
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Newer
    );
    assert_eq!(events.last().file, KeybindingsFile::Newer);

    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    let edit = deep_newer.clone();
    files.before_rename(move |disk| disk.bytes = Some(edit));
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Newer
    );
    assert_eq!(files.bytes(), Some(deep_newer));
}

/// Duplicate top-level `$version` keys: any one above this build's makes the file newer, in either order, decodable or not, and
/// whatever `bindings` holds.
#[test]
fn any_top_level_newer_version_wins_over_duplicates() {
    let nested = deep(400);
    for (name, text) in [
        (
            "newer first",
            r#"{"$version":2,"bindings":[],"\u0024version":1}"#.to_string(),
        ),
        (
            "newer last",
            r#"{"$version":1,"bindings":[],"\u0024version":2}"#.to_string(),
        ),
        (
            "newer first, undecodable",
            format!("{{\"$version\":2,\"bindings\":[{nested}],\"\\u0024version\":1}}"),
        ),
        (
            "newer last, undecodable",
            format!("{{\"$version\":1,\"bindings\":[{nested}],\"\\u0024version\":2}}"),
        ),
        (
            "no bindings",
            r#"{"$version":1,"\u0024version":2}"#.to_string(),
        ),
        (
            "bindings not an array",
            r#"{"$version":1,"bindings":{},"\u0024version":2}"#.to_string(),
        ),
    ] {
        let files = MemFiles::with_text(&text);
        let svc = service(&files);
        assert_eq!(svc.get().file, KeybindingsFile::Newer, "{name}");
        assert_eq!(
            kind(write(&svc, &Recorder::default(), 0, json!([row("f1")]))),
            KeybindingsWriteErrorKind::Newer,
            "{name}"
        );
        assert_eq!(
            files.bytes(),
            Some(text.into_bytes()),
            "{name}: never overwritten"
        );
    }
}

/// The scanner checks scalars and separators, so a nested key behind a malformed scalar is not taken for a top-level one, and a
/// version read before a later syntax error is kept.
#[test]
fn the_version_scan_stops_at_malformed_text_and_keeps_what_it_read() {
    for (name, text, file) in [
        (
            "nested behind a bad scalar",
            r#"{"bindings":null{"x":0,"$version":2}}"#,
            KeybindingsFile::Unusable,
        ),
        (
            "behind a bad literal",
            r#"{"bindings":nul,"$version":2}"#,
            KeybindingsFile::Unusable,
        ),
        (
            "behind a missing comma",
            r#"{"bindings":[] "$version":2}"#,
            KeybindingsFile::Unusable,
        ),
        (
            "read before an error",
            r#"{"$version":2,"bindings":null{"x":0}}"#,
            KeybindingsFile::Newer,
        ),
    ] {
        assert_eq!(
            service(&MemFiles::with_text(text)).get().file,
            file,
            "{name}"
        );
    }
}

/// The before-setup refusal is logged with the state lock released (the state lock is a leaf).
#[test]
fn the_before_setup_refusal_is_logged_without_the_state_lock() {
    struct LockProbe {
        svc: Arc<KeybindingsService>,
        seen: Arc<Mutex<Vec<(bool, bool, bool)>>>,
    }
    impl tracing::Subscriber for LockProbe {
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
        fn event(&self, _: &tracing::Event<'_>) {
            self.seen.lock().unwrap().push(self.svc.held_locks());
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    let svc = Arc::new(KeybindingsService::load(Box::new(MemFiles::default())));
    let seen = Arc::new(Mutex::new(Vec::new()));
    // Same pin as `daemon_client::link::test_log`: another live dispatcher keeps this callsite from being cached as "never".
    static PIN: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    PIN.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    let probe = LockProbe {
        svc: Arc::clone(&svc),
        seen: Arc::clone(&seen),
    };
    let refused = tracing::subscriber::with_default(probe, || {
        tracing::callsite::rebuild_interest_cache();
        write(&svc, &Recorder::default(), 0, json!([row("f1")]))
    });
    assert_eq!(
        refused.unwrap_err().kind,
        KeybindingsWriteErrorKind::Internal
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![(true, false, false)],
        "(disk, notification order, state) held at the log line"
    );
}

/// The scan is purely lexical: no well-formed member — a number no decoder holds, a key no decoder takes — stops it before a later
/// top-level `$version`.
#[test]
fn the_version_scan_skips_any_well_formed_member_before_a_later_version() {
    let huge = "9".repeat(400);
    for (name, text) in [
        (
            "1e400",
            r#"{"$version":1,"extra":1e400,"$version":2,"bindings":[]}"#.to_string(),
        ),
        (
            "lone surrogate key",
            r#"{"$version":1,"\uD800":0,"$version":2,"bindings":[]}"#.to_string(),
        ),
        (
            "huge integer",
            format!("{{\"$version\":1,\"extra\":-{huge},\"$version\":2,\"bindings\":[]}}"),
        ),
        (
            "exponent number",
            r#"{"extra":-0.5E+3,"more":[1e-7],"$version":2,"bindings":[]}"#.to_string(),
        ),
    ] {
        let files = MemFiles::with_text(&text);
        let svc = service(&files);
        assert_eq!(svc.get().file, KeybindingsFile::Newer, "{name}");
        assert_eq!(
            kind(write(&svc, &Recorder::default(), 0, json!([row("f1")]))),
            KeybindingsWriteErrorKind::Newer,
            "{name}"
        );
        assert_eq!(
            files.bytes(),
            Some(text.into_bytes()),
            "{name}: never overwritten"
        );
    }
}

/// Malformed numbers and escapes are syntax errors: the scan stops there.
#[test]
fn the_version_scan_stops_at_malformed_numbers_and_escapes() {
    for (name, text) in [
        ("leading zero", r#"{"x":01,"$version":2}"#),
        ("bare fraction point", r#"{"x":1.,"$version":2}"#),
        ("bare minus", r#"{"x":-,"$version":2}"#),
        ("bare exponent", r#"{"x":1e,"$version":2}"#),
        ("bad escape in a key", r#"{"\q":0,"$version":2}"#),
        (
            "short unicode escape in a key",
            r#"{"\u12":0,"$version":2}"#,
        ),
    ] {
        assert_eq!(
            service(&MemFiles::with_text(text)).get().file,
            KeybindingsFile::Unusable,
            "{name}"
        );
    }
}

/// The `$version` value is the maximal run up to the first delimiter (whitespace, `,`, `}`, `]`, end of the bytes), and it counts only
/// when the whole run is a JSON number. A malformed run is a syntax error, so the hand-edited file is unusable (recoverable by the
/// next write), not newer; a complete version before a later structural error is kept.
#[test]
fn a_version_counts_only_as_a_whole_number_run() {
    // 65,536 bytes (the cap): a complete version `2e000…0` that runs to the end of the bytes.
    let mut at_cap = br#"{"$version":2e"#.to_vec();
    at_cap.resize(MAX_BYTES as usize, b'0');
    let accented = r#"{"$version":2é,"bindings":[]}"#;
    let cases: Vec<(&str, Vec<u8>, KeybindingsFile)> = vec![
        (
            "v2 at the end of the bytes",
            br#"{"$version":2"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        (
            "v2, then an adjacent bracket",
            br#"{"$version":2]"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        (
            "v2, a space, then a bracket",
            br#"{"$version":2 ]"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        (
            "v2, then the closing brace",
            br#"{"$version":2}"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        ("2e000…0 to the cap", at_cap, KeybindingsFile::Newer),
        (
            "v2, then a later error",
            br#"{"$version":2,"bindings":[]x}"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        (
            "v2 before a space, then an error",
            br#"{"$version":2 ,"bindings":[1 2]}"#.to_vec(),
            KeybindingsFile::Newer,
        ),
        (
            "trailing letter",
            br#"{"$version":2x,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "underscore",
            br#"{"$version":2_0,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "non-ASCII letter",
            accented.as_bytes().to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "two fraction points",
            br#"{"$version":2.0.1,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "two exponents",
            br#"{"$version":2e0e1,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "trailing brace",
            br#"{"$version":2{,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
        (
            "letter after a string value",
            br#"{"$version":"2"x,"bindings":[]}"#.to_vec(),
            KeybindingsFile::Unusable,
        ),
    ];
    for (name, bytes, file) in cases {
        let files = MemFiles::with_bytes(&bytes);
        let svc = service(&files);
        assert_eq!(svc.get().file, file, "{name}");
        match file {
            KeybindingsFile::Newer => {
                assert_eq!(
                    kind(write(&svc, &Recorder::default(), 0, json!([row("f1")]))),
                    KeybindingsWriteErrorKind::Newer,
                    "{name}"
                );
                assert_eq!(files.bytes(), Some(bytes), "{name}: never overwritten");
            }
            _ => {
                let written = write(&svc, &Recorder::default(), 0, json!([row("f1")])).unwrap();
                assert_eq!(
                    written.file,
                    KeybindingsFile::Ok,
                    "{name}: recovered by the next write"
                );
            }
        }
    }
}

/// A committed write always gets a new `rev` and an event, also when its rows equal the published ones.
#[test]
fn every_committed_write_bumps_rev_and_announces() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    let written = write(&svc, &events, 0, json!([row("f1")])).unwrap();
    assert_eq!(
        (written.rev, events.count(), files.disk().writes),
        (1, 1, 1),
        "an identical row replacing a row"
    );

    let files = MemFiles::with_text(&file_of(json!([row("f1"), row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    let written = write_entries(&svc, &events, 0, json!([{ "keep": 1 }, { "keep": 0 }])).unwrap();
    assert_eq!(
        (written.snapshot.rev, events.count(), files.disk().writes),
        (1, 1, 1),
        "a swap of two value-identical rows"
    );
    assert_eq!(events.last(), written.snapshot);
}

// ── the lock rule ──

/// (notified rev, `get` rev inside the call, (disk, notification order, state) held).
type Seen = (u64, u64, (bool, bool, bool));

struct ReadingEvents {
    svc: Arc<KeybindingsService>,
    seen: Mutex<Vec<Seen>>,
}

impl KeybindingsEvents for ReadingEvents {
    fn changed(&self, snapshot: &KeybindingsSnapshot) {
        let held = self.svc.held_locks();
        let read = self.svc.get().rev;
        self.seen.lock().unwrap().push((snapshot.rev, read, held));
    }
}

/// The module head's lock rule: the port runs under the notification order lock only, so reading the service there does not
/// deadlock and sees the state being announced — for an own write and for a reload.
#[test]
fn the_notification_port_can_read_the_service() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = Arc::new(service(&files));
    let events = Arc::new(ReadingEvents {
        svc: Arc::clone(&svc),
        seen: Mutex::new(Vec::new()),
    });
    let (done, finished) = std::sync::mpsc::channel();
    let worker = {
        let (svc, events, files) = (Arc::clone(&svc), Arc::clone(&events), files.clone());
        std::thread::spawn(move || {
            write_and_notify(&svc, &*events, 0, vec![json!({ "row": row("f2") })]).unwrap();
            files.set_text(&file_of(json!([row("f3")])));
            write_and_notify(&svc, &*events, 1, vec![json!({ "row": row("f4") })]).unwrap_err();
            done.send(()).unwrap();
        })
    };
    // Hang guard only — the writes finish at once unless the port deadlocks.
    finished
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the notification port deadlocked");
    worker.join().unwrap();
    assert_eq!(
        *events.seen.lock().unwrap(),
        vec![(1, 1, (false, true, false)), (2, 2, (false, true, false))]
    );
}

// ── log fields ──

#[test]
fn numbers_in_file_state_and_refusal_lines_are_fields() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        let svc = service(&MemFiles::with_text(r#"{"$version":7,"bindings":[]}"#));
        write(&svc, &Recorder::default(), 0, json!([row("f1")])).unwrap_err();
        let svc = service(&MemFiles::with_bytes(&padded(
            MAX_BYTES as usize + 1,
            false,
        )));
        write(&svc, &Recorder::default(), 0, json!([row("f1")])).unwrap_err();
        let svc = service(&MemFiles::default());
        write(
            &svc,
            &Recorder::default(),
            0,
            rows_written_as(MAX_BYTES as usize + 1),
        )
        .unwrap_err();
        let svc = service(&MemFiles::with_text(&file_of(json!([row("f1")]))));
        write_entries(
            &svc,
            &Recorder::default(),
            0,
            json!([{ "row": row("f2") }, { "keep": 3 }]),
        )
        .unwrap_err();
    });
    let lines = lines.lock().unwrap().clone();
    let keybindings: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("module=\"keybindings\"") && line.starts_with("level=WARN"))
        .collect();
    for line in &keybindings {
        let message = line.split("message=").nth(1).unwrap_or_default();
        let message = message.split(" module=").next().unwrap_or_default();
        assert!(
            !message.chars().any(|c| c.is_ascii_digit()),
            "a number in the message: {line}"
        );
    }
    let cap = format!("cap={MAX_BYTES} ");
    assert_eq!(
        keybindings
            .iter()
            .filter(|line| line.contains("found=7 "))
            .count(),
        2,
        "{lines:?}"
    );
    assert_eq!(
        keybindings
            .iter()
            .filter(|line| line.contains(&cap))
            .count(),
        3,
        "{lines:?}"
    );
    assert!(
        keybindings
            .iter()
            .any(|line| line.contains("entry=1 ") && line.contains("published=1 ")),
        "{lines:?}"
    );
}

#[test]
fn a_failed_rename_leaves_the_file_and_the_published_state() {
    let text = file_of(json!([row("f1")]));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();
    files.disk().fail_rename = true;

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Internal
    );
    assert_eq!(files.bytes(), Some(text.into_bytes()));
    assert_eq!(svc.get().rev, 0);
    assert_eq!(events.count(), 0);
}

// ── hand edits and the first check ──

#[test]
fn a_hand_edit_alone_changes_nothing_until_the_next_write() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let loaded = svc.get();

    files.set_text(&file_of(json!([row("f2")])));

    assert_eq!(svc.get(), loaded, "no watcher, no re-read");
}

#[test]
fn a_hand_edit_is_reloaded_published_and_answered_stale_then_the_retry_writes() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    let edited = file_of(json!([row("f2")]));
    files.set_text(&edited);

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1"), row("f3")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(
        events.all(),
        vec![KeybindingsSnapshot {
            rev: 1,
            file: KeybindingsFile::Ok,
            bindings: vec![row("f2")],
        }]
    );
    assert_eq!(svc.get(), events.last());
    assert_eq!(
        files.bytes(),
        Some(edited.into_bytes()),
        "the edit is not overwritten"
    );
    assert_eq!(files.disk().writes, 0);

    let written = write(&svc, &events, 1, json!([row("f2"), row("f3")])).unwrap();
    assert_eq!(written.rev, 2);
    assert_eq!(files.json()["bindings"], json!([row("f2"), row("f3")]));
}

/// Another window advanced `rev` and the file was hand-edited too: the reload goes out before the `Stale` answer, so one retry sees
/// both.
#[test]
fn a_stale_rev_with_a_hand_edit_publishes_before_answering_so_one_retry_succeeds() {
    let files = MemFiles::default();
    let svc = service(&files);
    let events = Recorder::default();
    write(&svc, &events, 0, json!([row("f1")])).unwrap();
    files.set_text(&file_of(json!([row("f1"), row("f2")])));

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f9")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let reloaded = events.last();
    assert_eq!(reloaded.rev, 2);
    assert_eq!(reloaded.bindings, vec![row("f1"), row("f2")]);

    let written = write(
        &svc,
        &events,
        reloaded.rev,
        json!([row("f1"), row("f2"), row("f9")]),
    )
    .unwrap();
    assert_eq!(written.rev, 3);
}

#[test]
fn a_whitespace_only_edit_gives_one_stale_without_an_event_and_the_retry_proceeds() {
    let text = file_of(json!([row("f1")]));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();
    files.set_text(&format!("  {text}\n\n"));

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(events.count(), 0);
    assert_eq!(svc.get().rev, 0);

    assert_eq!(write(&svc, &events, 0, json!([row("f2")])).unwrap().rev, 1);
    assert_eq!(files.json()["bindings"], json!([row("f2")]));
}

/// One state per case behind a stale `rev`: the reload is published (or, for an unchanged state, not), the answer follows the reply
/// table, and nothing is written or copied.
#[test]
fn a_stale_rev_with_each_file_state() {
    let start = || {
        let files = MemFiles::with_text(&file_of(json!([row("f1")])));
        let svc = service(&files);
        let events = Recorder::default();
        write(&svc, &events, 0, json!([row("f1"), row("f2")])).unwrap();
        (files, svc, events)
    };

    // Deleted → the missing snapshot with no rows.
    let (files, svc, events) = start();
    files.disk().bytes = None;
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f9")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let published = events.last();
    assert_eq!(
        (published.rev, published.file),
        (2, KeybindingsFile::Missing)
    );
    assert!(published.bindings.is_empty());
    assert_eq!(files.bytes(), None);

    // Unreadable → the state with the last good rows; nothing written.
    let (files, svc, events) = start();
    files.disk().fail_read = true;
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f9")]))),
        KeybindingsWriteErrorKind::Unreadable
    );
    let published = events.last();
    assert_eq!(
        (published.rev, published.file),
        (2, KeybindingsFile::Unreadable)
    );
    assert_eq!(published.bindings, vec![row("f1"), row("f2")]);
    assert_eq!(files.disk().writes, 1);

    // Newer → never written.
    let (files, svc, events) = start();
    let newer = r#"{"$version":2,"bindings":[{"key":"f1"}]}"#;
    files.set_text(newer);
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f9")]))),
        KeybindingsWriteErrorKind::Newer
    );
    let published = events.last();
    assert_eq!((published.rev, published.file), (2, KeybindingsFile::Newer));
    assert!(published.bindings.is_empty());
    assert_eq!(files.bytes(), Some(newer.as_bytes().to_vec()));
    assert_eq!(files.disk().copies, 0);

    // Unusable → Stale, no copy.
    let (files, svc, events) = start();
    files.set_text("{broken");
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f9")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let published = events.last();
    assert_eq!(
        (published.rev, published.file),
        (2, KeybindingsFile::Unusable)
    );
    assert!(published.bindings.is_empty());
    let disk = files.disk();
    assert_eq!(disk.bytes.as_deref(), Some(&b"{broken"[..]));
    assert_eq!((disk.copies, disk.corrupt.is_none()), (0, true));
}

/// The retry at the current `rev` against an unchanged `missing` or `unusable` state never meets `Stale`.
#[test]
fn a_retry_against_an_unchanged_missing_file_creates_it_or_confirms() {
    for set in [true, false] {
        let files = MemFiles::with_text(&file_of(json!([row("f1")])));
        let svc = service(&files);
        let events = Recorder::default();
        files.disk().bytes = None;
        assert_eq!(
            kind(write(&svc, &events, 0, json!([]))),
            KeybindingsWriteErrorKind::Stale
        );
        let rev = svc.get().rev;

        if set {
            let written = write(&svc, &events, rev, json!([row("f2")])).unwrap();
            assert_eq!(written.rev, rev + 1);
            assert_eq!(files.json()["bindings"], json!([row("f2")]));
        } else {
            let confirmed = write(&svc, &events, rev, json!([])).unwrap();
            assert_eq!(
                confirmed.rev, rev,
                "a recomputed no-op reset is a confirmation"
            );
            assert_eq!(files.bytes(), None, "no file created");
        }
    }
}

#[test]
fn a_retry_against_an_unchanged_unusable_file_copies_aside_then_writes_or_confirms() {
    for set in [true, false] {
        let files = MemFiles::with_text(&file_of(json!([row("f1")])));
        let svc = service(&files);
        let events = Recorder::default();
        files.set_text("{broken");
        assert_eq!(
            kind(write(&svc, &events, 0, json!([]))),
            KeybindingsWriteErrorKind::Stale
        );
        assert_eq!(files.disk().copies, 0);
        let rev = svc.get().rev;

        if set {
            let written = write(&svc, &events, rev, json!([row("f2")])).unwrap();
            assert_eq!((written.rev, written.file), (rev + 1, KeybindingsFile::Ok));
            let disk = files.disk();
            assert_eq!(disk.corrupt.as_deref(), Some(&b"{broken"[..]));
            assert_eq!(disk.copies, 1);
            drop(disk);
            assert_eq!(files.json()["bindings"], json!([row("f2")]));
        } else {
            let confirmed = write(&svc, &events, rev, json!([])).unwrap();
            assert_eq!(confirmed.rev, rev);
            let disk = files.disk();
            assert_eq!((disk.copies, disk.writes), (0, 0));
            assert_eq!(disk.bytes.as_deref(), Some(&b"{broken"[..]));
        }
    }
}

#[test]
fn an_oversized_file_is_never_copied_aside_or_replaced() {
    for newer_head in [false, true] {
        let big = padded(MAX_BYTES as usize + 1, newer_head);
        let files = MemFiles::with_bytes(&big);
        let svc = service(&files);
        let events = Recorder::default();
        assert_eq!(svc.get().file, KeybindingsFile::Oversized);

        for expected_rev in [0, 0, 7] {
            assert_eq!(
                kind(write(&svc, &events, expected_rev, json!([row("f1")]))),
                KeybindingsWriteErrorKind::Oversized,
                "newer head: {newer_head}"
            );
        }
        assert_eq!(svc.get().rev, 0, "repeated Oversized replies keep rev");
        assert_eq!(events.count(), 0);
        let disk = files.disk();
        assert_eq!(disk.bytes.as_deref(), Some(&big[..]));
        assert_eq!((disk.writes, disk.copies, disk.discarded), (0, 0, 0));
    }
}

#[test]
fn an_oversized_file_back_within_the_cap_is_published() {
    let files = MemFiles::with_bytes(&padded(MAX_BYTES as usize + 1, false));
    let svc = service(&files);
    let events = Recorder::default();
    files.set_text(&file_of(json!([row("f1")])));

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let published = events.last();
    assert_eq!((published.rev, published.file), (1, KeybindingsFile::Ok));
    assert_eq!(published.bindings, vec![row("f1")]);
    assert_eq!(write(&svc, &events, 1, json!([row("f2")])).unwrap().rev, 2);
}

#[test]
fn a_successful_read_after_unreadable_publishes_the_recovered_state_with_unchanged_bytes() {
    let text = file_of(json!([row("f1")]));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();

    files.disk().fail_read = true;
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Unreadable
    );
    assert_eq!(events.last().file, KeybindingsFile::Unreadable);

    files.disk().fail_read = false;
    assert_eq!(
        files.bytes(),
        Some(text.into_bytes()),
        "the same bytes as the last good read"
    );
    assert_eq!(
        kind(write(&svc, &events, 1, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    let recovered = events.last();
    assert_eq!(
        (recovered.rev, recovered.file, recovered.bindings),
        (2, KeybindingsFile::Ok, vec![row("f1")])
    );
    assert_eq!(write(&svc, &events, 2, json!([row("f2")])).unwrap().rev, 3);
}

#[test]
fn repeated_identical_refusals_leave_rev_unchanged() {
    // Unreadable: the first reply publishes the state, the repeats do not — at the current rev and behind a stale one.
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();
    files.disk().fail_read = true;
    for expected_rev in [0, 1, 1, 0] {
        assert_eq!(
            kind(write(&svc, &events, expected_rev, json!([row("f2")]))),
            KeybindingsWriteErrorKind::Unreadable
        );
    }
    assert_eq!((svc.get().rev, events.count()), (1, 1));

    // Newer, found at load and found by a write.
    let files = MemFiles::with_text(r#"{"$version":2,"bindings":[]}"#);
    let svc = service(&files);
    let events = Recorder::default();
    for _ in 0..2 {
        assert_eq!(
            kind(write(&svc, &events, 0, json!([row("f2")]))),
            KeybindingsWriteErrorKind::Newer
        );
    }
    assert_eq!((svc.get().rev, events.count()), (0, 0));

    let files = MemFiles::with_text(&file_of(json!([])));
    let svc = service(&files);
    let events = Recorder::default();
    files.set_text(r#"{"$version":3,"bindings":[]}"#);
    for expected_rev in [0, 1, 0] {
        assert_eq!(
            kind(write(&svc, &events, expected_rev, json!([row("f2")]))),
            KeybindingsWriteErrorKind::Newer
        );
    }
    assert_eq!((svc.get().rev, events.count()), (1, 1));
    assert_eq!(files.disk().writes, 0);
}

/// The bounded read tells over-the-cap from bytes that are not UTF-8 or not JSON at the first check (startup: `load_classifies_each_file_state`;
/// final check: `a_change_at_the_final_check_discards_the_temp_and_answers_by_the_reply_table`).
#[test]
fn the_first_check_tells_over_the_cap_from_malformed_text() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    let events = Recorder::default();

    files.disk().bytes = Some(padded(MAX_BYTES as usize + 1, false));
    assert_eq!(
        kind(write(&svc, &events, 0, json!([]))),
        KeybindingsWriteErrorKind::Oversized
    );
    assert_eq!(events.last().file, KeybindingsFile::Oversized);

    files.disk().bytes = Some(b"{\"bindings\":[\"\xff\"]}".to_vec());
    assert_eq!(
        kind(write(&svc, &events, 1, json!([]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(events.last().file, KeybindingsFile::Unusable);

    files.set_text("{\"bindings\": [");
    assert_eq!(
        kind(write(&svc, &events, 2, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(events.count(), 2, "unusable to unusable publishes nothing");
    assert_eq!(files.disk().writes, 0);
}

// ── the final check (between temp-file sync and rename) ──

#[test]
fn an_unchanged_file_at_the_final_check_is_renamed() {
    let files = MemFiles::with_text(&file_of(json!([row("f1")])));
    let svc = service(&files);
    files.before_rename(|_| {});

    write(&svc, &Recorder::default(), 0, json!([row("f2")])).unwrap();
    let disk = files.disk();
    assert_eq!((disk.writes, disk.discarded), (1, 0));
}

#[test]
fn a_change_at_the_final_check_discards_the_temp_and_answers_by_the_reply_table() {
    let text = file_of(json!([row("f1")]));
    let edited = file_of(json!([row("f5")]));
    type Edit = Box<dyn FnOnce(&mut super::store::fake::Disk) + Send>;
    let cases: Vec<(&str, Edit, KeybindingsWriteErrorKind, KeybindingsFile)> = vec![
        (
            "hand edit",
            Box::new(move |disk| disk.bytes = Some(edited.clone().into_bytes())),
            KeybindingsWriteErrorKind::Stale,
            KeybindingsFile::Ok,
        ),
        (
            "late newer",
            Box::new(|disk| disk.bytes = Some(br#"{"$version":2,"bindings":[]}"#.to_vec())),
            KeybindingsWriteErrorKind::Newer,
            KeybindingsFile::Newer,
        ),
        (
            "late oversized",
            Box::new(|disk| disk.bytes = Some(padded(MAX_BYTES as usize + 1, false))),
            KeybindingsWriteErrorKind::Oversized,
            KeybindingsFile::Oversized,
        ),
        (
            "late unreadable",
            Box::new(|disk| disk.fail_read = true),
            KeybindingsWriteErrorKind::Unreadable,
            KeybindingsFile::Unreadable,
        ),
        (
            "late not UTF-8",
            Box::new(|disk| disk.bytes = Some(b"{\"bindings\":[\"\xff\"]}".to_vec())),
            KeybindingsWriteErrorKind::Stale,
            KeybindingsFile::Unusable,
        ),
        (
            "late deletion",
            Box::new(|disk| disk.bytes = None),
            KeybindingsWriteErrorKind::Stale,
            KeybindingsFile::Missing,
        ),
    ];
    for (name, edit, want, published) in cases {
        let files = MemFiles::with_text(&text);
        let svc = service(&files);
        let events = Recorder::default();
        files.before_rename(edit);

        assert_eq!(
            kind(write(&svc, &events, 0, json!([row("f2")]))),
            want,
            "{name}"
        );
        let disk = files.disk();
        assert_eq!(
            (disk.writes, disk.discarded, disk.copies),
            (0, 1, 0),
            "{name}"
        );
        drop(disk);
        assert_eq!(events.last().file, published, "{name}");
        assert_eq!(svc.get().rev, 1, "{name}");
    }
}

#[test]
fn a_whitespace_only_edit_at_the_final_check_gives_one_stale_without_an_event() {
    let text = file_of(json!([row("f1")]));
    let files = MemFiles::with_text(&text);
    let svc = service(&files);
    let events = Recorder::default();
    let spaced = format!("{text}\n");
    files.before_rename(move |disk| disk.bytes = Some(spaced.into_bytes()));

    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f2")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!((svc.get().rev, events.count()), (0, 0));
    assert_eq!(files.disk().discarded, 1);

    assert_eq!(write(&svc, &events, 0, json!([row("f2")])).unwrap().rev, 1);
    assert_eq!(files.json()["bindings"], json!([row("f2")]));
}

/// A refused overwrite of an `unusable` file — at the first check, by the size check, or at the final check — leaves an existing
/// `.corrupt` copy byte-identical; only an accepted one replaces it, with the checked bytes.
#[test]
fn only_an_accepted_overwrite_replaces_the_recovery_copy() {
    let old_copy = b"an earlier copy".to_vec();
    let start = || {
        let files = MemFiles::with_text("{broken");
        files.disk().corrupt = Some(old_copy.clone());
        let svc = service(&files);
        (files, svc, Recorder::default())
    };
    let copy_of = |files: &MemFiles| files.disk().corrupt.clone();

    let (files, svc, events) = start();
    assert_eq!(
        kind(write(&svc, &events, 9, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(
        copy_of(&files),
        Some(old_copy.clone()),
        "first check, stale rev"
    );

    let (files, svc, events) = start();
    files.set_text("{broken too");
    assert_eq!(
        kind(write(&svc, &events, 0, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(
        copy_of(&files),
        Some(old_copy.clone()),
        "first check, changed bytes"
    );

    let (files, svc, events) = start();
    assert_eq!(
        kind(write(
            &svc,
            &events,
            0,
            rows_written_as(MAX_BYTES as usize + 1)
        )),
        KeybindingsWriteErrorKind::OversizedProposal
    );
    assert_eq!(
        copy_of(&files),
        Some(old_copy.clone()),
        "oversized proposal"
    );

    for (name, edit) in [
        ("final check, changed bytes", b"{changed".to_vec()),
        (
            "final check, late newer",
            br#"{"$version":2,"bindings":[]}"#.to_vec(),
        ),
    ] {
        let (files, svc, events) = start();
        files.before_rename(move |disk| disk.bytes = Some(edit));
        write(&svc, &events, 0, json!([row("f1")])).unwrap_err();
        assert_eq!(copy_of(&files), Some(old_copy.clone()), "{name}");
        assert_eq!(files.disk().copies, 0, "{name}");
    }

    let (files, svc, events) = start();
    write(&svc, &events, 0, json!([row("f1")])).unwrap();
    assert_eq!(
        copy_of(&files).as_deref(),
        Some(&b"{broken"[..]),
        "accepted"
    );
}

// ── logs ──

#[test]
fn the_load_state_is_logged_once_writes_are_enabled() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let svc = crate::daemon_client::link::test_log::capture(lines.clone(), || {
        KeybindingsService::load(Box::new(MemFiles::with_text("{broken")))
    });
    assert!(lines.lock().unwrap().is_empty(), "loading emits no log");

    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        svc.enable_writes();
        svc.enable_writes();
    });
    let lines = lines.lock().unwrap().clone();
    let warns: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("module=\"keybindings\"") && line.starts_with("level=WARN"))
        .collect();
    assert_eq!(warns.len(), 1, "{lines:?}");
    assert!(warns[0].contains("not applied: unusable"), "{}", warns[0]);
    assert!(warns[0].contains("on=\"load\""), "{}", warns[0]);
}

#[test]
fn an_accepted_overwrite_of_an_unusable_file_logs_where_the_copy_went() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);
    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        write(&svc, &Recorder::default(), 0, json!([row("f1")])).unwrap();
    });
    let lines = lines.lock().unwrap().clone();
    assert!(
        lines.iter().any(|line| line.starts_with("level=WARN") && line.contains("copied_to=memory.corrupt")),
        "{lines:?}"
    );
}

// ── wire ──

#[test]
fn the_wire_spellings() {
    let snapshot = KeybindingsSnapshot {
        rev: 3,
        file: KeybindingsFile::Ok,
        bindings: vec![row("f1")],
    };
    assert_eq!(
        serde_json::to_value(&snapshot).unwrap(),
        json!({"rev": 3, "file": "ok", "bindings": [row("f1")]})
    );
    let files: Vec<Value> = [
        KeybindingsFile::Ok,
        KeybindingsFile::Missing,
        KeybindingsFile::Newer,
        KeybindingsFile::Unusable,
        KeybindingsFile::Oversized,
        KeybindingsFile::Unreadable,
    ]
    .iter()
    .map(|file| serde_json::to_value(file).unwrap())
    .collect();
    assert_eq!(
        files,
        vec![
            json!("ok"),
            json!("missing"),
            json!("newer"),
            json!("unusable"),
            json!("oversized"),
            json!("unreadable")
        ]
    );
    let error = KeybindingsWriteError::new(KeybindingsWriteErrorKind::OversizedProposal, "too big");
    assert_eq!(
        serde_json::to_value(&error).unwrap(),
        json!({"kind": "oversized_proposal", "message": "too big"})
    );
    assert_eq!(
        serde_json::to_value(KeybindingsWriteErrorKind::Invalid).unwrap(),
        json!("invalid")
    );
    let written = KeybindingsWritten {
        snapshot,
        recovery: Some(RecoveryCopy {
            path: "x.corrupt".to_string(),
            promoted: true,
        }),
    };
    assert_eq!(
        serde_json::to_value(&written).unwrap(),
        json!({"snapshot": {"rev": 3, "file": "ok", "bindings": [row("f1")]}, "recovery": {"path": "x.corrupt", "promoted": true}})
    );
    let entries = vec![
        KeybindingsEntry::Keep { keep: 2 },
        KeybindingsEntry::Row { row: row("f1") },
    ];
    assert_eq!(
        serde_json::to_value(&entries).unwrap(),
        json!([{ "keep": 2 }, { "row": row("f1") }])
    );
}

// ── the disk implementation ──

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_disk_files_read_bounded_and_replace_atomically() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("config");
    let files = FsKeybindingsFiles::in_dir(&dir);
    let target = dir.join("keybindings.json");

    assert!(matches!(files.read(), Read::Missing), "no folder yet");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&target, padded(MAX_BYTES as usize, false)).unwrap();
    assert!(matches!(files.read(), Read::Bytes(bytes) if bytes.len() as u64 == MAX_BYTES));
    std::fs::write(&target, padded(MAX_BYTES as usize + 1, false)).unwrap();
    assert!(matches!(files.read(), Read::Overflow));

    std::fs::write(&target, b"before").unwrap();
    let held = files.replace(b"after", &|| true).unwrap();
    assert_eq!(held, engram_dashboard_base::file::WriteOutcome::Skipped);
    assert_eq!(std::fs::read(&target).unwrap(), b"before");
    assert_eq!(
        names_in(&dir),
        vec!["keybindings.json"],
        "the temp file is gone"
    );

    let written = files.replace(b"after", &|| false).unwrap();
    assert_eq!(written, engram_dashboard_base::file::WriteOutcome::Written);
    assert_eq!(std::fs::read(&target).unwrap(), b"after");

    let staged = files.stage_recovery_copy(b"dropped").unwrap();
    assert_eq!(std::fs::read(&staged).unwrap(), b"dropped");
    files.discard_recovery_copy(&staged).unwrap();
    assert_eq!(
        names_in(&dir),
        vec!["keybindings.json"],
        "a discarded copy leaves nothing"
    );

    std::fs::write(dir.join("keybindings.json.corrupt"), b"an earlier copy").unwrap();
    // A staged copy a crash or a failed move left is kept: the next one draws another name, never replacing it.
    let left = files.stage_recovery_copy(b"left by a failed move").unwrap();
    let staged = files.stage_recovery_copy(b"checked").unwrap();
    assert_eq!(left, dir.join("keybindings.json.corrupt.staged"));
    assert_eq!(staged, dir.join("keybindings.json.corrupt.staged.1"));
    assert_eq!(std::fs::read(&left).unwrap(), b"left by a failed move");
    for path in [&left, &staged] {
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(
            !engram_dashboard_base::file::is_temp_name(name),
            "base `file::sweep_temps` must never take a staged copy: {name}"
        );
    }
    let swept =
        engram_dashboard_base::file::sweep_temps(&dir, &["keybindings.json"], |_| false).unwrap();
    assert!(swept.is_empty(), "{swept:?}");
    assert!(left.exists() && staged.exists());
    assert_eq!(
        std::fs::read(dir.join("keybindings.json.corrupt")).unwrap(),
        b"an earlier copy",
        "staging does not touch the earlier copy"
    );
    let copy = files.commit_recovery_copy(&staged).unwrap();
    assert_eq!(copy, dir.join("keybindings.json.corrupt"));
    assert_eq!(std::fs::read(&copy).unwrap(), b"checked");
    assert_eq!(
        names_in(&dir),
        vec![
            "keybindings.json",
            "keybindings.json.corrupt",
            "keybindings.json.corrupt.staged"
        ]
    );
}

#[test]
fn an_unusable_file_on_disk_is_copied_aside_only_by_an_accepted_write() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let target = dir.join("keybindings.json");
    let copy = dir.join("keybindings.json.corrupt");
    std::fs::write(&target, b"{broken").unwrap();
    std::fs::write(&copy, b"an earlier copy").unwrap();
    let svc = KeybindingsService::load_from_dir(dir);
    svc.enable_writes();
    let events = Recorder::default();

    assert_eq!(
        kind(write(&svc, &events, 5, json!([row("f1")]))),
        KeybindingsWriteErrorKind::Stale
    );
    assert_eq!(std::fs::read(&copy).unwrap(), b"an earlier copy");

    let written = write(&svc, &events, 0, json!([row("f1")])).unwrap();
    assert_eq!(written.file, KeybindingsFile::Ok);
    assert_eq!(std::fs::read(&copy).unwrap(), b"{broken");
    let doc: Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    assert_eq!(doc["bindings"], json!([row("f1")]));
    assert_eq!(
        names_in(dir),
        vec!["keybindings.json", "keybindings.json.corrupt"]
    );
}

/// Leftover staged copies (kept on purpose) never block recovery: a free name is found past any number of them, nothing is
/// written for a taken one, and none is replaced.
#[test]
fn many_leftover_staged_copies_do_not_block_recovery() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let staged_name = |draw: usize| {
        if draw == 0 {
            "keybindings.json.corrupt.staged".to_string()
        } else {
            format!("keybindings.json.corrupt.staged.{draw}")
        }
    };
    for draw in 0..70 {
        std::fs::write(dir.join(staged_name(draw)), format!("left {draw}")).unwrap();
    }
    std::fs::write(dir.join("keybindings.json"), b"{broken").unwrap();
    let svc = KeybindingsService::load_from_dir(dir);
    svc.enable_writes();

    let written =
        write_entries(&svc, &Recorder::default(), 0, json!([{ "row": row("f1") }])).unwrap();
    assert_eq!(
        written.recovery,
        Some(RecoveryCopy {
            path: dir.join("keybindings.json.corrupt").display().to_string(),
            promoted: true,
        })
    );
    assert_eq!(
        std::fs::read(dir.join("keybindings.json.corrupt")).unwrap(),
        b"{broken"
    );
    for draw in 0..70 {
        assert_eq!(
            std::fs::read_to_string(dir.join(staged_name(draw))).unwrap(),
            format!("left {draw}"),
            "leftover {draw} is never replaced"
        );
    }
    assert!(
        !dir.join(staged_name(70)).exists(),
        "the staged copy moved over .corrupt"
    );
    let names = names_in(dir);
    assert_eq!(names.len(), 70 + 2, "no temp files left: {names:?}");
}
