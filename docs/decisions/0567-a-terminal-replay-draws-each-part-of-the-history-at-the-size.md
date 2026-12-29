# ADR-0567: A terminal replay draws each part of the history at the size it was written at

- Status: Accepted (2026-12-29, basis: S93 TRD review, full, one family, PASS; measured outside the app with a real console; the decisions are Claude's and were told to the user, who left decisions with a known precedent to it 2026-12-28)
- Related: Amends ADR-0564 (decision 2, one size for the whole replay) · Amends ADR-0555 (decision 2, the phone draws a replay at the listed size only) · TODO other related · ADR-0231 (sequence and replay) · ADR-0562 (a paused terminal; the daemon does not know the screen) · `docs/process/S93-terminal-replay/trd-replay-sizes.md` (design and numbers) · tracking T-358

## Context
A replay drew the whole history at the console's last size. Bytes written before a size change then landed on other rows, and the console's redraw after the change covered lines: with rows grown from 36 to 50, 14 of 120 printed lines were gone, 92 to 93 where long lines wrap. The live view had lost none of them.

## Decision
1. The replay ring keeps the terminal's sizes in a list beside its items: from which sequence number on which size holds. The size in force at the oldest item kept is never dropped.
2. A size is recorded just before the console is told, not after; a refused resize records the old size again. The replay lock is not held during the call to the console.
3. `SubscribeAck` and the replay marker carry the sizes that hold for the replayed part. Without them the page draws at one size, as before; `PROTOCOL_VERSION` stays.
4. The page changes the terminal's size between the parts, each time behind the bytes written before. The slot's own size comes last, by the one step of ADR-0564.
5. A phone draws the replay the same way and then takes its listed size again. It still never sends a size.

## Rejected alternatives
- **A screen model in the daemon, sent as a finished picture** — what VS Code (a headless xterm and its serializer, since September 2021) and tmux do. VS Code's stated reasons are less data and a faster start. Here it needs a terminal emulator in the daemon, and the replay in parts already ended with the live view's screen in all 310 records. Grounds: measured, code.
- **The newer `conpty.dll` that VS Code ships, replay as before** — 1.25 sends no redraw, but a replay at one size still damaged 3 lines and misplaced the prompt; its questions to the terminal stay in the history, and a replay answers them again into the shell's input line. Grounds: measured.
- **Sizes as items of the ring with their own sequence number** — the oldest can be evicted, so the size in force needs its own place anyway. Grounds: code.
- **Recording after the console was told** — its redraw can stand in front of the record. Grounds: code.
- **A limit on the number of sizes** — 200 width changes cost 0.3 s more than none with a scrollback of 1,000 lines. Grounds: measured.

## Rationale
VS Code reconnected with such parts until 2021 (`terminalRecorder.ts`) and recorded in the same order. The numbers stand in the TRD §1 and §6.

## Consequences / invariants
- Whoever changes the size of a terminal goes through `AgentSession::resize`; a second way would leave the list wrong.
- A replay is as good as the live view, no better: columns that grow over wrapped lines still lose lines (T-358).
- Not measured: a console that prints at the moment of the resize; bytes of the old size on their way are drawn at the new one.
- A larger scrollback makes many width changes slower (10,000 lines: 2 s at 200).
