# Worker rules — engram-dashboard

Workers who run commands follow these in this repository.

- Do not run bare `cargo test` at the repository root — for test commands (flags · split runs) follow `.claude/skill-bindings/qa.md`.
- Do not use `--lib` or `--all-targets` on the shell package (including `-p engram-dashboard` and `--workspace`) — the built-in lib test target is built without a manifest and dies with `0xc0000139`. Run shell unit tests with `cargo test -p engram-dashboard --test lib_unit`.
- Do not launch the `engram-dashboard.exe` built by `cargo build` — it carries the release identifier and dies without a window if a release app is running. Build the shell to launch with `node scripts/build-client-shell.mjs`.
- Do not launch the app directly from the shell — launch it by the `.claude/skill-bindings/qa.md` 「GUI 실측」 (GUI measurement) procedure (build · pre-launch check · `scripts/launch-detached.ps1`).
- Do not put credentials in an agent profile's env — they are stored in plain text in `agent-profiles.json`.
- On Windows, `python` is a Store stub (exit 49) — use `py`.
- Write work output in English — code comments · documents · reports returned to main. The same holds when the brief is in Korean. If the brief sets the output language, follow it. What is written in Korean and the scope of a paragraph you edit = `CLAUDE.md` 「Language」.
