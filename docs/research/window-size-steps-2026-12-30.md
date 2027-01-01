# Default size steps for windows, dialogs, popups and tooltips (2026-12-30)

Question: which sizes should a new window, dialog, popup or tooltip pick from, so that nobody chooses a size per screen?

Collected 2026-12-30 by one worker; not reviewed. Outside sources were opened that day and read mostly from default-branch source (moving links, versions not pinned). Nothing was run. App sizes are CSS px (logical px for OS windows).

## Conclusion

Proposal, not a decision. Six steps: one tooltip width, one popup width, one dialog width, two window sizes, and menus that fit their content.

| Step | Value | For | Basis |
|---|---|---|---|
| Tooltip | max 320 wide, wraps | hover text | Windows ToolTipMaxWidth 320, Material rich tooltip 320. **Split**: most web systems use 240 to 288. Taking 320 rather than 240 is this report's judgment (our tooltips carry paths). |
| Popup | 360 wide | popovers, detail cards, small pickers, notice boxes | The app's two fixed-width popovers with the largest width (add items, detail card) are already 360. No outside step of 360 was found (**unverified**); Primer and Chrome stop at 320. |
| Dialog | max 480 wide | every in-window dialog | Primer `large` 480; inside Windows 320 to 548 and Material 280 to 560. |
| Small window | 420 x 520 | one item's screen (presets, launch blocked) | The app only: the mocks the user chose (S102 TRD). No outside basis (**unverified**). |
| Large window | 970 x 750 | settings, graph, any screen with a list beside content | ADR-0587 (user's choice from mocks; JetBrains 900 x 700, OBS 981 x 730; width near Atlassian `x-large` 968). |
| Menu | natural width, min 190 | menus | Keep as is; outside menu widths were not surveyed. |

Rules that go with the steps:
- A dialog's step is a **cap**: our `Modal` already fits the content unless `fill` is set (`src/components/ui/Modal.tsx:56-58`). Height follows the content, stops at the app window, then scrolls inside.
- Every popup and tooltip is cut to the app window (already so: `src/components/ui/FloatingLayer.tsx:147-150`).
- A window is cut to the monitor's work area (as S102 TRD D5/D7 and ADR-0587 do).
- Remembering a resized size: **split by kind**, see B5. Proposal: keep ADR-0587 for settings, decide per new window kind (no evidence picks one rule).

Outside the steps: the main window (1280 x 800) and tab pop-outs (720 x 500). They are work windows, not dialogs, and a dragged tab usually brings its own size.

## A. The app today

### OS windows

| What | Size | Where |
|---|---|---|
| Main window | 1280 x 800 | `src-tauri/tauri.conf.json:19-20` |
| Tab pop-out | 720 x 500 | `src-tauri/src/pc/windows/popout.rs:291` |
| Launch blocked | 420 x 520 | `src-tauri/src/launch_block.rs:43` |
| Presets (planned) | 420 x 520 | `docs/process/S102-light-windows/trd.md:34` |
| Reference graph (planned) | 960 x 640 | `docs/process/S102-light-windows/trd.md:35` |
| Settings (branch `origin/v0.5.0/fix/pc-connection-page`, not in this tree) | 970 x 750, min 580 x 480 | `src-tauri/src/layout/settings_window.rs:13`, ADR-0587 |

ADR-0587's basis, read on that ref: the settings page grows no wider than 970; the user picked 970 x 750 on mocks; seven products were read (JetBrains 900 x 700, Zed 900 x 750, OBS 981 x 730); the given size is remembered, the place is not. The settings page content is capped at 790 (`src/components/ui/uiParts.css:515`) beside a 180 tab list (`:602`). `ui-conventions.md` C75 (same ref) records a 900 to 981 by 700 to 750 range.

Related rows already in `docs/conventions/ui-conventions.md`: C61 (first size fits the contents, centered on the owner). `ui-rules.md` R18 (a popup takes its natural size, capped at the window, own scroll).

### In-window dialogs (max width)

| Width | Where |
|---|---|
| 380 (default of `Modal`) | `src/components/ui/Modal.tsx:90` |
| 400 (default of `Dialog`, so of `ConfirmDialog`) | `src/components/ui/Dialog.tsx:22` |
| 440 | `src/device/BlockedLaunchDialog.tsx:26`, `src/components/layout/RestoreModal.tsx:69`, `src/slots/settings/pcLink/AddPcDialog.tsx:555`, `AddPhoneDialog.tsx:44`, `EditPcDialog.tsx:127`, `RenamePhoneDialog.tsx:47`, `ApprovalPopup.tsx:162` (same folder), `src/slots/settings/phoneLink/PhonePcDialog.tsx:67`, `src/slots/library/list/renameQuestions.tsx:48` |
| 480 | `src/device/FolderPickerDialog.tsx:105`, `src/device/MoveUnderPicker.tsx:59`, `src/components/slot/AgentMonitoringPicker.tsx:131` (both pickers: list max height 60vh) |
| 500 | `src/slots/library/list/deleteQuestion.tsx:152` (three buttons) |

### Popups, menus, cards

| What | Size | Where |
|---|---|---|
| New preset picker | 320 wide | `src/components/preset/NewAgentPresetPicker.tsx:238` |
| Launch notice box | 330, max window - 1.5rem | `src/components/launch/LaunchNoticePopup.tsx:193` |
| Add items popover | 360 wide | `src/components/preset/AddItemsPopover.tsx:201` |
| Preset detail card | 360 wide | `src/components/preset/DetailFlyout.tsx:79` |
| Unsaved drafts | min 240, max 420 | `src/slots/library/tree/UnsavedDrafts.tsx:161` |
| Usage limits | min 220, max 32rem (512) | `src/components/slot/UsageSlot.tsx:879-887` |
| Field error box | field width, min 170 | `src/components/ui/FieldErrorBox.tsx:16,62` |
| Zoom percent | 64 wide | `src/components/layout/ZoomPercent.tsx:38` |
| Menu | `max-content`, min 190, max window | `src/components/ui/ContextMenu.tsx:109,116-117`, `src/components/ui/uiParts.css:641` |
| Search list | 8 rows of 28 | `src/components/preset/SearchList.tsx:27,121` |
| Problem list | max 40% of the height | `src/components/preset/ProblemList.tsx:19` |

### Tooltips

| Kind | Size | Where |
|---|---|---|
| Dim reason | one line (`nowrap`), no max width; clipped at the window | `src/components/preset/EditorRow.tsx:219-229` |
| Reference graph hover | natural width, wraps anywhere; clipped at the window | `src/slots/reference-graph/Popup.tsx:18-23`, `referenceGraph.css:181-186` |
| Native `title=` (agent tree, library, preset editor and more) | the browser's own; the app sets no size | e.g. `src/components/preset/EditorRows.tsx:148`, `DetailFlyout.tsx:273` |

No tooltip has a maximum width of its own. A popup or tooltip is capped by the window less a margin (`FloatingLayer.tsx:147-150`); a tooltip is clipped, not scrolled (ADR-0431).

## B. Conventions

### B1. Dialog width steps

| System | Steps (px or dp) | Small screen | Source |
|---|---|---|---|
| Fluent 2 (React v9) | one: max 600, height fits content | full width below a breakpoint; max height 100dvh | [source](https://github.com/microsoft/fluentui/blob/master/packages/react-components/react-dialog/library/src/components/DialogSurface/useDialogSurfaceStyles.styles.ts) |
| Material 3 (Compose) | one range: 280 to 560 | - | [AlertDialog.kt](https://github.com/androidx/androidx/blob/androidx-main/compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/AlertDialog.kt) |
| Primer | 296 / 320 / 480 / 640 (default); height 480 / 640 or auto | max `100dvw - 64`; full screen variants under 768 | [CSS](https://github.com/primer/react/blob/main/packages/react/src/Dialog/Dialog.module.css), [docs](https://primer.style/product/components/dialog) |
| Carbon | xs / sm / default / lg as **percent** of the window per breakpoint (default 84 / 60 / 48%; xs 48 / 32 / 24%; lg 96 / 84 / 72%) | 100% | [_modal.scss](https://github.com/carbon-design-system/carbon/blob/main/packages/styles/scss/components/modal/_modal.scss) |
| Atlassian | 400 / 600 (default) / 800 / 968 | not read | [width.js](https://unpkg.com/@atlaskit/modal-dialog@17.5.2/dist/es2019/internal/width.js) |
| Windows (WinUI ContentDialog) | one range: 320 to 548 wide, 184 to 756 high | - | [XAML](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/ContentDialog_themeresources.xaml) |
| libadwaita | alert: 300, max 372, wide 600; preferences dialog 640 | alert switches to a stacked layout | [alert](https://github.com/GNOME/libadwaita/blob/main/src/adw-alert-dialog.c), [preferences](https://github.com/GNOME/libadwaita/blob/main/src/adw-preferences-dialog.ui) |
| Apple HIG | no numbers: a sheet uses a reasonable default size, avoids covering most of its window | - | [Sheets](https://developer.apple.com/design/human-interface-guidelines/sheets) |
| Chrome | 320 / 448 / 512 (views); WebUI `cr-dialog` 512 | max height 100vh | [layout_provider.h](https://github.com/chromium/chromium/blob/main/ui/views/layout/layout_provider.h), [cr_dialog.css](https://github.com/chromium/chromium/blob/main/ui/webui/resources/cr_elements/cr_dialog/cr_dialog.css) |
| VS Code | min 480, max 90vw, max height 90vh | the 90vw cap | [dialog.css](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/dialog/dialog.css) |

**Split**: named steps (Primer, Carbon, Atlassian, Chrome) against one range that fits content (Fluent, Material, Windows).

### B2. Default window sizes in desktop apps

| App | Size | Source |
|---|---|---|
| VS Code | empty window 1200 x 800, workspace 1440 x 900, auxiliary 1024 x 768; minimum 400 x 270 | [window.ts](https://github.com/microsoft/vscode/blob/main/src/vs/platform/window/common/window.ts) |
| VS Code, Process Explorer / Issue Reporter | 800 x 500 / 700 x 800 | [light-tool-windows](light-tool-windows-2026-12-30.md) |
| JetBrains, settings | 900 x 700 | [SettingsNonModalDialog.kt](https://github.com/JetBrains/intellij-community/blob/master/platform/platform-impl/src/com/intellij/openapi/options/newEditor/SettingsNonModalDialog.kt) |
| Windows Terminal | 120 columns x 30 rows (cells, not px) | [defaults.json](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalSettingsModel/defaults.json) |
| PowerToys, settings | minimum 480 x 480; first size is the system's, then the saved placement | [XAML](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/MainWindow.xaml), [code](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/MainWindow.xaml.cs) |
| Chrome | dialog widths only (B1); its first browser window size was not read (**unverified**) | - |

Guidelines give no default number: Microsoft says a size appropriate to the contents, not maximized or near it ([window management](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt)); GNOME the same ([windows](https://developer.gnome.org/hig/patterns/containers/windows.html)), with 1024 x 600 the smallest desktop screen to support ([adaptive](https://developer.gnome.org/hig/guidelines/adaptive.html)); Apple says minimize empty areas and set a minimum and maximum ([windows](https://developer.apple.com/design/human-interface-guidelines/windows)).

### B3. Tooltip width and long text

| System | Max width | Long text | Source |
|---|---|---|---|
| Fluent 2 | 240 | wraps, breaks words | [source](https://github.com/microsoft/fluentui/blob/master/packages/react-components/react-tooltip/library/src/components/Tooltip/useTooltipStyles.styles.ts) |
| Atlassian | 240 (a second 420 rule exists in the same CSS; its use was not read) | wraps; an ellipsis rule also present | [CSS](https://unpkg.com/@atlaskit/tooltip@24.4.11/dist/es2019/tooltip-container.compiled.css) |
| Primer | 250 | wraps, balanced | [CSS](https://github.com/primer/react/blob/main/packages/react/src/TooltipV2/Tooltip.module.css) |
| JetBrains | help tooltip 250, action tooltip unlimited | at most 10 lines, then link to help | [SDK](https://plugins.jetbrains.com/docs/intellij/tooltip.html) |
| Carbon | 288 (a second variant 176) | wraps, breaks words | [_tooltip.scss](https://github.com/carbon-design-system/carbon/blob/main/packages/styles/scss/components/tooltip/_tooltip.scss) |
| Material 3 | plain 200, rich 320 | wraps | [Tooltip.kt](https://github.com/androidx/androidx/blob/androidx-main/compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/Tooltip.kt) |
| Windows | 320 | wraps | [XAML](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/ToolTip_themeresources.xaml); keep it short ([guideline](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-tooltips-and-infotips)) |
| VS Code (hover) | 500 by default | wraps; some parts ellipsis | [hoverWidget.css](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/hover/hoverWidget.css) |
| Chrome (views) | 800 or half the screen, whichever is less | wraps | [tooltip_aura.cc](https://github.com/chromium/chromium/blob/main/ui/views/corewm/tooltip_aura.cc) |
| Apple HIG | no width: 60 to 75 characters | shorten | [Offering help](https://developer.apple.com/design/human-interface-guidelines/offering-help) |

Content on hover must be dismissible, hoverable and persistent ([WCAG 1.4.13](https://www.w3.org/WAI/WCAG22/Understanding/content-on-hover-or-focus.html)). Our tooltips take no pointer, so text that does not fit them cannot be scrolled to; long content belongs in a popup.

### B4. Short or long content, small screen, zoom

- Short content: Fluent and Primer (`height: auto`) fit the height to the content; Windows, Material and VS Code set a floor width (320, 280, 480). Tooltips everywhere are as wide as their text up to the max.
- Long content: cap the height at the screen or window and scroll the body (Fluent 100dvh, Primer `100dvh - 64`, VS Code 90vh, Windows 756).
- Small screen: go full width or full screen (Fluent, Primer, Carbon), or keep a margin.
- Zoom: CSS px sizes grow with page zoom, so the window caps above are what keeps them usable. [WCAG 1.4.10](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html) asks reflow at 320 CSS px wide. For OS windows the app differs by kind: a light window multiplies its first size by the zoom (S102 TRD D7), the settings window does not (ADR-0587, consequences). No outside source on scaling an OS window's first size by app zoom was looked for (**unverified**).

### B5. Is a resized size remembered

| Kind | Practice |
|---|---|
| OS windows | Mostly yes. Microsoft: save monitor, size, place and state, except where people are far more likely to start over ([window management](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt)); Apple: the system remembers size and placement ([windows](https://developer.apple.com/design/human-interface-guidelines/windows)); GNOME: apps that restore content also restore size ([windows](https://developer.gnome.org/hig/patterns/containers/windows.html)); VS Code ([windows.ts](https://github.com/microsoft/vscode/blob/main/src/vs/platform/windows/electron-main/windows.ts)), Windows Terminal when `persistedWindowLayout` is set, off otherwise ([startup](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup)), PowerToys ([code](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/MainWindow.xaml.cs)), JetBrains dialogs that name a dimension key ([DialogWrapper](https://github.com/JetBrains/intellij-community/blob/master/platform/platform-api/src/com/intellij/openapi/ui/DialogWrapper.java)). |
| In-window dialogs, popups, tooltips | No source read describes remembering one; not searched for on purpose (**unverified**). |
| Ours | Settings: size yes, place no (ADR-0587). Light windows: place not remembered (ADR-0591 decision 4); size memory not stated there. |

## C. Comparison and what would change

| Step | Fluent | Material | Primer | Carbon | Atlassian | Windows | Chrome | libadwaita | Proposed |
|---|---|---|---|---|---|---|---|---|---|
| Tooltip max | 240 | 200 / 320 | 250 | 288 | 240 | 320 | 800 | not read | 320 |
| Small dialog or popup | - | 280 min | 296, 320 | % | 400 | 320 min | 320 | 300 | 360 (popup) |
| Middle dialog | 600 max | 560 max | 480 | % | 600 | 548 max | 448, 512 | 372 max | 480 |
| Large | - | - | 640 | % | 800, 968 | - | - | 600, 640 | 970 x 750 (window) |

| Today | Becomes | Visible effect |
|---|---|---|
| Dialogs 380, 400, 440 | 480 | wider only where the content reaches the cap (+40 to +100) |
| Delete question 500 | 480 | 20 narrower; whether its three buttons still fit one row is **unverified** |
| Pickers 480 | 480 | none |
| Popups 320, 330 | 360 | +30 to +40 |
| Popups 360 | 360 | none |
| Unsaved drafts 240 to 420, usage 220 to 512 | keep | they fit a table or list to its content |
| Tooltips without a cap | max 320, wrap | the dim reason wraps instead of running on one line |
| Native `title=` | unchanged | a cap reaches them only if they move to an app tooltip |
| Presets, launch blocked 420 x 520 | 420 x 520 | none |
| Reference graph 960 x 640 | 970 x 750 | 10 wider, 110 taller; the S102 mocks the user chose show 960 x 640, so this needs the user |
| Settings 970 x 750 | 970 x 750 | none |
| Main 1280 x 800, pop-out 720 x 500 | unchanged | none |

A smaller alternative for dialogs: 440 (what nine screens already use, near Chrome's 448). It moves fewer dialogs but narrows both pickers and the delete question.
