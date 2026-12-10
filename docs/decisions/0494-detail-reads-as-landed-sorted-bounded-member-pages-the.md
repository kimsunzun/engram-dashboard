# ADR-0494: Detail reads as landed: sorted bounded member pages, the verbatim target as equality key, a checked-to-cap text verdict

- Status: Accepted (2026-12-10, basis: landed in commit `7de4f5dd`, deep code review of 4 rounds passed; main's decisions under the user's delegation; the allowlist part of ADR-0492 stays as written, hold 22)
- Related: Amends ADR-0492 (decisions 2 3 5 and 6 as landed) · TRD `docs/process/S25-preset-library/trd.md` 11a (2)

## Context
ADR-0492 fixed the containment rules and the detail read contract before the code existed. Implementing step 11a item 2 (commit `7de4f5dd`) and its review showed four places where the written text could not hold as it stood: the paged listing promised only "traversal order" over a raw directory walk, the text verdict had no stated reach over a large file, the containment function took no caller-made canonical root, and the equality key between the daemon's answer and the shell's re-check had no fixed path form. This ADR records those decisions as they landed. The rest of ADR-0492 (mount-relative identities, the shell re-check, the accepted race, no disk I/O under the lock, links in rendered bodies, and the open allowlist awaiting hold 22) is unchanged.

## Decision
1. **(ADR-0492 decision 6) Sorted, bounded member pages.** A skill folder's members are listed depth first, each folder's entries in byte order of the name; the cursor is the last entry visited and a walk resumes with what follows it. Per request: at most 10,000 listed entries, charged inside the enumeration (the ancestors on the cursor's way re-listed included, and entries taken before a listing failed too); a page of at most 200 rows; a folder of more than 500 entries or lying deeper than 16 folders is not listed but named in `unlisted`, with `partial`. Before the first visit the worst case is 17 x 501 = 8,517 entries, below the budget, so a page always moves on by at least one entry. Names no library path can hold and special entries (FIFO, socket, device) are not listed; a link is neither entered nor listed. The commands are `library.skillMembers` and `library.skillMember` (not `skillFile`/`skillFiles`, to avoid confusion with the SkillFile kind).
2. **(ADR-0492 decision 5) A checked-to-cap text verdict.** The text or non-text verdict is judged over the whole file up to 16 MiB, streamed. When the file is longer than that and clean over the bytes judged, the answer is text with `checked_to_cap` true, marking a returned preview whose check stopped at the cap. An incomplete character at the end of the bytes counts as non-text only at the real end of the file.
3. **(ADR-0492 decisions 2 and 3) One containment function with a caller-made canonical root.** `base::file::resolve_within` takes the canonical mount root made by the caller in std canonical form (`std::fs::canonicalize`); the store passes the root canonicalized through `BoundedIo` (bounded, coalesced), so a mount that stops answering costs a bounded wait. It adds the refusal `path-alias`: the canonical path lies below the root under other names than the ones asked (a Windows 8.3 short name).
4. **(ADR-0492 decision 3) The verbatim canonical target is the equality key only.** `open.target` is the std verbatim canonical form (on Windows `\\?\`-prefixed). The shell compares its own resolution with it in that form and hands the OS a simplified spelling, or reveals the folder when none exists. A path that is not valid Unicode answers `open: null`. The daemon's check-to-read gap is accepted like the shell's gap in ADR-0492 decision 4. (The shell side of the comparison is the contract the bindings state; this commit changed no `src-tauri` file.)

## Rejected alternatives
- **Raw traversal order for pages** — the order of `read_dir` is not stable across calls, so a cursor over it is unreliable (a page could repeat or skip an entry that stayed). Grounds: `review`.
- **A budget counting visits only** — it did not bound the cost of listing, which a folder of many entries or the re-listed ancestors of a cursor could spend before any visit. Grounds: `review`.
- **The dunce (simplified) form for the comparison** — it keeps the `\\?\` prefix above 260 characters, so a short root compared against a long target failed to match. Grounds: `code` and `review`.

## Rationale
- A sorted walk makes a cursor stable across calls; charging every listed entry bounds the real cost; the worst case before the first visit fits the budget, so progress is guaranteed.
- One canonical form on both sides of the containment comparison keeps a path past the OS short-path limit comparable with a short root; the caller-made root lets the daemon bound the one call that can stall.
- Review: deep (lead, risk-axis Claude, cross-family codex), 4 rounds, PASS, at `7de4f5dd`.

## Consequences / invariants
- The store and the shell both use `base::file::resolve_within`, not their own copies, and the shell compares in the verbatim canonical form.
- A skill listing never returns a path order promise: the screen sorts the rows it has.
- `SKILL_ENTRY_BUDGET` must stay above `(SKILL_DEPTH_CAP + 1) x (SKILL_FOLDER_CAP + 1)` (a compile-time assertion in `detail.rs`), or a continuation page may not progress.
- The open allowlist (ADR-0492 decision 9) is not touched; hold 22 remains open.
