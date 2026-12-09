# S60 — tracking quick wins

One batch of small items cleared from `docs/tracking.md` (user 2026-12-09/10: "clear what can be done quickly, bundle it, implement it together").

## Scope

Decided in conversation with the user, or internal-only (no user-visible behaviour change):

- **Decided by the user:** T-33 (skip unknown agent kinds on read, keep them on save).
- **Internal, direction already stated in the item:** T-30 (clear the dead `in_flight_targets` axis; amends ADR-0142) · T-97 (share the daemon `stopping` latch across connections) · T-158 (CI actions to Node 24) · T-152 (drop unused `tracing-subscriber` from the daemon) · T-124 (`write_atomic` temp via `create_new`) · T-123 (`rewrite_in` re-check before write) · T-55 (atomic write reports a failed folder sync) · T-107 (asset-library test names and placement tests) · T-92 (codex cwd guard uses the platform metachar set) · T-93 (codex live L5 temp folder cleanup).
- **Sub-items of open items (the parent stays open):** T-117 (a)(b) · T-121 (`NotUnderRoot` text, mounts tests, live L4–L6 drop guard) · T-132 (5)(6)(2)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 test-only parts · T-54 (dead `platform::process::kill_tree`) · T-168 (spare unload log) · T-156 (shape pins) · T-98 (doc gap) · T-113 (tree row renderer identity).

## Status

- Docs commits landed: CLAUDE.md principle split · tracking closures (T-100, T-144, T-169, T-56, T-101, T-95, T-102, T-85, T-157, T-59, T-25, T-114).
- Code: in progress.
