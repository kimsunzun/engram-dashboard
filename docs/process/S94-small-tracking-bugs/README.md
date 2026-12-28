# S94 — small bugs from the tracking list

Branch `v0.5.0/fix/small-tracking-bugs`, cut on 2026-12-29 from S93 (`v0.5.0/fix/terminal-replay`), because item 9 needs its `onReplaySize`.

User 2026-12-28: 「일단 버그든 뭐든 사례 없으면 나에게 물어보고 아니면 얘기하고 진행하면됨」, 「사례도 어디 구석탱이가 아니라 범용사례여야됨」.

## Scope

| # | Row | What | Basis |
|---|---|---|---|
| 1 | T-362 | a flaky test counts an endpoint's start too late | test only |
| 2 | T-318 | a late failure logs part of its message | the same function's rule for a success |
| 3 | T-338 (1) | a question to rename a PC shows an old name | the app's own system questions are replaced the same way (ADR-0552) |
| 4 | T-355 | the "Wait" row stays after claude wrote on its own | the adapter marks the end of each piece of work |
| 5 | T-340 (6) | a field with an error looks like any other in e-ink | error icon in front of the message: Microsoft Fluent, GitHub Primer, WCAG 1.4.1 |
| 6 | T-340 (8) | the mark of a blocked start stays after the preset was repaired | JetBrains run configurations check again by themselves |
| 7 | T-338 (2) | a new agent looks started before it is | the app's own "Starting…" cue (ADR-0550) |
| 8 | T-340 (4), part | see-through covers in e-ink | Windows contrast themes: solid surfaces, 2 px borders; ADR-0546 decision 8 |
| 9 | T-356 | the DOM-drawn terminal breaks and doubles lines | read from an xterm buffer, as VS Code and our own terminal slot do |

| 10 | — | tests that failed by themselves: `LeavePrompt` and four others started the real client, whose retries warn; a 5 s limit on tests that start git or read the repository (T-308) | the CI logs since 2026-11-03 (S93 README, 4) |
| 11 | T-273 | the focus after a pick in the monitoring picker (ADR-0577) | VS Code quick open, WAI-ARIA dialog pattern |
| 12 | — | a key still held does nothing where the focus went; found by the review of 11 | our own rule for Ctrl+W (ADR-0568) |

Not here: faded graph nodes have no known precedent (T-340 (4)) · T-28 needs a measurement with real agents and a decision.

## Result (2026-12-29)

QA in the release app at 0fa168c50: everything passed but item 6. Item 4 with a real claude (haiku): claude wrote by itself 27 s after its turn, the row stayed off. Item 9: 120 of 120 lines whole, once each. Item 11: Enter held for 1 s over a pick sent nothing to the terminal, 3 of 3.
- **Item 6 is half done:** after a repair and a library refresh the reason goes, the ⊘ stays, because a refused start is recorded as a failure by a user decision (ADR-0348). The user decides (T-340 (8)).
- What the reviews left: T-373. Not looked at with a real keyboard, a real OS folder dialog or on a real e-ink screen.
