//! The ports the store reaches the daemon, the windows and the clock through.

use std::sync::Arc;
use std::time::Instant;

use futures_util::future::BoxFuture;
use serde_json::{Map, Value};

use super::types::{DraftNotice, DraftsChanged, DraftsUnwritten, QuitHeld};

/// Why a daemon request ended without a usable answer.
#[derive(Debug, Clone, PartialEq)]
pub enum DaemonFailure {
    Refused {
        code: String,
        message: String,
        args: Option<Map<String, Value>>,
    },
    /// No answer (not sent, timeout, link loss, an answer that could not be read, the daemon's own "no outcome" codes) — a write may
    ///   have happened.
    NoAnswer(String),
    /// The connection the request was bound to is no longer the live one — nothing was sent.
    LinkChanged,
}

impl DaemonFailure {
    pub(super) fn message(&self) -> String {
        match self {
            DaemonFailure::Refused { code, message, .. } => format!("{code}: {message}"),
            DaemonFailure::NoAnswer(why) => why.clone(),
            DaemonFailure::LinkChanged => "the daemon connection changed".to_owned(),
        }
    }
}

/// The daemon requests of the store — ADR-0012 seam (production = the shell's daemon connection, tests = a fake). `link` = the
/// connection generation a request is bound to: it is refused ([`DaemonFailure::LinkChanged`]) unless that connection is the live one.
pub trait DraftDaemon: Send + Sync {
    /// The connected daemon's `library.status` `daemon_id`, and the generation of the connection it was read on.
    fn daemon_id(&self) -> BoxFuture<'_, Result<(u64, String), DaemonFailure>>;
    /// `preset.get {path}` — its answer.
    fn preset_get<'a>(
        &'a self,
        link: u64,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Map<String, Value>, DaemonFailure>>;
    /// `preset.save` with `args` — the answered `rev`.
    fn preset_save(
        &self,
        link: u64,
        args: Map<String, Value>,
    ) -> BoxFuture<'_, Result<String, DaemonFailure>>;
}

/// Where the store's notices go, and the held quit's release — ADR-0012 seam (production = Tauri events and the app's quit,
/// `commands::preset_drafts::HeldQuit`; tests = a recorder).
pub trait DraftEvents: Send + Sync {
    fn updated(&self, windows: &[String], notice: &DraftNotice);
    fn changed(&self, change: &DraftsChanged);
    fn unwritten(&self, notice: &DraftsUnwritten);
    fn quit_held(&self, held: &QuitHeld);
    /// Hold `hold` ended — its drafts answered (saved, reverted or gone), or, unasked, its saves settled or its wait ran out: the
    /// quit runs again unless [Cancel] names this hold first ([`PresetDrafts::take_resume`](super::PresetDrafts::take_resume)).
    fn quit_unblocked(&self, hold: u64);
}

pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;
