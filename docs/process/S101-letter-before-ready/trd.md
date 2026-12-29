# TRD — a letter waits until claude's terminal takes input

- Status: v3, 2026-12-30 · Canonical ADRs: ADR-0579 (the reader), ADR-0104 · ADR-0113 · ADR-0231 (when mail waits), ADR-0116 decision 7 (terminals have no idle gate)
- Tracking: T-28 · Measured: `docs/research/claude-ready-for-a-letter-2026-12-29.md`

## 1. What and why

A letter to a terminal agent is written as text and, 500 ms later, Enter. While claude still starts, both reach it in one read and the Enter counts as pasted text: the letter stands in the input box, the sender is told `delivered` (0 of 4 submitted). At the first window title that starts with `✳ ` a letter is submitted (7 of 7).

Settled by the user before this document:
- The letter waits as one for a sleeping or busy agent does: `pending` to the sender, delivered by itself, expired after 24 h.
- No time limit after which it is written anyway: with the trust question open its Enter takes "No, exit" and ends claude (measured).

Not in scope: what a person types, first prompts passed at launch, chat agents (their handshake already holds mail), a terminal that shows a question later on, and **codex**: it submits a letter written at its start (4 of 4; it keeps early input until it is ready). Holding its letters until its first idle report would put them on its sandbox setup screen, which reports idle too, and would keep every letter from versions before 0.163, which report nothing.

## 2. Boundaries

| Part | Change |
|---|---|
| `plugin.toml`, terminal section | new optional key `input_ready`: the title signs that say the program takes input. One kind, `title-sign`, checked as in `working_report`. Absent (codex, other plugins) = ready from the start, as today |
| agent `mechanisms/working_report` | the one reader of the output asks two rules of each title: "works" (as today) and "takes input" |
| agent `backend::SpawnParts`, `manager/spawn.rs`; plugin host `agent_impl.rs` | the parts say whether this launch starts unready. The plugin host sets it from the same resolved rule that it gives the transport, so neither stands without the other |
| agent `TurnObservations` | one more fact per incarnation: `starting` |
| agent `OutputCore`, `StatusSink`, `AgentManager` | one verb that ends `starting` and rings the new doorbell `input_ready`; the manager offers it by (id, epoch) for section 6's second evidence |
| messaging `TurnFact`, `BusyGate`, `BusyReason` | the fact `starting`; reason `Starting` with its hint; the gate's narrow question for terminals (section 5) |
| messaging `DeliveryPort::inject`, `drain.rs`, `send.rs` | the write names the incarnation the gate was asked about (section 4); the dormant row rings |
| daemon `messaging_host`, `usage_service/observe.rs`, `control/mcp_server.rs` | reads the fact, relays the doorbell through both decorators to the flush channel, reports an agent's tool call |

No wire message, command, file format or screen changes. Host and plugin ship together.

## 3. The fact

- `starting` is a fact of its own, not "in a turn": a turn's hold ends by itself after 30 minutes (`BUSY_MAX_TURN`), and mail to a starting terminal must not go out by a clock. Stop, the 30-minute sweep and the input list do not read it.
- Set in the publication section, right after `turns.register` and before the session is visible to mail.
- Ended once by the pump at the first hit, or by section 6's second evidence; both go through the one verb. It changes an entry of the same epoch that is still `starting` and **never makes one**, so a late call after `finish` or for an old incarnation does nothing. The bell rings only when it changed something.
- Never set again in that incarnation: `✳ ` also shows later while a question waits for the person.
- The program ends first: `finish` removes the entry as today; the letters stay parked for the next start.
- The pump finds the hit while it scans and calls the verb after the scan. The table is a leaf lock held for one map operation, as for a turn signal; nothing blocks (ADR-0216).

## 4. Order

1. **Fact, then bell.** The drain reads the fact under the mail lock, in the span in which it puts the letters back. Either it sees "ready", or the letters are in the queue before the bell's drain looks. The appearance flush may come before or after the first hit; both are fine.
2. **The write goes to the incarnation the gate was asked about.** Today the drain asks for (id, epoch) of a roster snapshot and then writes to whatever has the id. In a send to several agents 0.5 s and more pass between the two, and a restart in that time puts the letter into a program that is starting. `inject` gets the epoch and refuses another one without writing: a new submitting verb of `AgentManager` that compares and writes on the same session (the existing `write_stdin_observed_if_epoch` sends no Enter), and an error type of the port with "replaced" apart from "failed"; no session at all is "failed". A refusal is no delivery attempt: no `observe_failure` record, the row stays `pending`, the sender gets the hint of a letter that stays queued. The drain takes this refusal apart from a failed write: the rest of the batch goes back in order, and the drain rings for that recipient after it has settled, because the new incarnation's own bells can be over. The next drain takes a new roster, so this ends. Mail stays addressed to the agent, not to the incarnation (ADR-0111).
3. **A row resolved as asleep rings too.** The agent can appear, get ready and ring both bells between the sender's snapshot and the park. The dormant branch then rings once after the park; with nobody there the drain keeps the letter, as today.

## 5. The gate

- `gate_busy_reason` stays the one place that asks. For a recipient without turn signals it asks only the new verb `BusyGate::starting(id, epoch)`; turn, waiting list and halt stay out for them (ADR-0116 decision 7, amended by this one exception). For the others `busy_reason` answers as today; `Starting` is part of it so that `is_busy == busy_reason.is_some()` holds.
- `Starting` has no time limit, like the waiting list and the halt.
- No entry = not starting; an entry of another epoch is caught by section 4.2.
- Hint to the sender: still starting, or a question at its start waits for a person; queued; delivered when it takes input; after 24 h it expires and nobody is notified; if this lasts although the agent works, its window title may be switched off. No vendor name: the text stands in the kernel (ADR-0004). It keeps the wording of the neighbours on expiry; the separate overdue notice of a request with a deadline is unchanged and can come before the letter is delivered. `held_hint` and the late verdict notice for mail to another PC say "asleep, starting or busy".
- The drain's log line names the reason instead of "in a turn".

## 6. What counts as "takes input"

1. **The title.** `input_ready` for claude lists `✳` and the characters of `working_report`: a claude that works has passed its start, so a version that changes only the ready sign costs the letters until the first turn, not for good. The working sign never came before the first `✳ ` in 30 starts, and neither comes while a start question is open.
2. **A tool call of the agent itself.** A `tools/call` on our MCP server with this incarnation's token comes from a running turn. Not `initialize` or a listing (no turn needed), and not `/control/*` (a session-start hook can call it).

| Case without the title sign | What happens |
|---|---|
| a start question is open | the letter waits; the person answers; the sign comes; the letter goes |
| the person switched the title or its mark off (`CLAUDE_CODE_DISABLE_TERMINAL_TITLE`, or the built-in plugin of the mark) | **known limit**: letters wait until the agent uses an Engram tool for the first time, and expire if it never does. Today those that arrive after the start are delivered. Decision pending (user): keep, or write at once for the variable |
| a version with other signs | the same, until the lane test finds it; the cure is a line in the plugin |

Rejected: a time limit (settled) · writing the variable or the plugin setting into the launch ourselves (overrides the person's choice; the variable also stops a model request) · reading claude's settings files (several places with an order of their own) · a person's Enter as the sign (it can answer the first of two start questions) · the title `Claude Code` without a mark as a sign for a mark that is switched off (tells the two apart in 2 runs each, no letter was tried at it) · an `off_env` key now (the effective environment stands only in `transport/pty.rs`; it can be added alone if the user wants it).

## 7. Tests

- Reader: both rules on one title, a sign cut over two reads, only the first hit reports, no rule = never starting.
- Table and core: set before publication; ended once; bell after the write and only on a change; nothing after `finish`; a hit of an old incarnation leaves the new one.
- Kernel: a letter to a starting terminal is `pending` with the hint; the bell delivers it once, oldest first, with several letters; the 30-minute sweep delivers nothing; a terminal without the fact gets its letter at once; turn facts still do not gate a terminal.
- Order: bell between snapshot and park, between park and drain; the incarnation replaced before the gate, between gate and write, and between two items of a batch: nothing is written to the new one while it starts, everything arrives later, in order; an agent that appeared and got ready before a "dormant" park.
- Sinks: both decorators pass `input_ready` on.
- Daemon: a scripted terminal program that prints the sign late gets the letter after it, with Enter; one that never prints it gets nothing until a `tools/call` with its token; `initialize` and `/control/*` change nothing.
- Manifest: the key, its refusals, the built-in values; codex has none.
- Real claude (claude lane): a letter sent right at the start is submitted; two letters sent at the start both reach it (one turn or two is written down, not judged: today's drain leaves no gap either). The lane also finds a sign that changed with a version.

## 8. Units

One. Coding, code review `full`, QA = affected set, both lanes, one app scene (a letter to a claude that was just started).

## 9. Decisions

One ADR after the review: the fact `starting` and its two evidences, no clock, the write bound to the incarnation, codex left out. It amends ADR-0116 decision 7, ADR-0579 decisions 3 and 4, ADR-0438 decision 6 (list of host mechanisms), ADR-0104 (immediate injection without a turn signal) and ADR-0231 (what busy means). The write bound to the incarnation goes against the wording of ADR-0089 ("epoch pinning" rejected), ADR-0086 §F5 and ADR-0111 decision 6 ("discard the epoch binding"), not against their reason: they feared loss in a restart, and here the letter goes back to the queue and reaches the new incarnation. The address stays the agent. Comments that say the old rule go with the code: the heads of `working_report.rs` ("advice only") and `busy.rs` ("without asking this gate"), `holds_work` in `transport/mod.rs`, "do not revive `inject_if_epoch`" in `service/types.rs`, the doc of `write_stdin_observed_if_epoch`, and what `send.rs` says about the dormant row and about who rings.

Tracking, not part of this: a letter sent while codex shows a start question can answer it, as today.

## 10. Review record

- Design review passed 2026-12-30, full (Claude and Codex, then a checker), version 8041009e9; its last remarks are worked in.
