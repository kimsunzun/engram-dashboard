# S52 TRD — agent harnesses as plugin modules, chat mode on ACP

- Status: v2 · 2026-12-03 · canon ADR-0436, ADR-0437 · PRD `prd.md` (approved) · spike `spike-2026-12-02.md`
- Reference to update: `docs/reference/architecture.md` (crate map, the harness registry and the ACP bridge as cross-crate contracts) — in S52.3 and S52.5.

## 1. Scope and relation to the PRD

This is the parent TRD: six stages, each one landing green. S52.1, S52.2, S52.4 and S52.6 are specified here. S52.3 and S52.5 are large and get their own stage TRD files (`trd-harness-id.md`, `trd-acp-bridge.md`) written when the stage starts; their items below fix the decisions and boundaries those files must keep.

PRD corrections found by the code survey (facts, not decisions):
- R10/AC8: the profile file is `agent-profiles.json`; v0.4.0's `agents.json` is already dropped on purpose (ADR-0314 decision 5). `agent-profiles.json` is in no `v*` tag, so its shape changes without a migration (ADR-0398). ADR-0436 Consequences ("with an agents.json migration") is amended in S52.3's ADR.
- The codex app-server chat path is ~6,500 non-test lines (`transport.rs` 4,019, `decoder.rs` 1,466, `protocol.rs` 1,010); parts of `protocol.rs` serve the usage probe and `hook_check` and move with them.

## 2. Module boundaries

```
crates/engram-dashboard-agent-harness-api   (new, leaf: no workspace deps)
  wit/agent-harness.wit        package engram:agent-harness@0.1.0 — the guest contract
  src/lib.rs                   Rust records mirroring the WIT records (serde), used by host and guest
  src/guest.rs  [feature guest] export helper for plugin authors (wit-bindgen; writes the version section)
crates/engram-dashboard-agent  (host base)
  harness.rs  the host trait AgentHarness (uses host types: ControlEndpoint, LaunchKit, SpawnParts …) — replaces AgentBackend
  plugin/     manifest, folder scan, wasmtime host, PluginHarness, HarnessRegistry
  acp/        the ACP bridge (S52.5)
  runtime/    Node + adapter store (S52.4)
plugins/builtin-agent-harnesses   (wasm32-wasip2 crate, NOT a workspace member)
src/harnessDisplay.ts             the one frontend table allowed to name harness ids (display only, neutral fallback)
```

- The host trait lives in the agent crate, not in the api crate: the api crate carries only what a plugin sees (review: host internals must not leak into the plugin API).
- The daemon and the manager see harnesses only through `HarnessRegistry` → `&dyn AgentHarness`. No harness id appears in daemon, manager, protocol or frontend code, except `src/harnessDisplay.ts` (icons, mascots, accent for known ids; unknown ids get the manifest `display` values or a neutral look).
- `PluginHarness` is the one host-side implementation: each function has a default built from the manifest; a call goes to the guest only when the guest lists that (harness id, function) pair in `overrides()`.
- Host mechanisms that need the OS stay native and generic; a harness picks them by mechanism name with parameters in its manifest (§3.3). Mechanism names are not harness ids.

## 3. Contracts

### 3.1 WIT world `harness` (0.1.0)
The shape is laid down in S52.1 and may still grow in S52.3–S52.5; it freezes at the first `v*` tag that ships it (ADR-0398 — nothing outside this repo builds against it before then).

Every export takes the harness id first, so one module can serve several harnesses.

| Export | Returns | Replaces / purpose |
|---|---|---|
| `overrides()` | `list<tuple<harness-id, fn-name>>` | which pairs go to the guest |
| `materialize(harness, launch-req)` | `result<materialized, string>` | `materialize` — `materialized` = { `ops: list<fs-op>` (write-file, link-dir, all inside the launch folder), `artifacts` } where `artifacts` carries today's `LaunchArtifacts` fields (args, instructions file, skill roots, settings file, add-dirs, env, config/hook args, hook config/trust, instructions text) |
| `terminal-launch(harness, launch-req, artifacts)` | `result<launch-spec, string>` | `build_spec` (terminal) + `precheck_control_endpoint` (an `err` cancels the spawn, fail-closed) |
| `chat-launch(harness, launch-req, artifacts)` | `result<chat-spec, string>` | adapter launch: `launch-spec` + `session-meta` JSON + initial `config-options` |
| `resume-failure-kind(harness, evidence)` | `option<string>` | a failure-kind word (host maps unknown words to "other" — new words need no WIT bump) |
| `permission-answer(harness, permission-req)` | `option<string>` | an ACP option id |
| `usage-probe-spec(harness, probe-req)` | `option<probe-spec>` | the probe process the host runs (program, args, env set/remove, stdin lines, files to place in a scratch folder, stop-when text, timeout) |
| `usage-parse(harness, probe-output)` | `result<usage-observation, probe-error>` | today's `UsageProbe` parsing and error classes |
| `usage-from-meta(harness, meta-json)` | `option<usage-observation>` | live limits inside ACP `usage_update._meta` (claude `_claude/rateLimit`) |
| `settings-*` | (S52.3 stage TRD) | the 14 `SettingsCheck` methods, as pure functions over records; the host passes folder listings and file texts in |

- `launch-req` = agent id, mode, cwd, session id (new or resume), profile env, extra args, mail attachment (url, token **placeholder** `{mcp_token_env}`, grants), priming text and path, user CLI path. The host substitutes placeholders and injects the token env after the guest returns — the guest never sees the bearer.
- Host imports (all bounded, none spawns processes): `log(level, msg)`, `env-var(name)`, `env-vars(prefix)`, `home-dir()`, `read-file(path)` (≤ 1 MiB), `list-dir(path)` (≤ 4,096 entries). WASI context: no preopens, no inherited env, sockets denied — the imports are the only way out.
- Version: the guest helper writes `engram:api-version` into a custom section; the host picks the binding by it (Zed pattern, spike W5). The manifest `api` must equal it; a mismatch is a load error.

### 3.2 Runtime limits (review: probes must not run inside a guest call)
- wasmtime 51, `concurrency_support(false)`, one `Store` per plugin behind a mutex, `StoreLimits` 64 MiB, `trap_on_grow_failure`, epoch interruption with a 200 ms budget per export call. Every export is pure and short; processes (probes, CLIs, adapters) are always run by the host from what the guest returned.
- A trap marks the instance dead; the next call re-instantiates from the cached `InstancePre`. Three traps within a minute disable that plugin until the daemon restarts; a running agent of a disabled plugin keeps its session, and calls it would make fall back to the manifest defaults (`permission-answer` → the first allow option).
- Guest calls run on the calling thread (blocking); the plugin mutex serialises them — fine because each call is bounded by 200 ms.

### 3.3 Plugin manifest `plugin.toml` (TOML, ours; unknown keys = load error for that plugin)
```toml
id = "builtin-agent-harnesses"
version = "0.1.0"
api = "0.1.0"
wasm = "harnesses.wasm"                      # optional
[[agent_harnesses]]
id = "claude-code"
name = "Claude Code"
cli = "claude"                                # optional; resolved on PATH
display = { icon = "claude.svg", accent = "#d97757" }   # optional; harnessDisplay.ts wins for known ids
llm_create = { allowed = true }               # or { allowed = false, reason = "…" }
[agent_harnesses.mail]
cli_entrance = true                           # supports_control_channel
mcp_terminal = "config-file"                  # "config-file" | "args" | "none"  (claude writes a file, codex passes -c args)
mcp_chat = "acp"                              # "acp" | "none"
reads_messages = true
[agent_harnesses.terminal]                    # optional: no table = no terminal mode
args = []
new_session_args = ["--session-id", "{sid}"]  # a {sid} here means Engram assigns the id
resume_args = ["--resume", "{sid}"]
session_id_source = { kind = "pid-json", dir = "{claude_config_dir}/sessions", field = "sessionId" }
[agent_harnesses.chat]                        # optional: no table = no chat mode
adapter = "claude-agent-acp"                  # a key into the runtime lock (§4.2); or command = "opencode", args = ["acp"]
cli_env = "CLAUDE_CODE_EXECUTABLE"
env_remove = ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_MESSAGING_SOCKET"]
config_options = { mode = "bypassPermissions" }   # sent at session start (spike Q5); codex: "agent-full-access"
legacy = "claude-stream-json"                 # S52.3–S52.4 only: the old chat path by mechanism name; removed in S52.5
```
- Mechanism kinds in S52 (frozen with the WIT): `pid-json` (dir, field; the dir may use `{claude_config_dir}` = `CLAUDE_CONFIG_DIR` or `~/.claude`), `held-file-thread-id` (codex thread lock: folder from `CODEX_HOME` in the child env or `~/.codex`), `turn-leftover-sweep` (§4.4). A harness that needs another kind waits for a host release (accepted, see §7 hold).
- Capabilities are derived: resume = `resume_args` present; Engram assigns the id = `{sid}` in `new_session_args`.

### 3.4 Profile, wire, slot
- `AgentCommand` → `AgentLaunch`: `Harness { harness: String, mode: Terminal | Chat, extra_args }` or `Program { program, args }` (the plain terminal program, R9 — not a harness). In chat mode `extra_args` go to the adapter's CLI arguments where the adapter supports them (stage TRD).
- `agent-profiles.json` keeps `schema_version` 1 with the new shape (unreleased, ADR-0398); an existing dev file is copied aside as corrupt on first save — the dev roster starts empty once.
- Wire: `AgentSpawnCommand` / `AgentBackendKind` become harness-id strings checked against the registry; `AgentStatus::Preparing` is added (§4.2); `PROTOCOL_VERSION` 9 → 10.
- `SlotContent::Usage { show_claude, show_codex }` is in v0.4.0, so S52.6 keeps a reader for it: the new shape is a list of shown harness ids; the old two flags map to `["claude-code","codex"]` subsets.

## 4. Runtime rules

### 4.1 Start-up
- Before `daemon.json` is published: read manifests only (fast). After publish: compile modules in the background with the wasmtime cache under `<data>/cache/wasm/`. A harness is listed as `loading` until its module is ready; a spawn that needs it waits up to the Launch deadline (ADR-0369/0419), then fails with `HARNESS_LOADING`.
- Folders: `<install>/plugins/` (next to `builtin/`, `find_install_root`), `<data>/plugins/`, `<data>/runtime/`, `<data>/cache/wasm/` — new `DataLayout` accessors. A duplicate harness id in the data folder is an error for that plugin.
- Dev and tests: `scripts/build-plugins.mjs` builds the built-in plugin into `<repo>/plugins/builtin-agent-harnesses/harnesses.wasm` (gitignored); the dev start scripts and CI run it before tests; CI also runs the plugin crate's own unit tests on the host.

### 4.2 Runtime store (D1, D2)
- Pins live in `plugins/builtin-agent-harnesses/runtime.lock.toml`: Node version + SHA-256 per OS artifact (hashes in source, not fetched), and one npm lockfile per adapter; install with `npm ci --ignore-scripts` — the whole dependency tree is fixed per Engram release.
- After publish a background task makes sure Node and the adapters the loaded manifests name exist; progress is a snapshot with a monotonic revision pushed to subscribers (the `UsageLimitSnapshot` pattern) and readable by `runtime.status`.
- A chat agent created while its adapter is not ready is created and placed at once with `AgentStatus::Preparing`; the slot shows the runtime progress; the session opens when the runtime is ready; a failed download fails the agent with its reason (retry = restart the agent). The spawn command returns at once with the agent id and `preparing` — no long wait, no duplicate on retry.
- No network or a blocked host: the failure names the URL; an override folder (`runtime_dir` setting) lets a user point at a manually installed Node + adapters.

### 4.3 Logging (T-160 aside)
Plugin load errors, traps, disabled plugins, download failures and retries at warn; scan summary and download start/finish at info.

### 4.4 Cancel and leftover sweep (AC4)
`session/cancel`, then wait for the prompt response up to 5 s; then kill the processes born under the CLI's tree after the turn started, except the adapter, the CLI itself and the MCP servers started with the session; the sweep ends within 10 s of the cancel. Mechanism `turn-leftover-sweep` reuses the platform group/birth facilities that `claude/leftover.rs` uses today.

## 5. Stages

### S52.1 — toolchain and the interface crate
- `rust-toolchain.toml`: the newest stable ≥ 1.97 that is at least two weeks old, plus `targets = ["wasm32-wasip2"]`; fix what the new compiler flags.
- New crate with the WIT world (§3.1, all records defined), the mirroring records and the `guest` feature; builds for the host and for wasm32-wasip2.
- CI: dependency-ceiling and platform gates learn the new crate; a step builds it for wasm32-wasip2.
- Done when: workspace build + tests green on the new toolchain; the wasm build succeeds in CI.

### S52.2 — plugin loader, wasm host, registry
- `plugin/`: manifest parser (§3.3), scan (§4.1), wasmtime host (§3.2), `PluginHarness`, `HarnessRegistry` (id → harness + state loading/ready/error/disabled).
- Bus command `harness.list` (id, name, plugin, modes, folder, state, error) per `docs/reference/llm-command-conventions.md`.
- Test plugins under `crates/engram-dashboard-agent/tests/plugins/` built by `scripts/build-plugins.mjs` (own target dir, short path — spike W6 `LNK1104`): `ok` (two harnesses, one override for one of them), `panic`, `spin`, `grow`, `manifest-only`, `bad-manifest`, `api-mismatch`.
- Done when: registry-level AC7 in an agent-crate integration test and through `harness.list` on a running daemon (good plugins listed; panic/spin/grow give an error, the daemon and other plugins keep answering; a restart re-reads the folder). The UI half of AC7 and "other agents keep running" are checked in S52.3, once spawn uses the registry.

### S52.3 — harness ids through the stack (stage TRD `trd-harness-id.md`)
- Rename `AgentBackend` → `AgentHarness` (host trait in `harness.rs`), 「에이전트 하네스」 in UI text (R1).
- Profile/wire/bus/frontend to harness ids (§3.4); create menu and `agent.new`/`agent.spawn`/`agent.spawnInto` take a harness id; the LLM policy reads `llm_create`.
- `plugins/builtin-agent-harnesses`: claude-code and codex terminal policy (materialize, terminal-launch, resume-failure-kind, settings-*, usage-probe-spec/usage-parse); native per-backend modules shrink to the named mechanisms; chat keeps running through `chat.legacy` until S52.5.
- The plain terminal program entry (R9) in the UI and as an LLM command; `src/harnessDisplay.ts`.
- Done when: terminal mode for claude and codex behaves as before (existing tests + live terminal lanes, AC11); AC9; AC7 in full (UI); a grep gate finds no harness id outside `plugins/`, `harnessDisplay.ts` and tests.

### S52.4 — runtime store (§4.2)
- `runtime/`: pinned Node + adapters from `runtime.lock.toml`, background prefetch after publish, progress push + `runtime.status`, `AgentStatus::Preparing`, override folder, logs.
- HTTP client: one blocking client with rustls (crate chosen in the stage; none in production today).
- Done when: a clean data folder gets Node + adapters without user action; progress visible through `runtime.status` and the slot; a failure shows its reason; an integration test runs against a local file server.

### S52.5 — the ACP bridge and chat mode (stage TRD `trd-acp-bridge.md`)
- `acp/`: an ACP v1 client on the codex chat link's shape (`StdioBidiJson` + `TransportOwned`): initialize → `session/new` (mcpServers = mail endpoint with the bearer header, `systemPrompt` append = priming, `_meta` from `chat-launch`, `config-options` such as the full-access mode) or `session/load` → prompt.
- Mapping: `session/update` → `OutputEvent` (text, thinking, tool call/result with neutral category from ACP `kind`, plan); `usage_update` → context usage + `usage-from-meta` for live limits; the `session/prompt` response → `TurnEnd` and the per-turn tokens from its `usage`; the sessionId → `SessionIdSink`.
- Mid-turn input stays in our queue until `TurnEnd` (per-item acks, ADR-0231); cancel per §4.4; permission requests → `permission-answer`, default the first allow option.
- Removes: `chat.legacy` and the claude stream-json and codex app-server chat paths, `InputEncoder::ClaudeStreamJson`, the frontend claude `tool_result` parsing and uuid dedup. ADRs 0044/0045/0187/0189 are superseded or amended in this stage.
- D3: try a `_meta` path for a changed priming on claude resume; otherwise new sessions only, shown to the user.
- Done when: AC1–AC6, AC10 in the claude and codex live lanes rewritten for ACP.

### S52.6 — usage list, packaging, docs
- `SlotContent::Usage` as a list with the v0.4.0 reader (§3.4); usage keyed by harness id; AC5 re-checked.
- `scripts/build-release.ps1`: build the plugin, add `plugins/` to the manifest and tripwire; third-party notices include wasmtime and the adapters.
- `architecture.md`, crate heads; report to the user: CLAUDE.md 「백엔드 확장」 now points at ADR-0436.
- Done when: a release zip runs a claude and a codex chat agent from a clean data folder.

## 6. Test plan

- S52.1–S52.2: unit tests + the qa binding's workspace row; registry-level AC7 as an integration test and a `harness.list` check on a running daemon.
- S52.3: terminal unit/integration tests and the live terminal lanes; the grep gate; GUI check of the create menu, the terminal program entry and a broken test plugin shown in the list (AC7 UI half).
- S52.4: integration test against a local file server; one manual run against the real hosts.
- S52.5: claude and codex live lanes rewritten for ACP (mail, mid-turn, resume, cancel + sweep, per-turn tokens, live limits), unit tests of the mapping from recorded ACP logs.
- S52.6: release build + clean-folder run; AC5 again on the list slot.

## 7. Decisions

Main decided (ADR after this review where later work relies on them):
- One host-side `PluginHarness`; overrides per (harness, function); the host trait stays in the agent crate.
- Guest exports are pure and short; every process runs in the host from a spec the guest returns; the bearer never enters the guest.
- OS-bound behaviour as named generic mechanisms chosen in the manifest; kinds frozen with the WIT.
- WIT grows until the first tag that ships it; version from a custom section, equal to the manifest `api`.
- wasmtime 51 with a toolchain bump, `concurrency_support(false)`, 64 MiB, 200 ms per call, disable after three traps a minute, defaults for running agents of a disabled plugin.
- Manifests read before publish, modules compiled after; `loading` state.
- Runtime pins with hashes in source and npm lockfiles (D2 for the whole tree); chat agents wait in `Preparing`.
- Plain terminal program is a profile kind of its own; `harnessDisplay.ts` as the one display table.
- Chat link on the `TransportOwned` shape; mid-turn input held until turn end; cancel sweep per §4.4.
- `chat.legacy` bridges S52.3–S52.4.

User decisions waiting (hold — the TRD goes ahead with the default):
- **Claude settings sources in chat.** `["project","local"]` (default) keeps mail working under a user allowlist like `allowedMcpServers: []` but drops user-level settings and `~/.claude/CLAUDE.md` in chat mode; `["user","project","local"]` keeps them but mail can be blocked by that allowlist.
- **Terms gate before shipping** (ADR-0437): who confirms the Claude terms question before the release — not a legal conclusion here.
- **Harness kinds needing a new host mechanism** (another session-id source) wait for an Engram release; an API-only harness joins only as an external ACP process.

Open, settled in the stage TRDs: the ACP Rust types crate; how chat `extra_args` reach each adapter; the HTTP client crate; the settings-* record shapes.

## 8. Risks

- Toolchain bump touches every worktree's builds; its own stage.
- S52.3 is the widest refactor (four word-to-variant tables, ~60 files); it lands behind green terminal lanes before chat changes.
- Adapter drift between pinned versions; the live lanes are the guard.
- The dev roster resets once (§3.4).
- First start compiles modules (tens of ms each, spike W2); the `loading` state covers slow disks.

## 9. Review record
