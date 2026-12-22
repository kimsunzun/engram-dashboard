# ADR-0486: Every atomic writer creates its temp file new and draws another name on a collision (amends ADR-0291 R12)

- Status: Accepted (2026-12-10, basis: tracking T-124 「Next」 (create-new temp, redraw on a taken name) + main decisions in TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-124 (fork F3, the error kind on exhaustion, the test seam) + PRD+TRD review PASS 2026-12-10, full, five rounds)
- Related: Amends ADR-0291 (R12 temp name) · TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-124 · §6 item 1 · tracking T-124 · `crates/engram-dashboard-base/src/file.rs` (`replace_with_temp`, `write_atomic_new`, `copy_atomic_new`, `temp_path`) · `crates/engram-dashboard-asset-library/src/trash.rs` (`replace_file`, the redraw precedent) · `crates/engram-dashboard-daemon/src/link/peer/identity.rs` (`back_up`)

## Context
- ADR-0291 R12 fixes the temp name `<name>.tmp<pid>.<n>` but not how the temp is opened. Base `write_atomic` and `copy_atomic` open it with `File::create` (`TempOpen::Truncate` in `replace_with_temp`). That follows a link already standing at the temp name and truncates its target. The name is predictable, so whoever can write the folder can plant the link first (tracking T-124, found by the S25 step 9b U2a review).
- The no-replace writers (`write_atomic_new`, `copy_atomic_new`) already open create-new, but a taken temp name fails the whole write (test `write_atomic_new_does_not_reuse_a_pre_placed_temp_file`).
- The asset library already worked around it: `trash.rs` `replace_file` opens a create-new temp and draws another name on `AlreadyExists`, up to 16 draws.

## Decision
1. **Every base atomic writer opens its temp create-new.** On `AlreadyExists` at the temp name it draws a fresh name, up to a bounded number of draws. A taken name is never opened, emptied or removed. `TempOpen::Truncate` goes. The temp name shape of R12 is unchanged.
2. **Running out of draws is an error of a kind other than `AlreadyExists`,** and its message names the temp folder. The coder picks the kind.
3. **The no-replace writers get the same redraw (fork F3).** Their target-side `AlreadyExists` (from `rename_new`) is unchanged.
4. **Test seam:** the private write core takes the temp-name source as a parameter, like its `rename`, `retry` and `sync_dir` seams. Production passes `temp_path`; tests pass a scripted sequence.

## Rejected alternatives
- **Keep `File::create` for the temp** — it follows a planted link and truncates the target, on a predictable name. Grounds: code (`replace_with_temp`, `TempOpen::Truncate`).
- **Report running out of draws as `AlreadyExists` (as `trash.rs` `replace_file` does)** — daemon `back_up` reads `AlreadyExists` from `copy_atomic_new` as "this backup name is taken" and moves to the next name, and the no-replace writers use it for "the target exists". A temp-side exhaustion would be misread as either. Grounds: code (`identity.rs` `back_up`).
- **Keep the no-replace writers' "fail on a taken temp" rule (fork F3)** — with create-new and redraw the planted file is never opened, so failing protects nothing more, and two temp rules mean more code. weak (main decision, not yet shown to the user).
- **Derive the planted names in tests from the shared temp-name generator** — tests would depend on the process-wide counter; the parameter seam is the smaller change. weak (main decision).

## Rationale
- Code at `0c3b99b4` (TRD §1): the base temp open is `File::create` for the replacing writers and create-new without redraw for the no-replace writers; `replace_file` already redraws with 16 draws; `back_up` gives `AlreadyExists` its own meaning.
- PRD+TRD review PASS 2026-12-10 (full, lead Claude plus cross-family Codex, five rounds).

## Consequences / invariants
- ADR-0291 R12 now reads: temp name `<name>.tmp<pid>.<n>`, opened create-new, redrawn on a taken name within a bounded count; the rest of R12 (startup sweep, the store's leaf lock) is unchanged.
- No base atomic writer may open, empty or remove a file it did not create at a temp name. A redraw bug touches every save, so base tests drive the seam: a planted file, a planted link off Windows, and draws exhausted.
- `write_atomic_new_does_not_reuse_a_pre_placed_temp_file` changes from "fails" to "succeeds and leaves the planted file alone".
- Comments made wrong are fixed in the same commit: the asset-library `store.rs` header (the T-124 caveat) and `trash.rs` `replace_file` ("Not base `write_atomic`, whose temp open follows a link"). `replace_file` itself stays.
