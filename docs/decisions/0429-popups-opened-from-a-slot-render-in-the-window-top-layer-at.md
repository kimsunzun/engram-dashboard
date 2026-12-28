# ADR-0429: Popups opened from a slot render in the window top layer at full size, not inside the slot

- Status: Accepted (2026-11-27, basis: user 2026-11-27, S41 TRD §4.4) · partly replaced by ADR-0431 (capped at the window size and scrolls inside) · partly replaced by ADR-0566 (a popup opened inside a dialog)
- Related: ADR-0060 · Amended by ADR-0431 (capped at the window size and scrolls inside) · Amended by ADR-0566 (a popup opened inside a dialog)

## Context
Content inside a slot is sized to the slot. A popup opened from it (menu, tooltip, dialog, a later detail popup) should not be clipped by the slot. Today `SlotContextMenu` stays inside the slot and uses `position: fixed`, which an ancestor's CSS transform breaks (the note in `LayoutLeaf.tsx` and `ViewLayoutRenderer.tsx`); the Reference Graph's React Flow canvas moves with transforms.

## Decision
- Every popup opened from a slot renders in the window's top layer (a portal), at its natural size, kept on screen (flip / shift); a popup larger than the window is capped at the window size and scrolls inside. This applies to every slot (user 2026-11-27: inside a slot = slot size, a popup = full size).
- The rule is added to the frontend rules in `docs/reference/architecture.md`; the Reference Graph follows it from the start; existing popups are audited later with the plugin/slot topic.

## Rejected alternatives
- Keeping popups inside the slot with `position: fixed` — breaks under an ancestor transform (the existing code note) and is clipped where an ancestor sets overflow or containment.

## Rationale
- Radix UI and Floating UI render popovers through a portal with collision handling.

## Consequences / invariants
- No new popup is placed inside a slot's DOM subtree; a review that sees one points to this ADR.
