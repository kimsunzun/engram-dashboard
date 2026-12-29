# Measured: a chat that stays quiet for 50 ms after each drawing (S90 item 13)

2026-12-30 · production bundle, headless Edge 159 with the GPU (ANGLE d3d11), i7-10700, other programs in use. 200 messages 20 ms apart into a conversation of 100 or 300 turns; the builds alternate, three runs each. Not measured in WebView2.

## Main thread

Busy share per run, and drawings a second. The chat's input box was below the visible part of the page in this set, so its key times are left out.

| Turns | Wait (ms) | Busy % | Drawings/s | Last message to last drawing (ms) |
|---|---|---|---|---|
| 100 | 0 (before) | 57 / 73 / 63 | 50 | 9 / 19 / 41 |
| 100 | 50 | 31 / 35 / 35 | 17.5 | 38 / 55 / 29 |
| 100 | 100 | 22 / 22 / 25 | 9.6 | 95 / 85 / 92 |
| 300 | 0 (before) | 100 / 90 / 91 | 44 | 49 / 33 / 30 |
| 300 | 50 | 60 / 53 / 64 | 17 | 28 / 51 / 51 |
| 300 | 100 | 49 / 45 / 52 | 9.3 | 54 / 80 / 40 |

## From the key to the letter on the screen

Event Timing (8 ms steps), page fully visible, 51 keys per case, median / p95 in ms.

| Turns | Typing in | 0 (before) | 50 |
|---|---|---|---|
| 100 | the chat's box | 32 / 56 | 40 / 56 |
| 100 | another field | 40 / 64 | 32 / 56 |
| 300 | the chat's box | 48 / 80 | 32 / 64 |
| 300 | another field | 56 / 88 | 40 / 72 |

At 100 turns there is no difference to see. At 300 turns a letter comes about 10 ms sooner on average; the machine was often busier in the runs without the wait, so take the size of it as rough. A trace of 10 keys shows the letter in a frame of its own in 8 of them: it does not wait for the chat's next drawing.

## Choice

50 ms: it takes about a third to a half off the main thread and still draws 17 times a second. 100 ms gives a key little more, halves the drawings and shows the end of an answer later.

One drawing cost about 13 ms at 100 turns and 20 ms at 300 here (busy share / drawings a second), less than the 39 and 78 ms of S76, which were taken on a busier machine.
