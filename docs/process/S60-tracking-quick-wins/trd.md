# S60 — tracking quick wins · TRD (parent)

**Status:** Implemented · 2026-12-10 · parent TRD, no step TRDs · canonical ADRs: ADR-0485 (T-33), ADR-0486 (amends ADR-0291 R12, T-124), ADR-0487 (amends ADR-0352, T-98). ADR-0350 decision 4 (T-97), ADR-0447 (T-168), ADR-0072 and ADR-0314 decision 5 stand.

PRD: `prd.md` (R1–R13, AC1–AC12). Item texts: `docs/tracking.md`.

## 1. Scope and state check

I checked every item against the code at `0c3b99b4`, which includes the multi-daemon merge `f3d21e67`. Corrections to the item texts:

- **T-33: the roster file is `agent-profiles.json`, not `agents.json`.** S25 (`47a7f6c7`) moved the store to a new file name, and ADR-0314 decision 5 says the old `agents.json` is never read, written or deleted. `agent-profiles.json` is in no `v*` tag (v0.4.0 still writes `agents.json`). So a downgrade to v0.3.x/v0.4.0 loses nothing today: those builds read their own untouched file. The fix still matters: if it lands before v0.5.0, every build that ever writes `agent-profiles.json` carries it. By ADR-0398 no reader for older shapes is designed. The user's decision is applied to the new file as stated.
- **T-158:** there are three workflow files. `pages.yml` also pins `actions/checkout` v4.4.0. Line numbers in the item have moved.
- **T-54 (a):** zero callers confirmed. Doc references are in platform `process.rs` (header), platform `lib.rs` (header), agent `transport/spawn.rs` (comment) and daemon `bin/roundtrip_smoke.rs` (comment).
- **T-98:** the daemon `lib.rs` comment is now at the guard acquire ("The guard must live for the process lifetime"), not ~604.
- **T-113:** the suspicion holds on code reading. react-arborist 3.9.0 `row-container.js` renders `tree.renderNode` as a component (`_jsx(Node, …)`), so a new `NodeRenderer` identity per `AgentList` render remounts every row.

**Dropped or reduced:**
- **T-30:** the axis is not dead. It guards the drain tail window (settle → `release_targets`), so it is kept. Tracking is updated by main.
- **T-55:** dropped from S60. It is a POSIX-only gap (`sync_dir` is a no-op on Windows), and the design was incomplete. After an unsynced final save, a restart reads the new `resolved_crash_copy` hash and boot deletes the matching copy (`src-tauri/src/state/boot.rs` `remove_answered_copy`). Also, base has no logging today; callers log. It stays open in tracking for the porting work.
- **T-93 → verify only.** `session_flags` has ended L5's `cmd → codex` tree through `end_tree` since `3211b40d` (2026-11-26, after the finding): it kills via `TreeRoot` and waits for `members_gone` before `SceneRoot` drops. (iii) runs `codex --version` outside the scene root. So the leak is likely gone. U1's codex lane checks it; if a folder is still left, the fix in the item ("wait, or retry the removal briefly") goes into U1.
- **T-167 (d)**, the shared slow-exit helper, is not done (fork F7).
- **T-107 (3)** is an observation without a "Next". It is not in scope.

## 2. Module boundaries touched

- base (`file.rs`): T-124
- platform: `process.rs` (T-54a), `shell.rs` (T-92), `spawn.rs` tests (T-167 a/b)
- agent: `persistence/mod.rs`, `profile.rs`, `manager.rs` (`try_reparent_agent` outcome) and `commands.rs` (`AgentCommandHost::reparent_agent` and its test implementations, `agent.move`) (T-33), `backend/codex/cmdline.rs` and `settings.rs` tests (T-92), `types.rs` test (T-156), `usage/process.rs` tests (T-167 b), `tests/codex_launch_live.rs` (T-93 if needed)
- daemon: `connection_core.rs` (T-97; T-33 wire projection and the `ReparentProfile` refusal text) and `agent_conn.rs` (T-97), `Cargo.toml` and `Cargo.lock` (T-152), `lib.rs` comment (T-98), `experiment/record.rs` test (T-156), `tests/launch_kits_live.rs` (T-121), `bin/roundtrip_smoke.rs` comment (T-54a)
- shell: `spare/mod.rs`, `spare/tests.rs` and `commands/spare.rs` (T-168)
- asset-library: `edit.rs` (T-123); `path.rs`, `mounts.rs`, `trash.rs`, `validate.rs`, `store.rs`, `resolve.rs`, `relink.rs`, `lib.rs` and `ops.rs` (tests, text and comments)
- frontend: `src/components/agent/AgentList.tsx` (+ test) (T-113)
- CI: `.github/workflows/{ci,cross-platform,pages}.yml` (T-158)

No crate or package is added or removed. No wire or protocol change.

## 3. Items — decision and boundary

### T-33 — tolerant roster read (user decision 2026-12-10)
- **Skip rule:** an entry is skipped only when `command.kind` is a string that is not one of this build's `AgentCommand` tags. An entry with a known kind that fails to deserialize, or with no string kind, keeps today's rule (the whole file is damaged and copied aside before the first save). The list of known tags lives next to `AgentCommand` (`profile.rs`), and a test pins it to the serde variants.
- **Kept entries:** the raw JSON values from the load the registry came from (the first load, same rule as `Claim`), in file order. Every save writes the registry's entries, then the kept ones. Nothing edits them. A load refusal (newer edition, unreadable) is unchanged and keeps nothing.
- **Hierarchy:** kept agents take part in every hierarchy rule with their own `(id, parent_id)` as read, and are never changed. The rules are `normalize_hierarchy` (dangling, self-parent, two-level, `node_is_parent`) and `reparent_one_level` (parent must be a root, the moved node must have no children).
  - A known child whose stored `parent_id` names a kept agent is not dangling. Its link is kept on save when it is valid under ADR-0072; an invalid chain follows the known-agents rule below.
  - A known node with a kept child counts as a parent. So moving visible root A that has kept child H under B is refused (no B → A → H chain; ADR-0072 one level).
  - A kept agent's own link is left alone even when a rule would clear it, for example when its known parent is deleted. The build that knows its kind normalizes it.
  - **Known agents: the existing normalization rules still win.** R1 promises to keep only links that are valid under ADR-0072. A link that is already invalid is cleared as today. In a pre-existing chain A → H → C (H kept, C known), C's parent H has its own parent (two-level), so C's link is cleared on save. H's link stays as read.
  - **Refusal wording (failure-reporting rule e):** when a move is refused only because the moved agent's children are all kept agents, the text says "This agent has child agents with backend kinds this version cannot show." This also covers kinds a later build removed. Otherwise the person and the LLM would see a root with no children and an unexplained refusal.
    - The registry's reparent returns one refusal reason value instead of today's `bool`, through `AgentManager::try_reparent_agent`.
    - Both refusal handlers map that value to the same text: the bus verb `agent.move` (`commands.rs`, `CONFLICT`) and the WebSocket `ReparentProfile` arm (`connection_core.rs`, today the generic "reparent rejected (missing/self-parent/cycle/2-level)").
    - The tree drag (`AgentList.tsx` `reparent`) already shows the error string inside `agent.reparentFailed` (`{err}`), so the frontend needs no change.
    - Other refusals keep their current sentence on each route. This is a bus/CLI error string, so it is English only, like the other `CommandError` texts; there is no `en.ts`/`ko.ts` key.
  - The registry gets the kept `(id, parent_id)` pairs from the store at load. They feed the rules as an extra read-only input to the internal map.
- **One projection point for the view:** `ProfileRegistry` gets one function that presents a profile for outbound use: a stored `parent_id` that names a kept agent becomes `None`. The registry's presented reads (a presented `list`/`get`) apply it. Every outbound route reads through them:
  - the daemon wire profile (`connection_core.rs` `profile_to_wire` / `core_profiles_to_wire` callers)
  - the manager roster (`manager.rs` `roster`, live and asleep rows), which feeds the `agent.list` reply (`commands.rs` `verb_list`) and the move-refusal read (`commands.rs` reparent's `gone` check).
  The raw `list`/`get` stay for the write-back paths, so a snapshot round trip (spawn reinsertion, `upsert`/`update_with`) never clears the stored link. The render invariant ("no dangling parent reference", `profile.rs` `try_remove` doc, ADR-0072) holds for every outbound view.
- **Shape check:** `list_shape` and `read_list` share the rule (ADR-0291 R7 D1). A file whose only problem is unknown kinds is `Usable`, not damaged.
- **Log:** one WARN at load names the count and the unknown kinds (kind tags only, no field values, so no env leaks). There is no lasting signal (fork F2).
- **Comment drift:** `profile.rs` says "a new variant ... bump the PROFILES schema_version". That changes in the same commit: a new variant no longer needs a bump for builds with this fix; builds without it are older than the file.
- **Accepted, out of scope:** a new value in another enum inside a known kind (`output_format`, `restart_policy`) still fails the whole load. Duplicate names can arise because an older build cannot see kept agents.
- **Tests:**
  - an unknown-kind file loads the known entries, and save round-trips the unknown entry (equal as a JSON value) with no `.corrupt` copy
  - a known child of a kept parent keeps its `parent_id` in the file, and shows at the root in both the wire profile and an actual `agent.list` reply
  - moving visible root A that has kept child H under B is refused (`reparent_one_level`) with the kept-children wording on both routes (`agent.move` reply and `ReparentProfile` error reply), and `normalize_hierarchy` keeps H's link and A's root place on save
  - a file holding A → H → C (H kept, C known): on save C's `parent_id` is cleared and H's link is unchanged
  - the outbound root value is asserted per response: wire profile `parent_id: null`; `agent.list` row `parent` exactly as the `AgentRow` shape emits `None`
  - the existing `a_file_with_one_unreadable_item_is_corrupt_and_copied_aside_before_the_first_save` keeps its intent with a different breakage (a known kind with a bad field).

### T-97 — one stopping latch per daemon (matches ADR-0350 decision 4, no ADR change)
- `AgentConnections` owns one `Arc<AtomicBool>` and hands a clone to every `ConnectionCore` from its factory (`build`), as it does the other shared handles. The `ConnectionCore` struct doc goes back to "every field except `llm_policy` is a shared handle". The test-only spawn counter is shared the same way.
- **Order:** in the `StopDaemon` arm the latch check comes first, before the force/running-agent check. While a stop is in progress, any `StopDaemon` (any connection, any `force`) only joins: Ack, then `Close`. Only the first `StopDaemon` is judged by the force policy. A refused `force=false` request does not set the latch.
- **Tests:** they build both cores through the production `AgentConnections` factory (`build`/`handler_for`), not by sharing a latch by hand, so a factory that goes back to one latch per core fails them. The existing two tests move to that shape and keep their names. One more case: `force=false` with a running agent while a stop is in progress joins.

### T-124 — create-new temp everywhere (amends ADR-0291 R12)
- Every base atomic writer opens its temp create-new. On `AlreadyExists` at the temp name it draws a fresh name, up to a bounded number of draws (asset-library uses 16). A taken name is never opened, emptied or removed. `TempOpen::Truncate` goes.
- **Draws exhausted** fails with an error kind other than `AlreadyExists`. daemon `link/peer/identity.rs` `back_up` reads `AlreadyExists` as "backup name taken", and the no-replace writers use it for "target exists". The coder picks the kind and the message names the temp folder.
- The no-replace writers (`write_atomic_new`, `copy_atomic_new`) get the same redraw (fork F3). Their target-side `AlreadyExists` (from `rename_new`) is unchanged. The test `write_atomic_new_does_not_reuse_a_pre_placed_temp_file` changes from "fails" to "succeeds and leaves the planted file alone".
- **Test seam:** the private write core takes the temp-name source as a parameter, like its existing `rename`/`retry`/`sync_dir` seams. Production passes `temp_path`; tests pass a scripted sequence. Tests plant fewer names than the draw limit for the success case and all of them for the exhaustion case, without relying on the process-wide counter. This is the smaller change than deriving planted names from the shared generator.
- Comments made wrong by this change are fixed in the same commit: asset-library `store.rs` header (the T-124 caveat) and `trash.rs` `replace_file` ("Not base `write_atomic`, whose temp open follows a link"). `replace_file` itself stays.

### T-123 — re-check before the rewrite
- Right before `write_atomic`, inside the same library write hold, `rewrite_in` reads the file's tag again. If it differs from the tag read at entry, the file is re-read through the same admission path as the first read: bytes equal to the ones the edit read → the write goes ahead; different bytes, or a re-read that fails or is no longer admissible (grown past the read cap, now a link) → nothing is written and the item is refused `rev-mismatch` (`Conflict`), the same answer as a client `base_rev` mismatch (fork F4). The catalog is never updated from stale or unadmitted bytes. (Refined in code review 2026-12-10.)
- **Caller-visible:** the walks that call `rewrite_in` (relink, mount rename, 9b delete-detach/move/rename) already carry per-item refusals. Their answers can now hold this `rev-mismatch` skip (PRD §1).
- **Residual:** an outside write between the re-check and the rename is still lost (no file lock across processes). The `rewrite_in` comment says so.

### T-92 — one metachar set
- `platform::shell` exposes the cmd metachar set. The codex guard uses it for its no-space rule, minus `%`, which keeps its own "fewer than two" rule. A change to the platform set then reaches the guard. Add the `>` row to the guard's table test (`settings.rs` `the_working_folder_blocks_only_the_terminal_mode_by_the_cd_rule` or the `cmdline.rs` tests).

### T-152 — drop `tracing-subscriber` from the daemon manifest
- Remove the line. `Cargo.lock` changes the daemon's dependency list only; base still pulls the package.

### T-158 — Node 24 actions
- Bump every `actions/checkout` and `actions/setup-node` pin in the three workflow files to the latest release that runs on Node 24, with the full SHA and the version comment. The coder reads each release's `action.yml` `runs.using`.
- The pages actions (`configure-pages`, `upload-pages-artifact`, `deploy-pages`) are checked the same way and bumped only if they still run on Node 20.
- The `ci.yml` `upload-artifact` (v7.0.1) and `download-artifact` (v8.0.1) pins were checked and are out of R8's scope.

### T-168 — no "rebuilding" WARN without a UI
- `SpareState::on_destroyed` takes a UI-present flag. The adapter `commands::spare::on_spare_window_destroyed` passes `ui_gate` on the current phase.
- With no UI (`Unloading`, `Absent`, `Failed`): the pool entry is still removed, the line is DEBUG ("UI not present — not rebuilding"), and `false` (no build) is returned. With a UI: today's behaviour.
- The decision is unit-testable in `spare/tests.rs` without a window (AC9). The worker-entry check of ADR-0447 stays. `Building` passes the gate, so a rebuild during a UI build still runs.

### T-98 — doc gap only
- A one-line amendment ADR to ADR-0352: the single-instance guard holds `daemon.json` for `run()`'s life, not the process's. A create still in `spawn_blocking` when `run()` returns can write the roster after the guard is released (tracking T-98). ADR-0352's body is not edited, because ADRs are never overwritten (decisions README). The daemon `lib.rs` comment ("must live for the process lifetime") gets the same correction and cites the new ADR. T-98 stays open for the code fix.

### T-113 — stable row renderer
- `NodeRenderer` moves to module level (stable identity). What changes per render (handlers, busy set, row errors, edit target and draft) reaches it through a React context that `AgentList` provides (fork F5). Row behaviour (click, double-click, menu, inline rename, the in-flight guard) is unchanged.

### T-54 (a) — dead `kill_tree`
- Delete `platform::process::kill_tree` and its Unix placeholder. Reword the four doc references so they keep their reasoning (why `taskkill /T` is unsafe) without naming the removed function. The test-local `kill_tree` helpers stay. T-54 stays open.

### Test and text sub-items (as triaged)
- **T-121:** `PathError::NotUnderRoot` text says "not under the mount folder". mounts.rs gets two tests: a short-budget waiter timing out on the load judgement, and recovery after a panicked judgement (exactly one replacement runner). `launch_kits_live.rs` L4–L6 run `kill_and_reap` from a drop guard.
- **T-132:** (5) the `judge_in_files` remaining-row `why` says the record "is missing or cannot be read". (6) one DEBUG line per remaining row in `judge_in_files`, carrying address and code, no content. (2) a test restoring an empty-folder fallback row. (7) the view-vs-empty-all test waits on a progress signal instead of parking under the 5 s `IO_LIMIT`.
- **T-126 (1):** the missing test, which pins that S's leftover catalog range stays when the empty-only removal of S fails.
- **T-129 (11), T-130 (11):** the two tests whose QA mutants survived (the destination `.trash` broken between copy and hold; the spelling into-itself check of `copy_items`).
- **T-117:** (a) plugging the profile-edit port twice keeps the first port. (b) a relink part (b) test where the other missing target is a folder.
- **T-107:** rename `check_skill_runs_the_port_with_the_library_parser` and `listed_at_is_the_draw_before_the_step_that_yields_the_folder` to what they pin. Add the two folder-instruction placement tests: a folder in a nested preset, and a folder repeated across presets.
- **T-167:** (a) an RAII guard removes the temp folder of `members_gone_waits_for_a_slow_exiting_member`. (b) both slow-exit helper pairs (platform `spawn.rs`, agent `usage/process.rs`) stop discarding the nested helper's stderr, so a failed launch shows its cause. (c) `a_first_scan_whose_wait_for_the_load_judgement_runs_out_records_nothing_and_goes_round` asserts no mount is recorded before `drop(held)`.
- **T-156:** serde shape pins (JSON literal per variant) for `PtyEvent` and `InjectionRecord`.

## 4. Data shape (persisted)

- `agent-profiles.json`: unchanged schema (`schema_version` 1). New read rule only (T-33). An entry of an unknown kind is written back equal as a JSON value; key order may differ, since `serde_json` has no `preserve_order` here.
- No other persisted or wire shape changes.

## 5. Test plan

Rows from `.claude/skill-bindings/qa.md` 「돌릴 것 표」 and the local lanes:

| Unit | Rows hit | Runs |
|---|---|---|
| U1 | Rust source (base, platform, agent, daemon `connection_core.rs`) · claude + codex lane paths (`platform/src/shell.rs`; codex: `backend/codex/**`, `tests/codex_launch_live.rs`) | full regression · claude lane · codex lane (AC6: check for `engram-live-l5-*` leftovers) · mutation checks: T-33 unknown-kind test, T-33 kept-parent test (raw read instead of the presented read on one route), T-33 kept-child move refusal (and its wording) on `agent.move` and on `ReparentProfile` (restore only the generic WebSocket error — the test must fail), T-33 A → H → C clear, T-124 planted-temp test, T-124 draws-exhausted kind |
| U2 | Rust source · `Cargo.toml`/`Cargo.lock` · claude + codex lane paths (`tests/launch_kits_live.rs`, `daemon/src/lib.rs`) | full regression · claude lane · codex lane · mutation checks: T-97 factory test (one latch per core again), T-97 latch-before-force order, T-168 no-UI decision |
| U3 | Rust source (asset-library) · claude + codex lane paths (`asset-library/src/**`) | full regression · claude lane · codex lane · mutation checks: T-123 re-check test, T-126 (1) (the new test catches a broken range keep), T-129 (11), T-130 (11) (the two mutants that survived before must now be caught) |
| U4 | Frontend (`src/**`) → GUI on · "other" (workflow files) | full regression · GUI: tree rename in the real app (caret kept while typing). Korean IME composition goes to `docs/unverified-tests.md` as a user row. Mutation check: the T-113 vitest with the renderer re-inlined. T-158: CI run after push + cross-platform probe (+ the first `pages.yml` run on master) |

- No row enables the shell real-daemon lane or the real-process Job lane. `roundtrip_smoke.rs` is a comment-only change.
- The "comment-only" judgement applies to the comment parts of T-98 and T-54a when they ride with code; the unit's code changes decide the row.

## 6. ADRs to file (after the PRD+TRD review, before coding)

1. **ADR (amends ADR-0291 R12):** every atomic writer creates its temp new and draws another name on a collision. A taken name is never opened. Running out of draws is an error distinct from `AlreadyExists` (T-124).
2. **ADR (new; relates to ADR-0291 R7, ADR-0314 decision 5, ADR-0398, ADR-0072):** the profile file is read entry by entry. An entry of an unknown `command.kind` is skipped and written back unchanged. It takes part in every one-level hierarchy rule with its stored links (ADR-0072) but is never changed. One registry projection presents a known child of a kept agent as root on every outbound route. A new `AgentCommand` variant needs no `schema_version` bump. Only builds with this rule are protected. Accepted limits: new values of other enums, duplicate names (T-33, user decision 2026-12-10).
3. **ADR (one line, amends ADR-0352):** the single-instance guard lasts for `run()`'s life, and the in-flight create window is a known gap (T-98).

No ADR for T-97 (it matches ADR-0350 decision 4), T-168 (ADR-0447 unchanged), T-123, T-92, T-152, T-158, T-113 or T-54a.

**Reference file:** 없음 — `docs/reference/architecture.md` names none of these mechanisms.

## 7. Implementation units

Each unit ends with the build and its QA rows green.

- **U1 — base · platform · agent (+ daemon `connection_core.rs` for T-33's wire projection and `ReparentProfile` refusal text):** T-124 · T-54a · T-167 (a)(b) · T-33 · T-92 · T-93 (verify; fix only if the lane shows leftovers) · T-156 `PtyEvent`. It also carries the asset-library comment fixes T-124 makes wrong (`store.rs` header, `trash.rs` `replace_file`) and the agent/daemon comment rewording of T-54a.
- **U2 — daemon · shell spare:** T-97 · T-152 · T-98 (doc) · T-121 live L4–L6 drop guard · T-156 `InjectionRecord` · T-168.
- **U3 — asset-library:** T-123 · T-107 · T-117 (a)(b) · T-121 (text + mounts tests) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (c).
- **U4 — frontend · CI:** T-113 · T-158.

**Order and parallelism:**
- U3 comes after U1: they share `asset-library/src/store.rs` and `trash.rs`.
- U2 comes after U1: they share daemon `connection_core.rs` (T-33's reparent reason changes a signature the `ReparentProfile` arm uses).
- U2 and U3 share no file and can be coded in parallel.
- U4 shares nothing with the Rust units and can run any time.
- QA runs are one at a time (qa binding: local stages do not run in parallel).
- Suggested order: U1 (∥ U4) → U2 ∥ U3.

## 8. Forks

| # | Fork | Default taken | Who |
|---|---|---|---|
| F1 | T-33: skip only an unknown `kind` vs skip any unreadable entry | only an unknown `kind` (the user's wording; other damage keeps the copy-aside rule) | 메인이 정함 |
| F2 | T-33: skipped entries are reported by one WARN at load only, with no lasting signal or `agent.list`/status field (failure-reporting rule c) | WARN only | 종결 보고에서 물음 |
| F3 | T-124: give the no-replace writers the same redraw vs keep their "fail on a taken temp" rule | same redraw (one temp rule, less code) | 메인이 정함 |
| F4 | T-123: answer code for a file changed under the write | `rev-mismatch` (`Conflict`), the existing answer for a changed base | 메인이 정함 |
| F5 | T-113: context vs refs for the per-render values | context | 메인이 정함 |
| F6 | T-93: verify first vs code the wait/retry now | verify first in U1's codex lane | 메인이 정함 |
| F7 | T-167 (d): shared slow-exit helper | not done (two copies would need a cross-crate test-support export) | 메인이 정함 |
| F8 | Token lanes: run claude + codex lanes in each of U1, U2 and U3 (the binding) vs once after U3 | per unit, as the binding says | 메인이 정함 |
| F9 | T-168: pass the UI flag into `SpareState::on_destroyed` vs a separate pure decision function | flag into `on_destroyed` (its tests already exist) | 메인이 정함 |

## 9. Risks

- **T-124:** a redraw bug touches every save. Mitigated by base tests through the temp-name seam (planted file, planted link off Windows, draws exhausted) and the full regression.
- **T-33:** kept entries cannot be deleted from a build that does not know them (accepted). Id collisions are not handled (ids are UUIDs).
- **T-97:** a `force=false` stop during a stop now joins instead of being refused (ADR-0350 decision 4).
- **Token lanes:** they leave threads in the user's real `~/.codex` and session records in `~/.claude/projects/` (qa binding). F8 decides how many runs.

## Decisions

## Review record

- PRD+TRD review PASS · 2026-12-10 · full (lead Claude `worker-reviewer` + cross-family Codex, effort high) · five rounds · reviewed at `8a5006c6` + two wording fixes from the last round.
