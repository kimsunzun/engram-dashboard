# ADR-0489: The built-in mount is named built-in (was engram)

- Status: Accepted (2026-12-10, basis: user 2026-12-06 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」 (screen-decisions-log.md))
- Related: Amends ADR-0400 (decisions 2 and 20 mount name) · ADR-0396 (decision 2 one form) · ADR-0398 (no migration)

## Context
The screen review of the S25 library screens (2026-12-06) showed the built-in mount as a folder row in the library tree. `engram` reads as the app's name, not as "content that ships with the app". The format was never shipped in a v* tag (checked through v0.4.0), so no migration or old-spelling reader is designed (ADR-0398).

## Decision
User decision, 2026-12-06 (screen-decisions-log.md): 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」.

Of ADR-0400, only decision 2 (the reserved name `engram`) and decision 20 (the mount name `engram`) change:
- The reserved built-in mount is named `built-in`. Its spellings are `built-in/default`, `built-in/priming` and `built-in/settings/default`.
- The name `built-in` is reserved case-insensitively on every OS in place of `engram`; decision 2's reserved-name rule now names `built-in`.
- `AssetRef::parse` maps a first segment `built-in` (case-insensitive) to the built-in.
- The old spelling `engram/…` is NOT given a special reader. It now names an unregistered user mount and reads absent like any unknown mount (no migration, because it never shipped).
- Everything else in decision 20 stands as written: read-only, a view over `builtin.rs`, never renamed, removed or relocated, no `.trash`, `builtin-unavailable`, the `default_preset` bool.
- Code constant: `BUILTIN_MOUNT` in `crates/engram-dashboard-asset-library/src/mounts.rs`. The physical folder `builtin\` in the app (ADR-0368) is unchanged.

## Rejected alternatives
- Keep `engram` — weak, rejected directly by the user: the user chose `built-in` when shown the tree.
- Keep a reader that maps `engram/…` to the built-in — two spellings for one mount, against ADR-0396 decision 2's one form; the format never shipped, so there is nothing to carry (ADR-0398) (grounds: code, review).

## Rationale
One spelling and a readable name on screen; no shipped data uses the old name.

## Consequences / invariants
- A user mount can no longer be named `built-in` (any case); a user mount named `engram` becomes allowed.
- Help text, priming text and docs that spell `engram/…` change in the same coding commit.
- The later editable built-in (S25 TRD step 11a (6), waiting for the folder-layout decision) is a separate decision and is not decided here.
