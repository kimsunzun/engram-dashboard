# Handoff — S52.3b chunk 4b (built-in guest, codex half) → next coder (review fix rounds)

Repo: I:/Engram/apps/engram-dashboard-wt3 (branch v0.5.0/feat/agent-harness-plugins). Nothing committed. All work is in
plugins/builtin-agent-harnesses/** (crates/** untouched). Read c4a-handoff.md first for the crate layout and the claude half.

## State
- Green: guest unit 53 + golden 11 (cargo test --locked), clippy host --all-targets and wasm32-wasip2 (-D warnings),
  node scripts/build-plugins.mjs, cargo test -p engram-dashboard-plugin-host (46 unit + builtin_manifest + 9 registry).
- Claude half unchanged (no claude/* file touched); claude replay still 144 / 4.
- Main's decision: codex wait-for texts stay "id":1 / "id":2 as the golden pins them ("id":10… risk accepted, T-163).

## New modules (src/codex/) — what each ports, from crates/engram-dashboard-agent/src/backend/codex/
- mod.rs: constants and helpers from codex/mod.rs: flags (--cd, -s workspace-write, -a on-request, resume, -c),
  ORIGINATOR_ENV + originator_marker, MCP override (mcp_attachment / mcp_override_value), resume_argument,
  resume_failure_kind ("no rollout found" → NoConversationToResume), OVERRIDES (same 18 exports as claude).
  Internal Reason {code, args: Value, line} with into_wit() / described() ("<code> <args JSON>", native refusal form).
  MCP attachment needs a grant Mcp{server:"engram"} (native grants_mcp_send); writes mail.token_env_placeholder where
  native wrote ENGRAM_TOKEN; TOKEN_ENV ("ENGRAM_TOKEN") is used only by the budget count (value after substitution).
- cmdline.rs: codex/cmdline.rs (config_args, priming_value, cwd_reaches_codex_unchanged, assembled, fits_with, units,
  counted_args_with). config_lines + split_config_line moved here from native settings.rs. Line = borrowed WIT
  command-line (mode: LaunchMode; Chat = native StreamJson). Resume id counted as the nil-uuid text.
- hook_assembly.rs: codex/hook_assembly.rs with Os passed as a value (session_flags_source, commandWindows).
  Hook definitions arrive as definition_json, parsed at the rewrite step; rewrite = crate::hooks::rewrite.
  toml crate parses raw hooks lines; sha2 for trust hashes and the raw-trusted digest.
- launch.rs: codex/launch.rs materialize (terminal + JSON/chat branches) and the terminal branch of
  CodexBackend::build_spec → terminal_launch(req, artifacts). Instructions text from kit.instructions_text (native
  read the file). JSON skill links = link-dir ops "engram/skills/<name>" (relative), roots absolute.
- settings.rs: codex/settings.rs (all 13 settings-*). Texts from FolderListing.texts (first wins; missing →
  Unreadable("the host passed no text for this file"), same as claude). native_skill_roots takes a daemon_env
  closure: CODEX_HOME from profile_env (last match, OS key rule; empty = unset → home/.codex), else daemon_env.
  per_folder written with os.join (backslash on Windows), as native Path::join did.
- usage.rs: codex/usage_probe.rs + bucket rules of codex/usage.rs + protocol.rs classify / RateLimitSnapshot.
  probe_spec = constants.probe_specs.codex (env_remove/prefixes/keep empty; grace 2000, timeout 30000, cooldown 15 min).
  parse: walk stdout lines, reply to id 1 first, then id 2 in later lines; error reply → classify_rpc_error; our id
  with a broken envelope → parse error; no reply → exit None=Timeout, not_installed, read_error|write_error → Io,
  else Upstream("codex ended without a usage response (exit code N)").

## Other changed files
- lib.rs: pub mod codex; CODEX const; overrides() = claude pairs + codex pairs; header comment updated.
- wit.rs: enum Harness {Claude, Codex} + harness(id); every export dispatches; unknown id → old cheap fallbacks.
  settings-native-skill-roots passes &host::env_var as daemon_env. New command_line() wit→mirror conversion.
  chat-launch / permission-answer / usage-from-meta still not overridden.
- os.rs: added text_is_cli_safe (cmd chars + control chars = platform rule) and Os::is_absolute (simplified:
  Windows drive + ":" + separator or two leading separators; else leading "/").
- frontmatter.rs: is_yaml_value parses into YamlNode (copy of asset-library format/tree.rs NodeVisitor, keep-in-sync
  comment) + unit rows copied from the host test. NOTE: the old IgnoredAny also passed all 12 rows and 34 extra probe
  texts (big ints, tags, merge keys, duplicates) — no divergence observed; parity is by construction.
- Cargo.toml: sha2 = "0.10", toml = { version = "1.1", default-features = false, features = ["std","serde","parse"] };
  serde_json comment now also names codex hook lines / thread config / raw-hooks digest (sorted keys = goldens).
- plugin.toml: comment only (codex session args: nothing / "resume <sid>" first).

## tests/golden.rs changes
- cases_of(golden, harness) replaces claude_cases; replay(name, harness, answer).
- Normalization = port of agent tests/harness_golden/mod.rs Norm: Norm::root() (root + the session-flags source
  C:\<session-flags>\config.toml, backslashes doubled up to 3x, and doubled forms with < > as unicode escapes) and
  Norm::hooks() (session-flags only). hook_args, hook_config, write_file contents, hook-path-unsafe refusals and launch
  args starting "hooks." / "hooks=" use Norm::hooks; everything else Norm::root. fill()/fill_text() put the Windows
  source into {session-flags} inputs (materialize raw_settings values; settings command-line-args raw, command-line-fits
  config_args and hook definitions) — exactly where the native replay fills.
- reason_json now normalizes args (hook-path-unsafe via Norm::hooks). Malformed rows key changed "why" → "reason"
  (the native fixture key; no claude case has malformed rows). per_folder normalized with norm_path.
- materialize: codex session = Resume(stored) or Fresh (codex manifest has no {sid}); mcp_config_file per harness.
- usage: request-id token (<request-id>) only for claude; codex ids are fixed and not tokenized.
- Counts pinned per harness: claude materialize 21/4, resume 13/0, settings 67/0, usage 43/0 (144/4);
  codex materialize 45/35 (chat skipped), resume 11/0, settings 190/0, usage 23/0 (269/35).
  Renamed: only_claude_chat_cases_are_skipped_and_the_counts_are_pinned → only_chat_cases_are_skipped_and_the_counts_are_pinned.
- Mutation check done once (originator epoch, DEFAULT_CONTEXT_LIMIT, PLAN_MAX_CHARS, MAX_SCAN_DEPTH): codex
  materialize/settings/usage replays failed as expected; values restored.

## Doubts / coder-chosen values (open)
- Unrepresentable control URL → terminal-launch Err. Native refused it earlier in precheck_control_endpoint (before
  materialize). Chunk 5 may want a host-side precheck.
- Usage probe cannot refuse server requests mid-run (probe-spec has no such step); native refused them (-32601).
  Lines are still read correctly; a peer that waits for the refusal could stall until timeout.
- No warn logs: native warned when pass-through / preset -c overrode our mcp_servers.engram / developer_instructions
  key, and when materialize dropped a raw session-flags state entry (dropped_state_keys computed, not logged).
- clientInfo.version = this crate's CARGO_PKG_VERSION (0.1.0, pinned by the golden) — a plugin version bump fails
  codex_usage_probe_spec_is_the_pinned_spec.
- resume_argument: only a canonical hyphenated non-nil uuid (any case), written lowercase; else launches fresh.
  SessionRef::Assigned is treated as fresh for codex.
- New refusals (native never gets such input): hook definition_json not a JSON object → codex-hooks-unreadable
  {hook, definition:"not a JSON object"}; command-line-args raw_json not JSON → codex-config-not-a-list {};
  malformed raw setting value_json → "the codex raw setting from {source:?} is not JSON: …";
  instructions_file without instructions_text → "could not read the merged codex instructions {path:?}: the host
  passed no text for this file".
- JSON/chat materialize branch is ported but neither golden-replayed (fixture lists chat as native_cases) nor unit-tested.
- Os::is_absolute is simplified (not full std prefix parsing); used only for JSON skill roots.
- Measurements: harnesses.wasm 2,189,085 bytes (was ~1.68 MB); main core module table 481 (min=max) vs
  MAX_TABLE_ELEMENTS 10,000; initial memory 18 pages (1.125 MiB) vs MEMORY_LIMIT 64 MiB; 2 tables + 1 imported (11)
  vs MAX_TABLES 8. Runtime growth during calls (8 MiB listing) not measured (item H). Measured with a throwaway py
  script walking the component's core-module table/memory sections (no wasm-tools installed).
- Codex behaviour copied by hand from openai/codex (Apache-2.0), as the native files already were.

## Gotchas
- Cargo.lock seeding: to add a dependency, edit Cargo.toml, copy the repo Cargo.lock over the plugin's, run
  cargo metadata --offline (cargo prunes); check the git diff shows additions only. Never cargo update.
- Always --target-dir ../../target/wasm (host tests too); run from plugins/builtin-agent-harnesses.
- Clippy both: cargo clippy --target-dir ../../target/wasm --all-targets -- -D warnings, and
  cargo clippy --release --target wasm32-wasip2 --target-dir ../../target/wasm -- -D warnings (wit.rs is wasm-only).
  Newer clippy flagged collapsible_str_replace (cmdline priming) and unnecessary_sort_by (golden Norm) — fixed.
- Plugin-host tests need node scripts/build-plugins.mjs first. No bare cargo test at the repo root.
- Writing Rust via REPL template literals: backticks, backslashes and unicode escapes need care (the auto checker
  refuses backslash-u-hex in script text). rustfmt was run on changed files only.
- Files written via REPL are LF; git's CRLF warning is harmless.
