# Deleting what the last build did not use from a Cargo target directory (2026-12-24)

Evidence labels: [src] = read in the source at the commit below; [exp] = measured in this session; [unverified] = not checked.

## 0. Facts in the brief that no longer hold

- `engram-dashboard-wt1/target` is now 0.44 GB / 35 files with no `debug/` [exp]. The size measurement was therefore made read-only on `engram-dashboard-wt4/target` (105 GB, 56,605 files).
- The installed Cargo is 1.100.0 (3acc79c0c). It uses a NEW directory layout by default. There is no `deps/` and no `.fingerprint/` in a target written only by it; wt4 is one [exp]. The brief's `debug/deps` numbers describe the old layout.
- `--build-plan` no longer exists (`unexpected argument`) [exp].
- There is no `target/` in wt5 at present [exp].

Sources: cargo `3acc79c0c841844675bc53a605922dbfc441e750` (the tag `1.100.0` does not exist on rust-lang/cargo, so the commit from `cargo -vV` was fetched); cargo-sweep `bf8df73` and installed 0.8.0; cargo-clean-all `ead5a20`; rust-cache `df37377`; cargo-storage `d2df25d`.

## 1. Layout and hashes

[src] `src/compiler/layout.rs` header, `src/workspace/features.rs:847` (`build_dir_new_layout = !is_new_build_dir_layout_opt_out()`; opt-out env `__CARGO_TEMPORARY_BUILD_DIR_NEW_LAYOUT_OPT_OUT=1`, commented as temporary).

    target/<profile>/build/<pkg>/<16-hex unit hash>/
        fingerprint/   hash file, .json, dep-*, output-*, invoked.timestamp
        out/           rlib rmeta exe pdb d   (for a build-script RUN unit: OUT_DIR)
        run/           only build-script run units
    target/<profile>/incremental/<crate>-<base36>/s-<time>-<rand>-<svh>/ + s-<time>-<rand>.lock
    target/<profile>/<name>.exe .pdb .rlib ...   "uplifted" hard links of out/ files

One unit = one directory. Deleting a unit is deleting one directory, so the old four-way match (deps, .fingerprint, build, name hash) is not needed.

- Directory hash (`unit_id`) covers features, profile, mode, rustc version, package id (with version), dependency hashes AND RUSTFLAGS. `-C metadata` (`c_metadata`) covers the same without RUSTFLAGS [src compilation_files.rs, compute_metadata; table in fingerprint/mod.rs].
- Editing source does not change the hash; the same directory is overwritten. Growth comes from new feature sets, profiles, versions, toolchains, flags, and check/test/build modes [src].
- The incremental folder name does not contain the unit hash. rustc receives only `-C incremental=<profile>/incremental` and `-C metadata` [src compiler/mod.rs:1490,1994]. Variants that differ only in RUSTFLAGS share one folder [exp: 3 feature/flag variants of util, 2 lib folders].
- Mapping that worked: folder crate name = unit target name, and the session `.lock` file mtime lies between the unit's `invoked.timestamp` and its fingerprint hash file mtime. Example: 07.868 <= 07.933 <= 08.084. On wt4 all 241 folders got an owner; 34 got more than one candidate (kept if any candidate is kept) [exp].
- An incremental folder is never part of freshness: removing `incremental/` completely left 9/9 units fresh [exp]. A wrong guess costs speed on the next edit, not a rebuild.

## 2. How to learn what a build used

| Source | Fresh units listed? | Stable? | Result |
|---|---|---|---|
| `--message-format=json-render-diagnostics` | yes, `"fresh":true` | yes | lists rlib, rmeta, exe, dll, pdb, build-script exe; `build-script-executed` gives out_dir. All paths carry the unit directory EXCEPT uplifted outputs (`debug/app.exe`), which need the hard link [exp] |
| `CARGO_LOG=cargo::compiler::fingerprint=debug` | yes, `fingerprint at: <dir>` | works on stable, internal log text | exact directory of every unit, but noisy stderr (61 lines for 11 units) [exp] |
| fingerprint JSON `deps` | n/a, read offline | internal format | each dep holds the dep's fingerprint hash; that value (little-endian hex) is the content of the dep's hash file, so the dependency tree can be walked on disk [exp] |
| `--unit-graph`, `-Zmtime-on-use` | - | nightly only, refused on stable [exp] | not usable |
| `invoked.timestamp`, mtimes | no | - | written only when a unit compiles. Three fully fresh builds changed no file except the uplifted `.d` files [exp] |
| NTFS access time | - | - | `fsutil`: DisableLastAccess = 1 on this machine, so not updated [exp] |

Uplift: on every build, fresh or not, Cargo re-links the uplifted files to the variant just built (`link_targets` [src compiler/mod.rs:675]; seen [exp]). So a record must be resolved to unit directories IMMEDIATELY after the build. My first prototype resolved at clean time; after another variant had been built the same record matched the wrong `app` unit (keep = 28 instead of 27).

Offline walk against the JSON record: from the 4 uplifted files the walk gave 22 units, exactly the app + release records; 0 unresolved. On wt4: 23 uplifted roots, 1,461 of 2,753 units reached, 0 unresolved [exp]. Limit: binaries that integration tests run are not in `deps` ("Bin dependencies are not included" [src]), and test executables are not uplifted.

## 3. Proof in the scratch workspace

Workspace: app (rlib+cdylib+staticlib+bin+integration test), util (build script, feature), mac (proc macro), itoa, memchr, anyhow. Leftovers A: old layout build, `--features extra` build / test / release, `check --workspace`, two RUSTFLAGS variants. Then B = `build -p app`, `test --workspace --no-run`, `build --release -p app`, recorded.

    before: keep 27 units; remove 48 units, 16 incremental, 6 old-layout entries, 8 uplifted files
    LOCKED 6 / PLAN keep=27 remove=78 / RENAMED in 1009 ms / UNLOCKED
    after:  build -p app                9/9 fresh   (6 packages "Fresh" with -v, 0 Compiling)
            test --workspace --no-run  14/14 fresh  (same)
            build --release -p app      9/9 fresh   (same)
    second pass: units 0, incremental 0, old layout 0, uplifted 0

(The counts are compiler-artifact messages; the build-script run units come on top: 11, 16, 11.)

Other results [exp]:
- Uplifted files are hard links. Space is freed only if both names go. Delete an uplifted file only when it is a link to a removed unit. Deleted ones are re-linked by the next build (9/9 fresh, app.exe back).
- After an edit in util, a rebuild wrote a new session into the same kept incremental folders (8 before, 8 after).
- If RUSTFLAGS variants were built, the shared incremental folder belongs to the last writer and can be removed with it.

## 4. Existing tools

- cargo-sweep: finds units through `.fingerprint` directories only, and hashes at the end of names [src fingerprint.rs]. On the new layout it finds nothing: `sweep --time 0 --dry-run` -> "Would clean: nothing" [exp]. `--time` and `--file` use `accessed()`, which this machine does not update; `--stamp` only writes a time that `--file` compares with access times. It skips `incremental`. README: no maintainer, no handover. Reusable idea: decide by unit, not by file.
- cargo-clean-all: deletes whole target directories by age/size [src main.rs, README]. Not reusable.
- cargo-storage (named by cargo-sweep's README): lists and cleans whole target directories (default older than 30 d and at least 100 MB) [README]. Not reusable.
- rust-cache: keeps by package NAME and removes incremental; knows both layouts in `rmExcept` but does not look at the hash level, so all variants of a kept package stay [src cleanup.ts]. Not enough here.

## 5. Build in progress

[src layout.rs, Layout::new] A build holds, per profile directory: `.cargo-build-lock` exclusive, `.cargo-lock` shared (against older Cargo), `.cargo-artifact-lock` exclusive when it uplifts. Windows: LockFileEx through std File::try_lock.
PowerShell can test and take the lock without waiting: open with share ReadWrite,Delete, then `FileStream.Lock(0, [long]::MaxValue)`; it throws at once if held [exp].

    cleaner during a build:       BUSY ...\debug\.cargo-build-lock, exit 3; the build finished normally
    cargo while cleaner holds it: "Blocking waiting for file lock on build directory", then finished normally

A test-and-release check is racy; hold the locks from planning until the renames are done. Delete after unlocking, from a trash folder in the same target/.

The lock is NOT held while `cargo run` / `cargo test` runs the program: the cleaner got all locks while `cargo run` was running [exp]. A unit directory was even renamed while its exe was running; only the later delete failed ("access denied") [exp]. So running executables need their own check (Win32_Process ExecutablePath under this target/) [check itself not tested].

## 6. Costs (wt4, 105 GB, 56,605 files, 10,056 directories; read-only) [exp]

| Step | first run | second run |
|---|---|---|
| list names | 4.7 s | 2.2 s |
| stat every file | 15.5 s | 4.0 s |
| full plan (2,753 units, 241 incremental folders, tree walk) | 4.2 s | - |

Listing wt1/target (35 files): 11 ms. Sizes: debug/build 69 GB, debug/incremental 29 GB (du). wt4's .rustc_info/CACHEDIR.TAG date from 2026-12-23 19:50 and its debug folder was last written 22:05. Time to delete tens of GB: [unverified].

## 7. Builds typed directly as cargo

They leave no record. Tested rule: every unit whose `invoked.timestamp` is later than the previous cleaning, plus its dependency tree, is kept for this cleaning.

    unprotected plan: remove 20 units, 10 incremental, 8 uplifted; protected plan: remove 0
    after the protected cleaning: extra build 9/9, extra check 4/4, RUSTFLAGS build 9/9 fresh
    next cleaning without protection: removed; the recorded kinds 9/9, 14/14, 9/9 fresh; the direct variant 4/9

Gap: a direct build in which every top-level unit was already fresh leaves no trace, so it is not protected.

## 8. Project points that affect the design (read in wt5)

- "The test build" is not one command. `.claude/skill-bindings/qa.md` tests crate by crate (`cargo test -p <crate>`, some with `--all-features` or `--features`), and each selection can resolve features differently. If only the last test command were kept, each one would delete the others' units. Keep one record per distinct command (arguments before `--`, without the test-name filter, plus TAURI_CONFIG / RUSTFLAGS).
- `build-client-shell.mjs` runs cargo with TAURI_CONFIG and stdio inherit; its stdout must stay the exe path only, so JSON must be captured, not printed.
- `build-release.ps1` uses two target roots: `target/release` (Tauri CLI) and `target/release-dist`. `build-plugins.mjs` uses `target/wasm` with `--target wasm32-wasip2`. Clean only profile directories that have a record.
- Do not delete unknown files at the top of a profile directory: wt2's `target/release` holds `data` and `default_library`, which are not Cargo's own outputs.

## 9. Known gaps

- Not run on the real project: any deletion, and any recorded build. The walk and the planning were run read-only on wt4.
- `tauri build`: whether JSON output can be passed through the CLI, and whether the CLI replaces the exe afterwards (which would break the hard link), is [unverified].
- The prototype looks for profiles two levels deep, so it misses `target/wasm/wasm32-wasip2/release`.
- The layout, the fingerprint JSON and the lock names are Cargo internals. Pin the cleaner to the known Cargo version and do nothing when the layout is not recognised.
- Doctests and `cargo doc` were not examined.

## 10. Prototype (scratch, not production code)

`C:/Users/kimsunzun/AppData/Local/Temp/claude/84f3b99300f99da6/3dfc8206-7d7a-4a05-a835-0917d6364a6f/scratchpad/cargo-probe/tool/plan.mjs`, `resolve.mjs`, `clean.ps1`.

## 11. Found while building the cleaner (2026-12-24, cargo 1.100.0)

- The shell package compiles once more after its first build, without any cleaning: `cargo clean -p engram-dashboard`, then `cargo build` three times compiled it 1, 1 and 0 times [exp]. Probable cause: its first compile writes a generated file into the build script's `OUT_DIR` (seen: written 38 s and 55 s after the script had ended, in two variants) and that file is one of its inputs, so it is newer than the compile's start; the next compile leaves the file alone [the times exp, the link to Cargo's decision unverified]. When a check counts compiled units, build the shell twice first.
- With `CI` set, even to an empty value, Cargo wrote no incremental folder; without the variable the same command did [exp]. Unset it, do not empty it.
