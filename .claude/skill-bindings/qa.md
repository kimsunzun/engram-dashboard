# qa binding — engram-dashboard

- This file is the canonical source for this project's qa rules and commands. The canonical source for the gate list is `.github/workflows/ci.yml`.
- The local run of the CI jobs · GUI measurement recipes · window control are in `.claude/skill-bindings/qa-verify.md` — open it only when doing that work.
- ★This file is CI test input★ — `src/util/launcherWiring.test.ts` reads the lines inside code fences. Keep the `build-client-shell.mjs` call inside the fence, and do not put in a line that builds the shell package directly with `cargo build -p`.

## Run table

Main finds the row for each changed file. If several rows match, use the bigger one.

| Change | ① Automated tests | ② Live run |
|---|---|---|
| Docs only — `docs/**` · root `*.md` · `.claude/**` (except `qa.md`) | none | off |
| Source with comment-only changes (see "Comment-only verdict" below) | none | off |
| `.claude/skill-bindings/qa.md` | affected set | off |
| Test files only — `*.test.ts(x)` · `crates/*/tests/**` · `src-tauri/tests/**` | affected set | off |
| Rust source · `Cargo.toml` · `Cargo.lock` | affected set | off |
| Frontend — `src/**` · `public/**` · `index.html` · `package*.json` · `vite.config.*` · `src-tauri/tauri.conf.json` | affected set | on · GUI |
| Shell change that alters a Tauri command · IPC response format | affected set | on · GUI |
| Agent lifetime · output path (launch · stop · output pump · event bus · transport · epoch · replay→live) | affected set | on · GUI |
| claude · codex lane paths ("Local lanes") | affected set + that lane | per row |
| `src-tauri/src/discovery/**` · `src-tauri/src/daemon_client/shutdown.rs` · `src-tauri/src/daemon_client/link/stop.rs` · `src-tauri/src/daemon_client/start.rs` · `src-tauri/src/daemon_client/control.rs` · `src-tauri/src/app_exit.rs` | affected set + shell real-daemon lane | per row |
| `crates/engram-dashboard-agent/src/runtime/**` · root `runtime.lock.toml` · `plugins/builtin-agent-harnesses/runtime.lock.toml` · `plugins/builtin-agent-harnesses/runtime/**` | affected set + real host runtime lane | off |
| Anything else | affected set | off |
| Cannot decide what a change reaches | affected set + full CI run | per row |

- If a doc · binding diff changed a command, run only the changed command once, literally.
- Comment-only verdict — it is comment-only if both lines below output 0 lines and there is no new untracked `.rs` · `.ts` · `.tsx`:
  ```bash
  git diff -U0 <baseline> -- '*.rs' | grep -E '^[+-]' | grep -vE '^(\+\+\+|---)' | grep -vE '^[+-][[:space:]]*(//|/\*|$)'
  git diff -U0 <baseline> -- '*.ts' '*.tsx' | grep -E '^[+-]' | grep -vE '^(\+\+\+|---)' | grep -vE '^[+-][[:space:]]*(//|/\*|\*|$)'
  ```
- In `.rs`, a line starting with `*` is not a comment — it is a dereference assignment (`*x.lock().unwrap() = …`).
- If a changed file contains `ts(export`, it is the "Rust source" row even when comment-only — that doc comment flows into the generated files (`bindings/*.ts`) and breaks the sync gate.
- Scope definitions:
  - **Affected set** = what `node scripts/affected-tests.mjs` prints for the current change (ADR-0544): the tests of the changed crates and of those that read a changed file, a compile check of the crates that depend on them, the frontend checks. Run every printed line by split run, and put the script's output in the report. A line `cannot tell what reads …` = the last row of the table: also start a full CI run. It takes the whole branch since master; `--base <commit>` narrows it to what changed after a commit that already passed.
  - **Full CI run** = the six jobs of `ci.yml` with the verdict job `full suite`, started by hand (`node scripts/integrate.mjs start` — `docs/workflow/branch-commit.md` "Integration"). It tests the pushed commit, not the working tree. Start one when: main cannot decide what the change reaches · the user asks · before a master merge. If CI cannot be used, qa-verify "The CI jobs run locally" finds the same failures, but a local run never authorizes a master merge — ask the user.
- Local order = affected set → (if broken) triage the broken tests → local lanes → (if a lane breaks) triage that failure → mutation check → GUI measurement. Do not run local stages in parallel with each other.
- If an unlabeled failure remains after triage, stop there — do not run the token lanes (claude · codex).

## Affected set = local, everything = CI

- qa measures the working tree — it does not wait for commit · push. Main commits after qa.
- At start, qa writes the tree it measured as a fingerprint and puts it in the report — the tree id made by adding only the payload's changed-file list onto a copy of the index, plus HEAD (the real index is not touched). Only the list is added, so untracked folders unrelated to the change do not mix in. Write the list to `$QA_TMP/changed.txt` first, one path per line — given as arguments, a list of about a thousand files fails with `Argument list too long`. Make it with `git -c core.quotePath=false diff --no-renames --name-only <baseline>` and `git -c core.quotePath=false ls-files --others --exclude-standard`, minus what is not part of the change. By default git hides the old path of a rename, so a deleted file stays in the tree, and quotes a non-ASCII path (`"\355\225…"`), which matches no file — the command stops on such a line. Paths that exist in neither the working tree nor the index (the old path of a staged rename) are filtered out by `ls-files`:
  ```bash
  ( set -o pipefail; ! grep -n '^"' "$QA_TMP/changed.txt" && cp "$(git rev-parse --git-path index)" "$QA_TMP/fp.idx" &&
  tr -d '\r' < "$QA_TMP/changed.txt" | tr '\n' '\0' | xargs -0 -r git ls-files -z -c -o --exclude-standard -- | GIT_INDEX_FILE="$QA_TMP/fp.idx" xargs -0 -r git add -A -- && T="$(GIT_INDEX_FILE="$QA_TMP/fp.idx" git write-tree)" && echo "HEAD=$(git rev-parse HEAD) TREE=$T" || { rm -f "$QA_TMP/fp.idx"; false; } )
  ```
- If no `HEAD=` line is printed, the fingerprint failed — put the printed error in the report. Do not discard the error output.
- After staging what to commit, main compares `git rev-parse HEAD` · `git write-tree` against those two values — if they differ, rerun qa or commit the measured tree as is.
- The CI verdict does not enter the qa verdict. A test that breaks in a crate that was only compiled locally shows in the full CI run.
- What CI cannot run = GUI measurement · real claude tests (CI `--skip` list) · `#[ignore]` tests → "Local lanes" · "GUI measurement".
- The differences between local and CI command lines are intended — do not align them: `--locked` only in CI (exception: the built-in plugin row below has it in both) · the shell's target names only in CI · `--skip` of real claude tests only in CI · `-- --test-threads=4` only local · split runs only local.

## Local commands

### Temp folder

```bash
QA_ROOT="$(for d in "$(cygpath -m "$TEMP")" "$(git rev-parse --show-toplevel | cut -c1-2)/engram-qa"; do echo "$(df -Pk "${d:0:2}/" | awk 'END {print $4}') $d"; done | sort -s -k1,1nr | head -1 | cut -d' ' -f2-)"
QA_TMP="$QA_ROOT/engram-qa-$(date +%Y%m%d-%H%M%S)"; mkdir -p "$QA_TMP"; echo "$QA_TMP"; df -h "$QA_TMP" .
git status --porcelain > "$QA_TMP/status.start"
```

- The first line picks the drive with more free space — `%TEMP%`'s or the worktree's.
- Put every log · screenshot · copy · data folder qa creates under `$QA_TMP` (only `target/qa` is outside). When the Bash call changes, reuse the path printed first, as is.
- Before each cold build (`base` · `wt` · `target/qa` · release), look at `df -h "$QA_TMP" .` — a `target` holding the whole workspace takes about 40 GB (upper bound). If short, stop and report; do not delete things to make space.
- Make the qa copies (`base` · `wt` · `npm`) only with this binding's commands — no `core.autocrlf` override, even in a brief. Tests that read their own source pass or fail by line ending, and CI checks out with the default.
- `status.start` = the working-tree state at start. "Cleanup" compares against it before deleting.

### Split runs

Run all builds · tests through this wrapper (the mutation check is the exception — "Mutation check"):

```bash
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-detached.ps1 -Command "<one-line command>" -WorkDir "<worktree root>" -LogFile "$QA_TMP/<name>.log"
```

- The returned `PID=` · `LOG=` · `BAT=` mean it started. Write down the `BAT=` path (cleanup).
- Done = last log line `__EXIT=<exit code>`. If the marker is absent, it has not finished or the run failed — an empty log · no marker is not PASS.
- Give `-WorkDir` · `-LogFile` as slash paths — in bash, a `$` after `\` is escaped and the path breaks.
- Not wrapped: `rg` · the `cargo tree … | rg` gate (the wrapper's cmd has no `rg`) · commands containing `%` (the batch eats `%`).
- The wrapper has no environment-variable argument — wrap a command that needs env vars as `-Command "cmd /d /c \"set <name>=<value>&& <command>\""` (no space before `&&` — it sticks to the end of the value). Do not run it directly outside the wrapper.
- Korean arguments break into `?` through the wrapper (write the batch in ASCII) — instead of vitest `-t <Korean name>`, run by file and find the name in the output.
- Do not add `call` by hand — the wrapper adds it only for batch targets, and only to the first command. So do not chain commands with `&&` outside the `cmd /d /c` form above — a chained `npm` · `npx` never returns and `__EXIT` is not printed. Give each its own split run.
- A `cargo build` · `test` · `check` line without a chain or redirect runs through `scripts/build-output/cargo.mjs` (ADR-0543): lines · exit code · `__EXIT` are cargo's, but the order between stdout and stderr lines can change. What it used in `target/debug` is recorded and stays for 14 days or until the rustc version changes; other build folders are deleted once a day by a background process.
- That process leaves when it sees a build or test run of this worktree. It can miss a run that is between two test executables at each of its looks (two seconds) — if a test executable is missing and `target/debug/.engram-build-output/log.txt` has a `removed` line at that time, run the command again.
- The `cmd /d /c` form above is not recorded — after a day its next run may compile again.
- In Git Bash, prefix `MSYS_NO_PATHCONV=1` to arguments starting with `/` (`taskkill /PID` etc.) · `gh -q` expressions containing `/` · `<ref>:<path>` arguments.

### Rust test verdict

- PASS = `__EXIT=0` + the output below ends with 0 (pass count > 0):
  ```bash
  grep -oE 'test result: [a-zA-Z]+\. [0-9]+ passed' "$QA_TMP/<name>.log" | awk '{s+=$4} END {print "passed=" s+0; exit !(s>0)}'
  ```
- For a line that picks names with `--exact`, the pass count must equal the number of picked names to be PASS.
- cargo stops at the first test executable that fails, so a failed `cargo test` line has not run the rest. Run that line once more with `--no-fail-fast` before `--` and its own `-LogFile`, and triage the failures of both logs — the rerun is for the tests that did not run, not for a pass.
- On failure, copy the name list under `failures:` in the log as is.
- Do not rerun a timing · flaky failure until it passes — report it as FAIL and attach ADR-0038 (`docs/conventions/debugging-conventions.md`).

### Per-module commands

★`scripts/affected-tests.mjs` reads this table★ — a row = names split by ` · `, then its commands in order; in the second column only commands stand in backticks, and `<name>` is the row name.

| Module | Command |
|---|---|
| base · command · protocol · messaging · asset-library · tray-launch · agent-harness-api | `cargo test -p engram-dashboard-<name>` |
| platform · agent | `cargo test -p engram-dashboard-<name> -- --test-threads=4` |
| daemon | `node scripts/build-plugins.mjs` · `cargo test -p engram-dashboard-daemon -- --test-threads=4` |
| cli | `cargo test -p engram-dashboard-cli --bins --test engram_cli -- --test-threads=4` |
| plugin-host | `node scripts/build-plugins.mjs` · `cargo test -p engram-dashboard-plugin-host` |
| built-in plugin | `node scripts/build-plugins.mjs` · `cargo test --locked --manifest-path plugins/builtin-agent-harnesses/Cargo.toml --target-dir target/wasm` |
| transport | `cargo test -p engram-dashboard-transport` · `cargo test -p engram-dashboard-transport --all-features` · `cargo check -p engram-dashboard-transport --features ws` · `cargo check -p engram-dashboard-transport --features iroh` |
| shell | `cargo test -p engram-dashboard` |
| frontend | `npm test` · `npx tsc --noEmit` |

- `build-plugins` writes the wasm modules the daemon and plugin-host tests load — without them those tests fail.
- One shell target alone = `cargo test -p engram-dashboard --test <target>` (`layout_apply` · `layout_commands` · `daemon_client_pending` · `daemon_client_replay` · `lib_unit`). Never `--lib` or `--all-targets` (ADR-0174).
- Small-fix check = `cargo build` · `npx tsc --noEmit`.
- Add `-- --test-threads=4` only to crates with tests that launch real child processes (platform · agent · daemon · cli).
- `npx tsc --noEmit` prints nothing when it passes — decide only by `__EXIT=0`.
- If `cargo build` · `cargo test` dies with `os error 5`, a running app · daemon holds the exe in `target` — do not kill that process. Rerun with `--target-dir target/qa` added; that build's exe appears in `target/qa/<debug|release>/`. Keep a build folder inside its worktree — a daemon built outside does not find `defaults/` and its tests fail.
- The only place that reuses a warm build is this worktree's `target/` (default — no `--target-dir`). Do not pass another worktree's `target/` as `--target-dir` — it overwrites that tree's `target/debug/*.exe`.
- If the gates are green but only the app build · launch dies (e.g. `failed to read plugin permissions … (os error 3)`), before suspecting the diff, check whether artifacts from another root are mixed into `target/`. The folders the line below prints are those — do not delete them; report the package name and the remedy `cargo clean -p <package>`:
  ```bash
  (shopt -s nullglob; f=(target/*/build/*/root-output target/*/build/*/*/run/root-output); [ ${#f[@]} -gt 0 ] && grep -LF "$(cygpath -w "$PWD")\\target\\" "${f[@]}")
  ```

## Local lanes — tests CI cannot run

### claude · codex lanes (costly — tokens · usage limits)

- A lane turns on under either of two conditions: ① a changed file matches that lane's paths ② the installed CLI version differs from that lane's last PASS version in the record file (no record = differs).
- Version = `claude --version` · `codex --version` (uses no tokens).
- Record file = `$LOCALAPPDATA/engram-qa/lanes.tsv` (per PC · outside the repository). A line = `<lane>` · `<CLI version>` · `<SHA>` tab-separated. `<SHA>` = the base HEAD that run measured — if the working tree had uncommitted changes, append ` +uncommitted` after it. If a lane is PASS, overwrite that lane's line with the one-liner below; if FAIL, leave it as is. Git Bash `grep` does not read `\t` as a tab — do not delete with `grep`:
  ```bash
  L="$LOCALAPPDATA/engram-qa/lanes.tsv"; N='<lane>'; mkdir -p "$(dirname "$L")"; touch "$L"; { awk -F'\t' -v n="$N" '$1 != n' "$L" && printf '%s\t%s\t%s\n' "$N" '<CLI version>' '<SHA>'; } > "$L.new" && mv "$L.new" "$L"
  ```
- Write a lane that did not turn on as "n/a — paths unrelated · version same (<version>)".
- No CLI · not logged in is no-means PARTIAL (skeleton §4) — do not write it as FAIL and do not attach a label.

| Lane | Paths |
|---|---|
| claude | `crates/engram-dashboard-agent/src/backend/claude/**` · `crates/engram-dashboard-agent/src/backend/mod.rs` · `crates/engram-dashboard-agent/src/usage/**` · `crates/engram-dashboard-daemon/src/control/**` · `crates/engram-dashboard-messaging/src/**` · `crates/engram-dashboard-daemon/tests/control_send.rs` · `crates/engram-dashboard-daemon/tests/launch_kits_live.rs` · `crates/engram-dashboard-plugin-host/tests/usage_probe_smoke.rs` · `crates/engram-dashboard-platform/src/shell.rs` · `crates/engram-dashboard-asset-library/src/**` · `defaults/**` · `crates/engram-dashboard-daemon/src/lib.rs` |
| codex | `crates/engram-dashboard-agent/src/backend/codex/**` · `crates/engram-dashboard-agent/src/backend/mod.rs` · `crates/engram-dashboard-agent/src/usage/**` · `crates/engram-dashboard-agent/tests/backend_contract.rs` · `crates/engram-dashboard-plugin-host/tests/usage_probe_smoke.rs` · `crates/engram-dashboard-agent/tests/codex_launch_live.rs` · `crates/engram-dashboard-daemon/tests/launch_kits_live.rs` · `crates/engram-dashboard-platform/src/shell.rs` · `crates/engram-dashboard-asset-library/src/**` · `defaults/**` · `crates/engram-dashboard-daemon/src/lib.rs` |

claude lane — the name on the first line = the CI `--skip` list entries that are not `#[ignore]` (if the list changes, fix it here too):

```bash
cargo test -p engram-dashboard-daemon --test control_send -- --test-threads=4 --exact c2_live_mid_turn_send_parks_and_delivers_after_turn_end control_send_delivery_observation_records_bytes_and_correlated_ids control_send_relays_wrapped_line_to_json_agent control_send_revoked_sender_still_delivers_observation mcp_send_message_tool_happy_and_error
cargo test -p engram-dashboard-plugin-host --test usage_probe_smoke -- --ignored --test-threads=1 claude_
cargo test -p engram-dashboard-daemon --test launch_kits_live -- --ignored --test-threads=1 --nocapture claude_
```

codex lane:

```bash
cargo test -p engram-dashboard-plugin-host --test usage_probe_smoke -- --ignored --test-threads=1 codex_
cargo test -p engram-dashboard-agent --test backend_contract -- --ignored --test-threads=4
cargo test -p engram-dashboard-agent --test codex_launch_live -- --ignored --test-threads=1 --nocapture
cargo test -p engram-dashboard-daemon --test launch_kits_live -- --ignored --test-threads=1 --nocapture codex_
```

- `codex_launch_live` and the `codex_` runs of `launch_kits_live` each leave one conversation in the user's real `~/.codex` — put the id printed in the output into the report. The `claude_` runs of `launch_kits_live` leave a session record under the user's real `~/.claude/projects/` every turn — report that they were left. Delete neither (deleting is the user's job).

### Free `#[ignore]` lanes

| Lane | Change that turns it on | Command |
|---|---|---|
| shell real daemon | the `discovery` · `shutdown.rs` · `link/stop.rs` · `daemon_client/start.rs` · `daemon_client/control.rs` · `app_exit.rs` row of the table | `cargo build -p engram-dashboard-daemon --features runtime-fixtures` then `cargo test -p engram-dashboard --test stop_smoke -- --ignored --test-threads=1` |
| real host runtime | the `runtime/**` · `runtime.lock.toml` rows of the table | `cargo test -p engram-dashboard-agent --test runtime_real_hosts -- --ignored --nocapture` |
| real process Job | `crates/engram-dashboard-platform/src/group/**` · `crates/engram-dashboard-agent/src/reaper.rs` | `cargo test -p engram-dashboard-daemon --test ws_e2e -- --ignored --test-threads=4` · `cargo test -p engram-dashboard-platform -- --ignored msys --test-threads=4` (needs Git Bash) |

- The real process Job lane has a known failure — "Known failures".
- The shell real-daemon lane's `stop_smoke` launches only a daemon built with `runtime-fixtures` (a plain build is refused unrun). Afterwards the daemon in `target/debug` stays a test build — note it in the report, and restore a normal build with `scripts/rebuild-run-debug.bat`.
- The real host runtime lane downloads about 120 MB from nodejs.org · registry.npmjs.org (needs the network · `codex` on PATH) — announce it as a costly check and proceed. Put the `LongPathsEnabled` value from the output in the report — when it is on, the 260-character limit was not measured.
- The shell real-daemon lane's cross-version test (`stop_flight_makes_an_older_daemon_exit`) runs only if `ENGRAM_OLD_DAEMON_EXE` is given the path of a daemon exe built at tag `v0.3.2` — without it, it prints `SKIPPED` and ends as a pass (nothing was measured — write it in the report as "skipped"). Build and run it only when the change touches the handshake of `src-tauri/src/daemon_client/link/stop.rs` (connecting matched to the daemon version) (user decision 2026-11-09). Build = unpack `git archive v0.3.2` under `$QA_TMP` and run `cargo build --offline -p engram-dashboard-daemon` there.
- The table does not turn on the real WMI test of `lib_unit` (`--ignored real_wmi`) — it touches the production data folder `.engram-dev`. Main asks the user whether to run it; if run, before launching the app: `cargo test -p engram-dashboard --test lib_unit -- --ignored real_wmi --test-threads=1`.
- Do not use a bare `--ignored` on `lib_unit` — the real WMI and the golden regeneration (`regenerate_bands_golden`) run together.

## Known failures

When triaging a broken test, if both name and message match, it is `FAIL(알려진 실패)` (known failure) — do not reproduce it at the baseline. Compare the message without values that change per run (pid · time · temp path). If it still differs, it is outside the list.

When main records a load-timing failure in `docs/tracking.md`, it adds the entry here in the same commit — panic text · local runs only · removal condition.

- `ws_e2e` `real_process::ignored_daemon_kill_cleans_pty_child` — panic `… the PTY child (cmd.exe) of the daemon (pid=…) could not be identified by OS tree enumeration` (S38 translated it to English) (the daemon's boot auto-restore is turned off, so the child does not start). Record = `docs/process/step-log.md` 「부팅 자동 resume OFF」 (Boot auto-resume OFF).
- `ws_e2e` `case09_slow_consumer_closed_others_unaffected` — panic `the slow consumer's connection must be closed by the server` (recorded in T-83). Known failure for local runs only — a failure in CI is outside the list. It fails in full runs, where other tests run beside it, and passes alone. Not listed: `the normal consumer must not be closed — …` (the regression this case guards) and `the normal consumer did not confirm block … within 30 s` — a fan-out send that waited on the slow consumer's full queue would show exactly this, so it stays a failure (the 2026-12-17 block-2 stall is under investigation in T-83). CI (`ci.yml` 2026-12-01..13, 100 runs): no failure recorded — 15 of the 29 failed runs' logs read. Owner = main. Remove when = a 20-run workspace rerun series with zero failures (then close T-83), or the cause of the listed panic is fixed. Record = `docs/tracking.md` T-83.
- `src/util/buildOutputCargo.test.ts`, any test of the file, and `src/util/harnessWordGate.test.ts` "exits 0 when every occurrence is covered, …" — message `Test timed out in 5000ms`. Known failure for local runs only, in a full `npm test` beside other builds: they start PowerShell, git and node, and another test of the first file breaks nearly each time. Not listed: any other message, and a failure when the file runs alone. A failure in CI is outside the list. Owner = main. Remove when = T-308 is closed. Record = `docs/tracking.md` T-308.

## Where tracking records go

Find `FAIL(선재)` (pre-existing) by test name in `docs/tracking.md` (T-number items) and `docs/process/step-log.md` of the measured tree (the worktree root — not the copies `base` · `wt`) — both the full path and the last `::` piece (records use the short name):

```bash
N='<test name>'; grep -nF -e "$N" -e "${N##*::}" docs/tracking.md docs/process/step-log.md
awk -v n=<found line> 'NR<=n && /^##/ {h=NR": "$0} END {print h}' <that file>
```

- Read to confirm that the found line points to that test · symptom — a short piece also matches other lines. If several lines match, the line that talks about that test · symptom is the record.
- Record = the T-number if tracking.md, or `file:line` + the nearest heading above it that the second line above prints, if step-log. If nothing comes out, "no record".
- When recording a new pre-existing failure, write it only in `docs/tracking.md`. step-log is frozen — the command above keeps it only to find old records.

## User checklist — checks not run

- A check not run because it needs a human hand · an environment QA lacks (an unlocked desktop · tray · OS dialog · two PCs · another network · another Windows account · admin rights, etc.) is reported as unverified and a row is added to `docs/unverified-tests.md` — fill up to the `Where` column (the definition at the head of that file). Do not just write it in the report and stop.
- If a unit's test plan has a manual · two-PC check, add the row even if it cannot yet be run when that unit lands.
- QA does not run those rows — main runs them with the user when the user says to run them. `home …` rows only when the user says they are ready at home.

## Baseline copy (costly)

Rerun at the review baseline only the broken tests that are not in "Known failures":

```bash
git worktree add --detach "$QA_TMP/base" <baseline>
```

- If a lane could not run because of the environment (no CLI · not logged in), do not triage — write it as no-means PARTIAL (skeleton §4) and do not rerun it here.
- The copy = the baseline as is — do not lay working-tree changes on it. Keep it separate from the mutation-check copy (`$QA_TMP/wt`).
- Make the copy only once — at the next triage, if `$QA_TMP/base` already exists, check that its HEAD is the baseline and reuse it.
- Rust: do the split run with `-WorkDir "$QA_TMP/base"` (no `--target-dir` — it builds in the copy's own `target/`) and add `--exact <broken name>…` after `--` of the broken line ("Per-module commands" · lane line). For a lane with a daemon build in front, build that in the copy too. For daemon · plugin-host tests, run `node scripts/build-plugins.mjs` in the copy first — the wasm modules are not in git.
- Frontend: in the copy, two split runs — `npm ci`, then `npx vitest run <broken test file>`.
- Label rules = qa skeleton `references/flow.md` §2 "Triaging broken tests". Find `FAIL(선재)` (pre-existing) by "Where tracking records go".

## Mutation check

Breaking · running that test · restoring is done only by the script (`mutate.mjs`) of qa flow §Mutation check — do not break files by hand. Test command = `.claude/skill-bindings/qa-mutate.json` → `node scripts/qa-mutate-test.mjs {pkg} {name}` (includes build · runs without the shell · how to use it is at the head of that file).

| Test | `--pkg` | `--test` |
|---|---|---|
| Rust unit (`#[cfg(test)]` inside the crate) | `<crate>/lib` | full path inside the crate (`writable::tests::<name>`) |
| Rust integration (`tests/<target>.rs`) | `<crate>/<target>` | path inside that file (`real_process::<name>`) |
| shell lib unit | `engram-dashboard/lib_unit` | ditto |
| cli bin | `engram-dashboard-cli/bins` | ditto |
| tray-launch bin (no lib) | `engram-dashboard-tray-launch/bins` | ditto |
| frontend | `frontend` | test file (`src/…/<name>.test.ts`) — the whole file |

- `<crate>` = the full package name (`engram-dashboard-agent`). If the shell package is given without a target or with `/lib`, the wrapper rejects it.
- Pick exactly one name with `--exact`. If you do not know the full path, look with `cargo test -p <crate> --lib -- --list` (for integration, `--test <target>` in place of `--lib`).
- A `#[ignore]` test also runs if picked by name — the wrapper adds `--include-ignored`. Pick `real_wmi` only after user confirmation ("Free `#[ignore]` lanes").
- Before a shell-package test, the wrapper rebuilds the daemon exe — if the broken line is on the daemon side, that test launches the broken daemon.
- The frontend has no name filter — the script rejects names containing spaces · Korean.
- Before breaking, run the wrapper once with the same `<pkg>` `<name>` and see `test-passed ran=1` — this catches a name error before breaking, and shortens the time spent broken because the build is warm.
- Run the Bash call with `run_in_background` or give timeout 600000 — if the tool time limit cuts the process, restore cannot happen and the result JSON stays `running` (flow §Mutation check). Do not wrap it in a split run — the allow rule applies only to commands in exactly the flow's shape.
- Verdict = the last output line `qa-mutate-test: <result> ran=… passed=… failed=…` with the flow verdict rules laid on top. The script's `test-failed` is every non-zero exit — tell the cases apart by that line.
  - `test-failed` (ran ≥ 1 · failed ≥ 1) — check in the output whether the failure is that test's assertion · panic. If so, caught.
  - `test-passed` — judge by flow §Mutation check: FAIL if the broken line changes behavior the test's name promises, otherwise pick a different mutation.
  - `build-or-run-error` — compile failure etc. It is not a mutation check.
  - `no-test-ran` — fix `--pkg` · `--test`.
- If the build dies with `os error 5` (a running app · daemon holds the exe in this tree's `target`), do not kill that process; rerun in the isolated copy — the wrapper does not accept `--target-dir`.

### Which tree breaks

Break in the working tree — this project allows the working-tree mutation of flow §Mutation check. If any one of the following applies, go to "Isolated copy":

- The brief did not state "no other worker uses the same tree".
- A rebase · merge · cherry-pick is in progress (`git status` — a continuing commit skips pre-commit).
- The commit block is not in place — below, `HOOKS=` differs from both `WT=` and `MAIN=`, or the third line is not 0 or is a file-missing error. `core.hooksPath` comes as an absolute path or as a path relative to the repository root, so do not match by string (without `-U`, Git Bash grep strips the trailing CR and counts, so it is always 0):
  ```bash
  D="$(cd "$(git rev-parse --show-toplevel)" && cd "$(cygpath -u "$(git config core.hooksPath)")" && pwd -P)"; echo "HOOKS=$D"
  echo "WT=$(cd "$(git rev-parse --show-toplevel)" && pwd -P)/scripts/git-hooks MAIN=$(cd "$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")" && pwd -P)/scripts/git-hooks"
  grep -cU $'\r' "$D/pre-commit"
  ```

- Commit block = `scripts/git-hooks/pre-commit` — rejects a commit whose stage contains a marker (a block comment placed after a token the script changed · an end-of-line marker). Install = once, at the repository root, `git config core.hooksPath scripts/git-hooks` (applies to all worktrees).

### Isolated copy

```bash
( set -o pipefail; git worktree add --detach "$QA_TMP/wt" HEAD &&
git -c core.safecrlf=false diff HEAD --binary | git -C "$QA_TMP/wt" apply --allow-empty &&
git ls-files -o --exclude-standard -z | xargs -0 -r cp --parents -t "$QA_TMP/wt" && echo COPY_OK )
```

- The copy = HEAD with the working tree's changes (tracked-file diff · non-ignored untracked files) laid on it — qa runs before commit. Call with `--root "$QA_TMP/wt"`, and `--file` is a path relative to the copy.
- `qa-mutate.json` crosses over as committed at HEAD. If this change edited that file, the script rejects — report as the flow says.
- `--allow-empty` lets an empty diff through when there are no tracked-file changes (only untracked additions · rerun after commit) — without it, it dies with exit code 128.
- If `COPY_OK` is not printed, stop the mutation check and report — do not measure with a copy missing the change.
- A ` M` file differing only in line endings does not show in `git diff` and does not cross to the copy — the content is the same. `-c core.safecrlf=false` only silences the LF→CRLF warning printed per such file (errors are still printed).
- Rust does a cold build in the copy's `target/` — check the disk first ("Temp folder"). For daemon · plugin-host tests, run `node scripts/build-plugins.mjs` in the copy first.
- For the frontend, run `npm ci` first by split run in the copy — the copy has no `node_modules`.
- The copy is deleted whole at cleanup. The working-tree comparison is the first line of "Cleanup".

## GUI measurement

- What to measure through which channel (cdp · registry · escape hatch · window control) = qa-verify "GUI recipes".
- Send settings · bus commands (`settings.set` etc.) with `invoke('forward_daemon_command', …)` — uses no tokens (shape = qa-verify "Shell invoke").
- The `engram` CLI runs only inside an agent — `ENGRAM_TOKEN` is injected only into agents, so outside it ends with `NO_TOKEN`. There is no zero-token agent for terminal scenes (backends = claude · codex) — running the CLI with `!` in a claude pane makes claude run a turn and use tokens.
- The debug shell does not hold the screen — take it from this worktree's dev server (1420).
- Theme — per-topic GUI measurement measures only `dark` (default). `light` · `e-ink` are measured separately, in one pass over the whole UI (review binding "Screen-check conditions").

### Pre-launch check

```bash
powershell -NoProfile -Command "\$c = Get-NetTCPConnection -LocalPort 1420 -State Listen -ErrorAction SilentlyContinue; if (\$c) { (Get-CimInstance Win32_Process -Filter \"ProcessId=\$(\$c[0].OwningProcess)\").CommandLine }"
powershell -NoProfile -Command "\$c = Get-NetTCPConnection -LocalPort 9223 -State Listen -ErrorAction SilentlyContinue; if (\$c) { (Get-CimInstance Win32_Process -Filter \"ProcessId=\$(\$c[0].OwningProcess)\").CommandLine }"
powershell -NoProfile -Command "Get-Process -Name 'engram-dashboard*' -ErrorAction SilentlyContinue | Select-Object Id,Path | Format-Table -AutoSize"
WT="$(cygpath -w "$(git rev-parse --show-toplevel)")" powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='node.exe'\" | Where-Object { \$_.CommandLine -and \$_.CommandLine.Replace('/','\').ToLower().Contains((\$env:WT + '\').ToLower()) -and \$_.CommandLine -match 'vite' } | Select-Object ProcessId,CommandLine | Format-List"
```

- Read by output only — the first two lines print nothing and end with exit code 1 if nothing is listening. That 1 means "empty", not failure.
- If the fourth line prints anything, this worktree's vite is running — regardless of port (it catches one running outside 1420 via `--port` too).
- If the owner of 1420 is another worktree's vite, do not use that vite and do not kill it — tell the user and go to the release build.
- If someone holds 9223, change the debug port to 9224 and give `cdp.mjs` `CDP_PORT=9224`.
- If a debug `engram-dashboard.exe` is running from any worktree, a new debug app dies immediately (shared identifier). If a release · installed build is running, a release launch hands over to that window. Do not kill that app — tell the user.
- Write down the PIDs of running daemons — do not touch a daemon that was running before qa.

### Build — include this change

Use only the exe paths the build printed — do not compute paths in the shell (the split run does not receive shell environment variables, so the output folder may differ).

Debug (default) — client = `scripts/build-client-shell.mjs` (one stdout line = exe path), daemon + CLI = one hand-typed command line (there is no build-only script · the same single call as `scripts/rebuild-run-debug.bat`):

```bash
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-detached.ps1 -Command "node scripts/build-client-shell.mjs" -WorkDir "<worktree root>" -LogFile "$QA_TMP/client.log"
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-detached.ps1 -Command "cargo build -p engram-dashboard-daemon -p engram-dashboard-cli --message-format=json-render-diagnostics" -WorkDir "<worktree root>" -LogFile "$QA_TMP/daemon-build.log"
CLIENT_EXE="$(grep -B1 '^__EXIT=0' "$QA_TMP/client.log" | head -1 | tr -d '\r')"; echo "$CLIENT_EXE"
DAEMON_EXE="$(PYTHONIOENCODING=utf-8 py -c "import sys,json; a=[json.loads(l) for l in open(sys.argv[1],encoding='utf-8',errors='replace') if l.startswith('{')]; print([m['executable'] for m in a if (m.get('executable') or '').endswith('engram-dashboard-daemon.exe')][-1])" "$QA_TMP/daemon-build.log")"; echo "$DAEMON_EXE"
```

- `CLIENT_EXE` = the path `build-client-shell.mjs` printed, `DAEMON_EXE` = the `executable` cargo printed as this build's artifact. If either is empty, the build failed — stop here.

Release (when the owner of 1420 is another worktree's vite · daemon-restart scenes) — `scripts/build-release.ps1` builds the app · daemon · CLI · tray launcher separately and assembles them into one folder at `-OutDir`:

```bash
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-detached.ps1 -Command "pwsh -NoProfile -File scripts/build-release.ps1 -OutDir \"$QA_TMP/release\"" -WorkDir "<worktree root>" -LogFile "$QA_TMP/release-build.log"
CLIENT_EXE="$QA_TMP/release/engram-dashboard.exe"; DAEMON_EXE="$QA_TMP/release/engram-dashboard-daemon.exe"
```

- PASS = `__EXIT=0` + `[build-release] OK` in the log. The script deletes `-OutDir` and reassembles, so both exes are from this build.
- `build-release.ps1` runs only under `pwsh` (PowerShell 7) — Windows PowerShell 5.1 dies in `-OutDir` handling. Pass the `-OutDir` path with its quotes (the script deletes and recreates that folder) — but inside the environment-variable wrapper ("Split runs") leave them out: they arrive as part of the path. Check that the path has no spaces.
- Prerequisites = cargo-about · `node_modules` with `npm ci` done — if it dies for lack of them, it is tool-missing PARTIAL.

If it dies with `os error 5`, it differs per piece — do not kill the process holding that exe:

- Debug client — this worktree's debug app is running. Do not work around it (`build-client-shell.mjs` takes no arguments) — tell the user.
- Debug daemon — a running debug daemon holds the exe. Rerun the same line with `--target-dir target/qa` added — `DAEMON_EXE` comes from the same extraction line with the new path.
- Release — one of the release app · daemon · CLI in this worktree's `target` is running. Do not work around it; tell the user.

- Artifact-commit check: the build logs are all `__EXIT=0` and `ls -l "$CLIENT_EXE" "$DAEMON_EXE"` prints both files. The two paths come only from this build's output.
- After launching, a release app's URL must be `http://tauri.localhost/` — if it is `localhost:1420`, it is the wrong build.

### Launch — daemon first, isolated data folder

```bash
DAEMON_EXE='<DAEMON_EXE printed by the build>' powershell -NoProfile -Command "& './scripts/launch-detached.ps1' -Exe \$env:DAEMON_EXE -LogFile '$QA_TMP/daemon.log' -EnvVars 'ENGRAM_DATA_DIR=$QA_TMP/data','RUST_LOG=engram_dashboard_agent=debug,engram_dashboard_daemon=debug'"
npm run dev
curl -s -o /dev/null -w 'vite=%{http_code}\n' --retry 60 --retry-delay 1 --retry-connrefused --max-time 120 http://localhost:1420
CLIENT_EXE='<CLIENT_EXE printed by the build>' powershell -NoProfile -Command "& './scripts/launch-detached.ps1' -Exe \$env:CLIENT_EXE -LogFile '$QA_TMP/app.log' -EnvVars 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223','ENGRAM_DATA_DIR=$QA_TMP/data','WEBVIEW2_USER_DATA_FOLDER=$QA_TMP/webview'"
curl -s -o /dev/null -w 'cdp=%{http_code}\n' --retry 60 --retry-delay 1 --retry-connrefused --max-time 120 http://127.0.0.1:9223/json/version
for i in $(seq 30); do node scripts/cdp.mjs eval "!!document.querySelector('[data-slot-id]')" 2>/dev/null | grep -qx true && { echo PAGE_READY; break; }; sleep 1; done
```

- Launch `npm run dev` as a harness background task and write down its output file path — do not use `nohup` · `&` · `disown`. The next line waits for 1420.
- The `npm run dev` · wait-for-1420 lines run only for a debug build and only when 1420 is empty. If this worktree's vite already holds it, use it as is. A release build skips both lines.
- Write down the last two lines of the launch line, `LOG=` · `PID=` — cleanup uses the PID. `LAUNCH_FAILED` is a live-run FAIL. If a wait line you ran does not print its marker (`vite=200` · `cdp=200` · `PAGE_READY`), that part did not come up — do not measure. A tray-only start has no page: skip the last two.
- Environment variables reach the app only through `-EnvVars` (WMI launch, so they are not inherited). Do not change `-Command` to `-File` — several values get crushed into one.
- App arguments go in `-Args '<arguments>'` (tray-only start = the client with `-Args '--hidden'`). For an exe that hands over and exits (`engram-tray.exe`), add `-NoWait` — it prints `EXIT=<code>` instead of `PID=`; find the app's PID with the third line of "Pre-launch check".
- The daemon the app launches via WMI does not receive `ENGRAM_DATA_DIR` and uses the default folder — debug = the repository's `.engram-dev` (the real folder · auto-restore agents come back to life), release = `data` beside the exe.
- For a release build, change `$QA_TMP/data` in the two launch lines to `$QA_TMP/release/data` — it is the same folder even if the app relaunches the daemon.
- Measure daemon-restart scenes (after 「다시 연결」 (Reconnect)) only with the release build — in debug the new daemon goes to the real folder. Stop the daemon with its `taskkill` line in "GUI cleanup" — no bus or CLI command stops it; the tray's Stop daemon and Quit are for the user (ADR-0451).
- Daemon log = `logs/` under the data folder (`$QA_TMP/data` · release `$QA_TMP/release/data`).
- If you relaunch with the same data folder, the main window is blocked by the 「복원할까요?」 (Restore?) modal — answer with `node scripts/cdp.mjs eval "window.__TAURI__.core.invoke('restore_answer', { accept: true })"` only when it is this qa's data folder and the qa is not measuring restore behavior (modal display · accept · reject). If the qa measures restore behavior, do not answer. Do not answer a modal in another folder — ask the user.

### GUI cleanup

```bash
MSYS_NO_PATHCONV=1 taskkill /PID <app PID> /T /F
MSYS_NO_PATHCONV=1 taskkill /PID <PID of the daemon launched this time> /F
MSYS_NO_PATHCONV=1 taskkill /PID <PID of the 1420 owner launched this time> /F
```

- Order = app → daemon → vite.
- Add `/T` only to the app line (the app + its WebView2 renderers). Not to the daemon · vite — `/T` can also kill another's process tree under a reused parent number (`docs/tracking.md` T-54).
- Before killing, check that `Path` is the exe launched this time — do not kill by image name alone.
- Do not shut down with the tray 「완전 종료」 (Quit completely) (`quit_app`) — it also stops the daemon that was already running.
- After killing, look for leftover grandchildren — claude · codex start as `cmd.exe /c <CLI>`, and a grandchild started before joining the group survives after the daemon exits (`docs/tracking.md` T-53):
  ```bash
  QA_TAG="$(basename "$QA_TMP")" powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { \$_.ProcessId -ne \$PID -and \$_.CommandLine -like \"*\$env:QA_TAG*\" } | Select-Object ProcessId,Name,CommandLine | Format-List"
  ```
- Kill only what is printed, one by one, with `MSYS_NO_PATHCONV=1 taskkill /PID <PID> /F`. The shell that ran this query (`bash.exe` · `powershell.exe`) only has the path in its command line — do not kill it. Do not kill by name alone.
- Once nothing is left, delete `$QA_TMP` in "Cleanup".
- If `rm` cannot delete `$QA_TMP` (in use), a grandchild the query did not catch may remain (codex JSON mode has no path in its command line) — do not kill it; report to the user.

## Costly checks (announce and proceed)

- claude · codex lanes — tokens · usage limits.
- GUI measurement — client · daemon builds take several minutes, a release build longer.
- `--target-dir target/qa` workaround · mutation copy — a cold build takes several minutes.
- Baseline copy — a cold build takes several minutes (for the frontend, add `npm ci`). If claude · codex lane tests are rerun, tokens are also spent.

## Cleanup

Before deleting, compare the working tree with the start — the start state (`status.start`) is inside `$QA_TMP`.

- Generated files a test re-baked (`bindings/` · `src-tauri/gen/schemas` etc.) stay as ` M` even with identical content, differing only in line endings. `git update-index --refresh` does not clear them.
- First revert the files the line below prints with `git checkout -- <file>` — among all tracked files, those whose working-tree side changed but `git diff --numstat` is empty and whose current status line differs from the line in `status.start`. Do not pick the target folders by hand:
  ```bash
  comm -23 <(git ls-files -m | sort) <(git -c core.safecrlf=false diff --numstat | cut -f3 | sort) \
    | while IFS= read -r f; do grep -qxF -- "$(git status --porcelain -- "$f")" "$QA_TMP/status.start" || echo "$f"; done
  ```
- Files that were staged at start (`M ` → `MM`) are also printed — `git checkout --` reverts to the index, so the staged content remains.
- Then compare. If `STATUS_SAME` is not printed, put the diff in the report:
  ```bash
  ( set -o pipefail; git status --porcelain | diff "$QA_TMP/status.start" - ) && echo STATUS_SAME
  ```

Then delete:

```bash
find "$QA_TMP" -type l -print0 | xargs -0 -r rm --
LEFT="$(find "$QA_TMP" -type l 2>&1)"; if [ -n "$LEFT" ]; then echo "STOP — folder links left, nothing deleted: $LEFT"; else
for w in wt base npm; do [ -d "$QA_TMP/$w" ] && git worktree remove --force "$QA_TMP/$w"; done
rm -rf -- '<BAT= path printed by the split run>'… target/qa "$QA_TMP"
git worktree prune; fi
```

- The first two lines are the folder-link rule of `~/.claude/references/worker-rules.md`. On `STOP`, delete nothing and report the links.

- `rm` deletes for good. Never put a trailing `/` on a folder-link path — `rm -rf <link>/` deletes what the link points to. If a deletion is denied, do not fall back to another command; report the remaining paths.
- The `BAT=` path is a backslash Windows path — wrap it in single quotes. If not wrapped, bash eats the `\` and it becomes a nonexistent path, and `rm -rf` says nothing about it.
- `git worktree prune` detaches the deleted copy from git — nothing under `$QA_TMP` should remain in `git worktree list`.
- If `git worktree remove` fails on a long path, mirror that copy with an empty folder to empty it, then delete:
  ```bash
  if [ -n "$(find "$QA_TMP/<copy>" -type l 2>&1)" ]; then echo "STOP — folder links left"; else
  mkdir -p "$QA_TMP/empty"; MSYS_NO_PATHCONV=1 robocopy "$QA_TMP/empty" "$QA_TMP/<copy>" /MIR /NFL /NDL /NJH /NJS /NP > "$QA_TMP/robocopy.log"; rc=$?; echo "robocopy rc=$rc"; [ "$rc" -lt 8 ] && rm -rf -- "$QA_TMP" && git worktree prune; fi
  ```
- robocopy exit codes 0–7 are success. At 8 or above, `$QA_TMP` remains — read `robocopy.log` and report.
- robocopy output goes to a log — even with `/NFL` it prints one line per deleted file.

Former section names (cited elsewhere): qa binding — engram-dashboard = 「qa 바인딩 — engram-dashboard」, Run table = 「돌릴 것 표」, Affected set = local, everything = CI = 「전체 회귀 = 로컬」 (Full regression = local), Local commands = 「로컬 명령」, Temp folder = 「임시 폴더」, Split runs = 「분리 실행」, Rust test verdict = 「Rust 테스트 판정」, Per-module commands = 「모듈별 명령」, Local lanes — tests CI cannot run = 「로컬 레인 — CI 가 못 도는 시험」, claude · codex lanes (costly — tokens · usage limits) = 「claude · codex 레인 (비용 있음 — 토큰 · 사용 한도)」, Free `#[ignore]` lanes = 「비용 없는 `#[ignore]` 레인」, Known failures = 「알려진 실패 목록」, Where tracking records go = 「추적 기록 위치」, User checklist — checks not run = 「사용자 체크리스트 — 못 돈 확인」, Baseline copy (costly) = 「기준점 사본 (비용 있음)」, Mutation check = 「변이 확인」, Which tree breaks = 「어느 트리에서 깨나」, Isolated copy = 「격리 사본」, GUI measurement = 「GUI 실측」, Pre-launch check = 「띄우기 전 점검」, Build — include this change = 「빌드 — 이번 변경을 담는다」, Launch — daemon first, isolated data folder = 「띄우기 — 데몬 먼저, 격리 데이터 폴더」, GUI cleanup = 「GUI 뒷정리」, Costly checks (announce and proceed) = 「비용 있는 검사 (알리고 진행)」, Cleanup = 「뒷정리」.
