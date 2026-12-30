# ADR-0497: Launch-block window shows run one at a time per agent; a reuse answers only for a window still open

- Status: Accepted (2026-12-11, basis: user decision on option (b) — S25 step 12a item (6) review; the rest decided by main during the rework) · partly replaced by ADR-0591 (decision 4, the NoWindow close waits for running edits)
- Related: ADR-0447 · ADR-0302 · ADR-0446 · ADR-0348 · Amended by ADR-0591 (decision 4, the NoWindow close waits for running edits)

## Context
S25 step 12a item (6) built the launch-block window: the shell keeps the block reasons of a person's refused launch, and `LaunchBlocks::show` (bus verb `agentPresets.showBlocked`, webview invoke `show_launch_blocked`) opens at most one block window per agent or reuses it. Requests for the same agent could run concurrently. Three review rounds in a row (cross-family reviewer, rounds 2–4) each found new instances of one pattern — concurrent show / close / build / refusal interleavings: a waiter answering `Reused` after the window was closed, a show that started with no window overwriting a newer window's list, a retry reopening with superseded reasons, a `Reused` reply disagreeing with the panel, a fresh refusal dropped because its mark was taken before the command was sent. The pattern was raised to the user as options (a) keep closing each instance, (b) serialize the requests of one agent, (c) leave as is, with (b) recommended; the user answered 「ㅇㅇ 쭉 진행하고, 핸드오프가 이득이 될때 핸드오프 하면 될듯.」 (gist: agree with the recommended (b) and continue).

## Decision
1. **One show at a time per agent.** `LaunchBlocks::show` holds a per-agent async lock for the whole request — from reading whether the agent's window is open, through the held-reasons / dry-run read and the attachments read, to opening or reusing the window. Requests for different agents run side by side. The concurrent-build waiter machinery (build-outcome channel, wait loop, "window the request started with" checks) is removed.
2. **`Reused` only for a window still open.** The reuse awaits a main-thread check (`BlockWindowHost::raise` returns whether it raised) that the OS window exists and the ledger still holds its label; × · Esc (`close_launch_blocked`, a sync command) and the `Destroyed` arm run on the same thread. If the window is gone, the same show forgets the entry and opens a fresh window, answering `Opened`. Callers of `show` must not run on the main thread or block it on a show.
3. **The screen-launch refusal mark is taken when the command is handed to the connection** (`DaemonClient::send_command_on_sent` — after any wait for the connection to open, right before the transport queues it), not before that wait. A running clear seen after the mark still drops that launch's refusal.
4. **A `NoWindow` answer closes the agent's open block window** (blocked agent with no library preset attached). A `NotBlocked` answer keeps emptying the open window's list.

## Rejected alternatives
- (a) Keep closing each race instance — every fix round produced new instances of the same pattern (three consecutive cross-family review rounds; grounds: review). Rejected by the user's choice of (b).
- (c) Leave the races as they are — callers could get `Reused` for no window or a panel with superseded reasons (review findings with code paths; grounds: review). Rejected by the user's choice of (b).
- Fire-and-forget raise for a reuse (the earlier shape) — a close between the ledger read and the posted raise answered `Reused` with no window (cross-family review, round 4; grounds: review, code).
- Mark at the socket write instead of at the hand-over to the connection — needs a hook inside the transport supervisor (`crates/engram-dashboard-transport`), a reusable crate that knows nothing of launches; the remaining push-to-write gap was judged not normal use by the cross-family reviewer on a follow-up and by the lead reviewer (grounds: review, code).
- On `NoWindow`, empty the open window's list — the window then says "Nothing blocks this launch now." while the agent is still blocked (lead review; grounds: review).
- On `NoWindow`, keep the open window's old rows — PRD R61 · SD20 (user decision) says no block window for an agent with no library preset (grounds: code/spec).

## Rationale
Serializing removes the whole interleaving class instead of one instance per round: after the rework the cross-family reviewer marked the round-4 instances M2, the superseded-reasons retry and the reply/panel disagreement fixed, and the lead reviewer passed the change. Two remaining cross-family findings (a queued show passing the no-UI check before its turn while "Close windows" completes; a reuse raise landing between the "Close windows" job and the posted destruction) need an exact timing coincidence with "Close windows"; the user decided they are not must for this change (2026-12-11, 「ㅇㅇ 고친뒤에 쭉 이어서 해.」 after main's proposal to treat them as not must). QA: shell suites green; mutation on the send-time mark comparison and the fresh-label path both caught; live run — two concurrent bus shows gave one `Opened` and one `Reused` 3/3, × or Esc followed at once by a bus show gave `Opened` with a new label, `NoWindow` closed the open window.

## Consequences / invariants
- `LaunchBlocks::show` (`src-tauri/src/launch_block.rs`) is the only writer of an agent's block-window entry and list; × · Esc and `Destroyed` only remove entries. A new writer must take the agent's turn.
- No caller of `show` may run on the main thread or `block_on` it there — the reuse awaits a closure posted to the main thread (`commands::launch_block::TauriBlockWindows::raise`) and would deadlock.
- `BlockWindowHost::raise` answering `false` means nothing was raised (gone, or the event loop ended).
- The per-agent turn map is never pruned (one small entry per distinct id asked about).
- Known gaps left open: a show queued behind another for the same agent does not re-check the UI after taking its turn on the `NotBlocked` / `NoWindow` paths; a reuse raise posted just before "Close windows" destroys the webviews can answer `Reused`; the refusal mark precedes the socket write by the transport queue wait.
