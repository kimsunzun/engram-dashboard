# Parent TRD trd.md §2 (module boundaries) and §3 (contracts) — extract; claims, verify in code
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