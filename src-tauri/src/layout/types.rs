//! S14 layout types (wire mirror) — layout authority = src-tauri (ADR-0035). Defined and exported only inside src-tauri, never in the protocol/daemon crate (the daemon is UI-agnostic and knows nothing of View — ADR-0035); mirrored to the frontend (`src/api/layoutTypes.ts`) with ts-rs, a channel separate from the daemon wire contract (the protocol crate).

use engram_dashboard_protocol::{ShellKind, TerminalId};
use ts_rs::TS;
use uuid::Uuid;

use super::geometry::{Insets, SlotRect, SplitRect};
use super::spatial::SlotSpatial;

/// The name states the resulting layout — `LeftRight` is always left/right, `TopBottom` is always top/bottom.
/// Do not go back to the axis vocabulary (`Horizontal`/`Vertical`): the tmux (by axis) and vim (by divider line) conventions
/// are opposite, so the name alone did not tell which layout it was. // ADR-0140
// ★Persisted in state.json★: serde names (variants, fields, the `type` tag key) are stored — keep an old name readable with `#[serde(alias)]`
//   (`state/schema.rs` "Rename rule"; the tag key takes no alias).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SplitDir {
    LeftRight,
    TopBottom,
}

/// Slot occupant = typed union (ADR-0060).
///
/// Later content kinds (FileTree/ControlPanel) are added as variants, and user customization is expressed not as a new
/// variant but as config data inside a variant (prevents enum explosion — the key insight of ADR-0060).
///
/// ★Invariant (ADR-0060)★: the `Agent` variant holds **only the binding (the agent_id reference string)** of a daemon agent —
/// the live output stream is not held here; `OutputRouter` routes it separately by agent_id (ADR-0041/0042/0046).
/// The epoch (incarnation marker, ADR-0163) is also outside the layout tree (owned by agentStore) — the trigger for re-subscription is not this field but
/// observation of the authoritative roster (ADR-0164 decision 8).
// ★Persisted in state.json★: serde names (variants, fields, the `type` tag key) are stored — keep an old name readable with `#[serde(alias)]`
//   (`state/schema.rs` "Rename rule"; the tag key takes no alias).
// Adding or removing a variant: the compiler (`cargo`, then `tsc` on the regenerated `bindings/SlotContent.ts`) and `tests/layout_commands.rs` name
//   the places that must follow (the page's are `slotContentKinds.ts` and `filledSlot` in `LayoutLeaf.tsx`). Nothing names these:
//   - [`SlotContent::check_write`] below, for a kind whose fields take only some values;
//   - the summaries of `layout.setSlotContent` · `layout.get` · `slot.openUnique` · `SlotContentKind` with `catalog_version` (`bus/mod.rs`), and what
//     `prompts/engram-help.md` says of the kind beyond its word;
//   - the page's `slot.fill.*` command and its "New content" entry (`slotContentCommands.ts`), for a kind a person places from the menu;
//   - [`SlotContent::is_content_slot`] and its twin on the page, `isContentSlot` (`selectOpenTarget.ts`), for a kind that takes the focus and can
//     fill its tab; `agentMayReplace` there, for a kind that opening an agent from the tree may replace — any other is left alone.
// ADR-0428
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum SlotContent {
    /// "empty" in the resolve_spawn_slot occupancy decision (ADR-0059).
    Empty,
    /// "occupied" in resolve_spawn_slot (ADR-0059).
    Agent { agent_id: String },
    /// MVP = a unit with no fields — only names the render target, and the data is held by agentStore (expresses only the content kind, ADR-0060).
    AgentList,
    /// Usage limit view. The two fields = the companies this slot switched on — the shell computes the daemon usage subscription (interest) from them
    /// (`daemon_client::usage_interest`). The values themselves are not held here.
    /// An input missing a field is read as `true` — a bare `{"type":"usage"}` is a slot with both companies on.
    Usage {
        #[serde(default = "enabled")]
        show_claude: bool,
        #[serde(default = "enabled")]
        show_codex: bool,
    },
    /// Reference graph of the asset library — a unit with no fields; the viewer fetches its own data. Kept as a variant until all slot kinds move to a registry together (ADR-0428).
    ReferenceGraph,
    /// The settings screen; `tab` = the id of the tab it shows. The tabs are frontend registrations (`src/slots/settings`).
    /// A write takes only an openable id ([`SlotContent::check_write`]); a saved id this version does not know loads as written,
    /// and the frontend then shows its first openable tab without writing back.
    // ADR-0462
    Settings { tab: String },
    /// One numbered library view (`number` 1–4 — [`LIBRARY_NUMBERS`]); at most one live slot holds a number (the layout
    /// manager refuses a second — `ViewManager::set_slot_content`). Its view state is the shell's, per number (`library_view`).
    // ADR-0428
    Library { number: u8 },
    /// One agent's preset editor — no number, so several may show the same agent. Not an output view: `agent_id` here is
    /// no subscription ([`SlotContent::agent_id`] answers `None`).
    // ADR-0428
    AgentPresets { agent_id: String },
    /// A plain terminal, no agent: only its id and which shell it runs, for the tab's name — its row is in the daemon's terminal list and its
    /// output is routed by the id, as an agent's. When the last slot that holds the id goes, the terminal is closed (`ViewManager::note_closed_terminals`).
    /// Written by `terminal.open` alone ([`SlotContent::check_write`]).
    // ★`shell` is persisted in the wire's spelling★ (`ShellKind`); an id or a shell that does not read makes the slot unknown content, which closes nothing.
    // ADR-0603
    Terminal {
        #[ts(type = "string")]
        terminal_id: TerminalId,
        #[ts(type = "\"PowerShell\" | \"Cmd\"")]
        shell: ShellKind,
    },
}

/// What a content write answers for a plain terminal: it would show an id nobody opened.
// ADR-0603
pub const TERMINAL_NEEDS_OPENING: &str =
    "a terminal cannot be put into an area as content — open one there with terminal.open, or show an open one again with terminal.open and its id (terminal)";

/// The library numbers a `SlotContent::Library` slot may hold — a write takes only these; restore folds any other to an empty slot.
pub const LIBRARY_NUMBERS: std::ops::RangeInclusive<u8> = 1..=4;

/// The settings tabs a write may open — the shell's list of openable ids. A coming-soon entry of the frontend registry is not
/// one of them. Adding a tab = a variant here (and in [`Self::ALL`]) + its frontend registration.
// `tests/layout_commands.rs` holds the tab lists in `prompts/engram-help.md` to these. Nothing checks the `settings.open` ·
//   `layout.setSlotContent` summaries in `bus/mod.rs` (a summary change bumps `catalog_version`).
// ★The spelling is persisted★ as the `tab` text of `SlotContent::Settings` — renaming a variant strands saved slots on an id
//   this version no longer opens.
// ADR-0462
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SettingsTabId {
    /// "General" — the UI language (ADR-0548).
    General,
    PcConnection,
    /// "Agents" — the confirmation reset (S25).
    Agents,
}

impl SettingsTabId {
    // Add a new variant here too — a tab missing from this list is refused on every write.
    pub const ALL: [SettingsTabId; 3] = [
        SettingsTabId::General,
        SettingsTabId::PcConnection,
        SettingsTabId::Agents,
    ];
    /// The tab a new settings slot opens on when none is given.
    pub const DEFAULT: SettingsTabId = SettingsTabId::PcConnection;

    /// The id as written in `SlotContent::Settings` — the serde spelling (a test holds the two together).
    pub const fn id(self) -> &'static str {
        match self {
            SettingsTabId::General => "general",
            SettingsTabId::PcConnection => "pc_connection",
            SettingsTabId::Agents => "agents",
        }
    }

    /// An openable id, or the refusal text that lists them.
    pub fn parse(id: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.id() == id)
            .ok_or_else(|| {
                format!(
                    "unknown settings tab {id:?} — the tabs are: {}",
                    Self::ALL.map(SettingsTabId::id).join(", ")
                )
            })
    }
}

fn enabled() -> bool {
    true
}

impl SlotContent {
    pub fn is_empty(&self) -> bool {
        matches!(self, SlotContent::Empty)
    }

    pub fn agent_id(&self) -> Option<&str> {
        match self {
            SlotContent::Agent { agent_id } => Some(agent_id),
            SlotContent::Empty
            | SlotContent::AgentList
            | SlotContent::Usage { .. }
            | SlotContent::ReferenceGraph
            | SlotContent::Settings { .. }
            | SlotContent::Library { .. }
            | SlotContent::AgentPresets { .. }
            | SlotContent::Terminal { .. } => None,
        }
    }

    pub fn terminal_id(&self) -> Option<TerminalId> {
        match self {
            SlotContent::Terminal { terminal_id, .. } => Some(*terminal_id),
            _ => None,
        }
    }

    /// The id whose output a slot holding this shows — an agent's or a plain terminal's. An agent id that is no UUID is `Err` with its text.
    // ADR-0603
    pub fn output_id(&self) -> Option<Result<Uuid, &str>> {
        match self {
            SlotContent::Agent { agent_id } => {
                Some(agent_id.parse().map_err(|_| agent_id.as_str()))
            }
            SlotContent::Terminal { terminal_id, .. } => Some(Ok(*terminal_id)),
            _ => None,
        }
    }

    /// Whether a slot holding this takes the focus, a key's command and can fill its tab: an agent's, a plain terminal's or an empty one. The page's
    /// twin = `isContentSlot` (`src/components/agent/selectOpenTarget.ts`). ★Not whether an agent may take its place★ — that is `agentMayReplace` there,
    /// which a terminal is not in: it would end the program in it.
    // ADR-0574
    // ADR-0603
    pub fn is_content_slot(&self) -> bool {
        matches!(
            self,
            SlotContent::Empty | SlotContent::Agent { .. } | SlotContent::Terminal { .. }
        )
    }

    /// Whether a write (bus or Tauri) may put this content — `Err` = the refusal text. A settings tab must be openable, a
    /// library number one of [`LIBRARY_NUMBERS`], and a terminal is opened, not written. Restore does not ask: a saved settings id loads as written (a saved library
    /// number outside the range folds to an empty slot — `state::convert`).
    // ADR-0462
    pub fn check_write(&self) -> Result<(), String> {
        match self {
            SlotContent::Settings { tab } => SettingsTabId::parse(tab).map(|_| ()),
            SlotContent::Library { number } => check_library_number(u32::from(*number)).map(|_| ()),
            // ADR-0603
            SlotContent::Terminal { .. } => Err(TERMINAL_NEEDS_OPENING.to_string()),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum LayoutNode {
    /// id = globally unique across windows (UUID). // ADR-0035
    Slot {
        #[ts(type = "string")]
        id: Uuid,
        content: SlotContent,
    },
    /// ratio = the share taken by a (clamped to `tree::RATIO_MIN`..`RATIO_MAX`, default 0.5).
    Split {
        /// Identity of this split node — drawn anew for every split, and follows the node even when it moves place (sibling promotion). The frontend
        /// uses this value (also carried as `split_id` of the snapshot's `split_rects`) as the key of the divider (`Splitter`) and as the marker of the split
        /// being dragged in the drag preview (`ViewLayoutRenderer` · `splitPreview`).
        // ADR-0223
        #[ts(type = "string")]
        id: Uuid,
        dir: SplitDir,
        // ADR-0227
        ratio: f64,
        a: Box<LayoutNode>,
        b: Box<LayoutNode>,
    },
}

/// Origin of a tab name (TRD S26-window-chrome §3-1 · PRD R4) — `Auto` = no name was set (the visible name is computed each time by
/// `tab_name::effective_tab_name` from the focus slot) · `Named` = a name set by a person or the LLM (empty text and whitespace-only
/// text are not held).
// The name of an auto tab is not held as a string — if someone reads a stale string (「View 1」) directly, the OS title shows that text (AC3).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type", content = "name", rename_all = "snake_case")]
#[ts(export)]
// ADR-0301 — tab name · OS title
pub enum TabName {
    Auto,
    Named(String),
}

impl TabName {
    /// The name that was set — `None` if empty or whitespace-only (AC36). The text is held as is, without trimming.
    pub fn named(name: String) -> Option<Self> {
        (!name.trim().is_empty()).then_some(TabName::Named(name))
    }

    pub fn is_named(&self) -> bool {
        matches!(self, TabName::Named(_))
    }
}

/// One View (a tab/popup) = layout tree + focus slot.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct View {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: TabName,
    pub layout: LayoutNode,
    /// If the slot it pointed to disappears, falls back to the first slot of the tree.
    #[ts(type = "string | null")]
    pub focused_slot_id: Option<Uuid>,
    /// The focused slot fills the tab and the others are hidden. Only while that slot takes the focus ([`SlotContent::is_content_slot`]) and the tab has more.
    /// A new write to a tab's slots or focus says whether it ends this (`layout/manager.rs`).
    // ADR-0574
    pub expanded: bool,
}

/// View meta for the tab bar (without the layout body — the `window:tabs-updated` payload).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct ViewMeta {
    #[ts(type = "string")]
    pub id: Uuid,
    /// The visible name — the name that was set, or if none was set, the auto name at that moment (the name of the focus slot).
    pub name: String,
    /// Whether a name was set — if false, `name` changes following slot content and focus. Sending a rename with the same text makes it
    /// a set name (TRD S26-window-chrome §3-1).
    pub named: bool,
    /// As [`View::expanded`].
    pub expanded: bool,
}

/// The `get_view` response + the `layout:updated` payload.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct ViewSnapshot {
    #[ts(type = "string")]
    pub view_id: Uuid,
    pub layout: LayoutNode,
    #[ts(type = "string | null")]
    pub focused_slot_id: Option<Uuid>,
    /// As [`View::expanded`]. The geometry and the spatial words below stay those of the real layout.
    pub expanded: bool,
    /// Slot ids holding content this version does not know (a slot kind saved by a newer version), in tree preorder. The `content` of those slots is
    /// carried as `empty` but they are not empty — the empty-slot decision (auto placement · choosing the target to open) treats the slots in this list as
    /// occupied. Only the shell holds the raw text. Putting content there (including `empty`) or closing the slot removes it from this list.
    #[ts(type = "Array<string>")]
    pub foreign_slots: Vec<Uuid>,
    /// ★Slot spatial target derivation (ADR-0068)★: the directional neighbours (up/down/left/right) + order (ordinal) of each leaf slot.
    /// Computed from the logical plan (split direction · ratio) — independent of pixels · getBoundingClientRect (backend authority, ADR-0035).
    /// Held in ordinal order. Normalized coordinates are carried not by this field but by `slot_rects` (ADR-0227 — amends ADR-0068 decision 3).
    pub slot_spatial: Vec<SlotSpatial>,
    /// The rectangle of each leaf slot — normalized [0,1] boundary form `x0,y0,x1,y1` relative to the view (not pixels). Shared boundary values are equal
    /// bit for bit. Held in tree preorder (node → a subtree → b subtree) — different from the ordinal order of `slot_spatial`,
    /// so match pairs by `slot_id`.
    // ADR-0227
    pub slot_rects: Vec<SlotRect>,
    /// The box of each split node (the area joining its two children, the same boundary form as `slot_rects`) + the split boundary `at`
    /// (the x-axis value if `dir` is `left_right`, the y-axis value if `top_bottom`). Held in tree preorder.
    // ADR-0227
    pub split_rects: Vec<SplitRect>,
    /// The shell limits of the split ratio (a side's share) — the shell reads ratios clamped to `[ratio_min, ratio_max]`, and `slot_rects` ·
    /// `split_rects` are values computed with the ratio clamped that way. The screen uses these two values and keeps no limit constants of its own.
    // ADR-0227
    pub ratio_min: f64,
    pub ratio_max: f64,
    /// The content generation of each slot of this view, in tree preorder — the shell raises a slot's generation on every content
    /// write to it and when a restore accept brings the slot in (`0` = neither in this run). A focus report carries it, and the shell drops a report whose generation is not
    /// the slot's live one (a report sent for the content a write just replaced).
    pub slot_generations: Vec<SlotGeneration>,
    /// +1 per change (ViewManager.version).
    /// The ts-rs u64 default mapping is bigint, but serde_json serializes it as a number (runtime = JS number) → the type is also fixed to number
    /// (on a mismatch the frontend race guard `snap.version > pulled` raises a bigint/number mixing error, FIX-1). As a counter, 2^53 is unrealistic.
    #[ts(type = "number")]
    pub version: u64,
}

/// One slot's content generation (see [`ViewSnapshot::slot_generations`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct SlotGeneration {
    #[ts(type = "string")]
    pub slot_id: Uuid,
    /// The counter fits a JS number: one step per content write in one run.
    #[ts(type = "number")]
    pub generation: u64,
}

/// The outcome of a ratio write (`set_split_ratio`).
///
/// - `Applied`: the value changed — version rose and the layout snapshot of that view is notified.
/// - `Unchanged`: the clamped value equals the current value — no change, no notification.
/// - `TooSmall`: nothing was touched — no change, no notification. There are two reasons — the split box is not large enough to give both sides
///   at least `min_pane_px` (the px range is empty), or writing that value would make the width/height of some area 0.
///
/// The spelling is the same as the `outcome` of the command bus `split.setRatio`.
// ★Do not attach `#[serde(rename_all)]` here★ — the bus declaration macro cannot attach a rename, so the variant names become
// the wire values as they are. Changing only here makes the two surfaces speak the same outcome in different spellings (the bus-side twin = `crate::bus::RatioOutcome` ·
// the test that checks the spellings against each other = `both_surfaces_spell_the_split_ratio_outcome_the_same_way` in `tests/layout_commands.rs`).
// ADR-0227
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum SplitRatioOutcome {
    Applied,
    Unchanged,
    TooSmall,
}

/// The answer of the `set_split_ratio` invoke. `ratio` = the ratio the shell actually holds (a side = the share of the left/top area — ADR-0140) —
/// the value just written if `Applied`, otherwise the current value left untouched.
// ADR-0227
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct SplitRatioApplied {
    pub ratio: f64,
    pub outcome: SplitRatioOutcome,
    /// Meaningful only for `Applied` — equal to the `version` of the layout snapshot notified by this write (a value taken inside the same lock).
    /// For `Unchanged` · `TooSmall` there is no notification and this value is just the global counter at that moment, so there is
    /// nothing to wait for. The reason for fixing it to number is the same as `ViewSnapshot.version`.
    #[ts(type = "number")]
    pub version: u64,
}

/// Basic area-frame metrics — the argument of `report_ui_metrics` that the webview reports to the shell (`{ metrics: UiMetrics }`).
///
/// - `frame_insets`: the four inner border widths of the area frame (CSS px). They are **measured values** — fractions can occur depending on scale.
///   Each value must be finite and `0 ≤ v ≤ 64`.
/// - `min_pane_px`: the minimum area size (CSS px). It is not a measurement but a **policy value** of the screen (larger where the main pointer is a finger), and its only source of truth is
///   the screen — the shell only receives and uses it and keeps no constant of its own. Must be `1 ≤ v ≤ 1000`.
///
/// If out of range the shell refuses (`Err`) and keeps that window's previous value. A report neither raises version nor notifies
/// anyone.
// ADR-0227
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct UiMetrics {
    pub frame_insets: Insets,
    pub min_pane_px: u32,
}

/// A library number from outside input, or the refusal text naming the range.
pub fn check_library_number(number: u32) -> Result<u8, String> {
    u8::try_from(number)
        .ok()
        .filter(|n| LIBRARY_NUMBERS.contains(n))
        .ok_or_else(|| {
            format!(
                "library number {number} does not exist — the libraries are {}–{}",
                LIBRARY_NUMBERS.start(),
                LIBRARY_NUMBERS.end()
            )
        })
}

impl LayoutNode {
    pub fn new_empty_slot() -> Self {
        LayoutNode::Slot {
            id: Uuid::new_v4(),
            content: SlotContent::Empty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SettingsTabId, SlotContent};

    /// The removed PC list kind (`peers`) is no longer a slot content — a saved one stays unknown content (`state/schema.rs`);
    ///   the variants older files hold still read as before.
    #[test]
    fn a_peers_tag_is_not_slot_content_and_older_variants_still_read() {
        assert!(serde_json::from_str::<SlotContent>(r#"{"type":"peers"}"#).is_err());
        for (old, want) in [
            (r#"{"type":"empty"}"#, SlotContent::Empty),
            (r#"{"type":"agent_list"}"#, SlotContent::AgentList),
            (
                r#"{"type":"agent","agent_id":"a"}"#,
                SlotContent::Agent {
                    agent_id: "a".to_string(),
                },
            ),
            (
                r#"{"type":"usage"}"#,
                SlotContent::Usage {
                    show_claude: true,
                    show_codex: true,
                },
            ),
        ] {
            assert_eq!(serde_json::from_str::<SlotContent>(old).unwrap(), want);
        }
    }

    #[test]
    fn a_usage_slot_reads_missing_flags_as_on() {
        let both: SlotContent = serde_json::from_str(r#"{"type":"usage"}"#).unwrap();
        assert_eq!(
            both,
            SlotContent::Usage {
                show_claude: true,
                show_codex: true
            }
        );
        let one: SlotContent =
            serde_json::from_str(r#"{"type":"usage","show_codex":false}"#).unwrap();
        assert_eq!(
            one,
            SlotContent::Usage {
                show_claude: true,
                show_codex: false
            }
        );
        assert_eq!(
            serde_json::to_value(SlotContent::Usage {
                show_claude: false,
                show_codex: true
            })
            .unwrap(),
            serde_json::json!({ "type": "usage", "show_claude": false, "show_codex": true })
        );
    }

    #[test]
    fn a_reference_graph_slot_is_a_bare_snake_case_tag() {
        let wire = serde_json::json!({ "type": "reference_graph" });
        assert_eq!(
            serde_json::to_value(SlotContent::ReferenceGraph).unwrap(),
            wire
        );
        assert_eq!(
            serde_json::from_value::<SlotContent>(wire).unwrap(),
            SlotContent::ReferenceGraph
        );
        assert_eq!(SlotContent::ReferenceGraph.agent_id(), None);
        assert!(!SlotContent::ReferenceGraph.is_empty());
    }

    // ADR-0462: the tab travels as data inside one variant; an id this version does not know still reads as written.
    #[test]
    fn a_settings_slot_carries_its_tab_and_reads_an_unknown_tab_as_written() {
        let wire = serde_json::json!({ "type": "settings", "tab": "pc_connection" });
        let slot = SlotContent::Settings {
            tab: "pc_connection".to_string(),
        };
        assert_eq!(serde_json::to_value(&slot).unwrap(), wire);
        assert_eq!(serde_json::from_value::<SlotContent>(wire).unwrap(), slot);
        assert_eq!(
            serde_json::from_str::<SlotContent>(r#"{"type":"settings","tab":"from_the_future"}"#)
                .unwrap(),
            SlotContent::Settings {
                tab: "from_the_future".to_string()
            }
        );
        assert_eq!(slot.agent_id(), None);
        assert!(!slot.is_empty());
    }

    #[test]
    fn every_openable_settings_tab_id_is_its_serde_spelling() {
        for tab in SettingsTabId::ALL {
            assert_eq!(
                serde_json::to_value(tab).unwrap(),
                serde_json::json!(tab.id())
            );
            assert_eq!(SettingsTabId::parse(tab.id()), Ok(tab));
        }
        assert!(SettingsTabId::ALL.contains(&SettingsTabId::DEFAULT));
    }

    #[test]
    fn library_and_agent_preset_slots_are_snake_case_tags_with_their_fields() {
        let library = SlotContent::Library { number: 2 };
        let wire = serde_json::json!({ "type": "library", "number": 2 });
        assert_eq!(serde_json::to_value(&library).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<SlotContent>(wire).unwrap(),
            library
        );
        let presets = SlotContent::AgentPresets {
            agent_id: "a-1".to_string(),
        };
        let wire = serde_json::json!({ "type": "agent_presets", "agent_id": "a-1" });
        assert_eq!(serde_json::to_value(&presets).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<SlotContent>(wire).unwrap(),
            presets
        );
        // Neither is an output view — no agent subscription comes from them.
        assert_eq!(library.agent_id(), None);
        assert_eq!(presets.agent_id(), None);
        assert!(!library.is_empty() && !presets.is_empty());
    }

    #[test]
    fn a_write_takes_only_library_numbers_one_to_four() {
        for number in 1..=4u8 {
            assert_eq!(SlotContent::Library { number }.check_write(), Ok(()));
        }
        for number in [0u8, 5, 255] {
            let refused = SlotContent::Library { number }.check_write().unwrap_err();
            assert!(refused.contains("1–4"), "{refused}");
        }
        assert!(super::check_library_number(300).is_err());
        assert_eq!(super::check_library_number(4), Ok(4));
    }

    // ADR-0462: a write takes only an openable tab, and the refusal names the ones there are.
    #[test]
    fn a_write_refuses_a_settings_tab_that_is_not_openable_and_names_the_tabs() {
        let refused = SlotContent::Settings {
            tab: "shortcuts".to_string(),
        }
        .check_write()
        .unwrap_err();
        assert!(refused.contains("\"shortcuts\""), "{refused}");
        assert!(refused.contains("pc_connection"), "{refused}");
        assert_eq!(
            SlotContent::Settings {
                tab: "pc_connection".to_string()
            }
            .check_write(),
            Ok(())
        );
        assert_eq!(SlotContent::Empty.check_write(), Ok(()));
    }

    // ADR-0548: the General tab is openable under the persisted spelling `general`, and a new settings slot still opens on PC connection.
    #[test]
    fn the_general_settings_tab_is_openable_as_general_and_is_not_the_default() {
        assert_eq!(SettingsTabId::parse("general"), Ok(SettingsTabId::General));
        assert_eq!(SettingsTabId::General.id(), "general");
        assert_eq!(SettingsTabId::DEFAULT, SettingsTabId::PcConnection);
    }

    // ADR-0462: the S25 tab is openable under the persisted spelling `agents`.
    #[test]
    fn the_agents_settings_tab_is_openable_as_agents() {
        assert_eq!(SettingsTabId::Agents.id(), "agents");
        assert_eq!(SettingsTabId::parse("agents"), Ok(SettingsTabId::Agents));
        assert_eq!(
            SlotContent::Settings {
                tab: "agents".to_string()
            }
            .check_write(),
            Ok(())
        );
    }
}
