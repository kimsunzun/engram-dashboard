# ADR-0536: Default keymap rows list every key variant they accept

- Status: Accepted (2026-12-22, basis: S68 TRD B13, main's default, built in S68 U2 to U8; the user is asked to confirm at the S68 closing report) · partly replaced by ADR-0574 (decision 3, Ctrl+Shift+Enter in the chat box)
- Related: ADR-0505 (one keymap; decision 2, exactly one command per key) · ADR-0526 (areas) · ADR-0527 (unbind rows) · `docs/process/S68-keybindings/trd.md` §4-7, §9, B13 · Amended by ADR-0574 (decision 3, Ctrl+Shift+Enter in the chat box)

## Context
Before S68 each widget had its own key handler, and most of them looked only at the key and ignored modifiers: the chat sent on any Enter without Shift, a rename field committed on any Enter, popups closed on any Esc, a graph node reacted to Enter and Space with any modifier but Shift. In the keymap a row is one exact combination, so "any modifier" has no spelling, and every such handler had to be turned into rows.

## Decision
1. **A default row stands for one exact combination.** There is no wildcard for modifiers.
2. **The variants people press are listed as rows of their own** (for the chat: Enter, Ctrl+Enter, Alt+Enter, Meta+Enter; the full list is in the code that registers each area's defaults).
3. **A combination that is not listed does nothing in the app** and reaches the focused element: for example Ctrl+Shift+Enter in the chat, Alt+Enter on a graph node.

## Rejected alternatives
- Rows for every modifier combination the old handlers accepted — dropped: about 8 to 16 rows per key, most of them combinations nobody types, and each would show up in `keybindings.list` and could shadow a user's own binding (grounds: quantitative).
- A wildcard modifier in the key grammar — dropped: two rows could then match one key press in the same area, which breaks "the latest row for the key decides", and `set`, `reset` and the labels compare keys as exact strings (grounds: code).

## Rationale
Exact combinations keep one rule for resolution, for replacing rows and for the labels. They also leave the unlisted combinations free for the user to bind.

## Consequences / invariants
- A new default that should also work with a modifier needs its own row.
- The dropped variants are a behaviour change from before S68, recorded in the TRD and in each unit's commit.
- With a graph node focused, holding Space while scrolling zooms instead of panning, because the consumed Space no longer reaches React Flow.
