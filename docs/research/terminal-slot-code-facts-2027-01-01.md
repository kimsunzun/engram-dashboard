# What the code gives a terminal in a slot (2027-01-01)

- Status: used for `docs/process/S103-terminal-slot/trd.md`. Read at 63e252279, source only; nothing was run. Line numbers move.
- "facts D" = part 1 (agent crate, daemon), "facts F" = part 2 (wire, shell, page, phone).

# Part 1


Source reading only: nothing built, run or measured. Paths: A = crates/engram-dashboard-agent/src, D = crates/engram-dashboard-daemon/src, P = crates/engram-dashboard-platform/src, W = crates/engram-dashboard-protocol/src. "Inference" marks what the code does not state.

## 0. Contradictions with the README / docs
1. Nothing brings a cmd agent back at daemon start. D/lib.rs:1205-1209: restore_all() is not called (restore_handle is an empty closure), user decision 2026-07-09. Many comments still speak of "boot restore" (A/reaper.rs:122, A/manager.rs:833, A/manager/spawn.rs:1052). auto_restore is still raised and lowered on disk but nobody reads it at boot. So README decision 5 has no existing mechanism to extend.
2. No migration is owed for cmd agents (ADR-0398).
   - v0.4.0 had AgentCommand::Shell {program,args}, tag kind "Shell", in agents.json (v0.4.0:A/profile.rs:47, v0.4.0:A/persistence/mod.rs:40). Its create doors could not make one: spawn_command_for in v0.4.0 connection_core.rs maps only Claude and Codex, and agent.new left Shell out (v0.4.0 commands.rs:3275-3277).
   - This build never reads agents.json (A/persistence/mod.rs:3-6, ADR-0314).
   - AgentLaunch::Program, agent-profiles.json and agent.newProgram all came after v0.4.0. They exist in dev data only.
3. No screen creates a Program agent today. In non-test src/ and src-tauri/src the only use of the kind is useTerminalPaste.tsx:34 (reading). Doors: bus/CLI agent.newProgram; raw frames CreateProfile and SpawnByCwd with launch Program. prompts/engram-help.md:70 speaks of "a create menu's program"; I found no such menu entry.
4. README 7 ("reading and typing are closed"): the bus, the CLI and MCP have no command that reads or writes any terminal, agent terminals included, so there is nothing to refuse there. The open door is in the window: __ENGRAM_AGENT__.getSnapshot / writeStdin (src/api/protocolClient.ts:1161,1176; llm-command-conventions.md, exceptions line; terminalCommands.ts:30). It sends the same GetSnapshot / WriteStdin frames as the person's own keys over the same connection, so the daemon cannot tell the two apart.
5. README 6 ("ends when the last slot that shows it closes"): the daemon has no such notion. It sees Subscribe / Unsubscribe per connection and a disconnect. The shell sends Unsubscribe from the layout's subscription delta; a closed app is a disconnect, which must NOT end the terminal (decision 5). Neither signal can mean "slot closed".
6. README 4 ("an error end leaves the screen"): the reaper removes the session from the map at every end (A/reaper.rs:59-65), so a later Subscribe gets SubscribeFailed. The screen survives only in views that already hold it. A moved or reloaded slot, or a phone, loses it.
7. spec-brief says busy is off for cmd. True for the signal (no_turn_signals), but a cmd session still gets the turn table entry, the waiting-input registry and table, the session-id latch and a launch lease (section 1.3).
8. D/connection_core/stop.rs:80 speaks of "the daemon's Job"; the code has one Job per session (PtyTransport.group).

## 1. AgentSession and OutputCore
### 1.1 Fields of AgentSession (A/session.rs:30-78)
| field | side | note |
|---|---|---|
| id, cwd, epoch | run | pub, read directly by agent_info_with (manager.rs:906), reaper::session_info (reaper.rs:193), stop.rs, tests |
| cols, rows | run | pub atomics |
| resizing: Mutex<()> | run | one resize at a time, ADR-0555/0567 |
| intent: Arc<AtomicU8> | run | shared with the finish hook; a terminal needs it to tell close from exit |
| core: Arc<OutputCore>, transport: Box<dyn AgentTransport> | run | |
| backend_caps | agent | resume / model caps; composed in capabilities() |
| encoder, submit_pacing, sleeper | agent | submit = mail delivery only; Raw keystrokes never touch the encoder except submits_turn for the latch |
| reads_messages | agent | mail eligibility |
| continues_conversation | agent | but it is inside the subscribe reply (below) |
| session_id_latch, mid_turn, launch_lease | agent | |

### 1.2 Methods
| method (line) | side | production callers |
|---|---|---|
| new (107) | both | manager/spawn.rs:976. Also records the first pty size BEFORE the pump |
| set_intent, termination_intent (216, 229) | run | kill_session; activation_verdict.rs:246; the latch check |
| start_pump (238) | run | spawn.rs:1059 |
| resize (529) | run | manager.resize |
| kill (570), enter_exiting (577) | run | kill_session (manager.rs:774), activation.rs:956-961 teardown, spawn.rs:1039 |
| subscribe, subscribe_from, unsubscribe, snapshot, status, cols, rows (588-665) | run | manager verbs, D/connection_core |
| terminal_tail, diagnostic_tail (645, 655) | run by nature, used for agents only | activation_verdict.rs:153,189,191 |
| begin_retire, interrupt (556, 551) | run by nature; no-op / Unsupported on a PTY | kill_session, manager.interrupt |
| capabilities (584) | both | agent_info |
| write_input, _from, _observed, submit_input_observed, count_turn_submission, confirm_written (248-449) | agent | what a terminal needs is only transport.send_input(InputEvent::Raw) (line 303) |
| cancel_queued_input, list_queued_inputs, queued_inputs, input_ready, in_handshake, holds_work, reads_messages, take_launch_lease, with_* | agent | manager, stop.rs, reaper |

Two methods straddle the cut:
- subscribe_from (598) puts Incarnation{epoch, continues_conversation} into the reply it hands to on_ready. The common session has to be given that flag (or the wrapper has to complete the reply before on_ready). Reply and replay must stay from one session (ADR-0226; the tests subscribe_from_hands_the_same_incarnation_* pin it).
- write_now: the turn-submission count and the user-kill refusal come before send_input. Keep the order.

### 1.3 OutputCore (A/output_core.rs:44-98)
Run: id, epoch, seq, status, finalized, subscribers, pause_gate, replay (Ring), drain_handle, drain_done_rx, on_terminal, status_sink.
Agent only: turn (TurnWiring: table + classifier), queued_inputs, inputs_pending, sealed, diagnostics (stderr; always empty on a PTY), report_usage, input_ready, observe_turn_signal, emit_batch_without_turn_observation, emit_list_event. There is no title handling in the core; the title is read in the transport by WorkingRule / InputReadyRule (transport/pty.rs:72-77, mechanisms/working_report.rs).

How cmd is off today (backend/shell/mod.rs + the AgentHarness defaults, backend/harness.rs:434-535): turn_classifier = no_turn_signals; mid_turn None; starts_unready false; no working / input-ready rule; reads_messages false; supports_control_channel false, so no token and no ENGRAM_* env; encoder Raw; no session id, no resume; no usage probe.
Still wired for cmd in spawn_session (spawn.rs:940-1014): TurnWiring on the shared table + turns.register, inputs_pending.register, SessionIdLatch (never gets an id, so never settles), launch lease.
OutputCore already has the off switches: TurnWiring::detached() (156) and leaving out with_queued. The doc of detached() says production must never use it, and the check is review only: a terminal would be its first production caller, so the text has to change. With detached, record_turn_signal costs one fn call per chunk.
StatusSink calls the core makes: status_changed (enter_exiting, finish), usage_observed, turn_ended, inputs_drained, input_ready. A sink of its own for terminals gets only status_changed.

### 1.4 Where things live
- Epoch: random per run. The only production source is ProfileRegistry::epoch_for_spawn (profile.rs:1479); it needs a profile entry. A terminal has none: it needs random_incarnation_tag plus the "differs from the previous one" loop of its own (I6), and never a stored epoch: the slot keeps the id over a daemon restart.
- Replay: Ring, 2 MiB / 4096 events (1250, 1254), sizes list (ADR-0567), lost bracketed-paste lead-in (ADR-0584).
- Subscribe: subscribe_from (820), replay sent under the subscribers lock (I5).
- Resize policy: the session keeps the order size note, console, atomics; the daemon negotiates (section 4).
- Write queue: transport/input_queue.rs, 2 MiB per run, own writer thread, Ok = accepted.
- Pause gate: output_pause.rs, waited at in run_pump (I16).
- Kill: PtyTransport::shutdown (pty.rs:745), order shutdown flag, gate open, unread drain, queue close, child kill+wait, group terminate, master drop, master_closed; then join_pump 5 s (I1).
- Natural end: watcher thread polls try_wait every 50 ms (pty.rs:582), sweeps the group, closes the master; the pump ends with Exited{code} or Killed (run_pump 456-489).
- Exit classification: OutputCore::finish (615). Exited{code} -> AgentStatus::Exited{code}, Killed, Error -> Failed. The code reaches StatusChanged and the ReapMsg. code None = could not be read.

### 1.5 Locks
name_allocation -> sessions / profiles; pending launch table before sessions; sessions is lookup only (clone the Arc, release); session.resizing -> replay (moment) and transport.master; subscribers -> replay and subscribers -> pause_gate; replay -> queued registry -> pending table; subscribe holds subscribers while it sends. on_terminal is held while the hook runs (680): the hook may only send. D multiview: applying -> state, never the manager under the state lock. status_changed goes out after the status lock is released.
Invariants touched: I1, I2, I3, I4, I5, I6, I7, I10, I16 (all of the run side); I8, I9, I11, I17 must stay on the agent side. I4 says viewers judge the end from the AGENT LIST: a terminal is not in it, so it needs its own end signal.

## 2. AgentManager
Needed by a terminal too:
- Double-start guard by id (Reservations / SpawnReservation, spawn.rs:208-299): only if a stored id can be re-opened by two clients at once (PC and phone after a daemon restart). That is the case in decision 5.
- Register before the pump (I10, spawn.rs:1023 then 1059); the on_terminal hook with intent + shutting_down snapshot (957-973).
- End handling off the pump thread. The Reaper cannot be reused as it is: ReaperDeps holds Map<AgentId, Arc<AgentSession>>, ProfileRegistry, ControlChannel, PendingTable (reaper.rs:41-49). Reaping on the pump thread would drop the session (and join) from inside its own finish.
- kill order of kill_session (774): begin_retire, [revoke], set_intent(UserKill), enter_exiting, kill(5 s), [tracker.unwatch]. The bracketed steps are agent only.
- shutdown_all (832): flag first, then a parallel kill. It is called from TWO production places: StopDaemon (stop.rs:92) and the end of run() (lib.rs:1267), plus TestServerHandle::shutdown (lib.rs:1319). A second manager must be in all three, or its ends look like the user's.
- The force policy of StopDaemon counts Running rows of list_agents (stop.rs:63-79): terminals are not counted unless added.
- Group / Job: owned by PtyTransport (one GroupOwner per session, KILL_ON_JOB_CLOSE); it comes along with the transport.
- The StatusSink chain is built once in lib.rs:625 (MessagingFlushSink > UsageObserveSink > DaemonStatusSink). Its status_changed also rings the peer directory bell (messaging_host.rs:1291); agent_list_updated runs the mail roster diff. A terminal needs a sink that goes around the mail layer.
- working folder check: require_working_folder in the PTY itself (pty.rs:166), so a missing folder is refused without the launch kits.
Not wanted: ProfileRegistry (roster file, name, parent, auto_restore, last failure), name allocation and MAX_ROSTER_SIZE 512, LaunchPorts / kits / leases, control channel provision, SessionTracker, turns / inputs_pending, pending_launches, notices, activation verdicts, restore_all. create_agent, activate_profile and spawn_agent all go through profiles: none of them is usable for a terminal.
A runaway limit has to be chosen: MAX_ROSTER_SIZE does not cover terminals, and agents may open them.

## 3. cmd / PowerShell as an agent today
1. agent.newProgram {cwd, name?, program, args?} (A/commands.rs:1319, commands/new_agent.rs:92): AgentLaunch::program(program, args), default_preset false, registered ASLEEP. Raw frames: CreateProfile (D/connection_core/profiles.rs:26) and SpawnByCwd (create and start; A/commands/spawn.rs NewLaunch::Program).
2. Waking: activation -> resolve harness: Program goes to native::program_handle without the registry (harness_lookup.rs:119) -> spawn_agent_watching_link -> open_reserved: register, prelaunch (asset-library launch.rs:771: no presets, folder check only), epoch, no control channel, ShellBackend::build_spec -> PtyTransport::open 80x24 -> spawn_session.
3. Disk: <data>/daemon/state/agent-profiles.json, profiles[].command = {"kind":"Program","program":..,"args":[..]}, plus the common profile fields; schema_version 1.
4. Daemon start: profile rows only, asleep. Nothing starts.
Who else uses Program: the type takes ANY program with args; the command, the help text and the wire say "a plain program", not a shell. So agent.newProgram "npm run dev" is a legal use that ShellKind {PowerShell, Cmd} does not cover. No preset can carry a Program. Tests lean on it heavily as the stand-in for a real process (section 8).
★Trap on removing it★: persistence keeps an entry of a kind not in AgentLaunch::KINDS as read (ADR-0485, profile.rs:119, persistence/mod.rs:191). If "Program" leaves KINDS, dev rows become invisible and are written back for good, and a kept parent or child still blocks tree moves (Reparent::RefusedForKept*). Dropping them on purpose needs explicit code.
Other places that name Program: asset-library agent_resolution.rs:323 and launch.rs:771, plugin-host agent_impl.rs:138, prelaunch.rs:945, launch.rs:1128, commands/roster_edits.rs:263 (duplicate), protocol AgentSpawnCommand + bindings, phone/rights.rs:101, control/commands.rs:950 (BUS_ONLY list), help.

## 4. Requests that carry agent_id (D/connection_core.rs:241 dispatch)
Every one finds its session through AgentManager::get_session (manager.rs:861) or input_session (603). There is no resolver in the daemon: each handler calls self.manager.<verb>.
| frame | handler | checks | phone (phone/rights.rs:29) |
|---|---|---|---|
| WriteStdin | input.rs:66 | lease check_input, then may_start (cut mark) | allowed |
| Interrupt | input.rs:53 | same | allowed; a PTY answers Unsupported |
| Resize | input.rs:83 | none (no lease); viewport_id -> negotiation; off the worker | NoEffect (Ack / nothing), ADR-0555 |
| Subscribe / Unsubscribe | subscribe.rs:34 / 14 | none | allowed; sink gives way (I16) |
| GetSnapshot | connection_core.rs:513 | none | allowed |
| Kill {unless_working, epoch} | connection_core.rs:479 | may_start in the blocking body; no lease | allowed |
| AcquireInput / ReleaseInput | input.rs:157/178 | multiview lease | refused |
| ListQueuedInputs / CancelQueuedInput | input.rs:202/220 | none / lease + mark | allowed; agent only |
Not by session but by list: ListAgents, AgentListUpdated.
- A peer PC sends none of these; section 6.
- Output frames carry only [tag, 16-byte id, epoch, seq] (protocol codec.rs:3). AgentId is a plain Uuid, so a terminal id fits the frames and both hash maps (subs, owned_viewports) unchanged. The ids are random: two managers cannot collide in practice, but nothing checks.
- Rate limits: there is no per-message limiter. Bounds: the ordered inbound lane per connection (when full it refuses, only Kill passes: lanes.rs:51); input queue 2 MiB; output marks 500 kB / 1024 frames (output_backlog.rs:29); phone subscription ends at 2 MiB + 500 kB beside a PC view.
- Several viewers: smallest cols and rows over all viewport_ids (multiview.rs:168); renegotiated on disconnect (input.rs:121); the last viewer gone keeps the last size. No viewport_id = resize directly. A viewport leaves the map ONLY on disconnect: Unsubscribe does not remove it.
- ★Phone size★: a phone draws the size the AGENT LIST gives and gets it through PhoneSizeNotice, whose frame is agent_list_event (agent_conn.rs:595, phone/size_notice.rs). resize_off_the_worker calls size_changed after any change. A terminal is not in that list, so a phone gets no size change for it. SubscribeAck does carry pty cols/rows and the sizes of the replay.
- Lists: a new connection is greeted with Hello + AgentListUpdated only (agent_conn.rs:347). A phone's picker needs a terminal list from somewhere (command or push).
- The new frame variants stop the build in rights::frame, dispatch and dispatch_order (no wildcard); inbound_lane has a wildcard, so a "close terminal" frame would silently stand in the lane, where Kill does not.
- PROTOCOL_VERSION = 18 (W/lib.rs:178); its doc gives the bump rule: bump where an old/new pair fails silently (new broadcasts were such a reason in v9, v15b, v16).

## 5. Control plane
- Declared next to the producer with declare_commands! : agent.*, usage.*, library.*, preset.*, harness.list, runtime.status in A/commands.rs (catalog_version 12, line 125); host.folders in D/host_folders.rs:45; peer.* / phone.* in D/link/peer/commands.rs:79; shell commands in src-tauri/src/bus/mod.rs (catalog 48).
- Plugged in: A/commands/table.rs make_table; joined in D/control/commands.rs DaemonTable (table, host, peer). One entrance: call_daemon_command (579), used by /control/agent (short verbs), /control/call (full names) and bus delivery.
- MCP /mcp has eg_send, eg_messages and a ping only. Commands for agents go through engram.exe -> /control/call.
- Identity: bearer token -> ControlRegistry::validate -> BoundIdentity{agent_id, epoch} in the request extensions (mcp_server.rs:606-711) -> Caller::Agent. Caller = Shell(conn) | Phone(conn, admission) | Agent(identity) (command_delivery.rs:1144). An agent-crate handler does NOT see the caller; host.* does, by a table made per call (host_folders.rs:166).
- To add terminal.open / close / list: (1) declaration; from the agent crate it lands in A/bindings/commands.schema.json and the TS bindings (CI sync gate) and needs catalog_version + #[since]; (2) a handler and a host port: make_table takes its ports as arguments and every assembly passes them (lib.rs, smoke bins, tests); (3) a row in phone/rights.rs command() for each name, else test every_declared_command_is_classified fails; (4) the BUS_ONLY list and its count [55] in control/commands.rs:941; (5) prompts/engram-help.md; (6) the entry in llm-command-conventions.md for the closed read/type + its ADR; (7) handlers must be blocking_handler (drive_to_completion, 745).
- Where the slot is: slots belong to the shell. terminal.open in the daemon makes a terminal no slot shows; "in a slot" needs a shell command (precedent agent.spawnInto, bus/mod.rs:890, over SpawnByCwd).
- Refuse read / type: nothing to do on the bus (no such verb). agent.interrupt, agent.rename, agent.listQueuedInputs and the like resolve through roster(), so a terminal id answers NOT_FOUND by itself.

## 6. Peer link
- Only mail and the directory cross (PeerMsg, link/peer/wire.rs:100; "no frame names an action other than mail", ADR-0390). No output, input, open or kill. Another PC's agent is a row (id, name, state) in the tree, never a slot with its screen.
- The directory comes from ManagerDeliveryPort::local_sources over AgentManager::roster() (messaging_host.rs:247). A terminal outside that manager does not appear: nothing to keep out. Today live cmd agents are filtered by reads_messages, but ASLEEP ones are published (known residual, messaging_host.rs:254).

## 7. "Something runs in the shell"
Available on Windows:
- GroupOwner::active_processes() (P/group/mod.rs:155): Job count; GroupRef::member_pids() (435); pin_member -> facts (ppid, image, cmdline). An idle shell should be 1 member (inference).
- child_pids(pid) and subtree(pid, start_time) (P/process.rs:340, 435): Toolhelp snapshot by parent pid.
- Not reachable from a session today: PtyTransport.group is private and AgentTransport has no method for it. The nearest seam is AgentTransport::holds_work ("whether a stop loses work"); on a PTY it answers only from a WorkingRule, and AgentManager::is_working returns false without a turn-table entry (stop.rs:85). Changing the PTY's holds_work would also change claude and codex terminals.
Traps:
- The process joins the Job AFTER it was started (P/group/windows.rs:10-14): a child the shell starts in that gap (a profile script) is outside the Job.
- The Job has no breakaway: a GUI program started from the terminal (notepad, code .) is a member. It counts as "running" and dies with the terminal on close.
- The leader's end sweeps the group (pty.rs:592-627): typing exit also ends what was started in the background.
- Work inside the shell (Start-Sleep, a for loop, a script block) has no child process: count and tree both say idle.
- conhost: the pseudo console's own host is started by CreatePseudoConsole, before the shell exists, so it should be a child of the daemon and not in the Job (inference, not measured). A program started without a window or in a new console gets its own conhost.exe as a Job member: seen in A/acp/tests.rs:6463-6465, which filters by image name.
Linux / macOS: process_parent_table returns None (process.rs:551), so child_pids and subtree are empty; process_counts errs; member_pids is empty. Nothing exists; the usual way (foreground group of the terminal, tcgetpgrp; portable-pty's process_group_leader) is used nowhere here. It needs a third answer "unknown".
Shell lookup: P/shell.rs has default_shell() = cmd.exe / bash and resolve_program(); nothing for PowerShell (powershell.exe or pwsh.exe). Home folder: P/env.rs home_dir(). OS branches must stay in the platform crate (CI platform gate 4). ShellKind needs an answer for a non-Windows daemon.
Exit code: cmd's bare exit hands on the last ERRORLEVEL (general knowledge, not measured here), so "exit" after a failed command would count as an error end in README 4.

## 8. Tests
Without a real PTY: AgentSession::new + a fake AgentTransport (session.rs tests: CapturingTransport, LockWatchingTransport, ResizingTransport); AgentManager::insert_test_session (cfg test / feature test-harness, manager.rs:720) and wired_test_core (733); D/tests/support/obs_seam.rs SeamTransport; run_pump with scripted steps (pty.rs tests). Direct constructors AgentSession::new / OutputCore::new stand in about 18 files over agent, daemon and plugin-host: a changed signature touches them all.
Tests that read SOURCE TEXT and break on a move: manager/prelaunch.rs:2676 (text of the reaper's sessions.remove arm), manager/spawn/tests.rs:142 ("pub fn spawn_agent("), connection_core/tests.rs:1099 ("fn handle_subscribe(").
What pins the behaviour of the split:
- session.rs: a_resize_says_whether_the_size_changed_and_runs_one_at_a_time; a_size_stands_before_the_console_is_told_and_a_console_that_blocks_stops_no_output; a_redraw_never_stands_in_front_of_its_size_while_a_program_prints; a_refused_resize_puts_the_old_size_back; write_input_raw_is_byte_identical; subscribe_from_* (4 of them); subscribe_from_does_not_wait_for_a_resize; the latch and user-kill group (1449-1712); submit_input_* (mail).
- output_core.rs: subscribe_replays_then_lives_without_seq_gap; finish_finalizes_exactly_once; on_terminal_hook_fires_exactly_once; ring_*; subscribe_from_*; a_live_emit_during_a_replay_arrives_after_it; finish_synthesis_and_seal_are_one_lock_section.
- pty.rs: shutdown_unwedges_*; a_kill_mid_burst_*; a_kill_before_the_start_*; the_pump_waits_before_every_read_*; the_first_exit_code_read_is_the_one_kept.
- agent/tests: session_smoke (session_compose_resize_exiting_kill), headless (manager_spawn_write_resize_kill, concurrent_same_id_spawn_does_not_clobber), reaper.rs (8), transport_smoke, pump_panic_cli_cleanup, activation.
- manager/spawn/tests.rs: the_queued_registry_and_pending_table_are_wired_through_the_spawn_path; a_start_is_marked_after_the_registration_*; the_first_submission_latch_is_wired_*; a_fresh_respawn_*_never_reuses_the_prior_epoch. manager/stop/tests.rs (all).
- daemon: connection_core/tests.rs subscribe_*, kill, lease, a_phone_cut_behind_the_first_look_reaches_no_manager, resizes_of_several_viewers_*; tests/ws_e2e.rs case04-19, 30-34, 41 (case09 = slow viewer).
Real-process tests start cmd.exe through AgentLaunch::Program (headless, reaper, ws_e2e, control_agent, mcp_manager_lifecycle, control_send). ★Removing the Program launch takes away the only token-free way these tests start a real agent★.
Commands (qa.md; through scripts/run-detached.ps1, one at a time): node scripts/affected-tests.mjs prints the set; the crates here are cargo test -p engram-dashboard-agent, -p engram-dashboard-daemon, -p engram-dashboard-plugin-host, -p engram-dashboard-asset-library, -p engram-dashboard-protocol, with -- --test-threads=4 locally. The qa table also asks for a live GUI run ("Agent lifetime, output path") and the claude / codex lanes if their paths are touched.

## 9. Not looked at
The shell's layout, SlotContent and slot screens beyond the lines cited; the phone app's page; whether the page survives StatusChanged for an id not in its agent list; ACP link internals; asset-library and plugin-host beyond their Program lines; usage service; ADR texts (cited from code comments); git history beyond the v0.4.0 lookups; anything at run time (conhost membership, Job count of an idle shell, exit codes).


# Part 2


Read at branch v0.5.0/feat/zoom-buttons, HEAD 63e252279. Source read only: nothing built, run or measured. Paths are from the repository root. "Inference" marks what no line of code says.

## 0. Where the code contradicts the README or the spec page

1. **No screen makes a cmd or PowerShell agent.** The agent tree's create menu has four leaves, all claude or codex (src/commands/agentCommands.ts:307-322). "Program" enters by the bus command agent.newProgram (crates/engram-dashboard-agent/src/commands.rs:1319) and by the wire frames SpawnByCwd / CreateProfile that carry a launch. So nothing goes away in the UI. prompts/engram-help.md:70 speaks of "a create menu's program", which does not exist.
2. **Agents have no command to stop an agent on the bus** (list of names in section 8). The page's agent.kill has no help, so it is not offered (src/commands/slotContentCommands.ts:178). terminal.close would be the first agent-facing command that ends a process in a slot.
3. **"Reading the screen and typing are closed" holds for the bus only.** No bus command reads or types today. The page object window.__ENGRAM_AGENT__ exposes getSnapshot and writeStdin (src/api/clientFactory.ts:24, src/api/protocolClient.ts:1161, 1176), and the refusal text of terminal.copy tells agents to use them (src/commands/terminalCommands.ts:30). If terminals share WriteStdin and GetSnapshot, that way is open for them too.
4. **"One question first" covers fewer closes than the README lists.** A pop-out closed by the OS (Alt+F4, taskbar) is never asked about, by design: src/components/preset/draftClose.ts:7 and src-tauri/src/pc/run.rs:315-327. The model part is deleted in CloseRequested and nothing can refuse it.
5. **The dialog of a claude terminal's stop left plain shells out on purpose:** docs/process/S92-stop-asks/trd-terminals.md, Scope: "a plain shell (no signal; a child count misleads)". README decision 3 needs exactly that signal. The research has a lead (docs/research/stop-confirmation-and-working-signal-2026-12-28.md:55-63, 144): VS Code lists the shell's process tree with an ignore list; Engram has process_counts in crates/engram-dashboard-platform/src/group/windows.rs:220, crate-private. Its "misleading" is an inference about claude and codex helpers, not a measurement of cmd.
6. **Middle click closes nothing today.** No auxclick handler exists in src; TabBar only passes the button to activate (src/components/layout/TabBar.tsx:380-383).
7. **"exit": a clean end and a daemon restart look alike to a slot that was not watched.** See trap T4.

## 1. SlotContent

### Variants
src-tauri/src/layout/types.rs:44-75: Empty · Agent{agent_id} · AgentList · Usage{show_claude, show_codex} · ReferenceGraph · Settings{tab} · Library{number} · AgentPresets{agent_id}. Serde tag "type", snake_case. The TS binding is generated: src-tauri/bindings/SlotContent.ts. The comment at types.rs:33-39 is a checklist for a new variant; the list below was checked against the code.

### Rust places that match on it
Without a wildcard (the compiler names them):
- types.rs:140 agent_id()
- state/convert.rs:163 persisted_content, :773 known_content
- layout/rows.rs:138 kind (SlotKind, enum at rows.rs:15)
- bus/layout_rows.rs:44 (SlotKind to the bus enum)
- bus/slot_verbs.rs:326 slot_content (over SlotContentKind)
- layout/tab_name.rs:45 slot_label. D17 (head of the file): one match, no wildcard. src/components/slot/usageFormat.test.ts also names this file.
- layout/find_focus.rs:57
- state/schema.rs:260 (test)

With a wildcard, matches! or if let (silent):
- types.rs:136 is_empty, :155 is_content_slot, :163 check_write
- output_router.rs:191 collect_agents: **only Agent is routed. A terminal slot without a line here gets no output and its replay is refused** (section 2).
- daemon_client/usage_interest.rs:77 · layout/reference_graph.rs:118, 230 · layout/settings_window.rs:108 · layout/apply/settings_screen.rs:177 · layout/apply/slots.rs:342 usage_write · layout/apply/slot_move.rs:167 (the Library number)
- layout/manager.rs:1320 set_slot_content (Library is held once), :1340 show_content
- layout/rows.rs:113-124 (row fields library, presets_of) · layout/target.rs:257 (slot_of finds an agent)
- state/convert.rs:690-703 agent_name_seed · state/schema.rs:194 RETIRED_KINDS
- bus/show_verbs.rs:122, 141 (slot.openUnique)

Enums beside it: bus/mod.rs:135 SlotContentKind, :215 SlotKind (has Unknown), :280 FocusKind. catalog_version is 48 (bus/mod.rs:112); a new kind bumps it, with a generation line above.

### TS places
- src/api/slotContentKinds.ts:26 (row per kind: fieldError, takesAgent, readsPc) and src/components/layout/LayoutLeaf.tsx:428 filledSlot: neither compiles without the new kind.
- Silent: LayoutLeaf.tsx:220, 314 (agent) · src/components/agent/selectOpenTarget.ts:8 isContentSlot · ShownTabFocus.ts:133, 139 agentIn · src/components/agent/showAgentHere.ts:11 · src/commands/tabCommands.ts:391, 411, 434 · slotExpandCommands.ts:37 · referenceGraphCommands.ts:96 · usageCommands.ts:32 · WindowLayout.tsx:186.

### ★is_content_slot / isContentSlot mixes four meanings★
Allowlist of empty and agent. It decides: the click that focuses the slot (LayoutLeaf.tsx:117), the focus ring (ViewLayoutRenderer.tsx:135, LayoutLeaf.tsx:385), whether the slot can fill its tab (types.rs:155, manager.rs:1346; the menu row at slotExpandCommands.ts:37), whether a key command takes this slot (data-content-slot, src/keymap/areas.ts:159), **and which slot an agent opened from the tree replaces** (selectOpenTarget.ts:28-39: the focused content slot first).
A terminal wants the first three. With the last one, a double click in the tree replaces the focused terminal and ends its program. It has to be split in two.

### How the last kinds came in
- Settings, c14011a0e: 40 files (some under old paths). Shell: types, tab_name, rows, ui_text, commands/layout, bus declarations, state/convert, state/schema, tests layout_apply and layout_commands. Page: slotContentKinds or its forerunner, LayoutLeaf, slotContentCommands, tabCommands, i18n en and ko, koreanRender.test, ViewLayoutRenderer.test, the slot component, engram-help.md.
- Library and AgentPresets, 9344f13d6: 51 files (view state per number is most of it).
- Tests that will fail and name the gap: src-tauri/tests/layout_commands.rs:1255-1270, slotExpandCommands.test.ts:38 (exact list agent, empty), slotCommands.test.ts:215, slotContentCommands.test.ts:62-74, ViewLayoutRenderer.test.tsx:341, 1547.

### Persistence
- state.json in the shell's state folder, STATE_VERSION = 1 (state/schema.rs:17). Slot content is PersistedContent: Known or Unknown, the raw object (schema.rs:159-187).
- An unknown kind is loaded as an empty slot with the raw object in a side table, drawn as a question-mark icon (LayoutLeaf.tsx:350-364), treated as occupied by automatic placement, and written back untouched (convert.rs:163, manager.rs:684). A known kind with fields that do not read goes the same way.
- **v0.4.0**: variants Empty, Agent, AgentList, PresetPalette, Usage (git show v0.4.0:src-tauri/src/layout/types.rs). STATE_VERSION 1 and the same Unknown path (v0.4.0 state/schema.rs:126-144). So v0.4.0 keeps a terminal slot as unknown content and gives it back; no version bump is needed for a new variant.
- After a crash the app starts with the default screen, sets the old file aside as state.crash.json and asks (state/boot.rs:158-162). See T3.

## 2. Protocol, relay, subscription

### Messages with agent_id
crates/engram-dashboard-protocol/src/messages.rs
- To the daemon: Kill :50, Interrupt :66, WriteStdin :71, Resize :80, Subscribe :89, Unsubscribe :96, AcquireInput :102, ReleaseInput :108, GetSnapshot :217, ListQueuedInputs :355, CancelQueuedInput :364.
- From the daemon: KillHeld :576, SubscribeAck :583 (with pty facts and pty_sizes), SubscribeFailed :638, OutputLost :646, ReplayComplete :661, StatusChanged :667 (status, epoch), InputLeaseChanged :689, Snapshot :735, QueuedInputs :865.
- Binary output frame: tag, 16 bytes agent id, epoch, seq, payload (codec.rs:3, 46). AgentId is a uuid, so a terminal id fits every one of these without a new shape.

### Output path
1. The slot subscribes in the page: useTerminalOutput to ProtocolClient.subscribeOutput(viewId = slot id, agentId) (src/components/slot/terminalOutput.ts:95, src/api/protocolClient.ts:1040). It asks the shell for request_replay(agent_id) (src-tauri/src/commands/agent.rs:137).
2. The shell writes the wire Subscribe, always with after_seq None, one flight per agent (daemon_client/connection.rs:1682, 1711; replay_flight.rs).
   **It refuses when router.targets(agent_id) is empty** (:1687, and again at :1778). The page's own Subscribe and Unsubscribe are dropped (commands/agent.rs:191-207).
3. Frames are relayed to the windows of router.targets (frame_relay.rs:69-126), a mismatched epoch is dropped (SubState per agent id). Unsubscribe is written when the last window stops showing the agent (commands/layout.rs:38 send_subscription_delta, from SubscriptionSync::resync).

### Reconnect and the app opened again
- The page has one trigger: observeRoster (protocolClient.ts:727), fed by AgentListUpdated (:831) and by getAgents (:1173, called by resyncAfterReconnect in src/store/eventBus.ts:34). On a disconnect every view goes to 'detached' and the roster to null (:699).
- An id in the list attaches; a changed epoch means another incarnation: clear, full replay (:742). canAttach is true while the roster is unknown (:682).

### What breaks for a terminal id that is not in the agent list
- observeRoster detaches the view at every agent list (:734). The first subscribe may work, then the next agent change cuts the terminal off.
- useAgentAbsence says gone (src/components/slot/useAgentAbsence.ts:33): veil up, typing off.
- LayoutLeaf draws 'noTarget' or 'connecting' (LayoutLeaf.tsx:241-280, 314-330): it waits for the row's capabilities before it mounts any renderer.
- A phone never learns the size: it takes cols and rows from the list row (TerminalSlot.tsx:66).
- After a daemon restart Subscribe gets SubscribeFailed (connection_core/subscribe.rs:71-80); the page then climbs its ladder to 'error'.
- Clean on the daemon side: Subscribe, WriteStdin, Resize, GetSnapshot call the AgentManager by id (connection_core.rs:305-330, 415). The per-connection subscription map and the lease table are keyed by AgentId only.
So a terminal needs a list of its own on the wire (id, epoch, shell, cwd, size, status), pushed and on request, that observeRoster, the absence check and the phone read as they read agents. Merging it into AgentListUpdated would put it into the tree, the monitoring picker, tab names and the mail addresses that read that list.

### Version
PROTOCOL_VERSION is 18 (lib.rs:178); v0.4.0 has 7. A new command or event is "non-tolerant additive" by the rule at lib.rs:69-73, so it bumps to 19. An event unknown to the page or shell on the daemon side of an old build decodes as a failure: same reason.
Exhaustive places for a new frame: phone/rights.rs:29 (no wildcard), connection_core/lanes.rs:114-128, connection_core.rs dispatch, daemon_client/protocol_state.rs:130-154 (request id pairing), daemon_client/events.rs (one method and one Tauri event per push; the fake at :184), src/api/tauriTransport.ts, wsTransport.ts, protocolClient.ts handleEvent.

## 3. TerminalSlot

### Only drawing and transport (can be shared)
src/components/slot/TerminalSlot.tsx: xterm set-up and theme :125-140 · keymap hook :151 · size step changeSize :96-114, ResizeObserver :161, WebGL seat :204-287 · onData to writeStdin :317-327 · phone scroller :343. src/components/slot/terminalOutput.ts: all of it, given an id. terminal/terminals.ts, pasteRule.ts, device/terminalPan.ts, terminalLongPress.ts.
"agentId" there is an id for subscribeOutput, resizePty and writeStdin, no more.

### What hangs on an agent

| Place | What it reads |
|---|---|
| TerminalSlot.tsx:64 useAgentAbsence | list row, agentsLoaded, status, Preparing |
| TerminalSlot.tsx:66-67 | listed cols and rows (phone) |
| TerminalSlot.tsx:350 SlotAbsenceCover (RuntimePanels.tsx:164) | runtime progress, last_failure of the profile |
| terminal/useTerminalPaste.tsx:32 runsPowerShell | profiles[].command kind Program and the program's file name |
| LayoutLeaf.tsx:192-280 | roster, profiles, renderModeOverride, defaultRenderMode from capabilities, lastMountRef, RuntimeFailurePanel |
| LayoutLeaf.tsx:312 | the error boundary's key |
| TerminalSlot.tsx:333 data-agent-id | the keymap fills agentId from it (areas.ts:172): agent.kill, agent.interrupt on a person's own key rows |
| ShownTabFocus.ts:133-168, slotFocusRequestStore | the wait for an agent slot to draw; agentGone |

Not in the terminal: queue (RichSlot, QueuedInputList), presets, launch notices (by agent id, lib/launchFeedback.ts).
- **PowerShell paste rule**: a terminal knows its ShellKind, so runsPowerShell becomes a prop. It matters where it is used: Ctrl+V as 0x16 when the shell pastes itself (pasteRule, useTerminalPaste.tsx:107, 269). Today it is by the launch only: a PowerShell started inside cmd is not known (:31).
- **T-387 (1)** is terminal.copy without whileComposing (terminalCommands.ts:44-58 against :66): one flag, for every terminal, claude's too. docs/tracking.md:19 says to do it after the user's try by hand.
- phase null, buffering, live, detached, error drive the size step; keep them.
- DomSlot also draws an agent's output; slot.renderMode.set works per slot by agent. A terminal without render modes leaves agents no text view, in line with decision 7.

### Header, name, icon
A slot has no header. The name appears as the tab's automatic name (slot_label, from the focused slot), in the OS title and in layout.get's tab_name. Words come from TabWord in src-tauri/src/ui_text.rs:85-140, en and ko; usage shows "Usage". A terminal needs a word per shell (the spec's "PowerShell", "명령 프롬프트"); is_word (tab_name.rs:13) runs over TabWord::ALL so that such a word is never seeded as an agent's name. No slot icon exists on a tab; icons stand only in empty and unknown slots. The folder or the console's own title is not used today.

## 4. Every way a slot goes

| How | Shell function | Asked today |
|---|---|---|
| Menu Close, bus slot.close | apply/slots.rs:95 close_slot, :113 _at → manager.rs:1289 | page: person only, closeAsking (slotCommands.ts:86) |
| Ctrl+Shift+W in a terminal | slot.closeOrTab: slot.close or tab.close (slotCloseCommands.ts:40) | as those |
| Menu Empty | set_slot_content(Empty) → manager.rs:1314 | **only the settings leave check** (leaves), no draft question (slotCommands.ts:61-80) |
| Replaced by other content | set_slot_content, set_usage_slot, assign_agent (manager.rs:1303), show.rs (library :398, graph :73, presets :300), settings_screen.rs:234, layout.setSlotContent, slot.openUnique | leaves for a person's commands; the monitoring picker asks confirmLeave (AgentMonitoringPicker.tsx:86) |
| Tab ✕, Ctrl+W, tab.close | apply/tabs.rs:121, 136 → manager.rs:1008 | WindowLayout.tsx:320 and tabCommands.ts:93 closeAsking |
| Last tab of a pop-out | the same; WindowClosed then host.close | as the tab |
| Pop-out's ✕, window.close | layout/window_ctl.rs:510 → apply/windows.rs:193 | tabCommands.ts:361-364, a person's own window only |
| OS close of a pop-out | pc/run.rs:315 → pc/windows/popout.rs:524 → output_router.rs:156 | no; cannot be refused |
| Main's ✕, hide to tray | ui_windows.rs:244 hide_main_ui | no; nothing leaves the model |
| Close windows (tray, window.unloadAll) | ui_host.rs:616 unload_ui; pop-outs stay in the model (popout.rs:571) | no; **no close**, but router.clear() empties the routes |
| Quit | pc/app_exit.rs:51 quit_app, daemon ends | tray confirmation app.quit; drafts hold it |
| Restore after a crash accepted | state/restore.rs:761 commit → adopt_restored replaces the screen | the restore question |
| Settings, tab ✕ on a phone | same page code; TabMenu.tsx:102 | as the tab |

Any agent or bus call closes without a question (RunContext.human, registry.ts:32-47).

### Moved, not closed
- **Tab moved, docked, torn off**: the whole tree moves; slot ids stay (layout/dock.rs:47, 82). One lock, one resync (apply/docking.rs:317, 412).
- **Slot popped out**: a copy goes into a temporary view that no window owns, then the source is closed: a new slot id and a new tab (apply/slot_move.rs:85-255; manager.rs:1425). The source closes only if it still holds the same content; else both stay ("MOVE→COPY", :205-218). A Library slot is checked instead and rolled back (:167).
- So the slot id does not tell a move from a close; **the terminal id in the content does**. If the id is gone from every view after the write, it was closed.

### One place that sees every close
Every write that changes content or removes a slot, tab or window calls SubscriptionSync::resync(&mgr) inside the layout lock (apply/ports.rs:52; slots.rs:27, tabs.rs:170, windows.rs:168, 214, docking.rs:317, 412, slot_move.rs, show.rs:77, spawn.rs:243, restore.rs:795, 880). The OS close goes through cleanup_window_core → router.rebuild instead. The router already computes such a set difference (output_router.rs:98-139), for agents.
A second set, the terminal ids in all of mgr.views, compared before and after, gives "closed" for menu, key, bus, OS close and replacement at once. What it must not read as a close: T1 to T4.

### The question
draftClose.ts is written for preset drafts (PresetDraftBinding, dirtyDrafts from DOM views :124). closeAsking(scope, close) (:176) is the right seam: scope is a slot frame, a tab canvas or the window. It has rules to keep: one close at a time, the question stands until the command ended, nothing asked = same turn. A terminal's question needs a round trip to the daemon first ("does something run"), so the "same turn" path ends for scopes with a terminal. The model for ask-in-the-request is Kill{unless_working} → KillHeld, src/components/agent/stopAgent.ts:81: the daemon decides, no race between look and close. But here the layout write is the shell's and the kill the daemon's, two steps.
slot.empty and the fill commands do not go through closeAsking; they need it. A tab with several terminals and dirty drafts: askEach asks one after the other (:138).
"Do not ask me again" = CONFIRM_IDS in src/api/confirmHidden.ts:16 and the same list in src-tauri/src/settings/registry.rs:117 (a test compares them).
Spec texts: "터미널을 닫을까요? 실행 중인 프로그램이 종료됩니다.", 취소, 닫기.

### Traps
- **T1. Close windows and tray-only boot.** router.clear() and the lack of a resync at boot mean "no terminal is routed" while the model holds them. Compare against the model, not the router.
- **T2. Pop-out during a window build.** The router walks only windows (output_router.rs:101), the temporary view is in none. If the source goes meanwhile, a router-based compare ends the terminal although phase C puts it into the new window. Compare over mgr.views.
- **T3. Crash and restore.** The default screen is no close of the old screen's terminals; declining the question is one. Accepting replaces the present screen: terminals opened meanwhile go. An unusable or unread state file loses the ids for good while the daemon keeps the programs: someone must end or list orphans.
- **T4. Slots nobody watched.** After "exit" with the app closed, or a clean end while disconnected, the slot holds an id the daemon does not run. A daemon restart gives the same picture. The daemon's file has to record "ended normally" (or drop the entry), so that the answer "open it again" is told from "make the slot empty".
- **T5. The layout is the shell's, the exit is the daemon's.** An empty slot after exit 0 is a shell write on a daemon event, in every window and on each device's own layout.
- **T6. Order at close:** the close command may reach a daemon that is not connected. fire-and-forget is dropped without a connection (daemon_client/mod.rs:629). A close while disconnected leaves the program running unless the shell sends its set of ids on the next connection.
- **T7. Copies.** layout.setSlotContent, MOVE→COPY and restore can show one terminal id twice. "Ends when the last slot closes" allows it; the count must be by id.

## 5. Menus
- Entries are registered by target: src/commands/slotMenu.ts. '*' plus the kind's own; hideOn takes away; pcOnly hides on a phone at top level (:235). A container needs id, title, children. **Two levels of submenu at most** (:145). New content ▸ Terminal ▸ PowerShell fits, as New content ▸ Library ▸ Library 1 does (slotContentCommands.ts:144-163). order: tree 10, usage 30, graph 40, Library 50.
- A child has commandId only: slot.fill.terminal per shell, or one command per ShellKind registered in a loop as Library does (:73-89). A menu row passes ctx, no args of its own.
- Texts: src/i18n/en.ts:46-50 and ko.ts:37-41 (slot.newContent "New content" / "새 콘텐츠", newContentLibrary). New: slot.newContentTerminal and the names; "Terminal" / "터미널" exists as modeTerminal in the preset editor's words (en.ts:1179), another meaning.
- Entries on a slot: Monitor agent (order 5; hidden where takesAgent is false) · agent: Stop agent, order 10 · Split horizontally 10, vertically 20 · Expand 25 (empty and agent, PC) · Pop out 30 (PC) · Empty 40 (not on empty) · Close 99.
- With takesAgent: false a terminal gets split, pop out, empty, close, as decided. Expand is not in the README's list; without it a terminal cannot fill its tab, which agents' terminals can. To decide.
- Empty slot: right click only (ADR-0144); the plus icon is a picture. An unknown content slot has the empty slot's menu.
- Mac and Linux: ShellKind has PowerShell and Cmd only; the menu needs a condition for them (the slot menu has pcOnly, no per-OS one).

## 6. agent.newProgram
- Where: agent crate commands.rs:1319, commands/new_agent.rs:90-125, commands/table.rs:116, bindings AgentNewProgramArgs / Ok, commands.schema.json, tests (command_declarations.rs:45, 107 count, ts_export.rs, commands/tests.rs:1754), daemon phone/rights.rs:101, control/commands.rs:950 and tests, engram-help.md:66. since(10), so it never shipped: v0.4.0's agent block has no such name.
- The launch kind: protocol domain.rs:209 AgentSpawnCommand::Program, accepted by SpawnByCwd and CreateProfile (blank program refused, connection_core/profiles.rs:31). No page code sends it (src: only useTerminalPaste.tsx reads it).
- **v0.4.0**: AgentCommand::Shell{program, args} existed as a stored kind, but agent.new, SpawnByCwd and CreateProfile of v0.4.0 take only a backend, so a user could have one by editing agents.json only. That old spelling does not read any more (profile.rs test a_launch_of_the_per_backend_shape_does_not_read, no migration, ADR-0398). So **no shipped cmd agents to migrate**; development profiles of this branch may hold kind Program.
- If Program goes: AgentLaunch::Program, backend/shell/mod.rs, the T-268 (1) rest in tracking, tests that use cmd as the cheap real agent (many: session, transport, activation; not counted). Keeping the launch kind inside the crate while closing the entrances is the smaller change. The agent crate is the other collector's part.

## 7. Phone
- The same page and shell crate, one window, own layout file, own tabs ("tabs made on the PC do not show on the phone", S75 README). Shared start-up: src-tauri/src/shell.rs; the phone's run: src-tauri/src/mobile/run.rs; its answers to PC-only invokes: mobile/invokes.rs.
- It picks an agent by the agent tree or by a slot's Monitor agent: AgentMonitoringPicker, not pcOnly, list = Running agents from the store. The picker is the pattern for "open terminals": its own list, assign on choice. The README does not say where on the phone the choice stands.
- Its New content menu is the PC's: Terminal ▸ PowerShell would show there too. The README says "picks an open terminal" only. A phone's Resize is answered without effect (phone/rights.rs:63), so a terminal opened there keeps the daemon's start size until a PC shows it.
- Rights: frames Subscribe, WriteStdin, Kill and GetSnapshot are allowed, Resize has no effect. New frames need an arm in rights.rs:29, new daemon commands a row in :88 (a test fails without).
- A phone cannot call the PC shell's commands (rights.rs:192), and no phone command names are registered: the PC's terminal.open is no use there; a phone opens through a daemon frame or command.
- Size: it follows the PC's by the list row (TerminalSlot.tsx:66, ADR-0555). The terminal list must push size changes.
- **Last slot**: the daemon knows no layout. It knows which connections are subscribed, and that is not the same: hidden windows with Close windows, an app that is closed and a suspended phone subscribe to nothing, while the terminal must go on. So each client has to say "my layout holds / no longer holds terminal X", kept per device beyond its connection, or the last holder must be told apart otherwise. A phone removed or never opened again would hold a terminal for ever. This is the largest open point of the shell side.
- A slot on a phone that shows a terminal closed on the PC: by decision 6 the PC's close is not the last. The person who closed on the PC sees no sign that it runs on.
- A phone given another PC: ids of the old one stay in its layout, as agent ids do (daemon number in agentStore, daemonReplaced.ts lists the stores to clear; a terminal store belongs there).

## 8. Commands for agents
- Bus names: the shell's in src-tauri/src/bus/mod.rs (tab.*, window.*, slot.split / close / popout / focus / expand / collapse / assignAgent / openUnique / focusLast / resolveSpatial, layout.get / setSlotContent, agent.spawnInto, settings.*, restore.*, libraryView.*, agentPresets.*). The daemon's in the agent crate's commands.rs (agent.*, usage.*, harness.list, library.*, preset.*, runtime.status). Page commands with help are registered by the shell too (slot.empty, slot.closeOrTab, slot.toggleExpand, tab.next, ...); one name twice refuses the whole bundle (agentCommands.ts:184).
- Route: engram.exe → daemon /control → own table, else the registered owner (the shell), else UNKNOWN_COMMAND. With the app closed the shell's names do not run.
- **Model for terminal.open = agent.spawnInto**: a shell command; checks place and occupancy first, asks the daemon to spawn without a lock, places under one lock, answers id and layout rows (bus/spawn_verb.rs:47, layout/apply/spawn.rs:36-259). A failed placement leaves the agent alive and names it. For a terminal nobody would hold then, that is an orphan: end it.
- terminal.close: by id. If the slot is closed or emptied, slot.close already ends it. As a daemon command it must also clean slots on every device; as a shell command it empties the PC's slots and the last-slot rule ends the program, but not one a phone holds.
- terminal.list: the daemon's (works without the app); layout.get can carry the slot (a row field terminal, kind Terminal). layout.get rows are built in layout/rows.rs:94 and bus/layout_rows.rs.
- layout.setSlotContent and slot.openUnique take SlotContentKind. The test every_slot_content_variant_can_be_placed_and_is_told_by_the_rows (layout_commands.rs:1270) demands every SlotContent variant in both SlotContentKind and SlotKind, so Terminal cannot be left out: the handler takes an id argument, or refuses with a pointer to terminal.open.
- "terminal.*" is taken in the page: terminal.copy, terminal.paste, terminal.pasteByShell. New names do not collide; check reserved_names (view_commands.rs).
- Shape rules, docs/conventions/llm-command-conventions.md: one scenario one command (1-1); words the caller knows, a separate argument per kind of word (1-2: at, window, slot_of); candidates in an ambiguous error (1-3); layout rows and new id in the answer (1-4); one query per area with a filter (2-2); section 5 is the checklist: engram-help.md, #[deadline(Launch)] for a launch, phone rights row. **Terminals have no name**, so terminal.close can take only an id or a place (at, slot_id); the document forbids arguments that take only an id without need.
- Exceptions: "Recorded exceptions to LLM-first control" in the head of that document, one entry per decision with its ADR; the terminal clipboard keys stand there already (ADR-0584 decision 5). The new entry (no reading, no typing) goes beside them.
- An agent can close a person's terminal with slot.close, tab.close, layout.setSlotContent or slot.assignAgent, unasked, and end its program. Until now such a call left an agent running. engram-help.md says for slot.closeOrTab "The agent in it keeps running" (slotCloseCommands.ts:50): the texts of slot.close, slot.empty, tab.close and window.close need the terminal's rule.

## 9. Tests and harnesses
- docs/process/S100-pc-connection-page/capture-harness/ (index.html, shoot.mjs, states.js): the app's real main.tsx in headless Edge with a fake window.__TAURI_INTERNALS__; writes PNGs and facts. **Reusable for the menu, the empty slot, the question and the tree** (it has layout=settings and layout=tree). To change: REPO and the /@fs path are fixed to the main checkout, not this worktree; states.js knows no agent output Channel, so a terminal's text needs a fake request_replay with frames (tag 0, header of codec.rs) and a success marker, or it shows the veil. Headless Edge has no certain WebGL; the DOM fallback has other cell widths (TerminalSlot.tsx:93).
- src/lab/terminal/TerminalView.tsx with fixtures.ts: an xterm with mock bytes, own drawing, not TerminalSlot. Drawing mocks only.
- src/components/slot/testing/consoleRecordings.ts: recorded PowerShell and cmd output, for tests.
- Slot tests that hold the behaviour through a split: TerminalSlot.test.tsx, slotResizeStep, slotInitialResize, slotReconnectResize, slotReplaySizes, slotReplayRestart, slotConsoleRedraw, slotTagGate, slotUnavailableVeil, terminal/useTerminalPaste.test, terminal/composedText.test, ViewLayoutRenderer(.flat).test, ShownTabFocus.test, LayoutLeaf.anotherDaemon.test.
- Shell without a window: src-tauri/tests/layout_apply.rs, layout_commands.rs (fake ports; SubscriptionSync is a fake there, so a close detector behind it needs a recording one), output_router.rs unit tests, popout.rs tests with ClosingHost for the OS close.
- GUI by the qa binding: any src or output-path change is "affected set, GUI on".

## Places to touch, in short
Rust: layout/types.rs · tab_name.rs · rows.rs · find_focus.rs · output_router.rs · state/convert.rs · schema.rs (tests) · ui_text.rs · bus/mod.rs, slot_verbs.rs, layout_rows.rs, show_verbs.rs, a verb file for terminal.* · commands/layout.rs · apply/spawn.rs or a sister · pc/windows/popout.rs · state/restore.rs · daemon_client events.rs, protocol_state.rs, connection.rs · settings/registry.rs (confirm id) · protocol messages.rs, lib.rs · daemon connection_core, lanes, subscribe, phone/rights.rs.
Page: slotContentKinds.ts · LayoutLeaf.tsx · TerminalSlot.tsx split · useTerminalPaste.tsx · useAgentAbsence.ts or a sister · selectOpenTarget.ts · ShownTabFocus.ts · slotContentCommands.ts · slotExpandCommands.ts · slotCommands.ts · draftClose.ts, DraftQuestionHost.tsx · protocolClient.ts, tauriTransport.ts, wsTransport.ts, agentClient.ts · eventBus.ts, a terminal store, daemonReplaced.ts · i18n en, ko · confirmHidden.ts.
Docs: engram-help.md · llm-command-conventions.md · architecture.md (agents N — claude · codex · shell).

## Not looked at
The agent crate beyond the command names and test of the launch kind (other collector) · how a session's exit code reaches StatusChanged and when the list row goes · the default size and folder of a new session · wsTransport.ts beyond the ids · peer link · Android project · keybindings for opening a terminal · the ADR texts, except as quoted in code · preset_drafts beyond the page side · uncommitted work in src. How long ConPTY keeps children, whether cmd without a job child is told from one with: not measured.
