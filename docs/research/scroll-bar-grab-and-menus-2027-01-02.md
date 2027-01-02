# Grabbing an auto-hiding scroll bar; what overflowing menus show (2027-01-02)

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

Research only: web pages and source files (branch heads on the day); nothing was run. Earlier facts: docs/research/scroll-bar-visibility-2027-01-01.md.
Marks: **code** = read in source; **inf** = my inference from that code; **unv** = unverified (memory or nothing opened); **NF** = not found.
Source keys [x] are listed at the end.

## 0. Answers in short
- Every auto-hiding implementation read keeps the bar while the pointer is on the bar (exception: SimpleBar after a scroll with a still pointer; inf) and while the thumb is dragged (code for VS Code, Chromium, WinUI, Zed, SimpleBar; others partly inf/unv).
- Most also bring it back or keep it alive on pointer movement anywhere in the pane (VS Code, WinUI, Firefox, GTK). Near-the-edge only: Chromium Aura overlay (30 px), SimpleBar (the 11 px track), GTK (widening only, 5 px). Never on pointer movement: Chromium Fluent overlay (movement only keeps a visible bar alive), OverlayScrollbars autoHide 'scroll', Radix type 'scroll', JetBrains mac style.
- Hide delays after the last scroll/movement: 175 ms (SimpleBar, +0.5 s CSS delay), 500 (VS Code, Chromium Aura), 600 (Radix), 700 (JetBrains mac), 750 (Chromium Fluent overlay), 1000 (Zed), 1300 (OverlayScrollbars), 2000 (WinUI, GTK), 2500 (Firefox Win11).

## 1. Behaviour per product

| Product | Stays while pointer over bar / near / anywhere in pane | Hide delay, fade | Hidden bar comes up on pointer | Drag | Widen / click beside thumb | Hit vs drawn |
|---|---|---|---|---|---|---|
| VS Code [V] | yes / yes / yes: anywhere in the pane holds it (`_hide` only if `!_mouseIsOver && !_mouseIsOverEdge && !_isDragging`) | `HIDE_TIMEOUT = 500` after a scroll with pointer outside; on pointer leave `_hide()` at once; fade 800 ms out, 100 ms in | yes, anywhere (`onmouseover`), no delay | stays (`_isDragging`); on Windows, pointer > 140 px sideways restores the start position | no widening in base component; click on track jumps (`scrollByPage` off) then drags | same element |
| Chromium Aura overlay (ChromeOS / flag) [C] | yes / yes within 30 px of the bar (no fade-out scheduled) / only while moving (restarts the timer; inf) | 500 ms, fade 200 ms | only within 30 px (`MouseMoveDistanceToTriggerFadeIn`), after the same 500 ms | captured: no fade, no thinning; not brought up while a button is down in content | thumb 40% of 10 px when idle, full within 25 px (thinning 200 ms); track click pages, shift/jump setting jumps | thumb has an expanded hit rect |
| Chromium Fluent overlay (Windows/Linux, behind `kOverlayScrollbar`, off by default) [C] | yes (distance 0) / no / while moving only | 750 ms, fade 100 ms | never (code comment: "Fluent scrollbars never leave invisibility due to pointer moves") | captured: stays | thickens only over the bar (100 ms) | bar = hit area |
| Chrome default on Windows [C] | not auto-hiding: overlay flag off on Windows, Fluent classic bar 15 px always (`kScrollbarThickness = 15`) | - | - | - | - | - |
| WinUI ScrollBar / ScrollViewer [W] | yes while over either bar or dragging (`IndicatorStateStoryboardCompleted`) / - / movement anywhere shows it (`OnPointerMoved` -> `ShowIndicators`), a still pointer does not hold it (inf) | `ScrollViewerSeparatorContractDelay`/`ScrollBarContractDelay` 2 s; opacity 83 ms | yes, any mouse move in the viewer, no delay | `m_keepIndicatorsShowing = TRUE` until drag completes, then the normal delay | thin panning line -> 12 px bar under pointer: `ExpandBeginTime` 400 ms, `ContractBeginTime` 500 ms, 167 ms; click beside = page (unv) | doc: 16 px overlaid |
| Firefox, Windows 11 (follows OS "always show") [F] | bar hover with a still pointer: not established / - / every mousemove in the scroll area restarts the timer | `ScrollbarFadeBeginDelay` 2500, `ScrollbarFadeDuration` 350 | yes, any mousemove in the area (`ScrollbarDisplayOnMouseMove` = 1), listener attached from the first activity on | slider drag holds activity (inf) | 12 px overlay, drawn thicker when hovered; click pages unless ScrollToClick (Windows value unv) | - |
| GTK 4 overlay [G] | yes (`over` blocks hiding) / yes: "over" within 5 px, kept within 10 px / movement shows it but does not restart the 2 s | `INDICATOR_FADE_OUT_DELAY` 2000 (polled every 500), fade 1000 | any motion in the window shows it; widening after 30 ms within 5 px | unv | 3 px line -> full bar when hovering/dragging; track click: warps or pages per `gtk-primary-button-warps-slider` | proximity zone wider than bar |
| Zed [Z] | yes over the thumb (`Hover` cancels the timer) / no / no, only entering the pane restarts it | 1 s, fade 400 ms (show 50) | yes on entering the pane with no button down | `Dragging` blocks hide; on release outside the pane the timer starts | thumb colour change; min thumb 25 px | thumb cursor hitbox |
| JetBrains, mac-style bar [J] | track hover blocks the thumb hide / - / no | debounce 700 ms after last thumb move; leaving the track starts the fade at once | no: hovering a hidden bar only starts the track animator, not the thumb | unv (moving thumb counts as movement) | track click pages (UI guideline) | - |
| macOS overlay [M] | hover expands and holds (unv) | delay and fade unv | not on mere pointer movement (unv) | unv | widens on hover, click behaviour is a system setting (unv) | unv |
| Radix ScrollArea, type hover [R] | anywhere in the area holds it | `scrollHideDelay = 600` after leave; no built-in fade | yes, `pointerenter` of the area | pointer capture (inf: stays) | unstyled; pointerdown on the track jumps | author's CSS |
| Radix ScrollArea, type scroll [R] | over the bar yes (`interacting` state) / no / no | 100 ms scroll-end debounce + 600 | no (bar unmounted) | stays while pointer captured (inf) | as above | as above |
| OverlayScrollbars [O] | over bar yes (`os-scrollbar-interaction` overrides the hidden class) / no / mode 'leave' and 'move' only | default `autoHide:'never'`, `autoHideDelay: 1300`, transition 0.15 s | 'move': any pointer move; 'leave': while pointer in host; 'scroll': never (hidden = `visibility:hidden`) | `setPointerCapture`, `dragScroll: true` | `clickScroll: false` by default | theme CSS |
| SimpleBar [S] | pointer over the 11 px track on mousemove shows it; the scroll-stop timer hides it even with a still pointer on it (inf) | `stopScrollDelay = 175` + CSS `transition: opacity 0.2s 0.5s` | only over the track | `hideScrollbar` returns if `isDragging` | no widening; `clickOnTrack` pages | track 11 px, thumb drawn 7 px |
| Slack, Discord | NF (nothing official) | | | | | |

## 2. What they agree on
1. A bar under the pointer does not disappear; a drag never loses it.
2. Where a bar is summoned by the pointer, no wait (Chromium Aura is the exception, 500 ms).
3. A widening thin bar (WinUI, GTK, Aura) is how a narrow resting indicator stays grabbable; VS Code and Zed do not widen.
4. Split on "anywhere in the pane": VS Code / Radix hover hold it for as long as the pointer is inside; WinUI / Firefox / GTK show on movement then time out; Fluent overlay / JetBrains / Radix scroll never summon it by movement.
Inference for the user's wish (no bar just for pointing at a pane, but grabbable): Radix 'scroll' / Fluent-overlay model, i.e. summoned by scrolling only, held while the pointer is on the bar or dragging, with a delay of 1 s or more. Nearest to "near the edge" is Aura (30 px).

## 3. Menus and drop-down lists taller than the room

| Product | Shows | Evidence |
|---|---|---|
| Chrome context and bookmark menus, Views menus (Windows) | **arrow buttons** top/bottom, no bar | `MenuScrollButton` "used for the scroll buttons when not all menu items fit on screen"; each hidden at its end [C6] |
| Electron native menus (so GitHub Desktop right-click) | arrows (inf: same native menus) | not opened |
| macOS menus, pop-up buttons | **arrows** | old Apple HIG (mirror): "A downward-pointing indicator at the bottom of the scrolling menu indicates that there are more items ... an upward-pointing indicator appears at the top" [M2]. Current HIG only says "scrolling is acceptable" [M1] |
| Firefox menus | **arrow buttons** | `menupopup` wraps `arrowscrollbox` with `scrollbutton-up/down` [F3] |
| Radix Select | **arrow buttons**, bar removed | `[data-radix-select-viewport]{scrollbar-width:none...}`; `ScrollUpButton` rendered only while it can scroll [R2] |
| shadcn Select | arrows (built on Radix Select) | `SelectScrollUpButton`/`DownButton` [R3] |
| WinUI MenuFlyout | **conscious bar** (pointer movement, then gone) | `ScrollViewer.VerticalScrollBarVisibility="Auto"` on a ScrollViewer [W3] |
| WinUI ComboBox | **conscious bar** | `MaxDropDownHeight=504`, `VerticalScrollBarVisibility="Auto"` [W4] |
| GitHub Desktop fold-out lists | bar on list **hover** | earlier report [S27] |
| VS Code menu | **bar always** (7 px) + shadows | earlier report [S5] |
| VS Code select box | **bar always** | earlier report [S6] |
| Material 1 spec, simple menus (M2/M3 current text NF) | **bar always** | "Menus show a persistent scroll bar when content is scrollable." / "Without a scroll bar, it's unclear if there are additional menu items available." [D1] |
| Chrome `<select>` popup, Windows | bar always (inf) | list page is `overflow-y: auto` [C7] with the non-overlay bar |
| shadcn DropdownMenu / ContextMenu | platform bar: always on a classic-bar OS (inf) | `max-h-(--radix-...-available-height) overflow-y-auto` [R3]; Radix Menu itself adds no scroll styling |
| MUI Menu, Material Web menu | platform bar (inf) | `overflowY: 'auto'`, `maxHeight` [D2]; `.items{overflow:auto}` [D3] |
| JetBrains popups | follows OS (unv for popups) | guideline: "Respect the OS settings when showing the scrollbar" [J2] |
| Slack, Discord, Notion, Cursor, Claude desktop | NF | |
| Fade or cut-off row as the only cue | none found among the above | |

Count (menus/drop-downs), with a source: **arrows 5** (Chrome native, macOS, Firefox, Radix Select, shadcn Select; the last two share one implementation). **Bar always 3** (VS Code menu, VS Code select, Material 1), plus 3 inferred platform-bar cases (Chrome select, shadcn dropdown/context, MUI/Material Web). **Only on pointer/scroll 3** (WinUI MenuFlyout, ComboBox, GitHub Desktop fold-outs).

## 4. Settings page, dialog body, small height-cut box

| Product | Shows | Evidence |
|---|---|---|
| Chrome settings and dialogs (Windows) | bar **always** + edge shadow/border | classic bar by default [C5]; earlier report [S9-S11] |
| GitHub Desktop dialogs | bar **always** while overflowing | custom `::-webkit-scrollbar` with no hide rule; `.dialog-content`/error box `overflow-y: auto` [H1] |
| GitHub Desktop lists inside panes/dialogs | on **hover** | [S27] |
| VS Code Settings UI, growing input box | **scroll or hover** | earlier report [S1][S32] |
| Windows 11 Settings / WinUI TextBox, ListView | **conscious** (scroll or movement); OS switch pins it | [W], earlier report [S24] |
| WinUI ContentDialog | body does not scroll by default (`VerticalScrollBarVisibility="Disabled"`) | [W5] |
| macOS | scroll only with gesture devices, **always** with a mouse or by setting | earlier report [S16] |
| Primer, Win32 guidance | edge divider; avoid scrolling dialogs | earlier report [S28][S17] |
| Claude desktop (file list in a question), Slack, Discord | NF | |

Count: **always 2** (Chrome, GitHub Desktop dialogs), **only on scroll or hover 4** (VS Code, WinUI/Windows 11, macOS default, GitHub Desktop lists), **arrows 0**.

## 5. Not found / not established
macOS overlay timings, hover and drag behaviour from Apple (AppKit pages opened say only "overlay-style scrollers" and "Flash the overlay scroll bars"); Firefox still-pointer hover on the bar; GTK drag; Windows classic Win32 menu arrows (no page found); Material 2/3 menu scroll-bar text; Slack, Discord, Notion, Cursor, Claude desktop.

## Sources (opened this run unless marked "earlier report")
Chromium = https://raw.githubusercontent.com/chromium/chromium/main/
- [C] cc/input/scrollbar_animation_controller.cc; cc/input/single_scrollbar_animation_controller_thinning.cc (25.0f / 30.0f); cc/input/scrollbar_controller.cc (jump/page)
- [C5] third_party/blink/renderer/platform/widget/compositing/layer_tree_settings.cc; ui/native_theme/overlay_scrollbar_constants.h and .cc (0.4f, 10, 500/750, 200/100); ui/native_theme/features/native_theme_features.cc; ui/native_theme/native_theme_fluent.h
- [C6] ui/views/controls/menu/menu_scroll_view_container.cc
- [C7] third_party/blink/renderer/core/html/forms/resources/list_picker.css
- [V] https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/scrollbar/ : scrollableElement.ts, abstractScrollbar.ts (`POINTER_DRAG_RESET_DISTANCE = 140`), scrollbarVisibilityController.ts, media/scrollbars.css
- [W] https://raw.githubusercontent.com/microsoft/microsoft-ui-xaml/main/ : controls/dev/CommonStyles/ScrollBar_themeresources.xaml, ScrollViewer_themeresources.xaml, dxaml/xcp/dxaml/lib/ScrollViewer_Partial.cpp; https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/scroll-controls
- [W3] controls/dev/CommonStyles/MenuFlyout_themeresources.xaml  [W4] controls/dev/ComboBox/ComboBox_themeresources.xaml  [W5] controls/dev/CommonStyles/ContentDialog_themeresources.xaml (same repo)
- [F] https://raw.githubusercontent.com/mozilla-firefox/firefox/main/ : widget/windows/nsLookAndFeel.cpp, widget/windows/WindowsUIUtils.cpp, layout/generic/ScrollbarActivity.cpp, widget/ScrollbarDrawingWin11.cpp, layout/xul/nsSliderFrame.cpp
- [F3] same repo: toolkit/content/widgets/menupopup.js, arrowscrollbox.js
- [G] https://gitlab.gnome.org/GNOME/gtk/-/raw/main/gtk/gtkscrolledwindow.c, gtkrange.c, theme/Default/_common.scss
- [Z] https://raw.githubusercontent.com/zed-industries/zed/main/crates/ui/src/components/scrollbar.rs
- [J] https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/platform-api/src/com/intellij/ui/components/ScrollBarAnimationBehavior.kt  [J2] https://plugins.jetbrains.com/docs/intellij/scrollbar.html.md
- [M] https://developer.apple.com/documentation/appkit/nsscroller/style/overlay.md ; .../nsscrollview/flashscrollers().md  [M1] https://developer.apple.com/design/human-interface-guidelines/menus.md  [M2] https://leopard-adc.pepas.com/documentation/UserExperience/Conceptual/AppleHIGuidelines/XHIGMenus/XHIGMenus.html (unofficial mirror of Apple's old HIG); user report of the arrow: https://community.adobe.com/questions-712/how-to-change-menus-in-photoshop-on-mac-do-not-open-in-full-but-appear-with-a-display-arrow-1161698
- [R] https://raw.githubusercontent.com/radix-ui/primitives/main/packages/react/scroll-area/src/scroll-area.tsx  [R2] .../packages/react/select/src/select.tsx, menu/src/menu.tsx  [R3] https://raw.githubusercontent.com/shadcn-ui/ui/main/apps/v4/registry/new-york-v4/ui/ : select.tsx, dropdown-menu.tsx, context-menu.tsx
- [O] https://raw.githubusercontent.com/KingSora/OverlayScrollbars/master/packages/overlayscrollbars/src/ : options.ts, setups/scrollbarsSetup/scrollbarsSetup.ts, .events.ts, styles/scrollbars.scss
- [S] https://raw.githubusercontent.com/Grsmto/simplebar/master/packages/simplebar-core/src/index.ts, simplebar.css
- [D1] https://m1.material.io/components/menus.html  [D2] https://raw.githubusercontent.com/mui/material-ui/master/packages/mui-material/src/ : Menu/Menu.js, Popover/Popover.js  [D3] https://raw.githubusercontent.com/material-components/material-web/main/menu/internal/_menu.scss
- [H1] https://raw.githubusercontent.com/desktop/desktop/development/app/styles/ui/_dialog.scss, _scroll.scss
- [Sn] = source n of docs/research/scroll-bar-visibility-2027-01-01.md (earlier report, not reopened)
