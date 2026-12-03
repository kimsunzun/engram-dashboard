# S52.3 stage TRD — harness ids through the stack

- Status: v1 · 2026-12-03 · parent `trd.md` v9 §5 S52.3 (its decisions and boundaries hold) · canon ADR-0436, ADR-0438, ADR-0439, ADR-0440
- Reference to update: `docs/reference/architecture.md` — the harness registry port (agent crate ↔ plugin-host ↔ daemon) as a cross-crate contract.

## 1. Scope

The parent item: rename `AgentBackend` → `AgentHarness`; profile, wire, bus and frontend carry harness ids; the create menu and `agent.new` / `agent.spawn` / `agent.spawnInto` take a harness id; the LLM policy reads `llm_create`; the built-in plugin `plugins/builtin-agent-harnesses` carries the claude and codex terminal policy; native per-backend code shrinks to named mechanisms; chat keeps running through `chat.legacy` until S52.5; the plain terminal program entry (R9); `src/harnessDisplay.ts`; the grep gate. Plus the hand-overs from S52.1 and S52.2 in the parent item.

The code survey (2026-12-03) measured: 22 trait methods on `AgentBackend` (about half map to a WIT export or a manifest field, the rest are legacy chat or host work); 14 `SettingsCheck` methods; four word-to-variant places (protocol `AgentBackendKind`, agent `commands.rs` `AgentBackend` enum + `backend_command` + `LLM_BACKEND_POLICY`, daemon `connection_core.rs` `spawn_command_for` / `spawn_command_to_wire` / the `SpawnByCwd` match, agent `backend/mod.rs` `backend_for` + the usage/settings registries); 37 non-test files the grep gate flags today; no existing UI text calls an agent kind 「백엔드」.

### Parent item (moved here from `trd.md` §5 S52.3)
- Rename `AgentBackend` → `AgentHarness` (host trait in `harness.rs`), 「에이전트 하네스」 in UI text (R1).
- Profile/wire/bus/frontend to harness ids (§3.4); create menu and `agent.new`/`agent.spawn`/`agent.spawnInto` take a harness id; the LLM policy reads `llm_create`.
- `plugins/builtin-agent-harnesses`: the `claude` and `codex` terminal policy (materialize, terminal-launch, resume-failure-kind, settings-*, usage-probe-spec/usage-parse); native per-backend modules shrink to the named mechanisms; chat keeps running through `chat.legacy` until S52.5.
- The plain terminal program entry (R9) in the UI and as an LLM command; `src/harnessDisplay.ts`.
- Done when: terminal mode for claude and codex behaves as before (existing tests + live terminal lanes, AC11); AC9; AC7 in full (UI); the grep gate passes.
- Grep gate: no `"claude"`/`"codex"` literal or variant in daemon, agent manager/session/commands, protocol, src-tauri and `src/`, except — permanently: `src/harnessDisplay.ts`, the v0.4.0 usage-slot reader, `builtin/` and `prompts/` content (ADR-0367 decision 5), tests; until S52.5: the legacy chat modules (`backend/claude` stream-json parts, `backend/codex` transport/decoder/protocol); until S52.6: the usage slot UI and its subscription mapping (`UsageSlot.tsx`, `usageCommands.ts`, `src-tauri/src/daemon_client/usage_interest.rs`). Each later stage shrinks the list.

### Hand-overs received
- Handed over from S52.1: `folder-listing.texts` is passed whole and can exceed the 64 MiB store — decide lazy reads vs a byte cap with a partial notice; `FrontMatterParser` moved to the guest may diverge from the host's parser — decide placement; guests size the command line assuming wrapping on Windows; the host refusal is stricter than today for `extra_args` (two-or-more `%`, odd `"`) — record it as an intended change (T-102).
- Handed over from S52.2 (CI fix): the file-import exception of the trap count is unit-tested on `trap_counts` only — nothing checks end to end that `run()` hands the recorded file time to it, and that time leaves out copying a large listing into guest memory; look again when the settings folder walk lands.
- Handed over from S52.2: `portable-pty` 0.8.1 has no raw-argument API — the shim line (`LaunchCommand::ConsoleLine`) needs its own path into ConPTY spawns; the spawn/settings wait for a `Loading` harness (§4.1, up to 2 s) does not exist yet — `call()` fails at once; the secret-rule bearer check on guest-bound strings is still to build, before launch data reaches a guest; queued calls still run to the end at shutdown (≤ 4 × 5 s); the store limits (ADR-0440) were measured on the test plugins — re-measure on the built-in plugin; modules load one plugin after another (ten test plugins ≈ 28 s, trapping ones ≈ 3 s each); a disabled harness is shown like an uninstalled one (greyed in the create menu with its reason, running agents untouched) with one error notification and a restart action when it is switched off — VS Code's extension-host pattern; user 2026-12-03 agreed to keep it simple and to leave caller-deadline cuts uncounted (ADR-0439 decision 6).

## 2. Two sub-stages (main decided — each lands green)

| Sub-stage | What | Behaviour |
|---|---|---|
| **S52.3a — ids and the port** | `AgentHarness` host trait (renamed, same methods); a registry port in the agent crate (`HarnessLookup`: id → owned `Arc<dyn AgentHarness>` + state, list) that the daemon fills; built-ins registered as **native harnesses** under ids `claude` / `codex` (today's code behind the trait); profile, wire, bus, frontend and the asset library's settings view move to harness ids; `harness.list` feeds the create menu; plain terminal program entry; `harnessDisplay.ts`; `llm_create` policy; the grep gate. | Unchanged for claude and codex (terminal and chat). |
| **S52.3b — the built-in plugin** | `plugins/builtin-agent-harnesses` (claude + codex terminal policy: materialize, terminal-launch, resume-failure-kind, settings-*, usage-probe-spec/parse); `PluginHarness` implements `AgentHarness` from manifest defaults + guest overrides; the registry serves the plugin instead of the native harness for terminal mode; native code shrinks to the named mechanisms (`pid-json`, `held-file-thread-id`, `turn-leftover-sweep`) + `chat.legacy`; the secret rule's bearer check; the shim launch through `LaunchCommand::ConsoleLine` into ConPTY. | Terminal mode behaves as before (existing tests + live terminal lanes, AC11). |

Why split: S52.3a is a wide rename with no behaviour change, checkable by the existing tests; S52.3b changes where the policy runs and is checked by the live lanes. Doing both at once puts ~60 files and a runtime move in one review. Rejected: one stage (review and QA cannot tell a rename slip from a policy change).

## 3. Contracts

### 3.1 Host trait and registry port (agent crate, S52.3a)
- `AgentHarness` = today's `AgentBackend` methods, renamed; legacy chat methods stay until S52.5. `backend_for(&AgentCommand)` becomes a lookup through the port.
- `HarnessLookup` (agent crate, no wasmtime / tokio — gate 7): `get(id) -> Result<Arc<dyn AgentHarness>, HarnessUnavailable>` where `HarnessUnavailable` = `Unknown` | `Loading` | `Error(reason)` | `Disabled(reason)`; `list() -> Vec<HarnessListing>` (the S52.2 read port grows into this). Spawn and settings queries wait for `Loading` up to the shorter of 2 s and the caller's remaining budget (parent §4.1), then fail `HARNESS_LOADING`. Every port call that reaches a guest carries the caller's deadline (ADR-0439).
- The asset library's `Backends` reads the same port (`for_word` → `get(id)`'s settings view); it cannot name plugin-host (ADR-0311).
- The daemon builds one registry: native harnesses (S52.3a) or plugin harnesses (S52.3b) under the same ids; plugin-host gains the agent-crate dependency in S52.3b only (ADR-0439).

### 3.2 Wire, profile, bus (S52.3a)
- Profile: `AgentCommand` → `AgentLaunch` = `Harness { harness: String, mode: Terminal | Chat, extra_args }` | `Program { program, args }` (parent §3.4). `agent-profiles.json` keeps `schema_version` 1, new shape, no migration (ADR-0398); an old dev file is copied aside as corrupt on first save.
- Wire: `AgentSpawnCommand` / `AgentBackendKind` become harness-id strings checked against the registry; `PROTOCOL_VERSION` 9 → 10. (`AgentStatus::Preparing` is S52.4.)
- Bus: `agent.new --harness <id> [--mode terminal|chat]`, `agent.spawn` and `agent.spawnInto` take `--harness` (the cwd form keeps today's default `claude` when omitted — an LLM-visible default, see §6); `usage.get` / `usage.refresh` take a harness id; `agent.newProgram --program <p> [--args …]` for R9 (name per `llm-command-conventions.md`). Command catalog generation bumps.
- LLM policy: `LLM_BACKEND_POLICY` is replaced by the manifest's `llm_create` (unknown id → refused, fail-closed as today).

### 3.3 Frontend (S52.3a)
- The create menu is built from `harness.list` (one entry per harness × mode, plus the plain program entry); a harness that is `Error`/`Disabled` shows greyed with its reason, `Loading` shows greyed with a spinner; running agents are untouched. One error notification when a harness turns `Disabled`, with a restart-daemon action (VS Code extension-host pattern; user 2026-12-03).
- `src/harnessDisplay.ts` is the one table naming ids: titles, mascots, tints, vendor icon colours (moved from `richBranding.ts`, `ClaudeMascot.tsx`, `CodexMascot.tsx`, `VendorIcon.tsx`, `theme.css` vendor variables); unknown ids use the manifest `display` (icon data URI from `harness.list --icons`) or a neutral look.
- i18n: menu strings become per-mode templates over the harness display name; the dead `--font-claude-*` variables go.

### 3.4 Grep gate (S52.3a, CI)
No `"claude"` / `"codex"` literal or `Claude` / `Codex` variant outside the exceptions in daemon, agent (manager, session, commands, launch, profile), protocol, src-tauri, `src/`. Exceptions — permanent: `src/harnessDisplay.ts`, `builtin/`, `prompts/`, tests; until S52.5: `backend/claude` (one file mixes terminal and stream-json — the whole folder is excepted until then), `backend/codex` transport/decoder/protocol; until S52.6: the usage chain — `SlotContent::Usage` and its src-tauri files (`layout/{commands,types,tab_name,apply}.rs`, `state/convert.rs`, `commands/layout.rs`, `bindings/SlotContent.ts`, `daemon_client/usage_interest.rs`, `capabilities/usage-links.json`), `UsageSlot.tsx`, `usageCommands.ts`, `usageStore.ts`, `viewStore.ts`, `tabCommands.ts`, `slotContentCommands.ts`'s usage part; experiment bins under `daemon/src/bin` and `daemon/src/experiment` (real-claude experiments, not product code). Each later stage shrinks the list.

### 3.5 Built-in plugin (S52.3b)
- `plugins/builtin-agent-harnesses` (wasm32-wasip2, not a workspace member) built by `scripts/build-plugins.mjs` into `<repo>/plugins/builtin-agent-harnesses/harnesses.wasm`; manifest per parent §3.3 with ids `claude`, `codex`.
- Moves into the guest: launch materials and args (`materialize`, `terminal-launch`), `resume-failure-kind`, the 13 `settings-*`, `usage-probe-spec` / `usage-parse`. Stays native: the three named mechanisms, `chat.legacy` (S52.5 removes it), hook trust hashing if the guest cannot do it purely.
- Hand-overs settled here: `folder-listing.texts` stays whole but capped at 8 MiB per call with a partial notice (the store is 64 MiB); `FrontMatterParser` moves to the guest (one parser per harness; the host's stays for the asset library); guests size the command line assuming Windows wrapping; the stricter host refusal for `extra_args` (two-or-more `%`, odd `"`) is recorded as an intended change (T-102); the secret rule's bearer check runs on every guest-bound string before S52.3b's first launch call; the shim line reaches ConPTY through a raw-command path (portable-pty has no raw-arg API — a platform helper builds the `CommandBuilder` from `ConsoleLine`); store limits re-measured on the built-in plugin; the epoch ticker runs only while a call is in flight; at shutdown, queued plugin calls are answered `Stopped` instead of run.

## 4. Test plan
- S52.3a: the existing workspace tests (behaviour unchanged) + new tests for the port (unknown/loading/error/disabled, the 2 s loading wait), profile shape round-trip, wire id validation, `llm_create` policy, the create menu from `harness.list` (vitest), the grep gate in CI; GUI check: create menu (dark), greyed broken test plugin with its reason, plain program entry; the claude and codex live lanes (paths touched).
- S52.3b: plugin unit tests on the host (the plugin crate's own tests in CI), launch argv golden tests compared before/after (`launch_argv_golden.rs`), settings-* parity tests (native vs guest on the same fixtures), usage probe smoke, the live terminal lanes (AC11), AC9, AC7 UI half.

## 5. Decisions
Main decided: the two sub-stages; native harnesses behind the port in S52.3a; `HarnessLookup` returns owned handles and a typed unavailability; the grep-gate exception list above (wider than the parent's for the usage chain, which S52.6 rewrites); experiment bins excepted; the `folder-listing.texts` 8 MiB cap; the guest owns its front-matter parser; disabled harness shown like an uninstalled one with one notification (user agreed 2026-12-03).
To confirm with the user (default goes ahead): `agent.spawn` by cwd without `--harness` keeps creating `claude` (today's behaviour, ADR-0348) vs requiring `--harness`.
Removed: the `GeminiBackend` stub (not dispatched, no `AgentCommand` variant).

## 6. Risks
- Widest refactor of the topic (~60 files in S52.3a); kept behaviour-neutral and checked by the existing suite before S52.3b moves any policy.
- The dev roster resets once (profile shape).
- settings-* parity: the guest re-implements host logic; parity tests on shared fixtures guard it.

## 7. Review record
