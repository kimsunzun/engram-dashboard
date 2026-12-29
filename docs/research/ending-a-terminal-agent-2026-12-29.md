# How do other apps end a terminal agent - do they type /exit?

- **Question (user, 2026-12-29):** instead of asking and killing, why not send "exit" into the terminal?
- **How:** source of 14 agent apps and of VS Code, Windows Terminal, iTerm2 and tmux, read at pinned commits; Conductor is closed source. One worker; two of the sources (Warp, agent-deck) opened again by main. Nothing was run. Whether each app asks first = `stop-confirmation-and-working-signal-2026-12-28.md`.

**Finding:** almost nobody types it. Apps signal the process or close its terminal, and ask before that. Only Warp types `/exit`, in its unattended runs, with a kill at the end; T3 Code types `exit` when its normal close fails. In none does a graceful exit replace the question.

| App | How it ends the agent |
|---|---|
| Warp, unattended runs | `/exit`, 1 s, Enter, 14 s, kill. If the agent waits for input: the kill at once, because "typed text would answer the open prompt" ([source](https://github.com/warpdotdev/warp/blob/37ef90c8f/app/src/ai/agent_sdk/driver/harness/exit_escalation.rs#L7)) |
| T3 Code | HUP and TERM, 1 s, KILL; Windows: node-pty kill ([source](https://github.com/pingdotgg/t3code/blob/ef56518ab/apps/server/src/terminal/Manager.ts#L2980)) |
| agent-deck, claude-squad | `tmux kill-session` ([source](https://github.com/asheshgoplani/agent-deck/blob/7e5d793c8/internal/tmux/tmux.go#L2161), [source](https://github.com/smtg-ai/claude-squad/blob/070eb9387/session/tmux/tmux.go#L434)) |
| cmux | closes the PTY; on app quit TERM, 2.5 s, KILL ([source](https://github.com/manaflow-ai/cmux/blob/80801f653/Sources/App/AgentQuitTerminationCoordinator.swift#L5)) |
| orca | PTY kill, forced after 5 s ([source](https://github.com/stablyai/orca/blob/09384e2ce/src/main/daemon/sessions/session-termination-controller.ts#L12)) |
| Superset | HUP to the tree, 1 s, KILL ([source](https://github.com/superset-sh/superset/blob/504fc2e13/packages/pty-daemon/src/Pty/Pty.ts#L16)) |
| Crystal | Windows `taskkill /F /T`; Unix TERM, then KILL ([source](https://github.com/stravu/crystal/blob/1e18e0bc9/main/src/services/panels/cli/AbstractCliManager.ts#L887)) |
| herdr | HUP, TERM, KILL, 250 ms each; Windows `TerminateProcess` ([source](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c/src/pane.rs#L1819)) |
| Paseo | PTY kill, 2 s, KILL; Windows the tree first ([source](https://github.com/getpaseo/paseo/blob/f9b230cbd/packages/server/src/terminal/terminal.ts#L1197)) |
| ccmanager, Nimbalyst, opencode desktop | `kill()` of the process or PTY |
| happy | TERM to the group |

## What goes wrong with typing it

- An open question takes the text as its answer (Warp's comment).
- With work running claude opens a dialog, "Background work is running", and goes on (measured, `claude-http-hooks-in-a-terminal-2026-12-29.md`).
- A draft in the input box is mixed in, or the command list picks another entry: agent-deck calls blind typing "unsafe" and types only into an empty box of an idle agent ([source](https://github.com/asheshgoplani/agent-deck/blob/7e5d793c8/internal/slashcmd/slashcmd.go#L1)).
- Codex takes `/exit` at once, in the middle of a turn too, without a question ([source](https://github.com/openai/codex/blob/cfbdbdcc4/codex-rs/tui/src/chatwidget/interaction.rs#L852)).

Not checked: codex `/exit` over ConPTY, background terminals of codex at exit.
