# Terminals that run on with no visible place (collected 2027-01-02)

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

One collector, not reviewed. Docs and source opened in this run, nothing run. [n] = source below. "inferred" = my reading of code. "unverified" = not confirmed by anything I opened. "prior" = the 2027-01-01 surveys in docs/research/.

## Table

Q1 can it run unseen, and what ends it. Q2 how the person learns of it. Q3 bring back / end / row content. Q4 agent-started shown apart.

| Product | Q1 | Q2 | Q3 | Q4 |
|---|---|---|---|---|
| Claude Code CLI | Yes: agent starts a background command, or Ctrl+B. "Background tasks are automatically cleaned up when Claude Code exits"; backgrounding the session keeps them [1]. Exit with some background work: dialog "Background work is running", offers "Move to background and exit" [2]. Kill on memory pressure (macOS/Linux, idle 30 min) [1]. | /tasks (alias /bashes): "View and manage background work in the current session" [3]. A footer count of shells: unverified. | Stop from /tasks [1]. Row content: not in docs (unverified). | Only Claude's background work is listed. |
| Claude Code agent view | Yes: /bg, left arrow, claude --bg; a supervisor process runs them. Finished and unattached 1 h or more: the process can be stopped, conversation kept [2]. | "claude agents": one screen grouped Needs input / Working / Completed; footer hint "<- for agents", "<- 2 done" (arrow glyph) [2]. | Attach; Ctrl+X stops, twice deletes; "claude stop"; "claude daemon stop --any" stops all [2]. Row: state icon, name, one-line summary, age, PR label [2]. | "! <command>" shell jobs are rows among the sessions [2]. |
| Claude desktop | Background tasks pane per session [4]. Closing the window: not documented. | "Background tasks" pane, opened once there is background work [4]. | "Click any entry to see its output ... or stop it" [4]. | Subagents, shell commands, workflows together [4]. |
| Codex CLI | Yes: agent's unified-exec commands. Session shutdown terminates all (inferred from handlers.rs) [6]. | Status line while any run: "{count} background terminal{plural} running · /ps to view · /stop to close" [6]. | /ps: heading "Background terminals", command plus recent output, empty "No background terminals running." /stop: "Stop all background terminals" (/clean alias) [5][6]. No per-terminal stop in docs. | Only the agent's. |
| VS Code, agent (Copilot) terminals | Yes: agent terminals not placed in panel or editor. | Entry in the terminal tabs list, only when count > 0: "{0} Hidden Terminal(s)" (number only when narrow); tooltip "Show hidden chat terminals" [7]. Command "View Hidden Chat Terminals" [8]. | One hidden: shown at once. Several: quick pick "Chat Terminals": title, chat session title, "Last: {command}". Trash button "Kill all hidden chat terminals" [7][8]. | Yes, this entry holds only agent terminals. |
| VS Code, own terminals | Panel hidden: runs on (unverified wording). "Terminal: Detach Session" removes it from view, process lives [9][10]. Window reload reconnects; quit ends processes and revives content [10]. No reconnection: local grace 60 s (6 s once another window asks); remote server 3 h (5 min) [11]. | None found: no count or list of detached ones until you run Attach. | "Terminal: Attach to Session": list of unattached: title, PID, workspace and folder; none: "There are no unattached terminals to attach to". "Kill All Terminals" command [9]. | - |
| Cursor | Agent background processes live in the integrated terminal (staff forum answer) [12]. A user report: agent-started Vite not listed, left orphaned [13]. | Nothing marks it; user: "no indicator in the sidebar which chat has an active terminal" [12]. | Terminal panel dropdown lists all, trash icon kills (staff) [12]. | No, same dropdown; no chat shown [12]. |
| Windsurf | Dedicated agent terminal [14]. Nothing found on listing background ones. | not found | not found | not found |
| Conductor | Big Terminal Mode: "Terminal sessions restore after restart" [15]. Running unseen: not documented. | not found | Stop on an action sends SIGTERM, then SIGKILL [15]. | not found |
| Zed | Terminal Threads are listed in the Threads Sidebar and "closed rather than archived" [16]. Agent tool terminal is killed on its timeout [17]. Unseen running terminal: none found. | Sidebar (always listed); bell sends OS notification [16]. | x or shift-backspace in the sidebar [16]. | Agent tool commands stay inside the thread (inferred). |
| Superset (docs: Paradev) | Yes: terminal daemon. Close window or quit: runs on; "Quit Paradev Completely" ends all [18]. Closing a terminal: "Terminal closed" toast with Undo 10 s, then ends [19]. Switching a pane to another session backgrounds the old one [21]. | A dropdown in each terminal pane header, "Terminal sessions" [20]. No count found. | Pick to show (jumps to it if already placed). Row: title, created time, Current / Attached / Detached, rename, remove ("Terminal removed") [20]. | No separation found. |
| Orca | Yes: daemon survives Cmd-Q, update, crash [22]. "Quit Completely..." ends all [22]. Option "Minimize to tray on close" [23]. | Status bar resource button with session count; the orphan count is computed only while its popover is open (code comment) [25]. Popover: "{count} orphan terminals" warning box; Cleanup tab "Orphan terminals" / "Running with no open tab" / "No orphan terminals" [24]. | "End all" (aria "End {count} terminals with no tab"), row "Go to terminal" / "End"; "Kill all sessions…"; Settings > Terminal > Manage sessions [24][26]. Row: title, process icon; details behind expand. | Rows carry agent ownership in data; an apart list not confirmed. |
| Paseo | Daemon option "Keep daemon running after quit" (prior). | Avoided: code adds a tab for every live standalone terminal that has none (inferred) [27]. | Close tab asks and ends (prior). | Agents are their own tabs. |
| herdr | Yes: detach or closing the window, "Everything keeps running" [28]. | Sidebar shows workspaces/panes [28]; no unplaced panes exist (inferred). | Run "herdr" again; "herdr session list / stop" [28]. | No. |
| cmux | No live processes by default; opt-in "cmux local-tmux" [29]. Says subagents become visible panes "instead of hidden background processes" [29]. | - | - | Shown as panes. |
| Crystal / Nimbalyst / Emdash | Close ends; Nimbalyst ends on quit; Emdash tmux option (prior). | - | - | - |
| opcode | Runs agents as separate processes [30]. | Source has a "Running Agents" modal and an "Active Claude Sessions" component; whether the shipped app shows them: unconfirmed [31]. | Kill call exists [31]. | - |
| Sculptor | README says nothing [32]. | not found | not found | not found |
| JetBrains | Closing a tab ends it, confirm. "saves tabs and sessions when you close the project or IDE" (restore, not running on) [33]. Hidden tool window keeps sessions: unverified. | none found | - | - |
| Windows Terminal | Preview setting "Continue running in the background" (compatibility.allowHeadless, default false): keeps running after last window closed [34]. Minimize to notification area hides the window from the taskbar [35]. | Tray icon: "Always display an icon in the notification area"; "Hide Terminal in the notification area when it is minimized" [35][36]. Quake window minimized without a binding: "you need to go into Task Manager to exit" [37]. | Tray icon menu contents: unverified. | - |
| tmux | Yes: detach (C-b d), session runs in background [38]. Ends on exit or kill-server; destroy-unattached option (default off: unverified). | Only at detach: "[detached (from session mysession)]" [38]. Nothing later unless you ask. | tmux ls: "1: 3 windows (created ...)" [38], "attached" field in formats [48]; tmux attach; tree mode C-b s; kill-server [38]. | - |
| GNU screen | Yes: detach; autodetach on hangup is on by default [39]. | none | screen -ls (detached / attached), screen -r, -wipe [39]. | - |
| zellij | Yes: on_force_close default "detach" [40]. | Optional welcome screen / session manager (Ctrl o + w) [41]. | list-sessions (ls), attach, kill-session, kill-all-sessions (asks); exited ones listed apart under EXITED [42][41]. | - |
| WezTerm mux | Yes: detach domain: "Detaching does not cause those panes to close" [43]. | none found | attach the domain again [43]. | - |
| iTerm2 | Yes: "Session > Bury Session"; also buries the tmux -CC gateway by default [44]. | Menu only, no count found. | "Session > Buried Sessions" lists them [44]. | - |
| Docker Desktop | Tray / menu bar icon exists [45]. Closing the dashboard leaves containers running: unverified. | Tray icon; Dashboard Containers list (unverified wording). | unverified | - |
| Windows tray | Apps live on as notification area icons; new icons go "to the overflow section ... by default" [46]. | Hidden behind the overflow arrow [46][47]. | Per-app icon menu (unverified). | - |

## Where they agree
- Closing a terminal you can see ends it, sometimes with a question or an Undo (prior; [19]).
- What runs on has a way back that lists it by name; nearly all offer a way to end it from there or by command.
- No product opened shows a notice at the next start saying "these are still running". Reattach is silent, or the person asks.
- Daemon apps for agents end everything only by a separately named act: "Quit Completely" [18][22].

## Where they split
1. Allow no unplaced terminal: every live one gets a tab or sidebar row. Paseo (inferred [27]), herdr, Zed Terminal Threads, cmux.
2. Allow it, and tell in view only while it exists: Codex (status line with count and the two commands), VS Code agent terminals ("N Hidden Terminals" + kill all). Orca is half: warning box with count and "End all", but only after opening the status bar popover.
3. Allow it, and list on request only: tmux, screen, zellij, WezTerm, iTerm2 buried, VS Code Detach/Attach, Claude /tasks, Superset dropdown.
Claude agent view sits between 1 and 3: a full screen of all of them, opened on request, with a short footer hint.

## Not found
Windsurf, Sculptor, Conductor (running unseen); Claude desktop on window close; Claude Code footer shell count and /tasks row fields; Docker close behaviour; JetBrains hidden tool window; tray menu contents of Windows Terminal; any age limit after which an unseen terminal is ended, other than VS Code reconnection grace [11], Claude agent view 1 h for finished sessions [2].

## Sources
[1] https://code.claude.com/docs/en/interactive-mode.md "Background Bash commands"
[2] https://code.claude.com/docs/en/agent-view.md
[3] https://code.claude.com/docs/en/commands.md
[4] https://code.claude.com/docs/en/desktop.md "Watch background tasks"
[5] https://learn.chatgpt.com/docs/developer-commands.md?surface=cli
[6] github openai/codex@cfbdbdc: codex-rs/tui/src/bottom_pane/unified_exec_footer.rs:53; tui/src/history_cell/exec.rs:156-160; core/src/session/handlers.rs:580
[7] microsoft/vscode@7af0df64: src/vs/workbench/contrib/terminal/browser/terminalTabsChatEntry.ts
[8] vscode: terminalContrib/chat/browser/terminalChatActions.ts:355-480; chat/browser/actions/chatAccessibilityHelp.ts:319
[9] vscode: terminal/browser/terminalActions.ts:1063-1110, 1493
[10] https://raw.githubusercontent.com/microsoft/vscode-docs/main/docs/terminal/advanced.md "Persistent sessions"
[11] vscode: platform/terminal/common/terminal.ts:908-912; platform/terminal/node/ptyService.ts:806-830, 1002; base/parts/ipc/common/ipc.net.ts:304-308
[12] https://forum.cursor.com/t/how-do-i-find-running-terminals/163335.md
[13] https://forum.cursor.com/t/agent-started-long-running-servers-vite-disappear-from-the-terminal-ui-aborting-the-agent-shell-orphans-the-process-ppid-1/171517.md
[14] https://docs.devin.ai/desktop/terminal.md[15] https://www.conductor.build/llms-full.txt (Big Terminal Mode; scripts reference)
[16] https://zed.dev/docs/ai/terminal-threads.md
[17] zed-industries/zed@a83ce67: crates/agent/src/tools/terminal_tool.rs:57, 767-796
[18] https://docs.paradev.com/keep-agents-running
[19] https://docs.paradev.com/terminal-integration "Close and Undo"
[20] superset-sh/superset@cb175299: apps/desktop/src/renderer/.../TerminalPane/components/TerminalSessionDropdown/TerminalSessionDropdown.tsx
[21] same file (markTerminalForBackground); renderer/lib/terminal/confirm-close-terminals.ts:54
[22] stablyai/orca@1e2420ca: docs/site/content/docs/model/session-restore.mdx
[23] orca docs/site/content/docs/settings.mdx:66
[24] orca src/renderer/src/components/status-bar/resources/popover/resource-usage-cleanup-panel.tsx; i18n/locales/en.json:30755-30800
[25] orca .../resources/use-resource-usage-derived-model.ts:228-231; popover/resource-usage-status-trigger.tsx
[26] orca .../resources/pty/ResourcePtyRow.tsx; docs/site/content/docs/terminal.mdx:165-171
[27] getpaseo/paseo@852df24: packages/app/src/stores/workspace-layout-actions.ts:2604 (addMissingEntityTabs); screens/workspace/sync/tab-sync.ts
[28] herdrdev/herdr@fc0f99a: distribution/agent-guide.md:9-61; docs/next/website/src/content/docs/session-state.mdx:19
[29] https://raw.githubusercontent.com/manaflow-ai/cmux/HEAD/README.md
[30] https://raw.githubusercontent.com/winfunc/opcode/HEAD/README.md
[31] winfunc/opcode@c24004d: src/components/AgentsModal.tsx:234; RunningClaudeSessions.tsx:102
[32] https://raw.githubusercontent.com/imbue-ai/sculptor/HEAD/README.md
[33] https://www.jetbrains.com/help/idea/terminal-emulator.html
[34] https://raw.githubusercontent.com/MicrosoftDocs/terminal/main/TerminalDocs/customize-settings/startup.md
[35] .../customize-settings/interaction.md "Minimize to notification area"
[36] microsoft/terminal main: src/cascadia/TerminalSettingsEditor/Resources/en-US/Resources.resw:869-872
[37] MicrosoftDocs .../tips-and-tricks.md "Quake mode"
[38] https://raw.githubusercontent.com/wiki/tmux/tmux/Getting-Started.md
[39] https://www.gnu.org/software/screen/manual/screen.html (partial download; covers the cited parts)
[40] https://raw.githubusercontent.com/zellij-org/zellij-org.github.io/main/docs/src/options.md
[41] https://zellij.dev/tutorials/session-management/ ; .../docs/src/session-resurrection.md
[42] .../docs/src/commands.md
[43] https://raw.githubusercontent.com/wez/wezterm/main/docs/config/lua/keyassignment/DetachDomain.md
[44] https://iterm2.com/documentation-buried-sessions.html ; /documentation-menu-items.html
[45] https://docs.docker.com/desktop/use-desktop/resource-saver/
[46] https://learn.microsoft.com/en-us/windows/win32/shell/notification-area
[47] https://support.microsoft.com/en-us/windows/experience/personalization/customize-the-taskbar-in-windows
[48] https://raw.githubusercontent.com/tmux/tmux/master/tmux.1

## One-line recommendation
Show a count in an always-visible place only while hidden terminals exist, opening a list with end and end-all (VS Code / Codex pattern); keep the context-menu entry as a second route.
