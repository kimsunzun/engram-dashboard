# Default keyboard shortcut conventions (Windows) - research report
All pages below were opened in this run. "-" = not listed on the page(s) opened (not proof that no key exists). "unv" = unverified (memory or inference). Facts only, no decision.

## Sources (tags)
| Tag | URL |
|---|---|
| W | https://support.microsoft.com/en-us/windows/keyboard-shortcuts-in-windows-dcc61a57-8ff0-cffe-9796-cb9706c75eec |
| UX | https://learn.microsoft.com/en-us/windows/win32/uxguide/inter-keyboard |
| TV | https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/tab-view |
| AC | https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-accelerators |
| KI | https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions |
| DLG | https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/dialogs |
| C | https://support.google.com/chrome/answer/157179?hl=en&co=GENIE.Platform%3DDesktop |
| E | https://support.microsoft.com/en-us/microsoft-edge/keyboard-shortcuts-in-microsoft-edge-50d3edab-30d9-c7e4-21ce-37fe2713cfad |
| V | https://code.visualstudio.com/docs/reference/default-keybindings |
| VT | https://code.visualstudio.com/docs/terminal/advanced |
| VB | https://code.visualstudio.com/docs/terminal/basics |
| Vsk | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminal/common/terminal.ts |
| Vsc | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminalContrib/clipboard/browser/terminal.clipboard.contribution.ts |
| Vse | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/browser/parts/editor/editorCommands.ts |
| Vsa | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminal/browser/terminalActions.ts |
| Vsf | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminalContrib/find/browser/terminal.find.contribution.ts |
| WT | https://raw.githubusercontent.com/microsoft/terminal/main/src/cascadia/TerminalSettingsModel/defaults.json |
| WTu | https://raw.githubusercontent.com/microsoft/terminal/main/src/cascadia/TerminalSettingsModel/userDefaults.json |
| Z | https://raw.githubusercontent.com/zed-industries/zed/main/assets/keymaps/default-windows.json |
| Wp | https://docs.warp.dev/getting-started/keyboard-shortcuts |
| CC | https://code.claude.com/docs/en/desktop |
| Cu | https://cursor.com/docs/reference/keyboard-shortcuts |
| S | https://raw.githubusercontent.com/superset-sh/superset/main/apps/desktop/src/renderer/hotkeys/registry.ts |
| Co | https://www.conductor.build/docs/reference/keyboard-shortcuts |
| AD | https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/ |
| AM | https://www.w3.org/WAI/ARIA/apg/patterns/menubar/ |
| ACB | https://www.w3.org/WAI/ARIA/apg/patterns/combobox/ |
| ATT | https://www.w3.org/WAI/ARIA/apg/patterns/tooltip/ |
| ATB | https://www.w3.org/WAI/ARIA/apg/patterns/tabs/ |
| AK | https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/ |
| H | https://raw.githubusercontent.com/whatwg/html/main/source |
| UI | https://www.w3.org/TR/uievents/ |
| WV | https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2settings.arebrowseracceleratorkeysenabled |
| IME | https://learn.microsoft.com/en-us/globalization/input/korean-ime |
| PS | https://learn.microsoft.com/en-us/powershell/module/psreadline/about/about_psreadline_functions |
| RL | https://www.gnu.org/software/bash/manual/html_node/Commands-For-Killing.html |

Notes on columns: "Claude Desktop" = Code tab only; its table is macOS keys with the page's Windows substitution rule (Cmd->Ctrl, Cmd+Option->Alt, Cmd+Ctrl->Ctrl+Alt). The "Cursor" column comes from cursor.com/docs URLs that now redirect to docs.grok.com (branded "Grok Build"); treat attribution to Cursor as uncertain. Conductor lists macOS keys only. Superset values are the windows entries of its hotkey registry.

## 1. Table: action x app
| Action | Windows / Win32 / WinUI | Chrome | Edge | VS Code | Windows Terminal | Claude Desktop | Cursor page | Zed (Windows keymap) | Warp (Windows) | Superset | Conductor (mac) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| New tab | Ctrl+T [W Explorer][TV] | Ctrl+T [C] | Ctrl+T [E] | - (Ctrl+N new file [V]) | Ctrl+Shift+T [WT] | - | Ctrl+T new chat tab [Cu] | - | Ctrl+Shift+T [Wp] | Ctrl+Shift+T new terminal [S] | Cmd+T [Co] |
| Close tab | Ctrl+W [W Explorer][AC][TV]; Ctrl+F4 [TV][W] | Ctrl+W, Ctrl+F4 [C] | Ctrl+W, Ctrl+F4 [E] | Ctrl+F4, also Ctrl+W [V][Vse] | closeTab unbound [WT] | Ctrl+W close session [CC] | Ctrl+W close chat [Cu] | Ctrl+W, Ctrl+F4 [Z] | - | Ctrl+Shift+Alt+W [S] | Cmd+W [Co] |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab [W][TV][UX] | Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp [C] | same as Chrome [E] | Ctrl+Tab = recently-used switcher [V] | Ctrl+Tab / Ctrl+Shift+Tab [WT] | Ctrl+Tab / Ctrl+Shift+Tab sessions; Ctrl+Shift+] / [ [CC] | Ctrl+] / Ctrl+[ chat [Cu] | Ctrl+PgDn / PgUp; Ctrl+Tab = switcher [Z] | Ctrl+PgDn / PgUp [Wp] | Ctrl+Tab / Ctrl+Shift+Tab, also Ctrl+Shift+Alt+Right/Left [S] | Ctrl+Tab / Ctrl+Shift+Tab [Co] |
| Go to tab N | Ctrl+1-9 [W Explorer, dialogs]; Ctrl+1-8, Ctrl+9 last [TV] | Ctrl+1-8, Ctrl+9 last [C] | same [E] | Ctrl+1/2/3 focus editor GROUP [V] | Ctrl+Alt+1-8, Ctrl+Alt+9 last [WT] | - (Alt+1-9 picks an environment on the new-session screen [CC]) | - | Alt+1-9, Alt+0 last [Z] | Ctrl+1-8, Ctrl+9 last [Wp] | Ctrl+Shift+Alt+1-9 (Ctrl+1-9 = presets) [S] | Cmd+1-9 workspaces [Co] |
| Rename tab | F2 = rename selected item [W][AC]; no tab-specific key | - | - | - | - [WT] | - | - | - | - | - | - |
| New window | Ctrl+N [W Explorer] | Ctrl+N [C] | Ctrl+N [E] | Ctrl+Shift+N [V] | Ctrl+Shift+N [WT] | Ctrl+click a session [CC] | - | Ctrl+Shift+N [Z] | - | - | - |
| Pop pane/tab out | - | mouse drag only [C] | - | - | - | right-click "Open in > New window" [CC] | - | - | - | - | - |
| Split right / down | - | Shift+Alt+N split view [C] | - | Ctrl+\ split editor [V]; terminal Ctrl+Shift+5 [VB][Vsa] | Alt+Shift+Plus / Alt+Shift+- ; Alt+Shift+D auto [WT][WTu] | - | - | Ctrl+K Right / Down; Ctrl+\ right; Ctrl+Shift+5 in terminal [Z] | Ctrl+Shift+D / Ctrl+Shift+E [Wp] | Ctrl+Shift+D / Ctrl+Shift+Alt+D; Ctrl+Shift+E auto [S] | - |
| Close pane | - (Ctrl+F4 = close document [W]) | - (Ctrl+Shift+W closes the WINDOW [C]) | - (Ctrl+Shift+W closes the window [E]) | Ctrl+K W close group [V] | Ctrl+Shift+W [WT] | Ctrl+\ close focused pane [CC] | - | Ctrl+Shift+W in terminal [Z] | - | Ctrl+Shift+W [S] | - |
| Focus between panes | F6 / Shift+F6 [AC][W] | F6 toolbars/dialogs [C] | F6 / Shift+F6 [E] | Ctrl+1/2/3; Ctrl+K Ctrl+arrows; terminal split Alt+arrows [V][Vsa] | Alt+arrows; Ctrl+Alt+Left = previous [WT] | - | - | Ctrl+K Ctrl+arrows [Z] | Ctrl+Alt+arrows; Ctrl+Shift+[ ] [Wp] | unbound [S] | - |
| Open settings | Win+I is OS Settings only [W] | - on Windows (Cmd+, on Mac) [C] | - (Alt+F / Alt+E menu) [E] | Ctrl+, [V] | Ctrl+, [WT] | - | Ctrl+, [Cu] | Ctrl+, [Z] | Ctrl+, [Wp] | Ctrl+, [S] | Cmd+, [Co] |
| Find | Ctrl+F [W][AC]; F3 next [AC] | Ctrl+F, F3; Ctrl+G next [C] | Ctrl+F, F3; Ctrl+G next [E] | Ctrl+F; Enter/Shift+Enter [V]; also in terminal [Vsf] | Ctrl+Shift+F [WT] | - | - | Ctrl+F; terminal Ctrl+Shift+F [Z] | Ctrl+Shift+F; F3 next [Wp] | Ctrl+Shift+F [S] | Cmd+F [Co] |
| Delete item | Del, Ctrl+D (recycle); Shift+Del permanent [W][AC] | - | - | Ctrl+Shift+K deletes a line (not list items) [V] | - | - | - | Del = trash with prompt; Shift+Del delete [Z] | - | - | Backspace denies a tool request (different action) [Co] |
| Rename item | F2 [W][AC][UX] | - | - | F2 rename symbol [V] | - | - | - | F2 (also Enter in project panel) [Z] | - | - | - |
| Context menu | Shift+F10 [W][AK]; Menu key [WT] | - | Shift+F10 [E] | - | Menu key [WT] | - | - | Shift+F10, Menu [Z] | - (block menu unbound) [Wp] | - | - |
| Copy in terminal | console: Ctrl+C / Ctrl+Insert [W] | n/a | n/a | Windows: Ctrl+C (with selection), Ctrl+Shift+C [VB][Vsc] | Ctrl+C (user defaults), Ctrl+Shift+C, Ctrl+Insert, Enter [WT][WTu] | - | - | Ctrl+C with selection, Ctrl+Shift+C, Ctrl+Insert [Z] | Ctrl+Shift+C [Wp] | - | - |
| Paste in terminal | console: Ctrl+V / Shift+Insert [W] | n/a | n/a | Ctrl+V, Ctrl+Shift+V [VB][Vsc] | Ctrl+V, Ctrl+Shift+V, Shift+Insert [WT][WTu] | - | - | Ctrl+V, Ctrl+Shift+V, Shift+Insert [Z] | Ctrl+Shift+V [Wp] | - | - |
| Stop agent / generation | Esc = stop or leave current task [W] | Esc stops page load [C] | Esc stops load [E] | unv | n/a (Ctrl+C goes to the program) | Esc [CC] | Ctrl+Shift+Backspace (Esc only unfocuses) [Cu] | unv (no agent cancel row found) [Z] | - | - | Cmd+Shift+Backspace [Co] |
| New agent / chat | Ctrl+N "add new item" [AC] | n/a | n/a | Ctrl+N new chat (in chat) [V] | n/a | Ctrl+N new session [CC] | Ctrl+N or Ctrl+R [Cu] | Ctrl+N new thread [Z] | - | Ctrl+Shift+Alt+J chat; Ctrl+Shift+N workspace [S] | Cmd+N workspace [Co] |
| Zoom in / out / reset | Ctrl+Plus / Ctrl+- / Ctrl+0 [AC] | same [C] | same [E] | Ctrl+= / Ctrl+- / Ctrl+Numpad0 [V] | Ctrl+Plus / Ctrl+- / Ctrl+0 (font) [WT] | - | - | Ctrl+= (buffer font) [Z] | Ctrl+= / Ctrl+- / Ctrl+0 (font) [Wp] | Ctrl+= / Ctrl+- / Ctrl+0 [S] | Cmd+= / - / 0 [Co] |
| Full screen | F11 (Explorer "maximize or minimize") [W] | F11 [C] | F11 [E] | F11 [V] | F11, Alt+Enter [WT] | - | - | F11 (Shift+Esc zooms a pane) [Z] | - | Ctrl+Shift+Alt+L (right pane) [S] | - |

## 2. Agreement and splits
Agreed (general Windows/Microsoft/Google habit):
- Close tab Ctrl+W (Ctrl+F4 secondary): Explorer, WinUI, Chrome, Edge, VS Code, Zed, Claude Desktop, Cursor page.
- New tab Ctrl+T: Explorer, WinUI, Chrome, Edge, Cursor page.
- Next/previous tab Ctrl+Tab / Ctrl+Shift+Tab: Windows dialogs, Explorer, WinUI, Chrome, Edge, WT, Claude Desktop, Superset, Conductor. Order semantics split: visual order (Chrome/Edge/WinUI) vs recently-used (VS Code, Zed).
- Go to tab Ctrl+1..8, Ctrl+9 = last: Chrome, Edge, WinUI, Warp (Explorer: 1-9).
- Rename item F2: Windows, WinUI, UX guide, VS Code, Zed.
- Delete item Del (Shift+Del permanent): Windows, WinUI, Zed.
- Find Ctrl+F (F3 next in Windows/Chrome/Edge/Warp).
- Context menu Shift+F10 / Menu key: Windows, Edge, ARIA, Zed, WT (Menu).
- Settings Ctrl+, : VS Code, WT, Zed, Warp, Superset, Cursor page. Windows/Chrome/Edge document none, so this is a developer-tool convention, not a Windows one.
- Zoom Ctrl+Plus/Minus/0; Full screen F11; F6 / Shift+F6 cycles panes (Windows, WinUI, Edge).
- Esc = cancel/close.

Splits:
- New tab / new window in terminal-bearing apps: Ctrl+Shift+T / Ctrl+Shift+N (WT, Warp, Superset) vs Ctrl+T / Ctrl+N (browsers, Explorer). Ctrl+N also means "new chat/session" in Claude Desktop, VS Code chat, Zed agent panel.
- Close pane: Ctrl+Shift+W (WT, Superset, Zed terminal) vs Ctrl+Shift+W = close WINDOW (Chrome, Edge; VS Code uses Shift+Ctrl+W on Mac for close window, Alt+F4 on Windows) vs Ctrl+\ (Claude Desktop).
- Split: no common key. Ctrl+\ is split editor in VS Code/Zed but close focused pane in Claude Desktop. Ctrl+Shift+D/E (Warp; Superset D), Alt+Shift+Plus/- (WT).
- Move focus between panes: Alt+arrows (WT, VS Code split terminals) vs Ctrl+Alt+arrows (Warp) vs Ctrl+K chord (VS Code, Zed) vs F6 cycle (Windows). Alt+Left/Right also = back/forward (Windows, browsers, VS Code, Zed).
- Go to tab N: Ctrl+N-digit (browsers, Warp) vs Ctrl+Alt+digit (WT) vs Alt+digit (Zed) vs digit = editor group (VS Code).
- Stop agent: Esc (Claude Desktop) vs Ctrl+Shift+Backspace (Cursor page, Conductor mac).
- Rename tab, pop pane out: no documented default anywhere opened.

## 3. Terminals
Keys programs in a shell use:
- PSReadLine [PS]: Ctrl+W BackwardKillWord (Windows mode), Ctrl+C CopyOrCancelLine, Ctrl+V Paste (Windows mode), Escape RevertLine, Ctrl+R history search, F1/F2/F3/F4/F8 bound, Alt+digits DigitArgument, Ctrl+T SwapCharacters and Ctrl+F ForwardChar (Emacs mode).
- bash/readline: C-w unix-word-rubout [RL]. Warp's own input editor keeps the readline set Ctrl+A/B/C/D/E/F/H/K/L/N/P/U/W [Wp].
- Ctrl+Tab and Alt+arrows being needed by terminal programs: not documented on the pages opened (unv). F-keys beyond PSReadLine (e.g. TUI apps such as htop, mc) unv.

How each settles it:
- Windows Terminal: app actions are mostly on Ctrl+Shift / Alt+Shift [WT]; but it does take Ctrl+Tab, Alt+arrows, F11, Alt+Enter, Ctrl+, , Ctrl+0/+/-. Ctrl+C/V are bound in the user-defaults file, i.e. removable [WTu]. That Ctrl+C is passed to the program when nothing is selected: unv. No written policy statement opened.
- VS Code: documented rule. terminal.integrated.commandsToSkipShell lists commands handled by VS Code instead of the shell (default list in source includes quick open, command palette, next/previous editor, zoom, full screen, pane focus); everything else goes to the shell; sendKeybindingsToShell sends nearly all to the shell (disables Ctrl+F find); chords skip the shell by default (allowChords); Alt mnemonics go to the shell by default [VT][Vsk]. Windows Ctrl+C copies only with a selection (when-clause in source [Vsc], exact condition read only partially).
- Warp: rebindable defaults; on Windows its app keys are on Ctrl+Shift (T, C, V, F, D, E) with Ctrl+letter left to line editing [Wp]. This is an observation of the list, not a stated rule.
- Zed (extra): a Terminal context that explicitly sends Ctrl+B/C/E/O/W/Q/R, Escape, Enter, arrows, PageUp/Down to the program, and puts app keys on Ctrl+Shift; Ctrl+C copies only when "Terminal && selection" [Z].

## 4. Esc
- Win32 UX guide: "Pressing the Esc key cancels or closes the window"; Enter activates the default button [UX].
- Windows: "Stop or leave the current task, or dismiss a dialog box" [W].
- WinUI: Esc cancels transient UI and ongoing actions in it; "only affects transient UI, it does not close, or back navigate through, app UI". ComboBox: Esc closes and restores the original value [KI]. ContentDialog: Esc = close/cancel button [DLG][KI].
- ARIA APG: dialog - Escape closes [AD]; menu - closes the menu containing focus and returns focus to its parent/invoker [AM]; combobox - dismisses the popup; optionally a further Escape (popup hidden) clears the field [ACB]; tooltip - dismisses [ATT].
- HTML standard: Esc is a "close request", taken on keydown. Order: exit fullscreen first and stop; otherwise fire keydown (preventDefault cancels); otherwise process close watchers. Close watchers are grouped, one request closes the last group (one per user activation) [H]. This is the closest written "one layer per press" rule.
- Plain text fields (rename box etc.): no general Esc rule found beyond the ComboBox/combobox text above. Cancel-rename on Esc: unv as a documented rule.

## 5. Keys to keep away from
Windows: any Win-key combination ("reserved for Windows use") [UX]; Alt+Tab, Alt+Esc, Alt+F4, Alt+Space, Ctrl+Esc, Ctrl+Shift+Esc, Ctrl+Alt+Del, Ctrl+Alt+Tab, Ctrl+Shift (layout switch), F10/Alt (menu bar) [W]; Ctrl+Alt+letter (equals AltGr on some layouts) and Alt+letter/digit (access keys) [UX]; modifiers + Tab/Enter/Space/Escape, Alt+F-key, CapsLock/Insert/ScrollLock combos (assistive tech) [AK].
UX guide also calls these free for app use: Ctrl+G/J/K/L/M/Q/R/T, Ctrl+digits, F7/F8/F9/F12, Ctrl+Shift+letter/digit [UX] (an old guide; browsers and apps have since taken many).
WebView2: AreBrowserAcceleratorKeysEnabled defaults true and then the browser owns Ctrl+F, F3, Ctrl+P, Ctrl+R, F5, Ctrl+Plus/Minus, Ctrl+Shift+C, F12, Back/Forward keys ("including but not limited to"). Editing keys (Ctrl+C/V/X/A/Z, Home/End, PgUp/PgDn) stay on regardless. AcceleratorKeyPressed fires for all of them [WV]. Whether Ctrl+T/W/N are intercepted by WebView2: unv. What this app's Tauri build sets: not examined.
Korean IME: Right Alt = Han/Eng toggle, Right Ctrl = Hanja conversion, Win+Space = layout switch [IME]. So do not bind Right Alt/Right Ctrl (nor treat them as Alt/Ctrl). Ctrl+Space = Chinese IME on/off [W]. Shift+Space full-width toggle for Korean IME: unv. During composition keydown events carry isComposing=true [UI]; Enter/Esc handlers need to respect it (keyCode 229 behaviour and WebView2 specifics: unv).

## Unverified / not covered
- Claude Desktop general chat (non-Code) shortcuts; Claude Desktop settings/find keys.
- Cursor identity of the redirected docs; Cursor split/pane keys (page says VS Code baseline).
- VS Code stop-chat key; VS Code explorer Del/F2/Shift+F10 (not on the pages opened); Zed stop-agent key.
- Warp close pane/close tab defaults (not in its page); Warp Windows Ctrl+C selection behaviour.
- Conductor has no Windows keys on the page.
- No page was tested in a running app; documented defaults only.
