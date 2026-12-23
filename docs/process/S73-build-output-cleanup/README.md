# S73 — Build output cleanup

Each worktree's `target/` grew to 59–121 GB (2026-12-20) because Cargo never removes output that a later build no longer uses. A build started through the repository's scripts removes it: what the last build of each kind (app, tests, release) used stays, the rest goes (user 2026-12-24).

- Canonical ADR: written with the design.
- Tracking: none.
- TRD files: `trd.md` — not written yet.
