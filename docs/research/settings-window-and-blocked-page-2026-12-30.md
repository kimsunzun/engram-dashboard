# The settings window, and a settings page that is blocked (2026-12-30)

- **Status:** light survey, 1 research worker, no cross review. Proposals only; the user decides (tracking T-377 – T-381, T-370).
- **Date:** every linked source was opened 2026-12-30. Code was read, not run: neither Engram nor any other product was started, so what a screen looks like is inferred from source. Links go to the main branch; the commits read are listed at the end.
- **Confidence:** certain = source or first-party page read · likely = one step of inference from it · unverified = memory only, not used for a proposal.
- Line numbers of our app: commit `820767063`. Sizes are logical pixels (at 100 % page zoom) unless said.

## Answer

1. **Size:** open settings at **970 × 750** instead of 720 × 500. 970 is the width at which our settings page stops growing. JetBrains uses 900 × 700, Zed 900 × 750, OBS 981 × 730.
2. **Place:** in the middle of the window whose gear was pressed, then moved so that it is whole on that window's monitor, and made smaller if the monitor is smaller. Today it opens near the top left of the primary monitor, wherever main is.
3. **Main small, at an edge, on another monitor:** main's size never limits the settings window; only the monitor does. No product read shrinks a separate settings window to its main window.
4. **Gear pressed while settings are open:** it comes forward and stays where it is, as today. All five products read do this.
5. **Close and open again:** products split. Proposed for a main window that moves a lot: remember the size, not the place (qBittorrent).
6. **Page blocked as a whole:** one bar at the top of the page with the cause and the button that ends it, everything it blocks greyed below it, no reason repeated at the fields. PowerToys has exactly this case.

## A. The settings window

### A1. What products do

| Product | Default | Minimum | First place | Relation to main | Remembered | Left list when narrow |
|---|---|---|---|---|---|---|
| JetBrains IDEs, the non-modal settings window ([dialog](https://github.com/JetBrains/intellij-community/blob/master/platform/platform-impl/src/com/intellij/openapi/options/newEditor/SettingsNonModalDialog.kt), [window](https://github.com/JetBrains/intellij-community/blob/master/platform/platform-impl/src/com/intellij/openapi/ui/NonModalWindowWrapper.kt)) | 900 × 700, or the page's own initial size | 900 × 700, lowered to the screen if that is smaller | Centered on the IDE frame, fitted to the screen | Pin on (the default): owned by the IDE frame, always above it, no minimize. Pin off: a window of its own | Size and place, per monitor set and the monitor the IDE is on ([state service](https://github.com/JetBrains/intellij-community/blob/master/platform/platform-impl/src/com/intellij/openapi/util/WindowStateServiceImpl.java) `getAbsoluteKey`) | Splitter, stays |
| Zed ([settings_ui.rs](https://github.com/zed-industries/zed/blob/main/crates/settings_ui/src/settings_ui.rs) 893 – 940, [gpui](https://github.com/zed-industries/gpui/blob/ae352876787d0f3ec39592b7ba8fc6186eb4700e/crates/gpui/src/window.rs) 112, [platform.rs](https://github.com/zed-industries/gpui/blob/ae352876787d0f3ec39592b7ba8fc6186eb4700e/crates/gpui/src/platform.rs) 795) | 900 × 750, scaled with the UI font size | 626 × 240 (list 226 + content 400) | Centered on the active display, cut to its visible area | None; it closes itself when it is the last window left | Nothing | No collapse found; the minimum keeps room for it |
| PowerToys ([MainWindow.xaml](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/MainWindow.xaml), [.cs](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/MainWindow.xaml.cs), [WindowHelper](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/Helpers/WindowHelper.cs)) | The system's own (no size in the source) | 480 × 480 | The system's own | None (a process of its own) | Size, place and maximized, in a file, across restarts | Not a fixed list below 1007 ([ShellPage.xaml](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/Views/ShellPage.xaml) 132 – 134) |
| OBS Studio ([.ui](https://github.com/obsproject/obs-studio/blob/master/frontend/forms/OBSBasicSettings.ui) 5 – 24, [.cpp](https://github.com/obsproject/obs-studio/blob/master/frontend/settings/OBSBasicSettings.cpp) `showEvent`, [open](https://github.com/obsproject/obs-studio/blob/master/frontend/widgets/OBSBasic_MainControls.cpp) 218) | 981 × 730 | 700 × 512 | Qt: centered on main, kept on the screen | Modal (`exec`) | Nothing found | Stays |
| qBittorrent ([.ui](https://github.com/qbittorrent/qBittorrent/blob/master/src/gui/optionsdialog.ui) 5, [.cpp](https://github.com/qbittorrent/qBittorrent/blob/master/src/gui/optionsdialog.cpp) 176, 240 – 252, [open](https://github.com/qbittorrent/qBittorrent/blob/master/src/gui/mainwindow.cpp) 1605) | 779 × 591 | From the layout | Qt: centered on main, kept on the screen | Window-modal (`open()`) | **Size only**; the place is centered again each time | Splitter that cannot collapse |
| Notepad++ ([preferenceDlg.h](https://github.com/notepad-plus-plus/notepad-plus-plus/blob/master/PowerEditor/src/WinControls/Preference/preferenceDlg.h) 396, [StaticDialog.cpp](https://github.com/notepad-plus-plus/notepad-plus-plus/blob/master/PowerEditor/src/WinControls/StaticDialog/StaticDialog.cpp) 89, 121) | Fixed dialog | = default | Centered on main | Modeless, created with main as its parent | Place, only while the app runs (the dialog is hidden, not made again) | Fixed |
| VS Code, modal settings ([modalEditorPart.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/editor/modalEditorPart.ts) 51 – 61, 916 – 925) | 80 % of the window, at most 1400 × 900 | 400 × 300, + 160 with a side list | Centered inside the main window | Drawn inside main | Size and place in the editor part (whether across a restart: not traced) | List hidden below 700 ([settingsEditor2.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/preferences/browser/settingsEditor2.ts) 130 – 134, 669) |

VS Code's is the only one bounded by main, because it is drawn inside it.

Framework and guideline text:

- Microsoft, [window management](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt) (written for Windows 7): "Choose a default window size appropriate for its contents"; avoid sizes that are "maximized or near maximized"; an owned window is first "centered" on its owner with 45 % of the free height above it and 55 % below; "adjust the initial location so that the entire window is visible within the target monitor. If a resizable window is larger than the target monitor, reduce it to fit"; "set a minimum window size if there is a size below which the content is no longer usable"; a top-level utility is centered on the active monitor.
- Qt, [QDialog::adjustPosition](https://github.com/qt/qtbase/blob/dev/src/widgets/dialogs/qdialog.cpp) 875 – 959: center of the parent, then pushed back into the parent's screen.
- Java, [setLocationRelativeTo](https://docs.oracle.com/en/java/javase/21/docs/api/java.desktop/java/awt/Window.html): if the owner is not showing, the center of the target screen.
- Tauri, [WebviewWindowBuilder](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html): `center()` is the center of the *screen*, there is none for a parent; `prevent_overflow()` limits the size to the work area; `parent()` makes the window owned on Windows.
- Electron, [BrowserWindow](https://www.electronjs.org/docs/latest/api/browser-window): `center()` is the screen too; on Windows a child does not follow a moved parent.
- Windows, [NavigationView](https://learn.microsoft.com/en-us/windows/apps/design/controls/navigationview): list open from 1008, icons only 641 – 1007, a menu button up to 640. Chrome's settings page puts its list behind a menu button below 980 ([settings_ui.html.ts](https://github.com/chromium/chromium/blob/main/chrome/browser/resources/settings/settings_ui/settings_ui.html.ts) 21; a 2026 refresh in the source collapses it instead).
- Apple, [settings](https://developer.apple.com/design/human-interface-guidelines/settings): the window takes the size of the pane, minimize and maximize are dimmed, the last pane is restored.

### A2. What Engram does today

Two facts explain most of it. The place comes from the window's own number, not from main: x 140 + 72 × step, y 110 + 60 × step, 8 steps (`src-tauri/src/pc/windows/popout.rs:259-267`). And `open_settings` is not told which window asked (`src-tauri/src/layout/apply/settings_screen.rs:57-65`, `open(&label, 0)` at 230).

| Case | Products | Engram today | Proposed |
|---|---|---|---|
| 1. Main on another monitor, other DPI | JetBrains, Qt apps, Notepad++: on main's monitor. JetBrains also moves and scales a remembered place to the monitor the IDE is on now (`WindowStateServiceImpl` 205 – 215, 358 – 373). Zed: active display | **Bad.** The staircase counts from 0,0 of the desktop, so it opens on the primary monitor (likely: from code). The size is logical, so DPI itself is handled; position is set before size for that reason (`placement.rs:505-514`) | Main's monitor, its scale. Source: Microsoft, Qt |
| 2. Main smaller than settings | Nobody shrinks a separate window to main | Main's size has no effect; 720 × 500 always (`popout.rs:287`) | Keep 970 × 750, centered over main, sticking out on all sides. Source: Qt, JetBrains |
| 3. Main at an edge or partly outside | Qt and JetBrains push it back into the screen; Notepad++ sends `DM_REPOSITION`, which does the same | No link to main. At 150 % on 1920 × 1080 the work area is 672 high, so the staircase already runs off the bottom from its third step (230 + 500 = 730) | Center, then pull inside the work area of the monitor holding most of main |
| 4. Main maximized or full screen | Same rule: centered on it | Same staircase. Over full screen: not measured | Same rule, on the rectangle main has now |
| 5. Main minimized or hidden, opened from elsewhere | Java: center of the target screen. Notepad++ does not move the dialog when main is minimized (`StaticDialog.cpp` 100) | Only the bus `settings.open` can do it; the tray menu has no settings item. No UI built = refused (`settings_screen.rs:70`). UI hidden: a **new** window comes up alone (likely); a **reused** one brings **every** window back (`window_ctl.rs:201`, 345) | Center on main's last normal place, which the model keeps while main is minimized (`manager.rs:213-224`); if there is none or it is on no monitor, center of the primary work area. The all-windows difference is ADR-0302's; left as it is |
| 6. Monitor smaller than the default | OBS cuts the height, Zed both, JetBrains also lowers the minimum | Never reduced | Reduce to the work area, and the minimum with it |
| 7. Settings open, main moved, gear again | JetBrains (`show()` 657), Zed (879 – 888), PowerToys ([App.xaml.cs](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/App.xaml.cs) 130), qBittorrent, Notepad++: comes forward, **does not move**. Notepad++ alone pulls it in when it is outside every monitor (`display()` 121 – 148) | Same: un-minimized, raised, focused, not moved (`settings_screen.rs:85-88`, `window_ctl.rs:409-430`) | Keep. Add Notepad++'s rescue: if no part that can be grabbed is on a monitor, place it as if new |
| 8. Settings open, main moved / minimized / closed | **Split.** Owned (JetBrains pinned, Notepad++, whose dialog is created with main as parent): hidden with a minimized main (likely: Windows' rule, not seen), always above it ([Win32](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)). Independent (Zed, PowerToys, JetBrains unpinned): stays | Independent: no owner is set. Moved: stays. Minimized: stays. Main's ✕ hides every window, settings too (`run.rs:303-314`), and a show brings all back | Keep. Our settings are a tab that can be dragged into main, and Windows cannot give a window a new owner later |
| 9. Moved or resized, closed, opened; restarted | **Split.** All: PowerToys, JetBrains. Size only: qBittorrent. Nothing: Zed, OBS | Closed and opened: size and place are **lost**. Restarted while open: size, place, maximized and zoom come back (`placement.rs:418-456`). Bad: one pixel on a monitor counts as "on it", and the window is then not pulled in or reduced (`landing.rs:24-47`, 116) | Remember the size, center again on opening. Restore after a restart stays, but pulled in and reduced to the work area. Source: qBittorrent; Microsoft "Persistence" |
| 10. Settings made small | **Split.** Keep the list and set a minimum: JetBrains, OBS, Zed, qBittorrent. Collapse: VS Code < 700, Chrome < 980, PowerToys < 1007 | The list stays 180 wide always (`uiParts.css:602`). The minimum counts only the title row: 325 × 70 (`metrics.ts:44-56`), so the page can shrink to 145 wide and 30 high | Minimum **580 × 480** while the window's visible tab is only the settings slot; no collapse. 580 = our list 180 + Zed's content minimum 400; 480 = PowerToys. The page works at 460 already (`network-ui/narrow-460.png`) |

Page zoom (ADR-0578): a settings window opens at 100 % whatever main's zoom is (`settings_screen.rs:230`); its level is kept over a restart and lost on close. A higher level leaves less page in the same window: 970 at 120 % shows 808 page pixels. Zed scales the window with the font size instead. Not proposed: ADR-0578 decision 3 says a new window starts at 0.

Settings docked into a tab: the gear looks for the first settings slot, main first (`settings_screen.rs:113-129`), shows that tab and brings that window forward. No window opens and nothing moves. None of the size or place rules above apply, and the 580 minimum must not apply to main, so the page still has to work narrow.

### A3. The size

Source: `docs/process/S37-multi-daemon/network-ui/on-list.png` (1000 wide, 1665 high, title row of 40 included) and `src/components/ui/uiParts.css`.

- **Width 970** = list 180 (line 602) + page 790 (`max-width`, padding included, line 515). Wider only adds empty space; the picture has 30 px of it.
- At 900 the line under "Local network" wraps in Korean: it is 611 wide and 580 would be left (900 − 180 − page padding 48 − row padding 36 − gap 22 − switch 34). English was not measured.
- **Height:** the page cannot fit (1665), so the question is what shows without scrolling. Ends of the sections in the picture:

| Height | A PC is asking (picture) | No PC asking (126 less) |
|---|---|---|
| 500 (today) | switch, asking, half of This PC (less at today's width, which wraps more) | switch, This PC |
| 700 | + This PC (ends 520), one of Other PCs whole | + Other PCs with three rows (ends 654) |
| **750** | + two of three Other PCs | same, and most of PCs nearby (ends 779) |
| 780 | + Other PCs whole (ends 780) | + PCs nearby whole |

- 750 is within the 700 – 750 of JetBrains, OBS and Zed, and leaves main's default 1280 × 800 visible around it (155 at each side).
- It fits a work area of 1536 × 816 (1920 × 1080 at 125 %). At 150 % (1280 × 672) and on 1366 × 768 (720) it is reduced in height by rule 6.
- General has one row (about 150 high) and Agents two groups (about 310, both counted from the CSS), so both fit whole.

### A4. Placement rule, for the TRD

1. Reference = the window the request came from; from the bus, main. If it is minimized or hidden: main's saved normal place. If there is none: the primary work area.
2. Monitor = the one that holds most of the reference. Size = remembered or 970 × 750, times that monitor's scale, cut to its work area.
3. x = middle. y = reference top + 45 % of (reference height − settings height); 50 % is what every product read here does, 45 % is Microsoft's text.
4. Pull inside the work area (the visible frame, not the invisible 8 px border: `landing.rs:115`).

`WindowHost::open_at` already takes a physical place and a logical size, so the shell has the way in; what is missing is the asking window and the work area.

Open for the user: the size with a mock; and case 9, size only or size and place. The user's words name main ("center"); "the window whose gear was pressed" is a widening, the same thing when that is main. Whether other pop-outs change: not asked, not proposed.

## B. A page blocked as a whole

| Product | Where | Button | Controls below | Reason repeated? |
|---|---|---|---|---|
| **PowerToys, Power Display after a crash** ([PowerDisplayPage.xaml](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/Views/PowerDisplayPage.xaml) 44 – 61) | A bar above everything, outside the locked part "so the Ignore button stays clickable when the rest of the page is locked"; cannot be closed | In the bar | The whole page `IsEnabled = false`: grey, shown, values readable | No |
| PowerToys, managed settings ([GPOInfoControl](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/Controls/GPOInfoControl.xaml), [Mouse Without Borders](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/Views/MouseWithoutBordersPage.xaml) 269) | One setting: a bar under that card. Several: one bar at the group's top, "Some settings are managed by your organization." | None | Off | Only for a single setting |
| GNOME ([banners](https://developer.gnome.org/hig/patterns/feedback/banners.html)) | A strip along the top of the view, for lasting states; title only, one optional button. Its example: **"Unlock to change settings"** | In the strip | Not said | Not said |
| Windows ([InfoBar](https://learn.microsoft.com/en-us/windows/apps/design/controls/infobar)) | In the page, pushes content down; for "a changed application state", stays until it is resolved | Right after the message, or right-aligned | Not said | Not said |
| GitLab ([alert](https://design.gitlab.com/components/alert)) | Page level: near the top, above the header; may stay in view while scrolling; "Keep the alert in place until the condition is resolved" | In the alert, two at most | Not said | Not said |
| Chrome, managed browser | A line on the page ([managed_footnote](https://github.com/chromium/chromium/blob/main/ui/webui/resources/cr_components/managed_footnote/managed_footnote.ts)) and an icon with a tooltip at each managed setting ([cr_policy_indicator](https://github.com/chromium/chromium/blob/main/ui/webui/resources/cr_elements/policy/cr_policy_indicator.ts)) | None | Not traced | Yes, as an icon |

**Rule:** a cause for the whole page is said once at the top; a cause for one setting is said at that setting. Wording = what happened, then what to do (Microsoft, [error messages](https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error): problem, cause, solution). PowerToys' strings ([Resources.resw](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/Strings/en-us/Resources.resw) 6412 – 6417): title "PowerDisplay was automatically disabled", then cause and way out.

**Proposed for T-381.** The look is C15. It is not closable, and it goes away by itself when the state is Ready.

> **PC connection settings can't be changed now** — The trusted PC list was changed outside Engram. Check the list and accept it to go on. [Review the list…]
>
> **지금은 PC 연결 설정을 바꿀 수 없습니다** — 신뢰 PC 목록이 Engram 밖에서 바뀌었습니다. 목록을 확인하고 받아들이면 다시 바꿀 수 있습니다. [목록 확인…]

Below it, what the daemon refuses is greyed with its values readable, without a red frame. What still works stays on (ID, [Copy], [Make]). Today the state sentence stands in the This PC card, not at the top (`PcConnectionTab.tsx:449`).

The daemon refuses changes, removing a PC included, in **every** state but Ready (`store.rs:910`; without an ID yet it makes one first), so the bar serves the others too, with a button only where there is something to do:

| State (words: `src/i18n/en.ts:812-821`) | Button |
|---|---|
| list changed outside, list damaged | the acceptance question |
| identity found under another machine | the adopt question |
| ID key unreadable | Make a new key |
| key unreadable for now, identity in use, list could not be loaded, unavailable | none; says that Engram keeps trying, or to close the other Engram |

Not checked: which of these refuse for a moment while the app starts. Microsoft warns against a bar that appears and disappears quickly.

## C. A feature that is switched off: what C60 lacks

- **Where the reason stands: split.** PowerToys greys every group and gives no words, because the switch stands right above (`MouseWithoutBordersPage.xaml` 26 – 47, 136, 268). Microsoft's app settings text puts it on each disabled card: "Use the Description property of SettingsCard to explain why the setting is unavailable" ([guidelines](https://learn.microsoft.com/en-us/windows/apps/design/app-settings/guidelines-for-app-settings)). GNOME says it once for the page, with what turning on gives: "Turn on to connect devices and receive file transfers" ([Bluetooth](https://gitlab.gnome.org/GNOME/gnome-control-center/-/blob/main/panels/bluetooth/cc-bluetooth-panel.blp)). None puts it in a group's title row.
  Proposed: one line per greyed group, in the line under the group where Other PCs says it today (`otherPcs.tsx:49`), not per row. "Per group" is ours: the methods stand about 780 px below the switch (`network-ui/link-off.png`), so a single line would be out of sight.
- **Typed values stay visible.** PowerToys and Syncthing disable the same field, so the value stays in it ([settings](https://github.com/syncthing/syncthing/blob/main/gui/default/syncthing/settings/settingsModalView.html) 268, global discovery servers). GNOME hides the list.
- **Editing or removing while off: split.** PowerToys turns the whole device group off. Syncthing keeps [Edit], with Remove in its dialog, on a paused device ([index.html](https://github.com/syncthing/syncthing/blob/main/gui/default/index.html) 983 – 991). That is a switch per device, not for the feature, so it is only supporting evidence for T-377 (3), keeping Remove. It is no longer without any basis.
- While the page is blocked (B) Remove is refused by the daemon too, so there it is greyed.

## D. The copy button

| Product | "Copied" stays | Second press | Failure |
|---|---|---|---|
| GitLab ([copy_to_clipboard.js](https://github.com/gitlabhq/gitlabhq/blob/master/app/assets/javascripts/behaviors/copy_to_clipboard.js) 25, 47) | 1.0 s | A second timer; the first still ends it | Tooltip "Copy failed. Please manually copy the value.", the same 1.0 s |
| Docusaurus ([CopyButton](https://github.com/facebook/docusaurus/blob/main/packages/docusaurus-theme-classic/src/theme/CodeBlock/Buttons/CopyButton/index.tsx)) | 1.0 s | Not restarted: the first timer still ends it | Nothing on screen |
| VS Code ([copyFeedback.ts](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/button/copyFeedback.ts)) | 1.2 s | Restarts | Feedback only after a success |
| GitHub, Primer ([clipboard_copy.ts](https://github.com/primer/view_components/blob/main/app/components/primer/beta/clipboard_copy.ts) 3, 43) | 2.0 s | Restarts | Nothing |
| shadcn/ui ([copy-button.tsx](https://github.com/shadcn-ui/ui/blob/main/apps/v4/components/copy-button.tsx) 83) | 2.0 s | Not restarted | Nothing |
| Engram's chat (`src/components/slot/chat/CopyButton.tsx:11`) | 1.5 s | Restarts | Label "Could not copy", the same 1.5 s |

**Proposed for T-379:** 1.5 s and restart at a second press, shared with the chat's button. The failure goes after the same time (GitLab, our chat). Weak point: only one outside product shows a failure at all.

## E. A refused value under a field

- Microsoft, [text boxes](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-text-boxes): say it when the field loses the focus; "Don't clear invalid input data". [Error messages](https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error): give the solution, do not blame, explain it from the user's side and not the code's.
- Material (Google), [text field](https://github.com/material-components/material-web/blob/main/docs/components/text-field.md): the error text **replaces** the help line; examples "Username not available", "Please fill out this field". The guideline page itself needs JavaScript and was not read.
- Apple, [entering data](https://developer.apple.com/design/human-interface-guidelines/entering-data) and [text fields](https://developer.apple.com/design/human-interface-guidelines/text-fields): check at once, or when the person goes to the next field. No wording pattern found.

| Real string | From |
|---|---|
| "Enter a non-privileged port number (1024 - 65535)." | Syncthing, GUI listen address (`settingsModalView.html` 124) |
| "The device ID cannot be blank." · "The folder ID must be unique." · "The rate limit must be a non-negative number (0: no limit)" | Syncthing ([lang-en.json](https://github.com/syncthing/syncthing/blob/main/gui/default/assets/lang/lang-en.json)) |
| "Invalid resolution value. Must be [width]x[height] (i.e. 1920x1080)" | OBS ([en-US.ini](https://github.com/obsproject/obs-studio/blob/master/frontend/data/locale/en-US.ini) 1247) |
| "The WebUI username must be at least 3 characters long." | qBittorrent (`optionsdialog.cpp` 2234) |

**Pattern:** one sentence that says what is accepted, with the range or an example. Two forms: "Enter a …" and "The … must / cannot …". Proposed for T-370, in place of the help line, with the typed text kept:

| Field | English | Korean |
|---|---|---|
| Server | Enter an address that starts with http:// or https://, for example https://relay.example.com. | http:// 또는 https://로 시작하는 주소를 입력하세요. 예: https://relay.example.com |
| Port | Enter a port number from 1 to 65535. | 1에서 65535 사이의 포트 번호를 입력하세요. |
| PC name | already done: `pcName.ts` checks it before sending, with lines of our own ("That name is too long. Use a shorter name."); an empty name is allowed and has a meaning | - |

The daemon's rules behind them: `crates/engram-dashboard-daemon/src/link/peer/trusted.rs` 245 (port not 0) and 565 (`default`, or an http or https address).

## Not verified

- Nothing was run. In our app: the monitor the staircase lands on, settings over a full-screen main, and a new settings window coming up alone while the UI is hidden are read from code.
- Default size of PowerToys' settings window (no number in its source); whether it has icons or only a menu button below 1007 on screen.
- Visual Studio Options: the page opened describes the layout only, no size or place. Windows Terminal: no size or breakpoint found in the one file read.
- Not opened, nothing claimed: Telegram Desktop, Discord, Docker Desktop, Syncthing Tray, Ghostty, WezTerm, Obsidian, Chrome's app windows, GitHub's own settings pages, Windows Settings. GNOME's dialog page gives no size or place rule except that a dialog has a parent.
- What Windows does with an open settings window when its monitor is unplugged.

## Commits read

`JetBrains/intellij-community` 358a0126be · `zed-industries/zed` a83ce67129 · `microsoft/PowerToys` 2497df1279 · `obsproject/obs-studio` 1aa92f2402 · `qbittorrent/qBittorrent` 5bb766141b · `notepad-plus-plus/notepad-plus-plus` 89d99ca709 · `microsoft/vscode` ad79150669 · `chromium/chromium` f02edde9cb · `qt/qtbase` 857af1d9be · `syncthing/syncthing` 522e017118 · `GNOME/gnome-control-center` bcc5af7be3 · `facebook/docusaurus` 880c98d240 · `primer/view_components` 92045c5e46 · `shadcn-ui/ui` 00d00f6a6c · `gitlabhq/gitlabhq` d7b9a6176a · `material-components/material-web` 86a9ab8b34 · gpui `ae352876787` (the revision Zed's Cargo.toml pins). These are the heads at the end of the reading; a file may have been read a few minutes earlier.
