# S52.6 TRD — the built-in runtime bundle, notices and docs

- Status: v6.3 · 2026-12-17 · user decisions applied; review passed · canon ADR-0472 (built-in Node and adapters ship in the installer), ADR-0469 · ADR-0473 (runtime store), ADR-0501 decision 2 (release runtime files), ADR-0436 · parent `trd.md` §5 S52.6 (this file replaces the item's body; the item keeps a status line and a link) · PRD `prd.md` (approved: AC5, D1 as amended by ADR-0472; R11 amended 2026-12-17 — the usage list is deferred to tracking T-263) · branch `v0.5.0/feat/agent-harness-plugins` at d4a7b228 (S52.5 U7)
- Implemented (2026-12-20)

## 1. Scope and relation to the PRD

S52.6 closes S52 with three things:
1. **The built-in runtime bundle** (ADR-0472): the release carries the pinned Node and both built-in adapters (claude-agent-acp and codex-acp — decided, §13), installed by the store's own offline install at build time; the daemon copies them into the versioned store on first need and runs them only from there; a missing or damaged bundle is reported, never replaced by a download.
2. **How a checkout run gets the built-ins** (ADR-0472 decision 6 leaves it to this TRD), with a release told apart from a checkout at compile time (§5.2).
3. **Third-party notices and docs** for what the release now ships.

Done when (parent item): **a release zip runs a claude and a codex chat agent from a clean data folder** — with no network request for Node or the bundled adapters — and the usage slot still shows claude and codex as before (PRD AC5) (§11 scenes R1–R6).

Not in S52.6: the usage list (the usage slot keyed by harness id, PRD R11's "lists the harnesses that report usage") — deferred by the user (2026-12-17) to tracking T-263, "when API-billed or Gemini harnesses are added"; the existing slot (`show_claude` / `show_codex`, `usageSlot.toggleClaude` / `toggleCodex`) stays as it is (§7). Also not here: the update system and keeping agents alive across an update (T-84, ADR-0472 decision 5); trusting third-party plugins (ADR-0453); the T-262 holds; the qa binding's stale lane rows (T-262 item 20 — a user directive file, reported in §9).

## 2. Where the inputs and the code differ (facts, checked at d4a7b228)

1. Parent item: "third-party notices include wasmtime". Already true: cargo-about covers the workspace graph, which holds plugin-host → wasmtime, and `scripts/licenses/rust/` carries the `wasmtime-internal-*` / `wasmtime-wasi-io` texts. Missing: the guest module's crate graph (`plugins/builtin-agent-harnesses` is not a workspace member), Node, and the adapters' npm trees (§8).
2. Parent item: "`build-release.ps1`: build the plugin, add `plugins/` and the root `runtime.lock.toml` to the copy list, the manifest and the tripwire" — done in S52.3/S52.5 (stage 0.5 `build-plugins.mjs --locked`; `$ExpectedPluginFiles`; `Compare-ReleaseTree`; ADR-0501 decision 2).
3. ADR-0472 Consequences: "a bundled copy is treated like an override copy (same layout, marker checked)". The override path (`store.rs` `in_override`) uses the folder in place and never re-hashes it; a bundle must never run in place (ADR-0472 decision 2). Only the marker rules carry over; the bundle is a local install source (§5.3).
4. ADR-0472 Consequences: "GC never deletes a version folder a running agent uses (S52.5 in-use set)". There is no in-use set: S52.5 TRD §9.6 replaced it with a precondition pinned on `RuntimeStore::gc` and `RuntimeHandle::prefetch` — no second GC trigger in one daemon run. S52.6 adds none (§5.6).
5. The release data folder is `<exe folder>\data` (`data_dir::release_data_dir`, ADR-0134), so a release's store is `<install>\data\runtime\`, inside the unpacked folder. "Never run from the install folder" means "never from a file the release zip carries" — the zip holds no `data/`.
6. For a release unpacked inside a checkout (`launch\release`), `find_install_root` walks up to the checkout, so today's daemon reads the **checkout's** `runtime.lock.toml` (`RuntimeBoot::production`), while plugins come from beside the exe (`find_install_plugins_dir`, ADR-0453). The `build-release.ps1` header and ADR-0501 decision 2 describe the host lock on the `find_install_root` anchor.
7. Adapters install through `StoreConfig.installer` (`NpmInstaller`, which holds its own `HttpFetcher`), not through `StoreConfig.fetcher`; a "no network" check must fail both.
8. `unpack_tar_gz` opens the archive by path once per pass (twice when the archive has links), so a hash checked on the install file does not bind the bytes it unpacks.
9. Every store install folder holds `.engram-ready.json`; the copy path writes the marker exclusively (`write_marker`, `create_new`).
10. No path test tells a release from a checkout. `in_cargo_output` accepts a `.cargo-lock` in any folder between the exe and `target/` (its doc: "a copy placed inside a profile folder still reads as one"), so a release folder copied or extracted under `target/debug/` reads as a dev build, and a dev build in a redirected cargo target folder (`CARGO_TARGET_DIR` outside the repo) is not "under `<root>/target`". Dep-info files are no reliable signal either: cargo 1.100 links a test-needed bin into `target/debug/` without one (`engram-dashboard-daemon.exe` and `engram-fake-acp.exe` there have no `.d`; `ws_e2e.rs` and `runtime_status.rs` launch `CARGO_BIN_EXE_engram-dashboard-daemon`), and a leftover `.d` survives a release copied over a profile folder. A file marker in the release root fails when an incomplete extraction drops it. Hence §5.2 identifies a release at compile time.
11. `build-release.ps1` builds the daemon with its own `cargo build --release … -p engram-dashboard-daemon --bin engram-dashboard-daemon` step (`scripts/build-release.ps1:199-201`); the CI release job runs that script as a child `pwsh -NoProfile -File` process (`.github/workflows/ci.yml:2218-2224`) and builds cold (no compile cache, `ci.yml:2001`); no other workflow step calls the script. The script builds into the shared cargo output `target\release` (`$TargetRel`, `build-release.ps1:136-139`), which other scripts also use: `scripts/rebuild-run-release.bat` (lines 119, 122) builds the same binaries without the script, and `scripts/run-release.bat` (lines 20-37) launches `target\release\engram-dashboard.exe` without building, whose shell starts the daemon beside itself. A flagged daemon left there would run anchored at `target\release`, which holds no `runtime.lock.toml`, `runtime/` or `plugins/` (§5.2 builds it elsewhere).
12. The parent's §2 names `src/harnessDisplay.ts`; the file is `src/harness-display/harnessDisplay.ts`. `architecture.md` cites `AgentBackend::assigns_session_id`; the trait is `AgentHarness` (`backend/harness.rs`).
13. The claude adapter's lock pulls `@anthropic-ai/claude-agent-sdk@0.3.333`, package licence field `SEE LICENSE IN README.md` (the README points at Anthropic's Commercial Terms). It is downloaded on the user's machine today; bundled (A1, decided), it is shipped by us. The field is not an SPDX expression, so today's notice generator fails closed on it (§8).

## 3. What S52.5 already did from the parent item (not done again)

- Release copies of the host lock, the plugin lock and the nested npm pairs, the plugin tree tripwire, and the daemon layout test `a_layout_of_the_release_script_files_holds_every_runtime_lock_the_store_reads` (ADR-0501 decision 2).
- The assembled release run from a folder outside the checkout against a clean data root (U5b-2 QA) — with downloads; S52.6 repeats it with the bundle.
- The GC rule for running agents (S52.5 TRD §9.6) and the Preparing flow that covers the first copy (ADR-0504).

## 4. Module boundaries

```
agent      runtime/bundle.rs (new)   bundle manifest type + parser (deny_unknown_fields); the copy job
           runtime/store.rs          StoreConfig.bundle (Some = release); a local source between "store folder ready" and "download"
           runtime/demand.rs         a demand states whether it may download (bundled-only demands never do)
           src/bin/runtime_bundle.rs the build-time builder + self-check (agent crate only: no wasmtime, no tokio)
plugin-host demand.rs                marks the built-in plugin's demands bundled-only when told the run is a release
daemon     data_dir.rs               the compile-time release flag (ENGRAM_RELEASE_BUILD) and RELEASE_MARKER; install_root_of(exe, release): a release anchors every install resource (host lock, prompts, builtin, plugins, bundle) on the exe folder
           runtime_wiring.rs         RuntimeBoot: release → host lock and bundle beside the exe; checkout → as today
scripts    build-release.ps1         the flagged daemon build (variable scoped to that call, own --target-dir release-dist, marker tripwire), builder build + run, `$ExpectedRuntimeFiles`, tripwire on `runtime/`, stage order
           gen-third-party-licenses.mjs  parts for the guest crate graph, Node and the adapter trees
```

- The store stays the one place that decides readiness and writes markers; the bundle is only a source.
- The builder is an agent-crate bin: the bundle needs only the store, the downloader, the npm installer and the plugin lock parser, all in the agent crate. It reads the built-in plugin's `runtime.lock.toml` directly and bundles every adapter it names; the daemon's demands (manifest ∩ lock) must be a subset, which the release layout test checks. `build-release.ps1` builds it with its own explicit `--bin runtime-bundle` and runs it from the cargo output; it is never copied into the release.
- No new crate. The usage path (protocol, shell, frontend, usage service) is not touched (§7).

## 5. Data shapes and runtime rules

### 5.1 Release layout (install resource, not data — each release reads only its own; no compatibility design, ADR-0398)

```
<release>/
  runtime.lock.toml                         host lock (exists)
  runtime/                                  new — the built-in runtime bundle
    bundle.toml                             written by the builder
    node-v24.23.0-win-x64.zip               the pinned Node archive, byte-identical (SHA-256 = the host lock's, in source)
    adapters/builtin-agent-harnesses/
      claude-agent-acp-<12 hex>.tar.gz      the build-time install folder without its ready marker; top folder = <12 hex>
      codex-acp-<12 hex>.tar.gz
  plugins/builtin-agent-harnesses/…         unchanged
```

No release marker file: a release is identified by how its daemon was compiled (§5.2), so the top-level file list is unchanged.

`bundle.toml` (`deny_unknown_fields`): the platform key; Node's version and file, and of its unpacked tree the file count, byte total and tree digest; per adapter: plugin id, adapter key, full lock hash, `omit_optional`, npm host id, Node and npm versions, archive path and SHA-256, file count, byte total and a tree digest. **Tree digest** = SHA-256 over the sorted list of entries by kind — a folder: path and kind; a regular file: path, size, SHA-256 and executable bit; a symbolic link: path and target text —, the same rule for Node and adapters (`unpack` keeps link targets and file mode bits from a tar, but creates folders with `create_dir_all` and applies no archived folder mode, so a folder's mode is not compared). **The payload is the install folder minus `.engram-ready.json`**; counts, bytes and digest exclude the marker, and paths are relative to the install folder (`node/<version>/`, `adapters/<plugin>/<adapter>/<12 hex>/`), not to the archive's top folder.

Measured on the U5b-2 live store (Node 24.23.0 win-x64, claude-agent-acp 0.115.0, codex-acp 2.13.0): Node 1,996 files / 104.5 MB unpacked, archive 37,837,704 B; claude adapter 9,358 files / 70 MB, tar.gz 10,272,981 B; codex adapter 1,328 files / 18 MB, tar.gz 2,536,600 B. The v0.4.0 zip is 8,474,595 B; the release zip becomes about 59 MB (A2, accepted).

### 5.2 Checkout vs release (identified at compile time)

- **Two axes, decided separately**: the **data folder** follows `debug_assertions` as today (ADR-0134, `data_dir.rs:85-110`: a debug build → the dev data folder found by the workspace walk-up, a non-debug build → `<exe folder>\data`); the **runtime source and the install anchor** follow the release flag below. So a `cargo build --release` without the flag = the release data folder with checkout runtime rules (today's `rebuild-run-release.bat` daemon), and a debug build with the flag = the dev data folder with bundled-only built-ins. Only `build-release.ps1` makes the combination "non-debug + flag" that ships.
- **The flag**: `build-release.ps1` sets `ENGRAM_RELEASE_BUILD=1` for the daemon's cargo invocation only — the previous value saved, the variable set, `cargo build` run, and the previous value restored (or the variable removed) in a `finally`, so neither the caller's shell (an interactive `pwsh` that dot-sources or `&`-calls the script) nor the script's later steps keep it. The daemon reads it once, in `data_dir.rs`, as `const RELEASE_BUILD: bool = option_env!("ENGRAM_RELEASE_BUILD").is_some();`. rustc records an env var read by `option_env!` in the dep-info, so cargo rebuilds the daemon when the variable appears or disappears.
- **Its own output folder**: the flagged daemon is built with `--target-dir <cargo target dir>/release-dist` (so `<cargo target dir>/release-dist/release/engram-dashboard-daemon.exe`; with `CARGO_BUILD_TARGET` the triple segment goes in as for `$TargetRel`), and the script checks and copies the daemon from there. The CLI (`--bin engram`) and the `runtime-bundle` builder are built into the same `release-dist` folder by their own cargo calls without the variable (they do not read it), so the cold release job compiles the shared release units once, not twice; the CLI is copied from there. The variable changes only the daemon crate's fingerprint (the one crate that reads it), so building the CLI and the builder without it reuses the shared units. `target\release` then only ever holds checkout builds: `run-release.bat` and `rebuild-run-release.bat` keep running an unflagged daemon there, as before S52.6, and a concurrent `rebuild-run-release.bat` (or another worktree sharing the target folder) cannot swap an unflagged daemon in between the flagged build and the copy. Two concurrent `build-release.ps1` runs sharing one target folder still share `release-dist` and can ship each other's flagged daemon (the marker passes) — the same hazard every exe in `target\release` already has; not addressed here. The script points every daemon check at `release-dist`: the expected-exe existence loop (`build-release.ps1:209-211`), the fixture-marker check on the build output (`:228`) and on the copy (`:299`), alongside the copy itself. The shell exe stays in `target\release`: `tauri build` (`npm run tauri -- build --no-bundle` through `scripts/tauri-cli.mjs`) picks its own cargo output folder, and moving it would mean a `CARGO_TARGET_DIR` override for that one npm call that the script's existence check and `dist/` embed check would have to follow — not simpler; its graph (Tauri, the shell crates) shares fewer units with the daemon than the CLI does. The script then holds two output folders: `$TargetRel` (shell) and `release-dist` (daemon, CLI, builder).
- **Tripwire**: `data_dir.rs` holds `pub const RELEASE_MARKER: &str = "engram-release-build-marker:<uuid>"` and a `keep_release_marker()` called once at start that reads a static copy through `std::hint::black_box` only `if RELEASE_BUILD` — the `FIXTURE_MARKER` precedent (`runtime_wiring.rs` `keep_fixture_marker`, `build-release.ps1:215-225`), with the opposite check: the script reads the value from the source and refuses to package a daemon whose bytes do **not** hold it, on the build output and again on the copy in the release folder. U2 confirms once that an unflagged `--release` daemon holds no copy (the branch is constant-false); if it does, the marker moves behind a `build.rs` cfg (`rerun-if-env-changed`) instead — the daemon has no `build.rs` today, so that step also emits `cargo::rustc-check-cfg` for the new cfg (no `unexpected_cfgs` warning) and `RELEASE_BUILD` becomes `cfg!(...)`, still read in one place.
- **Release run** = a daemon built with the flag, wherever its exe sits (inside a checkout, under `target/debug/`, in a redirected cargo target folder or anywhere else). **Every install resource has one anchor, the exe folder**: `install_root_of` takes `release` and returns the exe's folder when it is true, so the host lock (`<exe folder>/runtime.lock.toml`), `prompts/` (`control/help.rs` `from_install_root`) and `builtin/` (`find_builtin_dir`) follow it, the bundle is `<exe folder>/runtime/`, and plugins are `<exe folder>/plugins` whether or not that folder is there — a release never reads a checkout's files. Node and the built-in plugin's adapters are **bundled-only**: a missing or damaged bundle (e.g. an incomplete extraction) is `Failed` with the reinstall message (§5.4), never a download. A release missing its host lock reports Node `Failed` ("missing from this install — reinstall"), not the quiet `Unavailable` a pre-S52.6 build gave. **The switch is `StoreConfig.bundle: Option<PathBuf>`** (new in U1 — the TRD named no field for the store's local source before): `Some(<exe folder>/runtime)` = a release — the bundle is the local source, Node and every demand marked bundled-only never download, and a missing host lock (`HostState::Missing`, today mapped to `EntryState::Unavailable` in `runtime/store.rs:258-266, 313`) becomes Node `Failed` with the reinstall reason, and so does a bundled-only demand whose plugin lock is missing (`DemandLock::Missing`, today `Unavailable { reason: NO_LOCK }`, `runtime/store.rs:1249-1252`); `None` = a checkout, today's behaviour (a missing host lock stays `Unavailable`). The daemon sets it from `RELEASE_BUILD` in `RuntimeBoot`; U1 lands the field with every producer passing `None` (inert). A release missing `plugins/` has no built-in plugin, so no claude or codex harness and no demands: the existing `warn_without_builtin` warning is logged (`harnesses.rs:43-57`) and nothing downloads — no new surface. Third-party adapters download.
- **Checkout run** = a daemon built without the flag (`cargo build`, `cargo test`, `rebuild-run-*.bat`, the daemons tests launch): host lock (`find_install_root`), plugins (`install_plugins_dir_of` and its `in_cargo_output` test), `prompts/` and `builtin/` as today, and the built-ins download (§6 option a, B1). **Unchanged known limit**: a checkout build outside `<repo>/target/` (a redirected `CARGO_TARGET_DIR`, e.g. the qa binding's `--target-dir` fallback) finds no built-in plugin (`data_dir.rs:209-218`), and outside the repo also no host lock (`data_dir.rs:167-175`), so it has no built-ins and downloads nothing — today's behaviour, not changed here.
- The two Codex round-5 cases: an incomplete extraction of a release inside a cargo output folder is a release run (fails with the reinstall message, no download); a developer build in a redirected cargo target folder is a checkout run (the limit above: no built-ins outside `<repo>/target/`, never the reinstall message).
- **One seam for tests**: the const is read in one place; the functions that pick the anchors (`install_root_of`, the plugins folder, `RuntimeBoot`) and the download policy take `release: bool` as a parameter, and the daemon passes `RELEASE_BUILD`. Tests call them with both values; the daemon tests that launch a built daemon run checkout builds; the store tests build `StoreConfig` directly.
- The daemon logs at info at start which build it is (`runtime: release build` / `runtime: checkout build`), so QA and a user's log show it.

### 5.3 Sources and the copy

| Entry | 1 | 2 | 3 — release | 3 — checkout / third-party |
|---|---|---|---|---|
| Node | override (in place) | store folder with a matching marker | bundle | download (ADR-0469) |
| built-in adapter | override | store folder | bundle | download |
| third-party adapter | override | store folder | download | download |

The copy (store worker, one job at a time):
1. Copy the archive into the job's `.tmp/` staging while hashing it in the same read; compare with the expected SHA-256 (Node: the host lock's, in source; adapter: the manifest's). `unpack` then reads only this staged copy, which only the store writes — the verified bytes are the unpacked bytes.
2. Before unpacking, an adapter's manifest entry must match this run: lock hash = the demand's (from the plugin's own `package-lock.json`), `omit_optional` = the plugin lock's, npm host id = this host's (`AdapterWant::ready_in`'s rule), Node version = the host lock's, platform key = this host's. Any mismatch → `Failed` "does not match this install".
3. Unpack into staging; file count and bytes must equal the manifest (Node: `node` and `npm_cli` present too; adapter: `bin` present).
4. Write the ready marker (same `ReadyMarker` kinds, `create_new`; the Node marker's npm version read from the copied npm as `install_node` does), `move_stale`, `rename_no_replace`.

- Progress uses existing states: `Verifying` → `Unpacking` → `Ready` (no wire change). Logs `runtime node from bundle` / `runtime adapter from bundle` at info, failures at warn.
- The full tree digest is checked at build time and in CI (§5.7); the daemon checks hash, counts and bytes.

### 5.4 Missing or damaged bundle (ADR-0472 decision 4 — unchanged)

- Bundle file missing, manifest unreadable, hash, count or match failure → that entry `Failed` with a reason naming the cause and the fix ("the built-in runtime is missing/damaged in this install — reinstall Engram"); no download, no retry loop. A retry (restart the agent) re-runs `ensure` and fails the same way.
- The Preparing row and the failure panel (ADR-0504 decision 8) show the reason; `runtime.status` and `agent.list`'s `failed` field carry it for the LLM.
- Precedent: VS Code checks its install's checksums at start and says "Your Code installation appears to be corrupt. Please reinstall." with no repair download (`integrityService.ts`); AionCore stopped the remote fallback for invalid bundled resources (PR #403, per the 2026-12-08 research, not re-checked).

### 5.5 Path length — no guard (decided, §13)

No check before the copy (user decision, A5). A store path past 259 characters with Windows' `LongPathsEnabled` off stays an unverified known risk (figures §10, risk §14).

### 5.6 When the copy runs, GC, concurrency

- The copy runs in the existing prefetch after `daemon.json` is published (one GC queued first, then `ensure`), so "first need" = the first daemon start that demands it. Later starts find the store folders ready.
- **No new GC trigger** (S52.5 TRD §9.6 precondition holds): the copy is a step inside the worker's Node/adapter jobs; the copied folder joins the store's `used` set. The `tests/runtime_store.rs` keep-set regression gains a bundle-sourced entry.
- No new thread, lock or wire message; cancel checked inside the staged copy and `unpack`.

### 5.7 The builder, the self-check and CI

- `runtime-bundle`: runs the production store against a scratch root with the repo host lock and the built-in plugin lock (downloads verified as today, npm offline with the tripwire), fetches the pinned Node archive with the same verified downloader, packs each Ready adapter folder minus its marker into a tar.gz in sorted order (long names as tar extensions), writes `bundle.toml`.
- **Self-check** (same bin): a fresh store whose only source is the new bundle, with a fetcher **and an installer** that fail every call, must reach `Ready` for Node and every bundled adapter; each copied folder's digest, count and bytes equal the manifest; the copied `node --version` and `node --check <bin>` succeed. No CLI is needed, so it runs on any CI runner. The ACP `initialize` smoke, which needs the user's `codex` / `claude` CLIs (the store omits the bundled ones), stays in the local real-host runtime lane and the release QA scenes.
- `build-release.ps1` order: builder build (`--bin runtime-bundle`, `--target-dir release-dist`) → builder run into `<cargo target dir>/runtime-bundle/` (the previous output deleted first, the same stale-file rule as the notice) → notices (stage 0, now reading the bundle from that folder, passed to `gen-third-party-licenses.mjs` as a second argument — today it takes exactly one, `:43`; the push gates job, `ci.yml:1946`, passes the same path after its builder run) → plugin module (stage 0.5) → app (shell, `target\release`), daemon (`ENGRAM_RELEASE_BUILD=1` for that call only, into `<cargo target dir>/release-dist`, marker checked — §5.2), CLI (into `release-dist`, no variable) → copy (the shell from `target\release`, the daemon and the CLI from `release-dist`) and `runtime/` → tripwire (marker checked again on the copy).
- `$ExpectedRuntimeFiles` is a literal list in the script (the layout tests read literals); a daemon test checks it against the host lock's `file` and the committed lockfiles' SHA-256 prefixes, so a lock bump fails until the list is edited.
- CI: push CI runs the builder and the self-check, caching the **bundle output** keyed on everything that can change it: the host lock, the plugin lock, the npm pairs, `Cargo.lock`, `rust-toolchain.toml`, the source of every workspace crate in the builder's resolved normal-dependency graph (derived at CI time from `cargo metadata` of the builder package, not a hand list — today agent, command, base, platform), and the runner OS and architecture; a hit re-runs only the self-check on the cached bundle. The release job builds it cold through the script (no cache, as for the rest of that job). A lock bump that breaks the offline install fails on push, not after a tag (the notice generator's rule, ADR-0294).

## 6. Checkout (dev) runs — how they get the built-ins

| Option | What a dev does | Trade-off |
|---|---|---|
| **a ★ Keep downloading in checkout runs** | nothing new — the first dev daemon per data folder downloads about 120 MB (ADR-0469); live lanes keep sharing `%TEMP%\engram-acp-live\data` | the bundle path is exercised by store tests with fixture bundles, the builder's self-check (push CI) and the release QA scenes, not by daily dev runs |
| b Build the bundle locally (a script runs `runtime-bundle` into `target/`), dev reads it | one ~2-minute networked step per worktree | every worktree and CI test job needs it; a missing local bundle must then fail or download (a third path) |
| c A `cargo xtask` / `build.rs` step | same as b, driven by cargo | no xtask in the repo; a networked `build.rs` breaks offline and reproducible builds |
| d a + a local bundle when one exists | optional | a third source order to test |

Recommended: **a**. Precedent: VS Code downloads its built-in extensions for runs from source (`build/lib/builtInExtensions.ts`, called by `build/lib/preLaunch.ts`) and ships them inside the product. ADR-0469's consequence "WMI-launched dev daemons download about 120 MB once per data folder" then holds for checkout runs only.

## 7. Usage — unchanged in S52.6

- The usage list (PRD R11's "lists the harnesses that report usage") is deferred by the user (2026-12-17) to tracking T-263, "when API-billed or Gemini harnesses are added"; v5's §7 design (manifest usage declaration, slot list form, selection wire, protocol 14, the v0.4.0 reader) is not carried here — T-263 starts from its own TRD.
- S52.6 does not touch the usage path: `SlotContent::Usage { show_claude, show_codex }`, `usageSlot.toggleClaude` / `toggleCodex`, the usage wire on `AgentBackendKind` and `usage_vendor_of` stay as they are and must keep working. QA re-checks PRD AC5 from a release zip (scene R6) and in the live lanes.
- The `usage-chain · S52.6` entries stay in `scripts/harness-word-gate.txt`. Their stage field cannot name T-263 without a script and test change: `harness-word-gate.mjs` `REASONS` allows `usage-chain` only with `S52.6`, and `src/util/harnessWordGate.test.ts` uses `usage-chain · S52.6` in its fixtures. U2 re-points the stage (§12).

## 8. Third-party notices

`THIRD_PARTY_LICENSES.txt` gains, through `scripts/gen-third-party-licenses.mjs` (fail-closed, same accepted list, ADR-0294):
- **The guest module's crates**: cargo-about over `plugins/builtin-agent-harnesses/Cargo.toml` for `wasm32-wasip2` (no build needed, so stage 0 can run before stage 0.5).
- **Node.js**: its `LICENSE` (Node and the components it bundles) from the pinned archive the bundle ships.
- **The adapters' npm trees**: each bundled install folder's packages, by the rules Part 2 uses for the app's npm dependencies. `fast-sha256` (Unlicense) passes. `@anthropic-ai/claude-agent-sdk` (bundled, A1 decided) has a licence field that is not an SPDX expression (fact 13): the generator takes it through one named entry keyed by `name@version` (the key `npmLicenses` uses, `gen-third-party-licenses.mjs:464, 483`) plus the exact field text, so a version bump fails until the entry is re-checked. The entry changes the allow decision (`gen-third-party-licenses.mjs:584-595`) and appends the README paragraph below as that package's extra notice text (generate-license-file emits the package's README for that field, so the generator replaces the README text with `LICENSE.md` and adds the paragraph — corrected 2026-12-17, T-267); the text is the package's own: its `LICENSE.md` verbatim (in 0.3.333: "© Anthropic PBC. All rights reserved. Use is subject to the Legal Agreements outlined here: <URL>" — a sentence, not the URL-only body the bad-body check refuses, `:435`) and, as that package's notice, the README paragraph that names the Commercial Terms of Service (0.3.333 has no "License" heading; it is the last paragraph under "### Privacy safeguards" inside "## Data collection, usage, and retention", README lines 56-68 — the only sentence naming the Commercial Terms). Generation fails if the matched package has no `LICENSE.md` or that paragraph is not found; any other non-SPDX field still fails closed.
- The bundle stage runs before the notice stage (§5.7); push CI runs both.

## 9. Docs and records

- **Before coding (U0)**, after this TRD's review: the packaging ADR — bundle form and payload (both built-in adapters, A1), the compile-time release flag and the release anchors, sources and checks, no path guard (A5), the builder, the CI check, notices; it amends ADR-0472 (facts 3, 4), ADR-0469 (download consequence for checkout runs only) ADR-0501 decision 2 (the host lock read beside the exe in a release, the new `runtime/` files) and ADR-0368 (decision 1's "a release with no marker above it uses the exe's folder" and the Consequences line "A release folder unpacked inside a checkout reads that checkout's `builtin\`": a release now anchors every install resource — `builtin\`, `prompts\`, the host lock, plugins, the bundle — on the exe folder wherever it sits, so a release never reads a checkout's files; the walk-up stays for checkout runs; ADR-0285's help-path sentence, carried from ADR-0212 decision 3, gets a link to this amendment). It also amends, re-pointing the usage work from S52.6 to tracking T-263: ADR-0441 Consequences ("The exception file shrinks at S52.3b, S52.5 and S52.6" — the `usage-chain` entries now wait for T-263), ADR-0448 decision 5 ("The usage wire's internal AgentBackendKind waits for S52.6") and ADR-0459 decision 2 (the key-only usage lookup "until S52.6").
- `docs/reference/architecture.md`: I14 (bundle source, the compile-time release flag, bundled-only in releases); the session-behaviour line → `AgentHarness`.
- Heads and comments: agent `runtime/mod.rs`, `store.rs`, `demand.rs`; `runtime_wiring.rs`; `data_dir.rs` (the flag, its one reader, `RELEASE_MARKER`, `install_root_of`'s release anchor); plugin-host `demand.rs`; the `build-release.ps1` header (the lines that put `builtin/`, `prompts/` and the host lock on the `find_install_root` anchor or say a release inside a checkout reads the repository's — lines 17, 20-22, 26, 30, 34 — now the exe folder for a release; `runtime/` in the co-location list, the builder stage, the `ENGRAM_RELEASE_BUILD` step, the `release-dist` folder); store comments that say a release "downloads".
- **Report to the user** (their files): CLAUDE.md 「백엔드 확장」 still cites ADR-0004 — per-harness knowledge now lives in plugin modules (ADR-0436); 「모듈」 does not list `plugin-host` and `agent-harness-api`; `.claude/skill-bindings/qa.md` lane rows name deleted targets (T-262 item 20) and need the bundle builder and the release scenes.

## 10. The 260-character / `LongPathsEnabled`-off item

- npm no longer runs on a user's machine for built-ins; the remaining long-path actors there are Rust (`std::fs` turns long absolute paths into `\\?\` form) and `node.exe` loading the adapter from the store.
- A release's claude install folder (`StoreLayout::adapter_dir`) is `<install>\data\runtime\adapters\builtin-agent-harnesses\claude-agent-acp\<12 hex>` = install + 76 characters; the deepest file measured is 116 more plus a separator (146 measured from the plugin folder, adapter key and lock folder included). Windows Explorer's default "Extract All" target (`…\Downloads\<zip name>\<zip name>`) puts the install near 100 characters → about 293, past 259.
- The archive form keeps every path inside the release zip short, so the user's unzip never meets the limit (the installed tree would put 12.7k files and paths of about 220 characters below the zip root into the zip).
- Still unverified: `node.exe` running the adapter from a store path past 260 with `LongPathsEnabled` off (the real-host lane ran with it on). No guard (A5, decided): the case stays a known risk (§14). Peers (Orca, emdash, Nimbalyst) do not guard either; Orca issue #50964 shows the failure is real ("Filename too long" in a git clone).

## 11. Test plan

| What | How | qa binding row |
|---|---|---|
| Manifest parse; source order; a bundled-only demand never reaches the fetcher **or the installer** (both fail the test); staged copy hashed in one read and the only input to `unpack`; marker excluded from payload and counts; hash / count / lock hash / `omit_optional` / npm host / platform mismatch and missing file → `Failed` with staging removed; marker written; cancel during copy and unpack; a fixture entry over 100 characters (tar long names); Node and adapter tree digests by the one rule | `agent/tests/runtime_store.rs` with fixture bundles built in the test | Rust source → full regression; `runtime/**` → real-host runtime lane |
| §9.6 regression with a bundle-sourced entry | same file | same |
| Builder + self-check against a local file server (test-support); once against the real hosts with the ACP smoke | agent test; real-host runtime lane runs the bin | full regression + real-host runtime lane |
| Release identification: with `release = true` every install anchor is the exe folder (host lock, `prompts/`, `builtin/`, plugins, bundle) for an exe inside a checkout, under `target/debug/<folder>/`, in a redirected target folder and outside any checkout; `runtime/` missing → built-ins `Failed` with the reinstall reason, no download; `plugins/` missing → claude and codex absent, the `warn_without_builtin` warning logged, no download; with `release = false` an exe under `<repo>/target/` → today's checkout anchors and downloads, and an exe in a redirected target folder → no built-in plugin, no download (the unchanged limit, pinned so it does not drift); the tests' launched daemon is a checkout build | `data_dir.rs` / `runtime_wiring.rs` tests through the `release: bool` seam; `runtime_status.rs` | full regression |
| Release with a lock missing: `StoreConfig.bundle = Some` and no host lock → Node `Failed` with the reinstall reason; `bundle = Some` and a bundled-only demand with no plugin lock → that adapter `Failed` with the reinstall reason; neither makes a fetcher or installer call; `bundle = None` → both `Unavailable` as today | `agent/tests/runtime_store.rs`; `runtime_wiring.rs` (`RuntimeBoot` sets `bundle` from `release`) | full regression |
| Script lists ↔ code: literal `$ExpectedRuntimeFiles` against the locks; tripwire on `runtime/`; stage order; `ENGRAM_RELEASE_BUILD` set in `build-release.ps1` only around the daemon's cargo call (set, then restored in a `finally`) and named by no other script or workflow; the daemon and the CLI built and copied from the `release-dist` target folder and the shell from `$TargetRel` (the expected-exe loop checks each exe in its own folder); `RELEASE_MARKER` read from `data_dir.rs` and required in the built daemon and in the release copy | `data_dir.rs` script-reading tests | full regression |
| Usage unchanged | the existing usage tests (shell `lib_unit` / `layout_*`, protocol, frontend) stay green; the gate passes | full regression |
| Live usage and chat | `acp_chat_live` `claude_` / `codex_`, `usage_probe_smoke` | claude · codex lanes (run by name; T-262 item 20) |

GUI scenes (dark, release build, qa-verify recipe; `runtime.toml` sets `https_proxy` to a dead loopback port before the first start, so any download would fail):
- **R1 package**: `build-release.ps1 -OutDir`, `Compress-Archive`, `Expand-Archive` into a folder outside the checkout (the CI shape); `runtime/` holds the four files; the tripwire passed (marker present); afterwards `ENGRAM_RELEASE_BUILD` is unset in the calling shell and `run-release.bat` still starts a checkout daemon from `target\release` (when one was built there).
- **R2 first start, clean data**: the daemon log says `runtime: release build`; Node and both adapters reach `Ready` under `<install>\data\runtime\`; the log has the "from bundle" lines and no "install started"; first-copy time recorded.
- **R3 acceptance**: a claude and a codex chat agent each answer a turn (one created during the copy shows Preparing, then opens).
- **R4 damaged / missing**: one byte of an adapter archive changed, fresh data → that agent's failure panel names the damaged install and "reinstall", `runtime.status` agrees, no download line; the same with `runtime/` deleted.
- **R5 second start**: nothing copied.
- **R6 usage from the release zip**: a usage slot shows claude and codex 5h/weekly, and the chat agents' per-turn tokens show, as before (AC5); `usageSlot.toggleClaude` hides claude and it stays hidden after an app restart.
- Checkout run: a dev daemon on a fresh data folder logs `runtime: checkout build` and still downloads (unchanged).

## 12. Implementation units (each lands green; sequential)

| Unit | Content | Files (main) |
|---|---|---|
| U0 records | the packaging ADR of §9, before any code | `docs/decisions/` |
| U1 store source + builder (inert) | `runtime/bundle.rs`, `StoreConfig.bundle` (every producer passes `None`) with the store's local source and its checks, the missing-host-lock rule under `Some`, the demand's download flag (every producer keeps "may download" — nothing is bundled-only yet), the `runtime-bundle` bin and self-check, tests | agent `runtime/{bundle,store,demand,layout}.rs`, `src/bin/runtime_bundle.rs`, `Cargo.toml`, `tests/runtime_store.rs` + a builder test; the demand constructors in plugin-host `demand.rs` and daemon `runtime_wiring.rs` (fixtures) |
| U2 release activation + packaging | the compile-time flag and its `release: bool` seam, release anchors, plugin-host marking of bundled-only demands, `install_root_of`'s release anchor, `RELEASE_MARKER` and its keeper, `build-release.ps1` (the scoped `ENGRAM_RELEASE_BUILD` call, daemon + CLI + builder into `release-dist`, the marker tripwire, stages, list, tripwire), notices (incl. the named entry of §8), `ci.yml` (push check + cache), layout tests, the harness-word gate's `usage-chain` stage re-pointed from `S52.6` to T-263 (`REASONS`, the entries and section comment, the gate test fixtures), the code comments that schedule the usage rewrite for S52.6 re-pointed to T-263 (agent `backend/harness.rs:582`, `backend/mod.rs:225`, `backend/native.rs:7,37`, `commands.rs:2973`, `usage/mod.rs:5`; daemon `harnesses.rs:245`, `usage_service/fakes.rs:89`; plugin-host `tests/builtin.rs:295`), scenes R1–R6 — activation and the packager land together, so no commit yields a release whose built-ins fail on clean data | daemon `data_dir.rs` (`install_root_of`; its tests at ~414, 689-718, 951-955), `runtime_wiring.rs` (:103), `control/help.rs` (:229 `from_install_root`), `lib.rs` (:304 `find_builtin_dir`), `harnesses.rs`, `usage_service/fakes.rs`, agent `backend/{harness,mod,native}.rs`, `commands.rs`, `usage/mod.rs`, plugin-host `demand.rs` / `registry.rs`, `tests/builtin.rs`, `scripts/*` (incl. one comment line in `run-release.bat`: it runs the daemon `rebuild-run-release.bat` last built; `build-release.ps1` does not refresh it), `scripts/licenses/*`, `src/util/harnessWordGate.test.ts`, `.github/workflows/ci.yml` |
| U3 docs | §9 minus U0, parent item status line, `docs/tracking.md` | `docs/**` |

## 13. Decisions and forks

### Decided
- **A1** (user, 2026-12-17) — (a): the release bundles both built-in adapters (claude-agent-acp and codex-acp) and Node, as ADR-0472 decided; this body is written for it. Peers of the same kind (multi-agent desktop managers): emdash and Superset ship claude-agent-acp + codex-acp in their app; Orca and Nimbalyst ship `@anthropic-ai/claude-agent-sdk`.
- **A2** (user, 2026-12-17) — accept the release zip growth: 8.5 MB → about 59 MB (Node archive 37.8 MB + adapters 12.8 MB); the unpacked folder +51 MB, the data folder +193 MB after the first copy.
- **A5** (user, 2026-12-17) — no path-length guard; the `LongPathsEnabled`-off case stays an unverified known risk (§10, §14). Peers: Orca, emdash and Nimbalyst do not guard; Orca issue #50964 shows a real "Filename too long" failure in a git clone.
- **Usage list deferred** (user, 2026-12-17) — out of S52.6, to tracking T-263 ("when API-billed or Gemini harnesses are added"); the existing usage slot stays and keeps working (AC5 "as before", §7).
- **Release identification** (Main, 2026-12-17; replaces v5's marker file and path rule) — a release is identified at compile time: `build-release.ps1` sets `ENGRAM_RELEASE_BUILD` for the daemon build, the daemon reads it with `option_env!` into a const; built with it = release wherever it sits (missing or damaged bundle → `Failed` with the reinstall message, never a download); built without it = checkout run (downloads, B1). The flagged daemon is built into its own cargo output folder `<cargo target dir>/release-dist` (so `target\release` only holds checkout builds), with the variable scoped to that one cargo call, and the script refuses to package a daemon without `RELEASE_MARKER` (Main, round 2). Release runs keep one anchor, the exe folder, for every install resource — host lock, `prompts/`, `builtin/`, plugins and bundle (`install_root_of` takes `release`, Main, round 2) (§5.2).

### 「종결 보고에서 물음」
- **B1** Checkout runs keep downloading the built-ins (§6 option a; VS Code built-in extensions precedent).

### 「메인이 정함」
- **C1** Bundle form: Node = the pinned official archive as is; each adapter = one tar.gz of its build-time install minus the marker; `bundle.toml` manifest.
- **C2** Places and names: `<install>/runtime/`, `bundle.toml`, `adapters/<plugin>/<adapter>-<12 hex>.tar.gz`.
- **C3** (replaced by "Release identification" above; no marker file, no path test for releases.)
- **C4** Release runs: Node and the built-in plugin's adapters bundled-only; third-party adapters and checkout runs download.
- **C5** Damaged or missing bundle → `Failed` naming the fix, no download (ADR-0472 decision 4; VS Code corrupt-install precedent).
- **C6** The copy verifies a staged private copy, checks every marker field against this run before unpacking, checks counts and bytes after, and writes the marker itself.
- **C7** The copy runs in the existing prefetch; no new GC trigger, thread, lock or wire state.
- **C8** Builder = agent-crate bin `runtime-bundle`, bundling every adapter the built-in plugin lock names; built and run by `build-release.ps1` with its own `--bin`, never shipped.
- **C9** Self-check without network, installer or CLI (failing fetcher and installer, digests, `node --version`, `node --check`); the ACP smoke stays in the local real-host lane and release QA.
- **C10** Push CI runs builder + self-check with the bundle output cached on every input that can change it (locks, npm pairs, `Cargo.lock`, toolchain, the sources of the builder's workspace dependency graph from `cargo metadata`, runner platform); the release job builds cold; script order builder → notices → plugin module → binaries.
- **C11** `$ExpectedRuntimeFiles` literal, checked against the locks by a test.
- **C12** Notices: cargo-about over the guest crate for `wasm32-wasip2`, Node's `LICENSE`, the adapter trees under the same accepted list, plus one named entry for `@anthropic-ai/claude-agent-sdk`'s non-SPDX licence field (§8).
- **C14** Units sequential, ADR (U0) before code, activation together with packaging (U2).

## 14. Risks

- `unpack`'s refusal rules (ASCII names, portable segments) may refuse a file inside an npm package; the builder's self-check finds it before a release; the fix is a reviewed rule change, not a bypass.
- First copy writes about 12.7k files; an antivirus scan can make it take tens of seconds — the Preparing row covers it; R2 records the time.
- A release needs nodejs.org and registry.npmjs.org at tag time (the release job builds cold).
- The bundle doubles the runtime bytes on disk (archives in the install, unpacked copy in `data\`).
- A Node or adapter bump is an app release — already true since the host lock ships with the app (ADR-0472 Rationale).
- `LongPathsEnabled` off (unverified, no guard — A5): an install path near 100 characters (Explorer's default "Extract All" target) puts the deepest store file at about 293 characters; whether `node.exe` loads the adapter there is not measured. Failure would show as an adapter start error, not a named reason.
- A release daemon built outside `build-release.ps1` (a plain `cargo build --release`) is a checkout run and downloads; a developer with `ENGRAM_RELEASE_BUILD` set in their own environment builds daemons that never download (in `target\release` too, so `run-release.bat` would then run a flagged daemon with no bundle beside it). The script-reading test keeps the variable to the one script; the marker tripwire stops an unflagged daemon from shipping.
- The `release-dist` target folder is a second cargo output: locally the first `build-release.ps1` compiles the daemon / CLI / builder graph there once more (minutes) and doubles its disk use under `target/`; the cold release job compiles it once (daemon, CLI and builder share `release-dist`), plus the shell's graph in `target\release` as today — the shared crates the shell also uses are compiled in both folders, within the 90-minute job limit to be confirmed on the first tag.
- After `build-release.ps1`, `target\release` holds a new shell but no new daemon and no CLI from that run: on a fresh tree `run-release.bat` has no daemon to start until `rebuild-run-release.bat` builds one; on a used tree it pairs the new shell with whatever daemon `rebuild-run-release.bat` last built (`run-release.bat` checks only the shell). U2 says so in one comment line in `run-release.bat`; no new check.
- A checkout build outside `<repo>/target/` has no built-ins and downloads nothing (unchanged limit, §5.2); the qa binding's `--target-dir` fallback runs into it.
- Two daemon versions on one data folder (T-84) are outside the GC rule; a portable release normally has its own `data\`.

## 15. Review record

- 2026-12-17 · full (Claude lead; cross-family Codex, high) · PASS at round 3 (v6.3; Codex findings all shared with the lead, so rounds 2–3 were the lead only) · reviewed working tree on 0e9306da
