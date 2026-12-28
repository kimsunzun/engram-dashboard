# S90 - the shell refactoring found by the 2026-12-28 survey

Items from `../../refactoring/shell-survey-2026-12-28/` that change nothing on the screen. They waited for the merge of the phone app (S75, 6b576e2ba) and go one after the other, each on its own branch (user 2026-12-28 「그럼 일단 1번부터하고 다른거 뭐있음? 한꺼번에 해야지.」).

| # | Item | Survey | Branch | State |
|---|---|---|---|---|
| 1 | One body per layout write: a click and an LLM command run the same code (`layout/apply/slots.rs`, `tabs.rs`) | modules A2 | `v0.5.0/refactor/layout-one-write` | under way |
| 2 | A forgotten slot kind fails the compiler or a test: one table on the page, one test in the shell | extensibility F1, F2, F4 | - | - |
| 3 | The bus command table leaves `layout/`; a test holds what `layout/` may import | modules A1 | - | needs a sentence in ADR-0155 |
| 4 | `preset_drafts` leaves `layout/` and is split by subject | modules A3 | - | - |
| 5 | After the PC / phone split: shared answer types of the invokes both define, one window host, PC-only texts | pc-phone-split 2, 4, 7 | - | - |
| 6 | Agent `manager.rs`: creation and activation in files of their own | `refactor-survey-2026-12-27.md` L1 (T-334) | - | - |

Not here: one closing behaviour for the popups of the page (five files listen for the outside press by themselves). It changes what the user sees, so it goes with the UI rework.

## Documents

- Item 1 has no TRD: no behaviour changes and no open decision (ADR-0081 decision 3 already asks for one path).
