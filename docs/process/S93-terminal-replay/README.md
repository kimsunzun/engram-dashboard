# S93 — terminal replay and output measurements

Branch `v0.5.0/fix/terminal-replay`, cut from master bf2274917 on 2026-12-28.

## Scope

1. T-349 (1) — measure the marks of the output pause (user 2026-12-28: allowed).
2. T-347 — compare the page's heap under endless output with and without `--js-flags=--no-compilation-cache` in a test app (user 2026-12-28: allowed).
3. T-358 (1) — a replay draws each part of the history at the size it was written at.

T-289 (agents after a daemon restart) waits, by the user's word of 2026-12-28.

## Results

1. **T-349 (1), closed: the marks stay** (500,000 / 100,000 bytes, 1,024 / 256 frames). Two runs of `measure_the_marks` (release, PC idle at 2 - 5 % CPU) ended at the test's own premise: within 10 s no backlog of 4,096 bytes built up, although `cmd` wrote without end - a viewer on the same PC takes output faster than the console makes it. So the marks cost nothing there, and no throughput could be compared. They lie between VS Code's 100,000 characters and the 500K at most of xterm.js's guide (`docs/research/terminal-output-backpressure-2026-12-27.md`). Not measured: a slow viewer.
2. **T-347, resolved:** 60 s of endless output in a release build, one run each, private bytes of the page's renderer:

   | | before | 10 s | 30 s | 60 s | 15 s after the end |
   |---|---|---|---|---|---|
   | as built | 62 MB | 195 | 358 | 519 | 397 |
   | with `--js-flags=--no-compilation-cache` | 63 MB | 149 | 157 | 157 | 58 |

   Output at the page 503 against 638 KB/s, frame rate and start time the same (3 starts each, fresh webview folder). A forced collection freed everything in both. The flag arrives beside WebView2's own js-flags. Against it: Microsoft's page on [WebView2 browser flags](https://github.com/MicrosoftDocs/edge-developer/blob/main/microsoft-edge/webview2/concepts/webview-features-flags.md) says production apps should not use them, and no widely used product was found that sets this one. The user was told both and left it to Claude (2026-12-29): shipped (ADR-0570). In the build with the flag: at most 171 MB over 60 s, two runs.
3. **T-358 (1), resolved:** `trd-replay-sizes.md` (ADR-0567). QA in the release app at 3d4803e84, 120 lines compared one by one, cmd and PowerShell: rows grown, then a page reload or another slot - 0 lost (99 and 101 in the build before); the replay equal to the live view also after several changes and while printing; 200 width changes: 0.23 s later on average, one of 13 reloads 0.79 s later, the cause of that one not known. A phone was not tried (`docs/unverified-tests.md`).
4. **Why CI fails now and then** (user 2026-12-29: leave proper failures, fix the test code that is itself the problem): of the last 82 failed runs (since 2026-11-03) 52 were real and red until fixed, 29 a flaky test, 1 a download. All 8 red master runs of the last week were flaky tests, most of them fixed since. What was left is fixed in S94: `LeavePrompt` started the real client, a test counter came too late (T-362), a 5 s limit on tests that read or start much (T-308).
