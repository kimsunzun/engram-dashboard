# ADR-0441: Harness ids reach the stack through one injected registry port with owned handles, case-folded ids, reserved built-in ids and door refusals that keep today's wording

- Status: Accepted (2026-12-03, basis: S52.3 stage TRD `docs/process/S52-agent-harness-plugins/trd-harness-id.md` v4 — deep review PASS (Claude lead + behaviour-neutrality lens, Codex cross-family) after 4 rounds) · partly replaced by ADR-0448 (decisions 3, 6 and 7 door wording, policy home and bus names) · partly replaced by ADR-0516 (the exception file shrinking at S52.6)
- Related: Amends ADR-0348 (decision 4 policy home) · Amends ADR-0367 (decisions 1 and 3 settings seam) · ADR-0436 · ADR-0438 · ADR-0439 · ADR-0440 · ADR-0398 · ADR-0082 · ADR-0209 · ADR-0279 · ADR-0311 · Amended by ADR-0448 (decisions 3, 6 and 7 door wording, policy home and bus names) · Amends ADR-0279 (decision 2 shell word check) · Amended by ADR-0516 (the exception file shrinking at S52.6)

## Context
S52.3 moves every place that turns a backend word or an `AgentCommand` variant into behaviour onto harness ids: protocol `AgentBackendKind`, the agent command enum and `LLM_BACKEND_POLICY`, the daemon's spawn conversions, `backend_for` and the usage/settings registries, the asset library's `AgentBackends`. The stage is split: S52.3a moves the ids with no behaviour change (today's claude/codex code registered as native harnesses), S52.3b moves the terminal policy into the built-in plugin.

## Decision
1. **One injected port.** The agent crate defines `HarnessLookup` (no async runtime): `get(id, &CallCtx)` → an owned handle or a typed `HarnessUnavailable` (`Unknown`, `Loading`, `NotYetSupported` in S52.3a, `Error`, `Disabled`), and `list()`. It is injected, never global. `get` waits for `Loading` at most 2 s or the caller's deadline, never on an async task. An activation resolves its handle once and keeps it; profile-level queries go through the port; an unavailable harness makes a wake fail with its reason (ADR-0082).
2. **Ids.** Lowercase ASCII; every entry folds case and trims, as today's word entries do. `claude` and `codex` are reserved for the built-ins (a plugin claiming one is that plugin's error); `shell` is reserved for `Program` launches, which never consult the port.
3. **Doors.** An unknown id — and in S52.3a a plugin harness — is refused at the wire, `agent.new`, `agent.spawnInto` and `CreateProfile` with today's unknown-backend wording, before any policy check and without waiting. The daemon is the one authority; the shell's own pre-check goes.
4. **Trait shape settled once.** Methods that will reach a guest take `&CallCtx` and return `Result<_, HarnessCallError>` (`Refused` keeps today's native errors, `Unavailable` for busy/deadline/trap/disabled). The live endpoint and bearer never reach a guest.
5. **Settings seam** (amends ADR-0367 decisions 1 and 3): the asset library asks through the port — `Unknown` (today's unknown-word problem) | `Unavailable(reason)` (a notice, never a typo) | `Ready(view)`; tag classification uses the no-wait known-id check.
6. **Policy home** (amends ADR-0348 decision 4): `llm_create` comes from the admitted registry entry — native registrations declare today's values, plugins their manifest; an unknown id is refused. The callers stay today's. Whether a plugin's denial also blocks human doors is a user decision before plugin harnesses become selectable (ADR-0279 decision 4).
7. **Behaviour-neutral bus.** Flag names (`--backend`, `--output_format`) and defaults stay in S52.3a; `agent.spawn --cwd` gains an optional `--backend` and still creates `claude` without it (ADR-0348 decision 3); a mode the harness cannot launch is refused before a profile is stored.
8. **Grep gate.** A case-insensitive `claude|codex` check over product code with a checked-in exception file built from a real run; each entry names its reason and the stage that ends it.

## Rejected alternatives
- One stage for ids and the plugin move — a rename slip and a policy change could not be told apart in review or QA (review).
- A global registry — tests could not inject a fake (ADR-0367 decision 3, code).
- Checking only the id's form at the doors — a typo would get the policy refusal's wording and `CreateProfile` would store a profile that never wakes (review, code).
- A shell-side known-id check — a stale list refuses a valid id (review).
- Renaming the bus flags in S52.3a — an LLM-visible change without the user (review; kept as a question).

## Rationale
The stage TRD's deep review (three reviewers, four rounds) traced every word entry, policy caller and dispatch site in the code.

## Consequences / invariants
- New code that needs a harness takes an injected `&dyn HarnessLookup` or a handle from the activation; nothing looks harnesses up through a global.
- Adding an id entry point means adding case folding and the door refusal with today's wording, with a test.
- The exception file shrinks at S52.3b, S52.5 and S52.6.
