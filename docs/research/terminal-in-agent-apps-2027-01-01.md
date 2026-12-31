# Plain terminals in apps that manage coding agents: apart from the agents, closing, restart, a failed agent

Status: record of 2027-01-01, one collector, not reviewed. Source read at the commits named below, nothing run. Used for `docs/process/S103-terminal-slot/`.

I compared 16 programs. Opening a plain terminal apart from the agents is normal, and closing one normally ends its program. Restoring terminals after a restart is also the norm: the pane comes back in 8 of the 10 agent apps I could classify. How much comes back differs widely.

Nothing was run; this is source and docs only. "Inferred" marks my reading of the code.

## Same kind (apps that manage several coding agents)

Letters for question 3:
- **a**: nothing comes back
- **b**: the pane comes back with a new shell in the same folder
- **c**: b plus the old text
- **d**: the program kept running and is attached again

| Program | 1. Plain terminal apart from agents? | 2. Closing it | 3. After quit and restart | 4. Agent program ends with an error |
|---|---|---|---|---|
| **Paseo** | Yes. "New terminal" is its own tab beside agent sessions [P1]. Claude and Codex can also run as terminal profiles [P2]. | Ends. **Always asks**: "Running processes in this terminal will stop." [P3] | **a** by default: quitting closes terminals [P4]. Option "Keep daemon running after quit" gives **d** [P5]. | A profile command runs directly, with no shell under it [P6]. On exit the screen is cleared [P7]. No restart found in the files read. |
| **Orca** | Partly. Both are terminal tabs; a plain shell gets no agent indicator [O1]. | Ends. Asks **only if something is running**; can be turned off [O2]. | **d** by default [O3]. After a reboot, layout and old text only. "Quit Completely" gives **a**. | Docs: a Restart chip appears on a clean exit or a crash [O1]. Code: a fresh start that fails untouched stays, with a "Terminal exited" card (Close / Restart); after user input the pane is removed [O4]. |
| **herdr** | No split. Every pane is a real terminal, and agents run in panes [H1]. | Ends (inferred). An ordinary pane closes at once; asks only for a tab's or workspace's last one [H2]. | **d** when you detach. After a server restart **b**; **c** is opt-in, off because output may hold secrets. Agents resume by default [H3]. | A resumed agent that exits **falls back to a shell** in the same pane [H4]. Otherwise the pane closes, except a Windows PowerShell case that also gets a new shell [H5]. |
| **T3 Code** | Yes. A terminal drawer per thread [T1]. | Ends and clears its history. **Always asks** by default; setting [T2]. | **c** (inferred): the server ends the processes, layout and history are stored, and history is read back on open [T3]. | Agents are not run in these terminals as far as I saw. A terminal whose process exits prints "Process exited" and closes [T4]. |
| **Superset** (docs now say "Paradev") | Partly. Agents run in terminals too; plain ones open with a shortcut [S1]. | Ends after a **10 s Undo**. Asks if a process is running [S1]. | **d** by default. "Quit Completely" ends all [S2]. | An unexpected death **resumes the agent automatically**; if that fails, "Failed to resume" with Retry [S3]. Otherwise the old text stays with "Press Enter to start a new shell" [S4]. |
| **Nimbalyst** | Yes. A bottom panel with its own tabs [N1]. | Ends, and its saved text is deleted. No question in the panel code [N2]. | **c**: terminals are ended on quit, then a new shell starts in the last folder with the old text [N3]. | claude runs directly, with **no shell under it** [N4]. The screen stays with "Process exited with code N" and Restart; an exit within 2 s restarts once by itself [N5]. |
| **Crystal** (superseded by Nimbalyst, inferred) | Yes. A separate panel type [C1]. | Ends. No question found in the tab bar [C2]. | Docs say **c** [C3]. The code looks like **b**: the text-restore function has no caller [C4]. | Not a terminal: reports "exited with error (exit code: N)" [C5]. |
| **Emdash** | Yes. A terminal drawer per task [E1]. | Ends. No question found in the drawer code [E2]. | **b** (inferred): the tab is stored in a database, old text is not kept. tmux option gives **d**, off by default [E3]. | Restarted once automatically after 0.5 s, then marked exited [E4]. |
| **Vibe Kanban** | Yes. A section in the side panel [V1]. | Connection closed and the session dropped; whether child programs die is not confirmed. No question [V2]. | **a**: tabs live in memory only [V2]. | Not checked. |
| **claude-squad** | Yes. One "terminal" tab per agent [Q1]. | No close of its own; it ends with the agent, and that asks [Q2]. | **d**, via tmux [Q3]. | The agent is the tmux session's own command, so no shell under it [Q4]. Screen after an error: not confirmed. |
| **Conductor** (closed source) | Yes. Terminal and chats are separate; "Big Terminal Mode" is experimental [D1]. | Not documented on the pages I read. | "Terminal sessions restore after restart" (Big Terminal Mode); b, c or d is not said [D1]. | Not documented there. |
| **Claude Code desktop** | Yes. The terminal is a pane beside chat, diff and browser, opened by a button or Ctrl+` [A1]. | Not documented. | Not documented. | Not documented. |

## Mainstream apps

| Program | 1. Apart from agents? | 2. Closing it | 3. After restart | 4. Program ends with an error |
|---|---|---|---|---|
| **VS Code** | Not checked | Ends. **No question** in the panel by default; asks only for terminals in the editor area with child processes [M1]. | **c** by default. A window reload is **d** [M2]. | The terminal closes, with a notice giving the exit code [M3]. |
| **Cursor** | Unverified | Unverified | Unverified. It is a VS Code fork, so probably the same (from memory). | Unverified |
| **Windows Terminal** | No agents | Ends. A single pane closes without a question; several panes or tabs ask [W1]. | **a** by default. Options restore layout, or layout and text [W2]. | On failure the pane stays: "[process exited with code N]", Ctrl+D closes, Enter restarts [W3]. |
| **Zed** | Both. A normal terminal panel, and "Terminal Threads" **listed in the agent sidebar** [Z1]. | Closed, not archived [Z1]. A question for plain shells: not confirmed. | **b** by default: folder and title only [Z2]. | claude is typed into a shell, so **the shell remains** [Z1]. |
| **JetBrains** | Tool window | Asks to confirm when a session is running [J1]. | Tabs, names, folder and shell history are saved [J1], so at least **b**. Old screen text is not mentioned. | Setting "Close session when it ends" [J2]. |
| **Warp** | Not checked | Quitting or closing a window with a running process asks [R1]. A single tab: not stated. | **c** by default (windows, tabs, panes, recent blocks); can be turned off [R2]. | Not checked. |

## What most do

**Closing (question 2)**
- The program ends in nearly every app I could check. None keeps it running in the background after the tab is closed.
- The question splits the agent apps:
  - Always ask: Paseo, T3 Code.
  - Ask only when something runs: Orca, Superset.
  - No question found: Nimbalyst, Crystal, Emdash, Vibe Kanban.
  - Only for the last pane: herdr.

**Restart (question 3), agent apps, default setting**

| Result | Count | Programs |
|---|---|---|
| d, still running | 4 | Orca, Superset, herdr, claude-squad |
| c, new shell and old text | 2 | Nimbalyst, T3 Code |
| b, new shell only | 2 | Emdash, Crystal |
| a, nothing | 2 | Paseo, Vibe Kanban |

- In the four d apps, the agents run in the same background terminals, so plain terminals survive as a side effect.
- Mainstream: VS Code and Warp do c, Zed does b, JetBrains at least b. Only Windows Terminal defaults to a.

**What this means for the user's view**
- "A terminal is not an agent, just a thing you open": supported by most. Exceptions are herdr, Zed's Terminal Threads, and partly Orca and Superset.
- "Closing it ends the program": supported.
- "Saving is not needed unless it is the norm": bringing back the pane is the norm. Saving the old text is not settled, and herdr keeps it off for privacy. Paseo is a large, active precedent for restoring nothing.
- "If claude fails, show cmd with the error": herdr is the closest precedent. The more common answer keeps the failed screen with a message and a Restart button (Orca, Nimbalyst, Windows Terminal).

## Could not find out
- Conductor and Claude Code desktop: closing, and errors. I read the Conductor docs and changelog pages, and the Claude desktop page.
- Cursor: its docs now redirect to docs.grok.com. The two terminal pages there cover only the agent running commands.
- Whether Paseo leaves an empty tab after a restart.

## Sources
Commits: paseo `3cf4ad27e`, orca `7bb8289fc`, t3code `8533afb87`, herdr `fc0f99a5c`, nimbalyst `954af3e17`, crystal `1e18e0bc9`, emdash `847cd5051`, superset `e5e4d9a16`, vibe-kanban `09576b3e6`, claude-squad `c8164c611`, vscode `23887b79a`, zed `a83ce6712`, microsoft/terminal `1d425d295`.

**Paseo** (getpaseo/paseo)
- P1 `public-docs/workspaces.md:28,78`
- P2 `packages/protocol/src/terminal-profiles.ts` (DEFAULT_TERMINAL_PROFILES)
- P3 `packages/app/src/workspace-tabs/close/internal/command.ts:540`, `packages/app/src/i18n/resources/en.ts:955`
- P4 `packages/desktop/src/daemon/daemon-manager.ts:524-535`, `packages/desktop/src/settings/desktop-settings.ts:46`
- P5 `en.ts:1857`, `docs/terminal.md` ("Terminals outlive the daemon")
- P6 `packages/server/src/terminal/terminal.ts:599,685`
- P7 `packages/app/src/components/terminal-pane.tsx:795`

**Orca** (stablyai/orca)
- O1 https://orca.dev/docs/model/agents-sessions
- O2 `src/renderer/src/components/terminal/tab-lifecycle/running-terminal-close-guard.ts:117-140`, `src/shared/settings/default-global-settings.ts:236`
- O3 https://orca.dev/docs/model/session-restore
- O4 `src/shared/workspace-layout/commands/exited-pane-retention.ts:21-38`, `src/renderer/src/components/terminal-pane/process-exit/TerminalProcessExitOverlay.tsx`

**herdr** (herdrdev/herdr)
- H1 `distribution/agent-guide.md:20`
- H2 `docs/next/website/src/content/docs/cli-reference.mdx:203`
- H3 `docs/next/website/src/content/docs/session-state.mdx:10-15,31-33,62,77`
- H4 `CHANGELOG.md:767`
- H5 `src/app/api.rs:560-599`

**T3 Code** (pingdotgg/t3code)
- T1 `docs/user/terminal.md`, `apps/web/src/components/ThreadTerminalDrawer.tsx`
- T2 `apps/web/src/lib/terminalCloseConfirm.ts:29-36`, `packages/contracts/src/settings.ts:543`
- T3 `apps/server/src/terminal/Manager.ts:4157-4223`, `apps/web/src/terminalUiStateStore.ts:836`
- T4 `ThreadTerminalDrawer.tsx:732-741,1644`

**Superset** (superset-sh/superset, under `apps/docs/content/docs/`)
- S1 `terminal-integration.mdx:14,21-39`
- S2 `keep-agents-running.mdx:8-20`
- S3 `agent-sessions.mdx:10-12`
- S4 `terminal-integration.mdx:23`, and `TerminalSessionEndedFooter.tsx:50` in `apps/desktop`

**Nimbalyst** (nimbalyst/nimbalyst, under `packages/electron/src/`)
- N1 `docs/FEATURE_INVENTORY.md:558-565` (repository root)
- N2 `renderer/components/TerminalBottomPanel/TerminalBottomPanel.tsx:196`, `main/ipc/TerminalHandlers.ts:631-644`
- N3 `main/ipc/TerminalHandlers.ts:732-743`, `main/services/TerminalSessionManager.ts:825-834`
- N4 `main/services/TerminalSessionManager.ts:1003-1010`
- N5 `renderer/components/Terminal/TerminalPanel.tsx:708-727,1092`

**Crystal** (stravu/crystal)
- C1 `docs/TOOL_PANEL_SYSTEM.md:31-34`
- C2 `main/src/ipc/panels.ts:83`, `frontend/src/components/panels/PanelTabBar.tsx`
- C3 `CLAUDE.md:84`
- C4 `main/src/services/terminalPanelManager.ts:291` (searched all .ts and .tsx for callers)
- C5 `main/src/services/panels/cli/AbstractCliManager.ts:787`

**Emdash** (generalaction/emdash)
- E1 `apps/emdash-desktop/src/core/features/terminals/browser/task-terminal/terminal-drawer-tab-bar.tsx:223`
- E2 the same file `:119-126`, `.../terminals/node/wire-controller.ts:207-234`
- E3 `.../terminals/api/browser/pty/pty.ts:16-21`, `agents/risky-areas/pty.md:56-65`, `.../projects/contributions/settings.ts:28`
- E4 `packages/core/src/runtimes/tui-agents/node/runtime/runtime.ts:88-89,1501-1586`

**Vibe Kanban** (BloopAI/vibe-kanban)
- V1 `docs/workspaces/interface.mdx:214-229`
- V2 `packages/web-core/src/shared/providers/TerminalProvider.tsx:158,210-242`, `crates/server/src/routes/terminal.rs:165`, `crates/local-deployment/src/pty.rs:209`

**claude-squad** (smtg-ai/claude-squad)
- Q1 `app/help.go:57`
- Q2 `app/app.go:700-715`
- Q3 `ui/terminal.go:154-156`, `app/app.go:346`
- Q4 `session/tmux/tmux.go:102`

**Docs pages for the other two agent apps**
- D1 https://www.conductor.build/docs/reference/big-terminal-mode, https://www.conductor.build/docs/reference/harnesses
- A1 https://code.claude.com/docs/en/desktop.md ("Arrange your workspace", "Run commands in the terminal")

**Mainstream**
- M1 vscode `src/vs/workbench/contrib/terminal/common/terminalConfiguration.ts:414-424`, `browser/terminalService.ts:442-456`
- M2 https://code.visualstudio.com/docs/terminal/advanced, `terminalConfiguration.ts:567-582`
- M3 vscode `browser/terminalInstance.ts:1801-1816,2957`
- W1 terminal `src/cascadia/TerminalApp/TerminalPage.cpp:2445-2484`, `TabManagement.cpp:826-829`
- W2 https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup, `src/cascadia/TerminalSettingsModel/TerminalSettingsSerializationHelpers.h:284-289`
- W3 `src/cascadia/TerminalApp/TerminalPaneContent.cpp:222-246`, `src/cascadia/TerminalConnection/Resources/en-US/Resources.resw:206-211`
- Z1 zed `docs/src/ai/terminal-threads.md:8,37,51,69`
- Z2 zed `crates/terminal_view/src/terminal_view.rs:1930-2004`, `assets/settings/default.json:178`
- J1 https://www.jetbrains.com/help/idea/terminal-emulator.html
- J2 https://www.jetbrains.com/help/idea/settings-tools-terminal.html
- R1 https://docs.warp.dev/terminal/more-features/quit-warning/
- R2 https://docs.warp.dev/terminal/sessions/session-restoration/
