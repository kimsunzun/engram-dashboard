# TRD — pause the terminal that outruns the app

Status: draft 1 · 2026-12-28 · canonical ADR: none yet (amends ADR-0177's close on a full queue, for terminal output) · no PRD: what to build is settled with the user (T-80, 2026-12-27/28).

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

1. **Backlog per subscription.** Each `FrameOutputSink` has a backlog: bytes and frames it has queued and that are not yet written. A queued output frame carries a permit; dropping the permit takes the frame off the backlog. Written, refused, link closed, queue thrown away: every way ends in that drop, so no count can stay behind. The transport crate is not touched.
2. **Two marks with a latch.** The sink is *behind* once its backlog passes the high mark, and stays so until it is at or under the low mark. Either measure can pass it:
   - bytes: high 500,000 — xterm.js flow control guide: "HIGH should not be greater than 500K" to keep keys responsive; Superset pauses at 1 MiB on the same hop, VS Code at 100,000 characters. Low 100,000 — unverified, measured in §7.
   - frames: high 1,024, low 256 — unverified. Needed because the queue counts frames: at a few bytes per read, 4,608 frames are only some kilobytes.
   - The comparison for release includes the mark itself (VS Code sticks when exactly the low mark remains, research, vscode#352720).
3. **The wait stands in the reader thread, before the next read, and nowhere else.** `OutputSink`'s contract stays: `send` never blocks. The core gets one question ("is any subscriber behind") and one wait on it; the PTY pump asks after each emit. `emit`, the replay and the ACP link never wait.
4. **One gate per incarnation** (agent crate, in or beside `OutputCore`): a mutex + condvar. It is rung when a sink stops being behind · a subscriber is removed (unsubscribe, a dead sink reaped, link gone) · the transport shuts down · `finish`. The wait re-reads the state under the gate's own mutex, so a ring between the check and the sleep is not lost. No other lock is held while waiting. The daemon reaches it through the sink contract the agent crate defines (core isolation); a sink that does not count is never behind (default).
5. **No subscriber = never behind.** An agent nobody shows runs at full speed into the ring, as today.
6. **Several subscribers:** the slowest one decides, as in Superset; today that is a second link only (a phone, S75). Its cut-off is the same as the app's (§5).
7. **Stop while paused.** `PtyTransport::shutdown` raises its flag and rings the gate before it does anything else. The pump then takes its existing path: keep reading and discard until the console has closed (T-79), so `ClosePseudoConsole` finds a reader. The same for a child that exits by itself while paused: the watcher's close waits for the pump, which goes on when the app catches up, is cut, or a stop comes.
8. **The replay counts too**, so the live output after it waits until the replay has gone out. The replay itself is still queued at once.

## 4. The queue's frame limit

A replay is up to 4,096 frames plus two control frames, against 4,608 slots. One agent fits; several agents re-subscribed at once after a reconnect may not, which would close the link again. Measure it in the test of §7 (three agents with full rings of small events). If it overflows: raise `CONN_TX_CAP` to hold the replays of the agents one window shows, with the byte ceiling stated, rather than sending replays in pieces (only two of the surveyed projects do that). The close on a full queue stays as the last resort for a flood of control messages.

## 5. A frozen app

Exists, nothing to build: a write that does not finish within about 20 s cuts the link (`write_deadline` = ping interval − 1 ms), silence for 50 s too. The cut removes the subscribers, which rings the gate (§3-4). Superset had to add such a limit later; its absence froze terminals once or twice a week. A test holds the chain.

## 6. What does not change

Wire format, protocol, shell, webview, the ring, seq numbers, chat agents, unix and Windows spawn code. What the webview has accepted and not yet drawn is not counted (§8).

## 7. Tests

- Unit, sink: permits for written, refused, dropped queue; both marks; the latch; release at exactly the low mark.
- Unit, gate: ring between check and wait; unsubscribe, dead sink, shutdown and finish each release; no subscriber never waits. No sleeps: hooks or a manual clock.
- PTY, real child: a program that writes without end with a subscriber that takes nothing → the reader stops, the child blocks (its own counter stands still); take → it goes on, no byte lost, order kept. Kill while paused returns within the bound of the existing kill tests and leaves no process.
- Daemon, real socket: a slow client and a spewing agent → the link stays, a second agent's output and a command's answer still arrive; a client that stops reading is cut by the write deadline and the agent runs on; §4's three-agent replay.
- Live (GUI): the T-80 scene, 60 s of endless output in a slot: 0 reconnects (6 and 24 in the S78 QA), another slot stays usable, stop works at once, webview memory before and after, time from Ctrl+C to a still screen.

## 8. Risks

- The backlog may move into the webview: the shell can accept faster than xterm draws. Measured in §7; if memory grows without bound or Ctrl+C lags by seconds, that is a finding for the user, not a silent addition.
- A program that writes asynchronously keeps its output in its own memory while paused (Node on a Windows terminal). Same as in VS Code.
- A paused agent's work waits too. Bounded by §5.
- S75 (phones) edits `link/` and `conn_port.rs` on another branch; keep the change there small.

## 9. Units

1. Agent crate: the sink's question, the gate, the pump's wait, shutdown and finish. 2. Daemon: the permit through `FrameSink` to `RawOut`, the counting sink, §4, real-socket tests. Sequential. ADR after the review: amends ADR-0177.

## 10. References to fix

`OutputSink` doc (types.rs) · `run_pump` and `shutdown` docs · `CONN_TX_CAP` and `ConnFrameSink` docs · `conn_port.rs` `FrameSink` · `docs/architecture.md` invariant index if the wait becomes an invariant.

## Review record

- none yet
