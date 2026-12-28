# Shortcut precedent check (researched 2026-12-28)

Bar: a key passes only if a widely known product or major OSS project does the same thing with it. All quotes were opened in this run. "Source" means code read, not run. "inference" and "unverified" are marked. Firefox's support page did not load, so no Firefox claim is made.

**Result:** 16 of 17 settled items have a precedent. One does not fully pass: Ctrl+Shift+W as "close the whole tab" when the tab holds several panes. There is also one gap in the wording: F11, zoom and Ctrl+, with a terminal focused (see the last section).

## Sources
| Tag | URL |
|---|---|
| WIN | https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows |
| EDGE | https://support.microsoft.com/en-us/edge/keyboard-shortcuts-in-microsoft-edge |
| CHR | https://support.google.com/chrome/answer/157179?hl=en&co=GENIE.Platform%3DDesktop |
| TV | https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/tab-view |
| ACC | https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-accelerators |
| KI | https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions |
| VS | https://learn.microsoft.com/en-us/visualstudio/ide/default-keyboard-shortcuts-in-visual-studio |
| WT | https://raw.githubusercontent.com/microsoft/terminal/main/src/cascadia/TerminalSettingsModel/defaults.json |
| WTu | .../TerminalSettingsModel/userDefaults.json (same repo) |
| WTsrc | https://github.com/microsoft/terminal/tree/main/src/cascadia (file named per claim) |
| VSC | https://github.com/microsoft/vscode/tree/main/src/vs (file named per claim) |
| VSCd | https://code.visualstudio.com/docs/configure/accessibility/accessibility |
| ZED | https://raw.githubusercontent.com/zed-industries/zed/main/assets/keymaps/default-windows.json |
| GNh | https://help.gnome.org/gnome-terminal/adv-keyboard-shortcuts.html |
| GNs | https://gitlab.gnome.org/GNOME/gnome-terminal/-/raw/master/src/org.gnome.Terminal.gschema.xml |
| HIG | https://developer.gnome.org/hig/reference/keyboard.html |
| KON | https://github.com/KDE/konsole/tree/master/src (file named per claim) |
| JB | https://www.jetbrains.com/help/idea/terminal-emulator.html |
| SL | https://slack.com/help/articles/201374536-Slack-keyboard-shortcuts |

## Table A: everywhere but the terminal
| Key, action | Who does exactly this | Source and line | Verdict |
|---|---|---|---|
| Ctrl+T new tab | Chrome, Edge, Explorer, WinUI | CHR "Open a new tab, and jump to it: Ctrl + t"; WIN "Ctrl+T: Open a new tab and switch to it."; TV "Ctrl + T should open a new tab." | SUPPORTED |
| Ctrl+W close tab | Chrome, Edge, Explorer, WinUI, GNOME HIG, VS Code, Visual Studio, Zed | CHR "Close the current tab: Ctrl + w or Ctrl + F4"; TV "Ctrl + W should close the selected tab."; HIG "Ctrl+W: Closes the current tab or window."; VSC editorCommands.ts win: Ctrl+F4, secondary Ctrl+W | SUPPORTED |
| Ctrl+Shift+Tab previous tab | Chrome, WinUI, Explorer, Windows Terminal | CHR "Ctrl + Shift + Tab or Ctrl + PgUp"; TV "Press Ctrl+Shift+Tab to select the previous TabViewItem."; WT "ctrl+shift+tab" PrevTab. VS Code and Zed use Ctrl+Tab as a recently-used switcher instead | SUPPORTED |
| Ctrl+1..8 tab N, Ctrl+9 last | Chrome, Edge, WinUI | CHR "Ctrl + 1 through Ctrl + 8"; "Jump to the rightmost tab: Ctrl + 9"; TV "Ctrl + 9 should select the last tab in the tab list"; EDGE "Ctrl+9: Switch to the last tab" | SUPPORTED (see c) |
| F2 rename selected item | Explorer, WinUI, VS Code explorer, Zed | WIN "F2: Rename the selected item."; ACC "Rename an item: F2"; VSC files/browser/fileActions.contribution.ts RENAME_ID primary F2; ZED ProjectPanel "f2": "project_panel::Rename" | SUPPORTED |
| Del delete selected item | Explorer, WinUI, VS Code explorer, Zed | WIN "Ctrl+D (or Delete): Delete the selected item and move it to the Recycle Bin."; ACC "Delete selected item (with undo): Del, Ctrl+D"; VSC same file, moveFileToTrash primary Delete; ZED "delete": project_panel::Trash | SUPPORTED |
| Ctrl+, settings | VS Code, Windows Terminal, Zed, Slack, GNOME HIG | HIG "Preferences: Ctrl+,"; SL "Open your preferences: Ctrl ,"; WT "ctrl+," OpenSettingsUI; ZED "ctrl-,": "zed::OpenSettings"; VS Code default-keybindings page "Open Settings ... Ctrl+,". Differs: Visual Studio uses Ctrl+, for Navigate To (VS) | SUPPORTED |
| Shift+F10 context menu | Windows, Explorer, Edge, VS Code editor, Zed | WIN "Shift+F10: Display the context menu for the selected item."; EDGE "Shift+F10: Open context menu"; VSC editor/contrib/contextmenu/browser/contextmenu.ts Shift+F10 | SUPPORTED |
| Menu key context menu | Windows Terminal, VS Code editor, Zed | WT "menu" ShowContextMenu; VSC contextmenu.ts handles KeyCode.ContextMenu; ZED "menu": "project_panel::OpenContextMenu" | SUPPORTED |
| Ctrl+Plus / Ctrl+Minus zoom | Chrome, Edge, GNOME HIG, Windows Terminal, GNOME Terminal, Konsole, VS Code (Ctrl+=) | EDGE "Ctrl+Plus (+): Zoom in"; "Ctrl+Minus (-): Zoom out"; HIG "Zoom In: Ctrl++" | SUPPORTED |
| Ctrl+0 zoom reset | Chrome, Edge, GNOME HIG, Windows Terminal, GNOME Terminal | CHR "Return everything on the page to default size: Ctrl + 0"; EDGE "Ctrl+0 (zero): Reset page zoom level". Differs: VS Code Ctrl+Numpad0 (VSCd); Konsole Ctrl+Alt+0 (KON SessionController.cpp) | SUPPORTED |
| F11 full screen | Chrome, Edge, VS Code, Windows Terminal, GNOME Terminal, Konsole, Slack, Zed | CHR "Turn on full-screen mode: F11"; EDGE "F11: Enter full screen (toggle)"; SL "Toggle full screen view: F11". Differs: in Explorer F11 is "Maximize or minimize the active window." (WIN) | SUPPORTED |
| F6 / Shift+F6 next / previous pane | Edge, Visual Studio, WinUI, Slack, VS Code, Zed | EDGE "Move focus to next pane / previous pane"; VS "Next split pane: F6", "Previous split pane: Shift+F6" | SUPPORTED (see d) |

## Table B: focused terminal
| Key, action | Who does what | Source and line | Verdict |
|---|---|---|---|
| Ctrl+W to the shell | Windows Terminal, GNOME Terminal, Konsole (no Ctrl+W app binding in the files read), Zed | ZED Terminal: "ctrl-w": ["terminal::SendKeystroke", "ctrl-w"]; GNs close-tab is <Control><Shift>w. Exception: VS Code kills a terminal that sits in the editor area on Ctrl+W (VSC terminalActions.ts KillEditor, when focus && editorFocus) | SUPPORTED |
| Ctrl+T to the shell | Windows Terminal, GNOME Terminal, Konsole | New tab is Ctrl+Shift+T in all three. VS Code: the Ctrl+T command is not in the skip list (inference: reaches shell). Zed binds Ctrl+T at Workspace level and its Terminal context does not override it (inference: app takes it) | SUPPORTED |
| Ctrl+Shift+T new tab | Windows Terminal, GNOME Terminal, Konsole, JetBrains terminal | WT "ctrl+shift+t" OpenNewTab; GNh "New Tab: Shift+Ctrl+T"; KON MainWindow.cpp new-tab ACCEL+T, with ACCEL = Ctrl+Shift off macOS (Shortcut_p.h); JB "click on the toolbar or press Ctrl+Shift+T" | SUPPORTED |
| Ctrl+Shift+W close tab | Close tab: GNOME Terminal (no panes), Zed (closes the terminal's tab item). Close pane/session: Windows Terminal, Konsole. Close window: Chrome, Edge, VS Code | GNh "Close Tab: Shift+Ctrl+W"; ZED "ctrl-shift-w": "pane::CloseActiveItem"; WT ClosePane; KON SessionController.cpp close-session ACCEL+W; CHR "Close the current window: Ctrl + Shift + w" | SPLIT. Passes for a one-pane tab. No precedent for closing a multi-pane tab (see a) |
| Ctrl+C: copy with selection, else interrupt | Windows Terminal, VS Code on Windows, Zed | WTu ctrl+c CopyToClipboard + WTsrc TerminalApp/AppActionHandlers.cpp args.Handled(handled), false with no selection; VSC terminal.clipboard.contribution.ts win Ctrl+C when textSelected; ZED "Terminal && selection": ctrl-c terminal::Copy, else SendKeystroke. GNOME Terminal and Konsole copy with Ctrl+Shift+C | SUPPORTED |
| Ctrl+V paste | Windows Terminal, VS Code on Windows, Zed | WTu "ctrl+v" paste; VSC same file win Ctrl+V; ZED "ctrl-v": "terminal::Paste". Linux terminals use Ctrl+Shift+V | SUPPORTED |
| Ctrl+Tab stays with the app | Windows Terminal, Konsole, VS Code, Zed (inference) | WT "ctrl+tab" NextTab; KON ViewManager.cpp Ctrl+Tab "Last Used Tabs"; VSC terminal.ts skip list has quickOpenPreviousRecentlyUsedEditorInGroup. GNOME Terminal switches tabs with Ctrl+PageUp/Down (GNh) | SUPPORTED |

## Answers

**a. Ctrl+Shift+W in a terminal**
- Windows Terminal: ClosePane (WT). WTsrc TerminalApp/TerminalPage.cpp _CloseFocusedPane: several panes, only the focused pane closes. One pane, the tab closes ("If this is the last pane, closing it closes the tab"). Last tab, the window closes (TabManagement.cpp). closeTab exists but is unbound: "closes a tab without confirmation, even if it has multiple panes."
- Konsole: "Close Session", Ctrl+Shift+W (SessionController.cpp). It closes the focused session; the tab goes when its splitter is destroyed (ViewContainer.cpp viewDestroyed; inference for the split case). It asks first if a foreground program other than the shell is running.
- GNOME Terminal: "Close Tab" (GNh). It has no split panes (unverified, from memory).
- VS Code: Ctrl+Shift+W closes the window on Windows (electron-browser/actions/windowActions.ts, secondary of Alt+F4). Zed: closes the active item of the pane, that is the terminal's tab (ZED).
- Precedent for tabs that hold several panes: close the **pane** (Windows Terminal, Konsole). None found that closes the whole multi-pane tab with this key.

**b. Terminal focused: who gets the key**
VS Code list = terminal/common/terminal.ts DEFAULT_COMMANDS_TO_SKIP_SHELL plus terminalContribExports.ts.

| Key | VS Code | Windows Terminal | GNOME Terminal | Konsole |
|---|---|---|---|---|
| F2 | shell (rename only when the terminal tab list has focus) | shell (unbound) | shell (no default seen) | shell (no default seen) |
| F6 / Shift+F6 | app (focusNextPart / focusPreviousPart) | shell | shell | shell |
| F11 | app (toggleFullScreen) | app | app | app |
| Ctrl+, | not in list; probably still opens settings because xterm.js sends nothing for it (inference) | app | preferences shortcut "disabled" | not found (unverified) |
| Ctrl+Plus / Minus | app (window zoom) | app (font) | app (font) | app (font) |
| Ctrl+0 | shell (Ctrl+0 is not the zoom-reset key; Ctrl+Numpad0 is, and it is app) | app | app | shell (reset is Ctrl+Alt+0) |
| Ctrl+1..9 | app (editor group focus 1-8; Ctrl+9 last editor in group) | shell (tabs are Ctrl+Alt+N) | shell (Alt+N) | shell (Alt+N) |
| Shift+F10 | shell (no app binding seen; inference) | shell | unverified | app: opens the app menu (MainWindow.cpp openMenu) |
| Menu key | unverified | app (context menu) | unverified | unverified |

"shell (unbound / no default seen)" for the three standalone terminals means the key is absent from the default files read.

**c. Ctrl+1..9 as tab N**
Exact precedent is in browser-style tabs: Chrome, Edge, WinUI TabView (Ctrl+9 last); WIN also lists "Ctrl+1, 2, 3,...: Move to that tab number." Apps with terminals or panes differ: Windows Terminal Ctrl+Alt+N, GNOME Terminal and Konsole Alt+N, Zed Alt+N (tabs and panes by context), VS Code Ctrl+N focuses editor group N (editor.contribution.ts / editorActions.ts) and Alt+N opens editor N (editorCommands.ts). Outside a focused terminal the settled key passes.

**d. F6 wording**
- WIN: "Cycle through elements in a window or on the desktop." Explorer section: "Cycle through elements in the window."
- KI: "The F6 key lets a user cycle between panes or important sections of your app or UI. Shift-F6 typically cycles backwards".
- ACC: "Go to the next UI pane: F6 / Go to the previous UI pane: Shift + F6".
- EDGE: "F6: Move focus to next pane. Shift+F6: Move focus to previous pane".
- VSCd: "Focus Next Part (F6) and Focus Previous Part (Shift+F6)". Parts are workbench regions, not split editors.
- VS: "Next split pane: F6", "Previous split pane: Shift+F6". This is the closest match to "slot".
- Firefox: unverified.

**e. Zoom**
- Whole UI or page: Chrome, Edge, VS Code. Font only: Windows Terminal (adjustFontSize applied to the active control), GNOME Terminal ("make font larger", GNs), Konsole ("Enlarge Font").
- VS Code with terminal focus: Ctrl+=/- still zoom the whole window (workbench.action.zoomIn/Out are in the skip list). The terminal font commands (terminalContrib/zoom) have no default key.
- VS Code steps: "increases or decreases the zoom level by 20 percent" (VSCd); factor 1.2^level (platform/window/common/window.ts); limits -8 to 8 (platform/window/electron-browser/window.ts).
- Chrome steps (Chromium third_party/blink/common/page/page_zoom.cc): 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500 %; min 0.25, max 5.0. https://raw.githubusercontent.com/chromium/chromium/main/third_party/blink/common/page/page_zoom.cc

**f. F11 with a custom title bar**
- Windows Terminal: the title bar with the tabs is hidden by default. NonClientIslandWindow.cpp: "!_borderless && (!_fullscreen || _showTabsFullscreen)"; showTabsFullscreen defaults to false (MTSMSettings.h).
- VS Code (source, not run): the custom title bar stays if it has content, unless window.customTitleBarVisibility is "windowed" (services/layout/browser/layoutService.ts shouldShowCustomTitleBar). The classic menu bar is hidden in full screen (docs/configure/custom-layout).
- Edge: what stays visible is not documented on the page opened. Unverified.

**g. F2**
- On a list or tree item: Explorer, VS Code explorer, WinUI, Zed (Table A).
- On a tab: VS Code renames a terminal with F2 when the terminal **tab list** has focus (terminalActions.ts RenameActiveTab, when tabsFocus). That is a large-product precedent. Windows Terminal has openTabRenamer with no default key; Konsole uses Ctrl+Alt+S.

**h. Does Del ask first**
- VS Code explorer: yes by default. explorer.confirmDelete default true; "Move to Recycle Bin" dialog with "Do not ask me again" (files.contribution.ts, fileActions.ts). Shift+Del deletes permanently.
- Zed: trash with skip_prompt false, so it asks.
- Explorer: Del moves to the Recycle Bin (WIN). Whether it asks by default: unverified.

**i. Ctrl+C / Ctrl+V**
- Windows Terminal: selection is cleared after copy (dismissSelection default true, ActionArgs.h), and with no selection the key passes through. A second Ctrl+C interrupts.
- VS Code: the Windows Ctrl+C command is CopyAndClearSelection. Same result.
- Zed: whether the selection stays is unverified.
- Windows Terminal multi-line paste: "warning.multiLinePaste" default Automatic, warns only when the shell has no bracketed paste (MTSMSettings.h, TerminalPage.cpp). The docs page still describes a boolean with default true. Pastes over 5 KiB also warn (largePasteWarning). https://learn.microsoft.com/en-us/windows/terminal/customize-settings/interaction
- VS Code: terminal.integrated.enableMultiLinePasteWarning default "auto": no warning with bracketed paste; a single trailing newline is stripped (terminalClipboard.ts, terminalConfiguration.ts).

**j. Closing the last tab / a tab with a running program**
- Explorer: "Closes the active tab. Closes the window if there's only one tab open." (WIN). TV shows closing the window after the last tab.
- Windows Terminal: last tab closes the window. Default confirmOnClose "automatic" asks on tab close only if the tab has more than one pane; a running program alone does not ask (TerminalPage.cpp _ShouldWarnOnCloseTab).
- VS Code: terminal.integrated.confirmOnKill default "editor": asks for a terminal in the editor area with child processes, not in the panel. Window close: confirmOnExit default "never".
- Konsole asks if a foreground program runs. GNOME Terminal: confirm-close default true. JetBrains: "close the tab ... and confirm the process termination" (JB).
- Chrome: no statement on the pages opened. Unverified.

## Shortcuts that do not meet the bar as settled
1. **Ctrl+Shift+W = close the whole tab, when the tab holds several panes.** Windows Terminal and Konsole close only the focused pane/session. Closing the tab is precedented where a tab is one terminal (GNOME Terminal, Zed). Precedented form: close the focused slot, and the tab closes when it was the last one.

**Gap to decide, not a listed failure.** The settled list puts F11, Ctrl+, and zoom under "everywhere but the terminal" and does not say what they do with a terminal focused. If they go to the shell, that has no precedent for F11 (all four terminal hosts in b take it) or for Ctrl+Plus/Minus (all four take it). For the others the precedent supports passing them to the shell: F2 (all four), F6 (three of four; VS Code takes it), Ctrl+1..9 (three of four; VS Code takes it).

Smaller notes, still passing: Ctrl+0 reset is not VS Code's key (Ctrl+Numpad0) or Konsole's (Ctrl+Alt+0); F11 means maximize in Explorer; JetBrains uses different keys for several of these (F6 is Move, Ctrl+F4 closes a terminal tab: JB and reference-keymap-win-default).
