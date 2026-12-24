# S52.6 implemented and pushed (U0–U3 + GUI QA in a debug build); only the user's checks and approvals remain before the master merge

## Read first
- User-facing replies: Korean, first line = the answer; never coin names; the user wants work to continue without stopping and decisions batched.
- Engram is a personal open-source project: never raise company legal/HR referrals here (user: 「이건 개인 오픈소스인데」; feedback row committed).
- Conventions: compare with apps of the same kind (multi-agent desktop managers: emdash, Superset, Orca, Nimbalyst), not editors/IDEs (user: 「갑자기 jetBrain 이나 zed 같이 관계없는 것하고 비교해」).
- Master merge: the user does it after checking everything (「마스터 머지는 내가 다확인하고 할거임.」). Do not merge.
- PC: QA runs peg the CPU (16 threads) together with the user's game client (SevenDeadlySins DebugGame/Shipping, 2–3.4 cores), the antivirus SentinelAgent scanning build output (1–1.5 cores) and other worktrees' cargo builds; WezTerm freezes at 100%. Measured 2026-12-17/20 (.review/s526-gui/cpu-*.txt). Prefer running QA when the PC is idle.

## One-line state · next first action
- State: S52.6 is Implemented (trd-packaging.md marked, parent item reduced to a status line, README updated). Code, docs, CI all green. The release run from an unpacked zip and a live run-release.bat start are left to the user (T-228).
- Next first action (proposal): wait for the user's release check and answers; then apply chosen fixes (T-226 items 4–5 are small UI wording fixes) and the approved S52 cleanups (below).

## Repo state (measured 20261220-032838)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD a8992e7e, ahead/behind origin 0/0 before this handoff commit (1 ahead after it, unpushed). Working tree clean.
- Session commits (pushed): 0e9306da / 010ec8ef TRD v6–v6.3; d310ed5b + dada16bc + 8 link commits ADR-0516; 69c6d2ab U1; b3513f42 U2; fecb8611 U3; a8992e7e hardening.
- Engram repo commits (feedback, not pushed by me): 67f103d, 986c426, 6633030, 7ea9408, d5b0245.
- .review/ (git-excluded) holds review/QA material: s526v6, s526-u1, s526-u2, s526-u3, s526-gui (screenshots, CPU snapshots), c7cd.

## Verification state
Run:
- TRD v6.3: full review (Claude lead + Codex) PASS at round 3.
- U1: deep review (Claude lead + risk-axis + Codex) 4 rounds PASS; QA full regression PASS (7103), gates 41/41, real-host runtime lane PASS, mutation 2/2.
- U2: deep review 3 rounds; Claude lead + risk-axis PASS; Codex repeat patterns moved to hold (T-226 1–2). QA: full regression PASS (7115), gates 45/45 (bundle build + check), claude lane PASS, mutation 2/2; daemon-level release scenes PASS (zip 67.5 MB, first start copies from bundle in ~18.5 s with a dead proxy, damaged/missing bundle → reinstall reason and no download, second start copies nothing, checkout build still downloads).
- U3: doc review light PASS. c7cd1418 (old test fix): light review PASS.
- GUI QA (debug build, 2026-12-20): claude + codex chat turn on the download path; usage slot 5h/weekly + hidden claude kept after restart; debug daemon compiled with ENGRAM_RELEASE_BUILD: bundle copy, Preparing during copy then claude turn, damaged-archive failure panel with reinstall text, second start copies nothing — all PASS.
- CI green on fecb8611 (run 49939235274); a8992e7e is docs only.
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md; live: `cargo test -p engram-dashboard-agent --test runtime_real_hosts -- --ignored --nocapture`; packaging: `pwsh -NoProfile -File scripts/build-release.ps1 -OutDir <temp>`.
NOT verified:
- Chat from an unpacked release zip and a live run-release.bat start (user's release run, T-228).
- codex lane partly: qa.md names deleted targets backend_contract / codex_launch_live (T-172 item 20; feedback row 6633030).
- Preparing during a download not captured in the debug run (it was captured in S52.5 U6 QA and on the bundle path here).
- LongPathsEnabled off (T-171 (2); ADR-0516 d10: no guard by user decision).
- The per-message token chip is intentionally not rendered since S33 (StructuredTextView.tsx); AC5 "as before" holds.
Leftovers from live lanes (not deleted, user's call): codex threads 01a28133-f140-77e0-9f53-c40f5153b780, 01a28134-190a-7c70-bca5-265911fbc2b6, 01a28f7c-0e71-7ae3-a465-0fda902f297c; claude session records under ~/.claude/projects/ from launch_kits_live and the GUI QA.

## Failed approaches (do not repeat)
- Judging conventions against editors (Zed/JetBrains) for an agent-manager question — gave the wrong default (download vs bundle).
- Re-briefing a coder with "fix this case" only: one defect kind ate 3 review rounds (U2 overlap guard: relative path → \\?\ spelling → >260 chars). Re-brief by defect kind; ask reviewers to list every instance (feedback rows 7ea9408, d5b0245).
- Treating LogonUI in another session as "screen locked" (U2 QA misread; check the current session id first).
- Running 8 parallel $ calls in one script: the rm-guard PreToolUse hook times out and blocks the calls.

## Resume command
`git log --oneline -8 && git status --short && gh run list --branch v0.5.0/feat/agent-harness-plugins --limit 2 && grep -n -E "T-22[3-9]|T-172" docs/tracking.md | head`

## Decisions
User decided (this session):
- 물은 것 claude 어댑터 동봉 여부 · 상황: claude-agent-sdk는 Anthropic 상용 약관, 동종 앱 emdash·Superset은 어댑터 동봉, Orca·Nimbalyst는 SDK 동봉 · 선택지 전부 동봉 ★ / claude만 다운로드 · 고른 것 「그럼 다른곳도 했으니깐 동봉이 맞잖아. 너 조사를 왜그렇게 했어.」 · 같음 · 근거: 「다른곳도 했으니깐 동봉이 맞잖아」
- (지적) 「너 지금 잘못하고 있는게 다른곳은 어덯게 하고 있나 보고 제안을해야지」 → 관례 조사를 돌려 권장안을 다시 냄
- (지적) 「지금 acp가 쓰이는게 에;이전트 시스템들인데 갑자기 jetBrain 이나 zed 같이 관계없는 것하고 비교해」 → 동종 앱 기준으로 재조사, 권장안이 다운로드에서 동봉으로 바뀜
- 물은 것 릴리스 zip 크기 증가(8.5→약 59 MB) · 상황: 동봉하면 따라오는 결과 · 선택지 받아들임 ★ / 안 함 · 고른 것 「ㅇㅇ zip 크기 받아들임.」 · 같음
- 물은 것 사용량 목록(하네스 id 목록) 저장 형식 · 상황: PRD R11·AC5가 S52 안에서 요구, 지금 사용량 보고 하네스는 claude·codex 둘뿐 · 선택지 보이는 목록 ★ / 숨긴 목록 · 고른 것 「일단 1. 은 기존 시스템은 되게 하면 되는데 사용량은 일단 이 작업끝나고 나중에 api 제미나이 연결될때 한번 봐야될것같고」 · 갈림 · 근거: 「나중에 API 요금이나 제미나이 같은거 추가될때 그때 개선해야될것같은데」 → S52.6에서 빼고 T-223, PRD R11 개정
- 물은 것 경로 길이 미리 검사 · 상황: 동종 앱(Orca·emdash·Nimbalyst)은 검사 안 함 · 선택지 검사 안 함 ★ / 검사 · 고른 것 「그리고 미리 검사? 같은건 하지 말고.」 · 같음
- (지적) 「다른 오픈소스도 넣는데 자꾸 왜 법무팀 얘기를 하고 있어. 이건 개인 오픈소스인데.」 → 법무 확인 조건을 뺌, 피드백 행 커밋(986c426)
- 물은 것 S52.6 구현 시작 · 상황: 결정 반영 후 · 선택지 시작 ★ / 안 함 · 고른 것 「구현 시작하고.」 · 같음
- 물은 것 master 머지 순서 · 상황: 이 브랜치 616파일, wt(인터넷 연결) 25파일 겹침, wt1(라이브러리) 94파일 겹침 · 선택지 wt → wt3 → wt1 ★ / 다른 순서 · 고른 것 「그 순서대로 준비를 하면 되는데 어쨋든 너는 지금 하면 안된다는거잖아. 내가 사인하면 해주면 되는거고. 일단 네트워크 테스트부터 끝낼게 너는 너꺼 다 수정하고 나중에 피드백수정 피드백수정 해서 다듬어지면 그때 마스터로 올리자.」 · 같음 · 조건: 「마스터 머지는 내가 다확인하고 할거임.」
- (지적) 「음? 야 codex가 지적을 다 펼쳐야되는거 아냐? 하나만 하고 만게 문제 아님?」 → 리뷰어가 같은 종류 사례를 전부 꼽게 하는 피드백(7ea9408)
- (묻지 않음) 재리뷰 반복 방지 흐름 · 상황: codex 호출 9번 중 6번이 재리뷰·되묻기 · 선택지 없음 · 고른 것 「결국 목적을 명확히 해야되는게 재리뷰가 계속 나오는걸 방지하기 위해서임. 해당 에이전트도 이 목적을 알고있어야」 · — · 조건: 「피드백으로 올려봐 저쪽에서 수정하게」 → d5b0245
- (묻지 않음) GUI 확인 빌드 · 상황: 사용자가 릴리스를 직접 띄울 예정 · 선택지 없음 · 고른 것 「디버그로 테스트해 저쪽에서 릴리즈로 띄울려고함.」 · —
- (묻지 않음) 진행 방식 · 상황: 사용자 확인 전 단계 · 선택지 없음 · 고른 것 「쭉쭉 알아서 진행해. 다 끝나면 핸드오프하ㅗㄱ.」 · —
Claude decided:
- Release identified at compile time (ENGRAM_RELEASE_BUILD → data_dir::RELEASE_BUILD), replacing v5's marker file + "exe inside cargo output" path rule; resolves Codex round-5 cases. Daemon + CLI + builder built into release-dist; RELEASE_MARKER tripwire on build output and copy; StoreConfig.bundle as the switch; release anchors every install resource on the exe folder (ADR-0516, amends 0472, 0469, 0501, 0368, 0441, 0448, 0459, 0285).
- Codex repeat patterns in U2 moved to hold (review rule: same pattern two rounds) — T-226 (1)(2); concurrent build-release runs declared unsupported — T-226 (3).
- Licence: @openai/codex NOTICE omitted (credits the Rust binary not installed); standardwebhooks@1.3.0 uses the MIT text of its declared licence (libraries/LICENSE at gitHead).
- GUI QA in a debug build with a flag-built debug daemon for the bundle scenes; TRD hardened with the release run left as a user check.
Open (ask the user):
- T-226 decisions (default = current code): (1) overlap guard with one path >260 chars; (2) two installs of one name@version in one npm tree; (3) concurrent build-release runs; (4) "Waiting to download" label during a bundle copy; (5) damaged-install panel offers a retry that only re-checks the hash.
- Unfixed recommendations: U1 — bundle path check-to-open window; same-read test also accepts hash-after-copy; builder zero-call guard untested; StageError::Unreadable untested; failed build leaves an empty parent. U2 — three folder-comparison helpers (plugin-host same_folder, asset-library, daemon spelled) could merge.
- User-checklist location: the implement binding names no file; rows below.
- S52-wide (need approval): S52.5 TRD §14.2 ADR supersessions/amendments (TRD not yet Implemented), T-172 holds (incl. claude chat OUT shows ```console fences), qa.md fixes (codex lane targets, GITHUB_OUTPUT in the gates loop, usageSlot.toggle* needs content), CLAUDE.md 「백엔드 확장」/「모듈」 updates, T-229 ADR-0516 d12 amendment record.
- User checklist rows (S52.6, from the current build): (1) unpack a release zip into a new folder, start it with no internet → claude and codex chat agents open and answer (QA ran this in a debug equivalent, not from a zip); (2) run-release.bat after rebuild-run-release.bat → app starts with a checkout daemon (not run by QA); (3) in a release, open the usage slot → claude/codex 5h/weekly as before; hide claude, restart → stays hidden (QA ran in debug).

## Stop conditions
- Do not merge master or push tags.
- Do not edit .claude/skill-bindings/*, CLAUDE.md or ADR bodies without approval.
- Do not apply the S52.5 §14.2 ADR changes without approval.

## References
- docs/process/S52-agent-harness-plugins/trd-packaging.md (v6.3, Implemented) · docs/decisions/0516-*.md
- docs/tracking.md T-223, T-226, T-227, T-228, T-229, T-172 item 20, T-171
- .review/s526-gui/ (GUI QA screenshots, CPU snapshots)
