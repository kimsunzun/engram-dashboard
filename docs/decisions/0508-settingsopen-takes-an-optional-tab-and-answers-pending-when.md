# ADR-0508: settings.open takes an optional tab and answers pending when the reused window has not painted yet

- Status: Accepted (2026-12-13, basis: S37 batched questions 2026-12-09, Q10 (main) + as built in S37 PC-link UI U3 (`src-tauri/src/layout/apply.rs` `open_settings`, `layout/commands.rs` generation 30 — read) + S37 PC-link follow-ups TRD §7 "Known ADR edits") · partly replaced by ADR-0558 (decision 3 where no second window can open)
- Related: Amends ADR-0462 (decision 3 settings.open tab and answer) · ADR-0447 (no-UI refusals) · `src-tauri/src/layout/apply.rs` · `src-tauri/src/layout/commands.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§3-3 · §7 Q10 · U3) · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§7 Known ADR edits) · Amended by ADR-0558 (decision 3 where no second window can open)

## Context
ADR-0462 decision 3 writes the open action as `settings.open --tab <id>`: the tab is given, and a reused settings slot is set to it. U3 built `--tab` as optional, and the reuse path raises the slot's window through the same window control as `window.raise`, which does nothing to a window still waiting for its first paint (the first-paint gate shows it soon). ADR-0462 says neither; the TRD recorded both as an ADR-0462 decision 3 amendment to write (Q10).

## Decision
1. **`--tab` is optional.** Without it, a reused settings slot keeps the tab it shows; a new settings slot opens `pc_connection`. With it, behaviour is ADR-0462 decision 3 as written (an unknown id is `INVALID_ARGUMENT` listing the ids).
2. **The answer carries `pending`.** `pending` = true when the reused slot's window was before its first paint, so the raise did nothing and the window shows soon (as `window.raise` answers `pending`); always false for a new window. The ⚙ Tauri command and the bus command share the one apply function, as before.
3. The rest of ADR-0462 decision 3 is unchanged: the UI-built check comes first (no UI = refused, nothing changed, the answer names `window.showAll`), then reuse of the first settings slot found (main window first), else one new popout.

## Rejected alternatives
- **`--tab` required, as ADR-0462 decision 3 wrote it** — an open without a tab would always move a reused slot to the named tab; optional lets a reused slot keep the tab it shows. weak (main decision Q10, as built in U3; to be raised to the user).
- **An answer without `pending`** — the reuse path's raise does nothing for a window before its first paint (`window_ctl::Applied::pending`, `apply.rs` — read), so an answer without the flag would report a raise that did not happen; `window.raise` already reports the same case as `pending`. Grounds: code.

## Rationale
- Main decision Q10 (S37 batched questions, 2026-12-09) — not a user decision.
- The code is already built this way (`apply.rs` `open_settings` takes `Option<&str>`; the answer field in `layout/commands.rs` generation 30 — read); this ADR records it.

## Consequences / invariants
- Help text and callers treat `--tab` as optional and read `pending` as "shown soon", not as a failure.
- Agent commands that open settings without `--tab` never switch the tab of a slot a person is using.
