# S41 PRD — Structure viewer

State: draft 2026-11-27 · tracking T-135, T-109, T-136 · decisions from the user conversation of 2026-11-26/27 (quoted where they set a rule).

## 1. What · why

A read-only slot that draws the whole reference graph of the preset library: agents → attached presets → nested presets → items (instructions, skills, hooks, settings, folder entries), plus library items nothing uses. The user designs Engram's own presets and needs the whole skill set visible at once (「우리 engram 프리셋 설계하기 위해서는 전체 스킬셋이 한눈에 보여야되잖아」); main edits through `engram` commands while the user watches the structure change. Analogues: Unreal Reference Viewer (layered node graph), Widget Reflector (hierarchy). Editing screens come after this (「편집 UI는 그 담에 하자」).

## 2. Scope / non-goals

In scope: the slot, its graph, its interactions, live update, the LLM path for it, and the folded-in T-136 fix.

Non-goals (this topic):
- Editing anything from the viewer.
- Right-click "go to location" (needs the library screens — later; user 2026-11-27).
- A detail panel for a selected node (decide after use).
- A general plugin system, plugin install/isolation; moving the existing usage display into the plugin pack (T-109).
- Watching library folders for edits made outside Engram (the library has no watcher today; such edits show after `library.refresh`).
- A "Problems only" toggle and depth sliders (dropped by the user 2026-11-27).

## 3. Requirements

- **R1 Open.** The slot is opened like the existing usage and agent-list slots: an entry in the slot context menu, and the same command callable by the LLM (CLAUDE.md 「LLM-우선 제어」).
- **R2 Contents.** Nodes: every agent in the agent list (stopped ones included), every preset attached to an agent, every nested preset, every item those reach, and every library item nothing reaches. Edges: agent → attached preset, preset → nested preset, preset → item. A reference to a missing item is a node marked broken. A node shows its file name and type; with more than one library mount, its mount name in small text.
- **R3 Unused items.** Items nothing reaches are shown by default, without edges, gathered below the item column; a toggle next to the type filters hides them (user 2026-11-27: 「A를 하고 끄는걸 추가하고」).
- **R4 Layout.** Automatic layered layout, left to right: what uses a node on its left, what it uses on its right (Unreal Reference Viewer). Engine: dagre (`@dagrejs/dagre`, MIT) drawn with React Flow (`@xyflow/react`, MIT); pan and zoom with mouse, a minimap, a Fit button that fits the whole graph.
- **R5 Click.** Clicking a node highlights it, its direct neighbours and their edges; everything else is dimmed, not hidden. Clicking empty space clears it.
- **R6 Double-click focus.** Double-clicking a node shows only that node and its whole chain in both directions (everything that reaches it, everything it reaches — no depth limit; nesting is shallow in practice), laid out to fill the slot, with a focus chip that exits back to the full view.
- **R7 Search.** Typing in the search box highlights matching nodes and their direct neighbours and dims the rest (same look as R5); the view fits to the highlighted range with a zoom cap; clearing the search returns to the view position and zoom from before the search.
- **R8 Type filters.** One toggle per node type (Agent, Preset, Instructions, Skill, Hook, Settings, Folder); a type turned off is dimmed. The toggles double as the colour legend.
- **R9 Problems.** Broken references are drawn as red dashed edges to a red dashed node with a warning mark; a node that holds a broken reference carries a small warning badge.
- **R10 Live update.** While the slot is open, a change made through Engram (library commands, agent preset edits, agent create/remove) shows without user action. Only a structural change (nodes or edges) re-runs the layout (Kiali); nodes move to their new places with animation; a node whose data changed flashes briefly.
- **R11 Keep the view.** On a re-layout the camera keeps an anchor node at the same screen position and zoom: the clicked node if any; otherwise the node nearest the centre of the slot; when the view is in the fitted state, it fits again instead. In focus mode it fits the new chain; while searching it fits the new matches. If the anchor node vanishes, the nearest surviving neighbour becomes the anchor (CSS scroll anchoring; yFiles `LayoutAnchoringStage`).
- **R12 Read-only.** Nothing in the slot changes library files or agents.
- **R13 LLM path.** The LLM can read the same graph (one query command answering nodes, edges and problems) and drive the viewer through the existing surfaces (open the slot, focus a node, search) — shape per `docs/reference/llm-command-conventions.md`.
- **R14 Plugin-shaped.** The slot is built only on public surfaces (daemon bus commands, `__engramCmd`, slot registration), its frontend code in one folder, and the app works with it removed (T-109, user 2026-11-26).
- **R15 Text.** Screen text in English (`en.ts`) with the Korean translation (`ko.ts`).
- **R16 Folded in — T-136.** The post-open codex hook verdicts that are only logged (boot restore, callers without a reply) are logged at warn instead of info (user 2026-11-27).

## 4. Acceptance criteria

- **AC1** From an empty slot's context menu the viewer opens; the LLM command opens it too.
- **AC2** With a library holding agents, nested presets, all item types, one broken reference and one unused skill, every node and edge of R2 appears, the broken one red dashed, the unused skill below the item column; the toggle hides and shows it.
- **AC3** Click, double-click, focus-chip exit, empty-space click, search (highlight, fit, restore on clear), type filters and Fit behave as R5–R8.
- **AC4** With the slot open, `preset` / agent edits made through `engram` commands appear without user action; a content-only change does not move any node; a structural change animates and the clicked node stays at the same screen position.
- **AC5** The graph query command returns the same nodes, edges and problems the slot draws, from the CLI.
- **AC6** With the slot's folder and its registration removed, the app builds and runs.
- **AC7** A boot-restored or withheld codex launch with an untrusted hook writes a warn line to the release log.

## 5. Open decisions

User decisions (raised at the TRD, after its first draft — user 2026-11-27: 「아키텍처 적으로 어떻게 해야될지도 trd 하고나서 봐야될것같은데」):
- **D1 Slot extension structure.** (a) build a light slot-extension seam now — a generic slot content kind that a registered slot fills, so the next slot needs no shell enum change; (b) only keep coupling minimal per T-109 (own folder, public surfaces) and add this slot like the existing ones; extract a plugin API later. Trade-off: (a) costs a shell-side content-kind change and a registry now but settles the boundary while there is one consumer; (b) is less now, and the slot-content enum in the shell grows by one more variant to undo later.
- **D2 How the viewer learns of changes.** The S25 design reads the library on request with no watching and no broadcast. Live update (R10) needs either polling a cheap revision/hash (Nx graph polls every 5 s and skips unchanged hashes) or a pushed change event (a new broadcast — departs from the S25 「no broadcast」 decision). Trade-off: polling keeps the S25 rule and adds delay up to the interval; push is immediate and adds an event path the shell must relay.

Main defaults (reported, not asked): dagre + React Flow; Fit / minimap from React Flow; node label = file name, mount name when several mounts; agent scope = the agent list; zoom cap and search-restore values; flash duration; command names.

## 6. Risks

- Graph size and layout speed at a few hundred nodes are unmeasured (no benchmark read for React Flow + dagre).
- dagre re-lays out fully; a small structural change can move many nodes — R10 animation and R11 anchoring are the mitigation, unproven until used.
- New third-party packages need the existing license-notice step.
- Agent attachments live in agent profiles, library items in the catalog — the graph joins two owners; a change in either must reach the viewer (D2).
