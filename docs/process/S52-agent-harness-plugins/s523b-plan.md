# S52.3b plan — the built-in plugin (planning note for the orchestrator)

Read-only survey at HEAD of `v0.5.0/feat/agent-harness-plugins` (2026-12-04). Contract: `trd-harness-id.md` §2 row S52.3b, §3.7, §4 S52.3b; parent `trd.md` §3.1–§3.3, §4.1; ADR-0436/0439/0440/0441/0448. Where the TRD and the code differ, the code is described.

## 0. Where the TRD and the code differ
- `plugins/` does not exist yet and `.gitignore` has no entry for `plugins/builtin-agent-harnesses/harnesses.wasm` (only `tests/plugins/*/*.wasm`).
- `HarnessRegistry::shutdown` → `PluginShared::stop` still lets queued calls run to the end (doc: "once its queued calls are answered"). The TRD wants them to answer `Stopped`.
- The epoch ticker (`HostEngine::new`, thread `plugin-epoch`, 10 ms) runs for the engine's whole life, not only during calls.
- The S52.2 hand-over says the Loading wait does not exist. S52.3a added it: `HarnessRegistry::wait_while_loading` and `DaemonHarnesses::get` with `LOADING_WAIT`. Nothing to build here.
- Terminal launches today are already wrapped: native `build_spec` → `platform::shell::console_command` → `cmd.exe /c codex …`, and portable-pty quotes each argument. The new path is `platform::shell::launch_command` → `LaunchCommand::ConsoleLine` (`cmd.exe /d /v:off /s /c "…"`). Nothing calls it outside its own tests. So the cmd flags and quoting change for real shims — a behaviour change the golden test cannot see, because it unwraps the console wrapper (`unwrap_console` in `tests/launch_argv_golden.rs`).
- `SettingsView::backend()` returns `&'static str`. A plugin view has a runtime id.

## 1. Work items and the code they touch

What exists from S52.1/S52.2/S52.3a:
- WIT 0.1.0 with all 23 exports (`agent-harness-api/wit/agent-harness.wit`), plus mirror records and the `guest` feature with `export_harness_plugin!`.
- In plugin-host:
  - `PluginHarness` (`harness.rs`) has one typed guest-call method per export. Each returns `GuestAnswer<T>`: `None` means not overridden.
  - The per-plugin thread runtime (`runtime.rs`): dispatch, `MAX_WAITING`=4, fuel/epoch budgets, trap counting, `CallError::{Loading,Busy,DeadlineExpired,Stopped,…}`.
  - `imports.rs`: file helper thread with a 1 s timeout, `CallUse`.
  - `registry.rs`: `scan_reserving`, sequential `load_modules`/`load_one`, `wait_while_loading`, `on_change`, `list`, `shutdown`.
- In the agent crate:
  - The `AgentHarness` trait (`backend/harness.rs`) with `CallCtx` and `HarnessCallError` already on materialize, build_spec, precheck, resume_failure_kind, settings_view and usage_probe.
  - `HarnessLookup`/`HarnessHandle`/`HarnessUnavailable::NotYetSupported` (`harness_lookup.rs`).
  - `backend/native.rs`: `RESERVED_IDS`, `REGISTRATIONS`, `usage_probes()`, `NativeHarnesses`.
- In the daemon: `harnesses.rs` (`scan_plugins`, `spawn_module_load` on one `plugin-load` thread, `DaemonHarnesses` that answers `NotYetSupported` for Ready plugins). It is wired in `daemon/src/lib.rs:769/772/887`.
- `scripts/build-plugins.mjs` has a `WORKSPACES` list that already notes the built-in case ("single plugin folder, `pluginFolders` needs that case").
- CI (`ci.yml` ~141, 317, 486, 1019, 1397) runs build-plugins, plugin-host gate 1/2/3, the release-graph check and the api wasm build.

| # | Item | Code places |
|---|---|---|
| A | **Plugin-host runtime leftovers.** (a) Epoch ticker only while a call is in flight. (c) Queued calls answer `Stopped` at shutdown. Parallel `load_modules`, one load per plugin, bounded by core count, with the pool size as a parameter for the test. A `test-support` file-import delay hook, plus an integration test that drives a slow import through `Runtime::run` into `trap_counts`. | plugin-host `runtime.rs` (`HostEngine::new`, `Runtime::call`/`run`, `PluginShared::stop`, `dispatch`), `registry.rs` (`load_modules`, `load_one`), `imports.rs`, `Cargo.toml` (`[features] test-support`), `tests/registry.rs` + new test; daemon `harnesses.rs` (`spawn_module_load` pool); `ci.yml` release-graph check that `test-support` stays out of the daemon graph |
| B | **Golden recording before the move.** From the native code on shared fixtures: launch argv (exists: `agent/tests/launch_argv_golden.rs` + `fixtures/launch_argv_golden.json`), materialize results (fs ops + `LaunchArtifacts`), the 13 settings answers, usage parse (output → observation/error class), resume-failure-kind. | agent `tests/` (new `*_golden.rs`), fixtures JSON in a place the guest crate's host tests can read too |
| C | **Guest crate** `plugins/builtin-agent-harnesses` (wasm32-wasip2, not a workspace member). Contents: `plugin.toml` (parent §3.3: ids `claude`, `codex`, `legacy` chat mechanism, terminal table, `session_id_source`); `overrides()`; materialize; terminal-launch (args sized assuming Windows wrapping); resume-failure-kind; the 13 `settings-*`; `usage-probe-spec`/`usage-parse`; its own `FrontMatterParser`. Host-run unit tests against the goldens. | new folder (Cargo.toml/lock, plugin.toml, src/{lib, claude/*, codex/*, frontmatter, cmdline}.rs, tests). Sources to port: agent `backend/claude/{mod,launch,settings,usage_probe}.rs`, `backend/codex/{launch,settings,cmdline,hook_assembly,usage_probe,mod}.rs`, `backend/settings_check.rs`. Also `scripts/build-plugins.mjs` (single-folder workspace), `.gitignore`, `ci.yml` (guest host tests + build), `rebuild-run-debug.bat` already runs the script |
| D | **`PluginHarness: AgentHarness`** (manifest defaults + guest overrides). The host converts `LaunchKit`/`LaunchPlan` → `launch-req` and runs `fs-op`s through `LaunchFs`. It substitutes the per-launch nonce placeholders (`{mcp_token:<nonce>}`) after the call, and runs the secret rule's bearer check on every guest-bound string (args, env results, meta-json) before the first launch call. After `terminal-launch` it resolves the program and calls `launch_command`. The `settings_view` adapter reads folder listings before the call and caps the whole `folder-listing` record at 8 MiB with a partial notice. The `usage_probe` adapter runs the `probe-spec` (steps `write-line`/`wait-for`, env set/remove, scratch files) with the host spawner, then calls `usage-parse`. Terminal-mode host behaviour comes from manifest mechanisms: `session_id_source` (`pid-json`) and the `open_spawn` capture (`held-file-thread-id`). | plugin-host `harness.rs`, `convert.rs`, new `agent_impl.rs`/`settings_view.rs`/`usage.rs`/`secret.rs`, `lib.rs` header, `Cargo.toml` (+ agent crate); agent: a mechanisms export (parametrized `claude/session_file.rs` `ClaudeSessionIdSource`, `codex/thread_lock.rs` `plan_capture`/`lock_dir`), `usage/probe.rs` (a generic spec runner over `ProbeSpawner`), `types.rs` `CommandSpec` (carries a console line), `backend/settings_check.rs` (`backend()` owned/borrowed id); `ci.yml` plugin-host gate 2 list (+agent) and release-graph lists |
| E | **Raw command line into ConPTY.** Preferred: a platform ConPTY spawn (ADR-0266). A `[patch.crates-io]` of portable-pty only if the measurement favours it. Plus a probe test that reads the child's `GetCommandLineW` for the shim quoting cases. | platform `Cargo.toml` (windows features `Win32_System_Console`, `Win32_System_Pipes`), new `platform/src/pty/windows.rs` (or `spawn/conpty.rs`), `lib.rs`, `testing.rs`; agent `transport/pty.rs` (`PtyTransport::open`, `build_pty_command` — today `Box<dyn MasterPty>`/`Child` from portable-pty), `transport/spawn.rs` (`Reap` impl) |
| F | **Switch-over.** The registry serves the built-in plugin for terminal mode under `claude`/`codex`, and chat goes to native `chat.legacy` (one id, one place per concern). The built-in manifest is admitted first; modules load in parallel. A disabled built-in disables the whole id, chat included. `NotYetSupported` goes. `Backends::all()` = admitted ids in registry order. The usage service takes probes from the registry. S52.3a review hand-overs: `early_activation_verdict` treats busy/late as not settled; `LaunchKitSource::check` threads the activation's `CallCtx` instead of its own capped one; the second settings-view acquisition keeps the fail-closed `Unavailable` reason (not `.ready()`); no Loading wait under the library read lock (`for_word`). | daemon `harnesses.rs` (`DaemonHarnesses::{get,known,list}`, `scan_plugins`), `lib.rs` (UsageInputs `probes`, ~246), `usage_service/{bus,book}.rs`, `connection_core.rs` (test double `WithANotYetSupportedPlugin`); agent `harness_lookup.rs`, `backend/native.rs` (`RESERVED_IDS`, `REGISTRATIONS`, `usage_probes`), `backend/mod.rs` (`usage_probes`/`usage_probe_for`), `manager.rs` (~2766, ~4776), `commands.rs` (~4169/4202 tests), `launch.rs` (`LaunchKitSource::check` signature); asset-library `backends.rs` (`for_word`, `all`, tests ~117/881/907), `launch.rs` (~480 `check`/`check_in`), `lib.rs` lock sites |
| G | **Native shrink.** Remove terminal policy from `backend/claude` and `backend/codex`. What stays: `pid-json`, `held-file-thread-id`, `turn-leftover-sweep` (`claude/leftover.rs`), `chat.legacy` (stream-json / app-server transport, decoder, protocol), and the materialize/settings code that `chat.legacy` still calls. Update `scripts/harness-word-gate.txt` entries (ending at S52.3b → narrowed to mechanisms + `chat.legacy`). Parity tests move to where the wasm runs. | agent `backend/claude/{mod,launch,settings,usage_probe}.rs`, `backend/codex/{mod,launch,settings,cmdline,usage_probe}.rs`, `backend/native.rs`, `tests/launch_argv_golden.rs`, `tests/backend_contract.rs`, `tests/usage_probe_smoke.rs`; `scripts/harness-word-gate.txt` |
| H | **Measurements and records.** Re-measure store limits on the built-in plugin (ADR-0440 values, `runtime.rs` `MAX_*` comment). Re-measure fuel on real guest code. Record T-102 (stricter `extra_args` refusal) and the 8 MiB cap as intended changes. `architecture.md` crate map (plugin-host → agent edge). | `runtime.rs` constants/comments, ADR-0440 follow-up, `docs/tracking.md` T-102, `docs/architecture.md` |
| I | **UI half (AC7) and the create-menu rows.** Decided with the user first (T-161 (1)). | frontend create menu (`harness.list` consumer) — scope unknown until the decision |

## 2. Dependencies and proposed chunks
Dependencies:
- A, B and E depend on nothing and can run in parallel.
- C needs B.
- D needs A (the `test-support` feature and `Cargo.toml` overlap) and the `CommandSpec` shape from E. Settle that shape first, or land E before D.
- F needs C, D and E.
- G needs F, and green live lanes.
- H runs after F. I is gated on the user decision.

| Chunk | Content | Files (est.) | Ends green by |
|---|---|---|---|
| **1. Runtime** (A) | epoch-on-demand, shutdown → `Stopped`, parallel load with pool param, test-support import delay + `Runtime::run` → `trap_counts` test | 7–9 | `cargo test -p engram-dashboard-plugin-host`; "one held plugin does not keep another from Ready" test |
| **2. ConPTY raw line** (E) | measure platform spawn vs patch; platform spawn; `CommandSpec` launch shape; `PtyTransport` uses it for `ConsoleLine`; `GetCommandLineW` probe test | 8–12 | platform + agent tests, `transport_smoke`, probe test on Windows |
| **3. Goldens** (B) | record native materialize / settings / usage-parse / resume-kind goldens on shared fixtures | 6–10 | agent tests (natives match their own goldens) |
| **4a. Guest: claude** (C) | crate skeleton, `plugin.toml`, build-plugins single-folder, `.gitignore`, CI steps, claude exports, frontmatter | 15–20 | guest host tests vs goldens; build-plugins in CI |
| **4b. Guest: codex** (C) | codex exports (hook assembly, cmdline budget, settings, usage) | 10–15 | same |
| **5. Host adapter** (D) | `PluginHarness: AgentHarness`, conversions, fs-ops, placeholders, secret check, 8 MiB listing, settings/usage adapters, mechanisms export from the agent crate, CI gate lists | 18–25 | plugin-host tests with the `ok` test plugin and the built-in wasm; 8 MiB end-to-end settings call; secret-rule refusals |
| **6. Switch-over** (F + the S52.3a hand-overs) | registry routing, `NotYetSupported` removal, usage probes from the registry, disabled-id behaviour, library `CallCtx` threading | 20–28 | workspace tests (per `.claude/skill-bindings/qa.md`), parity through the plugin, live terminal lanes claude/codex (AC11), AC9 |
| **7. Native shrink + gate list** (G, H) | delete moved policy, gate file, re-measure store limits, records | 15–25 | grep gate, workspace tests, live lanes again |
| **8. UI** (I) | create-menu Loading/Error rows | unknown | vitest + GUI check |

Chunks 1, 2 and 3 can go to three coders at once. 4a and 4b can run in parallel after 3, if 4a lands the skeleton first, or if 4b starts once the skeleton exists. Total estimate: ~100–140 files.

## 3. Open design points
User-visible:
1. The create-menu look of Loading/Error rows (T-161 (1), TRD §5: mock-up + convention check before the frontend coder).
2. The 8 MiB partial-listing notice: its wording and where it shows. The TRD says the user is told.
3. A disabled built-in plugin disables the whole id, chat included ("like uninstalled"). The S52.2 hand-over mentions one error notification and a restart action, while the TRD says "No new UI". Confirm whether S52.3b includes the notification.
4. Stricter `extra_args` refusal (T-102), and a different cmd wrapping for shims (`/d /v:off /s` vs today's `/c`): recorded as intended. Tell the user.
5. Plugin install/activation model (the user's question): today a plugin is a folder in `<install>/plugins/` or `<data>/plugins/`, read at daemon start. It is listed through `harness.list` (create menu) with state loading/ready/error/disabled. There is no enable toggle and no plugin-manager screen. Data-folder plugins load as soon as their manifest and module are valid. "Disabled" means only the runtime trap-disable until restart. A manager UI or an opt-in toggle would be a new decision, outside the S52.3b TRD.
6. Release shipping: once terminal mode depends on `harnesses.wasm`, any release cut before S52.6 packaging must ship `plugins/builtin-agent-harnesses/`. Otherwise claude/codex become Error rows.

Internal:
7. Where the per-id routing lives (terminal → `PluginHarness`, chat → native `chat.legacy`): a composite `AgentHarness` in the daemon or in plugin-host. Also, how the non-WIT trait methods for terminal mode are answered (`open_spawn`, `transport_shape`, `capabilities`, `input_encoder`, `turn_classifier` — claude's `classify_turn` — and `session_id_source`) from the manifest plus named mechanisms.
8. Guest code: copy the native logic (the TRD's assumption, guarded by goldens) or extract a pure crate that builds for host and wasm. Today's policy modules use `engram_dashboard_platform::shell::text_is_cli_safe` and the agent crate types, so either way it is a port.
9. `CommandSpec` shape for a console line (enum vs extra field). There are 79 `CommandSpec {` literals in 24 files: an added field touches them all, while an enum launch with a constructor touches fewer.
10. `SettingsView::backend()` lifetime (`&'static str` → `&str` or an `Arc<str>`).
11. Usage: map plugin ids onto the existing `UsageVendorKey` while the usage wire stays unchanged until S52.6. Also, how a probe-spec runner fits `ProbeEnv`'s deadline and kill rules (`finish_after_answer`).
12. Mechanism export API from the agent crate: parametrized by the manifest's `dir_env`/`dir_default`/`subdir`/`field`, with no vendor literals at the call site.
13. Load pool: `std::thread::available_parallelism`, with a cap parameter for tests. The built-in manifest is admitted first and modules load in parallel.
14. Fixture location shared by the agent goldens and the guest crate tests (the guest crate is outside the workspace).

## 4. Risks
- **Windows ConPTY raw command line.** portable-pty 0.8.1 builds the line itself. A platform spawn has to provide what `PtyTransport` uses today (`MasterPty` resize/reader/writer, `Child` wait/kill/pid, the `Reap` impl, the group join, and the drain-before-close rule of T-79). Either implement portable-pty's public traits over our own handles, or move `PtyTransport` onto platform types. The new `/d /v:off /s /c` wrapping changes the real command line for codex's `.cmd` shim. Only the `GetCommandLineW` probe and live lanes catch that, not the golden.
- **Golden parity.** codex `hook_assembly.rs` (2.3k lines), `settings.rs` (2k) and `cmdline.rs` (1k), plus claude `settings.rs` (1.5k), are re-implemented in the guest. The goldens must cover edge cases (hooks lines, command-line budget, frontmatter quirks), not only happy paths. The guest `FrontMatterParser` can drift from the host's (the asset library keeps its own).
- **Wasm build in CI.** The built-in crate builds in `target/wasm` (LNK1104 path rule). Every test job that touches the daemon or plugin-host needs build-plugins first (ci.yml and cross-platform.yml). A missing module turns claude/codex into Error rows and fails many tests at once. Guest unit tests run on the host target, outside the workspace (own lock, `--locked`).
- **Store limits and fuel re-measure.** The real guest is much bigger than the test plugins (tables, element counts, memory with an 8 MiB listing copied in). `MAX_TABLE_ELEMENTS` (10,000) and `MEMORY_LIMIT` (64 MiB) may need new values. `FUEL_PER_CALL` was measured on a tight loop.
- **Secret rule.** Every guest-bound string must be checked against the live bearer values, and placeholders substituted only after the call. A miss leaks the token into wasm memory or logs.
- **Latency on the launch path.** Every terminal spawn now does ≥ 2 guest calls (materialize, terminal-launch), plus settings calls in the library check. All of them go through one plugin thread with `MAX_WAITING`=4, so a burst of spawns (restore at boot) can get `Busy`. Check the boot restore of N agents.
- **Size.** Chunk 6 touches the daemon, agent, asset library and usage service at once. Keep the S52.3a hand-overs in it only if it stays ≤ ~30 files; otherwise split them into a chunk 6b.

Most expensive step of this survey: reading the plugin-host runtime/registry and the agent trait to map which trait methods reach the guest and which stay host behaviour.
