# ADR-0532: Editable built-in as coded - fixed places win overlap, holds recomputed after every mount change, well-known paths are the shipped file paths, duplicate keeps the Default slot

- Status: Accepted (2026-12-20, basis: main — code review of S25 step 11a (6); decision 2 is decision pending for the user)
- Related: Amends ADR-0402 (never because of the data folder, the launch folder or the built-in folder) · Amends ADR-0400 (Overlap) · Amends ADR-0520 (The well-known paths) · ADR-0515 · tracking T-243 · docs/process/S25-preset-library/trd.md 11a (6)

## Context
Coding the editable built-in (S25 step 11a (6), ADR-0520 / ADR-0515) turned the built-in into an ordinary scanned mount whose folder is an editable copy in the data folder, restored from the shipped originals. Code review (lead Claude, cross-family codex, three rounds on A1–A2, two on A3–A5) found that the overlap and hold rules written for user mounts did not fit two fixed places (the copy folder and the shipped originals), and the well-known path spellings of ADR-0520 decision 2 were superseded by the shipped file paths in the TRD.

## Decision
1. **Fixed places win overlap.** The built-in copy folder and the shipped originals are judged first at load and never held; a saved user mount at, inside or holding either is the one held (amends ADR-0402 decision 2, which judged overlap only between mounts).
2. **Add and relocate refuse a folder at, inside or holding the shipped originals or the copy** (`mount-overlaps {mount: "built-in"}`) — decision pending: ADR-0402 recorded the user's rejection of reserved-folder refusals (data, launch, built-in folder); the originals are now the restore source, so main kept a refusal for them as the default. Cheap to change (one admission check).
3. **Holds are recomputed in mount order after every mount change** (add, remove, relocate, rename), with the load judgement, and a mount change is saved before released mounts are walked (amends ADR-0400 decision 10, where a hold ended only when the held mount itself was relocated or removed).
4. **The well-known paths are the shipped file paths**: built-in/presets/default.yaml, built-in/instructions/priming.md, built-in/settings/default.yaml (amends ADR-0520 decision 2's short spellings; no alias).
5. **agent.duplicate keeps the original's Default slot** — it copies an existing agent; ADR-0520 decision 6 applies to fresh creation only.
6. **Known limits** are listed in the module headers (defaults.rs, mounts.rs, agent_edit.rs) under the user's 2026-12-20 standard.

## Rejected alternatives
- Keep the load order rule (the later mount of a pair is held) — held the built-in, which can never be relocated or removed, and released it only at restart. grounds: review.
- Re-judge only the mounts held by the changed mount — left mutual holds after a common blocker went and stale names after a rename. grounds: review.
- Let the shipped originals be registered as a user mount (consistent with ADR-0402 decision 2) — ordinary writes could then edit or trash the restore source. weak — to be confirmed by the user (decision 2).
- Apply ADR-0520 decision 6 to duplicate too — a duplicate is a copy of an existing agent's profile. weak.

## Rationale
Review records: .review/s25-code-a12, .review/s25-code-a345 (scratch); QA of 6c3de6db — full regression, claude and codex lanes, three mutations caught, GUI six scenes.

## Consequences / invariants
- `LibraryValues.shipped_dir` carries the originals' folder into admission; `judge_holds` is the one overlap judgement for load and changes.
- Help and declarations name the shipped file paths; `DEFAULT_PRESET_PATH` = built-in/presets/default.yaml.
