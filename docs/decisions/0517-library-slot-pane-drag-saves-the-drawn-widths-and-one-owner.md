# ADR-0517: Library slot pane drag saves the drawn widths and one owner holds a pending New until its name settles

- Status: Accepted (2026-12-17, basis: main decision under the user's standing rule 「버그는 알아서 수정해」)
- Related: ADR-0428 (library slot) · ADR-0503 · ADR-0511 · docs/tracking.md T-216 (4) and (6)

## Context
T-216 (4): in a narrow library slot a pane drag saved the dragged pane's raw width and the other pane's saved width, while the drawn widths are re-fitted to the slot, so a pane could not be widened to a chosen width and the redraw jumped. T-216 (6): New followed by the inline rename raced other actions (New before the first status reply, navigating away during the create, an invalid name then Ctrl+F); two review rounds kept finding new cases when each was patched alone. The user's standing rule: bugs are fixed without asking.

## Decision
1. A pane drag saves exactly the widths drawn when the pointer is released (post-fit, with the drag limit floored so fractional slot widths save what is drawn); a drag back to its start writes nothing.
2. One owner (`nameFlow` in `LibraryListPane`) holds a pending New from the create request until its name settles, in phases creating · editing · renaming. A newer New, the list showing another folder, leaving the name field, or any non-modifier press or key during creating/renaming ends it; an ended flow keeps the created item but opens no field and takes nothing from something newer. A refused rename reopens the field only while its flow is alive, else it shows in the notice line.
3. An auto-repeated Enter never opens a row in the list.

## Rejected alternatives
- Keep the other pane's saved preference while the dragged pane is fitted (the earlier choice in the step-13 brief) — the redraw differs from what was released; a narrow slot cannot reach a chosen width (review, code).
- Fit with the dragged pane first — keeps the jump for the other pane; weak (no measurement).
- Patch each race case alone — two review rounds kept finding new cases (review).

## Rationale
What the user let go of is what they see after a reload. One owner per pending New makes every late reply a no-op once anything newer happened, instead of a case list.

## Consequences / invariants
- Trade-off: after a drag in a narrow slot, widening the slot does not restore the other pane's earlier width.
- `LibrarySlot.tsx` Panes onUp and `LibraryListPane.tsx` nameFlow carry anchors to this ADR.
