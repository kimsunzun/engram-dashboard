# Handoff: S37 PC-link follow-ups — dialog rules (ADR-0518), Edit/Remove split, T-220/T-221/T-222/T-223 and PC-name checks all committed locally; nothing pushed; next = report to the user and get the go to push

## Know first
- User slept during the second half (away mode, 「나 자러간다」); all work after that ran without the user. Report on return, in Korean, short, conclusion first.
- User standard set this session (recorded in ~/.claude/references/global-feedback.md 2026-12-17): research conventions BEFORE proposing anything; basis = mainstream apps the user knows (Windows, macOS, Chrome, VS Code, GitHub — official help or source). Never cite niche OSS (Syncthing) as the basis. Do not propose drafted ideas without checking (the "in-place confirm step" was such a mistake).
- Do not merge to master: user 「아직 테스트는 안됐으니 머지는 하지말고」 (home two-PC tests first, on 「테스트하자」).
- Company network: PC link endpoint stays off; QA ran GUI checks through CDP page-level input while the Windows session was locked (main accepted this interpretation).

## One-line state · next first action
Branch v0.5.0/feat/pc-link-followups is 9 commits ahead of origin (f12702fa … 419864ce), all reviewed (full/deep, Claude + Codex) and QA'd except the docs commits. Next first action: tell the user what changed (list below) and ask (1) whether to push the 9 commits (CI), (2) whether 30% dim stays after seeing the app, (3) T-224 flaky pass-over.

Done this session (commits):
- f12702fa docs: settings-ui-conventions rule 6 boundary (no-answer retry for every op unless irreversible/security AND no precondition), rule 11 one dialog at a time, rule 12 backdrop press does nothing; research reports.
- 970995fa dim 55% → 30% (WinUI SmokeFillColorDefault #4D000000) — trial.
- af4a45ce/bafcc32b ADR-0518 (partly replaces ADR-0484's backdrop action).
- cad3260f Modal has no onBackdrop; no dialog closes/answers on an outside press. Light-dismiss popups (agent monitoring picker) keep closing (rule 12 note; VS Code Quick Open closeOnFocusLost).
- 064aa485 Other PCs rows: [Edit] [Remove]; Edit dialog [Close][Save] only; row Remove opens one page-level ConfirmDialog; refusal/no answer keep the line and re-enable [Remove] (T-222); unsent confirm closes when its PC leaves the list; sticky "left" guards re-add; focus → [Add PC].
- dc4d5d0f T-220 React Flow ariaLabelConfig from t().
- e70387cc PC-name check before sending (pcName.ts mirrors trusted.rs check_name; drift pin test; localized lines).
- 419864ce T-221 approval does only the operation its question showed; re-ask under new id; replies carry id_change; notice follows it.
- Also: recycled worktrees engram-dashboard-wt-modal and flake-probe (flake-probe's 64-line uncommitted probe saved at .review/flake-probe-uncommitted.patch).

## Repo state (measured 20261217-063905)
- Branch v0.5.0/feat/pc-link-followups, HEAD 419864ce, 9 ahead / 0 behind origin of the branch; 0 behind origin/master at the last fetch. Untracked: .claude/explain/ (old mocks + 2026-12-17-dialog-dimming.html — keep). "0 unpushed" is not claimed for this handoff commit.
- Not pushed (needs the user's go). .review/ (ignored) holds review material.

## Verification state
- Each code commit: review full or deep (Claude lead + Codex; T-221 also a concurrency lens) PASS; QA full regression (backend 8165–8172, gates 34/34, frontend up to 3684, tsc, ts-rs sync) PASS; mutation caught where an operator existed; live GUI via CDP.
- Re-run: see .claude/skill-bindings/qa-verify.md "Full regression"; quick: npm test, npx tsc --noEmit, cargo test --workspace -- --test-threads=4.
- Unverified (user-checklist rows added in docs/unverified-tests.md): Remove with a stuck daemon (no answer), real typing/IME for the name check incl. the Edit dialog, T-221 agent re-ask path (needs adopt-or-start-fresh state + an agent).
- T-224 flaky (transport iroh_link a_handshake_that_stalls_past_the_handshake_deadline_is_dropped) failed once with Rust identical to baseline, passed in 3 later runs — passed over provisionally (「넘어감(잠정)」), ask the user.
- Nothing 게이트 미통과 is uncommitted.

## Failed approaches (do-not)
- Do not propose an in-place confirm step inside a dialog (no mainstream app does it — Windows Bluetooth, macOS Wi-Fi, Chrome put Remove on the row or its menu).
- Do not claim "apps commonly dim" — classic Win32 dialogs do not dim; WinUI 30%; Chrome settings 60%; VS Code shows native dialogs by default (window.dialogStyle native).
- Commit messages via heredoc inside the REPL $ template broke (quoting); write the message to a file and use git commit -F.
- REPL scripts with \uXXXX escapes are refused by auto mode — write \u{...} or describe the character.

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -10 && git -C I:/Engram/apps/engram-dashboard status --short`

## Decisions
User decided:
- (묻지 않음) 머지 보류와 잔여이슈 처리 · 상황: U1–U7 done, home tests not run · 선택지 없음 · 고른 것 「아직 테스트는 안됐으니 머지는 하지말고 너가 물어볼것들 잔여이슈 처리하면 될것같은데」 · 추천과 —
- 무응답 재시도 공용 규칙 보관 · 상황: [Remove] only was narrowed after no answer, rule 6 already says buttons come back · 선택지 규칙 6 그대로 적용 ★ / [Remove] 예외 유지 · 고른 것 「일단 이런 공용룰을 보관했다가 나중에 공용룰로 적용하는게 맞지 싶은데」 · 추천과 같음
- (묻지 않음) 대화상자 2단 금지 · 상황: Edit dialog opened a confirm on top (user's own 2026-12-07 flow) · 선택지 없음 · 고른 것 「최대한 2단으로 안되게 하고」 · 추천과 —
- 배경 어둡게 · 상황: app dimmed 55% per layer, user had not seen dimming on Windows · 선택지 30% ★ / 안 함 / 55% · 고른 것 「일단 30프로로 해보고」 · 추천과 같음 · 근거: 「블라인드처리는 가급적 하지 않는게 좋을것같은데 윈도우에서도 블라인드는 못봐서」 · 조건: 「일단」 (trial — confirm after seeing)
- (묻지 않음) 바깥 클릭으로 닫히지 않게 · 상황: PC dialogs closed on a backdrop press and lost typed text · 선택지 없음 · 고른 것 「바깥눌러도 닫히지 않게 해 그럼 그냥」 · 추천과 —
- Remove 위치 · 상황: reverses the user's 2026-12-07 flow (edit dialog with remove confirm) · 선택지 행에 [Edit][Remove] + 확인 창 하나 ★ / 편집 창 안 확인 단계 / 지금대로 겹침 · 고른 것 「진작 그렇게 하지」 · 추천과 같음
- T-222 같이 적용 · 상황: the Remove code was being rewritten anyway · 선택지 같이 ★ / 나중에 · 고른 것 「같이 해. 나 자러간다.」 · 추천과 같음
- (묻지 않음) 예전 작업 폴더 정리 · 선택지 없음 · 고른 것 「예전 작업폴더너ㅡㄴ 알아서 진행하고」 · 추천과 —
- (지적) 「제발 정상적인걸 제안을 해봐. 드럽게 이상한것만 하지 말고」 · 「계속 관행봐라 관행봐라. 내가 봐도 이상한거 ㄹ자꾸 제시해」 → in-place confirm dropped; research-first rule recorded (global-feedback 2026-12-17).
- (지적) 「syncting 이건 뭔 듣보잡앱이야 자꾸 처음보는 이상한 앱 들고 비교할래?」 → mainstream apps only as basis.
Claude decided: ADR-0518 as a partial supersede of ADR-0484; picker keeps light dismiss (Microsoft flyout doc, VS Code Quick Open); T-224 passed over provisionally; CDP page-level GUI measurement accepted under a locked session; T-220 keeps React Flow's own wording (screen-reader support not a goal); name check mirrors the daemon with a drift pin; T-221 re-ask answers with the existing raw CONFLICT line (localization = T-225).
Open: push the 9 commits (ask); 30% dim confirm; T-224 pass-over; T-225 raw daemon errors in English (new); T-204/T-205 separate topic after merge; integration to master only after home tests.

## Stop conditions
- Push / master merge: ask the user. Home two-PC tests: only on 「테스트하자」 at home.

## Reference paths
- docs/decisions/0518-a-press-on-a-modal-backdrop-does-nothing-one-dialog-at-a.md
- docs/reference/settings-ui-conventions.md (rules 6, 11, 12, Open)
- docs/research/dialog-dimming-and-stacking-2026-12-17.md · unknown-outcome-retry-boundary-2026-12-16.md
- docs/tracking.md T-220 – T-225 · docs/unverified-tests.md (new rows)
- .claude/explain/2026-12-17-dialog-dimming.html (dim comparison shown to the user)
