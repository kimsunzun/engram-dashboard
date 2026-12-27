# TRD — pause the terminal that outruns the app

Status: reviewed · 2026-12-28 · canonical ADR: ADR-NNNN (amends ADR-0177 and ADR-0310 decision 22) · no PRD: what to build is settled with the user (T-80, 2026-12-27/28).

## 1. What the user decided

- The daemon pauses reading the agent that spews; it no longer closes the link for it. 「그 방식으로 하고」
- Only that agent waits; other agents and the link go on.
- Three things are built: pause and resume · release at once when nobody receives · stop works while paused. A frozen app is cut by what exists (§5). 「문제없으면 진행해」
- Not built: acknowledgements from the screen (Superset built them and took them out: terminals stayed paused for good, research §Paradev) · chat agents.

## 2. Today

- One reader thread per terminal agent (`run_pump`, agent `transport/pty.rs`) reads up to 4,096 bytes and calls `OutputCore::emit`, which keeps the event in the replay ring (2 MiB / 4,096 events) and hands it to every subscriber.
- The daemon's subscriber (`FrameOutputSink`, `agent_conn.rs`) puts one frame on the link's queue without waiting. The queue holds 4,608 frames of any size (`CONN_TX_CAP`, `link/server.rs`) and is shared by all agents and all control messages of that link. Full = the link closes.
- A frame's queue item (`RawOut`, `link/wire.rs`) lives until its write has finished: the transport drops it after `write_or_count(..).await` (`peer.rs` `on_cmd`), and drops the whole queue when the link ends.

## 3. Design

1. **Backlog per subscription.** Each `FrameOutputSink` has a backlog: payload bytes and frames queued and not yet written. The permit is counted **before** the frame is offered to the queue and travels in the queue item; its drop takes the frame off again. Written, refused inline, rejected at teardown, queue thrown away: every way ends in that drop. The transport crate is not touched.
   - Bytes, frames and the latch stand under **one leaf mutex** of the backlog, never as separate atomics: else the writer drains to zero just before the pump sets the latch and nothing clears it.
   - The permit holds the backlog only — never the sink, the `Peer` or `OutputCore` (that would be a cycle through the queue). Its `Drop` takes a poisoned lock as it is and never panics.
2. **Two marks with a latch.** The sink is *behind* once either measure passes its high mark, and stays so until **both** are at or under their low marks (the mark itself included: VS Code sticks when exactly the low mark remains, research, vscode#352720).
   - Payload bytes: high 500,000, low 100,000. Frames: high 1,024, low 256 (at a few bytes per read, thousands of frames are only some kilobytes).
   - These are **trial values**. Nearest references: Superset pauses at 1 MiB unsent on the same hop; VS Code at 100,000 characters and xterm.js at most 500K, both counted until the screen has parsed them. §7 names the measurement that settles them.
3. **The wait stands in the reader thread, before the next read, and nowhere else.** `OutputSink::send` keeps its contract (never blocks). `emit`, the replay and the ACP link never wait.
4. **One gate per incarnation** (agent crate), a **leaf lock**: nothing else is locked while it is held. It holds a map of registered subscriptions → (last step, behind), a *stop* and an *open for good* flag — the whole predicate, so the wait never looks at the subscribers list (the replay is sent under that list's lock, and a refused frame drops its permit there: looking from the gate would invert the order and can hang the pump and the kill with it).
   - Waiter: lock the gate; while any entry is behind and neither flag is up, wait on the condvar.
   - Ringer: after its own state changed and its own lock is released, lock the gate, change the entry or a flag, notify. Backlog lock and gate lock are never held together; a transition carries the backlog's step number, and an entry keeps the last step it saw, free or behind, so an older one that arrives late is ignored. (A set of only the behind ones cannot do this: "free" would leave no trace and the late "behind" would stick.)
   - Who rings: a backlog that turns behind or free · a subscription removed (unsubscribe, a dead sink reaped, link gone) — its entry is deleted, and a report for an unknown entry is ignored · `shutdown` (stop) · natural exit (§3-7).
   - `finish` does not ring: for a PTY the pump itself calls it.
   - The core registers a sink and hands it the gate when it is subscribed, before the first replay frame; nothing may be sent to a sink before that, through the sink contract (default: a sink that does not count is never behind). The transport stores its handle in `start`, before the pump thread exists; a stop that lands earlier needs no ring, because the pump sees the stop flag before its first wait.
   - The permit reaches the queue item through the daemon's own port (`conn_port`), as an opaque value beside the frame; that file is shared with S75, so the change stays one additive method or field.
5. **No subscription registered = no wait.** An agent nobody shows runs at full speed into the ring, as today.
6. **Several subscribers:** any one that is behind holds the terminal, as in Superset. Today that is a second link only (a phone, S75).
7. **Ends while paused.**
   - Stop: `PtyTransport::shutdown` raises its flag and rings the gate first; the pump then takes its existing path, reading and discarding until the console has closed (T-79).
   - The child exits by itself: where the close needs a reader (`CLOSE_NEEDS_DRAIN`, Windows), the watcher opens the gate **for good before it takes the master lock**; elsewhere the marks stay, because the close does not wait and a descendant outside the group may go on writing. On Windows what is left is what the console and the pipe hold plus what an attached descendant writes until the close ends it, so the pump reads it out past the marks, the close returns as it does today, and the last output and `Exited{code}` are kept. Without this the watcher would hold the master lock for the length of the pause, and `resize` — called in the command lane and at a disconnect — would wait behind it.
8. **The replay counts too**, so the live output after it waits until it has gone out. The replay itself is still queued at once, under the subscribers lock.

## 4. The queue's frame limit

4,608 slots are one replay (4,096 events + 2 control frames) plus 512. That can overflow in ordinary use: a view mounted again while its agent spews (1,025 + 4,098) · another full agent opened beside it · two full agents after a reconnect (8,196) · five agents spewing small frames.

- `CONN_TX_CAP` becomes 16 × (4,098 + 1,025) + 512 = **82,480** frames, written as that sum. The link carries every window of the app, so the count is agents shown in all windows; 16 is unverified (the largest scene of a QA so far had 15 agents running, T-330).
- Memory: about 40 MiB is the expected most for 16 terminal agents (16 × (2 MiB + 500,000)). It is not a ceiling: slots take frames of any size, and chat and broadcast frames are not paused; every slot with a full 4 KiB read would be about 340 MB. Slots are allocated as they fill. An app that does not read is cut (§5).
- The transport writes the whole backlog in one turn once the queue is half full (`next_turn`, `peer.rs`), now at 41,240 frames instead of 2,304. During that turn it reads nothing, so a stop waits, and a turn over 50 s would count as silence. Below that, reads and writes alternate, better than today. §7 measures a command's delay above half; if it matters, bound the turn in the transport.
- Past it the link still closes, as today: the last resort for a flood of control messages or more agents than that.
- Sending a replay in pieces is not built (two of the surveyed projects do it).

## 5. An app that does not read

Exists, nothing to build. One write that does not finish within 19.999 s cuts the link (`write_deadline` = ping interval − 1 ms); silence for 50 s does too, except while the transport itself holds back receiving. The queue is then thrown away, which drops every permit and frees the agent at once; removing the subscribers follows.

**Not covered:** a viewer that is slow but finishes each write in time is not cut by the write deadline and holds the agent at its speed. For the app on the same PC that is the wanted behaviour. For a phone it may not be: decision pending (user), default = no total limit (Superset cuts after 30 s, tmux control mode after 5 min).

## 6. What does not change

Wire format, protocol, shell, webview, the ring, seq numbers, chat agents, unix and Windows spawn code. What the webview has accepted and not yet drawn is not counted (§8).

## 7. Tests

No sleeps: hooks or a manual clock.

- Backlog: permits for written, refused inline, dropped queue, teardown; count before publish; the two marks, release needing both, release at exactly the low marks; a drain to zero racing the latch; a poisoned lock.
- Gate: a ring between check and sleep; crossing transitions; a refused replay frame while the pump is about to wait; the last subscription removed while its permits are still queued; subscribe again while paused; stop; open for good; no subscription never waits.
- PTY, real child: a program that writes without end, a subscriber that takes nothing → the reader stops and the child stands still; take → it goes on, no byte lost, order kept. Kill while paused: within the bound of the existing kill tests, no process left. Natural exit while paused, also with a descendant that keeps writing (`grandchild_spew`): last output and exit code kept, `resize` meanwhile returns, a kill overlapping the watcher's close returns. `shutdown_all` with several paused agents.
- Daemon, real socket, a client that does not read: each of §4's four cases keeps the link · a client that then stops for good is cut by the write deadline and the agent runs on · a client that drains slowly gets a second agent's output and a command's answer in between (once a write stalls, nothing passes: one writer) · two links on one agent · over 41,240 frames queued: how long a command takes.
- `ws_e2e` case09 expects the close this design removes: rewritten to the new promise (a slow viewer is not closed; one that never reads is cut and the other goes on), with T-83 and the known-failure entry updated.
- Values: throughput and pauses per second of an endless writer against a client at full speed, for the trial marks and for half and double. Keep the smallest marks that lose no more than a few percent.
- Live (GUI): the T-80 scene, 60 s of endless output in a slot: 0 reconnects (6 and 24 in the S78 QA), another slot stays usable, stop works at once, webview memory before and after, time from Ctrl+C to a still screen.

## 8. Risks

- The backlog may move into the webview: the shell can accept faster than xterm draws. Measured in §7; if memory grows without bound or Ctrl+C lags by seconds, that is a finding for the user, not a silent addition.
- A program that writes asynchronously keeps its output in its own memory while paused (Node on a Windows terminal). Same as in VS Code.
- A paused agent's work waits too: bounded by §5 for an app that does not read, not bounded for one that reads slowly.
- A very deep queue delays commands (§4) and makes the last answer before a close likelier to be lost (2 s flush).
- S75 (phones) edits `link/` and `conn_port.rs` on another branch; keep the change there small.

## 9. Units

1. Agent crate: the gate and its handover to a sink, the pump's wait, stop and natural exit. 2. Daemon: the permit through `FrameSink` to `RawOut`, the counting sink, §4, real-socket tests. Sequential. ADR after the review: amends ADR-0177 and ADR-0310 decision 22 (the queue of 4,608).

## 10. References to fix

`OutputSink` doc (types.rs) · pty.rs: `run_pump`, `shutdown`, the pump closure's capture list · session.rs `AgentSession::kill` · output_core.rs ring limits' doc (why 4,096) · agent_conn.rs head, `FrameOutputSink`, the leftover-sink note · server.rs `CONN_TX_CAP`, `accepted_policy`, `ConnFrameSink` · `conn_port.rs` · lanes.rs · the 4,608 literals in connection_core/tests.rs · the lock-order comment (ADR-0006, I3): the gate and the backlog are leaves · `docs/architecture.md` index.

## Review record

- PRD+TRD review passed 2026-12-28 · full, Claude lead + GPT cross-family, re-review by the lead · PASS · reviewed at f935837d3, its four recommended findings are worked in.
