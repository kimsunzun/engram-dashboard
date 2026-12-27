# TRD — batching shell-to-page output

- **Status:** Implemented · v2 · 2026-12-27 · canonical ADRs 0560 · 0046 · 0231 · 0006 (ADR-0560 records the decision and amends ADR-0046: decision 1 "stateless router" and decision 3 "no output buffer in src-tauri")

## 1. What is there

- One task, the driver of the daemon connection (`src-tauri/src/daemon_client/connection.rs`), sends what the page hears from a daemon unasked: output frames and replay markers through `send_to_windows` (three call sites), and status and broadcasts through `app.emit`. Answers to a request of the page return through its invoke and have no order against frames, today or after.
- Both ways end in a script evaluation on one event-loop queue as long as a Channel body is under 1,024 bytes (tauri 2.11.3 `ipc/channel.rs`). So a printed line reaches the page before the event sent after it. A body of 1,024 bytes or more is fetched by the page in a second round trip and has no such order.
- The page relies on that order: a view turns `detached` when its agent leaves the roster or the connection ends, and a detached view drops output (`protocolClient.ts` `handleOutput`). An agent that ends has no replay left to repair a lost tail.
- The page decodes one frame per message (`tauriTransport.ts` `doRegisterOutputChannel`).
- VS Code holds terminal data for 5 ms and merges it, in the process that owns the pty (ADR-0046 says middle tier; corrected by `docs/research/terminal-output-batching-2026-12-27.md`).

## 2. Decisions

1. **The driver owns the batch.** A small value (`OutputBatch`, new file in `daemon_client/`) keeps, per window label, the frames that wait. The loop of the driver gets one timer arm beside its existing ones. No spawned task, no lock of its own, no state in the Channel registry.
2. **The first frame goes out at once** and opens a wait of **5 ms** (VS Code's value). Frames that come during the wait are kept and leave together when it ends; if any left, a new wait opens, otherwise it closes. The wait is per window: output in one never delays another; the timer arm sleeps until the earliest due time. An early send (decisions 3 and 4) leaves the running wait as it is. With no output there is no timer.
3. **A message stays under 1,024 bytes**, the size up to which Tauri evaluates it in order. A frame that would lift the waiting bytes to 1,024 or more sends what waits first. The limit counts the length prefixes. A frame that reaches it by itself is sent alone and is fetched, as a frame of 1,024 bytes is today; frames of 1,020 to 1,023 bytes are newly among them, accepted. So a batch never takes the fetch path and the order against events is what it is today.
4. **Everything that waits is sent before the driver does anything else the page can see**: before a status, a broadcast, a driver event, a link going up or down, a reply or an answer to a request, and when the driver ends. One call at the head of those paths, not one per event kind. So a tail of output is never behind the event that makes a view stop listening.
5. **A due wait is also checked when a frame arrives**, so a busy inbox cannot hold the timer arm back.
6. **One message format, always**: a sequence of `[length: u32 big endian][frame bytes]`; one frame is a sequence of one. Frame bytes, seq, epoch and tags are untouched. Replay markers go through the batch like frames, in their place.
7. **Targets are taken when a frame arrives** (`router.targets`, as today). At the send, a label with no Channel is skipped and a Channel whose send fails is removed, as today. A window that registered during the wait gets the waiting frames on the new Channel: the view puts them in place by seq, as it does with frames that arrive after a registration today.
8. **The page splits, then hands each frame to today's code.** It takes an `ArrayBuffer` or a number array (Tauri's fallback when its fetch failed once). A bad length ends the walk with one log line; what came before is delivered. An error thrown while one frame is handled is logged and the next frame is handled: a throw out of `onmessage` would stop the Channel for good (`@tauri-apps/api` 2.11.0 raises its index only after the handler returns).

Rejected:
- a batch in `output_channel.rs` with a spawned timer (v1): it needs a rule for which runtime may spawn, a number per registration, and cannot send before an event of the driver;
- larger messages: they lose the order against events, and an agent's last lines with it;
- a page that accepts output for a detached view: a change of what views do, for a loss that decision 4 avoids;
- merging in the agent's pump: it would save the daemon's share too, but touches the kill order (I1).

## 3. Boundaries

- The format is known to `output_batch.rs` and to one split function on the page; each names the other.
- The daemon's wire, `OutputRouter`, the views and the Channel registry's rules (poison recovery, ADR-0231 · 0275) do not change.
- ADR-0006: the registry lock is taken for the send only, as today.

## 4. Test plan

- `OutputBatch` alone, no clock of its own: first frame direct; order; the 1,024 limit at its edges (a lone frame of 1,019 and of 1,020 bytes, a sum of 1,023 and of 1,024, one large frame between small ones); two windows with waits of their own; markers in place; nothing left after a flush.
- Driver, on the injected clock, recording Channel and recording events in one list: a burst becomes few messages in order; a burst followed at once by a roster without the agent, by a disconnect, by a replay marker, by the end of the driver: every frame stands before the event; no timer when idle; a label registered again during the wait; a failed send.
- The helpers that read raw frames today (`recording_window`, `markers`, and the raw frames in `tauriTransport.test.ts`) go through one split helper on each side; `a_replay_goes_out_once_…` moves its clock.
- Page: zero, one, several frames; number array; truncated length; a frame that does not decode; a handler that throws; property test over lists of frames; one byte fixture checked from both sides.
- GUI (qa binding, output path): echo while typing, a long listing, **a program that prints a block and exits at once: the last line is on screen**, a kill during output, a daemon stop during output, reload and pop-out during output, two windows on one agent, chat streaming.
- Pass rule for landing, measured with the hotspot search's method, old and new alternated: messages for 2,000 printed lines of 100 characters fall to a quarter or less, and CPU of app plus webview for them falls by 40 % or more; time from key to echo is not worse by more than 1 ms. Missed: it does not land, and the numbers are reported.

## 5. Implementation units

One: both sides change together, because the format does.

## 6. Risks

- A path to the page that forgets decision 4. Carried by the place of the call (the head of `apply` for every routed item that is not a frame, and the driver's other exits) and by the tests above.
- The mobile and Chrome-style branches change other lines of `connection.rs` and its tests.
- Up to 5 ms, in practice 5 – 16 ms with the Windows timer, for the second and later frames of a burst.

## 7. Review record

- 2026-12-27 · full, one family (the user's setting for the cross-family reviewer) · PASS · version 3d960f0d2; its wording notes are in this text.

