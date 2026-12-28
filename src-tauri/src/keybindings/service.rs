//! [`KeybindingsService`] — the load, the write with its two disk checks, and publishing a changed state. The rules it keeps are the
//!   module head's (`keybindings/mod.rs`); the write's order is on [`KeybindingsService::write_announced`].

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use engram_dashboard_base::file::WriteOutcome;
use engram_dashboard_base::sync;
use serde_json::Value;

use super::store::{self, Disk, FileNote, Observation};
use super::{
    KeybindingsEntry, KeybindingsFile, KeybindingsFiles, KeybindingsSnapshot,
    KeybindingsWriteError, KeybindingsWriteErrorKind as Kind, KeybindingsWritten, RecoveryCopy,
};

// ADR-0528 · ADR-0529
pub struct KeybindingsService {
    io: Mutex<DiskSide>,
    announce: Mutex<()>,
    state: Mutex<State>,
    origin: String,
}

/// Held for a whole write — the disk handle and what the shell last saw there.
struct DiskSide {
    files: Box<dyn KeybindingsFiles>,
    observed: Observation,
}

/// The published state — a leaf lock: no other lock, IO or notification while holding it.
struct State {
    rev: u64,
    file: KeybindingsFile,
    rows: Vec<Value>,
    writable: bool,
    /// The load's log line, emitted by the first [`KeybindingsService::log_load`].
    load_note: Option<FileNote>,
}

impl State {
    fn snapshot(&self) -> KeybindingsSnapshot {
        KeybindingsSnapshot {
            rev: self.rev,
            file: self.file,
            bindings: self.rows.clone(),
        }
    }
}

impl KeybindingsService {
    pub fn load(files: Box<dyn KeybindingsFiles>) -> Self {
        let (observed, disk) = store::classify(files.read());
        let origin = files.origin();
        Self {
            io: Mutex::new(DiskSide { files, observed }),
            announce: Mutex::new(()),
            state: Mutex::new(State {
                rev: 0,
                file: disk.file(),
                rows: disk.rows(&[]),
                writable: false,
                load_note: Some(disk.note()),
            }),
            origin,
        }
    }

    pub fn load_from_dir(config_dir: &Path) -> Self {
        Self::load(Box::new(store::FsKeybindingsFiles::in_dir(config_dir)))
    }

    /// After this, writes reach the disk; no way back. Call it after the logger is up — it also does [`Self::log_load`].
    pub fn enable_writes(&self) {
        self.lock_state().writable = true;
        self.log_load();
    }

    /// Logs the load's file state, once; a later call has nothing left. For a run that never opens the writes.
    pub fn log_load(&self) {
        let note = {
            let mut state = self.lock_state();
            state
                .load_note
                .take()
                .map(|note| (note, state.rows.len(), state.rev))
        };
        if let Some((note, rows, rev)) = note {
            log_published(&self.origin, "load", &note, rows, rev);
        }
    }

    /// The published state. Does not read the file.
    // ADR-0529 decision 2: re-reading here would let windows hold different rows.
    pub fn get(&self) -> KeybindingsSnapshot {
        self.lock_state().snapshot()
    }

    /// Replaces the user's rows with the list `entries` describes ([`KeybindingsEntry`]). Under the disk lock:
    /// 1. **First check.** Read the file and compare it with the recorded observation. When `expected_rev` is not `rev` or the file
    ///    differs, reload: record the new observation, publish it if the published state or rows change, and answer `Newer`,
    ///    `Oversized` or `Unreadable` for those states, else `Stale` — nothing written.
    /// 2. Otherwise `Newer` / `Oversized` / `Unreadable` refuse with nothing published; malformed entries are `Invalid`
    ///    ([`resolve_entries`]); all rows kept in order is a confirmation (nothing written, `rev` kept); the full new text over the
    ///    cap is `OversizedProposal`.
    /// 3. **Final check.** For an `unusable` file the checked bytes are staged beside `keybindings.json.corrupt`; the temp file is
    ///    written and synced; the file is read again before the rename — before every busy retry of it too. Unchanged → rename.
    ///    Changed (or the read fails) → the temp file and the staged copy are removed, and the change is reloaded and answered as in 1.
    /// 4. **After the rename** the staged copy is moved over `keybindings.json.corrupt`; if that move fails the write still succeeds and
    ///    the staged file stays where it is (logged), so the original bytes are kept. The answer's `recovery` says which.
    ///
    /// A failed or held rename never touches an earlier `.corrupt` copy. `announce` runs at most once, for a published change, under
    /// the notification order lock.
    // ADR-0529 decision 3: both checks, the second on every rename attempt — without them an app write overwrites a hand edit.
    pub(super) fn write_announced(
        &self,
        expected_rev: u64,
        entries: Vec<Value>,
        announce: impl FnOnce(&KeybindingsSnapshot),
    ) -> Result<KeybindingsWritten, KeybindingsWriteError> {
        let mut io = self.lock_io();
        let (writable, rev, applied) = {
            let state = self.lock_state();
            (state.writable, state.rev, state.rows.clone())
        };
        // Logged after the state lock is released — the state lock is a leaf (module head).
        if !writable {
            return Err(self.failed("keybindings writes are not open (before shell setup, or the data folder cannot be written)"));
        }

        let (now, disk) = store::classify(io.files.read());
        if expected_rev != rev || now != io.observed {
            io.observed = now;
            let published = self.publish(io, &disk, Publish::Reload, announce);
            return Err(self.reply(&disk, published.rev));
        }
        if let Some(refused) = self.refusal(&disk) {
            return Err(refused);
        }
        let rows = match resolve_entries(entries, &applied) {
            Ok(Resolved::AllKept) => {
                return Ok(KeybindingsWritten {
                    snapshot: self.get(),
                    recovery: None,
                })
            }
            Ok(Resolved::Rows(rows)) => rows,
            Err(InvalidEntry { at, problem }) => {
                tracing::warn!(
                    module = "keybindings",
                    source = %self.origin,
                    entry = at,
                    published = applied.len(),
                    "keybindings write refused: invalid entry: {problem}"
                );
                return Err(KeybindingsWriteError::new(
                    Kind::Invalid,
                    format!(
                        "invalid keybindings entry {at}: {problem} ({} published rows); nothing was written",
                        applied.len()
                    ),
                ));
            }
        };

        let (base, checked) = match disk {
            Disk::Usable { doc, .. } => (Some(doc), None),
            // ADR-0527: the recovery copy is made from the bytes checked here, and only for an accepted write.
            Disk::Unusable { .. } => (None, io.observed.bytes().map(<[u8]>::to_vec)),
            // `Missing` — the refused states returned above.
            _ => (None, None),
        };
        let doc = store::envelope(base, rows.clone());
        let text = store::render(&doc)
            .map_err(|e| self.failed(format!("could not serialize the keybindings: {e}")))?;
        if text.len() as u64 > store::MAX_BYTES {
            tracing::warn!(
                module = "keybindings",
                source = %self.origin,
                bytes = text.len(),
                cap = store::MAX_BYTES,
                "keybindings write refused: proposal over the size cap"
            );
            return Err(KeybindingsWriteError::new(
                Kind::OversizedProposal,
                format!(
                    "the new keybindings file would be {} bytes, over the {} byte cap; nothing was written",
                    text.len(),
                    store::MAX_BYTES
                ),
            ));
        }

        let staged = match &checked {
            Some(bytes) => match io.files.stage_recovery_copy(bytes) {
                Ok(staged) => Some(staged),
                Err(e) => {
                    return Err(self.failed(format!(
                        "could not stage the keybindings recovery copy, so nothing was written: {e}"
                    )))
                }
            },
            None => None,
        };
        let changed = RefCell::new(None);
        let replaced = {
            let side = &*io;
            // Asked before every rename attempt, busy retries included: a change landing during a retry is found too.
            let skip = || {
                let (now, disk) = store::classify(side.files.read());
                let differs = now != side.observed;
                if differs {
                    *changed.borrow_mut() = Some((now, disk));
                }
                differs
            };
            side.files.replace(text.as_bytes(), &skip)
        };
        if !matches!(replaced, Ok(WriteOutcome::Written)) {
            if let Some(staged) = &staged {
                self.discard_staged(&*io.files, staged);
            }
        }

        match (replaced, changed.into_inner()) {
            (Ok(WriteOutcome::Written), _) => {
                io.observed = Observation::Bytes(text.into_bytes());
                let recovery = staged
                    .as_deref()
                    .map(|staged| self.commit_staged(&*io.files, staged));
                Ok(KeybindingsWritten {
                    snapshot: self.publish(
                        io,
                        &Disk::Usable { doc, rows },
                        Publish::Commit,
                        announce,
                    ),
                    recovery,
                })
            }
            (Ok(WriteOutcome::Skipped), Some((now, disk))) => {
                io.observed = now;
                let published = self.publish(io, &disk, Publish::Reload, announce);
                Err(self.reply(&disk, published.rev))
            }
            (Ok(WriteOutcome::Skipped), None) => Err(self.failed(
                "the keybindings write was held before the rename without a recorded change",
            )),
            (Err(e), _) => Err(self.failed(format!("could not write the keybindings file: {e}"))),
        }
    }

    // After the target rename — the earlier copy is replaced only now.
    fn commit_staged(&self, files: &dyn KeybindingsFiles, staged: &Path) -> RecoveryCopy {
        match files.commit_recovery_copy(staged) {
            Ok(to) => {
                tracing::warn!(
                    module = "keybindings",
                    source = %self.origin,
                    copied_to = %to.display(),
                    "copied the unusable keybindings file aside; wrote a new one"
                );
                RecoveryCopy {
                    path: to.display().to_string(),
                    promoted: true,
                }
            }
            Err(e) => {
                tracing::warn!(
                    module = "keybindings",
                    source = %self.origin,
                    staged = %staged.display(),
                    "could not move the keybindings recovery copy into place; the original bytes stay in the staged file: {e}"
                );
                RecoveryCopy {
                    path: staged.display().to_string(),
                    promoted: false,
                }
            }
        }
    }

    fn discard_staged(&self, files: &dyn KeybindingsFiles, staged: &Path) {
        match files.discard_recovery_copy(staged) {
            Ok(()) => tracing::debug!(
                module = "keybindings",
                staged = %staged.display(),
                "keybindings recovery copy discarded; the earlier copy is kept"
            ),
            Err(e) => tracing::warn!(
                module = "keybindings",
                staged = %staged.display(),
                "could not remove the staged keybindings recovery copy: {e}"
            ),
        }
    }

    /// Makes `disk` the published state — `rev` + 1, a log line, `announce` — and answers the state after: always for a commit (the
    /// file changed on disk, even when its rows equal the published ones), for a reload only when its file state or rows differ. The
    /// disk lock is released before `announce` runs.
    fn publish(
        &self,
        io: MutexGuard<'_, DiskSide>,
        disk: &Disk,
        why: Publish,
        announce: impl FnOnce(&KeybindingsSnapshot),
    ) -> KeybindingsSnapshot {
        let _order = self.lock_announce();
        let (snapshot, changed) = {
            let mut state = self.lock_state();
            let file = disk.file();
            let rows = disk.rows(&state.rows);
            let changed = why == Publish::Commit || file != state.file || rows != state.rows;
            if changed {
                state.file = file;
                state.rows = rows;
                state.rev += 1;
            }
            (state.snapshot(), changed)
        };
        drop(io);
        if changed {
            log_published(
                &self.origin,
                why.on(),
                &disk.note(),
                snapshot.bindings.len(),
                snapshot.rev,
            );
            announce(&snapshot);
        }
        snapshot
    }

    /// The answer to a reload: the refusing state's, else `Stale`.
    fn reply(&self, disk: &Disk, rev: u64) -> KeybindingsWriteError {
        self.refusal(disk).unwrap_or_else(|| {
            tracing::debug!(module = "keybindings", rev, "keybindings write stale");
            KeybindingsWriteError::new(
                Kind::Stale,
                format!("the keybindings or their file changed since that snapshot (now rev {rev}); pull keybindings_get, recompute and write again"),
            )
        })
    }

    /// The reply-table states that refuse any write: `newer`, `oversized`, `unreadable` (they win over `Stale`). Logs the refusal.
    fn refusal(&self, disk: &Disk) -> Option<KeybindingsWriteError> {
        let origin = &self.origin;
        match disk {
            Disk::Newer { found } => {
                tracing::warn!(module = "keybindings", source = %origin, found, "keybindings write refused: newer file");
                Some(KeybindingsWriteError::new(
                    Kind::Newer,
                    format!("the keybindings file was written by a newer version of the app (version {found}); not overwritten"),
                ))
            }
            Disk::Oversized => {
                tracing::warn!(module = "keybindings", source = %origin, cap = store::MAX_BYTES, "keybindings write refused: file over the size cap");
                Some(KeybindingsWriteError::new(
                    Kind::Oversized,
                    format!(
                        "the keybindings file is over the {} byte cap; shrink or remove it by hand — not overwritten",
                        store::MAX_BYTES
                    ),
                ))
            }
            Disk::Unreadable(e) => {
                tracing::warn!(module = "keybindings", source = %origin, "keybindings write refused: file unreadable: {e}");
                Some(KeybindingsWriteError::new(
                    Kind::Unreadable,
                    format!("could not read the keybindings file right now, so nothing was written — usually a brief lock; try again shortly: {e}"),
                ))
            }
            Disk::Usable { .. } | Disk::Missing | Disk::Unusable { .. } => None,
        }
    }

    /// `Internal` with its log line.
    fn failed(&self, message: impl Into<String>) -> KeybindingsWriteError {
        let message = message.into();
        tracing::warn!(module = "keybindings", source = %self.origin, "keybindings write failed: {message}");
        KeybindingsWriteError::new(Kind::Internal, message)
    }

    // Keeps running when poisoned — the published state changes only after the disk step it follows, and `io` · `announce` only
    //   keep order.
    fn lock_io(&self) -> MutexGuard<'_, DiskSide> {
        sync::lock(&self.io)
    }

    fn lock_announce(&self) -> MutexGuard<'_, ()> {
        sync::lock(&self.announce)
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    /// Which locks are held right now — (disk, notification order, state); for tests of the lock rule.
    #[cfg(test)]
    pub(super) fn held_locks(&self) -> (bool, bool, bool) {
        (
            self.io.try_lock().is_err(),
            self.announce.try_lock().is_err(),
            self.state.try_lock().is_err(),
        )
    }
}

/// What a valid entry list asks for.
#[derive(Debug, PartialEq)]
enum Resolved {
    /// Every published row kept, in order — a confirmation.
    AllKept,
    Rows(Vec<Value>),
}

/// The first entry that makes the list invalid, and why.
#[derive(Debug, PartialEq)]
struct InvalidEntry {
    at: usize,
    problem: &'static str,
}

/// Decodes `entries` ([`KeybindingsEntry`]) against the published rows — one pass, each `keep` copies the stored value.
fn resolve_entries(entries: Vec<Value>, published: &[Value]) -> Result<Resolved, InvalidEntry> {
    let mut used = vec![false; published.len()];
    let mut all_kept = entries.len() == published.len();
    let mut rows = Vec::with_capacity(entries.len());
    for (at, entry) in entries.into_iter().enumerate() {
        let invalid = |problem| InvalidEntry { at, problem };
        match decode_entry(entry).map_err(invalid)? {
            KeybindingsEntry::Keep { keep } => {
                let index = usize::try_from(keep)
                    .ok()
                    .filter(|index| *index < published.len())
                    .ok_or(invalid("`keep` is out of range"))?;
                if std::mem::replace(&mut used[index], true) {
                    return Err(invalid("`keep` is used twice"));
                }
                all_kept &= index == at;
                rows.push(published[index].clone());
            }
            KeybindingsEntry::Row { row } => {
                all_kept = false;
                rows.push(row);
            }
        }
    }
    Ok(if all_kept {
        Resolved::AllKept
    } else {
        Resolved::Rows(rows)
    })
}

/// One entry: an object with exactly one key, `keep` (a non-negative integer) or `row` (any value).
fn decode_entry(entry: Value) -> Result<KeybindingsEntry, &'static str> {
    let Value::Object(mut entry) = entry else {
        return Err("not an object");
    };
    if entry.len() != 1 {
        return Err("needs exactly one of `keep` and `row`");
    }
    if let Some(row) = entry.remove("row") {
        return Ok(KeybindingsEntry::Row { row });
    }
    match entry.remove("keep") {
        Some(keep) => keep
            .as_u64()
            .map(|keep| KeybindingsEntry::Keep { keep })
            .ok_or("`keep` is not a non-negative integer"),
        None => Err("needs exactly one of `keep` and `row`"),
    }
}

/// Why [`KeybindingsService::publish`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Publish {
    /// An own write reached the disk — always a new `rev` and an event.
    Commit,
    /// A disk check found a change — a new `rev` and an event only if the published state changes.
    Reload,
}

impl Publish {
    fn on(self) -> &'static str {
        match self {
            Publish::Commit => "write",
            Publish::Reload => "write check",
        }
    }
}

/// The one log line of a published state (`on` = `load` · `write` · `write check`) — the state, never file content.
fn log_published(origin: &str, on: &'static str, note: &FileNote, rows: usize, rev: u64) {
    match note {
        FileNote::Ok | FileNote::Missing => tracing::info!(
            module = "keybindings",
            source = %origin,
            on,
            state = ?note,
            rows,
            rev,
            "keybindings published"
        ),
        FileNote::Newer { found } => tracing::warn!(
            module = "keybindings",
            source = %origin,
            on,
            found = *found,
            rev,
            "keybindings file not applied: newer version"
        ),
        FileNote::Oversized => tracing::warn!(
            module = "keybindings",
            source = %origin,
            on,
            cap = store::MAX_BYTES,
            rev,
            "keybindings file not applied: over the size cap"
        ),
        FileNote::Unusable { reason } => tracing::warn!(
            module = "keybindings",
            source = %origin,
            on,
            rev,
            "keybindings file not applied: unusable: {reason}"
        ),
        FileNote::Unreadable { error } => tracing::warn!(
            module = "keybindings",
            source = %origin,
            on,
            rows,
            rev,
            "keybindings file unreadable; applied rows kept: {error}"
        ),
    }
}

/// Announces a change of the published state — production = the shell's Tauri adapter (`commands/keybindings.rs`), tests = a fake
/// (ADR-0012). Not called for a write that changed nothing (a confirmation, a refusal with nothing reloaded).
pub trait KeybindingsEvents: Send + Sync {
    /// The whole new state. Called under the notification order lock (the disk and state locks are released), in `rev` order — do
    /// not block (production = Tauri `emit`, which only hands off to the event loop). `KeybindingsService::get` is fine; a keybindings
    /// write deadlocks.
    fn changed(&self, snapshot: &KeybindingsSnapshot);
}

/// [`KeybindingsService::write_announced`] + notification — the write `keybindings_write` runs. Waits for the disk (up to `sync_all`)
/// — do not call it from an async worker.
pub fn write_and_notify(
    service: &KeybindingsService,
    events: &dyn KeybindingsEvents,
    expected_rev: u64,
    entries: Vec<Value>,
) -> Result<KeybindingsWritten, KeybindingsWriteError> {
    service.write_announced(expected_rev, entries, |snapshot| events.changed(snapshot))
}
