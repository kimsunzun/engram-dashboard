# S60 — tracking quick wins · PRD

## 1. What · why

One batch of small fixes taken from `docs/tracking.md` (user 2026-12-09/10: "clear what can be done quickly, bundle it, implement it together"). Each item is a fix, a test or a doc line whose direction the item already states. They are bundled so one review, one QA pass per unit and one landing cover them.

Changes a user or a caller can notice:

- **T-113**: renaming an agent in the tree no longer remounts the row on every keystroke. The suspected symptoms (the caret jumps, Korean IME composition breaks) go away.
- **T-33**: a build with this fix keeps roster entries it cannot read instead of losing the whole roster. This happens when a newer build added a backend kind, or a later build removed one.
- **T-123 (caller-visible)**: a preset file changed outside Engram between the read and the write of a reference rewrite is no longer overwritten. That item is answered `rev-mismatch` and skipped. The per-item answers of relink, mount rename and the 9b move/rename/delete-detach walks can now carry this skip where they used to report a write.

Everything else is internal: dead code, test gaps, log wording, doc drift, CI pins and a safety gap in the atomic file write's temp open.

## 2. Scope / non-goals

**In scope (items and sub-items):** T-33 · T-97 · T-158 · T-152 (manifest part) · T-124 · T-123 · T-107 (1)(2)(4) · T-92 · T-93 (verify only) · T-117 (a)(b) · T-121 (`NotUnderRoot` text, two mounts tests, the drop guard for live scenes L4–L6) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (a)(b)(c) · T-54 (a) · T-168 (the spare unload log) · T-156 (`PtyEvent` · `InjectionRecord` shape pins) · T-98 (the doc gap) · T-113.

**Dropped from S60 after review round 1:** T-30 (the target axis still guards the drain tail window) and T-55 (POSIX-only, and the design was incomplete). See TRD §1.

**Non-goals:**
- The open parents stay open: T-54 (the QA teardown and test `/T` callers), T-98 (the in-flight create window, i.e. the code fix), T-117, T-121, T-126, T-129, T-130, T-132, T-156, T-167, T-168 (their other lines).
- T-152's ADR-0175 factual-error part.
- T-101 (`!` missing from the cmd sets).
- T-167 (d), a shared slow-exit helper.
- Switching asset-library `trash.rs` `replace_file` to base `write_atomic` once T-124 lands.
- Compatibility for builds already released. v0.3.x/v0.4.0 read their own `agents.json`, and this build never touches that file (ADR-0314 decision 5).
- T-33 does not cover a new value in another enum inside a known kind (`output_format`, `restart_policy`); that still fails the whole load. Duplicate names can appear because an older build cannot see kept agents. Both are accepted.

## 3. Requirements

- **R1 (T-33)** The profile store (`agent-profiles.json`) reads its list entry by entry. An entry whose `command.kind` is a string this build does not know is skipped on load and kept as read. Every save writes the known entries followed by the kept ones, unchanged. Kept agents take part in every hierarchy rule with their own id and `parent_id` as read (ADR-0072 one level), but they are never changed. For known agents the existing normalization rules still win. So a known child's stored `parent_id` is preserved when it points at a kept agent and the link is valid under ADR-0072 (one level). A link that is already invalid is cleared as today: in a pre-existing chain A → H → C (H kept, C known), C's link is cleared. A visible root that has a kept child cannot be moved under another agent. The refusal says why on both refusal routes: the bus verb `agent.move` and the tree-drag `ReparentProfile` request. One projection presents a stored `parent_id` that points at a kept agent as root, and every outbound route (the wire profile, the roster behind `agent.list`) uses it. Other unreadable entries keep today's rule (the whole file counts as damaged). Regression tests cover an unknown kind, a known child of a kept parent, the pre-existing A → H → C chain, and the refused move with its wording.
- **R2 (T-97)** One daemon has one `StopDaemon` latch, shared by every connection, and it is checked before the force/running-agent check. While a stop is in progress, any `StopDaemon` on any connection only joins: it answers and closes, and starts no second `shutdown_all`. The tests drive two connection cores built by the production `AgentConnections` factory.
- **R3 (T-124)** Every base atomic writer opens its temp file create-new. A name already taken (a file or a planted link) draws another name; it is never opened, emptied or removed. Running out of draws fails with an error kind distinct from `AlreadyExists`.
- **R4 (T-123)** `rewrite_in` compares the preset file's tag again right before its write, under the same hold. If the tag moved and the file's bytes now differ from the bytes the edit read (or can no longer be read or admitted), it does not write and answers that item `rev-mismatch`; a moved tag over the same bytes still writes (code review 2026-12-10).
- **R5 (T-92)** The codex real-terminal cwd guard takes its metachar set from `platform::shell`. A `>` row is added to its tests.
- **R6 (T-93)** The codex live L5 scene leaves no temp folder. A codex-lane run confirms this; code changes only if a folder is still left behind.
- **R7 (T-152)** The daemon manifest no longer declares `tracing-subscriber`.
- **R8 (T-158)** Every pinned `actions/checkout` and `actions/setup-node` in `.github/workflows/` points at a release that runs on Node 24. The full-SHA pin and the version comment stay. The `upload-artifact`/`download-artifact` pins in `ci.yml` were checked and are out of scope.
- **R9 (T-168)** When the UI is not present (e.g. being unloaded), a vanished spare window does not log WARN "... rebuilding" and starts no build. The decision takes the UI-present flag as input, so it is unit-testable.
- **R10 (T-98 doc)** An amendment ADR to ADR-0352 and the daemon `lib.rs` guard comment say the single-instance guard lasts for `run()`'s life, and name the in-flight create window as a known gap.
- **R11 (T-113)** The tree row renderer has a stable component identity. Typing in the rename input does not replace that input element.
- **R12 (T-54 a)** The dead `platform::process::kill_tree` is removed, together with the doc lines that name it.
- **R13 (tests and text)** These sub-items land as the triage states them: T-107 (1)(2)(4) · T-117 (a)(b) · T-121 (text, mounts tests, L4–L6 drop guard) · T-132 (2)(5)(6)(7) · T-126 (1) · T-129 (11) · T-130 (11) · T-167 (a)(b)(c) · T-156 shape pins.

## 4. Acceptance criteria

- **AC1** With an `agent-profiles.json` holding one known entry and one entry of kind `NoSuchBackend`, the daemon lists the known agent. After any profile change the file still holds the unknown entry, equal as a JSON value, and no `.corrupt` copy is made. (Unit test, plus the bus command `agent.list` against a seeded data folder.)
- **AC2** (unit tests)
  - A known agent whose `parent_id` names a kept root agent keeps that `parent_id` in the file across saves.
  - It shows at the root in each outbound response: the wire profile the daemon sends has `parent_id: null`, and its row in an actual `agent.list` reply has `parent` as the `AgentRow` shape emits `None` (`Option<String>`; the test pins the exact emitted JSON).
  - In a file holding A → H → C (H kept, C known), C's `parent_id` is cleared on save and H's link is unchanged.
  - Moving a visible root A whose only children are kept agents under another agent B is refused, so no B → A → H chain forms. On both routes the error text contains "This agent has child agents with backend kinds this version cannot show.": the `agent.move` bus reply (`CONFLICT`) and the WebSocket `ReparentProfile` error reply that tree drag uses.
- **AC3** A test builds two connection cores through the production `AgentConnections` factory and sends `StopDaemon` on both. It observes exactly one `shutdown_all` and two Acks. A second `StopDaemon` with `force=false` while agents run and a stop is in progress also joins instead of being refused. The test fails if the factory goes back to one latch per core.
- **AC4** A base unit test plants a file at the next temp name, and off Windows a symlink. The write succeeds, the planted entry is untouched and its link target is not truncated. A second test with every draw taken gets the distinct "draws exhausted" error kind, not `AlreadyExists`. Neither test relies on the process-wide temp counter.
- **AC5** An asset-library test changes the preset file between `rewrite_in`'s read and its write. It gets `rev-mismatch`, and the outside edit survives on disk.
- **AC6** A codex-lane run of `codex_launch_live` leaves no `engram-live-l5-*` folder under the temp directory.
- **AC7** `cargo tree -p engram-dashboard-daemon -e normal --depth 1` shows no `tracing-subscriber`, and the full regression passes.
- **AC8** The CI run after push shows no Node 20 deprecation annotation on `checkout`/`setup-node`. The cross-platform probe passes.
- **AC9** A shell unit test calls the spare destroy decision with "no UI". It gets "removed, no rebuild" with no WARN; with "UI present" it gets a rebuild.
- **AC10** A vitest test starts a tree rename, types several characters, and finds the same input DOM node after each keystroke. GUI: a rename typed in the real app keeps the caret. Korean IME composition goes to the user checklist.
- **AC11** `rg "fn kill_tree" crates/engram-dashboard-platform` finds nothing, and every crate builds.
- **AC12** Each test sub-item of R13 is a named test that fails when the behaviour it pins is broken. Mutation checks cover the ones the TRD names.

## 5. Open decisions

- None for the user on direction. T-33 was decided by the user on 2026-12-10, and the rest are main decisions.
- Raised for the user under the failure-reporting rule (rule c): T-33's skipped entries are reported by one WARN at load only, with no lasting signal (TRD fork F2).

## 6. Risks

- **T-33:** kept entries cannot be shown or deleted by a build that does not know them. A user who downgrades and recreates an agent of the same kind ends up with two entries after upgrading. Accepted; the ids differ.
- **T-124** changes the temp open for every data-file writer (shell, daemon, agent, asset-library). A bug in the redraw affects every save. Base unit tests and the full regression cover it.
- **T-97:** moving the latch ahead of the force check changes the answer to a `force=false` stop during a stop, from "active agents present" to a join. That matches ADR-0350 decision 4 ("a second StopDaemon only joins").
- **T-113**'s IME symptom cannot be driven by CDP, so the user checks it by hand.
