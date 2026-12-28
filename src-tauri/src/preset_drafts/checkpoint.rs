//! Writing the drafts to disk and removing the files none needs — the module head's "Persistence".

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;

use super::disk;
use super::drafts::Drafts;
use super::entry::{name_of, Key, UNKNOWN_FILE};
use super::types::DraftAddress;
use super::PresetDrafts;

/// A checkpoint waits this long after a draft's last change (VS Code's hot-exit backup delay — ui-conventions C5).
pub const CHECKPOINT_DELAY: Duration = Duration::from_millis(1000);
/// During continuous editing a draft is still written at least this often; also the retry pause after a failed write.
pub const CHECKPOINT_MAX_INTERVAL: Duration = Duration::from_secs(5);

/// One checkpoint file operation, decided under the lock and done outside it.
struct Job {
    /// `None` = an orphan.
    id: Option<u64>,
    name: String,
    rev: u64,
    kind: JobKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Write,
    /// The entry's own file — it is clean.
    RemoveOwn,
    RemoveSuperseded,
    RemoveOrphan,
}

impl PresetDrafts {
    /// When the next checkpoint is due; `None` = nothing pending.
    pub fn next_checkpoint(&self) -> Option<Instant> {
        let s = sync::lock(&self.state);
        s.entries
            .values()
            .filter_map(|entry| entry.disk.due)
            .chain(s.orphans_due)
            .min()
    }

    /// Writes the drafts whose write is due (`everything` = all of them, at quit or when a phone's app is suspended), then removes the files no draft needs: a clean
    /// draft's own file, a draft's earlier files once its own holds its `rev`, and orphans. Answers the dirty drafts whose own file
    /// does not hold their `rev` afterwards.
    pub fn checkpoint(&self, everything: bool) -> Vec<DraftAddress> {
        // A daemon whose files could not all be read is read again first — its drafts are not written until they are.
        let waiting: BTreeSet<String> = {
            let s = sync::lock(&self.state);
            s.entries
                .keys()
                .filter(|key| !s.read_daemons.contains(&key.0))
                .map(|key| key.0.clone())
                .collect()
        };
        for daemon_id in waiting {
            self.read_files(&daemon_id);
        }
        let _io = sync::lock(&self.io);
        let now = self.now();
        // With `everything`, each draft the disk lags behind is taken, whether or not its checkpoint is scheduled.
        let due = |at: Option<Instant>| everything || at.is_some_and(|at| at <= now);

        // Writes.
        let writes: Vec<(Job, Vec<u8>)> = {
            let mut s = sync::lock(&self.state);
            let held = s.held_names();
            let Drafts {
                entries,
                read_daemons,
                protected,
                ..
            } = &mut *s;
            let mut jobs = Vec::new();
            for (key, entry) in entries.iter_mut() {
                if entry.durable() || !due(entry.disk.due) {
                    continue;
                }
                let name = name_of(key);
                if !read_daemons.contains(&key.0) || protected.contains(&name) {
                    // Its daemon's files are not all read, or its name holds a file that could not be read: not written over.
                    entry.disk.failed = true;
                    entry.retry_later(now);
                    continue;
                }
                if held.contains(&name) {
                    // Another draft's earlier file — it goes once that draft's own file is written.
                    entry.disk.due = Some(now + CHECKPOINT_DELAY);
                    continue;
                }
                let Some(file) = entry.file(&key.0) else {
                    continue;
                };
                jobs.push((
                    Job {
                        id: Some(entry.id),
                        name,
                        rev: entry.rev,
                        kind: JobKind::Write,
                    },
                    disk::encode(&file),
                ));
            }
            jobs
        };
        let written: Vec<(Job, io::Result<()>)> = writes
            .into_iter()
            .map(|(job, bytes)| {
                let result = self.disk.write(&job.name, &bytes);
                (job, result)
            })
            .collect();
        {
            let mut s = sync::lock(&self.state);
            for (job, result) in written {
                let here = job
                    .id
                    .and_then(|id| s.key_of_id(id))
                    .filter(|at| name_of(at) == job.name);
                match (result, here) {
                    (Ok(()), Some(at)) => {
                        let entry = s.entries.get_mut(&at).expect("found by id above");
                        entry.disk.written = Some(job.rev);
                        entry.disk.failed = false;
                        // ADR-0525: a draft that turned clean during the write now has a file to remove — scheduled here.
                        entry.ensure_scheduled(now);
                    }
                    (Ok(()), None) => s.stray_file(job.name, now),
                    (Err(e), Some(at)) => {
                        let entry = s.entries.get_mut(&at).expect("found by id above");
                        if entry.disk.failed {
                            tracing::debug!(path = %entry.path, "draft file write failed again: {e}");
                        } else {
                            tracing::warn!(path = %entry.path, "draft file write failed; draft kept in memory: {e}");
                        }
                        entry.disk.failed = true;
                        entry.retry_later(now);
                    }
                    (Err(_), None) => {}
                }
            }
        }

        // Removals — decided after the writes, so an earlier file goes only once its replacement landed.
        let removals: Vec<Job> = {
            let mut s = sync::lock(&self.state);
            let mut jobs = Vec::new();
            for entry in s.entries.values() {
                if !due(entry.disk.due) {
                    continue;
                }
                if !entry.dirty() && entry.disk.written.is_some() {
                    jobs.push(Job {
                        id: Some(entry.id),
                        name: String::new(),
                        rev: entry.rev,
                        kind: JobKind::RemoveOwn,
                    });
                }
                if entry.durable() {
                    for name in &entry.disk.superseded {
                        jobs.push(Job {
                            id: Some(entry.id),
                            name: name.clone(),
                            rev: entry.rev,
                            kind: JobKind::RemoveSuperseded,
                        });
                    }
                }
            }
            for job in jobs.iter_mut().filter(|job| job.kind == JobKind::RemoveOwn) {
                let at = s
                    .key_of_id(job.id.expect("set above"))
                    .expect("listed above");
                job.name = name_of(&at);
            }
            if everything || due(s.orphans_due) {
                s.orphans_due = None;
                let held = s.held_names();
                let live: BTreeMap<String, Key> = s
                    .entries
                    .keys()
                    .map(|key| (name_of(key), key.clone()))
                    .collect();
                for name in s.orphans.clone() {
                    if held.contains(&name) {
                        s.orphans.remove(&name);
                    } else if let Some(key) = live.get(&name) {
                        // A live draft holds this name again: the file is its own now.
                        s.orphans.remove(&name);
                        let entry = s.entries.get_mut(key).expect("listed above");
                        entry.disk.written.get_or_insert(UNKNOWN_FILE);
                        entry.ensure_scheduled(now);
                    } else {
                        jobs.push(Job {
                            id: None,
                            name,
                            rev: 0,
                            kind: JobKind::RemoveOrphan,
                        });
                    }
                }
            }
            jobs
        };
        let removed: Vec<(Job, io::Result<()>)> = removals
            .into_iter()
            .map(|job| {
                let result = self.disk.remove(&job.name);
                (job, result)
            })
            .collect();
        let unsettled = {
            let mut s = sync::lock(&self.state);
            let mut failing = false;
            for (job, result) in removed {
                let at = job.id.and_then(|id| s.key_of_id(id));
                match result {
                    Ok(()) => match job.kind {
                        JobKind::RemoveOwn => {
                            if let Some(entry) = at
                                .filter(|at| name_of(at) == job.name)
                                .and_then(|at| s.entries.get_mut(&at))
                            {
                                entry.disk.written = None;
                                entry.ensure_scheduled(now);
                            }
                        }
                        JobKind::RemoveSuperseded => {
                            s.orphans.remove(&job.name);
                            if let Some(entry) = at.and_then(|at| s.entries.get_mut(&at)) {
                                entry.disk.superseded.retain(|name| *name != job.name);
                                entry.ensure_scheduled(now);
                            }
                        }
                        JobKind::RemoveOrphan => {
                            s.orphans.remove(&job.name);
                        }
                        JobKind::Write => {}
                    },
                    Err(e) => {
                        if !s.removal_failing && !failing {
                            tracing::warn!(file = %job.name, "draft file removal failed: {e}");
                        } else {
                            tracing::debug!(file = %job.name, "draft file removal failed again: {e}");
                        }
                        failing = true;
                        match at.and_then(|at| s.entries.get_mut(&at)) {
                            Some(entry) => entry.retry_later(now),
                            None => {
                                let retry = now + CHECKPOINT_MAX_INTERVAL;
                                s.orphans_due =
                                    Some(s.orphans_due.map_or(retry, |due| due.min(retry)));
                            }
                        }
                    }
                }
            }
            s.removal_failing = failing;
            s.unsettled()
        };
        self.emit(Vec::new());
        unsettled.into_iter().map(|(draft, _)| draft).collect()
    }

    /// The checkpoint loop: sleeps until the next due checkpoint or a change, then writes what is due. Runs for the app's life.
    pub async fn run_checkpoints(self: Arc<Self>) {
        loop {
            match self.next_checkpoint() {
                Some(at) => {
                    let wait = at.saturating_duration_since(self.now());
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => {}
                        _ = self.wake.notified() => continue,
                    }
                }
                None => {
                    self.wake.notified().await;
                    continue;
                }
            }
            let store = self.clone();
            if let Err(e) = tokio::task::spawn_blocking(move || store.checkpoint(false)).await {
                tracing::error!("draft checkpoint task ended abnormally: {e}");
            }
        }
    }
}
