# ADR-0431: A tooltip larger than the window is clipped and says what it left out; menus and dialogs still scroll

- 상태: 확정 (2026-11-29, 근거: TODO)

## 맥락
ADR-0429 says a popup larger than the window is capped at the window size and scrolls inside. A tooltip takes no pointer input (it must not catch the hover that opened it), so it cannot be scrolled; the Reference Graph's node tooltip can list many problems.

## 결정
- A tooltip larger than the window is clipped and says what it left out (the Reference Graph shows at most 8 problem lines, then "+N more"). It stays in the window top layer at its natural size otherwise (ADR-0429).
- Menus and dialogs, which take the pointer, keep ADR-0429's rule: capped at the window size, scrolling inside.

## 거부한 대안
- Making the tooltip take the pointer so it can scroll — it would catch the hover and flicker between node and tooltip, and a tooltip that needs scrolling is the wrong surface; a detail popup is the later answer (S41 TRD, decide after use).

## 근거
- S41 U4a code review (2026-11-29): a tooltip with pointer-events none declared scrolling it could never do.

## 영향 / 불변식
- The frontend rules in `docs/reference/architecture.md` carry both halves (tooltips clip, menus and dialogs scroll).
