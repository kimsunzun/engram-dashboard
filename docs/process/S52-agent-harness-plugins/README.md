# S52 — agent harnesses as plugin modules, chat mode on ACP

Claude Code, Codex and later agent harnesses become plugin modules (a manifest plus optional WASM on one interface crate, `agent-harness-api`), found by a folder scan with no per-harness registration in the daemon. Chat mode runs every harness over ACP through our bridge; terminal mode keeps the PTY path and gains a plain "run a terminal program" entry.

- Deferred item and decisions so far: `docs/tracking.md` T-134.
- Research: `docs/research/acp-chat-backend-unification-2026-12-01.md` (deep) · `docs/research/agent-kind-naming-survey-2026-12-02.md` (naming).
- Explainer for the user (Korean): `2026-11-30-acp-boundary.html`.
- Spike (2026-12-02): `spike-2026-12-02.md` — ACP adapters and wasmtime on Windows, terms text.
- ADRs: ADR-0436 (agent harnesses as plugin modules, Accepted) · ADR-0437 (chat mode over ACP v1, Accepted after the spike).

## Plan

ADR for the settled direction (done: ADR-0436, ADR-0437) → Windows spike + Claude CLI redistribution terms check → PRD → TRD → structure briefing to the user (user asked for it after the TRD) → code.

## PRD

- `prd.md` — approved 2026-12-03

## TRDs

- `trd.md` — parent TRD (stages S52.1–S52.6), v9 2026-12-03, review passed (deep; v9 delta full); S52.1, S52.2 and S52.4 implemented; S52.6 re-review needed (ADR-0472)
- `trd-packaging.md` — stage TRD for S52.6 (the built-in runtime bundle, notices and docs), v6.3 · review passed · U0–U2 landed, GUI QA pending (T-228; the usage list deferred to T-223)
- `trd-harness-id.md` — stage TRD for S52.3 (S52.3a ids and the port, S52.3b the built-in plugin), v4 2026-12-03, review passed (deep)
- `trd-acp-bridge.md` — stage TRD for S52.5 (the ACP bridge and chat mode), v6 2026-12-08, review deep at the 5-round cap (Codex FIX held), user decision pending
