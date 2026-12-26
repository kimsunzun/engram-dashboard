# Handoff: S37 PC-link follow-ups merged to master; S69 (T-227 error box) opened — on load, tell the user the open list below

## Know first
- **The user will load this without a question** (「다음에 내가 무지성 핸드오프 로드 할텐데 그때 너가 이런이런 이슈있고 확인해야된다고 얘기 꺼내면 될듯.」). After the load report, bring up "To raise on load" yourself — Korean, one line per item, ask only one question.
- Push is standing-approved; a master merge needs the user's approval each time. Artificial load tests need approval.
- Conventions: basis = mainstream apps the user knows (Windows, macOS, Chrome, VS Code, GitHub). The user reads short answers; answer the asked thing first.
- Company PC: keep "Connect with other PCs" off. QA at full regression pegs the CPU and the session has dropped; use `-j 4`, `--test-threads=4`, `--maxWorkers=4`, no parallel builds.

## One-line status · next first action
S37 merged (master f729877a, 2026-12-22). Now on v0.5.0/fix/approval-failure-box (S69) with docs only. Next first action (proposal): check the master CI result, raise the list, then start T-227 when the user agrees.

## To raise on load
1. **Master CI** run 50948121415 (f729877a): at save in_progress — read its conclusion first; if red, that leads the report. The merged code equals the CI-green 940cb885 plus docs.
2. **Merge queue**: wt1 library-screen → wt4 keybindings → wt3 agent-harness-plugins (swap wt1 / wt4 if wt4's U5 lands first), then this branch after wt1. The user got a paste-in brief for wt1. Measure where each stands. At save, conflicts with master: wt1 26 files; wt4 9 and wt3 about 50 (simulated with pc-link before the merge). wt1's CI fails on `tests::the_destroyed_arm_hands_every_label_to_the_block_window_cleanup` (src-tauri/src/lib.rs) — 미검 추정: it searches "\n" while CI checks out CRLF. ADR-0511 clashes in wt1; T-numbers clash in all; PROTOCOL_VERSION: master 11, wt3 13, wt1 14.
3. **Hand checks**: docs/unverified-tests.md, To test — six rows added for this merge plus the rewritten add / rename / remove row are doable at work with the link off; the `home` rows need two PCs or a home network. No two-PC check has been run on the merged code.
4. **Waiting for the user's decision**: 30% dialog dimming (ADR-0518, on trial) · T-228 (English daemon detail shown as the cause; "Couldn't" next to "Could not") · 22 new Korean lines not approved (`src/i18n/ko.ts` pcLink refusal lines and the "다시 묻습니다" lead in the daemon's approvals/text.rs) · T-226 load re-run.
5. **Not told to the user yet**:
   - T-212 (first row): the daemon's approval dialog may open behind other windows (Windows ignores topmost for a process without foreground permission; not measured on a real daemon). It matters for T-227: the error box would have the same problem — check it in that work.
   - T-204 and T-205 were set to become their own topic after this merge — that trigger has now come.
   - In the approval popup, a re-asked question keeps the old one up with its line; the new one shows only after ✕ (reported by the U2 coder, not judged).
   - After a PC is added again, "That PC is no longer in the list." can stay under Other PCs (QA observation; may be intended).
   - The source of the once-seen "Failed: INTERNAL" on Remove is unknown (TRD trd-refusal-lines.md §6 R1).
   - Why the QUIC library (noq) sometimes sends no close packet is unknown (T-224); the test no longer depends on it.
   - master's tracking.md has two T-212 rows, and Done rows T-220 – T-225 still sit in it (the file's rule: remove or archive).
   - wt2 holds one unpushed handoff commit and many untracked handoff attachments; wt-mobile holds an uncommitted survey and tracking edit.
   - `I:/Engram` master is ahead of its origin (feedback commits, several sessions) — not pushed.
6. **Told, no answer**: three unfixed review recommendations, all rare — a wrong "turn on" hint when shutdown, a settings change and a redial overlap; a re-ask line cleared by another new request; `LINK_BUSY` carries no reason. Also open: whether one app-wide failure notifier becomes its own topic (none exists; main's view: separate topic).

## T-227 (S69) — what is settled
- Flow: Allow → the OS dialog closes → the change is applied → on failure a native error box at once, saying what did not happen and why, one button, no Try again (the approval is used up). A re-ask as a new request keeps its new question led by "Asked again …". An already-waiting or not-asked-again outcome also gets the box (told to the user in the accepted proposal).
- Main's plan: on the existing route — `crates/engram-dashboard-daemon/src/ask_user.rs` (`AskUser`, `Dialogs`) and `approvals.rs` `answer_question` (logs only today), with an error-box function next to `crates/engram-dashboard-platform/src/approval.rs`.
- Needs /engram-implement with a small TRD (ADR-0446 rule a; ADR-0519 reasons `applied_failed`, `reasked` + `reask`). Texts in en and ko. Nothing coded.

## Repo state (measured 20261222-112254)
- Branch v0.5.0/fix/approval-failure-box, HEAD fdb9ca4d, 0/0 with its origin, 1 ahead / 0 behind origin/master (before this handoff commit). Untracked: .claude/explain/ (kept, not committed by convention).
- fdb9ca4d: CLAUDE.md doc-guide line names "user checklist"; docs/README.md checklist wording fixed; S69 README. These reach other sessions only when this branch merges.
- Merged branch v0.5.0/feat/pc-link-followups = fc998ac4 (do not delete). wt4 5266f8c7 CI green; wt1 634cf790 CI red; wt3 a70f8d2a.

## Verification state
- Run on 940cb885: full regression PASS (8183 Rust, 3767 frontend, gates 34/34), CI green, mutations caught; GUI through CDP on 99de063e's tree (Edit refusal, Other PCs line, leave prompt, en / ko live switch). Review: deep / full with Codex, PASS.
- Not run: the link_off line in the Add dialog, a non-NOT_FOUND Remove refusal, everything needing two PCs, load runs (T-226). fdb9ca4d is docs only.
- Re-run: /engram-qa; quick — `npm test`, `npx tsc --noEmit`, `cargo test --workspace -- --test-threads=4`.

## Failed approaches (do-not)
- Telling a person about a failed approval on the next app start — the user rejected it; they are waiting at the dialog (rule a, not rule c).
- Load generators in a worker brief — the CPU hit 100% and the session dropped.
- A QA worker that waits silently on a long run is cut after 600 s — have it poll with output.
- Many parallel shell calls can time out the rm-guard hook and get blocked.

## Resume command
`gh run view 50948121415 --json status,conclusion; git fetch -q; git log --oneline -3 origin/master; git status -sb; for b in library-screen keybindings agent-harness-plugins; do git rev-list --left-right --count origin/master...origin/v0.5.0/feat/$b; done`

## Decisions
User decided:
- (묻지 않음) push 승인 범위 · 상황: 통과한 커밋 9개를 push하지 않고 승인을 물음 · 선택지 없음 · 고른 것 「푸쉬는 너가 알아서하고 마스터만 나한테 승인받으면됨.」 · 추천과 —
- (지적) 「야 인위적인 부하 테스트는 내 승인받고해 아니면 다음에 해야될듯.」 → 부하 시험을 지시서에서 빼고 T-226으로 미룸
- (지적) 「실패하면 그자리에서 보여줘야지 왜 다음앱 실행할때 보여줌?」 → 승인 후 적용 실패를 다음 실행 때 띠로 알리자던 안을 거두고 그 자리 표시로 바꿈
- 승인 후 적용 실패를 보이는 방식 · 상황: OS 대화상자에서 허용한 뒤 실패하면 로그에만 남음, 적용은 몇 밀리초 · 선택지 닫고 오류창 ★ / 창을 연 채 그 안에 표시 / 토스트 · 고른 것 「ㅇㅇ 닫고 오류창으로 하고」 · 추천과 같음 · 근거: 「보통은 닫고 에러 나오는게 맞긴한데」
- pc-link를 PC 2대 테스트 전에 master에 머지 · 상황: 2026-12-17에는 「아직 테스트는 안됐으니 머지는 하지말고」로 보류, 브랜치 넷이 쌓임, 자동 테스트와 CI 통과, 릴리스는 태그 때만 나감 · 선택지 지금 머지 ★ / 테스트 후 머지 · 고른 것 「ㅇㅇ 그럼 너꺼 테스트 다 하고(이미했나?) 내 체크리스트 리스트업한다음에 푸쉬해.」 · 추천과 같음 · 근거: 「언제까지 썩혀두긴 그래서」 · 조건: 「나중에 꺼내서 UI 동작이나 그런거 전부 체크할거임.」
- 체크리스트 위치를 CLAUDE.md에 넣기 · 상황: CLAUDE.md는 매 세션 읽히고 docs/README.md에 이미 위치가 있음 · 선택지 전용 줄 추가 ★ / 기존 안내 줄에 단어만 추가 · 고른 것 「ㅇㅇ 그냥 넣어.」(단어만 추가하는 안에) · 추천과 갈림 · 근거: 「체크리스트라는게 특정 상황에서만 필요한거라 뭔가 claude.md에 넣기는 애매해서」
- (묻지 않음) 체크리스트가 둘이 되는 경우 · 상황: 다른 세션이 안내를 못 보고 따로 만들 수 있음 · 선택지 없음 · 고른 것 「나중에 못봐서 체크리스트가 2개가 된다고 해도 그냥 나중에 합치면 되니깐.」 · 추천과 —
Claude decided: merge order by readiness, then conflict size; S69 merges after wt1 so wt1's base does not move; ADR-0519's three `PeerError::NotRunning` kinds (off, down, stopping); the ask_user picker fix in production, not in the test.
Open: section "To raise on load" 4 – 6.

## Stop conditions
- A master merge, load runs, turning on a connection method at work: ask first. Two-PC tests only when the user says the home setup is ready.

## Reference paths
- docs/unverified-tests.md · docs/tracking.md (T-204, T-205, T-212, T-226 – T-228)
- docs/research/confirm-dialog-apply-failure-pattern-2026-12-21.md · docs/research/approved-action-failure-notice-2026-12-21.md
- docs/reference/failure-reporting-conventions.md · docs/process/S37-multi-daemon/trd-refusal-lines.md · docs/decisions/0519-*.md
- docs/handbook/branch-commit.md (integration)
