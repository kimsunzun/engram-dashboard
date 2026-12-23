# Handoff — S52.3b chunk 4a (built-in guest, claude half) → next coder (4a follow-ups + 4b codex)

Repo: I:/Engram/apps/engram-dashboard-wt3 (branch v0.5.0/feat/agent-harness-plugins). Nothing is committed yet; all of the work below is in the working tree.

## Crate: plugins/builtin-agent-harnesses (wasm32-wasip2, NOT a repo workspace member)
- `Cargo.toml`: has its own `[workspace]` (otherwise cargo complains about the parent workspace). Crate type `["cdylib","rlib"]`: cdylib = the
  component, rlib = what tests/ links. The api crate's `guest` feature is on ONLY for `cfg(target_arch="wasm32")`; the policy
  code uses the api crate's plain mirror records (`engram_dashboard_agent_harness_api::*`), so it builds and tests on the host.
  Dependencies: serde, serde_json (NO preserve_order — the goldens hold sorted key order), serde-saphyr =2.0.0 (same as asset-library,
  default-features=false, "deserialize"), chrono (default-features=false; for parse_from_rfc3339).
- `plugin.toml`: id builtin-agent-harnesses, wasm = "harnesses.wasm"; harnesses claude + codex (mail/terminal/chat tables).
- src/lib.rs: `overrides()` = claude × `claude::OVERRIDES` (18 exports: materialize, terminal-launch, resume-failure-kind,
  usage-probe-spec, usage-parse, 13 settings-*). Codex has no overrides yet, so the host answers codex from the manifest.
- src/os.rs: `Os` {Windows, Macos, Linux} + join (like PathBuf::join), same_path (ASCII fold on Windows), env_key_eq,
  forward_slash_text, normal_parts (Path::components rules), path_is_cli_safe. Every path operation takes the host OS as a value,
  because std::path in wasm follows unix rules.
- src/hooks.rs: port of agent `backend/hooks.rs` (placeholder rewrite + path_rule → Refusal{code,args}).
- src/frontmatter.rs: FrontMatterParser trait + Paths/Subagent/Skill front-matter types (copied from agent settings_check.rs) +
  YamlFrontMatter (serde-saphyr with the asset-library options()).
- src/usage_text.rs: ports of agent usage/{text,detail,normalize}.rs + base logging::mask_secrets (written by hand, no regex crate).
- src/claude/mod.rs: CLAUDE_PROGRAM, OVERRIDES, resume_failure_kind (→ "NoConversationToResume").
- src/claude/launch.rs: materialize (agent backend/claude/launch.rs) + terminal_launch (terminal branch of ClaudeBackend::build_spec)
  + allowed_tools (grants_to_allowed_tools). Ops: "settings.json" write, then "engram/skills/<name>" links; paths are relative to the launch folder.
- src/claude/settings.rs: agent backend/claude/settings.rs (one function per settings export, plus merge()). Reads file texts from
  FolderListing.texts; a missing text → Unreadable("the host passed no text for this file").
- src/claude/usage.rs: agent backend/claude/usage_probe.rs split into probe_spec() and parse(ProbeOutput).
- src/wit.rs (wasm only): the AgentHarnessPlugin impl + bindgen↔mirror conversions. Host imports used: ONLY `host::host_os()`.
  (env_vars was removed — see env-keep.) Non-claude / non-overridden exports answer cheap values and are never called.

## Build + CI
- scripts/build-plugins.mjs: WORKSPACES entries carry `single`; the built-in entry is single: true (the folder itself is the plugin folder).
  It builds into <repo>/target/wasm (LNK1104 path rule), copies the component as harnesses.wasm and checks engram:api-version.
- .gitignore: /plugins/builtin-agent-harnesses/harnesses.wasm.
- ci.yml (end of the backend job) and cross-platform.yml (after build-plugins): a new step that runs
  `cargo test --locked --target-dir ../../target/wasm` with working-directory plugins/builtin-agent-harnesses. The wasm build
  itself is the existing build-plugins step (both workflows). Another coder (chunk 5) edits the ci.yml gate lists — don't reflow them.

## tests/golden.rs (the replay)
- Reads crates/engram-dashboard-agent/tests/fixtures/harness-golden/*.json by relative path; claude/* cases only; skips the
  fixture's native_cases ids. Every case runs with OS = Windows (the recording OS) whatever OS the test runs on.
- Comparison = each fixture's `comparison` text: guest_expectation() applies the rules to EXPECTED only (host_replaces,
  strip_prefix, placeholder (replacen 1), remove_env, unprepend_path, skip) and then removes the skipped members; guest_matches() takes off
  only the skip{guest_may_carry:true} members from the guest side, then compares exactly.
- Normalization: at() builds Windows paths from <root>/… under `\\localhost\golden\root`; norm_text = port of agent
  tests/harness_golden/mod.rs Norm (root only — the session-flags forms are NOT ported; codex needs them, see Norm::build + fill()
  there); norm_path also turns \ into /. Refusals that hold "hook-path-unsafe" and write_file contents are kept as written.
- Numbers: the guest JSON goes through text (as_written) so 12.0 vs 12 compares the way the fixture writer printed it.
- materialize: answer = {ops, result:{ok:{artifacts, launch}}|{err}}. If an op would be refused by the host confinement
  (host_refuses_op: empty/./../trailing dot or space/':' word), there is no launch (the host never calls terminal-launch).
  The session is Assigned(fresh)/Resume(stored); mail comes from constants.endpoint when launch.control.
- usage: claude_usage_probe_spec_is_the_pinned_spec compares the spec with constants.probe_specs.claude (request id → <request-id>).
  usage_answer replaces <request-id> in the input, runs host_run() (a port of the WIT host rules in agent usage_parse_golden.rs host_run;
  verdict answered/not-answered/host-timeout; probe_output with all 7 WIT fields incl. read_error, stderr_lines), then parse().
- settings: StandIn parser answers from the case's front_matter list; a question the native view never asked panics.
- Counts now: materialize 21 replayed / 4 skipped (chat), resume 13/0, settings 67/0, usage 43/0 → 144 / 4.
- Chunk-3 fixtures are uncommitted and under re-review; the coordinator will report changes. Re-run the replay when they change.

## env-keep change (main decision, option a)
- WIT probe-spec gained `env-keep: list<string>` (exact names never removed; the guest never reads values); the api mirror
  ProbeSpec.env_keep + round-trip test; plugin-host convert.rs:204 got the pass-through `env_keep: same` only.
- The claude spec: env_remove [], env_remove_prefixes ["CLAUDE"], env_keep ["CLAUDE_CONFIG_DIR","CLAUDE_CODE_OAUTH_TOKEN"].
- The host side of env-keep is chunk 5's (it should compare case-insensitively on Windows — native did).
- Also a WIT doc fix: mail-attachment now says the host sets ENGRAM_TOKEN/ENGRAM_CONTROL_URL/ENGRAM_CLI_EXE and prepends the CLI folder
  to PATH (ADR-0208).

## Open doubts / coder-chosen values (still open)
- same_path folds ASCII case only on Windows (the host uses the OS uppercase table); this agrees whenever one side is ASCII.
- is_yaml_value uses serde IgnoredAny; the host uses its own Node tree. Not checked that both refuse the same texts (codex uses it!).
- usage-parse takes the WIT first read_error; native kept the last one (differs only with ≥2 read errors).
- Usage request id is a FIXED uuid (claude::usage::REQUEST_ID): the guest is stateless between probe-spec and parse.
- The guest itself masks, replaces and truncates upstream text (the goldens expect masked text); the WIT says the host masks it too
  (idempotent).
- terminal-launch uses user_cli_path when set, else "claude" (native always used "claude"). claude gets no command-line budget check.
- The harnesses.wasm size of 1.68 MB (default release profile) is not measured against the store limits / fuel (item H).
- Manifest values I chose: codex session_id_source pattern "thread-writer-locks/{sid}.lock"; codex legacy "codex-app-server";
  codex adapter "codex-acp" + config_options mode "agent-full-access"; claude/codex chat = adapter + legacy (the parser needs
  exactly one of adapter/command); no display tables; codex has no cli_env/env_remove.
- resume failure word = "NoConversationToResume" (AgentFailureKind variant name) — chunk 5's mapping must accept it.
- materialize: malformed raw/hook JSON in the request → new Err texts (native took parsed values).
- Host must pass read_error to usage-parse (chunk 5).

## Gotchas
- Files written via the REPL get LF; git warns "LF will be replaced by CRLF" — harmless.
- Cargo.lock was SEEDED by copying the repo Cargo.lock and letting cargo prune it, so the shared crates match the workspace versions
  (e.g. granit-parser 2.0.0, serde_json 1.0.150). If you add a dependency, seed it the same way; don't run `cargo update`.
- Always pass `--target-dir ../../target/wasm` (host tests too) — short path, shared with build-plugins.
- Clippy both targets: `cargo clippy --target-dir ../../target/wasm --all-targets` and
  `cargo clippy --release --target wasm32-wasip2 --target-dir ../../target/wasm` (wit.rs only compiles for wasm).
- The worker rm-guard blocks shell commands with an unterminated backtick in grep patterns — keep shell lines simple.
- Don't use bare `cargo test` at the repo root (qa.md). Plugin-host tests need build-plugins first.

## For the codex port (4b)
- Sources: agent backend/codex/{launch,settings,cmdline,hook_assembly,usage_probe,mod}.rs, thread_lock.rs (codex_home_from),
  settings_check.rs. Sizes: hook_assembly ~2.3k lines, settings ~2k, cmdline ~1k — the biggest risk is golden parity.
- Command-line budget: guests size the line ASSUMING Windows console wrapping (cmd.exe /d /v:off /s /c "…", see the WIT launch-spec doc);
  the codex budget counts the session-flags source per trust key (os_dependent cases); the replay must port Norm's session-flags
  forms and `fill()` ({session-flags} input → C:\<session-flags>\config.toml on Windows).
- codex terminal --cd uses cwd; budget cases use a relative cwd.
- Placeholder rule: codex writes {mcp_token_env:<nonce>} where native wrote ENGRAM_TOKEN in bearer_token_env_var='…' — the
  fixture rule `placeholder` replaces ONE occurrence on the expected side; the guest must write the placeholder from
  mail.token_env_placeholder. New case codex/terminal/caller-literal-engram-token-with-control exists.
- codex settings need is_yaml_value (see doubt) and skill naming; native-skill-roots reads CODEX_HOME from places.profile_env
  (else the env-var import is allowed — it's not a secret, but the guest must not enumerate env).
- codex materialize reads the instructions text from kit.instructions_text (the native read a file).
- Add the codex pairs to OVERRIDES (a separate list per harness) and dispatch on the harness in wit.rs; extend claude_cases() in
  golden.rs to cover codex cases (and their native_cases).
