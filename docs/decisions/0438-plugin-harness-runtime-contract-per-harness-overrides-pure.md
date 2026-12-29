# ADR-0438: Plugin harness runtime contract: per-harness overrides, pure guest calls under fuel and a 5 s cap, a secret rule, named host mechanisms

- Status: Accepted (2026-12-03, basis: S52 parent TRD `docs/process/S52-agent-harness-plugins/trd.md` v8 — deep review PASS (Claude lead + API-contract lens, Codex cross-family) after 8 rounds; spike `spike-2026-12-02.md`) · partly replaced by ADR-0439 (decisions 4 and 5 file check and fallbacks) · partly replaced by ADR-0579 (decision 6 list of host mechanisms) · partly replaced by ADR-0590 (decision 6 list of host mechanisms)
- Related: Amends ADR-0436 (agents.json migration in Consequences) · ADR-0437 · ADR-0082 (resume policy) · ADR-0209 (fail-closed control channel) · ADR-0231 (queued-input acks) · ADR-0367 (backend words) · ADR-0398 (unreleased formats) · Amended by ADR-0439 (decisions 4 and 5 file check and fallbacks) · Amended by ADR-0579 (decision 6 list of host mechanisms) · Amended by ADR-0590 (decision 6 list of host mechanisms)

## Context
ADR-0436 made every agent harness a plugin module but left the contract open. The S52 TRD review showed what that contract has to carry (today's 22-method backend seam, launch kits, usage probes, settings checks, mail axes) and what it must never allow (a plugin stalling or crashing the daemon, a bearer token reaching a guest, a launch without its control channel). Later stages and third-party plugins build on these rules.

## Decision
1. **One host class, per-harness overrides.** The host's `PluginHarness` answers every function from manifest defaults; a guest answers only the (harness id, function) pairs it lists in `overrides()`. Every export takes the harness id first, so one module serves several harnesses. The plugin-side trait `AgentHarnessPlugin` lives in `agent-harness-api`; the host trait `AgentHarness` (host types) lives in the agent crate.
2. **Guest calls are pure and short.** Processes (CLIs, adapters, usage probes) always run in the host from a spec the guest returns (`usage-probe-spec` with ordered steps, then `usage-parse`). Host imports never spawn processes and are bounded (file reads ≤ 1 MiB with a 1 s timeout on one helper per plugin, directory lists ≤ 4,096, a bounded log queue).
3. **Budgets.** Fuel bounds guest compute; a 5 s wall-clock cap per call bounds import loops. Either is a trap; three counted traps a minute disable the plugin. Cap traps spent mostly in file imports are not counted.
4. **Secret rule.** Guest inputs are built before token injection; file imports refuse the Engram data folder (canonicalised paths, own plugin folder allowed); env imports drop `ENGRAM_*`; the host refuses any guest-bound string containing a live bearer value; token placeholders carry a per-launch nonce.
5. **Fail-closed launches.** Launch-side calls of a loading or disabled plugin fail the spawn; only `permission-answer` and usage fall back to defaults.
6. **OS-bound behaviour as named host mechanisms** chosen in the manifest with vendor knowledge only in parameters (`pid-json`, `held-file-thread-id`, `turn-leftover-sweep`); the kind list freezes with the WIT.
7. **Versioning.** The WIT grows until the first `v*` tag that ships it; the version is read from a custom section and must equal the manifest `api`.
8. **Ids.** Built-in harness ids stay `claude` and `codex` (display names "Claude Code", "Codex"); asset-library words, built-in settings sections, preset tags and prompts keep working.
9. **Resume.** A chat resume failure follows ADR-0082: reported, session kept, no automatic fresh session.
10. **Profiles** (amends ADR-0436 Consequences): `agent-profiles.json` is unreleased, so its shape changes with no migration (ADR-0398); v0.4.0's `agents.json` was already dropped by ADR-0314.

## Rejected alternatives
- **Guest-run probes through a `run-probe` import** — a probe takes seconds; under a per-call time budget it traps and disables the built-ins, and it holds the plugin lock for every harness of the module (review round 1).
- **Wall-clock epochs alone** — slow disks trap healthy guests (round 3). **Fuel alone** — import loops run unbounded (round 4). Both together close both.
- **Per-plugin `overrides()`** — a module with two harnesses cannot keep manifest defaults for one of them (round 1, raised by two reviewers).
- **Renaming the built-in id to `claude-code`** — silently stops the `claude:` sections in `builtin/settings/default.yaml`, preset tags and prompts from applying (round 2).
- **Falling back to manifest defaults for launch calls of a disabled plugin** — launches an agent without its control channel (ADR-0209) (round 2).

## Rationale
The deep review (three reviewers, two model families) converged on these rules over eight rounds; each rejected alternative above is a concrete failing scenario a reviewer traced. The spike measured the costs: a host→guest call ~0.1 µs, instantiation 24–49 µs, a trapped instance replaced cheaply (W1–W3), and WASI 0.2 has no process interface, so host-run processes are the only option anyway (W4).

## Consequences / invariants
- Adding a harness never needs daemon code unless it needs a new host mechanism kind.
- No code branches on a harness id outside the grep-gate exceptions listed in the TRD (S52.3).
- A test plugin per failure mode (`panic`, `spin`, `spin-imports`, `grow`, `reads-data-dir`, `api-mismatch`, `bad-manifest`) keeps these rules executable.
