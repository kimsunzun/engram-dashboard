# ADR-0010: Split into a 3-crate Cargo workspace

- Status: Accepted (S12 phase 1)
- Related: CLAUDE.md backend module map·build commands · root `Cargo.toml`

## Context
To daemonize (S12), the core logic must not be tied to `src-tauri` (= the tauri bin). The daemon server bin must depend only on the core, without tauri.

## Decision
Switch to a Cargo **workspace**. Three members:
- `crates/engram-dashboard-protocol` — the wire contract (AgentCommand/AgentEvent/OutputChunk/codec, ts-rs bindings).
- `crates/engram-dashboard-core` — the core (pty/persistence/logging) + examples. Moved from `src-tauri/src/` with git mv (history preserved).
- `src-tauri` — the tauri app. Re-imports the core as `engram_dashboard_core::{...}`.

## Rejected alternatives
- **Keep a single src-tauri crate** — the daemon bin would drag in the tauri dependency. Violates core isolation (ADR-0003).

## Rationale
The daemon depends only on core+protocol (builds without tauri). Internal `crate::` paths are unchanged (top-level modules are kept), so the move cost is small.

## Consequences / invariants
- Build and test from the workspace root with `cargo test -p <crate>` / `cargo build`.
- Isolation gate path: `rg "use tauri" crates/engram-dashboard-core/src/` → 0 lines.
