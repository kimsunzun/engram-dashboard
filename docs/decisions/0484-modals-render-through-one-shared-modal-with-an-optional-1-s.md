# ADR-0484: Modals render through one shared Modal with an optional 1 s input guard, on for popups the user did not open

- Status: Accepted (2026-12-10, basis: user decision 2026-12-09 (「ㅇㅇ 입력 1초동안 무시하면 될것같긴한데 이것도 공용팝업 옵션? 같은 느낌으로 하면 될것같은데? 다른곳도 쓰이게」) + S59 PRD+TRD review passed (full, Claude + Codex, round 4) 2026-12-10) · partly replaced by ADR-0518 (the backdrop action in decisions 1 and 2) · partly replaced by ADR-0540 (how a press outside the box is blocked) · partly replaced by ADR-0547 (decision 2 when input is held and decision 3 per-button holds of the PC dialogs) · partly replaced by ADR-0580 (decision 1, app shortcuts paused except F11)
- Related: Amends ADR-0468 (decision 2) · ADR-0429 · ADR-0431 (top layer, window-size cap) · `docs/process/S59-shared-modal/trd.md` (D1–D5) · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§7 M3) · `src/components/ui/Modal.tsx` · `src/components/ui/modalStack.ts` · Amended by ADR-0518 (the backdrop action in decisions 1 and 2) · Amended by ADR-0540 (how a press outside the box is blocked) · Amended by ADR-0547 (decision 2 when input is held and decision 3 per-button holds of the PC dialogs) · Amended by ADR-0580 (decision 1, app shortcuts paused except F11)

## Context
Each modal was hand-rolled: the restore question, the PC tab dialogs and the approval popup each had their own portal, backdrop, focus, Tab trap and key handling. More popups are coming from other sessions. The approval popup also carried an "engage" rule (keys did nothing until a pointer press inside or a Tab after 1 s), which three review rounds kept finding new holes in and which no product surveyed uses. The user chose a plain 1 s input delay and asked for it as a shared option (quote in the status line).

## Decision
1. Every modal renders through `src/components/ui/Modal.tsx`: portal to body on the modal stack, dim backdrop, Tab trap skipping disabled controls, events kept from the slot beneath, app shortcuts paused, window-size cap with inner scroll, role and labelling props. Callers keep their own key handling (`onKeyDown` / `onEscape`), backdrop action, uncover focus (`onTopAgain`) and initial focus. Focus return on close stays with the host. Native mouse-down inside content is kept.
2. Option `guard` (default off): for 1000 ms after the modal mounts, the window gains focus, the page becomes visible, or the modal is on top again, button activation (pointer or keyboard), Esc and the backdrop action are dropped at the modal boundary; then they work. The guard moves no focus; `onAttention` fires after each rearm so the caller places focus.
3. The guard is on for popups the user did not open: the approval popup and the restore question. The PC confirm / add / edit dialogs keep their own per-button holds; the add dialog's re-hold on ID edits and box moves is removed (user 2026-12-09: 「추가팝업이 나왔다는건 사용자가 보고있다는 얘기니」).
4. Amends ADR-0468 decision 2: in the approval popup Deny, ✕ and Esc are held for the first second too (not only Allow and the third answer), and no layout-move hold applies. The engage rule (S37 TRD M3 as built) is removed.

## Rejected alternatives
- Keep the engage rule (pointer press or Tab before keys work) — review rounds 1–3 kept finding new paths around it, and no browser or OS prompt surveyed uses one. Grounds: review; survey 2026-12-09 (Firefox, Chromium sources). Rejected directly by the user.
- Guard on for every modal, PC dialogs included — would hold Cancel and the edit dialog where nothing was held before, and moving focus on window focus would pull the caret out of the add dialog's fields. Grounds: review (S59 design rounds 2–3, code).
- Keep a layout-move hold inside the guard (as Chromium's input protection does) — more state for a case the user judged unneeded (「심플하게」). weak; rejected directly by the user.
- Per-button opt-in for the guard — every button (including native ones in the restore question) would have to cooperate; one missed button is a hole. Grounds: review (code).

## Rationale
- Firefox holds dialog buttons for 1000 ms after showing (`security.dialog_enable_delay` = 1000, `modules/libpref/init/all.js`); permission doorhangers use 500 ms. No engage-first rule was found (survey 2026-12-09).
- The PC dialogs' modal behaviour was already shared in `PcModal`; growing it into one component removes three copies of portal / trap / stack code.

## Consequences / invariants
- A new modal uses `Modal` and adds no portal, stack, trap or shortcut code of its own; a review that sees one points here.
- A popup that appears without the user asking for it (a question from the daemon, a startup question) sets `guard`.
- If showing main from minimized or the tray delivers neither window focus nor visibility to the page before input, the shell sends an activation event that rearms the guard (S59 completion criterion).
