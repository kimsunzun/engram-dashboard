# TRD — batching shell-to-page output

- **Status:** v1 · 2026-12-27 · canonical ADRs 0046 · 0231 · 0006 (a new ADR records the decision when it lands)

## 1. What is there

- The connection task calls `send_to_windows(registry, labels, bytes)` once per frame (`src-tauri/src/output_channel.rs`); it takes the registry lock, sends one `Response` per window, and removes a window whose send fails.
- Output frames and replay boundary markers take this same way, so their order in a window is the order of the calls (ADR-0046).
- Registering a label again replaces its Channel; unregistering removes it. A frame for an unregistered window is skipped on purpose: the page asks for a replay only after registration (`tauriTransport.ts` `awaitOutputChannel`).
- The page decodes one frame per message (`doRegisterOutputChannel`, `channel.onmessage`).
- Tauri evaluates one script on the main thread per message; a body of 1,024 bytes or more is fetched by the page in a second round trip.

## 2. Decisions

1. **The batch lives in `output_channel.rs`, per window.** Callers do not change. The registry value becomes an entry: the Channel, the bytes waiting, and whether its window of time is open.
2. **The first frame goes out at once.** With no window of time open, a frame is sent immediately and the window opens. So a key's echo and the first line of an answer wait for nothing.
3. **Frames that arrive while it is open are appended and leave together** when it ends (8 ms, `unverified`: half a frame at 60 Hz; the measured gap between frames of a burst is 0.1 – 0.4 ms). If something was sent at the end, the window opens again; if nothing was waiting, it closes and no timer runs. An idle app has no timer.
4. **A size cap ends the wait early**: when the waiting bytes reach 64 KiB (`unverified`: about one screenful of a fast burst, well under the transport's 16 MiB ledger), they are sent at once. A frame larger than the cap is appended and sent with what waited before it.
5. **One message format, always**: a sequence of `[length: u32 big endian][frame bytes]`. A single frame is a sequence of one. No flag and no second format, so the page has one path. The frame bytes themselves, seq, epoch and tags are untouched, and markers are frames like the others.
6. **Order per window is the order of the calls.** Everything goes through the entry under the registry lock; the timer takes the same lock. A frame never overtakes a waiting one: with bytes waiting, nothing is sent directly.
7. **No frame is dropped by batching.** Registering a label again sends what waits to the old Channel first, then swaps, which is what happens today. Unregistering drops what waits together with the Channel: the window is gone. A failed send removes the entry, as today.
8. **The page splits before it decodes**: `tauriTransport.ts` walks the sequence and hands each frame to today's code. A malformed length ends the walk, logs once per message, and what was read before it is delivered. One frame that fails to decode does not stop the ones after it, as today.
9. **The timer is one task per open window of time**, spawned on the runtime the connection task runs on; it holds the registry (`Arc`) and the label. An entry carries a number that changes with each registration, so a timer of an old Channel finds another number and does nothing.
10. **Shutdown and disconnect need nothing**: what waits leaves within 8 ms. The connection status travels by `app.emit`, whose order against the Channel is not promised today either; the page must not learn to rely on it.

Not done: batching per agent (one message per window is the cost that counts), a wait that adapts, compression.

## 3. Boundaries

- Only `output_channel.rs` and `tauriTransport.ts` know the message format; the module header states it on both sides, each naming the other.
- The daemon's wire, `replay_events`, `OutputRouter` and the views do not change.
- ADR-0006 holds: `Channel::send` is synchronous and only posts; no await under the lock.

## 4. Test plan

- Rust, paused clock, recording Channel: a lone frame goes at once and unchanged in content; frames inside the window leave as one message in order; the size cap; nothing left behind when a burst stops; the timer ends when idle; two windows are independent; markers keep their place between frames; registering again sends what waits to the old Channel, and the old timer does nothing to the new one; unregistering; a failed send in the timer removes the entry; a poisoned lock.
- TypeScript: one, several and zero frames; a truncated length; a frame that does not decode in the middle; markers among output frames; property test: any list of frames survives encode and split.
- One fixture of bytes checked from both sides.
- GUI (qa binding, output path): terminal echo, a long listing, a replay after a reload and in a pop-out during output, two windows on one agent, chat streaming.
- Measured before and after with the method of the hotspot search: CPU of app, webview and renderer for 2,000 printed lines at 173 and 40 columns, frames per message, time from key to echo.

## 5. Implementation units

One: both sides change together, because the format does.

## 6. Risks

- A lost or reordered frame stalls a view behind a hole in the sequence (ADR-0231): decisions 6, 7 and 9 and their tests carry that.
- A burst becomes a larger message, so it takes Tauri's fetch path of 1,024 bytes and more: one extra round trip per batch instead of one script per line. Measured, not assumed.
- 8 ms more delay for the second and later frames of a burst.

## 7. Review record

