# CI speed conventions: quick pushes, full run before merge, sharding and build speed (2026-12-24)

- **Date:** 2026-12-24
- **Question:** For a public GitHub repository with one maintainer, a Rust workspace (about 8,600 tests, windows-latest only) and a React frontend, how do established open-source projects and official docs handle (1) a full suite only before merge, (2) splitting a slow Rust test job over runners, (3) faster Rust builds in CI, (4) checking each crate's own feature set without re-running tests, and (5) post-merge or nightly checks?

## Conclusion

1. Without pull requests, the pattern that fits is bors-style: push the exact candidate merge commit to a staging branch, run the full suite there, then fast-forward `master` to the same SHA (interpretation).
2. GitHub's merge queue and PR labels both require pull requests.
3. Sharding is commonly nextest `--partition` or per-crate buckets, with one cache saver, usually the default branch.
4. Common build-speed settings are reduced or zero debug info and `CARGO_INCREMENTAL=0`; feature isolation is usually checked with `check` or `build`, not a second test run.
5. I found no wasmtime recommendation to optimize cranelift in the dev profile; Zed does it in its own `Cargo.toml`.

All links are commit permalinks. Pages that were first read at `HEAD` or `main` are pinned to the commit that `git ls-remote` returned afterwards, and their content at that commit matched the copy that was read. Where this says "interpretation", it is an inference and not a sourced statement.

## 1. Full suite only before merge

| Mechanism | Projects | Needs a PR? | How a full pass is recorded |
|---|---|---|---|
| Merge queue (`merge_group`) | cargo, wasmtime, bevy, zed, rust-analyzer | Yes | Required check on the merge-group SHA |
| bors (staging branch) | rust-lang/rust | Yes as deployed; the branch technique does not (interpretation) | Workflow result on `automation/bors/auto`, then fast-forward |
| PR label or commit marker | uv, deno (labels); wasmtime (`prtest:full`) | Yes | Ordinary job checks |
| `workflow_dispatch` | wasmtime (daily and release branches), uv, ruff | No | Run and checks on that ref's SHA |

- **cargo** triggers only on [`merge_group` and `pull_request`](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/.github/workflows/main.yml#L2-L6). It gates on one `conclusion` job, [because](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/.github/workflows/main.yml#L40-L41) "a skipped job is considered a success by GitHub".
- **wasmtime** says [PRs to `main` "will run a subset of tests"](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/workflows/main.yml#L5-L6). Any non-PR event sets [`run_full=true`](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/workflows/main.yml#L203-L212), and so does `prtest:full` in commit messages.
- **bevy** runs some jobs only in the queue: [`if: ${{ github.event_name == 'merge_group' }}`](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.github/workflows/validation-jobs.yml#L161-L162).
- **rust-lang/rust** runs CI on [`automation/bors/auto` and `try`](https://github.com/rust-lang/rust/blob/69158f3cde76e9cdfbcf7a2c86a8b4a45d0366cd/.github/workflows/ci.yml#L12-L16), with separate [`pr`](https://github.com/rust-lang/rust/blob/69158f3cde76e9cdfbcf7a2c86a8b4a45d0366cd/src/ci/github-actions/jobs.yml#L118) and [`auto`](https://github.com/rust-lang/rust/blob/69158f3cde76e9cdfbcf7a2c86a8b4a45d0366cd/src/ci/github-actions/jobs.yml#L223) job lists. The [bors design doc](https://github.com/rust-lang/bors/blob/227156f79e707ba1f7ff696e9c51153e13864e3f/docs/design.md) says "If all tests pass, the base branch is fast-forwarded to the merge commit."
- **uv** adds suites by label, e.g. [`test:integration`](https://github.com/astral-sh/uv/blob/a5cf644bcab9580174a885a584dfa060b97ac1b9/.github/workflows/ci.yml#L462).
- **deno** [skips some jobs "on PRs without the ci-full label"](https://github.com/denoland/deno/blob/6f5e8eb1a04c12ef91d19ae31d4e1bd148302392/.github/workflows/ci.ts#L268-L271).

**Where practice diverges**

- **zed** is the reverse of the usual queue setup. Its test and clippy jobs [skip `merge_group`](https://github.com/zed-industries/zed/blob/c50266eb764b94ceef92e23f4bf52567f3e15ab8/.github/workflows/run_tests.yml#L193). PRs test [only changed packages and their reverse dependencies](https://github.com/zed-industries/zed/blob/c50266eb764b94ceef92e23f4bf52567f3e15ab8/.github/workflows/run_tests.yml#L60-L111), and root `Cargo` or CI changes run everything.
- **tokio** runs its full CI on [PRs and pushes](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/ci.yml#L2-L5). I saw no quick/full split in the triggers.

**Official docs for the no-PR case**

- [Protected branches](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches.md): "any commits must either be pushed to another branch and then merged or pushed directly to the protected branch." Required status checks therefore work with a direct push of an already-checked commit.
- [Merge queue](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue.md): "a merge queue for pull requests".
- [Manual runs](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/actions/how-tos/manage-workflow-runs/manually-run-a-workflow.md): "your workflow must be in the default branch". `gh workflow run WORKFLOW --ref BRANCH` runs it on another branch.

**Interpretation for a `git commit-tree` flow**

- Create the merge commit locally and push it to something like `staging/*`.
- Run the full workflow on that push.
- When it is green, push the same SHA to `master`.
- A rebuilt commit has a new SHA and does not carry the earlier checks.
- A required status check on `master` can enforce this.

## 2. Splitting a slow test job

- **Build once, then partition.** The nextest docs cover [archiving](https://github.com/nextest-rs/nextest/blob/c3a6d2ac35e7ad0d52ed2fe2a566d27b6b1d0fd6/site/src/docs/ci-features/archiving.md) ("build tests on one machine, and then ... run tests on another machine") and [partitioning](https://github.com/nextest-rs/nextest/blob/c3a6d2ac35e7ad0d52ed2fe2a566d27b6b1d0fd6/site/src/docs/ci-features/partitioning.md).
  - `hash:m/n` is deterministic and `slice:m/n` is round-robin. `count:` is deprecated.
  - The source must be checked out at the same revision on the test machines.
  - The [official example](https://github.com/nextest-rs/reuse-build-partition-example/blob/0c245f9d877fbb833798b96165a968811caf30bd/.github/workflows/ci.yml) still uses `count:`.
- **uv (Windows):** [three partitions](https://github.com/astral-sh/uv/blob/a5cf644bcab9580174a885a584dfa060b97ac1b9/.github/workflows/test.yml#L248-L249) with `--partition hash:N/3`. Each builds for itself and they share one cache: ["Use the same cache entry across the partitions"](https://github.com/astral-sh/uv/blob/a5cf644bcab9580174a885a584dfa060b97ac1b9/.github/workflows/test.yml#L282-L284) (`add-job-id-key: false`). This goes through Astral's own `rust-workspace-cache` wrapper, which I did not open.
- **wasmtime:** [`NUM_BUCKETS = 7`](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/ci/build-test-matrix.js#L11), with crates balanced by hand-set weights. It runs [`cargo test --workspace` with `--exclude`](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/ci/build-test-matrix.js#L319-L323) for crates outside the bucket.
- **deno:** shards selected test crates on PRs only ([main runs unsharded](https://github.com/denoland/deno/blob/6f5e8eb1a04c12ef91d19ae31d4e1bd148302392/.github/workflows/ci.ts#L1438-L1440)).
- **Doctests:** nextest does not run them. tokio [runs them separately](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/ci.yml#L133-L134).

**rust-cache keys** ([README](https://github.com/Swatinem/rust-cache/blob/df37377b3192c40600c03a34012e0a8131f55926/README.md))

- `prefix-key` is changed to "start a new cache manually".
- `shared-key` replaces the job-based key and "is stable over multiple jobs".
- `key` is added alongside the job-based key.
- `save-if: false` means restore only.
- It caches dependencies, not workspace crates, and sets `CARGO_INCREMENTAL=0`.

**Who saves the cache**

| Rule | Project |
|---|---|
| Default branch only | [ruff](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/ci.yaml#L406). Some jobs share `ruff-linux-debug` with [`save-if: false`](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/ci.yaml#L713-L714) |
| Default branch only | [tauri](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/.github/workflows/test-core.yml#L103), and only from the all-features row |
| Any non-PR event | [tokio](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/ci.yml#L81) |
| Main, or cache-relevant changes | [uv](https://github.com/astral-sh/uv/blob/a5cf644bcab9580174a885a584dfa060b97ac1b9/.github/workflows/plan.yml#L268) |
| Separate priming workflow | [bevy](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.github/workflows/update-caches.yml#L6-L15) (push to main, nightly, manual); CI [restores only](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.github/workflows/ci.yml#L50) |
| Daily run on main | [wasmtime](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/workflows/ci-cron-trigger.yml#L40-L41), "to prime GHA caches" |

**GitHub cache scope** ([reference](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/actions/reference/workflows-and-actions/dependency-caching.md))

- Runs "can restore caches created in either the current branch or the default branch".
- They "cannot restore caches created for child branches or sibling branches".
- "By default, the limit is 10 GB per repository." It can be raised, and usage beyond 10 GB is billed.
- Entries not accessed in over 7 days are removed.
- For the default branch's scope, only `push`, `workflow_dispatch`, `repository_dispatch`, `delete`, `registry_package`, `page_build` and `schedule` can write.

**Interpretation:** a staging branch cannot hand its cache to `master`. `master` has to run something that saves the cache.

## 3. Faster Rust builds

**Debug info and incremental**

| Setting | Project |
|---|---|
| `DEV_DEBUG=0`, `TEST_DEBUG=0`, `INCREMENTAL=0` | [bevy](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.github/workflows/ci.yml#L16-L20), [wasmtime](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/actions/install-rust/action.yml#L61-L63) ("to help save disk space") |
| `DEV_DEBUG: 0` | [tauri](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/.github/workflows/test-core.yml#L25) ("decreasing cache efficiency"), [deno](https://github.com/denoland/deno/blob/6f5e8eb1a04c12ef91d19ae31d4e1bd148302392/.github/workflows/ci.ts#L1214) |
| Level 1, `INCREMENTAL: 0` | [cargo](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/.github/workflows/main.yml#L144-L146) |
| `line-tables-only` | [ruff](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/ci.yaml#L472-L473) ("backtraces still work"); [uv](https://github.com/astral-sh/uv/blob/a5cf644bcab9580174a885a584dfa060b97ac1b9/Cargo.toml#L480-L485) (20% faster in one warm local replay on macOS, not CI) |

The [Cargo build-performance guide](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/doc/book/src/guide/build-performance.md) recommends `debug = "line-tables-only"` plus `[profile.dev.package."*"] debug = false`. It promises "Faster code generation" and "Faster link times".

**Optimizing only dependencies**

- The [Bevy quick start](https://github.com/bevyengine/bevy-website/blob/55d698a34d6f325885f5998667b3402d93acd55f/content/learn/quick-start/getting-started/setup.md) recommends `[profile.dev.package."*"] opt-level = 3`. It sits next to the runtime optimization settings, so it is aimed at running speed rather than CI compile time (interpretation).
- **zed** sets [`opt-level = 3` for `wasmtime`, `cranelift-codegen`, `wasmtime-environ` and `wasmtime-internal-cranelift`](https://github.com/zed-industries/zed/blob/c50266eb764b94ceef92e23f4bf52567f3e15ab8/Cargo.toml#L954-L957).
- **wasmtime** has no such override in its root [`Cargo.toml`](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/Cargo.toml#L726-L761). Its emulated (QEMU, SDE) and sanitizer jobs set [`CARGO_PROFILE_DEV_OPT_LEVEL=2`](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/ci/build-test-matrix.js#L352-L366) because emulation makes run time dominant. A comment notes that optimizing the large `wasmtime-cli` test binary is not worth it.
- **Interpretation:** optimizing cranelift pays off when tests spend much of their time compiling Wasm. It costs compile time on a cold cache, so measure both.

**rust-lld on Windows MSVC**

- bevy ships an opt-in template with [`linker = "rust-lld.exe"`](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.cargo/config_fast_builds.toml).
- The Cargo guide says to consider LLD but warns "Often, the linker Rust uses is already fairly fast". Its example is mold on Linux.
- I saw no `rust-lld` linker setting in the `.cargo/config.toml` of zed, deno, wasmtime, uv, ruff, cargo or tokio (checked by a keyword filter for zed and others).

## 4. Checking each crate's own features without re-running tests

- The Cargo guide explains [the problem](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/doc/book/src/guide/build-performance.md) with building the whole workspace together: "A package activating a feature can mask bugs in other packages that should activate it but don't".
- **wasmtime** has a dedicated [`micro_checks` matrix](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/workflows/main.yml#L343-L421) of hand-listed `-p X --no-default-features --features Y` lines. Its comment says the goal "isn't to run tests".
- **tokio** uses [`cargo hack check --each-feature`](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/ci.yml#L601) across targets. It uses `cargo hack test --each-feature` only for [two small test crates](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/ci.yml#L201-L209).
- **bevy** runs [`cargo build -p <crate> --no-default-features`](https://github.com/bevyengine/bevy/blob/83c7de065a30d15dda51580fd612bd0f498b825a/.github/workflows/validation-jobs.yml#L167-L177) for three crates, queue only.
- **ruff** runs [`cargo check -p ruff_python_parser --no-default-features`](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/ci.yaml#L497).
- **cargo** uses [`cargo hack check`](https://github.com/rust-lang/cargo/blob/09f5d233d6a3eca7f7eeae6b6d637bf81bc3c00d/.github/workflows/main.yml#L370) for MSRV, per workspace member.
- [cargo-hack](https://github.com/taiki-e/cargo-hack/blob/ea3760c7b3034b5aa5860e4a901d5df5dd9023eb/README.md) provides `--each-feature` and `--feature-powerset`.

The common practice in the projects above is `check` or `build` for feature isolation, not a second test run. For this repository (interpretation), `cargo hack check --workspace --each-feature`, or plain `cargo check -p` per crate, would cover it. Add `--all-targets` where test code must compile too.

## 5. Post-merge and nightly checks

| Project | What runs | How failure surfaces |
|---|---|---|
| wasmtime | Daily cron dispatches full CI on main; weekly for release branches | [A job files an issue](https://github.com/bytecodealliance/wasmtime/blob/02fda6edc6f58d9fbaeebe7f5711824af3da7781/.github/workflows/main.yml#L1569-L1590) when a dispatched run fails |
| ruff | [Daily fuzz](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/daily_fuzz.yaml#L3-L6) | [A separate job with `issues: write`](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/.github/workflows/daily_fuzz.yaml#L93-L103) creates an issue |
| bevy | Nightly and push cache refresh | No reporting step seen in the part I read |
| tokio | [Nightly `cargo-deny`](https://github.com/tokio-rs/tokio/blob/dd77de25ced8055364479293555b3f9d306463b9/.github/workflows/audit.yml#L9-L24) | The job has `checks: write` and `issues: write` |
| rust-lang/rust | [Post-merge analysis on push to main](https://github.com/rust-lang/rust/blob/69158f3cde76e9cdfbcf7a2c86a8b4a45d0366cd/.github/workflows/post-merge.yml#L1-L12) | Comments on the merged PR |

**GitHub constraints**

- "Scheduled workflows will only run on the default branch." In public repositories they are [disabled after 60 days without activity](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/actions/reference/workflows-and-actions/events-that-trigger-workflows.md).
- [Scheduled-run notifications](https://github.com/github/docs/blob/19518d61cd9b66f1654e052253a17553a1b9b1f1/content/actions/concepts/workflows-and-actions/notifications-for-workflow-runs.md) "are sent to the user who initially created the workflow", or to whoever last changed the cron line. This requires Actions notifications to be enabled.

## Not found or not checked

- No project among those read uses the no-PR staging-branch flow without a bot or PRs. The flow in section 1 is an adaptation (interpretation).
- No measured CI timings comparing `debug = 0` with `line-tables-only`, or `rust-lld` with `link.exe`, on `windows-latest`.
- No wasmtime recommendation for `[profile.dev.package]` optimization of cranelift. I checked the root `Cargo.toml` and ran code searches, but did not read all of its docs.
- No project caching nextest archives across runs.
- The React/frontend side was not read; the research questions were about Rust and CI flow.
- Workflows were mostly read by keyword search and line ranges, not in full.
