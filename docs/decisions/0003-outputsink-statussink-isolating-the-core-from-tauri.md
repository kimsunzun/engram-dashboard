# ADR-0003: OutputSink / StatusSink — isolating the core from Tauri

- Status: Accepted (S1 design, S3/S5 implementation)
- Related: CLAUDE.md 「코어 격리」 · `types.rs::{OutputSink,StatusSink}` · `lib.rs::{ChannelOutputSink,TauriStatusSink}`

## Context
If the core (`pty/`) is tied directly to the Tauri AppHandle, it cannot be tested without a screen, and the transport path (PTY/HTTP/WebSocket) cannot be swapped.

## Decision
Output and status flow **only through the traits** `OutputSink`/`StatusSink`. The core knows nothing about Tauri or the transport method. The Tauri implementations (ChannelOutputSink/TauriStatusSink) are injected from `lib.rs`.

## Rejected alternatives
- **The core holds the AppHandle directly** — headless testing is impossible, and the transport path is fixed to Tauri. Moving to a daemon or mobile means rewriting the core.

## Rationale
Swapping only the sink absorbs a new transport path. `examples/headless·smoke` verify this by running the core standalone with a Noop/test sink.

## Consequences / invariants
- **Zero tauri imports under `pty/` (currently `engram-dashboard-core`)** — a gate: `rg "use tauri"` → 0 lines.
- The manager is injected with `Arc<dyn StatusSink>`, not the AppHandle.
