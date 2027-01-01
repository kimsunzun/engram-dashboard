# ADR-0592: A text that changes by itself never moves the page it is on, an entry that comes or goes may

- Status: Accepted (2026-12-30, basis: user 2026-12-30 on the S100 result page 「내가 얘기한건 텍스트가 길어지면 그냥 밑으로 내려야지 레이아웃을 왜 변경하냐고」, 「뭔가 항목이 추가되면 스크롤이 변경되는건 맞지. 텍스트가 한줄에서 두줄됐는데 스크롤이 바뀌는건 이상하잖아」; for the whole app 「그거 기준으로 앱 전체 적용하면 될듯. 구글 룰 잘 따르면 될것같아. 모르는거 있으면 물어보고.」) · partly replaced by ADR-0606 (decisions 1, 3 and 5 on texts that change by themselves)
- Related: Amends ADR-0586 (decision 9 on entries that come and go, and the dialog of those that ask in its rationale and consequences) · `docs/conventions/ui-rules.md` R31, R56, R57 · `docs/research/still-pages-and-active-pane-2026-12-30.md` 1 · web.dev, Optimize CLS (https://web.dev/articles/optimize-cls, last updated 2025-02-07, opened 2026-12-31) · Amended by ADR-0606 (decisions 1, 3 and 5 on texts that change by themselves)

## Context
The user reported that the PC connection page grew and shrank when another PC connected or dropped, because a line of text came and went. Claude read the rule 「애초에 두줄이든 한줄이든 스크롤이 늘어나면 안되잖아」 as covering every change that comes by itself, and put the PCs and phones that ask behind one row with a dialog and the PCs nearby into a box of fixed height. The user meant texts only.

## Decision
1. **A text whose words change by themselves never changes the length of the page it is on** (ADR-0586 decision 9 stands for texts): its texts share one cell as tall as the longest, and a long one wraps in it.
2. **An entry that comes or goes changes the length, and that is right.** PCs and phones that ask are lists on the page while there are any; PCs nearby is a list that grows.
3. The line that says a block stays an exception (ADR-0586 decision 1).
4. **What the person did may move the page:** the window's size, a detail opened, the outcome of a press.
5. **No layout is changed to keep this rule.**
6. **It holds for the whole app.** Chat and terminal are left out, since they grow by nature. Old screens are not swept: it applies from the next new or changed screen on. How far it goes in a case not named here is asked of the user.

## Rejected alternatives
- **One row that is always there, with counts and a dialog** — built and shown; rejected directly by the user. No product was found with it.
- **PCs nearby in a box of fixed height with its own scroll** (ChromeOS's pairing dialog) — built and shown; rejected directly by the user.

## Rationale
- A new entry is something to see; a text that wraps is not.
- Syncthing and LocalSend let the page grow with devices that come.
- web.dev: "layout shifts can be avoided by reserving the space" for content that comes late, and shifts "within 500 milliseconds of user input are not counted". It asks for the same room for whatever comes without an interaction, entries too; decision 2 departs from that by the user's word, and decision 4 has no time limit.

## Consequences / invariants
- On a new or changed screen a state text goes into the cell of its place (`src/components/ui/OneCellText.tsx`), never on a line of its own.
- Not built yet: the phone's own page (T-390).
- The height check of the capture harness compares text states with the same entries only.
