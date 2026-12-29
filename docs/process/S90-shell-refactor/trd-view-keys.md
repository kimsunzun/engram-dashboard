# TRD - F6, one slot over the whole tab, full screen, zoom (S90 item 8, part 4)

- Status: draft 3 (after the second review) · 2026-12-29 · canonical ADRs: 0568 (default keys), 0569 (keyboard focus), 0035 (the shell owns the layout), 0302 (window control), 0224 decision 3 and 0073 (control slots and the focused slot), 0564 (one resize step)
- Sources: R1 = `docs/research/shortcut-precedents-2026-12-28.md` · R2 = `focus-zoom-fullscreen-2026-12-28.md` · R3 = `pane-fill-fullscreen-zoom-2026-12-29.md`. All are from documentation and source; nothing was run.

## 1. Scope
Four features, each with a key, a command an LLM can call, and tests. No settings screen for keys. Not here: F2 / Del in the agent tree, terminal copy and paste (their own pieces of item 8).

User decisions they rest on: the bar for a convention (ADR-0568); F11 hides the tab bar as Windows Terminal does (「그러면 확대하고 차이가 없잖아. 터미널 같이 하면 될것같은데」). One slot over the whole tab was offered with a recommendation and the user said to go on (「쭉쭉 알아서해」): it is marked decision pending in the commit and the report.

## 2. Decisions

### A. F6 / Shift+F6 - the next / previous slot
1. Order = the shell's screen order (`slot_spatial` ordinal), wrapping. Basis: Visual Studio "Next split pane: F6" and Chrome's split view (R1, R2 B4) for splits; VS Code and Zed for a fixed order that takes in the side bar (R2 B1). Every slot of the shown tab takes part, control slots included.
2. Global rows, so also from a terminal and a text input. VS Code does so; Windows Terminal, GNOME Terminal and Konsole leave F6 to the shell (R1 b). VS Code decides (ADR-0568 decision 4).
3. The command moves the DOM focus. For a content slot (`isContentSlot`: empty, agent) it also sets the shell's focused slot, as a click does. For a control slot it does not, as a click does not (ADR-0073; the shell itself accepts any slot, ADR-0224 decision 3 is not enforced there and stays so).
4. The ring stays on the last content slot while the keys are in a control slot: it says which slot "Open" and the slot commands act on. VS Code keeps the full mark of the last active editor while its side bar has the focus (R3 4). The control slot shows the focus on its own row or control.
5. Arrival: what had the focus last in that slot, if it is still there and drawn; else its input (a terminal's textarea, the chat's box); else, in the tree, `[role="tree"]`; in settings and usage the first control; else the slot's root, our own last resort as in `returnFocus.ts`. Basis of the others: R2 B2 (work areas go to the last position, tool bars to the first control). The empty slot gets a root with `tabindex="-1"`.
6. A move to another slot ends an expansion first (decision 10).

### B. Ctrl+Shift+Enter - the focused slot fills the tab, and back
7. The state is one flag of the shell's view, `expanded`: "the focused slot fills the tab". There is no second slot id, so the filled and the focused slot cannot differ. It is in `ViewSnapshot`; `slot_rects` and the spatial words keep the real layout.
8. Only a content slot can be expanded. Expanding a slot that is not the focused one (slot menu, an LLM) focuses it in the same write. On a control slot the key does nothing and the menu item is not there.
9. The page draws the filled slot over the whole canvas; the others and the dividers get `display: none`. Hidden terminals keep running at the size they have (tmux, WezTerm, herdr, Konsole, R3 3); the filled one is resized through the one step of ADR-0564.
10. When it ends - every row is one line in `layout/manager.rs` where the write happens, and one test:

| Write | Expansion |
|---|---|
| `split_slot` | ends (all ten products, R3 1a) |
| `close_slot` of any slot of the tab, also as the last step of `move_slot` | ends (R3 1b; for a hidden slot six end and three stay) |
| `move_slot` whose close was skipped | stays |
| `set_focused_slot` to another slot | ends (VS Code, Orca, Zed, tmux and WezTerm by default; Windows Terminal, iTerm2 and herdr take it along, R3 1c) |
| content put into another slot of the tab, by a person or an agent (`set_slot_content`, `assign_agent`, `reveal_slot`, the graph and library openers) | ends (Windows Terminal, tmux, WezTerm, Konsole and herdr end it for a pane a script opens, R3 1d; for content in a pane that exists no product was found) |
| content put into the filled slot itself (slot menu, bus, `open_unique`, `open_agent_presets`, `reveal_in_library` taking the filled empty slot) | stays when the new content is a content slot, else ends |
| a slot is shown without a focus or content write: F6 to a control slot, `show_settings` on the slot that has the settings, `showTabOf` of the leave prompt | ends when it is not the filled slot. No write in `manager.rs` carries it: the F6 command, `showTabOf` and `show_settings` (`layout/apply`) each call collapse |
| `set_usage_slot` (flags of the usage view only) | stays |
| `dock` onto the tab's canvas | refused while expanded; the drag shows no guide there, the tab bar still takes it (herdr refuses a move into a zoomed tab, R3 1d) |
| `dock` on a tab bar or into a new window; tab switch; rename; ratio; window move | goes with the tab, stays |
| the expanded tab docked into another tab | gone with the tab |
| `prepare_detached_view` (a new tab of one slot) | off |
| `from_restored`, `adopt_restored` | kept (VS Code, Orca, herdr, Windows Terminal, R3 1f): an optional field of `TabEntry`, read leniently (`lenient_bool`), file version unchanged; dropped unless the focused slot, after `fixup_focus`, is a content slot and the tab has two or more slots |

11. A tab with one slot: nothing happens (R3 1g).
12. While it is on, the tab shows a button that ends it (Orca, R3 2), and the slot menu has "Expand slot" / "Collapse slot" (Orca: "Expand Pane" / "Collapse Pane").
13. In the reference graph Ctrl+Shift+Enter is `referenceGraph.focusNode` today. The graph gives that key up; its other rows stay. In the chat box and name fields the key goes to the app.

### C. F11 - full screen
14. The window covers its monitor, taskbar included (`set_resizable(false)` in the same job, or the top 4 px belong to tauri's resize strip), and the title row with the tabs is hidden (Windows Terminal, R2 D3). F11 again leaves. The tab keys go on working.
15. Leaving goes back to maximized when it was maximized, else to the old place and size (Windows Terminal, R3 5). The model's `maximized` marker and bounds are the memory of that: while full screen is on neither is written, but `window:frame` is still pushed. Entering and leaving are one main-thread job each; from maximized the job unmaximizes first, and leaving maximizes again. Events come after the job, so `placement::record` asks `is_fullscreen` and does not go by a flag of the job. After leaving the minimum size is applied again.
16. Not kept over a restart: VS Code's default; Windows Terminal keeps it only when it restores a saved layout (R2 D1).
17. **F11 also acts while a dialog is open** (Chrome by its code, R3 5; VS Code and, by its code, Windows Terminal do not): the title row is hidden, and the user settled that a window can always be moved and minimized under a dialog (ADR-0540, 「어쨋든 최소화 이동은 되는게 맞음.」). It is the one row the Modal pause lets through, by a flag on the command: `handleKeydown` then resolves the row before it asks for the pause.
18. The title row is hidden with `display: none`, never unmounted (its tab bar installs the page's receiver of `window:frame`), and publishes height 0, so dialogs and popups start at the top edge.
19. Other window commands while full screen: maximize and unmaximize leave it first; minimize and hide keep it (measured). The system Restore does nothing: the shell gets no event for it (Windows Terminal leaves by it, R3 5). `frame_state` reads it as neither normal nor maximized, so no minimum size is applied. An LLM's call never brings the window to the front (ADR-0302 decision 5); entering activates the window (measured), so for a window in the background, and for a minimized, hidden or not yet painted one, it is refused with the reason. `place_main` during a restore and a docked window's move leave full screen first.
20. This replaces "there is no entrance to fullscreen" (S21 window-chrome PRD AC38).

### D. Ctrl+= / Ctrl+- / Ctrl+0 - zoom
21. The whole page of one window, terminals included (VS Code, R2 C1, C4). Factor 1.2^level (R2 C2), levels -3 to 6, that is 58% to 299% (herdr-app: 0.5 to 3, its `defaults/AGENTS.md`), saved per window as an optional field of `WindowEntry`, clamped when read and when set, because `set_zoom` reports no failure (R3 6).
22. A window made by tearing off a tab or popping out a slot starts with the zoom of the window it came from; any other new window starts at level 0 (VS Code, R3 6). It is set before the first paint in each way a window appears: main at start, a restored pop-out, restore while running, a prewarmed window taken into use, tear-off, pop-out, windows rebuilt after Close windows.
23. The title row and its buttons take the same factor, also below 100% (herdr-app: "scales the whole app"). VS Code keeps its bar at full size below 100% (R2 C4); that needs a second pixel unit inside the page (tab widths, tab drag, dialog edge, minimum size) and is not worth it.
24. Keys: Ctrl+=, Ctrl+Shift+=, numpad plus; Ctrl+-, numpad minus; Ctrl+0, numpad 0 (Chrome, R2 C6). Numpad plus folds onto `=` in `keyEvent.ts`, as numpad minus does onto `-`. No Ctrl+wheel (products split, R2 C5).
25. **The page converts, the shell gets and gives window pixels only.** `window:frame` carries the factor. Converted in the page, each at the place it is built:

| Value | Way | Rule |
|---|---|---|
| minimum window size | page to shell | times factor; sent again after each zoom step; the window grows if it is now too small |
| `restored`, `insets` of `window:frame` | shell to page | stay window pixels; page values that are added to them are multiplied first (`useTabDragSource`) |
| size and grab point of a torn-off tab | page to shell | window pixels; a `restored` size is not multiplied again |
| `original` in the drag type (`tabDragData`) | page to page | window pixels, divided by the receiving window's factor |
| anchor of the launch-block window | page to shell | times factor |
| canvas and UI metrics reports, bands, split ratio | page to shell | stay page pixels: compared within one window |
| `seam_share` (`layout/target.rs`), a tab docked between two windows | shell | the one place that compares two windows' canvases: each is multiplied by its own window's factor |
| snap overlay | page to shell | unchanged: `devicePixelRatio` holds the zoom (measured) |
| `screen.avail*`, `outerWidth`, `screenX` in the page | - | window pixels already, never mixed with `innerWidth` or a rectangle without the factor (`useTabDragSource` does today) |

26. No zoom indicator in this unit. Chrome and VS Code show one (R2 C3); it was shown to the user with pictures apart from this (`zoom-indicator-mocks.html`), and what they decided on 2026-12-29 is in `README.md`, "The zoom percentage". It is not built.

### All four
27. F11, Ctrl+Shift+Enter and the zoom keys run once per press (`oncePerPress`; Chromium's `kRepeatableCommandIds` in `accelerator_table.cc`, read 2026-12-28, holds find next / previous, focus next / previous pane, move tab and select tab only); F6 repeats (Chromium `IDC_FOCUS_NEXT_PANE`).
28. The keyboard focus (ADR-0569) gets two more triggers in `ShownTabFocus`: a slot was hidden or shown by an expansion, and the title row was hidden. The focus goes to the filled slot, and on collapse stays in it.

## 3. Commands and data
| What | Page command (help, for keys) | Bus verb (absolute, for an LLM) | Answer |
|---|---|---|---|
| F6 | `slot.focusNext`, `slot.focusPrevious` | `slot.focus` as it is | `{moved}` |
| Expand | `slot.toggleExpand` | `slot.expand` / `slot.collapse`, target arguments of `slot.focus` | the tab's rows as `slot.focus`; refusal for a control slot |
| Full screen | `window.toggleFullScreen` | `window.enterFullScreen` / `window.exitFullScreen` beside maximize | `WindowControlOutcome` |
| Zoom | `window.zoomIn`, `window.zoomOut`, `window.zoomReset` | `window.getZoom` / `window.setZoom {level}`, as `getTheme` / `setTheme` | `{level, percent}` |

- Read by an LLM: `expanded` in `layout.get` and `tab.list`; `fullscreen` and the zoom level in `window.list`. New verbs raise `#[since]`; `prompts/engram-help.md` changes with them.
- Shell: `View.expanded: bool`; `WindowAttrs.zoom_level: i8`; `WindowFrame.fullscreen: bool` and `WindowFrame.zoom: f64`.
- Phone: none of the four; the shell refuses with a reason.

## 4. Units (one after the other; each green and reviewed)
1. F6 (page) - Implemented. 2. Expand a slot (shell + page) - Implemented. 3. Zoom (shell + page) - Implemented. 4. Full screen (shell + page) - Implemented. Zoom and full screen changed places 2026-12-29.
ADRs before unit 1 (A with B, C, D): the decisions above that later work relies on; C also amends ADR-0303, ADR-0540, ADR-0484 decision 1 and the modal line of ADR-0505, and ui-rules R15, B amends ADR-0569 and R45.

## 5. Measured before the units (results: `measured-zoom-fullscreen.md`)
- Unit 3: tao's borderless full screen from maximized and from normal (source reading: from maximized the taskbar strip stays free, so maximized is left first), whether one job hides the step in between, tray hide / show, minimize, a window in the background, and whether tauri's top resize strip still swallows clicks in the top pixels. It covers the screen: only with the user's word.
- Unit 4: `set_zoom` on the installed WebView2: `innerWidth`, `devicePixelRatio`, `screen.availWidth`, xterm cell size, the drag picture.

## 6. Tests
- Page: order, wrap and arrival per slot kind; area rows; no guide over an expanded tab; hidden dividers; title row hidden, mounted and of height 0; F11 under a dialog; focus after expand, collapse and F11; key folding; one press one run.
- Shell: the table of decision 10, one test per row; save and read with and without the new fields; bounds and marker untouched while full screen but the frame pushed.
- The table of decision 25, one test per row at levels -3, -1, 0, 1 and 6, and a tab dragged between windows of different zoom.
- App (CDP, app hidden) for units 1, 2 and 4; unit 3 with the user's word, else a row in `docs/unverified-tests.md`.

## 7. Risks
- Resizing a terminal's columns can lose or double wrapped lines on Windows (T-358): each expand and each zoom step does it, as dragging a divider does.
- `manager.rs` writes the focus in five places and has no common write path with a tab id: the table of decision 10 is held by its tests, not by one function.
- WebView2 may take F6, F11 or Ctrl+0 with a real keyboard first: not known until the user tries it.

## 8. Reference
`docs/architecture.md`: none. Promise comments on `View.expanded`, `WindowAttrs.zoom_level` and the pixel function.

## Review record
Passed 2026-12-29 · full, one family only (no cross-family check: user setting) · PASS on draft 3, its four remaining notes worked in.
