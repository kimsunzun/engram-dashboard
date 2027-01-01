//! The shell's command table: the declarations of every command the shell owns, in one block, and the thin bodies behind them (ADR-0155 decision 1).
//!
//! It stands above the modules whose services it calls (`crate::layout` · `crate::theme` · `crate::settings` · `crate::state` · `crate::launch_block`); none of them names it, held by `tests/pc_boundary.rs`.
//!
//! Human clicks (`#[tauri::command]` in `commands/layout.rs`) and relayed LLM calls (the inbound receiver) land on **the same apply service** (`crate::layout::apply`); this module is the second thin wrapper onto it, not a second control surface (ADR-0081 decision 3).
//!
//! ★The commands outside the layout share the block★ — `window.setTheme` · `window.getTheme` · `settings.*` · `restore.*` skip the apply service but are shell-owned names (except `settings.open`, which opens the settings slot through the apply service — ADR-0462). A second declaration block would split the registration packet, generation number and duplicate check per table (the macro also allows one block per module), so the ports carry their own services ([`ShellPorts::themes`] · [`ShellPorts::settings`] · [`ShellPorts::settings_events`] · [`ShellPorts::restore`]).
//!
//! ## ★Where the declaration diverges from the service★
//! The declaration macro's type alphabet has no `Uuid`, nested enums or recursive types:
//! - **All ids are `String`**; the handler parses them (malformed = `INVALID_ARGUMENT`).
//! - **`SlotContent` arrives as a tag + side fields `agent_id` · `assign` · `show_claude` · `show_codex` · `settings_tab`** (macro enums are fieldless); [`slot_content`] checks the combination.
//! - **`get_view` is not declared** (it returns the recursive `ViewSnapshot`), so the queries are `tab.list` · `window.list` · `slot.resolveSpatial`.
//!
//! ## ★Codes of apply failures★ — layout commands only
//! `window.*Theme` · `settings.*` · `restore.answer` get typed errors from their services and map by kind ([`theme_error`] · [`settings_error`] · [`restore_error`]; `settings.open` = an unknown tab `INVALID_ARGUMENT`, shown but not brought forward `INTERNAL`, the rest `CONFLICT`). For the apply service:
//! - **Verbs taking ids** (id version of the apply service — `tab.create` · `split.setRatio` …) get failures only as `String`. A code must not be synthesized from the text (no machine branching on `message`), so they use **the one code true for every failure**: `CONFLICT` = "cannot be applied in the current state" (`NOT_FOUND` is false for the main window refusal, `INTERNAL` for a mistyped id). The text carries the reason.
//! - **Docking verbs taking a target** (`tab.move` · `tab.dock` · `tab.detach`) map by kind from the typed target-version errors ([`dock_target_error`] · [`locate_error`]). `layout.get` has no apply failure and emits only window argument errors ([`window_arg_error`]).
//! - **Widened area · tab verbs** (`slot.*` · `layout.setSlotContent` · `tab.switch` · `tab.close` · `tab.rename`) map target-version refusals with [`target_error`]. ★A tab or area given by id that is missing stays exactly what the id version emitted (`CONFLICT` + the manager text — [`id_miss`])★; what was picked by agent or word is [`locate_error`].
//!
//! ## ★Agent-picking arguments arrive only as ids★
//! Fields marked `#[agent_ref]` (`tab_of` · `slot_of` · `assign` …): the daemon resolves names to ids before relaying and answers NOT_FOUND / CONFLICT itself without relaying (ADR-0308). So handlers see only ids there, and a non-UUID is a call that bypassed the daemon: INVALID_ARGUMENT ([`agent_arg`]). The shell does not resolve names; its display name cache is for display (ADR-0132).
// ADR-0308 (TRD §4-⑦; TRD S28 §5-3; TRD S28 §7)

use std::sync::Arc;

use engram_dashboard_command::declare_commands;

use crate::launch_block::LaunchBlocks;
use crate::layout::apply::TerminalHost;
use crate::layout::library_view::ViewStateEvents;
use crate::layout::window_ctl::WindowControl;
use crate::layout::{
    AgentSpawner, LabelSource, LayoutEvents, LayoutState, SubscriptionSync, WindowHost,
};
use crate::settings::{SettingsEvents, SettingsService};
use crate::state::restore::RestoreCoordinator;
use crate::theme::ThemeControl;

mod args;
mod docking;
mod handlers;
mod layout_rows;
mod library_verbs;
mod pick;
mod refusals;
mod restore_verbs;
mod settings_verbs;
mod show_verbs;
mod slot_verbs;
mod spawn_verb;
mod tab_verbs;
mod table;
mod terminal_verb;
mod window_verbs;

pub use table::make_table;
pub(crate) use window_verbs::show_all_reply;

// Command names reuse the ids the frontend registry already registers (`tab.create`, `slot.focus`, ...); a second spelling would
// give one action two names. Names without a frontend twin (queries, `slot.split` with the direction as an argument,
// `window.*Theme`, `split.*`) are coined here.
// `catalog_version` is bumped whenever the declarations change, including answer shapes and the vocabulary or summaries of a
// field, not only when names grow (macro contract: the `CATALOG_VERSION` item of `declare_commands!`). Not branching material
// for receivers (`CommandEnvelope::proto_ver`), and unrelated to `engram_dashboard_protocol::PROTOCOL_VERSION`.
// Generation 22: the slot kind `PresetPalette` is gone (TRD S25-preset-library §5-2 1 · ADR-0314 decision 5); the `agent.spawnInto`
//   answer gains `notices`, its refusals carry `args.reasons` / `args.agent_id` (TRD S25 step 20 · ADR-0348), and it is declared with
//   the launch deadline class (ADR-0369).
// Generation 23: the slot kind `ReferenceGraph` joins `SlotContentKind` and the row `SlotKind`, and the `layout.setSlotContent` /
//   `layout.get` summaries list it (ADR-0428).
// Generation 24: the `window.showAll` answer gains `ui` and the command declares `CONFLICT` (a UI that cannot open in this session · quitting) and `TIMEOUT` (the show job did not answer) (ADR-0443).
// Generation 25: `daemon.stop` joins the shell table (ADR-0442 decision 9).
// Generation 26: `daemon.stop` leaves the shell table (ADR-0451).
// Generation 27: the slot kind `Peers` joins `SlotContentKind` and the row `SlotKind` (ADR-0394).
// Generation 28: the slot kind `Settings` joins `SlotContentKind` and the row `SlotKind`, `layout.setSlotContent` gains
//   `settings_tab`, and `settings.open` joins the table (ADR-0462).
// Generation 29: the slot kind `Peers` leaves `SlotContentKind` and the row `SlotKind` (ADR-0060 — a saved one is unknown content).
// Generation 30: the `settings.open` answer gains `pending` (a reused window waiting for its first paint is not raised — ADR-0462).
// Generation 31: `window.unloadAll` joins (Close windows); `restore.answer` accept is CONFLICT while the UI is still opening (ADR-0460).
// Generation 32: the slot kinds `Library` · `AgentPresets` join `SlotContentKind` and the row `SlotKind`; `layout.setSlotContent` gains
//   `number`; the row gains `library` · `presets_of`; `slot.openUnique` · `slot.focusLast` · `libraryView.*` · `agentPresets.open` ·
//   `agentPresets.setCollapse` join (ADR-0428).
// Generation 33: the settings tab `agents` joins the `settings.open` · `layout.setSlotContent` summaries (ADR-0462); the
//   settings kind `id-set` joins the `settings.set` · `settings.schema` summaries (ADR-0493).
// Generation 34: `agentPresets.showBlocked` joins (the launch-block window — `crate::launch_block`).
// Generation 35: `slot.focusLast` gains `slot_id` (show exactly that area — ADR-0503 d8).
// Generation 36: the `agentPresets.showBlocked` summary names the Default slot by its new spelling (ADR-0520 decision 2).
// Generation 37: `libraryView.setLock` joins, the library view row gains `locked`, `slot.focusLast` gains `prefer_unlocked` and the
//   `libraryView.select` summary names the ⇐ source anew (ADR-0524).
// Generation 38: `libraryView.reveal` gains `preset` (show a preset in an unlocked editor in one step) and the `libraryView.setLock`
//   summary names `path` with locked=true as INVALID_ARGUMENT (ADR-0524).
// Generation 39: `libraryView.reveal` declares CONFLICT `library-locked` for `preset` into a numbered editor locked on another preset
//   while another open editor is unlocked (ADR-0524).
// Generation 40: `agent.spawnInto` gains `mode`, and `backend` is renamed `harness` — any harness id the daemon checks
//   (ADR-0441 · ADR-0448); its answer gains `runtime`, the adapter a preparing agent waits for (ADR-0475) — the same unreleased
//   generation. (Numbered 24 on the S52 branch; renumbered at the merge with master's 24–39.)
// Generation 41: the `mode` of `agent.spawnInto` also takes `Chat`, `harness.list`'s word for `StreamJson` (T-290).
// Generation 42: the settings tab `general` joins the `settings.open` · `layout.setSlotContent` summaries (ADR-0548).
// Generation 43: the `restore.status` summary names the `state_file` value `folder_unwritable` (a phone only).
// Generation 44: `slot.expand` · `slot.collapse` join; the area row and the `tab.list` row gain `expanded`; the `tab.dock` summary names the
//   refusal of a tab that one area fills (ADR-0574).
// Generation 45: `window.getZoom` · `window.setZoom` join; the `window.list` row gains `zoom_level` (ADR-0578).
// Generation 46: `window.enterFullScreen` · `window.exitFullScreen` join; the `window.list` row gains `fullscreen` (ADR-0580).
// Generation 47: the `window.getZoom` · `window.setZoom` answers gain `default_level`; their summaries and the `settings.set` one name the
//   default zoom, `zoom.default` (ADR-0589).
// Generation 48: the zoom is a percentage and no level: `window.setZoom` takes `percent`, the answers of both have `percent` · `default_percent`
//   and the `window.list` row `zoom_percent` (ADR-0596).
// Generation 49: `terminal.open` joins; the slot kind `Terminal` joins `SlotContentKind` and the row `SlotKind`, and the row gains `terminal`; the summaries
//   of `slot.close` · `slot.assignAgent` · `layout.setSlotContent` · `tab.close` · `window.close` · `restore.answer` · `slot.openUnique` ·
//   `libraryView.open` · `agentPresets.open` say that they close a terminal, and `slot.expand` takes one (ADR-0603).
// ADR-0291
// ADR-0227
// ADR-0225
// ADR-0276
// ADR-0219 (TRD §6; TRD S21-storage §10 F7; TRD S28 §4 · §7; TRD S26-window-chrome §6-1 · §6-6; TRD S21-storage §6-5; TRD S21-storage §6-5 · §6-7; TRD S21-storage §6-7; TRD S21-storage §5-4; TRD S21 usage-limit-slot §1-7; TRD S26-window-chrome §3-2 · §4-5 · §5-3; TRD S21-storage §5-6 · §5-7)
declare_commands! {
    catalog_version: 49;

    /// One tab bar entry — `name` = the visible name · `named` = whether the name was set (if false, `name` changes following the focused area's content) · `expanded` = one area fills the tab (slot.expand).
    struct TabRow {
        id: String,
        name: String,
        named: bool,
        expanded: bool,
    }

    /// The direction to split — the name states the resulting layout (`LeftRight` = left/right, `TopBottom` = top/bottom). // ADR-0140
    ///
    /// ★The spelling differs from the Tauri invoke path (`left_right`/`top_bottom`)★ — the declaration macro cannot attach serde rename,
    /// so the Rust variant name becomes the wire value as is. That the two surfaces take the same meaning in different spellings is left
    /// knowingly, and the handler does the conversion.
    enum SplitDirection {
        LeftRight,
        TopBottom,
    }

    /// What the slot holds — only `Agent` · `AgentPresets` also take an agent, only `Usage` takes `show_claude` · `show_codex`, only `Settings` takes `settings_tab`
    /// and only `Library` takes `number`. `ReferenceGraph` = the asset library's reference graph (no fields). `Settings` = the settings screen.
    /// `Library` = library number 1–4 (one area per number). `AgentPresets` = one agent's preset editor. `Terminal` = a plain terminal, which is opened
    /// with terminal.open and refused here.
    enum SlotContentKind {
        Empty,
        Agent,
        AgentList,
        Usage,
        ReferenceGraph,
        Settings,
        Library,
        AgentPresets,
        Terminal,
    }

    /// The outcome of a ratio write — `Applied` = changed · `Unchanged` = the clamped value equals the current value (no change) ·
    /// `TooSmall` = untouched (the split is not big enough to give both sides the minimum area size, or with that value some area's
    /// width · height becomes 0).
    ///
    /// The twin inside the shell is `crate::layout::types::SplitRatioOutcome` (the answer of Tauri `set_split_ratio`) — the type names
    /// differ and the variant spellings are the same (the same relation as `SplitDirection`↔`SplitDir` · a test holding them against each other guards it). The handler
    /// does the conversion.
    // ADR-0227
    enum RatioOutcome {
        Applied,
        Unchanged,
        TooSmall,
    }

    /// One split — a = left/top, b = right/bottom (ADR-0140). `ratio` = the share of side a's area.
    /// `a_slots` · `b_slots` = the slot ids in that side's subtree (tree preorder).
    // ADR-0227
    struct SplitRow {
        split_id: String,
        dir: SplitDirection,
        ratio: f64,
        a_slots: Vec<String>,
        b_slots: Vec<String>,
    }

    /// One shell setting line — value is the canonical string, is_default = no overriding value, so the default is in use.
    struct SettingRow {
        key: String,
        value: String,
        is_default: bool,
    }

    /// The shape of one shell settings key.
    struct SettingSchemaRow {
        key: String,
        kind: String,
        default: String,
        choices: Option<Vec<String>>,
        min: Option<String>,
        max: Option<String>,
        description: String,
    }

    /// One window — window_id = the same window across restarts (the value to pass as the window argument) · window = label (only within that run) · number = the visible
    /// window number (reused — not accepted as a window argument) · main = whether it is the main window · visible · minimized · maximized · fullscreen = the OS
    /// state at that moment (a window in full screen is not maximized) · focused = whether that window is the OS foreground window. A window whose OS window could not be read has all five false. zoom_percent = its zoom (window.getZoom).
    struct WindowRow {
        window_id: String,
        window: String,
        number: u32,
        main: bool,
        visible: bool,
        minimized: bool,
        maximized: bool,
        fullscreen: bool,
        focused: bool,
        zoom_percent: u32,
    }

    /// The outcome of window.close — Closed = closed the popout · HiddenAll = it is main, so instead of closing, all windows were hidden · Kept =
    /// if_empty but the window has tabs or was already closed, so it was left as is.
    enum WindowCloseOutcome {
        Closed,
        HiddenAll,
        Kept,
    }

    /// The kind of what an area holds — Unknown = content this version does not know (an area saved by a newer version). The twin inside the shell is `rows::SlotKind`.
    // ADR-0307
    enum SlotKind {
        Empty,
        Agent,
        AgentList,
        Usage,
        ReferenceGraph,
        Settings,
        Library,
        AgentPresets,
        Terminal,
        Unknown,
    }

    /// The side where the attached tab goes — it attaches to that edge of the area to attach to (or the whole tab). The twin inside the shell is `dock::DockSide` (the macro cannot
    /// carry enums outside the block, so one more with the same spelling is kept).
    // ADR-0307
    enum DockSide {
        Left,
        Right,
        Top,
        Bottom,
    }

    /// One area's row — the field meanings are in layout.get's summary. The four ids (window_id · tab · slot_id · agent_id) are included only with layout.get's
    /// ids = true — omitted fields are left out of the answer entirely (not null).
    // ADR-0307
    struct LayoutRow {
        window: String,
        window_number: u32,
        tab_index: u32,
        tab_name: String,
        tab_active: bool,
        content: SlotKind,
        agent: Option<String>,
        library: Option<u32>,
        presets_of: Option<String>,
        terminal: Option<String>,
        focused: bool,
        expanded: bool,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        window_id: Option<String>,
        tab: Option<String>,
        slot_id: Option<String>,
        agent_id: Option<String>,
    }

    /// The mode a spawned agent runs in — `Terminal` (a terminal) | `StreamJson` (structured chat) | `Chat` (`harness.list`'s word
    /// for `StreamJson`).
    // ADR-0441
    enum SpawnOutputFormat {
        Terminal,
        StreamJson,
        Chat,
    }

    /// The shell a plain terminal runs — `PowerShell` | `Cmd` (Command Prompt).
    // ADR-0603
    enum TerminalShell {
        PowerShell,
        Cmd,
    }

    /// The adapter a preparing agent waits for (`agent.spawnInto`) — the plugin id and its key in that plugin's runtime lock.
    // ADR-0475
    struct SpawnIntoRuntimeRow {
        plugin: String,
        adapter: String,
    }

    /// The slot kinds slot.focusLast finds.
    // ADR-0428
    enum FocusKind {
        Library,
        AgentPresets,
        ReferenceGraph,
    }

    /// The agent preset area's two headers.
    // ADR-0428
    enum PresetsArea {
        WorkingFolder,
        Presets,
    }

    /// One library number's view state — open = an area shows the number now · folder = the folder the list shows (null = the
    /// mounts) · selection = selected paths · selection_kinds = their kinds as the screen knows them · expanded = folders open in
    /// the tree · show_builtin = the built-in mount shows · widths = the screen's pane sizes · sort_column (kind · name · location;
    /// null = folders first, then name) · sort_descending · filter = kinds checked (empty = all) · locked = the preset the editor keeps
    /// while the selection changes (null = unlocked — it shows the selection) · can_back · can_forward = back / forward has a place.
    // ADR-0428 · ADR-0524
    struct LibraryViewRow {
        number: u32,
        open: bool,
        folder: Option<String>,
        selection: Vec<String>,
        selection_kinds: Vec<String>,
        expanded: Vec<String>,
        show_builtin: bool,
        widths: Vec<f64>,
        sort_column: Option<String>,
        sort_descending: bool,
        filter: Vec<String>,
        locked: Option<String>,
        can_back: bool,
        can_forward: bool,
    }

    /// A launch notice (`agent.spawnInto`) — something the launch left out, on purpose or because it was not found.
    /// Not a refusal: the launch went ahead. The same row as the agent block's `agent.spawn` notices (ADR-0348).
    struct LaunchNoticeRow {
        /// Fixed notice code.
        code: String,
        /// The code's arguments (keys depend on `code`).
        args: Json,
        /// 1-based line in the file it names — `null` when it names none.
        line: Option<u32>,
        /// The notice as one readable line.
        text: String,
    }

    /// How agentPresets.showBlocked ended — `Opened` = the agent's block window opened · `Reused` = it was open: its list was replaced
    /// and it came forward · `NotBlocked` = nothing blocks a launch of the agent, nothing opened · `NoWindow` = blocked, but the agent
    /// has no library preset attached (only the Default slot — built-in/presets/default.yaml — or nothing), so no window opens.
    enum BlockedOutcome {
        Opened,
        Reused,
        NotBlocked,
        NoWindow,
    }

    /// Creates one more empty tab in the window and activates it. Without name it is an auto name — it changes following that tab's focused area (for an agent, its name)
    /// (named = false in tab.list). With name it is a set name (leading/trailing whitespace is trimmed).
    /// window = window_id from window.list (the same window across restarts) or a label within the same run. Numbers are not accepted (they are
    /// reused — INVALID_ARGUMENT). A label is valid only within that run.
    #[effect(Write)]
    #[since(1)]
    "tab.create" => args TabCreateArgs {
        window: String,
        name: Option<String>,
    } -> ok TabCreateOk {
        view_id: String,
    } errors [CONFLICT];

    // ADR-0307
    /// Changes the visible tab of the window (other windows unchanged). Tab = one of view_id | tab_of (the tab holding that agent — name or id).
    /// window may be omitted (known from the tab) — if given, it must be that tab's window and is a window_id or a label within the same run (numbers are not
    /// accepted).
    /// Errors: NOT_FOUND if tab_of is in no area or that name does not exist · CONFLICT if it is up in several tabs (retry with a view_id= value of the candidates
    /// at the end of the text as view_id) · CONFLICT if there are two or more agents with that name (candidates = agent ids — retry with tab_of) ·
    /// CONFLICT for a missing view_id.
    #[effect(Write)]
    #[since(1)]
    "tab.switch" => args TabSwitchArgs {
        window: Option<String>,
        view_id: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
    } -> ok TabSwitchOk {} errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Closes the tab — if it is the window's last tab, that window closes too. Tab = one of view_id | tab_of (the tab holding that agent — name or
    /// id). window may be omitted (known from the tab) — if given, it must be that tab's window and is a window_id or a label within the same run (numbers are
    /// not accepted). A plain terminal in it that no other area shows is closed with it, unasked: its program ends unless a connected phone
    /// shows it (terminal.open).
    /// Answer = layout (the area rows of the tab now visible in that window — layout.get rows shape · no ids · an empty list if the whole window closed).
    /// Errors: NOT_FOUND if tab_of is in no area or that name does not exist · CONFLICT if it is up in several tabs (retry with a view_id= value of the candidates
    /// at the end of the text as view_id) · CONFLICT if there are two or more agents with that name (candidates = agent ids — retry with tab_of) ·
    /// CONFLICT for a missing view_id.
    #[effect(Write)]
    #[since(1)]
    "tab.close" => args TabCloseArgs {
        window: Option<String>,
        view_id: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
    } -> ok TabCloseOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Renames the tab (leading/trailing whitespace is trimmed · the window is known from the tab). Tab = one of view_id | tab_of (the tab holding that agent — name or
    /// id). Afterwards the name is fixed — even if it is the same text as the auto name now visible, it no longer follows the focused area · agent
    /// name, and there is no command that reverts to the auto name.
    /// Errors: NOT_FOUND if tab_of is in no area or that name does not exist · CONFLICT if it is up in several tabs (retry with a view_id= value of the candidates
    /// at the end of the text as view_id) · CONFLICT if there are two or more agents with that name (candidates = agent ids — retry with tab_of) ·
    /// CONFLICT for a missing view_id.
    #[effect(Write)]
    #[since(1)]
    "tab.rename" => args TabRenameArgs {
        view_id: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
        name: String,
    } -> ok TabRenameOk {} errors [NOT_FOUND, CONFLICT];

    /// The window's tab list + active tab + version. The window in the answer is that window's label. A tab's expanded = one area fills it (slot.expand).
    /// window = window_id from window.list (the same window across restarts) or a label within the same run. Numbers are not accepted (they are
    /// reused — INVALID_ARGUMENT). A label is valid only within that run.
    #[effect(Read)]
    #[since(1)]
    "tab.list" => args TabListArgs {
        window: String,
    } -> ok TabListOk {
        window: String,
        tabs: Vec<TabRow>,
        active: String,
        version: u64,
    } errors [CONFLICT];

    /// Opens a new window holding one empty tab. Answer = window (label — valid only within that run) · window_id (the same window across restarts
    /// — the value to pass as the window argument) · number (the visible window number — closed windows' numbers are reused, so it is not accepted as a window argument).
    #[effect(Write)]
    #[since(1)]
    "window.create" => args WindowCreateArgs {}
                    -> ok   WindowCreateOk { window: String, window_id: String, number: u32 }
                    errors [CONFLICT];

    /// Closes the window — a popout closes with its tabs (outcome = Closed; a plain terminal in it that no other area shows is closed too, unasked: its
    /// program ends unless a connected phone shows it), main is not closed but all windows are hidden (HiddenAll — the same as
    /// window.hideAll · window.showAll or the tray 「Show」 bring them back). With if_empty = true, window must be that window's window_id, and
    /// if tabs have come into that window or it is already closed, it is not closed (Kept — not an error). window is the same as tab.create (window_id
    /// or a label within the same run · numbers are not accepted — INVALID_ARGUMENT even with if_empty).
    #[effect(Write)]
    #[since(1)]
    "window.close" => args WindowCloseArgs {
        window: String,
        if_empty: Option<bool>,
    } -> ok WindowCloseOk {
        outcome: WindowCloseOutcome,
    } errors [CONFLICT];

    /// The windows open now. windows = all labels · details = per window window_id · label · number · whether main · OS state (in number order ·
    /// field meanings in the row shape). Window numbers reuse the smallest free number — while a closing window has not gone yet, its number does not
    /// become free (that window is not in the list). To point at a window, pass the window_id, not the number.
    #[effect(Read)]
    #[since(1)]
    "window.list" => args WindowListArgs {}
                  -> ok   WindowListOk { windows: Vec<String>, details: Vec<WindowRow> }
                  errors [CONFLICT];

    /// Minimizes the window (no-op if already minimized). A window that is not visible is CONFLICT — for a hidden window first window.raise or
    /// window.showAll; a window before its first paint shows soon. window is the same as tab.create (window_id or a label within the same run ·
    /// numbers are not accepted).
    #[effect(Write)]
    #[since(20)]
    "window.minimize" => args WindowMinimizeArgs {
        window: String,
    } -> ok WindowMinimizeOk {} errors [CONFLICT];

    /// Maximizes the window (no-op if already maximized; a window in full screen leaves it first). A window that is not visible (hidden · before its first paint) is deferred without touching the screen,
    /// and shows maximized when that window is shown — deferred = true. window is the same as tab.create (window_id or a label within the same run ·
    /// numbers are not accepted).
    #[effect(Write)]
    #[since(20)]
    "window.maximize" => args WindowMaximizeArgs {
        window: String,
    } -> ok WindowMaximizeOk {
        deferred: bool,
    } errors [CONFLICT];

    /// Restores a maximized window to its original size (no-op if not maximized · also a no-op for a visible minimized window — first window.raise; a window in full screen leaves it for its original size). A window that is not
    /// visible (hidden · before its first paint) is deferred without touching the screen, and shows at its original size when that window is shown — deferred =
    /// true. window is the same as tab.create (window_id or a label within the same run · numbers are not accepted).
    #[effect(Write)]
    #[since(20)]
    "window.unmaximize" => args WindowUnmaximizeArgs {
        window: String,
    } -> ok WindowUnmaximizeOk {
        deferred: bool,
    } errors [CONFLICT];

    /// Brings the window forward — if hidden, shows all windows (shown_all = true), if minimized restores it, raises it to the top, then requests the foreground.
    /// It does not steal: if another app is in front, it is only raised to the top with focused = false (focused is whether that window is then the OS foreground window, as is).
    /// A window before its first paint is not touched (it shows soon — pending = true). window is the same as tab.create (window_id or a label within the same
    /// run · numbers are not accepted).
    #[effect(Write)]
    #[since(20)]
    "window.raise" => args WindowRaiseArgs {
        window: String,
    } -> ok WindowRaiseOk {
        shown_all: bool,
        focused: bool,
        pending: bool,
    } errors [CONFLICT];

    // ADR-0580
    /// Lets the window cover its whole monitor, the taskbar included, and hides its title row with the tabs (no-op if it does already). It is not
    /// kept over a restart. Only for the window in front: full screen would bring any other one there, so a window behind another one, minimized,
    /// hidden or before its first paint is CONFLICT and the message says what to do first. window is the same as tab.create (window_id or a label
    /// within the same run · numbers are not accepted).
    #[effect(Write)]
    #[since(46)]
    "window.enterFullScreen" => args WindowEnterFullScreenArgs {
        window: String,
    } -> ok WindowEnterFullScreenOk {} errors [CONFLICT];

    // ADR-0580
    /// Ends full screen: the window is maximized again, or has the place and size from before (no-op if it is not in full screen). A minimized or
    /// hidden window in full screen is CONFLICT — first window.raise or window.showAll; it comes back in full screen. A window that was maximized
    /// before may come to the front when it leaves. window is the same as tab.create (window_id or a label within the same run · numbers are not
    /// accepted).
    #[effect(Write)]
    #[since(46)]
    "window.exitFullScreen" => args WindowExitFullScreenArgs {
        window: String,
    } -> ok WindowExitFullScreenOk {} errors [CONFLICT];

    /// Hides all windows (to the tray — the same as closing main). To bring them back, window.showAll or window.raise.
    #[effect(Write)]
    #[since(20)]
    "window.hideAll" => args WindowHideAllArgs {} -> ok WindowHideAllOk {} errors [];

    /// Shows all hidden windows — without stealing focus (if another app is in front, it only shows them). Windows before their first paint are skipped (they show
    /// by themselves soon). focused = whether main is then the OS foreground window. ui = shown · building — ui=building → the UI is being built; call again.
    /// With no UI open, this opens it. Until then window.create and the actions on one window (minimize · maximize · unmaximize · raise · enterFullScreen · exitFullScreen) refuse; window.close
    /// still removes a saved popout from the layout (on main there is nothing to hide), window.hideAll does nothing, and reads such as window.list answer from the layout model.
    /// CONFLICT with args.ui=failed → the UI cannot open in this app session; a person must restart Engram. CONFLICT without args → Engram is quitting.
    /// TIMEOUT → the show did not answer in time and may still run; call again.
    #[effect(Write)]
    #[since(20)]
    "window.showAll" => args WindowShowAllArgs {} -> ok WindowShowAllOk {
        focused: bool,
        ui: String,
    } errors [CONFLICT, TIMEOUT];

    // ADR-0460
    /// Closes every Engram window and frees their memory, while the tray, the daemon and the agents keep running. The layout is kept: window.showAll
    /// opens the same windows again. state = unloading (the windows are closing — this call started it, or closed what was left) · absent (no UI is open).
    /// What a window holds only on screen (an unsent draft) is lost, as on quit.
    /// CONFLICT → nothing was closed: the crash copy's restore question is unanswered (restore.status · restore.answer) · the UI is still opening ·
    /// the UI cannot open in this app session · Engram is quitting. TIMEOUT → the close did not answer in time and may still run; call again.
    #[effect(Write)]
    #[since(31)]
    "window.unloadAll" => args WindowUnloadAllArgs {} -> ok WindowUnloadAllOk {
        state: String,
    } errors [CONFLICT, TIMEOUT];

    // ADR-0265
    /// Reads one window's theme. window = window_id from window.list (the same window across restarts) or a label within the same run —
    /// numbers are not accepted (they are reused — INVALID_ARGUMENT).
    /// theme = the theme set for that window only (dark · light · e-ink) — null means not set, following the global theme (settings'
    /// theme.default). effective = the theme painted on that window now (theme.default if theme is null).
    /// A missing window = CONFLICT.
    #[effect(Read)]
    #[since(14)]
    "window.getTheme" => args WindowGetThemeArgs {
        window: String,
    } -> ok WindowGetThemeOk {
        theme: Option<String>,
        effective: String,
    } errors [CONFLICT];

    // ADR-0265
    /// Sets a theme for one window only — theme = dark · light · e-ink (case-insensitive), or null (clears that window's theme so it follows the global
    /// theme.default). Omitting the theme field is INVALID_ARGUMENT — to clear, give null. window is the same as
    /// window.getTheme (window_id or a label within the same run · numbers are not accepted).
    /// It is saved with that window in the screen state and survives restarts (it vanishes with the window when closed · a run where restore.status's saves is false
    /// does not save) and sends the new theme to that window — slots are not remounted (the conversation stays). To change all windows
    /// at once, settings.set theme.default.
    /// Answer = theme · effective after the write (the same shape as window.getTheme) — success means it was sent to that window, not that the painting was
    /// confirmed (a window not up yet receives it when it comes up). A missing window = CONFLICT · an unknown theme = INVALID_ARGUMENT · set but
    /// could not be sent to that window = INTERNAL (the value remains and window.getTheme answers the new value).
    #[effect(Write)]
    #[since(14)]
    "window.setTheme" => args WindowSetThemeArgs {
        window: String,
        theme: Option<Option<String>>,
    } -> ok WindowSetThemeOk {
        theme: Option<String>,
        effective: String,
    } errors [CONFLICT];

    // ADR-0578 · ADR-0589 · ADR-0596
    /// Reads the zoom of one window's page. percent = one of the zoom steps 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500;
    /// default_percent = the default zoom (the setting zoom.default). window is the same as window.getTheme (window_id or a label within the same run · numbers
    /// are not accepted). A missing window = CONFLICT.
    #[effect(Read)]
    #[since(45)]
    "window.getZoom" => args WindowGetZoomArgs {
        window: String,
    } -> ok WindowGetZoomOk {
        percent: u32,
        default_percent: u32,
    } errors [CONFLICT];

    // ADR-0578 · ADR-0589 · ADR-0596
    /// Makes everything in one window larger or smaller, terminals and the title row included — percent as in window.getZoom (its default_percent = back to the default zoom); one
    /// that is no zoom step becomes the nearest step, one out of range the nearest end. The window keeps its size, but grows if it is too small for its title row at that zoom. The
    /// terminals it shows get fewer or more columns and rows. It is saved with that window and survives restarts; a window made from one of its
    /// tabs or areas starts with the same zoom, any other new window at the default zoom. window is the same as window.getTheme (window_id or a label within the
    /// same run · numbers are not accepted).
    /// Answer = percent · default_percent after the write (a window not up yet receives it when it comes up). A missing window = CONFLICT.
    #[effect(Write)]
    #[since(45)]
    "window.setZoom" => args WindowSetZoomArgs {
        window: String,
        percent: i32,
    } -> ok WindowSetZoomOk {
        percent: u32,
        default_percent: u32,
    } errors [CONFLICT];

    // ADR-0307
    /// Splits an area in two — dir = LeftRight (two areas left/right) · TopBottom (two areas top/bottom). Area = one of slot_id (if view_id is given too, it must be an area of that
    /// tab) | slot_of (the area holding that agent — name or id) | at (a spatial word — in window's visible tab · main if window
    /// is omitted). at = top-left · top-right · bottom-left · bottom-right (that corner area) · left · right · up ·
    /// down (that neighbor of the focused area). window is used only with at and is a window_id or a label within the same run (numbers are not accepted).
    /// Answer = slot_id (the newly created area) · layout (the area rows of that tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id.
    #[effect(Write)]
    #[since(1)]
    "slot.split" => args SlotSplitArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        dir: SplitDirection,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotSplitOk {
        slot_id: String,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Closes an area (a sibling inherits its place). An agent in it goes on; a plain terminal that no other area shows is closed with it, unasked: its
    /// program ends unless a connected phone shows it (terminal.open). Area = one of slot_id (if view_id is given too, it must be an area of that tab) | slot_of (the area
    /// holding that agent — name or id) | at (a spatial word — in window's visible tab · main if window is omitted). at =
    /// top-left · top-right · bottom-left · bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area).
    /// window is used only with at and is a window_id or a label within the same run (numbers are not accepted).
    /// Answer = layout (the remaining area rows of that tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id.
    #[effect(Write)]
    #[since(1)]
    "slot.close" => args SlotCloseArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotCloseOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0227
    // ADR-0140
    /// Sets the ratio of one split (divider). ratio = the share of side a's (left/top) area — the share within the region that split divides, not the whole
    /// window, and if side a has several areas, the share of that whole group. With 0.3, the left (the top for a top/bottom
    /// split) gets 30% of that region. split_id comes from split.list.
    /// An out-of-range value is not an error: the shell clamps it to 0.01~0.99, and if it knows the window's size, clamps once more so each side is at least
    /// the screen's minimum area size, then applies that value and returns it as the answer's ratio.
    /// outcome — Applied = changed · Unchanged = the value clamped that way equals the current value, so nothing changed ·
    /// TooSmall = untouched because the split is too small (or that value would make some area vanish). If not Applied,
    /// ratio is the current untouched value.
    #[effect(Write)]
    #[since(8)]
    "split.setRatio" => args SplitSetRatioArgs {
        view_id: String,
        split_id: String,
        ratio: f64,
    } -> ok SplitSetRatioOk {
        ratio: f64,
        outcome: RatioOutcome,
    } errors [CONFLICT];

    // ADR-0227
    // ADR-0140
    /// All splits (dividers) of that tab — in tree preorder. Row = split_id · dir (LeftRight = left/right, TopBottom = top/bottom) ·
    /// ratio (= the share of side a's (left/top) area — the share within the region that split divides, not the whole window, and if side a has several
    /// areas, the share of that whole group) · a_slots (slot ids on side a = left/top) · b_slots (b = right/bottom side).
    /// The split separating slots x and y is the row where x is in one side's list and y in the other (there is only one).
    /// Nesting is read as list inclusion — if a row's a_slots · b_slots all fall into one side's list of another row, that row
    /// is a split that divides that side's region again.
    /// To change a ratio, call split.setRatio with that split_id.
    #[effect(Read)]
    #[since(8)]
    "split.list" => args SplitListArgs {
        view_id: String,
    } -> ok SplitListOk {
        splits: Vec<SplitRow>,
    } errors [CONFLICT];

    // ★A known transitional split — the same id **takes and gives** different things on the two surfaces★: the frontend registry also
    //   has `slot.popout` (`src/commands/slotCommands.ts`). Takes — that side has no destination argument, so it is **always a new
    //   window** (it uses only the focused coordinates), while here `to_window` also picks an existing window. Gives — that side gives
    //   `{window, tab, window_id, number}`, here `{window, new_view_id, window_id, number}`. Do not fix only one side — the join is the job of the follow-up step that retires
    //   the frontend's own registry (the screen-side registration), and changing one side now only grows what that step
    //   has to move. The other side carries the same memo.
    // ADR-0307
    /// Moves an area's content into a new tab of another window (the original area closes) — without to_window it opens a new window. It moves only one area — for a whole tab,
    /// tab.detach.
    /// to_window = window_id from window.list (the same window across restarts) or a label within the same run. Numbers are not accepted (they are
    /// reused — INVALID_ARGUMENT). A label is valid only within that run.
    /// Area = one of slot_id (if view_id is given too, it must be an area of that tab) | slot_of (the area holding that agent — name or id) | at (a spatial
    /// word — in window's visible tab · main if window is omitted). at = top-left · top-right · bottom-left ·
    /// bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area). window is used only with at and has the same
    /// form as to_window.
    /// Answer = window · window_id · number of the window it moved to (the same meaning as window.create — for an existing window, that window's) + new_view_id
    /// (the tab created in that window) + layout (the area rows of the original tab · the new tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id · to_window.
    #[effect(Write)]
    #[since(2)]
    "slot.popout" => args SlotPopoutArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        to_window: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotPopoutOk {
        window: String,
        new_view_id: String,
        window_id: String,
        number: u32,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Moves the focus to that area (output routing does not change). The visible tab does not change — to show that tab, first tab.switch tab_of.
    /// Answer = layout (the area rows of that tab — layout.get rows shape · no ids).
    /// Area = slot_id (if view_id is given too, it must be an area of that tab) |
    /// slot_of (the area holding that agent — name or id) | at (a spatial word — in window's visible tab · main if window is omitted), one of them.
    /// at = top-left · top-right · bottom-left · bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area).
    /// window is used only with at and is a window_id or a label within the same run (numbers are not accepted).
    /// Errors: NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id.
    #[effect(Write)]
    #[since(1)]
    "slot.focus" => args SlotFocusArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotFocusOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0574
    /// Lets that area fill its tab, with the focus on it; the tab's other areas are hidden and keep running. Only an area with an agent, a plain
    /// terminal or nothing (else CONFLICT). In a tab with one area nothing changes. It ends with slot.collapse, a split, the close of any area of the tab, the
    /// focus on another area, content put into another area, content other than an agent, a terminal or Empty put into this one, or settings.open when it
    /// shows a settings area of the tab. The visible tab does not change.
    /// Answer = layout (the area rows of that tab — layout.get rows shape · no ids · expanded = the area that fills it).
    /// Area = slot_id (if view_id is given too, it must be an area of that tab) |
    /// slot_of (the area holding that agent — name or id) | at (a spatial word — in window's visible tab · main if window is omitted), one of them.
    /// at = top-left · top-right · bottom-left · bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area).
    /// window is used only with at and is a window_id or a label within the same run (numbers are not accepted).
    /// Errors: CONFLICT for an area that cannot fill its tab · NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id.
    #[effect(Write)]
    #[since(44)]
    "slot.expand" => args SlotExpandArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotExpandOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0574
    /// Shows every area of that area's tab again — any area of the tab names it, hidden or not. Nothing changes when none fills the tab. The
    /// focus stays. Answer = layout (the area rows of that tab — layout.get rows shape · no ids).
    /// Area = slot_id (if view_id is given too, it must be an area of that tab) |
    /// slot_of (the area holding that agent — name or id) | at (a spatial word — in window's visible tab · main if window is omitted), one of them.
    /// at = top-left · top-right · bottom-left · bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area).
    /// window is used only with at and is a window_id or a label within the same run (numbers are not accepted).
    /// Errors: NOT_FOUND if slot_of is in no area or that name does not exist · or if the word picks no area · CONFLICT if slot_of is up in several
    /// areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more agents with that name
    /// (candidates = agent ids — retry with slot_of) · CONFLICT for a missing slot_id · view_id.
    #[effect(Write)]
    #[since(44)]
    "slot.collapse" => args SlotCollapseArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotCollapseOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Attaches an already living agent to that area (does not start a new one — to start one, agent.spawnInto). It takes the place of what is there: a
    /// plain terminal that no other area shows is closed, unasked, and its program ends unless a connected phone shows it. The agent to attach = one of assign (name
    /// or id) | agent_id (id) — if not in the daemon roster, NOT_FOUND and nothing changes.
    /// Area = one of slot_id (if view_id is given too, it must be an area of that tab) | slot_of (the area holding that agent — name or id) | at (a spatial
    /// word — in window's visible tab · main if window is omitted). at = top-left · top-right · bottom-left ·
    /// bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area). window is used only with at and is a window_id or
    /// a label within the same run (numbers are not accepted).
    /// Answer = layout (the area rows of that tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if an agent (slot_of · assign · agent_id) is not in the daemon roster or slot_of is in no area · or if the word picks no area
    /// · CONFLICT if slot_of is up in several areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more
    /// agents with that name (candidates = agent ids — retry with that argument (slot_of · assign)) · for a missing slot_id · view_id,
    /// CONFLICT.
    #[effect(Write)]
    #[since(1)]
    "slot.assignAgent" => args SlotAssignAgentArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        agent_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
        #[agent_ref]
        assign: Option<String>,
    } -> ok SlotAssignAgentOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Changes what an area shows (content = Empty · Agent · AgentList · Usage · ReferenceGraph · Settings · Library · AgentPresets; for a Terminal
    /// use terminal.open). A terminal ends with its last area unless a connected phone shows it. Only with content=Agent or
    /// AgentPresets give one of assign (name or id) | agent_id (id) — if not in the daemon roster, NOT_FOUND and nothing changes. Only with content=Library give
    /// number (1–4) — CONFLICT if another area shows that number (libraryView.open focuses it). Only with content=Usage can show_claude · show_codex (which to show) be given
    /// — an omitted field keeps the current value if that area is already Usage, otherwise true. Only with content=Settings can
    /// settings_tab (general · pc_connection · agents) be given — omitted = pc_connection. To open settings, settings.open (reuses the first settings area, main window first).
    /// Area = one of slot_id (if view_id is given too, it must be an area of that tab) | slot_of (the area holding that agent — name or id) | at (a spatial
    /// word — in window's visible tab · main if window is omitted). at = top-left · top-right · bottom-left ·
    /// bottom-right (that corner area) · left · right · up · down (that neighbor of the focused area). window is used only with at and is a window_id or
    /// a label within the same run (numbers are not accepted).
    /// Answer = layout (the area rows of that tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if an agent (slot_of · assign · agent_id) is not in the daemon roster or slot_of is in no area · or if the word picks no area
    /// · CONFLICT if slot_of is up in several areas (retry with a slot_id= value of the candidates at the end of the text as slot_id) · CONFLICT if there are two or more
    /// agents with that name (candidates = agent ids — retry with that argument (slot_of · assign)) · for a missing slot_id · view_id,
    /// CONFLICT.
    #[effect(Write)]
    #[since(1)]
    "layout.setSlotContent" => args LayoutSetSlotContentArgs {
        view_id: Option<String>,
        slot_id: Option<String>,
        content: SlotContentKind,
        #[agent_ref]
        agent_id: Option<String>,
        show_claude: Option<bool>,
        show_codex: Option<bool>,
        settings_tab: Option<String>,
        number: Option<u32>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
        #[agent_ref]
        assign: Option<String>,
    } -> ok LayoutSetSlotContentOk {
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Spawns an agent and places it (no place = new tab). Answer: agent_id · layout · notices (agent.spawn rows).
    /// Blocked: CONFLICT + args.reasons, nothing created. INTERNAL + args.agent_id (+ args.reasons): created asleep,
    /// unplaced — fix reasons, agent.spawn --target it, then layout.setSlotContent --assign it; don't respawn.
    /// Placement failed: CONFLICT + args.agent_id (running) + args.notices when any.
    /// Starts a new agent and places it there (spawn + a new tab if needed + slot assignment).
    /// Without view_id it creates a new tab and puts it there — in that case slot_id cannot be given. With at (spatial words top-left · top-right ·
    /// bottom-left · bottom-right · left · right · up · down) it goes into the empty area that word picks in window's visible tab —
    /// cannot be given with view_id · slot_id; NOT_FOUND if it picks nothing · CONFLICT if not empty (both refused before spawn).
    /// harness = a harness id (harness.list; any case) — an id the daemon does not accept is refused before spawn, and if
    /// omitted the daemon refuses (there is no default). mode = Terminal | StreamJson (Chat = the same) — omitted = the harness's default.
    /// window = window_id or a label within the same run (numbers are not accepted) — if omitted, the window of that tab when view_id is given, otherwise main.
    /// If view_id is not a tab of window, CONFLICT before spawn.
    /// Answer = agent_id · layout (the area rows of the tab it was placed in — layout.get rows shape · no ids) · notices (the same set comes
    /// only once per agent · [] if none) · runtime (the adapter it waits for when it is preparing — it starts once that is installed,
    /// runtime.status shows the progress; null when it started).
    // ADR-0348
    // ADR-0369
    #[effect(Write)]
    #[since(1)]
    #[deadline(Launch)]
    "agent.spawnInto" => args AgentSpawnIntoArgs {
        window: Option<String>,
        cwd: String,
        view_id: Option<String>,
        slot_id: Option<String>,
        harness: Option<String>,
        mode: Option<SpawnOutputFormat>,
        at: Option<String>,
    } -> ok AgentSpawnIntoOk {
        agent_id: String,
        layout: Vec<LayoutRow>,
        notices: Vec<LaunchNoticeRow>,
        runtime: Option<SpawnIntoRuntimeRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0603
    /// Opens a plain terminal in an empty area: shell = PowerShell | Cmd (Command Prompt), in the folder cwd (omitted = the user's home). Or, with
    /// terminal = an id of terminal.list, shows one that is open already, as it is — then no shell and no cwd; one that no area shows any more is found
    /// this way. A terminal is no agent: no name, no mail, not in agent.list. No command reads its screen or types into it — to run something and read
    /// the output, use your own shell.
    /// It lives as long as an area shows it: closing or emptying its last area, its tab or its popout, or putting something else there, ends its program,
    /// unasked, unless a connected phone shows it. Moving, docking or popping out the area does not. terminal.close ends it by its id.
    /// Place: with at (spatial words top-left · top-right · bottom-left · bottom-right · left · right · up · down) the area that word picks in window's visible
    /// tab; with view_id its slot_id, or the first empty area of that tab; with neither a new tab. window = window_id or a label within the same run
    /// (numbers are not accepted) — omitted = the window of view_id's tab, else main. at cannot be given with view_id · slot_id, nor slot_id without view_id.
    /// Answer = terminal (its id) · layout (the area rows of its tab — layout.get rows shape · no ids) · failed (why its shell did not start — the area
    /// shows it; null when it runs).
    /// Errors: NOT_FOUND if at picks no area · CONFLICT if the area is not empty, for a missing view_id · slot_id · window or a terminal that is not open,
    /// and when the daemon refuses (no such shell on this PC · its limit of terminals · not connected): nothing was opened. CONFLICT that names the terminal:
    /// the area was taken meanwhile or no answer came; a new one is closed again, one that was open runs on and may count
    /// as shown on this PC until it is closed here, so a phone's close does not end it (terminal.close does).
    #[effect(Write)]
    #[since(49)]
    #[deadline(Launch)]
    "terminal.open" => args TerminalOpenArgs {
        shell: Option<TerminalShell>,
        cwd: Option<String>,
        terminal: Option<String>,
        window: Option<String>,
        view_id: Option<String>,
        slot_id: Option<String>,
        at: Option<String>,
    } -> ok TerminalOpenOk {
        terminal: String,
        layout: Vec<LayoutRow>,
        failed: Option<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// Resolves a spatial/direction word (top-left · right · up …) into a slot id. Without view_id the target is that window's active tab,
    /// and without window too it is the main window. If there is no slot in that direction, slot_id is null. window is the same as tab.create
    /// (window_id or a label within the same run · numbers are not accepted).
    #[effect(Read)]
    #[since(1)]
    "slot.resolveSpatial" => args SlotResolveSpatialArgs {
        token: String,
        window: Option<String>,
        view_id: Option<String>,
    } -> ok SlotResolveSpatialOk {
        slot_id: Option<String>,
    } errors [CONFLICT];

    // ADR-0265
    /// Reads shell settings. key = an exact key (theme.default) or a prefix ending with a dot (chat.style.) — omitted means all.
    /// value is always the canonical string. is_default = no overriding value, so the default is in use.
    /// rev = a number going up by 1 on every write that actually changed a value (0 when the shell starts). NOT_FOUND if no key matches.
    /// Which keys exist and what they accept is in settings.schema.
    #[effect(Read)]
    #[since(10)]
    "settings.get" => args SettingsGetArgs {
        key: Option<String>,
    } -> ok SettingsGetOk {
        rev: u64,
        items: Vec<SettingRow>,
    } errors [NOT_FOUND];

    /// Writes a value to one shell settings key — it stays on disk and survives restarts. Prefixes are not accepted.
    /// value is one string and the accepted format follows settings.schema's kind: choice = a choice word (case-
    /// insensitive) · css-length = a number + a unit that key accepts (px, rem, em — each unit has its own range) · css-number = a unitless number ·
    /// id-set = a comma-separated list of that key's ids (settings.schema choices — case-insensitive, order and repeats do not matter, "" = none — the only kind that takes an empty value).
    /// The value in the answer is the canonical form (E-INK → e-ink, 15.0PX → 15px, mount-remove,detach-default → detach-default,mount-remove).
    /// If it already has that value, changed=false with no rev · notice (if the file has it written differently from that value, only the file
    /// is corrected). Giving a value equal to the default removes the override.
    /// Changing theme.default switches every window without a per-window theme to that theme right away. Changing zoom.default moves every window
    /// that stands at the old default zoom to the new one right away.
    /// Unknown key = NOT_FOUND · format · range violation = INVALID_ARGUMENT (the expected format in the text) · an id-set value with an id the key does
    /// not list = INVALID_ARGUMENT with args key · unknown (the first 10 of those ids, each cut to 64 characters) · unknown_count (distinct unknown ids, case-insensitive) · known (the key's ids),
    /// nothing written — an unknown id is reported before an empty item · if the settings file was written by a newer
    /// version than this app, CONFLICT (the file is not overwritten · the value is unchanged — retrying gives the same until that file changes · but
    /// a call that does not change the effective value succeeds with changed=false even then) · if the settings file cannot be read right now, CONFLICT (the value is
    /// unchanged — usually a briefly held lock, so retrying a bit later works) · if it could not be written to disk, INTERNAL (the value is unchanged).
    #[effect(Write)]
    #[since(10)]
    "settings.set" => args SettingsSetArgs {
        key: String,
        value: String,
    } -> ok SettingsSetOk {
        rev: u64,
        key: String,
        value: String,
        changed: bool,
    } errors [NOT_FOUND, CONFLICT];

    /// Resets one key, or every key a prefix ending with a dot covers, to the default — key is required (there is no full reset).
    /// reset in the answer = every key that selector covered (all at the default after the call). If all are already default, rev stays (the
    /// remaining entries of those keys in the file are removed). NOT_FOUND if no key matches. CONFLICT if the settings file was written by a newer version than this app ·
    /// CONFLICT if it cannot be read right now (retrying a bit later usually works) · INTERNAL if it could not be written to disk (the same as
    /// settings.set — a call where all are already default succeeds with rev unchanged even for a newer version's file).
    #[effect(Write)]
    #[since(10)]
    "settings.reset" => args SettingsResetArgs {
        key: String,
    } -> ok SettingsResetOk {
        rev: u64,
        reset: Vec<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// The shape of shell settings keys — kind (choice · css-length · css-number · id-set) · default · choices (choice = the values · id-set = the ids) ·
    /// min · max (both ends inclusive · for css-length one value per accepted unit joined with ", " — "8px, 0.5rem, 0.5em") ·
    /// description. key is the same as settings.get.
    #[effect(Read)]
    #[since(10)]
    "settings.schema" => args SettingsSchemaArgs {
        key: Option<String>,
    } -> ok SettingsSchemaOk {
        items: Vec<SettingSchemaRow>,
    } errors [NOT_FOUND];

    // ADR-0462 · ADR-0447
    /// Opens the settings screen on tab (general · pc_connection · agents). It reuses the first settings area (main window first) if there is one: sets its
    /// tab, shows its layout tab and brings its window forward — omitting tab keeps the tab it shows. Otherwise it opens a new
    /// window with one tab holding one settings area (omitted tab = pc_connection).
    /// Answer = window · window_id · number (the window it is in — same meaning as window.create) · view_id · slot_id ·
    /// reused (true = an existing area) · pending (true = that area's window was before its first paint, so it was not brought
    /// forward — it shows soon, as window.raise pending; false for a new window) · layout (that tab's area rows — layout.get rows shape · no ids).
    /// Errors: INVALID_ARGUMENT for an unknown tab (the text lists the tabs) · CONFLICT while the UI is not open (started to the tray,
    /// or its build failed) — nothing changed; open it with window.showAll, then retry · CONFLICT if the new window could not be built · INTERNAL
    /// if the settings tab is shown but its window could not be brought forward (the text names the window; the tab stays shown).
    #[effect(Write)]
    #[since(28)]
    "settings.open" => args SettingsOpenArgs {
        tab: Option<String>,
    } -> ok SettingsOpenOk {
        window: String,
        window_id: String,
        number: u32,
        view_id: String,
        slot_id: String,
        reused: bool,
        pending: bool,
        layout: Vec<LayoutRow>,
    } errors [CONFLICT];

    /// Reads the 「restore the previous screen?」 state after an abnormal exit — look at this before calling a window command for the first time (and when the held label · view_id
    /// do not match). crash_copy = none (no copy to ask about) · awaiting (waiting for an answer — before other window commands,
    /// give the answer the owner decided with restore.answer) · answered (already answered in this run).
    /// The next four have values only when awaiting, otherwise null — saved_at_ms = when the copy was written (Unix milliseconds) ·
    /// windows = the copy's window count (main + popouts) · tabs = the sum of those windows' tab counts · durable = the same value as
    /// saves meanwhile (true means it tries to attach the answer to disk and remove the copy — whether it actually attached is restore.answer's durable ·
    /// false means even when answered, the screen stays on disk after a crash and the next start asks again).
    /// The next two always have values regardless of crash_copy and stay the same for this whole run (even after answering).
    /// saves = whether this run saves the screen state — true = not a guard: it tries to start the writer (starting · writing success is
    /// not guaranteed) · false = a guard: it saves no screen state at all and the next start decides again (state_file is
    /// unreadable · newer, or it is ok but a crash copy that should have been captured could not be).
    /// state_file = how state.json was read at start: ok (read or absent — whether it saves is told by saves) ·
    /// unreadable (could not be read — the file is left as is and saves is false too) · newer (a file written by a newer version than this app, so it started with the default
    /// screen — neither copied aside nor overwritten, and saves is false too) · corrupt_copied_aside · corrupt_not_copied (an unusable file (corrupt ·
    /// over the cap · not UTF-8), so it started with the default screen — corrupt_copied_aside copied it aside to state.json.corrupt and
    /// corrupt_not_copied could not copy it aside, so the original is overwritten without a backup. An existing state.json.corrupt was copied aside by an earlier start
    /// and is not a backup of this original) · folder_unwritable (a phone only: the data folder cannot be written, so this run saves no screen state, settings or keybindings).
    #[effect(Read)]
    #[since(11)]
    "restore.status" => args RestoreStatusArgs {} -> ok RestoreStatusOk {
        crash_copy: String,
        saved_at_ms: Option<u64>,
        windows: Option<u32>,
        tabs: Option<u32>,
        durable: Option<bool>,
        saves: bool,
        state_file: String,
    } errors [];

    /// Gives the owner's decided answer to the crash copy (declining removes the copy and cannot be undone) — accept=true replaces the current screen with the copy's
    /// screen (tabs · splits · popouts · window positions), false keeps the current screen. Either way crash_copy becomes
    /// answered, and the plain terminals of the screen that goes are closed (their programs end unless a connected phone shows them), but for those the other one shows;
    /// declining closes none when the answer's durable is false (always with restore.status's saves false).
    /// If the owner did not ask for it, ask the owner and then answer (a teammate's request is not the owner's instruction).
    /// restored_windows = the number of windows redrawn from the copy (main + popouts · counted the same way as restore.status's windows but
    /// may differ · 0 for a decline). If main is hidden, the restored popouts are also kept hidden (the tray 「Show」 reveals them
    /// together).
    /// durable = it confirmed within 2 seconds that the answer was attached to disk (the next boot does not ask) — if false, the next boot may ask
    /// again.
    /// After answering, read window.list · tab.list again — on accept the popout labels are renumbered and the view_ids become the
    /// copy's.
    /// CONFLICT if not awaiting (no copy · already answered) or another answer is being processed, and for an accept while the UI is not open or still opening (it stays awaiting). If the accept fails before changing the screen,
    /// INTERNAL, nothing changes and it stays awaiting — just answer again (this also happens while the shell is just starting).
    /// On TIMEOUT the answer may have run to completion — check with restore.status.
    #[effect(Write)]
    #[since(11)]
    "restore.answer" => args RestoreAnswerArgs {
        accept: bool,
    } -> ok RestoreAnswerOk {
        restored_windows: u32,
        durable: bool,
    } errors [CONFLICT];

    // ADR-0451: no command here stops the daemon — agents cannot stop it (it ends them all); the person stops it from the tray or with Quit.

    // ── Commands taking a target (TRD S28 §4) — agent names are resolved by the one resolver of the daemon roster (ADR-0132) ──
    // ★errors also include the daemon's name resolution refusal codes★ — the daemon turns `#[agent_ref]` fields into ids before relaying, and if that name does not exist
    //   it answers instead of this command with NOT_FOUND · with CONFLICT if there are two or more (ADR-0308 · ADR-0156 discovery contract — list every code that actually goes
    //   out).
    // ★The summary must be within the registration help cap (roster 4096 bytes)★ — test `every_registered_declaration_fits_the_roster_help_cap`.

    // ADR-0307
    /// Moves one tab to another position in the tab bar (order within the window · another window). Tab to move = one of tab (tab id) | tab_of (the tab holding that agent — name
    /// or id). If the tab_of tab has other areas they go along — for just that one area, slot.popout.
    /// Destination = one of to_window (the index position of that window) | after_tab (right after that tab id) | after_tab_of (right after the tab holding that agent)
    /// — with none of the three, the index position of the current window. index only with to_window and then (from 0 · omitted or overflowing means the end · required when none of the three
    /// is given). to_window = a window_id or a label within the same run (numbers are not accepted). The window argument is INVALID_ARGUMENT (the destination is
    /// to_window).
    /// The visible tab · focus do not change — except that a window whose visible tab left shows a neighboring tab (a new empty tab if main empties).
    /// Answer = changed (false at the same position) · window · window_id · number (the window it landed in) · tab · tab_index (that tab · tab bar position) ·
    /// layout (the area rows of the changed tab — layout.get rows shape · no ids).
    /// Errors: NOT_FOUND if the agent is in no area or that name does not exist · CONFLICT if it is in several tabs or the name matches two or more — call again with the candidates
    /// at the end of the text (tab= value → tab · after_tab= value → after_tab, agent id → tab_of · after_tab_of).
    /// INVALID_ARGUMENT if after_tab(_of) is the tab being moved.
    #[effect(Write)]
    #[since(21)]
    "tab.move" => args TabMoveArgs {
        tab: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
        to_window: Option<String>,
        after_tab: Option<String>,
        #[agent_ref]
        after_tab_of: Option<String>,
        index: Option<u32>,
        window: Option<String>,
    } -> ok TabMoveOk {
        changed: bool,
        window: String,
        window_id: String,
        number: u32,
        tab: String,
        tab_index: Option<u32>,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Attaches one tab beside an area of another tab (a split) — the moved tab's areas go into that tab and the moved tab disappears. Tab to move =
    /// tab | tab_of (the same as tab.move). If the tab_of tab has other areas they go along — for just that one area, slot.popout.
    /// Area to attach to = one of beside_slot (area id) | beside (the area holding that agent) | beside_at (a spatial word — in window's visible tab · main if window
    /// is omitted). beside_at's left · right · up · down = that neighbor of the focused area · top-left · top-right · bottom-left
    /// · bottom-right = that corner area. window is used only with beside_at and is a window_id or a label within the same run (numbers are not accepted).
    /// side = the side where the moved tab goes (Left · Right · Top · Bottom). whole = true means the outer edge of the whole tab holding that area. share = the attaching side's
    /// share (0.01~0.5) — omitted means the share measured by the mouse formula (0.5 if the size is unknown · may differ slightly from the mouse when the source window is maximized).
    /// Visible tab · focus · answer are the same as tab.move (tab = the surviving tab at the attach point) — except that attaching the visible tab within the same window shows
    /// the tab at the attach point.
    /// Errors are the same as tab.move — CONFLICT if beside is in several areas (beside_slot= value of the candidates → beside_slot) · INVALID_ARGUMENT if the area to attach to
    /// is inside the tab being moved · NOT_FOUND if the word picks no area · CONFLICT if one area fills the tab to attach to (slot.collapse it first).
    #[effect(Write)]
    #[since(21)]
    "tab.dock" => args TabDockArgs {
        tab: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
        beside_slot: Option<String>,
        #[agent_ref]
        beside: Option<String>,
        beside_at: Option<String>,
        window: Option<String>,
        side: DockSide,
        whole: Option<bool>,
        share: Option<f64>,
    } -> ok TabDockOk {
        changed: bool,
        window: String,
        window_id: String,
        number: u32,
        tab: String,
        tab_index: Option<u32>,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Detaches one tab into a new window — the new window does not take the focus. Tab to move = tab | tab_of (the same as tab.move). If the tab_of
    /// tab has other areas they go along — for just that one area, slot.popout. If it is already a lone popout nothing changes (changed =
    /// false). New window size = that window's size if the original window is a popout · the default popout size if main. Answer · errors are the same as tab.move
    /// (window = the new window).
    #[effect(Write)]
    #[since(21)]
    "tab.detach" => args TabDetachArgs {
        tab: Option<String>,
        #[agent_ref]
        tab_of: Option<String>,
    } -> ok TabDetachOk {
        changed: bool,
        window: String,
        window_id: String,
        number: u32,
        tab: String,
        tab_index: Option<u32>,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0307
    /// Reads the layout as one row per area — window number order → tab bar order → area order within the tab. With window (a window_id or a label within the same run ·
    /// numbers are not accepted) only that window, with agent (name or id) only the areas holding that agent (an empty list if in no area).
    /// Row = window · window_number · tab_index (position in that window's tab bar · from 0 — (window, tab_index) is the key grouping rows of the same
    /// tab) · tab_name · tab_active (the tab visible in that window) · content (Empty · Agent · AgentList · Usage · ReferenceGraph · Settings · Library ·
    /// AgentPresets · Terminal · Unknown) · agent (display name — omitted if unknown) · library (a Library area's number) · presets_of (whose presets an
    /// AgentPresets area edits — name, else id) · terminal (a Terminal area's id, the one of terminal.list) · focused (the focused area within that tab — not the window · OS focus) · expanded (that area fills the tab and
    /// the others are hidden — slot.expand) · x · y · w · h (normalized coordinates within the tab 0~1 — top-left is 0,0; also while one area
    /// fills it).
    /// ids = true also includes window_id · tab (the tab id other commands call view_id) · slot_id · agent_id (omitted by default —
    /// areas are called by agent name · spatial word). NOT_FOUND if no agent has that name · CONFLICT if the name matches two or more (candidates at the end of the
    /// text) · CONFLICT for a missing window.
    #[effect(Read)]
    #[since(21)]
    "layout.get" => args LayoutGetArgs {
        window: Option<String>,
        #[agent_ref]
        agent: Option<String>,
        ids: Option<bool>,
    } -> ok LayoutGetOk {
        rows: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0428
    /// Shows the area that already shows that content, in any window — its tab made visible, the focus on it, its window brought forward (never
    /// stealing the foreground from another app); only if none does, puts the content into the area picked (one of slot_id (+ view_id) | slot_of |
    /// at (+ window) — the words of layout.setSlotContent) or, with none, into the first empty area of main's visible tab.
    /// A plain terminal that leaves its last area this way is closed, unasked: its program ends unless a connected phone shows it.
    /// Same content = same kind, and for Library the same number, for Agent · AgentPresets the same agent (agent = name or id). number only with
    /// content=Library, agent only with Agent · AgentPresets, settings_tab only with Settings. content=Empty is refused.
    /// Answer = reused (true = an existing area, nothing written) · window · window_id · view_id · slot_id · pending (its window was before its first
    /// paint — shows soon) · layout (that tab's rows). Errors: INVALID_ARGUMENT for a wrong field mix · CONFLICT if no empty area is left (give an area)
    /// or no UI is open (nothing changed — window.showAll opens it) · NOT_FOUND / CONFLICT as layout.setSlotContent for the area words and the agent ·
    /// INTERNAL if shown but its window could not be brought forward.
    #[effect(Write)]
    #[since(32)]
    "slot.openUnique" => args SlotOpenUniqueArgs {
        content: SlotContentKind,
        number: Option<u32>,
        #[agent_ref]
        agent: Option<String>,
        settings_tab: Option<String>,
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok SlotOpenUniqueOk {
        reused: bool,
        window: String,
        window_id: String,
        view_id: String,
        slot_id: String,
        pending: bool,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0493 · ADR-0503 d8
    /// Find-and-focus: shows the open area of that kind (Library · AgentPresets · ReferenceGraph) focused or touched most recently — else the first
    /// in window order — and answers it: its tab made visible, the focus on it, its window brought forward. number narrows Library to one number,
    /// agent (name or id) narrows AgentPresets to one agent, exclude = a slot_id to leave out (the caller's own), slot_id = show exactly that area
    /// (found false when it is gone, holds another kind, or does not match number / agent / exclude), prefer_unlocked (Library only) = an area
    /// whose preset editor is not locked first, else that choice.
    /// Answer = found (false = no such area is open — nothing changed, and the other fields are null / empty) · window · window_id · view_id · slot_id ·
    /// pending · layout (that tab's rows). Errors: INVALID_ARGUMENT for number / agent with another kind or a malformed exclude / slot_id · NOT_FOUND / CONFLICT
    /// for an unknown or ambiguous agent name · CONFLICT if no UI is open (nothing changed — window.showAll opens it) · INTERNAL if shown but its window
    /// could not be brought forward.
    #[effect(Write)]
    #[since(32)]
    "slot.focusLast" => args SlotFocusLastArgs {
        kind: FocusKind,
        number: Option<u32>,
        #[agent_ref]
        agent: Option<String>,
        exclude: Option<String>,
        slot_id: Option<String>,
        // ADR-0524
        prefer_unlocked: Option<bool>,
    } -> ok SlotFocusLastOk {
        found: bool,
        window: Option<String>,
        window_id: Option<String>,
        view_id: Option<String>,
        slot_id: Option<String>,
        pending: bool,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0428
    /// Opens library number (1–4) — if an area shows it, that area is shown (as slot.openUnique); else it goes into the area picked (slot_id (+ view_id) |
    /// slot_of | at (+ window)) or the first empty area of main's visible tab, with that number's last view state. A plain terminal in the picked area
    /// that no other area shows is closed, unasked: its program ends unless a connected phone shows it.
    /// Answer = reused · window · window_id · view_id · slot_id · pending · state (that number's view state) · layout. Errors as slot.openUnique.
    #[effect(Write)]
    #[since(32)]
    "libraryView.open" => args LibraryViewOpenArgs {
        number: u32,
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok LibraryViewOpenOk {
        reused: bool,
        window: String,
        window_id: String,
        view_id: String,
        slot_id: String,
        pending: bool,
        state: LibraryViewRow,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0428
    /// Shows folder (a path that starts with its folder (mount) name, as the library shows it — omitted = the top, the mounts) in library number's list.
    /// Back records it when the place changes. Works whether or not the number is open. Answer = state. INVALID_ARGUMENT for a malformed path.
    #[effect(Write)]
    #[since(32)]
    "libraryView.navigate" => args LibraryViewNavigateArgs {
        number: u32,
        folder: Option<String>,
    } -> ok LibraryViewNavigateOk {
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0428
    /// Goes back one place in library number's list (history is per number and not kept across a restart). Answer = moved (false = nothing to go
    /// back to — nothing changed) · state.
    #[effect(Write)]
    #[since(32)]
    "libraryView.back" => args LibraryViewBackArgs {
        number: u32,
    } -> ok LibraryViewBackOk {
        moved: bool,
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0428
    /// Goes forward one place in library number's list. Answer = moved (false = nothing to go forward to) · state.
    #[effect(Write)]
    #[since(32)]
    "libraryView.forward" => args LibraryViewForwardArgs {
        number: u32,
    } -> ok LibraryViewForwardOk {
        moved: bool,
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0428
    /// Goes to an item's place: opens the folders above path in the tree, shows its folder (back records it) and selects it, then shows that library
    /// area. number omitted = the library area focused last (any window), else the first number not open, opened in the first empty area of main's
    /// visible tab. preset (true) = path is a preset to show in its editor: the selection's kinds become [preset], number omitted picks an area whose
    /// editor is not locked first, and with every other open area's editor locked the chosen one is unlocked — in the same step, so a refused reveal
    /// keeps the lock; with number whose editor is locked on another preset while another open editor is not, CONFLICT library-locked (args code ·
    /// number · locked), nothing changed. Answer = number · reused (false = the area was opened now) · window · window_id · view_id · slot_id · pending · state · layout.
    /// Errors: INVALID_ARGUMENT for a malformed path · CONFLICT if the number is not open and no empty area is left (libraryView.open with an area first),
    /// if the open tree folders would pass their cap (args field · limit) or the saved view state its size cap (args bytes · limit_bytes), or if no UI is
    /// open (nothing changed — window.showAll opens it).
    #[effect(Write)]
    #[since(32)]
    "libraryView.reveal" => args LibraryViewRevealArgs {
        number: Option<u32>,
        path: String,
        // ADR-0524
        preset: Option<bool>,
    } -> ok LibraryViewRevealOk {
        number: u32,
        reused: bool,
        window: String,
        window_id: String,
        view_id: String,
        slot_id: String,
        pending: bool,
        state: LibraryViewRow,
        layout: Vec<LayoutRow>,
    } errors [CONFLICT];

    // ADR-0428
    /// Sets library number's selection — paths (as the library shows them) and kinds (folder · instruction · skill · hook · settings · preset · file —
    /// the kinds present; omitted = none known; at most 512 paths). An editor's ⇐ reads the selection of the library area whose selection changed
    /// last. Answer = state.
    /// CONFLICT (args bytes · limit_bytes) if the saved view state would pass its size cap — clear a selection or open folders first.
    #[effect(Write)]
    #[since(32)]
    "libraryView.select" => args LibraryViewSelectArgs {
        number: u32,
        paths: Vec<String>,
        kinds: Option<Vec<String>>,
    } -> ok LibraryViewSelectOk {
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0524
    /// Locks (locked = true) or unlocks library number's preset editor. Locked, it keeps the preset it shows while the selection changes; unlocked,
    /// it shows the selection. Locking takes the preset it shows (the selection when that is one preset) — INVALID_ARGUMENT nothing-to-lock (args
    /// code) when it shows none; locking a locked editor keeps its preset. path (an unlock only) = unlock only while the lock still names that
    /// preset — INVALID_ARGUMENT with locked = true. Answer = state. CONFLICT (args bytes · limit_bytes) if the saved view state would pass its
    /// size cap.
    #[effect(Write)]
    #[since(37)]
    "libraryView.setLock" => args LibraryViewSetLockArgs {
        number: u32,
        locked: bool,
        path: Option<String>,
    } -> ok LibraryViewSetLockOk {
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0428
    /// Changes library number's layout — each field omitted keeps its value: widths (the screen's pane sizes) · sort_column (kind · name · location ·
    /// none = folders first, then name) · sort_descending · filter (kinds checked: instruction · skill · hook · settings · preset; [] = all) · expanded
    /// (the folders open in the tree — the whole list, at most 512) · show_builtin (whether the built-in mount shows). Answer = state. CONFLICT (args bytes ·
    /// limit_bytes) if the saved view state would pass its size cap.
    #[effect(Write)]
    #[since(32)]
    "libraryView.setLayout" => args LibraryViewSetLayoutArgs {
        number: u32,
        widths: Option<Vec<f64>>,
        sort_column: Option<String>,
        sort_descending: Option<bool>,
        filter: Option<Vec<String>>,
        expanded: Option<Vec<String>>,
        show_builtin: Option<bool>,
    } -> ok LibraryViewSetLayoutOk {
        state: LibraryViewRow,
    } errors [CONFLICT];

    // ADR-0428
    /// Reads library number's view state and where it is open. Answer = state · window_id · slot_id (null when not open) · open_ids ·
    /// closed_ids (the expandable headers the library areas share, as libraryView.setCollapse answers them).
    #[effect(Read)]
    #[since(32)]
    "libraryView.get" => args LibraryViewGetArgs {
        number: u32,
    } -> ok LibraryViewGetOk {
        state: LibraryViewRow,
        window_id: Option<String>,
        slot_id: Option<String>,
        open_ids: Vec<String>,
        closed_ids: Vec<String>,
    } errors [CONFLICT];

    // ADR-0428
    /// Opens (open = true) or collapses one expandable header the library areas share — one set for Library 1–4: id = library (the tree head) ·
    /// detail.presets · detail.agents · detail.files (the detail toggles) · or another header id the screen uses (lowercase letters, digits, . _ -).
    /// Answer = open_ids · closed_ids (every header set so far; one never set shows its default). CONFLICT (args field · limit) past 64 header ids.
    #[effect(Write)]
    #[since(32)]
    "libraryView.setCollapse" => args LibraryViewSetCollapseArgs {
        id: String,
        open: bool,
    } -> ok LibraryViewSetCollapseOk {
        open_ids: Vec<String>,
        closed_ids: Vec<String>,
    } errors [CONFLICT];

    // ADR-0428
    /// Opens one more preset area for agent (name or id) — one more even if one is open — in the area picked (slot_id (+ view_id) | slot_of | at
    /// (+ window)) or the first empty area of main's visible tab, and shows it. A plain terminal in the picked area that no other area shows is closed,
    /// unasked: its program ends unless a connected phone shows it. To show one already open, slot.focusLast kind=AgentPresets agent=….
    /// Answer = window · window_id · view_id · slot_id · pending · layout. Errors: NOT_FOUND / CONFLICT for an unknown or ambiguous agent name ·
    /// CONFLICT if no empty area is left (give an area) or no UI is open (nothing changed — window.showAll opens it) · INTERNAL if shown but its window
    /// could not be brought forward.
    #[effect(Write)]
    #[since(32)]
    "agentPresets.open" => args AgentPresetsOpenArgs {
        #[agent_ref]
        agent: String,
        view_id: Option<String>,
        slot_id: Option<String>,
        #[agent_ref]
        slot_of: Option<String>,
        at: Option<String>,
        window: Option<String>,
    } -> ok AgentPresetsOpenOk {
        window: String,
        window_id: String,
        view_id: String,
        slot_id: String,
        pending: bool,
        layout: Vec<LayoutRow>,
    } errors [NOT_FOUND, CONFLICT];

    // ADR-0428
    /// Collapses (collapsed = true) or expands one header of the agent preset areas — WorkingFolder or Presets; one set shared by every such area.
    /// Answer = working_folder · presets (true = collapsed).
    #[effect(Write)]
    #[since(32)]
    "agentPresets.setCollapse" => args AgentPresetsSetCollapseArgs {
        area: PresetsArea,
        collapsed: bool,
    } -> ok AgentPresetsSetCollapseOk {
        working_folder: bool,
        presets: bool,
    } errors [CONFLICT];

    /// Shows the launch-block window of agent (name or id) if a launch of it is blocked — beside main's agent tree, without taking the
    /// foreground; one window per agent (an open one is reused). The reasons: with its window open, what launching it now would meet
    /// (agent.launchBlocks — the list is refreshed); else those of the agent's last launch from the screen that was refused, else
    /// agent.launchBlocks. Answer = shown (Opened · Reused · NotBlocked · NoWindow) · reasons
    /// (the block rows, as agent.spawn's args.reasons; [] for NotBlocked). Errors: NOT_FOUND / CONFLICT for an unknown or ambiguous agent ·
    /// CONFLICT if no UI is open (nothing changed — window.showAll opens it) or the daemon refused the read (args as the daemon sent them) ·
    /// INTERNAL if the daemon could not be asked or the window did not open.
    #[effect(Write)]
    #[since(34)]
    "agentPresets.showBlocked" => args AgentPresetsShowBlockedArgs {
        #[agent_ref]
        agent: String,
    } -> ok AgentPresetsShowBlockedOk {
        shown: BlockedOutcome,
        reasons: Json,
    } errors [NOT_FOUND, CONFLICT];
}

/// Every real object the handlers of this table hold — ★injected at assembly★ (ADR-0155 decision 5 / rule T-1).
///
/// The lock contract of the first five is owned by the apply service, and that of `control` by `crate::layout::window_ctl`; this struct only holds them in owned form (table handlers must be `'static`).
/// ★Four ports are outside the apply service★ (`themes` · `settings` · `settings_events` · `restore`): one table, one port bundle (see the module header). They call only their own modules (`crate::theme` · `crate::settings` · `crate::state::restore`), which carry their own lock discipline.
// ADR-0451: no daemon stop port — the bus does not stop the daemon.
pub struct ShellPorts {
    pub state: LayoutState,
    pub subs: Arc<dyn SubscriptionSync>,
    pub events: Arc<dyn LayoutEvents>,
    pub windows: Arc<dyn WindowHost>,
    pub labels: Arc<dyn LabelSource>,
    pub spawner: Arc<dyn AgentSpawner>,
    /// Window state (minimize · maximize · show · hide · reading OS state) — the contract is owned by `crate::layout::window_ctl`. The real object waits on main
    /// thread work, so verbs calling this port are plugged in with [`offloaded_handler`].
    pub control: Arc<dyn WindowControl>,
    /// Window theme read · write · push — **the same effective theme instance** as the settings notice · restore coordinator.
    pub themes: ThemeControl,
    /// Shell settings — **the same instance** as the human path (Tauri settings commands).
    pub settings: Arc<SettingsService>,
    /// The notice of a settings write that actually changed (all webviews + an effective theme push if `theme.default`).
    pub settings_events: Arc<dyn SettingsEvents>,
    /// Crash copy restore — **the same instance** as the human path (Tauri `restore_*` commands).
    pub restore: Arc<RestoreCoordinator>,
    /// The library view-state notices (`library-view:updated` · `library-views:selection` · `library-views:collapse` · `agent-presets:collapse`)
    /// — same events as the Tauri focus report path.
    pub view_events: Arc<dyn ViewStateEvents>,
    /// The launch-block window's show decision and window ledger — **the same instance** as the human path (`show_launch_blocked`)
    /// and the `Destroyed` arm.
    pub launch_blocks: Arc<LaunchBlocks>,
    /// Plain terminals — **the same instance** as the human path (Tauri `open_terminal`).
    // ADR-0603
    pub terminals: Arc<dyn TerminalHost>,
}

// Most assertions are in `tests/layout_commands.rs` (through the envelope path); these cover only outcomes that path cannot make. (`--test lib_unit`, ADR-0174)
#[cfg(test)]
mod tests;
