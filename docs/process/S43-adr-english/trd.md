# S43 TRD — ADR format and file names in English

- **Status:** Implemented · edition 3 · 2026-11-30 · canonical ADRs: ADR-0372 (English source language) · ADR-0383 (decision 6 keeps Korean ADR file names, lint tokens and index — amended by this topic's new ADR, written before coding).
- PRD: `prd.md`. Reference files changed: none (`docs/decisions/README.md` is the index page, rewritten in U2).

## 1. Facts this rests on (scout + review 2026-11-30)

- `adr.mjs` hard-codes `상태:` / `관련:` (parse and write), `폐기` in five places (`deriveIndexStatus` · `fullSupersededBy` · `applyOldLinkage` · two in `cmdLint`) even when `--status-vocab` is given, the status-line stamp ` · 부분 폐기 by ADR-N (clause)`, the index status cell `<word> (부분 폐기 by ADR-N: clause / …)`, `## 인덱스` + `| # | 제목 | 상태 |` (both matched exactly by `parseIndexRows` / `buildIndex`), `(제목 파싱 실패)`, `TODO 사유`, ` · TODO 나머지 관련`, a Hangul word boundary `(?![가-힣])`, and a slug that keeps Hangul. `fullSupersededBy` is a regex on `폐기\s*\(Superseded by ADR-N`. `parseArgs` treats an unknown `--x` as a value flag; `--no-git` is allowed only for new/supersede/link. Section headings live only in the template files. Link keywords are English.
- `index --check` compares title and status cells, not each row's link target.
- `test-partial-stamp.mjs` (72 cases, Korean fixtures) has a read-only real-data regression (`ADR_REGRESSION_DIR`) that hard-codes `<dir>/docs/decisions` and passes only `--anchor-roots`.
- skill-factory passes `--dir doc/decisions --status-vocab 채택,제안,폐기,거부 --default-status 채택 --template …adr-light.template.md`; 18 Korean ADRs. The skill folder is the live global copy — a U1 commit reaches it at once.
- Baselines with the old `adr.mjs` (2026-11-30, kept untracked in `.s43-baseline/`): dashboard lint 409 ADRs · 0 errors · 10 advisories, index --check 0 diffs; skill-factory lint 18 · 0 · 0, index --check 0 diffs.
- Dashboard ADR data: 409 ADRs, 338 Hangul slugs, all LF, one status line (line 3) and one related line each, no combined meta lines; status lines start with 확정 (366), 제안 (29), 폐기 (14); no live status line contains "Superseded by"; 14 struck-through old statuses (`~~확정 (…)~~`, `~~제안…~~`), one struck stamp, one "Originally: 확정"; many status/related lines carry allowed Korean in 「」 (user quotes, CLAUDE.md section names). ASCII slugs from the current H1 titles are never empty and never collide.
- Heading variants: the five standard headings, 9 suffixed variants, one `## 영향`; one bold `**제안(Proposed)**` line.
- Inbound references to the exact Korean file names outside the index, `.claude/handoff/` and `step-log.md`: 15 — 9 in `docs/process` (5 files), 2 inside ADR bodies (0186 backtick path, 0247 `- 관련:` line), 2 in `docs/reference`, 1 in `docs/todo/naming-and-records.md`, 1 in the binding. Docs cite ADRs as `ADR-NNNN` text. CI workflows use number globs (`0131-*`, `0397-*`).
- `git ls-files` octal-escapes non-ASCII paths unless `core.quotepath=off`; `grep -P` fails in this Git Bash locale.
- Launch scripts: referenced from `ci.yml` (comment), `scripts/build-release.ps1` (comments), `README.md`, ADR-0136 and ADR-0294, `trd-2-3-cli-package.md`, the scripts' own headers; `step-log.md` and handoff are history.

## 2. Design

### 2.1 Format profile in `adr.mjs` (Engram repo, U1)

- New value flag `--format ko|en` (default `ko`). A profile object holds every format token and parser pattern; all hard-coded tokens above read from it. The `ko` profile keeps today's tokens **and** today's patterns (including the `(?![가-힣])` boundary and the clause guard list) — R2 = the ko profile's written output and lint/index results are unchanged (checked on fixtures and on both real folders against the baselines).
- `en` profile:

| Token | ko | en |
|---|---|---|
| status key | `- 상태:` | `- Status:` |
| related key | `- 관련:` | `- Related:` |
| status words (default vocab) | 확정 · 제안 · 폐기 · 거부 | Accepted · Proposed · Superseded · Rejected |
| default status | 확정 | Accepted |
| the "superseded" word (was hard-coded `폐기`) | 폐기 | Superseded |
| full-supersede status head written | `폐기 (Superseded by ADR-N)` | `Superseded by ADR-N` |
| full-supersede detection | today's regex | anchored: the status word is the superseded word and the status head starts with `Superseded by ADR-N` (not anywhere in the line) |
| status-line stamp | ` · 부분 폐기 by ADR-N (clause)` | ` · partly replaced by ADR-N (clause)` |
| index status cell, partial | `<word> (부분 폐기 by ADR-N: clause / …)` | `<word> (partly replaced by ADR-N: clause / …)` |
| index status cell, full | `폐기 (Superseded by ADR-N)` | `Superseded by ADR-N` |
| index header / columns | `## 인덱스` · `\| # \| 제목 \| 상태 \|` | `## Index` · `\| # \| Title \| Status \|` |
| title-parse fallback | `(제목 파싱 실패)` | `(title not parsed)` |
| scaffold placeholders | `TODO 사유` · `TODO 나머지 관련` | `TODO reason` · `TODO other related` |
| default template | `adr.template.md` | `adr.template.en.md` (new) |
| vocab word boundary | `(?![가-힣])` | `(?![\p{L}\p{N}])` (`u` flag) |
| clause guard phrases | today's list | link keywords + `partly replaced by`, case-insensitive |
| slug | keeps Hangul | ASCII `[0-9a-z-]` only |
| `index --check` | title + status | title + status + row link target |

- `--status-vocab` / `--default-status` still override the words; the profile's superseded word must be in the vocab (error otherwise).
- en lint adds an error `ko-token-in-en-format`, defined by position exactly as `reformat` converts (text inside 「」 never counts): a Korean status/related key; a Korean status word as the leading status word or as the leading word of a `~~…~~` span; `부분 폐기 by` in a status line; a `## ` heading starting with a mapped Korean heading word; a Korean index header/column row. Fixture: a status line holding 「거부한 대안」 passes. This catches Korean-format ADRs that arrive later from other branches.
- `parseArgs`: `--rename` is a boolean flag; `--no-git` is allowed for `reformat`.
- `adr.template.en.md`: `- Status: {{STATUS}} ({{DATE}}, basis: TODO)` · `- Related: {{RELATED}}` · `## Context` · `## Decision` · `## Rejected alternatives` · `## Rationale` · `## Consequences / invariants`, English TODO prompts. No English light template (no consumer).
- Regression harness: `ADR_REGRESSION_DIR` = the project root (as today) and new `ADR_REGRESSION_ADR_DIR` (default `docs/decisions`); the harness passes `--root` and `--dir` explicitly; `ADR_REGRESSION_ARGS` = extra flags split on whitespace (e.g. `--format en`, skill-factory's vocab and template flags); `ADR_REGRESSION_BASELINE` = a saved lint/index JSON to diff against (counts plus finding kinds and numbers), in addition to the existing count-only `ADR_REGRESSION_EXPECT`.

### 2.2 Conversion command (U1)

- `adr.mjs reformat --to en [--rename] [--dir …] [--no-git]` — rewrites a Korean-format folder to the en profile. Only token positions change; all other text, 「」 spans included, is kept.
  - status line (stand-alone or the `· 상태:` segment of a combined meta line): the key; the leading status word; the leading status word of each `~~…~~` span; `폐기 (Superseded by ADR-N)` → `Superseded by ADR-N`; every `부분 폐기 by ADR-N` (struck or not) → `partly replaced by ADR-N`; `근거:` inside the leading parentheses → `basis:`.
  - related line key.
  - `## ` headings outside code fences, longest prefix first with a boundary after the word: `영향 / 불변식`→Consequences / invariants, `거부한 대안` / `거부 대안`→Rejected alternatives, `맥락`→Context, `결정`→Decision, `근거`→Rationale, `영향`→Consequences; any suffix after the word is kept.
  - index page: the `## 인덱스` line and the `| # | 제목 | 상태 |` row are converted first, then the index is regenerated in the en format.
  - `--rename`: a file whose slug contains Hangul is renamed to `NNNN-<en slug of its H1 title>.md` (`git mv` inside a work tree; fails cleanly on unmerged paths); a collision or empty slug is an error for that file, which is left alone. References to renamed files inside the ADR folder (links and backtick paths) are rewritten by matching the exact old file names of the rename map — never an `NNNN-` prefix (ADR bodies cite handoff files whose names start with ADR numbers; fixture for that case); references elsewhere are listed in the output for the caller.
  - Output JSON: files changed, renames (old → new), outside references to fix, and per file the lines where a Korean token remains at a token position (the en lint rule's view) — the leftovers a human fixes.
  - Idempotent; does not commit.

### 2.3 Dashboard (U2, this repo)

- Run `reformat --to en --rename`; fix the reported leftovers by hand (e.g. "Originally: 확정", the `**제안(Proposed)**` gloss).
- `docs/decisions/README.md`: the prose part (purpose · rules · status legend · template) rewritten in English with the en tokens; the index part generated.
- `.claude/skill-bindings/adr.md`: every command gets `--format en`; example path, index header/columns, vocabulary and section names updated (the binding stays Korean prose — an instruction file).
- Outside references from the reformat output (15 today) updated; frozen TRDs get the path fix only. `.claude/handoff/` and `step-log.md` are not touched.
- `git mv launch/빌드.bat launch/build.bat`, `git mv launch/실행.bat launch/run.bat`; update `ci.yml`, `scripts/build-release.ps1`, `README.md`, ADR-0136, ADR-0294, `trd-2-3-cli-package.md`, the scripts' headers.
- `docs/process/S33-english-translation/plan.md` 「Scope」: the out-for-now line notes S43 did it.
- `docs/tracking.md` entry: a branch that adds or edits ADRs, after resolving its master merge (a `docs/decisions/README.md` conflict → take master's and run `index --write`), runs `adr.mjs reformat --to en --rename` with the binding flags; `lint` then catches leftovers (`ko-token-in-en-format`).
- `.git-blame-ignore-revs`: the conversion commit's hash, added in a follow-up commit.
- `scripts/check-hangul.mjs` unchanged.

## 3. Units

- **U1** (Engram repo `core/claude-global-shared/skills/engram-adr/`): profile + `--format` + en lint rule + `reformat` + en template + harness env + tests + SKILL/flow mention of `--format` / `reformat`. Commit in the Engram repo only after the ko regression matches the baselines (it is live for skill-factory at commit).
- **U2** (dashboard, after U1): §2.3. Commit 1 = the reformat run (content + renames; rename similarity estimated ≥ 62 % from changed bytes — confirm with `git diff -M --stat` before committing). Commit 2 = README prose, binding, outside references, launch renames, S33 plan, tracking. Commit 3 = `.git-blame-ignore-revs`.

## 4. Test plan

- U1: `node …/test-partial-stamp.mjs` — all existing cases unchanged and green; new cases: en scaffold; en full supersede, re-supersede refused, `link --mode full` twice changes nothing; en partial stamp + index cell; en lint pairing and `ko-token-in-en-format`; en index header and link-target check; ko output byte-identical on a ko fixture; reformat ko→en on fixtures (suffixed headings, `영향` vs `영향 / 불변식`, headings inside code fences untouched, stamps struck and not, full-supersede status, struck old statuses, 「」 spans untouched, CRLF and LF kept, index header conversion); reformat idempotence; rename + in-folder reference rewrite + collision error; `--rename` parsing; `--status-vocab` without the superseded word → error.
- U1 regression on real data: dashboard (before conversion) and skill-factory with their current flags → identical to the baselines.
- U2: regression with `ADR_REGRESSION_ARGS='--format en'` → lint 0 errors (advisories = baseline's 10), index --check 0 diffs; `git -c core.quotepath=off ls-files -z` + a node Hangul matcher → no Hangul path outside `.claude/handoff/` (AC3); a node scan of tracked md/html (outside handoff and step-log) for any `docs/decisions/NNNN-*.md` or `launch/*.bat` string → every one resolves (AC4); `node scripts/check-hangul.mjs`; `adr.mjs new --format en --no-git --dir <temp copy>` → English scaffold and ASCII name (AC6); CI on push.

## 5. Decisions (main, defaults)

- D1 Per-project `--format` with `ko` default — skill-factory stays Korean.
- D2 The conversion lives in `adr.mjs` (re-runnable on open branches) with an en lint rule as the net.
- D3 English words: Accepted · Proposed · Superseded · Rejected; stamp `partly replaced by`; full supersede reads `Superseded by ADR-N` and is detected only at the status head.
- D4 History (handoff, step-log) keeps old names.
- D5 New slugs come from the current English H1 titles.
- D6 Renames and content in one commit (similarity estimated ≥ 62 %; confirmed with `git diff -M` at U2).
- D7 A new ADR amends ADR-0383 decision 6 (ADR file names, lint tokens and index are no longer kept Korean; the launch scripts are renamed).

## 6. Risks

- A reformat bug silently corrupts 409 files — fixture tests, the en lint rule, the regression run, and a review of the rename list and a diff sample before commit.
- U1 is live for skill-factory at commit — committed only after its regression matches the baseline.
- Open branches meet renamed files — tracking procedure (§2.3) and the en lint rule.

## 7. Review record

- 2026-11-30 · PRD+TRD · light (user 2026-11-30: no codex for documents; round 1 also had one codex pass) · PASS at edition 3 — round 2 left one must (lint rule by position) that the reviewer marked closable without another round; applied here with the batched items.
