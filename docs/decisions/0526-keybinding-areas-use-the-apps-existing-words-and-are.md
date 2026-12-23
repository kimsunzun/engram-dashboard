# ADR-0526: Keybinding areas use the app's existing words and are resolved from DOM focus, deepest first, with text inputs deeper than their owner

- Status: Accepted (2026-12-20, basis: user decision in conversation, recorded as S68 TRD §12 A3; chain rules TRD §4-1, §4-2, C5, C25) · partly replaced by ADR-0538 (decision 1, two more area values)
- Related: ADR-0505 (decisions 1 to 3, the area model this names) · `docs/process/S68-keybindings/trd.md` §4-1, §4-2, §12 A3 · `docs/research/keybinding-system-conventions-2026-12-13.md` D2, D15 · Amended by ADR-0538 (decision 1, two more area values)

## Context
ADR-0505 makes a binding key + command + area and resolves a key from the deepest focused area outward, but leaves the area names and how the chain is found open. The names are what the LLM and a person type in `keybindings.set`, `list`, `reset` and in file rows, so they must be words the LLM already meets in this app. The research and TRD v5 recommended PascalCase context names as Zed and Claude Code spell them (`Global`, `TabBar`, `AgentTree`, …). The user chose the app's own words instead: 「일단 음.. 기존 명령접두어? 어쨋든 기존 명령걸 유지하는게 좋을듯.」

## Decision
1. **Area values are the app's existing words**: `global`, `tabbar`, `agentlist`, `slot`, `terminal`, `chat`, `referenceGraph`, `popup`, `textInput`, plus the composites `chat > textInput`, `tabbar > textInput` and `agentlist > textInput` (Zed's `Parent > Editor` form). `terminal` is a slot render mode value (`RENDER_MODES`); `chat`, `agentlist`, `referenceGraph` and `slot` are command-id prefixes; `global`, `tabbar`, `popup` and `textInput` are new words for areas the app had no word for. `popup` is distinct from the product's "Pop out" (`slot.popout`). The name `tabbar` (the tab commands use the `tab.` prefix) is pending a user decision.
2. **The chain comes from DOM focus.** From the keydown's target (the focused element), walk its ancestors and collect area markers deepest first, then `global`. DOM focus decides the area, not the shell's focused slot. Each area has one marker on its element (data attribute or existing selector); each marker carries a promise comment pointing at the area table.
3. **Text inputs are deeper than the area that holds them.** For a text input the chain is `<owner> > textInput → textInput → <owner> → …outer areas`, where owner is its nearest enclosing area other than `slot`; without an owner it is `textInput → slot → global`. Composites exist only for `chat`, `tabbar` and `agentlist`; for any other owner the chain is `textInput → <owner> → …`. So `textInput` editing-key rows beat every row of the enclosing area, and only `<owner> > textInput` rows (send, rename) sit at the input's depth.
4. **Area input is case-insensitive by the existing enum-word rule `matchDeclaredSpelling`**: exact match first, else a match ignoring letter case; nothing else is folded (no trimming, no spacing), and the value used is the table's spelling. Wherever rows are compared by area (`set` replacing a user row, the `area` filters of `list` and `reset`) the matched table spelling is compared, and an omitted area counts as `global`.

## Rejected alternatives
- **PascalCase context names as Zed and Claude Code spell them (`Global`, `TabBar`, `AgentTree`, …)** — the research and TRD v5 recommendation; this decision differs from it. Grounds: review. weak — rejected directly by the user (quote in Context).
- **Area from the shell's focused slot instead of DOM focus** — the focused slot does not say whether focus is in the slot's terminal, its chat box or a popup, and peers find the area with `closest()` on the focused element (paseo `focus-scope.ts`, orca `editable-target.ts`, t3code `terminalFocus.ts`). Grounds: code, review.
- **A text input at the same depth as its owner** — then an owner row (an `agentlist` row on `delete`, a `chat` row on `ctrl+a`) would fire while typing in that owner's input. Zed puts the `Editor` context below its parent and binds `AcpThread > Editor` `enter` at the editor's depth (`default-windows.json`). Grounds: review.
- **A new folding rule for area spelling (trim, spacing, other normalisation)** — the commands already have one enum-word rule; a second one would differ per argument. Grounds: code.

## Rationale
- The LLM already uses these words in command ids (`chat.toolGroup.setExpanded`, `agentlist.create`, `referenceGraph.show`, `slot.close`) and in `slot.renderMode.set`'s `mode`, so area names need no new vocabulary.
- Zed docs "Precedence": lower context nodes win; `X > Y` matches when an ancestor matches X and this layer matches Y.
- Research D15: paseo, orca and t3code all detect the area from the focused element's ancestors.
- `matchDeclaredSpelling` is the rule `slot.renderMode.set` already applies (TRD C25).

## Consequences / invariants
- The area table (TRD §4-1) is the single list of area values; `set`, `list`, `reset` and file loading validate against it, and an area not matched by `matchDeclaredSpelling` is an unknown area (`chat>textInput` without spaces is unknown).
- Every area element carries its marker; an area must not hang on a style class (the reference graph canvas gains a data marker, the usage popup gains the overlay marker).
- A new area is added to the table and the marker set together; composite areas exist only for the owners the table lists.
