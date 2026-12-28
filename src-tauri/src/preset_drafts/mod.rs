//! The preset edit drafts — one draft per preset, keyed by (daemon identity = `library.status` `daemon_id`, opaque here; the
//! preset's virtual path by platform path identity — `path_key`, so two spellings of one preset are one draft, the first spelling
//! kept for display), shared by every library view of that preset in every window. The shell owns it and views render it; the
//! shell performs every save over its own daemon connection.
//!
//! ## Rules (invariants)
//! - **One writer:** this store. Each command is one step under the store lock; a save holds no lock while it waits for the
//!   daemon, so writes keep landing meanwhile (last write wins — ui-rules R4). Notices go out after the lock is released.
//! - **An entry:** `rev` (one store-wide counter, raised on every change of what a view or the file holds, continued from the
//!   files after a restart), `current` · `baseline` (JSON objects in the `preset.save` wire shape the view built; absent = not
//!   loaded), `base_rev` (the file `rev` the baseline came from), `baseline_at` (the `rev` at which the baseline last changed),
//!   `baseline_unknown` (a save got no answer), `saving`. `dirty` = `current` ≠ `baseline` by JSON equality.
//! - **Admission:** a draft's top-level fields are lists (arrays) and never one of `preset.save`'s other argument names
//!   ([`RESERVED_FIELDS`](admission::RESERVED_FIELDS)); sizes are capped; restored files go through the same checks.
//! - **The shell knows no list name** — only that an object item carries its library path in `path` (`rewrite`).
//! - **Views** are counted per (window, key) from `open` / `close`; a window's destroy drops its counts. **An entry that is
//!   clean, has no view and is not saving goes** — checked after every command that can make it so. A command naming a key the
//!   store no longer holds is refused [`DRAFT_GONE`] — the view opens it again.
//! - **Who hears what:** `updated` (the whole entry) to each window holding a view of the key — to the window of the view that
//!   sent the change only when it holds a second view of it; a structural rewrite's notice (with its `map`) to every window
//!   holding a view of any draft of that daemon. `changed` to every window whenever `dirty` or `saving` changes, on forget and on
//!   a re-key (old and new key).
//! - **A save goes out on one daemon connection:** the daemon-id check, the check read of a viewless draft and `preset.save` are
//!   bound to the connection generation the id was read on; a reconnect between them refuses the save before anything is sent.
//! - **Persistence:** a dirty entry is written about [`CHECKPOINT_DELAY`] after its last change, at most
//!   [`CHECKPOINT_MAX_INTERVAL`] after its first unwritten change, at quit and when a phone's app is suspended; its file goes when it turns clean. **A draft's
//!   earlier file (from before a re-key, or found under an old name) is removed only once its own file holds its `rev` or it is
//!   clean.** A failed write keeps the draft and is tried again at the next change or after the maximum interval; `unwritten` is
//!   derived from the dirty drafts whose last write failed. A daemon's files are read when its id is first asked for — again on
//!   the next command while the folder or a file cannot be read, and until then that daemon's drafts are not written; a file that
//!   cannot be read or admitted is never written over or removed. Another daemon's files stay on disk unshown.
//! - **Quit** (tray) writes every pending draft before the daemon is stopped, again (bounded) for a draft that changed while it
//!   wrote, and then closes the store to further changes ([`PresetDrafts::hold_quit`] — it never waits; it runs on the main
//!   thread). A dirty draft still not on disk holds the quit until the person answers for it in the main window. A save in flight
//!   holds it unasked until the saves settle (the quit then runs again) or [`QUIT_SAVE_WAIT`](quit::QUIT_SAVE_WAIT) passes (it then asks, the draft
//!   marked `saving`) — the wait runs off the main thread ([`PresetDrafts::wait_out_saves`]). Each hold has an id: an asked hold
//!   goes on by itself (writing again first) only once every held draft is clean or gone and none is saving; [Cancel] ends only
//!   the hold it names, and a newer hold ends the wait of an older one.
//! - The invokes answer [`DraftRefusal`], not the bus's `CommandError` — they are screen only, never bus commands.
//! - **Known limits:** a draft file that stays unreadable keeps its daemon's restore incomplete for the session (its drafts are
//!   not written: ⚠, and quit asks); a draft near the size caps that a structural rewrite grows past them can be written but is
//!   not restored at the next start; of two files of one key (an old name and the current one) the first read wins; a draft
//!   file that could not be read when a restored draft was moved over its preset may be written over by that draft once it reads;
//!   a tray Quit during the person's own saves can wait unasked longer than [`QUIT_SAVE_WAIT`](quit::QUIT_SAVE_WAIT) (Save All keeps settling and
//!   renewing the hold) or ask later than at once about a draft that is both saving and failed to back up — nothing is lost and
//!   the person sees the saves (user standard 2026-12-20); a [Don't save] answered while that draft's save is still out can be
//!   undone by the save's answer and asked again.
//! - Undo is not here — each editor keeps its own (ui-rules R6). The LLM cannot reach a person's draft (G52 — invoke-only).
// ADR-0522 · ADR-0525 · ADR-0338 decisions 2 · 7 · 8 · 10

mod admission;
mod checkpoint;
mod daemon_link;
mod disk;
mod drafts;
mod entry;
mod notices;
mod ports;
mod quit;
mod restore;
mod rewrite;
mod save;
mod structural;
#[cfg(test)]
mod tests;
mod types;
mod views;

use std::sync::{Arc, Mutex};
use std::time::Instant;

pub use checkpoint::{CHECKPOINT_DELAY, CHECKPOINT_MAX_INTERVAL};
pub(crate) use disk::{DirDisk, DraftDisk};
pub use ports::{Clock, DaemonFailure, DraftDaemon, DraftEvents};
pub use quit::QuitStep;
pub use rewrite::MapRow;
pub use types::{
    ApplyMapAnswer, DraftAddress, DraftList, DraftListRow, DraftNotice, DraftRefusal,
    DraftSnapshot, DraftsChanged, DraftsUnwritten, ForgetAnswer, HeldDraft, MapNotice, MovedKey,
    QuitHeld, RefreshAnswer, RevertAnswer, SaveAnswer, SaveOutcome, DRAFT_GONE, INVALID_ARGUMENT,
    NOT_LOADED, QUITTING,
};

use drafts::Drafts;

pub struct PresetDrafts {
    state: Mutex<Drafts>,
    /// Held across every file operation — reads and checkpoints run one at a time, in the order they decided.
    io: Mutex<()>,
    daemon: Arc<dyn DraftDaemon>,
    events: Arc<dyn DraftEvents>,
    disk: Arc<dyn DraftDisk>,
    clock: Clock,
    /// Wakes the checkpoint loop after a change.
    wake: tokio::sync::Notify,
    /// Wakes the quit's wait for saves ([`Self::wait_out_saves`]) when the hold in force ends or changes.
    quit_changed: tokio::sync::Notify,
}

impl PresetDrafts {
    pub(crate) fn new(
        daemon: Arc<dyn DraftDaemon>,
        events: Arc<dyn DraftEvents>,
        disk: Arc<dyn DraftDisk>,
        clock: Clock,
    ) -> Self {
        PresetDrafts {
            state: Mutex::new(Drafts::default()),
            io: Mutex::new(()),
            daemon,
            events,
            disk,
            clock,
            wake: tokio::sync::Notify::new(),
            quit_changed: tokio::sync::Notify::new(),
        }
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }
}
