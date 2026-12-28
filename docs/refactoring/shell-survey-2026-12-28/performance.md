# Theme C: performance of the shell

Read-only. Nothing was run or measured here. Code = I:/engram-qa/shell-survey, 713d51ad9 (branch v0.5.0/feat/mobile-client; merge base with origin/master 711c6e146). S = src-tauri/src.
"Read" = seen in code in this run. "Measured earlier" = the hotspot report of 2026-12-27 or ADR-0560. "Inferred" = my conclusion.
Branch status: (i) done by the mobile branch, (ii) open and free of the two branches, (iii) open in files they edit.

## 1. Verdict

The shell is in good shape. The hot path takes no layout lock, layout changes are rare and small, disk writes are debounced on their own thread, and idle work is negligible.
One thing is worth doing: the last hop to the page is now limited by the 1,024-byte message cap, not by time. Two more are candidates that need a number first. No structural refactoring is justified by performance.

## 2. Shell rows of the 2026-12-22 audit, checked in this code

| Row | State |
|---|---|
| #3 / B4 click on the focused slot republishes everything | Fixed: S/layout/apply/slots.rs focus_slot and focus_slot_at notify nothing on SlotFocusOutcome::Unchanged; S/layout/manager.rs set_focused_slot |
| #9 / F1 no batching | Fixed by S84: S/daemon_client/output_batch.rs. Also on master |
| #9 / F3 no backpressure to the page | Open. S/output_channel.rs send_to_windows returns once the script is posted; ADR-0560 states it as a known limit |
| #4 / F2 Nagle | Open. crates/engram-dashboard-transport/src/ws.rs:174 passes false (disable_nagle); no set_nodelay in the transport crate or the shell. Still needs the A/B of key to echo |
| B6 whole agent and profile lists to every window | Open: S/daemon_client/events.rs agent_list_updated, profile_list_updated. Rare events, low value |
| F8 one copy per window | Open: output_channel.rs to_vec, ws.rs:816 to_vec. Not worth touching: bytes are few, messages are the cost |

## 3. Findings

### F1. The message cap, not the 5 ms wait, now decides how many messages a burst costs
- Where: S/daemon_client/output_batch.rs MESSAGE_LIMIT, OutputBatch::push; S/output_channel.rs send_to_windows (Response::new of a Vec = raw body); page src/api/outputBatch.ts splitOutputMessage.
- Read: tauri 2.11.3 ipc/channel.rs runs raw bodies under 1,024 bytes as a script, written as a decimal number array, and JSON bodies under 8,192 bytes as a script. Anything larger is stored and fetched by the page in a second round trip. Response::new(String) gives a JSON body (ipc/mod.rs From<String>).
- Calculated: a 100-byte line is about 133 bytes with frame header and length prefix, so 7 fit in one message (14%); at 40 columns about 13 fit (8%). ADR-0560 measured 15% and 8%. The cap explains the result, so a longer wait would not help.
- Cost today: during heavy output still one script on the app's main thread per KB and per window. The script text is about 3.5 times the bytes. A single frame of about 1 KB or more (large chat results, dense repaints) pays the two-step fetch and has no order against events; S84's TRD accepts that as unchanged.
- Memory: the project's research (docs/research/terminal-output-batching-2026-12-27.md) cites tauri#12724 and #16446: each different script stays in WebView2's memory, 181 to 290 MB private memory after 200,000 Channel messages. Not checked in our app. If it holds, it is the one growth in this theme that a long session would notice.
- Change, either:
  - (a) Send the batch as a base64 JSON string. About 6 KB fits per message and stays in order in today's Tauri. Three places: MESSAGE_LIMIT and its size arithmetic, send_to_windows, splitOutputMessage, plus the golden file.
  - (b) Wait for a Tauri release with #16786 (16 KiB raw on Windows, per the research; not released at 2.13.1) and change the constant.
- Gain (inferred): messages in a burst down a further 2 to 6 times; script text per byte from about 3.5 to 1.4; frames up to about 6 KB regain order against events. CPU gain unknown: S84 already took 50 to 57%, and part of the rest is per frame, not per message.
- How often: only spewing terminals, replays (pop-out, reload) and large chat results. Not typing, not idle.
- Confirm: the S84 method, old and new alternated: messages and CPU for 2,000 lines at 173 and 40 columns, key to echo, and the renderer's private memory before and after 200,000 messages.
- Size S to M. Risk: base64 decoding cost in the page; wire change between shell and page (one build, so no version skew). Guards: tests in output_batch.rs, output_batch_golden.json (both sides), S/daemon_client/connection/tests/output_batching.rs, outputBatch and tauriTransport page tests.
- Branch: (ii) for output_batch.rs, output_channel.rs and outputBatch.ts, which neither branch changes. Avoid tauriTransport.ts, which both edit.
- Decision: yes. (a) now or (b) wait. It amends ADR-0560 decision 3 and 5. The research lists (a) as an untested option; the ADR does not reject it.

### F2. A window hidden to the tray still gets every output message
- Where: S/output_router.rs OutputRouter::rebuild (all tabs of all model windows, no visibility input); S/pc/windows/ui_windows.rs hide_main_ui (tells usage interest only).
- Read: main's X hides all windows and the output goes on. The shell already keeps a hidden mark per window for usage queries (S/daemon_client/usage_interest.rs set_visible). "Close windows" (ADR-0460) does stop output, by unloading the UI.
- Measured earlier: "A hidden window costs the same" (hotspot report section 4, before batching).
- Cost today: with the app in the tray and agents working, page and shell work as if visible. It is background CPU and battery, not lag. Zero when agents are quiet.
- Change: feed the hidden mark into the driver and hold a hidden window's frames longer (for example 250 ms), flushing on show. This keeps every frame and the scrollback. Its effect is bounded by the message cap, so it only pays after F1.
  Unsubscribing and replaying on show would save more, but loses scrollback older than the daemon's replay ring. I do not recommend it.
- Size M. Risk: the flush-before-every-event rule (ADR-0560 decision 4) must hold for the longer wait; LLM reads of a hidden slot lag by the wait. Guards: output_batching.rs, output_batch.rs unit tests; new test for flush on show.
- Confirm: CPU of app and WebView2 over 60 s with one steadily printing agent: visible, hidden, unloaded.
- Branch: (iii), connection.rs is edited by both branches and ui_windows.rs is new in the mobile branch.
- Decision: yes, whether hidden windows may lag. ADR-0056 (hidden tabs stay fed) covers tabs, not hidden windows. Do not do it before the measurement.

### F3. Restored pop-outs and the spare window are created before main has painted (measure first)
- Where: S/pc/run.rs setup calls build_ui on the main thread; S/pc/windows/placement.rs open_boot_windows creates main, then every restored pop-out in series; S/pc/windows/ui_host.rs run_claimed then starts the spare build at once (S/pc/commands/spare.rs spawn_spare_build). None of these waits for main's first paint.
- Read: each WebView2 creation holds the main thread; a comment in S/pc/spare/mod.rs gives about 160 ms per build. wry pumps window messages while it waits (webview2-com wait_with_pump), so main may still be shown in between. How much main is delayed is therefore not known.
- Measured earlier: warm start 2.8 s to the window, 1.86 s of it creating webviews; another start 1.24 s and 0.61 s (one run each).
- Change: create main, and start the pop-outs and the spare after main's first-paint notice or its 1.5 s deadline (first_paint.rs FALLBACK_REVEAL).
- Gain: at most the pop-out and spare share of start-up; nothing for the pop-outs themselves, which come later. Without restored pop-outs only the spare is at stake.
- Size M. Risk: restore ports, the Built phase and exit rules depend on the current order (ADR-0443 decision 9, ADR-0447 decision 3). Guards: order tests in ui_host.rs and boot tests in placement.rs.
- Confirm: log lines for main's reveal with 0 and 2 restored pop-outs and with the spare off, five starts each. Drop the finding if the difference is under about 200 ms.
- Branch: (iii), these files are new in the mobile branch.
- Decision: only after the numbers.

### Side note, not performance
src-tauri/Cargo.lock is tracked and names tauri 2.11.2, while the workspace root lock has 2.11.3. src-tauri is a workspace member, so cargo uses the root file. ADR-0560 asks to check the Tauri version at each update, and the stale file can mislead. Delete it (S, no decision; status against the branches not checked).

## 4. Answers to the six questions

1. Path of a frame: WebSocket reader (one copy) -> transport inbox -> pump task (S/daemon_client/link/pump.rs) -> bounded queue of 256 -> connection driver -> decode, epoch check, OutputRouter::targets (ArcSwap, no lock) -> copy into the window's batch -> registry mutex, one copy, Channel send -> script on the main event loop. No serde on the frame; Tauri writes the body as text. Scales with windows that show the agent (one message each) and with agents placed in any tab. Slots in one window do not multiply it. A replay goes to all windows that show the agent (ADR-0046).
2. Layout change: one ViewSnapshot of the changed tab and that window's tab list, built under the lock and emitted to every window after it. Unchanged focus and ratio send nothing. The splitter calls the shell once, on release (2026-12-22 audit, not re-read). A window move takes a few getters and a short lock per event; the page is told only when the frame facts change, so moving sends nothing and resizing sends one small event per step to that window. state.json: checked every 0.5 s, written after 1 s of quiet or at most every 5 s while changes go on; each write re-reads the old file, on its own thread.
3. Locks and blocking: no lock held across I/O was found on the paths read. Output and layout share no lock. The driver takes the layout lock only when agent names change. Synchronous Tauri commands run on the main thread: the layout ones are short and compute only; daemon_status, discover_daemon, read_daemon_info read one small file; set_autostart and get_autostart touch the registry. Rare, not felt. Quit writes drafts on the main thread and waits up to 2 s for the state file, both on purpose.
4. Timers: table below.
5. Start-up: see F3. Settings, keybindings and state are read in series before the window; small files. The daemon start runs after the UI build; the hotspot report found no visible gain in moving it.
6. Memory: no harmful growth found in shell maps. Small and bounded by use: closed_labels (one label per closed pop-out), subs and ReplayFlightSet.agents (a few bytes per agent seen), LaunchBlockedReasons.started_at (one entry per agent), RefusalAlerts.shown (one per distinct refusal). Slot generations, recency and graph viewers are pruned on every change. Possible growth outside our maps: scripts kept by WebView2 (F1), and Tauri's ChannelDataIpcQueue when a page dies before it fetches a large body.

| Timer | Period | When idle |
|---|---|---|
| state saver (state/saver.rs) | 0.5 s | compares change numbers under the layout lock |
| tray daemon observer (pc/tray/mod.rs) | 3 s | reads daemon.json, checks one process |
| output wait (output_batch.rs) | 5 ms, 5 to 16 ms in practice | not armed |
| replay deadline sweep | 1 s | armed only while a replay is pending |
| draft checkpoints (layout/preset_drafts) | 1 s after a change, 5 s at most | sleeps until notified |
| daemon record poll at start (pc/discovery) | 50 ms | only during a start |
| stop flight (pc/daemon/shutdown.rs) | 100 ms | only during a stop |
| first-paint deadline | 1.5 s once | none |

Idle cost measured earlier: 0.02 to 0.04% of a core for the app.

## 5. Looked at and fine
OutputRouter::rebuild on each change · subscription delta sent under the layout lock (queue only) · saver debounce · window-frame events · typing path (does not pass the driver, so it does not cut batches) · driver timers when idle · view command seats (removed on drop) · peer state cache (one value each).

## 6. Not looked at or unverified
- Every CPU and time gain above; the memory claim of tauri#12724 in our app.
- Whether main is shown while pop-outs are still being created (F3).
- mobile/, settings and theme writes, sign_in, tab_drop beyond window facts, layout/commands handlers, the transport crate beyond the lines named.
- Reconnect backoff and keepalive periods live in the transport crate and were not read.
- The page side after splitOutputMessage.
