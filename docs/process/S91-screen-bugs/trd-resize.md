# TRD — a terminal keeps its old lines when its size changes

Status: v3 · 2026-12-28 · canonical ADR: ADR-0564 · tracking T-348 · no PRD: a bug fix, but it adds facts to the wire.

## 1. Today

xterm and the Windows console (ConPTY) disagree about what the screen holds after a size change. The console then redraws its whole screen from the top row, over lines it does not know of. Measured outside the app: a real console (conhost 26200, the app's flags) with PowerShell and cmd, its bytes fed into xterm 6, 120 printed lines compared one by one (S91; case D: 300 lines, 7 runs, the rest 1 - 2 runs per shell).

| Case | Lines lost or damaged today | With this design |
|---|---|---|
| Rows grow, 36 → 50 | 10 (case C) | 0 |
| **A slot attaches at another size than the PTY has** (view moved to a larger slot: 50 rows get the bytes of 36) | **about 95** | 0 |
| Rows grow while a command prints | 10 - 14 | 0; 1 - 5 with old bytes up to 50 ms late (simulated) |
| Columns grow over wrapped lines, 60 → 120 | 12 | 12 (§4) |
| Both grow, 80×36 → 160×50 | 26 | 12 (§4) |

- Growing rows: xterm pulls lines back out of the scrollback, the console does not. xterm's option `windowsPty` stops that: it adds empty rows below.
- Attaching: the page fits its empty xterm to the slot, then draws bytes made for the PTY's size, then resizes the PTY.
- `TerminalSlot.tsx`: the `ResizeObserver` runs `fit()` at once and sends the size 50 ms after the last change. With `windowsPty` alone, rows down and up within that time change xterm twice and the console never, which doubles lines.

## 2. Design

1. **`SubscribeAck` carries the PTY's facts:** `pty: Option<PtyFacts { cols, rows, conpty }>`, `#[serde(default)]`, `None` for a chat agent. `Some` where the transport's `output.terminal_bytes` holds. The daemon reads the session's two size atomics inside `on_ready` (same session lookup as the incarnation), so they belong to the PTY whose bytes follow; it never takes the session's `resizing` lock there - a resize can hold it while a paused console blocks. Accepted: while a terminal is paused the stored size can be ahead of the console. `conpty` = a constant beside `CLOSE_NEEDS_DRAIN` in platform `pty.rs` (ADR-0266).
   - The shell passes them in the success marker (one fixed length of 42 bytes for success and failure: cols and rows as u16 behind `replay_from`, zero = no facts; flag bit 3 = `conpty`; shell and page ship in one build). `PROTOCOL_VERSION` stays: without the field the page does what it does today (the case of `continues_conversation`, ADR-0226).
   - Why not the agent list: a PC's list row keeps an old size after a resize, only phones get the list again. Why not the page's own OS: the fact belongs to the PTY's side (ADR-0036), and the size has to travel anyway.
2. **The page hears them before the first replayed byte.** `flushToLive` calls a new optional callback `onReplayStart(facts)` after `onReset` and before the first chunk. The reset itself is written into the terminal (`ESC c`), behind the bytes still waiting to be parsed: xterm's `reset()` acts at once, and old output would be drawn into the cleared screen. The callback comes for an empty replay too. No facts → not called. On the page's internal types the field is required (`PtyFacts | null`), so no copy on the way can leave it out unseen: `transport.ts`, `tauriTransport.ts`, `wsTransport.ts`, and `HeldMarker`, `evalMarker`, `resolveHeldMarker`, `flushToLive` in `protocolClient.ts`.
3. **`TerminalSlot` on `onReplayStart`:** sets `windowsPty: { backend: 'conpty', buildNumber: 21376 }` if `conpty`, else none; then the PTY's size, by `terminal.resize` inside the callback of an empty `terminal.write` (`resize` acts at once, and bytes of before may still wait to be parsed). After the replay is parsed, the one step (4) brings both sides to the slot's size.
   - Visible: a long history shows at the PTY's size for a moment (xterm parses in slices) before it takes the slot's.
   - The mount, reattach and subscribe sends that today run before the replay move behind it.
   - 21376 is fixed: below it xterm turns reflow off and guesses wrapped lines; measured with 19045, 30 - 73 lines were joined wrongly before any resize. Windows 10 keeps today's wrapping.
   - The phone keeps its own rule (ADR-0555: the listed size, never sends); the option changes nothing there, since every size change ends in a reset and a full replay.
4. **One step for both sizes**, one function for every send point (observer, visible again, replay parsed): inside the callback of an empty `terminal.write`, so that bytes already handed to xterm are parsed at the old size, run `fit()` and send the size.
   - The guards are read inside the callback, at the moment it runs: the agent in the slot now, connected now, shown and both axes measurable (`measurable`), not disposed, no replay awaited. Any of them false → neither side changes.
   - **A replay is awaited** before the first phase, in `buffering`, and in `detached` while the agent is not known to be gone. The step after that replay does the work.
   - **There is no reconnect step of its own any more:** every reconnect with a living agent ends in a replay, and a size sent before it would change the PTY under bytes made for the old size.
   - **An agent that is gone** (`gone` of `useAgentAbsence`: the list is here and has no row for it, or an ended status): `fit()` alone, no send - no console is left to redraw. The step runs whenever "connected and gone" becomes true, also for an agent that was gone before the link dropped.
   - The step also runs when the phase becomes `error`, which is not awaited: a living agent whose replay failed must still learn its size.
   - Only the newest step runs: each new one makes the older ones void (a number).
   - **The renderer has settled:** the step waits until the first visible callback has tried to attach WebGL, good or failed, and runs at its end. The DOM renderer measures a wider cell, so a step before it would shrink the columns and grow them again.
   - **The size rests:** a step that finds the 50 ms timer running does nothing; the timer runs it.
   - The step and the resize of 3 catch every error themselves and log it, the refused write at xterm's 50 MB mark included: a throw inside a write callback stops xterm's parser for good. The resize of 3 does nothing either once the terminal is disposed or the slot has another agent.
   - Cost: under endless output the layout follows only once the bytes already handed over are parsed.
   - The observer only starts the 50 ms timer, as today for the send.
   - While the daemon is away the terminal keeps its layout: after shrinking, the last rows and the right edge are cut until it is back; the step after the replay then fits. Fitting xterm alone would bring the bug back.
5. **During a drag the terminal keeps its layout until the drag rests for 50 ms.** While a slot is made smaller, the last rows with the prompt are cut off until then. Superset, the same kind of app on the same library, waits 75 ms for both axes (`terminal-runtime.ts`); VS Code draws rows at once and columns after 100 ms.

## 3. Must not break (T-149, as today)

Nothing is sent from a hidden or unmeasurable slot · the size goes out again on attach and on reconnect · a failed WebGL attach still gets its size (the step runs at its end) · neither connection state nor epoch enters the subscription effect's dependencies · the replay is handed over in the same tick as the reset, no empty screen in between (`ViewResetFn`).

## 4. Left open, one new tracking row

- **Columns that grow over wrapped lines** still lose about 12 of 120 lines, as today - also when a slot attaches to a narrower PTY: xterm's reflow pulls lines back on its own path, and no option stops it while reflow is on. A correction that moves them out again worked in the measurement (0 lost), but it writes into the terminal behind the program's back and was not tried with full-screen programs.
- **Size changes inside the history:** bytes of an older size are drawn at the last one. QA in the app: a page reload after the rows grew loses 80 of 120 lines, the same as before this change. The cure is VS Code's: record size changes with the output and replay them (`terminalRecorder.ts`).
- Shrinking the columns leaves 7 - 8 lines twice in the history. PowerShell can draw its input some rows away from the prompt after 120 → 60 → 120. Two slots of different size on one agent: the last sender wins.

## 5. Tests

| What | By |
|---|---|
| `SubscribeAck` without the field reads `None`; terminal agent: size and constant; chat agent: `None` | protocol, daemon |
| the marker carries the facts; a failure marker carries zeros; the page reads both | shell, page |
| `onReplayStart` comes after the reset and before the first chunk; not for a live view | `protocolClient` |
| the step: no `fit()` and no send before 50 ms, one each after; down and up within 50 ms never reaches xterm; an agent swapped within 50 ms; hidden, one axis 0, disconnected, mounted while disconnected, unmounted before the callback, phone; a reconnect sends nothing before the replay; an agent that ended (no row, and an ended status) is fitted without a send, also after a reconnect; a failed replay still sends the size; a second replay voids the first one's step; a step that throws leaves the terminal writing; the held marker keeps the facts; old bytes never reach a cleared screen; one size per attach, with a good and a failed WebGL attach; no step while the size has not rested; a view subscribed while the daemon is away comes alive after it | slot |
| a real xterm (no `open()`): rows 36 → 50 with the console's redraw, and a replay made for 36 rows | slot |
| live: a view moved to a larger slot, a view moved to a wider slot (§4: count), rows and columns up and down, during flooding output, reconnect, tab switch, a claude terminal | QA, GUI |

## 6. Decisions

| Decision | Basis | Whose |
|---|---|---|
| `windowsPty` from the PTY's side | xterm documentation; VS Code `terminalInstance.ts` | Claude |
| draw the replay at the PTY's size, then resize | measured; VS Code replays at the recorded size | Claude |
| fixed 21376 | measured; xterm source | Claude |
| both axes after 50 ms of rest | ADR-0562 (only a resting size is sent); Superset (75 ms, both axes); research of S91 | Claude, reported to the user |
| §4 later | the common cases are closed without it | Claude |

## 7. Units

1. platform, agent, daemon, protocol, shell: the facts reach the page's marker.
2. page: `onReplayStart`, the option, the one step.

## 8. Review record

PRD+TRD review passed · 2026-12-28 · full, one family (the user's setting) · PASS · v3
