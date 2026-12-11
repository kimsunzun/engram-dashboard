# adr binding — engram-dashboard

## Clerk script commands

Run at the repository root. Append `--format en --anchor-roots crates,src,src-tauri,scripts` to every call — without `--format en` the script reads and writes the Korean format (ko) and breaks the ADRs; `lint` without `--anchor-roots` skips the code anchor check. The script defaults for the folder and index file are the real dashboard values, and the status vocabulary and template use the defaults of `--format en` — pass no further flags.

```bash
node <skill>/scripts/adr.mjs new --title "<one-line title>" [--status Accepted|Proposed] --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --mode full --title "<new title>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --mode partial --clause "<changed clause>" --title "<new title>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --clause "<clause>" --old <M> --clause "<clause>" --mode partial --title "<new title>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode full --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode partial --clause "<changed clause>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode partial --clause "<full text of the new clause>" --rewrite-clause --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs lint --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs index --check --format en --anchor-roots crates,src,src-tauri,scripts   # read-only — prints the diff without writing
node <skill>/scripts/adr.mjs index --write --format en --anchor-roots crates,src,src-tauri,scripts   # rebuilds the index from the bodies and writes it (no commit)
node <skill>/scripts/adr.mjs reformat --to en --rename --format en --anchor-roots crates,src,src-tauri,scripts   # converts ko-format ADRs to en format and English file names (no commit)
```

- Run tests outside real data with `--dir <temp folder> --no-git`.
- Use `reformat` when ko-format ADRs (`- 상태:` · Korean file names) came in on a branch that merged master — resolve the merge conflicts first (for a `docs/decisions/README.md` conflict take master's side and run `index --write`), then run it. Fix the output's `outsideReferences` (references outside the folder) and `leftovers` by hand and confirm with `lint` (`ko-token-in-en-format`). Procedure = skill flow §2-7.

## Format

- en — keys `- Status:` · `- Related:`, full supersession `Superseded by ADR-N`, partial supersession stamp ` · partly replaced by ADR-N (clause)`, ASCII slugs. `--format en` on every command (real commands above).

## ADR folder · file names

- Folder = `docs/decisions/` · file name = `NNNN-<slug>.md` (4-digit number; the script makes the slug from the H1 title in ASCII). Example: `docs/decisions/0012-test-strategy-module-isolation-harness-tdd.md`.

## Scaffold template

- Use the standard en-format template (`adr.template.en.md`) — do not pass `--template`. Its section structure (Context · Decision · Rejected alternatives · Rationale · Consequences / invariants) is the same as `docs/decisions/README.md` 「Template」.

## Index location · format

- The `## Index` table (`| # | Title | Status |`) in `docs/decisions/README.md`. The script rebuilds it from the body H1 and status line — do not edit it by hand.

## Status vocabulary

- `Accepted` · `Proposed` · `Superseded` · `Rejected` — legend = `docs/decisions/README.md` 「Status legend」.

## Anchor command

- Code anchor roots = `crates,src,src-tauri,scripts` (the `--anchor-roots` of the real commands above). Canonical source of the anchor format = `.claude/skill-bindings/code-conventions.md` §Comments.

## Numbering push

- Do not push (no `--push`). The worktrees of this repository share one `.git`, so a script commit is immediately visible to the numbering scan (`git log --all`) of the other worktrees.
