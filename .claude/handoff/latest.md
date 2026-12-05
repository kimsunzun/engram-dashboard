# S52.3b chunk 6 (switch-over) committed with review + QA PASS; next: push/CI decision, then chunk 7 (native shrink)

## Read first
- Chunk 6 is in (7741c5db, marked [decision pending]); nothing is pushed — branch is 28 commits ahead of origin before this handoff commit (29 after). CI has seen none of S52.3b. The Unix branches of the new usage-probe shim tests (agent usage/process.rs) were verified only in Git Bash — CI Linux/macOS is their first real run.
- Pushing is outward-facing: ask the user before pushing (recommended next step, so CI runs before chunk 7).
- User style: short answers, first line = the answer, one question at a time with a scene; structure briefings = units and relations, function level only for the core interface (user correction this session, feedback row filed in engram-explain). The user delegates implementation decisions ("결정은 너 진행하면서 내도 되니깐") but wants user-visible/policy questions asked.
- Worker briefs/memos: .claude/handoff/attachments/20261204-s523b/ (brief-c6*.md, brief-qa6.md, c6-handoff.md = chunk 6 module map; committed with this handoff).
- .review-c6/ in the worktree holds review diffs and Codex outputs; it is excluded via .git/info/exclude (not tracked). Delete when no longer needed (recycle.sh).

## One-line state · next first action
- State: S52.3b chunks 1–6 committed. Chunk 6 = terminal claude/codex through the built-in wasm plugin (RoutedHarness: terminal → plugin, chat → native chat.legacy), third-party plugins never loaded/launched until the ADR-0453 trust store, usage probers from the registry, library lock/ctx/refresh fixes, host-side usage-probe program resolution (npm .cmd shims).
- Next first action (proposal): (1) ask the user: push v0.5.0/feat/agent-harness-plugins and watch CI (`gh run list -b v0.5.0/feat/agent-harness-plugins -L 3`); (2) then chunk 7 via /engram-implement: s523b-plan.md row G+H (delete moved native terminal policy, narrow scripts/harness-word-gate.txt to mechanisms + chat.legacy incl. a S52.5 entry for native.rs legacy_chat, re-measure store limits/fuel on the real guest, T-102 and 8 MiB records, architecture.md crate map). Chunk 8 (UI) is gated on user decisions (T-161 (1), T-164 popup TRD).

## Repo state (measured 20261206-034238)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD 2241a5e4, 0 behind / 28 ahead of origin (29 after this commit). Working tree clean except the untracked attachments committed with this handoff.
- This session's commits (newest first): 2241a5e4 structure briefing HTML; 7741c5db chunk 6; 82cc3f14 tracking (chunk 6 holds + T-164 asks); 24a9c87b + af5417fc ADR-0458; 70c8a896 ci platform gate 4/6 lists (chunk 5 QA fix).
- Worktree I:/Engram/apps/wt3-c5 (branch s523b-c5, merged) still exists — removable with user OK (`git worktree remove I:/Engram/apps/wt3-c5`).
- I:/Engram master: ee1f97b engram-explain feedback row (unpushed).

## Verification state
- Chunk 5 merge: QA PASS on tree c07adfda (after the ci.yml gate-list fix 70c8a896).
- Chunk 6: deep review (Claude lead + Claude trust-axis + Codex) — final PASS from all three after 6 fix rounds + 4 rounds on the QA-found usage fix (one round past the cap, user-approved "ㅇㅇ 계속 돌려"). QA PASS on tree ca5e7472 (= committed 7741c5db minus docs): workspace 7427, gates 40/40, vitest 3101, guest 70, claude lane 2.1.330 + codex lane 0.172.0 (new claude terminal scene L8), release build ships plugins/builtin-agent-harnesses, GUI: harness.list Ready, claude/codex terminal launches, usage slot real numbers after a cold start; mutations caught. lanes.tsv updated.
- NOT verified: CI (nothing pushed); Unix runs of the new shim tests; clippy.
- Lanes left sessions in ~/.codex (ids in QA reports) and ~/.claude/projects — the user's to delete.

## Failed approaches (do not repeat)
- Giving a worker a path containing a literal `$(cygpath -m "$TEMP")` — it is not expanded in the brief; the worker could not find the old QA_TMP and reran everything. Give absolute expanded paths.
- Committing while a QA worker measures the tree breaks the fingerprint — commit ADR/tracking only after QA returns.
- `$`git diff --name-only …`.text()` includes "warning: in the working copy … LF will be replaced" lines — filter them before using as a file list.
- Case-by-case fixing of two finding classes kept producing new cases each review round; stopped by rule and raised as user questions (below) — do not reopen them without a user decision.
- The earlier QA run was stopped by the user because bash processes piled up; cause unknown. Brief QA workers with one bounded wait loop per Bash call and no orphan background tasks (worked since).

## Resume command
`git log --oneline -8 && git status --short && git rev-list --left-right --count @{u}...HEAD && sed -n 1,40p docs/process/S52-agent-harness-plugins/s523b-plan.md`

## Decisions
User decided (this session):
- (묻지 않음) QA 실행 · 상황: chunk 5 merge was [qa pending], lanes cost tokens · 선택지 없음 · 고른 것 「일단 돌려 지금 바빠서.」 · —
- (묻지 않음) QA 중지 · 상황: bash processes piling up on the machine · 선택지 없음 · 고른 것 「중지해봐 자꾸 뭐가 쌓인다」, then 「이어서 진행해.」 · —
- 청크 6 진행 · 상황: open policy questions (token placeholder etc.) unanswered, user asked overall progress · 선택지 진행(미결은 기본값으로) ★ / 질문 먼저 · 고른 것 「음? 진행하면 되는거? 막히면 얘기해.」 · 같음
- (묻지 않음) 구조 HTML 브리핑 · 고른 것 「짜고있는 시스템 dll 이나 클래스 위주로 html 브리핑해봐」 → correction 「함수레벨가지는 중요한것만하고 구조 위주로 브리핑해」 · — · template question 「템플릿을 하나 만들어야되나?」 unanswered (Claude recommends a rule line in explain flow §4 instead of a template; feedback row filed)
- 재수정 상한 초과 후 6라운드 · 상황: 5 rounds used, 2 musts left with known fix directions · 선택지 한 라운드 더 ★ / 대기 · 고른 것 「ㅇㅇ 계속 돌려」 · 같음
- (묻지 않음) 팝업 설계 wt1 전달 · 고른 것 「팝업 설계 wt1에 보내봐.」 · — (sent ADR-0452 summary to session engram-dashboard-wt1-30; it replied with S25 second-producer asks → T-164)
- (묻지 않음) 자리 비움 · 고른 것 「잘테니깐 진행계속하고 막히면 멈추거나 또는 핸드오프가 이득이면 핸드오프」 · —
Claude decided: RoutedHarness in plugin-host (rejected: composite in daemon — names native backends; in agent crate — knows plugins); third-party plugins not loaded/launched before the trust store (reviewers' must; ADR-0453); known() refuses third-party ids too (coder deviation, accepted — library/doors behave like NotYetSupported did); plugins folder order adjacent-built-in → dev walk-up only from cargo output; early_activation_verdict + resolve fail-closed + LaunchKitSource CallCtx + read-lock moves pulled into chunk 6 (6b dissolved); usage probe resolution on the host (guest unchanged, WIT says host resolves); ci.yml platform gate lists updated for chunk 5 moves; ADR-0458 records these.
Open (ask the user — defaults in brackets; also in docs/tracking.md T-163 chunk 6):
- "not trusted" reuses Disabled (trap-disabled) vs a distinct "off by user" state [reuse until T-165].
- Release cold load 3.43 s vs LOADING_WAIT 2 s — wake in the first seconds after first start/update fails "still loading" [keep 2 s].
- Class: guest calls/loading wait under the library write lock on settings create/move (create.rs items_of, ops.rs reread_file) [leave].
- Class: "still loading" lingering in catalog-only views in narrow races [leave].
- qa.md lane path lists lack crates/engram-dashboard-agent/src/mechanisms/** (and plugin-host/**) — binding change needs approval.
- qa-verify.md lacks the guest-crate cargo test line (asked 2026-12-04, no answer).
- Token placeholder in command-line args vs env/files only; profile-env credentials reaching the guest; disabled built-in notification + restart; 8 MiB partial notice wording.
- On/off granularity: answered "plugin (module) unit"; Claude recommends keeping it and adding a per-harness hide in T-165 if needed — no decision yet.
- Explain template vs rule line (above).

## References
- docs/process/S52-agent-harness-plugins/s523b-plan.md (rows G, H, I; chunks 7–8), trd-harness-id.md §3.7, ADR-0458, ADR-0453, ADR-0452, docs/tracking.md T-163 (chunk 6 holds), T-164, T-165.
- .claude/handoff/attachments/20261204-s523b/c6-handoff.md (chunk 6 module map; later fixes: registry Trust, data_dir install_plugins_dir_of, asset-library resolve Snapshot/keep_rechecked/replace_loading_verdict, usage/process.rs lookup_within/LookupKey, platform shell process_command/console_line_fits/lookup_depends_on_cwd).
- docs/process/S52-agent-harness-plugins/structure-s523b.html (user-facing structure briefing).
