# S52 merged into master (f581c66e) after the master merge, review, QA and CI; user checks and pending decisions remain

## Read first
- User-facing replies: Korean, first line = the answer; never coin names. Engram is a personal open-source project — no company legal/HR referrals.
- Conventions: compare with apps of the same kind (multi-agent desktop managers: emdash, Superset, Orca, Nimbalyst), not editors/IDEs.
- Codex: the user said 「야 코덱스 적당히써.」 (2026-12-22) — keep cross-family calls to what a gate strictly needs; do not add Codex re-reviews or follow-ups beyond that.
- Branch `v0.5.0/feat/keybindings` uses T-250..T-263; this branch took T-250..T-268 and is now on master. When keybindings merges master it must renumber its items from T-269 (or the max across refs + 1 at that time).
- PC: QA runs are heavy (full regression ~30 min, CI backend ~58 min with a cold cache after the merge). Prefer running when the PC is idle.

## One-line state · next first action
- State: done — the branch was merged with origin/master a529c98e (bff2e9a9), fixed after a deep review (3 reviewers) and QA, pushed (275f3e24, CI run 51079070491 green: frontend, gates, backend), and merged into master with --no-ff (f581c66e, pushed). The user approved the master merge in this session.
- Next first action (proposal): wait for the user's checks (docs/unverified-tests.md top rows: S52 release/walkthrough + 2 merge rows) and answers to the pending decisions below; then apply chosen fixes on a new branch from master.

## Repo state (measured 20261223-001338)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD 275f3e24, ahead/behind origin 0/0 before this handoff commit (1 ahead after it). Working tree clean.
- origin/master = f581c66e (merge of 275f3e24; parents a529c98e, 275f3e24; tree identical to 275f3e24).
- Session commits on the branch: 8c88a347 (T renumber) → bff2e9a9 (merge of a529c98e) → 6c374e9e..cdd23ece (11 review fixes) → 1e6d63a5..b113dc1b (6 re-review fixes) → 7720443d (tag chip label + T-268) → 11de6b40..060f78ad (4 QA fixes) → 275f3e24 (unverified-tests rows, T-268 (5)).
- Engram repo: 6649156 feedback(engram-qa) row (not pushed by me).

## Verification state
Run:
- Review (code, deep): lead + risk-axis (Claude) + cross-family (Codex, gpt-6.2-sol high). Round 1 FIX (5 kinds) → fixed; round 2: lead PASS (3 권장 fixed), Codex FIX (1 partially + 2 newly broken; the notice-replay must was withdrawn to 권장 on follow-up) → fixed; round 3 (lead only, also confirming the Codex item at the user's request to use Codex less): PASS, H-N3 hold (T-268 (2)).
- QA (2nd run on 060f78ad, fingerprint HEAD=060f78ad TREE=1915df13): full regression (three CI jobs locally, gates with GITHUB_OUTPUT set) PASS; lanes: claude (control_send 5, usage_probe 4, launch_kits_live 6, acp_chat_live claude 3) PASS, codex (usage_probe 1, launch_kits_live 4, acp_chat_live 2 of 4 scenes) PASS, shell real-daemon stop_smoke 5 incl. v0.3.2 cross-version PASS, real-process Job: ws_e2e real_process::ignored_daemon_kill_cleans_pty_child FAIL(알려진 실패); mutation 2/2 caught (manager.rs newer_token_waits, spawn.rs confirm_exit); GUI a–f through CDP in a locked session (tag chip en/ko, unknown harness tag wording, "+" popover, claude + codex chat one turn each, Program agent gets no new-agent preset). Formal verdict: FAIL (known failure only) / GUI real input not measured.
- CI: run 51079070491 on 275f3e24 success (all jobs). 275f3e24 is docs only after 060f78ad.
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md (workspace line needs --no-fail-fast; the fingerprint command needs xargs on large change lists — feedback row 6649156); lanes per qa.md "Local lanes".
NOT verified:
- GUI with real mouse/keyboard (session locked) — rows in docs/unverified-tests.md.
- codex acp_chat_live 2 of 4 scenes not run (QA reduced codex use).
- T-268 (2) kernel-order assumption for GroupOwner coverage recovery (unmeasured).
- acp test fix 47a3fd56: cause inferred by reading; the failure was not reproduced (no load tests allowed).
- Earlier items still open: release zip / run-release.bat run (T-266), LongPathsEnabled off (T-261 (2)).
Leftovers (not deleted, user's call): codex threads from the QA lanes (ids in the QA report, scratchpad — not kept), claude session records under ~/.claude/projects/ from lanes and GUI QA; earlier codex threads 01a28133-f140-77e0-9f53-c40f5153b780, 01a28134-190a-7c70-bca5-265911fbc2b6, 01a28f7c-0e71-7ae3-a465-0fda902f297c.

## Failed approaches (do not repeat)
- Trusting the merge worker's targeted checks: the merged tree still had deterministic test failures (master tests expecting `backend` keys, a pinned protocol version, a moved `?raw` import, a help-file word test) that only full module runs found. Run every touched crate's full test line after a merge resolution.
- Reading a pending (Preparing) launch path as equivalent to the direct path: three integration gaps came from it (notices, refusal rows, refusal clear, token invalidation). Compare both paths side by side when either changes.
- The QA executor read 「코덱스 적당히써」 as "fewer codex lane scenes"; the user meant Codex reviewer calls. Say which one a brief means.

## Resume command
`git log --oneline -5 origin/master && git status --short && gh run list --branch master --limit 2 && grep -n "^| T-26[0-8] " docs/tracking.md | cut -c1-120`

## Decisions
User decided (this session):
- (묻지 않음) S52 master 통합 작업 · 상황: master a529c98e(S25 머지 완료), 이 브랜치 204커밋·master 651커밋 앞섬, 충돌 90파일 · 선택지 없음 · 고른 것 「이 브랜치(v0.5.0/feat/agent-harness-plugins)를 master에 넣자. 이번 순서는 wt3고, 다른 브랜치는 네가 끝날 때까지 기다린다.」 · — · 조건: 「T 번호는 T-250부터, 새 ADR이 겹치면 ADR-0535부터」, 「QA용 worktree에 core.autocrlf=false를 쓰지 말 것(CI에서만 나는 실패를 놓친다)」, 「인위적인 부하 테스트는 하지 말 것」, 「내가 손으로 확인할 UI 동작을 docs/unverified-tests.md에 추가해. 테스트는 나중에 몰아서 한다.」, 「master 머지는 내 승인을 받고 해.」
- (묻지 않음) 진행 방식 · 상황: 사용자 확인·선택 항목이 남음 · 선택지 없음 · 고른 것 「ㅇㅇ 쭉 커밋 머지하고, 체크리스트나 선택하는것들? 확인해야되니 할거 다 마치면 핸드오프 상태로 두면 될것같음.」 · —
- (묻지 않음) master 머지 승인 · 단축키 브랜치 순서 · 상황: keybindings 브랜치가 T-250..T-263 사용 · 선택지 단축키 브랜치가 새 master를 머지해 진행 ★ / 다른 순서 · 고른 것 「ㅇㅇ 될거 다 되면 마스터 머지하고, 저쪽 단축키 작업하는건 너 쪽에서 머지하고 진행하는게 좋겠지?」 · 같음
- (묻지 않음) 테스트 우선 · 상황: 머지 수정이 리뷰 3라운드까지 감 · 선택지 없음 · 고른 것 「ㅇㅇ 급하게 하지는 말고 충분히 테스트하고 올리면 될듯.」 · —
- (지적) 「야 코덱스 적당히써.」 → Codex 호출을 3번에서 멈추고, 남은 재확인(Codex가 낸 토큰 지적 포함)을 Claude 리뷰어가 맡음
Claude decided:
- T numbers from T-250 as the user said, although keybindings already uses T-250..T-263 (it renumbers when it merges — handbook rule max+1 would have given T-264).
- ADR: no number overlap with master, nothing renumbered.
- Review intensity deep (protocol version, draft format, process lifetime).
- Renamed bus verb preset.backendTags → preset.harnessTags and RosterSummaryRow.backend → harness, no alias (follows ADR-0448; the merged help-file test required it).
- PROTOCOL_VERSION 15 (master 10–14 kept, branch 10–13 folded into 15); shell layout catalog 40 (merge worker; reviewers checked).
- preset.check: snapshot under the lock, judge outside; one shared CallCtx kept (lead confirmed the coder's evidence that per-candidate calls never run for preset.check).
- A launch that opens after Preparing withholds its notices (no popup for that launch) — Codex withdrew the must; recorded T-268 (3).
Open (ask the user):
- T-268 (1) Program agents never take the new-agent preset (decision pending, built as default); (2) ADR-0454 amendment record for GroupOwner coverage recovery; (4) UI strings still saying "backend" — one vocabulary sweep?; (5) agent.newProgram saves default_preset=true vs false on WS routes.
- T-264 (1)–(5) S52.6 holds; T-267 ADR-0516 record fix; T-262 (20) S52.5 ADR supersessions/amendments and qa binding lane drift; T-263 usage list (waits for a trigger).
- Leftover review notes not fixed: QA saw the "+" picker stay open after a synthetic Escape (row in unverified-tests); the guest codex cwd guard keeps its own unsafe-char list instead of platform CMD_UNSAFE_CHARS (no behaviour difference).

## Stop conditions
- Do not push tags. Merging another branch into master needs the user's approval.
- Do not edit .claude/skill-bindings/*, CLAUDE.md or ADR bodies without approval.

## References
- docs/unverified-tests.md (top rows: S52 and S52 × master merge)
- docs/tracking.md T-250..T-268
- docs/decisions/0448-*, 0454-*, 0491-*, 0516-*
- docs/process/S52-agent-harness-plugins/README.md
