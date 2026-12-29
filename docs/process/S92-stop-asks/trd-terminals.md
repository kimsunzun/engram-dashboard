# TRD - Stop asks for terminal agents too (S92, stage B)

**Status:** version 3, 2026-12-29. Reviewed, not built. Canonical ADR: 0579.

Parent: `trd.md` (stage A, implemented: the question, `Kill` with `unless_working`). This stage only gives the daemon the missing fact: does this terminal agent work? RO = `docs/research/osc-7501-through-conpty-2026-12-28.md`, RH = `docs/research/claude-http-hooks-in-a-terminal-2026-12-29.md`, RS = `docs/research/stop-confirmation-and-working-signal-2026-12-28.md`.

## 1. Scope

- **In:** claude and codex in terminal mode. The question, its words and its places stay as built.
- **Out:** a plain shell (no signal; a child count misleads) · a working mark in the agent tree · mail using the state · work a turn leaves in the background.

## 2. Decisions

- D1. **The report is advice.** It decides only whether Stop asks. A wrong "working" costs one question, a wrong "idle" the stop without a question that terminals have today. No report = not working.
- D2. **One reader in the daemon, on the PTY output,** for both CLIs: it finds OSC sequences and hands each complete one to the rule the program's plugin names. Nothing is added to a launch and nothing is sent to the CLI.
  - **Codex: OSC 7501.** Sent unasked, and ConPTY passes it unchanged (RO §2, §3). The record without an id counts: `working`, `blocked` = working; `idle`, `done`, `error`, `clear` = not. Records with an id and unknown keys are ignored.
  - **Claude: the first character of the title** (OSC 0 or 2). One of the listed signs = working; anything else = not. Listed: U+25D0 - U+25D3 (`◐`, `◑` seen on 2.1.354, RH; all four in herdr's rule) and U+2800 - U+28FF (braille, up to 2.1.227, herdr's `claude.toml` at `fc0f99a5c`), each followed by a space. Seen in every case: a prompt, a tool, Esc, an error, a queued prompt, a turn after a background shell. While a question waits for the person the title says idle, so Stop does not ask.
- D3. **The rule is named in `plugin.toml`,** as `session_id_source` is: a mechanism of the host (`osc7501`, or `title-sign` with its signs) and the vendor's parameters (character ranges for the signs). It is an optional key of `[agent_harnesses.terminal]`; absent = no reader. It is checked when the manifest is read: an empty or unordered range is refused. The host code knows no vendor (ADR-0004); a CLI that changes its signs needs a changed line in the plugin.
- D4. **The state is one flag of the running session's PTY transport.** The pump writes it, `AgentTransport::holds_work` answers with it, and the stop check already asks that. It goes with the session, so an agent that ended or was started again begins empty. The turn table is not touched: mail, its doorbell and its stale-turn warning see nothing.
- D5. **Pump rules** (ADR-0216 decisions 2 - 4): the reader never panics, blocks or takes a lock; it carries a sequence over from one read to the next, takes both terminators and drops one over 4096 bytes (the limit of OSC 7501; a title is far shorter). After a dropped or broken one it finds the next, in the same read too. It only looks: the terminal gets every byte as before. What a sequence says is not logged.

## 3. Rejected alternatives

- **Type `/exit` instead of asking and killing** (user, 2026-12-29): an open question takes it as its answer, a draft is mixed in, claude opens a dialog of its own while it works, codex quits without a question; one app of 15 does it, unattended only (`docs/research/ending-a-terminal-agent-2026-12-29.md`).
- **Claude's http hooks** (version 1): measured and working (RH), but they miss a turn that starts from a queued prompt or an ended background shell, cost a request per tool call, print an error line in the person's terminal when a post fails, and need a route, a contract field and a hook layer. Kept in reserve: they are documented, the signs are not.
- **Claude's own OSC 7501:** starts only after a reply that ConPTY discards; an early re-encoded one rests on timing (RO §3).
- **A newer `conpty.dll`** shipped with the app: a new dependency for one question.
- **The words on the screen:** they change with each version (RS §4).
- **The title for codex too:** it declares its state by a protocol made for it.

## 4. One piece

The reader, the two rules, the manifest key, the flag. The comments that say a terminal never works or that no PTY observer may come back (`transport/mod.rs`, `manager/stop.rs`), the text of `holds_work` and the pump's list of what it captures (`pty.rs`) change with it.

Tests: the reader split at every byte, inside a character too, both terminators, over-long and broken ones followed by a good one in the same read and in the next, two sequences in one read, the output unchanged byte for byte; each rule in each state; an unknown sign and no title at all; a flag that ends with its session; Stop on a terminal in each state; mail unchanged by it. GUI: a real codex and a real claude terminal in a long command, idle, after Esc, with a queued prompt, after `/exit`, after `/clear`, resumed, and in its first seconds. One real-CLI test each in the claude and the codex lane: a turn shows a listed sign or state, idle does not. The lanes run when a CLI's version changes, so a changed sign shows there.

## 5. Risks

- A claude version with other signs: it never works for us, so no question, as today. The lane test of §4 finds it.
- A person who switches claude's title off, or a program inside the terminal that sets a title of its own: as above, or a question too many until the next title.
- A slow viewer holds the pump (ADR-0562), so a report can come late. Accepted by D1.

## 6. Left to the user

Nothing blocks. To be told: while a claude terminal waits for the person's answer to a question, Stop does not ask, because its title says idle; chat and codex ask there.

## Review record

Passed 2026-12-29 · full: version 1 by Claude (PASS) and Codex (FIX, all three on the hooks that are gone), version 2 by Claude (PASS); version 3 takes its recommendations in. The re-review had one family only (user setting).
