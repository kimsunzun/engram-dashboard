# TRD - Stop asks for terminal agents too (S92, stage B)

**Status:** version 1, 2026-12-29. Not reviewed. Canonical ADR: written after the review (extends ADR-0576 decision 4; brings back the PTY observer ADR-0217 decision 3 removed).

Parent: `trd.md` (stage A, implemented: the question, `Kill` with `unless_working`). This stage only gives the daemon the missing fact: does this terminal agent work? RO = `docs/research/osc-7501-through-conpty-2026-12-28.md`, RH = `docs/research/claude-http-hooks-in-a-terminal-2026-12-29.md`.

## 1. Scope

- **In:** claude and codex in terminal mode. The question, its words and its places stay as built.
- **Out:** a plain shell (no signal; a child count misleads) · a working mark in the agent tree · mail using the state · work a turn leaves in the background.

## 2. Decisions

- D1. **The report is advice.** It decides only whether Stop asks. A wrong "working" costs one question, a wrong "idle" the stop without a question that terminals have today. No report = not working.
- D2. **The state lives in the PTY transport of the running session** and answers `AgentTransport::holds_work`, which the stop check already asks. It is one flag shared by the pump and the manager, set without a lock, and gone with the session, so an ended or restarted agent starts empty. The turn table is not touched: mail, its doorbell and its stale-turn warning see nothing.
- D3. **Codex: a reader of OSC 7501 on the pump.** Codex sends it unasked and ConPTY passes it unchanged (RO §2, §3).
  - The root record counts: `working` and `blocked` = working; `idle`, `done`, `error`, `clear` = not. Records with an id are ignored, and so are unknown keys. Text fields are never read or logged.
  - Pump rules from ADR-0216 decisions 2 - 4: it never panics or blocks, carries a sequence over from one read to the next, takes both terminators, and drops one longer than 4096 bytes (the protocol's limit).
  - Switched on per program in `plugin.toml`, as `session_id_source` is; the reader itself is host code and knows no vendor (ADR-0004).
- D4. **Claude: http hooks in the `--settings` file of a terminal launch.** Its own OSC reports would need a reply that ConPTY discards (RO §3).
  - Working: `UserPromptSubmit`, `PreToolUse`. Not: `Stop`, `StopFailure`, `Interrupt`, `SessionEnd`. `PreToolUse` is there for turns that start without a prompt event (RH); it costs one local request per tool call.
  - The host hands the plugin a base address with the launch (a new optional field of the plugin contract; none for a chat launch or without a control server). The plugin writes `<base>/working` and `<base>/idle` into its hooks, so the daemon learns no claude event name. The address has to be literal: claude fills no variable into a url (RH). The token stays in the environment and is named in a header; the plugin never sees it (ADR-0438).
  - The layer is added to the person's and the presets' hooks, never instead of them. Timeout 2 s (`unverified`: our own value; claude's defaults are 30 s and 600 s, far too long to hold a turn for advice). The route answers before any work, so only a hung daemon meets it.
- D5. **The route** `POST /control/status/working|idle` takes the agent from the token (id and epoch), sets the flag of that incarnation's terminal, and answers an empty 200 whatever it did. It carries no identity and changes nothing else (ADR-0216). A chat agent's post is ignored. A child that inherits the token can post too: accepted by D1.
- D6. **A queued prompt.** A `Stop` sets idle although a queued prompt may follow as a turn of its own; the next `PreToolUse` sets working again. The gap (1.3 s measured, or the whole turn when it uses no tool) is accepted by D1: keeping "working" instead would leave an idle agent asking for good.

## 3. Pieces

1. The flag, `holds_work` of the PTY transport, the OSC reader and codex's switch.
2. The contract field, the route and claude's hook layer.

Tests: the reader split at every byte, both terminators, over-long, records with ids, garbage; a flag that ends with its session; Stop on a terminal in each state, and mail unchanged by it; the hook layer beside hooks of the person and of a preset, none for chat, none without a control server; the route with a good, an old and no token, and for a chat agent. GUI: a real codex and a real claude terminal in a long command, idle, after Esc, after `/exit`; nothing new to see in the terminal.

## 4. Risks

- A slow viewer holds the pump (ADR-0562), so a codex report can come late. Accepted by D1.
- A claude version that changes hook names or refuses http hooks: no report, so no question, as today. `Interrupt` needs 2.1.335; before it, Esc leaves "working" until the next end.
- A managed policy may switch hooks off: as above.

## 5. Left to the user

Nothing blocks.

## Review record

None yet.
