# S60 — tracking quick wins · TRD (parent)

**Status:** Draft r1 · 2026-12-10 · parent TRD, no step TRDs · canonical ADRs: ADR-0142 (amendment to file, T-30), ADR-0291 (amendment to file, T-55 · T-124), new ADR for T-33. ADR-0350 decision 4 (T-97), ADR-0352 (T-98 wording), ADR-0447 (T-168) and ADR-0309 stand.

PRD: `prd.md` (R1–R15, AC1–AC13). Item texts: `docs/tracking.md`.

## 1. Scope and state check

I checked every item against the code at `0c3b99b4`, which includes the multi-daemon merge `f3d21e67`. Corrections to the item texts and to the brief:

- **T-33: the roster file is `agent-profiles.json`, not `agents.json`.** S25 (`47a7f6c7`) moved the store to a new file name, and ADR-0314 decision 5 says the old `agents.json` is never read, written or deleted. `agent-profiles.json` is in no `v*` tag (v0.4.0 still writes `agents.json`). So a downgrade to v0.3.x/v0.4.0 loses nothing today: those builds read their own untouched file. The fix still matters: if it lands before v0.5.0, every build that ever writes `agent-profiles.json` carries it. By ADR-0398 no reader for older shapes is designed. The user's decision is applied to the new file as stated.
- **T-158:** there are now three workflow files. `pages.yml` also pins `actions/checkout` v4.4.0. Line numbers in the item have moved.
- **T-30:** the multi-daemon merge grew `messaging/src/service.rs` (peer mail) but added no new use of the target axis. `drain_queue` still resolves `target` by `a.id == recipient`, so the target id always equals the queue key.
- **T-54 (a):** zero callers confirmed. Doc references are in platform `process.rs` (header), platform `lib.rs` (header), agent `transport/spawn.rs` (comment) and daemon `bin/roundtrip_smoke.rs` (comment).
- **T-98:** the daemon `lib.rs` comment is now at the guard acquire ("The guard must live for the process lifetime"), not ~604.
- **T-113:** the suspicion holds on code reading. react-arborist 3.9.0 `row-container.js` renders `tree.renderNode` as a component (`_jsx(Node, …)`), so a new `NodeRenderer` identity per `AgentList` render remounts every row.

**Dropped or reduced:**
- **T-93 → verify only.** `session_flags` has ended L5's `cmd → codex` tree through `end_tree` since `3211b40d` (2026-11-26, after the finding): it kills via `TreeRoot` and waits for `members_gone` before `SceneRoot` drops. (iii) runs `codex --version` outside the scene root. So the leak is likely gone. U1's codex lane checks it; if a folder is still left, the fix in the item ("wait, or retry the removal briefly") goes into U1.
- **T-167 (d)**, the shared slow-exit helper, is not done (fork F9).
- **T-107 (3)** is an observation without a "Next". It is not in scope.

## 2. Module boundaries touched

- base (`file.rs`): T-124, T-55
- platform: `process.rs` (T-54a), `shell.rs` (T-92), `spawn.rs` tests (T-167 a/b)
- agent: `persistence/mod.rs` and `profile.rs` (T-33), `backend/codex/cmdline.rs` and `settings.rs` tests (T-92), `types.rs` test (T-156), `usage/process.rs` tests (T-167 b), `tests/codex_launch_live.rs` (T-93 if needed)
- messaging: `service.rs` (T-30)
- daemon: `connection_core.rs` and `agent_conn.rs` (T-97), `messaging_host.rs` comment (T-30), `Cargo.toml` and `Cargo.lock` (T-152), `lib.rs` comment (T-98), `experiment/record.rs` test (T-156), `tests/launch_kits_live.rs` (T-121), `bin/roundtrip_smoke.rs` comment (T-54a)
- shell: `state/saver.rs` (T-55), `spare/mod.rs` and `commands/spare.rs` (T-168)
- asset-library: `edit.rs` (T-123); `path.rs`, `mounts.rs`, `trash.rs`, `validate.rs`, `store.rs`, `resolve.rs`, `relink.rs`, `lib.rs` and `ops.rs` (tests, text and comments)
- frontend: `src/components/agent/AgentList.tsx` (+ test) (T-113)
- CI: `.github/workflows/{ci,cross-platform,pages}.yml` (T-158)

No crate or package is added or removed. No wire or protocol change.

## 3. Items — decision and boundary

### T-33 — tolerant roster read (user decision 2026-12-10)
- **Skip rule:** an entry is skipped only when `command.kind` is a string that is not one of this build's `AgentCommand` tags. An entry with a known kind that fails to deserialize, or with no string kind, keeps today's rule (the whole file is damaged and copied aside before the first save). The list of known tags lives next to `AgentCommand` (`profile.rs`), and a test pins it to the serde variants.
- **Kept entries:** the raw JSON values from the load the registry came from (the first load, same rule as `Claim`), in file order. Every save writes the registry's entries, then the kept ones. Nothing else edits, shows or counts them. A load refusal (newer edition, unreadable) is unchanged and keeps nothing.
- **Shape check:** `list_shape` and `read_list` share the rule (ADR-0291 R7 D1). A file whose only problem is unknown kinds is `Usable`, not damaged.
- **Log:** one WARN at load names the count and the unknown kinds (kind tags only, no field values, so no env leaks).
- **Comment drift:** `profile.rs` says "a new variant ... bump the PROFILES schema_version". That changes in the same commit: a new variant no longer needs a bump for builds with this fix; builds without it are older than the file.
- **Test:** an unknown-kind file loads the known entries, and save round-trips the unknown entry with no `.corrupt` copy. The existing test `a_file_with_one_unreadable_item_is_corrupt_and_copied_aside_before_the_first_save` keeps its intent with a different breakage (a known kind with a bad field).

### T-30 — clear the dead target axis (amends ADR-0142 decision 2)
- Remove `in_flight_targets`, `deferred_by_target`, `FlightSettle.targets` and `release_targets`, the target-axis deferral branch in `drain_queue` and its log count. `deferred_flush` becomes a set of recipient ids; its value was always `[recipient]` (ADR-0309).
- **Premise for the code comment** on `drain_queue` step 0 and `deferred_flush`: one drain injects only into the roster entry whose id equals the queue key (ADR-0309), so the queue axis is the same-session exclusion. A change that lets a queue resolve to another session must bring a target axis back.
- The step-0 queue axis, `FlightSettle`'s receipt settlement, the echo order (release, then press) and `DrainReport` scopes stay. ADR-0142 decision 3 stays; its multi-target premise is moot but harmless.
- The test accessor for `in_flight_targets` goes, and tests that asserted its reclaim assert the queue-axis reclaim instead (`in_flight_len` is 0 after settle). The `messaging_host.rs` `run_flush_lane` comment drops its T-30 sentence.
- Closes T-30.

### T-97 — one stopping latch per daemon (matches ADR-0350 decision 4, no ADR change)
- `AgentConnections` owns one `Arc<AtomicBool>` and hands a clone to every `ConnectionCore`, as it does the other shared handles. The `ConnectionCore` struct doc goes back to "every field except `llm_policy` is a shared handle". The test-only spawn counter is shared the same way.
- Both existing tests build two cores from one `AgentConnections` (or two cores sharing the latch) and keep their names, which are now true.

### T-55 — an unsynced write is its own outcome (amends ADR-0291 R10)
- base: when the rename succeeded and `sync_dir` failed, the shared write core returns a new `WriteOutcome` variant (unsynced). `WriteOutcome` stays `Copy`; base logs the sync error (folder, error) at WARN where it happens. `write_atomic_unless` returns the variant. The `()`-returning wrappers (`write_atomic`, `copy_atomic`, the `_new` pair, `copy_aside`) keep answering `Ok`, because the content is in place. Their doc says so and points callers that act on durability to the outcome form.
- shell `state/saver.rs`: on unsynced, bookkeep as written (revision, claim) but skip `drop_answered_copy`. The next synced write drops it.
- Out of scope: boot's crash-copy capture before the run-marker overwrite (same folder, rare squared). It is recorded as a residual in the ADR.
- On Windows `sync_dir` is a no-op, so nothing changes there.

### T-124 — create-new temp everywhere (amends ADR-0291 R12)
- Every base atomic writer opens its temp create-new. On `AlreadyExists` it draws a fresh `temp_path`, up to a bounded number of draws (asset-library uses 16), then fails `AlreadyExists`. A taken name is never opened, emptied or removed. `TempOpen::Truncate` goes.
- The no-replace writers (`write_atomic_new`, `copy_atomic_new`) get the same redraw (fork F5). Their target-side `AlreadyExists` (from `rename_new`) stays distinct from the temp-side collision. The test `write_atomic_new_does_not_reuse_a_pre_placed_temp_file` changes from "fails" to "succeeds and leaves the planted file alone".
- Comments made wrong by this change are fixed in the same commit: asset-library `store.rs` header (the T-124 caveat) and `trash.rs` `replace_file` ("Not base `write_atomic`, whose temp open follows a link"). `replace_file` itself stays.

### T-123 — re-check before the rewrite
- Right before `write_atomic`, inside the same library write hold, `rewrite_in` reads the file's tag again. If it differs from the tag read at entry, nothing is written and the item is refused `rev-mismatch` (`Conflict`), the same answer as a client `base_rev` mismatch (fork F6). The catalog is not updated from the stale bytes. Every walk that calls `rewrite_in` (relink, mount rename, 9b delete-detach/move/rename) already handles a per-item refusal.
- **Residual:** an outside write between the re-check and the rename is still lost (no file lock across processes). The `rewrite_in` comment says so.

### T-92 — one metachar set
- `platform::shell` exposes the cmd metachar set. The codex guard uses it for its no-space rule, minus `%`, which keeps its own "fewer than two" rule. A change to the platform set then reaches the guard. Add the `>` row to the guard's table test (`settings.rs` `the_working_folder_blocks_only_the_terminal_mode_by_the_cd_rule` or the `cmdline.rs` tests).

### T-152 — drop `tracing-subscriber` from the daemon manifest
- Remove the line. `Cargo.lock` changes the daemon's dependency list only; base still pulls the package.

### T-158 — Node 24 actions
- Bump every `actions/checkout` and `actions/setup-node` pin in the three workflow files to the latest release that runs on Node 24, with the full SHA and the version comment. The coder reads each release's `action.yml` `runs.using`. The pages actions (`configure-pages`, `upload-pages-artifact`, `deploy-pages`) are checked the same way and bumped only if they still run on Node 20.

### T-168 — no "rebuilding" WARN during an unload
- `commands::spare::on_spare_window_destroyed` asks the UI gate (`ui_gate` on the current phase) before it decides. With no UI (`Unloading`, `Absent`, `Failed`), the pool entry is still removed, the line is DEBUG ("UI not present — not rebuilding") and no build is spawned. The worker-entry check of ADR-0447 stays. `Building` passes the gate, so a rebuild during a UI build still runs.

### T-98 — doc gap only
- The ADR-0352 sentence "the single-instance guard holds `daemon.json` for the daemon's life" becomes "for `run()`'s life", plus a known-gap line: a create still in `spawn_blocking` when `run()` returns can write the roster after the guard is released (tracking T-98). How the ADR is changed is in §6. The daemon `lib.rs` comment ("must live for the process lifetime") gets the same correction. T-98 stays open for the code fix.

### T-113 — stable row renderer
- `NodeRenderer` moves to module level (stable identity). What changes per render (handlers, busy set, row errors, edit target and draft) reaches it through a React context that `AgentList` provides (fork F7). Row behaviour (click, double-click, menu, inline rename, the in-flight guard) is unchanged.

### T-54 (a) — dead `kill_tree`
- Delete `platform::process::kill_tree` and its Unix placeholder. Reword the four doc references so they keep their reasoning (why `taskkill /T` is unsafe) without naming the removed function. The test-local `kill_tree` helpers stay. T-54 stays open.

### Test and text sub-items (as triaged)
- **T-121:** `PathError::NotUnderRoot` text says "not under the mount folder". mounts.rs gets two tests: a short-budget waiter timing out on the load judgement, and recovery after a panicked judgement (exactly one replacement runner). `launch_kits_live.rs` L4–L6 run `kill_and_reap` from a drop guard.
- **T-132:** (5) the `judge_in_files` remaining-row `why` says the record "is missing or cannot be read". (6) one DEBUG line per remaining row in `judge_in_files`, carrying address and code, no content. (2) a test restoring an empty-folder fallback row. (7) the view-vs-empty-all test waits on a progress signal instead of parking under the 5 s `IO_LIMIT`.
- **T-126 (1), T-129 (11), T-130 (11):** the three tests the QA mutants survived.
- **T-117:** (a) plugging the profile-edit port twice keeps the first port. (b) a relink part (b) test where the other missing target is a folder.
- **T-107:** rename `check_skill_runs_the_port_with_the_library_parser` and `listed_at_is_the_draw_before_the_step_that_yields_the_folder` to what they pin. Add the two folder-instruction placement tests: a folder in a nested preset, and a folder repeated across presets.
- **T-167:** (a) an RAII guard removes the temp folder of `members_gone_waits_for_a_slow_exiting_member`. (b) both slow-exit helper pairs (platform `spawn.rs`, agent `usage/process.rs`) stop discarding the nested helper's stderr, so a failed launch shows its cause. (c) `a_first_scan_whose_wait_for_the_load_judgement_runs_out_records_nothing_and_goes_round` asserts no mount is recorded before `drop(held)`.
- **T-156:** serde shape pins (JSON literal per variant) for `PtyEvent` and `InjectionRecord`.

## 4. Data shape (persisted)

- `agent-profiles.json`: unchanged schema (`schema_version` 1). New read rule only (T-33). An entry of an unknown kind is written back as read.
- No other persisted or wire shape changes. `WriteOutcome` is crate-internal API (base → shell).

## 5. Test plan

Rows from `.claude/skill-bindings/qa.md` 「돌릴 것 표」 and the local lanes:

| Unit | Rows hit | Runs |
|---|---|---|
| U1 | Rust source (base, platform, agent, shell `saver.rs`) · claude + codex lane paths (`platform/src/shell.rs`; codex: `backend/codex/**`, `tests/codex_launch_live.rs`) | full regression · claude lane · codex lane (AC7: check for `engram-live-l5-*` leftovers) · mutation checks: T-33 unknown-kind test, T-124 planted-temp test, T-55 saver keep-copy test |
| U2 | Rust source · `Cargo.toml`/`Cargo.lock` · claude lane (`messaging/src/**`, `daemon/src/lib.rs`, `tests/launch_kits_live.rs`) · codex lane (`launch_kits_live.rs`, `daemon/src/lib.rs`) | full regression · claude lane · codex lane · mutation checks: T-97 two-core test, T-168 unload test; T-30 is covered by the existing deferral/echo tests (re-run, no new mutant) |
| U3 | Rust source (asset-library) · claude + codex lane paths (`asset-library/src/**`) | full regression · claude lane · codex lane · mutation checks: T-123 re-check test, T-126 (1), T-129 (11), T-130 (11) (the three mutants that survived before must now be caught) |
| U4 | Frontend (`src/**`) → GUI on · "other" (workflow files) | full regression · GUI: tree rename in the real app (caret kept while typing). Korean IME composition goes to `docs/unverified-tests.md` as a user row. Mutation check: the T-113 vitest with the renderer re-inlined. T-158: CI run after push + cross-platform probe (+ the first `pages.yml` run on master) |

- No row enables the shell real-daemon lane or the real-process Job lane. `roundtrip_smoke.rs` is a comment-only change.
- The "comment-only" judgement applies to the ADR and comment parts of T-98 and T-54a when they ride with code; the unit's code changes decide the row.

## 6. ADRs to file (after the PRD+TRD review, before coding)

1. **ADR (amends ADR-0142 decision 2 and its decision 1 sentence; restores ADR-0125's single-axis wording):** the target-axis exclusion is removed. Since ADR-0309 the queue key is the injection target, so the queue axis is the same-session exclusion. The premise that would bring a target axis back is stated. Closes T-30.
2. **ADR (amends ADR-0291 R10 and R12):** (a) a folder-sync failure after a successful rename is a separate write outcome, and callers that delete restore state on success do not do so on it (T-55); boot's crash-copy capture is the recorded residual. (b) Every atomic writer creates its temp new and draws another name on a collision; a taken name is never opened (T-124).
3. **ADR (new; relates to ADR-0291 R7, ADR-0314 decision 5, ADR-0398):** the profile file is read entry by entry. An entry of an unknown `command.kind` is skipped and written back unchanged. A new `AgentCommand` variant needs no `schema_version` bump. Only builds with this rule are protected (T-33, user decision 2026-12-10).
4. **ADR-0352 wording (T-98):** the guard lasts for `run()`'s life, plus the in-flight create gap. This goes through `/engram-adr` as a correction note on ADR-0352. If the ADR rules forbid body edits, it becomes a one-line amendment ADR.

No ADR for T-97 (it matches ADR-0350 decision 4), T-168 (ADR-0447 unchanged), T-123, T-92, T-152, T-158, T-113 or T-54a.

**Reference file:** 없음 — `docs/reference/architecture.md` names none of these mechanisms.

## 7. Implementation units

Each unit ends with the build and its QA rows green.

- **U1 — base · platform · agent (+ shell `saver.rs`):** T-124 → T-55 (same file, in that order) · T-54a · T-167 (a)(b) · T-33 · T-92 · T-93 (verify; fix only if the lane shows leftovers) · T-156 `PtyEvent`. It also carries the asset-library comment fixes T-124 makes wrong (`store.rs` header, `trash.rs` `replace_file`) and the agent/daemon comment rewording of T-54a.
- **U2 — messaging · daemon · shell spare:** T-30 · T-97 · T-152 · T-98 (doc) · T-121 live L4–L6 drop guard · T-156 `InjectionRecord` · T-168.
- **U3 — asset-library:** T-123 · T-107 · T-117 (a)(b) · T-121 (text + mounts tests) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (c).
- **U4 — frontend · CI:** T-113 · T-158.

**Order and parallelism:**
- U3 comes after U1: they share `asset-library/src/store.rs` and `trash.rs`.
- U1 and U2 share no file and can be coded in parallel.
- U4 shares nothing with the Rust units and can run any time.
- QA runs are one at a time (qa binding: local stages do not run in parallel).
- Suggested order: U1 ∥ U2 ∥ U4 → U3.

## 8. Forks

| # | Fork | Default taken | Who |
|---|---|---|---|
| F1 | T-33: skip only an unknown `kind` vs skip any unreadable entry | only an unknown `kind` (the user's wording; other damage keeps the copy-aside rule) | 메인이 정함 |
| F2 | T-33: report kept entries in `agent.list`/status vs a log line only | a WARN log line at load (not a failure; nothing to act on) | 메인이 정함 |
| F3 | T-55: an unsynced write is surfaced by a log line only, not as a lasting signal (failure-reporting rule c) | log only, crash copy kept. The save itself succeeded, nothing is lost, and the next synced save clears it. This departs from rule c, so the binding asks for the user | 종결 보고에서 물음 |
| F4 | T-55: also guard boot's crash-copy capture | no (recorded residual) | 메인이 정함 |
| F5 | T-124: give the no-replace writers the same redraw vs keep their "fail on a taken temp" rule | same redraw (one temp rule, less code) | 메인이 정함 |
| F6 | T-123: answer code for a file changed under the write | `rev-mismatch` (`Conflict`), the existing answer for a changed base | 메인이 정함 |
| F7 | T-113: context vs refs for the per-render values | context | 메인이 정함 |
| F8 | T-93: verify first vs code the wait/retry now | verify first in U1's codex lane | 메인이 정함 |
| F9 | T-167 (d): shared slow-exit helper | not done (needs a cross-crate test-support export for two copies) | 메인이 정함 |
| F10 | Token lanes: run claude + codex lanes in each of U1, U2 and U3 (the binding) vs once after U3 | per unit, as the binding says | 메인이 정함 |
| F11 | T-168: gate check in the destroy adapter vs reword only | gate check in the adapter (accurate; `Building` still rebuilds) | 메인이 정함 |

## 9. Risks

- **T-30:** see PRD §6. The amendment ADR and the `drain_queue` comment carry the premise.
- **T-124:** a redraw bug touches every save. Mitigated by base tests (planted file, planted link off Windows, draws exhausted) and the full regression.
- **T-33:** kept entries cannot be deleted from a build that does not know them (accepted). Id collisions are not handled (ids are UUIDs).
- **U2/U3 lanes:** the token lanes leave threads in the user's real `~/.codex` and session records in `~/.claude/projects/` (qa binding). F10 decides how many runs.

## Decisions

## Review record
