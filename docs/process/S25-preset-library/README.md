# S25 — preset library

Agent presets: a library folder of instructions, skills, settings and preset files, read, checked and resolved by the `asset-library` crate and plugged into the daemon as the manager's launch-material source. Every claude and codex agent launches with the built-in preset `built-in/default` (「기본」, shipped in `defaults\` — ADR-0515) unless it is detached. The server stage (library presets, mounts, file operations, the library · preset · agent-preset commands) has landed; the edition-1 screens (shared parts, library slot, preset editor, agent preset slot) are built rough and wait for the user's look (`trd.md` §5-4 13); the edition-2 screens come next.

- Canonical ADRs: ADR-0311 (crate edges) · ADR-0327 · ADR-0328 · ADR-0337 · ADR-0348 · ADR-0360 · ADR-0361 · ADR-0368 · ADR-0369 · ADR-0370 · ADR-0371 (index: `docs/decisions/README.md`).
- Tracking: T-104 · T-105 · T-106 · T-107 · T-109 · T-110 · T-111 · T-233 · T-234 · T-235 · T-236 · T-238 · T-239 · T-240 · T-241.

| File | What | Status |
|---|---|---|
| `prd.md` | PRD | see its status line |
| `trd.md` | parent TRD — one item per step; step status lives in the items | in progress |
| `trd-create-body.md` | step 20 — create and start as one body | landed |
| `trd-codex-translation.md` | step 6 — codex launch materials | landed |
| `trd-asset-library.md` | step 7 — the asset-library crate | Implemented |
| `trd-daemon-wiring.md` | step 8 — plug the real launch materials into the daemon | Implemented |
| `trd-library-edit.md` | step 9a — root, edits, create, relink | Implemented |
| `trd-library-commands.md` | step 10a — library, preset and agent-preset commands, help, priming | Implemented |
| `trd-old-priming-removal.md` | remove the old priming path and the settings fragment (closes `trd.md` §2-4 item 2 — ADR-0370) | Implemented |
| `trd-launch-skip-missing.md` | T-112 — a launch skips what is absent and blocks on what exists but cannot be read (ADR-0374 · ADR-0387) | Implemented |
| `trd-library-mounts.md` | step 21 — one virtual root of named mounts (ADR-0396 · ADR-0398) | Implemented |
| `trd-file-operations.md` | step 9b — file operations, per-mount trash, emptying by direct removal (ADR-0408 · ADR-0409) | Implemented |
| `trd-file-commands.md` | step 10b — file and trash commands, shell-only `library.emptyTrash` (ADR-0419) | Implemented |
| `trd-hook-components.md` | step 22 — hook components; codex per-run trust for the hooks Engram assembles (ADR-0420) | Implemented |
| `spec-brief.html` | Korean design-review page for the screen stage — what changed since October, the screens and the decisions behind them (canonical: PRD §5-3; made on request; the md files are canonical) | review done (2026-12-10, `805e1d68`) |
| `screen-decisions-log.md` | the screen decisions of 2026-12-05 … 12-10 (OD1–OD11 and the later screen choices) with the user's words — folded into PRD §5-3 and the TRD | record |
| `manual-test.html` · `manual-test-library/` | Korean step-by-step sheet for the user's hand checks (107 checks and 3 choices; results copy out as text) and the sample library it uses — canonical rows: `docs/unverified-tests.md` | waiting for the user (2026-12-22) |
| `drift-audit-2026-11-30.md` | drift audit of the PRD / TRD against the code before the client stage | record |
| `briefing.html` · `trd-asset-library.html` | Korean explainers (made on request; the md files are canonical) — `briefing.html` is the October screen briefing, superseded by `spec-brief.html` | — |
