# ADR-0456: Quit confirms the daemon stop with a don't-ask-again check, and the first user hide shows a tray notice once per data folder

- Status: Accepted (2026-12-06, basis: user decisions 2026-12-05 in `docs/process/S55-tray-followups/README.md` · S55 PRD+TRD review, deep) · partly replaced by ADR-0470 (decision 2, buttons Quit / Cancel) · partly replaced by ADR-0471 (decision 2, the title bar text) · partly replaced by ADR-0513 (decisions 1 and 2, app.confirmQuit replaced by confirm.hidden)
- Related: S55 TRD `docs/process/S55-tray-followups/trd.md` §7–§8 · ADR-0451 (Quit stays off the LLM surface) · ADR-0281 (tray boxes never block the main thread) · ADR-0446 (failure reporting by who started the action) · ADR-0266 (OS code in `platform`) · Amended by ADR-0470 (decision 2, buttons Quit / Cancel) · Amended by ADR-0471 (decision 2, the title bar text) · Amended by ADR-0513 (decisions 1 and 2, app.confirmQuit replaced by confirm.hidden)

## Context
Quit stops the daemon and every agent it runs (S53 PRD R13) without saying so. Hiding the windows leaves the app in the tray with no hint. The user decided (2026-12-05): Quit always tells that the daemon stops, with a "Don't ask again" check (「에이전트 상관없이 데몬이 종료된다고 알리고 다시보지 않기 하는게 더 심플하고 괜찮아 보이는데?」), persisted per data folder; the first hide shows one notice that the app keeps running in the tray, persisted per data folder as Signal (`shown-tray-notice`) and qBittorrent (`closeToTrayNotified`) do (「ㅇㅇ 같은 방식이면 그렇게하고」).

## Decision
1. New settings key `app.confirmQuit` (Choice "true"/"false", default "true"), LLM-visible through `settings.*` on purpose: with no settings screen it is how "ask again" is restored.
2. Quit with the setting on opens a confirmation (title "Quit Engram", heading "Quit Engram?", body "The daemon and every agent it runs will stop too.", buttons Quit / Cancel, check "Don't ask again"; Korean texts in `ui_text`). It runs on its own thread, never on the main thread; a second Quit click while it is open is ignored. Confirm → if checked, write `app.confirmQuit=false` (a write failure is logged and does not stop the quit) → the existing `quit_in_order` on the main thread. Cancel → nothing; the check is not saved.
3. The dialog is a `platform` confirm-with-opt-out: Windows = `TaskDialogIndirect` with a verification check, no owner window, brought to the foreground, looked up at run time (`comctl32` + `GetProcAddress`), never imported statically. Lookup failure or other OSes = `Unsupported`, and the shell falls back to a plain OK/Cancel box through the dialog plugin (no check).
4. Quit stays off the LLM surface (ADR-0451 unchanged).
5. Every hide carries its origin: `User` (title-bar eye-slash through the registry's `runAsHuman`, OS close of main, tray item) or `Command` (bus `window.hideAll`, in-page `run` / `__engramCmd`). Only a `User` hide that actually hid a window, with the flag not set, shows the notice; `Command` hides neither show nor set it.
6. The flag lives in `<data>/shell/state/notices.json` (`{ "trayHide": true }`), internal, not a setting; it is set before the notice is shown.
7. The notice is a non-blocking native information box through the dialog plugin (ADR-0281 pattern) — default pending the user's answer to TRD hold H1.

## Rejected alternatives
- Confirm only while agents run — rejected directly by the user (simpler to always confirm; the busy-agent signal does not reach the shell).
- Import `TaskDialogIndirect` statically — `platform` is linked by crates whose exes carry no comctl32 v6 manifest; they would die at load with 0xC0000139 (code: `src-tauri/build.rs`).
- Three plugin buttons (Quit / Quit and don't ask again / Cancel) — departs from the user's check-box decision; kept as TRD hold H6 (weak).
- The notice flag as a setting — it records what the app already showed, not a user preference (Signal and qBittorrent keep it internal) (weak).
- An OS toast for the notice — needs a notification channel the app does not have; kept as TRD hold H1 (weak).

## Rationale
User decisions above; OBS `ConfirmOnExit` and qBittorrent `confirmOnExit` keep the opt-out as a user setting; S55 PRD+TRD review (deep, five rounds) found the static-import and LLM-hide problems that shaped decisions 3 and 5.

## Consequences / invariants
- No code path may quit the app from an invoke or the bus (ADR-0451 test stays).
- A hide by a command must never show or consume the notice.
- The confirmation never blocks the main thread; the quit itself still runs `quit_in_order` on the main thread.
