//! The agent harness registry port — how the stack reaches a harness by id. Injected, never global (tests inject fakes): the
//! daemon fills it from the plugin host (the built-in plugin, then the scanned ones); assemblies that scan no plugin folder plug
//! [`crate::backend::native::NativeHarnesses`]. No async runtime here (gate 7) — [`HarnessLookup::get`] waits on the calling
//! thread, so it is never called from an async task.
//!
//! ★Who holds what★: an activation resolves its handle once ([`resolve`]) and keeps it for the incarnation's life — a running
//!   agent never looks its harness up again. Profile-level questions before an activation (resume, wake, boot restore) go
//!   through the port; an unavailable harness makes that wake fail with the reason, never a silent fresh start (ADR-0082).
// ADR-0367
// ADR-0439
// ADR-0441

use std::sync::Arc;
use std::time::Duration;

use crate::backend::{AgentHarness, CallCtx};
use crate::profile::AgentLaunch;

/// The longest [`HarnessLookup::get`] waits for a `Loading` harness (or less: the caller's deadline). The built-in
/// module's first uncached release load measured ~3.4 s with serial compile and ~0.6–0.9 s with wasmtime's
/// `parallel-compilation` (`engram-dashboard-plugin-host/Cargo.toml`); without that feature, or when the compile pool
/// cannot start (serial fallback), a load longer than this wait fails "still loading".
// ADR-0441
// ADR-0461
pub const LOADING_WAIT: Duration = Duration::from_secs(2);

/// Why a harness id gives no handle.
// ADR-0441
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessUnavailable {
    /// No admitted harness has this id.
    Unknown,
    /// Its module is still loading (after the wait).
    Loading,
    /// A third-party plugin harness — it runs only after the user trusted its plugin, which the host cannot record yet
    ///   (ADR-0453): listed, never launched.
    // ADR-0453
    Untrusted,
    /// Its plugin failed to load — the reason.
    Error(String),
    /// Its plugin was switched off — the reason.
    Disabled(String),
}

impl std::fmt::Display for HarnessUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HarnessUnavailable::Unknown => f.write_str("no agent harness has this id"),
            HarnessUnavailable::Loading => f.write_str("the agent harness is still loading"),
            HarnessUnavailable::Untrusted => f.write_str(
                "this agent harness comes from a third-party plugin that is not trusted yet",
            ),
            HarnessUnavailable::Error(why) | HarnessUnavailable::Disabled(why) => f.write_str(why),
        }
    }
}

/// One harness an activation holds: its id and an owned harness — no registry lock is held while the holder calls it.
// ADR-0441
#[derive(Clone)]
pub struct HarnessHandle {
    id: String,
    harness: Arc<dyn AgentHarness>,
}

impl HarnessHandle {
    pub fn new(id: impl Into<String>, harness: Arc<dyn AgentHarness>) -> Self {
        Self {
            id: id.into(),
            harness,
        }
    }

    /// The harness id (a `Program` launch: [`crate::profile::PROGRAM_WORD`]).
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn harness(&self) -> &dyn AgentHarness {
        self.harness.as_ref()
    }
}

impl std::fmt::Debug for HarnessHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarnessHandle")
            .field("id", &self.id)
            .finish()
    }
}

/// The registry as the stack reads it.
// ADR-0441
pub trait HarnessLookup: Send + Sync {
    /// The harness with this id (folded like every entry). A `Loading` harness is waited for up to the shorter of
    ///   [`LOADING_WAIT`] and the caller's deadline — a state change during the wait ends it with that answer; still loading
    ///   then is `Loading`. ★Blocks the calling thread — never call it on an async task★.
    fn get(&self, id: &str, ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable>;

    /// The no-wait door check: `Ok` = the creation doors accept this id now, whatever its load state ([`HarnessLookup::get`]
    ///   reports the state). `Err` is `Unknown` or `Untrusted` — the doors answer both with the unknown-harness wording
    ///   ([`unknown_id_text`]).
    fn known(&self, id: &str) -> Result<(), HarnessUnavailable>;

    /// Every harness, built-in first, then the scanned plugins in scan order (a plugin that admitted no harness — an
    ///   unreadable manifest, a refused id — is one diagnostic row). Reads states, never waits.
    fn list(&self) -> Vec<HarnessListing>;
}

/// The harness a launch runs: a `Program` launch is resolved by its kind to the native program implementation (no lookup, no
///   wait); a harness launch asks the port.
// ADR-0441
pub fn resolve(
    lookup: &dyn HarnessLookup,
    launch: &AgentLaunch,
    ctx: &CallCtx,
) -> Result<HarnessHandle, HarnessUnavailable> {
    match launch {
        AgentLaunch::Program { .. } => Ok(crate::backend::native::program_handle()),
        AgentLaunch::Harness { harness, .. } => lookup.get(harness, ctx),
    }
}

/// Where a listed harness comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessSource {
    Builtin,
    Plugin,
}

/// One harness as [`HarnessLookup::list`] lists it (`harness.list`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessListing {
    pub id: String,
    pub name: String,
    pub source: HarnessSource,
    /// Whether the create menu offers it now; `selectable_why` says why not.
    pub selectable: bool,
    pub selectable_why: Option<String>,
    /// The modes the host can launch it in now (`terminal` · `chat`) — empty for a diagnostic row.
    pub modes: Vec<String>,
    /// The plugin module that carries it — `None` for a built-in harness.
    pub plugin: Option<String>,
    /// The plugin folder — `None` for a built-in harness.
    pub folder: Option<String>,
    pub state: HarnessListState,
    /// The icon as a `data:` URI — shared, not copied per row; `harness.list` copies it only into an answer that asks
    /// for icons.
    pub icon: Option<Arc<str>>,
}

/// A harness's load state; `Error` and `Disabled` carry the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessListState {
    Loading,
    Ready,
    Error(String),
    Disabled(String),
}

/// The ids the creation doors accept now, in listing order — what the unknown-harness wording lists.
pub fn door_ids(lookup: &dyn HarnessLookup) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for row in lookup.list() {
        if !ids.contains(&row.id) && lookup.known(&row.id).is_ok() {
            ids.push(row.id);
        }
    }
    ids
}

/// Today's unknown-harness wording — the shape serde gave an unknown word of the old closed vocabulary, so a door refusing an
///   unknown id reads as before (e.g. ``unknown variant `gemini`, expected `claude` or `codex` ``).
// ADR-0441
pub fn unknown_id_text(word: &str, known: &[String]) -> String {
    let quoted: Vec<String> = known.iter().map(|id| format!("`{id}`")).collect();
    let expected = match quoted.as_slice() {
        [] => "there are no variants".to_owned(),
        [one] => format!("expected {one}"),
        [a, b] => format!("expected {a} or {b}"),
        many => format!("expected one of {}", many.join(", ")),
    };
    format!("unknown variant `{word}`, {expected}")
}
