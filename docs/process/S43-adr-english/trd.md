# S43 TRD — ADR format and file names in English

- **Status:** edition 1 · 2026-11-30 · canonical ADRs: ADR-0372 (English source language) · ADR-0383 (Hangul check).
- PRD: `prd.md`. Reference files changed: none (`docs/decisions/README.md` is the index page, rewritten in U2).

## 1. Facts this rests on (scout 2026-11-30)

- `adr.mjs` hard-codes `상태:` / `관련:` (parse and write), `폐기` in five places even when `--status-vocab` is given, the stamp ` · 부분 폐기 by ADR-N (clause)`, `## 인덱스` + `| # | 제목 | 상태 |`, `(제목 파싱 실패)`, `TODO 사유`, ` · TODO 나머지 관련`, a Hangul word-boundary `(?![가-힣])`, and a slug that keeps Hangul. Section headings live only in the template files. Link keywords (`Supersedes` · `Superseded by` · `Amends` · `Amended by`) are already English.
- skill-factory passes `--status-vocab 채택,제안,폐기,거부 --default-status 채택 --template …adr-light.template.md` and its ADRs are Korean — the Korean format must stay the default.
- ADRs are found by number (`^(\d{4})-.*\.md$`); the code-anchor scan matches `// ADR-N` numbers, never paths. Nothing in the dashboard's scripts, tests or CI parses ADR files.
- Inbound file-name references: 338 index rows (regenerated), 10 markdown links in `docs/process`, 7 backtick paths in live docs, 1 in `.claude/skill-bindings/adr.md`; the rest is `.claude/handoff/` history. Docs cite ADRs as `ADR-NNNN` text.
- Launch scripts: referenced from `ci.yml`, `scripts/build-release.ps1`, `README.md`, two ADR bodies, `trd-2-3-cli-package.md`, the scripts themselves; `step-log.md` and handoff are history.
- Heading variants in ADR bodies: the five standard headings, plus suffixed forms (`## 거부한 대안 (user)`, `## 결정 (Proposed)`, …) and one `## 영향`.

## 2. Design

### 2.1 Format profile in `adr.mjs` (Engram repo, U1)

- New flag `--format ko|en` (default `ko`). A profile object holds every format token; all hard-coded tokens above read from it. `ko` = today's values exactly (R2).
- `en` profile:

| Token | ko | en |
|---|---|---|
| status key | `- 상태:` | `- Status:` |
| related key | `- 관련:` | `- Related:` |
| status words (default vocab) | 확정 · 제안 · 폐기 · 거부 | Accepted · Proposed · Superseded · Rejected |
| default status | 확정 | Accepted |
| the "superseded" word (was hard-coded `폐기`) | 폐기 | Superseded |
| full-supersede status written | `폐기 (Superseded by ADR-N)` | `Superseded by ADR-N` |
| partial stamp | ` · 부분 폐기 by ADR-N (clause)` | ` · partly replaced by ADR-N (clause)` |
| index header / columns | `## 인덱스` · `\| # \| 제목 \| 상태 \|` | `## Index` · `\| # \| Title \| Status \|` |
| title-parse fallback | `(제목 파싱 실패)` | `(title not parsed)` |
| scaffold placeholders | `TODO 사유` · `TODO 나머지 관련` | `TODO reason` · `TODO other related` |
| default template | `adr.template.md` | `adr.template.en.md` (new) |
| slug | keeps Hangul | ASCII `[0-9a-z-]` only |

- `--status-vocab` / `--default-status` still override the profile's words; the "superseded" word is the profile's, and must be in the vocab (error otherwise).
- The vocab word boundary becomes Unicode-letter-aware (`(?![\p{L}\p{N}])`, `u` flag) in both profiles — no change for Korean input.
- The partial stamp must not contain any link keyword case-insensitively (`Superseded by`, `Amended by`, …) — the en stamp is chosen for that; the clause guard rejects the en stamp phrase too.
- `adr.template.en.md`: same structure as `adr.template.md` — `- Status: {{STATUS}} ({{DATE}}, basis: TODO)` · `- Related: {{RELATED}}` · `## Context` · `## Decision` · `## Rejected alternatives` · `## Rationale` · `## Consequences / invariants`, English TODO prompts. No English light template (no consumer).

### 2.2 Conversion command (U1)

- `adr.mjs reformat --to en [--rename] [--dir …] [--no-git]` — reads every ADR in the folder and rewrites Korean structural tokens to the en profile:
  - status line: key; the leading status word (확정→Accepted, 제안→Proposed, 폐기→Superseded, 거부→Rejected); `폐기 (Superseded by ADR-N)` → `Superseded by ADR-N`; each ` · 부분 폐기 by ADR-N (` → ` · partly replaced by ADR-N (`; `근거:` inside the status parentheses → `basis:`. Other text on the line is kept.
  - related line key.
  - section headings by prefix: 맥락→Context, 결정→Decision, 거부한 대안 / 거부 대안→Rejected alternatives, 근거→Rationale, 영향 / 불변식→Consequences / invariants, 영향→Consequences; any suffix after the Korean word is kept.
  - `--rename`: a file whose slug contains Hangul is renamed to `NNNN-<slug of its H1 title in the en profile>.md` (`git mv` inside a work tree); a collision or an empty slug is an error listed in the output, nothing renamed for that file.
  - Rewrites the index in the en format afterwards.
  - Output JSON: files changed, renames (old → new), and per file any line still holding Hangul in a structural position (status/related line, a `## ` heading) — the leftovers a human fixes.
  - Idempotent: on an already-English folder it changes nothing.
  - Does not commit (unlike new/supersede/link) — the caller reviews and commits.
- Keeps CRLF/LF per file as the other write paths do.

### 2.3 Dashboard (U2, this repo)

- Run `reformat --to en --rename` on `docs/decisions/`; fix any reported leftovers by hand.
- `docs/decisions/README.md`: the prose part (purpose · rules · status legend · template) rewritten in English with the English tokens; the index part is generated.
- `.claude/skill-bindings/adr.md`: every command gets `--format en`; example path, index header/columns, vocabulary and section names updated (the binding stays Korean prose — it is an instruction file).
- Inbound references (§1) updated to the new names: the 10 links and 7 backtick paths, the binding example. Frozen TRDs get the path fix only (allowed). `.claude/handoff/` and `docs/process/step-log.md` are not touched.
- `git mv launch/빌드.bat launch/build.bat`, `git mv launch/실행.bat launch/run.bat`; update `ci.yml`, `scripts/build-release.ps1`, `README.md`, the two ADR bodies, `trd-2-3-cli-package.md`, the scripts' own header comments.
- `docs/process/S33-english-translation/plan.md` 「Scope」 out-for-now line: add that S43 did it.
- `docs/tracking.md`: one entry — branches that add or edit ADRs run `adr.mjs reformat --to en --rename` after merging master (until those branches are merged).
- `scripts/check-hangul.mjs` unchanged (its Hangul-file-name masking becomes unused but harmless).

## 3. Units

- **U1** (Engram repo `core/claude-global-shared/skills/engram-adr/`): profile + `--format` + `reformat` + en template + tests (new en cases; ko cases unchanged) + SKILL/flow docs mention of `--format`/`reformat`. Commit in the Engram repo.
- **U2** (dashboard, after U1): §2.3. One commit for the mechanical conversion and renames (so blame-ignore can list it), one for README/binding/references/launch.

## 4. Test plan

- U1: `node …/test-partial-stamp.mjs` — all existing cases unchanged and green; new cases: en scaffold, en full/partial supersede + link + lint pairing, en index, `--format` default = ko byte-identical output on a ko fixture, reformat ko→en on a fixture (headings with suffixes, stamps, full-supersede status, CRLF), reformat idempotence, rename + collision error, `--status-vocab` without the superseded word → error.
- U2: `ADR_REGRESSION_DIR=<wt2> ADR_REGRESSION_ANCHOR_ROOTS=crates,src,src-tauri,scripts` regression with `--format en` → lint 0 errors, index 0 diffs; `git ls-files` Hangul-name check (AC3); a link scan of tracked md/html outside handoff for `docs/decisions/*.md` and `launch/*.bat` targets (AC4); `node scripts/check-hangul.mjs`; skill-factory regression: `ADR_REGRESSION_DIR=I:/Engram/agents/skill-factory` with its own flags → unchanged results (R2); CI on push.

## 5. Decisions (main, defaults)

- D1 Per-project `--format` flag with `ko` default, not an English-only switch — skill-factory stays Korean.
- D2 The conversion lives in `adr.mjs` (re-runnable by open branches), not a dashboard-only script.
- D3 English words: Accepted · Proposed · Superseded · Rejected; stamp `partly replaced by` (avoids the `Superseded by` keyword the lint pairs on).
- D4 History (handoff, step-log) keeps old names; links there may dangle.
- D5 New slugs come from the current English H1 titles.

## 6. Risks

- A reformat bug silently corrupts 409 files — mitigated by the fixture tests, the regression run, and a review of the rename list and a diff sample before commit.
- Merge conflicts on branches that edited ADRs — git rename detection handles content edits; new Korean ADRs there are re-converted (tracking note).

## 7. Review record

- (pending)
