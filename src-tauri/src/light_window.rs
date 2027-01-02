//! The light windows: small windows of the app's own with a title, a close button and one content, no tabs — the ledger of the open
//! ones ([`LightWindows`]), the port to the OS windows ([`LightWindowHost`]) and where one is placed ([`place_light_window`]). What a window
//! shows is its kind's own part (`crate::launch_block` · `crate::agent_presets_window`).
//!
//! - **One per key**: the shows of one key run one at a time ([`LightWindows::turn`]), so a second show finds the first one's window and
//!   brings it forward. The entry goes in before the build and leaves when the build fails, when a show finds the window gone, when the
//!   window is destroyed, and in the main-thread step that destroys it after a close.
//! - **A close goes through the page**: the first request marks the entry and asks the page, which waits for the edits it sent and
//!   settles ([`LightWindows::settle_close`]). A second request destroys without waiting. A show meanwhile ends the close.
//! - **The OS title follows** the UI language and the agent's name ([`LightWindows::retitle_all`]): language and name are read on the main
//!   thread in the step that sets the title, so of two changes the later one stands. The entry's name follows with it.
//! - A light window is not in the layout model: it is not saved, not restored, and Close windows destroys it for good.
// ADR-0591 · ADR-0497

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync;

use crate::layout::labels::run_marker;
use crate::layout::window_ctl::OsWindowState;
use crate::layout::zoom::zoom_factor;
use crate::layout::MAIN_WINDOW_LABEL;
use crate::state::landing::{over_middle, Desk, Display, PhysicalRect};
use crate::window_size::WindowSize;

/// The label prefix of every light window; `capabilities/light-window.json` grants their IPC by the same glob (change them together).
/// The kind is in the ledger, not in the label.
pub const LIGHT_LABEL_PREFIX: &str = "light-";

/// The page of every light window (`src/pages/LightWindowPage.tsx`, picked in `src/main.tsx` before the app root).
pub const LIGHT_WINDOW_URL: &str = "index.html#/light-window";

/// Shell → one light window: close once the edits you sent are done ([`CloseAsk`]).
pub const EVT_LIGHT_CLOSE: &str = "light-window:close";

/// The smallest logical size: the title and the close button stay reachable. Our own value, no convention behind it.
pub const LIGHT_WINDOW_MIN: (u32, u32) = (320, 240);

/// How long a command's close waits for the window to go before it answers "closing" — long enough for a page with nothing on its way.
/// Our own value, unverified.
pub const CLOSE_WAIT: Duration = Duration::from_secs(1);

pub fn is_light_label(label: &str) -> bool {
    label.starts_with(LIGHT_LABEL_PREFIX)
}

// ADR-0302 decision 9: a label is an argument on the bus, so one of an earlier run must not name a window of this one.
fn light_label(n: u64) -> String {
    format!("{LIGHT_LABEL_PREFIX}{}-{n}", run_marker())
}

/// What a light window is one of: its kind and, where there is one per agent, the agent's id. A new kind is a variant here with its first
/// size, its OS title (`pc::windows::light_window`) and its content (`LightWindowPage.tsx`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, ts_rs::TS)]
#[serde(tag = "kind", content = "agent", rename_all = "kebab-case")]
#[ts(export)]
pub enum LightWindowKey {
    LaunchBlocked(String),
    AgentPresets(String),
}

impl LightWindowKey {
    pub fn first_size(&self) -> WindowSize {
        match self {
            LightWindowKey::LaunchBlocked(_) | LightWindowKey::AgentPresets(_) => {
                WindowSize::Narrow
            }
        }
    }

    fn agent(&self) -> &str {
        match self {
            LightWindowKey::LaunchBlocked(agent) | LightWindowKey::AgentPresets(agent) => agent,
        }
    }
}

/// The rectangle a request was made on, kept free by the window — in window px of the calling window's client area
/// (`getBoundingClientRect` times the window's zoom, ADR-0578).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct BlockAnchor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl BlockAnchor {
    /// The whole client area of a window.
    pub(crate) fn whole(frame: ClientFrame) -> Self {
        BlockAnchor {
            x: 0.0,
            y: 0.0,
            w: f64::from(frame.w) / frame.scale,
            h: f64::from(frame.h) / frame.scale,
        }
    }

    /// Outside input (the webview): four finite numbers, the size not negative.
    pub fn checked(self) -> Result<Self, String> {
        let finite = [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite());
        if finite && self.w >= 0.0 && self.h >= 0.0 {
            Ok(self)
        } else {
            Err(format!(
                "anchor must be four finite numbers with a size not below 0, got {self:?}"
            ))
        }
    }
}

/// Who asks for a window, and from where.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Asker {
    /// The window it was asked in; `None` = an LLM, which counts as main.
    pub window: Option<String>,
    /// What was pressed in `window`.
    pub anchor: Option<BlockAnchor>,
    /// `true` = a person asked: the window is activated. `false` = an LLM asked: it comes up without taking the foreground.
    // ADR-0302 decision 5
    pub focus: bool,
}

/// One light window to build.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenLightWindow {
    pub label: String,
    pub key: LightWindowKey,
    /// What the OS title names beside the kind — the agent's name; empty = not known.
    pub name: String,
    /// The tab window that owns it.
    pub owner: String,
    /// The anchor and the label of the window it is measured in; `None` = the middle of the owner.
    pub anchor: Option<(String, BlockAnchor)>,
    /// `WindowAttrs::zoom_level` of the window that asked.
    pub zoom_level: i8,
    pub focus: bool,
}

/// The payload of [`EVT_LIGHT_CLOSE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct CloseAsk {
    /// Handed back when the page settles, so a late answer to an earlier request settles nothing.
    #[ts(type = "number")]
    pub ask: u64,
}

/// What a light window's page reads about itself (`light_window_view`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct LightWindowView {
    pub key: LightWindowKey,
    /// [`OpenLightWindow::name`], for a title before the page has read anything.
    pub name: String,
    /// A close asked before the page listened for [`EVT_LIGHT_CLOSE`].
    pub closing: Option<CloseAsk>,
    /// Whether the window has the focus now; before it was first shown, whether it is going to be shown with it ([`Asker::focus`]). A page is sent no
    /// event for what was so before it listened (its window came up without the focus, the page was loaded again), so it has to read that here.
    // ADR-0599
    pub activated: bool,
}

/// How a show ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightShown {
    Opened,
    /// It was open and was brought forward where it stands.
    Reused,
}

/// The window a show ended with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightShow {
    pub shown: LightShown,
    /// Its label.
    pub window: String,
}

/// One open light window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedLightWindow {
    pub window: String,
    pub key: LightWindowKey,
    /// The label of the tab window that owns it.
    pub owner: String,
}

/// What a request to close did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRequest {
    /// The ledger holds no such window.
    Unknown,
    /// The page was asked and closes when its edits are done.
    Asked,
    /// The second request: the window is destroyed without waiting.
    Destroyed,
}

/// How a command's close ended ([`LightWindows::close`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandClose {
    Unknown,
    Closed,
    /// It was still open after [`CLOSE_WAIT`]: its page waits for an edit, has not loaded yet, or keeps it open over a failed edit.
    Closing,
}

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A question to the ledger that the host asks on the main thread, in the same step as its OS call.
pub type LedgerStep = Box<dyn FnOnce() -> bool + Send>;

/// What the OS title of a window names now — its kind and the agent's name; `None` = the ledger no longer holds the window.
pub type TitleStep = Box<dyn FnOnce() -> Option<(LightWindowKey, String)> + Send>;

/// The OS-window side. Real one = `pc::windows::light_window::TauriLightWindows`.
pub trait LightWindowHost: Send + Sync {
    /// ADR-0447: `Err` = no UI (its text is the refusal).
    fn require_ui(&self) -> Result<(), String>;
    /// `WindowAttrs::zoom_level` of a tab window; 0 = not in the model.
    fn zoom_level(&self, window: &str) -> i8;
    /// The agent's name in the shell's name ledger; `None` = not in it. It takes the layout lock.
    fn agent_name(&self, agent: &str) -> Option<String>;
    /// A tab window or a light one as it is now; `None` = it could not be read.
    fn os_state(&self, window: &str) -> Option<OsWindowState>;
    /// `WindowAction::Raise` on a tab window: it takes no foreground from another app.
    fn raise_owner(&self, owner: &str) -> Result<(), String>;
    /// Builds the window hidden and holds it for its first paint. `Err` = no window was left behind.
    fn open(&self, request: &OpenLightWindow) -> Result<(), String>;
    /// On the main thread, in one step: if `held` and the OS window exists, brings it forward and answers `true`. Closes and
    /// `Destroyed` run on the main thread too, so none falls between the check and the raise. `false` also when the main thread could not
    /// be reached (the event loop ended), in which case the window may still exist.
    fn raise<'a>(&'a self, label: &'a str, focus: bool, held: LedgerStep) -> PortFuture<'a, bool>;
    /// On the main thread, in one step: asks `named` and sets the OS title of the window in the UI language of that moment; a window not
    /// built yet has none to set. Posted, not waited for.
    fn retitle(&self, label: &str, named: TitleStep);
    /// Sends [`EVT_LIGHT_CLOSE`] to the window.
    fn ask_close(&self, label: &str, ask: CloseAsk);
    /// On the main thread, in one step: if `leaves`, destroys the window.
    // ADR-0497 decision 2: a destroy only posts, so the entry must be gone before a show can look for it.
    fn destroy(&self, label: &str, leaves: LedgerStep);
}

struct Entry {
    label: String,
    name: String,
    owner: String,
    zoom_level: i8,
    /// The close the page is waiting to settle.
    closing: Option<u64>,
    /// [`LightWindowHost::open`] has returned: from now on its [`OsWindowState::awaiting_first_paint`] says whether it is still to be shown.
    built: bool,
    /// Whether its first show is to give it the focus.
    shown_with_focus: bool,
}

#[derive(Default)]
struct Ledger {
    entries: HashMap<LightWindowKey, Entry>,
    /// The last label number handed out — labels are never reused.
    labels: u64,
    /// The last [`CloseAsk::ask`] handed out.
    asks: u64,
    /// Told each time an entry leaves.
    left: tokio::sync::watch::Sender<()>,
}

impl Ledger {
    fn by_label(&self, label: &str) -> Option<(&LightWindowKey, &Entry)> {
        self.entries.iter().find(|(_, entry)| entry.label == label)
    }

    fn by_label_mut(&mut self, label: &str) -> Option<&mut Entry> {
        self.entries.values_mut().find(|entry| entry.label == label)
    }

    fn forget(&mut self, label: &str) {
        self.entries.retain(|_, entry| entry.label != label);
        self.left.send_replace(());
    }
}

/// Every open light window — one per shell, shared by the kinds, the webview invokes and the `Destroyed` arm.
pub struct LightWindows {
    host: Arc<dyn LightWindowHost>,
    /// The show turn of each key. Never pruned — one small entry per key ever asked for (the bus accepts any UUID as an agent).
    turns: Mutex<HashMap<LightWindowKey, Arc<tokio::sync::Mutex<()>>>>,
    /// A leaf lock: no port is called and nothing is awaited under it.
    ledger: Arc<Mutex<Ledger>>,
}

impl LightWindows {
    pub fn new(host: Arc<dyn LightWindowHost>) -> Self {
        Self {
            host,
            turns: Mutex::default(),
            ledger: Arc::default(),
        }
    }

    /// The lock behind [`Self::turn`], for a test to see who waits for it.
    #[cfg(test)]
    pub(crate) fn turn_handle(&self, key: &LightWindowKey) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(&sync::lock(&self.turns)[key])
    }

    /// ADR-0447: `Err` = no UI.
    pub fn require_ui(&self) -> Result<(), String> {
        self.host.require_ui()
    }

    /// Waits for the show turn of `key`. Until it is dropped no other show changes that window; only its close can. Turns of different keys
    /// run side by side.
    // ADR-0497
    pub async fn turn(&self, key: LightWindowKey) -> LightTurn<'_> {
        let turn = Arc::clone(sync::lock(&self.turns).entry(key.clone()).or_default());
        LightTurn {
            windows: self,
            key,
            _turn: turn.lock_owned().await,
        }
    }

    /// `None` = not an open light window. It asks the OS window for the focus.
    pub fn view_of(&self, label: &str) -> Option<LightWindowView> {
        let (mut view, built) = {
            let ledger = sync::lock(&self.ledger);
            let (key, entry) = ledger.by_label(label)?;
            let view = LightWindowView {
                key: key.clone(),
                name: entry.name.clone(),
                closing: entry.closing.map(|ask| CloseAsk { ask }),
                activated: entry.shown_with_focus,
            };
            (view, entry.built)
        };
        // ADR-0599: asked, not kept from the focus events — a window gets and loses the focus while it is built hidden, and its first show can come without an event.
        // Read after `built`: the other way round a window held for its first paint in between would count as shown.
        if built {
            if let Some(now) = self.host.os_state(label) {
                if !now.awaiting_first_paint {
                    view.activated = now.focused;
                }
            }
        }
        Some(view)
    }

    /// The tab window that owns light window `label`; `None` = not an open light window.
    fn owner_of(&self, label: &str) -> Option<String> {
        let ledger = sync::lock(&self.ledger);
        ledger.by_label(label).map(|(_, entry)| entry.owner.clone())
    }

    /// The zoom level of `window`, a tab window or a light one. It reads the layout: never call it under the layout lock.
    pub fn zoom_level(&self, window: &str) -> i8 {
        self.owner_and_zoom(Some(window)).1
    }

    /// The open windows in the order they were opened.
    pub fn list(&self) -> Vec<ListedLightWindow> {
        let mut open: Vec<ListedLightWindow> = sync::lock(&self.ledger)
            .entries
            .iter()
            .map(|(key, entry)| ListedLightWindow {
                window: entry.label.clone(),
                key: key.clone(),
                owner: entry.owner.clone(),
            })
            .collect();
        // Labels of one run differ in their number only, so this is the order of issue.
        open.sort_unstable_by(|a, b| (a.window.len(), &a.window).cmp(&(b.window.len(), &b.window)));
        open
    }

    /// [`Self::request_close`] for a command, which gets one answer: a first request waits up to [`CLOSE_WAIT`] for the window to go, so
    /// that a window with nothing on its way is not asked twice — the second request would drop the edits of one that waits.
    // ADR-0591 decision 7
    pub async fn close(&self, label: &str) -> CommandClose {
        let mut left = sync::lock(&self.ledger).left.subscribe();
        match self.request_close(label) {
            CloseRequest::Unknown => return CommandClose::Unknown,
            CloseRequest::Destroyed => return CommandClose::Closed,
            CloseRequest::Asked => {}
        }
        let gone =
            async { while self.owner_of(label).is_some() && left.changed().await.is_ok() {} };
        match tokio::time::timeout(CLOSE_WAIT, gone).await {
            Ok(()) => CommandClose::Closed,
            Err(_) => CommandClose::Closing,
        }
    }

    /// Asks window `label` to close — the one way for ×, Esc and every command (module head).
    pub fn request_close(&self, label: &str) -> CloseRequest {
        let (ask, second) = {
            let mut guard = sync::lock(&self.ledger);
            let ledger = &mut *guard;
            let next = ledger.asks + 1;
            let Some(entry) = ledger.by_label_mut(label) else {
                return CloseRequest::Unknown;
            };
            match entry.closing {
                Some(ask) => (ask, true),
                None => {
                    entry.closing = Some(next);
                    ledger.asks = next;
                    (next, false)
                }
            }
        };
        if second {
            self.destroy(label, ask);
            CloseRequest::Destroyed
        } else {
            self.host.ask_close(label, CloseAsk { ask });
            CloseRequest::Asked
        }
    }

    /// The page's answer to close `ask`: `close` = everything it sent is done; `false` = something failed and the window stays open with its
    /// line. An answer to a close that a show ended does nothing.
    pub fn settle_close(&self, label: &str, ask: u64, close: bool) {
        if close {
            self.destroy(label, ask);
        } else if let Some(entry) = sync::lock(&self.ledger).by_label_mut(label) {
            if entry.closing == Some(ask) {
                entry.closing = None;
            }
        }
    }

    /// Drops the entry of window `label`: it is gone.
    pub fn forget(&self, label: &str) {
        sync::lock(&self.ledger).forget(label);
    }

    /// Brings the OS title of every open window, and the name its entry holds, up to the UI language and the agent names of now. Call it after
    /// either changed, without any lock held.
    pub fn retitle_all(&self) {
        let labels: Vec<String> = sync::lock(&self.ledger)
            .entries
            .values()
            .map(|entry| entry.label.clone())
            .collect();
        for label in labels {
            self.retitle(&label);
        }
    }

    fn retitle(&self, label: &str) {
        let (host, ledger) = (Arc::clone(&self.host), Arc::clone(&self.ledger));
        let own = label.to_owned();
        self.host.retitle(
            label,
            Box::new(move || {
                let key = sync::lock(&ledger).by_label(&own)?.0.clone();
                let known = host.agent_name(key.agent());
                let mut ledger = sync::lock(&ledger);
                let entry = ledger.by_label_mut(&own)?;
                if let Some(name) = known {
                    entry.name = name;
                }
                Some((key, entry.name.clone()))
            }),
        );
    }

    fn destroy(&self, label: &str, ask: u64) {
        let ledger = Arc::clone(&self.ledger);
        let own = label.to_owned();
        self.host.destroy(
            label,
            Box::new(move || {
                let mut ledger = sync::lock(&ledger);
                let leaves = ledger
                    .by_label(&own)
                    .is_some_and(|(_, entry)| entry.closing == Some(ask));
                if leaves {
                    ledger.forget(&own);
                }
                leaves
            }),
        );
    }

    /// A tab window owns what is asked for in it; a light window passes its own owner and zoom on.
    // ADR-0591 decision 6
    fn owner_and_zoom(&self, window: Option<&str>) -> (String, i8) {
        let window = window.unwrap_or(MAIN_WINDOW_LABEL);
        if is_light_label(window) {
            if let Some((_, entry)) = sync::lock(&self.ledger).by_label(window) {
                return (entry.owner.clone(), entry.zoom_level);
            }
        }
        let owner = if is_light_label(window) {
            MAIN_WINDOW_LABEL
        } else {
            window
        };
        (owner.to_owned(), self.host.zoom_level(owner))
    }

    /// Brings the owner back when it is minimized or hidden: a window it owns would stay hidden with it, or stand alone. A failure is
    /// logged and the window comes up all the same.
    fn bring_owner(&self, owner: &str) {
        if !self.host.os_state(owner).is_some_and(out_of_sight) {
            return;
        }
        if let Err(e) = self.host.raise_owner(owner) {
            tracing::warn!(owner, error = %e, "light window: could not bring its owner back");
        }
    }
}

/// Minimized, or hidden with no first paint on its way.
fn out_of_sight(state: OsWindowState) -> bool {
    state.minimized || !(state.visible || state.awaiting_first_paint)
}

/// The show turn of one key ([`LightWindows::turn`]).
pub struct LightTurn<'a> {
    windows: &'a LightWindows,
    key: LightWindowKey,
    _turn: tokio::sync::OwnedMutexGuard<()>,
}

impl LightTurn<'_> {
    /// The label of the key's window; `None` = not open. A closing window is still open.
    pub fn label(&self) -> Option<String> {
        sync::lock(&self.windows.ledger)
            .entries
            .get(&self.key)
            .map(|entry| entry.label.clone())
    }

    /// Opens the window, or brings the open one forward where it stands — with the owner it has, whoever asks. `Err` = it could not be
    /// built and nothing is left open. `name` = [`OpenLightWindow::name`].
    ///
    /// Never call it on the main thread or block the main thread on it: the raise awaits a closure posted there.
    // ADR-0497
    pub async fn show(&self, name: &str, asker: &Asker) -> Result<LightShow, String> {
        if let Some(label) = self.keep_open() {
            if self.raise(&label, asker.focus).await {
                return Ok(LightShow {
                    shown: LightShown::Reused,
                    window: label,
                });
            }
        }
        self.open(name, asker).map(|window| LightShow {
            shown: LightShown::Opened,
            window,
        })
    }

    /// Ends a close the page has not settled yet and answers the window's label; `None` = not open. It raises nothing.
    pub fn keep_open(&self) -> Option<String> {
        sync::lock(&self.windows.ledger)
            .entries
            .get_mut(&self.key)
            .map(|entry| {
                entry.closing = None;
                entry.label.clone()
            })
    }

    /// Brings the open window `label` forward where it stands, its owner first when that is out of sight. `false` = it is gone, and its entry
    /// with it. Main thread as in [`Self::show`].
    pub async fn raise(&self, label: &str, focus: bool) -> bool {
        let windows = self.windows;
        let Some(owner) = windows.owner_of(label) else {
            return false;
        };
        windows.bring_owner(&owner);
        if focus {
            // For a page that loads before the first show; after that the window itself is asked.
            if let Some(entry) = sync::lock(&windows.ledger)
                .entries
                .values_mut()
                .find(|entry| entry.label == label)
            {
                entry.shown_with_focus = true;
            }
        }
        let ledger = Arc::clone(&windows.ledger);
        let own = label.to_owned();
        let held = Box::new(move || sync::lock(&ledger).by_label(&own).is_some());
        let raised = windows.host.raise(label, focus, held).await;
        if !raised {
            windows.forget(label);
        }
        raised
    }

    // Builds the key's window, which must not be open, and answers its label. `Err` = nothing is left open. The entry goes in before the build: the page reads its view as soon as it loads, which may be before `open` returns.
    fn open(&self, name: &str, asker: &Asker) -> Result<String, String> {
        let windows = self.windows;
        let (owner, zoom_level) = windows.owner_and_zoom(asker.window.as_deref());
        windows.bring_owner(&owner);
        let label = {
            let mut ledger = sync::lock(&windows.ledger);
            ledger.labels += 1;
            let label = light_label(ledger.labels);
            ledger.entries.insert(
                self.key.clone(),
                Entry {
                    label: label.clone(),
                    name: name.to_owned(),
                    owner: owner.clone(),
                    zoom_level,
                    closing: None,
                    built: false,
                    shown_with_focus: asker.focus,
                },
            );
            label
        };
        let request = OpenLightWindow {
            label: label.clone(),
            key: self.key.clone(),
            name: name.to_owned(),
            owner,
            anchor: asker.window.clone().zip(asker.anchor),
            zoom_level,
            focus: asker.focus,
        };
        windows
            .host
            .open(&request)
            .inspect_err(|_| windows.forget(&label))?;
        if let Some(entry) = sync::lock(&windows.ledger).by_label_mut(&label) {
            entry.built = true;
        }
        // A name or language that changed since the caller read it found no window to retitle.
        windows.retitle(&label);
        Ok(label)
    }

    /// Asks the key's window to close, if it is open ([`LightWindows::request_close`]).
    pub fn close(&self) {
        if let Some(label) = self.label() {
            self.windows.request_close(&label);
        }
    }
}

// ── Placement ──────────────────────────────────────────────────────────────────────────────

/// The logical px between what was pressed and the window.
const ANCHOR_GAP: f64 = 4.0;

/// A window's client area in physical px and its scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientFrame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

/// Where a light window goes: the top left of what is seen of it in physical px, and its logical inner size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightPlace {
    pub x: i32,
    pub y: i32,
    pub w: f64,
    pub h: f64,
}

/// The usable display `rect` lies on most; `None` = on none. A rectangle without an extent counts as one px.
fn display_under(desk: &Desk, rect: PhysicalRect) -> Option<Display> {
    desk.under(rect.x, rect.y, |_| (rect.w.max(1.0), rect.h.max(1.0)))
        .filter(|d| d.work.usable())
}

/// Where a light window, or an ordinary one that opens beside another (`WindowHost::place_beside`), of first size `size` goes, always whole in a work area; `None` = no usable monitor known, and the
/// builder's own place stands. `frame` = the window `anchor` is measured in, or the owner without one.
/// - The size grows with the zoom and is cut to the work area.
/// - It lands on the monitor that shows most of the anchor, else of `frame`: either can hang off the screens.
/// - With an anchor: right of it with the tops level; left of it when the whole width does not fit on the right; with room on neither side
///   over the middle of `frame`. The height never decides the side.
/// - Without an anchor: over the middle of `frame`.
/// - With no usable `frame` — not given or minimized (Windows reads about (-32000, -32000) and 0×0 then) — or with nothing of it or the anchor on
///   any monitor: in the middle of the primary one ([`Desk::primary`]), and both are dropped.
/// The anchor unfolds with the frame's scale, the window with its monitor's.
// ADR-0591 decision 3
pub fn place_light_window(
    anchor: Option<BlockAnchor>,
    frame: Option<ClientFrame>,
    desk: &Desk,
    size: WindowSize,
    zoom_level: i8,
) -> Option<LightPlace> {
    let frame = frame.filter(|f| f.w > 0 && f.h > 0 && f.scale.is_finite() && f.scale > 0.0);
    let asking = frame.map(|f| PhysicalRect {
        x: f64::from(f.x),
        y: f64::from(f.y),
        w: f64::from(f.w),
        h: f64::from(f.h),
    });
    let pressed = frame.zip(anchor).map(|(f, a)| Pressed {
        rect: PhysicalRect {
            x: f64::from(f.x) + a.x * f.scale,
            y: f64::from(f.y) + a.y * f.scale,
            w: a.w * f.scale,
            h: a.h * f.scale,
        },
        gap: ANCHOR_GAP * f.scale,
    });
    let seen_on = pressed
        .as_ref()
        .and_then(|p| display_under(desk, p.rect))
        .or_else(|| asking.and_then(|rect| display_under(desk, rect)));
    let (display, pressed, asking) = match seen_on {
        Some(display) => (display, pressed, asking),
        None => (desk.primary()?, None, None),
    };
    let area = display.work;
    let work = area.rect();
    let scale = area.scale;
    let zoom = zoom_factor(zoom_level);
    let (first_w, first_h) = size.logical();
    let w = (first_w * zoom * scale).min(work.w);
    let h = (first_h * zoom * scale).min(work.h);
    let beside = pressed.and_then(|Pressed { rect, gap }| {
        let right = rect.x + rect.w + gap;
        let left = rect.x - gap - w;
        if right + w <= work.x + work.w {
            Some((right, rect.y))
        } else if left >= work.x {
            Some((left, rect.y))
        } else {
            None
        }
    });
    let (x, y) = beside.unwrap_or_else(|| over_middle(asking.unwrap_or(work), (w, h)));
    Some(LightPlace {
        x: x.min(work.x + work.w - w).max(work.x).round() as i32,
        y: y.min(work.y + work.h - h).max(work.y).round() as i32,
        w: w / scale,
        h: h / scale,
    })
}

/// What was pressed, in physical px.
struct Pressed {
    rect: PhysicalRect,
    gap: f64,
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
