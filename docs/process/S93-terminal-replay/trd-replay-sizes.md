# TRD — a replay draws each part of the history at the size it was written at

Status: Implemented · v2 · 2026-12-29 · canonical ADR: ADR-0567 (amends ADR-0564 and ADR-0555) · tracking T-358 (1) · no PRD: a bug fix, but it adds facts to the wire.

## 1. Today

A page reload, or opening an agent in another slot, replays the ring into an xterm of ONE size, the console's last one (ADR-0564). Bytes written before a size change are then drawn at a size they were not made for, and the console's redraw after the change lands on other rows.

Measured 2026-12-29 outside the app: a real console (in-box conhost 10.0.26100, the app's flags) with cmd, PowerShell 5.1 and 7, its bytes fed into xterm 6, 120 printed lines compared one by one. The console was quiet at the moment of each resize.

| Size change inside the history | Lines lost by a replay today | Lines the live view lost | Replay in parts (this design) |
|---|---|---|---|
| rows 36 → 50, 120 columns | 14 | 0 | 0 |
| rows 36 → 50, 80 columns (long lines wrap) | 92 - 93 | 0 | 0 |
| rows 50 → 36 → 50 | 14 | 0 | 0 |
| 80×36 → 160×50 | 92 - 93 | 7 | 7 |
| columns 120 → 60 → 120 | 7 | 7 | 7 |

In every record (124 of this console, 186 of the newer one of §6) the replay in parts ended with the same screen as the live view, row for row. It cannot do better than the live view: what that lost stays lost (T-358 (2) to (4)).

Every terminal starts at 80×24 (`manager.rs`) and takes the slot's size later, so almost every history holds a size change; that first one alone lost no line.

## 2. Design

1. **The ring keeps the sizes beside its items:** a list `(from_seq, cols, rows)` in `Ring` (`output_core.rs`), under the replay lock. The first entry is the size the terminal was created with.
   - An entry with the `from_seq` of the last one replaces it, and a size equal to the last one adds nothing. So the list never holds more entries than the ring holds items, plus one.
   - Eviction drops the first entry as long as the second one starts at or before the oldest item kept.
   - Chat agents have an empty list.
2. **A size is recorded just before the console is told** (`AgentSession::resize`, inside the `resizing` lock), at the next seq. If the console refuses, the old size is recorded again the same way. Only where the transport's `output.terminal_bytes` holds: a chat agent refuses every resize.
   - ★The replay lock is not held across the call to the console★: a resize can block while the terminal is paused (ADR-0562), and the pump needs that lock to read on.
   - Recorded after the call, the console's redraw could stand in front of the record - the bug itself. Recorded before it, bytes of the old size that are still on their way are drawn at the new one: a small error at the seam that VS Code's recorder had too. Not measured: a console that is printing at that moment, and how many bytes a paused terminal holds back there. The live view has the same seam, with the bytes on the link on top of it.
3. **`SubscribeAck` gets `pty_sizes: Vec<PtySizeFrom { from_seq, cols, rows }>`**, `#[serde(default)]`, read under the same replay lock as the replayed items: the entry in force at `replay_from`, then every later one. `pty` keeps its meaning (the console's size now). `PROTOCOL_VERSION` stays, for the reason of ADR-0564: without the field the page does what it does today.
4. **The shell's marker carries the list** behind its 42 bytes: `[count: u16][from_seq: u64][cols: u16][rows: u16]…`, big-endian like the rest; a failure marker has count 0. The marker's length is no longer fixed, so a reader takes the list only when the bytes hold `count` entries, and reads it as empty otherwise. The phone's page gets the same marker (its shell is built from the same modules); `wsTransport.ts`, which is no production path, takes the list from the Ack. On the page's internal types the list is a required field, as `pty` is, so no copy on the way can leave it out unseen.
5. **The page applies it in `flushToLive`:** `onReplayStart` gets the terminal facts with the size in force at the first chunk drawn (`max(last + 1, replay_from)`; a reconnect of the same incarnation draws only the tail). Then, before the first chunk at or behind an entry's `from_seq`, and for entries left over at the end, a new view callback `onReplaySize(cols, rows)`. An empty list → `onReplayStart` with `pty` as today, and no further call. A left-over entry is safe beside frames held for a gap: list and replayed items come from one lock span and the replayed frames have no gap, so only live frames can be held.
6. **`TerminalSlot` on `onReplaySize`:** `terminal.resize` inside the callback of an empty `terminal.write`, the way `onReplayStart` does it: xterm's `resize` acts at once and does not wait for bytes still to be parsed. It does nothing once the terminal is disposed or the slot has another agent, and it catches and logs every error, since a throw in a write callback stops xterm's parser for good.
   - It does not go through the one size step of ADR-0564 and does not void it: that step runs after the replay and brings both sides to the slot's size.
   - `windowsPty` is set before the first size, as today. Measured without it: 11 - 21 lines lost again.
7. **The phone** takes the same sizes while the replay is drawn and then its listed size again, queued before the cursor is scrolled into view (ADR-0555: it never sends one). While the listed size is not known (0) it keeps the last size of the replay. The effect that takes a new listed size compares with the listed size it last took, not with `terminal.cols`, and resizes through the write queue: while a replay is parsed the terminal can stand at a size of the past, which may even equal the new one. Today the phone draws the whole history at the listed size and has the same bug.

## 3. Must not break

- Everything in `docs/process/S91-screen-bugs/trd-resize.md` §3 and ADR-0564: no size is sent while a replay is awaited; one size per attach; the reset is written into the terminal, not called.
- The replay is handed over in the tick of the reset, in one go.
- Seq, dedup and gap rules (ADR-0231): sizes use no seq of their own.
- Lock order (ADR-0006): `resizing` → replay, for a moment, before the transport is called; never replay → anything.

## 4. Left open

- **Two slots of different size on one agent, live:** the slot that did not send last draws the other's bytes at its own size until its next replay. As today.
- **A resize by another view while this view's replay is on its way** is not in its list; the next replay has it.
- **A history whose head the ring has dropped** starts in the middle of a screen; a redraw can cover lines at its head. As today.
- T-358 (2) to (4): the live view loses the same lines.

## 5. Tests

| What | By |
|---|---|
| the list: first size, replace at the same seq, no entry for the same size, eviction keeps the size in force, refused resize restores the old size, chat agent empty | agent |
| recorded before the console is told; a blocked resize does not hold the replay lock | agent |
| a resize while a program prints: the entry stands in front of the redraw | agent |
| the Ack holds the size in force at `replay_from` first, also for a tail-only replay; missing field reads as empty | agent, daemon, protocol |
| marker with 0, 1 and several entries, failure marker, a cut-off list reads as empty; shell and page agree through `output_batch_golden.json` | shell, page |
| the list from the Ack reaches the view over `wsTransport` | page |
| `onReplaySize` before the right chunk, left-over entry at the end, tail-only replay, empty list as today | `protocolClient` |
| real xterm without `open()`: a history of 36 rows, 50 rows, the console's redraw → no line lost (fails today); columns and rows; disposed or swapped slot; a throwing resize leaves the terminal writing; the slot's step still runs last and sends one size; the phone ends at its listed size, keeps the last one while that is 0, and asks for a new replay when a new one arrives during a replay, also when it equals the terminal's size at that moment | slot |
| live: 120 lines, rows grown, then page reload and the agent opened in another slot, cmd and PowerShell; the same with the rows changed while a command prints, against the live view; 200 width changes in one history: the replay stands at most 0.5 s later than without | QA, GUI |

## 6. Decisions

| Decision | Basis | Whose |
|---|---|---|
| replay in parts | measured (§1); VS Code reconnected this way until September 2021 (`terminalRecorder.ts`, entries of cols, rows, data) | Claude, told to the user |
| not a screen model in the daemon | what VS Code (headless xterm and its serializer, since 2021) and tmux do. Their stated reason is less data and a faster start, not a wrong picture. Here it means a terminal emulator in the daemon, which does not know the screen today (ADR-0562), for a result that measured no better | Claude, told to the user |
| not the newer `conpty.dll` that VS Code ships | measured with 1.25: a replay at one size still damages 3 lines; it asks the terminal questions that a replay would answer again into the shell's input line; it stalls until answered | Claude, told to the user |
| a list beside the ring, not items in it | items could be evicted, so the size in force would need a place of its own anyway; five exhaustive matches and the seq rules stay untouched | Claude |
| recorded before the call | measured (§1 used this order); VS Code records in the same order | Claude |

| no limit on the number of sizes | measured in Node, 2 MiB of output, scrollback 1,000 as in the app: 200 width changes 0.38 s against 0.09 s, 1,000 width changes 1.3 s, height changes no difference. VS Code's own testing noted a replay that can be watched while it draws, at about 0.3 s for `tree` (vscode#127638). With a larger scrollback the cost grows (10,000 lines: 2 s at 200) | Claude |

## 7. Units

One: agent, protocol, daemon, shell, page. The marker changes on both sides at once. A list ends `Copy` on `SubscribeOutcome`, `SubscribeReply` and, in the shell, `Marker`, `Resolution`, `RefusalOutcome`.

## 8. Review record

PRD+TRD review passed · 2026-12-29 · full, one family (the user's setting) · PASS · v2 (v1 with the recommendations taken in)

