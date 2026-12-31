# TRD — "Presets…" and the reference graph in light windows (S102)

Status: Implemented · 2027-01-01 (unit 3 replaced by unit 4, D17; title row D18) · canonical ADRs: to be written after the review (changes ADR-0503 d7, ADR-0502 d9 and d10, ADR-0497 d4, ADR-0499 d1, PRD S25 R30; amends ADR-0493 for the graph window, which is chosen outside the shared chooser; keeps ADR-0447, the rest of ADR-0497, ADR-0302 with d9)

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

**D1. One shell part owns every light window.** New `src-tauri/src/light_window.rs` (no Tauri): the ledger `LightWindows` and the port `LightWindowHost` (`require_ui`, `open`, `raise`, `close`). Key = kind + its subject: `LaunchBlocked(agent)`, `AgentPresets(agent)`, `ReferenceGraph`. It keeps the promises of ADR-0497: one show at a time per key, the entry goes in before the build and leaves when the build fails, "reused" only for a window that `raise` found open on the main thread, never called on the main thread. The real host = `src-tauri/src/pc/windows/light_window.rs`, made from `block_window.rs`; it builds through `popout::build_runtime_webview` and `first_paint::hold_built`. `LaunchBlocks` keeps its reasons, its decision and its view, and asks this part for the window; `BlockWindowHost` and `block_window.rs` go. Its push of a new view (`refresh`, event `launch-blocked:updated`, the rising revision) stays with `LaunchBlocks` behind a small port of its own: published before the page can read it, sent on a reuse and when a dry run clears the reasons.

**D2. One label prefix, one capability file, one page.** Labels `light-<run marker>-<n>`, as the pop-outs' (`layout/labels.rs`, whose `run_marker` is opened for it): a label is an argument on the bus, and one of an earlier run answers `CONFLICT` (ADR-0302 d9). The kind comes from the ledger, not from the label. `capabilities/light-window.json` replaces `launch-blocked.json` and adds `core:window:allow-start-dragging`; no close permission, × and Esc go through the invoke `close_light_window`, which closes only the calling window. `src/main.tsx` picks `LightWindowPage` by its route before the app root. The page asks `light_window_view` which kind it is. Places that name launch-blocked labels today and move to the new prefix: `check_screen_window` and `with_block_windows` (`commands/library_view.rs`), the `Destroyed` arm (`pc/run.rs`), `mobile/window.rs`. The commands open to a light window = today's three (`libraryView.reveal`, `slot.focusLast`, `agentPresets.setCollapse`).

**D3. The frame** (user: a thin title row with title and close; movable). `src/components/window/LightWindowFrame.tsx`: title row 32 px, `dragProps`, the exported `CaptionButton` with the closing look, content below. Esc closes unless a control inside used it; a press elsewhere does not close. The first focus goes into the content, never `<body>`. A kind gives title, size, content. Resizable at the edges like a pop-out: the frame that `caption_style::finish` chooses is kept, today's `decorations(false)` and `resizable(false)` go (`caption_style::style` removes the system title bar itself). Smallest size = 320 x 240, so the title and × stay reachable (own value, unverified). No minimize or maximize button.

| Kind | Title in the row | First size | How many |
|---|---|---|---|
| Presets | Presets - <agent> | 420 x 520 | one per agent |
| Reference graph | Reference graph | 970 x 750 (D16) | one |
| Launch blocked | Launch blocked - <agent> | 420 x 520 | one per agent |

The OS title adds " - Engram" (PRD S25 SD42). Sizes = D16.

**D4. Place** (user: right of what was pressed, else left, else the middle of the window that asked). One pure function in `light_window.rs`, replacing `place_block_window`:
- What is kept free = the row for Presets and Launch blocked, the whole asking window for the graph. Top edges level, gap 4 px (today's value).
- "Room" = the whole width fits in the work area (screen without taskbar) of the monitor that holds what was pressed. The height is moved up into the work area; it never decides the side.
- Middle = 45 % of the free height above (C61, as S100). Larger than the work area = cut to it.
- No rectangle (an LLM asked) = the middle of the owner; no usable owner frame = the middle of the primary work area.
- Changed against today: with no room on either side the window is centred, not pushed over the row; the taskbar is left out (today `placement::monitors` gives the full screen).
- Already open = brought forward where it stands (user).

**D5. Owner** = the tab window it was asked from; a light window passes its own owner on; an LLM's = main. Basis: Win32 owned windows, research report section 4. Windows cannot change an owner later, so **an open window keeps its owner whoever asks next, and is never closed and built anew to be shown**: if its owner is minimized or hidden, bringing it forward first raises the owner by the existing `WindowAction::Raise` (which also shows the other hidden windows and keeps the usage display right), then the window. The same goes for a first open under such an owner. An LLM's `agentPresets.open` and `agentPresets.showBlocked` do it without taking the foreground; an LLM's `referenceGraph.show` raises nothing that is open (ADR-0502 d10): it only hands over the request. This is the user's "open again = brought to the front where it stands", and no edit is lost on the way.

**D6. Hide all, show all, Close windows.** `ui_windows` takes light windows in, before their owners' turn, so main stays last and keeps the focus; hidden ones come back with a show. Close windows destroys them and the rebuild does not bring them back, as launch-blocked today. Fixes the launch-blocked window left on the screen (confirmed in the code: `ui_windows` keeps only main and pop-outs).

**D7. Zoom.** A light window opens with the zoom level of the window that asked (ADR-0589 allows the source window's), its first size times that zoom, cut to the work area. Zoom keys do not work in it. The scaled size and the missing keys are S102's own policy, convention unverified: without the first the content would not fit, and the keys belong to the keymap that is not installed (D13).

**D8. The graph view without a slot.** `GraphView` takes a viewer id instead of a slot id. A slot's viewer id = its slot id; the window's = an id the shell makes for it. `GraphViewers` (`layout/reference_graph.rs`) gets one entry for the window: id, label, last touch, pending request. Registering, taking and touching accept it when the caller is that window; pruning after a layout change leaves it alone. The last touch is compared with that of `find_focus`, which stays for slots only.

**D9. Which viewer shows it, and in which order.** The choice moves into the shell: one async invoke `reference_graph_show`. `readLayouts`, `graphSlotsInOrder` and `chooseViewer` in `referenceGraphCommands.ts` go, and with them a second copy of the shell's order. `resolveNode` stays the first step, so an unknown target is refused before anything opens.
1. Take the turn of the graph window's key (D1), so two first calls open one window.
2. Under one layout lock: check the deadline, choose, and store the request with the viewer. For a window not open yet, its entry (id, label, request) goes in here, before the build, so a page that registers early finds it. This is the commit point: after it nothing asks the deadline again.
3. Lock released: build, or bring forward for a person, then tell the viewer. No OS window call under the layout lock (ADR-0006). If the window turns out to be gone, the request moves under the lock to a new entry with a new id and label, which is then built.
4. A failed build removes the entry with its request and is the answer. Every removal names the label, so a late `Destroyed` of an earlier window takes nothing from a new one. A newer request replaces a waiting one, as today.

Who is served:
- A person's "Show in reference graph" = always the graph window, also when a graph stands in a slot (told to the user, not objected to). It takes the focus.
- `referenceGraph.show` from an LLM = the viewer touched last, else the first graph slot, else the graph window; `viewer=window` asks for the window. No focus (ADR-0302). It keeps "exactly one viewer changes" (user 2026-11-27, ADR-0427).
- Person or LLM = `RunContext.human`, passed on explicitly. A missing request id proves nothing: an `__engramCmd` call has none either.

**D10. LLM commands** (a new command generation in `bus/mod.rs`, `prompts/engram-help.md`):
- `agentPresets.open` without an area = the preset window; answer `shown` (Opened, Reused) and `window`. With an area = an area as today, with today's answer fields; they are optional from now on.
- `referenceGraph.show`: `slot` is null for the window; `no-empty-slot` is gone on a PC.
- `window.list` gains a list of its own, `light_windows` (`window`, `kind`, `agent`, `owner`); the rows of the tab windows stay as they are. `window.close` takes such a label and goes the way of × (D11); `if_empty` with it is `INVALID_ARGUMENT`. Basis: LLM-first control; what an LLM opens it must be able to find and close.
- `viewer` is declared and checked in `referenceGraphCommands.ts` (`parseShowArgs`, the registered help). The answer means "sent there", as today.
- `layout.setSlotContent` still puts presets or a graph into a slot.

**D11. Edits when the preset window closes.** One way to close: the page finishes what was sent, then closes itself. ×, Esc, `window.close` and the launch-blocked window's `NoWindow` answer all go that way (the shell asks the page by an event). The page waits for the edit queue (`useAgentPresetEdits`) and for a working-folder change on its way (`agent.setWorkspace` runs outside that queue); a failed one keeps the window open with its line. A second request to close closes at once. Bound = the time limit each edit already has, no new number.
- "Closing" is a state of the ledger entry. The entry stays while the page waits, so no second window of that key opens meanwhile, and leaves in the same main-thread step that issues the destroy (ADR-0497 d2: a destroy only posts, and a show in that gap must not find the dying window). The page listens, then reads the state with `light_window_view`, so a request sent before it listened is not lost. A show that comes meanwhile ends the state, and the shell then refuses the page's late close.
- The second request is the shell's own destroy, so a page that hangs closes too; edits still running are then lost.
- `window.close` answers a new outcome `Closing` when the window did not go at once; asking again closes it.
- A folder typed but not applied is dropped, as today: that field applies only on Enter, [Apply] or a pick, and a half-typed path may name a wrong folder. Esc in the field cancels the typing first (seen in `WorkspaceField.tsx`).
- Still lossy: a second close, closed with its owner, Close windows, a killed process (the last three as a slot is today).

**D12. Phone: unchanged.** It has no other windows, so both keep going into an empty slot, with today's refusal. Both new invokes have a phone twin under the same name, as `show_launch_blocked` has (`mobile/invokes.rs`, `mobile/run.rs`): `show_agent_presets` fills the first empty slot, `reference_graph_show` uses an open graph slot or fills an empty one, for a person too. `src/device/phoneInvokes.test.ts` compares the two sides. Goes with the rework of the phone's screens (user: 「터치 관련된건 나중에 얘기하는게 좋을텐데」). One line in `docs/tracking.md`.

**D13. Keys.** Light windows install no keymap, as launch-blocked today: its commands act on tabs. The graph's nodes answer Enter, Shift+Enter and Space themselves when `isKeymapInstalled()` is false, the way that function's comment describes. Known limit: keys the user changed for the graph do not apply in the window.

**D14. "Go to location" on an agent in the graph window.** Order: its preset window if open, its preset slot, its row in a tree; nothing new is opened (PRD S25 SD17). A bus call cannot do the last step: it always goes to main and moves no focus. So one shell invoke for light windows, `show_agent_place {agent}`, does all three: raises the preset window only if it is open, else the slot (`slot.focusLast`), else asks the pages for the row, the graph window's owner first, then main: an event of its own, `agent-tree:show-row {agent, ask}`, answered by the invoke `agent_row_shown {ask, shown}`; the page treats it as a person's. No answer in 1 s (own value, unverified; the page only looks in its tree) counts as "not here". It brings the window that answered forward. None = the graph says so, as today.

**D15. The person's way to ask.** "Presets…" today goes through `library_screen_command`, which hands on neither the calling window nor a rectangle. New invoke `show_agent_presets {agent, anchor}`, built like `show_launch_blocked`: the calling window comes from Tauri, the rectangle is checked, the focus is a person's. `agentPresets.open` leaves the screen's command list; on the bus it stays the LLM's way to the same function.

**D17. The graph window docks** (user 2026-12-31, on the QA page: 「탭이 끌어지고 도킹이 되면 될듯」; before it 「참조그래프는 메인 기능이잖아」, 「그냥 툴팁인데 도킹되게 할까」, 「구지 탭 지저분하게 없어도 될것같아서」; Presets stay as built: 「프리셋 팝업은 탭이 있는게 이상함. 애초에 그냥 잠깐 보는거니깐」). Replaces D8 and D9's window part and the graph rows of D3 to D6. Basis: `docs/research/graph-window-dockable-or-light-2026-12-31.md`: most tools read let their graph view dock.
- The graph opens in an ordinary pop-out with one tab that holds only the graph, made as the settings window is (ADR-0587): only the core of `open_settings_popout` (`layout/apply/settings_screen.rs`: label, open, insert, fill, settle or withdraw) becomes shared; the lookup, the raise, the remembered size and the rescue of a stranded window stay with the settings, whose behaviour does not change. The graph extends `show_in_graph_slot`, which chooses and stores under one lock for the phone already. Size `Large`, times the zoom of the window that asked, at that zoom level (as D7), cut to the work area. No owner: like any pop-out it can go behind another window, and it comes back after a restart.
- **Place** = D4, beside the asking window, else its middle: `place_light_window` with the whole window as what is kept free, handed to `WindowHost::open_at` through one new port method. The outer frame of a pop-out is allowed for.
- **Look: a compact title row** while a pop-out holds one tab and that tab holds only the graph: the tab's title at the left, × at the right, nothing else (no tab shape, no tab ×, `+`, gear, window number, minimize, maximize). A mode of `TitleRow` / `TabBar`, so the title stays the tab's drag source; not `LightWindowFrame`. The row keeps the usual height, so nothing jumps when it changes. A second tab or a split brings the usual row back; back to one tab with only the graph = compact again. The window's minimum width is that of the usual row in both modes, measured again at every change of mode, so a second tab never lands in a window too narrow for its row.
- Dragging the title docks it elsewhere, as a tab or beside a slot; the emptied window closes itself (as today). What the graph showed comes along (selection, focus chain, search text, hidden kinds, Unused, and a request not applied yet): the shell keeps it per graph slot, in memory only, until the slot stops holding a graph; the canvas is fitted anew. Dragging the empty part moves the window, a double press maximizes and restores. A tab dropped on the title joins the window: the drop zone ends at the title's right edge, where the tabs are (the user's ADR-0303 decision 6 stays). A right click on empty canvas opens the slot menu (split, pop out). A double click on the title does not rename while the row is compact.
- **Menu, for a person:** a graph that is open anywhere, in a slot or a window, comes forward with the new node (touched last, else the first); none open = the window. This drops "always the window" of D9, which was main's own.
- **Order for a new window** (the slot does not exist before the build, so the request cannot be stored first): take the opener's turn; under the layout lock check the deadline and choose; a graph is open = store the request with it there. None open = this check is the commit point: release the lock, build, then under the insert lock look again: fill the new slot and store the request in that same lock, or, if a graph appeared meanwhile, store it with that one and withdraw the new window. Notify and tell the viewer after the lock. A failed build stores nothing. The opener's mutex blocks, so `reference_graph_show` runs on the blocking pool, as `commands/layout.rs` does for the settings.
- **LLM:** the same choice, and nothing that is open changes but the graph's content: no tab switch, no collapse of an expanded slot, no raise, no focus; none open = the window opens without the foreground. `viewer=window` and the null `slot` go: every viewer is a slot again.
- **Goes:** `reference_graph_window.rs`, `ReferenceGraphPage.tsx`, the light kind `ReferenceGraph`, the window entry of `GraphViewers`, `reference_graph_window_viewer`, the graph's own key handling of D13. **Stays:** the choice in the shell and its order (as written above under "Order for a new window"), `show_agent_place` (D14), which asks the pages for the row in this order: the calling window, main, the other tab windows by number (a pop-out has no owner to go by; the gate `is_light_label(caller)` before that step goes); the phone (D12).
- ADR-0594. Changes ADR-0591 decisions 1, 4, 6, 8, 9 for the graph (3, the order of places, stays); ADR-0303 (the user's "every window's tab row looks the same") and ADR-0300 decision 5 (the number always shows) get this one exception; ADR-0493's exception goes; ui-rules R41 (the gear) is absent in the compact row. Also to clean: the graph kind in `window.list` (`bus/window_verbs.rs`), the summary of `referenceGraph.show`, `prompts/engram-help.md`.
- The settings window keeps its row: not asked for.

**The rule for the next screen** (to `ui-rules.md` R60): looked at for a moment and closed = a light window; a main feature one may keep beside other things = an ordinary window that docks, compact while it is alone. A default, not an order.

**D18. One look for the title row of the small windows** (ADR-0599; user 2027-01-01: 「뭔가 좀 이뻐야 되지 않을까? 기능은 그대로 가져가고」, 「어쨋든 공용룰로 하면 될것같아」, on the built row 「뭔가 뚱뚱해서 맘에 안들었는데」). Drawn at the top of `title-row-look.html`. ui-rules R30 settles the direction (Chrome); the band is Chrome's tab strip, the icon, title and round × its side panel header, the height is thinner than both. Research: `docs/research/small-window-title-bar-look-2027-01-01.md`.
- One shared part draws it: the preset window, the launch-blocked window and the compact row of the graph window. It takes an icon, a title and the close action; no kind draws its own.
- Height 32 (WinUI's title bar and VS Code's modal editor header; Chrome's 40 was too thick for the user). Background = the tab row's band (`--tab-bar-bg`, its `--tab-bar-edge` under it), clearly parted from the content (user 2027-01-01: 「위에 바에 색칠? 되어있고 확실히 구분되는게 난 괜찮다고 생각되는데」). It is Chrome's own way for the top of a window, its tab strip (R27); the side panel's header without a band is a panel inside a window. No other line. Icon 15 px in `--tab-text-inactive`, then the title at 13 px, weight 500, `--tab-text`. The icon starts 12 px from the edge in every window. × = 24 px round hover, 15 px glyph, 6 px from the edge.
- The graph's title keeps being its tab: on hover it gets the quiet hover fill with radius 5, the sign that it can be dragged (ours, no outside source).
- Unfocused: title, icon and × dim as the tab row does, in all three (today only the graph's does).
- A second tab or a split in the graph window brings the usual row at its usual 40 px in the same colour, so only the content moves, by 8 px. This replaces "the row keeps the usual height" of D17; accepted for the thinner row.
- Light and e-ink use the same tokens; e-ink's line is black. Behaviour does not change: drag, double press, ×, Esc, menus, minimum sizes.

**D16. Sizes are picked by name** (user 2026-12-30: 「팝업이나 기타 이런저런 창을 매번 크기를 선택하는게 번거로워 보여서. 기본은 잡혀있는게 좋겠다」, 「툴팁 띄울때 해당 enum? 값 같은걸로 넣으면 통일되잖아」). A caller names a kind of size, never numbers. The numbers stand in one table per side: windows in the shell, what is drawn in the page in `src/components/ui/`. A default, not an order. Added after the review; it moves no boundary.

| Name (proposal) | Size | Used by | Basis (`docs/research/window-size-steps-2026-12-30.md`) |
|---|---|---|---|
| `tooltip` | at most 320 wide, wraps | names, short reasons | Windows (WinUI `ToolTipMaxWidth` 320). Others differ: Material 200 for a plain and 320 for a rich one, Chrome on a PC 800, most web systems 240 to 288 |
| `card` | 360 wide, as high as its content | an item's summary | today's detail card; no outside source |
| `dialog` | 400 wide, as high as its content | questions | today's default; inside Windows 320 to 548 and Material 280 to 560 |
| `narrow` | 420 x 520 | Presets, Launch blocked | the mocks the user chose from |
| `normal` | 720 x 500 | windows with tabs | today's pop-out |
| `large` | 970 x 750 | settings, the reference graph | the user's choice for settings (ADR-0587 on the S100 branch); for the graph it replaces the 960 x 640 of the mock |

S102 makes the table for windows and uses `narrow` and `large`. `tooltip` and `card` come with T-391. Existing dialogs keep their widths. The user fixed the table on 2026-12-30, to be changed after seeing the real windows: 「그냥 이대로 픽스하고 나중에 보고 이상하면 수정하던가」.

## S100

`origin/v0.5.0/fix/pc-connection-page` is not in master (2026-12-30) and changes `ports.rs`, `placement.rs`, `popout.rs`, `run.rs`, `AgentList.tsx`. So: the placement and the reading of work areas live in the new files, those five get only the lines they need. When S100 is in master, take its `Display` and `Desk` (`state/landing.rs`) in place of ours.

## Units (one after the other; build and tests green after each)

1. **Shared part + launch-blocked** — D1 to D7. Seen: the launch-blocked window has a title row, moves, stands clear of the taskbar.
2. **Preset window** — `agentPresets.open`, D15 with `AgentList.tsx` `openPresets`, D11, `window.list` and `window.close`. No detail card (`noCard`); all four edits on. Ends T-371 on a PC.
3. **Graph window** — D8, D9, D13, D14 and every caller of `showInReferenceGraph`.

4. **The graph docks** — D17: the opener shared with the settings window, the compact row, removal of the light graph kind, commands and help (new generation), R60. Tests: the choice and its races move to slots; compact row on and off (second tab, split, back); the drop zone of a compact row; place through the port; a graph docked in main is brought forward.

The guidance (`ui-rules.md`), new convention rows and help texts go with the unit that makes them true. Comments to correct: heads of `launch_block.rs`, `LaunchBlockedPage.tsx`, `reference_graph.rs`, `isKeymapInstalled`.

## Test plan

| What | By |
|---|---|
| Placement: right, left, middle, taskbar, two monitors with different scale, larger than the work area, no rectangle | unit tests of the pure function (move the ones of `place_block_window`) |
| One per key, reuse, gone window, failed build, owner minimized or hidden, close asked and cancelled by a show | ledger tests with a fake host (move the ones of `LaunchBlocks`) |
| Viewer choice, touch, request only to the right window, pruning, early registration, failed build, late `Destroyed`, deadline passed | shell tests in `reference_graph.rs` |
| Command answers with and without an area | `layout_commands.rs`, `layout_apply.rs`: the tests that pin "one more" and `no-empty-slot` change on purpose |
| Frame: Esc order, first focus, close waits for edits | component tests |
| Move, resize, owner minimized or closed, hide and show all, a narrow tree window at both screen edges | live app, on a test result page |

## Risks

- Whether Windows shows a new window whose owner is minimized or hidden is not known; try it in unit 1 with an LLM's call while main is hidden.
- An owned window with the pop-outs' frame has not been built here yet: try it first in unit 1.
- A page of its own per window costs memory and a moment until the first paint; measure the time to the first paint of the preset window in unit 2.

## For the user after the review

Nothing blocks. To tell: D9 (an LLM uses the graph the user touched last, the menu always the window) and D11 (× waits for a running change).

## Review record

2026-12-30 · full (Claude lead + Codex, then a checker) · PASS after two rounds of fixes · reviewed version = the commit that adds this line.

2026-12-31 · D17 and unit 4 · one family (Claude; the user's setting for changed TRDs) · PASS after one round.
