# ADR-0550: Creating an agent starts it, and the agent tree groups by PC with agent rows in a message of their own

- Status: Accepted (2026-12-27, basis: Claude's decisions 2026-12-27 on the user's rule that an outside basis is enough (`docs/conventions/ui-rules.md` R39, R40), reported to the user without objection, prompted by the user's 2026-12-25 「에이전트 생성하자 마자 바로 실행되게 하는게 맞지 않나?」 + S79 TRD §6 review passed (full, Claude + Codex, third reviewer) 2026-12-27)
- Related: Amends ADR-0018 (decision 3 tree contents and an agent made in the menu) · Amends ADR-0067 (decision 3 the create item also starts the agent) · Amends ADR-0468 (decision 1 one-flag shape of PeerSubscribe) · ADR-0016 (saved = kept, spawn apart) · ADR-0391 (cross-PC addresses; `agent.list` holds no remote agents) · ADR-0490 (preset of a new agent) · ADR-0546 (row look) · `docs/conventions/ui-rules.md` R39, R40 · `docs/process/S79-chrome-ui/trd.md` (§6, D4) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R15) · `docs/research/ui-behaviour-basis-2026-12-27.md` (§6, §7) · `src/components/agent/AgentList.tsx` · `src/commands/agentCommands.ts` · tracking T-186, T-232, T-299

## Context
"Create agent" in the agent tree's menu only registered the agent; a double click had to start it, because ADR-0018 reserves many agents without running them all. The user asked whether creating should start it (quote in the status line). The tree also showed only this PC's agents: the daemon holds a copy of each linked PC's list, but every path to the app left the rows out, because rows of every PC could exceed the shell's message size and stop the approval questions too.

## Decision
1. **"Create agent" in the menu creates and starts.** The menu has no "create without starting". A refused start marks the created row the same way as a refused double-click start.
2. **Reserving stays possible by command:** `agent.new` registers without starting, and a double click still starts an agent that is not running. The saved-profile model of ADR-0018 is unchanged.
3. **The tree groups by PC:** this PC first, then each listed PC in list order. A PC that is not connected stays, dimmed, with its state and the last list the daemon holds (in memory only). With no other PC listed there is no group row and the tree looks as before.
4. **Remote rows are view only:** no drag, rename, start, stop or open. Their menu holds only what works, copying the mail address.
5. **Agent rows travel in a message of their own.** `PeerSubscribe` gains `agents` (default false). With it the daemon sends a whole snapshot of every listed PC on subscribe and on change, keeps only the newest when several are due, and never queues it ahead of a waiting state message. At most 200 rows per PC, with a count of what was left out.

## Rejected alternatives
- **A menu item "create without starting" beside it (first proposal, T-299)** — no product surveyed has such a button; Vibe Kanban's `createAndStart` and claude-squad's `n` start on creation. Grounds: survey (creation code and documents read, not every menu).
- **Keep register, then double click (ADR-0018)** — the case it served, many agents reserved at once, is served by `agent.new`. Grounds: code.
- **Group by project across PCs (Zed)** — products split on the key; opencode groups by server and VS Code's Agents window puts "This computer" first, which fits rows that can only be viewed. weak (Claude).
- **Hide a PC that is not connected** — opencode, VS Code and Portainer keep an offline host listed with its state. Grounds: survey.
- **Put the rows into the peer state message** — an approval would wait behind a long list, and a message over the shell's size limit would stop the approvals too. Grounds: code.
- **List remote agents in `agent.list`** — already refused by ADR-0391; not reopened.

## Rationale
- `agentClient.spawnAgent` already creates a saved profile and starts it in one call, so creating needs nothing new in the daemon.
- The 200-row bound is an internal value, not measured; it stays far under the 16 MiB frame.

## Consequences / invariants
- Approval questions must never wait for agent rows. New data about other PCs that can grow goes into the rows message, not into the peer state.
- A snapshot replaces the one before it: a PC no longer listed is absent from the next one, and a reconnected shell subscribes again and starts from a snapshot.
- After a daemon restart a PC that has not linked yet has no rows.
- Not decided here: the per-slot PC filter (PRD R15, second half) and folders in the tree (T-232).
- ADR-0067's rule stays: an agent is created in the tree, not from a slot's content menu.
