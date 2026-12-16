# ADR-0469: The runtime store installs pinned Node and adapters offline from tarballs it verified

- Status: Accepted (2026-12-07, basis: S52.4 plan revision 7 after a full TRD review (Claude lead + Codex), accepted by the user at the rework cap with 「고치고 바로 시작 (권장)」; the override and proxy defaults are still to be confirmed by the user) · partly replaced by ADR-0472 (the daemon downloads Node and the pinned adapters) · partly replaced by ADR-0473 (Store layout) · partly replaced by ADR-0516 (the WMI-launched dev daemons download consequence)
- Related: ADR-0264, ADR-0437, ADR-0439, ADR-0449, ADR-0452, ADR-0453 · Amended by ADR-0472 (the daemon downloads Node and the pinned adapters) · Amended by ADR-0473 (Store layout) · Amended by ADR-0516 (the WMI-launched dev daemons download consequence)

## Context
S52.5 runs the claude and codex ACP adapters on a Node the app manages (PRD D1: the daemon downloads Node and the pinned adapters; the adapters run the user's installed CLI). S52.4 builds the store that downloads, verifies and installs them, with no UI. The parent TRD said "install with `npm ci --ignore-scripts`". Three TRD review rounds in a row then found a new way for npm to resolve or fetch outside the pinned set (lock entries, then `package.json`, then version satisfaction and missing bundled children), and a fourth found that npm can run `git ls-remote` for hosted-git shorthand even with `--offline`.

Constraints from the code: the agent crate must not pull tokio (gate 7, ADR-0439); the release daemon is launched through WMI and inherits no environment (`src-tauri/src/discovery/mod.rs`); the daemon has no settings store (settings live in the shell); `npm ci --ignore-scripts` alone also installs the bundled CLI binaries (416 MB claude SDK CLI, 549 MB codex binary on Windows).

## Decision
1. **Pins.** A host lock `<install>/runtime.lock.toml` pins the Node version, its https base URL and, per platform key, the archive file, its SHA-256 and the `node`/`npm_cli` paths inside it. The plugin lock `<plugin>/runtime.lock.toml` names the registry and, per adapter, the folder holding `package.json` + `package-lock.json` (lockfileVersion 3), the `bin` and `omit_optional`. Both are `deny_unknown_fields`; `http` URLs are accepted only under the agent crate's `test-support` feature.
2. **npm never goes online.** For each adapter install the store validates the staged `package.json` and lock (registry tarballs with sha512 only; git, file, link, directory and foreign-origin entries refused), downloads every needed tarball with its own Rust downloader and checks its sha512, seeds a fresh per-install npm cache from those files, and runs `npm ci --offline --ignore-scripts`. Both npm phases get `--allow-git/remote/directory=none` (install also `--allow-file=none`, cache add `--allow-file=root`), `--replace-registry-host=always`, a git path that does not exist, empty user and global npmrc, an env allow-list without proxy or `npm_config_*` variables, and `--registry` pointing at a loopback tripwire listener whose any accepted connection fails the install.
3. **`--omit=optional`** when `omit_optional` is true (the default): the adapters run the user's CLI, so the bundled CLI packages are not installed.
4. **HTTP client** = `ureq ~3.6` with default features off, `rustls-no-provider` + `platform-verifier`, rustls with the ring provider handed to ureq (no process-global default), the OS trust store. Redirects are followed by our code, at most 5 hops, each hop https and on the expected origin (host + effective port).
5. **Store layout** `<data>/runtime/`: `node/<version>/`, `<plugin id>/<adapter key>/<12 hex of the lockfile SHA-256>/`, `.tmp/` for staging and deletes; a folder is ready only with a matching `.engram-ready.json`. GC fails closed (nothing is deleted unless the plugin scan and every lock read were complete).
6. **Override input** = `[runtime] override_dir` in `<data>/daemon/config/runtime.toml`, holding a copy of a store with the same layout and markers (default of fork U1). Proxy settings for the downloader go in the same file (`https_proxy`, `no_proxy`) and win over env vars (default of fork U3).
7. **No `AgentStatus::Preparing` in S52.4.** The whole "agent waits for its runtime" flow moves to S52.5. S52.4 ships the state as data only: `runtime.status` and a coalesced `RuntimeChanged { snapshot }` broadcast (one protocol bump). A T-164 background-work producer (ADR-0452) reads that same data later.

## Rejected alternatives
- `npm ci` with registry access, hardened one finding at a time — each review round found another path outside the pinned set. (review)
- `reqwest::blocking` — runs a tokio runtime inside, which gate 7 forbids in the agent crate. (code)
- ureq's default `rustls` feature — in 3.6.0 it implies the aws-lc-rs provider (a C/cmake build) and `webpki-roots`. (code)
- `webpki-roots` as the trust store — licensed `CDLA-Permissive-2.0`, not in the licence gate's accepted list. (code)
- Installing without `--omit=optional` — brings the bundled CLIs (416 MB + 549 MB on Windows) the adapters do not use. (measured)
- An env var for the override folder — the release daemon is launched through WMI and gets no environment. (code)
- A daemon setting for the override — the daemon has no settings store. (code)
- An override pointing at a manually installed Node and adapters (the TRD's route) — the store could not verify what it runs; only a copied store with matching markers is used. (weak; asked as fork U1)
- A marker folder `<data>/runtime-override/` instead of a path in `runtime.toml` — moves data instead of a pointer. (weak; asked as fork U1)
- Reading the Windows system proxy for the downloader — not measured; PAC scripts are not covered by ureq's `win-system-proxy` (unverified). (weak; asked as fork U3)
- `AgentStatus::Preparing` in S52.4 — both reviewers found lifecycle gaps that only the ACP bridge (S52.5) can settle; keeping it here meant two protocol bumps. (review)

## Rationale
Measured in a scratchpad with Node 24.22.3 / npm 11.19.1: the offline install with the flags above installs both adapter locks (claude 107 packages, 70 MB; codex 24 packages, 18 MB) and fails closed with one tarball missing from the cache. `cargo tree` in throwaway crates: ureq + platform verifier + ring, zip, tar and flate2 pull 0 tokio / mio / futures-util crates; the Windows tree has only accepted licences. The TRD review (full, six rounds) is recorded in the S52.4 plan §8–§9. Not yet re-measured: the npm that Node 24.23.0 ships (11.21.3), `--replace-registry-host=always` with a non-npmjs registry, and the workspace's feature-unified tree — S52.4 chunks 2 and 3 do.

## Consequences / invariants
- Only the Rust downloader goes online; npm must keep making zero requests (the tripwire and the per-install cache are the guard). Any new npm flag or phase must keep the four layers: lock validation, npm's allow-* flags, the missing git, the tripwire.
- The ureq minor is pinned (`~3.6`); every bump re-runs gate 7 and the licence gate, because a minor changed the default provider before.
- New third-party crates in the agent crate: ureq, rustls, ring, rustls-platform-verifier, zip, tar, flate2.
- WMI-launched dev daemons download about 120 MB once per data folder after S52.4 lands.
- The release packager ships no runtime locks until S52.6; until then the store reports `Unavailable` quietly and GC does nothing.
- Chunk 7 of S52.4 amends this record with what coding settled.
