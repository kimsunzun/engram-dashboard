# ADR-0590: Mail waits until claude's terminal says that it takes input

- Status: Accepted (2026-12-30, basis: that the letter waits like one for a sleeping or busy agent, without a time limit, was settled with the user on 2026-12-29 (tracking T-28; no quote kept); the mechanism is Claude's, design reviewed by Claude and Codex 2026-12-30)
- Related: Amends ADR-0116 (decision 7 for a terminal that is still starting) · Amends ADR-0579 (decision 3 and decision 4 for a second sign that says the program takes input) · Amends ADR-0104 (decision 3 for a terminal that is still starting) · Amends ADR-0231 (decision 7 with one more reason for mail to wait) · Amends ADR-0111 (decision 6 for the single write, not for the address) · Amends ADR-0438 (decision 6 list of host mechanisms) · TODO other related · ADR-0004 (vendor knowledge) · ADR-0086 §F5 and ADR-0089 (epoch pinning, see decision 4) · ADR-0216 (rules of an output reader) · `docs/process/S101-letter-before-ready/trd.md` · `docs/research/claude-ready-for-a-letter-2026-12-29.md`

## Context
A letter to a terminal agent is text and, 500 ms later, Enter. While claude starts, both reach it in one read and the Enter counts as pasted text: the letter stands in the input box and the sender is told that it was delivered (0 of 4 submitted). Terminals had no idle gate, because they give no turn events. Since ADR-0579 the daemon reads claude's window title, and the first title that starts with `✳ ` says that claude takes input (7 of 7 submitted).

## Decision
1. **`starting` is a fact of the incarnation, beside its turn facts.** It stands from before the session is visible to mail until the program says that it takes input, once per incarnation. A letter that meets it waits in the queue as for a sleeping or busy agent.
2. **No clock ends it.** With a start question open the Enter of a letter answers the question; at claude's trust question that is "No, exit".
3. **Two evidences end it:** a sign at the start of the window title, listed in `plugin.toml` (`input_ready`; claude: `✳` and its working signs), and a `tools/call` of the agent on our MCP server with that incarnation's token. Not `initialize`, not `/control/*`: those need no turn.
4. **A letter is written only to the incarnation the gate was asked about.** Another one refuses it, nothing is written, the letter goes back in order and is tried again with a new roster. ADR-0089 and ADR-0111 decision 6 rejected binding a letter to an incarnation because a restart would lose it; here only the single write is bound, and the letter still belongs to the agent.
5. **For a recipient without turn events the gate asks this one fact and nothing else.**
6. **Codex has no such key.** It keeps what it gets before it is ready and submits it (4 of 4).

## Rejected alternatives
- **Write after a time limit** — can end claude (decision 2). Grounds: measured.
- **Hold the start as "in a turn", as the handshake of a chat agent** — that hold ends after 30 minutes, which is a clock, and Stop would have to tell the two apart. Grounds: code.
- **`?2004h` or the drawn input box as the sign** — both come while the trust question is open. Grounds: measured.
- **A person's Enter as the sign** — it can answer the first of two start questions. Grounds: code of the start dialogs seen, weak
- **Set the title variable or the mark's plugin in the launch ourselves** — overrides what the person chose; the variable also stops a model request. Grounds: vendor documentation.
- **The same gate for codex, on its first idle report** — it reports idle under its sandbox setup screen, so a held letter would land there; versions before 0.163 report nothing and would get no mail at all. Grounds: measured, source.

## Rationale
- The sign, the start questions, the settings that switch the sign off and codex were measured on claude 2.1.354 and codex 0.180.0; tables in the research report.

## Consequences / invariants
- ★The fact is written before the bell rings, and the drain reads it under the mail lock★: otherwise a letter stays behind without a bell.
- ★Ending the fact never makes an entry★: a late sign of an ended incarnation would leave one that nobody removes.
- **Known limit, decision pending (user):** a person who switched claude's title or its mark off gets letters into that terminal only after the agent has used an Engram tool once. Before this decision those that came after the start arrived.
- A claude version with other signs has the same effect until a line in the plugin changes; the claude lane has a test for it.
- A letter that arrives while codex shows a start question can still answer it.
