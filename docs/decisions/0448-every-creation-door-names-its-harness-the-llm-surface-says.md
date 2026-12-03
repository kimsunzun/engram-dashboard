# ADR-0448: Every creation door names its harness, the LLM surface says harness instead of backend, and there is no LLM creation policy

- Status: Accepted (2026-12-04, basis: user decisions in the 2026-12-04 S52.3 review conversation — 「안적으면 거절해. 뭘띄우는지 알아야되잖아.」 · 「애초에 backend 라는 단어 자체를 나올 여지를 없애면 예외처리가 필요없잖아」 · 「구지 없어도 될것같은데」 → 「ㅇㅇ 없애도록해」; recorded in `docs/process/S52-agent-harness-plugins/trd-harness-id.md` §3.4 and §5)
- Related: Amends ADR-0348 (decision 3 bus spawn backend and decision 4 policy doors) · Amends ADR-0441 (decisions 3 and 6 door wording and policy home) · Amends ADR-0279 (decisions 1, 3 and 4 policy wall) · ADR-0436 · ADR-0437 · `crates/engram-dashboard-agent/src/commands.rs` (`verb_spawn` · `create_and_start` · `LLM_BACKEND_POLICY` · `llm_creation_refusal`) · `crates/engram-dashboard-daemon/src/connection_core.rs` (`SpawnByCwd` arm) · `crates/engram-dashboard-cli/src/bin/engram.rs` (`unknown_argument`) · `prompts/engram-help.md`

## Context
S52.3 moves agent creation from two fixed backends (claude, codex) to harness ids that plugins can add. Three leftovers of the two-backend era came up in the 2026-12-04 review of the open questions in the stage TRD:

- Bus `agent.spawn --cwd` had no backend argument at all and always created claude (ADR-0348 decision 3). The stage TRD added an optional `--backend` that still defaulted to claude. Every other creation door already refuses a missing backend (`MISSING_BACKEND`): the user ruled on 2026-09-07 that a missing backend is an error and made `agent.new --backend` required on 2026-09-08.
- The LLM command surface kept the words `--backend` / `--output_format` while code and UI move to 「에이전트 하네스」 (`AgentBackend` → `AgentHarness`). The TRD default was to keep the names.
- `LLM_BACKEND_POLICY` (ADR-0279, homed by ADR-0348 decision 4, moved to a per-harness `llm_create` field by ADR-0441 decision 6) has allowed both built-ins since it was written and has never refused a request. Because the `SpawnByCwd` door does not know its caller (ADR-0279 decision 4), a harness declaring `llm_create = false` would have been closed to humans too.

## Decision
1. **Bus `agent.spawn --cwd` requires the harness.** Omitting it is refused with the missing-harness error before anything is created, like `agent.new`, `agent.spawnInto`, `SpawnByCwd` and `CreateProfile`. No creation door picks a harness on the caller's behalf.
2. **The LLM surface says harness, with no alias.** `--backend` → `--harness`, `--output_format` → `--mode`, `preset.setBackend` → `preset.setHarness`, `MISSING_BACKEND` → `MISSING_HARNESS`, and `prompts/engram-help.md` changes with them. The old names are not accepted: an old flag gets the CLI's ordinary unknown-argument `BAD_ARGS`, with no special handling. Done in S52.3a with the rest of the rename.
3. **No LLM creation policy.** `LLM_BACKEND_POLICY`, `llm_creation_refusal`, the `llm_create` manifest field and listing column, and the policy checks at `agent.new`, `agent.duplicate`, bus `agent.spawn` and `SpawnByCwd` are removed. An unknown or unavailable harness id is still refused by the registry port (ADR-0441 decisions 2 and 3), which is what keeps the doors fail-closed. ADR-0279 decision 2 (the shell slot-spawn path) stands; its decision 4 (no caller axis) no longer has a trigger, because nothing is closed to the LLM.

## Rejected alternatives
- Keep `agent.spawn --cwd` creating claude when the harness is omitted (the stage TRD default) — with plugin harnesses a silent default picks one of many; it was the one exception to the user's 2026-09-07/08 rule (rejected directly by the user).
- Rename and keep the old names as accepted aliases, as cobra-based CLIs do with deprecated flags — LLM callers read `engram-help.md` each session, so once the word is gone nothing produces it; the CLI already refuses undeclared flags (code: `unknown_argument`) (rejected directly by the user).
- Keep the names `--backend` / `--output_format` — the one place left saying backend after the rename (rejected directly by the user).
- Keep `llm_create` and close only LLM doors, adding a caller axis to `SpawnByCwd` (Claude's first recommendation) — no harness has ever needed to be closed (code: the table allowed both since ADR-0279; ADR-0279 Context records zero refusals); the peers looked at put spawn limits on the caller's side (Claude Code agent `tools: Agent(<types>)` allowlist — third-party mirror, not checked in the official docs; OpenClaw spawn allowlist) and no target-side "an LLM may not create me" flag was found in one search (rejected directly by the user).
- Keep `llm_create` with today's shared door — a harness declaring `false` could not be created by anyone (code: `SpawnByCwd` serves both the screen and `agent.spawnInto`).

## Rationale
- Measured on 2026-12-04: `prompts/engram-help.md` documents only `agent.spawn --target`, so requiring the harness on `--cwd` breaks no documented LLM usage; it carries `--backend` on eight lines (`agent.new`, `agent.spawnInto`, `usage.get`, `usage.refresh`, `preset.add`, `preset.setBackend`, `preset.previewFolder`).
- The S52.3a rename already bumps the command catalog version and touches every flag declaration, so the surface rename costs no extra stage.
- The principle 「최소한만 막기」 (CLAUDE.md): a check that has never refused anything and has no requested use is removed; it can come back when a harness needs it, on the caller side.

## Consequences / invariants
- S52.3a: `verb_spawn` / `create_and_start` refuse `cwd` without a harness; door tests cover it. The WIP branch `wip/s523a-rust-partial` predates this ADR and may still default to claude.
- S52.3a: flag and verb declarations, `prompts/engram-help.md`, error codes and their tests use the harness words; a grep of the LLM-visible surface for `backend` finds nothing.
- The daemon test `every_wire_backend_declares_an_llm_policy` and the per-door policy tests are deleted, not moved onto the registry; `harness.list` rows carry no `llm_create`.
- Bringing back a creation limit later means a new ADR with a caller-side design (who may spawn what), not a per-harness flag.
