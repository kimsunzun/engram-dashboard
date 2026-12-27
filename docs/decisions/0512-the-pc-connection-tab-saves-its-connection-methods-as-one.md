# ADR-0512: The PC connection tab saves its connection methods as one card, applies the Name at once, asks before an in-page leave and keeps edits after a failed save

- Status: Accepted (2026-12-14, basis: user decisions 2026-12-10 「음? 추천으로하고」 (in-page leaves only), 2026-12-11 「그냥 3개 다 두는방향으로 하자.」 (three prompt buttons), 2026-12-12 「save discard가 좀더 명확하지 않아?」 (Save / Discard labels), 2026-12-14 「해당 탭에서 벗어나면 저장할거냐 나와야지」 (the leave prompt keeps Save) and 「save 실패해도 그냥 수정했던값 그대로 남으면 되는거 아님? 문제없으면 ㄱㄱ」 (edits stay after a failed save) + `docs/reference/settings-ui-conventions.md` + S37 PC-link follow-ups TRD draft 18 §4-1, §4-8, §7 D1, O14, O15, M26) · partly replaced by ADR-0548 (decisions 1 and 2 the card with Save and decision 3 for switches and decision 5 the leave prompt)
- Related: ADR-0484 (shared modal) · ADR-0056 (keep-alive tabs) · ADR-0460 · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§4-1 · §4-6 · §4-8 · §7 · U5 · U6) · `docs/process/S37-multi-daemon/prd-pc-link-followups.md` (R1 · R2a · R4 · R18 · R23 · O14 · O15) · `docs/research/settings-mixed-apply-scope-2026-12-11.md` · Amended by ADR-0548 (decisions 1 and 2 the card with Save and decision 3 for switches and decision 5 the leave prompt)

## Context
The PC connection tab mixed controls that act at once with fields that need a Save, and a leave could drop or apply edits without asking. Review rounds 4 – 13 found repeated gaps in how unsent and unanswered edits meet the state the daemon pushes.

## Decision
1. **One card with a batched Save.** The Connection methods block is one bordered card: the four methods as checkboxes, the relay URL, fixed port and lookup URL, with [Discard] [Save] inside it (settings-ui rules 2 – 5). The master switch and the Name apply at once (rule 1); every other action outside the card acts at once.
2. **Drafts live in the panel component** and go when it unmounts. A card field has a draft only while it differs from the latest pushed saved value; a push equal to it or the person's edit back ends it; a push with a different value never changes or drops it.
3. **Edits stay after a failed or unanswered Save** (O15, user): the card keeps its drafts with the refusal or no-answer line beside its buttons, both back on; the Name keeps its typed text with its line (after no answer also until a push shows its word). No PeerState revision counter.
4. **The Name** sends on Enter or blur only after typing since focus or since the last send, and only when its word differs from the latest pushed word.
5. **In-page leaves ask** (settings tab list, slot menu Close / Empty / Pop out, layout tab ✕, pop-out title-bar ✕): "Save changes?" with [Save] [Discard] [Cancel] (O14, user). [Save] first checks the panels being left for conflicting values (a conflict → nothing sent, the field is named), then saves each panel's checked patch one after another; [Cancel] stops saves not yet sent. A leave first waits for the panel's sends in flight ("Saving changes…", only [Cancel]); a refusal or no answer stops the leave, keeps the prompt open with the text and activates that panel's tab. Every other path (tray, Quit, OS close, tab drag, reload, agent or bus commands) discards drafts silently and applies nothing.
6. **A wait-scope run settles with its outcome and text** (`{ outcome, message?, label? }`, M26) so a stopped leave can show it.

## Rejected alternatives
- **[Discard] [Cancel] only in the leave prompt (Syncthing; research default 2026-12-10)** — fewer states, but the user decided the prompt must offer Save. rejected directly by the user.
- **Drop the edits after no answer and show the daemon's state** — simpler reconciliation, but contradicts settings-ui rule 6 and the user's decision. rejected directly by the user.
- **A PeerState revision counter returned by every write** — removes the ordering guesswork, but adds wire fields for a display-only issue (the daemon state is always correct; a brief stale value is accepted). Grounds: review (rounds 5 – 13).
- **A shell-wide close guard covering every path** — drew new must findings two rounds in a row (review r2 – r3); the user chose in-page leaves only. rejected directly by the user.
- **An "Edit…" dialog for the connection methods** — the user rejected the pattern. rejected directly by the user.

## Rationale
- Settings-ui rules (`docs/reference/settings-ui-conventions.md`) and the research reports cited in the TRD; KDE System Settings for the three-button prompt.
- PRD+TRD review passed for U5 – U6 on draft 18 (deep, rounds 9 – 13).

## Consequences / invariants
- A change made elsewhere to a field holding a pending draft stays hidden behind the draft and [Save] sends the draft over it (accepted, TRD §8).
- A Remove answered "removed for this run, not saved" does not stop an in-page leave; its warning is logged if the leave goes on (failure-reporting exception).
- New in-page leave controls must call the same `confirmLeave` seam; non-human paths never prompt.
