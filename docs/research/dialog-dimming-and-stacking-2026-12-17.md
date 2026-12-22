# Dialog dimming and stacked dialogs — 2026-12-17

- **Status:** decided in part (user 2026-12-17): one dialog at a time → settings-ui-conventions rule 11. Dimming behind a dialog: open (user leans to none) → that document's "Open" list.
- **Method:** engram-research medium, stopped at the user's request before the cross-family review — **medium (cross-family review not run)**. Three Claude collectors (platforms, real apps, stacked dialogs); main checked every load-bearing value below against the original source on 2026-12-17.
- **Earlier reports:** `stacked-dialogs-and-dimming-2026-12-16.md` (light), `unknown-outcome-retry-boundary-2026-12-16.md`.

## Findings (all read in the original; confidence = likely unless marked)

| Item | Dims behind a dialog? | Source |
|---|---|---|
| Classic Win32 dialogs / MessageBox | No dimming described; modal = the owner window is disabled (unsure — docs only, rendering not observed) | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-messageboxw |
| WinUI ContentDialog (Windows 11 style) | Yes, 30% black: `<Rectangle x:Name="SmokeLayerBackground" Fill="{ThemeResource ContentDialogSmokeFill}" />`, `ContentDialogSmokeFill` = `SmokeFillColorDefaultBrush`, `SmokeFillColorDefault` = `#4D000000` | microsoft/microsoft-ui-xaml `controls/dev/CommonStyles/ContentDialog_themeresources.xaml`, `Common_themeresources_any.xaml` |
| HTML `<dialog>` default (spec and Chromium) | Yes, 10% black: `background-color: rgba(0,0,0,0.1)` | chromium `third_party/blink/renderer/core/html/resources/html.css`; WHATWG HTML rendering §flow-content-3 |
| Chrome settings-page dialogs (`cr-dialog`) | Yes, 60% black: `dialog::backdrop { background-color: rgba(0, 0, 0, 0.6); …}` (rendered page not observed) | chromium `ui/webui/resources/cr_elements/cr_dialog/cr_dialog.css` |
| VS Code | Its own dialog dims 50% (`.monaco-dialog-modal-block.dimmed { background: rgba(0, 0, 0, 0.5); }`), but by default it shows native OS dialogs: `'window.dialogStyle'` default `'native'` | microsoft/vscode `src/vs/base/browser/ui/dialog/dialog.css`, `src/vs/workbench/electron-browser/desktop.contribution.ts` |
| Material (material-web) | Yes, scrim at 32% | material-components/material-web `dialog/internal/_dialog.scss` |
| GNOME libadwaita AdwDialog | Yes, a light shade (`dimming { background-color: RGB(from var(--shade-color) r g b / calc(alpha * 2)); }`) | GNOME/libadwaita `src/stylesheet/widgets/_dialogs.scss` |
| Angular CDK overlay | Yes, 32% per dialog (`$overlay-backdrop-color: rgba(0, 0, 0, 0.32)`) | angular/components `src/cdk/overlay/_index.scss` |
| This app | Yes, 55% per dialog; a stacked dialog adds a second layer | `src/components/ui/Modal.tsx` |

Reading (interpretation): dimming is common in web-built screens and in WinUI, at 10–60%; native Win32 dialogs, which are most of what a Windows user sees, do not dim, and VS Code on Windows shows those by default. 55% is at the dark end.

## Stacked dialogs

- WinUI forbids a second ContentDialog per window: "There can only be one ContentDialog open per window at a time. Attempting to open two content dialogs will throw an exception." (learn.microsoft.com dialogs page)
- Fluent UI React v9: "Don't open nested `Dialog`s. They are an anti-pattern and should be avoided. Nested dialogs create complex focus restoration logic and confuse users. If your design requires stacking dialogs, consider using a multi-step wizard within a single dialog, sequential dialogs, or a different UI component (panels, sidebars, popovers)." When nested anyway, the inner backdrop is transparent (`nestedDialogBackdrop: { backgroundColor: tokens.colorTransparentBackground }`). (microsoft/fluentui react-dialog `DialogBestPractices.md`, `useDialogSurfaceStyles.styles.ts`)
- Bootstrap 5.3: "Nested modals aren't supported as we believe them to be poor user experiences."
- MUI: "any two modals with a backdrop is discouraged … use the `hideBackdrop` prop on nested Modals".
- HTML: "When multiple elements have been placed into the top layer, each one has its own `::backdrop` pseudo-element." (MDN) — so dims compound unless the app prevents it.
- Zag (Chakra v3) docs show the opposite choice as an example: a parent's backdrop grows darker per nested layer (`opacity: calc(0.4 + var(--nested-layer-count) * 0.1)`).

## Limitations

- No cross-family review (stopped by the user). Apple HIG on sheets ("close the first sheet before opening a second") comes from the 2026-12-16 light report and was not re-read here.
- Not checked: macOS sheet / alert rendering, Windows 11 Settings app dialogs (whether they use ContentDialog), Slack, Discord, Notion, Firefox.
