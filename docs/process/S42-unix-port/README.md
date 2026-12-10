# S42 — Unix port (Linux first, macOS alongside)

Make the workspace build and pass its tests on Linux and macOS, measured by the manual cross-platform probe (`.github/workflows/cross-platform.yml`, ADR-0397). GUI checks (WSL2 for Linux, a real Mac for macOS) come after.

- Decisions: ADR-0430, ADR-0434. Open follow-ups: tracking T-140.
- `prd.md` — part 1, approved.
- `trd.md` — part 1 (platform unix implementations), edition 6 — Implemented.
- Part 2 (unix test fixtures, removal of whole-file Windows gates from test files) aligned tests with existing decisions; no TRD.
