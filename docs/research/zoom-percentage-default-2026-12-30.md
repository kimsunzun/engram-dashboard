# Zoom: percentage shown for a moment, and a default zoom - research facts

Read 2026-12-30 from the default branches (main) of each repository, as raw files, and from the help pages named. Line numbers are of that day. "Read from code" = the behaviour follows from the lines quoted; no product was run. The repository facts (B) are of commit c264630c6.

## A1. VS Code (window.zoomPerWindow = true, the default)

| Question | Fact | Source and quote |
|---|---|---|
| The setting changes: a window zoomed by key | It loses its own zoom and takes the new setting. All windows of the instance are set as soon as one of them differs from the new value; no check for "zoomed by key" | [window.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/electron-browser/window.ts) 1175-1193: "if (getZoomLevel(window) !== this.configuredWindowZoomLevel) { applyZoomLevel = true; break; }" ... "applyZoom(this.configuredWindowZoomLevel, ApplyZoomTarget.ALL_WINDOWS);" |
| ... a window not zoomed | Takes the new setting, same lines | same |
| When it runs | On a change of window.zoomLevel, or when zoomPerWindow is turned to false | window.ts 386 |
| Reset Zoom (Ctrl+NumPad0) | Goes to the setting when zoom is per window; to 0 when it is for all windows (and writes 0 into the setting) | [windowActions.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/electron-browser/actions/windowActions.ts) 115-128: "reset to 0 when we apply to all windows" / "otherwise, reset to the default zoom level" |
| Zoom In / Out | One level from the window's own level; only the active window; the setting is not written | windowActions.ts 104-107, 168, 201 |
| At the limit (-8 / 8) | Nothing happens | windowActions.ts 131: "if (level > MAX_ZOOM_LEVEL \|\| level < MIN_ZOOM_LEVEL) { return;" |
| Kept over a restart | Yes, only while it differs from the setting. The window tells the main process its level only if it differs, else undefined; that goes into the saved window state | window.ts 1138-1143: "if (this.configuredWindowZoomLevel !== currentWindowZoomLevel) { notifyZoomLevel = currentWindowZoomLevel; }"; [windowImpl.ts](https://github.com/microsoft/vscode/blob/main/src/vs/platform/windows/electron-main/windowImpl.ts) 1637 "state.zoomLevel = this.customZoomLevel;", 1651 (restore) |
| Does it win over a setting changed meanwhile | Yes, if the change was made while the window was not open: a saved own zoom is used before the setting. If the window was open, the change had already cleared it (first row; read from code) | windowImpl.ts 1752-1758: "if (typeof this.customZoomLevel === 'number') { return this.customZoomLevel; }"; [desktop.main.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/electron-browser/desktop.main.ts) 156-165: "if (this.configuration.isCustomZoomLevel ..." |
| Status bar entry: when | While the window's level differs from the setting (not from 0) | window.ts 1158-1172 |
| ... what it says | Only an icon, zoom-out below and zoom-in above the setting. Name "Window Zoom". Its hover holds -, the level number, +, "Reset", a gear ("Settings"); the number's tooltip is "Zoom Level: {0} ({1}%)" | window.ts 1166-1168, 1241-1264, 1278-1282 |
| Percentage shown by itself after a key | None in these files | window.ts, windowActions.ts |

Conflict: the docs page says otherwise - Zoom In / Out is "persisted in the window.zoomLevel setting", Reset is "reset the zoom level to 0" ([docs, accessibility](https://code.visualstudio.com/docs/configure/accessibility/accessibility)). The code does that only with zoomPerWindow = false. The code is the newer word.

## A2. Chrome / Chromium

| Question | Fact | Source and quote |
|---|---|---|
| "Page zoom" changes: pages zoomed by hand | They keep their zoom. Entries equal to the new default are dropped, so from then on those follow the default | [host_zoom_map_impl.cc](https://github.com/chromium/chromium/blob/main/content/browser/host_zoom_map_impl.cc) 381-409: "First, remove all entries that match the new default zoom level." / "Second, update zoom levels for all pages that do not have an overriding entry." |
| A page set back to the default by key | Has no entry any more; follows later changes of the default | same file 304-305: "if (blink::ZoomValuesEqual(level, default_zoom_level_)) { host_zoom_levels_.erase(host);" |
| Over a restart | Per-site zooms and the default are saved in prefs; on load an entry equal to the default is removed | [chrome_zoom_level_prefs.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/zoom/chrome_zoom_level_prefs.cc) OnZoomLevelChanged, ExtractPerHostZoomLevels |
| Ctrl+0 | Goes to the default of the settings, not to 100% | [page_zoom.cc](https://github.com/chromium/chromium/blob/main/components/zoom/page_zoom.cc) 81-82: "if (zoom == content::PAGE_ZOOM_RESET) { zoom_controller->SetZoomLevel(default_zoom_level);" |
| Steps | 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500%. The default is inserted if it is not one of them | [page_zoom.cc (blink)](https://github.com/chromium/chromium/blob/main/third_party/blink/common/page/page_zoom.cc) kPresetBrowserZoomFactorsArray; page_zoom.cc PresetZoomValues: "insert the value while preserving the ordering" |
| Press at the limit | No bubble, and a bubble that is up does not get its time again. The command is off at the limit, and the zoom code sets nothing there | [browser_command_controller.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/browser_command_controller.cc) 1271-1275 "UpdateCommandEnabled(IDC_ZOOM_PLUS, CanZoomIn(zoom_target))"; page_zoom.cc 121 "ZoomPlus_AtMaximum" with no SetZoomLevel |
| Ctrl+0 at the default | No bubble, twice over: the command is off, and a change from default to default may not show it | browser_command_controller.cc 1272 (CanResetZoom); [zoom_controller.cc](https://github.com/chromium/chromium/blob/main/components/zoom/zoom_controller.cc) 554-560: "The zoom bubble should not be shown ... when zoom level is not changed from default." |
| Ctrl+0 from another zoom | Shows it (100% or the default): old and new level differ | zoom_controller.cc 556-560 |
| A change of the default in the settings | No bubble | zoom_controller.cc 568: "We never show a zoom bubble for an event we didn't generate." |
| Time | 1.5 s; 5 s after its own - / + / Reset was pressed. A further zoom refreshes the text in the same bubble and starts the time again | [zoom_bubble_view.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/location_bar/zoom_bubble_view.cc) 62 "kBubbleCloseDelayDefault = base::Milliseconds(1500)"; 146 "Refresh() { UpdateZoomPercent(); StartTimerIfNecessary(); }" |
| Hover | Keeps it open (stops the time); leaving starts the full time again. Focus in it does the same, a tap makes it stay | zoom_bubble_view.cc 211-217 "OnMouseEntered ... StopTimer();" |
| Other ways it closes | A mouse or touch press in the window; Esc, or any key while a page text field has the focus; a tab switch; full screen on or off | [location_bar_bubble_delegate_view.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/location_bar/location_bar_bubble_delegate_view.cc) WebContentMouseHandler::OnEvent, OnVisibilityChanged, OnFullscreenStateChanged |
| Place | Under the zoom icon in the address bar, hung from its top right corner; moved to stay on screen. With no toolbar (full screen): top right, 20 px from the screen edge | same file: "views::BubbleBorder::TOP_RIGHT", "set_adjust_if_offscreen(true)", "kBubblePaddingFromScreenEdge = 20"; [zoom_bubble_manager_views.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/location_bar/zoom_bubble_manager_views.cc) GetZoomBubbleAnchor |
| Focus | Does not take it when shown after a key | same file: "GetWidget()->ShowInactive();" |
| Width | Fixed to the widest step, so 80% to 200% does not resize it | zoom_bubble_view.cc ZoomValue: "to ensure that the size of ZoomBubbleView is fixed" |
| Animation | The bubble's own files set none. They only turn the widget's visibility animation off on a full screen change ("ANIMATE_NONE"), so the general widget show / hide animation applies otherwise. What that is on Windows: unverified | same files |

## A3. Edge, Firefox, Windows Terminal

- **Edge** (no source to open; help only): "To set the default zoom level for all websites in Microsoft Edge: ... Select the desired zoom level from the drop-down menu for Page zoom under Visibility."; Ctrl+0 = "Reset zoom level to default"; Ctrl+plus / minus = "Zoom in by 25%" (its help text); per-site list "Zoom levels" ([Accessibility features in Microsoft Edge](https://support.microsoft.com/en-us/accessibility/edge/accessibility-features-in-microsoft-edge)). What a changed default does to a zoomed site: not said there.
- **Firefox**
  - Default changed: a site with its own zoom keeps it; others take the new default. [FullZoom.sys.mjs](https://github.com/mozilla-firefox/firefox/blob/main/browser/components/tabbrowser/FullZoom.sys.mjs) #onContentPrefChanged: "If the current page doesn't have a site-specific preference, then its zoom should be set to the new global preference".
  - Ctrl+0: to the default, and the site's own entry is removed. #reset: "ZoomUI.getGlobalValue().then(value => ... setZoomForBrowser(browser, forceValue || value)" and "this.#removePref(browser)".
  - Zoomed by key back to the default value: the value is still saved as the site's own (#applyZoomToPref always sets it), so it does not follow a later default. Chrome drops it (A2). Read from code.
  - Limit and reset at the default: the commands are off (#updateCommands).
  - Steps come from the pref toolkit.zoomManager.zoomValues. [all.js](https://github.com/mozilla-firefox/firefox/blob/main/modules/libpref/init/all.js) 3015 sets it with no platform condition: 20 to 200% in tens, then 220, 240, 260, 280, 300, 400, 500%; values under the minimum of 30% are cut. [viewZoomOverlay.js](https://github.com/mozilla-firefox/firefox/blob/main/toolkit/content/viewZoomOverlay.js) holds another list, used only if the pref is missing: 30, 50, 67, 80, 90, 100, 110, 120, 133, 150, 170, 200, 240, 300, 400, 500%. firefox.js does not set the pref, so the first list should be the one in use (likely; not seen in a running Firefox).
  - Display: no bubble that goes by itself. A button in the address bar with the percentage, shown while the zoom is not the default; pressing it resets; it is animated on a change unless reduced motion is on. [ZoomUI.sys.mjs](https://github.com/mozilla-firefox/firefox/blob/main/browser/modules/ZoomUI.sys.mjs) updateZoomUI: "Hide urlbar zoom button if zoom is at the default zoom level", "if (aAnimate && !win.gReduceMotion)".
- **Windows Terminal** (font size of the pane, not the window)
  - The keys change an offset on top of the profile's size; a settings change keeps the offset and adds it to the new size. [ControlCore.cpp](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalControl/ControlCore.cpp) 1258-1280: "fontSize = std::max(fontSize + _accumulatedFontSizeDelta, 1.0f)", called from the settings update at 1045.
  - resetFontSize sets the offset to 0, so it goes to the setting; with no offset it does nothing (1295-1301: "No point in doing this if there was no delta."). Docs: "This resets the text size to the default value." ([actions](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/actions)).
  - No percentage. It does have an overlay that goes by itself: columns x rows after a resize, 750 ms ([TermControl.cpp](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalControl/TermControl.cpp) 2339-2374, _ShowResizeOverlay).

**Where they differ - a changed default and a window or page zoomed by key:** VS Code sets all open windows to the new value; Chrome and Firefox leave the zoomed ones; Windows Terminal moves them along, keeping the offset.
**Where they agree:** reset goes to the default set in the settings, in all of them.

## A4. The setting: words and control

| Product | Label (en) | Label (ko) | Control and steps | Help text | Source |
|---|---|---|---|---|---|
| Chrome, Appearance | "Page zoom" | 페이지 확대/축소 | Drop-down (select) of the 17 presets of A2, as "110%" | none under it | [appearance_page.html.ts](https://github.com/chromium/chromium/blob/main/chrome/browser/resources/settings/appearance_page/appearance_page.html.ts) 317-330; [settings_strings.grdp](https://github.com/chromium/chromium/blob/main/chrome/app/settings_strings.grdp) IDS_SETTINGS_PAGE_ZOOM_LABEL; ko: [generated_resources_ko.xtb](https://github.com/chromium/chromium/blob/main/chrome/app/resources/generated_resources_ko.xtb) id 7719367874908701697 (id computed from the English text), same words in the [ko help page](https://support.google.com/chrome/answer/96810?hl=ko) |
| Chrome on Android | "Default zoom" | - | Slider with a preview text | - | [help page, Android](https://support.google.com/chrome/answer/96810?hl=en) |
| Edge | "Page zoom" | 페이지 확대/축소 | Drop-down; steps not named | - | [en](https://support.microsoft.com/en-us/accessibility/edge/accessibility-features-in-microsoft-edge), [ko](https://support.microsoft.com/ko-kr/accessibility/edge/accessibility-features-in-microsoft-edge) |
| Firefox | "Default zoom" | 기본 확대/축소 | Drop-down (moz-select) of its zoom steps, "{ $percentage }%" | none for the zoom itself | [accessibility.mjs](https://github.com/mozilla-firefox/firefox/blob/main/browser/components/preferences/config/accessibility.mjs) 183-217, 489-499; [preferences.ftl](https://github.com/mozilla-firefox/firefox/blob/main/browser/locales/en-US/browser/preferences/preferences.ftl) 424-431; [ko](https://github.com/mozilla-l10n/firefox-l10n/blob/main/ko/browser/browser/preferences/preferences.ftl) 381-387 |
| VS Code | "Window: Zoom Level" (made from the key; the exact rendering is unverified) | no label of its own; the description is below | A number, default 0, -8 to 8, decimals allowed | "Adjust the default zoom level for all windows. Each increment above `0` (e.g. `1`) or below (e.g. `-1`) represents zooming `20%` larger or smaller. You can also enter decimals ..." / ko: "모든 창의 기본 확대/축소 수준을 조정합니다. ..." | [desktop.contribution.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/electron-browser/desktop.contribution.ts) 202-210; [ko language pack](https://github.com/microsoft/vscode-loc/blob/main/i18n/vscode-language-pack-ko/translations/main.i18n.json) |
| Slack, Preferences > Accessibility | "Zoom" | 확대/축소 | "select your zoom level"; kind of control and steps not named | - | [en](https://slack.com/help/articles/236067467-Adjust-your-zoom-level-in-Slack), [ko](https://slack.com/intl/ko-kr/help/articles/236067467-Adjust-your-zoom-level-in-Slack) |
| Discord | "Zoom Level" slider | - | unverified: only third-party pages name it, the official page could not be opened | - | - |

Other Korean words found: Reset in Chrome's bubble 초기화; its accessible name 기본 확대/축소 수준으로 재설정; VS Code "Reset Zoom" 확대/축소 다시 설정; "Zoom Level: {0} ({1}%)" 확대/축소 수준: {0}({1}%).

## A5. How the percentage is written, and the screen reader

| Product | Written | Screen reader |
|---|---|---|
| Chrome | base::FormatPercent: the ICU percent format of the UI language, so "110%" in English and Korean, and other forms where the language has them (the language differences are known from ICU, not checked) | Yes. The label has the role alert, its name is the icon's "Zoom: 110%" (ko 확대/축소: 110%), and an alert event goes out on every update. zoom_bubble_view.cc 277 "SetRole(ax::mojom::Role::kAlert)", 364-367; [generated_resources.grd](https://github.com/chromium/chromium/blob/main/chrome/app/generated_resources.grd) IDS_TOOLTIP_ZOOM |
| Firefox | "110%" ("zoom-button.label = %S%%") | The button has the aria-label "110%, Reset zoom level" ([browser.properties](https://github.com/mozilla-firefox/firefox/blob/main/browser/locales/en-US/chrome/browser/browser.properties) 49-54). No live role on it in the markup read ([navigator-toolbox.inc.xhtml](https://github.com/mozilla-firefox/firefox/blob/main/browser/base/content/navigator-toolbox.inc.xhtml) 400) |
| VS Code | "({1}%)", rounded, only in a tooltip | No announcement in the files read |
| Windows Terminal | none | - |

No product writes a space before the % in English or Korean.

## B. This repository

**The keys.** `src/commands/zoomCommands.ts` registers window.zoomIn (Ctrl+=, Ctrl+Shift+=), window.zoomOut (Ctrl+-), window.zoomReset (Ctrl+0); the keypad keys come as the same. `oncePerPress`: a held key acts once (`src/commands/keybindings.ts` 112). Each calls the shell's `zoom_window {step}` and gets `WindowZoom {level, percent}` back, the number to show, also when nothing changed at a limit. The reply does not say whether anything changed. The help text of zoomReset says "back to 100%", and so do `src-tauri/src/bus/mod.rs` 589-597 (setZoom, "0 = back to 100%") and `prompts/engram-help.md` 165, 312. Test: `src/commands/zoomCommands.test.ts` (each step's call and answer; a phone's refusal).

**The shell.** `src-tauri/src/layout/zoom.rs`: levels -3 to 6, factor 1.2^level, percent rounded: 58, 69, 83, 100, 120, 144, 173, 207, 249, 299. `ZoomStep::Reset` gives 0, `clamp_level` limits every level from outside. `change()` writes the model, then `WindowControl::apply_zoom`. PC command: `src-tauri/src/pc/commands/window_zoom.rs`; OS side: `src-tauri/src/pc/windows/placement.rs` `apply_zoom` / `queue_model_zoom` (main thread; set_zoom reports no failure). LLM: `window.getZoom`, `window.setZoom {level}` (`src-tauri/src/bus/window_verbs.rs`), and `zoom_level` in window.list. A level is an i8, so a percentage between two levels cannot be stored now.

**The page is told.** `window:frame` carries `zoom` (a factor) to that window only (`src-tauri/src/window_facts.rs`); read by `windowZoom()` in `src/components/layout/dock/windowFrame.ts`. It changes for a key, for window.setZoom and for a restore alike and does not say which one it was; the key's own reply is known only to the command in `zoomCommands.ts`.

**Where it is kept.** `WindowAttrs::zoom_level` (`src-tauri/src/layout/manager.rs` 193), saved per window in state.json (`state/schema.rs` 67; missing = 0, a non-integer = 0 with a warning, out of range = clamped, `state/codec.rs`). It is always a plain number: 0 and "follows the default" are not told apart. The theme beside it does that: `theme: Option<UiTheme>`, "None = follows the global theme (setting theme.default)".
- Restart: every window comes back with its level (`state/convert.rs`, `state/restore.rs`).
- Pop-out or torn-off tab or slot: starts with the level of the window it came from (`layout/apply/docking.rs` 338-404, `layout/apply/slot_move.rs` 116-187).
- A new empty window and a settings window open at a literal 0: `layout/apply/windows.rs` 113, `layout/apply/settings_screen.rs` 230 (`host.open(&label, 0)`). Main's first level is WindowAttrs::default() = 0 (`layout/manager.rs` 402).

**ADR-0578.** Whole page of one window, terminals and title row included; level saved per window; new windows at 0; Ctrl+0 back to 100%; no Ctrl+wheel; "No zoom indicator yet: a new screen element, to be proposed to the user with pictures." Decisions 1 and 3 name 100% and 0. What the user decided since is in `docs/process/S90-shell-refactor/README.md` "The zoom percentage" (it leaves open "what a changed default does to a window that was zoomed by key"); pictures: `zoom-indicator-mocks.html` beside it.

**Declaring a setting.** One `SettingDef {key, kind, default, desc}` in `SETTINGS` of `src-tauri/src/settings/registry.rs`. Kinds: Choice, CssLength, CssNumber (range, no unit), IdSet. No integer and no percent kind: a list of percentages fits Choice, any number fits CssNumber (accepts decimals). A test counts 15 keys. Values are strings. A key the shell acts on needs a constant and a hook in `src-tauri/src/settings/mod.rs`: trait `SettingsEvents` 609-621 (theme_default_changed, ui_language_changed ...), called after a set and after a reset, implemented in `src-tauri/src/commands/settings.rs` 153. Changes reach every page through `src/api/settingsClient.ts`. LLM: settings.get / set / reset / schema need nothing more.

**Drawing it.**
- Drop-down: `src/slots/settings/general/GeneralTab.tsx`, language row: SettingsGroup > SettingsRow (name, one-line description, error) > SelectButton (`src/components/ui/Field.tsx`) that opens ContextMenu with `checked` items; sent through `useSettingSend` (`src/slots/settings/useSettingSend.ts`) to settingsClient.set.
- Number: no shell setting is drawn as a number. The one numeric field is the port, `PcConnectionTab.tsx` 785-803 (src/slots/settings/pcLink): SettingsField > SentField (`settingControls.tsx`) > TextField, inputMode="numeric", sent on Enter or blur; it is a daemon value, and SentField's no-answer texts are those of the PC page.
- The General tab holds one group with one row, Language.

**What shows for a moment now.** There is no general toast. `AgentList.tsx` 707: "there is no toast/StatusBar".
| Piece | Time | Could it carry the percentage |
|---|---|---|
| `src/components/launch/LaunchNoticePopup.tsx` in `BottomRightColumn` (`registerColumnItem`, mounted once per window in `App.tsx`, z 45, under dialogs) | 12 s; held on hover and focus; role="status" | Its column takes any item; place = bottom right, and an item takes the pointer |
| `src/components/slot/chat/CopyButton.tsx` RESULT_MS | 1500 ms, "An object per press, so that a second press shows its result for the whole time" | Not a layer; the same timer pattern as asked for |
| `src/components/preset/AddItemsPopover.tsx` RESULT_CLEAR_MS | 4 s | No, a line inside a popover |
| `src/components/layout/dock/DockOverlay.tsx` | 150 ms fade, off under prefers-reduced-motion, pointer-events none | No, but the pattern for a fade |
| `src/components/layout/NoticeOverlay.tsx` / NoticeBand | stays until closed | No, does not go by itself |
| PopupFrame, `src/components/ui/PopupSurface.tsx` (`.ui-popup-frame` in uiParts.css) | - | The shared frame (fill, border, radius, shadow) for "something FloatingLayer does not place" |
The page grows with the zoom, so what is drawn in it is drawn larger too (58% to 299%). The `--title-row-height` variable gives the height of the title row, 0 in full screen.

**Phone.** `src-tauri/src/mobile/invokes.rs` 147: zoom_window answers "the window cannot be zoomed on a phone"; `mobile/window.rs` apply_zoom does nothing; the frame's zoom is 1.0 (`mobile/answers.rs` 44); no bus verb gets there. The General tab is registered with no phone check (`general/register.ts`), while the PC page switches by `isPhone()` (`pcLink/register.ts` 14): a new row there would show on a phone unless it is held back.

**Rules that speak about it** (docs/conventions). None names zoom.
- ui-rules: R18 and `layers.ts` (what lies over what, no z-index by a caller), R19 (a popup goes with its tab; written for popups of a slot), R23 (how popups close), R26 and R30 (settings page and one shared look, no part drawn in a screen of its own), R32 (one short description line), R33 (applies at once), R45 (nothing drawn over a terminal takes the focus), R48 (Korean wording), R49 (title row sizes).
- ui-conventions: C20 (settings page), C30 (e-ink: no animation, no shadow, no see-through layer over text).
- settings-ui-conventions: 1 (instant), 3 (one shared send hook), 5 (refusal at its control), 8 (description always visible).
- llm-command-conventions 4: the reply holds the state after the change.
- Open test: `docs/unverified-tests.md` 22: real Ctrl+=, Ctrl+-, Ctrl+0 were never pressed on a real keyboard in the app.

## Unverified

- Chrome: the widget's general show / hide animation on Windows; the look of the percentage in languages other than English and Korean.
- Edge: its steps, its bubble, and what a changed default does to a zoomed site. Its help only.
- Firefox: that a running Windows build uses the first of the two step lists; the support.mozilla.org pages answered with a bot check and were not read.
- VS Code: the label as drawn in the Settings editor; what an auxiliary (torn-off) window does on a restart.
- Slack: the kind of control and its steps. Discord: everything (support.discord.com refused the connection).
- Nothing was run; all product behaviour is from source or help text.
