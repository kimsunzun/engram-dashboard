# Light windows — guidance (draft for `docs/conventions/ui-rules.md`)

A light window = a small window of its own with a title, a close button and one content, no tabs: an agent's presets, the reference graph, "launch blocked".

**Do not copy a window or a popup to make a new one.** Use the shared frame, the shared placement and the shared parts below. If one lacks something, extend it there. A new light window should need only a title, a size, what it is one of (one per agent, one in the app) and its content.

User, 2026-12-30: 「UI 규칙은 반드시 그렇게하라 그러는건 아니고 나중에 똑같이 복사해서 만들지 말고 최대한 공용화 하라는거임.」

## Where the shared pieces are

| Piece | Today | To be made in S102 (names are proposals) |
|---|---|---|
| Building the OS window | `popout::build_runtime_webview` — the one builder; `first_paint::hold_built` | used as it is |
| Open, bring forward, close, one per key | `LaunchBlocks` (`src-tauri/src/launch_block.rs`) and `TauriBlockWindows` (`src-tauri/src/pc/windows/block_window.rs`), for launch-blocked only | the general part in `pc/windows/light_window.rs`; launch-blocked becomes its first user |
| Place | `place_block_window` (same file, pure, tested): beside a row, or centered on a window | the same function with the one order of places below, given what was pressed (a row or a window) |
| Frame: title row, close, drag, Esc, first focus | written out in `src/pages/LaunchBlockedPage.tsx`; it has no title row | `src/components/window/LightWindowFrame.tsx`, from `dragProps` (`layout/titleRow/dragRegion.ts`), the look of `CaptionButton` (`layout/titleRow/CaptionButtons.tsx`, not exported today) and the title row colours of `theme.css` |
| What is inside | `src/components/ui/` (buttons, fields, menus, `Modal`), `PresetEditor`, the graph view | used as they are; the graph view first has to work without a slot |
| Popups inside a window | `src/components/ui/FloatingLayer.tsx` | used as it is |

`TitleRow` itself is not the frame: it is made for tabs (window number, settings, minimum size, minimize and maximize).

## What we learned

Defaults, not orders: depart from one with a reason, and say the reason. Sources: `docs/research/light-tool-windows-2026-12-30.md`.

1. **One order of places for every light window: to the right of what was pressed, tops level; else to its left; with room on neither side, over the middle of the window that asked.** A small window about one row stands beside the row, a large one (the graph) beside the window. In the last case it may cover what is under it, a preset window or the tree too. *Why:* one order instead of a case per window; beside a small tree window the next agent can still be picked, and over a large main window there is no room, so the graph is in the middle by itself. *Source:* user 2026-12-30 「옆에 띄우고 자리 없으면 반대쪽으로 넘기는? 그런룰이라는거지? 다 안되면 그냥 가운데?」, 「일단 프리셋창은 그냥 덮여도 됨」; beside and flip = Microsoft's window guide, Chrome's bubbles; middle = Microsoft, JetBrains, VS Code, Chrome, which use it for large windows always.
2. **"Room" is the screen without the taskbar, not the window that asked.** So a narrow tree window near an edge needs no case of its own. A window that is larger than the screen is made to fit. *Why:* a real window may leave its opener. *Source:* Chrome's bubbles, `CalculatePopupWindowPosition`.
3. **Another light window that asks is a window like any other.** *Source:* none names a special case.
4. **Its owner is the tab window it was asked from, not main; a light window passes its own owner on.** It stays above that window, is minimized with it and closes with it. *Why:* with main as the owner, a tree that stands alone would get windows that vanish with a minimized main. *Source:* Win32 owned windows, JetBrains, Chrome.
5. **A window one works beside has a title row to move it and does not close on a press elsewhere.** Closing that way is for a short choice, such as a menu. *Why:* an item picked in the library is added in the preset window. *Source:* Apple's panels, Unity "Properties"; Figma's "Edit style" for the short kind.
6. **A menu, tooltip or card drawn in the page ends at the window's edge.** Content wider than a narrow window needs a light window or a place inside the content. *Source:* WinUI and Material menus; ours: `FloatingLayer` caps at the window.
