# TRD — "Presets…" and the reference graph in light windows (S102)

Status: draft 1 · 2026-12-30 · not reviewed · canonical ADRs: to be written after the review (changes ADR-0503 d7, PRD S25 R30; keeps ADR-0447, ADR-0497, ADR-0302)

## What to read (and what not)

This file holds what the code was read for on 2026-12-30 (tree c712e2ea8). **Start from it; do not read the files below whole again.** Open only the function you are about to change. A coder reads the files of its own unit; the main session needs none of them.

| For | Open |
|---|---|
| User's decisions, main's defaults | `README.md` of this folder |
| The look and the sizes | `mocks.html` A of 2 and 3, `mocks-tree-window.html` 4 (in a browser, not as text) |
| The guidance to move into `ui-rules.md` | `window-rules-draft.md` |

Lines marked (check) were concluded, not seen in the code or on the screen: the coder of that unit checks them first.

## Scope

- In: one shared light window (shell part, frame, placement); launch-blocked moved onto it; the preset window; the graph window; the LLM commands and their help; the guidance in `ui-rules.md`.
- Out: the shared tooltip (T-391); the phone (D12); remembering places; the wording and contents of the launch-blocked window (T-367, T-374).

## Decisions

"User" = decided by the user on 2026-12-30 (README). The rest is main's, with its basis.

**D1. One shell part owns every light window.** New `src-tauri/src/light_window.rs` (no Tauri): the ledger `LightWindows` and the port `LightWindowHost` (`require_ui`, `open`, `raise`, `close`). Key = kind + its subject: `LaunchBlocked(agent)`, `AgentPresets(agent)`, `ReferenceGraph`. It keeps the promises of ADR-0497: one show at a time per key, the entry goes in before the build and leaves when the build fails, "reused" only for a window that `raise` found open on the main thread, never called on the main thread. The real host = `src-tauri/src/pc/windows/light_window.rs`, made from `block_window.rs`; it builds through `popout::build_runtime_webview` and `first_paint::hold_built`. `LaunchBlocks` keeps its reasons, its decision and its view, and asks this part for the window; `BlockWindowHost` and `block_window.rs` go.

**D2. One label prefix, one capability file, one page.** Labels `light-<n>`, never reused in a run; the kind comes from the ledger, not from the label. `capabilities/light-window.json` replaces `launch-blocked.json` and adds `core:window:allow-start-dragging`; no close permission, × and Esc go through the invoke `close_light_window`, which closes only the calling window. `src/main.tsx` picks `LightWindowPage` by its route before the app root. The page asks `light_window_view` which kind it is. Places that name launch-blocked labels today and move to the new prefix: `check_screen_window` and `with_block_windows` (`commands/library_view.rs`), the `Destroyed` arm (`pc/run.rs`), `mobile/window.rs`. The commands open to a light window = today's three (`libraryView.reveal`, `slot.focusLast`, `agentPresets.setCollapse`).

**D3. The frame** (user: a thin title row with title and close; movable). `src/components/window/LightWindowFrame.tsx`: title row 32 px, `dragProps`, the exported `CaptionButton` with the closing look, content below. Esc closes unless a control inside used it; a press elsewhere does not close. The first focus goes into the content, never `<body>`. A kind gives title, size, content. Resizable at the edges like a pop-out: the frame that `caption_style::finish` chooses is kept, today's `decorations(false)` and `resizable(false)` go (check: that frame leaves no system title bar). No minimize or maximize button.

| Kind | Title in the row | First size | How many |
|---|---|---|---|
| Presets | Presets - <agent> | 420 x 520 | one per agent |
| Reference graph | Reference graph | 960 x 640 | one |
| Launch blocked | Launch blocked - <agent> | 420 x 520 | one per agent |

The OS title adds " - Engram" (PRD S25 SD42). Sizes = the mocks the user chose from.

**D4. Place** (user: right of what was pressed, else left, else the middle of the window that asked). One pure function in `light_window.rs`, replacing `place_block_window`:
- What is kept free = the row for Presets and Launch blocked, the whole asking window for the graph. Top edges level, gap 4 px (today's value).
- "Room" = the whole width fits in the work area (screen without taskbar) of the monitor that holds what was pressed. The height is moved up into the work area; it never decides the side.
- Middle = 45 % of the free height above (C61, as S100). Larger than the work area = cut to it.
- No rectangle (an LLM asked) = the middle of the owner; no usable owner frame = the middle of the primary work area.
- Changed against today: with no room on either side the window is centred, not pushed over the row; the taskbar is left out (today `placement::monitors` gives the full screen).
- Already open = brought forward where it stands (user).

**D5. Owner** = the tab window it was asked from; a light window passes its own owner on; an LLM's = main. Windows cannot change an owner later, so a window whose owner is minimized or hidden is not raised but closed and opened anew under the window that asks now. Basis: Win32 owned windows, research report section 4.

**D6. Hide all, show all, Close windows.** `ui_windows` takes light windows in, before their owners' turn, so main stays last and keeps the focus; hidden ones come back with a show. Close windows destroys them and the rebuild does not bring them back, as launch-blocked today. Fixes the launch-blocked window left on the screen (check: seen in code only).

**D7. Zoom.** A light window opens with the zoom level of the window that asked, its first size times that zoom, cut to the work area. Zoom keys do not work in it. Basis: ADR-0578 (zoom belongs to a window); otherwise its text would be smaller than the tree beside it. Convention unverified.

**D8. The graph view without a slot.** `GraphView` takes a viewer id instead of a slot id. A slot's viewer id = its slot id; the window's = an id the shell makes when it opens the window. `GraphViewers` (`layout/reference_graph.rs`) gets one entry for the window: id, label, last touch. Registering, taking, touching and queueing accept it when the caller is that window; pruning after a layout change leaves it alone; it goes when the window is destroyed. The last touch is compared with that of `find_focus`, which stays for slots only.

**D9. Which viewer shows it.** The choice moves into the shell: one async invoke `reference_graph_show` chooses, opens if needed, queues the request and tells the viewer. `readLayouts`, `graphSlotsInOrder` and `chooseViewer` in `referenceGraphCommands.ts` go, and with them a second copy of the shell's order. The bridge's deadline is checked before a window is built and again before the request is queued.
- A person's "Show in reference graph" = always the graph window, also when a graph stands in a slot (told to the user, not objected to). It takes the focus.
- `referenceGraph.show` from an LLM = the viewer touched last, else the first graph slot, else the graph window; `viewer=window` asks for the window. No focus (ADR-0302). It keeps "exactly one viewer changes" (user 2026-11-27, ADR-0427).

**D10. LLM commands** (a new command generation in `bus/mod.rs`, `prompts/engram-help.md`):
- `agentPresets.open` without an area = the preset window; answer `shown` (Opened, Reused) and `window`. With an area = an area as today, with today's answer fields; they are optional from now on.
- `referenceGraph.show`: `slot` is null for the window; `no-empty-slot` is gone on a PC.
- `window.list` also lists light windows (label, kind, agent, owner) apart from the tab windows, and `window.close` takes such a label. Basis: LLM-first control; what an LLM opens it must be able to find and close.
- `layout.setSlotContent` still puts presets or a graph into a slot.

**D11. Edits when the preset window closes.** Edits go out one at a time, so one may still wait. × and Esc wait until the edits already made are answered; a failed one keeps the window open with its line. A second press closes at once. Bound = the time limit each edit already has, no new number. A folder typed but not applied counts as left (R33: applied when left); Esc in the field only cancels the typing (check `WorkspaceField.tsx`). Closed by its owner or by Close windows = waiting edits are lost, as in a slot today; known limit.

**D12. Phone: unchanged.** It has no other windows, so both keep going into an empty slot, with today's refusal. Goes with the rework of the phone's screens (user: 「터치 관련된건 나중에 얘기하는게 좋을텐데」). One line in `docs/tracking.md`.

**D13. Keys.** Light windows install no keymap, as launch-blocked today: its commands act on tabs. The graph's nodes answer Enter, Shift+Enter and Space themselves when `isKeymapInstalled()` is false, the way that function's comment describes. Known limit: keys the user changed for the graph do not apply in the window.

**D14. "Go to location" on an agent in the graph window.** Today: that agent's preset slot, else its row in the tree of the same page. New order: its preset window if open, its preset slot, its tree row. The graph window has no tree, so it asks for the row through the bus (`agentTree.select`; check that main's page answers it). PRD S25 SD17 stays: nothing new is opened.

## S100

`origin/v0.5.0/fix/pc-connection-page` is not in master (2026-12-30) and changes `ports.rs`, `placement.rs`, `popout.rs`, `run.rs`, `AgentList.tsx`. So: the placement and the reading of work areas live in the new files, those five get only the lines they need. When S100 is in master, take its `Display` and `Desk` (`state/landing.rs`) in place of ours.

## Units (one after the other; build and tests green after each)

1. **Shared part + launch-blocked** — D1 to D7. Seen: the launch-blocked window has a title row, moves, stands clear of the taskbar.
2. **Preset window** — `agentPresets.open`, `AgentList.tsx` `openPresets` with the row's rectangle, D11, `window.list` and `window.close`. No detail card (`noCard`); all four edits on. Ends T-371 on a PC.
3. **Graph window** — D8, D9, D13, D14 and every caller of `showInReferenceGraph`.

The guidance (`ui-rules.md`), new convention rows and help texts go with the unit that makes them true. Comments to correct: heads of `launch_block.rs`, `LaunchBlockedPage.tsx`, `reference_graph.rs`, `isKeymapInstalled`.

## Test plan

| What | By |
|---|---|
| Placement: right, left, middle, taskbar, two monitors with different scale, larger than the work area, no rectangle | unit tests of the pure function (move the ones of `place_block_window`) |
| One per key, reuse, gone window, failed build, owner minimized | ledger tests with a fake host (move the ones of `LaunchBlocks`) |
| Viewer choice, touch, request only to the right window, pruning | shell tests in `reference_graph.rs` |
| Command answers with and without an area | `layout_commands.rs`, `layout_apply.rs`: the tests that pin "one more" and `no-empty-slot` change on purpose |
| Frame: Esc order, first focus, close waits for edits | component tests |
| Move, resize, owner minimized or closed, hide and show all, a narrow tree window at both screen edges | live app, on a test result page |

## Risks

- An owned window with the pop-outs' frame has not been built here yet: try it first in unit 1.
- A page of its own per window costs memory and a moment until the first paint; measure the time to the first paint of the preset window in unit 2.

## For the user after the review

Nothing blocks. To tell: D9 (an LLM uses the graph the user touched last, the menu always the window) and D11 (× waits for a running change).

## Review record

None yet.
