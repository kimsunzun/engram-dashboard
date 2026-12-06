# Chunk 7c handoff (S52.3b) — native settings views removed

Branch v0.5.0/feat/agent-harness-plugins, worktree I:/Engram/apps/engram-dashboard-wt3. Snapshots: refs/snapshots/c7c-p1
(Part 1 — oracle switch, views still present), refs/snapshots/c7c-p2 (Part 2 — deletion). Review runs on c7c-p2.
Gate end state: no harness-word-gate entry with until=S52.3b; REASONS native-harness = ['S52.5'].

## Module map
agent
- DELETED: `backend/claude/settings.rs`, `backend/codex/settings.rs`, `backend/codex/thread_lock.rs`, `tests/settings_golden.rs`
  (fixture `tests/fixtures/harness-golden/settings.json` stays as a frozen record — no regenerate path left).
- `claude/launch.rs` — gained private `merge` / `merge_two` / `without_repeats` (+ tests `merged`, `merge_cases`,
  `merge_follows_the_claude_rule`, `a_later_empty_allowed_mcp_servers…`, `a_later_list_adds…`). `Map` import added.
- `claude/mod.rs`, `codex/mod.rs` — no `settings_view`, no `mod settings`; headers say the view is the plugin's.
- `codex/cmdline.rs` — gained `reason` (pub(super)), `config_lines`, `split_config_line` (private, used by `config_args`);
  `cwd_reaches_codex_unchanged` deleted; terminal arms of `needed_with` / `counted_args_with` kept with a marker line.
- `codex/hook_assembly.rs` — terminal arm in `hook_assembly` kept, marker line added.
- `codex/launch.rs` — new private `accepts_skill_name` + `MAX_SKILL_NAME_CHARS` (chat rule, used at the skill-link loop);
  test `a_chat_skill_name_is_lowercase_ascii_digits_and_dashes_up_to_64`; tests call `cmdline::assembled(..).map(|a| a.notices)`.
- `codex/usage.rs` — owns `CODEX_HOME_ENV` (was thread_lock).
- `backend/settings_check.rs` — `normal_parts`, `is` deleted; module doc / trait doc / `infallible_settings_view!` doc reworded
  (no harness of this crate has a view; macro is for test views).
- `backend/mod.rs` tests — removed `settings_views`, `uses_mail` helpers and 3 tests (priming tripwire, hooks tripwire,
  keyed-by-id). `backend/harness.rs` doc points to the plugin-host tripwire. `backend/native.rs` docs: no settings view.
- `tests/harness_golden/mod.rs` — comment only (compiled by plugin-host via #[path]).
asset-library
- `backends.rs` — `AgentBackends::native()` deleted. `fake`: `Registry::builtin_like()` / `builtin_like_and(extra)` (replace
  `real_and`), `ViewPort` (HarnessLookup over the built-in ids, handles carry `ViewHarness` → Scripted view; used by the
  AgentBackends tests), `Scripted.shape` + `Shape` + `Scripted::claude_like()` / `codex_like()` and helpers (`cmd_safe`,
  `codex_like_json_set`, `codex_like_walk`, `codex_like_skill`, `codex_like_config_args`, `instruction_row`, …).
- All 41 `AgentBackends::native()` test sites → `Registry::builtin_like()` (agent_edit, builtin, catalog, create, edit,
  format/read, host, launch, lib, ops, relink, resolve, validate). `builtin.rs` `Phases.inner: Registry`.
- `format/frontmatter.rs` — 5 codex row tests + `codex_format` helpers removed; module doc says the built-in views use the
  guest parser. `builtin.rs` — shipped-priming test removed (moved). 12 tests renamed to the mechanism (list in the
  Part 1 report; e.g. `a_terminal_note_is_named_…`, `a_field_the_command_line_guard_refuses_is_a_problem_at_its_line`).
plugin-host `tests/builtin.rs` (new tests)
- `the_shipped_priming_fits_the_builtin_codex_terminal_command_line`, `every_builtin_harness_with_a_settings_view_takes_mcp_and_mail`
  (uses `registry.agent_harness(id)` = routed harness), `every_builtin_mode_that_loads_no_hooks_names_them`,
  `settings_golden::the_builtin_settings_answers_reproduce_the_settings_golden`.
guest `plugins/builtin-agent-harnesses`
- NEW `tests/codex_skill_rows.rs` (the 5 asset-library frontmatter rows, guest `YamlFrontMatter` + codex check, same names).
- NEW `tests/codex_settings.rs` (9 ports of native tests without a golden twin: OS name rule for `.agents/skills` and
  AGENTS(.override).md, parse-call counts via a `Counting` parser, blank short description).
- `src/claude/settings.rs`, `src/codex/settings.rs` — line-2 pointers and the CODEX_HOME_ENV comment reworded.
daemon
- `src/lib.rs` tests — `production_wiring` now wraps `production_wiring_over(layout, port)`; new
  `production_wiring_with_builtin(layout)` used by `the_production_wiring_plugs_the_library_with_the_builtin_priming` and
  `the_production_manager_launches_through_the_kept_library_service` (they needed a real settings answer).
- `src/bin/roundtrip_smoke.rs` — new `builtin_harnesses(data_dir, control)`; run() creates the ControlRegistry before the
  library, library + command table use that port; missing module → SETUP-SKIP (header updated); tests use `test_harnesses()`
  (OnceLock, module loads once).
other
- `scripts/harness-word-gate.txt` (4 S52.3b entries gone; `native.rs:17` → `:18` — doc line added), `.mjs` REASONS + comment,
  `src/util/harnessWordGate.test.ts` (2 spots), `.github/workflows/ci.yml` (platform gate 4/6 lists lost codex/settings.rs),
  `docs/reference/architecture.md` I13 (NativeHarnesses has no settings view), `docs/testing-strategy.md` (thread_lock line).

## Promise comments added (where → what they point to)
- asset-library `launch.rs` above `merge_instructions` → plugin-host `tests/builtin.rs` rebuilds this text + `with_note` +
  `count_note` for the shipped-priming test (literal copy there, comment points back).
- agent `codex/launch.rs` above `accepts_skill_name` → guest `codex/settings.rs` `accepts_skill_name` (chat) must agree until S52.5.
- agent `tests/harness_golden/mod.rs` top → plugin-host includes it by #[path]; only agent/platform/serde/serde_json/uuid deps.
- agent `claude/mod.rs` (accepts_mcp_config comment) and `harness.rs` doc → plugin-host tripwire
  `every_builtin_harness_with_a_settings_view_takes_mcp_and_mail`.
- marker on the 3 terminal arms: "no production caller since S52.3b chunk 7c (chat fixes the mode to StreamJson); removed with
  chat.legacy in S52.5" (main decision; ADR-0459 rejection rationale no longer holds — main records it).

## Scripted shapes (asset-library `backends.rs` fake)
- `Plain` = the old fixed answers (RULES.md row, `bad` names, `blocked` paths, `<word>-*` codes).
- `ClaudeLike` (`Scripted::claude_like()`, word claude, append=true): loads everything in both modes, no notice codes, no
  listing at launch / nothing carried (top-level CLAUDE.md is the preview row), folder path with `%` or a cmd char (no space)
  blocks, no skill check, `command_line_args` Ok([]).
- `CodexLike` (`Scripted::codex_like()`, word codex, real codes CODEX_TERMINAL_OMITTED / _FOLDER_OMITTED / CODEX_SAME_NAME_SKILLS,
  hooks_omitted None): terminal = BuiltinPrimingOnly + hooks; chat names `[a-z0-9-]` 1–64; skill format via the caller's
  parser (`---` fences, `codex-skill-description-empty`, …); folder chat set = top-level AGENTS.md + `.agents/skills` root and
  every SKILL.md under it (no hidden folders; links unsure); native roots `<CODEX_HOME|home/.codex>/skills`, `<home>/.agents/skills`,
  per-folder `.agents/skills` · `.codex/skills`, marker `.git`; terminal cwd/priming simplified cmd rule
  (`codex-working-folder-unsafe`, `codex-priming-unsafe-char`); raw settings = `-c` lines (`codex-config-not-a-list`,
  `-line-invalid`, `-unsafe-char`). Simplified copies — real rules = guest golden + plugin-host real-module replay.

## plugin-host settings replay (`mod settings_golden` in tests/builtin.rs)
- Ports the old agent settings_golden `run()` (types Case/Input/Call/Listing…, kind/why/reason/load_set) against the built-in
  module's `PluginSettingsView`; reads the fixture by include_str!; reuses harness_golden `at`/`fill`/`Norm`/`assert_replay`.
- 251/257 cases; asserts 13 exports per id. `PARSER_DEPENDENT` (6 ids, asserted to ask the parser) skipped: recorded answers
  come from the stand-in parser (e.g. `name: 123` error vs serde-saphyr text); guest golden.rs still replays them.
- `without_unpassed_odd_entries`: drops unsure rows the host adds for listed paths starting `../`, `./`, `/` with an
  `unreadable` why — host `settings_view.rs` `slash_path` refuses non-normal components and labels them "not valid Unicode"
  (wording bug recorded by main, out of 7c). Native views skipped such rows silently.
- native-skill-roots: the plugin reads `profile_env`, not the `env` closure → the replay passes the case env as both.
- OS_DEPENDENT (3 hook-budget cases) skipped off Windows as before.

## Test commands and run times (this machine, debug)
- `cargo test -p engram-dashboard-agent -- --test-threads=4` — ~70 s (lib 1773).
- `cargo test -p engram-dashboard-asset-library` — ~10 s run (1010) + build.
- `node scripts/build-plugins.mjs` then `cargo test -p engram-dashboard-plugin-host` — builtin target ~90 s (cold module load
  per test, no cache: `Builtin::load(None)`); whole crate ~3–4 min.
- guest: `cd plugins/builtin-agent-harnesses && cargo test --locked` — seconds.
- `cargo test -p engram-dashboard-daemon -- --test-threads=4` — ~3 min; the two `production_wiring_with_builtin` tests ~66 s cold
  (wasm cache `%TEMP%/engram-daemon-wiring-wasm-cache`), roundtrip_smoke tests share one load (`engram-roundtrip-wasm-cache`).
- `node scripts/harness-word-gate.mjs`; `npx vitest run src/util/harnessWordGate.test.ts` (38);
  platform gates 4/6: extract the `run:` block of 'platform gate 4:' / 'platform gate 6:' from ci.yml to a file and run
  `( . file )` from the repo root (rg is a shell function here); `cargo fmt --all --check`; guest `cargo fmt --check`.
- Not run: live lanes, roundtrip-smoke real run, GUI, clippy.

## Failed approaches / notes
- Plain Scripted under claude/codex names: 44 asset-library tests failed (they depend on claude/codex shapes) → shapes added.
- Replaying only front-matter-free cases left codex root-skills with 0 cases → replay all, skip an explicit PARSER_DEPENDENT list.
- plugin-host as asset-library dev-dep rejected: asset-library gate 2 counts dev deps (ADR-0311).
- Step 1 survey missed daemon `production_wiring` and `roundtrip_smoke` (NativeHarnesses + library) — found by the daemon run.
- A backslash-backtick cleanup pass in the REPL also stripped the backslash from one doc path in roundtrip_smoke `builtin_harnesses` (it reads `plugins` instead of `plugins\`) — harmless wording.
- Files written by the REPL are LF; git warns LF→CRLF (autocrlf), content unaffected.

## Open for review
- Tripwire for MCP/mail now covers only the built-in ids (third-party plugins untrusted today).
- asset-library `YamlFrontMatter` has no production consumer (plugin views ignore the parser) — contract change out of scope.
- Stand-in shapes are simplified copies; their codes match the real ones so expectations stayed unchanged.
