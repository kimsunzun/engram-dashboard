# S43 PRD — ADR format and file names in English

- **Status:** approved — user 2026-11-30 (「1,2는 하면 되고」 · 「쭉 진행」).

## 1. What · why

CLAUDE.md 「언어」 makes `docs/` English, and S33/S38 translated the ADR bodies. What is still Korean is structural: the format `adr.mjs` writes and parses (`- 상태:` · `- 관련:` · the status words · the section headings · the partial-supersede stamp · the index header and columns), the index page `docs/decisions/README.md`, and the file names (338 ADR slugs, `launch/빌드.bat`, `launch/실행.bat`). Every new ADR re-creates the Korean format, so the cleanup never ends until the tool changes.

## 2. Scope / non-goals

- In: an English format in `adr.mjs` (selected per project; the Korean format stays the default for the other consumer, skill-factory) · a one-shot, re-runnable conversion of the dashboard ADR folder and index to it · English file names for the Korean-named ADRs and the two launch scripts · inbound references to the renamed files · the dashboard adr binding.
- Out: translating leftover Korean fragments inside ADR bodies (quotes of UI text and user words stay by rule) · `.claude/handoff/` history and `docs/process/step-log.md` history (left as written) · skill-factory's ADRs · `adr.mjs` comments and caller-facing messages.

## 3. Requirements

- R1 `adr.mjs` gets a format switch; the English format reads and writes only English tokens (status key, related key, status words, stamp, index header/columns, scaffold text, slug).
- R2 Without the switch, behaviour and output are byte-identical to today (skill-factory unaffected).
- R3 A conversion command rewrites a Korean-format ADR folder to the English format and renames Korean slugs; running it twice changes nothing the second time.
- R4 After conversion the dashboard ADR folder has no Korean structural token and no Korean file name; `lint` is clean and `index --check` shows no diff in the English format.
- R5 Every tracked inbound link or path to a renamed file points at the new name (history folders excepted, see §2).
- R6 `launch/build.bat` · `launch/run.bat` replace the Korean names, with every live reference updated.

## 4. Acceptance criteria

- AC1 The adr.mjs test suite passes, including new English-format cases, and the Korean-format cases still pass unchanged.
- AC2 `ADR_REGRESSION_DIR` run on the converted dashboard: lint 0 errors, index --check 0 diffs.
- AC3 `git -c core.quotepath=off ls-files -z` checked with a node Hangul matcher lists nothing outside `.claude/handoff/`.
- AC4 Every `docs/decisions/NNNN-*.md` or `launch/*.bat` string in tracked md/html (outside handoff and step-log) — links and backtick paths — resolves to an existing file.
- AC5 `node scripts/check-hangul.mjs` passes; CI green.
- AC6 `adr.mjs new` with the dashboard binding produces an English scaffold and an ASCII file name.

## 5. Open decisions

None for the user. Main defaults: see TRD 「Decisions」.

## 6. Risks

- Open branches (multi-daemon · structure-viewer · misc · harvest-bindings) that add or edit ADRs meet renamed files and an English binding when they merge master — mitigated by the re-runnable conversion (R3) and a tracking note.
