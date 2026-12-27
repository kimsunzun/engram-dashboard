# Merging a branch that was cut before the split

Git follows none of the moved code: a branch from before 2026-12-27 meets a conflict in the old file. Take master's side of the old file, then put each hunk of the branch where its code is now. `git diff <merge-base> <branch> -- <old file>` lists the hunks.

## `crates/engram-dashboard-daemon/src/connection_core.rs` → `connection_core/`

| What | Now in |
|---|---|
| `DispatchFlow`, sinks, `ConnectionCore`, the match of `dispatch`, Kill, hello and agent list | `connection_core.rs` |
| Spawn, SpawnByCwd, SpawnProfile | `activation.rs`, `handle_spawn` … |
| profile commands | `profiles.rs` |
| Interrupt, WriteStdin, Resize, lease, queued inputs | `input.rs` |
| RegisterCommands … CommandOutcome | `command_bus.rs` |
| Subscribe, Unsubscribe | `subscribe.rs` |
| `StopLatch`, StopDaemon | `stop.rs` |
| `ConnectionSession` | `session.rs` |
| usage subscribe and refresh | `usage.rs` |
| `dispatch_order`, `inbound_lane`, saturation text | `lanes.rs` |
| core to wire conversion | `wire.rs` |
| broadcasts and change ports | `fanout.rs` |
| log sanitizers | `log_text.rs` |
| inline tests | `tests.rs` (one indent level less) |

Branches known to need it: `v0.5.0/feat/mobile-client-daemon` — session origin and rights: `session.rs`; the phone fields of `StopLatch`: `stop.rs`; admission and rights check: top of `dispatch`; Kill: `handle_kill` needs the session; CreateProfile: `profiles.rs`. `v0.5.0/fix/tracking-sweep` — `SATURATED_REFUSAL` and `dispatch_order` docs: `lanes.rs`; Spawn comment: `activation.rs`; sanitizers: `log_text.rs`, and drop `sanitize_within` from the re-export.

## `crates/engram-dashboard-agent/src/commands.rs` → `commands/`

The `declare_commands!` block stays in `commands.rs`. Verbs: `spawn.rs`, `new_agent.rs`, `roster_queries.rs`, `roster_edits.rs`, `turn_input.rs`, `usage_limits.rs`, `runtime_status.rs`; harness checks: `harness_choice.rs`; name resolution: `resolve.rs`; tests: `tests.rs`. For `v0.5.0/fix/tracking-sweep`: `From<AgentModeWord>` and `output_format` → `harness_choice.rs`, the doc of `created_but_not_started` → `spawn.rs`, `verb_new_program` → `new_agent.rs`.

## `src-tauri/src/layout/commands.rs` → `commands/`

The declaration block and `LayoutPorts` stay. `v0.5.0/fix/tracking-sweep`: `spawn_mode` → `spawn_verb.rs`, the rest in `commands.rs`. `v0.5.0/feat/chrome-ui`: all in `commands.rs`. Both set `catalog_version` to 41 with different meanings: whoever merges second takes the next number. `scripts/harness-word-gate.txt` names this file by symbol now, not by line.

## `src-tauri/src/layout/apply.rs` → `apply/`

Ports: `ports.rs`. The four places that open a window: `create_window` (`windows.rs`), `move_slot` (`slot_move.rs`), `open_new_window` (`docking.rs`), `open_settings_popout` (`settings_screen.rs`). Measurement reports: `measurements.rs`.

## `crates/engram-dashboard-asset-library/src/lib.rs`

Mount commands, mount stat, load judgement, scanning, item views, agent resolution and tests are files beside it; no open branch edits them.
