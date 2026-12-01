# Protocol — shell ↔ daemon wire contract

**What it is.** `crates/engram-dashboard-protocol` holds the types and byte layouts that the shell (`src-tauri`) and the daemon exchange over their single 127.0.0.1 WS connection, plus the `daemon.json` record that leads the shell to that connection. It owns shapes only — no domain logic, no Tauri, no workspace dependency (gate = `ci.yml` step `protocol gate 1`). Both ends encode and decode with this crate; the frontend reads the same shapes through generated ts-rs bindings and a few hand-written TS mirrors. The crate boundary, the `AgentCommand` name collision, the seq TS mapping and the `PROTOCOL_VERSION` bump criterion with its changelog are canonical in the header of `src/lib.rs` — read it first. Whole map = `../architecture.md`.

Sibling topics: the link layer that carries these frames = `transport.md`; who produces and consumes output frames (ring, seq, replay, relay, view) = `output-plane.md`; how `daemon.json` is written, read and judged = `daemon-lifecycle.md`.

## Files

- `src/lib.rs` — re-exports, `PROTOCOL_VERSION` and its bump log.
- `src/messages.rs` — control plane: client→daemon `AgentCommand`, daemon→client `AgentEvent` (both externally tagged JSON), the tag1 payload type `StructuredEvent` (internally tagged, `"type"`), and their small companions.
- `src/domain.rs` — wire mirrors of agent-crate values (status, capabilities, profile, spawn kind, restore report, snapshot chunk) and the usage-limit answer shapes (`Usage*`, not mirrors).
- `src/codec.rs` — output hot path: the fixed-header binary frame, tag0 = terminal bytes, tag1 = one serialized `StructuredEvent`.
- `src/placeholder.rs` — the tag1 placeholder frame that fills the seq of an output event that could not be carried.
- `src/handshake.rs` — `AuthFrame`, the first frame of every connection; deliberately not an `AgentCommand` variant.
- `src/discovery.rs` — `DaemonInfo`, the contents of `daemon.json` (serde only, no TS export).
- `src/ids.rs` — `AgentId` / `ProfileId` (uuid aliases), `RequestId`, `OwnerToken`.
- `src/secret.rs` — `Secret`, a string that serializes bare and never prints.
- `bindings/` — generated TS (`tests/ts_export.rs`); committed and compared by the `ci.yml` gate "ts-rs bindings are in sync with the wire contract".
- `tests/codec_golden.rs` — byte-exact goldens of the frame layout.

## Wiring

| Piece | Built by | Read by |
|---|---|---|
| `DaemonInfo` | daemon `portfile::write_in_place` | shell `discovery` (`check_acceptable`), `daemon_client/link/dialer.rs`, `scripts/engram.mjs`, frontend `wsTransport.ts` (dev/test only, via shell commands, token dropped) |
| `AuthFrame` | shell `daemon_client/link/handshake.rs` (`ShellHandshake`) and `link/stop.rs`; hand-assembled JS in `src/api/wsTransport.ts` (dev/test only — ADR-0029, ADR-0310) and `scripts/engram.mjs` | daemon `link/auth.rs` (`AuthCheck`) under `link/handshake.rs` |
| `AgentCommand` (text frame) | shell `daemon_client/connection.rs` (mostly forwarded from the webview via `forward_daemon_command`) | daemon `agent_conn.rs` → `connection_core.rs` dispatch |
| `AgentEvent` (text frame) | daemon `connection_core.rs` / `agent_conn.rs` (`event_json`) | shell `daemon_client` (`protocol_state`, `connection.rs`) → webview `ProtocolClient` |
| tag0 / tag1 frame (binary) | daemon `agent_conn.rs` `FrameOutputSink` (tag1 payload from `connection_core::output_event_to_wire`) | shell `daemon_client/frame_relay.rs` → per-window Channel → `src/api/wsFrame.ts` |
| placeholder frame | daemon `agent_conn.rs` and shell `frame_relay.rs` (same function) | webview chat view (`StructuredTextView`) |

The agent crate does not depend on this crate (ADR-0155; canonical = the `[dependencies]` comment of `crates/engram-dashboard-agent/Cargo.toml`). Agent values become wire values only in the daemon adapter `connection_core.rs` (`core_agents_to_wire`, `output_event_to_wire`, `owner_from_wire`, …).

## Connection flow

1. The shell reads `daemon.json` and keeps only a record whose `protocol_version` equals its own constant and whose pid is live (`daemon-lifecycle.md`).
2. It dials, and the first text frame is `AuthFrame`. The daemon checks the token (constant time) and the version; a refusal is an `AgentEvent::Error` text then a close whose code says retryable or terminal (ADR-0346). No first frame within `AUTH_TIMEOUT` (`daemon link/server.rs`) = close.
3. On pass the daemon sends exactly two greeting frames, `Hello` then `AgentListUpdated` (`AgentConnection::on_connect`), and only then attaches the connection to the command bus and usage fan-out. The shell handshake ends on `Hello`; it does not compare `Hello.protocol_version`.
4. From then on, one socket carries JSON text both ways and binary output frames daemon→shell. Subscribe → `SubscribeAck` → replay frames → `ReplayComplete` → live frames for that agent (`output-plane.md`).

## Promises no single file shows

- **Two framings, one socket.** Control = JSON text (`AgentCommand`/`AgentEvent`). Output = binary codec frames only. `AgentEvent::Output` and `OutputChunk` remain in the enum but nothing in the daemon constructs them; `GetSnapshot` answers with `SnapshotChunk`. `StructuredEvent` never rides inside an `AgentEvent` — it is only a tag1 payload, so `tests/ts_export.rs` exports it separately.
- **Outbound order is one FIFO per connection.** Control events, output frames and usage sheets share one `FrameSink` (`agent_conn.rs` header), so an event enqueued before a frame arrives before it. This is what makes `SubscribeAck` precede its replay.
- **Inbound order is one lane with two exceptions.** Commands of one connection run in arrival order (`on_text` never overlaps). Exceptions: only when the inbound lane is saturated, `Kill` skips it while other commands are refused with `SATURATED_REFUSAL` (`inbound_lane`; in normal times `Kill` never overtakes); and `Spawn` / `SpawnByCwd` / `SpawnProfile` / `RefreshUsageLimits` run detached (`dispatch_order`). So a client must not address an agent before its activation's `Spawned`/`Error` arrives, and must not resend the same activation before then — the client contract is the doc at the head of `AgentCommand`; the frontend keeps it through the `request_id` table in `src/api/protocolClient.ts`. A new command variant forces a lane decision (no `_ =>` in `dispatch_order`, ADR-0206).
- **Correlation is filled by the client, echoed by the daemon.** The sender mints `RequestId`; the dedicated reply echoes it. The shell's `protocol_state::command_request_id` and `event_reply_request_id` decide which pairs wait, and must change together per pair (a `Some` on one side with `None` on the other hangs the caller). The daemon has its own `connection_core::command_request_id` for refusals. `Subscribe`/`Unsubscribe`/`Resize`/`UsageSubscribe` carry no key; a refused `Subscribe` answers with `SubscribeFailed{agent_id}`, not `Error`. Never add `#[serde(default)]` to a `request_id` — `RequestId::default` mints a fresh one.
- **Dedicated replies stay dedicated.** Old-shell safety of `CommandList`, `CommandReply`, `QueuedInputs` rests on their being answers, not broadcasts (see each variant's doc).
- **Command-bus fields are opaque here.** `RegisterCommands.decls`, `UpdateCommands.added`, `Command.envelope`, `CommandRequest.envelope`, `CommandOutcome.reply`, `CommandReply.reply` are raw JSON; this crate checks only "is JSON". The shell and daemon edges unwrap them and handle a wrong shape (ADR-0272). Their TS shapes are hand-written `#[ts(type)]` strings guarded at the shell edge (`command_decl_hand_written_ts_matches_rust_shape`). `OwnerToken` has no `TS` on purpose (`ids.rs`). The registry owner is the connection, not the `owner` field.
- **Versioning.** Bump `PROTOCOL_VERSION` by the "silent malfunction" criterion in `lib.rs`, not by shape. It is enforced twice: shell `discovery::check_acceptable` against `daemon.json`, and daemon `link/auth.rs` against `AuthFrame.protocol_version`. The Auth sender must put its compiled constant, not the `daemon.json` value (`handshake.rs`). The one exception is the shell's stop path: `daemon_client/link/stop.rs` `StopHandshake` echoes the daemon's own version so that an older daemon can still be stopped, and sends only `StopDaemon` (ADR-0343 d2, ADR-0344 d3). Known senders that also echo the `daemon.json` version, against the `handshake.rs` rule: `src/api/wsTransport.ts` and `scripts/engram.mjs`. The `AuthFrame` bytes are frozen (golden in `handshake.rs`); changing them means changing every sender, including the two untyped JS ones.
- **A seq is never skipped** (architecture I5, ADR-0231). Where an output event cannot be carried (daemon sink) or a frame has an unknown tag (shell relay), `placeholder_error_frame` sends the same agent/epoch/seq as a tag1 `Error`. Both sides call the same function, so the bytes are identical; the TS mirror of the wording and payload is `src/api/wsFrame.ts` (`PLACEHOLDER_ERROR_MESSAGE`, `placeholderErrorPayload`). A frame too short to read seq has no placeholder — the shell disconnects. `peek_frame_header` reads the header of any tag for this reason; `decode_frame` rejects tags ≥ 2.
- **Tag space.** The codec knows tags 0 and 1 only. Tag 255 (replay marker) is a shell→webview Channel-internal frame synthesized by the shell (`daemon_client/replay_flight.rs` `MARKER_TAG`, ADR-0046; read by `wsFrame.ts` `FRAME_TAG_REPLAY_MARKER`); it never crosses the WS and is not in this crate.
- **Who fills the header.** `epoch` (session incarnation) and `seq` (output core) come from the agent runtime; the daemon only encodes them. `epoch` is compared match/mismatch only (I6). Byte layout and endianness = the `codec.rs` header; the TS decoder reads seq as `bigint`, while JSON seq fields are pinned to `number`.
- **The token.** It lives only in `daemon.json` and in the `AuthFrame`; `Secret` hides it from `Debug`/`Display`, and refusal logs never quote the frame (`link/auth.rs`). The webview never receives it (ADR-0310); the shell's discovery commands drop it.
- **`daemon.json` is written in place** (it is also the single-instance lock, ADR-0135): a reader must treat a parse failure as "not ready yet". The compatibility of `start_time` is in its field doc in `discovery.rs`.
- **TS side.** Generated bindings are imported directly only for some types (`StructuredEvent`, queued-input, usage). Most control-message shapes the webview uses are hand-written mirrors (`src/api/types.ts`, `src/api/agentClient.ts`, `src/api/wsFrame.ts`) that the bindings gate does not compare — a wire change must check them by hand. The queued-input reduction is shared through `queued_input_golden.json` (I9).

## Where to look

- Bump criterion and history — `src/lib.rs` `PROTOCOL_VERSION`.
- Activation call contract — `src/messages.rs` doc on `AgentCommand`; lane decisions — daemon `connection_core.rs` `dispatch_order`, `inbound_lane`.
- Frame layout — `src/codec.rs` header, `tests/codec_golden.rs`; TS inverse — `src/api/wsFrame.ts`.
- Shell pairing — `src-tauri/src/daemon_client/protocol_state.rs` (`command_request_id`, `event_reply_request_id`).
- Handshake — `src/handshake.rs`; daemon `link/auth.rs`, `link/handshake.rs`, `agent_conn.rs` `on_connect`, `is_handshake_frame`; shell `daemon_client/link/handshake.rs`.
- Relay of binary frames — `src-tauri/src/daemon_client/frame_relay.rs`; daemon encoding — `crates/engram-dashboard-daemon/src/agent_conn.rs` `FrameOutputSink`.
- Decisions — ADR-0029 / 0036 (single daemon path, shell as the one client), ADR-0045 (tag1), ADR-0129 (Auth outside the command enum), ADR-0135 (`daemon.json` in place), ADR-0206 (inbound lane), ADR-0231 (placeholder, seq continuity), ADR-0272 (raw command-bus fields), ADR-0310 (link layer, token), ADR-0346 (refusals stop).
