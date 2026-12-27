# Performance and load audit

- **Status:** code reading done, nothing fixed, nothing decided · link = T-47
- **Date / base:** 2026-12-22 · HEAD `bb7ed0b3`
- **Method:** four read-only auditors by area, one clean-up auditor for five large files, then a cross-family review (codex, gpt-6.2-sol, high) of the 12 main claims: 10 confirmed, 2 partly, 0 refuted. Main spot-checked the leading claims in code. No build, test, benchmark or load was run, so **no duration below is measured** except the idle sample.
- **Details:** `performance-audit-2026-12-22/` — `perf-A-output-path.md` · `perf-B-daemon-shell.md` · `perf-C-frontend.md` · `perf-D-library-launch.md` · `cleanup-E-five-files.md` · `cross-review.md`

## Idle sample (measured)

Running app, tray only, no webview: after about 21 h of uptime the app had used 16.0 s of CPU and the daemon 17.6 s; both 0.00% of one core over a 20 s sample. An open window with working agents was not sampled.

## Findings, in main's order of value per effort

| # | Finding | Where | Fix | Kind |
|---|---|---|---|---|
| 1 | Each keystroke in the chat box and each committed stream render re-parses the markdown of the whole conversation and the tool results | `src/components/slot/RichSlot.tsx` · `StructuredTextView.tsx` · `chat/Markdown.tsx` | memo `Markdown` with hoisted plugins and a language subscription, isolate the input draft, parse tool results once; then publish once per animation frame | mechanical; the last step changes timing |
| 2 | JSON-mode chats in hidden tabs do the same work | `src/components/layout/WindowLayout.tsx:261` | defer the snapshot while hidden | behaviour |
| 3 | A click on the already focused slot republishes the layout and tabs to every window | `src-tauri/src/layout/manager.rs:1087` · `apply.rs:592` · `apply.rs:2234` | return "unchanged" after validation and skip the notifications in both entry points | small |
| 4 | Nagle is on at both ends of the shell-daemon socket; whether an echo really waits on Windows loopback is unverified | `crates/engram-dashboard-transport/src/ws.rs:174` · accept path | A/B key-to-echo with nodelay, then set it | mechanical after measuring |
| 5 | **Correctness:** an agent that exits by itself stays watched; if its pid is reused by another claude, the saved session id can be overwritten, and a resume would use it (not reproduced) | `agent/src/manager.rs:3045` · `reaper.rs:75` · `backend/claude/session_file.rs:192` · daemon `lib.rs:446` | retire the watch per incarnation on every exit | small to medium |
| 6 | Launching an existing agent rewrites `agents.json` even when nothing changed | `agent/src/profile.rs:789` · `manager.rs:1417` | save only on a difference (an unwritable store would then no longer refuse that launch) | small, behaviour |
| 7 | Each launch reads every markdown/YAML file in the skill folders it uses | `asset-library/src/launch.rs:1042` | read the marker file only; account for the catalog refresh the scan does today | small to medium |
| 8 | A kill holds the connection's ordered lane, so input to other agents waits for it | daemon `connection_core.rs:1411` | not a bare detach: same-agent and shutdown order must be kept | design |
| 9 | Output reaches the page one frame at a time, with no batching or backpressure | `src-tauri/src/output_channel.rs:30` | batch per window with limits, keep sequence and marker order | design |
| 10 | Each terminal agent polls its child every 50 ms | `agent/src/transport/pty.rs:263` | wait on the handle; touches the exit order (ADR-0001) | careful |
| 11 | A long partial claude line is rescanned from the start on each chunk | `agent/src/backend/claude/mod.rs:1010` | scan only the new bytes | mechanical |
| 12 | Replay clones the whole ring and encodes under the subscribers lock | `agent/src/output_core.rs:896` | shared events, selected range only, stop on a failed queue | mechanical |

Added by the cross review: session discovery scans the sessions folder under the shared watch lock · launch clean-up runs on the only reaper thread · a codex tool completion can scan the whole transcript.

## Corrections to older records

`socket-head-of-line-blocking-2026-09-17.md` describes activation blocking the connection. That is no longer so: activations run detached (`dispatch_order`, ADR-0206). Kill still blocks (#8).

## Re-check on 2026-12-27 (master `88faf74b`, after the plugin branch merged as `f581c66e`)

Read in code, still not measured. Line numbers in the table and the detail files are those of `bb7ed0b3`; find the place by name.

| # | State |
|---|---|
| 1 | Still there: no `memo` in `src/components/slot`, `Markdown` builds its plugins and components on every render, the draft text is state of `RichSlot`. The per-render tool-result map is gone from `StructuredTextView`; other JSON parsing per render remains. **Being fixed: S76** (`../process/S76-chat-rerender/README.md`) |
| 2 | Still there (`display: none` in `WindowLayout.tsx`, frames still drawn) |
| 3 | Still there (`set_focused_slot`, `focus_slot`, `focus_slot_at`) |
| 4 | Still there: no nodelay call anywhere |
| 5 | Still there: `tracker.unwatch` is called only by the kill path; the reader is now `PidJsonSource` in `agent/src/mechanisms.rs`, whose pid check compares the file with its own name |
| 6 | Still there: `merge_if_present` reports a change whenever the profile exists |
| 7 | Not re-checked (`read_overlay` was reworked) |
| 8 | Still there: `Kill` stands in the ordered lane; the bypass applies only when the lane is full |
| 9, 10, 12 | Still there |
| 11 | Gone: `backend/claude/mod.rs` no longer exists |

Large files: `dispatch` in `connection_core.rs` is 1,046 lines with comments (960 at the audit). The split plan in `cleanup-E-five-files.md` needs new line numbers; `agent_places` in `apply.rs` still has no caller.
