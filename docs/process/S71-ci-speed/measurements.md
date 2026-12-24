# S71 — measurements (2026-12-24)

What the choices of ADR-0544 rest on. Measured at `adc2520c`, before the change.

## Method

- **Runner numbers** = the logs of runs 51079070491 (warm cache) and 51376367351 (no cache found), windows-latest, 4 CPUs.
- **Local numbers** = an i7-10700 pinned to 4 logical CPUs, 4 cargo jobs, 4 test threads, `CARGO_INCREMENTAL=0`, a separate worktree and target folders. A cold `cargo test --workspace --no-run` took 921 s there on a quiet machine and 1,138 s on the runner, so ratios carry over better than seconds.
- **Warm** = dependencies built, every workspace crate built again — what rust-cache gives.
- Another session built on the machine for part of the night. CPU load was logged; the numbers below are from quiet runs unless marked. CPU-s = the CPU time of the whole process tree.

## Where the time went (runner)

| Part of the old Rust job | Warm | No cache |
|---|---|---|
| `cargo test --workspace`: compile · tests | 13.1 · 13.2 min | 19.0 · 18.2 min |
| Five shell `--test` steps: compile · tests | 5.7 · 0.2 min | 7.5 · 0.2 min |
| `-p engram-dashboard-plugin-host`: compile · tests | 1.6 · 6.2 min | 3.2 · 9.6 min |
| Whole job | 58.5 min | 85.8 min |

- Every test of the per-crate steps also ran in the workspace step, except the 7 snap-overlay tests and the 123 tests of the built-in plugin. The steps differed in the features of the dependencies only.
- Successful runs took 19–42 min before the wasm plugin tests landed on 2026-12-22 and 58–85 min after.
- One Rust cache was 2.1–3.6 GB and the repository held 12.2 GB; GitHub's default limit is 10 GB. Eviction is the likely reason for the run without a cache (not proven).

## Build and test settings (local)

| Change | Before → after | Cost |
|---|---|---|
| Wasm crates at `opt-level = 2` | cold load of the built-in module 21.9 s → 2.2–3.9 s · `builtin.rs` 336 → 33 / 40 s · `adapter.rs` 75 / 79 → 14 / 16 s · `registry.rs` 29 / 31 → 13 / 14 s · `roundtrip_smoke` 84 → 9 s · `control_agent` 25 → 12 s | cold build +142 s together with the next row, warm none |
| Hash and archive crates at `opt-level = 3` | `runtime_store.rs` 94 → 47 / 45 s | in the row above |
| `debug = "line-tables-only"` | cold 921 → 663 s (3,460 → 2,511 CPU-s) · warm 562 → 344 / 359 s · target folder 30.6 → 12.5 GB | none found |
| `debug = 0` | cold 583 / 579 s · warm 280 s · target folder 7.5 GB | backtraces without lines and with wrong function names |
| `rust-lld`, with `debug = 0` | cold 583 → 565 s; compile time of the workspace crates 8–11 % less | the release links with link.exe |
| One module cache for all tests of a process (test code only) | `builtin.rs` 336 → 47 / 55 s · `adapter.rs` 14 / 18 s · `registry.rs` 21 / 22 s (under load) | none; not adopted |

- 16 of the 17 tests of `builtin.rs` load the module without a cache; almost all of its time was compiling wasm.
- `rust-lld` links the shell with its manifest: `lib_unit` (2,146 tests) and the bin's test harness start.
- Slow for other reasons: `ws_e2e` case09 56 s (a 200,000-line flood) and case03 16 s (an auth timeout) · `iroh_link` 30 s · `runtime_status` 26 s.

## Each crate by itself (local, wasm crates optimized, `debug = 0`)

| Crates | Cold build | Warm build | Tests |
|---|---|---|---|
| shell; with the snap-overlay check and `cargo build` | 562 s; 770 s | 141 s; 239 s | 7 s |
| daemon | 461 s | 129 s | 139 s |
| plugin-host | 309 s | 38 s | 56 s |
| transport, its four feature sets | 153 s | 28 s | 43 s |
| the other ten, with the snap-overlay tests | 307 s | 179 s | 190 s |

- The daemon had never been tested with its own features; all its tests pass.
- wasmtime is built for the daemon, the plugin host and the shell's tests (through the daemon); iroh for the daemon, the shell and transport's `--all-features`; tauri for the shell only.
- The first cargo call after a fresh build compiles the shell crate once more (a generated file in its `OUT_DIR` looks newer than the build).
- Two daemon tests walk up from their exe to the repository, so the target folder must be inside it.

## What a cheaper check would miss (each broken once in a copy)

| Break | Caught by | Not caught by |
|---|---|---|
| A crate uses a dependency feature it does not declare | `cargo check -p <crate> --tests` | `cargo check --workspace --tests` |
| Only the run-time answer differs (`serde_json/float_roundtrip`) | `cargo test -p <crate>` | `cargo check -p <crate> --tests`, the merged test run |
| Production code calls a `test-support` item | `cargo build`, `cargo check --workspace` | `cargo check --workspace --tests` |
| A socket suite's file-level `cfg` turns false | `--list` (0 tests) | `cargo check --all-features --tests` |
| An adapter needs the test harness | `cargo check --features ws` | `--all-features --tests` |
| A broken guest module | `build-plugins`, the guest build | `cargo check --workspace --tests` |

## Not measured

- Times of the four jobs on a runner, the size of their caches and how long saving and restoring takes.
- `opt-level` for all dependencies (`"*"`): the lists above were enough.
