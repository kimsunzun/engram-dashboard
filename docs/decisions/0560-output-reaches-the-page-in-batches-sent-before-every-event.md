# ADR-0560: Output reaches the page in batches, sent before every event

- Status: Accepted (2026-12-27, basis: full TRD review + deep code review + measurement of old against new build + survey of how other apps do it; the user: follow what the others do)
- Related: Amends ADR-0046 (decision 1 stateless router and decision 3 no output buffer in src-tauri) · ADR-0231 (no frame is skipped, replay markers in order) · ADR-0006 (lock discipline) · TRD `docs/process/S84-output-batching/trd.md` · research `docs/research/terminal-output-batching-2026-12-27.md`

## Context
Programs in the Windows console hand their output over one line at a time, and each line travelled from the shell to the page as a Channel message of its own: one script evaluation on the app's main thread, 0.7 – 1.6 ms of CPU over all processes. The cost follows the number of messages, not the bytes; 2,000 printed lines took 1.5 – 8 s of CPU.

## Decision
1. **The driver of the daemon connection holds the frames of a few milliseconds and sends them as one message per window** (`daemon_client/output_batch.rs`). It is a send buffer, not a mirror: nothing in it outlives one wait, and replay still comes from the daemon.
2. **The first frame leaves at once and opens a wait of 5 ms**; what comes during it leaves together at its end. The wait is measured from its opening, not from the last frame. No output, no timer.
3. **A message of more than one frame stays under 1,024 bytes**, the size below which Tauri 2.11.3 evaluates a raw Channel body in line with the events. A larger body is fetched by the page and has no order against them.
4. **Everything that waits leaves before the driver does anything else the page can see** — an event, a reply, a link change, its own end.
5. **One message format, always**: a sequence of `[length: u32 big endian][frame]`; frame bytes, seq and epoch are untouched, and the page takes it apart in one place.

## Rejected alternatives
- **A batch in `output_channel.rs` with a spawned timer** — cannot send before an event of the driver, and needs a rule for which runtime may spawn.
- **Larger messages (others use 64 – 256 KB)** — in this Tauri version they lose the order against events, and the last lines of an ending agent with it.
- **A page that accepts output for a view that let go** — changes what views do, for a loss decision 4 avoids.
- **Merging in the agent's pump** — would relieve the daemon too, but touches the kill order (I1).
- **Holding the first frame as well (VS Code, CLI-Manager, Submarine)** — adds the wait to every key echo; parallel-code and Alethe moved away from it for that reason.
- **No batching (Crystal, Vibe Kanban, Emdash, CodexMonitor)** — keeps the cost above; Superset took its batching down to one event-loop turn and put 16 ms back 13 days later because the terminal crashed.

## Rationale
- **Survey (2026-12-27, one collector, sources pinned):** of 10 agent apps that show a terminal in a web page, 5 batch by time before the page, 1 in the page, 4 not at all. Waits are 3 – 16 ms; flushing before the exit event is the norm. First frame at once is the rarer form, and the one projects move to.
- **Correction to ADR-0046 and the TRD:** VS Code's 5 ms buffer sits in the process that owns the pty, the place of our daemon, not in a middle tier, and its first chunk waits. The value stands.
- **Measured, old against new build, medians of two series:** CPU of app and webview for 2,000 lines −50 % at 173 columns and −57 % at 40, messages down to 15 % and 8 %, key echo the same.

## Consequences / invariants
- ★A new way for the driver to reach the page must send the waiting frames first★ (decision 4). Missed, the last lines of an ending agent are lost: a view that let go drops output and has no replay left.
- The limit of 1,024 bytes belongs to the Tauri version: check `ipc/channel.rs` at every Tauri update. tauri#16786 (merged, not released at 2.13.1) raises it to 16 KiB on Windows; then `MESSAGE_LIMIT` can follow. tauri#16446 (draft) would deliver events by fetch.
- The hop from the daemon to the shell is not relieved, and there is no back pressure from the page.
- Second and later frames of a burst arrive 5 ms later, in practice 5 – 16 ms with the Windows timer.
