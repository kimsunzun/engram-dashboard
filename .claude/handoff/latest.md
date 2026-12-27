# S75 mobile client - the phone app starts on Android and connects to a PC's daemon on the emulator; next: close the review of L4, then the page work after S79 is in master

## What to know first
- The user's order (2026-12-27): build it all without questions, refactoring comes after that. Stages 1 to 3 need no approval. **Ask before merging to master.** The user asked for this handoff and is around.
- **This PC is on a workplace network.** No switch or connection method of PC or phone linking is ever turned on here, not even in a test data folder. Link tests run on 127.0.0.1 only: a debug daemon with `ENGRAM_DEV_PEER_LOOPBACK=1`, the emulator reaches it as 10.0.2.2.
- **A real phone is plugged in now and then ("unauthorized"): never address it.** Name the emulator in every adb call.
- Do not touch without the user's answer: `CLAUDE.md` (two lines, see Open) and the missing `applicationIdSuffix = ".dev"` in `src-tauri/gen/android/app/build.gradle.kts` (removed 2026-12-27 17:44 by someone unknown, no worker of ours did it).
- The user reads short Korean status answers and asks "is it running?" when a turn ends silently: say what runs in the background.

## One-line status and next first action
- Stage 1 done. Stage 2: Q1 and Q2 in. Stage 3: the daemon side (L1, L2a, L3) done; L4 (the phone's shell) committed as a snapshot with **review findings open**.
- **Next:** (1) spawn a fresh coder with I:/engram-spike/s75-notes/briefs/code-l4-r1.md (complete, 11 items), then re-review (lead reviewer, fresh; findings in I:/engram-spike/s75-review/l4-lead.md and l4-codex.md), then QA of L4. (2) When S79 is in master: one merge of origin/master into the topic branch and of the daemon branch into it. Expect conflicts where master split files (S82: `daemon connection_core.rs`, `layout/apply.rs`, `layout/window_ctl.rs`, `layout/commands.rs`; its notes "where the split code went" are on master, docs/process/S82*); a trial merge of S79's head into the daemon branch showed four conflicts (docs/human/architecture.html, docs/tracking.md, layout/apply.rs, layout/window_ctl.rs). (3) Then Q3 (touch layer, trd-port.md section 5) and L5 (page of the phone link, trd-phone-link.md section 7), with mocks shown to the user first (CLAUDE.md "Conventions first"). (4) Full review of stages 2 and 3, a full CI run, then ask about master. (5) Stage 4 and refactoring with the user.

## Repo state (measured 20261227-222756)
- I:/Engram/apps/engram-dashboard-wt-mobile · v0.5.0/feat/mobile-client at 6355d526f, pushed; 32 behind and 45 ahead of origin/master before this handoff commit. Uncommitted on purpose: three HTML pages in .claude/explain (other products' screenshots).
- I:/Engram/apps/engram-dashboard-wt-mobile-daemon · v0.5.0/feat/mobile-client-daemon at 3a95a9b8e, pushed, clean. It holds the topic branch up to Q1 and S79's branch as of 3975e325c; not Q2, not the newest S79.
- S79 (v0.5.0/feat/chrome-ui) is finished with a report for the user and **not in master**.
- `target/debug` of both worktrees was deleted at this handoff (disk): the first build is cold. `src-tauri/bindings` and `gen/schemas` often show as modified by line endings only.
- Nothing is running.

## Verification state
- Stage 1: whole review PASS; QA PASS (GUI on Windows; tray clicks not run, see docs/unverified-tests.md).
- Q1 + Q2: reviews PASS; QA: shell 2605, page 5525, agent 1702, daemon 1522 tests, all gates, Android checks, PC scenes, a release APK for x86_64 on the emulator. **One defect:** on the phone the restore question drops the first tap (old modal guard re-arms on window focus); S79 replaces that guard (ADR-0547), check again after its merge. Re-run: `cargo test -p engram-dashboard`, `npm test`.
- L1 + L3: deep review PASS after one round; QA PASS (daemon 1613, transport 533, one known failure fixed on S79). L2a: deep PASS, QA passed.
- **L4: 게이트 미통과 - lead PASS with recommendations, Codex FIX; no checker, no fix round, no QA.** Coder's runs green (shell 2621, daemon 1609, transport 533); emulator against a real dev daemon: add 2.9 s, remove 1.1 s, access off / on, restart, airplane mode, background.
- Not verified anywhere: a real phone, relay, finding a PC on the same network, two PCs with this code, Android below API 35, iOS, a full CI run (affected-tests asks for one because of .gitattributes), the new CI job `android`.

## Failed approaches
- `git worktree add /i/...` with MSYS_NO_PATHCONV=1 lands in I:/i/...: use I:/ paths. The worktree I:/i/engram-spike/s75-android is left (its target was deleted); its removal was refused by the safety check, the user has the command.
- `tauri android build` ends at a symbolic link; `scripts/build-android.mjs` handles it. `emulator -no-window` hangs: docs/workflow/android.md has the way that works.
- The emulator's Wi-Fi refuses batched UDP sends: batching is off on Android, else the first connection of every start stalls.
- Tests under load fail by time (T-308, T-321, T-322, T-327, ws_e2e case09, control_send with a real claude): named, not rerun until green.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile fetch && git -C I:/Engram/apps/engram-dashboard-wt-mobile status -sb | head -4 && git -C I:/Engram/apps/engram-dashboard-wt-mobile-daemon log --oneline -2 && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline -3 origin/master`

## Decisions
### 사용자가 정한 것
- (묻지 않음) 이번 작업 순서 · 상황: 구조 승인 뒤 첫 세션, 코드 없음 · 선택지 없음 · 고른 것 「구조 손보고 pc 하고 동일하게 일단 만들고 그 이후에 쭉 리펙토링하자.」 · 추천과 같음
- (묻지 않음) 컨텍스트 70%에서 저장할지 · 상황: 자리 비움 규칙은 70%에서 저장 · 선택지 저장 / 안 함 · 고른 것 「70에 저장하지 말고 그냥 쭉 진행해 컴팩트해도되고」 · 추천과 —
- (묻지 않음) 만드는 것과 리팩토링의 순서 · 상황: 구조 정리 3조각 진행 중, 확인은 가상 폰으로 한다고 설명한 뒤 · 선택지 없음 · 고른 것 「ㅇㅇ 그럼 일단 쭉 만들어줘. 이후에 리팩토링 할게」 · 추천과 같음
- (묻지 않음) 빌드 캐시 정리 · 상황: I: 드라이브 102GB 남음, 여러 세션의 빌드 폴더가 있음 · 선택지 지움 / 안 함 · 고른 것 「캐싱 정리해줘.engram 에서 필요없는 캐싱들 지우면 될듯.」 · 추천과 —
- (묻지 않음) 핸드오프 시점 · 상황: 두 조각이 도는 중 · 선택지 없음 · 고른 것 「핸드오프 괜찮아지는 시점에 핸드오프 하면 될듯.」 · 추천과 —

### Claude decided (show the user in the closing report)
- A phone never changes a terminal's size, it scrolls sideways (ADR-0555 Proposed, T-326; the research recommended the smallest viewer). Asked once, not answered.
- A phone may not change the PC's network settings or its key; "Allow phones to connect" is a switch of its own; the PC's row for an asking phone shows the ID, no name, until QR (ADR-0552, 0553).
- A phone restores without asking; it asks only from three unsettled starts in a row (ADR-0557, 0561). Accepted: a state that freezes the page later than 10 s after the start comes back without a question.
- The phone's key is a private file for now (T-325); an unreadable key is left alone and reported. A phone's name may contain spaces.
- Versions of phone and PC must be equal for now (T-324).
- Caches deleted on the user's word: debug builds of wt4 and flake-probe-target, the spike's and our own targets. Left: engram-dashboard (60 GB) and wt2 (83 GB), used the same day.

### Open (asked, not answered)
- May the two folder-rule lines go into `CLAUDE.md`? "Modules", shell line: "One crate for PC and phone: PC-only code = src/pc/, phone-only code = src/mobile/; shared code names neither (ADR-0551)." · "Platform neutrality": "desktop / mobile pick a module of the shell and are named in its lib.rs only (ADR-0551)."
- Did the user remove the `.dev` line? Without it a debug app replaces a release app (ADR-0556 decision 4).
- mDNS asks about every 0.7 s while "Same network" is on, also when connected (battery): item 10 of the L4 brief.
- QA could not test: the phone's terminal content after a PC resize (L5).

## Stop conditions
- Merging to master · opening phone access by default or without Add on the PC · anything that opens a port or announces on this network.

## Reference paths
- docs/process/S75-mobile-client/ (README, trd-port, trd-phone-link, android-spike) · docs/decisions/0551 to 0558, 0561 · docs/workflow/android.md · docs/research/mobile-port-and-link-conventions-2026-12-27.md
- Outside the repo: I:/engram-spike/s75-notes/briefs (all briefs), I:/engram-spike/s75-review (reports and reviews; l4-*.md, qa-q-report.md), I:/engram-spike/s75-l4 (second AVD, logs, pc.mjs that adds a phone like the PC app)
