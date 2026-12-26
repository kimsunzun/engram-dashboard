# S75 mobile client - stage 1 (PC-only shell code to pc/) under way: piece P1 committed, P2 next; the TRDs of stages 2 and 3 are in review

## What to know first
- The user went to sleep with a clear order: fix the structure, then make the phone the same as the PC app, then go on refactoring - without questions. Later in the night: do not stop to save at 70 %, just go on, compacting is fine. The session was cut off by the usage limit, not finished.
- Stages 1 to 3 need no approval. Ask before merging to master.
- Another session (S79, branch v0.5.0/feat/chrome-ui) is changing the PC UI, the daemon's peer link, `peer_state.rs` and transport `iroh.rs`. The page (`src/`) and those files wait for its merge; `trd-port.md` section 6 and `trd-phone-link.md` section 8 say what can start before.

## One-line status and next first action
- Structure TRD reviewed (PASS), ADR-0551 written, Android spike done (one crate builds and runs on both), P1 of 4 coded, reviewed (PASS) and committed.
- Next: (1) finish QA of P1: shell real-daemon lane and mutation check (brief: I:/engram-spike/s75-notes/briefs/qa-p1.md). (2) Coder for P2: brief ready, I:/engram-spike/s75-notes/briefs/code-p2.md. (3) Then P3, P4 (TRD section 5), a full review of the whole stage, GUI scenes.
- In parallel: last delta re-review of `trd-phone-link.md` draft 3 (was stopped half way; brief rev-trd3-r3.md in the same folder; findings to settle in I:/engram-spike/s75-review/trd3-lead-r2.md) and a short confirmation of `trd-port.md` (its last 2 must and 1 recommended finding are written in, nobody has re-read them). After PASS: review record line, ADRs named in each Status line, then code.

## Repo state (measured 20261227-070552)
- Branch v0.5.0/feat/mobile-client, cut from the docs branch with origin/master 642cc870 merged in. Never pushed. Uncommitted on purpose: three HTML pages in .claude/explain (other products' screenshots). `src-tauri/bindings/*.ts` and `gen/schemas` may show as modified by line endings only.

## Verification state
- P1: shell package 2557 passed / 9 ignored (2566 names; 2564 before, 3 added, 1 dropped on purpose), base 111 passed, fmt, tsc, checks of dependants green. `npm test`: 5474 passed, 2 timeouts in `src/util/buildOutputCargo.test.ts` = the load flake T-308 (nothing under src or scripts changed). Re-run: `cargo test -p engram-dashboard`.
- **Not run for P1: shell real-daemon lane, mutation check.** No GUI run yet (planned after P4).
- TRD of stage 2: draft 3 plus fixes, not confirmed. TRD of stage 3: draft 3, re-review not finished. Neither may be coded from yet.
- Android: spike only, emulator only; no phone, no link, no keyboard test.

## Failed approaches
- `git worktree add /i/...` with MSYS_NO_PATHCONV=1 lands in I:/i/...; use I:/ paths. Left over: worktree I:/i/engram-spike/s75-android (8 GB); its removal was refused by the safety check, the user has to run it.
- `tauri android build` compiles, then fails at the symbolic link (Developer Mode off); the way around is in `trd-port.md` section 4. `emulator -no-window` hangs; start the headless qemu directly (`android-spike.md` 4).
- Asking a snapshot tree with GIT_INDEX_FILE exported before `rev-parse --git-path index` gives a wrong tree.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile status -sb && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline -12`

## Decisions
### 사용자가 정한 것
- (묻지 않음) 이번 작업 순서 · 상황: 구조 승인 뒤 첫 세션 · 선택지 없음 · 고른 것 「구조 손보고 pc 하고 동일하게 일단 만들고 그 이후에 쭉 리펙토링하자.」 · 추천과 같음
- (묻지 않음) 70%에서 저장할지 · 상황: 자리 비움 규칙은 70%에서 저장 · 선택지 없음 · 고른 것 「70에 저장하지 말고 그냥 쭉 진행해 컴팩트해도되고」 · 추천과 —

### Claude decided (to show the user in the closing report)
- A phone never changes a terminal's size, it scrolls sideways (decision pending; the research recommended the smallest viewer).
- Besides registering phones and approving PCs, a phone may not change the PC's network settings or its key (our addition).
- "Allow phones to connect" is a switch of its own. The PC's row for an asking phone shows the ID, no phone name, until QR.
- A phone restores its screen without asking; it asks only after two failed starts in a row.
- The phone's key is a private file for now; sealing with Android Keystore before the app is handed out.
- Discarded: a shared-shell crate, an own Android build without the Tauri CLI, resuming output in stage 3 (breaks ADR-0046).

## Stop conditions
- Merging to master · opening phone access by default or without Add on the PC.

## Reference paths
- docs/process/S75-mobile-client/: README.md, trd-structure.md, trd-port.md, trd-phone-link.md, android-spike.md · docs/decisions/0551-*.md · docs/research/mobile-port-and-link-conventions-2026-12-27.md
- Outside the repo: I:/engram-spike/s75-notes (code maps, briefs, spike.diff), I:/engram-spike/s75-review (review texts)
