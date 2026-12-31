# S103: a plain terminal is no agent but a thing opened in a slot

cmd and PowerShell leave the agents: no tree row, no mail, no preset, no resume. A slot shows one as it shows the usage view. claude and codex terminals stay agents. Decided by the user in talk on 2026-12-31 and 2027-01-01, nothing built yet; the first step of the work is the ADR for the decisions below, then `trd.md`.

- What the user saw and approved (「ㅇㅋㅇㅋ 핸드오프해 쭉 작업하자.」): `spec-brief.html` (Korean), the screens 1 to 6, the code structure and the order.
- Survey of 16 programs: `docs/research/terminal-in-agent-apps-2027-01-01.md`.

## Decided
1. **Open**: right click in an empty slot, New content, Terminal, then PowerShell or Command Prompt (one enum, one code; the program differs). It opens in the user's home folder.
2. **Menu and tree**: the menu of the slot has the slot's own entries only (split, pop out, empty, close); "Monitor agent" and "Stop agent" are not there; no row in the agent tree.
3. **Close**: closing or emptying the slot, its tab or its window ends the program in it. One question first, only while something runs in the shell. A slot moved or torn off keeps it. Hiding main to the tray is no close.
4. **`exit`**: a normal end leaves an empty slot; an end with an error leaves the screen.
5. **Restart**: with only the app closed the terminal goes on as it was; when the daemon ended (PC off, Quit) the same slot gets a new shell of the same kind in the same folder. Old text and the program are not kept.
6. **Phone**: it picks an open terminal, sees its past output and types into it. The terminal ends when the last slot that shows it closes.
7. **Agents (LLM)**: they open, close and list terminals. Reading the screen and typing are closed this time: an exception to ADR-0055 that needs its place in `llm-command-conventions.md`.
8. **Structure**: it stays in the agent crate, in a folder `terminal/` of its own, with a `TerminalManager` beside `AgentManager`; neither calls the other. What runs a program (id, epoch, folder, size, `OutputCore`, transport) is taken out of `AgentSession` as a common session that both hold as a member. That split comes first, with claude terminals and chats proven unchanged, before anything is put on it.
9. **Later, only prepared for**: a failed agent's slot turned into a terminal in that agent's folder. So `open` takes a folder. The feature itself is not built.

Names (`TerminalManager`, `Session`, `ShellKind`, `SlotContent::Terminal`) are working names.

## To settle in the TRD
- `agent.newProgram` and the `Program` launch: where existing cmd agents go. Check which `v*` tag shipped them (v0.4.0 is the last tag) before deciding on a migration (ADR-0398).
- How the daemon finds a session by id across the two managers; the wire messages (`WriteStdin`, `Subscribe`, `Resize`) carry `agent_id` today.
- PowerShell's own Ctrl+V: `useTerminalPaste.tsx` tells it by the agent's `Program` launch today.
- T-387 (1): Ctrl+C with text selected under a composed syllable interrupts; the original copies. The user wants terminals like the original.
- How "something runs in the shell" is told.
