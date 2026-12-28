# TRD - stopping an agent asks while it works (S92)

**Status:** version 3, 2026-12-29. Reviewed. Stage A: Implemented. Stage B: `trd-terminals.md`; §4 below is its starting point and is replaced by it. Canonical ADR: 0576. Changes ui-rules R42.

What to build comes from the user (README of this folder): ask only while the agent really works; chat first; for terminals "see what others do and handle it"; Stop is not red and keeps its place. No PRD of its own. RS = `docs/research/stop-confirmation-and-working-signal-2026-12-28.md`, RO = `docs/research/osc-7501-through-conpty-2026-12-28.md`.

## 1. Scope

- **In (stage A):** "Stop" in the agent tree and "Stop agent" in a slot's menu, pressed by a person (a click, a key bound to it), on the PC and on the phone. Chat agents.
- **Stage B:** terminal agents, a TRD of its own (§4). Until then a terminal stops without a question, as today.
- **Out:** tray Quit and "Stop daemon" (Quit has its own question, `app.quit`) · deleting (asks already, R42) · cancelling the turn before the kill (T-364) · background work a turn left behind: no harness reports it · a turn state shown in the agent tree.
- **Not asked:** a program (`agent.kill` through `__engramCmd`): one call stops the agent, as today.

## 2. Decisions

- D1. **The daemon checks and stops in one request.** `Kill` gets two optional fields: `unless_working` and `epoch`. With `unless_working`, an agent that works is left alone and the answer is `working` with its epoch; else it is stopped as today. "Stopped" stays the `Ack`; what was not stopped is a new event (`KillHeld`: request, agent, reason `working` or `replaced`, epoch), which the shell passes on and the page client has to settle its promise with. The shell's own `agent_kill` never sends the two fields. The page then asks, and [Stop] sends `Kill` again with that epoch and without `unless_working`.
  - So a slow, broken or busy connection can never stop a working agent unasked: there is no separate read whose failure has to be read as yes or no, and no time limit of ours. A request that fails is reported as a failed stop is today, by the place it was pressed in.
  - Rejected: read the state first, then stop (version 1: a failed or late read, and a race between read and stop) · a field on `AgentInfo` (a push of the whole list at each turn start and end, from the output pump) · the open chat's own `streaming` (exists only while that chat is on screen) · ask always (the user: only while it works).
- D2. **Working**, decided in the agent crate for the live incarnation: its turn runs, or an input waits to be sent and the queue is not stopped by an error (between two queued prompts no turn runs for a moment). The link answers for its own queue, a person's inputs and mail alike, from the acceptance to the response; it is asked before the turn state, so a prompt handed over between the two reads is seen, and one typed after the press does not count.
  - Not working: a launch still pending, an agent still in its handshake with no input waiting (the turn table holds it as in a turn for mail; that hold stays, and the check asks the link through a new default method of `AgentTransport`, as `unconfirmed_inputs` is one; the restart of a link after a cancel counts as a handshake: the old adapter is ending anyway), an agent that gives no turn signal (terminal), one that has ended.
- D3. **The epoch names what the person saw.** The daemon compares it where it picks the session; another incarnation, or a pending launch, is not stopped and the answer is `replaced`. The page then says in the place of the press that the agent was started again and was not stopped. For a request with an epoch, "no such agent" counts as done: the person has what they asked for. The first request carries no epoch: it stops what the row stands for now, as today.
- D4. **A turn that ends while the question is open does not close it.** [Stop] then stops the idle agent, which is what the person asked for. (What other apps do here was not looked up: `unverified`.)
- D5. **Words** (orca, cmux, VS Code: RS §1). Cancel is the default button, as in the app's other questions; the confirm button is not red (R34).

  | | English | Korean |
  |---|---|---|
  | Title | Stop “builder”? | 「builder」 에이전트를 종료할까요? |
  | Body | Its current work and running commands will stop. | 하던 작업과 실행 중인 명령이 중단됩니다. |
  | Box | Do not ask me again | 다시 묻지 않기 |
  | Buttons | Cancel · Stop | 취소 · 종료 |
  | `replaced` line | It was started again meanwhile, so it was not stopped. | 그사이 다시 시작되어 종료하지 않았습니다. |

- D6. **"Do not ask me again"** is the shared box with the id `agent-stop`, fourth in the `confirm.hidden` list (shell registry, `confirmHidden.ts`, help text, their tests). Hidden = the first request goes without `unless_working`.
- D7. **One owner per window.** A module holds "stop this agent as a person" (request, question, second request) and one host in the window's layout draws its question, as `leaveCheck.ts` and its prompt do; the slot command runs outside React, and a pop-out has no tree. The tree and the slot command call it. A second press on the same agent, from either place, while one is under way does nothing. Each place keeps its own failure line. Questions wait for each other and for any other open dialog (one at a time in the app), so a second agent's question never cancels the first. An answer that comes more than a second after the press marks its question as one that came up by itself (ADR-0547 decision 2).
  - A person is told from a program by the registry's `RunContext.human`, the way `slot.close` does it; a key binding counts as a person.

## 3. Stage A in one piece

Agent crate (the check, the epoch), protocol (`Kill` fields and answer, bindings, `PROTOCOL_VERSION`: an old daemon would ignore `unless_working` and stop a working agent, which is the silent malfunction its bump rule names), daemon handler, the shell's relay of the new event, the page client, page module and host, the fourth id, texts, R42, the help text.

Tests: working while a turn runs, between queued prompts and in a cancel hold; not working when idle, halted by an error, pending, in the handshake, terminal, ended · `unless_working` leaves the session untouched · the epoch: same, restarted, pending · the page: asks only on `working`, sends the epoch, a failed request shows a failure and asks nothing, `replaced` has its line, a second press from the other place, two agents' questions one after the other, a question while another dialog is open, a late answer, an agent that ended while the question was open, the hidden id, a program is never asked, a pop-out without a tree. GUI: a chat in a long turn stopped from both places, then an idle one, dark theme, Korean and English.

## 4. Stage B - terminals (hand-over, not designed here)

Measured first, then its own TRD and review. What it starts from:

- **Codex** reports by OSC 7501, unasked, and it passes our ConPTY unchanged (RO §2, §3). A reader in the daemon would bring back the PTY observer that ADR-0217 decision 3 removed with its only user, and inherits the pump rules of ADR-0216 decisions 2 - 4 (no panic, no shared lock, its own carry-over). Its codex choice belongs in `plugin.toml`, as `session_id_source` does.
- **Claude**: its OSC reports need a reply that Windows' ConPTY discards (RO §3), so main leans to hooks, which most agent apps use (RS §4). To measure: whether claude fills an environment variable into a hook's `url`, `Interrupt` on Esc in our console, turns that start without `UserPromptSubmit` (RS §5), a lost report. The hooks are for terminal launches only.
- **To settle there:** the report is advice, not a fact: it can be late behind a slow viewer (ADR-0562) and a child process can send one (inherited token, shared console). What a wrong one costs is a question too many or, as today, none. Where the state is kept so that mail neither waits on it nor gets a doorbell or a stale-turn warning from it (ADR-0113, ADR-0127, ADR-0475).

## 5. Risks

- A turn whose end is lost makes an idle agent ask at each press; [Stop] still works. Accepted.
- With the inbound lane full, `Kill` overtakes a prompt sent just before it (ADR-0206), finds the agent idle and stops it unasked. Accepted: it is the only handle under that pressure.

## 6. Left to the user

Nothing blocks. Reported at the end: the words of D5, and that terminals do not ask until stage B.

## Review record

Passed 2026-12-29 · full, Claude + Codex on version 1 (both FIX), Claude on version 2 (PASS); version 3 takes its recommendations in. The re-review had one family only (user setting).
