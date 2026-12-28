//! Saving a draft over the shell's daemon connection — the module head's "One writer" and "A save goes out on one daemon connection".

use std::time::Instant;

use engram_dashboard_base::sync;
use serde_json::{Map, Value};

use super::admission::{address, check_daemon_id};
use super::drafts::{bump, Drafts};
use super::entry::{key_for, Entry, Key};
use super::notices::{mirror, note_state};
use super::ports::DaemonFailure;
use super::rewrite;
use super::types::{gone, DraftRefusal, SaveAnswer, SaveOutcome, DRAFT_GONE};
use super::PresetDrafts;

impl PresetDrafts {
    /// `draft_save` — saves one draft over the shell's daemon connection. `window` = the asking view's window (`None` = Save All).
    pub async fn save(
        &self,
        window: Option<&str>,
        daemon_id: &str,
        path: &str,
    ) -> Result<SaveAnswer, DraftRefusal> {
        let (daemon_id, path) = address(daemon_id, path)?;
        self.read_files(&daemon_id);
        self.save_key(window, key_for(&daemon_id, &path), &path)
            .await
    }

    async fn save_key(
        &self,
        window: Option<&str>,
        key: Key,
        path: &str,
    ) -> Result<SaveAnswer, DraftRefusal> {
        let mut out = Vec::new();
        let id = {
            let mut s = sync::lock(&self.state);
            s.refuse_if_closing()?;
            let entry = s.entries.get_mut(&key).ok_or_else(|| gone(path))?;
            let outcome = if entry.saving {
                Some(SaveOutcome::Busy)
            } else if !entry.dirty() {
                Some(SaveOutcome::Clean)
            } else {
                None
            };
            if let Some(outcome) = outcome {
                return Ok(SaveAnswer {
                    path: entry.path.clone(),
                    outcome,
                    entry: Some(entry.snapshot(&key.0)),
                });
            }
            let before = entry.state();
            entry.saving = true;
            mirror(&key, entry, window, &mut out);
            note_state(&key, before, entry, &mut out);
            entry.id
        };
        self.emit(out);
        Ok(self.save_marked(id, &key, path, window).await)
    }

    /// The save of a draft already marked `saving`; every way out clears the mark ([`Self::settle`]). The id check, the viewless
    /// check read and the save are bound to one daemon connection.
    // ADR-0525 decision 2: a reconnect between the check and the send must not let the save reach another daemon.
    async fn save_marked(
        &self,
        id: u64,
        key: &Key,
        path: &str,
        window: Option<&str>,
    ) -> SaveAnswer {
        let link = match self.daemon_link(&key.0).await {
            Ok(link) => link,
            Err(outcome) => return self.settle(id, path, window, |_, _, _| outcome),
        };
        // A draft with no view (restored, or closed earlier) is checked against its file first.
        let viewless = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                (entry.view_count() == 0).then(|| {
                    (
                        entry.path.clone(),
                        entry.base_rev.clone(),
                        entry.lists.as_ref().map(|lists| lists.baseline.clone()),
                    )
                })
            })
        };
        if let Some((read_path, base_rev, Some(baseline))) = viewless {
            match self.daemon.preset_get(link, &read_path).await {
                Err(DaemonFailure::LinkChanged) => {
                    self.forget_link(link);
                    return self.settle(id, path, window, |_, _, _| SaveOutcome::LinkChanged);
                }
                Err(failure) => {
                    let message = failure.message();
                    return self.settle(id, path, window, |_, _, _| SaveOutcome::ReadFailed {
                        message,
                    });
                }
                Ok(read) => {
                    let Some(file_rev) = read.get("rev").and_then(Value::as_str).map(str::to_owned)
                    else {
                        return self.settle(id, path, window, |_, _, _| SaveOutcome::ReadFailed {
                            message: "preset.get answered no rev".to_owned(),
                        });
                    };
                    if base_rev.as_deref() != Some(file_rev.as_str()) {
                        // ADR-0525 decision 2: a file holding just a structural rewrite (or the baseline as it is) still saves.
                        let holds_baseline = rewrite::project_read(&read, &baseline) == baseline;
                        let accepted =
                            holds_baseline && self.take_base_rev(id, &baseline, &file_rev);
                        if !accepted {
                            return self.settle(id, path, window, |_, _, _| {
                                SaveOutcome::ChangedMeanwhile { file_rev }
                            });
                        }
                    }
                }
            }
        }
        // What is sent: `current` now, only the fields that differ from the baseline (every field when it is unknown); `path`
        //   last, so no field of the draft names the target.
        let sending = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                let lists = entry.lists.as_ref()?;
                let mut args = Map::new();
                for (name, value) in &lists.current {
                    if entry.baseline_unknown || lists.baseline.get(name) != Some(value) {
                        args.insert(name.clone(), value.clone());
                    }
                }
                args.insert("path".to_owned(), Value::String(entry.path.clone()));
                Some((lists.current.clone(), args, entry.rewrites))
            })
        };
        let Some((sent, args, rewrites)) = sending else {
            return self.settle(id, path, window, |_, _, _| SaveOutcome::Gone);
        };
        let reply = self.daemon.preset_save(link, args).await;
        if reply == Err(DaemonFailure::LinkChanged) {
            self.forget_link(link);
        }
        self.settle(id, path, window, move |entry, last_rev, now| match reply {
            Ok(rev) => {
                if let Some(lists) = entry.lists.as_mut() {
                    if entry.rewrites == rewrites {
                        lists.baseline = sent.clone();
                        entry.baseline_unknown = false;
                    } else {
                        // Moved or rewritten during the save: what the file now holds is not known.
                        entry.baseline_unknown = true;
                    }
                }
                entry.base_rev = Some(rev);
                let rev = bump(last_rev);
                entry.baseline_at = rev;
                entry.changed_at(rev, now);
                SaveOutcome::Saved {
                    same: entry.lists.as_ref().map(|lists| &lists.current) == Some(&sent),
                }
            }
            Err(DaemonFailure::Refused {
                code,
                message,
                args,
            }) => SaveOutcome::Refused {
                code,
                message,
                args,
            },
            Err(DaemonFailure::LinkChanged) => SaveOutcome::LinkChanged,
            Err(DaemonFailure::NoAnswer(message)) => {
                if !entry.baseline_unknown {
                    entry.baseline_unknown = true;
                    let rev = bump(last_rev);
                    entry.changed_at(rev, now);
                }
                SaveOutcome::NoAnswer { message }
            }
        })
    }

    /// A viewless draft's file holds its baseline under another `rev`: that `rev` becomes `base_rev` — when the baseline is
    /// still the one compared.
    fn take_base_rev(&self, id: u64, compared: &Map<String, Value>, file_rev: &str) -> bool {
        let now = self.now();
        let mut s = sync::lock(&self.state);
        let Some(at) = s.key_of_id(id) else {
            return false;
        };
        let Drafts {
            entries, last_rev, ..
        } = &mut *s;
        let entry = entries.get_mut(&at).expect("found by id above");
        if entry.lists.as_ref().map(|lists| &lists.baseline) != Some(compared) {
            return false;
        }
        entry.base_rev = Some(file_rev.to_owned());
        let rev = bump(last_rev);
        entry.changed_at(rev, now);
        true
    }

    /// Ends a save: clears `saving`, applies `finish` to the entry (found again by id) and tells the views.
    fn settle(
        &self,
        id: u64,
        path: &str,
        window: Option<&str>,
        finish: impl FnOnce(&mut Entry, &mut u64, Instant) -> SaveOutcome,
    ) -> SaveAnswer {
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            match s.key_of_id(id) {
                None => SaveAnswer {
                    path: path.to_owned(),
                    outcome: SaveOutcome::Gone,
                    entry: None,
                },
                Some(at) => {
                    let Drafts {
                        entries, last_rev, ..
                    } = &mut *s;
                    let entry = entries.get_mut(&at).expect("found by id above");
                    let before = entry.state();
                    entry.saving = false;
                    let rev_before = entry.rev;
                    let outcome = finish(entry, last_rev, now);
                    if entry.rev != rev_before || entry.state() != before {
                        mirror(&at, entry, window, &mut out);
                    }
                    note_state(&at, before, entry, &mut out);
                    let answer = SaveAnswer {
                        path: entry.path.clone(),
                        outcome,
                        entry: Some(entry.snapshot(&at.0)),
                    };
                    s.retire_idle(now);
                    answer
                }
            }
        };
        self.emit(out);
        answer
    }

    /// `draft_save_all` — saves every dirty draft of `daemon_id` in key order; a failure leaves the others saved.
    pub async fn save_all(&self, daemon_id: &str) -> Result<Vec<SaveAnswer>, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let mut answers = Vec::new();
        for (key, path) in self.dirty_of(&daemon_id) {
            match self.save_key(None, key, &path).await {
                Ok(answer) => answers.push(answer),
                Err(refusal) if refusal.code == DRAFT_GONE => answers.push(SaveAnswer {
                    path,
                    outcome: SaveOutcome::Gone,
                    entry: None,
                }),
                Err(refusal) => return Err(refusal),
            }
        }
        Ok(answers)
    }
}
