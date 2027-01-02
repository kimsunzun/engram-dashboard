# Zoom: what grows, what keeps its size, and what happens inside (researched 2027-01-02)

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

Source read and web pages only; nothing was run or measured. "Not shown" = no source line, official sentence or issue found in this pass.

## 0. Two facts that change how to read the table

1. **Native Chromium scroll bars do not follow page zoom.** Thickness = `track * ScaleFromDIP()` (third_party/blink/renderer/core/scroll/scrollbar_theme_fluent.cc), `ScaleFromDIP` -> `ChromeClientImpl::WindowToViewportScalar` -> `WidgetBase::DIPsToBlinkSpace` = `GetOriginalDeviceScaleFactor() * scalar` (widget_base.cc). Page zoom is not a term. Source reading only, not observed in Electron/WebView2.
2. **Whole-page zoom proven in code:** VS Code (`webFrame.setZoomLevel`, platform/window/electron-browser/window.ts) and GitHub Desktop (`webContents.zoomFactor = zoomFactor`, app/src/main-process/app-window.ts). Everything drawn in that page grows unless countered. Counters found: VS Code title bar (and caption-button width), GitHub Desktop title bar on macOS only.

Whole-UI by statement (no code):
- Claude desktop: user issues "scale everything - buttons, padding, sidebars, input area, message bubbles" (anthropics/claude-code#50543), #48157.
- JetBrains: "The zoom level defines the size of all user interface elements at once." (jetbrains.com/help/idea/ide-zoom-level.html)
- Teams: "make the Teams interface bigger or smaller" (support.microsoft.com/teams/platform/zoom-in-and-out-in-microsoft-teams). In meetings only the shared content zooms.
- Obsidian: user post "it zooms in the entire interface including the nav bars" (forum.obsidian.md/t/.../5458, from the earlier report, not re-opened).
- Discord: blog discord.com/blog/making-discord-on-desktop-look-just-right-display-settings-to-ease-the-eyes, "adjust the zoom level of the entire app". Seen only as a search excerpt; the page did not answer a fetch.
- Codex app: issues only (openai/codex#69335, #21923), a `--codex-window-zoom` variable.
- Slack: only "make text display larger or smaller" (slack.com/help/articles/236067467). Notion: only "Press cmd/ctrl + + to zoom in". Neither counted as evidence for other elements.

## A. Per element (16 products)

"W7" = the 7 with whole-UI evidence: VS Code, GitHub Desktop (code); Claude desktop, JetBrains, Obsidian, Teams, Discord (statement). The 5 statement ones are generic: they do not name each element.

| Element | Grows (evidence) | Keeps its size (evidence) | Not shown |
|---|---|---|---|
| Title bar | W7 generic; VS Code at >=100% with own items; GHD on Windows | VS Code at <100% or with empty bar [titlebarPart.ts "Shrinking below the window control size (zoom < 1)" / "No custom items"; titlebarpart.css `zoom: calc(1.0 / var(--zoom-factor))`]; GHD macOS [title-bar.tsx `style.zoom = 1 / windowZoomFactor`]; Zed Windows bar fixed `px(32.)` even when UI font grows [crates/ui/src/utils/constants.rs]; Firefox [viewZoomOverlay.js `aBrowser.fullZoom`: content browser only]; Chrome (scope: zoom is per tab WebContents, components/zoom/zoom_controller.h; help "everything on a web page"); Windows Terminal (zoom is a per-terminal font size, ControlCore.cpp AdjustFontSize) | Edge, Cursor, Codex, Slack, Notion |
| Tab row | W7 generic | Firefox, Chrome, Windows Terminal (same evidence as title bar) | Edge, Cursor, Codex, Slack, Notion, Zed (tab row is rem-based in UI font, not shown per line) |
| Window buttons | none named | VS Code custom caption `width: calc(138px / var(--zoom-factor, 1))`; Zed Windows buttons `.w(px(36.))` and fixed bar height, macOS traffic lights "don't scale with the rest of the UI" | 14 (Codex #51413: mac traffic lights misalign after zoom, direction of scaling not stated) |
| Tool bar | W7 generic; Figma is outside the list | Firefox, Chrome (browser toolbar, scope as above) | rest |
| Notice bar under top bar | VS Code banner is a part of the page (26 px CSS, bannerPart.ts `height: number = 26`, no counter-zoom); GHD banner `height: 30px` CSS; web-app banners are page content in Chrome/Firefox | Firefox/Chrome browser infobar is outside the zoomed content (scope evidence only; Chromium infobar_view.cc has no zoom reference, which is absence, not a statement) | Edge, Cursor, Codex, Slack, Notion, Zed, WT |
| Toasts | VS Code `MAX_WIDTH = 450` CSS px, capped to window, max 3 (notificationsToasts.ts); W7 generic | none shown | 9 |
| Side bar / tree | VS Code, GHD, Claude (#50543, #119497), Obsidian, JetBrains, Teams, Discord | Firefox/Chrome side panel: Chrome "Entries are not zoomable by default" (side_panel_zoom_helper.h); Zed Ctrl+= changes buffer font only (keymap) | Edge, Codex, Slack, Notion, Cursor (Cursor side bar narrows, see B2, growth not shown) |
| Status bar | VS Code, JetBrains (generic) | Zed (Ctrl+= is buffer font only) | GHD/browsers have none; rest |
| Chat / document text | VS Code, GHD, Claude (#119497 "the chat, sidebar and terminal follow it"), JetBrains, Obsidian, Teams, Discord, Slack ("text display larger"), Chrome, Edge ("zoom level for all websites"), Firefox, Notion (weak: shortcut only), Codex (#47509 asks for separate text size) | none | Cursor (chat), Windows Terminal (no such part); Zed chat uses UI font, not Ctrl+= buffer size |
| Input box | Claude (#50543 "input area"), VS Code (chat input shares max width), W7 generic | none | rest |
| Terminal | VS Code (code below), Claude (#119497), Windows Terminal (font only, code below) | none | 13 (JetBrains only generic) |
| Code block / editor | VS Code editor, Zed buffer (Ctrl+= IncreaseBufferFontSize), JetBrains generic, GHD diff (page; #22929 asks for diff-only size) | none | rest |
| Icons, buttons in content | VS Code, GHD, Claude (#50543 "buttons, padding"), JetBrains | Zed under Ctrl+= | rest |
| Scroll bars | VS Code draws its own DOM scroll bars (scrollableElement); GHD styles `::-webkit-scrollbar` in CSS (_scroll.scss), page zoom applies to CSS px | Chrome native scroll bars (source, section 0) | rest |
| Borders / dividers | none named | none named (Windows Terminal PaneBorderSize is independent of font zoom by mechanism, not stated) | all |
| Right-click menu | VS Code custom menu (page DOM, menu.ts); title-bar menus re-zoomed to match | native OS menus: no statement found (earlier report inferred) | 15 |
| Drop-down list | VS Code select box (page DOM); Chrome/Firefox `<select>` popup gets page zoom (internal_popup_menu.cc `zoomFactor`; SelectParent.sys.mjs "We only want to apply the full zoom") | none | rest |
| Dialog | VS Code custom dialog, GHD dialog, Codex (#69335) | VS Code default dialog style is native (desktop.contribution.ts), its scaling not shown | rest |
| Tooltip | VS Code/GHD page-drawn (whole-page code) | none shown | 14 |
| Zoom indicator | GHD centre pill is drawn in the page (zoom-info.tsx); no counter-zoom style found in _title-bar.scss (_zoom-info.scss path not found, so not verified) | Chrome bubble / Firefox % button sit in browser UI (earlier repo research) | rest |

## B. Inside the content

### B1. Chat and documents: rewrap or sideways scroll; max width
- VS Code chat: column `max-width: var(--chat-max-content-width, 950px); margin: auto` (chat.css). It is CSS px, so it grows on screen with zoom until the window is narrower, then the column follows the window and text rewraps. Setting `chat.maxContentWidth`: "maximum width in pixels of chat messages and the chat input. Set to 0 to use the full available width."
- Claude desktop: "the conversation area remains a fixed-width centered column" (anthropics/claude-code#84260). Its behaviour under zoom is not stated.
- Codex: complaints that the chat column and input are narrow (openai/codex#43725, #16669); zoom behaviour not stated.
- Code editors do not rewrap by default: VS Code `editor.wordWrap` default `'off'` (editorOptions.ts); Zed default `"soft_wrap": "none"` with `editor_width` overrides for some languages. These scroll sideways.
- Obsidian: `--file-line-width` "Width of a line when readable line width is turned on" (developer docs, Editor/File.md). Value under zoom not stated.

### B2. Side bar against main
- VS Code: grid is built with `{ proportionalLayout: false }` (layout.ts), so parts keep their CSS width on window resize; zoom shrinks the window in CSS px, so the side bar's share grows and the editor absorbs the loss. Arithmetic: 300 CSS px of 1920 = 16%, at 200% (960) = 31%, at 300% (640) = 47%. Minimums: side bar 170, editor 220x70, window 400x270. Automatic folding of the side bar: not shown.
- GitHub Desktop: `updateResizableConstraints()` clamps the side bar to [220, window.innerWidth - toolbar button minimum]; diff pane minimum 150 ("No one would want to use it this way but it doesn't break the layout").
- Cursor: reply on forum.cursor.com/t/.../130821: "when you scale up the window, at some point the sidebar encounters a space limitation and narrows", "The same behavior occurs in VS Code as well."
- Claude desktop docs: the session details panel "appears after you start a session, while the chat is wide enough for it."
- VS Code settings page: below 700 CSS px (TOC 200 + editor 500) the table of contents is hidden (`narrow-width`, settingsEditor2.ts/.css).

### B3. Terminal: font, columns, program told?
- VS Code: columns computed from CSS width and character width at `devicePixelRatio` (xtermTerminal.ts getXtermScaledDimensions); `_resize()` -> `_processManager.setDimensions(cols, rows, ...)` (terminalInstance.ts). Larger font on screen, fewer columns, process told.
- Windows Terminal: `AdjustFontSize` -> `_refreshSizeUnderLock` -> new cols/rows -> `_connection.Resize(rows, cols)`; never below a minimum visible cell count (ControlCore.cpp).
- xterm.js fit addon: `cols = max(MINIMUM_COLS, floor(availableWidth / cell.width))` (addon-fit/src/FitAddon.ts). It only resizes the xterm; telling the program is the host's job.
- Others: not shown.

### B4. Split panes
- Windows Terminal: split kept as a fraction (`_desiredSplitPosition`); a split is refused unless both halves exceed the content minimum (Pane.cpp PreCalculateCanSplit). Font zoom does not move the divider.
- VS Code: editor group minimum 220x70 CSS px (editor.ts), so the minimum grows on screen with zoom. Whether groups stay proportional on window resize: not shown (the setting above covers the workbench parts only).
- Claude desktop: zoomed above 100%, only a top/bottom drop zone is offered when splitting (anthropics/claude-code#108705, open, one user).

### B5. Lists, tables, settings
- VS Code banner message: `white-space: nowrap; overflow: hidden; text-overflow: ellipsis`, actions `flex-shrink: 0` (bannerpart.css): cut with ellipsis.
- GitHub Desktop banner: `height: 30px; flex-wrap: nowrap; overflow: hidden` (_banners.scss): no second line; what does not fit is clipped.
- VS Code settings: folds the side list (B2).
- Codex Skills page: cards "partially invisible, clipped, or shifted out of view" (openai/codex#21923, open).

### B6. Dialogs and menus larger than the window
- VS Code dialog: `max-width: 90vw; max-height: 90vh`, message area `overflow-y: auto`, button row `overflow: hidden`; also `min-width: 480px` (350 vertical), which wins over max-width when the window is under about 533 CSS px (arithmetic from CSS rules, not observed).
- VS Code menu: `maxHeight` limited to the window, inside a scrollable element (menu.ts). Select box shows as many options as fit and flips above/below (selectBoxCustom.ts).
- GitHub Desktop: `@media (max-height: 550px)` with comment "ensure that the dialog content is accessible when zoomed in": content scrolls, `max-height: calc(100vh - 150px)`. Dialog `min-width: 400px; max-width: 600px`.
- Codex: Project settings "cut off and can't scroll" at 180%; cause given: `max-h-[calc(100vh-6rem)]` ignores app zoom while other dialogs use `calc(100dvh / var(--codex-window-zoom) - 2rem)` (openai/codex#69335, open). Inference: this is what happens when zoom is a CSS `zoom` that viewport units do not know about.

### B7. Complaints and mends
| Link | What broke | State / mend |
|---|---|---|
| github.com/anthropics/claude-code/issues/62449 | pop-out window ignored zoom; Ctrl +/- there zoomed the main window | closed completed 2026-09-15; mend not described |
| .../claude-code/issues/114068 | one zoom for all windows | open request |
| .../claude-code/issues/119497 | built-in browser tabs ignore app zoom | open |
| .../claude-code/issues/108705 | no left/right split when zoomed | open |
| .../claude-code/issues/48157 | side bar cannot be zoomed apart from chat | closed not planned |
| github.com/openai/codex/issues/69335 | dialog cut off | open |
| .../codex/issues/21923 | Skills page clipped | open |
| .../codex/issues/51413 | mac window buttons misaligned | closed as duplicate |
| github.com/desktop/desktop/issues/9734 | welcome page cannot be scrolled at max zoom | open (PR 9715 referenced); the dialog media query is the visible mend for dialogs |
| .../desktop/issues/22492 | minimum window size not adjusted by scale/zoom | open |
| github.com/microsoft/vscode/issues/44673 | toast buttons overflowed and were not shown | closed completed 2018; mend not described |
| .../vscode/issues/115878 | unclear content at 400% (WCAG 1.4.10 tag) | closed completed; mend not described |
| .../vscode/issues/351431 | tool switches invisible at normal zoom, only visible zoomed out | closed as duplicate |
| forum.obsidian.md/t/.../122189 | settings window opens at 100% then jumps to the zoom | no fix in thread |
Slack, Discord, Notion, Teams layout complaints at high zoom: none confirmed (Discord support pages did not answer).

### B8. WCAG
- 1.4.4: "Except for captions and images of text, text can be resized without assistive technology up to 200 percent without loss of content or functionality." (w3.org/WAI/WCAG22/Understanding/resize-text.html). Truncation is acceptable only if "the component's full content is available on focus or after user activation". So at 200% nothing may be clipped or overlap.
- 1.4.10 (AA): "Content can be presented without loss of information or functionality, and without requiring scrolling in two dimensions for: Vertical scrolling content at a width equivalent to 320 CSS pixels; Horizontal scrolling content at a height equivalent to 256 CSS pixels. Except for parts of the content which require two-dimensional layout for usage or meaning." (.../Understanding/reflow.html). "320 CSS pixels is equivalent to a starting viewport width of 1280 CSS pixels wide at 400% zoom." Exceptions include data tables and toolbars that must stay in view; terminals are not mentioned.
- Meaning: 400% of a 1280 px window = one column of 320 CSS px that wraps and scrolls one way; at 200% (640) the same rules hold for text. Note VS Code's 400 px minimum window is already above 320 (as a window minimum, not a claim of conformance). Applying web criteria to a desktop app is a target, not something these pages assert for this app.

## Gaps
Edge chrome, Cursor, Slack, Notion: almost nothing per element. Borders, native menus, tooltips: no statement anywhere. Zed whole-UI zoom: no command found beyond UI font size (rem based, `window.set_rem_size(ui_font_size)`).
