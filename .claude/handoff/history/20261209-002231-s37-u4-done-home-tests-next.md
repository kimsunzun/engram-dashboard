# Handoff: S37 PC-link UI — U4 done (U4b, U4d, cross-family fix round), all pushed; next session = home tests + batched questions + skipped GUI checks

## Know first
- User is Korean, wants SHORT replies, conclusion first; never coin words. User will handle the batched questions **at home** and start testing/checks in the next session ("다음세션에서 테스트 및 확인 등 들어갈게").
- **Network rule:** home/real-network checks run only when the user says 「집이니깐 준비됐고 테스트하자」. On the company PC: "Connect with other PCs" stays OFF, never "Allow new PCs", answer approvals Deny.
- **Both home PCs must build this same branch** (v0.5.0/feat/multi-daemon, PROTOCOL_VERSION 11 since U2b). Get it with `git fetch origin && git switch v0.5.0/feat/multi-daemon && git pull`. master merge comes after home tests (handbook: push → CI green → --no-ff merge; merged branches are kept, not deleted).
- **Codex (cross-family)** is back but its plan limit is small: today 17 calls (~2M uncached tokens, 7 in parallel) hit the limit once (recovered 16:47). Spread calls; give code-only diffs; doc/reference reviews stay Claude-only (review binding, user 2026-12-01). The "resumed thread re-reads everything" claim was WRONG (rollouts show ~96% cache hits) — do not repeat it; cost cause not established.
- **Disk:** C: filled twice today with QA cold builds (worktree + baseline). Put QA worktrees/target dirs on I: (≈295 GB free), one cold build at a time.
- **GUI QA practicalities:** debug app is single-instance; vite fixed on 1420; wt2's vite held 1420 all day (auto-mode classifier refused killing it). Release build ≈17–20 min. Real input only while an Engram window is foreground.
- QA workers stall (600 s no output) on long sleeps — tell them to poll ≤ 30 s per call and print each call.

## One-line state · next first action
S37 PC-link UI U1–U4 Implemented and pushed (HEAD ccda3c85 before this handoff commit). Next session (user at home): (1) batched questions below, one by one with a scene each; (2) home tests from docs/unverified-tests.md (`home …` rows) — only after the user's 「테스트하자」; (3) the GUI checks skipped today ("any PC" rows added for U4b, U4d, the fix round) when the user allows the screen. U5 (agent tree grouping) waits for S25's screen stage merging to master. Parent trd.md U5 (two-PC check) = the home tests.

## Repo state (measured 20261209-002231)
- Branch v0.5.0/feat/multi-daemon == origin (0 ahead / 0 behind) at ccda3c85 before this handoff commit. Untracked: .claude/explain/ (mocks; keep). Local-only review material: .claude/review-tmp/ (s37-u4/, s37-codex/ — briefs, diffs, Codex verdict files).
- Worktree I:/Engram/apps/engram-dashboard-s37merge is gone. I:/Engram/apps/engram-dashboard-wt-checklist still exists (removal needs user OK). wt2 is now on v0.5.0/fix/t188-load-flakes-2 (another session's).
- Engram repo (I:/Engram): master ahead 8 of origin (feedback/insights commits, not pushed by protocol). Uncommitted there: core/claude-global-shared/settings.json (M) and hooks/remote-tool-site-guard.js (??) — NOT this session's; do not touch.

## Verification state
Commits this session (all pushed):
- 581df4b9 checklist: 6 S37 rows PASS on a release build (real input).
- 689d7a21 U4b add/edit dialogs: review deep Claude-only (단독 family) PASS r3; QA PARTIAL (full regression PASS, mutation 2/2; GUI skipped by user). Later Codex: u4b re-review PASS.
- 3faffa53 U4d PeersSlot removal: review deep (Claude lead + lens + Codex) PASS r2; QA FAIL-unlabeled (T-191 flake), otherwise PASS; mutation not run; GUI skipped.
- 135c52bc daemon cross-family fixes (P1/P2/P3): Codex + Claude concurrency PASS; QA FAIL-labelled (T-192 flake unlabeled-but-baseline-passes, T-193 FAIL(선재)); mutation not run.
- 12f32503 shell/frontend cross-family fixes (U3/U4a/U4b/U4c): Claude PASS r3, Codex u3/u4b PASS, u4a/u4c held as classes; QA PARTIAL (workspace 8029, frontend 3340, gates 34/34, mutation 2/2; GUI skipped).
- 946373c2 ADR-0474 (Proposed). ccda3c85 TRD U4 Implemented + README.
- claude/codex lanes PASS on 689d7a21 (lanes.tsv updated) — the P3/U4c 결정 대기 for lanes is closed.
Unverified (not run): all GUI scenes since U4b (checklist "any PC" rows); all home/two-PC rows; mutation for U4d and the daemon fix round.
Re-run: QA via /engram-qa (binding .claude/skill-bindings/qa.md); frontend `npx vitest run src`; shell `cargo test -p engram-dashboard --test lib_unit --test layout_commands --test layout_apply`; daemon `CARGO_INCREMENTAL=0 cargo test -p engram-dashboard-daemon -- --test-threads=4`.

## Failed approaches (do-not)
- Do not build QA worktrees/baselines on C: (filled to 0 twice; os error 112). Use I:.
- Do not launch Codex before the quota recovery time (launched 2 min early → 4 failures).
- Do not keep fixing instances of a class that recurs in consecutive review rounds — hold it (done for T-196, T-197, T-198).
- Do not let a QA worker wait silently > 60 s (stream watchdog kills it).
- Do not kill another worktree's vite/app without the user's explicit OK — even then the auto-mode classifier refused (`taskkill /PID 28436`: "Permission for this action was denied by the Claude Code auto mode classifier. Reason: [Destructive or Unwanted Actions]").

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -8 && git -C I:/Engram/apps/engram-dashboard status -sb`

## Decisions
User decided:
- (묻지 않음) 체크리스트 실측 · 상황: 이 PC에서 돌릴 S37 행 10개 · 선택지 없음 · 고른 것 「지금 돌려.그리고 쭉쭉 진행 ㄱㄱ」 · 추천과 —
- (묻지 않음) QA 순서 · 상황: 다른 작업이 GUI를 기다림 · 선택지 없음 · 고른 것 「다른쪽이 니 qA 기다리고 있다니깐.」 · 추천과 — · 조건: 「QA 다 끝나면 얘기해」
- wt2 vite 종료 · 상황: wt2 vite가 1420을 쥠, 다른 worktree 프로세스 · 선택지 끈다 / 그대로(release) ★ · 고른 것 「꺼 wt가 너 기다리는중이야」 · 추천과 갈림 · 근거: 「wt2가 너 기다리는중이야」 (분류기가 거부해 실행 못 함)
- (묻지 않음) GUI QA 연기 · 상황: 다른 작업이 화면 사용 · 선택지 없음 · 고른 것 「너 QA 오래걸리면 다른 곳부터 먼저할게」 · 추천과 — · 조건: 「끊기 애매하면 계속하고」
- (묻지 않음) GUI QA 생략 · 상황: U4b 이후 GUI 확인 대기 · 선택지 없음 · 고른 것 「테스트 제끼고 하던거 마저 이어서 진행해.」 · 추천과 —
- (묻지 않음) Codex 재사용 · 상황: Codex 한도 회복 · 선택지 없음 · 고른 것 「다음에는 codex도 돌려.」 · 추천과 —
- claude/codex 실행 검사 · 상황: P3·U4c 레인 미실행, 토큰 비용, 이전 분류기 거부 · 선택지 돌린다 ★ / 안 함 · 고른 것 「ㅇㅇ 진행해.」 · 추천과 같음
- (묻지 않음) 질문 처리 시점 · 상황: 결정 대기·질문 약 17건 · 선택지 없음 · 고른 것 「쌓인 질문처리는 집에서 할게」 · 추천과 — · 조건: 「일단 쭉쭉진행해」
- (묻지 않음) 문서 리뷰 Codex 제외 재확인 · 상황: Codex 한도 · 선택지 없음 · 고른 것 「문서는 그냥 재껴도 된다고 했었잖아」 · 추천과 —
- (묻지 않음) 핸드오프 시점 · 고른 것 「그럼 핸드오프 하자. 다음세션에서 테스트 및 확인 등 들어갈게」 · 추천과 —
Claude decided:
- U4b/U4d/daemon fix/FE fix reviews at deep (trust boundary; persisted/wire compat); Codex for U4d and all fix rounds.
- Moved past provisionally: T-191 (shell flake), T-192 (daemon flake, baseline passed, 5/5 alone), T-193 (platform FAIL(선재)); recorded in docs/tracking.md.
- ADR-0474 (shell keeps the last relayed peer state; pages read it after attaching; no peer.list at boot) — status Proposed: the user's to confirm.
- No separate ADR-0410 amendment: ADR-0468 already amends it (TRD D7).
- U4 hardened in the TRD although held items remain (they live in tracking + §7).
- Codex token-threshold change proposal withdrawn (evidence wrong).

## Batched user questions (ask one by one, each with a scene; at home)
1. U4a draft model — keep? (§7 M2)
2. U4c popup key/engage rule M3 + held class: Deny/✕/Esc can act before the attention hold commits; + T-197 popup answered-dialog lifecycle (old reply clearing a newer answer; failure before row-removing push shows only until that push); ✕ = Close in the failure state (ADR-0468 d2 amend if kept).
3. T-198 PC tab answer/read ordering (pre-open broadcast discards the confirmed answer; in-flight read replaces it).
4. T-196 endpoint start vs switch-off races (brief, listed PCs only).
5. T-195 + reconnect-vs-popup debounce + daemon restart opening the OS dialog before the app reconnects.
6. T-190 add dialog shows only [Close] (no [Cancel]) when the link goes down while waiting.
7. Drafted copy: pcLink.dirtyHint, undo, moreWaiting, popupClose, systemQuestions, noPcs, nearbyNone, knockLast, sameRelayNote, newKeyTitle/newKeyConfirm, 「설정 열기」/「설정」, incoming 「무시」, acceptNew body, pcLink.noEntry, pcLink.readFailedStale; Korean particle in approved copy 「「{name}」를 제거…」 / 「{name}」로 (을/으로 after a consonant).
8. PRD O25 class (A cards + popup, built) vs (B rows only); P2 refused link-up closing the window.
9. U4b coder choices: Esc/backdrop off while adding/waiting/cancelling; [Add] hold also on ID change/box move; no auto-close after "no response" (now closes on later online); remove failures other than NOT_FOUND/CONFLICT show text + [Close].
10. ADR-0474 confirm; settings.open --tab optional + pending answer (ADR-0462 d3 to amend).
11. Checklist row "Real Quit with a question open → OS dialog within 60 s": code says tray Quit stops the daemon too — fix the expectation?
12. Flakes T-191..T-194: fix now or later?
13. Unfixed 권장 (fix any?): buttons swap meaning in place in the add dialog; brief endpoint restart leaves the add dialog in "down"; no timeout on a lost reply (modal can't close); nearby changes bypass the trailing notification window; failed bind publishes an error for changed settings; quick_binds abort path untested; add/edit lead() checks the inner box, not the scroll box (focus can jump into a field).
14. Dock target only on a tab head (Chrome accepts anywhere) — tracking item?
15. Per-worktree debug identifier/port tracking item.
16. Older PRD opens: O1 (25 s wait), O20, O21/O22, O23, O24; OS host name announced by default; peer.redial no rate limit.
17. Remove worktree I:/Engram/apps/engram-dashboard-wt-checklist?

## Stop conditions
- Before any home/real-network test: wait for the user's 「테스트하자」 at home.
- Before killing/touching another worktree's processes: ask (and expect the classifier to refuse).
- Before running claude/codex lanes again: the approval was for this session.

## Reference paths
- docs/unverified-tests.md (To test: "any PC" GUI rows for U4b / U4d / fix round; `home …` rows)
- docs/tracking.md T-190 – T-198
- docs/process/S37-multi-daemon/trd-pc-link-ui.md (§6 U4 Implemented, §7 Main decided / Open) · trd.md (U5 two-PC check)
- docs/decisions/0468, 0474
- .claude/review-tmp/s37-codex/*-verdict.md (Codex findings per piece), triage-brief.md
