# ADR-0478: What S52.5 U2b coding settled in the ACP link core

- Status: Accepted (2026-12-09, basis: S52.5 unit U2b code review — deep, Claude lead + Claude risk-axis (thread interleaving) + Codex, 5 fix rounds; Claude reviewers PASS, the transition-window and resource-policy classes held for the user (`docs/tracking.md` T-172 items 7–8); QA full regression, claude and codex lanes and a GUI live run PASS)
- Related: ADR-0475 (decisions 6, 7, 11–14) · ADR-0476 · ADR-0477 · ADR-0231 · ADR-0226 · ADR-0292

## Context
U2b built the ACP link (`acp/{link,session,turn,worker}.rs`) against the fake: spawn, handshake, reopen on a cold wake, the input queue, hand-over, halt, mail hold, first-turn evidence and the cancel hold. Review rounds forced rules the TRD did not state; U2c (permissions, restart, panics), U3 (sweep) and U4 (manager wiring) must keep them.

## Decision
1. **Hand-over is owned by a write phase.** The in-flight prompt moves Reserved → Writing → Written | Failed. The writer writes without the emit lane; the bubble, `HandedOver` and `Delivered` are emitted exactly once under lane → state, by the writer after a successful write or by the pump at the prompt's response (a response counts only while Writing or Written). Same-session updates that arrive while Writing are held raw (at most 64 updates and 1 MiB) and flushed after the hand-over, or unobserved if the write failed. Withdrawal succeeds while Reserved.
2. **Ready is delivered before the writer may send.** A ReadyPending phase sits between the handshake and Ready: the attach report and the 12 s deadline are re-checked under lane → state, the ready fold is done, Ready is delivered with no link lock held, and only then does the link switch to Ready and wake the writer. A startup failure recorded during ReadyPending tears down after Ready was delivered.
3. **A failed write ends the link only while it is live.** It tears down while the link is not closed, not retiring and the adapter has not exited; otherwise it only closes, so the pump keeps its own outcome (`Killed`, `Exited{code}`). `terminal_teardown` is a no-op once closed or retiring.
4. **A stop wins.** `retiring` is set and read under the state lock; after it, no prompt or mail is written, the hold neither folds nor closes, and input is refused ("acp: the agent is stopping").
5. **The adapter's exit is watched apart from stdout.** The hold thread polls the adapter on its existing waits and after its timeline until the pump ends; if the adapter exited and the pump has not reached EOF within `CHILD_REAP_GRACE`, the process group is terminated without a teardown reason (a descendant holding the inherited stdout would otherwise keep the agent alive forever on Windows).
6. **Updates nobody owns are unobserved.** An update with no written prompt in flight, during the handshake or during a hold goes through the batch door without turn observation, so idle output never parks mail.
7. **Bounds on peer input.** Queued control replies: 256 lines and 1 MiB of backlog (the permission reserve of U2c sits inside it); an agent request with a string id over 1 KiB ends the link ("the agent sent an unusable request id"); a stderr line over 4 KiB is dropped whole (a cut could keep part of a bearer); up to 8 running `mcp__engram__startup` calls are tracked (a ninth is an attach failure); up to 64 unknown update kinds are logged by name. The first answer to a request wins.
8. **Inputs before `start` are queued** and a user input is announced (`Queued`) at start; "started" and the announcement are one step under the lane.
9. **Lock order.** lane → state → core locks / child / group; nothing takes state while holding child or group; nothing waits on another thread while holding the lane. The turn door and the synthetic end emit under lane + state, so output subscribers and the doorbell stay non-blocking.
10. **Launch shape.** `AcpLaunch` wraps `ChatLaunch` with `resume`, `instructions_changed`, `input_tokens` and `first_turn_evidence`; `additional_dirs_meta` is deep-merged into `session_meta` (the directories side wins on a conflict); three run notice codes (`acp-no-system-prompt`, `acp-instructions-deferred`, `acp-resumed-without-history`) state facts only.
11. **Until U2c, permission requests are answered fail-closed** (`reject_once`, else `reject_always` recorded as refused, else `cancelled`; `cancelled` during a hold).
12. **`acp/worker.rs` holds the writer and the stdout pump** (the TRD reserved it for the guest-call worker, which U2c adds alongside).

## Rejected alternatives
- Emitting the hand-over before the write — a failed write left the input shown as delivered and the turn in progress (review). [review]
- Emitting the hand-over after the write while holding the lane — a peer blocked on a full stdout pipe would deadlock the pump against the writer (review). [review]
- Marking the prompt written before the pipe write — an unrelated update during a blocked write was attributed to the unsent prompt (review). [review]
- Delivering Ready after the writer was already eligible — a queued prompt could reach the adapter while the manager still saw startup pending (review). [review]
- Tearing down on every failed write — a user stop or an adapter exit ended as Failed and lost the exit code (review). [review]
- Truncating over-long stderr lines — exact redaction would miss a cut bearer. [code]

## Rationale
Each decision closed a review finding with a triggering interleaving or a measured fact (the Windows inherited-handle hold on stdout). QA: full regression (7755 workspace tests), both live lanes, mutations on the reply bound and the dropped-kind bound caught, and a GUI run where mail parked mid-turn was delivered after the turn ended.

## Consequences / invariants
- U2c builds permissions, restart and panic recovery on these phases and keeps them per generation; a restart must not look like "closed".
- U3 plugs the sweep into `turn::barrier_before_next_prompt` (`Barrier::NoSweep` today).
- U4 wires the manager to `acp::open` / `AgentTransport::start` and implements `McpAttachWatch`.
- The held classes are in `docs/tracking.md` T-172.
