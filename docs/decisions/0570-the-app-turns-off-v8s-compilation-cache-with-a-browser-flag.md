# ADR-0570: The app turns off V8's compilation cache with a browser flag

- Status: Accepted (2026-12-29, basis: measured in the release app, S93; the user was told what the flag does and Microsoft's advice against flags and said 「ㅇㅇ 알아서하고」 2026-12-29)
- Related: ADR-0054 (every window of one data folder gets the same browser arguments) · ADR-0283 (the constant and the finishing step) · ADR-0560 (output reaches the page in messages under 1,024 bytes) · `docs/process/S93-terminal-replay/README.md` (numbers) · tracking T-347

## Context
While a terminal wrote without end, the page's memory grew by megabytes a second and came back only at a forced collection. Tauri hands a message under 1,024 bytes to the page by running a new script that holds the bytes, and V8 keeps every script it compiled in case it runs again. Ours never do.

## Decision
`WEBVIEW2_BROWSER_ARGS` carries `--js-flags=--no-compilation-cache`. It works on Windows only; elsewhere Tauri ignores browser arguments.

## Rejected alternatives
- **Leave it until Tauri changes** (tauri#12724, open) — 62 to 519 MB in 60 s of output. Grounds: measured.
- **Larger messages, fetched by the page instead of run as a script** — a fetched body has no order against events (ADR-0560), and tauri#16786 measured 2.2 to 2.6 ms for each fetch. Grounds: code, numbers of that pull request.
- **Collect garbage from outside at intervals** — a workaround; the page has no call for it. Grounds: weak.

## Rationale
60 s of endless output, one run each: 519 MB without the flag, 157 MB with it, 58 MB 15 s after the end. Output rate, frame rate and start time were not worse.

## Consequences / invariants
- Microsoft advises against browser flags in production apps, since a flag can change or go at any time. The app already passed two. A flag that is gone brings the old growth back; that V8 only ignores an unknown flag was not checked here.
- No widely used product was found that sets this flag.
- Check again at a Tauri update that changes how a Channel delivers small messages; then the flag can go.
- Not measured: a start with a warm webview folder, more than 60 s, several busy terminals, memory growth on other systems.
