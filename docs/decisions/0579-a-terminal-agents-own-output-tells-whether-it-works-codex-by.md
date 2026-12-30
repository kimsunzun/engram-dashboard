# ADR-0579: A terminal agent's own output tells whether it works: codex by OSC 7501, claude by the sign in its title

- Status: Accepted (2026-12-29, basis: the user left the way to Claude, 「터미널은 음.. 다른데는 어떻게 했는지보고 처리해」; S92 terminals TRD reviewed by Claude and Codex 2026-12-29) · partly replaced by ADR-0590 (decision 3 and decision 4 for a second sign that says the program takes input)
- Related: Amends ADR-0576 (decision 4 terminals do not ask yet) · Amends ADR-0217 (decision 3 removal of the PTY observer seam) · Amends ADR-0438 (decision 6 list of host mechanisms) · ADR-0004 (vendor knowledge) · ADR-0216 (pump rules of an output reader) · ADR-0562 (the pump waits for a slow viewer) · `docs/process/S92-stop-asks/trd-terminals.md` · `docs/research/osc-7501-through-conpty-2026-12-28.md` · `docs/research/claude-http-hooks-in-a-terminal-2026-12-29.md` · Amended by ADR-0590 (decision 3 and decision 4 for a second sign that says the program takes input)

## Context
Stop asks a question while a chat agent works (ADR-0576). A terminal agent gives the daemon no turn events, so it stops without one. Codex reports its state in its output by itself; claude does so only after a reply that Windows' ConPTY discards. Claude's hooks were measured and work, but they miss turns that start without a prompt. The same recordings showed that claude's title says working and idle in every case.

## Decision
1. **One reader on the PTY output, in the daemon, for both.** Codex: the OSC 7501 record without an id, `working` and `blocked` count as working. Claude: a listed sign followed by a space at the start of the title counts as working, any other title does not.
2. **The rule and its signs stand in `plugin.toml`,** an optional key of the terminal section. The host has the mechanism and knows no vendor.
3. **The state is a flag of the running session's PTY transport,** answered by `holds_work`. Mail and the turn table see nothing of it.
4. **It is advice for one question.** No report, an unknown sign or a late report means no question, as before.

## Rejected alternatives
- **Type `/exit` instead of asking and killing** (asked by the user) - it can answer an open question, join a draft or open claude's own dialog, and codex quits on it without a question. Grounds: measured, survey (`docs/research/ending-a-terminal-agent-2026-12-29.md`).
- **Claude's http hooks** - no start event for a turn from a queued prompt or after a background shell, a request per tool call, an error line in the person's terminal when a post fails, and a route, a contract field and a hook layer to build. Grounds: measured. Kept in reserve, because hooks are documented and the signs are not.
- **Answer claude's OSC 7501 probe early, re-encoded** - rests on undocumented timing. Grounds: measured.
- **Ship a newer `conpty.dll`** - a new dependency for one question. weak
- **Read the words on the screen** - they change with each version. Grounds: survey.

## Rationale
- Titles in the raw output of claude 2.1.354 for a prompt, a tool, Esc, an error, a queued prompt and a turn after a background shell; herdr matches the same signs, and braille for versions up to 2.1.227.

## Consequences / invariants
- The reader runs on the pump: it never panics, blocks or locks, and the terminal gets every byte unchanged.
- A new claude version can change its signs without a word. A real-claude lane test holds them; the cure is a line in the plugin.
- While claude waits for the person's answer to a question its title says idle, so Stop does not ask there. Chat and codex do.
