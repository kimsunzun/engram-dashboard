# ADR-0603: A plain terminal is a thing opened in a slot, not an agent, and only a close or its own exit ends it

- Status: Accepted (2027-01-01, basis: user decisions quoted below; survey of 16 programs; design review by two families; decisions 5, 6, 8 and 9 are Claude's)
- Related: ADR-0055 (exception: decision 7) · ADR-0184 (its open item on a pager: closed, nobody but a person types here) · ADR-0302 (decision 9: no numbers) · ADR-0398 · ADR-0555 · ADR-0597 · ADR-0604 · `docs/process/S103-terminal-slot/trd.md` · `docs/research/terminal-in-agent-apps-2027-01-01.md` · Amends ADR-0597 (decision 5)

## Context
cmd and PowerShell were launch kinds of an agent, so a plain terminal would have had a tree row, a name, mail and a resume. The user: 「터미널창이 에이전트 트리가 추가되는건 아니잖아. 그냥 슬롯에 띄울 수 있는 기능? 정도로 접근해야되지 않음?」 They approved the screens and the structure on a page (「ㅇㅋㅇㅋ 핸드오프해 쭉 작업하자.」, 2027-01-01).

## Decision
1. **PowerShell and Command Prompt are a content of a slot, as the usage view is.** No tree row, mail, preset, resume or "Monitor agent". claude and codex terminals stay agents.
2. Opened in an empty slot by New content ▸ Terminal, in the user's home. A normal end empties the slot, an end with an error leaves the screen and Enter starts it again. After a daemon restart the slot gets a new shell of the same kind in the folder it was opened in: 「그래 그냥 그렇게해.」
3. A question before closing, only while a program runs in the shell.
4. **It lives in the agent crate, in `terminal/`** (「ㅇㅇ 폴더로 분리해.」): a `TerminalManager` beside `AgentManager`, neither calls the other; both own a common `Session`.
5. **Only a word ends it, never silence:** `CloseTerminal` from who closed the slot, `terminal.close`, or its own exit. Hiding, quitting the app, a crash, an unreadable layout and a lost link end nothing. What nobody shows any more runs on and is found under "Open terminals".
6. A close ends it when no other slot shows it: the app's slots count always, a phone's while it is connected.
7. **A phone picks an open terminal, sees it and types into it** (「폰도 다 입력되게 해야지.」). **Agents open, close and list terminals but neither read nor type**: an exception to ADR-0055.
8. The copy keys work while a syllable is composed too, in every terminal, as the paste keys do (amends ADR-0597 decision 5; the user wants a terminal like the original).
9. `agent.newProgram` goes from the bus; it never shipped. `AgentLaunch::Program` stays as the launch tests use.

## Rejected alternatives
- **An agent without a tree row** — every rule for agents (mail, names, resume, status) would need an exception. Grounds: code.
- **A module of its own** — asked by the user (「옮기면 애매해지나?」): the shared session, output history and PTY code would have to move too. Shown to the user, who chose the folder.
- **Each client tells the set of terminals it shows, and what is in no set ends** (first design) — a default screen, an unreadable state file or a late message would have ended running programs. Grounds: design review.
- **Old text kept over a restart** — a password or key could stay in a file. Shown to the user.
- **A number to call it by** — a number is given anew and a late close hits the wrong one (ADR-0302 decision 9).

## Rationale
- 8 of 10 agent programs surveyed open a new shell in the same place after a restart; Windows Terminal is the original for what a terminal does (ADR-0597).

## Consequences / invariants
- The list of terminals holds every entry in every state: an id that is not in it is gone, and a slot may be emptied for it.
- An id that is in a view is never sent as closed.
- A new way of writing the layout must pass the function that notes closed terminals.
- Known limits: the folder reached by `cd` is not kept; work inside the shell itself (a loop) is not seen by the question; a pop-out closed by the system (Alt+F4) is not asked about.
