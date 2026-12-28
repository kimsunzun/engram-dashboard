# S93 — terminal replay and output measurements

Branch `v0.5.0/fix/terminal-replay`, cut from master bf2274917 on 2026-12-28.

## Scope

1. T-349 (1) — measure the marks of the output pause (user 2026-12-28: allowed).
2. T-347 — compare the page's heap under endless output with and without `--js-flags=--no-compilation-cache` in a test app (user 2026-12-28: allowed).
3. T-358 (1) — a replay draws each part of the history at the size it was written at.

T-289 (agents after a daemon restart) waits, by the user's word of 2026-12-28.

## Results

1. **T-349 (1), closed: the marks stay** (500,000 / 100,000 bytes, 1,024 / 256 frames). Two runs of `measure_the_marks` (release, PC idle at 2 - 5 % CPU) ended at the test's own premise: within 10 s no backlog of 4,096 bytes built up, although `cmd` wrote without end - a viewer on the same PC takes output faster than the console makes it. So the marks cost nothing there, and no throughput could be compared. They lie between VS Code's 100,000 characters and the 500K at most of xterm.js's guide (`docs/research/terminal-output-backpressure-2026-12-27.md`). Not measured: a slow viewer.
2. **T-347, measured, not built:** 60 s of endless output in a release build, one run each, private bytes of the page's renderer:

   | | before | 10 s | 30 s | 60 s | 15 s after the end |
   |---|---|---|---|---|---|
   | as built | 62 MB | 195 | 358 | 519 | 397 |
   | with `--js-flags=--no-compilation-cache` | 63 MB | 149 | 157 | 157 | 58 |

   Output at the page 503 against 638 KB/s, frame rate and start time the same (3 starts each, fresh webview folder). A forced collection freed everything in both. The flag arrives beside WebView2's own js-flags. Against it: Microsoft's page on [WebView2 browser flags](https://github.com/MicrosoftDocs/edge-developer/blob/main/microsoft-edge/webview2/concepts/webview-features-flags.md) says production apps should not use them, and no widely used product was found that sets this one. The user decides.
3. **T-358 (1):** `trd-replay-sizes.md` (ADR-0567) — reviewed, being built.
