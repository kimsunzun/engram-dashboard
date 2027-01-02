# Where open plain terminals are listed, next to agents (collected 2027-01-02)

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

One collector, not reviewed. Docs, source, forum posts and two screenshots opened in this run; nothing installed or run. [n] = source. "inferred" = my reading. "not shown" = not in what I opened. "prior" = the two files named in the brief (not re-opened).

## Short answer
- No product opened puts a "Terminals" section under the agents inside the same tree.
- Nearest: Traycer (own Terminals panel, agents in other panels) and Cursor (Terminals side panel with "Agents" / "Workspace" groups).
- Where terminals and agents share one list (Zed, Warp, Intelligent Terminal, agent-deck), the icon tells them apart.

## Zed in detail
Two different places:
- Terminal panel (docked bottom by default, or left/right) and centre-pane terminal tabs [3]. Tabs in the panel; not listed in the Threads Sidebar (inferred: the sidebar reads only the Terminal Thread store [4][6]).
- Terminal Threads: opened from the Agent Panel new-thread menu with the entry "Terminal"; shown in the panel body and listed in the Threads Sidebar [1].

Sidebar behaviour:
- Mixed with agent threads: "Terminal Threads also appear as entries in the sidebar alongside agent threads, identified by a terminal icon" [2]. Grouped under a project header; terminals and threads sorted together by time, newest first (push_entries_by_display_time; terminals use created_at) [4].
- Row: terminal icon (replaced by a leading glyph of the terminal title when it has one), title, worktree label, relative time, notification mark [4]. Screenshot: "cloud — amp / 2m" and "retro-windows-site — zsh / 7m" with terminal icons, an agent thread between them with the Zed icon [8].
- Title: follows the running shell or process [1]; default is folder name plus process with arguments (terminal.rs title) [7]. No separate "running" dot for a terminal in render_terminal; bell while unfocused notifies [1][4].
- Click: switches to it [2][4]. Close: x on hover, tooltip "Close Terminal", or shift-backspace; closed, not archived, not in Thread History [1][4]. Right-click: only "Rename Title" [4]. Drag into a pane: not shown.
- All open Terminal Threads are listed (there is no hidden-only list). Folding: with the project group [4]. None: simply no rows (inferred).
- Zed's own purpose statement: "Use them when you want to run an agent CLI or TUI directly in Zed" [1]. So it is agent-styled by intent, though the default can be a plain shell (screenshot zsh row).
- Screenshot URL: https://images.zed.dev/blog/terminal-threads/running-threads.webp [8].

## Apps that show both

| Product | Apart or mixed | Words | Place | All or hidden only | Row | Click / close / other | None |
|---|---|---|---|---|---|---|---|
| Zed Threads Sidebar | mixed, terminal icon [2] | no section; menu word "Terminal" [1] | by time within project [4] | all Terminal Threads | icon, title, worktree, age, notified [4] | switch / x / rename | no rows (inferred) |
| Warp vertical tabs | mixed, one row per pane or tab [9]; plain terminal gets a neutral terminal glyph, agent gets brand icon + status badge [9][10] | "Terminal" as kind label [10]; + menu "Agent", "Terminal" [9] | tab order | all panes | title = last command, folder, branch; hover card [9] | focus / rename tab, drag pane between tab groups [9] | not shown |
| Intelligent Terminal 0.3 | mixed: "agent CLI sessions and terminals together in the same list" [11]; "the shell icon swaps for the agent's icon" [11] | "Recent agent sessions" (a collapsible list UNDER open tabs, agents only) [11] | that list under the tabs | all tabs, incl. headless ones while running [11] | two chosen metadata fields [11] | select; pin by right-click [11] | not shown |
| agent-deck (TUI) | mixed: Shell is one session type among the agents [12] | "Shell" [12] | same list | all sessions | not checked | not checked | not shown |
| Traycer | apart: own panel "Terminals" ("shells you run yourself"), icon at top of the task sidebar [13][14] | "Terminals", "New terminal" [13] | its own panel, not under agents | all, incl. those whose tab was closed: "the shell keeps running and stays in the panel" [13] | name = current folder + running program, unless renamed [13] | opens; drag onto canvas; right-click Rename, Copy ID, Close ("ends the shell without asking") [13] | not shown |
| Cursor Agents Window | apart from the chat list: Terminals side panel [15][16] | collapsible "Agents" header (agent terminals) [15]; "Workspace" (terminals for the same folder) [16] | inside the Terminals panel | intended all; bug: own terminals missing in multi-folder workspaces [15] | not shown | tab strip as fallback; no kill from there per a user [16] | panel stays, empty (seen as a bug) [15] |
| VS Code terminal view | apart: terminal tabs list right of the terminal view [17]; agent-run hidden ones behind one entry "N Hidden Terminals" (prior) | - | right of the terminal [17] | all in panel; hidden chat terminals via the entry | name, icon, color, group, status icon; description e.g. cwd folder [17][18] | show / kill (prior) | hidden entry gone at 0 (prior) |

## Terminals not rows in the agent side bar

| Product | What the side bar lists | Where the terminal is |
|---|---|---|
| T3 Code | threads; a terminal icon on a thread row only while processes run, label "{count} terminal processes running" [19] | drawer per thread (prior) |
| Superset | workspaces with an agents chip (more than one agent) [20] | panes; per-pane "Terminal sessions" dropdown (prior) |
| Orca | worktree cards with an agents list, no terminal rows in that component (inferred) [21] | tabs/panes (prior); orphan list in a status-bar popover (prior) |
| Paseo | projects and workspaces [22] | tabs in the workspace. A plugin EXAMPLE (not the product UI) adds a sidebar terminals view: row = title, click focuses, "Close terminal" kills, empty "No terminals" [23] |
| cmux | workspaces ("Sidebar entry") [24] | surfaces (tabs in a pane) [24] |
| herdr | agent states, rolled up per workspace [25] | panes |
| Claude desktop | "The sidebar lists your sessions" [26] | "terminal" pane of a session [26] |
| VS Code Agents window | agent sessions | "Terminal" in the session activity bar, in that session's folder [27] |
| Conductor | workspaces (inferred) [28] | Big Terminal Mode, center panel [28] |
| Vibe Kanban | not checked | collapsible "Terminal Section" in the details side bar: a terminal, not a list [29] |
| Codex app | sidebar terminals: not shown | in the thread (prior/search summary only: unverified) |
| opcode | README names no plain terminal [30] | - |
| JetBrains | no agent list checked | Terminal tool window tabs (prior) |

## Answers to Q3 / Q4
- All vs hidden only: every terminal list found is meant to list all open ones (Zed, Warp, IT, Traycer, Cursor, VS Code tabs). Hidden-only is VS Code's agent-terminal entry (prior).
- Hidden marked: none of the opened sources shows a mark for "not in any pane" in these lists (not shown). Superset's dropdown has Current / Attached / Detached (prior).
- Foldable: Cursor "Agents" header [15]; IT recent-agents list [11]; Zed project groups [4].
- Row content across products: title built from folder and/or program (Zed [7], Traycer [13], Warp [9]); age (Zed [4]); running dot: not for plain terminals in Zed or Warp code read; Agent Desk (tabs, not a side bar) has green running / idle / red exited [31].

## Counts
- Opened and having a terminal list or terminal rows beside agents: 7. Mixed with icon: 4 (Zed, Warp, IT, agent-deck). Apart: 3 (Traycer, Cursor, VS Code).
- "Terminals" section under the agents in one tree: 0.
- Terminals not listed as rows in the agent side bar: 10 (T3, Superset, Orca, Paseo, cmux, herdr, Claude desktop, VS Code Agents window, Conductor, Vibe Kanban; Vibe Kanban's side bar list not checked). Not settled: Codex app, opcode, JetBrains.

## Note on the user's idea
A terminals-only group under the agents would have no direct precedent found, but combines two that exist: Traycer's rule (own list, all shells, close ends) and Cursor's headed group. It keeps terminals from looking like agents better than Zed's mixed list.

## Sources
[1] https://zed.dev/docs/ai/terminal-threads (raw docs/src/ai/terminal-threads.md, zed@a2696d9)
[2] https://zed.dev/docs/ai/parallel-agents#threads-sidebar (parallel-agents.md)
[3] zed docs/src/terminal.md "Terminal Panel vs Center Terminal"
[4] zed crates/sidebar/src/sidebar.rs: render_terminal (l.6886), push_entries_by_display_time, close_terminal
[6] zed crates/agent_ui/src/terminal_thread_metadata_store.rs
[7] zed crates/terminal/src/terminal.rs:3098 (title)
[8] https://zed.dev/blog/terminal-threads ; image https://images.zed.dev/blog/terminal-threads/running-threads.webp
[9] https://docs.warp.dev/terminal/windows/vertical-tabs/
[10] warpdotdev/warp@d449749 app/src/workspace/view/vertical_tabs.rs (~l.3340-3365, 3696)
[11] https://devblogs.microsoft.com/commandline/?p=11802
[12] https://github.com/asheshgoplani/agent-deck (README tool table, hero alt text)
[13] https://docs.traycer.ai/panels/terminals.md
[14] https://docs.traycer.ai/panels.md "Sidebar panels"
[15] https://forum.cursor.com/t/terminal-tabs-dont-show-up-in-terminals-side-panel/178111
[16] https://forum.cursor.com/t/agent-window-beta-terminal-and-browser-tabs-are-not-visible-from-a-new-conversation/179665
[17] microsoft/vscode-docs docs/terminal/basics.md "The terminal tabs UI is on the right side of the terminal view..."
[18] https://code.visualstudio.com/docs/terminal/appearance
[19] pingdotgg/t3code@5d93b5d apps/web/src/components/sidebar/SidebarThreadRow.tsx
[20] superset-sh/superset@40560ab .../DashboardSidebarWorkspaceChips.tsx
[21] stablyai/orca@1168eb7 .../sidebar/workspace-card/activity/WorktreeCardAgents.tsx
[22] getpaseo/paseo public-docs/workspaces.md
[23] getpaseo/paseo plugin-examples/sidebar-views/client/terminals.tsx
[24] https://cmux.com/docs/concepts.md
[25] herdrdev/herdr distribution/agent-guide.md
[26] https://code.claude.com/docs/en/desktop.md
[27] microsoft/vscode-docs docs/agents/run/agents-window.md
[28] https://www.conductor.build/llms-full.txt (Big Terminal Mode)
[29] BloopAI/vibe-kanban docs/workspaces/interface.mdx:214-229
[30] https://raw.githubusercontent.com/winfunc/opcode/HEAD/README.md
[31] https://cdn.jsdelivr.net/npm/agent-desk@1.7.1/docs/guide/terminals.md
