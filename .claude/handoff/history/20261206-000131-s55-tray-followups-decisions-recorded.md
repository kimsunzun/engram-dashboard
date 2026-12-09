# S55 tray follow-ups — all user decisions recorded; implementation not started (start with /engram-implement)

## First, know this
- S53 (tray-only launch) and S54 (four flaky tests) are merged to master (`f58937fa`, pushed, master CI green run 47521476505). The user asked to merge before finishing the manual tray test (「머지는 하고 내가 확인하고 있음 되는거 아님?」); test findings go to S55.
- The user's manual tray test is still in progress (only the boot state was checked by logs). The tray-only release build is running from `target/release` (built from the S53 branch 2026-12-04 22:06): pids at save time engram-dashboard 20552, engram-dashboard-daemon 9608 (the daemon pid changed since launch — the user probably used Stop/Start). A third process `engram_dashboard_daemon-aabaa6416a01f49b` (pid 25872, a test binary name) was also running — not started by this session as far as known; do not kill.
- The user dislikes repeated questions on decided topics and asked for decisions by Claude when enough was discussed (「너가 알아서 해 이정도 얘기했으면 판단 가능하지?」).
- Keep worker load low: one diagnosis/test-loop worker at a time, loops in the foreground, temp dirs outside the repo (the machine piled up bash processes once with two parallel loop workers; the user restarted).

## One-line state · next first action
- State: S55 branch `v0.5.0/feat/tray-followups` holds only `docs/process/S55-tray-followups/README.md` — the full list of items and user decisions. No TRD, no code.
- Next first action (proposal): when the user says go, run `/engram-implement` for S55 from that README: TRD (likely one TRD with units: autostart per-install; status-text padding; tray menu + Close windows + first-hide notice + Quit confirm), PRD+TRD review full, coding, review, QA. Ask the user nothing already decided below.

## Repo state (measured 20261206-000131, before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-followups`, HEAD `d59e1068`, vs upstream 0/0, tracked changes none.
- master = `f58937fa` (merge S54) ← `06d97733` (merge S53) ← `1c64af51`.
- Untracked on purpose (worker reports, review briefs/diffs): `.claude/handoff/attachments/{s53-flake-fix-2026-12-05, s54-killed-diagnosis-2026-12-05, s54-trd1-review, s54-u1-review … s54-u4-review}/` plus older ones. `s54-killed-diagnosis-2026-12-05/s54a-job-count-early-diag.patch` = the instrumentation behind ADR-0454.
- Also committed in I:/Engram: `443e281` feedback rows (engram-qa: workspace run stops at a failing crate; global: worker scratch target-dir must stay outside repos).

## Verification state
- S53: CI green on `e147777f` (run 47369431373). S54: CI green on `04691334` (run 47422635825); QA full regression for U1 and U2–U4 PASS except the known `ws_e2e real_process::ignored_daemon_kill_cleans_pty_child`; claude/codex lanes PASS; mutations caught. Merged master: CI green (run 47521476505).
- Not verified: the user's manual tray test (menu, open window, daemon stop/start, check toggles, Quit) — in progress; tray logs are `target/release/data/logs/app-20261205-122508-20552.log` and the daemon logs beside it.

## Failed approaches (do-not)
- Do not relax the job member-list completeness rule in production without the user (S54 TRD 4: GPT reviewer blocked it; held in T-167).
- Do not fix flakes by raising timeouts/retries (ADR-0038); S54 fixed all four at the root.
- Do not run two loop-heavy workers in parallel (bash pile-up, user had to restart).
- Quit-confirm by counting busy agents: the turn signal exists only for claude stream-json and codex app-server and is not sent to the shell; agent-harness-plugins (wt3, `v0.5.0/feat/agent-harness-plugins`) is reworking that area — the user chose the simpler always-shown confirm instead.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -8 v0.5.0/feat/tray-followups` and read `docs/process/S55-tray-followups/README.md`.

## Decisions
User decided (2026-12-05), all recorded in the S55 README:
- Merge before the manual test · 상황: S53 CI green, 60+ commits, findings would be fixed in a new branch anyway · 선택지 test then merge ★ / merge now · 고른 것 「어차피 테스트해도 수정 안하고 모은다는데 그럼 머지는 하고 내가 확인하고 있음 되는거 아님?」 · 추천과 갈림.
- Fix S55 items after merging S53 in a new branch · 상황: the autostart bug predates S53 · 선택지 merge then fix ★ / fix in S53 · 고른 것 「니 생각에는 머지로 닫고 수정하는게 좋을것 같음/」 (asked my view; I recommended merge first) · 추천과 같음.
- Flaky tests must be fixed · 상황: an agent flake appeared in S53 QA · 선택지 record only ★ / fix · 고른 것 「간헐 실패는 고쳐야지. 자꾸 CI 에러 떠서 짜증나는데」 · 추천과 갈림 → S54.
- Sign-in autostart · 상황: one Run value name for all installs, entries left after deleting a portable folder · 선택지 per-install ID + delete StartupApproved on disable + prune dead own entries ★ / without pruning · 고른 것 「문제만 없으면 됨. 찌꺼기는제거하는게 맞지.」 · 추천과 같음 · 조건: 「뭔가 다른곳에서는 위험때문에 안한다고 하면 우리도 안하는 방향」 (survey found no risk reports) · also 「폴더 옮겨도 고유ID로 저장해서 똑같이 적용되게」 → ID in the data folder, move vs copy rule.
- First-hide notice once per data folder, persisted · 고른 것 「ㅇㅇ 같은 방식이면 그렇게하고」 · 추천과 같음.
- Main window: no close button in the title bar; window actions in the tray menu · 상황: a close next to hide invites accidental clicks · 선택지 title-bar × ★ (my earlier proposal) / tray menu · 고른 것 「내말은 트레이 메뉴에 초가하라는 얘기긴 했었는데? … 저기에 닫기하면 실수로 닫힐수가 있어서」 · 추천과 갈림.
- Close windows = unload UI, keep tray/daemon/agents · 선택지 UI only ★ / quit app · 고른 것 「A 창과 화면 닫아야지. 앱 전체종료는 이미 있잖아?」 · 추천과 같음.
- Label "Close windows" without a parenthesis · 선택지 (keep running) / (agents keep running) ★ / none · 고른 것 「그냥 괄호 없는게 맞는것 같은데?」 · 추천과 갈림.
- Quit always confirms that the daemon stops, with "Don't ask again" · 선택지 confirm on alive agents + opt-out ★ / always + opt-out · 고른 것 「에이전트 상관없이 데몬이 종료된다고 알리고 다시보지 않기 하는게 더 심플하고 괜찮아 보이는데?」 · 추천과 갈림 · 근거: 「quit할때 같이 꺼지는게 의도는 맞긴한데」.
Claude decided:
- Tray menu: one stateful window item "Hide main window / Open main window" (Signal, Telegram, OBS, qBittorrent), "Close windows" below it (disabled when no window is loaded), daemon item, checks, Quit last after a separator (OBS, qBittorrent, Podman, Rancher). Title bar unchanged.
- Status-text padding: 8px horizontal + centered text like `SlotErrorBoundary`, one shared style for the six places.
- Autostart safeguards: exact name pattern, skip when the drive is absent, never this install's entry; migrate the old fixed name.
- S54 merge conflicts: dropped S53's T-166 (same flake S54 fixed), kept T-167; regenerated the ADR index.
Undecided (not blocking):
- S54 holds in `docs/tracking.md` T-167: (1) ADR-0454 late-birth residual report-only vs block; (2) member-list completeness rule strict (now) vs trust a whole reply.
- Busy-agent signal for a narrower Quit confirm — revisit after wt3 merges (optional).

## In progress
- None running (all workers finished). The user's manual tray test is ongoing outside the session.

## Worker threads
- None to continue.

## Stop conditions
- Any change to user-visible behavior not in the S55 README.
- Touching agent-harness-plugins interfaces (wt3) — keep S55 off protocol/backend changes.

## Reference paths
- docs/process/S55-tray-followups/README.md · docs/process/S53-tray-only-launch/ · docs/process/S54-flaky-tests/ · docs/decisions/0443–0447, 0450, 0451, 0454 · docs/tracking.md T-167 · src-tauri/src/tray/ (menu, actions.rs `quit_app`, `toggle_autostart`) · src/components/layout/titleRow/CaptionButtons.tsx
