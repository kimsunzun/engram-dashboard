//! Telling the windows — the module head's "Who hears what". Collected under the store lock, sent by [`PresetDrafts::emit`] after it.

use engram_dashboard_base::sync;

use super::entry::{Entry, Key};
use super::quit::answered_quit;
use super::types::{DraftNotice, DraftsChanged, DraftsUnwritten};
use super::PresetDrafts;

pub(super) enum Emit {
    Updated(Vec<String>, DraftNotice),
    Changed(DraftsChanged),
}

pub(super) fn changed_event(daemon_id: &str, path: &str, (dirty, saving): (bool, bool)) -> Emit {
    Emit::Changed(DraftsChanged {
        daemon_id: daemon_id.to_owned(),
        path: path.to_owned(),
        dirty,
        saving,
    })
}

/// `drafts:changed` when `dirty` or `saving` moved from `before`.
pub(super) fn note_state(key: &Key, before: (bool, bool), entry: &Entry, out: &mut Vec<Emit>) {
    if entry.state() != before {
        out.push(changed_event(&key.0, &entry.path, entry.state()));
    }
}

/// The mirror: the entry to each window holding a view of it — to `sender`'s window only when it holds a second view.
pub(super) fn mirror(key: &Key, entry: &Entry, sender: Option<&str>, out: &mut Vec<Emit>) {
    let windows: Vec<String> = entry
        .views
        .iter()
        .filter(|(window, count)| Some(window.as_str()) != sender || **count > 1)
        .map(|(window, _)| window.clone())
        .collect();
    if !windows.is_empty() {
        out.push(Emit::Updated(
            windows,
            DraftNotice {
                entry: entry.snapshot(&key.0),
                map: None,
            },
        ));
    }
}

impl PresetDrafts {
    /// Sends the notices a command collected, the derived `unwritten` when it moved, and a held quit's release when its drafts
    /// are all answered.
    pub(super) fn emit(&self, out: Vec<Emit>) {
        for emit in out {
            match emit {
                Emit::Updated(windows, notice) => self.events.updated(&windows, &notice),
                Emit::Changed(change) => self.events.changed(&change),
            }
        }
        let (unwritten, resume) = {
            let mut s = sync::lock(&self.state);
            let unwritten = s
                .entries
                .values()
                .any(|entry| entry.dirty() && entry.disk.failed);
            let told = (unwritten != s.unwritten_told).then_some(unwritten);
            s.unwritten_told = unwritten;
            (told, answered_quit(&mut s))
        };
        if let Some(failed) = unwritten {
            self.events.unwritten(&DraftsUnwritten { failed });
        }
        if let Some(hold) = resume {
            self.quit_changed.notify_waiters();
            self.events.quit_unblocked(hold);
        }
        self.wake.notify_one();
    }
}
