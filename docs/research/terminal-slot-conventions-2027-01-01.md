# How other products close, name, end and size a terminal (2027-01-01)

- Status: used for `docs/process/S103-terminal-slot/trd.md` ("conv n" = section n). Sources read, nothing run.

Source code and docs cloned/fetched today, nothing run. "inferred" = my reading of code; "unverified" = not opened (memory). Paths are relative to each repo; L = line number at the commit listed under Sources. Web links: https://github.com/<repo>/blob/<commit>/<path>#L<n>.

## 1. Question before closing while something runs

| App | Title / text | Buttons | Default / don't ask | When |
|---|---|---|---|---|
| VS Code (panel) | "Do you want to terminate the active terminal session?" (plural: "... the {0} active terminal sessions?") | "Terminate" (+ dialog's Cancel) | primary; no checkbox in the call | setting confirmOnKill = panel/always AND has child processes. Default is **'editor'**, so the panel does not ask by default |
| VS Code (editor tab) | "Do you want to terminate running processes?" / "Closing will terminate the running processes in this terminal." | "Terminate" | same | default on, if child processes |
| Windows Terminal main | "Do you want to close this tab?" / "... this pane?" / "... all tabs?" | "Close tab" / "Close pane" / "Close all", "Cancel" | DefaultButton="Primary"; checkbox "Don't ask me again" | never looks at processes; 'automatic' asks only for >1 tab or pane |
| Windows Terminal release-1.24 | "Do you want to close all tabs?" | "Close all", "Cancel" | setting confirmCloseAllTabs=true | only multiple tabs |
| GNOME Terminal | "Close this terminal?" + "There is still a process running in this terminal. Closing the terminal will kill it." (window: "Close this window?" + "There are still processes running in some terminals in this window. Closing the window will kill all of them.") | "Cancel", "C_lose Terminal" / "C_lose Window" (destructive style) | default = the Close button; no checkbox; setting confirm-close=true | foreground process group != shell |
| iTerm2 | heading "Close session “name”?" / "Close tab #N?"; body e.g. "This tab is running %@." (job names) | "OK", "Cancel" | no suppression box (warning type Persistent) | per profile; code default table PROMPT_NEVER; "ex jobs" mode skips names in the Jobs list |
| JetBrains | platform TerminateRemoteProcessDialog titled with the tab name (wording not opened) | Terminate/Cancel, no Disconnect (comment) | unverified | something runs |
| Zed | no question found for a plain shell (is_dirty of a shell = bell only) | - | - | - |

Lines:
- VS Code terminalService.ts L446 (`confirmOnKill === 'panel' || ... 'always'`), L960 "Do you want to terminate the active terminal session?", L962 plural, L967 "&&Terminate"; terminalEditorInput.ts L111-115; terminalConfiguration.ts L424 (confirmOnKill default 'editor'), L412 (confirmOnExit default 'never').
- WT TerminalPage.cpp L927 (_ShowConfirmCloseDialog), L2445/2470 (_ShouldWarnOnClose, _ShouldWarnOnCloseTab: `GetLeafPaneCount() > 1`); en-US/Resources.resw L514-538; TerminalPage.xaml L75 (`DefaultButton="Primary"`); MTSMSettings.h L54 (`ConfirmOnClose::Automatic`); release-1.24 MTSMSettings.h L40 (`"warning.confirmCloseAllTabs", true`).
- GNOME terminal-window.cc L3181-3196 (`gtk_dialog_set_default_response (..., GTK_RESPONSE_ACCEPT)`); gschema L683; terminal-screen.cc (`fgpid = tcgetpgrp (fd); if (fgpid == -1 || fgpid == priv->child_pid) return FALSE;`).
- iTerm2 PseudoTerminal.m L2963, L3240 (`silenceable:kiTermWarningTypePersistent`), L3671; PTYSession.m L3611 (case PROMPT_EX_JOBS); iTermProfilePreferences.m L1278/1280 (`KEY_PROMPT_CLOSE: @(PROMPT_NEVER)`, `KEY_JOBS: @[]`); ProfileModel.m L477 (migration list rlogin, ssh, slogin, telnet).

### How "something runs" is found on Windows
- VS Code childProcessMonitor.ts: process tree of the shell pid (@vscode/windows-process-tree, vs/base/node/ps.ts). Recheck 1000 ms after input (debounce), at most once per 5000 ms on output (L18, L22). Rule (L111-140): no children = false; exactly one child = false if its exe base name is in ignoreProcessNames; two or more = true. Only direct children are looked at.
- Default ignore list (terminalPlatformConfiguration.ts L413-427): 'starship', 'oh-my-posh', 'bash', 'zsh' ("Popular prompt programs, these should not count as child processes").
- JetBrains (new terminal) TerminalTabCloseListenerImpl.kt L43-65: not running = no; non-shell process = yes; with shell integration = "is a command executing"; else child-process check. TerminalUtil.java L90-94, Windows ConPTY: `consoleProcessCount > 1` (Git bash: > 2). Checked at close time behind a "Checking Running Terminal Processes" progress, no polling. Project close and IDE exit skip the question (TerminalTabCloseListener.kt).
- Windows Terminal: no process check at all (the two _ShouldWarn functions above use only tab/pane counts).
- Inferred: a child-process check misses work done inside the shell itself (a PowerShell cmdlet or loop, a cmd built-in such as `dir /s`).

## 2. Name shown

- VS Code: title default `${process}`, description default `${task}${separator}${local}${separator}${host}${separator}${cwdFolder}` (terminalConfiguration.ts, TerminalTitle/TerminalDescription). On Windows node-pty's name never changes (terminalProcess.ts "for Windows `process` doesn't change"), but windowsShellHelper.ts walks the process tree after output (L89, debounce 500 ms; L107 traverseTree) so the tab follows shell or running program (e.g. node, an agent CLI). `${sequence}` (title sent by the program) is opt-in. Rename by user wins (inferred).
- VS Code picker row (terminalQuickAccess.ts L94, L108): `$(icon) 1: <title>` + description; grouped "panel" / "editor"; plus "Create New Terminal" entries.
- Windows Terminal: program-sent title, else the starting title = profile name or tabTitle (terminalrenderdata.cpp L184-194); setting suppressApplicationTitle default false; a tab with several panes unless renamed shows the MultiplePanes string (Tab.cpp L507). Docs profile-general.md: "This value is also used as the 'title' to pass to the shell on startup ... (Command Prompt, PowerShell) may use this value over the lifetime".
- GNOME: program title, else static title, else "Terminal" (terminal-screen.cc L1450-1457; terminal-window.cc L1843).
- Zed: `<cwd folder> — <process> <args>`, each cut at 25 chars, else "Terminal"; a custom title wins (crates/terminal/src/terminal.rs L3079-3128). Tooltip: full title + "Process ID (PID): N".
- JetBrains: tab "Local" (bundle L98); setting "Use application title as tab name:" (L120-122).

## 3. After the shell exits

| App | code 0 | other code |
|---|---|---|
| VS Code | closes silently | closes; error notification "The terminal process \"{cmd}\" terminated with exit code: 1." (showExitAlert default true; suppressed if last input was Ctrl+D) |
| Windows Terminal (closeOnExit "automatic", default) | pane closes | stays: "[process exited with code 1 (0x00000001)]" then "You can now close this terminal with Ctrl+D, or press Enter to restart." |
| GNOME (exit-action 'close', default) | closes | closes; with 'hold': info bar "The child process exited normally with status %d." + "_Relaunch" |
| Zed | closes | closes too if the user typed anything; stays only if it died with non-zero before any input (spawn failure) |
| iTerm2 | per "Close or restart session on end"; strings "Session Ended", "Session Restarted" (not traced further) | same |
| JetBrains | setting "Close session when it ends" (default true: myCloseSessionOnLogout) | kept-tab text "Session completed" (bundle; when it shows not traced) |

- VS Code terminalInstance.ts parseExitResult (`code === 0 -> no message`), L1797-1815; launch failure: "The terminal process \"{0}\" failed to launch (exit code: {1}).". "Press any key to close the terminal." is used for tasks, not user terminals.
- WT TerminalPaneContent.cpp L222-246: always, or (not never AND state == Closed i.e. graceful) closes; 'automatic' also closes default-terminal handoff sessions; a failure before connected never closes. Resources.resw L207/211/215 ("[error {0} when launching `{1}']"); ControlCore.cpp L567-578 (Ctrl+D / Enter); ConptyConnection.cpp `{0} ({0:#010x})`.
- WT docs profile-advanced.md: "In Windows Command Prompt (cmd.exe), `exit` will return the return code of the previous command ... \"closeOnExit\": \"graceful\" will still show that error code, instead of closing the tab."
- Zed terminal.rs L3252-3265 (`if self.keyboard_input_sent { true } else { code == 0 }`).

## 4. After a restart

- Only lines found all accompany restored **content**:
  - VS Code: "History restored" after the replayed buffer, reverse-video " * " + highlighted text (ptyService.ts L266; terminalStrings.ts L26-32).
  - Windows Terminal: "  [Restored <date> <time>]" white on bright black (ControlCore.cpp L2086-2095).
  - iTerm2: "Session Contents Restored on <date>" (VT100ScreenMutableState.m L8141).
  - "Restored session:" of macOS Terminal.app: unverified.
- For a new shell with no old content I found no line in these apps (absence in the files searched). Paseo and other agent apps: see the earlier survey.

## 5. Which shell, arguments, folder, environment

- VS Code order (vs/base/node/powershell.ts L231-285): Program Files pwsh, other bitness, Store MSIX, .NET tool, previews, Scoop, **then Windows PowerShell**. Default shell on Windows = first of these (vs/base/node/shell.ts L67). Profiles: "PowerShell" (source Pwsh), "Windows PowerShell" (System32 powershell.exe), "Command Prompt" (System32 cmd.exe) (terminalProfiles.ts L101-118).
- Zed (gpui_util/src/lib.rs L60-175): Program Files stable (x64, x86), MSIX, previews, Scoop, dotnet, PATH pwsh.exe, PATH powershell.exe, System32 5.1, else cmd.exe.
- Windows Terminal: "Windows PowerShell" and "Command Prompt" built in (defaults.json L40-50, startingDirectory "%USERPROFILE%"); a generated "PowerShell" profile for pwsh 7+ with the quoted exe path and no arguments (PowershellCoreProfileGenerator.cpp L284, L330); it is the preferred default for new settings (CascadiaSettingsSerialization.cpp ~L282-294).
- JetBrains: default shell on Windows is "powershell.exe" (5.1) (TerminalWorkspaceOptionsProviderImpl.kt L109); detects "PowerShell", "Windows PowerShell", "Command Prompt". **Split.**
- Arguments: none of the three passes -NoLogo by default. VS Code adds -noexit -command for shell integration (terminalEnvironment.ts L329) and treats -nologo as implied-harmless (L341). cmd.exe: no arguments.
- Start folder: WT %USERPROFILE%; VS Code workspace folder, else user home (terminalEnvironment.ts L219); Zed setting working_directory with "always_home" option.
- Env: VS Code TERM_PROGRAM=vscode, TERM_PROGRAM_VERSION, COLORTERM=truecolor, LANG when needed (terminalEnvironment.ts L65-72). Zed ZED_TERM=true, TERM_PROGRAM=zed, TERM=xterm-256color, COLORTERM=truecolor, TERM_PROGRAM_VERSION (terminal.rs L655-659). WT WT_SESSION, WT_PROFILE_ID, WSLENV (ConptyConnection.cpp L61-90); no COLORTERM/TERM_PROGRAM string under src/cascadia.

## 6. One terminal, two viewers of different size

- tmux: window-size largest | smallest | manual | latest; default **latest** ("the size of the client that had the most recent activity") (tmux.1 L6702; options-table.c L2054).
- sshx: one size per shell, shared; a user with write permission who resizes it sends WsClient::Move and everyone gets it (sshx-server/src/web/socket.rs L196-211). Read-only users cannot.
- ttyd: each web client spawns its own process (protocol.c L353), so no shared size; sharing is done through tmux (man/ttyd.man.md L160).
- VS Code tunnels: a client attaches its own terminals; no two-viewer size rule found (unverified). Zed collab: docs channels.md L100 "Following in terminals is not currently supported the same way it is in the editor."

## 7. Icons and words

- VS Code codicons (codiconsLibrary.ts): terminal (0xea85), terminal-powershell, terminal-cmd, terminal-bash. Used by profiles (terminalProfiles.ts) and by exe name (terminalProfileResolverService.ts L370-380).
- lucide (commit 3a60c05): icons/terminal, icons/square-terminal (no PowerShell or cmd icon among names containing "terminal").
- Words: "New Terminal" (VS Code menu and context menu, terminalStrings.ts; Zed pane menu); "New Terminal With Profile..."; "Command Prompt", "PowerShell", "Windows PowerShell" (WT, VS Code, JetBrains).

## Recommended defaults (mine)
1. Ask only when the shell has child processes (checked at close time; ignore starship, oh-my-posh, bash, zsh when it is the only child). "Do you want to terminate the active terminal session?" [Terminate = primary] [Cancel]; no checkbox needed. Source: VS Code.
2. Header: "PowerShell" / "Command Prompt" (optionally the running program later, as VS Code). Picker row: number + name, folder as the muted second part. Source: VS Code picker.
3. Error exit: WT's two lines, with Enter = restart, Ctrl+D = close. Note the cmd `exit` caveat against decision 4; Zed's rule (close if the user typed) avoids it.
4. Restart without content: no line (no precedent found). If one is wanted, VS Code style.
5. "PowerShell" = pwsh 7 if present, else 5.1; no arguments; home folder; COLORTERM=truecolor and TERM_PROGRAM=<app>.
6. Size follows the most recently active viewer (tmux "latest").
7. lucide SquareTerminal/Terminal; menu "Terminal" > "PowerShell", "Command Prompt".

## Sources (commit)
microsoft/vscode 23887b7; microsoft/terminal e5ad526 (+ release-1.24 branch raw files); MicrosoftDocs/terminal 886e4d1 (TerminalDocs/customize-settings/); zed-industries/zed a83ce67; zed-industries/gpui ae35287; gnachman/iTerm2 400aec4; gitlab.gnome.org/GNOME/gnome-terminal 18605d5; JetBrains/intellij-community 2dd05a3c0 (plugins/terminal); tmux/tmux 2e7a591; tsl0922/ttyd 2922cb8; ekzhang/sshx 3604e8e; lucide-icons/lucide 3a60c05.
https://github.com/microsoft/vscode, https://github.com/microsoft/terminal, https://github.com/MicrosoftDocs/terminal, https://github.com/zed-industries/zed, https://github.com/zed-industries/gpui, https://github.com/gnachman/iTerm2, https://gitlab.gnome.org/GNOME/gnome-terminal, https://github.com/JetBrains/intellij-community, https://github.com/tmux/tmux, https://github.com/tsl0922/ttyd, https://github.com/ekzhang/sshx, https://github.com/lucide-icons/lucide
