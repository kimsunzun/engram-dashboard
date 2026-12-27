# ADR-0553: What a phone may not do is one table in the daemon, and commands, answers and questions stay with the PC app

- Status: Accepted (2026-12-27, basis: user decision 2026-12-27 (registering and approving on the PC only) + the network commands, names, answers and questions are the main session's judgment, reviewed deep by two model families)
- Related: ADR-0552 · ADR-0150 (registry of command owners) · ADR-0307 (every feature has an LLM path) · ADR-0394 (who approves trust changes) · ADR-0451 (stopping the daemon) · ADR-0096 · `docs/process/S75-mobile-client/trd-phone-link.md` section 4 · Amends ADR-0154 (decision on the seat fields)

## Context

Over its link a phone speaks the PC app's protocol. Every place that knew "a shell" took it for the person at the PC: it passed every trust command, took the names of the PC app's commands (the last shell to register wins, and takes them away when it leaves), and counted as "the app is there" for approval questions.

## Decision

1. **The connection's origin (this PC's app, or a phone with its admission) goes with every frame and every command** up to the body; in the command runner it is a caller kind of its own.
2. **One table classifies every frame and every declared command by its full name** as allowed, answered without effect, or refused for a phone. What is not classified is refused, and a test fails.
3. **Refused:** stopping the daemon · registering phones (`phone.add`, `rename`, `remove`, `ignore`, `setAccess`) · approving PCs (`peer.add`, `approve`, `deny`) · `peer.setNetwork` and `peer.regenerateKey` · answers to delegated commands, the envelope format, the input lease, and names another shell owns.
4. **Answered without effect:** registering command names, the dialog language, terminal sizes. A phone's state subscription works but does not count for approval questions, and a phone never sees the open questions.
5. **Agents and phones:** an agent may list and remove phones and switch access off. Adding, renaming, ignoring and switching access on are for a person; an agent asking is refused, not turned into a question.

## Rejected alternatives

- **Checking on the phone** - a changed app would pass. Grounds: code.
- **Letting a phone register its command names** - agents' `tab.*` and `settings.*` would act on the phone, and disappear with it. Grounds: code (`Roster::register`).
- **Refusing the registration instead of answering it** - the shell shows a box for a refused registration on every connect. Grounds: code.
- **An approval question when an agent wants to add a phone** - one click would give full control of the PC to a key the agent chose. Grounds: weak (judgment).
- **Letting agents rename phones** - swapping two names makes the user remove the wrong one. Grounds: weak (scenario).

## Rationale

- User 2026-12-27, asked whether registering phones and approving PCs should happen on the PC only: 「ㅇㅇ 맞긴한데」.
- `peer.setNetwork` and `peer.regenerateKey` are our addition: from a phone they cut the phone off or open the PC. Shown to the user in the report.

## Consequences / invariants

- **Exceptions to ADR-0307:** agents do not move a phone's screen; agents cannot add, rename or let in phones. Listed in `docs/conventions/llm-command-conventions.md`.
- **Invariant:** a new frame or command is classified in the same change that adds it.
- The table binds what comes over the phone's link, not programs the phone starts (ADR-0552).
