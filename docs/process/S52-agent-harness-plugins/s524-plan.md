# S52.4 plan — the runtime store (planning note for the orchestrator)

- Revision 2 (2026-12-07): reworked after the TRD review (full: Claude lead + Codex, both FIX) and main's decisions D-a (the Preparing flow moves to S52.5) and D-b (the override input is a file the daemon reads).
- Revision 3 (2026-12-07): round-2 re-review (both FIX).
- Revision 4 (2026-12-07): round-3 re-review (both FIX, narrow).
- Revision 5 (2026-12-07): round-4 re-review (lead PASS, codex FIX) and main's class-level decision D-c: **npm installs offline** from a cache filled with tarballs our Rust downloader fetched and verified.
- Revision 6 (2026-12-07): round-5 re-review — the process-level npm boundary (git/remote/file/directory off, fake git, loopback tripwire), the redirect host rule, and cache-add isolation. §8 maps every round's findings to their changes.
- Revision 7 (2026-12-07): the review stopped at the rework cap; the user accepted the plan with the last round's open findings fixed here, without another round (§9). Fixed: custom-registry tarballs under `--allow-remote=none`, the stale-daemon check in stop_smoke, the redirect origin includes the port.

Read-only survey at HEAD of `v0.5.0/feat/agent-harness-plugins` (2026-12-07, after S52.3b chunk 7c). Contract: parent `trd.md` §3.3, §4.1, §4.2, §4.3, §5 "S52.4", §6, §7, §8. There is no stage TRD; the parent item plus §4.2 is the TRD, with the departures in §0.

Closed decisions this plan keeps:
- PRD D1: the daemon downloads Node + the pinned adapters, and the adapters run the user's installed CLI through `CLAUDE_CODE_EXECUTABLE` / `CODEX_PATH`.
- PRD D2: pinned per release.
- TRD §7: "Runtime pins with hashes in source and npm lockfiles".
- ADR-0264: tuning values go in `daemon\config\`. ADR-0437: pinned adapters, no `npx`. ADR-0439: the store is in the agent crate, bounded by gate 7. ADR-0449: no CLI redistribution. ADR-0452: the shared background-work popup. ADR-0453: only trusted plugins run.

Where the TRD and the code differ, the code is described.

## 0. Departures from the TRD, and where the TRD and the code differ

**Departures (main's decisions):**
- **D-a — no `AgentStatus::Preparing` in S52.4.** TRD §5 S52.4 lists `AgentStatus::Preparing`, and §4.2 describes the chat agent that waits in it. The whole flow moves to S52.5's stage TRD, where the ACP bridge is in view: the variant, the session without a transport, the launch-epoch guard, the spawn reply with the snapshot, and the gate the manager asks. S52.4 adds no status variant, makes one protocol bump (for `runtime.status` + its push), and touches no frontend status code. The reviewers' concerns are handed over in §7.
- **D-b — the override input is a file the daemon reads, not a setting or an env var.** The release daemon is launched through WMI, which passes no environment. See `src-tauri/src/discovery/mod.rs:38` ("The ENGRAM_DATA_DIR override does not reach the WMI path") and :497 ("The WMI mechanism cannot pass environment variables"). `daemon/src/data_dir.rs:18-22` calls `ENGRAM_DATA_DIR` a test isolation escape hatch, not a deployment knob. Default: `<data>/daemon/config/runtime.toml` — ADR-0264 decision 2 reserves `daemon\config\` for tuning values, and no existing name collides. Still an ask-later fork (U1).
- **Side effect for developers (main tells the user).** Every WMI-launched dev daemon will download ~120 MB once per worktree into its `.engram-dev/runtime/`: `scripts/rebuild-run-*.bat`, `scripts/launch-detached.ps1` and the ignored `real_wmi_spawn_*` tests. The test-only env seam cannot reach them (WMI passes no env). After that the store is warm.

- **D-c — npm runs offline (main, class-level fix).** The TRD says "install with `npm ci --ignore-scripts`", which lets npm reach the registry. Codex found a new way npm could resolve or fetch outside the pinned set in three rounds in a row (lock entries, then `package.json`, then version satisfaction and missing bundled children). So the boundary moves:
  - Our Rust downloader fetches every needed lock entry's tarball, checks it against the lock's sha512 and seeds a fresh per-install npm cache.
  - npm then runs `npm ci --offline` with no registry access.
  - Anything outside the verified set fails closed.
  - The boundary has four layers:
    1. the staged `package.json`/lock validation (git, URL, file and directory specs refused before npm runs);
    2. npm's own config disabling git, remote URLs, files and directories;
    3. a non-existent git executable;
    4. a loopback tripwire registry.
    `--offline` alone is not enough: npm allows git by default, and its resolver can run `git ls-remote` for hosted-git shorthand outside the cache (round 5).

- **D-d — adapters live under `<data>/runtime/adapters/` (main, chunk 1).** TRD §4.2 and ADR-0469 decision 5 put them at `<data>/runtime/<plugin id>/…`; a plugin id may be `node` (plugin-host `check_id` allows it), which would share the Node folder and confuse GC. Chunk 7 amends ADR-0469. The plugin lock also drops the undefined `node` field (no consumer).

**Where the TRD and the code differ:**
1. **No daemon settings store.** §4.2 says "`runtime_dir` setting". Settings live in the shell (`src-tauri/src/settings/`), and the daemon outlives the shell. Hence D-b.
2. **`npm ci --ignore-scripts` alone downloads the bundled CLIs.** On Windows: the SDK's `-win32-x64` CLI package (416 MB unpacked) and `@openai/codex`'s `win32-x64` binary package (549 MB). PRD D1 says the adapters run the user's CLI, so the install adds `--omit=optional` (measured: 70 MB + 18 MB, §2.3). `@openai/codex` itself stays: it is a regular dependency of codex-acp (a 13 KB launcher). Only its platform binaries are optional.
3. **The built-in codex chat table has no `cli_env`.** `plugins/builtin-agent-harnesses/plugin.toml` has `cli_env = "CLAUDE_CODE_EXECUTABLE"` for claude and nothing for codex; TRD §3.3's example has the same gap. Without the platform binary, codex-acp's fallback `require.resolve("@openai/codex/bin/codex.js")` finds a launcher with no binary. So S52.5 must add `cli_env = "CODEX_PATH"` (§7).
4. **`PROTOCOL_VERSION` is already 10** (`crates/engram-dashboard-protocol/src/lib.rs:101`). TRD §3.4 planned 9 → 10 together with `Preparing`. S52.3a bumped to 10 without it, and v0.4.0 shipped 7. The branch bumps once per wire change, so S52.4 bumps 10 → 11 for `RuntimeChanged` (fork M6).
5. **The scan cannot tell "complete" from "unreadable".** `plugin-host/src/registry.rs:679-694` `plugin_folders` swallows three kinds of error: a `read_dir` open error (logs, returns empty), iterator errors (`filter_map(Result::ok)`), and `is_file()` errors (a failed metadata call reads as "not a plugin"). §4.2's "incomplete scan removes nothing" needs a completeness flag (chunk 5).
6. **"The `UsageLimitSnapshot` pattern" is two things.** The snapshot + monotonic revision + "keep the largest" part fits. The subscription roster around it (`usage_service/watch.rs` `UsageWatch`) is more than this needs. The model is the `HarnessesChanged` broadcast (`connection_core.rs:2498`), here carrying the snapshot (fork M5).
7. **ADR-0452 came after TRD v9.** S52.4 ships the snapshot as data (`runtime.status` + push) and no UI. A T-164 batch producer reads that same data later (U2; recorded in chunk 7's ADR).
8. **`DataLayout` is in the daemon crate.** `runtime_dir()`, `wasm_cache_dir()` and `plugins_dir()` exist (`data_dir.rs:363-379`). The daemon passes paths into the agent crate's store; no new accessor.
9. **The release packager ships no runtime lock files.** `scripts/build-release.ps1` copies only the plugin's fixed file list (:65, :269), and its tripwire refuses any subfolder in the plugin (:340). So a release cut between S52.4 and S52.6 has no root lock and no plugin lock. The store must handle "no lock" quietly (§3, chunk 4). S52.6 must carry the root Node lock, the plugin lock and the nested npm manifests (§7).
10. **Probably moot for S52.5:** ADR-0437's concern that the MCP bearer lands on the CLI command line with `CLAUDE_CODE_EXECUTABLE`. claude-agent-acp 0.115.0 sends MCP servers and settings over stdin (`mcpServersDelivery: "initialize"`) and needs CLI ≥ 2.1.328. Likely: read from the package source, not run (§7).

## 1. What exists vs what must be built

| Area | Exists (measured) | To build in S52.4 |
|---|---|---|
| Data paths | `DataLayout::runtime_dir` = `<data>/runtime`, `wasm_cache_dir`, `plugins_dir`. Install root: `find_install_root` (`data_dir.rs:165`). `daemon\config\` does not exist yet (ADR-0264 decision 2) | a `daemon_config_dir()` accessor + the `runtime.toml` reader (D-b). The daemon hands the paths to the store |
| `runtime/` module | none (`agent/src/lib.rs`) | `agent/src/runtime/{mod,lock,layout,snapshot,fetch,unpack,npm,store,gc}.rs` |
| Lock files | none. The manifest parser takes `[agent_harnesses.chat] adapter` (`plugin-host/src/manifest.rs:130-147, 250`). The built-in plugin names `claude-agent-acp` and `codex-acp` | root `runtime.lock.toml`; the plugin's `runtime.lock.toml` + one `package.json`/`package-lock.json` per adapter |
| Status | `AgentStatus` has no `Preparing` (agent `types.rs:8`, protocol `domain.rs:15`) | nothing (D-a) |
| `runtime.status` | none. Bus commands are declared in agent `commands.rs` (`harness.list` at :1236) | `runtime.status` (llm-command-conventions) + `AgentEvent::RuntimeChanged` |
| Background start | `daemon/src/lib.rs:923` `spawn_module_load` after the publish (8.5) | runtime ensure at 8.6, behind the boot seam (chunk 6) |
| Plugin → demands | the registry holds manifests, `admitted`, `Trust`; no adapter listing | `runtime_demands()` (trusted), `runtime_keep_set()` (all admitted), `scan_complete()` |
| HTTP | none in production (`reqwest` = daemon dev-deps; no `rustls`/`ring`/`aws-lc` in `Cargo.lock`) | `ureq ~3.6` + `rustls` (ring, no defaults) + platform verifier |
| Archives / hashing | `sha2 0.10` is already an agent dep | `zip` (no defaults, deflate), `tar`, `flate2` |
| Platform helpers | `os::host_os` (`os.rs:14-27`). `fs::retry_busy` (`fs.rs:305`). `fs::rename_no_replace` (`fs/rename.rs`). `spawn::prepare_tree_root` + `TreeRoot` (`spawn.rs:79`: decides the creation flags itself — do not also call `hide_console_window`; :96: on POSIX dropping it ends nothing) | `os::host_arch()` + `runtime_platform_key() -> Option<&'static str>` |
| Gates | gate 7 (`ci.yml:1837`, header ⑦ in `platform/src/lib.rs`); gate 5 (direct OS crates, `ci.yml:1586`); gates 4/6 (no OS cfg outside platform); licence gate (`scripts/licenses/about.toml`, Windows target, no `CDLA-Permissive-2.0`); harness-word gate (scans `agent/src`, not `plugins/`) | all stay green; `runtime/` names no harness id |
| Logging | §4.3 levels; `docs/reference/logging-conventions.md` | warn: failures, retries, hash mismatch, npm failure. info: start/finish, one "no lock" line |

## 2. External facts (primary sources, checked 2026-12-07)

### 2.1 Adapters (npm registry metadata, `https://registry.npmjs.org/<name>`, plus the package tarballs read locally)

| | claude | codex |
|---|---|---|
| Package | `@agentclientprotocol/claude-agent-acp` (the old `@zed-industries/claude-code-acp` stopped at 0.16.2, 2026-02-17) | `@agentclientprotocol/codex-acp` |
| Latest stable | 0.115.0 (2026-12-04). The spike measured 0.114.0 | 2.13.0 (2026-12-02), the version the spike measured. 2.13.1 is in preview |
| Node | `engines.node >=22`. Highest floor in the tree; the SDK says ≥ 18.14 | no `engines`. Highest in the tree: `open` etc. need ≥ 20 |
| bin / launch | `claude-agent-acp` → `dist/index.js` (ESM). ACP on stdio with no args; `--cli` forwards to the CLI instead | `codex-acp` → `dist/index.js` (one 2.4 MB bundle). ACP server when `argv[2]` is not `login`/`cli` |
| Run as | `<node> <install>/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js` | `<node> <install>/node_modules/@agentclientprotocol/codex-acp/dist/index.js` |
| Deps pinned | exact: `@anthropic-ai/claude-agent-sdk 0.3.333` (a regular dependency; only its eight `-<os>-<arch>` CLI packages are optional), `@agentclientprotocol/sdk 2.12.0`, `zod 4.6.7`, `diff 9.0.0` | ranges: `@openai/codex ^0.172.0` (resolves to 0.172.0; a **regular** dependency, a 13 KB launcher — only its six platform-binary packages are optional), `@agentclientprotocol/sdk ~2.12.0`, … |
| User CLI | `CLAUDE_CODE_EXECUTABLE` wins over the bundled CLI (`dist/claude-cli.js` `claudeCliPath`). Needs Claude Code ≥ 2.1.328, otherwise the session fails at start with a named error | `CODEX_PATH` wins (`startCodexConnection`: cross-spawn on Windows). Without it, the bundled `@openai/codex/bin/codex.js` |

Confidence: certain for names, versions, engines, bin and deps (registry JSON). Launch lines and env precedence: certain as code reading of the published `dist` (not run here; the spike ran 0.114.0 and 2.13.0 on Windows).

### 2.2 Node distribution (`https://nodejs.org/dist/index.json`, `https://nodejs.org/dist/v24.23.0/SHASUMS256.txt`, `https://raw.githubusercontent.com/nodejs/Release/main/schedule.json`)
- Lines: v26 "Lithium" is Active LTS (since 2026-10-28, latest 26.14.0, 2026-11-30). v24 "Krypton" is Maintenance LTS (since 2026-10-20, end 2028-04-30, latest 24.23.0, 2026-11-30, npm 11.21.3). The spike ran 24.22.3. Certain.
- URL: `https://nodejs.org/dist/v<ver>/<file>`. Files per target: `node-v<ver>-win-x64.zip` (Windows: zip, also 7z/msi), `node-v<ver>-linux-x64.tar.gz` / `.tar.xz`, `node-v<ver>-darwin-arm64.tar.gz` / `.tar.xz`, `node-v<ver>-darwin-x64.tar.gz` / `.tar.xz`. Certain.
- `SHASUMS256.txt`: one line per file, `<64 hex><two spaces><file name>`. Signed copies sit beside it: `SHASUMS256.txt.asc` (clearsigned) and `.sig`. For 24.23.0: win-x64.zip `7f8cb558…8772`, linux-x64.tar.gz `87245483…b49a`, darwin-arm64.tar.gz `fceeebf5…57c6`, darwin-x64.tar.gz `fea7684e…f666`. Copy the full values from the file when pinning. Certain.
- Archive layout (well known, not re-listed here): one top folder `node-v<ver>-<os>-<arch>/`. Windows: `node.exe` and `node_modules/npm/bin/npm-cli.js` at its root. Unix: `bin/node` and `lib/node_modules/npm/bin/npm-cli.js`. Likely. Chunk 1 records these per-artifact paths in the lock file as data, so code never branches on the OS.

### 2.3 `npm ci --ignore-scripts` feasibility (measured in the scratchpad with Node 24.22.3 / npm 11.19.1)
- Resolved lockfiles (`npm install --package-lock-only --ignore-scripts`, lockfileVersion 3): claude-agent-acp 0.115.0 = 115 packages, codex-acp 2.13.0 = 30. **No package in either tree has `hasInstallScript`**, so `--ignore-scripts` skips nothing the adapters need. The only optional packages are the CLI platform packages (8 for the SDK, 6 for codex), each with `os`/`cpu`, so one lockfile serves every OS. Certain for these versions.
- `npm ci --ignore-scripts --omit=optional --no-audit --no-fund`: exit 0 for both. claude = 107 packages, 70 MB, 14 s. codex = 24 packages, 18 MB, 6 s (warm DNS, fast link). Both `dist/index.js` entries present. Longest relative path under `node_modules` = 116 characters. Certain (measured).
- npm prints an update notice. Pass `--no-update-notifier` (or `npm_config_update_notifier=false`).
- Peer dependencies (`@anthropic-ai/sdk`, `@modelcontextprotocol/sdk`, …) are installed (`peer: true` in the lock). Do not pass `--omit=peer`.
- **Offline install (D-c), measured with npm 11.19.1 / Node 24.22.3.** Setup: each non-optional lock entry's `resolved` tarball downloaded separately (24 for codex, 107 for claude), then `npm cache add <files…> --cache <fresh dir> --offline`, then `npm ci --offline --ignore-scripts --omit=optional --cache <that dir> --registry=http://127.0.0.1:9`.
  - Result: exit 0 for both ("added 24 packages", "added 107 packages"), entry scripts present.
  - With one tarball missing from the cache, `npm ci --offline` failed closed: "cache mode is 'only-if-cached' but no cached response is available".
  - Neither lock has `inBundle` entries.
  - Passing all 107 files in one `npm cache add` call broke the shell command line; batches of 15 worked. So the store batches by argv length.
  - npm 11.19.1 has `allow-git`, `allow-remote`, `allow-file` and `allow-directory` (each `all` | `none` | `root`, default `all`), plus `git` (the git command, default `git`); source: `@npmcli/config/lib/definitions/definitions.js`. Measured:
    - `npm ci --offline … --allow-git=none --allow-remote=none --allow-file=none --allow-directory=none --git=<missing exe>` installs the codex lock (exit 0).
    - `npm cache add <local tgz>` **needs `--allow-file=root`**; with `none` it fails ("Fetching packages of type \"file\" have been disabled"). So a user npmrc with `allow-file=none` would break seeding unless we set the flag ourselves.
  - Not yet re-checked on the npm that Node 24.23.0 ships (11.21.3). Chunk 3 repeats every outcome above: success on both locks, fail-closed with one tarball missing, and the flag behaviour.
  - Fallback if a later npm refuses: a loopback-only registry served by the store from the verified tarballs (still no outside access).

### 2.4 HTTP client against gate 7 (crates.io API + `cargo tree -e normal --target all` in throwaway crates)
- `ureq` 3.6.0 (2026-12-05, MSRV 1.85). Default features `rustls` + `gzip`; in 3.6.0 the `rustls` feature implies the **aws-lc-rs** provider (`_aws-lc-rs`, a C/cmake build) and `webpki-roots` — the default provider changed in this minor (review finding; the feature table above is from the 3.6.0 crates.io metadata). So the dependency pins the minor (`~3.6`) and every bump re-measures gate 7 and the licence gate.
- Measured trees, all with **0 tokio / mio / futures-util lines**: default (29 crates, aws-lc-sys); `default-features = false, ["rustls-no-provider", "rustls-webpki-roots"]` + `rustls 0.23 [ring, std, tls12]` (35 crates); `["rustls-no-provider", "platform-verifier"]` + rustls/ring (63 crates with `--target all`). Archives `zip 9.9 [deflate]` + `tar 0.4` + `flate2 1` also come to 0. The workspace must re-measure, because feature unification can differ.
- License gate: `webpki-roots` (and `webpki-root-certs`) are `CDLA-Permissive-2.0`, which is **not** in `about.toml` `accepted`. The Windows-target tree of ureq + `platform-verifier` + ring has only accepted licenses (ring `Apache-2.0 AND ISC`, rustls-webpki ISC, subtle BSD-3-Clause, schannel MIT, rest MIT/Apache). ring's license files may need a `licenses/rust/ring.txt` replacement for the generator's text check (unverified).
- Proxy: ureq 3 reads proxy env vars by default (likely, from docs memory; verify in chunk 2). `win-system-proxy` is an opt-in feature (Windows registry proxy; PAC scripts are not covered by it — unverified).
- Node's own TLS (npm) uses Node's bundled CA list, not the OS store. Since D-c, npm makes no network request, so this no longer matters: only the Rust downloader goes online.
- Per-read stall timeout: ureq 3 has connect / recv-response / recv-body / global timeouts. Whether it has a per-read idle timeout is **unverified**. Chunk 2 checks; else add a stall watchdog in our reader.

### 2.5 Conventions referenced
- Zed: `node.path` / `node.npm_path` / `node.ignore_system_version` settings (https://zed.dev/docs/reference/all-settings, via search summary; likely). Zed prefers a recent-enough system Node and downloads its own otherwise. Engram pins its own Node (closed, TRD §7).
- Windows corporate proxies are usually set system-wide (WinINET settings, often a PAC script), not in env vars (general knowledge, not measured) — relevant to fork U3.
- Retries: cargo `net.retry` default 3. Low-speed abort: cargo `http.low-speed-limit` 10 B/s over `http.timeout` 30 s. From cargo docs memory, not re-fetched; check in chunk 2.
- Peer survey of how ACP clients obtain Node for the adapters (2026-12-08): `docs/research/acp-adapter-node-runtime-2026-12-08.md` — closest precedent = Block's Buzz / Berd (Tauri, same adapters, pinned + checksummed Node download).


## 3. Shape the chunks build to (proposal; forks in §5)

- **Host lock** `<install>/runtime.lock.toml`:
  - `[node] version, base_url` — must be `https://`. An `http://` loopback URL is accepted only when the agent crate is built with its `test-support` feature (the base/platform pattern: turned on from dev-dependencies only — the daemon's and the agent's own — never a production switch; the CI "test-support stays out of release graphs" gate learns the agent crate). The daemon reaches it only through a new daemon feature `runtime-fixtures` that forwards `engram-dashboard-agent/test-support`. It is turned on from the daemon's self-dev-dependency (the `test-harness` forwarding pattern, `daemon/Cargo.toml:16-24`). The daemon's `test-support` feature stays empty, as its comment demands.
  - `[node.artifacts."<platform key>"] file, sha256, node, npm_cli` — `node`/`npm_cli` are paths inside the archive's top folder.
- **Plugin lock** `<plugin>/runtime.lock.toml`: `registry` (default `https://registry.npmjs.org/`; `http` only under `test-support`), then `[adapters.<key>] dir, bin, omit_optional` (default true; **honoured**: `--omit=optional` is passed only when it is true). Both files are `deny_unknown_fields`, and paths that leave their folder are refused.
- **Offline install (D-c) — the boundary.** For each adapter install:
  1. Collect the lock entries npm will need: every non-root entry with `resolved`. With `omit_optional`, skip optional entries; without it, take the optional entries whose `os`/`cpu` match the host. `libc` is ignored, so this is a superset of what npm installs (safe: extra verified tarballs in the cache are unused). Every entry needs a fetch: `inBundle` is refused (§3 lock entries). A sha1-only `integrity` fails the validation (fail closed).
  2. Each URL must be https, on the lock's registry origin (scheme, host and effective port) and end in `.tgz`, with a well-formed sha512 integrity.
  3. The Rust downloader (chunk 2, sha512 mode) fetches each tarball into `.tmp/<install>/tarballs/` and checks it against its integrity. It retries per file. **Every redirect hop** must stay https and on the lock's registry origin — the same host **and the same effective port** (443 when the URL names none); a hop elsewhere, including another port on the same host, fails that file with no request to it. Redirects are followed by our code (ureq auto-redirect off, at most 5 hops), so each `Location` is checked before it is requested.
  4. Seed a fresh `.tmp/<install>/cache/` with `npm cache add <files…> --cache <that> --offline --allow-file=root --allow-git=none --allow-remote=none --allow-directory=none`, batched by argv length.
  5. Run `npm ci --offline --allow-git=none --allow-remote=none --allow-file=none --allow-directory=none …` against that cache.
  - Both phases share:
    - empty `--userconfig` and `--globalconfig`;
    - `--git=<runtime>/.tmp/<install>/no-git.exe`, a path that does not exist (a test build points it at a recording fake);
    - the child env allow-list (no proxy, no `GIT_*`);
    - `--registry=http://127.0.0.1:<port>` of a **production tripwire**: the store binds an ephemeral 127.0.0.1 listener for the whole npm run, and any accepted connection fails the install (`Failed{"npm tried the network"}`);
    - `--replace-registry-host=always`. With `--allow-remote=none`, npm accepts a tarball only if it classifies it as registry-mediated, and the default (`npmjs`) rewrites only registry.npmjs.org URLs. So a lock on any other registry (a custom plugin's mirror, or the tests' local server) would fail npm's origin check before the seeded cache is read (Arborist `reify.js`, pacote `fetcher.js` — Codex citation, 「미검」). `always` makes every `resolved` URL registry-mediated; the cache is content-addressed by integrity, so the lookup is unchanged. If the pinned npm still refuses (chunk 3 test), fall back to rewriting the staged lock's `resolved` origins to the tripwire origin after the lock hash is taken;
    - `prepare_tree_root` → attach → start, the timeout and the cancel.
  6. A missing bundled child, a version that needs metadata, a stray dependency, or a git/URL spec that slipped past step 2 fails closed (flags, missing git, tripwire).
  7. The staging cache and tarballs are removed with the staging folder.
- **Staging and validation (boundary layer 1).** The store copies `package.json` + `package-lock.json` into staging first. Everything after that reads only the staged bytes: validation, the 12-hex install folder name and the receipt's lock hash. npm builds its ideal tree from `package.json` before it compares the lock (npm `ci.js` / `validate-lockfile.js` in the npm that Node 24.23.0 ships — reviewer citation, not re-read here). So both files are validated together:
  - `package.json` may hold only `name`, `version`, `private` and `dependencies`. No `devDependencies`, `optionalDependencies`, `peerDependencies`, `overrides`, `workspaces`, `bundleDependencies` or `scripts`.
  - Its `dependencies` must equal the lock root's (`packages[""].dependencies`), and each one must resolve to a `node_modules/<name>` entry.
- **Lock entries:**
  - `lockfileVersion` 3 only.
  - Every `packages` entry except the root needs a `resolved` URL under the lock's `registry`, ending in `.tgz`, plus a well-formed `integrity`: `sha512-` followed by base64 that decodes to exactly 64 bytes.
  - `inBundle` is refused anywhere (chunk 1 review: npm unpacks a missing bundled child from `resolved`); every entry needs its own URL and sha512. Lock entries are allow-listed.
  - Refused: `git+…`, `file:`, `link: true`, directory or workspace entries, any other host, missing integrity.
  - A refused pair makes that key `Failed{reason}`; npm never starts and no request leaves the machine.
  - The plugin-host side reads lockfiles with its own size cap (4 MiB; the measured locks are 55 KB and 15 KB), not `MAX_MANIFEST_BYTES` (256 KiB, `manifest.rs:19`).
- **Store layout** `<data>/runtime/`:
  - `node/<version>/`
  - `adapters/<plugin id>/<adapter key>/<12 hex of the lockfile SHA-256>/` (D-d)
  - `.tmp/` — staging, and the landing place of deletes.
  - `.engram-ready.json` inside each final folder: Node version, npm version, lock hash, omit flags, time. For Node it also records the artifact key and the pinned archive SHA-256; reusing a managed or override Node requires both to match. A folder without a matching marker is not ready.
  - Reinstall after a marker mismatch: move the old final folder into `.tmp/` first, then rename the new one in. `rename_no_replace` refuses an existing target.
- **Readiness.** One predicate, `EntryState::usable()` = `Ready` or `Override`; nothing else reads readiness.
- **Override folder** (D-b, U1): `[runtime] override_dir = "<path>"` in `<data>/daemon/config/runtime.toml`.
  - The path must be absolute. It is resolved through the platform crate's handle-based final-path helper (junctions, links and short names, the S52.2 file-import check), and refused when the resolved path is `<data>/runtime/` or inside it. `<data>/runtime/` is resolved the same way, so both sides are compared as final paths (the `\\?\` form on Windows). A refused override = warn once, no override.
  - A `runtime.toml` that fails to parse = warn once + defaults (ADR-0264: `config` is preference; deleting it returns to defaults).
  - It must hold **a copy of a store**: the same layout, including the lock-hash folder names.
  - "Has the needed entry" means:
    - for Node: both `node/<pinned version>/<artifact node path>` and `<artifact npm_cli path>` exist, **and** its `.engram-ready.json` names this host's artifact key and the pinned SHA-256. A Node copied from another OS or arch, or from another pin, is not used. A Node-only override (no npm CLI) is not used at all; the fallback install downloads and uses the managed Node;
    - for an adapter: `<plugin id>/<adapter key>/<12 hex of the current lockfile>/` exists, holds the `bin` file and has a `.engram-ready.json` whose lock hash matches.
  - So only a store copied from an Engram of the same plugin version works. A hand-made `npm install` does not. This narrows the TRD's "manually installed Node + adapters" route to a copied store (U1 asks the user).
  - Read-only, no network for that entry, contents not re-hashed (the user's copy). A missing entry falls back to the normal download (or `Failed` if fork U1 says the override is exclusive; default: fall back).
- **Snapshot.** `RuntimeSnapshot { revision: u64, node: EntryState, adapters: Vec<(RuntimeKey{plugin, adapter}, EntryState)> }`.
  - `EntryState` is one of: Unavailable{reason}, Queued, Downloading{bytes, total?}, Verifying, Unpacking, Installing, Ready{path}, Override{path}, Failed{reason, url?}.
  - Unavailable{reason} covers "no lock in this build", "no Node build pinned for <os>-<arch>" and "prefetch off" (the test seam; never shown as Queued).
  - Adapters behind a failed Node are `Failed{reason: "needs Node: <node reason>"}`.
  - Reasons and URLs are redacted (userinfo, tokens) before they enter the snapshot.
- **Worker.** One thread owned by the store: Node first, then adapters, serially.
  - `ensure(demands)` is idempotent.
  - A `Failed` key is retried only by a later `ensure` naming it.
  - `shutdown()` sets a cancel flag and wakes the worker. Every wait has a bound and a checkpoint:
    - DNS: ureq `timeout_resolve` 10 s; connect 30 s; each read 30 s.
    - Retry backoff waits on a condvar that the cancel wakes.
    - Extraction checks the flag per entry.
    - npm: the npm step owns the `Child` and its `TreeRoot`. It polls `try_wait` every 100 ms against the cancel flag and its deadline; on either it calls `TreeRoot::kill(&mut child)` (`spawn.rs:142`, needs `&mut Child`) and then `wait()` to reap.
  - The worker is a **detached std thread**. It never holds process exit: Rust ends the process when `main` returns, whatever other threads are doing. It signals its own exit on a channel.
  - `shutdown()` is split in two. `cancel()` sets the flag and returns at once without waiting for a listener; a call already past its cancel check may still start, none starts after `wait_exit` returns true (chunk 4 review). `wait_exit(timeout)` blocks with `recv_timeout` until **both** the worker and `runtime-notify` have signalled their exit. The worst case left running is one blocking request step inside the detached thread (bounds as M17).
- **Ports.** A `Fetcher` (ureq / fake) and an `Installer` (npm / fake); `on_change(listener)` as in `HarnessRegistry::on_change`.
- **Push coalescing.** At most one `Downloading` update per entry per 250 ms. Every state change (and the final byte count) is sent at once.
- **Notify thread.** A second named std thread, `runtime-notify`, owned by the store, delivers `on_change` and runs the coalescing and the 1 s settle timer on a condvar wait with a timeout (the agent crate has no async runtime). Listeners therefore never run on the worker, and the timer fires while the worker is blocked in a download.
- **Lost terminal push.** A connection whose queue is full skips a broadcast (the `LibraryChanged`/`HarnessesChanged` rule, review ref I12). So the daemon re-sends the current snapshot once, 1 s after any entry reaches a terminal state (Ready, Override, Failed, Unavailable) — the settle push. Receivers (S52.5's slot, LLM waiters) re-ask `runtime.status` on (re)connect, and every 5 s while any entry they show is not terminal.
- **Missing locks** (a release before S52.6, §0.9):
  - No root lock: `node` = `Unavailable{"no runtime.lock.toml in this build"}`, adapters the same, one info line at start, no retries, no warn.
  - No plugin lock for a named adapter: that key is `Unavailable` the same way.
- **GC.**
  - Inputs: `scan_complete` and the keep set: the pinned Node version plus, for **every admitted manifest** (disabled, trap-disabled and not-trusted included), each named adapter's current lock-hash folder.
  - **Fails closed.** GC deletes nothing in that run unless all hold:
    - the scan was complete;
    - **no plugin was refused at the scan** (a refused manifest has no id to keep; a plugin whose module fails to load later stays admitted and keeps its adapters) and the built-in plugin was admitted (registry `gc_blocker()`, chunk 5);
    - every admitted plugin **that names a chat `adapter`** had its `runtime.lock.toml` and named lockfiles read and parsed. A plugin with only `command` chats, or no chat, needs no lock;
    - the host lock is present and valid.
    Missing locks in a pre-S52.6 release therefore mean no GC — intended. Each start logs one info line naming why GC skipped (the first failed condition), or what it removed.
  - Deletes by renaming the folder into `.tmp/` first (`rename_no_replace` under `retry_busy`), then removing it. A crash leaves only `.tmp/` debris, swept at start.
  - **S52.4 has no live install references**: no agent runs an adapter until S52.5. So GC keeps what a manifest names and nothing counts as in use. The "keep the exact folder a running agent holds, even when its lock hash is no longer current" rule is S52.5's (§7).

## 4. Chunks

Order: **1 → 2 → {3, 5} in parallel → 4 → 6 → 7.** Chunk 3 needs chunk 2's `tar`/`flate2` deps and its test file server, and both edit agent `Cargo.toml`/`Cargo.lock`/`runtime/mod.rs`. Chunk 5 only needs chunk 1's lock parser. Each chunk lands green on its own.

| # | Content | Files / functions | Tests | Done when |
|---|---|---|---|---|
| **1. Locks, layout, snapshot** (no network) | module skeleton; host + plugin lock parsers (https-only `base_url`/`registry`, `http` loopback only under the new agent `test-support` feature); `package-lock.json` validator (§3); store paths; `.engram-ready.json` type; snapshot + revision; `usable()`; `runtime_platform_key()` → `None` for an unsupported arch; pinned data files | agent `src/lib.rs`, `Cargo.toml` (`[features] test-support`, a self dev-dependency turning it on), new `src/runtime/{mod,lock,layout,snapshot}.rs`; `ci.yml` (the agent joins the "test-support stays out of release graphs" gate); platform `src/os.rs`; new root `runtime.lock.toml`; new `plugins/builtin-agent-harnesses/runtime.lock.toml` + `runtime/<key>/{package.json,package-lock.json}`; `.gitattributes` (`-text` on those lockfiles) | unknown key; bad hex; http `base_url` refused without `test-support`; lockfile validator refuses `git+`, `file:`, `link`, foreign host, missing integrity, lockfileVersion ≠ 3, and accepts the two committed built-in locks; path escape refused; key charset; 12-hex name from fixed bytes; revision strictly grows; root lock parses and covers every `Some` key; unsupported arch → `None` → `Unavailable` reason names os-arch | agent + platform tests; harness-word gate |
| **2. HTTPS download, verify, unpack** | `fetch(url, integrity, dest, progress, cancel)` where integrity is SHA-256 hex (Node archives) or SRI `sha512-…` (npm tarballs, D-c): hash while streaming, 3 retries with backoff, resolve 10 s (`timeout_resolve`), connect 30 s, per-read 30 s, total deadline 15 min, cancel between reads and during backoff; reasons name the (redacted) URL. TLS made explicit: `ureq = { version = "~3.6", default-features = false, features = ["rustls-no-provider", "platform-verifier"] }` + `rustls = { default-features = false, features = ["ring", "std", "tls12"] }`, ring's provider handed to ureq's TLS config (no process-global default), the effective proxy and `no_proxy` handed to ureq's proxy builder (`ProxyBuilder::no_proxy`, reviewer-named API; verify), `RootCerts::PlatformVerifier` chosen explicitly, https-only on every hop. Redirects are followed by our code with auto-redirect off, so each hop's origin (host + effective port) is checked: the Node `base_url` origin for Node archives, the lock's registry origin for npm tarballs. `unpack_zip`/`unpack_tar_gz`: strip the top folder, then refuse absolute paths, `..` and any symlink or hardlink whose target (after the strip) leaves the staging folder; never write through a link the archive created (links are created last, or every write path is checked for an existing link component) | agent `Cargo.toml` (+ureq, rustls, `zip = { default-features = false, features = ["deflate"] }`, tar, flate2), `Cargo.lock`; `src/runtime/{fetch,unpack}.rs`; `tests/runtime_fetch.rs` + `tests/support/file_server.rs` (std `TcpListener`; HTTP for logic tests via a test-only loopback-http allowance) + a TLS mode (rustls server from a **committed test CA + cert fixture — the private key is labelled test-only in its file name and a README line, and is trusted nowhere outside these tests**, client trusting it through a test-only `RootCerts::Specific` seam); maybe `licenses/rust/ring.txt` | over the local server: 200 OK; 404 → reason has the URL; hash mismatch → temp gone; short body; refused connection; stall → per-read timeout; total deadline; retry count; cancel mid-body and during a backoff wait returns within the bound; redirect to http refused; a redirect to a second host (two local servers) → that file fails and the second server sees 0 requests; a redirect to another port on the same host (a second listener on 127.0.0.1) → fails the same way, 0 requests; more than 5 hops refused; https round trip through the fixture CA; a URL with userinfo is redacted in the reason; proxy precedence (a `runtime.toml` proxy wins over env) and `no_proxy` bypass, with a local proxy fixture counting requests. Unit: the production config builder selects `PlatformVerifier`, https-only and the ring provider. Unpack: zip-slip, absolute path, escaping symlink, escaping hardlink, file written through an archive-made symlink to a directory → all refused; in-tree symlink kept (tar) | in that chunk, re-run the gate 7 block (agent, cli = 0; transport ≥ 1), gate 5 and `node scripts/gen-third-party-licenses.mjs` on the workspace lock, and record the trees in the commit; agent tests green |
| **3. Offline npm install** (D-c) | `npm_install(...)`:

1. Stage `package.json` + lock and run the early validation (§3).
2. Fetch and verify every needed tarball with chunk 2's fetcher (sha512); per-file failures name the (redacted) URL.
3. Seed the per-install cache: `<node> <npm_cli> cache add <files…> --cache <staging cache> --offline --allow-file=root --allow-git=none --allow-remote=none --allow-directory=none`, batched by argv length.
4. Install: `<node> <npm_cli> ci --offline --ignore-scripts [--omit=optional when omit_optional] --allow-git=none --allow-remote=none --allow-file=none --allow-directory=none --no-audit --no-fund --no-update-notifier --cache <staging cache>`.
   - **Both phases** get `--registry=http://127.0.0.1:<tripwire port>` (the production tripwire: any connection fails the install), `--replace-registry-host=always` (§3), `--git=<missing path>`, empty `--userconfig`/`--globalconfig`, the env allow-list, `prepare_tree_root` → attach → start, the timeout and the cancel. Each cache-add batch is one such child.
   - Flag names are confirmed on npm 11.19.1 and re-confirmed on the pinned npm in this chunk.
5. Child env allow-list: start empty, then add `SystemRoot`, `windir`, `ComSpec`, `TEMP`/`TMP`, `HOME`/`USERPROFILE`, `APPDATA`/`LOCALAPPDATA` and `PATH` — **no proxy vars, no `NODE_EXTRA_CA_CERTS`**. Never `npm_config_*`, `NODE_OPTIONS`, `NODE_PATH`, other preload vars or `ENGRAM_*`.
6. Process tree, per the `spawn.rs:75` contract (`prepare_tree_root` launches suspended on Windows):
   - `prepare_tree_root` → spawn → `TreeRoot::attach(&child)` → `TreeRoot::start()`, and only then poll.
   - If attach or start fails: kill the child (`Child::kill`) and `wait()` it before returning the error, so no suspended process is left behind.
   - This module owns the `Child` and its `TreeRoot`. It polls `try_wait` every 100 ms against the cancel flag and the 10 min deadline, then `TreeRoot::kill(&mut child)` + `wait()`.
7. Finish: check that `bin` exists, write the ready marker, rename into place (`rename_no_replace` + `retry_busy`).
8. stderr and URLs are redacted (userinfo, `_authToken`, `//host/:_auth` forms) before the log file and the reason tail. | `src/runtime/npm.rs`; `tests/runtime_npm.rs`: tiny package tgz files built in the test (one with a declared bundled child), a lockfile `resolved` to the local server with sha512 integrity, Node from `PATH` through a test seam | Tests:

- install OK + `bin`;
- tampered tgz → integrity failure **in our fetcher**, npm never starts;
- **npm makes zero requests**: the tripwire sees 0 connections across both phases, and the child env has no proxy;
- **a lock on a non-npmjs registry installs**: the download origin (local server) and the tripwire origin differ, the pinned npm installs from the seeded cache with 0 tripwire connections (this is the test that decides `--replace-registry-host=always` vs the staged-lock rewrite, §3);
- a lock entry or nested manifest needing git (`github:` shorthand, `git+https`) or a non-registry URL → refused in validation, and when validation is bypassed by a test seam, npm fails with **0 tripwire connections and 0 calls to the recording fake git**;
- a tripwire connection (a fixture that makes npm call the registry) → the install fails with that reason;
- a lock entry missing from the cache (seeding skipped for one file) → npm fails closed offline;
- a bundled child declared in the lock but absent from its parent tgz → fails closed offline;
- a `package.json` with an extra dependency → refused early, or failing closed offline if it slips past;
- missing `bin`;
- timeout and cancel both kill and reap the whole tree;
- attach/start failure leaves no process (fault seam);
- `omit_optional = false` → no `--omit` and the host-matching optional entries are fetched;
- env check: `ENGRAM_TOKEN`, `NODE_OPTIONS=--require …`, `npm_config_registry`, `HTTPS_PROXY` set in the test process do not reach the child;
- a user npmrc with `allow-file=none` and a bogus registry breaks neither phase (seeding and install);
- a token-bearing stderr line comes out redacted;
- a malformed integrity is refused;
- the `npm cache add` batching splits a long file list. | agent tests green on Windows; same tests in the cross-platform probe (non-gating); the offline install re-run with the pinned Node's npm on both built-in locks, repeating both outcomes (success; fail-closed with one tarball missing) and the flag behaviour (§2.3) |
| **4. Store, override, GC, logs** | `RuntimeStore::new(StoreConfig)`, `ensure`, `snapshot`, `on_change` (coalesced), `adapter_launch(key)`, `gc(scan_complete, keep_set)`, `shutdown`, start sweep of `.tmp/`, missing-lock handling, §4.3 log lines | `src/runtime/{store,gc}.rs`; `tests/runtime_store.rs` | fake ports: state order; one in flight per key; Node failure → adapters `Failed("needs Node…")`; retry on the next `ensure`; override entry used with the network down; an override without the matching hash folder falls back; a Node-only override with no npm CLI is ignored and the managed Node is downloaded and used for the install; an override or managed Node whose receipt names another artifact key or SHA-256 is not reused; an override path inside `<data>/runtime/` (also through a junction) is refused; a broken `runtime.toml` → warn + defaults; GC keeps every admitted manifest's current folders (a disabled plugin's too), removes unnamed ones, removes nothing when the scan is incomplete, a plugin is in Error, a lock fails to parse or the host lock is missing (a command-only plugin without a lock does not block GC; one info line names the skip reason), and a crash between rename and delete leaves only `.tmp/`; marker mismatch → reinstall (old folder moved to `.tmp/` before the new rename); coalescing (fake clock: ≤ 1 progress update per 250 ms, every state change sent); no root lock → `Unavailable`, one info line, no warn, no retry; prefetch off → `Unavailable("prefetch off")`; the settle push re-sends the snapshot once 1 s after a terminal state; `cancel` + `wait_exit` during DNS (unroutable resolver fake), a body read, a backoff wait, extraction and npm: the worker exits within its bound and leaves no process; the settle push fires while the worker is blocked in a stalled download (`runtime-notify` thread); a listener call whose cancel check passed before `cancel()` may still start after it returns, none starts after `wait_exit` returns true, and `wait_exit` returns only after both threads exit (chunk 4 review). Integration: the whole pipeline over the local server with a Node archive built at test time from the runner's Node + the local registry → Ready; 404 on the Node URL → Failed with the URL | agent tests green |
| **5. Plugin demands, keep set, scan completeness** (parallel with 3) | `runtime_demands()` = adapters of admitted **and trusted** plugins (ADR-0453). `runtime_keep_set()` = adapters of **all admitted** plugins with their current lock hash. `scan_complete()` is false on any of: a `read_dir` open error other than NotFound, an iterator error, a metadata/`is_file` error on `plugin.toml`, a manifest read I/O error, or a failed read of a plugin's `runtime.lock.toml` or a named `package-lock.json` (own cap, 4 MiB). A parse failure is not an I/O error but it is reported too (`lock_errors()`), and GC fails closed on it (§3) | plugin-host `src/registry.rs` (`plugin_folders` → returns errors, `scan_reserving`, new methods), `src/lib.rs` header; `tests/registry.rs` | one test per error kind (a read error injected through a test-support seam where the OS cannot produce it portably); missing data plugins folder = complete; not-trusted plugin: in the keep set, not in demands; built-in consistency: every `adapter` in the built-in `plugin.toml` has a lock entry | `node scripts/build-plugins.mjs`, then `cargo test -p engram-dashboard-plugin-host` |
| **6. Daemon wiring, `runtime.status`, push** | **One boot seam** `RuntimeBoot { host_lock: Option<PathBuf>, prefetch: bool, override_dir }`. Under the daemon's `runtime-fixtures` feature (→ agent `test-support`) it also has `base_url_override: Option<Url>` and `demands_override: Option<Vec<RuntimeDemand>>`, plus the env controls below. The feature comment says:
  - debug daemons built by `cargo test` carry it, which is harmless (loopback http and test env vars WMI never passes);
  - it must never grow into anything that matters in production.
  In-process `start_test_server*` (daemon `test-support`, used by shell tests) defaults to prefetch off. The daemon's own scan never demands a test plugin in `<data>` (`Trust::BuiltinOnly`, `daemon/src/harnesses.rs:75`), and the built-in locks pin real registry tarballs by sha512, so an offline test needs its own demand. Production builds it from `find_install_root()/runtime.lock.toml` + `<data>/daemon/config/runtime.toml` (D-b). Real-binary tests set the test-only env `ENGRAM_RUNTIME_PREFETCH=off`. The daemon reads it **only when built with `runtime-fixtures`**, and it reaches only a daemon spawned with an inherited env (never the WMI path). `demands_override` is behind the same feature, and so is a second test env, `ENGRAM_RUNTIME_TEST_LOCK=<host lock path>`. Its lock's loopback `base_url` lets a real-binary test point the daemon at a stalling local server. In-process wiring takes `RuntimeBoot` as a parameter (tests pass prefetch off or the local server). Ensure at 8.6 after the publish. GC after a complete scan. `runtime.status` in the agent crate. `RuntimeChanged { snapshot }` broadcast. `PROTOCOL_VERSION` 11. Receivers re-ask `runtime.status` on every (re)connect, because a connection skipped for a full queue misses broadcasts (the `LibraryChanged` rule). Shutdown, next to `harness_registry.shutdown()` (`daemon/src/lib.rs:977`): (1) call `store.cancel()`; (2) start a plain `std::thread` that runs `store.wait_exit(5 s)` and reports through a oneshot the async code awaits; (3) on timeout, warn and go on. Not `spawn_blocking`: `main` is `#[tokio::main]` (`daemon/src/main.rs:11`), and the runtime waits for unfinished blocking tasks when it drops. Neither the waiter nor the worker can hold process exit | protocol `src/domain.rs`, `src/messages.rs`, `src/lib.rs:101` (+ test), bindings; agent `src/commands.rs`, `tests/command_declarations.rs`; daemon `src/lib.rs` (8.6 + shutdown), new `src/runtime_wiring.rs`, `src/data_dir.rs` (`daemon_config_dir`), `src/connection_core.rs`, new `tests/runtime_status.rs`; `tests/ws_e2e.rs` sets the env (its `CARGO_BIN_EXE` daemon is built with the self-dev-dependency's features; verify that `runtime-fixtures` is on in that build, else add `required-features`). Shell `tests/stop_smoke.rs` launches a separately built daemon (`daemon_exe_path`, "first run `cargo build -p engram-dashboard-daemon`"): its build line becomes `cargo build -p engram-dashboard-daemon --features runtime-fixtures`, in the test's message and in the qa binding's 「셸 실 데몬」 row; the test sets the env. **Before** starting the daemon it checks the candidate exe **without executing it**: a `runtime-fixtures` build embeds a fixed marker byte string (a static under the feature, kept alive by a `std::hint::black_box` read at start so the linker cannot drop it), and stop_smoke reads the exe file and searches for it. A plain or stale build lacks the marker and is refused with the build-line hint; it is never run, so it never initialises a data folder or starts a prefetch. Tests: the scan finds the marker in the fixture build stop_smoke uses, and refuses a marker-less file (a copy of any plain exe or a temp file) without spawning it. After connecting, it also asserts `runtime.status` reports `Unavailable("prefetch off")`. Daemon `Cargo.toml` (`[features] runtime-fixtures`, self-dev-dependency). Frontend: the event is accepted and ignored | daemon test: clean data folder + local server through `RuntimeBoot` (test Node archive + `demands_override` naming a test plugin folder whose lock resolves a tiny package on the local registry) → `runtime.status` reaches Node Ready and adapter Ready with no command; the built-in adapters' full Ready is covered by the real-host lane (chunk 7), not here; `RuntimeChanged` revisions grow and are coalesced; 404 → `Failed{reason, url}` in both; restart with a complete store → Ready without network; missing host lock → `Unavailable` and no warn; `runtime.toml` `override_dir` is honoured; `ENGRAM_RUNTIME_PREFETCH=off` → no request reaches the server (counted). ws_e2e and stop_smoke runs make no network request; stop during a download whose server stalls for 60 s (> 5 s) → the **OS process** exits within 5 s + margin, measured from the stop request to process exit (real-binary test using `ENGRAM_RUNTIME_TEST_LOCK`); a dropped terminal frame (fake fanout drops it for one connection) arrives with the settle push. Protocol serde + ts-rs sync gate | TRD S52.4 Done-when at daemon level |
| **7. Records + real-host lane** | ADR (written before chunk 1 per the implement binding; chunk 7 amends it with what coding settled) covering: the HTTP client (crate, ring provider, platform verifier, minor pin, re-measure rule), the store layout and lock formats, `--omit=optional`, the override file, and **the relation to ADR-0452**: `runtime.status`/`RuntimeChanged` are the data a T-164 producer reads. `architecture.md`; TRD §5 S52.4 "Implemented" + the D-a departure; tracking (T-164 note, §7 hand-overs); qa binding row for the ignored real-host lane; optional `scripts/pin-node.mjs` + adapter bump steps (a package with only a sha1 `integrity` fails closed — the bump must pick versions with sha512; the offline-install check on the new npm) | `docs/decisions/*`, `docs/reference/architecture.md`, `trd.md`, `docs/tracking.md`, `.claude/skill-bindings/qa.md`, `agent/tests/runtime_real_hosts.rs` (`#[ignore]`) | real-host lane against nodejs.org + registry.npmjs.org, run **once with a data root padded to a deep Windows path** (≥ 120 characters) so staging, the per-install tarball folder and npm cache, the offline npm install, the rename and launching the entry script (`node <bin> --version`-style smoke, or `initialize` over stdio) all run near the 260 limit; covers `PlatformVerifier` against real hosts | TRD §6 S52.4 complete |

About 40–55 files in total. Chunk 6 is the widest (protocol + daemon + agent commands).

## 5. Forks

### Ask the user later (defaults applied now)
- **U1 Override input (D-b).** Default: `[runtime] override_dir` in `<data>/daemon/config/runtime.toml`, read at daemon start; a store copy only (§3); a missing entry falls back to download. Alternatives: a marker folder `<data>/runtime-override/` (no file to edit, but it moves data, not a pointer); a UI setting with T-165 later. Zed exposes `node.path`/`npm_path` as settings. **For the user:** the copy-only override drops the TRD's "point at a manually installed Node + adapters" route; the offline preparation route becomes "run Engram once on a connected machine, copy its `runtime/` folder". Ask whether that is enough. The copy must come from the same OS and arch (the Node receipt binds the artifact key and its SHA-256).
- **U2 Runtime download in the shared popup.** Default: yes once T-164's batch contract exists; S52.4 ships data only; chunk 7's ADR records the dependency.
- **U3 Corporate proxies.** Whether persistent user env vars reach the WMI-launched daemon is **unverified**. Default: `runtime.toml` carries `https_proxy` and `no_proxy` next to `override_dir`. They win over env vars, which are still honoured when present. Since D-c only the Rust downloader goes online, so every setting reaches that one client:
  - `https_proxy` and `no_proxy` → ureq's proxy builder (`ProxyBuilder::no_proxy`). One client means no `no_proxy` matching mismatch between two clients.
  - `extra_ca_certs` is dropped from the default. The downloader trusts the OS store (platform verifier), where a corporate CA usually sits. Adding a PEM file to the downloader's trust is a later option if a user needs it.
  - npm gets no proxy or CA settings at all. The real-host lane records whether a user env var reaches a WMI-launched daemon. Beyond that, the defaults are env proxy vars and the OS trust store for our download. Open point for the user: Windows corporate proxies are usually system-wide/PAC (WinINET), which ureq-from-env does not see; ureq's `win-system-proxy` reads the registry proxy but not PAC (unverified). So the choice is env + `runtime.toml` only (default) or adding the system proxy for our download.
- **U4 The user's npmrc.** Default: ignored (empty `--userconfig` and `--globalconfig`); a mirror-only network uses the override.
- **U5 Report: new third-party crates** (`ureq`, `rustls`, `ring`, `rustls-platform-verifier`, `zip`, `tar`, `flate2`). A licence-policy question, if any, goes to the user (and on to the responsible department).
- **U6 First-run cost:** ~30 MB Node + ~88 MB adapters; tens of seconds on a fast link.

### Main decides
- **M1 HTTP crate:** as chunk 2. Fallback `rustls-native-certs` → `RootCerts::Specific`. Rejected: `reqwest::blocking` (gate 7), `webpki-roots` (licence gate), the aws-lc provider (C/cmake build; ureq 3.6's default).
- **M2** zip on Windows, tar.gz on unix; the format comes from the lock's `file`.
- **M3** lock formats as §3.
- **M4** `--omit=optional` (follows D1); codex `cli_env` in S52.5.
- **M5** broadcast `RuntimeChanged { snapshot }`, coalesced (§3).
- **M6** `PROTOCOL_VERSION` 10 → 11 once, in chunk 6 (no other wire change in S52.4 after D-a).
- **M8** one worker thread, serial.
- **M9** 3 retries per download (cargo `net.retry`); retry otherwise only on a later `ensure`.
- **M10** npm cache: per install, in the staging folder, seeded only from verified tarballs and removed with it (D-c). No shared `.npm-cache`.
- **M11** npm output to `<data>/logs/runtime-<plugin>-<adapter>.log`, redacted.
- **M12** end-to-end tests build the Node archive from the runner's Node; one ignored real-host lane.
- **M13** hash = lockfile bytes (TRD) + `.gitattributes -text`.
- **M14** connect 30 s, per-read 30 s, total download 15 min, npm 10 min.
- **M15** pins: Node 24.23.0 (spike major; maintenance to 2028-04-30) or Active LTS 26.14.0; claude-agent-acp 0.115.0 (or spike 0.114.0); codex-acp 2.13.0.
- **M16** the test seam (chunk 6): `RuntimeBoot`. `base_url_override`, `demands_override` and the test envs `ENGRAM_RUNTIME_PREFETCH=off` / `ENGRAM_RUNTIME_TEST_LOCK` exist only under the daemon's `runtime-fixtures` feature. Test keys do not go into the user-facing `runtime.toml`.
- **M17** shutdown bound: `cancel()`, then `wait_exit(5 s)` from a plain std thread; the worker is a detached std thread. Process exit never waits on it; the worst case before the next cancel check is one request (resolve 10 s + connect 30 s + send 30 s + headers 30 s = 100 s) or one body read; 30 s bounds each I/O, but a body read that keeps making transport progress (framing) is bounded only by the remaining 15 min total deadline (chunk 2 review). Dropped at process exit.

## 6. Risks and what QA must cover

- **Gate 7 and the licence gate** after feature unification; ureq minor bumps change defaults (3.6.0 did). Measured in chunk 2, rule in the ADR. The CLI links the agent crate: record the `engram.exe` size before and after.
- **TLS misconfiguration** is invisible to plain-HTTP tests: the fixture-CA test, the config-builder unit test and the real-host lane cover it.
- **npm offline mode** is our boundary (D-c). A future npm that changes `cache add` or `--offline` semantics breaks installs (fail closed, not open). The pinned npm is re-checked on every Node bump; the fallback is a store-served loopback registry.
- **Windows path length:** the release data root sits beside the exe, plus the store prefix (~90 characters), plus the deepest npm path (116). Covered by the padded real-host run.
- **Hash stability** under autocrlf: `.gitattributes`.
- **Archive and env attacks:** link escapes, writes through links, preload env vars. Covered by chunks 2/3 tests.
- **Leaks into logs/wire:** credential-bearing proxy URLs and npm auth lines. Covered by redaction tests.
- **Shutdown:** a hung download or npm tree must not hold the daemon exit (POSIX `TreeRoot` drop ends nothing; explicit kill + reap, bounded join).
- **GC deleting live data:** fails closed on any error state (§3).
- **Lockfile supply path:** npm only sees tarballs we fetched and verified (D-c); the validator rejects early.
- **Daemon start time:** ensure stays after the publish (`daemon/src/lib.rs:894` rule).
- **Real-binary tests downloading:** the boot seam; the ws_e2e/stop_smoke request-count check.

QA (rows of `.claude/skill-bindings/qa.md`):
- 「Rust 소스 · Cargo.toml · Cargo.lock」 → 「전체 회귀」 every chunk. 「모듈별 명령」 rows (platform/agent/daemon with `--test-threads=4`; daemon and plugin-host after `node scripts/build-plugins.mjs`).
- 「claude · codex 레인 경로(「로컬 레인」)」: chunk 6 touches `crates/engram-dashboard-daemon/src/lib.rs`, which is on both lanes' path lists, so both live lanes run (tokens; 「비용 있는 검사 (알리고 진행)」).
- 「비용 없는 #[ignore] 레인」: the 「실 프로세스 Job」 lane (`ws_e2e --ignored`) after chunk 6, to prove the seam (no download).
- 「프론트 — src/**」 only if chunk 6's "accept and ignore" touches the frontend; then GUI on.
- 「변이 확인」 on the hash check, the link-escape guard, the env allow-list, the lockfile validator, each GC fail-closed condition, the keep set (disabled plugin), the override containment check and the coalescing/settle rules.
- CI: the "test-support stays out of release graphs" gate must show the agent's `test-support` and the daemon's `runtime-fixtures` at 0 in the daemon, shell and cli release graphs.
- 「셸 실 데몬」 lane: its build line gains `--features runtime-fixtures` (chunk 6 edits the qa binding row).
- The real-host lane (chunk 7): ~120 MB, no tokens. Tell the user first.
- 「알려진 실패 목록」 before calling a red run new.

## 7. Handed to S52.5 (its stage TRD must settle these)

From D-a and both reviews:
- **The Preparing flow.** An atomic, cancellable pending slot: a session record without a transport whose open races with ready, stop and restart. The launch-epoch guard decides; a late ready after a stop or restart must not open; a second spawn must not duplicate.
- **The liveness predicate.** `is_live` (agent `types.rs:17-19` says the roster and `messaging_host::is_live` must see the same condition) vs a roster entry that exists but has no session. Mail to a preparing agent: queue or refuse.
- **Terminal transition ownership.** Who emits the failure and stop transitions of a preparing agent (the reviewers' I2/I4): the store callback or the manager, without the output core's single-terminal rule (ADR-0005) being bypassed.
- **Readiness = `usable()`** (Ready or Override), never `Ready` alone.
- **Adapters blocked by a Node failure** are already `Failed("needs Node…")` in the snapshot; the agent's reason text should carry the Node reason.
- **The GC live-reference rule:** keep the exact install folder a running agent holds, even when its lock hash is no longer the manifest's. S52.5 gives the store an in-use set fed by the manager.
- **The spawn reply** with `preparing` + the snapshot, and **the slot's progress view** (TRD §5 S52.4 → checked in S52.5).
- **Codex `cli_env = "CODEX_PATH"`** in the built-in `plugin.toml` (§0.3).
- **The claude stdin delivery** (§0.10): verify, then close ADR-0437's command-line bearer concern; mind the CLI ≥ 2.1.328 floor in the reason text.

To S52.6: `scripts/build-release.ps1` must copy the root `runtime.lock.toml`, the plugin's `runtime.lock.toml` and the nested `runtime/<key>/package{,-lock}.json`. The plugin tripwire (:340, "no subdirectory") must learn that folder. Until then a release reports `Unavailable` (§3). S52.6 also runs the assembled release from a folder outside the checkout against a clean data root, so nothing silently resolves to repo files (`find_install_root` falls back to the repo in dev).

## 8. Review findings → changes

### Round 1 (revision 2)

| Finding | Change |
|---|---|
| D-a | §0 departure; old chunk 7 (Preparing) removed; §7 hand-over; one protocol bump (M6) |
| D-b | §0 departure, §3 override definition, U1 rewritten, chunk 6 reads `daemon/config/runtime.toml` |
| 1 | chunk 5: every swallowed error kind and lock/lockfile read failures make the scan incomplete, one test each; keep set from all admitted, demands from trusted (§3 GC) |
| 2 | §3 GC: S52.4 has no live install references, keeps what manifests name; live-ref rule → §7 |
| 3 | order 1 → 2 → {3, 5} → 4 → 6 → 7 |
| 4 | chunk 2: explicit rustls/ring/PlatformVerifier/https-only config, `~3.6` pin + re-measure, zip without defaults, fixture-CA HTTPS test + config-builder test + real-host lane; §2.4 corrected (3.6.0 default provider) |
| 5 | chunk 3: env allow-list, empty user + global config, registry from the lock, redaction of URLs/userinfo/stderr before log and wire |
| 6 | chunk 2: link rule after the strip, no writes through archive links, tests |
| 7 | chunk 6: `RuntimeBoot` seam + `ENGRAM_RUNTIME_PREFETCH=off` for ws_e2e/stop_smoke, request-count check; missing-lock behaviour in §3/chunk 4 |
| 8 | §3 coalescing (250 ms, state changes always) + chunk 4/6 tests; re-ask on reconnect (chunk 6) |
| 9 | shutdown cancel + explicit tree kill (§3, chunk 4); total deadline + per-read timeout (chunk 2); crash-safe delete and platform rename (§3 GC, chunk 3); `prepare_tree_root` only (chunk 3); padded deep-path real-host lane (chunk 7); ADR-0452 relation in chunk 7's ADR; unsupported arch → `None`/`Unavailable` (chunk 1); marker records npm version and omit flags (§3); S52.6 packager hand-over (§7) |
| 10 | citations fixed (§0.4 `lib.rs:101`; §0.2/§2.1 `@openai/codex` regular dependency) |


### Round 2 (revision 3)

| Finding | Change |
|---|---|
| must 1 (offline daemon test) | chunk 6: `RuntimeBoot.demands_override` under agent `test-support`; the daemon test reaches Node + adapter Ready on a tiny local package; built-in adapters' full Ready → real-host lane |
| must 2 (GC fail closed) | §3 GC: no deletes unless scan complete, no plugin in Error, every lock parsed, host lock valid; chunk 4/5 tests |
| must 3 (override containment) | §3: absolute, resolved through the handle-based final path, refused under `<data>/runtime/`; broken `runtime.toml` = warn + defaults; chunk 4 tests |
| must 4 (partial override) | §3: an override Node counts only with both `node` and `npm_cli`; fallback uses the managed Node; chunk 4 test |
| must 5 (lockfile validation, omit flag) | §3 validator + chunk 1/3 tests; `omit_optional` honoured (`--omit=optional` only when true) |
| must 6 (shutdown bound) | §3 checkpoints (resolve, backoff condvar, per-entry extraction, npm `try_wait` + `TreeRoot::kill(&mut child)` + `wait`); chunk 6 `spawn_blocking` + 5 s bounded join; stop-during-download tests (chunks 4, 6) |
| 권장 loopback http | agent `test-support` feature (dev-deps only), lock parser accepts http only under it, release-graph gate |
| 권장 U3 | `runtime.toml` proxy/CA keys as default; env still honoured; real-host lane records WMI env reach; U3 stays ask-later |
| 권장 dropped terminal push | settle push 1 s after a terminal state + receivers' 5 s refresh while non-terminal; chunk 6 test |
| hold (copy-only override) | U1 now asks the user about the offline route |
| batched | prefetch off → `Unavailable`; dev WMI daemons download once per worktree (§0); lockfile cap 4 MiB; reinstall moves the old folder to `.tmp/` first; test CA key labelled test-only; S52.6 assembled-release run outside the checkout |


### Round 3 (revision 4)

| Finding | Change |
|---|---|
| must 1 (shutdown bound) | worker = detached std thread; `cancel()` + `wait_exit(5 s)` from a plain std thread reporting through a oneshot, no `spawn_blocking` (`main.rs:11` `#[tokio::main]`); M17 corrected; chunk 6 test measures stop → OS process exit with a 60 s stall |
| must 2 (what npm consumes) | §3: stage first; validate staged `package.json` + lock together (field allowlist, root deps equal); well-formed sha512 (64 bytes); `inBundle` allowed (later refused, chunk 1 review); folder name and receipt from the staged lock bytes; chunk 3 tests incl. zero outbound requests |
| must 3 (fixture gating) | daemon feature `runtime-fixtures` → agent `test-support`, on from the self-dev-dependency; env switch and `demands_override` only under it; stop_smoke build line `--features runtime-fixtures` (test message + qa row); release-graph gate covers it |
| must 4 (copied Node) | Node receipt binds artifact key + pinned SHA-256, required for reuse and override; U1 states same OS/arch; chunk 4 test |
| must 5 (proxy creds) | effective proxy only via the allow-listed child env; chunk 3 test: no credentials in argv, log, reason, snapshot |
| 권장 per-client settings | U3 lists which client each key reaches; `no_proxy` wired to both; `extra_ca_certs` npm-only, downloader = OS store (ADR); chunk 2 precedence/bypass tests |
| 권장 command-only plugin | §3 GC: locks required only for plugins naming an `adapter`; chunk 4 test |
| 권장 final paths both sides | §3 override check resolves `<data>/runtime/` too |
| 권장 settle timer thread | `runtime-notify` std thread (condvar timeout); chunk 4 test with a blocked worker |
| 권장 GC skip line | one info line per start with the skip reason |

### Round 4 (revision 5)

| Finding | Change |
|---|---|
| D-c (npm validation class) | §0 departure; §3 offline install = the boundary; chunk 2 fetcher gains sha512; chunk 3 rewritten (fetch + verify + `npm cache add` + `npm ci --offline`); measured working on npm 11.19.1 for both locks, fail-closed on a missing tarball (§2.3); re-check on the pinned npm in chunk 3; fallback = loopback registry |
| D-c consequences | npm env loses proxy vars and `NODE_EXTRA_CA_CERTS`; U3 settings reach the Rust downloader only (`extra_ca_certs` dropped from the default); bundled-child-missing test; "npm makes zero requests" via a counting loopback registry port |
| must Windows tree | chunk 3: `prepare_tree_root` → spawn → `attach` → `start` before polling; kill + wait on attach/start failure; test via fault seam |
| must base_url_override gating | chunk 6 + M16: behind `runtime-fixtures` |
| 권장 real-binary stall test | `runtime-fixtures`-only env `ENGRAM_RUNTIME_TEST_LOCK`; the OS-exit measurement uses it |
| 권장 stop_smoke guard | asserts `Unavailable("prefetch off")`, else fails with the build-line hint |
| batched | `start_test_server*` default prefetch off; feature comment about debug daemons; `cancel`/`wait_exit` cover `runtime-notify`, no listener calls after cancel; M10 per-install cache |

### Round 5 (revision 6)

| Finding | Change |
|---|---|
| must 1 (npm process boundary) | D-c: four-layer boundary, validation counts again; both phases get `--allow-git/remote/directory=none` (install also `--allow-file=none`, cache add `--allow-file=root`), `--git=<missing path>`, the tripwire registry; names confirmed on npm 11.19.1, behaviour measured (§2.3); tests: git/URL spec → 0 tripwire connections and 0 fake-git calls |
| must 2 (redirect boundary) | our code follows redirects (auto off, ≤ 5 hops), host + https checked per hop; two-server test with 0 requests at the second host |
| must 3 (cache-add isolation) | empty user/global config, env allow-list, tree-root sequence, timeout and cancel for every cache-add batch; the npmrc test (`allow-file=none`) covers both phases |
| 권장 stop_smoke | `--runtime-fixtures-probe` checked before the daemon starts |
| batched | production tripwire listener (not only tests); optional entries by os/cpu, libc ignored → superset; sha1-only fails closed, noted in the bump steps; chunk 3 re-check repeats both outcomes and the flags |

Round 1 kept `NODE_EXTRA_CA_CERTS` in npm's env (both reviewers accepted it). D-c removes it: npm no longer goes online, so it needs no trust roots or proxy.

Most expensive step of this survey (revision 1): measuring the adapter dependency trees (lock-only resolve plus a real `npm ci --omit=optional`) and the ureq/rustls trees against gate 7 and the licence list.

### Round 6 (revision 7 — fixes accepted by the user, not re-reviewed)
| Finding | Change |
|---|---|
| must (custom registry vs `--allow-remote=none`) | both npm phases add `--replace-registry-host=always`; fallback = rewrite the staged lock's `resolved` origins after hashing; chunk 3 test with distinct download and tripwire origins decides |
| must (stale daemon in stop_smoke) | `--runtime-fixtures-probe` dropped; stop_smoke scans the exe bytes for a feature-gated marker and never runs a marker-less candidate; tests for both cases |
| 권장 (redirect port) | the boundary is the origin: host + effective port; same-host other-port test with a second listener |

## 9. Review record
- 2026-12-07 · full (lead Claude worker-reviewer + cross-family Codex gpt-6.2-sol, high) · 6 rounds · lead PASS at revision 5 · Codex FIX at revision 6 · **rework cap reached (5 rework rounds) — held for the user; coding not started.** Open Codex findings at revision 6:
  - must — with `--allow-remote=none` and the tripwire `--registry`, the pinned npm accepts a tarball only if it classifies it as registry-mediated; the default `replace-registry-host` rewrites only npmjs URLs, so a lock on a custom registry fails the origin check before the seeded cache is read (Arborist reify.js L905-954, pacote fetcher.js L453-463). The built-in locks (registry.npmjs.org) are not affected. Candidate fix: `--replace-registry-host=always` (or map the lock's registry origin explicitly) + a passing pinned-npm test with distinct download and tripwire origins.
  - must — `stop_smoke` can pick a stale daemon from the cargo profile folder; today's daemon ignores `--runtime-fixtures-probe` and enters `run()` (initialises the data dir). Check fixture capability without executing an unknown candidate (e.g. a sidecar marker written by the fixture build, or a build-info section), and test the stale-binary case.
  - 권장 — say whether a redirect may change the port on the same host; if the boundary is the registry origin, compare effective ports and test a second listener on the same host.
- 2026-12-07 · user decision at the cap: 「고치고 바로 시작 (권장)」 — the open findings above are fixed in revision 7 without another review round; the changed parts are checked by the chunk 2, 3 and 6 code reviews and QA. Reviewed revision: 3faebc2c (revision 6).
