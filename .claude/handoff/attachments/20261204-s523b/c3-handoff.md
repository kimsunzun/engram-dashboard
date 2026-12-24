# C3-golden handoff (S52.3b chunk 3) — state after FIX round 1

All files are new and untracked. No production code or Cargo.toml was touched.
Root: I:/Engram/apps/engram-dashboard-wt3/crates/engram-dashboard-agent/tests/
Last state: the tree compiles; rustfmt --check is clean; the 5 golden targets pass (10 run, 5 ignored);
fixtures regenerated twice, byte-identical.

## Files
- harness_golden/mod.rs: shared helpers, pulled in by "mod harness_golden;" in each golden; #![allow(dead_code)].
  - FIXTURE_DIR = tests/fixtures/harness-golden.
  - root(): fake root, never on disk. \\localhost\golden\root on Windows, //localhost/golden/root elsewhere.
    Both are absolute, and both give the same forward-slash text, so hook commands rewritten with
    forward_slash_text and the codex trust hashes over them are identical on every OS.
  - at("<root>/a/b"): fixture path -> native path (root.join per part); any other text -> PathBuf as-is.
  - TempDir: real temp folder, removed on drop. Used by the codex instructions copy and the usage scratch root.
  - SESSION_FLAGS_INPUT = "{session-flags}"; session_flags_source() (C:\<session-flags>\config.toml on Windows,
    /<session-flags>/config.toml elsewhere; predicate = platform os::windows_paths()); fill()/fill_text() replace the
    input token with this OS's spelling.
  - Norm (output normalizer):
    - Each folder spelling becomes a token: <root>, plus any extra (e.g. <scratch>); also <session-flags>.
    - Forms per folder: native text; forward-slash text; both with every backslash doubled x1, x2, x3 (depth 0..3).
      Escape levels covered: {:?} Debug, a JSON string, a TOML basic string, and one of those nested in another.
    - Session-flags forms add < > written as \u003c / \u003e (the codex TOML hook-line writer escapes them).
      The escape backslash count = width/2 at depth >= 1.
    - Every form carries sep = backslashes per separator at its depth (0 for forward forms and session-flags).
    - After a token, walk() turns each backslash run of length >= sep into "/" + the rest of the run (an escape of the
      next char, e.g. Debug \t), and stops at a quote, CR, LF or end. Longest form wins.
    - path() also turns remaining native \ into / on Windows (relative listed paths such as .agents\skills).
    - Norm::hooks() = session-flags only, no root. Used for text holding a hook command rewritten with its folder,
      so a guest that keeps backslashes shows (R1).
  - OS_DEPENDENT_TOKEN; os_keyed(v) -> {"windows": v} on Windows, {"windows":"<os-dependent>"} elsewhere.
    - os_keyed_budget(reason): applies to code command-line-too-long with hooks_counted true. If args.needed exists it is
      wrapped; nothing is inserted.
    - os_keyed_budget_text(text): the same inside a refusal string ("needed":17990 -> "needed":{"windows":17990}).
    - for_this_os(v): identity on Windows. Elsewhere it rewrites every sole-key {"windows":...} object and the compact text
      inside strings to the token. assert_replay applies it to both expected and actual.
  - REGENERATE_ENV = ENGRAM_REGENERATE_GOLDEN; regenerate_requested(name) returns false (prints "skipped") unless =1, and
    asserts windows_paths().
  - assert_same_cases(name, golden, generated): ids in order, then inputs (R2).
  - GoldenFile { about, normalization, constants (Value, skipped when null), cases }; read_fixture, write_fixture
    (pretty + newline), assert_replay (Value compare, which ignores object key order; lists drifted cases with the current answer).
  - unwrap_console(program, args): strips the platform console_command wrapper (Windows cmd.exe /c). Native recording only.
- resume_failure_kind_golden.rs -> resume-failure-kind.json (24 cases). Kind = AgentFailureKind Debug name (= protocol wire
  spelling via stringify!). Markers are "no conversation found" and "no rollout found", lowercased contains.
- usage_parse_golden.rs -> usage-parse.json (66 cases).
  - ScriptedSpawner/ScriptedChild implement the public ProbeSpawner/ProbeChild; probes come from backend::usage_probe_for.
  - Playback: stdout lines; the read error is delivered before line read_error_at (null = after the last line);
    then end eof|timeout; exit {code, not_installed} or null (wait -> Timeout); write_error fails the first write.
  - claude draws a uuid request id: it is parsed from the first written line, <request-id> in stdout lines is replaced
    with it, and it is mapped back in written.
  - record_command records program/args/cwd/env_set and the scratch files, with <scratch> via Norm::with.
  - codex initialize carries agent CARGO_PKG_VERSION "0.1.0" (main: leave it; raised with the user).
  - env_remove is not recorded (it depends on the daemon env).
- materialize_golden.rs -> materialize.json (104 cases).
  - Goes through backend::materialize (confined by place_in_volatile) with a RecordingFs (records ops; links answer
    is_link=true; everything else NotFound).
  - Then backend::build_command_spec with the artifacts (launch). Input field launch {resume, control}.
  - codex reads the instructions file itself via std::fs, so the replay writes instructions_text to a TempDir copy;
    claude only passes the path through.
  - Constants struct (top-level constants): session ids, endpoint (agent_id, epoch 7, url, token, mcp_config_file per
    harness, cli_exe, grants in WIT tool-grant JSON, mail_allowed), profile_env (PATH entries joined with ;, rejoined
    with the OS separator). The replay reads it from the fixture.
  - Output: neutral_env writes PATH with ;; arg_text keeps hooks./hooks= args raw except session-flags; refusal_text keeps
    text containing hook-path-unsafe raw, then os_keyed_budget_text; write_file contents, hook_args and hook_config go
    through Norm::hooks().
- settings_golden.rs -> settings.json (257 cases; all 13 settings-* calls x 2 harnesses, tag = WIT export name,
  flattened Call enum).
  - ScriptedParser: replays the per-case front_matter answers (call, text, answer). In record mode it asks toy_yaml
    (a stand-in YAML subset) and records. Main: keep the stand-in; parser parity is raised with the user.
  - Regenerate re-runs each case from its recorded answers and asserts equality.
  - reason() -> {code, args, line}; hook-path-unsafe args go through Norm::hooks(); os_keyed_budget is applied.
  - budget_edge(mode) and hook_budget_edge() binary-search the native view inside cases().

## Marks and where the replay applies them
- native_only (usage Case, map field->reason; built by native_only(id, input); the R2 test also compares the marks):
  - codex/read-error-before-initialize-answer-then-eof and codex/read-error-then-eof (result): the WIT probe-output has no
    read-error position; same guest input, different native answers.
  - codex/server-request-refused-while-waiting (written): a probe-spec cannot answer server requests mid-run.
  - claude/read-times-out-before-response, claude/eof-and-exit-wait-times-out, codex/read-times-out (result): the host
    answers timeout itself and never calls usage-parse.
  - claude/success-full and codex/success-full (command): absolute scratch paths and exact env-remove vs relative
    probe-files and env-remove-prefixes.
  - The replay still compares the whole expected value; the marks are information for the guest.
- host_side (materialize Case; derived from expected by host_side(); the R2 test re-derives and compares):
  - result.err starting "blocked a volatile-folder placement write" (claude/terminal/skill-empty-name);
  - launch env containing ENGRAM_TOKEN (ENGRAM_TOKEN / ENGRAM_CONTROL_URL / ENGRAM_CLI_EXE + CLI folder first on PATH) — 4 control cases;
  - launch args containing ENGRAM_TOKEN (codex bearer_token_env_var = the host-substituted token-env placeholder) — 2 cases.
- os_keyed (settings Case bool; is_os_keyed(id) = ids starting codex/command-line-fits/terminal/hook-budget-edge-):
  expected = {"windows": answer}; the test wraps actual with os_keyed(). On non-Windows the R2 test compares only the id
  of these cases (their input is the Windows edge length 7017/7018).
- constants: materialize only; the other fixtures leave it out.

## OS-dependent spots found
- Path spelling: separators and the Debug/JSON/TOML escaping of native paths -> Norm. Relative paths from component joins
  (.agents\skills) -> path().
- codex trust-key session-flags source (hook_assembly session_flags_source() by windows_paths): it appears in hook_trust
  keys, hook_config.state keys and the terminal hooks.state={...} line as "C:\\\u003csession-flags\u003e\\config.toml:...".
  A raw state entry spelled for the other OS is carried, not dropped -> inputs use {session-flags}.
- Budget counts: --cd <cwd> counts +1 per backslash -> command-line cases use the relative cwd "work". With hook lines the
  count includes the per-OS session-flags spelling -> os_keyed needed and the os_keyed edge cases.
- commandWindows (changes the hash and the run command on Windows) — not covered. Fixed-name comparisons use the OS path
  rule (same_path) -> no letter-case variants in cases.
- Console wrapping: unwrapped on the native recording; no console field (removed in round 0 — it was OS-dependent).

## Failed approaches / gotchas
- A first Norm walk converted ANY backslash run after <root>, so Debug \t became /t. Fixed by the per-form separator width.
- The \u003c-escaped trust-key text was missed at first; also a raw /<session-flags>/... state entry was carried on Windows.
- Root normalization hid a wrong hook rewrite (backslash spellings were tokenized to the same <root>/...) -> Norm::hooks (R1).
  On non-Windows the native and forward spellings are the same text, so field-aware handling is required (text alone cannot do it).
- The old neutral_budget inserted needed when it was missing (M3). Replaced.
- --include-ignored also runs the EXISTING regenerate_launch_argv_golden (not env-guarded). It rewrote the tracked
  tests/fixtures/launch_argv_golden.json with a 1-line diff vs HEAD (git diff --stat: 1 insertion, 1 deletion; with
  --ignore-cr-at-eol no content diff was printed — probably the final newline / EOL; not inspected further).
  Then I staged it by mistake with "git update-index -- <file>" (with a path it ADDS to the index).
  Restored with git restore --staged + "git show HEAD:path > file"; status is clean. Do not run --include-ignored on that target.
- The REPL JS template trap: Rust text with backticks, ${ or a unicode escape broke String.raw scripts (or the
  auto-mode check). Write such characters indirectly, or write files with a file tool.
- Other coders hold the cargo build lock; builds can block for minutes.
- serde_json's default map is sorted; preserve_order is not enabled in the workspace graph (checked with cargo tree).
  Strings holding JSON (written lines, settings.json contents) rely on that order.

## Regenerate / replay
ENGRAM_REGENERATE_GOLDEN=1 cargo test -p engram-dashboard-agent --test materialize_golden --test settings_golden
  --test usage_parse_golden --test resume_failure_kind_golden -- --ignored regenerate_     (Windows only, asserted)
Replay: the same targets plus --test launch_argv_golden, with -- --test-threads=4.
