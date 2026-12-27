# Chat view typing delay: "after" numbers

Measured 2026-12-27 04:16-04:23 KST on the working tree of S76: HEAD 3220d47ee6e51347668dff79fe1e819c00e81a04, tree 1532bcd37d72dfc14c77eb8fe03165597a0e8fe0. Rig unchanged (build.mjs after; run.mjs --label after, exit 0, page errors 0). Same sizes, 3 runs, 60 keys per run as before.md.

## Worse first
- The empty control (0 turns) reads slower than in before.md: typing median 3.1 -> 3.8 ms, one streamed delta 7.1 -> 10.8 ms, main thread at the 30 ms pace 19-21% -> 28-41%. The machine was much busier (below). Checked by running both builds in turn under the same load (3 rounds each, last table): the new build was faster at 0 turns in every round. So the load explains it, not the change.
- Nothing else is worse in the medians or p95. One max at 100 turns (349 ms key to paint, run 2, key 56) is a single key; the main thread was busy 372 ms at that key, yet the page recorded no long task, so it fits the background task named below rather than a render (not proven).
- Still grows with the length: about 0.1 ms per answer for a key (31 ms at 300 turns), and about 0.2 ms per answer for a streamed delta (78 ms at 300 turns). At 300 turns every delta render is still a task near or over 50 ms.

## Typing (180 keys per size, 3 runs pooled; median / p95 / max, ms)

| Turns | Key to paint, before | Key to paint, after | Main thread per key, before | Main thread per key, after | style+layout median, before | after |
|---|---|---|---|---|---|---|
| 0 | 3.1 / 5.6 / 29.2 | 3.8 / 7 / 16 | 3.5 / 7.6 / 255 | 4.4 / 9.8 / 575.4 | 0.3 | 0.5 |
| 20 | 86 / 131.5 / 418.3 | 6.9 / 11.4 / 17.7 | 89.3 / 151.6 / 427.7 | 7.5 / 12.2 / 588.3 | 7.5 | 1.7 |
| 100 | 402.2 / 526 / 910.7 | 13.4 / 23.1 / 349.4 | 407.5 / 551.6 / 919.6 | 14.1 / 44.2 / 553.7 | 35.5 | 5.7 |
| 300 | 1061.5 / 1277.8 / 1819.4 | 31.4 / 44.9 / 50.7 | 1067.7 / 1291.1 / 1831.5 | 32.4 / 48.1 / 604.8 | 97.2 | 15.9 |

- Long tasks over 50 ms during the 180 keys of each size: before 0 / 180 / 180 / 187 at 0 / 20 / 100 / 300 turns, after 0 / 0 / 0 / 0.
- Script per key, median: before 1.5 / 72 / 345 / 915 ms, after 1.2 / 1.2 / 1.1 / 1.1 ms: it no longer grows. What still grows is style, layout and paint.
- Main-thread max of 450-600 ms in every size, the control included, looks like the background task before.md lists under "Not verified" (220-255 ms then). It delayed at most one paint out of 720 (the 349 ms key above).
- Same conversation in both runs: items 3 / 130 / 650 / 1950, DOM elements 31 / 2185 / 10893 / 32661.

## Streaming (100 deltas of 20 characters)

One delta at a time (300 pooled), main thread per delta, median / p95 / max (ms):

| Turns | Before | After |
|---|---|---|
| 0 | 7.1 / 14 / 60.5 | 10.8 / 15.4 / 151.5 |
| 100 | 387 / 643.5 / 772.1 | 39.4 / 61.1 / 261 |
| 300 | 1081.7 / 1901.3 / 2192 | 78.2 / 116.1 / 247.9 |

One delta every 30 ms, runs 1, 2, 3 (wall = first to last drawn, deltas last 3000 ms):

| Turns | | Wall (ms) | Long tasks | Longest task (ms) | Frames drawn | Longest gap (ms) |
|---|---|---|---|---|---|---|
| 0 | before | 3027.9, 3020.6, 3020.8 | 0, 0, 0 | -, -, - | 97, 97, 97 | 31.7, 31.7, 31.7 |
| 0 | after | 3028.4, 3016.2, 3009.2 | 0, 0, 0 | -, -, - | 97, 96, 97 | 31.7, 62.8, 32 |
| 100 | before | 4136.8, 4139.8, 3893.9 | 15, 16, 13 | 470, 417, 528 | 12, 12, 11 | 562.5, 469, 531.3 |
| 100 | after | 3035.4, 3044.5, 3050.8 | 0, 0, 0 | -, -, - | 89, 94, 92 | 62.7, 62.6, 80.3 |
| 300 | before | 5271.2, 8473.3, 5414.8 | 10, 10, 8 | 972, 1791, 1451 | 8, 9, 7 | 1062.7, 2062.8, 1562.4 |
| 300 | after | 3229.1, 3126.6, 3232 | 10, 13, 12 | 71, 73, 74 | 38, 41, 37 | 125.4, 125.4, 114.1 |

The main thread is still about 100% busy at 100 and 300 turns, but it now spends that on drawing 89-94 and 37-41 frames instead of 11-12 and 7-9.

## Node identity (one key at 100 turns)

| | Before | After |
|---|---|---|
| <pre> kept, of 100 | 0 | 100 |
| Elements inside <pre> kept, of 3,199 | 0 | 3,199 |
| Conversation elements kept, of 10,874 | 6,509 | 10,874 |

## CPU profile (100 turns, 20 keys)
Markdown pipeline: 68.2% of non-idle time before, 0% after (no sample). Main thread per key 459.7 -> 38.3 ms, script 382.6 -> 1.5 ms.

## Machine
Busy during the typing runs: 90.2, 96.3, 85.6, 90, 90.1, 91.4, 87.2, 89, 75.3, 62.9, 54.5, 66.2% (before: 28.8, 32.8, 35.7, 28.5, 31.5, 50.3, 34.5, 23.2, 10.6, 18.4, 25.9, 21.5%). Arithmetic check 214-415 ms (before 200-259). The load was cargo builds and tests of other sessions. So the "after" numbers are pessimistic. Same browser (Edg/159.0.4402.78), idle frame interval 31 ms in both.

Control under equal load (0 turns, 1 run each, builds alternated, 04:24-04:28, machine 75-100% busy):

| Round | Key to paint median, before / after (ms) | Main thread per delta median, before / after (ms) |
|---|---|---|
| 1 | 5.3 / 3.7 | 13.5 / 10.8 |
| 2 | 5.6 / 3.5 | 13.6 / 11.0 |
| 3 | 5.8 / 3.5 | 12.3 / 10.0 |

Round 3 "after" has one key of 1,698 ms to paint with 4.9 ms of main-thread work and no long task in the page: the page waited for the machine. Files: ab-before-1..3.json, ab-after-1..3.json.

## Not measured here
Same limits as before.md: headless Edge, not WebView2; one CPU profile and one node check.
