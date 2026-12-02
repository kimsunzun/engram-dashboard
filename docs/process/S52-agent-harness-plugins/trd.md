# S52 TRD — agent harnesses as plugin modules, chat mode on ACP

- Status: v1 · 2026-12-03 · canon ADR-0436, ADR-0437 · PRD `prd.md` (approved) · spike `spike-2026-12-02.md`
- Reference to update: `docs/reference/architecture.md` (crate map, the harness registry and the ACP bridge as cross-crate contracts) — in S52.3 and S52.5.

## 1. Scope and relation to the PRD

This is the parent TRD: six stages, each one landing green. S52.1, S52.2, S52.4 and S52.6 are specified here. S52.3 and S52.5 are large and get their own stage TRD files (`trd-harness-id.md`, `trd-acp-bridge.md`) written when the stage starts; their items below fix the decisions and boundaries those files must keep.

PRD corrections found by the code survey (facts, not decisions):
- R10/AC8: the profile file is `agent-profiles.json`; v0.4.0's `agents.json` is already dropped on purpose (ADR-0314 decision 5). `agent-profiles.json` is in no `v*` tag, so its shape changes without a migration (ADR-0398).
- The codex app-server chat path is ~6,500 non-test lines (`transport.rs` 4,019, `decoder.rs` 1,466, `protocol.rs` 1,010), not ~3,900; parts of `protocol.rs` are used by the usage probe and `hook_check` and move with them.

## 2. Module boundaries

```
crates/engram-dashboard-agent-harness-api   (new, leaf: no workspace deps)
  wit/agent-harness.wit        package engram:agent-harness@0.1.0
  src/lib.rs                   AgentHarness trait (host side) + records shared by host and guest
  src/guest.rs  [feature guest] export helper for plugin authors (wit-bindgen)
crates/engram-dashboard-agent  (host base)
  plugin/   manifest, folder scan, wasmtime host, PluginHarness, HarnessRegistry
  acp/      the ACP bridge (S52.5)
  runtime/  Node + adapter store (S52.4)
plugins/builtin-agent-harnesses   (wasm32-wasip2 crate, NOT a workspace member; built by a script into the release)
```

- The daemon and the manager see harnesses only through `HarnessRegistry` → `&dyn AgentHarness`. No harness id appears in daemon, manager, protocol or frontend code (R5); the frontend lists what `harness.list` returns.
- `PluginHarness` is the one host-side implementation: each function has a default built from the manifest; when the plugin has a `.wasm` that declares the function in `overrides()`, the call goes to the guest instead.
- Host mechanisms that need the OS stay native and generic; a harness picks them by mechanism name with parameters in its manifest (e.g. `session_id_source = { kind = "pid-json", dir = "~/.claude/sessions", field = "sessionId" }`). Mechanism names are not harness ids.

## 3. Data shapes

### 3.1 WIT world (first version — S52.1 freezes the shape, S52.3/S52.5 may add functions before the first release)
- Guest exports: `overrides() -> list<string>`; `terminal-launch(req) -> launch-spec`; `chat-launch(req) -> launch-spec`; `session-meta(req) -> option<string>` (JSON for ACP `_meta`); `resume-failure-kind(evidence) -> option<failure-kind>`; `permission-answer(req) -> option<string>` (an ACP option id); `materialize(kit) -> list<fs-op>` (a plan the host executes in its launch folder).
- `launch-spec` = program, args, env (set), env-remove.
- Host imports: `log(level, msg)`, `env-var(name)`, `home-dir()`, `read-file(path)`, `run-probe(spec) -> result<probe-output, string>` (spawn, write stdin lines, read until a match or timeout, kill the tree).
- Version: the guest helper writes the API version into a custom section `engram:api-version`; the host picks the binding for that version (Zed pattern, spike W5). Only `0.1.0` exists in S52.

### 3.2 Plugin manifest `plugin.toml` (TOML, ours)
```toml
id = "builtin-agent-harnesses"
version = "0.1.0"
api = "0.1.0"
wasm = "harnesses.wasm"            # optional
[[agent_harnesses]]
id = "claude-code"
name = "Claude Code"
cli = "claude"                      # resolved on PATH; terminal mode runs it, chat passes it to the adapter
[agent_harnesses.terminal]           # optional: no table = no terminal mode
args = []                            # defaults; session args come from templates below
new_session_args = ["--session-id", "{sid}"]
resume_args = ["--resume", "{sid}"]
session_id_source = { kind = "pid-json", dir = "~/.claude/sessions", field = "sessionId" }
[agent_harnesses.chat]               # optional: no table = no chat mode
adapter = { npm = "@agentclientprotocol/claude-agent-acp", version = "0.114.0", bin = "claude-agent-acp" }
cli_env = "CLAUDE_CODE_EXECUTABLE"
env_remove = ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_MESSAGING_SOCKET"]
[agent_harnesses.flags]
mail = "mcp"                         # or "none"
reads_messages = true
can_resume = true
llm_create = true
```
- A native ACP agent sets `chat = { command = "opencode", args = ["acp"] }` instead of `adapter`.
- Unknown keys are an error for that plugin (shown in `harness.list`), not for the daemon.

### 3.3 Profile and wire
- `AgentCommand` → `AgentLaunch`: `Harness { harness: String, mode: Terminal | Chat, extra_args }` or `Program { program, args }` (the plain terminal program, R9 — not a harness).
- `agent-profiles.json` keeps `schema_version` 1 with the new shape (unreleased, ADR-0398). An existing dev file is copied aside as corrupt on first save (base file rules) — the dev roster starts empty once.
- Wire: `AgentSpawnCommand` and `AgentBackendKind` become harness-id strings checked against the registry; `PROTOCOL_VERSION` 9 → 10; ts-rs bindings regenerate.
- `SlotContent::Usage` gets a list of shown harness ids; whether the old `show_claude`/`show_codex` fields need an old reader depends on whether that state shape is in v0.4.0 — S52.6 checks with `git show v0.4.0:`.

## 4. Runtime rules

- **wasmtime** 51 (latest; needs rustc ≥ 1.97): `Config::concurrency_support(false)`, one `Store` per plugin with `StoreLimits` 64 MiB, epoch interruption (10 ms tick, 200 ms per call), `trap_on_grow_failure`. A trap marks the instance dead; the next call re-instantiates from the cached `InstancePre` (spike W3: 24–49 µs). Three traps within a minute disable the plugin until the daemon restarts, shown in `harness.list`.
- **Scan** at daemon start before the manager is wired, synchronously and fast (manifest parse + module compile from the wasmtime cache); the daemon publishes `daemon.json` only after (start-up wait rule in `daemon/src/lib.rs`). Install folder first, then data folder; a duplicate harness id from the data folder is an error for that plugin.
- **Folders** (D4): `<install>/plugins/` next to `builtin/` (`find_install_root`), `<data>/plugins/`, `<data>/runtime/` — new `DataLayout` accessors in the daemon; the shell gets the same accessors only when a stage needs them.
- **Runtime store** (D1): after publish, a background task makes sure the pinned Node and adapters exist; progress is a daemon snapshot with a monotonic revision pushed to subscribers (the `UsageLimitSnapshot` pattern) and readable by `runtime.status`.
- **Logging** (T-160 aside): plugin load errors and runtime download failures/retries at warn; scan summary and download start/finish at info.

## 5. Stages

### S52.1 — toolchain and the interface crate
- `rust-toolchain.toml`: the newest stable ≥ 1.97 that is at least two weeks old, plus `targets = ["wasm32-wasip2"]`; fix whatever the new compiler flags (clippy, warnings) in the same stage.
- New crate `engram-dashboard-agent-harness-api` with the WIT world (§3.1), the host trait and records, and the `guest` feature; builds for the host and `--target wasm32-wasip2 --features guest`.
- CI: the dependency-ceiling and platform gates learn the new crate; a step builds the crate for wasm32-wasip2.
- Done when: workspace build + tests green on the new toolchain; the wasm build of the crate succeeds in CI.

### S52.2 — plugin loader, wasm host, registry
- `plugin/` in the agent crate: manifest parser (§3.2), folder scan, wasmtime host (§4), `PluginHarness`, `HarnessRegistry` (id → harness, load errors kept).
- Bus command `harness.list` (id, name, plugin, modes, source folder, error) per `docs/reference/llm-command-conventions.md`.
- Test plugins built from `crates/engram-dashboard-agent/tests/plugins/` by the test harness: `ok` (overrides one function), `panic`, `spin`, `grow`, `manifest-only`, `bad-manifest`.
- Not yet used by spawn — the registry is filled and listed only.
- Done when: AC7 passes in tests (good plugin listed; panic/spin/grow give an error and the daemon and other plugins keep working; restart re-reads the folder).

### S52.3 — harness ids through the stack (stage TRD `trd-harness-id.md`)
- Profile/wire/bus/frontend move to harness ids (§3.3); the create menu and `agent.new`/`agent.spawn`/`agent.spawnInto` take a harness id from the registry; `LLM_BACKEND_POLICY` reads the manifest `llm_create` flag.
- `plugins/builtin-agent-harnesses` carries claude-code and codex terminal-mode policy (launch args, materialize plans, settings checks, resume-failure text); the native per-backend modules shrink to generic mechanisms named in manifests (session-id sources, codex thread lock, usage probes via `run-probe`).
- The plain terminal program entry (R9) in the UI and as an LLM command.
- Done when: terminal mode for claude and codex behaves as before (existing terminal tests and live terminal lanes green, AC11); AC9; no harness id in daemon/manager/protocol/frontend (grep gate).

### S52.4 — runtime store
- `runtime/` in the agent crate: pinned Node (official zip + SHA-256 from `SHASUMS256.txt`) and adapters (`npm install --ignore-scripts` with the pinned versions into `<data>/runtime/`), background prefetch after publish, progress snapshot + push, `runtime.status`, retries with backoff, logs per §4.
- HTTP client: one blocking client with rustls (crate chosen in the stage; none exists in production today).
- Done when: a clean data folder gets Node + both adapters without user action; progress is visible through `runtime.status` and the push; a failed download shows its reason and retries.

### S52.5 — the ACP bridge and chat mode (stage TRD `trd-acp-bridge.md`)
- `acp/` in the agent crate: an ACP v1 client on the link shape the codex chat path uses today (`StdioBidiJson` + `TransportOwned`): initialize → session/new or session/load → prompt; `session/update` → `OutputEvent` (text, thinking, tool call/result with neutral category from ACP `kind`, usage, plan); prompt response → `TurnEnd`; the session id from session/new goes to `SessionIdSink`.
- Mid-turn input stays in our queue until `TurnEnd` (per-item acks as ADR-0231); cancel = `session/cancel` then a leftover sweep of the turn's child processes; permission requests go to the harness `permission-answer`, default = the first allow option.
- Spawn: `chat-launch` (adapter from the runtime store, `cli_env` → the user's CLI path, `env_remove`), `session-meta` (claude-code overrides it with `settingSources`), `mcpServers` = the mail endpoint with the bearer header, `systemPrompt` append = the priming. D3: try a `_meta` path for a changed priming on claude resume; otherwise new sessions only, shown to the user.
- Removes: the claude stream-json chat path, the codex app-server chat path, `InputEncoder::ClaudeStreamJson`, the frontend claude `tool_result` parsing and uuid dedup.
- Done when: AC1–AC6, AC10 in the live lanes rewritten for ACP.

### S52.6 — usage list, packaging, docs
- `SlotContent::Usage` as a list (§3.3); usage probes keyed by harness id.
- `scripts/build-release.ps1`: build the built-in plugin and add `plugins/` to the manifest and tripwire; third-party notices include wasmtime.
- `architecture.md`, crate `lib.rs` heads; report to the user: CLAUDE.md 「백엔드 확장」 now points at ADR-0436 instead of ADR-0004.
- Done when: a release zip runs a claude and a codex chat agent from a clean data folder.

## 6. Test plan

- S52.1–S52.2: unit tests + the qa binding's workspace test row; AC7 as an integration test in the agent crate.
- S52.3: existing terminal-mode unit/integration tests and the live terminal lanes (qa binding live rows for claude and codex), a grep gate for harness ids, GUI check of the create menu and the terminal program entry.
- S52.4: integration test against a local file server (no network in CI); one manual run against the real hosts.
- S52.5: the claude and codex live lanes rewritten for ACP (mail, mid-turn, resume, cancel, usage), plus unit tests of the update → `OutputEvent` mapping from recorded ACP logs.
- S52.6: release build + one clean-folder run.

## 7. Decisions

Main decided (records in ADR after this TRD's review where later work relies on them):
- One host-side `PluginHarness` with manifest defaults and per-function wasm overrides declared by `overrides()` (structure briefing round 2).
- OS-bound per-harness behaviour stays native as named generic mechanisms chosen in the manifest; the wasm holds policy only.
- WIT version chosen from a custom section; one version (0.1.0) in S52.
- wasmtime 51 with a toolchain bump (user: 「업데이트는 최신으로 받고」), `concurrency_support(false)`, 64 MiB, epoch 200 ms, disable after three traps a minute.
- Plain terminal program is a profile kind of its own, not a harness.
- Chat link on the `TransportOwned` shape; mid-turn input held until turn end.
- No migration for `agent-profiles.json` (unreleased, ADR-0398).

Open, settled in the stage TRDs: the exact ACP Rust types crate; `settingSources` vs priming on claude resume (D3); how the slot shows runtime progress for an agent that waits on it; the HTTP client crate; the leftover-sweep rule for ACP turns.

## 8. Risks

- Toolchain bump touches every worktree's builds; done as its own stage.
- S52.3 is the widest refactor (four word-to-variant tables, ~60 files); it lands behind green terminal lanes before chat changes.
- Adapter behaviour drift between pinned versions; the live lanes are the guard.
- The dev roster resets once (§3.3).

## 9. Review record
