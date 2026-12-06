# Chunk 7 handoff (S52.3b) — native shrink: parts 7a + 7b done, 7d open

Branch v0.5.0/feat/agent-harness-plugins, worktree I:/Engram/apps/engram-dashboard-wt3. Snapshots: refs/snapshots/c7a
(7a), refs/snapshots/c7b (7b). Part 7c (native settings views + asset-library oracles) is a later chunk — not 7d.
All touched crates green at c7b: agent (lib 1842 + all integration targets), plugin-host, daemon (lib 749 + 14 targets),
asset-library (1016), harness-word-gate PASS, platform gates 4/6 PASS (run from ci.yml), fmt clean, vitest
harnessWordGate.test.ts 38. Not run: live lanes (claude/codex), guest crate tests (guest untouched), clippy (not in CI).

## Module map — 7a (native usage probers)
- agent `backend/claude/usage_probe.rs`, `backend/codex/usage_probe.rs` — deleted (plus `chrono` dep from agent Cargo.toml).
- agent `backend/mod.rs` — `usage_probes()`/`usage_probe_for` replaced by `usage_vendor_keys()` + `usage_vendor_key(word)`
  (key only, case-folded, trimmed; the usage wire's word→key table until S52.6). Tests: `usage_vendor_keys_*`.
- agent `backend/native.rs` — `usage_vendor_keys()` = `[claude::USAGE_VENDOR, codex::USAGE_VENDOR]` (re-exported from each
  folder's `usage.rs`). claude/codex `mod.rs` lost their `usage_probe` overrides (trait default None).
- agent `commands.rs` `usage_vendor_of`, daemon `connection_core.rs` `usage_vendor_key` — use the agent key lookup.
- daemon `harnesses.rs` — `DEFAULT_USAGE_POLICY` now pub(crate); its test reads the probe specs pinned in agent
  `tests/fixtures/harness-golden/usage-parse.json`. `usage_service/fakes.rs` — `vendors()` (key + DEFAULT_USAGE_POLICY),
  `gated_probe(key, …)`; book/watch/mod/lib/control/commands/agent_conn tests use them.
- plugin-host `tests/builtin.rs` — guest prober policy checked against the golden specs, key against `usage_vendor_key`.
- agent `tests/usage_parse_golden.rs` deleted (guest replays usage-parse.json); `tests/usage_probe_smoke.rs` moved to
  plugin-host `tests/usage_probe_smoke.rs` (built-in plugin's prober; still #[ignore]); qa.md lane paths/commands updated.

## Module map — 7b (native terminal mode)
- agent `backend/mod.rs` — new `pub(crate) fn refuse_native_terminal(&AgentLaunch)` (Refused for a terminal launch).
- claude `mod.rs` — `build_spec`/`materialize` call it first; Terminal arm of the inner match = `unreachable!`; `open_spawn`
  terminal branch returns `PtyError::SpawnFailed`; PtyTransport import gone.
- codex `mod.rs` — same refusal in `build_spec`/`materialize`; Terminal arm `unreachable!`; terminal priming block,
  `resume_argument` and the PTY/capture branch of `open_spawn` removed (branch returns Err); build_spec params `_mode`,
  `_resume_session_id`; docs repointed from `thread_lock` to `mechanisms::held_file` / the plugin.
- codex `launch.rs` — `terminal()` deleted, Terminal arm `unreachable!`, module + materialize docs chat-only.
- codex `thread_lock.rs` — now only `CODEX_HOME_ENV`, `codex_home_from` (settings view + usage gate). Removed
  `codex_layout`, `lock_dir`, `plan_capture`, `LOCK_DIR`, `LOCK_EXTENSION`, `spawn_capture` re-export (no caller left —
  the plugin drives `mechanisms::held_file` via the manifest's `HeldFileThreadId`; accepted by main).
- agent `mechanisms/held_file.rs` — gained the 8 plan-condition tests (neutral layout) moved from thread_lock; docs.
- agent `native.rs` — `NativeHarnesses`/`native_listings` list `["chat"]` only; `RESERVED_IDS` removed (moved to daemon);
  test `a_native_harness_refuses_a_terminal_launch_and_builds_its_chat_launch`.
- daemon `harnesses.rs` — `pub const RESERVED_IDS` (fixed list, permanent) + test pairing it with the registrations.
- daemon `lib.rs` — `TestServerHarnesses` (feature test-support): native port with rows listing terminal+chat; used by the
  WS test server and 3 connection_core tests via `with_harnesses`.
- agent `manager.rs` — `continues_conversation` doc: nil-id rule = plugin-host `resume_handle` + guest codex `resume_argument`.
- plugin-host `routed.rs` — promise comment in `by_mode`. `tests/builtin.rs` — e5 replay
  `the_builtin_terminal_launches_reproduce_the_native_argv_golden` (10 terminal cases; fake shims on PATH; console line
  asserted `/d /v:off /s /c "` on Windows; env compared as a set — the plugin orders codex's originator marker before the
  ENGRAM_* names, the native code after; same child env).
- Tests reworked: agent `launch_argv_golden.rs` + `materialize_golden.rs` (chat cases only; regenerate keeps recorded
  terminal cases), `prelaunch` (`claude_chat()`), `activation.rs` (3 tests → chat), `commands.rs` (`builtin_rows()`),
  `backend_contract.rs` (`plugin_terminal_spec` builds terminal argv from the golden — goes to review),
  `codex_launch_live.rs` (L4, H-b removed), daemon `launch_kits_live.rs` (+ `codex_l8_terminal_launch_goes_through_the_builtin_plugin`).
- Gate: `scripts/harness-word-gate.mjs` REASONS += `reserved-id: [permanent]`; `.txt` += `daemon harnesses.rs@RESERVED_IDS ·
  reserved-id · permanent`, `native.rs:102` → `native.rs@fn harness_for_encoder · native-harness · S52.5`.
- ci.yml — platform gate 4 and 6 lists lost `backend/claude/usage_probe.rs`.

## Rules other code relies on (promise comments added)
- Native harnesses never serve terminal mode: comment on `backend/mod.rs` `refuse_native_terminal` ⇄ plugin-host
  `routed.rs` `by_mode` (ADR-0458).
- Reserved ids are a fixed list, not the built-in manifest's: daemon `harnesses.rs` `RESERVED_IDS` doc (ADR-0436/0441).
- Usage vendor keys equal the built-in prober's keys: `backend/mod.rs` `usage_vendor_keys` doc ⇄ plugin-host `tests/builtin.rs`.
- Daemon default usage policy = golden probe specs: daemon `harnesses.rs` test ⇄ plugin-host builtin.rs policy check.
- Golden terminal cases are fixed answers pinned to the plugin: `launch_argv_golden.rs` / `materialize_golden.rs` headers
  and `backend_contract.rs` `plugin_terminal_spec` ⇄ plugin-host builtin.rs replay / guest `tests/golden.rs`.

## What remains for 7d
1. Gate list end state (scripts/harness-word-gate.txt): no entry may keep `until = S52.3b` except the native settings-view
   pieces (main e4: those may keep S52.3b until 7c). Today the five S52.3b entries (folders `backend/claude/`,
   `backend/codex/`, `native.rs`, `mod.rs:13-14`, `mod.rs:21-22`) cover everything. Plan:
   - `backend/claude/settings.rs` and `backend/codex/settings.rs` → file entries `native-harness · S52.3b` (views stay
     until 7c). codex `cmdline.rs`/`hook_assembly.rs` are shared by the view and chat materialize → S52.5.
   - every other file under the two folders = mechanisms + chat.legacy → folder entries `native-harness · S52.5` (the more
     specific settings.rs file entries win). `fixtures/` READMEs are covered by the folders.
   - `native.rs` mixed: symbol entries S52.5 for `legacy_chat`, `harness_for_encoder` (exists), `NativeHarnesses`/
     `native_harness`/`REGISTRATIONS`/`native_listings`/`usage_vendor_keys` (the last as `usage-chain · S52.6`); run
     `node scripts/harness-word-gate.mjs --all | grep native.rs` to see the lines (14 today).
   - `mod.rs:13-14`, `:21-22` → S52.5. Check `--all` for any remaining backend/mod.rs hit (4 lines today).
   - Update the REASONS comment in harness-word-gate.mjs (lines ~49-50) if the S52.3b stage meaning changes.
2. Row H store limits. Planned method: add a test-support counter to plugin-host `runtime.rs` `Limits` (next to
   `last_fuel_used`): peak `memory_total`, max table `desired`, number of `memory_growing`/`table_growing` calls from 0
   (= memories/tables created); expose it like `PluginHarness::last_fuel_used`. Instances: the limiter has no hook — cheapest
   is counting core instances statically from the component (wasmparser via wasmtime's `reexport-wasmparser`), or a
   test-support override of `MAX_INSTANCES` lowered until instantiation fails. Then a builtin.rs test (print + assert a
   margin) on: folder-load-set at the 8 MiB listing cap and the 8,000-entry listing (both modes), usage-parse on the 3.5 MB
   probe output, materialize + terminal-launch with a large real kit, all 13 settings calls. Constants change only if wrong;
   otherwise the MAX_* comment gets the measured numbers. FUEL_PER_CALL comment still cites only the tight-loop numbers —
   add the chunk 6 real ones (claude folder-load-set ~446M, usage-parse claude 241M / codex 7.7M). Return numbers to main.
3. architecture.md: the plugin-host → agent edge is already in the crate map. Items to check/fix in I13: a native harness
   refuses terminal mode (only chat.legacy is native); `NativeHarnesses` = chat-only native port; reserved ids are the
   daemon's fixed list; usage probers come from the registry, the usage wire keeps a key-only table until S52.6. No other
   architecture.md line names usage_probe/thread_lock/RESERVED_IDS. Also scan crate lib.rs headers (none hit in my grep).

## Coverage gaps (no replacement yet)
- codex real-process capture wiring (`a_fresh_terminal_spawn_hands_the_captured_id_to_the_sink`,
  `a_resume_terminal_spawn_captures_nothing`, were codex/mod.rs `terminal_capture_wiring`, Windows-only). Replacement:
  plugin-host integration test driving `PluginHarness::open_spawn` for the built-in codex with a fake `codex.cmd` that
  spawns a grandchild holding `<CODEX_HOME>/thread-writer-locks/<uuid>.lock`, asserting the sid sink gets the uuid (fresh)
  and nothing (resume). Or assert the persisted thread id in launch_kits_live `codex_l8` (live only).
- H-b live trust of terminal hook lines (codex_launch_live). Replacement: daemon launch_kits_live codex terminal scene with
  a hook component, reading `hooks/list` via a temp CODEX_HOME — or a plugin-host test feeding the guest's terminal hook
  lines to `codex app-server` like the old H-b (needs real codex, #[ignore]).
- `the_port_working_folder_check_and_materialize_agree` (codex launch.rs). Replacement: guest crate `tests/golden.rs` (or
  plugin-host builtin.rs) asserting the guest's `settings-working-folder-blocks` (terminal) and `materialize` refuse the
  same cwd table.
- Also: backend_contract q-tests (codex lane) now launch golden-derived argv with `cmd /c` wrapping, not the plugin's
  `/d /v:off /s /c` line — in review (main).

## Failed approaches / notes
- A plugin-host dev-dependency in agent tests (to get the plugin's argv) — rejected: cycle + wasmtime in agent's test graph.
- Moving backend_contract.rs to plugin-host — rejected: needs another qa.md command change (main: no more binding edits).
- Converting native terminal tests to chat by swapping helpers worked for mode-independent assertions; exact-argv
  terminal pins could not be converted and were deleted (covered by the e5 replay + guest goldens).
- Platform gates 4/6: new test code must not use `cfg(windows)`/`std::os` — use `engram_dashboard_platform::os::windows_paths()`
  and `chmod` via Command (as builtin.rs does). Run the gates with `( . script.sh )` (rg is a shell function here).
- `claude/mod.rs` test helper `env_value` was already dead at HEAD; removed in 7b.

## Logs
The C7-* logs lived in my session scratchpad
(C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/dcabe7e1-d72a-4a12-92b2-2c94e5d534ce/scratchpad) and are
deleted at handoff as instructed; the test results above are the record.
