# S73 — Build output cleanup

Each worktree's `target/` grew to 59–121 GB (2026-12-20) because Cargo never removes output that a later build no longer uses. Builds started through the repository's scripts note what they used, and once a day whatever none of them used goes from `target/debug` (user 2026-12-24). The other profiles do not pile up and are left alone.

- Canonical ADR: ADR-0543.
- Tracking: T-294 (decision pending).
- TRD files: `trd.md` — review passed 2026-12-24, implemented 2026-12-24.
