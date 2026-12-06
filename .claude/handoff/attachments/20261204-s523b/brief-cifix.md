You are a subagent — this brief is the canonical instruction. You act as a CODER fixing one CI-only test failure in the Engram Dashboard (Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (git worktree, branch v0.5.0/feat/agent-harness-plugins, HEAD 2d0e5fc1). Another coder is editing the agent/plugin-host/daemon crates in this tree right now — you may edit ONLY crates/engram-dashboard-daemon/src/data_dir.rs and, if the cause is in CI setup, .github/workflows/ci.yml. Never git stash/commit/reset/checkout. Prefix temp files with CIFIX- and delete them.

## The failure
CI run 47593268085 (windows-2025-vs2026 runner), job "backend (cargo test + build)", step "cargo test --workspace":
---- data_dir::tests::plugin_folders_sit_under_the_data_root_and_beside_builtin stdout ----
thread '...' panicked at crates\engram-dashboard-daemon\src\data_dir.rs:398:9:
assertion `left == right` failed
  left: Some("D:\\a\\engram-dashboard\\engram-dashboard\\target\\debug\\build\\engram-dashboard-daemon\\2af563ef704d62d5\\out")
 right: Some("D:\\a\\engram-dashboard\\engram-dashboard")
test result: FAILED. 747 passed; 1 failed
It passes locally (QA ran the daemon lib tests on this tree). Full job log: gh api repos/kimsunzun/engram-dashboard/actions/jobs/145904338063/logs

## Must read
- crates/engram-dashboard-daemon/src/data_dir.rs: find_install_plugins_dir / install_plugins_dir_of / in_cargo_output / holds_builtin_plugin / find_workspace_root and the failing test; the test only_a_dev_build_walks_up_to_the_repository_plugins.
- C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md; CLAUDE.md (comments in English).
## Reference
- ADR-0436, ADR-0439, ADR-0453 (only the dev layout may reach a plugins folder outside the exe's own; a release never walks up). .github/workflows/ci.yml (how the backend job runs cargo test; rust-cache; whether anything copies/builds into target\debug\build\engram-dashboard-daemon\…\out).

## Task
1. Find the root cause first: why does the test process see install = <...\build\engram-dashboard-daemon\<hash>\out>\plugins in CI (the daemon crate has no build.rs in this tree). Check what current_exe is for the daemon lib test on CI (e.g. a cached target dir from an older commit, a different test harness location, a plugins folder created beside the exe by another test, test-order dependence with a test that creates <exe dir>\plugins\builtin-agent-harnesses or changes something global). Try to reproduce locally (cargo test -p engram-dashboard-daemon --lib, also with --test-threads=1 and the full-suite order). Fact first, then fix.
2. Fix the cause, not the symptom: if production logic is wrong, fix data_dir.rs; if a test pollutes shared state (e.g. creates a plugins folder beside the test exe), fix that test; if only the test's expectation is wrong for a legitimate CI layout, fix the test and say why. Do not weaken ADR-0453 (a release copy never walks up).
3. Run: cargo test -p engram-dashboard-daemon --lib -- --test-threads=4 (needs node scripts/build-plugins.mjs first if the binding says so; see .claude/skill-bindings/qa.md), cargo fmt --all --check.
## Return (English)
1. root cause with evidence (fact vs guess marked); 2. change summary + files; 3. test results (commands + tail); 4. doubts; 5. most expensive step.