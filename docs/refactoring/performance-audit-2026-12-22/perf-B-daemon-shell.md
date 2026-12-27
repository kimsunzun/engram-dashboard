# Performance audit B: daemon and shell control side

Read-only. Nothing was built, run or measured. Line numbers = working tree on 2026-12-22 (branch v0.5.0/fix/approval-failure-box).
"Proven by code" = the work and its frequency follow from the code. No item states a time that was measured in this audit.

Abbreviations: agent = crates/engram-dashboard-agent/src, daemon = crates/engram-dashboard-daemon/src, shell = src-tauri/src.

## Brief fact that no longer matches the code

Known item (a) is out of date. Agent starts no longer hold the connection lane.
- daemon/connection_core.rs:246-256: Spawn, SpawnProfile, SpawnByCwd and RefreshUsageLimits are DispatchOrder::Detached.
- daemon/agent_conn.rs:307-325 runs them in their own task. Reading and dispatch are separate tasks (daemon/link/server.rs). Decision = ADR-0206.
- docs/refactoring/README.md:28 still lists the old state.
- What still holds the lane is in B2 and B3.

## Findings, ranked by frequency x cost

### B1. Every terminal-mode agent polls its child process every 50 ms, for its whole life
- Where: agent/transport/pty.rs:263-287 (thread engram-pty-watcher; sleep at :284).
- What: a thread per PTY agent locks the child mutex, calls try_wait, sleeps 50 ms.
- When: always, also when the agent is idle and no window is open. 20 wake-ups/s per terminal agent; 10 agents = 200/s. JSON-mode (stdio) agents have no such thread.
- Cost: one OS call and one brief mutex per wake-up; O(terminal agents). Grows with agent count and never stops.
- Smaller polls beside it: the input writer wakes every 500 ms as a backstop (agent/transport/input_queue.rs:61, :152; PTY and stdio, 2/s per agent), and the codex app-server writer sweeps every 500 ms (agent/backend/codex/transport.rs:129, :2114).
- User-visible: none expected on a desktop; possible battery / CPU idle-state cost.
- Tried to disprove: no backoff, no idle check. The purpose is real (ConPTY gives no EOF on a natural exit), so the thread is needed; the polling is not.
- Evidence: wake-up count proven by code. CPU / power cost needs measurement: with the usual agents open and idle, read the daemon's CPU time and context switches/s in Process Explorer over 60 s; compare terminal and JSON agents.
- Fix: on Windows wait on the process handle, with a wake for shutdown, behind a platform-crate function; keep polling elsewhere. The input backstop can be lengthened separately (its own comment says correctness does not rest on it); leave the codex sweep, which also drives deadlines.
- Kind: mechanical in intent, but it sits on the kill order (invariant I1, ADR-0001), so it needs the runtime review. Size: small to medium, 2 files.

### B2. One kill holds back all later commands of the app until that agent is down
- Where: daemon/connection_core.rs:1411-1423 (awaited in the ordered lane), :175-182 (Kill bypasses only when the lane is already full); agent/manager.rs:3022-3048 (join limit 5 s at :3042).
- What: Kill runs on the blocking pool, but the single ordered consumer awaits it. Typing, resize, subscribe and list requests for every other agent wait, because the app has one connection.
- When: per kill; closing several agents in a row adds up.
- Cost: shutdown + pump join, up to 5 s for the join by constant.
- User-visible: typing in another agent can pause during a kill. This is the part of known item (a) that is left.
- Tried to disprove: connection_core.rs:163-168 names it as a known lane blocker. ADR-0206 lists five groups that need order; Kill is in none of them.
- Evidence: blocking proven by code; usual length needs measurement: time from the Kill frame to its Ack for about 10 kills per backend.
- Fix: detach Kill like the starts. Check first: Kill then DeleteProfile, Kill then SpawnProfile, and StopDaemon ordering.
- Kind: changes behaviour (reply order); amends ADR-0206. Size: a few lines plus tests.

### B3. Profile saves: more of them than needed, some on async threads in the ordered lane
Holding the profile lock across the save is a decision (ADR-0071, ADR-0207, ADR-0291 d11) and is not reported as a defect. Three things around it are open:

(a) Redundant saves.
- agent/profile.rs:894-896: update_with always saves, changed or not.
- Callers: agent/manager.rs:2281 (sets auto_restore = true at every start) and agent/reaper.rs:151 (sets it false at every exit; when the epoch differs it changes nothing and still saves).
- A start makes at least two whole-file saves back to back: registration (manager.rs:460 / :471) and :2281. Registration of a known agent reports a change whenever the entry exists (agent/profile.rs:789-795), so a normal restart saves even if nothing differs. Up to three more when values change: old session id released, first prompt's session id, notice fingerprint / instructions hash.
- Each save = clone all profiles, pretty JSON, re-read and re-parse the current file, write temp, sync_all, rename (agent/persistence/mod.rs:399-458; base file.rs:546-582). O(all profiles) to change one flag.
- Fix: save only on a real change (mutate_if). Mechanical, a few lines. mutate_if still saves when an earlier save is pending. Compare the entry before and after in both update_present and merge_if_present. For a normal start and exit the auto_restore flag does change, so this removes about one save per restart, not all; folding the start's saves into one is a design change (ADR-0291 E1).

(b) Saves on async worker threads, inside the ordered lane.
- daemon/connection_core.rs:1711 (create), :1747 (delete), :1860 (auto-restore), :1886 (rename), :1926 (reparent) call the synchronous save directly. The bus versions of the same verbs use the blocking pool (agent/commands.rs:2464-2466).
- The first prompt of a backend whose session id we commit also saves on the WriteStdin path: connection_core.rs:1436-1449 -> agent/session.rs:378 -> session_id_latch.rs:134-153 -> manager.rs:590. Once per agent run.
- While it runs, that worker and all later commands of the app wait. By ADR-0291 d11's own figure a locked file can add about 0.4 s of retry sleep.
- Fix: wrap the five arms in spawn_blocking and await, as Kill does. Mechanical, order kept, about 40 lines. It frees the worker, not the lane.

(c) The file only grows.
- agent/profile.rs:1544-1552: old_session_ids has no cap. Every fresh start of an agent that had a conversation, and every observed /clear, adds one id.
- The list is in every save, and in every profile list sent to every connection and window (connection_core.rs:718).
- It is the open item behind ADR-0207's re-open trigger 3. Fix: cap it; a retention decision for the owner.

Evidence: counts proven by code; the cost of one save needs measurement. ADR-0207 trigger 2 asks for exactly this number: add an elapsed value to the existing "saved" debug line (persistence/mod.rs:456), run normally for a day at debug level; also note the size of agents.json.

### B4. Clicking inside a slot always republishes the layout, even when that slot already has focus
- Where: src/components/layout/LayoutLeaf.tsx:88-91 -> shell/layout/apply.rs:592-609 -> shell/layout/manager.rs:1087-1095.
- What: no "already focused" check at any step. Each click raises the global version, sends the full view snapshot and the tab list to all windows (shell/commands/layout.rs:48-65), queues a main-thread title job, and marks the state changed.
- The version change also makes the saver re-read, rewrite and sync state.json after 1 s of quiet, or within 5 s of continuous change (shell/state/saver.rs:452-471).
- In the page the higher version passes the stale check (src/store/viewStore.ts:279), so new layout objects go into the store.
- When: per click in an agent or empty slot, including clicks to select text or place the caret.
- Cost: O(slots in the view) x windows for the message, plus one state-file write per burst of clicks.
- Tried to disprove: the title job stops before the OS call when the text is the same (shell/chrome/book.rs:131); the saver merges bursts. The messages and the save remain.
- Evidence: proven by code. Whether re-rendering is noticeable needs measurement: React profiler, click five times in the focused slot (UI area).
- Fix: in set_focused_slot return "unchanged" when the id is the same; skip the version, the messages and the save (set_split_ratio already works this way, apply.rs:627-630).
- Kind: small behaviour change (a repeated focus sends no event). Size: about 15 lines plus tests. Best value for effort in this list.

### B5. Agents that exit by themselves stay on the 1-second session poll
- Where: agent/manager.rs:3045 is the only unwatch call, in the kill path; agent/reaper.rs handles natural exits and does not call it (the comment at manager.rs:3044 says the reaper does not know the tracker). Poll: agent/session_tracker.rs:151-173, agent/backend/claude/session_file.rs:192-200.
- What: one thread reads one small JSON file per watched claude agent every second. After a natural exit the entry stays until that agent is started again or the daemon ends.
- Cost: one file open per second per claude agent, live or exited. Small, but it accumulates.
- Correctness risk, not performance: if the OS gives the old process number to another claude, that file passes the pid check and its different session id is reported as a change. The daemon writes it without an incarnation check (daemon/lib.rs:450), so the exited agent could later resume the wrong conversation. Inferred from code, not reproduced; needs process-number reuse.
- Evidence: leftover entry proven by code.
- Fix: unwatch on the reaper path, only for the same incarnation. Mechanical, small. Live polling could use the file's modified time, but the gain is not worth it alone.

### B6. Full agent and profile lists go to every connection and window on each lifecycle event
- Where: daemon/status_fanout.rs:48-55, daemon/connection_core.rs:2476-2517, daemon/link/server.rs:285-301 (one text copy per connection); shell/daemon_client/link/route.rs:926-943 and events.rs:63, :87 (emitted to every window).
- When: start, exit, rename, reparent, create, delete. Not on output, turns or keystrokes.
- Cost: O(all agents) per event, so starting or closing N agents is O(N^2) bytes. The profile list carries each agent's env and old_session_ids (B3c). Every list build clones a whole profile per agent for the display name (agent/reaper.rs:186).
- Evidence: proven by code; low at tens of agents. To settle: log the text length of both lists at debug level.
- Fix: leave the push model; drop fields no page reads and cap B3c. Protocol change, design decision. Not worth doing alone.

### B7. Mail history can hold a lot of memory (low)
- Where: crates/engram-dashboard-messaging/src/ledger.rs:28-38 (4096 records, full bodies; its comment gives about 256 MiB worst case and 1-2 MB for normal mail); :775-787 builds a set of up to 4096 ids under the messaging lock on each new record once history is full and a closed request exists.
- When: per mail, only after 4096 records. Human / agent mail rate, so low.
- Evidence: proven by code. Fix if ever needed: a byte cap beside the count cap (behaviour change, small).

## Suggested order

1. B4, and the no-change saves in B3a: small and low risk.
2. Measure before deciding: idle daemon wake-ups (B1), time of one profile save (B3), Kill to Ack (B2).
3. B2 and B1 after the numbers. B5 as a correctness fix whatever the numbers say.

## Checked and fine

- Keystroke path: input goes into a per-agent queue with its own writer thread (agent/transport/input_queue.rs); no disk, no profile lock, except the once-per-run commit in B3b.
- Session map lock: released right after cloning the handles (agent/manager.rs:3052-3058, :3099-3106; agent/reaper.rs:55-61). No IO under it on these paths.
- Bus and HTTP commands: handlers run on the blocking pool (daemon/command_delivery.rs:1342; daemon/control/mcp_server.rs:429, :845, :930, :966, :1037, :1093), with in-flight caps. Bus commands do not hold the lane (connection_core.rs:2122).
- HTTP account check per request reads OS tables on the blocking pool; not caching is deliberate (daemon/account_gate.rs:8-11).
- Broadcast: connection map copied, lock released, non-blocking send (daemon/link/server.rs:285-301).
- Mail delivery: one lane per recipient, blocking pool, idle signals merged (daemon/messaging_host.rs:1158-1265). The 60 s sweep only touches memory (daemon/lib.rs:938-952).
- Usage limits: a query process at most every 15 min per vendor, only for vendors shown in the active tab of a non-hidden window (claude/usage_probe.rs:34, codex/usage_probe.rs:35, shell/daemon_client/usage_interest.rs:33-55). The user's refresh button has no minimum interval, by decision. Updates merged over 1 s; scheduler wakes at least every 60 s.
- Command sweeper: one wake-up per second for the whole daemon (daemon/command_delivery.rs:449). Negligible beside B1.
- PC link: the state is built only for subscribed connections (daemon/peer_state.rs:129-155); directory changes merged over 250 ms and sent as differences (link/peer/runtime.rs:3076-3140); approvals tick 60 s.
- Logging: default level is warn (base/logging/mod.rs:455). One synchronous write per line is deliberate, so the last line survives a crash.
- State saving: checks two numbers every 0.5 s, writes only on change, after 1 s quiet / 5 s maximum, on its own thread; the lock covers the copy only (shell/state/saver.rs).
- Window move and resize: a few OS getters and a short lock per event; window facts are sent only when changed (shell/state/placement.rs:1101-1148, shell/tab_drop/mod.rs:551-570). No disk write per event.
- Divider drag: one shell call on release (src/components/layout/useSplitDrag.ts:83). Canvas size reports send no layout event.
- Tray: every 3 s reads daemon.json and checks one process; icon and menu change only when the state changes (shell/tray/mod.rs:314-330, shell/tray/actions.rs:555-566).
- Transcript read at resume: last 4 MiB only, on the blocking pool, JSON-mode claude only (claude/mod.rs:1622, :1716-1738).
- Boot restore: restore_all would take 3 s or more per agent in sequence, but production does not call it (daemon/lib.rs:1035-1039). Fix that before turning it on.

## Not covered

- iroh's own idle traffic while the PC link is on (its comment says a keepalive every 5 s); not measured.
- daemon/ask_user.rs, daemon/instance.rs, shell discovery / start / shutdown internals: only their timers were looked at.
- shell layout commands.rs and most of apply.rs beyond focus, ratio, rename and names; spare window pool; settings and theme writes.
- library_commands.rs and the launch checks in manager/prelaunch.rs (file work before each start).
- ConPTY resize runs synchronously in the ordered lane (connection_core.rs:1473); whether that OS call can stall was not checked.
- claude/leftover.rs (cleanup after an interrupt) beyond its constants.
- messaging service.rs lock scopes were sampled, not read in full.
