# ADR-0527: User keybindings live in shell/config/keybindings.json as one row per binding, the latest row wins and a null command unbinds

- Status: Accepted (2026-12-20, basis: user decision in conversation, recorded as S68 TRD §12 A2; shape and precedence TRD §3-1, §4-4)
- Related: ADR-0505 (decisions 2, 4, 5 and 10, which this gives a file shape) · `docs/process/S68-keybindings/trd.md` §3-1, §4-4, §12 A2 · `docs/research/keybinding-system-conventions-2026-12-13.md` D1, D2, D4, D12

## Context
ADR-0505 decision 10 puts user changes in a dedicated keybindings file holding only what the user changed, but does not fix where the file lives, its shape, how a default is removed, or which row wins when several match. The TRD recommended a row list next to `settings.json`; the user accepted it: 「ㅇㅇ 그럼 거기다 넣어. 다음」

## Decision
1. **Path** `<data root>/shell/config/keybindings.json`, next to `settings.json` (`DataLayout::shell_config_dir`). It holds only the user's rows, layered over the defaults, which are code.
2. **Shape** `{"$version":1,"bindings":[{key, command|null, area, args?}]}` — one row per binding. `area` absent = `global`; writes always spell it. `args` is a JSON object. `$version` lets an older app refuse to overwrite a newer file, as `settings.json` does; there is no migration or old-shape reader (ADR-0398).
3. **`command: null` unbinds**: in that area the key does nothing in the app and reaches the focused element, and outer areas' rows for it are not reached. The same row removes a default and lets the terminal claim a key.
4. **Latest first.** Walking the area chain, in each area the rows for the key are taken latest first — user rows after defaults, and within the user rows the later one in the file. The first row that applies decides: an unbind stops (key not consumed); a registered, permitted command whose `when` holds runs and consumes the key, exactly one command; an unknown command or a false `when` is skipped and the next older row, then the outer areas, are tried.
5. **One user row per (key, area) from app writes**, compared canonically (canonical key, area by its table spelling, omitted area as `global`); hand edits may hold more, and file order decides among them.
6. Unknown fields and rows the frontend cannot use stay in the file on every write.

## Rejected alternatives
- **Rows grouped by area (Zed's `[{context, bindings: {key: action}}]`, also Claude Code's blocks)** — VS Code and t3code use a flat array of `{key, command, when}` rules (research D12), and a row that carries its own area is the same object `keybindings.set` takes and `keybindings.list` answers, so precedence is plain file order. Grounds: review. weak — rejected directly by the user: the grouped shape was put to the user as the alternative to the recommended row list (S68 handoff of 2026-12-13, options "one row per binding" / "grouped by area (Zed)"), and the user chose the row list (quote in Context). Row lists are the easiest shape for an LLM to add or remove one row.
- **Keys inside `settings.json`** — already rejected by ADR-0505 (a setting is one string per fixed key; 6 of 9 checked apps use a dedicated file).

## Rationale
- File shapes per peer (research D12): VS Code `keybindings.json` array of `{key, command, when, args}`; t3code array of `{key, command, when}`; Claude Code `{ $schema, bindings: [...] }`.
- `null` unbind: Zed "you can use `null` as the action … A `null` binding follows the same precedence rules as normal actions" and it "disables all bindings that would match further up in the tree too"; Claude Code `"ctrl+s": null`; Windows Terminal `unbound` "will pass to the underlying terminal" (research D4, D9).
- Latest first: Zed "Precedence" (user bindings load after built-ins, the later definition wins at the same level); VS Code appends user rules after the defaults (research D2).
- Unknown command falls through: Claude Code "skips the binding and keeps any default binding".

## Consequences / invariants
- The file never holds defaults; resetting removes user rows so the default applies again.
- Order inside the file is meaningful only among rows with the same key and area.
- A row the frontend cannot use (unknown command or area, malformed key, human-only command) is kept and reported, never silently dropped (ADR-0505 consequences).
- An older app never overwrites a file with a newer `$version`.
- Open at the closing report (TRD B1): an unbind row both removes a default and keeps the key for the focused element, instead of VS Code's `-command` removal plus a separate send-to-terminal action.
