# What grows with zoom and what keeps its size (researched 2027-01-02)

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

Only sources opened in this run, or in the repository's three earlier research files where tagged [R]. Source read, nothing run.
Legend: G = grows with zoom, K = keeps its size, (i) = inferred from code/architecture (no line says it), ? = not found / unverified, n/a = no such part.

## Conclusion

- **Content only** (chrome keeps its size): Chrome, Edge, Firefox, Windows Terminal (terminal font only), Figma desktop's canvas zoom (its "Interface Scale" is a separate View menu command; which keys drive which is not confirmed from an opened page).
- **Whole window**: VS Code, Cursor (?title bar), GitHub Desktop, Claude desktop, Codex app, JetBrains, Obsidian, Teams, Slack (?), Notion (?), opencode desktop (i), Figma "Interface Scale" (tabs ?).
- **Hybrid**: Orca - one chord, target by focus: terminal / editor / chat / browser page, otherwise the whole UI.
- Discord: ? (support site did not answer).
- No whole-window product was found that keeps its top bar fixed at every zoom on Windows. VS Code does it only below 100% or when the title bar holds no own items; GitHub Desktop only on macOS.

## Table

a title/tab row/window buttons; b tool/address bars; c side bar/tree/panels; d status bar; e main content; f terminal text; g menus (app / content); h dialogs; i tooltips; j notices/toasts; k zoom indicator; l pop-out and settings window; m minimum window size.

| Product | a | b | c | d | e | f | g app / content | h | i | j | k | l | m |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Chrome | K (i) | K (i) | K; side panel not zoomable by default | n/a | G | G (web page) | K (i) / select list G, native context menu K (i) | browser K (i) / page G | browser K (i) | infobar K (i) | address bar icon + bubble, K [R] | per site [R]; settings tab G (i) | not tied to zoom (i) |
| Edge | K (i) | K (i) | ? | n/a | G | G (web page) | ? | ? | ? | ? | ? | per site + default | ? |
| Chrome PWA with window controls overlay | window buttons K (i); page content in the title area G; overlay geometry changes with zoom | - | G (page) | - | G | - | as Chrome | as Chrome | ? | ? | ? | ? | ? |
| Firefox | K (i) | K (i) | K (i) | n/a | G | - | K (i) / select list G | page G | ? | ? | address bar % button [R] | per site [R] | ? |
| Windows Terminal | K | K | n/a | n/a | = f | font only G [R] | K (i) | K (i) | K (i) | K (i) | none (%) [R] | ? | ? |
| VS Code | G at >=100% with own items; K at <100% or empty. Custom Windows caption buttons K; native overlay height x zoom. Title bar menus G | G | G (i) | G (i) | G | G (i) | custom menu G; native menu K (i) / same | custom G (i); native (default) K (i) | G (i) | G (i) | status bar icon [R] | aux window inherits; settings is an editor tab | 400x270 (600 with side panel), not tied to zoom (i) |
| Cursor | ? | ? | G (i) | ? | G | ? | ? | ? | ? | ? | ? | Agents window takes Cmd+= | ? |
| GitHub Desktop | Windows: G (i); macOS: K (counter-zoom 1/factor) | G (i) | G (i) | n/a | G | n/a | Windows in-page menu G (i); native menus K (i) | G (i) | ? | ? | centre % pill, 750 ms + 100 ms fade | single window | 960x660 fixed |
| Claude desktop | ? | ? | G | ? | G | ? | ? | ? | ? | ? | ? | pop-out ignored zoom (bug 62449, closed) | ? |
| Codex app | mac traffic lights K, misalignment bug | ? | G (i) | ? | G | ? | ? | G (sized by --codex-window-zoom) | ? | ? | ? | ? | ? |
| JetBrains | G ("all user interface elements") | G | G | G | G | G (i) | G / G | G | G | G (i) | none found; reset in settings | ? | ? |
| Obsidian | G (user report: nav bars) | G (i) | G | ? | G | n/a | ? | ? | ? | ? | ? | ? | ? |
| Teams | ? (help: "the Teams interface") | ? | G (i) | ? | G | n/a | ? | ? | ? | ? | ? | ? | ? |
| Slack | ? | ? | ? | ? | G (text) | n/a | ? | ? | ? | ? | ? | ? | ? |
| Notion | ? | ? | ? | ? | G | n/a | ? | ? | ? | ? | ? | ? | ? |
| Discord | ? | ? | ? | ? | ? | ? | ? | ? | ? | ? | ? | ? | ? |
| Figma desktop (Interface Scale) | ? | G (toolbar) | G | ? | designs on canvas G | n/a | G / - | G (modals) | ? | ? | ? | ? | ? |
| Orca | title bar G (i), traffic-light pad and 138px caption space divided by zoom (K) | G (i) | G (i) | ? | G or only the focused surface | focused: font only | ? | ? | ? | ? | centre pill "UI/Editor/Terminal Zoom n%" | pop-outs zoom themselves; secondary window uses main's level | ? |
| opencode desktop | title bar G (i), traffic-light padding divided by zoom | ? | ? | ? | G | ? | ? | ? | ? | ? | ? | ? | ? |

## Agree / split per letter

| | Content-only family | Whole-window family | Verdict |
|---|---|---|---|
| a | K | G, with exceptions for native window buttons and (VS Code <100%, GitHub Desktop mac) the whole bar | split between families |
| b | K | G | split |
| c | K (browser side panel has its own zoom) | G | split |
| d | n/a | G (VS Code, JetBrains) | only whole-window has one |
| e | G | G | agreed |
| f | G (Terminal: this only) | G | agreed that it grows |
| g | app menus K; content-drawn lists G | page-drawn menus G, OS-native menus K (i) | agreed: a menu belongs to whoever draws it |
| h | app dialogs K, page dialogs G | page-drawn G, OS-native K (i) | same rule |
| i | browser tooltips K (i) | G (page-drawn) | weak evidence |
| j | infobar K (i) | page-drawn G (i) | weak evidence |
| k | in the fixed chrome, not scaled | status bar (VS Code) or centre pill drawn in the page (GitHub Desktop, Orca) | split |
| l | zoom per site; follows content to any window | per window (VS Code, Orca); Claude pop-out ignoring zoom was filed as a bug | pop-out should carry the zoom: VS Code, Orca |
| m | not tied to zoom (i) | fixed in window pixels (VS Code, GitHub Desktop) | agreed: minimum size does not follow zoom |

## Where two scales meet

No product document about the border line or about dragging a tab into content of another scale was found. What code does at the seam:
- VS Code converts anchor coordinates by the factor before opening a native menu (x * zoom), counter-zooms the title bar by 1/zoom, re-zooms menus opened from it by zoom, sizes caption buttons 138px / zoom, and sends height x zoom to the native overlay.
- Orca: traffic-light pad 80px / factor; caption space 138px / factor; embedded page viewport width / factor.
- opencode: traffic-light width / zoom.
- Window controls overlay: the title area geometry changes with page zoom.
- GitHub Desktop (macOS): `style.zoom = 1 / windowZoomFactor` on the title bar.

## Sources and quotes

Chrome / Chromium
- https://support.google.com/chrome/answer/96810 "Use the zoom options to make everything on a web page larger or smaller."
- https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/ui/views/side_panel/side_panel_zoom_helper.h "make the browser's zoom commands act on its `WebContents` while they have focus ... Entries are not zoomable by default."
- https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/ui/views/infobars/infobar_view.cc no reference to zoom (absence; (i))
- https://raw.githubusercontent.com/chromium/chromium/main/third_party/blink/renderer/core/html/forms/internal_popup_menu.cc list gets the already zoomed font: "AddProperty(\"fontSize\", font_description.ComputedPixelSize()", "AddProperty(\"zoomFactor\", 1"
- https://raw.githubusercontent.com/WICG/window-controls-overlay/main/explainer.md "the size of the overlay can vary depending on ... the web content's zoom factor."
- Bubble, per-site storage: docs/research/zoom-percentage-default-2026-12-30.md A2 [R]

Edge
- https://support.microsoft.com/en-us/accessibility/edge/accessibility-features-in-microsoft-edge "To set the default zoom level for all websites in Microsoft Edge"

Firefox
- https://raw.githubusercontent.com/mozilla-firefox/firefox/main/toolkit/content/viewZoomOverlay.js "aBrowser.fullZoom = aVal;" (set on the content browser element)
- https://raw.githubusercontent.com/mozilla-firefox/firefox/main/toolkit/actors/SelectParent.sys.mjs "We only want to apply the full zoom." ... "this.browsingContext.fullZoom,"

Windows Terminal: [R] focus-zoom-fullscreen-2026-12-28.md C4, zoom-percentage-default A3.

VS Code (base https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/)
- workbench/browser/parts/titlebar/titlebarPart.ts "1. Shrinking below the window control size (zoom < 1)" / "2. No custom items are present in the title bar"
- workbench/browser/parts/titlebar/media/titlebarpart.css "zoom: calc(1.0 / var(--zoom-factor));", "Counter-zoom menus hosted in the titlebar so they match window zoom.", "width: calc(138px / var(--zoom-factor, 1));"
- workbench/electron-browser/parts/titlebar/titlebarPart.ts "const newHeight = Math.round(height * getZoomFactor(...))"
- workbench/services/contextmenu/electron-browser/contextmenuService.ts "x = Math.floor(x * zoom);"
- workbench/electron-browser/desktop.contribution.ts window.menuStyle; window.dialogStyle "'default': 'native'"
- workbench/services/auxiliaryWindow/electron-browser/auxiliaryWindowService.ts "Zoom level (either explicitly provided or inherited from main window)"
- platform/window/common/window.ts "WindowMinimumSize = { WIDTH: 400, WIDTH_WITH_VERTICAL_PANEL: 600, HEIGHT: 270"; platform/windows/electron-main/windows.ts "minWidth: WindowMinimumSize.WIDTH,"

Cursor: https://forum.cursor.com/t/new-agents-window-text-is-tiny-doesnt-respect-zoom-in-or-text-size-in-the-settings/157558 staff post: "zoom via Cmd+= or View -> Zoom In now works directly inside the Agents Window."

GitHub Desktop (base https://raw.githubusercontent.com/desktop/desktop/development/app/)
- src/ui/window/title-bar.tsx "only applicable on macOS" / "style.zoom = 1 / windowZoomFactor"
- src/ui/window/zoom-info.tsx "holdDuration = 750", "transitionDuration = 100", "rendered on top of all other content (except for dialogs..."
- src/main-process/app-window.ts "minWidth = 960", "minHeight = 660"
- src/main-process/menu/build-default-menu.ts "ZoomInFactors = [0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2]"

Claude desktop
- https://github.com/anthropics/claude-code/issues/48157 (user report) "the zoom shortcut scales the entire UI - both the main conversation panel and the sidebar together."
- https://github.com/anthropics/claude-code/issues/50543 "scale *everything* - buttons, padding, sidebars, input area, message bubbles"
- https://github.com/anthropics/claude-code/issues/62449 "the new window uses the default zoom level ... regardless of the main window's zoom setting."
- https://code.claude.com/docs/en/desktop nothing about zoom found.

Codex
- https://github.com/openai/codex/issues/69335 "Other dialogs use `calc(100dvh / var(--codex-window-zoom) - 2rem)`."
- https://github.com/openai/codex/issues/51413 window control buttons misaligned after Command +
- https://learn.chatgpt.com/docs/reference/settings "UI font size - Adjust the base size used for the Codex UI" (a separate setting)

JetBrains: https://www.jetbrains.com/help/idea/ide-zoom-level.html "The zoom level defines the size of all user interface elements at once."
Obsidian: https://forum.obsidian.md/t/way-to-zoom-in-to-a-note-like-the-zoom-implementation-in-chrome-without-zooming-the-side-bar-navigation-menu-bars/5458 "it zooms in the entire interface including the nav bars" (user, 2020)
Teams: https://support.microsoft.com/teams/platform/zoom-in-and-out-in-microsoft-teams "make the Teams interface bigger or smaller, using the same familiar controls you might already be using with your browser."
Slack: https://slack.com/help/articles/236067467-Adjust-your-zoom-level-in-Slack "adjust your zoom level in Slack to make text display larger or smaller."
Notion: https://www.notion.com/help/keyboard-shortcuts "Press cmd/ctrl + + to zoom in."
Figma: https://help.figma.com/hc/en-us/articles/360049549913 scale of "Sidebars and thumbnails ... Text size and icons in any panels, modals, toolbars and menus; Designs on the canvas"; https://help.figma.com/hc/en-us/articles/360041065034 "If you're using the desktop app, you can adjust the scale of Figma's interface"
Orca (base https://raw.githubusercontent.com/stablyai/orca/main/src/)
- renderer/src/app-shell/chrome/resolve-zoom-target.ts "Zoom belongs to the focused surface within the current workspace."
- renderer/src/app-shell/chrome/desktop-window-chrome.ts "webFrame zoom scales CSS pixels while Windows native caption buttons stay fixed-width."
- renderer/src/assets/main.css ".titlebar-traffic-light-pad { width: calc(80px / var(--ui-zoom-factor, 1));"
- renderer/src/app-shell/chrome/ZoomOverlay.tsx; main/window/companion-window-zoom.ts "Popout and Space windows have no renderer shortcut routing, so zoom chords are handled here."; main/window/secondary-window-zoom.ts
opencode: https://raw.githubusercontent.com/anomalyco/opencode/dev/packages/desktop/apps/desktop/src/shell/view/titlebar.rs "(LIGHTS_W / zoom - lights)"

## Not found
Border/seam rules and tab drag across scales; Edge parts other than page and default; Discord (everything); title bar behaviour of Cursor, Claude desktop, Slack, Notion, Teams; tooltips and toasts by explicit statement anywhere; Chromium statement that menus, dialogs, tooltips and infobars ignore page zoom (inferred: zoom is set per web contents).
