# ADR-0507: Approval questions have no question class; a tray-only launch takes questions on the OS dialog and opens no window

- Status: Accepted (2026-12-13, basis: user decision 2026-12-09 on PRD O22 (S37 Q16: 「os 팝업으로 가면 될듯」) + S37 PC-link follow-ups TRD §7 D3 and M7 (main: `QuestionClass` removed with the incoming card, ADR-0506))
- Related: Amends ADR-0468 (decision 4 question class) · ADR-0506 (incoming card removed) · ADR-0443 (UI phases, tray-only launch) · ADR-0447 (no-UI commands) · `crates/engram-dashboard-daemon/src/ask_user.rs` · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§2 · §7 D3 · M7 · Removal list) · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§7 Q16) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R13 · O22)

## Context
ADR-0468 decision 4 gave each approval question a class, `Any` or `AppOnly`, so that the incoming card (ADR-0466) showed on the app route only, never on the OS dialog. In the code the class served only that card: `approvals/text.rs` has three `Any` questions and one `AppOnly`, the incoming card's (TRD §2, read). ADR-0506 removes the incoming card. ADR-0468 also left open what happens on a tray-only launch — the app running with no UI built (ADR-0443) — where 「앱이 켜져있으면 앱안에 팝업」 collides with "no UI is built for a command" (ADR-0447; PRD-UI O22, held for the user).

## Decision
1. **No question class.** `QuestionClass` is removed entirely (enum, field, the dialog filter); every question takes the route of ADR-0468 decision 1. The app picker and the pacing of ADR-0468 decision 3 stay for agent and system questions.
2. **Tray-only launch** (app running, no UI built): questions go to the OS dialog, and no window is opened for them (PRD-UI O22, user 2026-12-09). This is ADR-0468 decision 1 as written (`Absent` and `Failed` report "not subscribed"), now decided rather than a default.
3. ADR-0468 decisions 1, 2 (as amended by ADR-0484), 3, 5 and 6 are unchanged.

## Rejected alternatives
- **Keep `QuestionClass` with `Any` only, for later use** — with the incoming card gone no question is `AppOnly`, so the class and the dialog filter would be dead code (TRD M7; `approvals/text.rs` — read). Grounds: code.
- **On a tray-only launch, build the UI and show the in-app popup when a question arrives** (PRD-UI O22 alternative) — rejected directly by the user (S37 Q16, quote in the status line). Bitwarden and KDE Connect show a standalone prompt without restoring the main window (survey 2026-12-09, product pages, not re-checked).

## Rationale
- The class existed for one question kind, which ADR-0506 removes (TRD §2: 3 `Any`, 1 `AppOnly` — read).
- User decision 2026-12-09 for the tray-only launch (quote in the status line).

## Consequences / invariants
- ADR-0468's open item "a tray-only launch uses the OS dialog by default (PRD O22, held for the user)" is closed by decision 2.
- A future question that must stay off the OS dialog needs a new decision; there is no class to reuse.
- Removed with it: `ask_user.rs` `QuestionClass` (enum, field, dialog filter, head paragraph), the four `class:` lines in `approvals/text.rs`, `ask_user/tests.rs` `app_only` and its two tests (TRD §7 removal list).
