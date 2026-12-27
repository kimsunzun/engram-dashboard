# S84: does the new code slow the arrival of output?

Answer: (1) the producer. The page follows the daemon; no code was changed. High confidence for that. Open: whether a 31 ms trickle costs more CPU, and whether a running new app makes slow periods more frequent (medium confidence that it does not).

## Real-clock driver test (temporary, debug build, 3 rounds, memory network, recording Channel instead of a webview)
"old" = the same driver with the batch bypassed, one message per frame. Push-to-send lag in ms, one value per round.

| Frames | old median | new median | old max | new max | messages old / new |
|---|---|---|---|---|---|
| 1 ms apart (1,000) | 0.11 0.10 0.43 | 3.29 3.30 2.62 | 0.3 0.2 25.4 | 6.3 6.3 9.2 | 1,000 / 180-223 |
| 5 ms apart (400) | 0.20 0.19 0.30 | 5.10 5.09 5.99 | 0.4 0.5 10.5 | 10.5 7.2 19.6 | 400 / 238-352 |
| 16 ms apart (300) | 0.22 0.25 0.29 | 0.22 0.24 0.28 | 0.6 1.0 10.5 | 0.4 0.5 11.8 | 300 / 300 |
| 31 ms apart (300) | 0.22 0.28 0.27 | 0.22 0.26 0.28 | 0.4 1.1 11.4 | 0.5 0.4 13.1 | 300 / 300 |

5,000 frames ready at once: old 70.8 / 62.4 / 180.1 ms, new 63.9 / 61.5 / 235.1 ms in total (third round on a busy PC); 5,000 against 720-732 messages. No frame waited longer than 5 ms + one 15.6 ms tick.
Output: slow/realclock1.txt. The test source was removed from wt6 and not kept.

## Slow prints: daemon against page
A second client at the daemon stamps every frame; the page stamps the same seq. Slowest prints of the first series, span in ms:

| Print | at the daemon | at the page | lag in the first / last fifth |
|---|---|---|---|
| new d4 | 77,056 | 77,060 | 1.0 / 2.5 |
| new d3 wide | 75,036 | 75,040 | 0.7 / 1.5 |
| new d3 narrow | 50,039 | 50,042 | 2.2 / 2.6 |
| new d2 | 18,390 | 18,394 | 0.7 / 1.9 |
| old d1 | 11,640 | 11,640 | 1.0 / 0.8 |
| old d3 | 6,943 | 6,943 | 0.7 / 0.7 |
| old d4 | 5,168 | 5,168 | 0.6 / 0.6 |

Second series: the same 2,000 lines, turn about, by an agent the page shows, an agent no window shows, and a reference daemon with no app attached (an old or new app still ran beside it). 234 prints per cell.

| | median old / new | prints of 3.5 s or more, old session (s) | new session (s) |
|---|---|---|---|
| shown | 452 / 376 ms | 62.7 42.0 33.4 32.9 13.5 5.2 3.8 | 106.1 54.1 15.1 12.7 9.1 7.4 6.0 4.4 3.9 |
| no window | 281 / 291 ms | 15.5 10.9 | 91.5 35.4 21.2 5.6 4.9 |
| reference daemon | 275 / 291 ms | 6.4 5.6 5.2 | 37.2 9.9 5.7 5.2 4.4 4.2 |

- The old build has 33-63 s prints too; a 60-second print is not new.
- Output that never passes the shell's driver or a page is as slow (91.5 s, 37.2 s). Slow prints ran at about 97-100 % PC load, mostly rustc, link and qemu of other sessions.
- The gaps at the daemon do not sit on timer ticks; they spread from under 1 ms to over 60 ms (gaps.mjs).
- Single frames came late at the page on both builds (max 94 ms old, 179 ms new), without the lag growing.
- New sessions saw more slow prints, also at the reference daemon (6 against 3), which does not run the changed code. Either the load differed or the running app adds to it; not separated.

## Trickle: one line every 5 / 16 / 31 ms, 300 lines, CPU of app + webview + gpu in ms
Rounds c1-c3, then e1-e2 (stopped early at the wrap-up).

| Every | old | new | mean old / new | messages old / new |
|---|---|---|---|---|
| 5 ms | 1203 937 1360 578 1063 | 1360 1250 844 422 1078 | 1028 / 991 | 465-481 / 254-260 |
| 16 ms | 3672 2594 3282 812 1610 | 4344 3610 2469 875 1688 | 2394 / 2597 | 593-605 / 594-603 |
| 31 ms | 3687 3766 4094 2141 875 | 4610 5266 4391 2218 1469 | 2913 / 3591 | 599-604 / 474-604 |

Arrival at the page keeps the daemon's pace on both. At 31 ms new is higher in all five rounds (+23 %). The difference is in the webview and gpu, not the app (388 against 416 ms). Load was not equal, the gpu read about 0 in e1-e2 on both builds, and idle runs alone vary by up to 500 ms. No mechanism was found: one line gives the same number of messages. This is open.

## Go on
bash C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/coder84/live/trickle3.sh   (about 15 min; needs a quiet PC and no other release app)

## State
wt6: no uncommitted files. Apps and daemons of this work are stopped. C:/Users/kimsunzun/AppData/Local/Temp/claude/s/186394246258/scratchpad/coder84/target (debug build, about 20 GB, can be deleted) is left.
Deviations: the slow-print watch took about 2.5 hours instead of one, with a second agent, a reference daemon and a 10 s CPU sampler beside it; prints ran one at a time.
