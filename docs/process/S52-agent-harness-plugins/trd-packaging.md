# S52.6 TRD — the built-in runtime bundle, the usage list, notices and docs

- Status: v5 · 2026-12-13 · draft, PRD+TRD review rounds 1–4 applied (round 4: Claude lead PASS, Codex two items; the release marker and the checkout rule are Main's decisions) · canon ADR-0472 (built-in Node and adapters ship in the installer), ADR-0469 · ADR-0473 (runtime store), ADR-0501 decision 2 (release runtime files), ADR-0436 · parent `trd.md` §5 S52.6 (this file replaces the item's body; the item keeps a status line and a link) · PRD `prd.md` (approved: R11, AC5, D1 as amended by ADR-0472) · branch `v0.5.0/feat/agent-harness-plugins` at d4a7b228 (S52.5 U7)

## 1. Scope and relation to the PRD

S52.6 closes S52 with four things:
1. **The built-in runtime bundle** (ADR-0472): the release carries the pinned Node and the built-in plugin's adapters, installed by the store's own offline install at build time; the daemon copies them into the versioned store on first need and runs them only from there; a missing or damaged bundle is reported, never replaced by a download.
2. **How a checkout run gets the built-ins** (ADR-0472 decision 6 leaves it to this TRD).
3. **The usage list** (PRD R11, AC5; parent §3.4): the usage slot keyed by harness id with a reader for the v0.4.0 shape; the usage wire and bus carry harness ids; the `usage-chain · S52.6` entries leave the harness-word gate.
4. **Third-party notices and docs** for what the release now ships.

Done when (parent item): **a release zip runs a claude and a codex chat agent from a clean data folder** — with no network request for Node or the bundled adapters (§11 scenes R1–R6).

The body is written for fork A1 = bundle both adapters. If A1 goes the other way, §5.2's bundled-only set, the builder's adapter list, scenes R2/R4 and ADR-0472 decision 4 change (A1 lists them).

Not in S52.6: the update system and keeping agents alive across an update (T-84, ADR-0472 decision 5); trusting third-party plugins (ADR-0453); the T-172 holds; the qa binding's stale lane rows (T-172 item 20 — a user directive file, reported in §9).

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
10. Usage words still outside the wire enum: `UsageLimitsUpdated.subscribed` is `Vec<AgentBackendKind>`; bus `usage.get` / `usage.refresh` find their cell through `commands::usage_vendor_of` → `backend::usage_vendor_key` (the native table). The probe set is built once at start (`lib.rs`, `harnesses::usage_probes`), one prober per accepted harness; whether a harness really reports usage is known only after its module loads (`usage-probe-spec`, under ADR-0439's 4-call limit) or per live ACP link (`_meta`). No manifest field says it.
11. The shell computes the usage subscription from the layout alone (`usage_interest.rs` `interest_from_layout`); it holds no harness list. It checks every snapshot's `subscribed` against the set it wants (`on_snapshot`: `subscribed == desired`, resend on mismatch) and defers only a shrink (`interest.is_subset(&sent)`), both on resolved sets.
14. `in_cargo_output` accepts a `.cargo-lock` in any folder between the exe and `target/` (its doc: "a copy placed inside a profile folder still reads as one"), so a release folder copied under `target/debug/` reads as a dev build. Dep-info files are no reliable signal either: cargo 1.100 links a test-needed bin into `target/debug/` without one (`engram-dashboard-daemon.exe` and `engram-fake-acp.exe` there have no `.d`; `ws_e2e.rs` and `runtime_status.rs` launch `CARGO_BIN_EXE_engram-dashboard-daemon`), and a leftover `.d` survives a release copied over a profile folder.
15. `PortUsageProbe` answers `ProbeError::Unsupported` when the guest has no `usage-probe-spec`, and the book turns `Unsupported` into `CellState::Failed` (`book.rs` `apply_failure`) — a prober for a harness that reports only through ACP `_meta` would overwrite a good passive value.
16. `harness.list` lists third-party harnesses (admitted, untrusted, never selectable), while `known()` refuses every id that is not built-in (`Untrusted`, ADR-0453); `usage_probes` already builds probers only for `known()` ids.
17. The usage toggles patch one harness: `layout.setSlotContent` keeps an omitted `show_*` at its current value (or `true` for a new Usage area), and `usageSlot.toggle*` sends one absolute field that the shell applies inside the layout lock (`set_usage_slot`; `usageCommands.ts` header: a whole-content write would revert another toggle sent before the broadcast).
12. The parent's §2 names `src/harnessDisplay.ts`; the file is `src/harness-display/harnessDisplay.ts`. `architecture.md` cites `AgentBackend::assigns_session_id`; the trait is `AgentHarness` (`backend/harness.rs`).
13. The claude adapter's lock pulls `@anthropic-ai/claude-agent-sdk@0.3.333`, package licence field `SEE LICENSE IN README.md` (the README points at Anthropic's Commercial Terms). It is downloaded on the user's machine today; bundled, it would be shipped by us. It is outside the notice generator's accepted list, so the generator fails closed until fork A1 is answered.

## 3. What S52.5 already did from the parent item (not done again)

- Release copies of the host lock, the plugin lock and the nested npm pairs, the plugin tree tripwire, and the daemon layout test `a_layout_of_the_release_script_files_holds_every_runtime_lock_the_store_reads` (ADR-0501 decision 2).
- The assembled release run from a folder outside the checkout against a clean data root (U5b-2 QA) — with downloads; S52.6 repeats it with the bundle.
- The GC rule for running agents (S52.5 TRD §9.6) and the Preparing flow that covers the first copy (ADR-0504).
- The usage probes come from the registry (`harnesses::usage_probes`); only the usage words of fact 10 remain.

## 4. Module boundaries

```
agent      runtime/bundle.rs (new)   bundle manifest type + parser (deny_unknown_fields); the copy job
           runtime/store.rs          a local source between "store folder ready" and "download"
           runtime/demand.rs         a demand states whether it may download (bundled-only demands never do)
           src/bin/runtime_bundle.rs the build-time builder + self-check (agent crate only: no wasmtime, no tokio)
plugin-host demand.rs                marks the built-in plugin's demands bundled-only when told the run is a release
           manifest.rs               the per-harness usage declaration (fork A4)
daemon     data_dir.rs               the release marker check; release runs anchor host lock and bundle beside the exe
           runtime_wiring.rs         RuntimeBoot: release → host lock and bundle beside the exe; checkout → as today
           harnesses.rs / usage_service / connection_core   usage on harness ids, selection expansion
scripts    build-release.ps1         builder build + run, `$ExpectedRuntimeFiles`, tripwire on `runtime/`, stage order
           gen-third-party-licenses.mjs  parts for the guest crate graph, Node and the adapter trees
protocol   usage wire on harness ids (AgentBackendKind removed); PROTOCOL_VERSION 13 → 14
src-tauri  SlotContent::Usage list + v0.4.0 reader; subscription as a selection
src/       UsageSlot, usageCommands, usageStore, layout command validation; display via harnessDisplay + harness.list
```

- The store stays the one place that decides readiness and writes markers; the bundle is only a source.
- The builder is an agent-crate bin: the bundle needs only the store, the downloader, the npm installer and the plugin lock parser, all in the agent crate. It reads the built-in plugin's `runtime.lock.toml` directly and bundles every adapter it names; the daemon's demands (manifest ∩ lock) must be a subset, which the release layout test checks. `build-release.ps1` builds it with its own explicit `--bin runtime-bundle` and runs it from the cargo output; it is never copied into the release.
- No new crate.

## 5. Data shapes and runtime rules

### 5.1 Release layout (install resource, not data — each release reads only its own; no compatibility design, ADR-0398)

```
<release>/
  runtime.lock.toml                         host lock (exists)
  engram-release.toml                       new — the release marker (product version), written by build-release.ps1
  runtime/                                  new — the built-in runtime bundle
    bundle.toml                             written by the builder
    node-v24.23.0-win-x64.zip               the pinned Node archive, byte-identical (SHA-256 = the host lock's, in source)
    adapters/builtin-agent-harnesses/
      claude-agent-acp-<12 hex>.tar.gz      the build-time install folder without its ready marker; top folder = <12 hex>
      codex-acp-<12 hex>.tar.gz
  plugins/builtin-agent-harnesses/…         unchanged
```

`bundle.toml` (`deny_unknown_fields`): the platform key; Node's version and file, and of its unpacked tree the file count, byte total, tree digest and deepest relative path length; per adapter: plugin id, adapter key, full lock hash, `omit_optional`, npm host id, Node and npm versions, archive path and SHA-256, file count, byte total, a tree digest and the deepest relative path length. **Tree digest** = SHA-256 over the sorted list of entries by kind — a folder: path and kind; a regular file: path, size, SHA-256 and executable bit; a symbolic link: path and target text —, the same rule for Node and adapters (`unpack` keeps link targets and file mode bits from a tar, but creates folders with `create_dir_all` and applies no archived folder mode, so a folder's mode is not compared). **The payload is the install folder minus `.engram-ready.json`**; counts, bytes, digest and depth exclude the marker, and paths are relative to the install folder (`node/<version>/`, `adapters/<plugin>/<adapter>/<12 hex>/`), not to the archive's top folder.

Measured on the U5b-2 live store (Node 24.23.0 win-x64, claude-agent-acp 0.115.0, codex-acp 2.13.0): Node 1,996 files / 104.5 MB unpacked, archive 37,837,704 B; claude adapter 9,358 files / 70 MB, tar.gz 10,272,981 B; codex adapter 1,328 files / 18 MB, tar.gz 2,536,600 B. The v0.4.0 zip is 8,474,595 B; the release zip becomes about 59 MB (fork A2).

### 5.2 Checkout vs release (positive identification)

- **Release run** = the exe's folder holds the release marker `engram-release.toml` (the product version), which `build-release.ps1` writes into the release root and the tripwire lists among the top-level files. A marked exe is a release wherever it sits; the marker travels with the zip, so a damaged release (plugins or `runtime/` missing) still has it (fact 14 — dep-info files are not used).
- **Checkout run** = an exe inside cargo output (`in_cargo_output`, unchanged) without the marker: host lock, plugins (`install_plugins_dir_of`, unchanged) and downloads as today (§6); the daemons that tests launch from `target/` are checkout runs.
- **Damaged release** = an exe outside cargo output without the marker (e.g. an incomplete extraction that dropped it): anchored on the exe folder as a release, Node and the built-in adapters fail with the reinstall message, and nothing downloads (ADR-0472 decision 4).
- In a release run and a damaged release: host lock = `<exe folder>/runtime.lock.toml`, bundle = `<exe folder>/runtime/`, plugins beside the exe whether or not that folder is there — one anchor, so a release inside a checkout, damaged or not, never reads the checkout's files and never downloads Node or a bundled adapter. A release missing its host lock reports Node `Failed` ("missing from this install — reinstall"), not the quiet `Unavailable` a pre-S52.6 build gave.
- Release runs: Node and the built-in plugin's adapters are **bundled-only**; third-party adapters download. Checkout runs: everything downloads.
- No test seam is added: the daemon tests that launch a built daemon run it from cargo output (checkout), and the store tests build `StoreConfig` directly.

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

### 5.5 Path length (fork A5)

Before a copy, when Windows' `LongPathsEnabled` is off (read through the platform crate) and the length of the entry's final folder (`StoreLayout::node_dir` / `StoreLayout::adapter_dir`, which include the version, or the adapter key and the 12-hex lock folder) plus one separator plus the manifest's deepest relative path exceeds 259 (MAX_PATH less its terminator), the entry fails with a reason that names the remedy ("the Engram folder's path is too long for Windows' 260-character limit — move Engram to a shorter folder, or turn on long paths"), in the style of ADR-0134 decision 4. With long paths on, no check. Tests sit on both sides of the boundary (259 passes, 260 fails). Figures in §10.

### 5.6 When the copy runs, GC, concurrency

- The copy runs in the existing prefetch after `daemon.json` is published (one GC queued first, then `ensure`), so "first need" = the first daemon start that demands it. Later starts find the store folders ready.
- **No new GC trigger** (S52.5 TRD §9.6 precondition holds): the copy is a step inside the worker's Node/adapter jobs; the copied folder joins the store's `used` set. The `tests/runtime_store.rs` keep-set regression gains a bundle-sourced entry.
- No new thread, lock or wire message; cancel checked inside the staged copy and `unpack`.

### 5.7 The builder, the self-check and CI

- `runtime-bundle`: runs the production store against a scratch root with the repo host lock and the built-in plugin lock (downloads verified as today, npm offline with the tripwire), fetches the pinned Node archive with the same verified downloader, packs each Ready adapter folder minus its marker into a tar.gz in sorted order (long names as tar extensions), writes `bundle.toml`.
- **Self-check** (same bin): a fresh store whose only source is the new bundle, with a fetcher **and an installer** that fail every call, must reach `Ready` for Node and every bundled adapter; each copied folder's digest, count and bytes equal the manifest; the copied `node --version` and `node --check <bin>` succeed. No CLI is needed, so it runs on any CI runner. The ACP `initialize` smoke, which needs the user's `codex` / `claude` CLIs (the store omits the bundled ones), stays in the local real-host runtime lane and the release QA scenes.
- `build-release.ps1` order: builder build (`--bin runtime-bundle`) → builder run into the cargo output folder (the previous output deleted first, the same stale-file rule as the notice) → notices (stage 0, now reading the bundle) → plugin module (stage 0.5) → app, daemon, CLI → copy `runtime/` → tripwire.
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

## 7. The usage list (R11, AC5)

- **Which harnesses report usage** (fork A4): each harness declares in its manifest how it reports — **active** (the host runs the guest's usage probe on schedule and on ⟳) and/or **passive** (limits arrive only inside ACP `usage_update._meta`, `usage-from-meta`); the built-in plugin declares claude active + passive and codex active. The scan reads it before publish, so it is fixed for the daemon run, known before module load and independent of the 4-call limit.
- **One admitted set**: a harness counts as a usage harness only if it declares usage **and** the registry accepts it (`known(id)` is `Ok` — today the built-in harnesses; untrusted third-party rows never count, fact 16). The `harness.list` usage flag, the book's cells, the probers and the selection expansion all use this one set; it is fixed per daemon run (the trust store, T-165, must push a change when it lands).
- **Active vs passive in the book** (fact 15): probers exist only for active harnesses; a passive-only harness has a cell fed by live `_meta` observations, is never probed, and ⟳ / `usage.refresh` answer its held value (`served = Cached`) instead of failing; an active declaration whose guest answers no probe is a plugin error shown as `Failed` with that reason. **The passive declaration is enforced at one place**: `PluginHarness::usage_from_meta` (plugin-host) calls the guest only when the manifest declares passive, so an active-only harness with a `usage-from-meta` override never feeds its cell from ACP (today the call depends only on the override, and the book merges whatever arrives for a known cell).
- **Persisted** (`state.json` version 1 is in v0.4.0): `SlotContent::Usage` holds a list of harness ids (hidden or shown — fork A3). Read: the new field when present; otherwise the v0.4.0 flags `show_claude` / `show_codex` (missing = `true`, as v0.4.0 reads them) mapped to the list. Written in the new shape only. `STATE_VERSION` stays 1 (a v0.4.0 build reading the new shape shows both — downgrade unsupported, schema header).
- **Subscription**: the shell sends a selection, not a resolved set — `UsageSubscribe` carries `Only(ids)` (shown form: the union over visible slots; no visible slot = `Only([])`) or `AllExcept(ids)` (hidden form: the intersection of the visible slots' hidden lists). The shell folds ids (case, trim) before it saves or sends them. The daemon expands the selection against the admitted usage set, ignoring ids outside it (as today's discarded vendor words; a saved id of a removed harness never fails the request), fixed per daemon run; a new daemon means a new socket, and the shell already resends on every socket open (`on_socket_open`). So no recomputation trigger is needed after module load, and the shell needs no harness list.
- **Reconciliation stays on selections** (fact 11): every snapshot echoes the selection the daemon holds for that connection, exactly as received (same type as sent, ignored ids included), and the shell's mismatch check compares that echo with the selection it wants. The shrink deferral uses selection containment instead of `is_subset`: `Only(a) ⊆ Only(b)` iff `a ⊆ b`; `AllExcept(a) ⊆ AllExcept(b)` iff `b ⊆ a`; `Only(a) ⊆ AllExcept(b)` iff `a ∩ b = ∅`; `AllExcept` is never inside `Only` (the shell does not know the admitted set, so it is sent at once as growth). A shrink waits the 1.5 s as today, growth goes at once. `usage_interest.rs` changes in U1 with its tests rewritten on selections. The fan-out (`watch.rs` `deliver`) captures each target's held selection and groups frames by that selection, not by the expanded set (`Only([claude, codex])` and `AllExcept([])` can expand alike and need different echoes).
- **Wire** (shell and daemon ship together; an older daemon is refused by the version gate, ADR-0178 — no compatibility): `UsageSubscribe` carries the selection, `RefreshUsageLimits` and `UsageLimitSnapshot` carry a harness id string, and `UsageLimitsUpdated.subscribed` becomes the held selection (above); ids are folded by the sender and matched against the admitted usage set; `AgentBackendKind` is removed; `PROTOCOL_VERSION` 13 → 14; ts-rs bindings regenerated.
- **One lookup**: wire and bus (`usage.get` / `usage.refresh`) resolve an id through the registry's declaring harnesses; `commands::usage_vendor_of`, `backend::usage_vendor_key(s)` and `backend::native::usage_vendor_keys` go.
- **Display**: the frontend draws the `harness.list` rows whose usage flag is set (the admitted usage set) (`harnessStore`, refetched on `HarnessesChanged` and reconnect), in `harness.list` order — the order the create menu uses (today claude, then codex). Names, icons and usage-page links of known ids from `harnessDisplay.ts`; an unknown id shows its manifest name and icon (the neutral fallback S52.3 set for every harness display, ADR-0441) and no link (fork B4).
- **LLM surface** (ADR-0307; fact 17 — every form patches, none replaces the list): `layout.setSlotContent … --content Usage [--show <JSON array>] [--hide <JSON array>]` (the CLI's list syntax, e.g. `--show '["claude"]'`) changes only the named ids inside the layout lock; an omitted id keeps its current state, and an area that was not Usage starts from "every admitted harness shown" (as `true` did) — with A3 = hidden that is `hidden = []`; with A3 = shown the shell holds no admitted list, so that start would need one (A3). `usageSlot.toggle --harness <id>` sends one absolute shown/hidden value for that id to `set_usage_slot`, which applies it inside the lock. The kept aliases (fork B2) translate into the same patch: `--show_claude true` ≡ `--show '["claude"]'`, `false` ≡ `--hide '["claude"]'`, `usageSlot.toggleClaude` ≡ `toggle --harness claude`; legacy flags and the list arguments may be mixed, and an id named as both shown and hidden in one call is refused with the command's existing argument error and changes nothing. `prompts/engram-help.md` documents only the new forms.
- **Gate**: every `usage-chain · S52.6` entry of `scripts/harness-word-gate.txt` goes with its code. The v0.4.0 reader keeps one narrow permanent entry on its symbol (new reason `v040-reader` in `harness-word-gate.mjs`; trd-harness-id.md already lists "the v0.4.0 usage-slot reader" as a permanent exception), plus the alias entries B2 keeps.

## 8. Third-party notices

`THIRD_PARTY_LICENSES.txt` gains, through `scripts/gen-third-party-licenses.mjs` (fail-closed, same accepted list, ADR-0294):
- **The guest module's crates**: cargo-about over `plugins/builtin-agent-harnesses/Cargo.toml` for `wasm32-wasip2` (no build needed, so stage 0 can run before stage 0.5).
- **Node.js**: its `LICENSE` (Node and the components it bundles) from the pinned archive the bundle ships.
- **The adapters' npm trees**: each bundled install folder's packages, by the rules Part 2 uses for the app's npm dependencies. `@anthropic-ai/claude-agent-sdk` can pass only after fork A1; `fast-sha256` (Unlicense) passes.
- The bundle stage runs before the notice stage (§5.7); push CI runs both.

## 9. Docs and records

- **Before coding (U0)**, after this TRD's review: the packaging ADR — bundle form and payload, the checkout predicate and the release anchors, sources and checks, the path guard, the builder, the CI check, notices; it amends ADR-0472 (facts 3, 4; decision 4 only if A1 = b), ADR-0469 (download consequence for checkout runs only) and ADR-0501 decision 2 (the host lock read beside the exe in a release, the new `runtime/` files). The usage ADR — the manifest usage declaration, the slot list form, the selection, the wire.
- `docs/reference/architecture.md`: I14 (bundle source, checkout predicate, bundled-only in releases); I13 (drop "the agent crate keeps only the usage wire's word → vendor-key table"); the session-behaviour line → `AgentHarness`.
- Heads and comments: agent `runtime/mod.rs`, `store.rs`, `demand.rs`; `runtime_wiring.rs`; `data_dir.rs`; plugin-host `demand.rs` and `manifest.rs`; protocol usage types; the `build-release.ps1` header (the host lock anchor, `runtime/` in the co-location list, the builder stage); store comments that say a release "downloads".
- **Report to the user** (their files): CLAUDE.md 「백엔드 확장」 still cites ADR-0004 — per-harness knowledge now lives in plugin modules (ADR-0436); 「모듈」 does not list `plugin-host` and `agent-harness-api`; `.claude/skill-bindings/qa.md` lane rows name deleted targets (T-172 item 20) and need the bundle builder and the release scenes.

## 10. The 260-character / `LongPathsEnabled`-off item

- npm no longer runs on a user's machine for built-ins; the remaining long-path actors there are Rust (`std::fs` turns long absolute paths into `\\?\` form) and `node.exe` loading the adapter from the store.
- A release's claude install folder (`StoreLayout::adapter_dir`) is `<install>\data\runtime\adapters\builtin-agent-harnesses\claude-agent-acp\<12 hex>` = install + 76 characters; the deepest file measured is 116 more plus a separator (146 measured from the plugin folder, adapter key and lock folder included). Windows Explorer's default "Extract All" target (`…\Downloads\<zip name>\<zip name>`) puts the install near 100 characters → about 293, past 259.
- The archive form keeps every path inside the release zip short, so the user's unzip never meets the limit (the installed tree would put 12.7k files and paths of about 220 characters below the zip root into the zip).
- Still unverified: `node.exe` running the adapter from a store path past 260 with `LongPathsEnabled` off (the real-host lane ran with it on). The guard of §5.5 (fork A5) turns that case into a named failure instead of an unknown one; a QA run with the value off (fork B3) would tell whether the guard refuses a working case.

## 11. Test plan

| What | How | qa binding row |
|---|---|---|
| Manifest parse; source order; a bundled-only demand never reaches the fetcher **or the installer** (both fail the test); staged copy hashed in one read and the only input to `unpack`; marker excluded from payload and counts; hash / count / lock hash / `omit_optional` / npm host / platform mismatch and missing file → `Failed` with staging removed; marker written; cancel during copy and unpack; a fixture entry over 100 characters (tar long names); the path guard on and off, measured from `adapter_dir` / `node_dir`, at 259 and 260 characters; Node and adapter tree digests by the one rule | `agent/tests/runtime_store.rs` with fixture bundles built in the test | Rust source → full regression; `runtime/**` → real-host runtime lane |
| §9.6 regression with a bundle-sourced entry | same file | same |
| Builder + self-check against a local file server (test-support); once against the real hosts with the ACP smoke | agent test; real-host runtime lane runs the bin | full regression + real-host runtime lane |
| Release marker: a folder with `engram-release.toml` → release anchors, no download — also inside a checkout, under `target/debug/<folder>/` and with plugins or `runtime/` missing; `target/debug` and `deps/` exes (no marker) → checkout; the tests' launched daemon stays a checkout run; an exe outside cargo output without the marker → damaged release: built-ins `Failed` with the reinstall reason, no download | `data_dir.rs` / `runtime_wiring.rs` tests; `runtime_status.rs` | full regression |
| Script lists ↔ code: literal `$ExpectedRuntimeFiles` against the locks; the marker written and in the top-level list; tripwire on `runtime/`; stage order | `data_dir.rs` script-reading tests | full regression |
| Usage: manifest usage modes; the admitted set (an untrusted declaring row gets no flag, no cell, no expansion); a passive-only harness never probed and ⟳ answering its held value; state.json reader (v0.4.0 flags, bare `{"type":"usage"}`, new shape); selection from slots; daemon expansion; the echo equal to the sent selection (ignored ids kept); frames grouped by selection; a passive `_meta` of an active-only harness not applied; mismatch resend and shrink deferral on selection containment (`usage_interest.rs`); patch semantics of `--show` / `--hide`, toggles and aliases, mixed arguments and a contradictory id, through the CLI in the documented JSON-array form; bus and wire through one lookup; wire goldens and bindings; UsageSlot / commands / store (vitest); the gate | plugin-host, daemon, shell `lib_unit` / `layout_*`, protocol, frontend | frontend → full regression + GUI |
| Live usage and chat | `acp_chat_live` `claude_` / `codex_`, `usage_probe_smoke` | claude · codex lanes (run by name; T-172 item 20) |

GUI scenes (dark, release build, qa-verify recipe; `runtime.toml` sets `https_proxy` to a dead loopback port before the first start, so any download would fail):
- **R1 package**: `build-release.ps1 -OutDir`, `Compress-Archive`, `Expand-Archive` into a folder outside the checkout (the CI shape); `runtime/` holds the four files and `engram-release.toml` is at the top; the tripwire passed.
- **R2 first start, clean data**: Node and both adapters reach `Ready` under `<install>\data\runtime\`; the daemon log has the "from bundle" lines and no "install started"; first-copy time recorded.
- **R3 acceptance**: a claude and a codex chat agent each answer a turn (one created during the copy shows Preparing, then opens); a usage slot shows claude and codex 5h/weekly and per-turn tokens as before (AC5); a harness turned off stays off after an app restart.
- **R4 damaged / missing**: one byte of an adapter archive changed, fresh data → that agent's failure panel names the damaged install and "reinstall", `runtime.status` agrees, no download line; the same with `runtime/` deleted.
- **R5 second start**: nothing copied.
- **R6 v0.4.0 screen**: a `state.json` with `{"type":"usage","show_codex":false}` restores as claude only.
- Checkout run: a dev daemon on a fresh data folder still downloads (unchanged).

## 12. Implementation units (each lands green; sequential)

| Unit | Content | Files (main) |
|---|---|---|
| U0 records | the two ADRs of §9, before any code | `docs/decisions/` |
| U1 usage list | §7 whole: manifest usage key (+ the built-in `plugin.toml`), probers for declaring harnesses, protocol 14, selection and expansion, `subscribed`, one lookup for wire and bus, shell shape + reader, selection reconciliation in `usage_interest.rs`, patch commands, frontend, LLM surface + help text, gate entries | plugin-host `manifest.rs`, `plugins/builtin-agent-harnesses/plugin.toml`, protocol, daemon `harnesses.rs` / `connection_core.rs` / `usage_service/` / `agent_conn.rs` / `lib.rs` where touched, agent `commands.rs` / `backend/{mod,native}.rs`, `src-tauri/src/{layout,state,daemon_client,commands}` (incl. `daemon_client/usage_interest.rs`, `layout/commands.rs`, `layout/apply.rs` `set_usage_slot*`), daemon `usage_service/book.rs` (passive cells) and `usage_service/watch.rs` (grouping), plugin-host `agent_impl.rs` (passive gate), the CLI test, `src/`, `prompts/engram-help.md`, `scripts/harness-word-gate.{mjs,txt}` |
| U2 store source + builder (inert) | `runtime/bundle.rs`, the store's local source and its checks, the path guard, the demand's download flag (every producer keeps "may download" — nothing is bundled-only yet), the `runtime-bundle` bin and self-check, tests | agent `runtime/{bundle,store,demand,layout}.rs`, `src/bin/runtime_bundle.rs`, `Cargo.toml`, `tests/runtime_store.rs` + a builder test; the demand constructors in plugin-host `demand.rs` and daemon `runtime_wiring.rs` (fixtures) |
| U3 release activation + packaging | the checkout predicate and release anchors, plugin-host marking of bundled-only demands, `build-release.ps1` stages / list / tripwire, notices, `ci.yml` (push check + cache, release job), layout tests, scenes R1–R6 — activation and the packager land together, so no commit yields a release whose built-ins fail on clean data | daemon `data_dir.rs`, `runtime_wiring.rs`, plugin-host `demand.rs` / `registry.rs`, `scripts/*`, `scripts/licenses/*`, `.github/workflows/ci.yml` |
| U4 docs | §9 minus U0, parent item status line, `docs/tracking.md` | `docs/**` |

## 13. Decisions and forks

### 「구현 안 하고 물음」
- **A1** Licensing — for you to decide or check (we draw no legal conclusion): may the release carry `@anthropic-ai/claude-agent-sdk`, whose package licence field reads `SEE LICENSE IN README.md` and whose README points at Anthropic's Commercial Terms? (a) bundle it as ADR-0472 decided (this TRD's body); (b) do not bundle the claude adapter — it keeps the first-need download in releases, which needs an explicit amendment of ADR-0472 decision 4, makes the claude adapter a download demand (§5.2), leaves the builder and `$ExpectedRuntimeFiles` with codex-acp only, and changes R2/R4 (claude needs the network on first start; the dead-proxy proof covers Node and codex only). Seen in peers: Zed installs the adapter from npm at first use (`agent_server_store.rs`); AionUi keeps it in a per-user managed folder — whether its installer carries it was not found.
- **A2** Release size: zip 8.5 MB → about 59 MB (Node archive 37.8 MB + adapters 12.8 MB); the unpacked folder +51 MB, the data folder +193 MB after the first copy. ★ accept — AionUi and Qwen Code Desktop ship Node in their installers.
- **A3** Usage slot list form (persisted, costly after a tag): ★ hidden ids — a harness that starts reporting usage appears in existing slots, as v0.4.0's "missing flag = on" did; VS Code keeps hidden status-bar entries as a hidden list (`workbench.statusbar.hidden`, `statusbarModel.ts`) · or shown ids as the parent §3.4 wrote (a new harness stays off until turned on; a new slot's "all shown" start then needs the admitted list in the shell, a daemon query at slot creation).
- **A4** Which harnesses the usage slot offers: ★ those whose manifest declares usage (active probe and/or passive ACP `_meta`) among the harnesses the registry accepts, fixed per daemon run and flagged in `harness.list` (VS Code extensions declare their contributions statically in `package.json` `contributes`, so the host shows them before activation) · or those whose loaded module answers a usage probe (changes after module load, needs a push to the shell, and is subject to the 4-call limit).
- **A5** Path-length guard: ★ with `LongPathsEnabled` off and store root + deepest bundled path over 259, the copy fails naming the remedy (move Engram to a shorter folder), as ADR-0134 decision 4's data-folder failure names its remedy · or no guard, leaving an unverified failure mode (§10).

### 「종결 보고에서 물음」
- **B1** Checkout runs keep downloading the built-ins (§6 option a; VS Code built-in extensions precedent).
- **B2** `usageSlot.toggleClaude` / `toggleCodex` and `--show_claude` / `--show_codex` stay as aliases that apply the same one-harness patch as the new forms (mixed with list arguments allowed, a contradictory id refused), as this repo kept `agentlist.createCodex` and the other legacy command ids permanently (`harness-word-gate.txt`, reason `legacy-command-id`); help text shows only the new forms.
- **B3** A QA run with `LongPathsEnabled` off needs you to turn the HKLM value off for one run; without it the case stays unverified behind the A5 guard.
- **B4** Third-party harnesses get no usage-page link: the opener allow list (`usage-links.json`) is fixed per build; the alternative is a manifest URL opened after a confirmation, as VS Code asks before opening a link to a domain outside `workbench.trustedDomains`.

### 「메인이 정함」
- **C1** Bundle form: Node = the pinned official archive as is; each adapter = one tar.gz of its build-time install minus the marker; `bundle.toml` manifest.
- **C2** Places and names: `<install>/runtime/`, `bundle.toml`, `adapters/<plugin>/<adapter>-<12 hex>.tar.gz`.
- **C3** Release identified positively by the marker `engram-release.toml` that `build-release.ps1` writes, wherever the exe sits; checkout = an exe inside cargo output without the marker; an unmarked exe outside cargo output = damaged release (built-ins fail with the reinstall message, no download); release and damaged release share one anchor for plugins, host lock and bundle (Main's decisions).
- **C4** Release runs: Node and the built-in plugin's adapters bundled-only; third-party adapters and checkout runs download.
- **C5** Damaged or missing bundle → `Failed` naming the fix, no download (ADR-0472 decision 4; VS Code corrupt-install precedent).
- **C6** The copy verifies a staged private copy, checks every marker field against this run before unpacking, checks counts and bytes after, and writes the marker itself.
- **C7** The copy runs in the existing prefetch; no new GC trigger, thread, lock or wire state.
- **C8** Builder = agent-crate bin `runtime-bundle`, bundling every adapter the built-in plugin lock names; built and run by `build-release.ps1` with its own `--bin`, never shipped.
- **C9** Self-check without network, installer or CLI (failing fetcher and installer, digests, `node --version`, `node --check`); the ACP smoke stays in the local real-host lane and release QA.
- **C10** Push CI runs builder + self-check with the bundle output cached on every input that can change it (locks, npm pairs, `Cargo.lock`, toolchain, the sources of the builder's workspace dependency graph from `cargo metadata`, runner platform); the release job builds cold; script order builder → notices → plugin module → binaries.
- **C11** `$ExpectedRuntimeFiles` literal, checked against the locks by a test.
- **C12** Notices: cargo-about over the guest crate for `wasm32-wasip2`, Node's `LICENSE`, the adapter trees under the same accepted list.
- **C13** Usage wire internals: `Only` / `AllExcept` selection with ids folded by the shell, unknown ids ignored in expansion and kept in the echo, the echo = the held selection, frames grouped by selection, the passive gate in `PluginHarness::usage_from_meta`, selection containment for the shrink rule, passive-only cells, one admitted-set lookup for wire and bus, protocol 14; `STATE_VERSION` stays 1; the `v040-reader` gate reason.
- **C14** Units sequential, ADRs (U0) before code, activation together with packaging (U3).

## 14. Risks

- `unpack`'s refusal rules (ASCII names, portable segments) may refuse a file inside an npm package; the builder's self-check finds it before a release; the fix is a reviewed rule change, not a bypass.
- First copy writes about 12.7k files; an antivirus scan can make it take tens of seconds — the Preparing row covers it; R2 records the time.
- A release needs nodejs.org and registry.npmjs.org at tag time (the release job builds cold).
- The bundle doubles the runtime bytes on disk (archives in the install, unpacked copy in `data\`).
- A Node or adapter bump is an app release — already true since the host lock ships with the app (ADR-0472 Rationale).
- The one remaining download path for a release: a release copied into a cargo output folder with its `engram-release.toml` removed reads as a checkout run (host lock from `find_install_root`, downloads). The tripwire and R1 keep the marker in every built release.
- The A5 guard may refuse a path Node would have handled (Node and the adapters are not measured past 260 with long paths off).
- Two daemon versions on one data folder (T-84) are outside the GC rule; a portable release normally has its own `data\`.
- Fork A1 = b changes the source policy, the builder list, the scenes and an accepted ADR decision; U2 is unaffected, U3 is.

## 15. Review record

- 2026-12-13 · full (Claude lead; cross-family Codex, high) · 5 rounds (cap) · Claude lead PASS at round 4 (v4); Codex FIX at round 5 (v5) — held for the user: the release/checkout identification class repeated in every Codex round (round 5: an incomplete extraction inside a cargo output folder still reads as a checkout run and may download; a developer build in a redirected cargo target folder would read as a damaged release) · reviewed v5 (uncommitted)
