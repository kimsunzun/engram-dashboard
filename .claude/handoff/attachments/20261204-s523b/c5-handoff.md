# Chunk 5 handoff (S52.3b) — PluginHarness implements AgentHarness

Commit 5f0b566a on branch s523b-c5, worktree I:/Engram/apps/wt3-c5 (not pushed). Not wired into the daemon (chunk 6).

## Module map
plugin-host (crates/engram-dashboard-plugin-host):
- src/agent_impl.rs — `impl AgentHarness for PluginHarness`. Helpers: `answered`, `unavailable`, `malformed`,
  `chat_not_supported`, `inside_launch_folder` + `is_device_name`, `default_launch`, `session_ref`, `guest_env`,
  `held_file_capture`, `empty_launch_kit`. Unit test for fs-op path rules.
- src/settings_view.rs — `PluginSettingsView` (SettingsView), `folder_listing` (8 MiB cap), consts
  `FOLDER_LISTING_CAP_BYTES`, `FOLDER_LISTING_PARTIAL`.
- src/usage.rs — `PluginUsageProbe` (UsageProbe).
- src/secret.rs — `LiveBearers` trait (pub), `BearerSlot` (OnceLock), `GuestBound` string walker for api records.
- src/convert.rs — added agent↔api conversions (launch kit/plan, artifacts both ways, mail attachment, Placeholders,
  settings records, probe script/output, observations, probe failures, failure_kind), `word()` interner, `utf8()`.
- src/harness.rs — PluginHarness gains `bearers: Arc<BearerSlot>`, `bearers()`, test-support `last_fuel_used()`.
- src/registry.rs — creates the slot, passes it to harnesses and imports; `set_live_bearers()` (pub, first call wins).
- src/imports.rs — `share_bearers`, `env_var`/`env_vars` methods withhold values holding a live token;
  `is_engram_name` now pub(crate).
- src/runtime.rs — HostState env imports go through the imports methods; test-support `last_fuel_used` seam.
- src/manifest.rs — held-file-thread-id `pattern` documented and validated at parse via the agent mechanism.
- src/lib.rs — header (deps now agent · agent-harness-api · base · platform), new mods, re-exports.
- Cargo.toml — + engram-dashboard-agent, serde_json, uuid(v4).
- tests/plugins/adapter/ — test plugin; tests/plugins/Cargo.toml member + Cargo.lock.
- tests/adapter.rs — integration tests (15).
agent (crates/engram-dashboard-agent):
- src/mechanisms.rs (new, `pub mod` in lib.rs) — `dir_from`, `inject_cli_entrance`, `PidJson`, `PidJsonSource`
  (moved from claude/session_file.rs), `resolve_in_dir`, `HeldFileThreadId`.
- backend/claude/session_file.rs — thin `ClaudeSessionIdSource(PidJsonSource)` with claude constants; tests kept.
- backend/codex/thread_lock.rs — `LockLayout` (dir_env, dir_default, subdir, extension), `LockLayout::codex()`,
  `plan_capture_in`; `plan_capture` wraps it; `scan_for_child` takes an extension; `lock_dir_under` is cfg(test).
- usage/probe.rs — `ProbeScript`/`ScriptFile`/`ScriptStep`/`ScriptOutput`, `run_probe_script`, `MAX_SCRIPT_GRACE`;
  `finish_after_answer` shares `drain_stdout`. usage/mod.rs re-exports.
- backend/settings_check.rs — `SettingsView::backend() -> &str` (macro too).
asset-library: backends.rs (4 test impls -> &str), edit.rs (`PreviewLoad.backend: String`), resolve.rs (owned id).
Other: ci.yml plugin-host gate 2 list + agent; docs/reference/architecture.md crate map line.

## AgentHarness method → source
- assigns_session_id: terminal mode && manifest terminal.new_session_args contains "{sid}".
- can_resume_stored_session: terminal mode && terminal.resume_args present. capabilities.session.resume = same.
- supports_control_channel = mail.cli_entrance; accepts_mcp_config = mail.mcp_terminal != none;
  writes_mcp_config_file = mcp_terminal == config-file ("args" → false); uses_mail = mail.cli_mail;
  reads_messages = mail.reads_messages (no mail table → true).
- materialize: guest "materialize" if overridden, else default {real: kit.plan.real}.
- build_spec: guest "terminal-launch" if overridden, else manifest default (cli + terminal.args + session args with
  {sid} + extra_args, profile env as given, cwd). Then host tail (below).
- precheck_control_endpoint: Ok for terminal, refused for chat (guest refusal happens in terminal-launch).
- resume_failure_kind: guest "resume-failure-kind"; words = AgentFailureKind variant names
  (NoConversationToResume, SpawnFailed, EarlyExitAfterResume), unknown → Other; not overridden → None.
- session_id_source: manifest pid-json → mechanisms::PidJson; held-file → None (capture runs in open_spawn).
- open_spawn: PtyTransport::open, then HeldFileThreadId::start_capture(spec.env, resume_session_id.is_some(), pid, sink).
- settings_view: always Some(PluginSettingsView). usage_probe: guest "usage-probe-spec" → PluginUsageProbe, else None.
- Chat mode: build_spec/materialize/precheck/open_spawn refuse ("chat mode is not supported by the plugin harness").
- Gotcha: PluginHarness has inherent raw methods `materialize` and `resume_failure_kind` with the same names as the
  trait's; call the trait via `AgentHarness::materialize(&h, ..)` or `backend::materialize(&h, ..)`.

## Secret rule flow
- Daemon must call `HarnessRegistry::set_live_bearers(Arc<dyn LiveBearers>)` (chunk 6). `appears_in(text)` never
  returns tokens.
- Before every guest call that carries strings, the adapter runs `bearers().check(export, &[inputs])`: no source →
  Unavailable (fail-closed); hit → Unavailable, reason names the call, never the token. Calls checked: materialize
  (LaunchReq), terminal-launch (LaunchReq + Artifacts), resume-failure-kind (evidence), all string-taking settings
  exports (folder listing, paths, raw json, command line, places, skill texts), usage-probe-spec (ProbeReq),
  usage-parse (ProbeOutput). Calls with no strings (mode only) are not checked. Default (non-guest) paths: no check.
- env-var / env-vars imports: ENGRAM_* dropped (existing) and values/names holding a live token withheld (warn log).
- Profile env to the guest: ENGRAM_* removed (`guest_env`).
- Placeholders: per build_spec a fresh nonce: `{mcp_token:<nonce>}`, `{mcp_token_env:<nonce>}` in MailAttachment.
  After the guest answers, args and env values get token / "ENGRAM_TOKEN"; then `mechanisms::inject_cli_entrance`
  adds ENGRAM_TOKEN, ENGRAM_CONTROL_URL, ENGRAM_CLI_EXE and the PATH prepend. Then resolve_program(final env) →
  launch_command → CommandSpec::from_launch.

## Settings 8 MiB cap (settings_view::folder_listing)
- Budget = 8 MiB for the whole record (entries + paths + texts + error strings), 16 bytes overhead per record.
- Entries first; each file entry reserves room for a PARTIAL text record. Entry not fitting (or non-UTF-8 path) →
  left out → appended to the answer as unsure Unreadable(FOLDER_LISTING_PARTIAL).
- Texts: real text if it fits, else Err(FOLDER_LISTING_PARTIAL); a file is not read once no text can fit.
- Paths go to the guest joined by "/". Not overridden → FolderLoadSet::default().
- Defaults of a non-overriding view: loads BuiltinPrimingOnly/no skills/no hooks, accepts names, no blocks, empty
  notice codes, listing_at_launch false, NotChecked, no args/notices, instructions_append false, no native roots.

## Probe runner (agent usage::run_probe_script)
- require_time_left → ScratchDir → place files (plain relative paths only, else Spawn error) → ProbeCommand
  (program/args never a console line; env_remove = exact names + inherited names matching an exact entry or prefix,
  ASCII case-insensitive, minus env_keep, env_set applies after).
- Steps: write-line, wait-for (own timeout, capped by deadline), close-stdin. Answered = last wait-for matched.
- Deadline before answer → Err(Timeout) (usage-parse not called). After answer: close stdin, drain, wait exit within
  min(grace, 5 s, deadline); running out is not a failure (exit None). Not answered: drain + wait_exit to deadline.
- Note: a wait-for timeout kills the child (ProbeChild contract), later reads return Timeout before the deadline.
- PluginUsageProbe: spec fetched once in usage_probe(ctx); policy from timeout_ms/cooldown_ms; key = harness id
  (interned); usage-parse not overridden → Unsupported (checked before running); parse unavailable → ProbeError::Io.
- env-keep: ProbeScript.env_keep exists; convert.rs sets it empty until chunk 4a's WIT field lands (the
  destructuring of api::ProbeSpec will then fail to compile → wire it).

## Mechanisms API (agent::mechanisms)
- `dir_from(env_value, dir_default, home)`: env non-empty wins; "~" / "~/x" under home; absolute path; else None.
- `PidJson{dir_env,dir_default,subdir,field}.session_id_source(agent, pid, sid)` — reads <dir>/<subdir>/<pid>.json,
  fields "pid" + `field`; daemon env only.
- `HeldFileThreadId::new(dir_env, dir_default, "<folder>/{sid}.<ext>")` (folder plain, no braces/..; ext no dots)
  and `.start_capture(child_env, resumes_by_argv, child_pid, sink)`; child env var wins over ours.
- `inject_cli_entrance(env, endpoint)` — wrapper of backend::inject_cli_entrance.

## Design gaps raised (need main's decision)
1. Trait materialize has no agent id/epoch/session/profile env/control: its LaunchReq carries "", 0, Fresh, [], None;
   so no placeholders exist then and write-file contents are never substituted. build_spec has no kit: its LaunchReq
   kit is empty; materials reach terminal-launch only as artifacts.
2. Secret rule needs all live tokens; added LiveBearers port; fail-closed until set (affects settings calls too).

## Open doubts
- Profile ENGRAM_* keys never reach the child on the guest path (native passes them).
- user-cli-path always None (AgentLaunch has no CLI path).
- native-places.profile-env empty (NativePlaces.env is a closure) → guest falls back to daemon env.
- ProbeOutput.stderr_lines = stderr tail length (lower bound).
- usage-parse unavailable maps to ProbeError::Io.
- open_spawn resumes_by_argv approximated as resume_session_id.is_some().
- word() interner leaks each distinct word once (cap 1024 words, 128 bytes).
- pid-json generic parse no longer fails on wrong-typed version/updatedAt (native struct did).
- mcp_terminal="args" → writes_mcp_config_file false: no dedicated test.
- convert.rs comment "until then nothing is kept" for env_keep is transient.
- Clippy -D warnings already fails in platform/command (pre-existing; CI does not run clippy).

## Test plugin `adapter` (tests/plugins/adapter)
- Harness `full` overrides: materialize, terminal-launch, resume-failure-kind, usage-probe-spec, usage-parse,
  settings-notice-codes, settings-folder-load-set, settings-working-folder-blocks. Harness `bare` overrides nothing.
- materialize: writes settings.json ("cwd=.. instructions=.."), links kit skills; extra args --escape (write
  ../outside.json), --link-outside (link to cwd), --refuse (guest err).
- terminal-launch: program = profile env ADAPTER_PROGRAM; args --bearer=<token placeholder> + artifacts.args +
  extra; env SESSION, TOKEN_VAR, MCP_CONFIG + profile env.
- folder-load-set returns skill_names[0] = ("total", bytes received). working-folder-blocks reads env var named by
  cwd's last name (code "seen:<v>"/"unset"). usage-parse: line with "rate" → RateLimited(1500) else observation.

## Build / run (worktree I:/Engram/apps/wt3-c5)
- `node scripts/build-plugins.mjs` (builds test plugins into tests/plugins/*/plugin.wasm, gitignored) — needed
  before plugin-host and daemon tests.
- `cargo test -p engram-dashboard-plugin-host` (78 tests: 54 unit, 15 adapter, 9 registry).
- `cargo test -p engram-dashboard-agent -- --test-threads=4`, `cargo test -p engram-dashboard-asset-library`,
  `cargo test -p engram-dashboard-daemon -- --test-threads=4`. Never bare `cargo test` at root.
- `node scripts/harness-word-gate.mjs`; gate 2: `cargo tree --locked -p engram-dashboard-plugin-host --depth 1 ...`.

## Gotchas
- Running agent tests rewrites crates/engram-dashboard-agent/bindings/*.ts with LF endings — restore with
  `git checkout -- crates/engram-dashboard-agent/bindings` before committing.
- `rm` is blocked; use `bash ~/.claude/references/recycle.sh <path>`.
- Adapter tests copy the test exe as a fake program (EXE_SUFFIX); all temp files live under the Loaded root
  (removed on drop). Program path comparisons must use platform `same_path` (PATHEXT case: .EXE).
- New test plugin needs a member line in tests/plugins/Cargo.toml (lock updates on build).
- 8 MiB test asserts < 2.5 s and fuel < FUEL_PER_CALL/2 via test-support `PluginHarness::last_fuel_used`.
