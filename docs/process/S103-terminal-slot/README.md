# S103: a plain terminal is no agent but a thing opened in a slot

cmd and PowerShell leave the agents: no tree row, no mail, no preset, no resume. A slot shows one as it shows the usage view. claude and codex terminals stay agents. Decided by the user in talk on 2026-12-31 and 2027-01-01. Canonical: ADR-0603, ADR-0604. Built on `v0.5.0/feat/terminal-slot` (branched from `v0.5.0/feat/zoom-buttons`), reviewed and tested; not merged: the user looks at it first. Result page: `S103-terminal-slot/test-result.html` of the QA repository. Known limits: T-403.

- `trd.md`: reviewed, units 1 to 6; status in its head.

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

## Settled in the TRD, to be told to the user
- "The same folder" after a restart is the one the terminal was opened in, not the one reached by `cd`.
- A phone counts as a viewer only while it is connected (a locked one until its link ends); a terminal only a phone shows is gone after a daemon restart.
- A pop-out closed by the system (Alt+F4, taskbar) closes its terminals without the question, as it does with preset drafts.
- Window programs started from a terminal live on after it (ADR-0604).
- A terminal nobody shows any more runs on; "Open terminals…" in the menu brings it back.
- Work inside the shell itself (a loop) does not raise the question.
