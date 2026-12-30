# ADR-0468: Approval questions go to an in-app popup while the app's UI is built, else the OS dialog

- Status: Accepted (2026-12-07, basis: user decision 2026-12-07 (「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」) + S37 PC-link UI TRD draft 3.5 §7 D7 and M3, M14, M18, M27 + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0484 (decision 2) · partly replaced by ADR-0507 (decision 4 question class) · partly replaced by ADR-0549 (decision 2 answers and default of the popup) · partly replaced by ADR-0550 (decision 1 one-flag shape of PeerSubscribe) · partly replaced by ADR-0586 (decision 2 list on the page and decision 3 pace in the app)
- Related: Amends ADR-0410 (decision 1 route rule and the open-slot consequence) · ADR-0394 (decision 5 seam) · ADR-0467 (per-kind rate kept) · ADR-0466 (incoming cards app only) · ADR-0443 (UI phases, tray-only launch) · ADR-0447 · ADR-0429 (popups in the top layer) · `crates/engram-dashboard-daemon/src/ask_user.rs` · `src-tauri/src/ui_host.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§2 · §4-6 · §7 D7 · M3 · M14 · M18 · M27 · U4) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (§1 · R12 · R13 · AC20 · O17a · O22) · Amended by ADR-0484 (decision 2) · Amended by ADR-0507 (decision 4 question class) · Amended by ADR-0549 (decision 2 answers and default of the popup) · Amended by ADR-0550 (decision 1 one-flag shape of PeerSubscribe) · Amended by ADR-0586 (decision 2 list on the page and decision 3 pace in the app)

## Context
ADR-0410 decision 1 routes a question to the app while it is attached and has at least one PC list slot mounted; otherwise to the OS dialog. That slot is removed in this step (PRD R1), and draft 2's replacement — the PC connection tab open — was dropped by the user: 「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」 (PRD §1). ADR-0410 had rejected "the app attached at all" only because with no slot open the question had no place to be answered; the in-app popup now gives it one.

## Decision
1. **Route** = the app while its UI is built (the shell's `UiHost` phase `Built`, ADR-0443) — any window, shown, minimized or hidden to the tray; otherwise the OS dialog; where no OS dialog can show, a question waits until it expires (24 h). The shell's `PeerSubscribe { subscribed }` now means "UI built" (`Absent` and `Failed` = false), recomputed on a phase change and resent on reconnect; the layout no longer matters. The wire flag keeps its name and one-flag shape (TRD M14).
2. **In the app**: every question is listed at once in ① of any open PC connection tab; the one the seam shows carries `popup` and appears as the in-app popup — in the main window only, modal over main like the restore question, one at a time with "{n} more waiting", Deny the default, Allow and the third answer enabled 1 s after it appears, ✕ / Esc = Deny. It does not raise or restore the window (ADR-0410 decisions 2 and 3).
3. **One pacing for both routes, in the daemon seam**: one app slot, one per-kind clock shared with the OS dialog and charged at display. The app pick is its own scheduling path (its own task and rate timer), independent of `no_desktop`, dialog failures and the dialog worker; it never picks the question an OS dialog shows, and every release of the native dialog slot wakes it. A new seam callback, signal-only, rings the change signal when the app-shown question changes.
4. **Question class**: `Any` or `AppOnly`; `incoming` is `AppOnly` — shown on the app route, never on the OS dialog (ADR-0466).
5. **On app quit** the question shown in the app reaches the OS dialog when its kind's clock allows — up to 60 s after the app showed it (accepted).
6. ADR-0410 decisions 2, 3 and 4 are unchanged.

## Rejected alternatives
- **Keep ADR-0410's route (a PC list slot mounted)** — the slot no longer exists (PRD R1). Rejected directly by the user: 「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」.
- **The PC connection tab open as the route** (draft 2) — rejected directly by the user (same quote; PRD §1 "This replaces 'the PC list slot / PC connection tab is open' as the route").
- **Questions in ① only, no popup** — with no PC connection tab open the question would have no place to be answered, the reason ADR-0410 narrowed the route to an open slot. weak (implied by ADR-0410; to be raised to the user).
- **An unpaced popup (every question at once)** — with the deny cooldown gone the per-kind rate is the only backstop against an agent that spawns agents (ADR-0467, ADR-0394). Grounds: review (ADR-0394).
- **Closing the popup without answering, leaving the question in ①** — the user's "X = deny" (TRD M3), as on the OS dialog. Rejected directly by the user.

## Rationale
- User decision 2026-12-07 (quote in the status line).
- The UI phase already exists in the shell (`ui_host.rs` `UiPhase` — read), so the route needs no slot or visibility report.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- ADR-0410's consequence line now reads: any app with its UI built — hidden, minimized or tray-hidden included — keeps every question off the OS dialog for as long as it runs. This still fails safe: an unanswered question changes no trust and requests expire (ADR-0394 decision 4).
- The popup blocks the main window until answered; other windows stay usable (PRD §6).
- Open, not decided here: a tray-only launch (app running with no UI built) uses the OS dialog by default (PRD O22, held for the user).
