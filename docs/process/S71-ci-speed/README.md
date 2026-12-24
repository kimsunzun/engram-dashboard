# S71 — CI speed

Every push to any branch ran the whole CI, and the Rust job grew from about 30 to 58–86 minutes when the agent harness plugins landed (2026-12-22). The user decided (2026-12-24): a normal push runs only the frontend and static-gate jobs; the whole suite runs once right before a merge into master, and only a pass is merged; Rust tests for the changed part run locally before a push; the full run is split over several runners and its duplicate and slow tests are cut where measurement supports it.

## Status

- 2026-12-24 — topic claimed; measuring where the Rust job's time goes and surveying conventions.
- 2026-12-24 — measured, decided (ADR-0544) and implemented: `ci.yml` split, `scripts/ci-test-targets.mjs`, `scripts/affected-tests.mjs`, dev-profile settings, qa and integration rules. Merge review closed (full, 3 rounds: Claude lead PASS; Codex's remaining points for reference). Leftovers: `docs/tracking.md` T-295.

## Measured after the change

Full runs of this branch, all green; those of the branch had no cache for the Rust jobs (only master saves them):

| Run | Whole run | Longest job |
|---|---|---|
| 51485759718 (`b3254304`) | 15 min 37 s | daemon, 15 min 20 s |
| 51493983990 (`856b901e`) | about 17 min | shell, 16 min 48 s |
| 51497362714 (`ee553ec4`) | about 15 min | daemon, 14 min 48 s |
| 51499979836 (master, `aeb7758a`, saves the caches) | 12 min 51 s | shell, 12 min 38 s |
| 51501897732 (master, with the caches) | 7 min 4 s | gates, 6 min 47 s |

An ordinary push waits for the gates job (6 min 40 s – 6 min 47 s with its cache) and the frontend job (about 3 – 4.5 min). The four Rust caches and the gates cache on master take 3.5 GB.

## Measured before the change

| Run | Rust job | Notes |
|---|---|---|
| 51079070491 (`v0.5.0/feat/agent-harness-plugins`) | 58.5 min | warm cache: compiling about 29 min, tests about 22.6 min (16,321 executed, the workspace set of 8,627 plus the per-crate repeats), cache and setup about 6 min |
| 51376367351 (`82d7c63d`) | 85.8 min | no cache found: first compile 19 min, tests 31.5 min (16,451 executed) |

- `crates/engram-dashboard-plugin-host/tests/builtin.rs` — 17 tests, about 275 s, run twice.

## Files

- `measurements.md` — method and numbers behind the decisions, and what was not measured.

## Canonical ADRs

- ADR-0544 (the full run before a merge, four Rust jobs, build settings)
- ADR-0131 (CI), ADR-0232 (docs-only pushes), ADR-0340 (local / CI split)
