# S82 — split the five largest hot files

Five files are changed by almost every topic and hold several subjects each, so a change is hard to find, to review and to merge. This topic moves their items into files by subject. Pure moves: behaviour, public paths, wire messages, texts and generated bindings stay the same.

- In scope (user 2026-12-27 「안쓰는 코드 중복 정리하고 나눌거 나누고 너가 알아서 잘 한다는거잖아」 · 「결국 다 해야되는거니 진행은 하고」), one branch and one merge per file:
  1. `crates/engram-dashboard-asset-library/src/lib.rs` — no other open branch edits it
  2. `crates/engram-dashboard-agent/src/commands.rs`
  3. `src-tauri/src/layout/apply.rs` · 4. `src-tauri/src/layout/commands.rs`
  5. `crates/engram-dashboard-daemon/src/connection_core.rs` — last, because the mobile topic (S75) is changing it
- Not in scope: the frontend module split (T-148), the criterion for the inside of the shell and the webview (T-75).
- Rules: a commit moves only; a clean-up is its own commit. The parent file stays the entry and re-exports what others use.
- Related: T-47 (stage 4, inner cleanup) · survey `docs/refactoring/whole-codebase-refactor-survey-2026-12-22.md`.

## Result (2026-12-27)

| File | Lines before | After |
|---|---|---|
| asset-library `lib.rs` | 13,171 | 677 |
| agent `commands.rs` | 10,955 | 2,569 (the declaration block) |
| shell `layout/apply.rs` | 2,934 | 89 |
| shell `layout/commands.rs` | 4,344 | 1,383 (the declaration block) |
| daemon `connection_core.rs` | 9,441 | 479 |

The 1,046-line `dispatch` is a match that calls one method per command. Not merged: the Register/Update arms (the helper came out longer). Left for a later topic: `messaging/src/service.rs`, asset-library `ops.rs`, and the tests files, which kept their module paths.

## Documents

- No TRD: no behaviour changes.
- `merging-older-branches.md` — where the code of each old file went.
