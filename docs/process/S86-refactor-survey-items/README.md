# S86 — the refactoring items the 2026-12-27 survey found worth doing now

Six items from `../../refactoring/refactor-survey-2026-12-27.md` ("Do now"), none of which changes what the user sees (user 2026-12-27 「바로 할만한건 알아서 하고」).

| Item | Branch |
|---|---|
| N1 harness-word gate names places by symbol, not by line | `v0.5.0/refactor/small-cleanups` |
| N4 unused code, one unused crate dependency, four unused npm packages | same |
| N5 one rule for "this agent cannot be used now" in the three agent slots | same |
| N6 asset-library `trash.rs` writes through base `write_atomic` (T-214) | same |
| N2 agent `library_commands.rs` split by subject, one `plug` helper | own branch, after S85 |
| N3 asset-library `edit.rs` split by subject | own branch, after S85 |

Later, by the user's word 「나중에 하면되고」: the items under "do with the next change there" and the frontend split (T-148).

## Result (2026-12-28)

| File | Lines before | After |
|---|---|---|
| asset-library `edit.rs` | 5,408 | 413 |
| agent `library_commands.rs` | 5,690 | 44 |

`CommandTable::plug` (command crate) puts a handler into its table and names the command in its refusal; the agent, library and shell tables use it. The daemon's peer table follows later (T-334).

## Documents

- No TRD: no behaviour changes and no open decision.
