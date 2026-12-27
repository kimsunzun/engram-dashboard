# Handoff: S79 Chrome-style UI is built and reviewed piece by piece - whole-review fixes, QA and the user's look are left

## Know first
- User (2026-12-27, before sleeping): 「전부 크롬식으로 바꾸고 … 수정은 반드시유명 UI 외부사례를 참고」 · captures into an HTML page · no handoff on the way, the end up to Claude. The session stopped on a usage limit.
- Merging this branch into master needs the user's approval. The docs branch (S69) was merged with approval (642cc870e).
- Company PC: "Connect with other PCs" was never turned on; keep it so.

## One-line status · next first action
All pieces P1 - P10 are built, reviewed and pushed. Next: fix docs/process/S79-chrome-ui/whole-review-findings.md (1 must, 6 recommended, 2 batched), re-review, then /engram-qa, then new pictures, then ask for the master merge.

## Repo state
- Branch v0.5.0/feat/chrome-ui, last code commit 25dd928d7 (origin/master e2a6cfba3 merged in), plus this handoff's commit.
- Uncommitted: about 100 files under src-tauri/bindings and protocol bindings differ in line endings only (no content change) - do not commit. Untracked .claude/explain/.
- Worktree I:/engram-qa/wt-before (old look, detached 642cc870e) and I:/engram-qa/engram-qa-20261227-034223 can be deleted.

## Verification state
- Run: each piece's vitest, tsc 0, crate tests by piece; after the master merge only src/components/slot and src/slots/library (1231 passed) and tsc.
- **Not run: /engram-qa, the whole vitest suite, the full CI run, the real app window.** Pictures come from the real frontend in headless Edge with made-up data.
- Failed under load and passed alone: ws_e2e case09, usage_service racing_replaces, a_bare_name_on_two_pcs, after_the_plugin_load.
- The whole-task review had one family only (「단독 family 리뷰 — cross-family 교차검증 없음」).
- Re-run: `npx tsc --noEmit`; `node scripts/affected-tests.mjs` and its lines; /engram-qa.

## Decisions
User decided: nothing new after the first message.
Claude decided, the user has to see: the switch turns Same network on only when no method is on, R31 says always (T-315, decision pending) · a General tab for the language · library rows 36 high · light and e-ink values, dim 50% (T-316) · the usage popup keeps the user's own table (ADR-0261 d5), VS Code's block layout is in the page as an alternative · the library detail pane keeps S25 PRD R15 · the quit question waits its second. Records: ADR-0546 - 0550.

## Stop conditions
A master merge · turning the PC link on at work · a screen change with no outside basis.

## Reference paths
- docs/process/S79-chrome-ui/ (trd.md, whole-review-findings.md) · docs/conventions/ui-rules.md R24 - R41 · docs/tracking.md T-315 - T-320 · docs/unverified-tests.md
- Before / after page: .claude/explain/2026-12-27-chrome-ui/index.html (untracked)
- Capture script: C:/Users/kimsunzun/AppData/Local/Temp/claude/s/232067084162/scratchpad/capture (session scratch; run: node capture.mjs <outDir> <theme>, vite on 1420)

## Resume command
`git status -sb | head -3; git log --oneline -5; cat docs/process/S79-chrome-ui/whole-review-findings.md`
