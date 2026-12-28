# Chat view typing delay: "before" numbers

Measured 2026-12-27 03:02-03:21 KST on HEAD 234fadbb (tracked files unmodified). Three runs per size, fresh page per run, 60 keys per run, one page at a time.

## Verdict
The delay is real and grows in a straight line with the conversation: about 3.5 to 4.3 ms per loaded answer for every key. The empty control is 3 ms, 100 turns is about 400 ms, 300 turns is just over 1 second per key.

## Typing (180 keys per size, 3 runs pooled)

| Turns | Key to paint, median / p95 / max (ms) | Main thread per key, median / p95 (ms) | of which script / style+layout, median (ms) | Median of each run (ms) |
|---|---|---|---|---|
| 0 (control) | 3.1 / 5.6 / 29.2 | 3.5 / 7.6 | 1.5 / 0.3 | 2.9, 3.4, 2.9 |
| 20 | 86 / 132 / 418 | 89 / 152 | 72 / 7.5 | 87, 103, 73 |
| 100 | 402 / 526 / 911 | 408 / 552 | 345 / 36 | 424, 400, 382 |
| 300 | 1062 / 1278 / 1819 | 1068 / 1291 | 915 / 97 | 1103, 1054, 1033 |

- Key to paint = keydown timeStamp to a message posted from the next requestAnimationFrame, so it ends when the main thread finished that frame, not when the screen showed it.
- Event Timing agrees (keydown duration, 8 ms steps, median): 104 / 424 / 1072 ms for 20 / 100 / 300 turns. In the control all 180 keys were under its 16 ms reporting limit.
- Every key at 20 turns and above was a long task (over 50 ms). None in the control.
- The next key waited for the previous paint. Somebody typing faster than the paint would also queue; that is not in these numbers.

| Turns | Items | DOM elements in the page | Markdown characters | Code blocks / tables / formulas |
|---|---|---|---|---|
| 0 | 3 | 31 | 19 | 0 / 0 / 0 |
| 20 | 130 | 2,185 | 29,637 | 20 / 6 / 4 |
| 100 | 650 | 10,893 | 148,734 | 100 / 33 / 20 |
| 300 | 1,950 | 32,661 | 448,070 | 300 / 100 / 60 |

## Streaming (100 deltas of 20 characters)

One delta at a time, next one only after the page went idle (300 deltas pooled):

| Turns | Main thread per delta, median / p95 / max (ms) | Median of each run (ms) |
|---|---|---|
| 0 (control, added) | 7.1 / 14 / 61 | 6.6, 6.9, 8.9 |
| 100 | 387 / 644 / 772 | 346, 423, 394 |
| 300 | 1082 / 1901 / 2192 | 1029, 1106, 1153 |

One delta every 30 ms (3 s of deltas), values of runs 1, 2, 3:

| Turns | Time until all was drawn (s) | Main thread busy | Long tasks over 50 ms (longest, ms) | Frames drawn | Longest gap between frames (ms) |
|---|---|---|---|---|---|
| 0 (control) | 3.0, 3.0, 3.0 | about 20% | 0, 0, 0 | 97, 97, 97 | 32, 32, 32 |
| 100 | 4.1, 4.1, 3.9 | 100% | 15, 16, 13 (470, 417, 528) | 12, 12, 11 | 563, 469, 531 |
| 300 | 5.3, 8.5, 5.4 | 100% | 10, 10, 8 (972, 1791, 1451) | 8, 9, 7 | 1063, 2063, 1562 |

At this pace React merges waiting deltas into one render, so the average per delta (100 turns: 42, 42, 39 ms; 300 turns: 53, 85, 54 ms) looks small only because few renders happen. Use the time, frame and gap columns.

## Cause (100 turns, 20 keys, unminified production build)

Share of non-idle time in the CPU profile (one run):

| Part | Share |
|---|---|
| Markdown pipeline in total (called from react-markdown) | 68.2% |
| - parsing and tree transforms | 32.5% |
| - code highlighting | 32.5% |
| - tree to React elements | 1.9% |
| - katex | 1.1% |
| React itself, with its DOM calls | 8.1% |
| Browser-internal "(program)", which contains layout and paint | 15.9% |
| Garbage collection | 6.3% |
| App code in src/ | 0.6% |

Layout and style from Performance.getMetrics in the same 20 keys: 25.8 + 12.8 ms of 459.7 ms per key = 8.4%. It sits inside "(program)", so do not add it.

- Confirmed: one key runs the markdown of every answer again. The time is inside React's synchronous render for the input event.
- Not in the hypothesis: 9.9% of the time is createLowlight, which registers the highlighter's languages again for every answer on every render (rehype-highlight does it each time it is set up).
- Node identity, one key at 100 turns: 0 of 100 <pre> and 0 of 3,199 elements inside them survived; 4,365 of 10,874 conversation elements were replaced, among them every inline <code> and every copy button. Paragraphs, lists and tables stayed. Control, 1 s without a key: nothing replaced.
- By reading, not by test: the replacement fits Markdown.tsx passing new inline `pre` and `code` component functions on each render. Any re-render of an answer would then replace its blocks, a streamed delta included.

## Machine, and what differs from the real app
- Intel Core i7-10700, 64 GB, Windows 11, RTX 3080, GPU compositing on. Headless Edge 159.0.4402.78 (WebView2 folders on the machine: 159.0.4402.72 and .78). Page 900x900 at scale 1.
- Idle requestAnimationFrame interval: 31.2 ms (about 32 Hz), not 60 Hz. Input frames were drawn at once (3 ms in the control), but the 97 frames in the streaming control are that limit.
- The machine was in normal use: 11-50% busy during the runs, and an arithmetic check before/after each run varied from 200 to 259 ms. Medians between runs differ by up to 7% at 300 turns, 11% at 100, 42% at 20. Treat p95 and max as noisy.
- Not in the page: Tauri transport and daemon, the app's window-wide keymap listener, tree, tabs and other slots, Korean IME composition. History arrives in one go.
- Tool groups are collapsed, as on first load.

## Run it again after the fix (Git Bash, about 19 minutes)
    cd C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/perf
    REPO=I:/Engram/apps/engram-dashboard-wt3 node build.mjs after
    node run.mjs --label after > run-after.log
    node top.mjs after      # optional: functions by inclusive time

It writes after.json and after.cpuprofile and leaves the before files alone. Shorter: `--phases type --runs 1 --sizes 0,100 --out quick.json`.
Files: build.mjs, run.mjs, top.mjs, rig/conversation.js, rig/fakeClient.js, rig/main.jsx, dist-before/, dist-before-names/, before.json, before.cpuprofile, run-before.log.

If the draft moves into a child component, nothing has to change. The rig needs: RichSlot as default export with viewId and agentId, the module name clientFactory, setAgents/setProfiles in the agent store, exactly one <textarea>, the Radix scroll viewport, and the class chat-markdown (counts only).
- If the fix defers the conversation render, key to paint no longer includes it. Compare the main-thread column as well.
- If the fix batches deltas on a timer, the one-at-a-time table can book work on the next delta. Compare the 30 ms table.
- If the list becomes virtual, DOM and node-identity counts are no longer comparable.

## Not verified
- The real app in WebView2: no number here comes from it.
- Time until pixels are on screen. Event Timing is the nearest value.
- One to two tasks of about 220-255 ms per control run, outside script, style and layout, and not delaying any paint. Source unknown; they distort only the control's mean and max of main-thread time, so use its median.
- The CPU profile and the node check were each run once in the final pass. A trial pass with slightly shorter answers gave the same picture (69.8% markdown, same node counts).
- node_modules: every import resolved and the build passed; it was not compared with the lock file.
- git status is not clean, though not from this work: docs/process/S52-agent-harness-plugins/structure.html (untracked, written 03:02:56, during the run) appeared. Neither the rig nor the build writes there. Left alone.
