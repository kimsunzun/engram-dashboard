# S60 — tracking quick wins

One batch of small items cleared from `docs/tracking.md` (user 2026-12-09/10: "clear what can be done quickly, bundle it, implement it together").

Canonical ADRs: ADR-0485 (T-33) · ADR-0486 (T-124, amends ADR-0291 R12) · ADR-0487 (T-98, amends ADR-0352).

## Scope

Decided in conversation with the user, or internal-only (no user-visible behaviour change):

- **Decided by the user:** T-33 (skip unknown agent kinds on read, keep them on save).
- **Internal, direction already stated in the item:** T-97 (share the daemon `stopping` latch across connections) · T-158 (CI actions to Node 24) · T-152 (drop unused `tracing-subscriber` from the daemon) · T-124 (`write_atomic` temp via `create_new`) · T-123 (`rewrite_in` re-check before write) · T-107 (asset-library test names and placement tests) · T-92 (codex cwd guard uses the platform metachar set) · T-93 (codex live L5 temp folder cleanup, verify only).
- **Sub-items of open items (the parent stays open):** T-117 (a)(b) · T-121 (`NotUnderRoot` text, mounts tests, live L4–L6 drop guard) · T-132 (5)(6)(2)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 test-only parts · T-54 (dead `platform::process::kill_tree`) · T-168 (spare unload log) · T-156 (shape pins) · T-98 (doc gap) · T-113 (tree row renderer identity).
- **Dropped after the state check (TRD §1):** T-30 (the axis is not dead; it guards the drain tail window) · T-55 (POSIX-only; design incomplete).
- **Closed in tracking before the TRD (docs only):** T-100, T-144, T-169, T-56, T-101, T-95, T-102, T-85, T-157, T-59, T-25, T-114.
- **Follow-ups recorded at the close:** T-212 · T-213 · T-214 · T-215.

## Files

- `prd.md` — PRD (R1–R13, AC1–AC12) · PRD+TRD review PASS 2026-12-10.
- `trd.md` — Implemented · 2026-12-10 · code landed (U1–U4); QA: full regression green except one real-claude timing test that failed during an account usage-limit window; the GUI tree-rename check did not run (session locked) — the caret and Korean IME checks are user rows in `docs/unverified-tests.md`.
