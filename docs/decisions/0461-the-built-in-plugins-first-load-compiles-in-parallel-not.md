# ADR-0461: The built-in plugin's first load compiles in parallel, not from a precompiled module

- Status: Accepted (2026-12-07, basis: user decision 「ㅇㅇ 미리굽기는 빼」 on the measured options; cold-load benchmark)
- Related: ADR-0439, ADR-0441, ADR-0458

## Context
ADR-0458 measured the built-in harness module's release cold load at 3.43 s (warm 36 ms) and left open that this is longer than the 2 s `LOADING_WAIT` (ADR-0441): an agent spawn or settings query in the first seconds after the module's first load on a machine fails "still loading". The load runs on the daemon's own plugin-load thread, so nothing freezes; only that lookup fails.

A cold load happens on a machine's first run, and again only when the `harnesses.wasm` bytes, the wasmtime version or the engine config change. wasmtime's cache key does not include the daemon exe (measured: an entry written by one binary was hit by two others).

A benchmark on an i7-10700 (8 cores / 16 threads, medians of 5, the real `engram-dashboard-plugin-host` host) split the cold time: Cranelift compile ≈ 98 %, everything else (cache read, linker, instantiate, first guest call, icons) tens of ms. wasmtime 51 was built with `default-features = false` and without its `parallel-compilation` feature, so the module's 2087 functions compiled one at a time. Fuel and epoch instrumentation (ADR-0439) add about 1.6× to compile time. Per MB of code the module compiles like other hosts' modules (0.27 s/MB against 0.16–0.30 s/MB for a Zed extension, a Spin component and an Extism plugin under wasmtime's default config).

## Decision
1. plugin-host enables wasmtime's `parallel-compilation` feature. Measured full load: 594 ms uncached, 811 ms on the first run (cache write included), warm unchanged.
2. The built-in guest keeps cargo's default release profile (opt-level 3).
3. `LOADING_WAIT` stays 2 s. Fuel and epoch stay.
4. No precompiled module is shipped; the daemon keeps compiling `harnesses.wasm` at load with the cache under `<data>/cache/wasm/`.

## Rejected alternatives
- Precompile at build time (`Engine::precompile_component` → `.cwasm`, `Component::deserialize` at load, fall back to compiling on a mismatch) — measured 5 ms load, but needs one artifact per OS and CPU baseline, an `unsafe` deserialize that trusts the bytes, a 7.3 MB file in the release and a fallback path; decision 1 already brings the load under the wait. Of the projects surveyed (Zed, Spin, Extism, Lapce) none ships precompiled bundled modules by default; Spin has it behind an opt-in `unsafe-aot-compilation` feature. (measured; rejected directly by the user)
- Raise `LOADING_WAIT` above the cold load — hides the cause and makes every early spawn wait longer. (measured: the cause is serial compile)
- Winch baseline compiler — 94 ms compile with parallel, but guest speed under `CALL_CAP`, trap behaviour with fuel and epoch, and non-x64 support were not verified (only compile was measured). (measured, partly)
- Drop fuel or epoch — they are ADR-0439's runaway caps. (code)
- `cranelift_opt_level(None)` — −9 % once compile is parallel, slower guest code. (measured)
- A size-optimised guest profile (opt-level "s", codegen-units 1, strip) — module 2.19 → 1.41 MB and compile ≈ 0.58 → 0.33 s, but every guest call burns about 40 % more fuel and time (claude settings-folder-load-set 446M → 640M fuel, 0.6 → 0.7–0.8 s): a one-time 0.25 s traded for a cost on every call, while decision 1 alone already meets the wait. `lto` would not apply anyway — cargo runs no LTO on a crate that also builds an rlib (the guest is cdylib + rlib). (measured)

## Rationale
The benchmark above (worker report 2026-12-07; raw timings kept outside the repo). QA re-measured the committed change with a release build of the real host: cold load median 892 ms (5 runs, empty cache each), warm 51 ms; with `RAYON_NUM_THREADS=1` the cold load was 4.5 s. Builds: `cargo build -p engram-dashboard-daemon` and `node scripts/build-plugins.mjs` pass with the change.

## Consequences / invariants
- `parallel-compilation` must stay on while `LOADING_WAIT` is 2 s — written at both places (plugin-host `Cargo.toml`, `LOADING_WAIT` in agent `harness_lookup.rs`). Dropping it brings back the 3.4 s cold load.
- wasmtime compiles through rayon's global pool in every process that compiles a module (the daemon at start; tests). `HostEngine::new` starts that pool itself, once per process; if the OS cannot start its threads, the engine falls back to serial compile with a warning instead of rayon's panic, which would abort the daemon (thread-start failure is a value here, as in the plugin-load workers). New lockfile entries: rayon, rayon-core, crossbeam-deque, crossbeam-epoch; rayon is also a direct plugin-host dependency.
- Third-party plugins (not loaded today, `Trust::BuiltinOnly`) get the same parallel compile when they are.
- The debug cold load (~44 s, ADR-0458) was not re-measured.
