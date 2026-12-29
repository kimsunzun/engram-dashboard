# S25 — preset library

Agent presets: a library folder of instructions, skills, settings and preset files, read, checked and resolved by the `asset-library` crate and plugged into the daemon as the manager's launch-material source. Every claude and codex agent launches with the built-in preset `built-in/default` (「기본」, shipped in `defaults\` — ADR-0515) unless it is detached. The server stage (library presets, mounts, file operations, the library · preset · agent-preset commands) has landed; the edition-1 screens (shared parts, library slot, preset editor, agent preset slot) are built rough and wait for the user's look (`trd.md` §5-4 13); the edition-2 screens come next.

- Canonical ADRs: ADR-0311 (crate edges) · ADR-0327 · ADR-0328 · ADR-0337 · ADR-0348 · ADR-0360 · ADR-0361 · ADR-0368 · ADR-0369 · ADR-0370 · ADR-0371 (index: `docs/decisions/README.md`).
- Tracking: T-104 · T-105 · T-106 · T-107 · T-109 · T-110 · T-111 · T-233 · T-234 · T-235 · T-236 · T-238 · T-239 · T-240 · T-241.

| File | What | Status |
|---|---|---|
| `prd.md` | PRD | see its status line |
| `trd.md` | parent TRD — one item per step; step status lives in the items | in progress |
| `trd-create-body.md` | step 20 — create and start as one body | landed |
| `trd-codex-translation.md` | step 6 — codex launch materials | landed |
| `trd-asset-library.md` | step 7 — the asset-library crate | Implemented |
| `trd-daemon-wiring.md` | step 8 — plug the real launch materials into the daemon | Implemented |
| `trd-library-edit.md` | step 9a — root, edits, create, relink | Implemented |
| `trd-library-commands.md` | step 10a — library, preset and agent-preset commands, help, priming | Implemented |
| `trd-old-priming-removal.md` | remove the old priming path and the settings fragment (closes `trd.md` §2-4 item 2 — ADR-0370) | Implemented |
| `trd-launch-skip-missing.md` | T-112 — a launch skips what is absent and blocks on what exists but cannot be read (ADR-0374 · ADR-0387) | Implemented |
| `trd-library-mounts.md` | step 21 — one virtual root of named mounts (ADR-0396 · ADR-0398) | Implemented |
| `trd-file-operations.md` | step 9b — file operations, per-mount trash, emptying by direct removal (ADR-0408 · ADR-0409) | Implemented |
| `trd-file-commands.md` | step 10b — file and trash commands, shell-only `library.emptyTrash` (ADR-0419) | Implemented |
| `trd-hook-components.md` | step 22 — hook components; codex per-run trust for the hooks Engram assembles (ADR-0420) | Implemented |
| `spec-brief.html` | Korean design-review page for the screen stage — what changed since October, the screens and the decisions behind them (canonical: PRD §5-3; made on request; the md files are canonical) | review done (2026-12-10, `805e1d68`) |
| `screen-decisions-log.md` | the screen decisions of 2026-12-05 … 12-10 (OD1–OD11 and the later screen choices) with the user's words — folded into PRD §5-3 and the TRD | record |
| `drift-audit-2026-11-30.md` | drift audit of the PRD / TRD against the code before the client stage | record |
| `briefing.html` · `trd-asset-library.html` | Korean explainers (made on request; the md files are canonical) — `briefing.html` is the October screen briefing, superseded by `spec-brief.html` | — |

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **Where a card with the whole text opens** (2026-12-09) - [full-body-card-placement.html](full-body-card-placement.html)
  - Problem: a detail card that shows a file's whole text is large; would it run out of its slot or be cut off? 「이게 궁금한게 오른쪽으로 나오면 슬롯 넘어서 나올것같기도 하고?」
  - Shown: five scenes of one card: library slot in a wide and a narrow window (inside the slot), agent preset slot opening right, flipped left, and inside when neither side has room.
  - Changed on the way: the first drawing aligned the card with the pressed row, so it could come out short; redrawn the same day with a fixed full height that does not follow the row.
  - Outcome: the card takes the full height wherever the row is: 「누른쪽하고 위아래 상관없이 최산단에 보여주면 될듯?」; body last, reference lists collapsed above it. Held in the S25 PRD, SD16 and R29. The placement code became one shared part with options (SD14, R59).
- **How a selected row differs from the keyboard row** (2026-12-09) - [selection-focus-states.html](selection-focus-states.html)
  - Problem: how should a selected row differ from the row the keyboard is on? 「보통은 어떻게 차이가나는데?」
  - Shown: A = selection as a fill and keyboard position as an outline (VS Code) against B = outline only (the user's idea, close to VS Code's high-contrast theme).
  - Changed on the way: outline only was dropped; "keyboard here" and "selected and keyboard here" differed only by line thickness.
  - Outcome: A, in VS Code's values: subtle fill, 1px outline, very faint hover: 「그래 업계 평균으로해.」, confirmed the next day. Held in the S25 log. How a selection looks after the focus leaves was settled later as ui-rules R10.
- **How a skill's header block is shown** (2026-12-10) - [skill-frontmatter-display.html](skill-frontmatter-display.html)
  - Problem: a skill's description sits in the header block of its file, which a rendered view normally hides; the user asked to see it: 「예시 봐봐 UI를 봐야지 내가 알지.」
  - Shown: A = header as a small table (recommended), B = header as its raw text in a grey box, C = header hidden.
  - Outcome: B, against the recommendation: 「그냥 다른 룰하고 동일하게 파일을 그대로 보여주면 될것같은데?」 Held in the S25 PRD, SD33.
- **Whether a choice that would fail is blocked before it is picked** (2026-12-18) - [add-picker-cycle-dimming.html](add-picker-cycle-dimming.html)
  - Problem: in the "+" list of the preset editor, should a preset that would create a circular reference be blocked before it is picked?
  - Shown: as built (it can be picked, then an error appears; recommended) against dimmed in the list from the start, with the reason.
  - Changed on the way: the recommendation was withdrawn after the user's question.
  - Outcome: blocked from the start: 「처음부터 막는게 좋지 않아? B를 누르게 하는 이유가 뭐야?」 The same rule covers conflicts and the "add selected" arrow. Held in ui-rules R8 and ADR-0524.
- **Whether a selection survives a press elsewhere** (2026-12-19) - [outside-press-selection.html](outside-press-selection.html)
  - Problem: does the row selected in the preset editor stay selected when the user presses somewhere else? The words alone were not clear: 「지금 어떤상황인지 이미지화가 안됨」
  - Shown: one scene in steps with two endings: selection kept (the new item lands under the chosen row) against selection cleared (it lands at the end).
  - Changed on the way: an excerpt of older figures came first and did not help; the step-by-step scene replaced it. The user still found the explanation hard to follow, and the question was then put in one plain sentence.
  - Outcome: the selection stays and is drawn paler while the focus is elsewhere: 「선택은 되있는데 다른 곳 선택하면 풀리는건 아니고 진한 하이라이트가 옅어지는거 아냐?」 Held in ui-rules R10.
