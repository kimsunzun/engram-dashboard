# S90 - the shell refactoring found by the 2026-12-28 survey

Items from `../../refactoring/shell-survey-2026-12-28/` that change nothing on the screen. They waited for the merge of the phone app (S75, 6b576e2ba) and go one after the other, each on its own branch (user 2026-12-28 「그럼 일단 1번부터하고 다른거 뭐있음? 한꺼번에 해야지.」).

| # | Item | Survey | Branch | State |
|---|---|---|---|---|
| 1 | One body per layout write: a click and an LLM command run the same code (`layout/apply/slots.rs`, `tabs.rs`) | modules A2 | `v0.5.0/refactor/layout-one-write` | merged 2026-12-28 (8ccee9476) |
| 2 | A forgotten slot kind fails the compiler or a test: one table on the page, one test in the shell | extensibility F1, F2, F4 | `v0.5.0/refactor/slot-kind-table`, merged into the branch of item 7 | merged 2026-12-28 (33ac175cb); the looks in the app are rows of `docs/unverified-tests.md` |
| 3 | The bus command table leaves `layout/` (now `src-tauri/src/bus/`); a test holds what `layout/` may import and that no modules import each other in a circle | modules A1 | `v0.5.0/refactor/shell-bus-module` | merged 2026-12-28 (729361af5) |
| 4 | `preset_drafts` leaves `layout/` and is split by subject | modules A3 | `v0.5.0/refactor/preset-drafts-split` | merged 2026-12-28 (0bd80e99e) |
| 5 | After the PC / phone split: shared answer types of the invokes both define, one window host, PC-only texts | pc-phone-split 2, 4, 7 | `v0.5.0/refactor/pc-phone-tidy`, merged into the branch of item 7 | merged 2026-12-28 (33ac175cb); the looks in the app are rows of `docs/unverified-tests.md` |
| 6 | Agent `manager.rs` split by subject (`manager/`) | `refactor-survey-2026-12-27.md` L1 (T-334) | `v0.5.0/refactor/agent-manager-split` | merged 2026-12-28 (dfc9e6f2b) |

Added on 2026-12-28 from `../../refactoring/page-survey-2026-12-28/` (the page, colours, mechanisms shared by page, shell and daemon):

| # | Item | Survey | Branch | State |
|---|---|---|---|---|
| 7 | One closing behaviour for every popup; Esc through the keymap (ADR-0530) | ui-parts F1, F2, F3 | `v0.5.0/refactor/popup-behaviour` | merged 2026-12-28 (33ac175cb); the looks in the app are rows of `docs/unverified-tests.md` |
| 8 | Default shortcuts by convention | `../../research/default-shortcuts-2026-12-28.md` | several | parts 1 (tabs, settings, focus), F6, one slot over the tab, zoom and F11 are on master; F2 / Del in the library: `trd-library-rename-delete.md`, built; F2 / Del in the agent tree: on master; terminal copy / paste: `trd-terminal-copy-paste.md`, built, checked in a headless browser with real shells, what is left is T-387 and rows of `docs/unverified-tests.md`; the zoom percentage and a default zoom: `trd-zoom-percentage.md`, built, checked in a headless browser, one decision pending (what a changed default does to a window zoomed by key), what is left is T-388 and rows of `docs/unverified-tests.md` |
| 9 | Dialogs: focus return and one submit flow | ui-parts F4, F6 | `v0.5.0/refactor/dialog-flow`, on top of the branch of item 7 | merged 2026-12-28 (33ac175cb); the looks in the app are rows of `docs/unverified-tests.md` |
| 10 | One refusal-to-text function; `code` and `reason` read alike | logic F2, system F2 | - | wording of the library list waits for the user's look at the app |
| 11 | One versioned save (`base::file::save`); a daemon broadcast without an arm fails the compiler | system F4 (1), F5 | `v0.5.0/refactor/one-versioned-save` | merged 2026-12-28 (da7e744fd) |
| 12 | One palette block per theme, same colours; a colour written elsewhere fails a test | colour F1, F3 | `v0.5.0/refactor/theme-palette` | merged 2026-12-28 (917780440) |
| 13 | A streaming chat leaves the page 50 ms between two drawings, and draws a replay once | performance 1 (b); (c), (d) and (e) are open | `v0.5.0/perf/chat-frame` | built: `trd-chat-frame.md`, `measured-chat-quiet-time.md`; the look in the app is a row of `docs/unverified-tests.md` |
| 14 | Smaller ones: "listen first, then read" once (`api/shellMirror.ts`), command argument checks once (`commands/args.ts`), one store of band entries (`store/failureBandStore.ts`) | logic F3, F4; system F3 (a) | `v0.5.0/refactor/page-one-way` | built. Left: `rowRequest` of the agent tree (logic F5), after `v0.5.0/fix/pc-connection-page`, which changes AgentList.tsx. `useShellSetting` (system F6 (1)) is dropped: `ChoiceRow` in GeneralTab.tsx serves both rows, a hook would save nothing |

## Decided by the user

- Popups and the other shared parts are built, not only surveyed (2026-12-28): 「아니 구현하고 이것까지 포함해서 하면될듯.」 The look may still change (「아직 대화 마무리가 안되서 그런 공용화도 바뀔수가 있음」), so each rule lives in one place.
- Item 8 (2026-12-28): 「어쨋든 단축키 다 등록하고 … 무조건 관례 기준으로 단축키 구성하면 될듯.」 So all agreed defaults are registered, and where a key also belongs to terminal programs the convention decides: the app's key moves to Ctrl+Shift there (Windows Terminal, Warp) and Ctrl+W stays the terminal's.
- Merging (2026-12-28): 「다 되면 알아서 머지하면되는데」 - an item of this topic is merged without asking once its review and the full CI run pass.
- Going on (2026-12-28): 「쭉쭉 진행하고, 완료하면 다음거 물색하고 물색하고 하면 될듯?」 - the items above run one after the other without asking; when they are done, look for the next ones and go on. What changes the look or needs a choice of the user is still asked first.
- Bugs and tracking items belong to the tracking session (wt2), not here.

Open: how a tab shows that one slot fills it - the user finds the button beside the × odd (2026-12-30 「이거 뭔가 이상한데 관행 맞는지 확인해보고」); offered: a sign before the name without a button (Windows Terminal, recommended), a button in the slot's corner (VS Code, Zed, Konsole), as now (Orca alone); sources in `../../research/pane-fill-fullscreen-zoom-2026-12-29.md` 2; the colour of a failed action (red or amber, colour F4); the page's library data layer and the criterion of the frontend split (T-148, logic F1).

Next after the work in hand (user 2027-01-02, passed on by the tracking session: 「3번 공용툴팁은 리펙토링한테 다음 작업으로 기억하라고 넘겨」): one shared tooltip for the whole app, T-391. Confirm the start with the user first. Proposed order: how known apps do it and mocks, then the shared part (`src/components/ui/PopupSurface.tsx` has a tooltip mode) with the agent tree's row first, then the rest; the touch part waits for the phone's screens.

## Documents

- Item 1 has no TRD: no behaviour changes and no open decision (ADR-0081 decision 3 already asks for one path).

## Item 8, default shortcuts - what is settled

The user (2026-12-28): all by convention, all agreed keys registered. Source: `../../research/default-shortcuts-2026-12-28.md`.

- Everywhere but the terminal: Ctrl+T new tab, Ctrl+W close tab, Ctrl+Shift+Tab previous tab (Ctrl+Tab exists), Ctrl+1 to 8 and Ctrl+9 = last tab, F2 rename, Del delete, Ctrl+, settings, Shift+F10 and the Menu key context menu, Ctrl+Plus / Minus / 0 zoom, F11 full screen, F6 / Shift+F6 next / previous slot.
- In the terminal (area `terminal`): Ctrl+W and Ctrl+T go to the program (unbind rows); Ctrl+Shift+T opens a tab there and Ctrl+Shift+W closes the focused slot, or the tab when it is its only slot (Windows Terminal `closePane`, Konsole; first written here as "closes the tab", which no known product does with several panes); Ctrl+C copies with a selection and interrupts without; Ctrl+V pastes; Ctrl+Tab stays the app's.
- Also with a terminal focused the app takes Ctrl+Tab, Ctrl+1 to 9, F6, F11, Ctrl+, and zoom (VS Code `DEFAULT_COMMANDS_TO_SKIP_SHELL`; Windows Terminal for F11, Ctrl+, and zoom). F2 and Del go to the program.
- The bar (user 2026-12-28): 「뭐든것은 오픈소스나 어디 대형 소프트웨어 사례가 있어야 진행하고 없으면 물어봐야될듯. 어디 구석에 있는 이름도 모르는 그런게 있다고 진행하지 말고」 Each key against it: `../../research/shortcut-precedents-2026-12-28.md`.
- Order: (1) tabs, settings and the terminal's Ctrl+T / W; (2) F2 and Del in the agent tree, after S92 (AgentList.tsx); (3) terminal copy and paste, after S93 (TerminalSlot.tsx), with the multi-line paste question of Windows Terminal and VS Code; (4) F6, zoom and full screen, which need a TRD. (5) rename (F2) and delete (Del, asks first) in the library list, which have no screen yet: the user wants every shortcut finished by convention before the optimisation work (2026-12-29 「단축키 싹 정리하고 최적화 쪽으로 넘어가면 될듯. 어차피 단축키는 관례가 있어서 그 방향으로 다 하고 관례 벗어나지 말고.」). After item 8: item 13 (a streaming chat renders once per frame), then a new search for optimisations and clean-ups.
- No default key: split, close and pop out a slot, stop an agent (the apps differ).
- Likely missing as commands (from a list of ids, not traced): previous tab, tab N, next slot, zoom, full screen, terminal copy / paste. Whether WebView2 takes Ctrl+T, W, N, F, F5 and zoom keys first was not checked.
- No settings screen for keys in this item; changing a key stays with `keybindings.set` (ADR-0505).

## Feedback on the two test result pages - decided by the user on 2026-12-31, built (ADR-0595 to 0598; result page `S90-shell-refactor/test-result-zoom-terminal-settings.html` of the QA repository)

The answers to `test-result-zoom-percentage.html` and what was said about `test-result-terminal-copy-paste.html`. One batch, on `v0.5.0/feat/zoom-buttons`.

★A terminal is there for those who want a terminal: it reproduces the original, conveniences go into the chat (JSON)★ (「터미널은 기능을 좋게하고자 하는게 아니라 그냥 터미널 쓰고싶은 사람 쓰라고 하는거라서 재현이 중요함. 편의는 json에 다 때려박으면 되고.」). The original on Windows = Windows Terminal.

1. The zoom box as Chrome's: "120%", [-], [+], [Reset] / [초기화]; it keeps its place from when it comes up until it goes, also over a band (ADR-0595, ADR-0601). 「어쨋든 크롬하고 동일하게 하면 될듯.」
2. Ctrl+wheel zooms the window; over the reference graph the graph (ADR-0595). 「난 컨트롤 휠로 확대 축소하는데」
3. The zoom steps are Chrome's 17: 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500 %, in the drop-down of the default zoom too. 「크롬 단계로 하면 될듯.」 ADR-0596.
4. The line under "Default zoom" is VS Code's: "Adjust the default zoom level for all windows" / 「모든 창의 기본 확대/축소 수준을 조정합니다」; no key is named there.
5. The number in the box is the window's zoom at that moment, also when an agent changes it: 「동기화 되는게 맞지 않나?」 As Chrome (`zoom_view_controller.cc` `RefreshIfShowing`): the number changes and the 1.5 s start again; a box that is not shown stays away. T-388 (2).
6. A setting that could not be saved: no red line under its row. The notice band at the top of that window says it once and goes by itself after 15 s (VS Code), the old value comes back as today. For every row of the settings that applies at once; a value typed wrongly (a port) keeps its line under the field. The other bands stay until their ✕. 「옵션에서 뭐 넣었는데 에러문구 고정박는건 아무리 생각해봐도 이상함.」 `../../research/setting-save-failure-2026-12-31.md`. ADR-0598; a typed value whose save failed keeps its line under the field too (confirmed 2027-01-01).
7. Copy and Paste leave the menu of a terminal slot; the right press goes on opening Engram's menu, with Engram's own entries only. 「engram 필수기능만 넣으면 될것같은데.」 Copy and paste are keys only. ADR-0597; the clipboard plugin went with it.
8. Ctrl+V while a syllable is still being composed puts the syllable once and the text after it (T-387 (1)).
9. Scroll bars: a pane shows its bar only while it scrolls, a box cut to a height keeps it in view, one thin look (ADR-0602, R61). 「잠깐 나오다 사라지는건 공용룰로 하면 좋을듯.」

Kept as they are: the look of the confirm dialog without a title bar (「유지.」); the question before several lines are pasted, which Windows Terminal and VS Code have; a window zoomed by hand keeps its zoom when the default changes (answer 「확인」 to item 15: ADR-0589 decision 4 is no longer pending); values cut off in a narrow settings window at a large zoom (「그냥 잘리면 되는거잔항」: T-388 (1) goes); blanks doubled while the page is frozen (T-387 (2), xterm's).

## The zoom percentage - decided by the user on 2026-12-29, built (`trd-zoom-percentage.md`, ADR-0589)

The whole window zooms, not one slot; a zoom per slot is not wanted (「구지 각각하면 복잡해지니 할 필요가 없음」). Pictures shown: `zoom-indicator-mocks.html`.

- After a zoom key the percentage alone shows for a moment and goes by itself: 「저절로 떳다가 사라지는게 맞지」. 1.5 s, and each further press starts the 1.5 s again (Chrome, `zoom_bubble_view.cc` `kBubbleCloseDelayDefault`, `zoom_bubble_view.h` `Refresh`).
- No magnifier icon (「돋보기 아이콘 빼고」); Chrome keeps one while the zoom is not the default. The buttons -, + and Reset were left out at first and are decided since 2026-12-31, with Ctrl+wheel: 「어쨋든 크롬하고 동일하게 하면 될듯.」 (ADR-0595).
- The zoom by hand is a setting: 「비율 수동조절? 은 옵션에 있는게 맞아보이고.」 As proposed to the user and agreed: a default zoom for all windows, to which Ctrl+0 goes back; the keys still change only the window they are pressed in (VS Code `window.zoomLevel`, "the default zoom level for all windows", and `window.zoomPerWindow`; Chrome's settings have "Page zoom"). To settle in its design: what a changed default does to a window that was zoomed by key.
