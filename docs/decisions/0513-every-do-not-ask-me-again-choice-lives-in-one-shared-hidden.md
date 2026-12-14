# ADR-0513: Every 'Do not ask me again' choice lives in one shared hidden-confirmation list

- Status: Accepted (2026-12-14, basis: user 2026-12-14 「ㅇㅇ 공용화를 하면 되잖아. 한곳에 모은다는거잖아. 그리고 초기화는 옵션? 에 있는거고. 기존 저장되있는건 그냥 날리면 되고」)
- Related: ADR-0493 (the shared confirm dialog and the `confirm.hidden` set) · ADR-0456 (`app.confirmQuit`) · ADR-0398 (no migration before a feature ships) · Amends ADR-0493 (decision 3, the Quit confirmation joins confirm.hidden as app.quit) · Amends ADR-0456 (decisions 1 and 2, app.confirmQuit replaced by confirm.hidden)

## Context
Two stores held "do not ask me again" choices. ADR-0493 decision 3 made one shell settings key, `confirm.hidden`, the set of confirmation ids hidden by the shared `ConfirmDialog`, with one reset button in Settings › Agents › Confirmation dialogs. The tray Quit confirmation (ADR-0456 decisions 1 and 2) kept its own Choice setting, `app.confirmQuit`, written `false` when its "Don't ask again" check is ticked. So the reset button and its "None hidden" state did not cover the Quit confirmation. The user decided (quoted in the status line): put them in one shared place, the reset is the one in the settings, and drop what is already stored.

## Decision
1. **Every confirmation that offers "Do not ask me again" records its choice in the shell settings key `confirm.hidden` under its own stable id.** The tray Quit confirmation joins as `app.quit`; the separate `app.confirmQuit` setting is removed.
2. **Settings › Agents › Confirmation dialogs' reset button clears that one list**, so "None hidden" and the reset cover every confirmation by construction. The LLM does the same with `settings.reset confirm.hidden`.
3. **No migration** — a value stored under the old `app.confirmQuit` is ignored. The unshipped-format rule (ADR-0398) does not apply if it shipped; the user chose to drop it either way.

## Rejected alternatives
- Decision 1: keep the two stores and make the button clear both — a workaround that leaves two places for the next confirmation to choose from (weak; rejected directly by the user, quoted in the status line).

## Rationale
- User decision 2026-12-14 (quoted in the status line).
- One list means a new confirmation has one place to record its choice, and the reset and "None hidden" need no per-confirmation code (the rule of ADR-0493: one suppression store, one reset).
- Decision 3: no `v*` tag up to `v0.4.0` contains `app.confirmQuit` or `src-tauri/src/tray/quit.rs` (checked with `git grep` on 2026-12-14), so ADR-0398 would drop the old value anyway; the user's choice makes the outcome the same either way.

## Consequences / invariants
- No confirmation may keep its "do not ask me again" choice in its own setting or file; it adds its id to the `Kind::IdSet` list of `confirm.hidden` (ADR-0493).
- The tray Quit confirmation asks unless `app.quit` is in `confirm.hidden`; ticking its check adds `app.quit` to that set.
- `app.confirmQuit` is no longer a settings key; a value left under it is never read.
- Clearing `confirm.hidden` (the reset button or `settings.reset confirm.hidden`) brings back every hidden confirmation, the Quit confirmation included.
