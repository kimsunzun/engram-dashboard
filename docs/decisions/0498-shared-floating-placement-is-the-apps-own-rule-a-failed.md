# ADR-0498: Shared floating placement is the app's own rule; a failed hidden-confirmation save shows in its dialog; unregistered key rows fall through

- Status: Accepted (2026-12-11, basis: main decisions in S25 step 13 ⓪ — TRD §2-4 hold 10 closed with its default; review findings) · partly replaced by ADR-0566 (clampMenuPosition and the usage popup)
- Related: ADR-0493 · ADR-0429 · ADR-0143 · ADR-0167 · ADR-0446 · ADR-0484 · Amended by ADR-0566 (clampMenuPosition and the usage popup)

## Context
S25 step 13 ⓪ built the shared parts the library and preset screens stand on (PRD R59 — one unit each with per-use options): `FloatingLayer` (ADR-0493 names it the one placement part), the shared `ConfirmDialog` with "Do not ask me again" over the shell's `confirm.hidden` set, and focus-gated keybinding rows for the preset editor. TRD §2-4 hold 10 left the engine under `FloatingLayer` open (the brief had assumed "the Radix positioning already in use", which the app does not have). Review raised that a failed "Do not ask me again" save was only logged. The keybinding table used to swallow a key whose command was not registered.

## Decision
1. **Placement engine = the app's own rule.** `src/components/ui/floatingPlacement.ts` (`placeFloating`) generalises the earlier `clampMenuPosition`: point, side and full-height anchors; preferred side, then the other side, then pushed inside the boundary (the margin is given up when the box fits only without it); a full-height box takes its area's top and height cut to the boundary. `clampMenuPosition` stays as the point case with the old results. No positioning dependency is added.
2. **A failed hidden-confirmation save shows in its dialog.** With "Do not ask me again" checked, confirm waits for the save; on failure the dialog stays open with an alert line and nothing is answered — the person can uncheck and confirm, retry, or cancel.
3. **A keybinding row whose command is not registered, or whose `when` is false, falls through** (no `preventDefault`), so rows can be bound ahead of the commands (the preset editor's Esc / Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y / Ctrl+S, registered in step 13 ③).

## Rejected alternatives
- `@floating-ui/react-dom` (the TRD's fallback) — a new dependency for what the existing rule already did for menus; the only new needs (side and full-height anchors, a boundary other than the window) fit in one small function with unit tests (grounds: code). weak — not shown to the user.
- `@radix-ui/react-popover` — not in the app; same reason (grounds: code). weak — not shown to the user.
- On a failed hidden-confirmation save, confirm anyway and show the failure on the window's band (`NoticeOverlay`) — the band has no way to push such a notice today (it stacks fixed notice components), so it needs a new per-window notice store; failure-reporting rule a puts the failure "at that spot" first, and the dialog is the spot (grounds: code, convention).
- Hand the failure to each caller (`onHideFailed`) — every caller would repeat the same handling (grounds: review).
- Keep swallowing a key whose command is missing — rows bound ahead of their commands would break Ctrl+Z in inputs and terminals (grounds: code).

## Rationale
Lead and cross-family review passed after three fix rounds (boundary clamp on both edges, full-height cap, submenu closing on resize, dialog lifecycle under React StrictMode, focus kept on a failed save). QA: full regression green; mutation on the flip fit check and the fall-through check both caught; live run — menus and graph tooltips stay inside the window and flip at edges, PC confirms hold their yes-button about 1 s with Cancel focused, editor rows fall through with focus outside the editor.

## Consequences / invariants
- Every floating box places through `placeFloating` (`FloatingLayer`); a new floating part must not bring its own rule. Not yet moved: the slot submenu (`flyoutPosition`), `UsageSlot` `placePopup`, the agent-tree row menu and `AgentMonitoringPicker`.
- A mistyped command id in the key table silently does nothing — the ids the editor registers are exported as `PRESET_EDITOR_COMMANDS`.
- The hidden-confirmation set is read and written whole; two windows adding an id at once can lose one.
