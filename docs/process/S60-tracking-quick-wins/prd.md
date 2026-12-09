# S60 — tracking quick wins · PRD

## 1. What · why

One batch of small fixes taken from `docs/tracking.md` (user 2026-12-09/10: "clear what can be done quickly, bundle it, implement it together"). Each item is a fix, a test or a doc line whose direction the item already states. They are bundled so one review, one QA pass per unit and one landing cover them.

Only two items change behaviour a user can notice:

- **T-113**: renaming an agent in the tree no longer remounts the row on every keystroke. The suspected symptoms (the caret jumps, Korean IME composition breaks) go away.
- **T-33**: a build with this fix keeps roster entries it cannot read instead of losing the whole roster. This happens when a newer build added a backend kind, or a later build removed one.

Everything else is internal: dead code, test gaps, log wording, doc drift, CI pins, and two durability/safety gaps in the atomic file write.

## 2. Scope / non-goals

**In scope (items and sub-items):** T-33 · T-30 · T-97 · T-158 · T-152 (manifest part) · T-124 · T-123 · T-55 · T-107 (1)(2)(4) · T-92 · T-93 (verify only) · T-117 (a)(b) · T-121 (`NotUnderRoot` text, two mounts tests, the drop guard for live scenes L4–L6) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (a)(b)(c) · T-54 (a) · T-168 (the spare unload log) · T-156 (`PtyEvent` · `InjectionRecord` shape pins) · T-98 (the doc gap) · T-113.

**Non-goals:**
- The open parents stay open: T-54 (the QA teardown and test `/T` callers), T-98 (the in-flight create window, i.e. the code fix), T-117, T-121, T-126, T-129, T-130, T-132, T-156, T-167, T-168 (their other lines).
- T-152's ADR-0175 factual-error part.
- T-101 (`!` missing from the cmd sets).
- T-167 (d), a shared slow-exit helper (see the TRD fork list).
- Switching asset-library `trash.rs` `replace_file` to base `write_atomic` once T-124 lands.
- Any compatibility for builds already released: v0.3.x/v0.4.0 read their own `agents.json`, and this build never touches that file (ADR-0314 decision 5).

## 3. Requirements

- **R1 (T-33)** The profile store (`agent-profiles.json`) reads its list entry by entry. An entry whose `command.kind` is a string this build does not know is skipped on load and kept as read. Every save writes the known entries followed by the kept ones, unchanged. Other unreadable entries keep today's rule (the whole file counts as damaged). A regression test covers an unknown kind.
- **R2 (T-30)** The messaging kernel's target-axis exclusion goes away: `in_flight_targets`, `deferred_by_target`, `FlightSettle.targets` and the waiter-id list of `deferred_flush`. Same-session exclusion stays with the queue axis, whose key has been the target id since ADR-0309. Delivery order, the cap accounting and the deferral echo do not change.
- **R3 (T-97)** One daemon has one `StopDaemon` latch, shared by every connection. A second `StopDaemon` on any connection only joins: it answers and closes, and starts no second `shutdown_all`. The tests drive two connection cores.
- **R4 (T-55)** An atomic write whose rename succeeded but whose folder sync failed is reported as its own outcome. The shell state recorder keeps the answered crash copy after such a write.
- **R5 (T-124)** Every base atomic writer opens its temp file create-new. A name already taken (a file or a planted link) draws another name. It is never opened, emptied or removed.
- **R6 (T-123)** `rewrite_in` compares the preset file's tag again right before its write, under the same hold. If the tag moved, it does not write and answers that item as changed.
- **R7 (T-92)** The codex real-terminal cwd guard takes its metachar set from `platform::shell`. A `>` row is added to its tests.
- **R8 (T-93)** The codex live L5 scene leaves no temp folder. This is confirmed by a codex-lane run; code changes only if a folder is still left behind.
- **R9 (T-152)** The daemon manifest no longer declares `tracing-subscriber`.
- **R10 (T-158)** Every pinned `actions/checkout` and `actions/setup-node` in `.github/workflows/` points at a release that runs on Node 24. The full-SHA pin and the version comment stay.
- **R11 (T-168)** When the UI is being unloaded, a vanished spare window does not log WARN "... rebuilding".
- **R12 (T-98 doc)** ADR-0352 and the daemon `lib.rs` guard comment say the single-instance guard lasts for `run()`'s life, and name the in-flight create window as a known gap.
- **R13 (T-113)** The tree row renderer has a stable component identity. Typing in the rename input does not replace that input element.
- **R14 (T-54 a)** The dead `platform::process::kill_tree` is removed, together with the doc lines that name it.
- **R15 (tests and text)** These sub-items land as the triage states them: T-107 (1)(2)(4) · T-117 (a)(b) · T-121 (text, mounts tests, L4–L6 drop guard) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (a)(b)(c) · T-156 shape pins.

## 4. Acceptance criteria

- **AC1** With an `agent-profiles.json` holding one known entry and one entry of kind `NoSuchBackend`, the daemon lists the known agent. After any profile change the file still holds the unknown entry byte-for-byte as JSON value, and no `.corrupt` copy is made. (Unit test, plus the bus command `agent.list` against a seeded data folder.)
- **AC2** `rg "in_flight_targets|deferred_by_target"` finds nothing in `crates/`. The messaging deferral and echo tests and the claude lane's `control_send` scenes pass.
- **AC3** A test sends `StopDaemon` on two connection cores built by one `AgentConnections` and observes exactly one `shutdown_all` and two Acks.
- **AC4** A base unit test with a failing `sync_dir` hook gets the unsynced outcome. A saver test with that outcome sees the answered crash copy still present.
- **AC5** A base unit test that plants a file, and on non-Windows a symlink, at the next temp name sees the write succeed, the planted entry untouched, and its link target not truncated.
- **AC6** An asset-library test that changes the preset file between `rewrite_in`'s read and its write gets the changed answer, and the outside edit survives on disk.
- **AC7** A codex-lane run of `codex_launch_live` leaves no `engram-live-l5-*` folder under the temp directory.
- **AC8** `cargo tree -p engram-dashboard-daemon -e normal --depth 1` shows no `tracing-subscriber`, and the full regression passes.
- **AC9** The CI run after push shows no Node 20 deprecation annotation on `checkout`/`setup-node`. The cross-platform probe passes.
- **AC10** A shell unit test of the spare destroy path in the `Unloading` UI phase logs no WARN and spawns no build.
- **AC11** A vitest test starts a tree rename, types several characters, and finds the same input DOM node after each keystroke. GUI: a rename typed in the real app keeps the caret. Korean IME composition goes to the user checklist.
- **AC12** `rg "fn kill_tree" crates/engram-dashboard-platform` finds nothing, and every crate builds.
- **AC13** Each test sub-item of R15 is a named test that fails when the behaviour it pins is broken. Mutation checks cover the ones the TRD names.

## 5. Open decisions

- None for the user on direction. T-33 was decided by the user on 2026-12-10, and the rest are main decisions.
- One item is raised for the user under the failure-reporting rule: T-55 reports an unsynced write by a log line only, not as a lasting signal (TRD fork F3).

## 6. Risks

- **T-30** removes a guard whose comment says "kept as harmless". If the queue key ever stops being the target id again, two batches could merge into one session. The amendment ADR and the `drain_queue` comment must state that premise.
- **T-33** keeps entries this build cannot show or delete. A user who downgrades and recreates an agent of the same kind ends up with two entries after upgrading. This is accepted; the ids differ.
- **T-124** changes the temp open for every data-file writer (shell, daemon, agent, asset-library). A bug in the redraw affects every save. It is covered by base unit tests and the full regression.
- **T-55** is reachable only off Windows (`sync_dir` is a no-op on Windows), so the full regression on this PC exercises only the fake hook. The cross-platform probe compiles and runs the Unix side.
- **T-113**'s IME symptom cannot be driven by CDP, so the user checks it by hand.
