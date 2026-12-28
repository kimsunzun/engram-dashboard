# Where the load is: measured report

Code: e5d8b102e (master + S81), release build made from I:/Engram/apps/engram-dashboard-wt5 with scripts/build-release.ps1 into hot/release (still there: the clean-up command was refused).
Measured 2026-12-27 13:12-14:24 KST. i7-10700, 16 logical CPUs, 19-100% busy with other sessions' builds all the time, Windows session locked (page still visible, 53 frames/s).
CPU per process = Kernel+User time deltas (15.6 ms ticks, so noisy). Page numbers = Chromium Performance.getMetrics / tracing.
Chat numbers = the S76/S81 rig (headless Edge 159, 300 turns = 1,950 items, about 32,700 elements), rebuilt from e5d8b102e. Not the real app: no tokens were spent, so no real chat was run.

## 1. The scroll area rewrites a <style> element on every render (chat keys and deltas)

Trace of one key at 300 turns: UpdateLayoutTree 9.7 ms although 1 element is restyled; invalidation reason "Style rule change" on the scroll viewport, once per key and once per delta.
Cause: @radix-ui/react-scroll-area 1.2.11 dist/index.mjs, ScrollAreaViewport renders <style dangerouslySetInnerHTML={{__html: ...}}> with a new object each render. React 19.2.7 compares the object, not the string (react-dom-client.production.js, setProp case "dangerouslySetInnerHTML"), and sets innerHTML again. The browser replaces the sheet and matches its rules against the whole document. RichSlot re-renders ScrollArea on every key and delta.
Upstream fixed it in 1.2.12 (ScrollAreaViewportStyle in React.memo). The dist diff 1.2.11 -> 1.2.12 is that change only; its dependency react-primitive goes 2.1.5 -> 2.1.6. package.json already allows it (^1.2.11). 1.2.14 also makes three inline ref callbacks stable.

Main thread per key / per delta, median of each round (ms). "fixed" = same build, the style object hoisted to a constant (same effect as the upstream memo).

| Turns, pointer | | Key r1/r2/r3 | of which style | Delta r1/r2/r3 | of which style |
|---|---|---|---|---|---|
| 300, on the input box | now | 31.9 / 31.5 / 21.2 | 15.6 / 15.4 / 10.4 | 48.6 / 48.7 / 36.5 | 16.1 / 16.3 / 10.8 |
| | fixed | 15.8 / 14.8 / 11.8 | 0.1 | 29.0 / 29.9 / 21.5 | 0.6 / 0.5 / 0.4 |
| 300, on the conversation | now | 16.8 / 20.1 / 12.6 | 9.4 / 11.5 / 7.2 | 34.1 / 22.1 / 39.2 | 11.7 / 8.2 / 15.9 |
| | fixed | 5.9 / 7.0 / 7.5 | 0.1 | 19.5 / 19.6 / 10.9 | 0.4 |
| 100, on the input box | now | 14.1 / 13.9 / 13.2 | 5.4 / 5.2 / 5.1 | 24.2 / 21.8 / 20.7 | 5.9 / 5.6 / 5.4 |
| | fixed | 8.1 / 8.9 / 7.7 | 0.1 | 18.9 / 13.3 / 11.7 | 0.6 / 0.3 / 0.4 |

A fix in our seam instead (memo viewport, content through a context) removes the style cost too but adds 2.7 ms of script per key (React walks the tree for the context): the version bump is better.
Other users of the seam: DomSlot, AgentMonitoringPicker, NoticeOverlay, BottomRightColumn, ThoughtRow. Each re-render of any of them pays by the size of the whole document (read, not measured).

## 2. Paint walks every row's layers (chat)

Each row is position:relative with positioned rail spans and none is a stacking context, so all rows' layers hang on one list that every paint walks.
isolation:isolate on the list root (StructuredTextView's outer div), on top of fix 1, pointer on the conversation: key 8.4/7.8/9.1 -> 4.6/3.5/3.1 ms; delta 21.5/16.4/25.4 -> 14.7/14.3/23.6 ms. In the trace of the same rule set on the viewport (with contain:content on rows) Paint per key 4.09 -> 0.12 ms.
Nothing changes on screen as far as read: no z-index inside the rows; JumpToBottom and LoadingPanel are later siblings. Not checked with a screenshot diff.

## 3. content-visibility per turn (chat)

Rows wrapped in one div per turn with content-visibility:auto; contain-intrinsic-size:auto 800px, on top of fix 1.
Key 16.1/10.7/12.2 -> 6.4/6.1/4.4 ms; delta 35.1/28.9/21.3 -> 18.7/18.6/12.5 ms, p95 103/81/56 -> 29/30/21 ms.
Checked: still pinned after streaming; 40 wheel steps up moved the text exactly 400 px each; window.find finds text in the first answer; select-all text length equal (466,247).
Breaks: innerText of the conversation falls from 473,955 to 9,574 characters (skipped content is left out) - the LLM/CDP way to read a chat slot; textContent is unchanged. scrollHeight is an estimate (239,871 against 234,918) that changes while scrolling.
Per row instead of per turn: scrollHeight 74,295 against 234,918 and 2-8 ms of IntersectionObserver work - worse.
No gain: Radix wrapper display:block instead of table. contain:content on rows alone: paint only.
The waiting state (streaming, no delta, 3 pulsing spans) costs 0.5-1.1% of a core at 0-300 turns (one first cell 6.4%). Fine.

## 4. Every printed terminal line travels alone

ConPTY hands over one chunk per line whatever the program writes: writes of 100, 900 and 64 K bytes all arrived as about 2,000 frames of 100 bytes for 2,000 lines. In a 40-column slot a 98-character line was 2.9 frames (median 41 bytes).
Each frame is one read, event, WebSocket frame, Channel send and script evaluation (agent transport/pty.rs run_pump -> OutputCore::emit -> shell connection.rs on_routable -> output_channel.rs send_to_windows; tauri evaluates a script per message under 1,024 bytes).

| Printed | Frames | CPU over all our processes, net of the same run without output |
|---|---|---|
| 2,000 lines, 173 columns | 1,919-2,043 (12 runs) | mean 1.5 s = 0.7 ms per frame |
| 2,000 lines, 173 columns, earlier set | 2,048 | 2.6 s = 1.3 ms per frame |
| 2,000 lines, 40 columns | 5,805-5,852 | about 6 s = 1.0 ms per frame |
| the same without a probe subscription, 4 prints | about 5,800 each | 32.5 s together = 1.4 ms per frame |
| dir of System32/drivers, 29 KB | 529 | about 0.9 s = 1.6 ms per frame |

Split at 5,800 frames: app 1.7 s, webview browser process 1.8 s, renderer 1.7 s, daemon 0.75 s. The cost follows the number of frames, not bytes.
The page stays responsive (timer delay 1-66 ms). A hidden window costs the same.
Attaching a view (pop-out, reload) replays up to 4,096 events the same way: 408 KB took 0.42 / 0.42 / 1.70 s and about 2.2-2.6 s of CPU.
Fix sketch: in the shell, send the first frame at once, then collect what arrives within about 8 ms per window and send one Channel message of length-prefixed frames; tauriTransport.ts splits it. seq, epoch and replay markers stay per frame and in order. Without the short wait the queue is nearly always empty and nothing merges. The saving is inferred (frames follow each other 0.1-0.4 ms apart, so an 8 ms window holds tens of them), not prototyped. Merging in the PTY pump would also save the daemon part but touches the kill order (I1).

## 5. Tab switch

To a tab with 4 terminals: one task of 185-258 ms (up to 334 ms) blocks the page; with 1 terminal 55-213 ms; to the library 21-55 ms.
CPU profile: WebglAddon.activate 449 of 1,198 ms sampled (getProgramParameter 199, getContext 141, getShaderParameter 71). Each switch disposes and builds a WebGL context per terminal (TerminalSlot.tsx, ADR-0056).
One switch in the first series took 15.7 s of main-thread time (longest task 1.4 s), right after the output runs. Not seen again in the later switches, cause unknown.

## 6. Rest and ordinary events

| State (60-116 s each) | App | Page | Daemon | Files written |
|---|---|---|---|---|
| 0 agents, visible | 0.03% of a core | 0 timers, 0 invokes, 0 events, 0 layouts in 30 s | 0.01% | none |
| 4 idle cmd.exe, visible | 0.02% | same | 1.18% | none |
| 4 idle cmd.exe + library + graph, hidden | 0.04% | same | 1.15% | none |

The daemon part is the four PTY watcher threads (593 ms in 66 s, no other thread above 0): the 50 ms poll, already out of scope. About 0.25% of a core per terminal agent.

Page work per event: one terminal key 6-7 ms · focus on another slot 7-29 · click on the focused slot 2-3 · agent rename (agent list + profile list) 17-55 with 4 terminals, 38-68 with a 900-row library list drawn, 146-168 with library and graph in hidden tabs.
Library with 1,000 files: status 7-12 ms, folders 7-8, list of a folder 11-40, search with 900 rows 32-63, reference graph 34-93 (one status and one folders call took 71-74). List drawn 65-79 ms, longest task 27; 39 rows in the DOM.
Reference graph with about 1,000 nodes drawn: each rename costs 0.95-1.35 s of main thread over about 40 frames, longest 85-110 ms. First draw 490 ms, longest 266.

## 7. Start-up

First start ever: 3.7 s to the window (the first-paint notice came too late, shown by the 1.5 s deadline). Second, daemon running: 2.8 s, of which 1.86 s creating the webviews. Third, no daemon: 1.24 s, 0.61 s of it webviews; the daemon search and start (304 ms) and the link ended before the first paint.
Starting the daemon before the windows (old finding D4) would gain nothing visible. One run each.

## Not measured
Real claude/codex agents (tokens): frames per second of a working TUI, the real chat in WebView2. Usage slot (it starts the CLIs with the user's login): read only, one query per vendor per 15 minutes, page tick once a minute. Peer link traffic (off without an identity). Divider drag. Focus-dependent behaviour (session locked). Context-switch counts from sample.ps1 are not reliable; the per-thread ones from thr.ps1 are.

## Files here
rig81/ (build3.mjs, chatcss2.mjs, batch.mjs, cvcheck.mjs, wait.mjs, vars.json, ab2.log, ab3b.log, ab4.log) · live.mjs, sample.ps1, thr.ps1, flow*.js, acts*.json (live app).
