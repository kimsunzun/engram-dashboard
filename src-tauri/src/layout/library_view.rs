//! The library screens' view state — the shell is its authority (the screen only draws what it receives): one state per library
//! number, the detail toggles shared by Library 1–4 (`library_collapse`) and the agent preset slot's two area headers. The
//! shell command group `libraryView.*` and `agentPresets.setCollapse` are the only writers, shared by a person's gestures and
//! the LLM.
//!
//! ## Rules (invariants)
//! - **Under the layout lock** — it lives in [`ViewManager`] (`panels`), so a write that opens a slot and changes its state is one
//!   step. Events go out after the lock is released, as every layout notice (ADR-0006).
//! - **Who hears what:** a number's state goes to the windows showing that number (`library-view:updated`), the shared toggles to
//!   the windows showing any library slot (`library-views:collapse`), the agent preset headers to the windows showing an agent
//!   preset slot and to every launch-block window — its agent editor has the same heads (`agent-presets:collapse`), and the selection summary to every window (`library-views:selection`) whenever it
//!   differs from the one told last — after a view-state write, a shell show, and every model change (the layout notice adapter
//!   calls [`publish_selection`], since opening, closing or moving a library slot changes the rows). Focus does not change it.
//! - **One shell-wide selection sequence** orders the summary (ADR-0524 d4): a write that changes a number's selection paths
//!   stamps that number with the next value; one that changes only the kinds keeps the stamp. Memory only — after a start or a
//!   restore accept no number is stamped.
//! - **Every notice carries a revision** taken under the lock (`Panels::notice_rev`, one counter for all four events, raised by
//!   each change and never reset — a restore accept keeps counting). A reader compares revisions per event, and for
//!   `library-view:updated` per library number (the agent preset headers are one shared set, so that event is one stream): it
//!   drops a notice whose revision is not above the last it applied for that stream (a late one carries older state). The
//!   revision of a [`ViewStates`](crate::commands::ViewStates) read is the lower bound for every stream — a notice at or below it
//!   is already in that read.
//! - **Saved in `state.json`** beside the windows, back/forward history excepted (PRD R10 · R14 — empty after a restart). Every
//!   saved change raises `panels_rev`, the writer's change number for this part.
//! - **Size:** the saved part stays under [`MAX_SAVED_BYTES`] — a write past it is refused (`CONFLICT` with `bytes` ·
//!   `limit_bytes`) and a read file's part is admitted number by number until it would pass it, so a save never meets the state
//!   file's cap. A read file goes through the same checks as a write ([`check_state`] · [`check_collapse`]).
//! - **A state outlives its slot** — closing Library 2 keeps its state, and reopening the number shows it again (PRD R10).
//! - **Paths are the daemon's virtual paths** (`<mount>/…`); the shell checks their shape and size only and never reads a file.
// ADR-0428

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use super::find_focus::{FocusKind, Identity, Wanted};
use super::manager::{ViewManager, WindowLabel};
use super::types::LIBRARY_NUMBERS;
use super::LayoutState;

/// One library number's view state — what reopening the number shows again (PRD R10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct LibraryViewState {
    /// The folder the list shows (a virtual path); `None` = the virtual root (the mounts).
    pub folder: Option<String>,
    /// The selected items (virtual paths).
    pub selection: Vec<String>,
    /// The kinds of the selection as the screen reported them (one per kind present — [`ITEM_KINDS`]); the shell does not read files.
    pub selection_kinds: Vec<String>,
    /// The folders open (▾) in the tree.
    pub expanded: Vec<String>,
    /// "Show built-in" — on by default (OD2).
    pub show_builtin: bool,
    /// Pane widths and area heights, in the screen's own order and units (the screen decides what each entry is).
    pub widths: Vec<f64>,
    /// The column the list is sorted by ([`SORT_COLUMNS`]); `None` = the default order (folders first, then name).
    pub sort_column: Option<String>,
    pub sort_descending: bool,
    /// The kinds checked in "Filter" ([`FILTER_KINDS`]); empty = everything shows.
    pub filter: Vec<String>,
    /// The preset the editor keeps while the selection changes (a virtual path); `None` = unlocked — the editor shows the
    /// selection. Written only by `libraryView.setLock` ([`ViewManager::library_set_lock`]).
    // ADR-0524
    pub locked: Option<String>,
}

impl Default for LibraryViewState {
    fn default() -> Self {
        LibraryViewState {
            folder: None,
            selection: Vec::new(),
            selection_kinds: Vec::new(),
            expanded: Vec::new(),
            show_builtin: true,
            widths: Vec::new(),
            sort_column: None,
            sort_descending: false,
            filter: Vec::new(),
            locked: None,
        }
    }
}

/// `library-view:updated` — one number's state, sent to the windows that show that number.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LibraryViewNotice {
    /// The notice revision (module rules).
    #[ts(type = "number")]
    pub revision: u64,
    pub number: u8,
    pub state: LibraryViewState,
    pub can_back: bool,
    pub can_forward: bool,
}

/// One open library slot in `library-views:selection`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LibrarySelectionRow {
    pub number: u8,
    /// That number's selected paths (empty = nothing selected).
    pub paths: Vec<String>,
    /// The kinds of that selection as the screen reported them (empty = none known — also after a reveal, until it reports).
    pub kinds: Vec<String>,
    /// The selection sequence value of that number's last selection change (module rules); `null` = not changed since the start.
    /// With `number` it names one selection, so an editor's ⇐ asks its check again for a new source with the same paths.
    // ADR-0524 d4
    #[ts(type = "number | null")]
    pub stamp: Option<u64>,
}

/// `library-views:selection` — the open library slots, the one whose selection changed most recently first (module rules — the
/// selection sequence), then those not changed since the start in window order. Every editor's ⇐ takes the first row with a
/// selection, its own number included (ADR-0524 d4).
#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[ts(export)]
pub struct LibrarySelection {
    /// The notice revision (module rules).
    #[ts(type = "number")]
    pub revision: u64,
    pub libraries: Vec<LibrarySelectionRow>,
}

/// The agent preset slot's two area headers (true = collapsed), one set shared by every such slot (PRD SD36).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AgentPresetsCollapse {
    pub working_folder: bool,
    pub presets: bool,
}

/// `library-views:collapse` — the detail toggles shared by Library 1–4 (toggle id → open), sent to the windows showing a library slot.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LibraryCollapseNotice {
    /// The notice revision (module rules).
    #[ts(type = "number")]
    pub revision: u64,
    pub collapse: BTreeMap<String, bool>,
}

/// `agent-presets:collapse` — the agent preset headers, sent to the windows showing an agent preset slot and to every launch-block
/// window (its agent's editor holds the same heads — `commands::library_view`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentPresetsNotice {
    /// The notice revision (module rules).
    #[ts(type = "number")]
    pub revision: u64,
    pub state: AgentPresetsCollapse,
}

/// The kinds an item may have — the selection's kinds are these.
pub const ITEM_KINDS: [&str; 7] = [
    "folder",
    "instruction",
    "skill",
    "hook",
    "settings",
    "preset",
    "file",
];
/// The kinds "Filter" can check (PRD R13).
pub const FILTER_KINDS: [&str; 5] = ["instruction", "skill", "hook", "settings", "preset"];
/// The list columns a sort may use (the references column does not sort — PRD R12).
pub const SORT_COLUMNS: [&str; 3] = ["kind", "name", "location"];
/// The shell table commands the library screens send through their one invoke (`commands::library_view::library_screen_command`):
/// the view-state writes (`agentPresets.setCollapse` — the agent preset slot's area fold — included), `libraryView.open` (the
/// empty-slot menu's "Library n"), `libraryView.reveal` (a link to an item's place), `slot.focusLast` (a link to an agent's preset
/// slot, the reference graph's link to the exact viewer it opened, by `slot_id` — ADR-0503 d8 — and the "N unsaved" list's row,
/// preferring an unlocked library slot — ADR-0524), `libraryView.setLock` (the editor's lock and its guarded unlock — ADR-0524) and
/// `agentPresets.open` (the agent tree's "Presets…"). The invoke runs the table's own handler, so a click and a relayed
/// LLM call land on the same function (ADR-0081 decision 3 · ADR-0499); a name outside this list is refused there.
/// ★`#[agent_ref]` fields must already be UUIDs here★ — the daemon's pre-relay steps (`resolve_agent_args`, ADR-0308) do not run on
/// this path, so the invoke refuses `libraryView.open`'s and `agentPresets.open`'s `slot_of` (and every field the screen never
/// sends) and checks an `agent` field (`slot.focusLast` · `agentPresets.open`) is a UUID at its boundary.
pub const SCREEN_COMMANDS: [&str; 12] = [
    "libraryView.navigate",
    "libraryView.back",
    "libraryView.forward",
    "libraryView.select",
    "libraryView.setLock",
    "libraryView.setLayout",
    "libraryView.setCollapse",
    "libraryView.open",
    "libraryView.reveal",
    "slot.focusLast",
    "agentPresets.open",
    "agentPresets.setCollapse",
];

/// Caps on what a write may carry — past them the write is refused, never cut. One list at its caps about fills
/// [`MAX_SAVED_BYTES`], which is what bounds the whole.
const MAX_PATH_CHARS: usize = 1024;
const MAX_PATHS: usize = 512;
/// The saved part's cap in compact JSON bytes — an eighth of the state file's cap (`state::codec::STATE_READ_CAP`, 4 MiB), so the
/// windows and the file's line breaks always fit beside it (module rules).
pub const MAX_SAVED_BYTES: usize = 512 * 1024;
const MAX_WIDTHS: usize = 16;
const MAX_WIDTH: f64 = 100_000.0;
const MAX_COLLAPSE_IDS: usize = 64;
const MAX_COLLAPSE_ID_CHARS: usize = 64;
/// Back/forward keep this many places per number (memory only).
const MAX_HISTORY: usize = 100;

/// Back/forward of one number — memory only (PRD R14).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    back: Vec<Option<String>>,
    forward: Vec<Option<String>>,
}

impl History {
    /// PRD R14: only a change of place is recorded — moving to the place already shown records nothing. A new move
    /// drops the forward list. Answers whether it recorded.
    pub fn record(&mut self, from: &Option<String>, to: &Option<String>) -> bool {
        if from == to {
            return false;
        }
        self.back.push(from.clone());
        if self.back.len() > MAX_HISTORY {
            self.back.remove(0);
        }
        self.forward.clear();
        true
    }

    /// The place before `current`, which goes onto the forward list; `None` = nothing to go back to.
    pub fn back(&mut self, current: &Option<String>) -> Option<Option<String>> {
        let place = self.back.pop()?;
        self.forward.push(current.clone());
        Some(place)
    }

    pub fn forward(&mut self, current: &Option<String>) -> Option<Option<String>> {
        let place = self.forward.pop()?;
        self.back.push(current.clone());
        Some(place)
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

/// The memory side (module header). `views[n - 1]` = library n.
#[derive(Debug, Clone, Default)]
pub struct Panels {
    views: [LibraryViewState; 4],
    history: [History; 4],
    /// Detail toggle id → open (PRD R10 · R15 — one set for 1–4).
    collapse: BTreeMap<String, bool>,
    agent_presets: AgentPresetsCollapse,
    /// The rows of the last `library-views:selection` told to the windows — a new one goes out only when they differ. Not saved.
    told_selection: Option<Vec<LibrarySelectionRow>>,
    /// The selection sequence (module rules) and each number's stamp — `stamps[n - 1]` = library n; `None` = not changed since
    /// the start. Not saved.
    // ADR-0524 d4
    selection_seq: u64,
    stamps: [Option<u64>; 4],
    /// The notice revision (module rules). Not saved.
    notice_rev: u64,
}

/// The saved side — `state.json`'s `library_views` · `library_collapse` · `agent_presets_collapse` (flattened into `state::schema::StateFile`;
/// optional fields that still read when missing — the reader is `state::codec`). An empty part is not written.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct SavedPanels {
    /// Only the numbers whose state differs from the default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub library_views: BTreeMap<u8, LibraryViewState>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub library_collapse: BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "is_default_collapse")]
    pub agent_presets_collapse: AgentPresetsCollapse,
}

fn is_default_collapse(state: &AgentPresetsCollapse) -> bool {
    *state == AgentPresetsCollapse::default()
}

impl Panels {
    pub fn saved(&self) -> SavedPanels {
        SavedPanels {
            library_views: LIBRARY_NUMBERS
                .zip(self.views.iter())
                .filter(|(_, state)| **state != LibraryViewState::default())
                .map(|(number, state)| (number, state.clone()))
                .collect(),
            library_collapse: self.collapse.clone(),
            agent_presets_collapse: self.agent_presets,
        }
    }

    /// From a read file — numbers outside 1–4 are dropped (the reader reports them); history starts empty.
    pub fn from_saved(saved: SavedPanels) -> Self {
        let mut panels = Panels {
            collapse: saved.library_collapse,
            agent_presets: saved.agent_presets_collapse,
            ..Panels::default()
        };
        for (number, state) in saved.library_views {
            if let Some(slot) = index(number).and_then(|i| panels.views.get_mut(i)) {
                *slot = state;
            }
        }
        panels
    }
}

fn index(number: u8) -> Option<usize> {
    LIBRARY_NUMBERS
        .contains(&number)
        .then(|| usize::from(number - LIBRARY_NUMBERS.start()))
}

/// One write's changes — what the caller tells after releasing the lock.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewNews {
    /// The changed number's state and the windows showing it.
    pub view: Option<(Vec<WindowLabel>, LibraryViewNotice)>,
    /// A new selection summary for every window.
    pub selection: Option<LibrarySelection>,
    /// The new shared toggles and the windows showing a library slot.
    pub collapse: Option<(Vec<WindowLabel>, LibraryCollapseNotice)>,
    /// The new agent preset header state and the windows showing an agent preset slot.
    pub agent_presets: Option<(Vec<WindowLabel>, AgentPresetsNotice)>,
}

impl ViewNews {
    pub fn is_empty(&self) -> bool {
        self.view.is_none()
            && self.selection.is_none()
            && self.collapse.is_none()
            && self.agent_presets.is_none()
    }
}

/// The notice port of this module — the Tauri adapter emits `library-view:updated` · `library-views:selection` ·
/// `library-views:collapse` · `agent-presets:collapse`. Called after the layout lock is released.
pub trait ViewStateEvents: Send + Sync {
    fn library_view_updated(&self, windows: &[WindowLabel], notice: &LibraryViewNotice);
    fn library_selection(&self, selection: &LibrarySelection);
    fn library_collapse(&self, windows: &[WindowLabel], notice: &LibraryCollapseNotice);
    fn agent_presets_collapse(&self, windows: &[WindowLabel], notice: &AgentPresetsNotice);
}

/// Tells `news` — call after releasing the layout lock.
pub fn tell(events: &dyn ViewStateEvents, news: &ViewNews) {
    if let Some((windows, notice)) = &news.view {
        events.library_view_updated(windows, notice);
    }
    if let Some(selection) = &news.selection {
        events.library_selection(selection);
    }
    if let Some((windows, notice)) = &news.collapse {
        events.library_collapse(windows, notice);
    }
    if let Some((windows, notice)) = &news.agent_presets {
        events.agent_presets_collapse(windows, notice);
    }
}

/// Tells every window the selection summary when it differs from the one told last. The layout notice adapter calls it after
/// each model change's notices (module rules). Call with the layout lock released.
pub fn publish_selection(state: &LayoutState, events: &dyn ViewStateEvents) {
    let news = match state.0.lock() {
        Ok(mut mgr) => mgr.selection_news(),
        Err(e) => {
            tracing::warn!("library-views:selection not published — layout lock poisoned: {e}");
            return;
        }
    };
    if let Some(selection) = news {
        events.library_selection(&selection);
    }
}

/// A refused view-state write — nothing changed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ViewRefused {
    /// A malformed value (`INVALID_ARGUMENT` on the bus).
    #[error("{0}")]
    Invalid(String),
    /// A well-formed change the held state has no room for (`CONFLICT` on the bus) — `args` names the limit.
    #[error("{text}")]
    Full {
        text: String,
        args: serde_json::Map<String, serde_json::Value>,
    },
    /// A write the held state gives nothing to act on (`INVALID_ARGUMENT` on the bus, `args.code` = `code`).
    #[error("{text}")]
    Coded { text: String, code: &'static str },
    /// A well-formed write the held state stands against (`CONFLICT` on the bus) — `args` = its `code` and what holds it.
    #[error("{text}")]
    Held {
        text: String,
        args: serde_json::Map<String, serde_json::Value>,
    },
}

/// The code of `libraryView.setLock` locking an editor that shows no single preset.
// ADR-0524
pub const NOTHING_TO_LOCK: &str = "nothing-to-lock";

/// The code of a `libraryView.reveal` `preset` into a numbered editor locked on another preset while another open editor is not
/// locked — the path would be selected but the editor would not show it.
// ADR-0524
pub const LIBRARY_LOCKED: &str = "library-locked";

fn refuse(text: impl Into<String>) -> ViewRefused {
    ViewRefused::Invalid(text.into())
}

fn full<const N: usize>(text: String, args: [(&str, serde_json::Value); N]) -> ViewRefused {
    ViewRefused::Full {
        text,
        args: args
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    }
}

/// A virtual path: backslashes read as `/`, no leading · trailing `/`, no empty · `.` · `..` part, no control character.
pub fn virtual_path(field: &str, raw: &str) -> Result<String, ViewRefused> {
    let path = raw.trim().replace('\\', "/");
    let path = path.trim_matches('/');
    if path.is_empty() {
        return Err(refuse(format!(
            "{field} is empty — give a path that starts with its folder (mount) name"
        )));
    }
    if path.chars().count() > MAX_PATH_CHARS {
        return Err(refuse(format!(
            "{field} is longer than {MAX_PATH_CHARS} characters"
        )));
    }
    if path.chars().any(char::is_control) {
        return Err(refuse(format!("{field} holds a control character")));
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(refuse(format!(
            "{field} {path:?} has an empty, \".\" or \"..\" part — give the path as the library shows it"
        )));
    }
    Ok(path.to_string())
}

fn paths(field: &str, raw: &[String]) -> Result<Vec<String>, ViewRefused> {
    if raw.len() > MAX_PATHS {
        return Err(refuse(format!("{field} holds more than {MAX_PATHS} paths")));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for one in raw {
        let path = virtual_path(field, one)?;
        if seen.insert(path.clone()) {
            out.push(path);
        }
    }
    Ok(out)
}

fn words(field: &str, raw: &[String], known: &[&str]) -> Result<Vec<String>, ViewRefused> {
    let mut out: Vec<String> = Vec::new();
    for word in raw {
        let word = word.trim().to_ascii_lowercase();
        if !known.contains(&word.as_str()) {
            return Err(refuse(format!(
                "{field}: unknown word {word:?} — the words are: {}",
                known.join(", ")
            )));
        }
        if !out.contains(&word) {
            out.push(word);
        }
    }
    Ok(out)
}

fn checked_widths(widths: Vec<f64>) -> Result<Vec<f64>, ViewRefused> {
    if widths.len() > MAX_WIDTHS {
        return Err(refuse(format!(
            "widths holds more than {MAX_WIDTHS} values"
        )));
    }
    if widths
        .iter()
        .any(|w| !w.is_finite() || *w < 0.0 || *w > MAX_WIDTH)
    {
        return Err(refuse(format!(
            "widths must be finite numbers from 0 to {MAX_WIDTH}"
        )));
    }
    Ok(widths)
}

fn sort_word(column: String) -> Result<String, ViewRefused> {
    words("sort_column", &[column], &SORT_COLUMNS).map(|mut w| w.remove(0))
}

fn collapse_id(raw: &str) -> Result<String, ViewRefused> {
    let id = raw.trim();
    if id.is_empty()
        || id.chars().count() > MAX_COLLAPSE_ID_CHARS
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
    {
        return Err(refuse(format!(
            "toggle id {id:?} is not an id — lowercase letters, digits, \".\", \"_\" and \"-\", at most {MAX_COLLAPSE_ID_CHARS}"
        )));
    }
    Ok(id.to_string())
}

/// One number's state as a write would leave it — the checks every write runs, for a state read from a file (module rules).
pub fn check_state(state: LibraryViewState) -> Result<LibraryViewState, ViewRefused> {
    let LibraryViewState {
        folder,
        selection,
        selection_kinds,
        expanded,
        show_builtin,
        widths,
        sort_column,
        sort_descending,
        filter,
        locked,
    } = state;
    Ok(LibraryViewState {
        folder: folder.map(|f| virtual_path("folder", &f)).transpose()?,
        selection: paths("selection", &selection)?,
        selection_kinds: words("selection_kinds", &selection_kinds, &ITEM_KINDS)?,
        expanded: paths("expanded", &expanded)?,
        show_builtin,
        widths: checked_widths(widths)?,
        sort_column: sort_column.map(sort_word).transpose()?,
        sort_descending,
        filter: words("filter", &filter, &FILTER_KINDS)?,
        locked: locked
            .map(|path| virtual_path("locked", &path))
            .transpose()?,
    })
}

/// The shared toggles as `libraryView.setCollapse` would leave them — ids checked, at most [`MAX_COLLAPSE_IDS`].
pub fn check_collapse(
    collapse: BTreeMap<String, bool>,
) -> Result<BTreeMap<String, bool>, ViewRefused> {
    if collapse.len() > MAX_COLLAPSE_IDS {
        return Err(refuse(format!(
            "more than {MAX_COLLAPSE_IDS} toggle ids are held"
        )));
    }
    collapse
        .into_iter()
        .map(|(id, open)| collapse_id(&id).map(|id| (id, open)))
        .collect()
}

/// `Ok` when `saved` fits [`MAX_SAVED_BYTES`].
fn within_budget(saved: &SavedPanels) -> Result<(), ViewRefused> {
    let bytes = serde_json::to_vec(saved)
        .expect("string keys and finite numbers, so JSON serialization cannot fail")
        .len();
    if bytes <= MAX_SAVED_BYTES {
        return Ok(());
    }
    Err(full(
        format!(
            "the saved library view state would take {bytes} bytes, past its cap of {MAX_SAVED_BYTES} — clear selections or open tree folders of a library number first"
        ),
        [
            ("bytes", bytes.into()),
            ("limit_bytes", MAX_SAVED_BYTES.into()),
        ],
    ))
}

/// Read-file side: adds library `number`'s state to `saved` when it passes [`check_state`] and the whole still fits
/// [`MAX_SAVED_BYTES`]; otherwise `saved` is unchanged and the refusal says why.
pub fn admit_view(
    saved: &mut SavedPanels,
    number: u8,
    state: LibraryViewState,
) -> Result<(), ViewRefused> {
    let state = check_state(state)?;
    saved.library_views.insert(number, state);
    within_budget(saved).inspect_err(|_| {
        saved.library_views.remove(&number);
    })
}

/// What `libraryView.setLayout` may change — `None` keeps the current value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutChange {
    pub widths: Option<Vec<f64>>,
    pub sort_column: Option<Option<String>>,
    pub sort_descending: Option<bool>,
    pub filter: Option<Vec<String>>,
    pub expanded: Option<Vec<String>>,
    pub show_builtin: Option<bool>,
}

/// A library number from outside input.
pub fn number(raw: u32) -> Result<u8, ViewRefused> {
    super::types::check_library_number(raw).map_err(ViewRefused::Invalid)
}

/// The folders a path sits in, outermost first (`m/a/x.md` → `m`, `m/a`).
fn ancestors(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).map(|n| parts[..n].join("/")).collect()
}

impl ViewManager {
    /// Library `number`'s state (1–4; the caller has checked the number).
    pub fn library_view(&self, number: u8) -> LibraryViewState {
        index(number)
            .map(|i| self.panels.views[i].clone())
            .unwrap_or_default()
    }

    pub fn library_history(&self, number: u8) -> History {
        index(number)
            .map(|i| self.panels.history[i].clone())
            .unwrap_or_default()
    }

    pub fn library_collapse(&self) -> &BTreeMap<String, bool> {
        &self.panels.collapse
    }

    pub fn agent_presets_collapse(&self) -> AgentPresetsCollapse {
        self.panels.agent_presets
    }

    pub fn saved_panels(&self) -> SavedPanels {
        self.panels.saved()
    }

    /// Replaces the view state with a read file's (boot restore) — raises `panels_rev`.
    pub(crate) fn restore_panels(&mut self, saved: SavedPanels) {
        self.replace_panels(Panels::from_saved(saved));
    }

    /// Takes `panels` as the view state (boot restore · a restore accept) — raises `panels_rev`, and the notice revision keeps
    /// counting from the one held (module rules).
    pub(crate) fn replace_panels(&mut self, panels: Panels) {
        let notice_rev = self.panels.notice_rev + 1;
        self.panels = Panels {
            notice_rev,
            selection_seq: self.panels.selection_seq,
            ..panels
        };
        self.panels_rev += 1;
    }

    /// The notice revision held now — what a read of the whole view state carries (module rules).
    pub fn notice_revision(&self) -> u64 {
        self.panels.notice_rev
    }

    pub fn panels_rev(&self) -> u64 {
        self.panels_rev
    }

    /// The windows showing an open slot of library `number`.
    fn library_windows(&self, number: u8) -> Vec<WindowLabel> {
        let wanted = Wanted {
            library: Some(number),
            ..Wanted::kind(FocusKind::Library)
        };
        windows_of(self.candidates(&wanted, None))
    }

    // ADR-0524 d4: by the selection sequence, not by focus — find-and-focus keeps its focus order for its other callers.
    fn selection_rows(&self) -> Vec<LibrarySelectionRow> {
        let mut rows: Vec<(Option<u64>, LibrarySelectionRow)> = self
            .candidates(&Wanted::kind(FocusKind::Library), None)
            .into_iter()
            .filter_map(|c| match c.identity {
                Identity::Library(number) => {
                    let state = self.library_view(number);
                    let stamp = index(number).and_then(|i| self.panels.stamps[i]);
                    Some((
                        stamp,
                        LibrarySelectionRow {
                            number,
                            paths: state.selection,
                            kinds: state.selection_kinds,
                            stamp,
                        },
                    ))
                }
                _ => None,
            })
            .collect();
        // Stable: the numbers never stamped keep window order after the stamped ones.
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Whether library `number`'s editor is locked.
    pub fn library_locked(&self, number: u8) -> bool {
        index(number).is_some_and(|i| self.panels.views[i].locked.is_some())
    }

    /// The current selection summary (see [`LibrarySelection`]) at the notice revision held now.
    pub fn library_selection(&self) -> LibrarySelection {
        LibrarySelection {
            revision: self.panels.notice_rev,
            libraries: self.selection_rows(),
        }
    }

    /// The selection summary when it differs from the one last told — and marks it told, at a new notice revision.
    pub fn selection_news(&mut self) -> Option<LibrarySelection> {
        let rows = self.selection_rows();
        if self.panels.told_selection.as_ref() == Some(&rows) {
            return None;
        }
        self.panels.told_selection = Some(rows.clone());
        self.panels.notice_rev += 1;
        Some(LibrarySelection {
            revision: self.panels.notice_rev,
            libraries: rows,
        })
    }

    /// Library `number`'s notice (at the notice revision held now) and the windows showing that number.
    pub fn library_view_notice(&self, number: u8) -> (Vec<WindowLabel>, LibraryViewNotice) {
        let history = self.library_history(number);
        (
            self.library_windows(number),
            LibraryViewNotice {
                revision: self.panels.notice_rev,
                number,
                state: self.library_view(number),
                can_back: history.can_back(),
                can_forward: history.can_forward(),
            },
        )
    }

    /// Applies `change` to library `number`'s state and history; answers the news to tell (empty when nothing changed).
    fn change_view(
        &mut self,
        number: u8,
        change: impl FnOnce(&mut LibraryViewState, &mut History) -> Result<(), ViewRefused>,
    ) -> Result<ViewNews, ViewRefused> {
        let i = index(number)
            .ok_or_else(|| refuse(format!("library number {number} does not exist")))?;
        let mut state = self.panels.views[i].clone();
        let mut history = self.panels.history[i].clone();
        change(&mut state, &mut history)?;
        let saved_changed = state != self.panels.views[i];
        let history_changed = history != self.panels.history[i];
        if !saved_changed && !history_changed {
            return Ok(ViewNews::default());
        }
        if saved_changed {
            let mut saved = self.panels.saved();
            if state == LibraryViewState::default() {
                saved.library_views.remove(&number);
            } else {
                saved.library_views.insert(number, state.clone());
            }
            within_budget(&saved)?;
            self.panels_rev += 1;
        }
        // ADR-0524 d4: a change of the selection paths stamps the number (module rules).
        if state.selection != self.panels.views[i].selection {
            self.panels.selection_seq += 1;
            self.panels.stamps[i] = Some(self.panels.selection_seq);
        }
        self.panels.views[i] = state;
        self.panels.history[i] = history;
        self.panels.notice_rev += 1;
        Ok(ViewNews {
            view: Some(self.library_view_notice(number)),
            selection: self.selection_news(),
            ..ViewNews::default()
        })
    }

    /// `libraryView.navigate` — shows `folder` (`None` = the virtual root); a change of place is recorded (PRD R14).
    pub fn library_navigate(
        &mut self,
        number: u8,
        folder: Option<&str>,
    ) -> Result<ViewNews, ViewRefused> {
        let folder = folder.map(|f| virtual_path("folder", f)).transpose()?;
        self.change_view(number, |state, history| {
            history.record(&state.folder, &folder);
            state.folder = folder;
            Ok(())
        })
    }

    /// `libraryView.back` · `forward` — `Ok(None)` when there is nothing to go to (nothing changes).
    pub fn library_step(
        &mut self,
        number: u8,
        forward: bool,
    ) -> Result<Option<ViewNews>, ViewRefused> {
        let mut moved = false;
        let news = self.change_view(number, |state, history| {
            let to = if forward {
                history.forward(&state.folder)
            } else {
                history.back(&state.folder)
            };
            if let Some(to) = to {
                state.folder = to;
                moved = true;
            }
            Ok(())
        })?;
        Ok(moved.then_some(news))
    }

    /// `libraryView.select` — the selection and its kinds as the screen knows them.
    pub fn library_select(
        &mut self,
        number: u8,
        selection: &[String],
        kinds: &[String],
    ) -> Result<ViewNews, ViewRefused> {
        let selection = paths("paths", selection)?;
        let kinds = words("kinds", kinds, &ITEM_KINDS)?;
        self.change_view(number, |state, _| {
            state.selection = selection;
            state.selection_kinds = kinds;
            Ok(())
        })
    }

    /// `libraryView.setLayout` — widths, sort, filter, tree expansion and "Show built-in".
    pub fn library_set_layout(
        &mut self,
        number: u8,
        change: LayoutChange,
    ) -> Result<ViewNews, ViewRefused> {
        let widths = change.widths.map(checked_widths).transpose()?;
        let sort_column = change
            .sort_column
            .map(|column| column.map(sort_word).transpose())
            .transpose()?;
        let filter = change
            .filter
            .map(|filter| words("filter", &filter, &FILTER_KINDS))
            .transpose()?;
        let expanded = change
            .expanded
            .map(|expanded| paths("expanded", &expanded))
            .transpose()?;
        self.change_view(number, |state, _| {
            if let Some(widths) = widths {
                state.widths = widths;
            }
            if let Some(column) = sort_column {
                state.sort_column = column;
            }
            if let Some(descending) = change.sort_descending {
                state.sort_descending = descending;
            }
            if let Some(filter) = filter {
                state.filter = filter;
            }
            if let Some(expanded) = expanded {
                state.expanded = expanded;
            }
            if let Some(show) = change.show_builtin {
                state.show_builtin = show;
            }
            Ok(())
        })
    }

    /// `libraryView.reveal`'s state part: opens the folders above `path`, shows its folder (a recorded change of place) and
    /// selects it. The kinds are unknown to the shell, so the selection's kinds are emptied until the screen reports them — unless
    /// `preset`: the caller names `path` a preset, so the kinds become `preset` and its editor shows it, unlocked when no other
    /// open library area's editor is unlocked (every one locked — ADR-0524). Refused (`Full`) when the open folders would pass
    /// [`MAX_PATHS`], and (`Held`, [`LIBRARY_LOCKED`]) for `preset` when its editor is locked on another preset and is not
    /// unlocked — it would not show `path`; a refusal changes nothing, the lock included.
    pub fn library_reveal_state(
        &mut self,
        number: u8,
        path: &str,
        preset: bool,
    ) -> Result<ViewNews, ViewRefused> {
        let path = virtual_path("path", path)?;
        let above = ancestors(&path);
        let folder = above.last().cloned();
        // ADR-0524: one step with the reveal, so a refused reveal keeps the lock and a lock set after the choice is seen here.
        let mut others = LIBRARY_NUMBERS.filter(|other| *other != number);
        let unlock = preset
            && !others.any(|other| {
                self.library_holder(other, None).is_some() && !self.library_locked(other)
            });
        // Known limit: the lock and the path compare as spelled, so after a case-only rename of the locked preset a numbered
        // reveal in the catalog's new spelling is refused (library-locked) — rare, and the caller sees the refusal.
        self.change_view(number, |state, history| {
            if let Some(held) = state.locked.as_ref().filter(|held| preset && !unlock && **held != path) {
                return Err(ViewRefused::Held {
                    text: format!(
                        "Library {number}'s editor is locked on {held:?} while another open editor is not — unlock it first (libraryView.setLock) or reveal without number"
                    ),
                    args: [
                        ("code".to_string(), LIBRARY_LOCKED.into()),
                        ("number".to_string(), number.into()),
                        ("locked".to_string(), held.clone().into()),
                    ]
                    .into_iter()
                    .collect(),
                });
            }
            for folder in &above {
                if !state.expanded.contains(folder) {
                    state.expanded.push(folder.clone());
                }
            }
            if state.expanded.len() > MAX_PATHS {
                return Err(full(
                    format!(
                        "revealing {path:?} would hold more than {MAX_PATHS} open tree folders in Library {number} — close some first (libraryView.setLayout expanded)"
                    ),
                    [("field", "expanded".into()), ("limit", MAX_PATHS.into())],
                ));
            }
            history.record(&state.folder, &folder);
            state.folder = folder;
            state.selection = vec![path];
            state.selection_kinds = if preset {
                vec!["preset".to_string()]
            } else {
                Vec::new()
            };
            if unlock {
                state.locked = None;
            }
            Ok(())
        })
    }

    /// `libraryView.setLock`. Locking takes the preset library `number`'s editor shows — the locked one, else the selection
    /// when it is one preset (one path, kinds `preset` — the screen's rule, `LibrarySlot.tsx` `RightPane`); with none it is refused
    /// [`NOTHING_TO_LOCK`]. Unlocking clears the lock — with `path`, only while the lock still names `path`, so an answer about an
    /// older lock never clears a newer one on another preset. `path` goes with an unlock only.
    // ADR-0524 d3
    pub fn library_set_lock(
        &mut self,
        number: u8,
        locked: bool,
        path: Option<&str>,
    ) -> Result<ViewNews, ViewRefused> {
        let path = path.map(|p| virtual_path("path", p)).transpose()?;
        if locked && path.is_some() {
            return Err(refuse("path only goes with locked=false (an unlock that holds only while the lock names it)"));
        }
        self.change_view(number, |state, _| {
            if !locked {
                if path.is_none() || state.locked == path {
                    state.locked = None;
                }
                return Ok(());
            }
            if state.locked.is_some() {
                return Ok(());
            }
            let shown = match (state.selection.as_slice(), state.selection_kinds.as_slice()) {
                ([one], [kind]) if kind == "preset" => one.clone(),
                _ => {
                    return Err(ViewRefused::Coded {
                        text: format!(
                            "Library {number}'s editor shows no preset to lock — select one preset first (libraryView.select with kinds [\"preset\"])"
                        ),
                        code: NOTHING_TO_LOCK,
                    })
                }
            };
            state.locked = Some(shown);
            Ok(())
        })
    }

    /// `libraryView.setCollapse` — one shared detail toggle (`open` = expanded); answers the news when it changed.
    pub fn library_set_collapse(&mut self, id: &str, open: bool) -> Result<ViewNews, ViewRefused> {
        let id = collapse_id(id)?;
        if self.panels.collapse.get(&id) == Some(&open) {
            return Ok(ViewNews::default());
        }
        if !self.panels.collapse.contains_key(&id) && self.panels.collapse.len() >= MAX_COLLAPSE_IDS
        {
            return Err(full(
                format!("more than {MAX_COLLAPSE_IDS} toggle ids are held"),
                [("field", "id".into()), ("limit", MAX_COLLAPSE_IDS.into())],
            ));
        }
        let mut saved = self.panels.saved();
        saved.library_collapse.insert(id.clone(), open);
        within_budget(&saved)?;
        self.panels.collapse.insert(id, open);
        self.panels_rev += 1;
        self.panels.notice_rev += 1;
        Ok(ViewNews {
            collapse: Some((
                windows_of(self.candidates(&Wanted::kind(FocusKind::Library), None)),
                LibraryCollapseNotice {
                    revision: self.panels.notice_rev,
                    collapse: self.panels.collapse.clone(),
                },
            )),
            ..ViewNews::default()
        })
    }

    /// `agentPresets.setCollapse` — answers the news when it changed; refused (`Full`) when the saved part would pass
    /// [`MAX_SAVED_BYTES`].
    pub fn set_agent_presets_collapse(
        &mut self,
        working_folder: bool,
        collapsed: bool,
    ) -> Result<ViewNews, ViewRefused> {
        let mut next = self.panels.agent_presets;
        if working_folder {
            next.working_folder = collapsed;
        } else {
            next.presets = collapsed;
        }
        if next == self.panels.agent_presets {
            return Ok(ViewNews::default());
        }
        let mut saved = self.panels.saved();
        saved.agent_presets_collapse = next;
        within_budget(&saved)?;
        self.panels.agent_presets = next;
        self.panels_rev += 1;
        self.panels.notice_rev += 1;
        Ok(ViewNews {
            agent_presets: Some((
                windows_of(self.candidates(&Wanted::kind(FocusKind::AgentPresets), None)),
                AgentPresetsNotice {
                    revision: self.panels.notice_rev,
                    state: next,
                },
            )),
            ..ViewNews::default()
        })
    }

    /// The first library number no live slot shows (1–4), `None` when all four are open.
    pub fn closed_library_number(&self) -> Option<u8> {
        LIBRARY_NUMBERS
            .clone()
            .find(|n| self.library_holder(*n, None).is_none())
    }

    /// The slot showing library `number`, if open.
    pub fn library_slot(&self, number: u8) -> Option<Uuid> {
        self.library_holder(number, None).map(|c| c.slot)
    }
}

fn windows_of(found: Vec<super::find_focus::Candidate>) -> Vec<WindowLabel> {
    let mut windows: Vec<WindowLabel> = Vec::new();
    for c in found {
        if !windows.contains(&c.window) {
            windows.push(c.window);
        }
    }
    windows
}

/// Test helper: library `number`'s state that makes `base` with it serialize to exactly `target` bytes (at least about
/// 410 KB) — 400 selected paths, the rest open folders, every list and path within the write caps.
#[cfg(test)]
pub(crate) fn state_filling(base: &SavedPanels, number: u8, target: usize) -> LibraryViewState {
    let path = |prefix: &str, i: usize| format!("{prefix}/{i:04}-{}", "x".repeat(990));
    let state = |selection: &[String], expanded: &[String]| LibraryViewState {
        selection: selection.to_vec(),
        expanded: expanded.to_vec(),
        ..LibraryViewState::default()
    };
    let size = |state: LibraryViewState| {
        let mut saved = base.clone();
        saved.library_views.insert(number, state);
        serde_json::to_vec(&saved).unwrap().len()
    };
    let selection: Vec<String> = (0..400).map(|i| path("m", i)).collect();
    let mut expanded: Vec<String> = Vec::new();
    let mut bytes = size(state(&selection, &expanded));
    // Each path adds its characters, two quotes and (after the first) a comma.
    while target - bytes > 2000 {
        bytes += 999 + usize::from(!expanded.is_empty());
        expanded.push(path("e", expanded.len()));
    }
    let gap = target - bytes - 4 - usize::from(!expanded.is_empty()) - 1;
    let first = gap / 2;
    expanded.push(format!("f/a{}", "y".repeat(first - 3)));
    expanded.push(format!("f/b{}", "y".repeat(gap - first - 3)));
    let filled = state(&selection, &expanded);
    assert_eq!(size(filled.clone()), target);
    filled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::manager::MAIN_WINDOW_LABEL;
    use crate::layout::tree;
    use crate::layout::types::{SlotContent, SplitDir};

    fn place(p: &str) -> Option<String> {
        Some(p.to_string())
    }

    // PRD R14: only a change of place is recorded; a new move drops forward.
    #[test]
    fn history_records_only_a_change_of_place_and_a_new_move_drops_forward() {
        let mut h = History::default();
        assert!(!h.record(&None, &None));
        assert!(h.record(&None, &place("m")));
        assert!(h.record(&place("m"), &place("m/a")));
        assert_eq!(h.back(&place("m/a")), Some(place("m")));
        assert!(h.can_forward());
        assert!(h.record(&place("m"), &place("m/b")));
        assert!(!h.can_forward());
        assert_eq!(h.back(&place("m/b")), Some(place("m")));
        assert_eq!(h.back(&place("m")), Some(None));
        assert_eq!(h.back(&None), None);
        assert_eq!(h.forward(&None), Some(place("m")));
    }

    fn with_library(number: u8) -> (ViewManager, Uuid, Uuid) {
        let mut mgr = ViewManager::new();
        let view = mgr.list_tabs(MAIN_WINDOW_LABEL).unwrap().active;
        let slot = tree::first_slot_id(&mgr.views[&view].layout);
        mgr.set_slot_content(view, slot, SlotContent::Library { number })
            .unwrap();
        (mgr, view, slot)
    }

    #[test]
    fn navigate_tells_the_windows_of_that_number_and_records_the_move() {
        let (mut mgr, _, _) = with_library(2);
        let rev = mgr.panels_rev();
        let news = mgr.library_navigate(2, Some("m/a")).unwrap();
        let (windows, notice) = news.view.unwrap();
        assert_eq!(windows, vec![MAIN_WINDOW_LABEL.to_string()]);
        assert_eq!(notice.state.folder, place("m/a"));
        assert!(notice.can_back);
        assert!(mgr.panels_rev() > rev);
        // The same place again is no change and tells nothing.
        assert!(mgr.library_navigate(2, Some("m/a")).unwrap().is_empty());
        // Library 3 is not open: its state changes, no window is told.
        let news = mgr.library_navigate(3, Some("m")).unwrap();
        assert!(news.view.unwrap().0.is_empty());
    }

    #[test]
    fn back_and_forward_move_between_places_and_answer_none_at_the_end() {
        let (mut mgr, _, _) = with_library(1);
        assert_eq!(mgr.library_step(1, false).unwrap(), None);
        mgr.library_navigate(1, Some("m")).unwrap();
        mgr.library_navigate(1, Some("m/a")).unwrap();
        mgr.library_step(1, false).unwrap().unwrap();
        assert_eq!(mgr.library_view(1).folder, place("m"));
        mgr.library_step(1, true).unwrap().unwrap();
        assert_eq!(mgr.library_view(1).folder, place("m/a"));
        assert_eq!(mgr.library_step(1, true).unwrap(), None);
    }

    #[test]
    fn reveal_opens_the_folders_above_shows_its_folder_and_selects_it() {
        let (mut mgr, _, _) = with_library(1);
        mgr.library_select(1, &["m/x.md".into()], &["instruction".into()])
            .unwrap();
        mgr.library_reveal_state(1, "m\\skills\\review\\SKILL.md", false)
            .unwrap();
        let state = mgr.library_view(1);
        assert_eq!(state.folder, place("m/skills/review"));
        assert_eq!(
            state.selection,
            vec!["m/skills/review/SKILL.md".to_string()]
        );
        assert!(state.selection_kinds.is_empty());
        assert_eq!(state.expanded, vec!["m", "m/skills", "m/skills/review"]);
        assert!(mgr.library_history(1).can_back());
    }

    #[test]
    fn bad_input_is_refused_and_changes_nothing() {
        let (mut mgr, _, _) = with_library(1);
        let before = mgr.library_view(1);
        for bad in ["", "m/../x", "m//x", "a\u{7}b"] {
            assert!(mgr.library_navigate(1, Some(bad)).is_err(), "{bad:?}");
        }
        assert!(mgr
            .library_select(1, &["m/a".into()], &["picture".into()])
            .is_err());
        assert!(mgr
            .library_set_layout(
                1,
                LayoutChange {
                    widths: Some(vec![f64::NAN]),
                    ..LayoutChange::default()
                }
            )
            .is_err());
        assert!(mgr
            .library_set_layout(
                1,
                LayoutChange {
                    filter: Some(vec!["folder".into()]),
                    ..LayoutChange::default()
                }
            )
            .is_err());
        assert!(mgr.library_set_collapse("Detail Presets", true).is_err());
        assert_eq!(mgr.library_view(1), before);
    }

    #[test]
    fn show_builtin_is_on_by_default_and_an_unchanged_state_is_not_saved() {
        let (mut mgr, _, _) = with_library(4);
        assert!(mgr.library_view(4).show_builtin);
        assert!(mgr.saved_panels().library_views.is_empty());
        mgr.library_set_layout(
            4,
            LayoutChange {
                show_builtin: Some(false),
                ..LayoutChange::default()
            },
        )
        .unwrap();
        let saved = mgr.saved_panels();
        assert_eq!(
            saved.library_views.keys().copied().collect::<Vec<_>>(),
            vec![4]
        );
        let back = Panels::from_saved(saved);
        assert!(!back.views[3].show_builtin);
        assert!(!back.history[3].can_back(), "history is not saved");
    }

    // PRD R10: the state belongs to the number, not the slot.
    #[test]
    fn closing_the_slot_keeps_the_numbers_state() {
        let (mut mgr, view, slot) = with_library(2);
        mgr.library_navigate(2, Some("m/a")).unwrap();
        mgr.set_slot_content(view, slot, SlotContent::Empty)
            .unwrap();
        mgr.set_slot_content(view, slot, SlotContent::Library { number: 2 })
            .unwrap();
        assert_eq!(mgr.library_view(2).folder, place("m/a"));
    }

    fn numbers(selection: &LibrarySelection) -> Vec<u8> {
        selection.libraries.iter().map(|r| r.number).collect()
    }

    /// Library 1 and Library 2 side by side in main's tab.
    fn two_libraries() -> (ViewManager, Uuid, Uuid, Uuid) {
        let (mut mgr, view, a) = with_library(1);
        let b = mgr.split_slot(view, a, SplitDir::LeftRight).unwrap();
        mgr.set_slot_content(view, b, SlotContent::Library { number: 2 })
            .unwrap();
        (mgr, view, a, b)
    }

    // ADR-0524 d4: the summary follows the selection sequence — focus does not reorder it; rows carry paths and kinds.
    #[test]
    fn the_selection_summary_is_told_once_per_change_in_selection_order() {
        let (mut mgr, _, _, b) = two_libraries();
        let first = mgr.selection_news().unwrap();
        assert_eq!(numbers(&first), vec![1, 2], "none stamped: window order");
        assert_eq!(mgr.selection_news(), None);
        let generation = mgr.content_generation(b);
        mgr.report_focus(b, generation, 10, MAIN_WINDOW_LABEL)
            .unwrap();
        assert_eq!(mgr.selection_news(), None, "focus does not reorder");
        let news = mgr
            .library_select(2, &["m/p.yaml".into()], &["preset".into()])
            .unwrap();
        let selection = news.selection.unwrap();
        assert_eq!(numbers(&selection), vec![2, 1]);
        assert_eq!(selection.libraries[0].paths, vec!["m/p.yaml"]);
        assert_eq!(selection.libraries[0].kinds, vec!["preset"]);
    }

    // ADR-0524 d4: the latest change wins however often another number changed before.
    #[test]
    fn library_1_selected_ten_times_then_library_2_once_puts_library_2_first() {
        let (mut mgr, _, _, _) = two_libraries();
        for i in 0..10 {
            mgr.library_select(1, &[format!("m/{i}.md")], &["instruction".into()])
                .unwrap();
        }
        let news = mgr
            .library_select(2, &["m/x.md".into()], &["instruction".into()])
            .unwrap();
        assert_eq!(numbers(&news.selection.unwrap()), vec![2, 1]);
    }

    // ADR-0524 d4: a reveal changes the selection, so it stamps; a report that changes only the kinds keeps the stamp.
    #[test]
    fn a_reveal_stamps_and_a_kinds_only_report_keeps_the_stamp() {
        let (mut mgr, _, _, _) = two_libraries();
        mgr.library_select(2, &["m/a.md".into()], &["instruction".into()])
            .unwrap();
        mgr.library_reveal_state(1, "m/p.yaml", false).unwrap();
        assert_eq!(numbers(&mgr.library_selection()), vec![1, 2]);
        let row = &mgr.library_selection().libraries[0];
        assert_eq!(row.paths, vec!["m/p.yaml"]);
        assert!(row.kinds.is_empty(), "a reveal's kinds are unknown");
        mgr.library_select(2, &["m/a.md".into()], &["preset".into()])
            .unwrap();
        assert_eq!(
            numbers(&mgr.library_selection()),
            vec![1, 2],
            "the same paths with new kinds keep the stamp"
        );
    }

    // ADR-0524 d4: closing the latest source drops its row; the layout notice path republishes the summary.
    #[test]
    fn closing_the_latest_source_slot_republishes_the_summary() {
        let (mut mgr, view, _, b) = two_libraries();
        let news = mgr
            .library_select(2, &["m/a.md".into()], &["instruction".into()])
            .unwrap();
        assert_eq!(numbers(&news.selection.unwrap()), vec![2, 1]);
        let state = LayoutState(std::sync::Arc::new(std::sync::Mutex::new(mgr)));
        state.0.lock().unwrap().close_slot(view, b).unwrap();
        let told = Told::default();
        publish_selection(&state, &told);
        let told = told.0.lock().unwrap().clone();
        assert_eq!(told.len(), 1);
        assert_eq!(numbers(&told[0]), vec![1]);
    }

    // ADR-0524 d3: the lock takes the preset shown, is saved with the number's state and reads back from the saved part.
    #[test]
    fn a_lock_takes_the_shown_preset_and_is_saved_with_the_state() {
        let (mut mgr, _, _) = with_library(1);
        mgr.library_select(1, &["m/a.yaml".into()], &["preset".into()])
            .unwrap();
        mgr.library_set_lock(1, true, None).unwrap();
        mgr.library_select(1, &["m/b.yaml".into()], &["preset".into()])
            .unwrap();
        mgr.library_set_lock(1, true, None).unwrap();
        assert_eq!(
            mgr.library_view(1).locked.as_deref(),
            Some("m/a.yaml"),
            "locking a locked editor keeps its preset"
        );
        let saved = mgr.saved_panels();
        assert_eq!(saved.library_views[&1].locked.as_deref(), Some("m/a.yaml"));
        let back = Panels::from_saved(saved);
        assert_eq!(back.views[0].locked.as_deref(), Some("m/a.yaml"));
        mgr.library_set_lock(1, false, None).unwrap();
        assert_eq!(mgr.library_view(1).locked, None);
    }

    // ADR-0524 d3: with no single preset shown there is nothing to lock — refused with its code, nothing changed.
    #[test]
    fn locking_with_no_single_preset_shown_is_refused_with_its_code() {
        let (mut mgr, _, _) = with_library(1);
        for (paths, kinds) in [
            (vec![], vec![]),
            (vec!["m/a.yaml", "m/b.yaml"], vec!["preset"]),
            (vec!["m/a.md"], vec!["instruction"]),
            (vec!["m/a.yaml"], vec![]),
        ] {
            let paths: Vec<String> = paths.into_iter().map(String::from).collect();
            let kinds: Vec<String> = kinds.into_iter().map(String::from).collect();
            mgr.library_select(1, &paths, &kinds).unwrap();
            let before = mgr.library_view(1);
            let refused = mgr.library_set_lock(1, true, None).unwrap_err();
            assert_eq!(
                refused,
                ViewRefused::Coded {
                    text: refused.to_string(),
                    code: NOTHING_TO_LOCK
                },
                "{paths:?} {kinds:?}"
            );
            assert_eq!(mgr.library_view(1), before);
        }
    }

    // ADR-0524 d3: the editor's guarded unlock (its `preset.get` answered NOT_FOUND for A) leaves a newer lock on B.
    #[test]
    fn an_unlock_naming_another_preset_leaves_the_newer_lock() {
        let (mut mgr, _, _) = with_library(1);
        mgr.library_select(1, &["m/b.yaml".into()], &["preset".into()])
            .unwrap();
        mgr.library_set_lock(1, true, None).unwrap();
        assert!(mgr
            .library_set_lock(1, false, Some("m/a.yaml"))
            .unwrap()
            .is_empty());
        assert_eq!(mgr.library_view(1).locked.as_deref(), Some("m/b.yaml"));
        mgr.library_set_lock(1, false, Some("m\\b.yaml")).unwrap();
        assert_eq!(mgr.library_view(1).locked, None);
        assert!(matches!(
            mgr.library_set_lock(1, true, Some("m/b.yaml")),
            Err(ViewRefused::Invalid(_))
        ));
    }

    /// Locks library `number`'s editor on `path`, selected as one preset first.
    fn lock_on(mgr: &mut ViewManager, number: u8, path: &str) {
        mgr.library_select(number, &[path.into()], &["preset".into()])
            .unwrap();
        mgr.library_set_lock(number, true, None).unwrap();
    }

    // ADR-0524: a preset reveal selects the path as a preset and unlocks its editor only when no other open editor is unlocked;
    //   a plain reveal never unlocks.
    #[test]
    fn a_preset_reveal_unlocks_only_when_every_other_open_editor_is_locked() {
        let (mut mgr, _, _, _) = two_libraries();
        lock_on(&mut mgr, 1, "m/a.yaml");
        lock_on(&mut mgr, 2, "m/b.yaml");
        mgr.library_reveal_state(2, "m/c.yaml", true).unwrap();
        let shown = mgr.library_view(2);
        assert_eq!(shown.locked, None);
        assert_eq!(shown.selection, vec!["m/c.yaml"]);
        assert_eq!(shown.selection_kinds, vec!["preset"]);
        assert_eq!(mgr.library_view(1).locked.as_deref(), Some("m/a.yaml"));
        lock_on(&mut mgr, 2, "m/c.yaml");
        mgr.library_set_lock(1, false, None).unwrap();
        mgr.library_reveal_state(2, "m/c.yaml", true).unwrap();
        assert_eq!(
            mgr.library_view(2).locked.as_deref(),
            Some("m/c.yaml"),
            "the locked preset itself: shown, kept locked"
        );
        let before = mgr.library_view(2);
        let refused = mgr.library_reveal_state(2, "m/d.yaml", true).unwrap_err();
        let ViewRefused::Held { args, .. } = refused else {
            panic!("{refused:?}")
        };
        assert_eq!(args["code"], LIBRARY_LOCKED);
        assert_eq!(args["number"], 2);
        assert_eq!(args["locked"], "m/c.yaml");
        assert_eq!(
            mgr.library_view(2),
            before,
            "another open editor is unlocked: refused, nothing changed"
        );
        mgr.library_set_lock(1, true, None).unwrap();
        mgr.library_reveal_state(2, "m/e.yaml", false).unwrap();
        assert_eq!(mgr.library_view(2).locked.as_deref(), Some("m/c.yaml"));
        assert!(mgr.library_view(2).selection_kinds.is_empty());
    }

    // ADR-0524: the unlock is part of the reveal, so a reveal the open-folder cap refuses keeps the lock and the selection.
    #[test]
    fn a_refused_preset_reveal_keeps_the_lock() {
        let (mut mgr, _, _) = with_library(1);
        lock_on(&mut mgr, 1, "m/a.yaml");
        let open: Vec<String> = std::iter::once("m".to_string())
            .chain((1..MAX_PATHS).map(|i| format!("m/f{i}")))
            .collect();
        mgr.library_set_layout(
            1,
            LayoutChange {
                expanded: Some(open),
                ..LayoutChange::default()
            },
        )
        .unwrap();
        let before = mgr.library_view(1);
        let refused = mgr.library_reveal_state(1, "n/a/p.yaml", true).unwrap_err();
        assert!(matches!(refused, ViewRefused::Full { .. }), "{refused:?}");
        assert_eq!(mgr.library_view(1), before);
        assert_eq!(before.locked.as_deref(), Some("m/a.yaml"));
    }

    // ADR-0524 d4: each row carries its number's stamp — a new selection change, the same paths included, is a new stamp.
    #[test]
    fn a_row_carries_the_stamp_of_its_last_selection_change() {
        let (mut mgr, _, _, _) = two_libraries();
        assert_eq!(mgr.library_selection().libraries[0].stamp, None);
        mgr.library_select(1, &["m/a.md".into()], &["instruction".into()])
            .unwrap();
        mgr.library_select(2, &["m/a.md".into()], &["instruction".into()])
            .unwrap();
        let rows = mgr.library_selection().libraries;
        assert_eq!((rows[0].number, rows[1].number), (2, 1));
        assert!(rows[0].stamp > rows[1].stamp && rows[1].stamp.is_some());
        let kept = rows[0].stamp;
        mgr.library_select(2, &["m/a.md".into()], &["skill".into()])
            .unwrap();
        assert_eq!(
            mgr.library_selection().libraries[0].stamp,
            kept,
            "kinds only"
        );
    }

    #[test]
    fn the_agent_preset_headers_are_one_shared_set() {
        let mut mgr = ViewManager::new();
        assert_eq!(
            mgr.agent_presets_collapse(),
            AgentPresetsCollapse::default()
        );
        let news = mgr.set_agent_presets_collapse(true, true).unwrap();
        assert!(news.agent_presets.unwrap().1.state.working_folder);
        assert!(mgr
            .set_agent_presets_collapse(true, true)
            .unwrap()
            .is_empty());
        mgr.set_agent_presets_collapse(false, true).unwrap();
        assert_eq!(
            mgr.agent_presets_collapse(),
            AgentPresetsCollapse {
                working_folder: true,
                presets: true
            }
        );
    }

    fn long_paths(prefix: &str, count: usize) -> Vec<String> {
        (0..count)
            .map(|i| format!("{prefix}/{i:04}-{}", "x".repeat(990)))
            .collect()
    }

    // The saved part stays under its cap, so a save never meets the state file's cap: a write past it is refused with its numbers.
    #[test]
    fn a_write_past_the_saved_size_cap_is_refused_with_its_numbers_and_changes_nothing() {
        let (mut mgr, _, _) = with_library(1);
        mgr.library_select(1, &long_paths("m", 400), &[]).unwrap();
        let rev = mgr.panels_rev();
        let before = mgr.library_view(2);
        let refused = mgr
            .library_select(2, &long_paths("n", 200), &[])
            .unwrap_err();
        let ViewRefused::Full { text, args } = refused else {
            panic!("a full state is no malformed value: {refused:?}")
        };
        assert!(text.contains("cap"), "{text}");
        assert_eq!(args["limit_bytes"], MAX_SAVED_BYTES);
        assert!(args["bytes"].as_u64().unwrap() > MAX_SAVED_BYTES as u64);
        assert_eq!(mgr.library_view(2), before);
        assert_eq!(mgr.panels_rev(), rev);
        assert!(serde_json::to_vec(&mgr.saved_panels()).unwrap().len() <= MAX_SAVED_BYTES);
        // One list past its own cap is a malformed write.
        assert!(matches!(
            mgr.library_select(3, &long_paths("o", MAX_PATHS + 1), &[]),
            Err(ViewRefused::Invalid(_))
        ));
    }

    // Reveal adds the folders above the item to the open ones — past the list cap it is refused, not appended.
    #[test]
    fn a_reveal_that_would_pass_the_open_folder_cap_is_refused_and_changes_nothing() {
        let (mut mgr, _, _) = with_library(1);
        let open: Vec<String> = std::iter::once("m".to_string())
            .chain((1..MAX_PATHS).map(|i| format!("m/f{i}")))
            .collect();
        mgr.library_set_layout(
            1,
            LayoutChange {
                expanded: Some(open),
                ..LayoutChange::default()
            },
        )
        .unwrap();
        let before = mgr.library_view(1);
        let refused = mgr.library_reveal_state(1, "n/a/x.md", false).unwrap_err();
        let ViewRefused::Full { args, .. } = refused else {
            panic!("{refused:?}")
        };
        assert_eq!(args["field"], "expanded");
        assert_eq!(args["limit"], MAX_PATHS);
        assert_eq!(mgr.library_view(1), before);
        assert!(!mgr.library_history(1).can_back(), "no place was recorded");
        // A reveal under folders already open still works.
        mgr.library_reveal_state(1, "m/f3/x.md", false).unwrap();
        assert_eq!(mgr.library_view(1).folder, place("m/f3"));
    }

    #[test]
    fn a_read_files_state_is_admitted_number_by_number_under_the_cap_and_checked_as_a_write() {
        let mut saved = SavedPanels::default();
        let big = |prefix: &str| LibraryViewState {
            selection: long_paths(prefix, 300),
            ..LibraryViewState::default()
        };
        admit_view(&mut saved, 1, big("m")).unwrap();
        assert!(matches!(
            admit_view(&mut saved, 2, big("n")),
            Err(ViewRefused::Full { .. })
        ));
        assert_eq!(
            saved.library_views.keys().copied().collect::<Vec<_>>(),
            vec![1]
        );
        let bad = LibraryViewState {
            filter: vec!["folder".into()],
            ..LibraryViewState::default()
        };
        assert!(matches!(
            admit_view(&mut saved, 3, bad),
            Err(ViewRefused::Invalid(_))
        ));
        let spelled = LibraryViewState {
            folder: Some("m\\a/".into()),
            sort_column: Some("Name".into()),
            ..LibraryViewState::default()
        };
        admit_view(&mut saved, 4, spelled).unwrap();
        assert_eq!(saved.library_views[&4].folder, place("m/a"));
        assert_eq!(saved.library_views[&4].sort_column.as_deref(), Some("name"));
        let mut toggles = BTreeMap::new();
        toggles.insert("Detail Presets".to_string(), true);
        assert!(check_collapse(toggles).is_err());
    }

    // The webview drops a notice not above the last it applied — so every change raises the revision, a restore included.
    #[test]
    fn every_notice_carries_a_revision_above_the_one_before() {
        let (mut mgr, _, _) = with_library(1);
        let mut last = mgr.notice_revision();
        let mut above = |revision: u64| {
            assert!(revision > last, "{revision} after {last}");
            last = revision;
        };
        above(
            mgr.library_navigate(1, Some("m"))
                .unwrap()
                .view
                .unwrap()
                .1
                .revision,
        );
        let news = mgr
            .library_select(1, &["m/a".into()], &["folder".into()])
            .unwrap();
        above(news.view.unwrap().1.revision);
        above(news.selection.unwrap().revision);
        above(
            mgr.library_set_collapse("detail.presets", true)
                .unwrap()
                .collapse
                .unwrap()
                .1
                .revision,
        );
        above(
            mgr.set_agent_presets_collapse(false, true)
                .unwrap()
                .agent_presets
                .unwrap()
                .1
                .revision,
        );
        let held = mgr.notice_revision();
        mgr.restore_panels(SavedPanels::default());
        assert!(mgr.notice_revision() > held, "a restore keeps counting");
    }

    #[test]
    fn a_shared_toggle_change_tells_the_windows_showing_a_library_slot() {
        let (mut mgr, _, _) = with_library(3);
        let news = mgr.library_set_collapse("detail.agents", true).unwrap();
        let (windows, notice) = news.collapse.unwrap();
        assert_eq!(windows, vec![MAIN_WINDOW_LABEL.to_string()]);
        assert_eq!(notice.collapse.get("detail.agents"), Some(&true));
        assert!(mgr
            .library_set_collapse("detail.agents", true)
            .unwrap()
            .is_empty());
    }

    #[derive(Default)]
    struct Told(std::sync::Mutex<Vec<LibrarySelection>>);

    impl ViewStateEvents for Told {
        fn library_view_updated(&self, _: &[WindowLabel], _: &LibraryViewNotice) {}
        fn library_selection(&self, selection: &LibrarySelection) {
            self.0.lock().unwrap().push(selection.clone());
        }
        fn library_collapse(&self, _: &[WindowLabel], _: &LibraryCollapseNotice) {}
        fn agent_presets_collapse(&self, _: &[WindowLabel], _: &AgentPresetsNotice) {}
    }

    // A library slot closed by any model change changes the order — the layout notice path publishes it, once per change.
    #[test]
    fn publish_selection_tells_a_changed_order_once() {
        let (mut mgr, view, a) = with_library(1);
        let b = mgr.split_slot(view, a, SplitDir::LeftRight).unwrap();
        mgr.set_slot_content(view, b, SlotContent::Library { number: 2 })
            .unwrap();
        let state = LayoutState(std::sync::Arc::new(std::sync::Mutex::new(mgr)));
        let told = Told::default();
        publish_selection(&state, &told);
        state.0.lock().unwrap().close_slot(view, b).unwrap();
        publish_selection(&state, &told);
        publish_selection(&state, &told);
        let numbers: Vec<Vec<u8>> = told
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.libraries.iter().map(|r| r.number).collect())
            .collect();
        assert_eq!(numbers, vec![vec![1, 2], vec![1]]);
    }

    // The agent preset headers live in the same saved part — a header change past its cap is refused like any other write.
    #[test]
    fn an_agent_preset_header_change_past_the_saved_size_cap_is_refused() {
        let mut mgr = ViewManager::new();
        let state = state_filling(&mgr.saved_panels(), 1, MAX_SAVED_BYTES - 10);
        mgr.library_select(1, &state.selection, &[]).unwrap();
        mgr.library_set_layout(
            1,
            LayoutChange {
                expanded: Some(state.expanded),
                ..LayoutChange::default()
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_vec(&mgr.saved_panels()).unwrap().len(),
            MAX_SAVED_BYTES - 10
        );
        let rev = mgr.panels_rev();
        let refused = mgr.set_agent_presets_collapse(true, true).unwrap_err();
        let ViewRefused::Full { args, .. } = refused else {
            panic!("{refused:?}")
        };
        assert_eq!(args["limit_bytes"], MAX_SAVED_BYTES);
        assert!(args["bytes"].as_u64().unwrap() > MAX_SAVED_BYTES as u64);
        assert_eq!(
            mgr.agent_presets_collapse(),
            AgentPresetsCollapse::default()
        );
        assert_eq!(mgr.panels_rev(), rev);
    }

    // The cap is inclusive: a saved part of exactly MAX_SAVED_BYTES is kept, one byte more is refused — on a write and on a read.
    #[test]
    fn a_saved_part_of_exactly_the_cap_is_accepted_and_one_byte_more_is_refused() {
        let exact = state_filling(&SavedPanels::default(), 1, MAX_SAVED_BYTES);
        let over = state_filling(&SavedPanels::default(), 1, MAX_SAVED_BYTES + 1);
        let mut read = SavedPanels::default();
        admit_view(&mut read, 1, exact.clone()).unwrap();
        let mut read_over = SavedPanels::default();
        assert!(matches!(
            admit_view(&mut read_over, 1, over.clone()),
            Err(ViewRefused::Full { .. })
        ));
        let write = |state: &LibraryViewState| {
            let mut mgr = ViewManager::new();
            mgr.library_select(1, &state.selection, &[]).unwrap();
            mgr.library_set_layout(
                1,
                LayoutChange {
                    expanded: Some(state.expanded.clone()),
                    ..LayoutChange::default()
                },
            )
            .map(|_| serde_json::to_vec(&mgr.saved_panels()).unwrap().len())
        };
        assert_eq!(write(&exact), Ok(MAX_SAVED_BYTES));
        assert!(matches!(write(&over), Err(ViewRefused::Full { .. })));
    }
}
