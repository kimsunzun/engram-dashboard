# Asking before "Stop agent", and how to tell that a terminal agent works (2026-12-28)

- **Status:** light survey, 1 research worker, no cross review. As passed on by the coordinating session, the user decided that chat asks only while a turn runs; terminal mode is open. Nothing else here is decided.
- **Date:** 2026-12-28. Every linked source was opened that day. Code links are pinned to the commit read unless marked. No app was started, so behaviour is read from source or official pages.
- **Our code:** `origin/master` `bf2274917`.
- **Marks:** "not checked" and "not documented" mean exactly that. "Inference" marks a reading that no source states. [S..] and [T..] point to the source list at the end.
- **Weaker readings:** S4, S24 and S25 were read through a page summarizer that quoted them, not as raw pages. Claims of the form "none found" rest on text search.

## Two different stops

- Ending a **turn** is our Esc. The agent stays.
- Our **"Stop agent"** ends the **process**. The conversation can be resumed; the running turn is lost.

Most "Stop" buttons in other products end a turn, so they compare with our Esc. For "Stop agent" the matching actions are closing a tab, killing a session or quitting. The tables below keep the two apart.

## Summary

1. **Ending a turn is not asked** in any agent app checked. One exception is known only from a user's report: Cursor's `Stop All` has a `Confirm` step. Claude Code's key that stops all subagents needs a second press.
2. **Ending the process of a working agent is usually asked.** cmux asks when the agent is mid-turn. orca asks when it finds running work or cannot tell. Superset asks when a foreground process runs. Conductor asks before closing a running chat tab. The main counter-example is Claude Code's agent view, where `Ctrl+X` and `claude stop` have no documented question.
3. **The text says what is lost or what still works,** and names the agent where it can.
4. **Red is split.** Where a Delete colour was read it is red. For ending work, Superset's confirm button is red, agent-deck's Close is yellow and VS Code uses its standard dialog.
5. **Most apps learn "working" from the agent's own hooks,** with the terminal title or screen text as the fallback. Claude Code and Codex now also report it in the terminal stream (OSC 7501), which needs no hook.
6. **On our side** the chat has the turn state in the daemon but not in the agent tree. Terminal mode has none. The launch code can already carry hooks for both CLIs; a route for their signal is missing.

## 1. Ending the process or closing its tab

| Product | Asks? When? Text | Colour | How hard |
|---|---|---|---|
| cmux [T1] | **Mid-turn only** (setting, on by default): "%@ is still working. This will close the current tab." with the agent's name. Can be turned off from the dialog. Other tabs ask if a process runs | Not checked | Not checked |
| orca [T2] | **If running work is found, or it cannot tell:** "Stop {agent} in “{name}”?" `Stop`, "Don't ask again" | Not checked | Not checked |
| Superset [T3] | If a foreground process runs; it does not look at the turn. "Don't ask again". If the check fails it closes without asking | Red confirm button | Not checked |
| Conductor [S10] | Quit and window close ask when agents run; closing a running chat tab asks. Text not published | Unknown | Unknown |
| Claude Code, agent view [S1] | `Ctrl+X` stops at once; a second press within 2 s deletes. `claude stop` and `/stop`: no prompt documented | Not documented | Not documented |
| Claude Code, `/exit` [S1][S2] | Only with some kinds of background work. "Background work is running": `Move to background and exit`, `Stay`; the changelog also names `Exit and stop tasks` | Not documented | – |
| Claude Desktop, archive [S4] | Asks about uncommitted changes (`Archive anyway`) | Not documented | – |
| Claude on the web, archive [S2] | "usually asks first" if a background task runs | – | – |
| Codex CLI, Ctrl+C on the local daemon [S6] | Only while a turn runs and the input is empty. "Task is still running": `Cancel task` / `Run in background` / `Exit` | Plain list | Turn interrupt |
| Codex CLI, close side chat [S7] | Only if something is lost: "This will stop the running turn and discard unsent input. Close “…”?" `Cancel` (preselected) / `Close` | Normal | – |
| Codex CLI, archive or delete [S5] | Always: "This stops any running work in this task and its child agents, then archives them…" | No red found | – |
| VS Code chat, close / reload / quit [S8] | Only while in progress: "A session is in progress. Are you sure you want to close the window?" / "The session will stop if you close the window." | Standard dialog | – |
| Cursor, quit [S11] | With agents running (`Close Anyway`) | Unknown | Unknown |
| Nimbalyst, quit [S12] | While streaming: "An AI session is currently running." / "If you quit now, the current AI response will be lost…" `Quit Anyway` / `Cancel` (default) | System dialog | Not checked |
| agent-deck [T4] | Always: "Close Session?" | Yellow; Delete is red | Ends the tmux session |
| claude-squad [S14] | Always: "[!] Kill session '…'?" y / n. This also deletes the instance | Red border | `tmux kill-session` |
| Crystal [S13] | Archive always asks | Amber | Windows: `taskkill /F /T`. Unix: TERM, 200 ms, KILL |
| herdr [T5] | Closing a workspace asks (on by default) | Not checked | Not checked |
| Warp [T6] | If a process runs: "You have 1 process running" | Not checked | – |
| ccmanager [T7] | On app exit it says how many sessions will be terminated. Closing one session: not checked | `Exit` is red | Not checked |
| Zed [S9] | No dialog call found in the agent panel, sidebar or terminal code | – | – |

### Apps that end any process

| Product | Asks? When? Text | Colour | Source |
|---|---|---|---|
| VS Code terminal | `confirmOnKill` default `editor`: panel terminals are **not** asked about. `confirmOnExit` default `never`. Asks only with child processes: "Do you want to terminate running processes?" `Terminate` | Standard warning dialog | S18 |
| Windows Terminal | Default `automatic` asks for a tab with several panes; it does not look at running commands. "Do you want to close this tab?" with "Don't ask me again" | Close is the default button; accent colour is inference | S19 |
| iTerm2 | Never / always / except listed jobs; code default never. "This tab is running %@." OK / Cancel | Not checked | S20 |
| WezTerm | Asks unless all processes are on the skip list (shells, tmux). "Really kill this pane?" | Stop-sign emoji | S21 |
| tmux | `x` and `&` always ask: "kill-pane #P? (y/n)" | – | S22 |
| Docker | CLI `stop`: SIGTERM, then SIGKILL (10 s on Linux). Desktop's Stop and Delete dialogs not found | Unknown | S23 |
| Chrome Task Manager | Ends the process at once | No red in the view file | S24 |

VS Code lists the shell's process tree. A single child on an ignore list (starship, oh-my-posh, bash and others) does not count. Its own setting text warns that detection is unreliable for Git Bash.

## 2. Ending a turn (our Esc)

| Product | Asks? | Colour of the button | How |
|---|---|---|---|
| Claude Code, all subagents [S3] | `Ctrl+X Ctrl+K`, "Press twice within 3 seconds to confirm" | – | – |
| Claude Desktop [S4] | No; interrupts "immediately" | Not documented | – |
| Codex CLI, agents overview [S5] | No; acts only on an active task | No red found | Turn interrupt |
| VS Code chat [S8] | No | Plain stop icon | Request cancel |
| Zed agent panel [S9] | No | **Red** (`TintColor::Error`) | Cancel |
| Cursor [S11] | `Stop All`, then `Confirm` (user report) | Unknown | Unknown |
| Nimbalyst [S12] | No | **Red** | Not checked |
| Crystal [S13] | No; Esc cancels at once | Codex panel red (its handler is a TODO) | – |
| Vibe Kanban [S15] | No. Delete always asks | Normal; Delete is destructive | Cancel, 5 s, then INT, TERM, KILL at 2 s steps (Unix) |
| goose desktop [S16] | No. Delete session asks | Grey; Delete is destructive | Not checked |
| opencode [S17] | TUI: Esc, then "again to interrupt". Desktop: whether Stop asks is not verified; Delete has a confirm text | Not checked | Session interrupt |

## 3. Colour and guidelines

- **Red for ending work:** Superset's confirm button, ccmanager's `Exit` and claude-squad's border. **Not red:** agent-deck (yellow), Codex (normal). Nimbalyst's session menu uses red for Delete only.
- **Apple, buttons** [S25]: the destructive role is for "an action that can result in data destruction", drawn in system red.
- **Apple, alerts** [S25]: no destructive style when the person deliberately chose the action (Empty Trash). Show an alert for an "uncommon destructive action that they can't undo". Repeating alerts can offer a suppression checkbox.
- **Microsoft** [S26]: confirm if the action has "significant consequences or cannot be easily undone". Frequent confirmations "have little value".
- **Material 3 and Fluent colour:** nothing readable found.
- **"Do not ask again":** a checkbox in orca, Superset, cmux and Windows Terminal; settings in VS Code, iTerm2 and WezTerm. None found in the other agent apps' stop or quit dialogs.

## 4. How apps tell that a terminal agent works

| App | Signal for working / waiting / idle | Installed how |
|---|---|---|
| cmux [T1] | Claude and Codex hooks. OSC 7501 settles a turn whose Stop never came, after 3 s | Claude: a wrapper adds `--settings`. Codex: `-c hooks.…` plus `--dangerously-bypass-hook-trust` |
| orca [T2] | Hooks first; OSC 7501 where hooks are silent; title glyphs | Hooks in the agent's own settings, posting to a local server |
| Superset [T3] | Claude and Codex hooks | Merged into `~/.claude/settings.json` and `~/.codex/hooks.json` |
| agent-deck [T4] | Claude hooks (fresh for 2 min), Codex notify, then title spinner and screen text | Claude `settings.json`; Codex `notify` |
| herdr [T5] | OSC 7501, title, screen rules. It **removed** its Claude and Codex turn hooks | Hooks only for the session id |
| Warp [T6] | A Claude plugin sends hook events as OSC 777; Codex uses OSC 9 notifications | Plugin; Codex config |
| ccmanager [T7] | Screen text only ("esc to interrupt", spinner words); idle after 1.5 s unchanged | Nothing |
| claude-squad [T8] | Screen changed since the last tick, plus one permission phrase | Nothing |
| happy [T9] | Watches Claude's network fetches | Its own launcher |
| Nimbalyst [T10] | Claude's PID status file | Nothing found |
| Zed, VS Code [T11] | No working state found: Zed uses title and bell; VS Code shows title and OSC 9;4 progress | – |

Vibe Kanban and Crystal showed no such detection in a text search. iTerm2 and WezTerm integrations were not checked.

**If the state is unknown** the apps split: orca asks, Superset closes.

## 5. What the CLIs emit

| | Claude Code [T12] | Codex [T13] |
|---|---|---|
| Turn start | `UserPromptSubmit` | `UserPromptSubmit` |
| Turn end | `Stop`; `StopFailure` on an API error | `Stop`; `notify` sends only `agent-turn-complete` |
| Esc | `Stop` does **not** fire. `Interrupt` does, since 2.1.335 | Separate `Interrupt` hook |
| Waiting | `PermissionRequest` at once; `Notification` after about 6 s | `PermissionRequest` |
| Background work | `Stop` carries `background_tasks` and `session_crons` (since 2.1.145) | No such field found |
| Title | Glyph changes between busy and idle [T2][T5] | Spinner while working; "Action Required" when blocked [T5] |
| OSC 7501 | Since 2.1.295, only if the terminal answers its probe [T2]. Background work counts as working since 2.1.326 | Sent without a probe |
| OSC 9;4 | Yes; a plugin that can be turned off since 2.1.333 | None found |
| Crash | No hook documented; only the process exit shows it (inference) | Same |

### Known failures

- **Lost turn end:** before `Interrupt` existed, Esc left the state stuck on "working". `Interrupt` also does not run while Claude is exiting, or on Ctrl+Enter [T12].
- **Turn without a prompt:** Claude can start one after a background task reports, with no `UserPromptSubmit`. agent-deck also listens to `PreToolUse` [T4].
- **`Stop` is not always the end:** background work may remain. A dev server never ends, so agent-deck counts background shells for only 3 minutes by default [T4].
- **Nested agents:** a `claude -p` inside a session fires the same globally installed hooks ([agent-deck #3617](https://github.com/asheshgoplani/agent-deck/issues/3617), as cited in T4; the issue itself was not opened).
- **Codex hooks:** untrusted ones are skipped ([codex-hook-trust-per-run](codex-hook-trust-per-run-2026-11-24.md)). herdr dropped its turn hooks over a startup warning (#5246, #5278 in its changelog) [T5].
- **Screen text:** it breaks when wording changes; herdr and agent-deck maintain long rule lists.

## 6. Our side

**Today.** Both menu items are red and act at once: `rowKill` "Stop" (`src/components/agent/AgentList.tsx:1278`) and `agent.kill` "Stop agent" (`src/commands/slotContentCommands.ts:205`). `ui-rules.md` R34 reserves red for something that "removes"; the comment in `AgentList.tsx` says "ends or removes". `ConfirmDialog` / `useConfirm` already support a confirm button that is not red and "Do not ask me again" (`hideId`).

### Can it tell that an agent works?

| Mode | Exists | Missing |
|---|---|---|
| Chat, turn running | Daemon: `TurnObservations` / `TurnObservation.in_turn` (`crates/engram-dashboard-agent/src/turn.rs`), used by mail. Client: `streaming` (`src/components/slot/RichSlot.tsx:348`), only in an open chat view | `AgentInfo` and `AgentStatus` carry no turn state, so the agent tree cannot know |
| Chat, background work after the turn | Nothing found | A signal. `busy.rs` also notes as unverified whether a nested Task's result looks like the parent's turn end |
| Terminal, claude / codex | Only `Running`, meaning the process is alive | Any turn signal; turn events come only from structured output |
| Plain shell | Job counts, `process_counts` (`crates/engram-dashboard-platform/src/group/windows.rs:220`), crate-private | A path to the UI and an ignore list. For claude / codex, helper processes would probably make a child count misleading (inference) |

### What could carry a terminal signal

**There already**

- **Claude launch** (`plugins/builtin-agent-harnesses/src/claude/launch.rs`, `terminal_launch`): can pass a per-agent `--settings` file. `materialize` already merges hook components into it, but writes it only when a preset has settings or hooks. `--mcp-config` goes in when mail is on.
- **Codex launch** (`plugins/builtin-agent-harnesses/src/codex/launch.rs`, `hook_assembly.rs`): can already pass `-c hooks.<Event>=…` with generated trust entries, including `Stop` and `Interrupt`.
- **Identity:** each agent has `ENGRAM_TOKEN` and `ENGRAM_CONTROL_URL`; the control server derives the agent from the Bearer token.
- **Destination:** `TurnObservations` holds "in turn", but terminal mode feeds it nothing.

**Missing**

- **A route:** `ControlRoute` (`crates/engram-dashboard-daemon/src/control/mcp_server.rs`) has send, messages, agent, commands, call and help. A `/control/hook` route and an `engram hook` command existed (ADR-0208). ADR-0216 removed them because Codex asked for approval again on every release. The trust entries of ADR-0420 may now avoid that (inference).
- **Stream parsing:** no title, progress or OSC 7501 reader was found in the daemon or in `TerminalSlot.tsx`. ADR-0217 removed the earlier PTY observer.
- **UI:** `AgentInfo` has no turn state.

**Two routes the evidence supports**

1. **Hooks.** Claude also supports `type: "http"` hooks with a header filled from an environment variable [T12], so it could post to our server without `engram.exe`. Codex would need a command (inference).
2. **OSC 7501 read from the PTY.** One parser covers both CLIs, but we must answer Claude's probe. Claude then drops its title glyph [T2][T12].

### A graceful stop

- **Chat:** `AcpLink::interrupt` already sends `session/cancel` (`crates/engram-dashboard-agent/src/acp/turn.rs`, `cancel`). A graceful stop would be cancel, a bounded wait, then today's kill. Today `shutdown` kills without cancelling.
- **Terminal:** `PtyTransport::interrupt` returns `Unsupported`. Nothing sends `/exit`.

Whether a decision record forbids it (the worker's reading):

- **ADR-0001:** no. It fixes `shutdown` before `join_pump`; a step before both is not addressed.
- **ADR-0019:** no, but the user-kill intent must be set before the graceful step, or a clean exit is recorded as the agent's own.
- **ADR-0083:** no. Every exit keeps the profile, so a stopped agent can be resumed. "This cannot be undone" fits Delete, not Stop.
- **ADR-0245:** yes for terminals. The app must not send Ctrl+C, and Esc was rejected because its meaning depends on the TUI's state. `/exit` is not named, but the same reasoning applies.

## 7. Not verified and not found

- **Whether OSC 7501 and the probe reply pass through Windows ConPTY in our setup.** Needs a measurement before route 2 is chosen.
- **Codex desktop app:** the docs page redirected to `learn.chatgpt.com/docs/features`; a text search there found nothing on stopping.
- **Cursor:** the official docs page tried (now redirecting to `docs.grok.com`) does not cover it; only forum posts do.
- **Conductor:** closed source, so no dialog text or colour.
- **Claude Code VS Code extension:** its [guide](https://code.claude.com/docs/en/vs-code-guide) says background subagents keep running when a turn is stopped (2.1.286 or later). It mentions no stop confirmation.
- **Docker Desktop:** the docs list the actions only.
- **Claude Code docs:** colours and kill signals for sessions are not described.

## Sources

| Tag | What | Link |
|---|---|---|
| S1 | Claude Code, agent view | https://code.claude.com/docs/en/agent-view |
| S2 | Claude Code changelog (2.1.317, 2.1.329, 2.1.334) | https://raw.githubusercontent.com/anthropics/claude-code/main/CHANGELOG.md |
| S3 | Claude Code, interactive mode | https://code.claude.com/docs/en/interactive-mode |
| S4 | Claude Desktop | https://code.claude.com/docs/en/desktop |
| S5 | openai/codex@8eb11e410 | [agents_overview_view.rs:1135](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/app/agents_overview_view.rs#L1135) · [agents_overview_actions.rs:335](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/app/agents_overview_actions.rs#L335) |
| S6 | openai/codex@8eb11e410 | [legacy.rs:100](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/app/input/legacy.rs#L100) |
| S7 | openai/codex@8eb11e410 | [sidebar_close.rs](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/app/sidebar_close.rs) |
| S8 | microsoft/vscode@97b635a82 | [chatLifecycle.ts](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/workbench/contrib/chat/electron-browser/chatLifecycle.ts) · [chatExecuteActions.ts:889](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/workbench/contrib/chat/browser/actions/chatExecuteActions.ts#L889) |
| S9 | zed-industries/zed@653d9b9fb | [thread_view.rs:7084](https://github.com/zed-industries/zed/blob/653d9b9fb/crates/agent_ui/src/conversation_view/thread_view.rs#L7084) |
| S10 | Conductor changelogs (lines 254 and 431 of the first) | [CHANGELOG.md](https://github.com/meltylabs/conductor-releases/blob/main/CHANGELOG.md) · https://www.conductor.build/changelog/page/1 (neither pinned) |
| S11 | Cursor forum | https://forum.cursor.com/t/164648 (staff reply) · https://forum.cursor.com/t/173463 (user report) |
| S12 | nimbalyst/nimbalyst@34f8263e8 | [index.ts:3448](https://github.com/nimbalyst/nimbalyst/blob/34f8263e8/packages/electron/src/main/index.ts#L3448) · [AIInput.tsx:1662](https://github.com/nimbalyst/nimbalyst/blob/34f8263e8/packages/electron/src/renderer/components/UnifiedAI/AIInput.tsx#L1662) · [SessionContextMenu.tsx:411](https://github.com/nimbalyst/nimbalyst/blob/34f8263e8/packages/electron/src/renderer/components/AgenticCoding/SessionContextMenu.tsx#L411) |
| S13 | stravu/crystal@1e18e0bc9 | [AbstractCliManager.ts:887](https://github.com/stravu/crystal/blob/1e18e0bc9/main/src/services/panels/cli/AbstractCliManager.ts#L887) · [SessionListItem.tsx:580](https://github.com/stravu/crystal/blob/1e18e0bc9/frontend/src/components/SessionListItem.tsx#L580) · [CodexInputPanel.tsx](https://github.com/stravu/crystal/blob/1e18e0bc9/frontend/src/components/panels/codex/CodexInputPanel.tsx) |
| S14 | smtg-ai/claude-squad@070eb9387 | [app.go:677](https://github.com/smtg-ai/claude-squad/blob/070eb9387/app/app.go#L677) · [confirmationOverlay.go](https://github.com/smtg-ai/claude-squad/blob/070eb9387/ui/overlay/confirmationOverlay.go) · [tmux.go:424](https://github.com/smtg-ai/claude-squad/blob/070eb9387/session/tmux/tmux.go#L424) |
| S15 | BloopAI/vibe-kanban@09576b3e6 | [container.rs:1394](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6/crates/local-deployment/src/container.rs#L1394) · [process.rs](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6/crates/utils/src/process.rs) · [SessionChatBox.tsx:434](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6/packages/ui/src/components/SessionChatBox.tsx#L434) |
| S16 | block/goose@250d77def | [ChatInput.tsx:1819](https://github.com/block/goose/blob/250d77def/ui/desktop/src/components/ChatInput.tsx#L1819) · [SessionListView.tsx:1101](https://github.com/block/goose/blob/250d77def/ui/desktop/src/components/sessions/SessionListView.tsx#L1101) |
| S17 | sst/opencode@e840ee3af | [index.tsx:171](https://github.com/sst/opencode/blob/e840ee3af/packages/tui/src/component/prompt/index.tsx#L171) · [en.json:1664](https://github.com/sst/opencode/blob/e840ee3af/packages/desktop/crates/opencode-i18n/locales/official/en.json#L1664) |
| S18 | microsoft/vscode@97b635a82 | [terminalConfiguration.ts:403](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/workbench/contrib/terminal/common/terminalConfiguration.ts#L403) · [terminalEditorInput.ts:98](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/workbench/contrib/terminal/browser/terminalEditorInput.ts#L98) · [childProcessMonitor.ts](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/platform/terminal/node/childProcessMonitor.ts) |
| S19 | microsoft/terminal@105bb39c9 | [TerminalPage.cpp:2470](https://github.com/microsoft/terminal/blob/105bb39c9/src/cascadia/TerminalApp/TerminalPage.cpp#L2470) · [TerminalPage.xaml:75](https://github.com/microsoft/terminal/blob/105bb39c9/src/cascadia/TerminalApp/TerminalPage.xaml#L75) · [defaults.json:27](https://github.com/microsoft/terminal/blob/105bb39c9/src/cascadia/TerminalSettingsModel/defaults.json#L27) |
| S20 | gnachman/iTerm2@7eacc6e43 | [PTYSession.m:3567](https://github.com/gnachman/iTerm2/blob/7eacc6e43/sources/PTYSession/PTYSession.m#L3567) · [PseudoTerminal.m:2964](https://github.com/gnachman/iTerm2/blob/7eacc6e43/sources/TerminalView/PseudoTerminal.m#L2964) · [iTermProfilePreferences.m:1265](https://github.com/gnachman/iTerm2/blob/7eacc6e43/sources/Settings/iTermProfilePreferences.m#L1265) |
| S21 | wez/wezterm@5bd1a6af0 | [localpane.rs:561](https://github.com/wez/wezterm/blob/5bd1a6af0/mux/src/localpane.rs#L561) · [confirm_close_pane.rs:15](https://github.com/wez/wezterm/blob/5bd1a6af0/wezterm-gui/src/overlay/confirm_close_pane.rs#L15) |
| S22 | tmux/tmux@6b2a8047c | [key-bindings.c:396](https://github.com/tmux/tmux/blob/6b2a8047c/key-bindings.c#L396) · [key-bindings.c:444](https://github.com/tmux/tmux/blob/6b2a8047c/key-bindings.c#L444) |
| S23 | Docker | https://docs.docker.com/reference/cli/docker/container/stop/ |
| S24 | Chromium, main (commit not pinned) | https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/ui/views/task_manager_view.cc |
| S25 | Apple HIG | https://developer.apple.com/design/human-interface-guidelines/buttons · https://developer.apple.com/design/human-interface-guidelines/alerts |
| S26 | Microsoft, Confirmations (written for Windows 7) | https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-confirm |
| T1 | manaflow-ai/cmux@f7c936a19 | [CMUXCLI+ClaudeHookSettings.swift](https://github.com/manaflow-ai/cmux/blob/f7c936a19/CLI/CMUXCLI%2BClaudeHookSettings.swift) · [agent-hooks.md:171](https://github.com/manaflow-ai/cmux/blob/f7c936a19/docs/agent-hooks.md#L171) · [Workspace+ProgramStatus.swift:201](https://github.com/manaflow-ai/cmux/blob/f7c936a19/Sources/Workspace%2BProgramStatus.swift#L201) · [Workspace.swift:14055](https://github.com/manaflow-ai/cmux/blob/f7c936a19/Sources/Workspace.swift#L14055) · [AppCatalogSection.swift:220](https://github.com/manaflow-ai/cmux/blob/f7c936a19/Packages/macOS/CmuxSettings/Sources/CmuxSettings/Keys/AppCatalogSection.swift#L220) |
| T2 | stablyai/orca@fe42c4734 | [agent-hooks/README.md](https://github.com/stablyai/orca/blob/fe42c4734/src/main/agent-hooks/README.md) · [running-terminal-close-guard.ts](https://github.com/stablyai/orca/blob/fe42c4734/src/renderer/src/components/terminal/tab-lifecycle/running-terminal-close-guard.ts) · [CloseTerminalDialog.tsx](https://github.com/stablyai/orca/blob/fe42c4734/src/renderer/src/components/terminal-pane/layout/close/CloseTerminalDialog.tsx). The README holds a live-tested OSC 7501 table dated 2026-12-24; it is the source for the probe facts |
| T3 | superset-sh/superset@0ea3cd6d7 | [agent-wrappers-claude-codex-opencode.ts](https://github.com/superset-sh/superset/blob/0ea3cd6d7/packages/agent-setup/src/agent-wrappers-claude-codex-opencode.ts) · [confirm-close-terminals.ts](https://github.com/superset-sh/superset/blob/0ea3cd6d7/apps/desktop/src/renderer/lib/terminal/confirm-close-terminals.ts) |
| T4 | asheshgoplani/agent-deck@e9e3325f1 | [status-detection.md](https://github.com/asheshgoplani/agent-deck/blob/e9e3325f1/docs/status-detection.md) · [claude-status-hooks.md](https://github.com/asheshgoplani/agent-deck/blob/e9e3325f1/docs/claude-status-hooks.md) · [confirm_dialog.go:736](https://github.com/asheshgoplani/agent-deck/blob/e9e3325f1/internal/ui/confirm_dialog.go#L736) |
| T5 | ogulcancelik/herdr@fc0f99a5c | [claude.toml](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/detect/manifests/claude.toml) · [codex.toml](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/detect/manifests/codex.toml) · [osc.rs:540](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/pane/osc.rs#L540) · [claude_settings.rs](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/integration/claude_settings.rs) · [model.rs:964](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/config/model.rs#L964) · [CHANGELOG.md](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/CHANGELOG.md) (0.9.5) |
| T6 | warpdotdev/warp@1ee63fe18 | [mod.rs](https://github.com/warpdotdev/warp/blob/1ee63fe18/app/src/terminal/cli_agent_sessions/event/mod.rs) · [mod.rs](https://github.com/warpdotdev/warp/blob/1ee63fe18/app/src/quit_warning/mod.rs) |
| T7 | kbwo/ccmanager@1cabb1614 | [claude.ts](https://github.com/kbwo/ccmanager/blob/1cabb1614/src/services/stateDetector/claude.ts) · [codex.ts](https://github.com/kbwo/ccmanager/blob/1cabb1614/src/services/stateDetector/codex.ts) · [App.tsx:1388](https://github.com/kbwo/ccmanager/blob/1cabb1614/src/components/App.tsx#L1388) |
| T8 | smtg-ai/claude-squad@070eb9387 | [tmux.go:246](https://github.com/smtg-ai/claude-squad/blob/070eb9387/session/tmux/tmux.go#L246) |
| T9 | slopus/happy@56ec55360 | [claudeLocal.ts:331](https://github.com/slopus/happy/blob/56ec55360/packages/happy-cli/src/claude/claudeLocal.ts#L331) |
| T10 | nimbalyst/nimbalyst@34f8263e8 | [sessionStopEventOrder.md](https://github.com/nimbalyst/nimbalyst/blob/34f8263e8/packages/electron/src/main/services/ai/sessionStopEventOrder.md) |
| T11 | zed@653d9b9fb, vscode@97b635a82 | [agent_panel.rs:2360](https://github.com/zed-industries/zed/blob/653d9b9fb/crates/agent_ui/src/agent_panel.rs#L2360) · [terminalConfiguration.ts:29](https://github.com/microsoft/vscode/blob/97b635a82/src/vs/workbench/contrib/terminal/common/terminalConfiguration.ts#L29) |
| T12 | Claude Code | https://code.claude.com/docs/en/hooks · https://code.claude.com/docs/en/terminal-config · https://raw.githubusercontent.com/anthropics/claude-code/main/CHANGELOG.md |
| T13 | openai/codex@8eb11e410 | [interrupt.rs](https://github.com/openai/codex/blob/8eb11e410/codex-rs/hooks/src/events/interrupt.rs) · [stop.rs](https://github.com/openai/codex/blob/8eb11e410/codex-rs/hooks/src/events/stop.rs) · [legacy_notify.rs](https://github.com/openai/codex/blob/8eb11e410/codex-rs/hooks/src/legacy_notify.rs) · [terminal_program_status.rs](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/terminal_program_status.rs) · [status_surfaces.rs:29](https://github.com/openai/codex/blob/8eb11e410/codex-rs/tui/src/chatwidget/status_surfaces.rs#L29) · [config.schema.json:6427](https://github.com/openai/codex/blob/8eb11e410/codex-rs/core/config.schema.json#L6427) |
