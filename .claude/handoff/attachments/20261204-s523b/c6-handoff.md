# Chunk 6 handoff (S52.3b) — switch-over: the registry serves the built-in plugin

Branch v0.5.0/feat/agent-harness-plugins, worktree I:/Engram/apps/engram-dashboard-wt3, base HEAD 70c8a896, uncommitted
(27 modified + 2 new files). All touched crates green locally; live lanes and the release build not run.

## Module map
plugin-host (crates/engram-dashboard-plugin-host):
- src/routed.rs (new) — `RoutedHarness { plugin, chat }`: methods taking an AgentLaunch go by mode (`by_mode`: StreamJson →
  native chat path, Terminal/None → plugin); mode-independent answers (control/mail axes, resume_failure_kind,
  session_id_source, settings_view, usage_probe) → plugin; turn_classifier / wrap_input_turn / input_echo_event → chat.
- src/registry.rs — `BUILTIN_PLUGIN_FOLDER` ("builtin-agent-harnesses"); scan admits `<install>/plugins/<that>` first and
  exempts it from `reserved`; `Plugin.builtin`, `builtin_ids`, `HarnessRow.builtin`; `is_builtin(id)`;
  `agent_harness(id)` (RoutedHarness when built-in and manifest chat.legacy is known, else the PluginHarness);
  `launch_modes(id)` (terminal if terminal table, chat only if routed); private `legacy_chat(id)`.
- src/agent_impl.rs — `terminal_spec`: profile `ENGRAM_*` entries collected before the guest call and re-added (guest path
  only) before inject_cli_entrance; `resume_failure_kind`: empty evidence → Ok(None), no guest call.
- src/harness.rs — test-support seam `raw_usage_parse`.
- src/lib.rs — header line; `mod routed`; exports `RoutedHarness`, `BUILTIN_PLUGIN_FOLDER`.
- tests/builtin.rs (new, real harnesses.wasm) — load time cold/warm (printed), routing parity, fuel on an 8 MiB listing and
  a full probe output. tests/registry.rs — built-in admitted first / reserved ids / legacy only for built-in.
  tests/adapter.rs — profile ENGRAM_* now asserted to REACH the child (value is a live token → proves the guest never saw it).
agent:
- backend/native.rs — `legacy_chat(mechanism)`: "claude-stream-json" → ClaudeBackend, "codex-app-server" → CodexBackend.
- harness_lookup.rs — `HarnessUnavailable::NotYetSupported` → `Untrusted` (ADR-0453); known() doc.
- backend/mod.rs — `live_resume_failure_kind` (Err → None).
- manager.rs — early_activation_verdict uses live_resume_failure_kind; `continues_conversation(resume_session_id)`
  (nil = false); source-text test string updated; new tests for both.
- usage/probe.rs — `impl UsageProbe for &'static P` (static probers into Arc lists).
- commands.rs — test double / test names renamed to untrusted.
asset-library:
- launch.rs — `FolderReads.unanswered: Vec<(PathBuf,String)>`; `unanswered_in(&FolderLoadSet)`; used in folder_phase and
  native skill roots. edit.rs — preview uses unanswered_in. resolve.rs — second for_word acquisition: Unavailable → fail
  closed (harness-unavailable row). backends.rs — Untrusted arm; test fake `Scripted.reads_every_file`.
daemon:
- harnesses.rs — rewritten: DaemonHarnesses get/known/list over the registry (no native_registration any more);
  `DaemonBearers` (LiveBearers: control tokens + daemon token); `usage_probes(&Arc<dyn HarnessLookup>)`,
  `PortUsageProbe`, `DEFAULT_USAGE_POLICY` (900 s / 30 s), `interned`; tests rewritten (manifest-only temp built-in).
- lib.rs — `set_live_bearers(DaemonBearers)` right after scan_plugins; `UsageInputs.probes` from harnesses::usage_probes.
- control/registry.rs — `holds_live_token(text)`. usage_service/{mod,fakes}.rs — probes `Vec<Arc<dyn UsageProbe>>`.
- data_dir.rs — doc of find_install_plugins_dir; test pinning `$PluginsDirName`/`$BuiltinPluginName` in build-release.ps1.
- connection_core.rs — test double WithAnUntrustedPlugin. tests/launch_kits_live.rs — see "Not run".
scripts/docs: build-release.ps1 (step 0.5 build-plugins after deleting the old wasm; ships plugin.toml + harnesses.wasm;
manifest tripwire covers plugins/); harness-word-gate.txt (native.rs:89 → :101); architecture.md I13 paragraph.

## Rules other code relies on (promise comments)
- Secret rule before any guest call: daemon lib.rs comment above `set_live_bearers` (ADR-0438); DaemonBearers doc.
- Untrusted refused before any wait / no code run: harnesses.rs `get` + `known` comments (ADR-0453).
- Built-in admitted first, alone holds reserved ids: registry.rs header + scan comment (ADR-0436 · ADR-0441).
- Nil resume id rule shared three ways: manager.rs `continues_conversation` doc names plugin-host `resume_handle` and
  codex `resume_argument` (ADR-0218).
- FolderReads relevance relies on views naming failed reads in `unsure`: launch.rs `unanswered_in` doc (ADR-0438).
- Live poll Err = not settled: backend/mod.rs `live_resume_failure_kind` doc (ADR-0441).
- Release folder names = daemon/plugin-host constants: build-release.ps1 header + data_dir.rs test.
- Usage cell cooldown fixed at service construction: harnesses.rs `DEFAULT_USAGE_POLICY` doc.

## Decisions from main (applied)
RoutedHarness in plugin-host; early_activation_verdict fix; resolve.rs fail-closed; usage default policy; measure load
time, LOADING_WAIT unchanged; third-party harnesses not launchable (Untrusted, selectable=false, test pins it);
FolderReads as proposed; live lanes through DaemonHarnesses + claude terminal scene L8; build-release change (not run).

## Deviations / interpretations (main to confirm)
- Untrusted also at `known()` (not only get): third-party ids behave at the doors and in the library exactly as
  NotYetSupported did (Unknown answer, absent from Backends::all). "known() Ok for every admitted id" holds for built-in ids.
- PortUsageProbe: lazy per-id wrapper (the usage service is built before modules load); first-query deadline =
  min(env deadline, entry + found prober timeout); the guest's cooldown is ignored until S52.6.
- continues_conversation: nil check in the manager, no new trait method.
- FolderReads rule placed in asset-library (where the poisoning is), no SettingsView trait change.
- Item 8 (/d /v:off /s /c) needed no code: the plugin build_spec already does it.

## Measured
- Built-in module load: debug cold 44.4 s (59 s under parallel tests), warm 247 ms; release cold 3.43 s, warm 36 ms.
  Release cold > LOADING_WAIT (2 s): a wake within ~3.4 s of a first start / update / cache wipe fails "still loading".
- Fuel (FUEL_PER_CALL 2.5e9): claude folder-load-set ~446M (terminal) / 445M (chat), codex ~246M;
  usage-parse (3.5 MB stdout, 256 KiB masked upstream text) claude 241M, codex 7.7M.
- Chat-mode settings goldens: covered for both ids (fixture harness-golden/settings.json; the guest replays all, 0 skipped).

## Test commands run (all green)
build-plugins; cargo test -p plugin-host (64+23+4+1+10); -p asset-library (1006); -p agent --test-threads=4 (lib 1926);
-p daemon --test-threads=4 (lib 741); launch_kits_live --no-run; harness-word-gate PASS; cargo fmt --all --check clean.

## Not run
- Live lanes (launch_kits_live claude_/codex_ incl. new claude_l8, control_send, codex_launch_live, usage_probe_smoke);
  launch_kits_live only compiled. Its first run compiles the wasm cold into %TEMP%/engram-launch-kits-live-wasm-cache
  (debug: ~45-60 s).
- build-release.ps1; guest crate tests (guest untouched); clippy.

## Known doubts
- ADR-0453 says no third-party code runs before trust, but third-party modules still load and run overrides() at daemon
  start (pre-existing since S52.2; T-165).
- A release without the plugins/ folder → claude/codex are unknown ids (no row), not error rows.
- legacy_chat's words are covered by the native.rs file gate entry marked S52.3b; chunk 7 should give it an S52.5 entry.
- launch_kits_live command_line_holding now searches all processes (cmd.exe first); assert_console_wrapping only checks
  when the found line is a cmd.exe line (a directly installed claude.exe has no wrapper).
- RoutedHarness's mode-independent answers equal native today only because the manifest matches (pinned by
  tests/builtin.rs); a manifest change would change chat-mode axes too.
- Some edited files have LF in the working copy (git warns LF→CRLF); the content diff is normal.
- Remaining 6b items: LaunchKitSource::check CallCtx threading; no Loading wait under the library read lock (for_word).
