# ADR-0459: Native backends keep only chat.legacy and the named mechanisms after the terminal switch-over

- Status: Accepted (2026-12-06, basis: main decision during S52.3b chunk 7, under the user's delegation of implementation decisions — 「결정은 너 진행하면서 내도 되니깐」) · partly replaced by ADR-0516 (decision 2 key-only lookup until S52.6)
- Related: ADR-0458 (switch-over routing) · ADR-0436 (built-in plugin, reserved ids) · ADR-0441 (harness ids, harness-word gate) · ADR-0440 (store limits) · ADR-0218 (nil resume id) · ADR-0004 (backend extension) · Amended by ADR-0516 (decision 2 key-only lookup until S52.6)

## Context
Since S52.3b chunk 6 (ADR-0458) terminal mode of `claude`/`codex` runs in the built-in wasm plugin through plugin-host `RoutedHarness`, and the daemon serves every id from the plugin registry with no native fallback. The agent crate still held the native terminal policy (argv building, terminal materialize, priming), the native usage probers and the native settings views. In production only the chat path (`chat.legacy`) and the named mechanisms (pid-json, held-file-thread-id, turn-leftover-sweep) were still reached; the rest ran only in tests, where hundreds of tests used it as their oracle. Plan rows G and H (`docs/process/S52-agent-harness-plugins/s523b-plan.md`) remove it.

## Decision
1. A native backend refuses a terminal launch: `refuse_native_terminal` makes native `build_spec`/`materialize` answer `Refused` and `open_spawn` fail for terminal mode; `NativeHarnesses` lists chat only. Terminal arms are deleted where that is a pure deletion; arms whose removal would reshape code chat still uses stay, marked unreachable, until chat.legacy goes in S52.5.
2. The native usage probers go. The usage wire keeps a key-only lookup (`usage_vendor_key` over each backend's `USAGE_VENDOR`) until S52.6; probe policy is the guest's.
3. The reserved ids stay a hard-coded list (`RESERVED_IDS`), moved to the daemon's `harnesses.rs` (its only production reader). The harness-word gate gains the reason `reserved-id` (permanent) for it.
4. The native settings views stay until a later chunk 7c. Their gate entries (`backend/claude/settings.rs`, `backend/codex/settings.rs`, each `settings_view`) keep until=S52.3b; every other native-harness entry ends at S52.5.
5. Store limits are re-measured on the real built-in plugin and stay as they are (ADR-0440); the limit comments in plugin-host `runtime.rs` carry the measured numbers.

## Rejected alternatives
- Derive the reserved ids from the built-in plugin's manifest — a release shipped without `plugins/` would then let a third-party plugin claim `claude`/`codex`, a behaviour change (code: the scan admits third-party ids not in the list).
- Delete the native settings views in chunk 7 as the TRD wording says — they are the oracle of the asset-library tests (`AgentBackends::native()` at about 40 sites, shared fixtures) and chat materialize still calls parts of both files (`merge`, `accepts_skill_name`, `command_line_fits`, `reason`, `config_lines`, `split_config_line`); moving them is its own chunk (code).
- Keep the native terminal path as a fallback — the daemon has no native fallback since ADR-0458 and two terminal implementations would drift; tests now pin the plugin (code).
- Remove every terminal arm now — the terminal arms inside the shared codex assembly (`cmdline`, `hook_assembly`) are still reached by the native settings view's line count and by chat code paths; reshaping them is S52.5 work (code, review round 1 finding withdrawn on that evidence).

## Rationale
- Production routing traced in review: `RoutedHarness::by_mode` sends terminal launches to the plugin; no production or bus path reaches the refusal or the unreachable arms (full code review, Claude lead + Codex, 4 fix rounds, final PASS).
- Coverage re-homed instead of lost: the 10 terminal cases of `launch_argv_golden.json` replay against the real plugin (plus the `/d /v:off /s /c` console wrapping), the guest replays the usage and materialize goldens, codex real-process capture and the working-folder check run in plugin-host `tests/builtin.rs`, the live codex scene checks hooks/list trust.
- Row H measurements (built-in plugin, test-support `StoreUse`): max fuel 445.8M of 2.5e9 (claude folder-load-set, 8,002 entries), store memory peak 10.81 MB of 64 MiB, 479 table elements of 10,000, 3 instances / 1 memory / 2 tables of 8.
- QA PASS on the chunk 7 tree (workspace 7334 tests, gates 40/40, claude and codex lanes, GUI launches of terminal and chat agents).

## Consequences / invariants
- A terminal launch reaching a native backend is a routing bug; it must surface as `Refused`, never as a native terminal spawn (promise comments at `refuse_native_terminal` and `RoutedHarness::by_mode`).
- `RESERVED_IDS` must keep holding the built-in ids even when the built-in folder is missing; daemon test pins it against `native::registrations()` + `PROGRAM_WORD`.
- Chunk 7c must move the chat-used pieces out of the two settings.rs files (or list them at S52.5) before deleting the views; no gate entry may end at S52.3b after it.
- Changing a store limit needs a new measurement on the built-in plugin (ADR-0440).
