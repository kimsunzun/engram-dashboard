# S72 — Tray test follow-ups

What the user's hand test of the tray (2026-12-20 – 12-24) turned up: the pointer on a held button, the first-hide notice text, a window that cannot be moved or minimized while a modal is open, the look of the connection band, shared window actions that live in the tray folder, missing logs, a Quit during the daemon start that no test covers, and the tray's OS differences that no code boundary holds.

- Canonical ADRs: ADR-0444 · ADR-0456 · ADR-0484 · ADR-0266 (platform boundary) · ADR-0540 · ADR-0541 · ADR-0542.
- Tracking: T-168 · T-174 · T-175.
- TRD files: `trd.md` — Implemented 2026-12-24.

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **What the tray folder held** (2026-12-23, redrawn 2026-12-24) - [tray-structure-before.html](tray-structure-before.html)
  - Problem: before finishing the hand test of the tray, the user asked for a short picture of its structure: 「구조도 간단하게 html 브리핑 보여줘봐.」
  - Shown: one structure, no alternatives: where the tray code sits, the path of a click, what each menu item does, and the state of the tests.
  - Changed on the way: the first version did not show the tray folder or what happens inside it (「니가 트레이 폴더가 따로있다는데 그런것도 없고 좀 구조설명이 이상한데?」), so the page was changed.
  - Outcome: it brought out that shared window actions lived in the tray folder: 「공용 커맨드? 그게 트레이에 있으면 안될것같은데.」 They were moved out in S72 (trd.md, U1). A question on the same day about missing per-system handling led to ADR-0541. The structure after the change is on tray-and-commands.
- **Where the tray and agent commands meet** (2026-12-24) - [tray-and-commands.html](tray-and-commands.html)
  - Problem: show where tray clicks and agent commands meet now that the shared actions had left the tray folder.
  - Shown: one structure, no alternatives: two entrances (tray, command), one set of shared functions, and a table pairing each tray item with its command.
  - Outcome: the user looked at it and asked whether splitting the tray into a module would be of use, then left that for later: 「ㅇㅇ 일단 나중에 얘기하자.」 The structure shown was merged the same day (S72, 88faf74b).
