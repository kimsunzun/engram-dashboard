# S75 mobile client - stage 1 pieces P1 and P2 in, P3 (files to pc/) half way and uncommitted; designs of stages 2 and 3 reviewed; daemon piece L2a committed on its own branch

## What to know first
- The user went to sleep with a clear order: fix the structure, then make the phone the same as the PC app, then go on refactoring - without questions; do not stop to save at 70 %, just go on. The session was cut off by the usage limit twice, the work is not finished.
- Stages 1 to 3 need no approval. Ask before merging to master.
- **The working tree of engram-dashboard-wt-mobile holds piece P3 unfinished: 미커밋 and 게이트 미통과.** Its coder was stopped in the middle of moving files to `src-tauri/src/pc/`; whether it builds is not known. Go on from there, do not start over and do not commit it as it is.
- S79 (branch v0.5.0/feat/chrome-ui) is changing `src/`, the peer link, `peer_state.rs` and transport `iroh.rs`. What waits for its merge: `trd-port.md` section 6, `trd-phone-link.md` section 8.

## One-line status and next first action
- Next: (1) finish P3: brief I:/engram-spike/s75-notes/briefs/code-p3.md; tell the coder that the moves are partly done and that the first step is `git status` and `cargo check`. (2) QA of L2a in the other worktree (review PASS, QA not run). (3) Review and QA of P3, then P4 (TRD section 5), then one full review of the whole stage 1 and the GUI scenes of its section 6.
- Then: merge the daemon branch into the topic branch; stage 2 from `trd-port.md` (Q1 first); L4a, L1, L3, L4b, L5 as `trd-phone-link.md` section 8 orders them.

## Repo state (measured 20261227-115523)
- Topic branch v0.5.0/feat/mobile-client in I:/Engram/apps/engram-dashboard-wt-mobile: P2 = de60a9585; pushed up to 006a95ba9, later commits local. Uncommitted: P3 (about 43 deleted, 64 changed, new folder `src-tauri/src/pc/`) and, on purpose, three HTML pages in .claude/explain.
- Second branch v0.5.0/feat/mobile-client-daemon in I:/Engram/apps/engram-dashboard-wt-mobile-daemon: L2a = e019639fb, local, clean. It started from be0e5a5f0.
- `src-tauri/bindings/*.ts` and `gen/schemas` show as modified by line endings only.

## Verification state
- P1: review PASS, QA passed except known load flakes (npm: T-308 family; `diag_delayclose_lets_daemon_exit` once, 5 of 5 alone). P2: review PASS, QA PASS (shell 2564 passed / 9 ignored, real-daemon lane 6 of 6).
- L2a: deep review PASS after one round; the coder's own runs are green (daemon 1522, agent 1693, platform 278, cli 165, shell 2557). **QA not run.**
- P3: nothing run. **No GUI run of anything yet** (planned after P4).
- TRDs of stages 1 to 3: reviews passed; ADR-0551 to 0558 written, 0555 (terminal size) is Proposed = decision pending.
- Re-run: `cargo test -p engram-dashboard`.

## Failed approaches
- `git worktree add /i/...` with MSYS_NO_PATHCONV=1 lands in I:/i/...; use I:/ paths. Left over: worktree I:/i/engram-spike/s75-android (8 GB); its removal was refused by the safety check, the user has to run it.
- Android: `tauri android build` fails at its last step (symbolic link); way around in `trd-port.md` section 4.
- Loops of `git show` over all refs take over five minutes on this PC.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile status -sb | head -5 && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline -8 && git -C I:/Engram/apps/engram-dashboard-wt-mobile-daemon log --oneline -2`

## Decisions
### 사용자가 정한 것
- (묻지 않음) 이번 작업 순서 · 상황: 구조 승인 뒤 첫 세션 · 선택지 없음 · 고른 것 「구조 손보고 pc 하고 동일하게 일단 만들고 그 이후에 쭉 리펙토링하자.」 · 추천과 같음
- (묻지 않음) 70%에서 저장할지 · 상황: 자리 비움 규칙은 70%에서 저장 · 선택지 없음 · 고른 것 「70에 저장하지 말고 그냥 쭉 진행해 컴팩트해도되고」 · 추천과 —

### Claude decided (show the user in the closing report)
- A phone never changes a terminal's size, it scrolls sideways (ADR-0555, decision pending; the research recommended the smallest viewer).
- Besides registering phones and approving PCs, a phone may not change the PC's network settings or its key (ADR-0553, our addition).
- "Allow phones to connect" is a switch of its own; the PC's row for an asking phone shows the ID and no name until QR (ADR-0552).
- A phone restores its screen without asking; it asks only after two failed starts in a row (ADR-0557).
- The phone's key is a private file for now; Android Keystore before the app is handed out.

### Open
- Tracking items to add (numbers over all refs): `diag_delayclose_lets_daemon_exit` flaky under load · `build-plugins` makes `target/` before cargo, so CACHEDIR.TAG is missing and the shell real-daemon lane fails (added by hand here) · two new sightings for T-308 · Keystore for the phone's key · versions must be equal between phone and PC.

## Stop conditions
- Merging to master · opening phone access by default or without Add on the PC.

## Reference paths
- docs/process/S75-mobile-client/ (README, trd-structure, trd-port, trd-phone-link, android-spike) · docs/decisions/0551 to 0558 · docs/research/mobile-port-and-link-conventions-2026-12-27.md
- Outside the repo: I:/engram-spike/s75-notes (code maps, briefs, spike.diff), I:/engram-spike/s75-review (review texts)
