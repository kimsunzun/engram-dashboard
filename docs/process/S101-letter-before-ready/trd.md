# TRD — a letter waits until the terminal agent takes input

- Status: v1, 2026-12-30 · Canonical ADRs: ADR-0579 (the reader), ADR-0104 · ADR-0113 · ADR-0231 (when mail waits), ADR-0116 decision 7 (terminals have no idle gate)
- Tracking: T-28 · Measured: `docs/research/claude-ready-for-a-letter-2026-12-29.md`

## 1. What and why

A letter to a terminal agent is written as text and, 500 ms later, Enter. While claude still starts, both reach it in one read and the Enter counts as pasted text: the letter stands in the input box, the sender is told `delivered` (0 of 4 submitted). At the first window title that starts with `✳ ` a letter is submitted (7 of 7). Codex submits a letter written at its start (4 of 4), but if it shows a question then, the letter's Enter answers it: "Trust and continue", "Update now". At its first idle report a letter is submitted too (4 of 4).

Settled before this document:
- The letter waits as one for a sleeping or busy agent does: `pending` to the sender, delivered by itself, expired after 24 h (existing way, shown to the user 2026-12-29).
- No time limit after which it is written anyway: with the trust question open its Enter takes "No, exit" and ends claude (measured).

Not in scope: what a person types, first prompts passed at launch, chat agents (their handshake already holds mail), a terminal that shows a question later on.

## 2. Boundaries

| Part | Change |
|---|---|
| `plugin.toml`, terminal section | new optional key `input_ready`: which report of the output says that the program takes input. The same two kinds as `working_report`, with their own values. An optional `off_env` names a variable that switches the report off. Absent key = the program counts as ready from its start, as today |
| agent `mechanisms/working_report` | one reader of the output asks up to two rules: "works" (as today) and "takes input". The first hit of the second ends its part |
| agent `TurnObservations` | one more fact per incarnation: `starting` |
| agent `OutputCore`, `StatusSink` | a verb that clears `starting` and then rings a new doorbell `input_ready` |
| messaging `TurnFact`, `BusyReason` | `starting`; a new reason `Starting` with its hint |
| daemon `messaging_host` | reads the fact, relays the doorbell to the existing flush channel |

No new file format, wire message, command or screen. `plugin.toml` is read strictly, so host and plugin change together (they ship together).

## 3. The fact

- `starting` is a fact of its own, not "in a turn". The handshake of a chat agent is held as a turn, but that hold ends by itself after 30 minutes (`BUSY_MAX_TURN`), and Stop would have to be told apart from it. Mail to a starting terminal must not go out by a clock.
- It is set where the incarnation takes its place in the table, before the session is visible to mail, and only when the launch has an `input_ready` rule that applies (section 6).
- It is cleared once, by the pump, when the rule first hits; never set again in that incarnation: `✳ ` also shows later while a question waits for the person, and says nothing then.
- The program ends first: `finish` removes the entry as today. The letters stay parked and the next start is an appearance.

## 4. Order

The pump writes the fact, then rings. The drain reads the fact under the mail lock, in the span in which it puts the letter back. So either the drain sees "ready", or the letter is in the queue before the bell's drain looks. ★The fact is asked at that moment, not taken from the roster snapshot of the send★: a snapshot older than the bell would leave the letter without another bell.

The appearance flush of a new incarnation comes while it is `starting`: it finds the gate closed and puts the letters back.

## 5. The gate

- `gate_busy_reason` does not ask the gate for a recipient without turn signals (ADR-0116 decision 7). It now asks one thing for them: `starting`. Turn, waiting list and halt stay out for them.
- `Starting` has no time limit, like the waiting list and the halt.
- Hint to the sender: the agent is still starting, or shows a question at its start that a person has to answer; queued; delivered when it takes input; nobody is notified if it expires first (24 h).
- `turn_fact` of an incarnation without an entry stays `None` = not busy.

## 6. When the sign never comes

The rules in `plugin.toml`:

- claude: `title-sign` with `✳` **and** the characters of `working_report`. A claude that works has passed its start; so a version that changes only the ready sign costs the letters until the first turn, not for good. Measured: the working sign never comes before the first `✳ `, and neither comes while a start question is open.
- codex: `osc7501`; for this question a report without an id that says `idle`, `done` or `working`. `blocked`, `error` and `clear` do not count.

Cases without a sign:

| Case | What happens |
|---|---|
| a start question is open | the letter waits; the person answers; the sign comes; the letter goes |
| `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` is set in the environment the program gets | `off_env`: the rule does not apply, letters go at once as today |
| the same variable, or the mark's plugin switched off, in claude's own settings files | the host cannot see it. **Known limit**: letters to that terminal wait and expire after 24 h; the hint tells the sender, and one log line says so when a letter is put back |
| a version with other signs | as the row above, until the lane test finds it; the cure is a line in the plugin |

Rejected: a time limit (settled); writing the variable or the plugin setting into the launch ourselves (overrides what the person chose, and the variable also stops a model request they may not want); reading claude's settings files (several places with an order of their own, vendor knowledge that moves); taking a person's Enter as the sign (it can answer the first of two start questions).

## 7. Codex

The key is set for codex too. It costs a letter about 2 s after a start and keeps it from answering codex's start questions. Known limit: the Windows sandbox setup reports idle while it is open (2 of 2), so a letter can still answer it, as today.

## 8. Tests

- Reader: the two rules side by side, a sign cut over two reads, only the first hit counts, no rule = ready from the start.
- Table and core: set before publication, cleared once, the bell after the write, nothing after `finish`, a late hit of an old incarnation does not touch the new one.
- Kernel: a letter to a starting terminal is `pending` with the `Starting` hint; the bell delivers it once, oldest first; no delivery by the 30-minute sweep; a terminal without the fact gets its letter at once; a ready one is not gated by turn facts.
- Order: the bell between the park and the drain, and between the snapshot and the park.
- Daemon: a scripted terminal program that prints the sign late gets the letter after it, with Enter, and starts "its turn"; one that never prints it gets nothing.
- Manifest: the key, its refusals, the built-in values.
- Real claude (claude lane): a letter sent at the start is submitted. The lane is also what finds a sign that changed with a version.

## 9. Units

One: the parts lean on each other and the change is small. Coding, code review `full`, QA = affected set, both lanes, one app scene (a letter to a claude that was just started).

## 10. Decisions

ADR to write after the review: the fact `starting`, its two rules (no clock, asked live), the plugin key.

## 11. Review record
