# ADR-0592: On a settings page a text that changes never moves the page, an entry that comes or goes may

- Status: Accepted (2026-12-30, basis: user 2026-12-30 on the S100 result page 「내가 얘기한건 텍스트가 길어지면 그냥 밑으로 내려야지 레이아웃을 왜 변경하냐고」, 「뭔가 항목이 추가되면 스크롤이 변경되는건 맞지. 텍스트가 한줄에서 두줄됐는데 스크롤이 바뀌는건 이상하잖아」)
- Related: Amends ADR-0586 (decision 9 on entries that come and go) · `docs/conventions/ui-rules.md` R31, R56, R57 · `docs/research/still-pages-and-active-pane-2026-12-30.md` 1

## Context
The user reported that the PC connection page grew and shrank when another PC connected or dropped, because a line of text came and went. Claude read the rule 「애초에 두줄이든 한줄이든 스크롤이 늘어나면 안되잖아」 as covering every change that comes by itself, and put the PCs and phones that ask behind one row with a dialog and the PCs nearby into a box of fixed height. The user meant texts only.

## Decision
1. **A text whose words change by itself never changes the page's length** (ADR-0586 decision 9 stands for texts): its texts share one cell as tall as the longest.
2. **An entry that comes or goes changes the length, and that is right.** PCs and phones that ask are lists on the page while there are any; PCs nearby is a list that grows.
3. The line that says a block stays an exception (ADR-0586 decision 1).

## Rejected alternatives
- **One row that is always there, with counts and a dialog** — built and shown; rejected directly by the user. No product was found with it.
- **PCs nearby in a box of fixed height with its own scroll** (ChromeOS's pairing dialog) — built and shown; rejected directly by the user.

## Rationale
- A new entry is something to see; a text that wraps is not.
- Syncthing and LocalSend let the page grow with devices that come.

## Consequences / invariants
- A new state text on a settings page goes into the cell of its place, never on a line of its own.
- The height check of the capture harness compares text states with the same entries only.
