# S85 — split two more large files

Goes on from S82 (`../S82-split-large-files/README.md`), same rules: a commit moves only, the parent file stays the entry and re-exports what others use, behaviour and public paths stay the same.

- In scope (user 2026-12-27 「ㅇㅇ 나눌 수 있으면 나누는게 맞지.」), one branch and one merge per file:
  1. `crates/engram-dashboard-asset-library/src/ops.rs` (13,381 lines)
  2. `crates/engram-dashboard-messaging/src/service.rs` (13,795 lines)
- No other open branch changed either file on 2026-12-27.
- Related: T-47 (stage 4, inner cleanup) · survey `docs/refactoring/whole-codebase-refactor-survey-2026-12-22.md`.

## Documents

- No TRD: no behaviour changes.
