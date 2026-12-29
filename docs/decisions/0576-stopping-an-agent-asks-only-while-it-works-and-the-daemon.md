# ADR-0576: Stopping an agent asks only while it works, and the daemon checks and stops in one request

- Status: Accepted (2026-12-29, basis: user decisions 2026-12-28 on when to ask; how it is checked is Claude's, S92 TRD reviewed by Claude and Codex 2026-12-29) · partly replaced by ADR-0579 (decision 4 terminals do not ask yet)
- Related: ADR-0001 (kill order) · ADR-0004 (vendor knowledge) · ADR-0113, ADR-0231 (turn facts, the halt after an error) · ADR-0206 (Kill under a full lane) · ADR-0245 (no interrupt for terminals) · ADR-0493, ADR-0513 (confirm dialog, hidden confirmations) · ADR-0547 (a question that comes up by itself) · `docs/process/S92-stop-asks/trd.md` · `docs/research/stop-confirmation-and-working-signal-2026-12-28.md` · `docs/conventions/ui-rules.md` R34, R42 · Amended by ADR-0579 (decision 4 terminals do not ask yet)

## Context
"Stop" ends the agent's whole process at once: the running turn, its subagents and the commands it started. The user wants a question first, but only when something is lost (「실제 작업중일때만 물어봐야되는거잖아」), and no red on it, because a stopped agent can be started again. The app did not know whether an agent works: the daemon holds the turn state for mail, the pages do not get it.

## Decision
1. **A person's Stop asks while the agent works, else it stops at once.** Working = a turn runs, or an input waits to be sent and the queue is not stopped by an error. A pending launch, a first handshake, an idle agent and one that gives no turn signal do not count. (User for the rule; Claude for the edges.)
2. **The daemon checks and stops in one request** (Claude): `Kill` with `unless_working` leaves a working agent alone and says so; the page then asks and sends `Kill` with the epoch the question was about. Another incarnation is not stopped.
3. **A program is not asked** (Claude): one `agent.kill` stops the agent, as before.
4. **Terminals do not ask yet.** Their CLIs report their state by other ways that are measured first (stage B of the TRD). Until then an unknown state asks nothing.
5. **"Do not ask me again"** is offered, with the id `agent-stop`; the confirm button is not red. Deleting keeps asking every time.

## Rejected alternatives
- **Ask every time** - an idle agent loses nothing. Rejected directly by the user.
- **The page reads the state, then stops** - a failed or late read has to count as yes or no, and one of them stops a working agent unasked; the agent can also change between the two. Grounds: code, both reviewers.
- **A turn state on `AgentInfo`** - the whole list would be pushed at each turn start and end, from the output pump. Grounds: code.
- **The open chat's own state** - it exists only while that chat is on screen. Grounds: code.
- **Remove the Stop button** - offered by the user as a last resort; not needed.

## Rationale
- cmux asks when the agent is in mid-turn, orca when it finds running work, VS Code only while a session is in progress; ending a mere turn is asked by none (research report, §1 and §2).

## Consequences / invariants
- A new way for a person to stop an agent goes through the page's one stop function, or it stops without asking.
- An old daemon would ignore `unless_working` and stop a working agent: the protocol version is raised with it.
- The turn state stays what mail needs (in a turn during the handshake); the check asks the link itself what it holds (a person's inputs and mail) and whether it is in a handshake. The user-input list and the error mark of the turn table are not enough for it: mail is not on the list, and the mark outlives the link's halt.
- A turn whose end is lost makes an idle agent ask at each press. Accepted. With the inbound lane full, `Kill` can overtake a prompt sent just before it and stop the agent unasked. Accepted.
