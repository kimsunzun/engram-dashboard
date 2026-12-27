# perf-A: output and input path (read-only audit, 2026-12-22)

Static reading only. Nothing was built, run or measured; no time or speed-up is claimed. Arithmetic marked "(calc)" is computed from constants in the code.
Paths are relative to I:/Engram/apps/engram-dashboard. AG = crates/engram-dashboard-agent/src, DD = crates/engram-dashboard-daemon/src, TR = crates/engram-dashboard-transport/src, SH = src-tauri/src. Third-party paths are in the cargo registry.

## Ranked findings

### F1. One read = one event = one WS frame = one script evaluation on the app's main thread. No batching anywhere.
- Where: AG/transport/pty.rs:181-193,317 (4096-byte buffer, one emit per read) and AG/transport/stdio.rs:225-246; AG/output_core.rs:391-456 (one frame per event per sink); TR/ws.rs:741 (`sink.send` = write + flush per frame); SH/daemon_client/connection.rs:1693-1749 -> SH/output_channel.rs:30-55 (one Channel send per frame per window).
- Last hop, tauri 2.11.3 `src/ipc/channel.rs` (`JavaScriptChannelId::channel_on`): raw body < 1024 bytes = bytes rendered as a decimal JSON array inside a script, then `webview.eval`. Raw body >= 1024 = stored in a map, `webview.eval` of an `invoke(fetch)`, then a full IPC round trip back. `eval` from another thread posts an event to the main event loop (tauri-runtime-wry 2.11.3 `send_user_message`), which is shared by all windows, tray and layout commands.
- Trigger: every output chunk of every agent placed in any tab of any window. In JSON mode every text delta: the claude decoder merges deltas only within one read (AG/backend/claude/mod.rs:1364-1383); the codex decoder does not merge.
- Cost: O(chunks x windows) main-thread events; chunks >= 1024 bytes cost two IPC crossings. The 29-byte header and, in JSON mode, the JSON wrapper are repeated per delta.
- User effect: possible input and window lag while several agents stream.
- Disproof tried: searched pump, core, connection sink, transport, shell pump, actor, router and channel for a merge step: none. Hidden tabs are not filtered (deliberate, ADR-0056; re-confirmed by the user 2026-09-25), so they multiply this cost.
- Evidence: fan-out shape proven by code; its weight needs measurement. The project's own Channel research (docs/research/tauri-channel-multiwindow-carrier-research-2026-06-28.md:108) lists this throughput check as never done.
- Measurement: count Channel sends per second and bytes per send in `send_to_windows` during normal use, and record a WebView2 performance trace of the same minute.
- Fix: in the shell actor, after taking one output item, drain what is already queued and send one Channel message per window containing length-prefixed frames. seq values stay untouched, so ADR-0231 continuity holds. It adds no wait when idle.
- Kind: needs a small design decision (Channel-internal format; shell and src/api/tauriTransport.ts change together). Daemon wire unchanged. Size: medium, about 3 files plus tests.

### F2. Nagle's algorithm is on at both ends of the shell-daemon socket
- Where: TR/ws.rs:174-178 (third argument `false` = `disable_nagle`, tokio-tungstenite 0.26.2 connect.rs); accept path TR/ws.rs:450-468 never sets nodelay; `nodelay` has zero matches in crates/ and src-tauri/src.
- What: for one keystroke the daemon writes the `Ack` (DD/connection_core.rs:1436-1449), then shortly after the echo as a second small frame. With Nagle, a second small write waits until the first is acknowledged; the shell has nothing to send back, so that can wait for its delayed-ACK timer. Streams of small frames have the same shape.
- Trigger: per keystroke in a terminal slot; per small output frame while an earlier one is unacknowledged.
- User effect: possible typing-echo delay and uneven streaming.
- Evidence: socket option proven by code; the stall needs measurement (Windows loopback may acknowledge at once).
- Measurement: log the time from `agent_write_stdin` to the next output frame of that agent over about 50 hand-typed keys, with nodelay off and on.
- Fix: pass `true` at the dial; call `set_nodelay(true)` on the accepted stream.
- Kind: mechanical. Size: about 2 lines plus a test.

### F3. No backpressure between the shell and the webview: unbounded queue
- Where: SH/output_channel.rs:38-46 (`send` returns as soon as the event is posted). The transport's 16 MiB ledger (TR/peer.rs:109, TR/budget.rs) stops counting a frame once the inbox item is consumed.
- What: if the webview is slower than the agent, frames pile up in the main event loop and in tauri's `ChannelDataIpcQueue` (a plain HashMap, no cap; an entry is removed only when the page fetches it). An entry whose page dies before fetching stays.
- Trigger: sustained output faster than the page consumes, or a busy or suspended page.
- User effect: memory growth in the app process; output arriving late after the agent stopped.
- Disproof tried: the daemon queue is capped (4608) and closes on overflow, but the shell drains it at full speed, so that cap does not react to a slow page.
- Evidence: absence of a bound proven by code; whether it grows in practice needs measurement.
- Measurement: count bytes sent minus bytes received by `channel.onmessage` (page reports a running total once a second) during ordinary heavy use.
- Fix: page acknowledges consumed bytes; the shell pauses or drops to replay above a limit.
- Kind: design decision; it interacts with known item (b) because pausing the shell fills the daemon queue. Size: medium to large. F1 reduces the pressure first.

### F4. Small events use up the replay ring by count, not bytes
- Where: AG/output_core.rs:1308 (`REPLAY_MAX_EVENTS` 4096) and `Ring::push` (~1325-1345).
- What: every text delta or tiny PTY read takes one of 4096 places, so a streaming chat can evict its history long before the 2 MiB byte cap. The same count makes a full replay 4096 frames against a 4608-place connection queue (DD/link/server.rs:43), which leaves 512 places for everything else: this is the arithmetic behind known item (b).
- Trigger: any agent past 4096 events; seen when a view mounts, reloads or reconnects.
- User effect: older chat content missing after a remount (marked truncated); 4096 passes through F1 per replay.
- Evidence: eviction rule proven by code; how soon it happens needs measurement.
- Measurement: log ring event count and byte total at each `subscribe_from`.
- Fix: merge adjacent deltas of the same message before seq is assigned (short time or size window in the pump), or store merged runs in the ring.
- Kind: design decision (added latency, seq meaning, the frontend caps tied to these constants). Size: medium.

### F5. The claude line splitter rescans the whole partial line on every read
- Where: AG/backend/claude/mod.rs:1010-1016.
- What: each 4 KiB read is appended to `buffer`, then the newline search starts again at byte 0. Cost is O(L^2 / 4096) for a line of L bytes, one byte at a time, on that agent's pump thread. A 1 MiB line examines about 128 MiB; a line at the 4 MiB cap (:796) about 2 GiB (calc).
- Trigger: long NDJSON lines, such as large tool results or images echoed in user messages. Short lines are unaffected.
- User effect: one CPU core busy and that agent's output late.
- Evidence: proven by code; the frequency of long lines needs measurement (log line length above 256 KiB).
- Fix: search only the new chunk, as codex already does (AG/backend/codex/decoder.rs:1099-1135).
- Kind: mechanical. Size: about 10 lines.

### F6. A replay clones the whole ring and encodes it while holding the subscribers lock
- Where: AG/output_core.rs:896-965 (`subscribe_from`), :1369 (`snapshot`), called synchronously from the connection's dispatch task (DD/connection_core.rs:2308).
- What: up to 4096 events / about 2 MiB deep-cloned under the replay lock, then each encoded (JSON for structured) and queued under the subscribers lock. The agent's pump blocks at its next emit, and one tokio worker is busy. Send errors are ignored (:963), so after the queue fills the rest is still encoded for a closing connection.
- Trigger: every view mount, page reload and reconnect, per shown agent. The shell always asks from the start (SH/daemon_client/connection.rs:1274-1278): deliberate, ADR-0046. A replay also goes to every window showing that agent and is de-duplicated in the page.
- Evidence: proven by code; duration needs measurement (time the span between the lock and its drop, log above a threshold).
- Fix: hold events as `Arc` so the snapshot is pointer copies; stop at the first send error.
- Kind: mechanical. Keep the lock: it carries invariant I5. Size: small to medium.

### F7. Codex lines are parsed twice
- Where: AG/backend/codex/transport.rs:3532 (`classify`), then :3548-3549 (`dec.decode(line)` plus `decode(b"\n")`) parses the same text again; plus `line.to_vec()` at :3646 and a copy into the decoder buffer.
- Trigger: every codex notification, including each delta and the many that are dropped as untranslated.
- Cost: 2 JSON trees and 2 extra copies per line, on that agent's reader thread only.
- Evidence: proven by code; likely small next to F1.
- Fix: give the decoder an entry that takes the already parsed method and params.
- Kind: mechanical, inside the codex backend. Size: small.

### F8. Avoidable copies per chunk
- Where: ring clone (AG/output_core.rs:415), `output_event_to_wire` clones each string (DD/connection_core.rs:746-808), `DaemonWire::encode` clones the finished frame because `encode` takes a reference (DD/link/wire.rs:61-66), `bytes.to_vec()` on receive (TR/ws.rs:815), `to_vec()` per window (SH/output_channel.rs:41).
- Cost: O(bytes) each; normally at most 4 KiB per chunk. Matters only for large structured events.
- Fix: let `Wire::encode` take the value by ownership; use `Bytes` in the frame type. Mechanical but touches the transport trait and the iroh consumer. Low priority.

### F9. Each terminal agent polls its child every 50 ms, also when idle
- Where: AG/transport/pty.rs:263-285.
- Cost: 20 wake-ups per second per terminal agent, each a lock and a process query. The poll exists because ConPTY gives no EOF on a natural exit (comment at :246-258).
- Evidence: proven by code; relevance needs measurement (daemon context switches per second with idle terminal agents).
- Fix: wait on the process handle in the platform crate. Behaviour-preserving, but on the kill/exit path (ADR-0001), so review carefully. Size: small to medium. Low priority.

## Checked and fine
- Unsubscribed agents: with no sink, no frame is encoded or sent; only the ring write remains.
- Locks during fan-out: live emit takes replay and subscribers one after the other and sends with neither held (AG/output_core.rs:409-448).
- Output encoding: binary frames with a fixed header end to end; no base64. The daemon does not mask, and only the client-to-server direction needs WS masking.
- `mask_reason` (TR/mask.rs) handles error text only, never output.
- Routing: `OutputRouter::targets` is a lock-free load and an Arc clone; no allocation per frame (SH/output_router.rs:69-75).
- Channel registry lock: held across `send`, but without tauri's `tracing` feature `eval` only posts an event. The resolved feature list does not contain `tracing`; turning it on would make every send wait for the main thread.
- Input queue: capped at 2 MiB, no lock held during the blocking write (AG/transport/input_queue.rs).
- Keystroke command: `data` is a JSON number array on both hops; trivial per key, only larger for big pastes, which the 2 MiB cap refuses anyway.
- Bounds: replay ring, diagnostic buffer (8 KiB), unknown-tag log (4096), daemon send queue (4608 frames, count only), receive lane (64 / 16 MiB), codex line and key maps are all capped.
- Turn observation: one short shared mutex per classified event, no work inside.
- Threads: three per agent for terminal, stdio and codex. Linear and expected. Idle writer wake-ups are 500 ms.
- `GetSnapshot` (number-array JSON of the ring): no production caller found in src/ or src-tauri/src.

## Known items
(b) still matches the code. (a) no longer matches as worded: launches and the usage refresh now leave the arrival queue (`dispatch_order`, DD/connection_core.rs:246-256), so the activation wait no longer blocks the lane (ADR-0206); bus `Command` frames are spawned too (:2100-2130). Frames are read by a separate task; the remaining in-order commands still run one at a time. The refactoring note and any plan based on (a) should be updated.

## Not covered
- iroh peer link (TR/iroh.rs) and cross-PC traffic; SH/daemon_client/link/route.rs was not read line by line.
- What the page does after `channel.onmessage` (other auditor's area).
- codex steer/turn bookkeeping beyond its per-line cost; `mask_secrets` cost per stderr line.
- AG/transport/api.rs is an unwired stub.
