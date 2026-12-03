# S52 TRD — agent harnesses as plugin modules, chat mode on ACP

- Status: v9 · 2026-12-03 · canon ADR-0436, ADR-0437 · PRD `prd.md` (approved) · spike `spike-2026-12-02.md`
- Reference to update: `docs/reference/architecture.md` (crate map, the harness registry and the ACP bridge as cross-crate contracts) — the crate map line for the plugin-host crate in S52.2, the rest in S52.3 and S52.5.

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
  src/guest.rs  [feature guest] the guest trait `AgentHarnessPlugin` (the wit-bindgen export trait, re-exported) + export helper (writes the version section)
crates/engram-dashboard-agent  (host base, no async runtime — gate 7)
  harness.rs  the host trait AgentHarness (uses host types: ControlEndpoint, LaunchKit, SpawnParts …) — replaces AgentBackend
  acp/        the ACP bridge (S52.5)
  runtime/    Node + adapter store (S52.4)
crates/engram-dashboard-plugin-host   (new in S52.2: wasmtime + wasmtime-wasi)
  manifest, folder scan, wasmtime host, PluginHarness, HarnessRegistry
plugins/builtin-agent-harnesses   (wasm32-wasip2 crate, NOT a workspace member)
src/harnessDisplay.ts             the one frontend table allowed to name harness ids (display only, neutral fallback)
```

- Two traits, one per side: the api crate holds the plugin-side trait `AgentHarnessPlugin` (what R2 and ADR-0436 decision 4 call the harness trait); the host-side `AgentHarness` lives in the agent crate because it uses host types (review: host internals must not leak into the plugin API).
- The wasm host is its own crate, not the agent crate's `plugin/` (amends ADR-0436 decision 4): `wasmtime-wasi` 51 depends on tokio unconditionally (`rt`, `time`) and on `futures`, and the agent crate must stay free of an async runtime (CI platform gate 7, ADR-0282). Rejected: keeping the host in the agent crate with `wasmtime` without default features and a hand-written WASI surface (random, clocks, empty environment, a stderr sink, the rest as traps) — the maintenance outweighs keeping one crate; relaxing gate 7 — it guards the synchronous agent crate and the CLI graph. The plugin-host crate is Tauri-free and depends on `agent-harness-api`, `base` and `platform`; `wasmtime-wasi` with `default-features = false, features = ["p2"]`; from S52.3 it also depends on the agent crate to implement `AgentHarness`, and the agent crate reaches the registry only through a port it defines. The daemon wires the two. The host program resolve and the Windows shim-wrapping rule of `launch-spec` are OS-bound and live in the platform crate (ADR-0266), next to the console wrapping; platform takes no workspace dependency (platform gate 1), so it works on a plain program, args and env, not on the api `launch-spec` record.
- From S52.3 tests that go through the real registry live in the plugin-host crate or the daemon: an agent-crate dev-dependency on plugin-host would be a cycle with two copies of the agent crate's types.
- Only the daemon sees `HarnessRegistry`; the manager (agent crate) sees harnesses through the agent crate's port → `&dyn AgentHarness`, and the asset library's settings view (`AgentBackends` in `build_library_service`, used as the manager's launch-kit provider) reads the same registry through that port (S52.3; the asset library cannot name plugin-host, ADR-0311). A lookup returns an owned handle (`Arc`) and no registry lock is held while a caller waits on a plugin thread. No code branches on a harness id outside the exceptions of the grep gate (§5, S52.3).
- Harness ids of the built-ins stay the words used today: `claude` and `codex` (display names "Claude Code", "Codex"). The asset library, `builtin/settings/default.yaml` sections, preset tags and `prompts/engram-help.md` already key on these words (ADR-0367), so nothing there changes.
- `src/harnessDisplay.ts` holds icons, mascots and accents for known ids; unknown ids get the manifest `display` values (icon sent as a data URI in `harness.list`) or a neutral look.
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
| `usage-probe-spec(harness, probe-req)` | `option<probe-spec>` | the probe the host runs: program, args, env set/remove (with prefix removal), files to place in a scratch folder used as cwd, an ordered `steps` list (`write-line` / `wait-for` text with its own timeout) so request-then-response protocols work, overall timeout, cooldown |
| `usage-parse(harness, probe-output)` | `result<usage-observation, probe-error>` | today's `UsageProbe` parsing and error classes |
| `usage-from-meta(harness, meta-json, profile-env)` | `option<usage-observation>` | live limits inside ACP `usage_update._meta` (claude `_claude/rateLimit`); the profile env (before injection, secret rule) lets the guest keep today's account gate |
| `settings-*` | (S52.3 stage TRD) | the 14 `SettingsCheck` methods, as pure functions over records; the host passes folder listings and file texts in. A manifest-only harness answers with host defaults (loads nothing, no skill roots, no command-line budget) so ADR-0367's third-harness path holds |

- `launch-req` = agent id, mode, cwd, session id (new or resume), profile env, extra args, user CLI path, the whole launch kit as records (today's `LaunchKit`/`LaunchPlan`: skills, raw settings, hooks, folders, extra skill roots, include-priming, real and volatile dirs, instructions hash and last applied hash, priming text and path), and the mail attachment (url, mcp-config file path written by the host, token **placeholder** `{mcp_token}` / `{mcp_token_env}`, grants, CLI-mail allowed).
- Placeholders carry a per-launch nonce given in `launch-req` (`{mcp_token:<nonce>}`), so text from users or presets can never match one; the host substitutes them in args, env values and `fs-op` file contents after the guest returns.
- Secret rule (one invariant instead of per-field cases): every guest input is built from data before token injection — profile env with `ENGRAM_*` keys removed, records, file imports that refuse the data folder — and the host checks each guest-bound string — call arguments, `env-var`/`env-vars` results (which also drop `ENGRAM_*` keys, for a daemon started inside an agent session) and adapter `meta-json` — against the live bearer values and refuses the call if one appears.
- Host imports (all bounded, none spawns processes): `log(level, msg)` (≤ 4 KiB per message, ≤ 100 messages per call, handed to a bounded per-plugin queue of 1,000 messages — when it is full the import drops the message, counts the drop and returns at once; never a synchronous file write), `env-var(name)`, `env-vars(prefix)`, `home-dir()`, `read-file(path)` (≤ 1 MiB), `list-dir(path)` (≤ 4,096 entries). File imports run on one helper thread per plugin with a 1 s timeout (a timeout is an error to the guest); while a timed-out read is still stuck, further file imports of that plugin fail at once, so stuck helpers never pile up. Paths are canonicalised (junctions, `..`, short names) and refused under the Engram data folder — where mcp-config files and launch folders hold tokens — except the plugin's own folder. WASI context: no preopens, no inherited env, sockets denied — the imports are the only way out.
- Version: the guest helper writes `engram:api-version` into a custom section; the host picks the binding by it (Zed pattern, spike W5). The manifest `api` must equal it; a mismatch is a load error.

### 3.2 Runtime limits (review: probes must not run inside a guest call)
- wasmtime 51, `concurrency_support(false)`, one `Store` per plugin behind a mutex, `StoreLimits` 64 MiB, `trap_on_grow_failure`. Two budgets per call: **fuel** for guest compute (about 200 ms worth, value set in S52.2 from a measurement — host import time never consumes it, so a slow disk cannot trap a guest on compute) and a generous **wall-clock cap of 5 s** per call via the epoch deadline, which bounds import loops (`log` or `list-dir` in a loop) and keeps the plugin mutex from being held for long. Either one exhausted is a trap. A running host import cannot be cut short, so the worst call is 5 s plus one import (≤ 1 s). A cap trap where file imports (`read-file`, `list-dir`) used most of the time is reported but not counted toward disabling (a slow disk must not switch off a plugin); fuel traps and every other cap trap count. Every export is pure and short; processes (probes, CLIs, adapters) are always run by the host from what the guest returned.
- A trap drops the plugin's `Store` (wasmtime keeps dead instances until their store is dropped); the next call builds a new `Store` and instantiates from the cached `InstancePre`. Three traps within a minute disable that plugin until the daemon restarts. Running agents keep their sessions; only `permission-answer` (→ the first allow option) and the usage functions (→ no data) fall back to defaults. Launch-side calls (`materialize`, `terminal-launch`, `chat-launch`) of a disabled or loading plugin fail the spawn — never a launch without its control channel (ADR-0209).
- Guest calls are blocking and run on a thread the plugin-host crate owns per plugin, never on the caller's thread: `wasmtime-wasi`'s sync bindings `block_on` the current tokio runtime (a call on a tokio worker panics with "Cannot start a runtime from within a runtime" once the guest reaches a blocking WASI call, such as a panic message to stderr) and otherwise start a process-wide one. Callers block on the reply; async callers in the daemon still use `spawn_blocking`. Admission is bounded: at most 4 callers wait per plugin (more get a busy error at once) and each request carries the caller's deadline — a request still queued at its deadline is answered with an error without running. The thread ends when the plugin is disabled and at shutdown; a caller waiting on a thread that died gets an error. Because the thread has no tokio runtime, the first blocking WASI call starts `wasmtime-wasi`'s process-wide runtime (one worker per CPU, never shut down) — accepted.
- WASI surface: only what a `wasm32-wasip2` std guest needs and cannot block on — empty environment and args, random, clock reads (`now`, `resolution`), stdout/stderr as bounded discarding sinks, no preopens, sockets denied. Anything that waits — `wasi:io/poll` `poll` and `pollable.block`, clock subscriptions, blocking stream reads — is linked as a trap: epoch and fuel do not interrupt a host wait (wasmtime `Config::epoch_interruption`), so a guest must not be able to start one. Every other WASI import is either `wasmtime-wasi`'s implementation where it cannot reach anything (filesystem without preopens, sockets denied, exit) or a trap (`define_unknown_imports_as_traps`), so instantiation never fails on a missing import. Host-side WASI allocations are capped too (random ≤ 64 KiB per request, a fixed small number of live stdout/stderr handles) — the store limiter counts guest memory only. The plugin thread's queue serialises calls; a call is bounded by its fuel and its wall-clock cap = the shorter of 5 s and the caller's remaining budget (the epoch deadline is set per call from it), so a request taken off the queue just before its deadline cannot start a full 5 s call. The caller's wait for the reply is itself bounded by its deadline: a host import still running at the deadline (≤ 1 s) finishes on the plugin thread and its result is discarded. Import timeouts, a stuck-helper refusal, a secret-rule refusal, a busy refusal and a caller-deadline expiry (queued or a cap trap set by a caller budget shorter than 5 s) are errors with a visible reason (log + `harness.list` state) and do not count toward disabling. On any such error the usage functions give no data and launch-side calls fail the spawn; `permission-answer` of a harness that overrides it answers `cancelled` (fail-closed — a busy or late plugin must not turn a refusal into an allow); a harness that does not override it keeps the host default. A disabled plugin keeps ADR-0438's defaults. The agent crate's port methods carry the caller's deadline (S52.3).

### 3.3 Plugin manifest `plugin.toml` (TOML, ours; unknown keys = load error for that plugin)
```toml
id = "builtin-agent-harnesses"
version = "0.1.0"
api = "0.1.0"
wasm = "harnesses.wasm"                      # optional
[[agent_harnesses]]
id = "claude"
name = "Claude Code"
cli = "claude"                                # optional; resolved on PATH
display = { icon = "claude.svg", accent = "#d97757" }   # optional; harnessDisplay.ts wins for known ids
llm_create = { allowed = true }               # or { allowed = false, reason = "…" }
[agent_harnesses.mail]
cli_entrance = true                           # supports_control_channel
cli_mail = true                               # uses_mail: may send mail through the engram CLI
mcp_terminal = "config-file"                  # "config-file" | "args" | "none"  (claude writes a file, codex passes -c args)
mcp_chat = "acp"                              # "acp" | "none"
reads_messages = true
[agent_harnesses.terminal]                    # optional: no table = no terminal mode
args = []
new_session_args = ["--session-id", "{sid}"]  # a {sid} here means Engram assigns the id
resume_args = ["--resume", "{sid}"]
session_id_source = { kind = "pid-json", dir_env = "CLAUDE_CONFIG_DIR", dir_default = "~/.claude", subdir = "sessions", field = "sessionId" }
[agent_harnesses.chat]                        # optional: no table = no chat mode
adapter = "claude-agent-acp"                  # a key into this plugin's runtime.lock.toml (§4.2); or command = "opencode", args = ["acp"]
cli_env = "CLAUDE_CODE_EXECUTABLE"
env_remove = ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_MESSAGING_SOCKET"]
config_options = { mode = "bypassPermissions" }   # sent at session start (spike Q5); codex: "agent-full-access"
legacy = "claude-stream-json"                 # S52.3–S52.4 only: the old chat path by mechanism name; removed in S52.5, before any tag
```
- Mechanism kinds in S52 (frozen with the WIT), vendor knowledge only in parameters: `pid-json` (`dir_env`, `dir_default`, `subdir`, `field`), `held-file-thread-id` (`dir_env`, `dir_default`, the lock-file pattern — codex passes `CODEX_HOME` / `~/.codex`; the child env wins over the daemon env), `turn-leftover-sweep` (§4.4). A harness that needs another kind waits for a host release (§7 hold).
- Capabilities are derived per mode: terminal resume = `resume_args` present, Engram assigns the id = `{sid}` in `new_session_args`; chat resume = the agent advertises `loadSession` in ACP `initialize`, kept in `<data>/cache/harness-caps.json` keyed by (harness, plugin version, adapter key and version — or, for a native `command`, its resolved path, size and modified time); while unknown, a resume tries `session/load`. A failure follows today's resume policy (ADR-0082): the failure is reported, the stored session is kept, no automatic fresh session; "method not found" also records the harness as not resumable.

### 3.4 Profile, wire, slot
- `AgentCommand` → `AgentLaunch`: `Harness { harness: String, mode: Terminal | Chat, extra_args }` or `Program { program, args }` (the plain terminal program, R9 — not a harness). In chat mode `extra_args` go to the adapter's CLI arguments where the adapter supports them (stage TRD).
- `agent-profiles.json` keeps `schema_version` 1 with the new shape (unreleased, ADR-0398); an existing dev file is copied aside as corrupt on first save — the dev roster starts empty once.
- Wire: `AgentSpawnCommand` / `AgentBackendKind` become harness-id strings checked against the registry; `AgentStatus::Preparing` is added (§4.2); `PROTOCOL_VERSION` 9 → 10.
- `SlotContent::Usage { show_claude, show_codex }` is in v0.4.0, so S52.6 keeps a reader for it: the new shape is a list of shown harness ids; the old two flags map to `["claude","codex"]` subsets.

## 4. Runtime rules

### 4.1 Start-up
- Before `daemon.json` is published: read manifests only (fast). After publish: compile modules in the background with the wasmtime cache under `<data>/cache/wasm/`. A harness is listed as `loading` until its module is ready; a spawn or a settings query that needs it waits for the compile up to the shorter of 2 s and the caller's remaining budget (ADR-0360/0369/0419; tens of ms in practice, spike W2), then fails with `HARNESS_LOADING`.
- Folders: `<install>/plugins/` (next to `builtin/`, `find_install_root`), `<data>/plugins/`, `<data>/runtime/`, `<data>/cache/wasm/` — new `DataLayout` accessors. A duplicate plugin id or harness id in the data folder is an error for that plugin (the install folder wins).
- Dev and tests: `scripts/build-plugins.mjs` builds the built-in plugin into `<repo>/plugins/builtin-agent-harnesses/harnesses.wasm` (gitignored); the dev start scripts and CI run it before tests; CI also runs the plugin crate's own unit tests on the host.

### 4.2 Runtime store (D1, D2)
- After a scan in which every plugin folder was read without an I/O error, runtime install folders (host-managed, under `<data>/runtime/` only) that no loaded manifest names and no running agent uses are removed; an incomplete scan removes nothing.
- Node is host-owned: `<install>/runtime.lock.toml` pins the Node version and the SHA-256 of each OS artifact (hashes in source, not fetched; the OS choice goes through the platform crate, ADR-0266). Adapters are plugin-owned: each plugin folder may carry its own `runtime.lock.toml` naming adapters, each with an npm lockfile; install with `npm ci --ignore-scripts` into `<data>/runtime/<plugin id>/<adapter key>/<first 12 hex of the lockfile SHA-256>/` — a changed lockfile is a new folder, so an old install is never taken as ready — the whole dependency tree is fixed per plugin version, and the runtime key everywhere (store, status, spawn reply) is the pair (plugin id, adapter key).
- After publish a background task makes sure Node and the adapters the loaded manifests name exist; progress is a snapshot with a monotonic revision pushed to subscribers (the `UsageLimitSnapshot` pattern) and readable by `runtime.status`.
- A chat agent created while its adapter is not ready is created and placed at once with `AgentStatus::Preparing`; the slot shows the runtime progress; the session opens when the runtime is ready — only if the agent is still `Preparing` with the same launch epoch (a stop or restart in between cancels that open). A failed download fails the agent with its reason, under the same epoch check (retry = restart the agent). The spawn command returns at once with the agent id, `preparing` and the runtime snapshot (adapter key, revision, progress) — the same key `runtime.status` answers for; no long wait, no duplicate on retry.
- No network or a blocked host: the failure names the URL; an override folder (`runtime_dir` setting) lets a user point at a manually installed Node + adapters.

### 4.3 Logging (T-160 aside)
Plugin load errors, traps, disabled plugins, download failures and retries at warn; scan summary and download start/finish at info.

### 4.4 Cancel and leftover sweep (AC4)
`session/cancel`, then wait for the prompt response up to 5 s — without one the bridge ends the turn itself (`TurnEnd` Interrupted) for the UI, but the link stays "turn open": no queued prompt is sent until the real prompt response arrives, and that late response only closes the hold — the turn already ended once and gets no second `TurnEnd`. If it has not arrived 35 s after the cancel (claude's 30 s floor plus margin), the bridge restarts the link before the next prompt: adapter stopped, then `session/resume` where offered or `session/load` with its history replay dropped; a harness with neither — or a restart that fails to start or restore — ends the agent with a notice, and its queued inputs end as `Dropped` with that cause (ADR-0231 acks). A cancelled turn can never swallow the next input (spike Q9). Independently of that hold, the sweep: kill the processes born under the adapter's tree after the turn started, except the adapter, the CLI it started and the MCP servers started with the session; the processes alive at the cancel are gone within 10 s; after that the sweep keeps watching births under the cancelled turn and kills them until the hold closes (late response or link restart), so the old turn cannot leave new children behind. Queued input is held until the hold closes, so the next turn's processes are never swept. The late response's `usage` is still recorded for the cancelled turn. This kills tool children only; the adapter's own cancel behaviour (claude's 30 s floor, ADR-0437 decision 3) is not changed. Mechanism `turn-leftover-sweep` reuses the platform group/birth facilities that `claude/leftover.rs` uses today.

## 5. Stages

### S52.1 — toolchain and the interface crate
- Implemented (2026-12-03): rust 1.100.0 + wasm32-wasip2; crate `engram-dashboard-agent-harness-api` (WIT 0.1.0: 23 exports incl. 13 `settings-*`, host imports incl. `host-os`); CI ceiling/platform gates; smoke helpers find the daemon via `CACHEDIR.TAG`.
- `rust-toolchain.toml`: the newest stable ≥ 1.97 that is at least two weeks old, plus `targets = ["wasm32-wasip2"]`; fix what the new compiler flags.
- New crate with the WIT world (§3.1, all records defined), the mirroring records and the `guest` feature; builds for the host and for wasm32-wasip2.
- CI: dependency-ceiling and platform gates learn the new crate; a step builds it for wasm32-wasip2.
- Done when: workspace build + tests green on the new toolchain; the wasm build succeeds in CI.

### S52.2 — plugin loader, wasm host, registry
- Handed over from S52.1: a component carries the `engram:api-version` section twice — the loader requires every copy to be equal (else load error); conversions between the mirror records and the wit-bindgen types use exhaustive destructuring so drift fails to compile; build a real guest through `export_harness_plugin!` in CI and check its section; implement the host program resolve and the Windows shim wrapping (platform crate, §2) exactly as the `launch-spec` comment states and test the refusal rule against real `cmd.exe` (the rule's edge cases were moved here from review — decision pending, `docs/tracking.md` T-134).
- Implemented (2026-12-03): crate `engram-dashboard-plugin-host` (manifest, scan, wasmtime host on a per-plugin thread, `PluginHarness`, `HarnessRegistry`), platform local-file open and shim launch (`cmd.exe /d /v:off /s /c`), daemon scan before publish + background load, `harness.list` over the agent crate's read port, ten test plugins + `scripts/build-plugins.mjs`, CI gates (ADR-0439, ADR-0440).
- Review (v9 delta): 2026-12-03 · full (lead Claude; cross-family Codex gpt-6.2-sol, high) · PASS after 5 rounds · reviewed at 1a71edfc.
- `crates/engram-dashboard-plugin-host`: crate header, root `Cargo.toml` member list, a crate-map line in `architecture.md`; manifest parser (§3.3), scan (§4.1), wasmtime host (§3.2), `PluginHarness`, `HarnessRegistry` (id → harness + state loading/ready/error/disabled).
- Bus command `harness.list` (id, name, plugin, modes, folder, state, error; icons only for the UI view, not in LLM text output) per `docs/reference/llm-command-conventions.md`, declared in the agent crate — the daemon keeps one command table and one catalog version (`CommandTable` takes one crate's `COMMAND_SPECS`, `make_daemon_table` wraps the agent table) — over a read port the agent crate defines (plain rows, the start of S52.3's registry port); the daemon adapts the plugin-host registry to that port.
- The file imports' path check is OS code and lives in the platform crate (ADR-0266), next to the resolve and shim rule. It checks the opened handle, not the path: open the file or directory, take its final path from that handle (junctions, links, `..` and short names resolved), refuse it under the Engram data folder (except the plugin's own folder), and read or list through that same handle — a path checked and then reopened could be swapped by a junction in between.
- CI: the plugin-host crate joins the per-crate gates — a workspace-dependency ceiling (exactly api · base · platform in S52.2), the Tauri-free check, a stand-alone `cargo test -p engram-dashboard-plugin-host` step, the fixed crate-name lists of the messaging and daemon-link isolation checks and the shell/daemon release-graph check; it is not in gate 7's zero list. A `cargo test -p engram-dashboard-plugin-host` row in the qa binding table.
- Test plugins under `crates/engram-dashboard-plugin-host/tests/plugins/` built by `scripts/build-plugins.mjs` (own target dir, short path — spike W6 `LNK1104`): `ok` (two harnesses, one override for one of them), `panic`, `spin`, `spin-imports` (an import loop — the 5 s cap), `grow`, `manifest-only`, `bad-manifest`, `api-mismatch`, `reads-data-dir` (the import refuses).
- Done when: registry-level AC7 in a plugin-host integration test and through `harness.list` on a running daemon (good plugins listed; panic/spin/grow give an error, the daemon and other plugins keep answering; a restart re-reads the folder). The UI half of AC7 and "other agents keep running" are checked in S52.3, once spawn uses the registry.

### S52.3 — harness ids through the stack (stage TRD `trd-harness-id.md`)
- Handed over from S52.1: `folder-listing.texts` is passed whole and can exceed the 64 MiB store — decide lazy reads vs a byte cap with a partial notice; `FrontMatterParser` moved to the guest may diverge from the host's parser — decide placement; guests size the command line assuming wrapping on Windows; the host refusal is stricter than today for `extra_args` (two-or-more `%`, odd `"`) — record it as an intended change (T-102).
- Handed over from S52.2 (CI fix): the file-import exception of the trap count is unit-tested on `trap_counts` only — nothing checks end to end that `run()` hands the recorded file time to it, and that time leaves out copying a large listing into guest memory; look again when the settings folder walk lands.
- Handed over from S52.2: `portable-pty` 0.8.1 has no raw-argument API — the shim line (`LaunchCommand::ConsoleLine`) needs its own path into ConPTY spawns; the spawn/settings wait for a `Loading` harness (§4.1, up to 2 s) does not exist yet — `call()` fails at once; the secret-rule bearer check on guest-bound strings is still to build, before launch data reaches a guest; queued calls still run to the end at shutdown (≤ 4 × 5 s); the store limits (ADR-0440) were measured on the test plugins — re-measure on the built-in plugin; modules load one plugin after another (ten test plugins ≈ 28 s, trapping ones ≈ 3 s each); a disabled harness is shown like an uninstalled one (greyed in the create menu with its reason, running agents untouched) with one error notification and a restart action when it is switched off — VS Code's extension-host pattern; user 2026-12-03 agreed to keep it simple and to leave caller-deadline cuts uncounted (ADR-0439 decision 6).
- Rename `AgentBackend` → `AgentHarness` (host trait in `harness.rs`), 「에이전트 하네스」 in UI text (R1).
- Profile/wire/bus/frontend to harness ids (§3.4); create menu and `agent.new`/`agent.spawn`/`agent.spawnInto` take a harness id; the LLM policy reads `llm_create`.
- `plugins/builtin-agent-harnesses`: the `claude` and `codex` terminal policy (materialize, terminal-launch, resume-failure-kind, settings-*, usage-probe-spec/usage-parse); native per-backend modules shrink to the named mechanisms; chat keeps running through `chat.legacy` until S52.5.
- The plain terminal program entry (R9) in the UI and as an LLM command; `src/harnessDisplay.ts`.
- Done when: terminal mode for claude and codex behaves as before (existing tests + live terminal lanes, AC11); AC9; AC7 in full (UI); the grep gate passes.
- Grep gate: no `"claude"`/`"codex"` literal or variant in daemon, agent manager/session/commands, protocol, src-tauri and `src/`, except — permanently: `src/harnessDisplay.ts`, the v0.4.0 usage-slot reader, `builtin/` and `prompts/` content (ADR-0367 decision 5), tests; until S52.5: the legacy chat modules (`backend/claude` stream-json parts, `backend/codex` transport/decoder/protocol); until S52.6: the usage slot UI and its subscription mapping (`UsageSlot.tsx`, `usageCommands.ts`, `src-tauri/src/daemon_client/usage_interest.rs`). Each later stage shrinks the list.

### S52.4 — runtime store (§4.2)
- `runtime/`: pinned Node + adapters from `runtime.lock.toml`, background prefetch after publish, progress push + `runtime.status`, `AgentStatus::Preparing`, override folder, logs.
- HTTP client: one blocking client with rustls (crate chosen in the stage; none in production today), bounded by gate 7 while `runtime/` is in the agent crate (`reqwest::blocking` runs tokio inside).
- Done when: a clean data folder gets Node + adapters without user action; progress visible through `runtime.status` and its push; a failure shows its reason; an integration test runs against a local file server. The slot's progress view is checked in S52.5, the first stage where chat uses the store.

### S52.5 — the ACP bridge and chat mode (stage TRD `trd-acp-bridge.md`)
- Handed over from S52.1: `chat-launch` cannot know the adapter install path — add a runtime ref to `launch-req` or let the host fill the program.
- Open: a busy or late `permission-answer` override answers fail-closed (§3.2) — map that to the ACP wire here; ACP `cancelled` means a cancelled prompt turn, so a live turn needs a reject outcome instead.
- Bounded by gate 7: the bridge is in the agent crate, so the ACP types crate must be tokio- and `futures-util`-free (a schema-only crate or our own serde types) and guest calls go through the plugin-host thread (§3.2) behind the agent crate's port; platform gate 4's exact file list changes in the same change that removes the codex app-server transport.
- `acp/`: an ACP v1 client on the codex chat link's shape (`StdioBidiJson` + `TransportOwned`): initialize → `session/new` (mcpServers = mail endpoint with the bearer header, `systemPrompt` append = priming, `_meta` from `chat-launch`) or `session/load` → the `config-options` (such as the full-access mode) applied and read back before the first prompt, on both new and loaded sessions; a refused option fails the start → prompt.
- Mapping: `session/update` → `OutputEvent` (text, thinking, tool call/result with neutral category from ACP `kind`, plan); `usage_update` → context usage + `usage-from-meta` for live limits; the `session/prompt` response → `TurnEnd` and the per-turn tokens from its `usage`; the sessionId → `SessionIdSink`.
- Mid-turn input stays in our queue until `TurnEnd` (per-item acks, ADR-0231); cancel per §4.4; permission requests → `permission-answer`, default the first allow option.
- Removes: `chat.legacy` and the claude stream-json and codex app-server chat paths, `InputEncoder::ClaudeStreamJson`, the frontend claude `tool_result` parsing and uuid dedup. ADRs 0044/0045/0187/0189 are superseded or amended in this stage.
- D3: try a `_meta` path for a changed priming on claude resume; otherwise new sessions only, shown to the user.
- Done when: AC1–AC6, AC10 in the claude and codex live lanes rewritten for ACP; the slot shows runtime progress on a clean data folder (D1).

### S52.6 — usage list, packaging, docs
- `SlotContent::Usage` as a list with the v0.4.0 reader (§3.4); usage keyed by harness id; AC5 re-checked.
- `scripts/build-release.ps1`: build the plugin, add `plugins/` and the root `runtime.lock.toml` to the copy list, the manifest and the tripwire; third-party notices include wasmtime and the adapters.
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
- wasmtime 51 with a toolchain bump, `concurrency_support(false)`, 64 MiB, fuel for guest compute plus a 5 s wall-clock cap per call, disable after three traps a minute, defaults only for `permission-answer` and usage of a disabled plugin.
- Secret rule: guest inputs are built before token injection and checked against live bearer values; placeholders carry a per-launch nonce.
- Manifests read before publish, modules compiled after; `loading` state.
- Runtime pins with hashes in source and npm lockfiles (D2 for the whole tree); chat agents wait in `Preparing`.
- Plain terminal program is a profile kind of its own; `harnessDisplay.ts` as the one display table; built-in harness ids stay `claude` and `codex`.
- Chat link on the `TransportOwned` shape; mid-turn input held until turn end; cancel sweep per §4.4.
- `chat.legacy` bridges S52.3–S52.4.

User decisions waiting (hold — the TRD goes ahead with the default):
- **Claude settings sources in chat.** `["project","local"]` (default) keeps mail working under a user allowlist like `allowedMcpServers: []` but drops user-level settings and `~/.claude/CLAUDE.md` in chat mode; `["user","project","local"]` keeps them but mail can be blocked by that allowlist.
- **Terms gate before shipping** (ADR-0437): who confirms the Claude terms question before the release — not a legal conclusion here.
- **Harness kinds needing a new host mechanism** (another session-id source) wait for an Engram release; an API-only harness joins only as an external ACP process.

Open, settled in the stage TRDs — the S52.5 stage TRD must also close the cancel-sweep edge cases the parent review kept finding (draining pending birth events and confirming the old turn's children are gone before the next prompt; the sweep/hold timing), reviewed there with the bridge code in view: the ACP Rust types crate; how chat `extra_args` reach each adapter; the HTTP client crate; the settings-* record shapes; where codex's post-open hook check goes under ACP; the ACP link's share of the launch budget (ADR-0360).

## 8. Risks

- Toolchain bump touches every worktree's builds; its own stage.
- S52.3 is the widest refactor (four word-to-variant tables, ~60 files); it lands behind green terminal lanes before chat changes.
- Adapter drift between pinned versions; the live lanes are the guard.
- The dev roster resets once (§3.4).
- First start compiles modules (tens of ms each, spike W2); the `loading` state covers slow disks.

## 9. Review record

- 2026-12-03 · deep (lead + API-contract lens, Claude; cross-family Codex gpt-6.2-sol, high) · PASS after 8 rounds · reviewed at 9d651133 · the cancel-sweep edge-case class moved to the S52.5 stage TRD (review rule: new cases in consecutive rounds).
