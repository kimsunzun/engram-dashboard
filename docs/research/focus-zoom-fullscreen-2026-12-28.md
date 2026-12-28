# Keyboard focus, zoom and full screen in known products (researched 2026-12-28)

"Earlier report" / "previous research" below = [shortcut-precedents-2026-12-28.md](shortcut-precedents-2026-12-28.md).

**Conclusion**
- agreed: on tab switch, focus goes to "the place last used in that tab"; Ctrl+Plus/Minus zoom; F11 full screen.
- split: the target after closing a pane/tab, F6 scope and order, the unit zoom is stored per, the Ctrl+wheel default, key repeat, Esc and top-edge hover in full screen.
- Items with no precedent or that could not be confirmed are at the very end.

Notation: "code" means source read, not run. "inferred" and "unverified" are marked separately. Only files and pages opened in this run are quoted.

## Source tags
| Tag | URL |
|---|---|
| WT:x | https://raw.githubusercontent.com/microsoft/terminal/main/src/cascadia/x |
| VSC:x | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/x |
| CR:x | https://raw.githubusercontent.com/chromium/chromium/main/x |
| ZED:x | https://raw.githubusercontent.com/zed-industries/zed/main/x |
| CHR | https://support.google.com/chrome/answer/157179?hl=en&co=GENIE.Platform%3DDesktop |
| CHRZ | https://support.google.com/chrome/answer/96810?hl=en&co=GENIE.Platform%3DDesktop |
| EDGE | https://support.microsoft.com/en-us/edge/keyboard-shortcuts-in-microsoft-edge |
| EDGEA | https://support.microsoft.com/en-us/microsoft-edge/accessibility-features-in-microsoft-edge-4c696192-338e-9465-b2cd-bd9b698ad19a |
| KA | https://learn.microsoft.com/en-us/windows/apps/design/accessibility/keyboard-accessibility |
| SL | https://slack.com/help/articles/201374536-Slack-keyboard-shortcuts |
| VSDOC | https://code.visualstudio.com/docs/configure/accessibility/accessibility |

## A. Keyboard focus after a change

### A1. Tab switch (key · click)
Answer: the pane/element last focused in that tab.
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | Last terminal | WT:TerminalApp/Tab.cpp | "transfer focus to the last focused terminal control in our tree of controls" |
| VS Code | Focuses the active editor (terminal editors included) | VSC:workbench/browser/parts/editor/editorGroupView.ts | "// Pass focus to editor panes" / "this.activeEditorPane.focus();" |
| Zed | Last focus handle per item | ZED:crates/workspace/src/pane.rs | "self.last_focus_handle_by_item.get(&active_item.item_id())" |
| Chrome | Stores and restores per tab | CR:chrome/browser/ui/views/frame/browser_view.cc | "old_contents->StoreFocus();" / "new_contents->RestoreFocus();" |

Verdict: **agreed**. That click and key take the same path is inferred from the code for Windows Terminal and Chrome. In VS Code a mouse click is `preserveFocus: false` and a touch tap is `true` (multiEditorTabsControl.ts).

### A2. After closing a pane
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | The sibling in the split tree (the first leaf if the sibling is itself split). Not MRU | WT:TerminalApp/Pane.cpp | "If our child had focus and closed, just transfer to the first remaining child" |
| VS Code terminal group | Same index (next neighbor), otherwise the last | VSC:workbench/contrib/terminal/browser/terminalGroup.ts | "const newIndex = index < this._terminalInstances.length ? index : this._terminalInstances.length - 1;" |
| VS Code editor group (removed because empty) | The most recently used group | VSC:workbench/browser/parts/editor/editorPart.ts | "const nextActiveGroup = mostRecentlyActiveGroups[1];" |
| Zed | With no designated target, the last in the pane list | ZED:crates/workspace/src/workspace.rs | "let fallback_pane = self.panes.last().unwrap().clone();" |

Verdict: **split** (neighbor / most recent / last in the list). What closing one side of a Chrome split view does is unverified.

### A3. After closing a tab
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | Most recently used (MRU) tab | WT:TerminalApp/TabManagement.cpp | "const auto newSelectedTab = _mruTabs.GetAt(0);" |
| VS Code | MRU by default (setting) | VSC:workbench/browser/workbench.contribution.ts | "Controls whether editors are closed in most recently used order or from left to right." (default true) |
| Zed | history by default | ZED:assets/settings/default.json | "\"activate_on_close\": \"history\"," |
| Chrome | Checks the opener relation first, otherwise a nearby tab (direction unverified) | CR:chrome/browser/ui/tabs/tab_strip_model.cc | "// First preference is a tab the block opened." |

Focus: goes to the content of the newly selected tab (same path as A1). Verdict: focus is **agreed**; which tab gets selected is **split** (MRU 3; Chrome uses the opener).

### A4. New tab
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | Selects the new tab and focuses its control | WT:TerminalApp/TabManagement.cpp | "This kicks off TabView::SelectionChanged, in response to which we'll attach the terminal's Xaml control to the Xaml root." |
| Windows Terminal (startup · command line) | Focuses the active content | WT:TerminalApp/TerminalPage.cpp | "focus the active control. This will work as expected for both commandline invocations and for `wt` action invocations." |
| Chrome | Jumps to the new tab | CHR | "Open a new tab, and jump to it" |

Verdict: the new tab receiving focus is **agreed**. Chrome focusing the omnibox on the New Tab Page, and new-terminal focus in VS Code and Zed, are unverified.

### A5. Window reactivation
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Chrome | If the tab changed while inactive, restores on activation | CR: browser_view.cc | "When the window is inactive during tab switch, restore focus for the active web content on activation." |
| Windows Terminal | Forwards WM_SETFOCUS to the XAML island | WT:WindowsTerminal/IslandWindow.cpp | "// send focus to the child window" |
| Zed | The activation handler does not move focus (code) | ZED: workspace.rs on_window_activation_changed | The active branch only updates a DB timestamp |
| VS Code | No dedicated code found | - | That Chromium keeps DOM focus is inferred |

Verdict: **agreed** on keeping focus where it was (partly inferred).

### A6. When an API · script changes the tab in the background
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | The caller chooses | https://raw.githubusercontent.com/microsoft/vscode/main/src/vscode-dts/vscode.d.ts | "show(preserveFocus?: boolean): void;" |
| Zed | The caller chooses | ZED: pane.rs activate_item | "activate_pane: bool," / "focus_item: bool," |
| Chrome | If the window is active the new tab content takes focus; if inactive, deferred until activation | CR: browser_view.cc | "will_restore_focus &= GetWidget()->IsActive();" |
| Windows Terminal | Selecting a tab always focuses (no preserve option found) | WT: TabManagement.cpp | "tab.Focus(FocusState::Programmatic);" |

Verdict: **split**.

## B. F6 / Shift+F6

### B1. Scope · order · wrap
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | Fixed order editor → panel → auxiliary bar → status bar → activity bar → side bar → chat → editor. Hidden parts are skipped. wrap. No title bar or tab strip | VSC:workbench/browser/actions/navigationActions.ts | "neighbour = next ? Parts.PANEL_PART : Parts.CHAT_PART;" |
| Zed | title bar → left dock → center → right dock → bottom dock → status bar. wrap | ZED: workspace.rs | "Some(index) if forward => (index + 1) % parts.len()," |
| Chrome | toolbar → tab strip → bookmarks → infobar → side panel → content pane(s). wrap | CR: browser_view.cc | "This should be in the order of pane traversal of the panes using F6" |
| Edge | address bar, favorites bar, content, tab strip, etc. | KA | "F6 in Microsoft Edge cycles between the address bar, bookmark bar, tab strip, and content." |
| Windows guideline | Major regions | KA | "F6 is commonly used to move focus between these panes" / "Shift+F6 should traverse the same cycle in reverse order." |
| Slack | Next/previous section | SL | "Move focus to the next section F6" |

Verdict: wrap and a fixed (screen layout) order are **agreed** (most-recently-used order has no precedent). Including the side bar has precedent in VS Code · Zed · Chrome. The tab strip is included only by Chrome · Edge and the title bar only by Zed, so that is **split**.

### B2. On arrival
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | editor goes to the active editor, side bar to the last view | VSC: layout.ts, parts/views/viewPaneContainer.ts | "activeGroup.focus();" / "paneToFocus = this.lastFocusedPane;" |
| Zed | center goes to the last active pane, toolbar to the first control | ZED: workspace.rs | "The ARIA toolbar pattern requires focus to rest on the first control, not the container." |
| Chrome (toolbar-type) | Default child, otherwise the first focusable (not the last element) | CR:ui/views/accessible_pane_view.cc | "Use the provided initial focus if it's visible and enabled, otherwise use the first focusable child." |

Verdict: **split by region**: the work area goes to the last position, a toolbar to the first control. Putting focus on the root exists only in Zed with a screen reader on.

### B3. While typing in an input box
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | The keybinding has no when condition | VSC: navigationActions.ts | "primary: KeyCode.F6," |
| Chrome | F6 cycles from the address bar too | CHR | "To move to tab selection, press F6 until your tabs are in focus." |
| Slack | F6 is used on the screen with the message field | SL | "†Use F6 to move focus to this section first." |

Verdict: **agreed** (behavior while typing is inferred from code · docs; not confirmed by running). Visual Studio is unverified, as its docs state no condition about typing.

### B4. Moving between splits within one tab
| Product | Key | Source | Quote |
|---|---|---|---|
| Windows Terminal | Alt+arrows | https://learn.microsoft.com/en-us/windows/terminal/panes | "If you hold the Alt key, you can use your arrow keys to move your focus between panes." |
| VS Code terminal | Alt+Left/Right | https://code.visualstudio.com/docs/terminal/basics | "focusing the previous pane ... Alt+Left ) , or the next pane ... Alt+Right" |
| Zed | Ctrl+K Ctrl+arrows | ZED:assets/keymaps/default-windows.json | "\"ctrl-k ctrl-left\": \"workspace::ActivatePaneLeft\"," |
| Konsole | Ctrl+Shift+arrows, Ctrl+F11 | https://raw.githubusercontent.com/KDE/konsole/master/src/ViewManager.cpp | "Qt::CTRL \| Qt::SHIFT \| Qt::Key_Left" |
| iTerm2 | Cmd+Option+arrows | https://iterm2.com/documentation-general-usage.html | "Cmd+Option+Arrow keys navigate among split panes." |
| Chrome split view | F6 cycle includes content panes | CR: browser_view.cc | "for (views::View* pane : multi_contents_view_->GetAccessiblePanes())" |
| Visual Studio | F6 | Earlier research (VS) | "Next split pane: F6" |

Verdict: moving with arrow keys is the majority. Besides Visual Studio, **Chrome split view** (code) also uses F6 for splits.

## C. Zoom

### C1. Scope and storage
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | Per window by default. Saved in and restored from window state | VSC:workbench/electron-browser/desktop.contribution.ts, platform/windows/electron-main/windowImpl.ts | "'window.zoomPerWindow': { 'type': 'boolean', 'default': true," / "state.zoomLevel = this.customZoomLevel;" |
| Chrome | Per site | CHRZ | "Set default Page Zoom for a specific site" |
| Edge | Global default + per site | EDGEA | "Easily manage zoom levels for specific sites by selecting Zoom levels ." |
| Zed | Key zoom is not saved | ZED keymap | "[\"zed::IncreaseUiFontSize\", { \"persist\": false }]" |

Verdict: **split**. VSDOC still says it is stored in `window.zoomLevel`, which differs from the per-window default in the code.

### C2. Steps and limits
| Product | Value | Source | Quote |
|---|---|---|---|
| VS Code | 20% steps, level -8 ~ 8 | VSDOC, VSC:platform/window/electron-browser/window.ts | "// cap zoom levels between -8 and 8" |
| Edge | 25% steps | EDGEA | "Zoom in by 25%" |
| Chrome | Fixed steps 25–500% | Earlier research (page_zoom.cc) | See the earlier document |

Verdict: **split**.

### C3. Indicator
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Chrome | bubble, closes after 1.5 s. 5 s if a button is pressed | CR:chrome/browser/ui/views/location_bar/zoom_bubble_view.cc | "kBubbleCloseDelayDefault = base::Milliseconds(1500);" / "kBubbleCloseDelayLong = base::Milliseconds(5000);" |
| VS Code | Stays in the status bar while differing from the setting value (-, +, Reset) | VSC:workbench/electron-browser/window.ts | "text = '$(zoom-in)';" |

Verdict: **split** (transient / persistent). Edge is unverified.

### C4. custom title bar
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | Zooms along, but fixed when zoom<1 or there are no custom items | VSC:workbench/browser/parts/titlebar/titlebarPart.ts | "1. Shrinking below the window control size (zoom < 1)" |
| VS Code native buttons | Multiplies the title bar height by the zoom factor and passes it to the overlay | VSC:workbench/electron-browser/parts/titlebar/titlebarPart.ts, windowImpl.ts | "const newHeight = Math.round(height * getZoomFactor(getWindow(this.element)));" / "height: options.height ? options.height - 1 : undefined // account for window border" |
| Chrome · Edge | Zooms only the web page, not the tab strip (inferred from how the docs word the scope) | CHRZ | "make everything on a web page larger or smaller" |
| Windows Terminal | Zooms the font only | Earlier research | adjustFontSize |

Verdict: **split**. The precedent for zooming the whole app is VS Code, which does not zoom the title bar below 100%.

### C5. Ctrl+wheel default
| Product | Default | Source | Quote |
|---|---|---|---|
| Chrome | on | CHR | "Ctrl + Scroll your mousewheel up" |
| Edge | on | EDGEA | "Ctrl + Scroll wheel up Zoom in" |
| Windows Terminal | on | WT:TerminalSettingsModel/MTSMSettings.h | "X(bool, ScrollToZoom, \"experimental.scrollToZoom\", true)" |
| VS Code editor | off | VSC:editor/common/config/editorOptions.ts | "EditorOption.mouseWheelZoom, 'mouseWheelZoom', false," |
| VS Code terminal | off | VSC:workbench/contrib/terminalContrib/zoom/common/terminal.zoom.ts | "default: false" |
| Zed | off | ZED default.json | "\"mouse_wheel_zoom\": false," |
| VS Code window | No setting found | gh code search "window.mouseWheelZoom" returned nothing | - |

Verdict: **split** (browsers · WT on, editor-type products off).

### C6. Physical keys
| Product | Zoom in / zoom out / reset | Source | Quote |
|---|---|---|---|
| Chrome | = (with or without Shift), numpad + / - (with or without Shift), numpad - / 0, numpad 0 | CR:chrome/browser/ui/accelerator_table.cc | "{ui::VKEY_ADD, ui::EF_PLATFORM_ACCELERATOR, IDC_ZOOM_PLUS}," / "{ui::VKEY_OEM_PLUS, ui::EF_SHIFT_DOWN \| ui::EF_CONTROL_DOWN, IDC_ZOOM_PLUS}," |
| VS Code | Ctrl+=, Ctrl+Shift+=, numpad+ / Ctrl+-, Ctrl+Shift+-, numpad- / Ctrl+Numpad0 only | VSC:workbench/electron-browser/actions/windowActions.ts | "secondary: [KeyMod.CtrlCmd \| KeyMod.Shift \| KeyCode.Equal, KeyMod.CtrlCmd \| KeyCode.NumpadAdd]" |
| Windows Terminal | ctrl+plus, numpad / ctrl+minus, numpad / ctrl+0, numpad 0 | WT:TerminalSettingsModel/defaults.json | "\"keys\": \"ctrl+numpad_0\"" |
| Zed | ctrl-=, ctrl-+ / ctrl-0 | ZED keymap | "\"ctrl-+\": [\"zed::IncreaseUiFontSize\"" |

Verdict: accepting all of =, Shift+= and numpad +/- is **agreed**. Accepting both Ctrl+0 and Ctrl+Numpad0 for reset has precedent in Chrome · WT.

## D. Full screen

### D1. Restore after restart
| Product | Behavior | Source | Quote |
|---|---|---|---|
| VS Code | Setting, off by default | VSC: desktop.contribution.ts | "'window.restoreFullscreen': { 'type': 'boolean', 'default': false," |
| Windows Terminal | Included in the saved layout (when layout restore is used) | WT: TerminalPage.cpp | "WI_SetFlagIf(mode, LaunchMode::FullscreenMode, _isFullscreen);" |
| Chrome | Saved in session data | CR:components/sessions/core/session_service_commands.cc | "return PERSISTED_SHOW_STATE_FULLSCREEN;" |
| Zed | Serialized in window bounds (that it is applied is inferred) | ZED:crates/workspace/src/persistence.rs | "WindowBounds::Fullscreen(bounds)" |

Verdict: **split** (off by default in VS Code; session-restoring products restore it).

### D2. Exiting and the notice
| Product | Key | Source | Quote |
|---|---|---|---|
| Chrome | F11 or long-press Esc | CHR | "F11 or press and hold Esc" |
| Edge | F11, Esc | EDGE | "ESC (in full-screen mode) Exit full-screen mode" |
| VS Code | F11 (no Esc binding) | VSC:workbench/browser/actions/windowActions.ts | "primary: KeyCode.F11," |
| Windows Terminal | F11, Alt+Enter | WT: defaults.json | "\"keys\": \"alt+enter\"" |

Notice: Chrome shows a bubble and hides it after 3.8 s. CR:chrome/browser/ui/exclusive_access/exclusive_access_bubble.h "kShowTime = base::Milliseconds(3800);", CR:components/fullscreen_control_strings.grdp "To exit full screen, press |<ph name=\"ACCELERATOR\">". A notice in VS Code · WT · Edge was not found or is unverified.
Verdict: F11 is **agreed**; Esc and the notice are **split** (browsers only).

### D3. Title bar · tabs, top-edge hover
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | Hides the tab row by default, a setting keeps it. No return on hover found | https://learn.microsoft.com/en-us/windows/terminal/customize-settings/appearance | "When it's set to false , tabs will be hidden when entering fullscreen mode." |
| VS Code | Keeps the title bar if it has content (hidden with the windowed setting) | Earlier research, desktop.contribution.ts | "Hide custom titlebar in full screen." (windowed) |
| Chrome | When the mouse is within the top 3px an **exit button** appears, not the tabs (except Mac) | CR:chrome/browser/ui/views/fullscreen_control/fullscreen_control_host.cc | "kShowFullscreenExitControlHeight = 3.f;" |

Verdict: **split**. No precedent was confirmed for tabs/title bar reappearing on top-edge hover.

### D4. Menu · button
| Product | Location | Source | Quote |
|---|---|---|---|
| Chrome | The Zoom row of the More menu | CHRZ | "Use full-screen mode: Click Full screen ." |
| Edge | The zoom area of Settings and more | EDGEA | "or Full screen" |
| VS Code | View > Appearance > Full Screen, Customize Layout | VSC: windowActions.ts, layoutActions.ts | "id: MenuId.MenubarAppearanceMenu," |
| Visual Studio | View.FullScreen(Shift+Alt+Enter) | https://learn.microsoft.com/en-us/visualstudio/ide/default-keyboard-shortcuts-in-visual-studio | "Full screen Shift+Alt+Enter View.FullScreen" |

Verdict: having a menu item is **agreed**. A menu button in Windows Terminal was not found.

## E. Key repeat (holding Ctrl+W / Ctrl+T)
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Chrome | **Only once**. Repeat only for listed commands such as pane · tab movement and find | CR: browser_view.cc, accelerator_table.cc | "if (accelerator.IsRepeat() && !IsCommandRepeatable(*command_id)) {" / "const int kRepeatableCommandIds[]" (no IDC_CLOSE_TAB or IDC_NEW_TAB) |
| VS Code | No repeat check, so it runs repeatedly (inferred) | VSC:workbench/services/keybinding/browser/keybindingService.ts | "const shouldPreventDefault = this._dispatch(keyEvent, keyEvent.target, !e.defaultPrevented && ...)" (no `e.repeat` check. `IKeybindingRule.repeat` is a chord feature, a separate thing) |
| Windows Terminal | No repeat check, so it runs repeatedly (inferred) | WT: TerminalPage.cpp, TerminalControl/TermControl.cpp | no search results for `WasKeyDown` · `RepeatCount` |

Verdict: **split**. The precedent for "only once" is Chrome.

## F. Paste

### Multiple lines (no bracketed paste)
| Item | Windows Terminal | VS Code |
|---|---|---|
| Title/message | "Warning" + "You are about to paste text that contains multiple lines. If you paste this text into your shell, it may result in the unexpected execution of commands. Do you wish to continue?" | "Are you sure you want to paste {0} lines of text into the terminal?" |
| Preview | "Clipboard contents (preview):" (only about 512 characters when over 1024) | "Preview:" + first 3 lines, 30 characters per line |
| Buttons | "Paste anyway" (default), "Cancel" | "Paste" (`&&Paste`), "Paste as one line" (`Paste as &&one line`), Cancel (`cancelButton: true`, default label) |
| Do not ask again | Not in the dialog (setting `warning.multiLinePaste`) | checkbox "Do not ask me again" → setting `never` |
| Multi-line criterion | Contains `\r` or `\n`. `trimPaste` (on by default) first strips trailing spaces · newlines from a single line | 2 or more after splitting on `/\r?\n/`. In `auto`, if only one empty line follows, it is removed with no warning |

Source: WT:TerminalApp/Resources/en-US/Resources.resw, TerminalPage.xaml(`DefaultButton="Primary"`), TerminalPage.cpp("view.find_first_of(L\"\\r\\n\")"), https://raw.githubusercontent.com/microsoft/terminal/main/src/types/utils.cpp, VSC:workbench/contrib/terminalContrib/clipboard/browser/terminalClipboard.ts("if (textForLines.length === 1) {").
Verdict: the warning itself is **agreed**; the buttons · checkbox are **split**. For reference, Windows Terminal also warns separately above 5 KiB.

### Ctrl+V when there is only an image
| Product | Behavior | Source | Quote |
|---|---|---|---|
| Windows Terminal | Reads only text (CF_UNICODETEXT) and files (CF_HDROP). For an image the string is empty; if bracketed paste is on it sends an empty paste, otherwise does nothing | WT: TerminalPage.cpp | "LOAD BEARING: Send an empty bracketed paste even if the clipboard was empty." |
| VS Code | With no text it tries a file resource path, and failing that pastes an empty string. If bracketed, sends empty paste markers (inferred) | VSC: terminal.clipboard.contribution.ts, https://raw.githubusercontent.com/xtermjs/xterm.js/master/src/browser/Clipboard.ts | "if (resource?.scheme === Schemas.file) {" / "if (!bracketedPasteMode) {" |

Verdict: **agreed** (no warning or notice; image data is not sent).

## Items with no precedent or not confirmed
- Ordering F6 by most recent use: no precedent.
- Tabs/title bar reappearing on top-edge hover in full screen: no precedent confirmed (Chrome shows only an exit button). Edge unverified.
- Windows Terminal full screen menu button · notice, VS Code notice, Edge notice and zoom indicator: not found or unverified.
- A VS Code setting for window Ctrl+wheel zoom: not found.
- Focus after closing a pane in Chrome split view: unverified.
- Omnibox focus on a new Chrome tab, new-terminal focus in VS Code · Zed: unverified.
- Visual Studio F6 while typing, F6 wrap · arrival point, and these items in JetBrains · GNOME Terminal: not researched.
- Zed key repeat: not researched.
- No item was confirmed by running. These are results of reading docs · source.
