# ADR-0433: ADR format, index and file names are English; adr.mjs gets a per-project format; the launch scripts get English names

- Status: Accepted (2026-11-30, basis: user 2026-11-30 + S43 PRD/TRD review PASS)
- Related: Amends ADR-0383 (decision 6 on ADR file names, lint tokens and index) · ADR-0372 · `docs/process/S43-adr-english/trd.md`

## Context
ADR-0383 decision 6 kept Korean file names, the ADR lint tokens and the ADR index (`docs/decisions/README.md`) because the shared `adr.mjs` wrote and parsed a Korean format (`- 상태:`, the status words, the section headings, the partial-supersede stamp, the index header and columns) and S33 had deferred the file-name batch. Every new ADR re-created the Korean format, so the cleanup could not finish. The user asked for the remaining Korean structure and file names to go (2026-11-30, 「1,2는 하면 되고」). `adr.mjs` also serves skill-factory, whose ADRs stay Korean.

## Decision
1. `adr.mjs` gets `--format ko|en` (default `ko`, today's tokens and parser patterns unchanged). The `en` format: `- Status:` · `- Related:` · Accepted / Proposed / Superseded / Rejected · full supersede `Superseded by ADR-N` detected only at the status head · stamp ` · partly replaced by ADR-N (clause)` · `## Index` with `| # | Title | Status |` · headings Context / Decision / Rejected alternatives / Rationale / Consequences / invariants · ASCII slugs.
2. `adr.mjs reformat --to en [--rename]` converts a Korean-format folder by token position (text in 「」 is kept), renames Hangul slugs to the slug of the English H1 title, and rewrites in-folder references by exact old file name. In the en format, lint reports `ko-token-in-en-format` for Korean tokens at those positions.
3. The dashboard uses `--format en`: all ADRs, the index page and the binding are converted; Korean-named ADR files and `launch/빌드.bat` · `launch/실행.bat` (→ `launch/build.bat` · `launch/run.bat`) get English names, with live references updated. `.claude/handoff/` and `docs/process/step-log.md` keep the old names as history.
4. A branch that adds or edits ADRs runs `reformat --to en --rename` after resolving its master merge.

## Rejected alternatives
- Make `adr.mjs` English-only — skill-factory's Korean ADRs and binding (`--status-vocab 채택,제안,폐기,거부`) would break.
- A dashboard-only conversion script — open branches need to re-run the conversion after merging master, and the token knowledge already lives in `adr.mjs`.
- Keep the Korean structure (ADR-0383 decision 6 as written) — every new ADR keeps adding Korean; the user asked for it to go (rejected directly by the user, 2026-11-30).
- Stamp wording `partially superseded by` — contains `superseded by`, which the lint pairs on case-insensitively.

## Rationale
- User decision 2026-11-30 (chat).
- S43 PRD/TRD review (light, Claude; round 1 also one codex pass) PASS at edition 3 — `docs/process/S43-adr-english/trd.md`.
- Scout and reviewer counts 2026-11-30: 409 ADRs, 338 Hangul slugs, ASCII slugs from the H1 titles never empty or colliding; 15 live references to exact Korean file names outside the index.

## Consequences / invariants
- New ADRs in the dashboard are written with `--format en` (binding); `lint` fails on Korean tokens at token positions.
- skill-factory and any project without `--format` keep the Korean format byte for byte.
- History folders may hold dead links to old ADR file names; cite ADRs as `ADR-NNNN` text.
