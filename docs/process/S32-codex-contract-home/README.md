# S32 — codex contract harness on codex 0.163.0

The `#[ignore]` codex contract test (`crates/engram-dashboard-agent/tests/backend_contract.rs`, the qa codex lane) failed after codex 0.163.0; the harness was fixed (the codex facts it relies on are in that file's header). Production code is unchanged.

- Related ADR: none (test harness only).
- Tracking: none.
