# S52 — agent harnesses as plugin modules, chat mode on ACP

Claude Code, Codex and later agent harnesses become plugin modules (a manifest plus optional WASM on one interface crate, `agent-harness-api`), found by a folder scan with no per-harness registration in the daemon. Chat mode runs every harness over ACP through our bridge; terminal mode keeps the PTY path and gains a plain "run a terminal program" entry.

- Deferred item and decisions so far: `docs/tracking.md` T-134.
- Research: `docs/research/acp-chat-backend-unification-2026-12-01.md` (deep) · `docs/research/agent-kind-naming-survey-2026-12-02.md` (naming).
- Explainer for the user (Korean): `2026-11-30-acp-boundary.html`.

## Plan

ADR for the settled direction → Windows spike + Claude CLI redistribution terms check → PRD → TRD → structure briefing to the user (user asked for it after the TRD) → code.

## TRDs

- none yet
