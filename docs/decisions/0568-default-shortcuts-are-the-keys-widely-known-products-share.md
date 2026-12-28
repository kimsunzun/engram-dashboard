# ADR-0568: Default shortcuts are the keys widely known products share, and a focused terminal keeps Ctrl+T and Ctrl+W

- Status: Accepted (2026-12-29, basis: user decisions in conversation, quoted below; decision 5 by the orchestrator on the review of the change)
- Related: ADR-0505 (the keymap these rows live in) · ADR-0526 (areas) · ADR-0527 (decision 3, the unbind row) · ADR-0535 (key labels) · ADR-0569 (where the focus is when a key comes) · `docs/research/shortcut-precedents-2026-12-28.md` · `docs/research/focus-zoom-fullscreen-2026-12-28.md` · `docs/process/S90-shell-refactor/README.md` "Item 8"

## Context
Common actions had almost no default key. The user asked for the usual ones 「그런것들 구글이나 마소 윈도우? 그런거 참고해서 기본 설정? 정도는 매칭시킬수 있잖아.」 and settled the rule 「어쨋든 단축키 다 등록하고 … 무조건 관례 기준으로 단축키 구성하면 될듯.」, then the bar for a convention: 「뭐든것은 오픈소스나 어디 대형 소프트웨어 사례가 있어야 진행하고 없으면 물어봐야될듯. 어디 구석에 있는 이름도 모르는 그런게 있다고 진행하지 말고」. The app holds terminals, whose programs use some of the same keys.

## Decision
1. **A default key needs a widely known product that does the same thing with it** (Windows, Chrome, Edge, VS Code, Windows Terminal and the like). Without one it gets no default and the user is asked. Split, pop out and stop agent have none.
2. **Everywhere (area `global`)**: Ctrl+T new tab, Ctrl+W close tab, Ctrl+Tab / Ctrl+Shift+Tab next / previous tab, Ctrl+1 to 8 the tab at that place, Ctrl+9 the last tab, Ctrl+, settings.
3. **In a focused terminal Ctrl+T and Ctrl+W go to the program** (unbind rows). Ctrl+Shift+T opens a tab there. Ctrl+Shift+W closes the focused slot, and the tab when it is its only slot.
4. **The app keeps the other keys of decision 2 in a terminal too.** Where products differ, VS Code decides, as the known app that shows terminals beside other content.
5. **What opens or closes a tab or slot runs once per press** (`Command.oncePerPress`): the repeats of a held key are taken and run nothing. Moving between tabs repeats.
6. A key asks what the click asks (unsaved drafts, unsent settings), through the same code. Closing a slot does not stop its agent.

## Rejected alternatives
- **Ctrl+Shift+W closes the whole tab** (first written in the S90 README) — no known product does it with several panes: Windows Terminal binds `closePane` and Konsole closes the session. Grounds: code.
- **Ctrl+1 to 9 go to the program in a terminal** (Windows Terminal, GNOME Terminal and Konsole use other keys for tabs) — VS Code lists its editor group keys in `DEFAULT_COMMANDS_TO_SKIP_SHELL`, and one key would do two things depending on the slot. Grounds: code.
- **Every repeat runs the command** (VS Code and Windows Terminal have no repeat check that was found) — a held Ctrl+W closes one tab after another and a closed tab cannot be reopened; Chromium's `kRepeatableCommandIds` leaves out new tab and close tab. Grounds: code.
- **The repeat check in the command's `when`** — a false `when` lets the key go on to outer areas (ADR-0527 decision 4). Grounds: code.

## Rationale
- 16 of the 17 keys settled for S90 item 8 do the same thing in several of the products checked; the seventeenth is the first rejected alternative.
- Keys were read in documentation and source, not tried in the products.

## Consequences / invariants
- A new default row names the product it follows in its comment or in the research report.
- A new `global` row reaches terminals: decide for each whether it needs a `terminal` unbind row.
- A new command that opens or closes something sets `oncePerPress`.
- Not checked when this was written: whether WebView2 takes any of these keys before the page.
- Settled and not built yet: F2 and Del in the agent tree; copy and paste in a terminal; F6; zoom; F11, which hides the tab bar as Windows Terminal does (user: 「그러면 확대하고 차이가 없잖아. 터미널 같이 하면 될것같은데」).
