# Handoff: S37 PC-link UI — U2b P1–P3, U3, U4a, U4c committed and pushed; next U4b (add/edit dialogs) then U4d (Peers removal); user questions batched for U4 close

## Know first
- User is at the PC (company, managed network). Korean, SHORT replies, conclusion first; never coin words. User asked: questions are NOT to be asked one by one mid-work any more — 「그냥 나중에 한꺼번에 처리할까?」 → batch them at U4 close (list below), with a scene example each.
- **Network rule:** home/real-network checks run only when the user says 「집이니깐 준비됐고 테스트하자」. QA on this PC keeps "Connect with other PCs" OFF, never presses "Allow new PCs", answers approvals Deny. TRD §5 has the QA-scope note.
- **User checklist:** docs/unverified-tests.md (To test / Done / Not testing; Where column; rows short: How to check = pass condition). Add rows for anything QA could not run (qa binding 「사용자 체크리스트」; implement binding 「사용자 체크리스트」 now in master). Rows run only when the user asks.
- **Codex (cross-family) out of quota until 2026-12-10 18:40 (KST).** Every review today was Claude-only: label 「단독 family 리뷰 — cross-family 교차검증 없음」. After 18:40 on 12-10: run a Codex review over the S37 range done today (P1 ae329afb..U4c cbf3f8a2, or per piece) AND the claude/codex QA lanes that the qa binding triggers for daemon lib.rs / control/** (P3 and U4c committed with lanes 결정 대기). The auto-mode classifier denied running the lanes from a worker — ask the user for permission when running them.
- **GUI QA practicalities:** debug app is single-instance per identifier across worktrees and vite is fixed on port 1420 — another worktree's debug app or vite blocks QA. wt2's vite (PID was 28436) held 1420 today → QA used a RELEASE build (≈20–23 min). If the Windows session is locked, GUI checks become DOM/CDP only (PARTIAL). When the user is at the keyboard, tell QA to prefer CDP and never send real input while a non-Engram app is in front (a visual pass today took the user's WezTerm keystrokes — told the user; feedback filed in engram-qa feedback.md).
- Long-lived workers of this session are gone with it; start fresh workers next session.

## One-line state · next first action
S37 PC-link UI: U1, U2a, U2b P1–P3, U3, U4a, U4c committed and pushed (HEAD cbf3f8a2). Next: **U4b — add and edit dialogs** (TRD §4-5, M5, M6, M9, M19, M21, M25; seam = PcDialogHost in src/slots/settings/pcLink/PcDialogs.tsx — read its head promise: portal on the modal stack (components/ui/modalStack useModalLayer), pauseKeybindings(), Tab trap, capped size, React event stops at the overlay, primary-button backdrop with preventDefault, [Add] held 1 s after open and prefill change, full grouped ID shown). Then **U4d** — remove SlotContent::Peers everywhere + PeersSlot.tsx/.test + slot.fill.peers + menu/hideOn words + unused peers.* keys (keep keys PcConnectionTab reuses: loading/readFailed, save, apply, cancel, copy, knockCount, regenerated, endpointError, state/online words, answer labels), catalog 29, AC1's "SLOT_CONTENT_TYPES refuses peers", architecture.md frontend/shell bullets, ADR-0410 amendment; also fix the two U3 visual defects (light scrollbar in the settings panel in dark theme — color-scheme; "Right-click menu / Coming soon" wraps in the narrow tab list). Then the U4 closing report with the batched questions. U5 waits for S25.

## Repo state (measured 20261208-030304)
- Branch v0.5.0/feat/multi-daemon == origin (0 ahead / 0 behind) at cbf3f8a2 before this handoff commit. Untracked: .claude/explain/ (mocks; keep). Local-only review material: .claude/review-tmp/ (s37-u2b1, s37-u2b2, s37-u2b3, s37-u3, s37-u4 — briefs and TRD/PRD excerpts; trd-u4-excerpt.md and prd-u4-excerpt.md are the U4 coder material).
- master: merged S56 user-checklist twice today (1ade1570, 6a383e3b), pushed. Branch v0.5.0/docs/user-checklist has its worktree at I:/Engram/apps/engram-dashboard-wt-checklist (can be removed; user OK needed? it is main's own — remove with git worktree remove when convenient).
- Old temp worktree I:/Engram/apps/engram-dashboard-s37merge still exists (removal needs user OK, from the previous handoff).
- Engram repo (I:/Engram): two feedback commits today (engram-implement binding-sync gap 2nd occurrence; engram-qa live input), not pushed (feedback protocol: commit only).

## Verification state
- P1 440e8056: review PASS (Claude only); QA PARTIAL (visual + engram help through an agent not run).
- P2 98bf84f1: review PASS; QA PASS (workspace 7979, frontend 3140, mutation 2/2).
- P3 ebe6c708: review PASS; QA PARTIAL — claude/codex lanes not run (결정 대기).
- U3 c14011a0: review PASS (after 1 must fix); QA PARTIAL (locked session) → visual pass 2026-12-08 PASS on all 7 checks (release build of 0b013e10; rows moved to Done).
- U4a 0b013e10: review PASS after 4 rounds (draft/turn-on class → model replaced); QA FAIL → fixed → PASS-equivalent PARTIAL (visual items later passed in the visual pass).
- U4c cbf3f8a2: review PASS (lens record-only must handled in TRD M3 note); QA PARTIAL — lanes not run; "{n} more waiting" not set up; real input rows in checklist; finding: daemon restart with a pending question opens the OS dialog before the app reconnects (TRD Open, default accepted).
- Re-run: QA via /engram-qa (binding .claude/skill-bindings/qa.md); quick daemon: `CARGO_INCREMENTAL=0 cargo test -p engram-dashboard-daemon link::peer -- --test-threads=4`; frontend: `npx vitest run src/slots/settings`.
- Known flakes recorded under tracking T-167 (frontend suite under load seen once; daemon every_frame_is_checked… seen once).

## Failed approaches (do-not)
- Do not let a switch carry typed values (U4a: three review rounds kept finding new instances) — current model: unapplied value blocks every turn-on control; Apply/Undo.
- Do not move focus to a button automatically in the approval popup (typing for main denies unseen questions).
- Do not read peer.list at boot (creates this PC's identity — ADR-0389 d3); boot reads the shell's cached peer state (peer_state_cached).
- Do not run a GUI QA from the main tree while a coder edits it — use a worktree of a commit.
- QA briefs: check the qa binding lane table for daemon lib.rs / control/** (P3 brief missed it).

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -8 && git -C I:/Engram/apps/engram-dashboard status -sb`

## Decisions
User decided:
- (묻지 않음) 실측 시점 · 상황: 회사 PC·관리 망, 두 PC 실측 필요 · 선택지 없음 · 고른 것 「어쨋든 실측은 내가 집이니깐 다 준비됐고 테스트하자 하지 않으면 진행하지 말고」 · 추천과 — · 근거: 「보안에 뭔가 문제될것같은 부분은 집에서 하는게 좋을것같은데」
- (묻지 않음) 사용자 체크리스트 · 상황: QA 미검 항목이 보고에만 남아 사라짐 · 선택지 없음 · 고른 것 「내가 해야될 체크리스트가 어디 저장됏으면 좋겠음」 · 추천과 — · 근거: 「내가 실측하는걸 그 시간에 바빠서 못할때가 많아서」 · 조건: 「이건 전체 다 포함이야」
- (묻지 않음) 체크리스트 배포 · 상황: 파일이 S37 브랜치에만 있었음 · 선택지 없음 · 고른 것 「체크리스트는 푸쉬해놔. 다른 곳에서도 쓰게」 · 추천과 —
- (묻지 않음) 체크리스트 3구역 · 상황: 완료 행은 지우는 규칙이었음 · 선택지 없음 · 고른 것 「테스트 해야될거, 확인된거, 내가 봤지만 테스트 안하는것 이렇게 3가지로 구분하면 되려나?」 · 추천과 — · 조건: 실패는 tracking T- 로(Claude 보탬, 사용자 「ㅇㅇ 알아서 해」)
- (묻지 않음) 체크리스트 형식 · 상황: 행이 자세함 · 선택지 없음 · 고른 것 「너가 알아서해. 그냥 효율적으로」 · 추천과 — · 근거: 「어차피 내가 안보고 너가 펼쳐보면 되는거임」
- Codex 공백 처리 · 상황: Codex 한도 12-10 18:40까지, full/deep 리뷰에 cross-family 필요 · 선택지 Claude 대체(라벨) ★ / 기다림 · 고른 것 「ㅇㅇ 알아서 해. 작업은 쭉 이어서 진행하고.」 · 추천과 같음
- (묻지 않음) push · 고른 것 「푸쉬는 알아서 하고」 · 추천과 —
- (묻지 않음) 스킬 팩토리 통지 · 고른 것 「스킬 팩토리에 한번 노티해」 · 추천과 —
- master 머지(체크리스트 바인딩 후속) · 상황: 자동 모드 분류기가 거부 · 선택지 머지 ★ / 보류 · 고른 것 「머지는 하고 하나씩 펼쳐봐 질문은.」 · 추천과 같음
- (묻지 않음) 질문 처리 방식 · 상황: 진행 보고에 질문이 묻힘 · 선택지 없음 · 고른 것 「그냥 나중에 한꺼번에 처리할까?」 · 추천과 —
- (묻지 않음) 화면 확인 시점 · 고른 것 「어쨋든 테스트 쭉해 지금 잠금 없으니」 · 추천과 —
- (묻지 않음) 핸드오프 시점 · 고른 것 「적당히 끊을 때 되면 핸드오프해」 · 추천과 —
Claude decided (provisional, all 결정 대기 in commits / TRD notes; raise at U4 close):
- U4a draft model: unapplied ② / ⑤ value disables every turn-on control (switch on, method on, Allow new PCs) with 「입력한 값을 먼저 적용하거나 되돌리세요.」 + Undo; drafts changed elsewhere dropped (TRD M2 note; toggles-at-once pattern from memory, 미검).
- U4c popup keys: focus on the dialog box; Enter/Space/Esc nothing until engaged (pointer press inside, Tab after 1 s); ✕ and plain no mouse-held 1 s after attention events; narrows ADR-0468 d2 (TRD M3 note; held class: Tab-for-main after 1 s, activating click, no keyboard hint).
- Turn-on direction held 1 s like answers (ADR-0463 d4).
- settings.open --tab optional (TRD §3-3; ADR-0462 d3 to amend); raise failure after the tab is shown = INTERNAL.
- U2b-P2: PRD O25 proposed fixes built (teardown closes the window; cards wait for the app; approved IDs not re-admitted; no reserved-ID set — ADR-0466 d6 says "reserved", to amend).
- Peer-state cache in the shell instead of a boot peer.list (no identity at first run).
- Visual pass used a release build because wt2's vite held 1420.

## Batched user questions for U4 close (each with a scene; ask one by one AFTER the closing report)
1. U4a draft model (above) — keep?
2. U4c popup key/engage rule (above) — keep, and amend ADR-0468 d2?
3. Drafted copy: pcLink.dirtyHint 「입력한 값을 먼저 적용하거나 되돌리세요.」, undo 「되돌리기」, moreWaiting 「{count}건 더 대기 중」, popupClose 「닫기(거부)」, systemQuestions 「이 PC에 대한 질문」, noPcs, nearbyNone, knockLast, sameRelayNote, newKeyTitle/newKeyConfirm, U3 「설정 열기」/「설정」, incoming card title reuse + third label 「무시」 (P2), acceptNew body.
4. PRD O25 class: (A) cards + popup (built) vs (B) rows only; plus the provisional sub-items.
5. Reconnect vs popup (short app↔daemon drop → question goes to OS dialog, then waits up to 60 s) — debounce?
6. Daemon restart with a question pending opens the OS dialog before the app reconnects — accept or add a start grace?
7. Dock target: a tab dropped on the empty part of a tab row does not dock (only on a tab head) — Chrome accepts anywhere; tracking item?
8. Tracking item for running debug apps from several worktrees at once (per-worktree identifier and port)?
9. Older PRD opens: O1 (add wait 25 s), O20 (unblock UI for deny-and-stop), O21/O22 defaults, O23 (mDNS announces ID + LAN addresses), O24 (「연결 요청됨 · 상대 수락 대기」 not always true); OS host name announced by default; peer.redial has no rate limit.
10. Removal of worktrees: I:/Engram/apps/engram-dashboard-s37merge and I:/Engram/apps/engram-dashboard-wt-checklist.

## Stop conditions
- Before any home/real-network test: wait for the user's 「테스트하자」 at home.
- Before running the claude/codex QA lanes: ask (classifier denied a worker).
- Do not touch other worktrees' processes (wt2/wt3) — ask the user.

## Reference paths
- docs/process/S37-multi-daemon/trd-pc-link-ui.md (§4-5 dialogs, §6 U4, §7 M-notes and Open) · prd-pc-link-ui.md
- .claude/review-tmp/s37-u4/{trd-u4-excerpt.md, prd-u4-excerpt.md, coder-u4a-brief.md, coder-u4c-brief.md}
- src/slots/settings/pcLink/{PcConnectionTab.tsx, PcDialogs.tsx (U4b seam + rules), peerUi.tsx, ApprovalPopup.tsx} · src/components/ui/modalStack.ts · src/commands/keybindings.ts (pauseKeybindings)
- docs/unverified-tests.md
