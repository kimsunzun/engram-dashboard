# S42 — Unix port (Linux first, macOS alongside)

Make the workspace build and pass its tests on Linux and macOS, measured by the manual cross-platform probe (`.github/workflows/cross-platform.yml`, ADR-0397). Order: unblock the build → read the test failure list → split it into test-fixture failures and missing unix implementations → fill them until the probe is green on both OSes. GUI checks (WSL2 for Linux, a real Mac for macOS) come after.

- `prd.md` — part 1, approved.
- `trd.md` — part 1 (platform unix implementations), edition 6 — Implemented.
- Part 2 (unix test fixtures and the removal of whole-file Windows gates from test files) aligned tests with existing decisions; no TRD.
- Decisions: ADR-0430, ADR-0434. Open follow-ups: tracking T-140.
