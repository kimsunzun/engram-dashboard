# S53 tray-only launch — PRD/TRD reviewed 3 rounds; stopped for two class-level user decisions before coding

## First, know this
- The user went to sleep and said: 「나 잘테니깐 할수있는데 까지 쭉 진행해. 한 30프로 남으면 핸드오프하고」. Nothing is coded yet. No merge to master was done or intended.
- The PRD+TRD review is NOT closed: round 3 = risk-axis reviewer PASS, codex FIX (3 must). Two finding classes recurred across consecutive rounds, so per engram-review flow §4 they became holds raised to the user as classes (docs/tracking.md T-149). Do not start coding before the user picks.

## One-line state · next first action
- State: S53 docs only — PRD 0.4, TRD 0.3, trd.html (Korean diagrams, reflects TRD 0.1 + nothing after), two research reports, tracking T-149.
- Next first action (proposal): ask the user the two class decisions in T-149 (Class 1 UI build vs hide/show ordering; Class 2 tray daemon state vs stop/quit flights) plus UD3-revised and H1–H5, in plain user-scene terms; then have the TRD author apply them, re-review (codex new call — see thread note), write the ADR (/engram-adr), then /engram-implement coding units U1→U8.

## Repo state (measured 2026-12-03 04:02 before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-only-launch` (cut from origin/master 1c64af51), HEAD 7026ae70, ahead/behind origin 0/0, no tracked changes. Untracked: old `.claude/handoff/attachments/*` (pre-existing) + new `.claude/handoff/attachments/s53-trd-review-2026-12-03/` (review/collector files, untracked on purpose).
- The previous branch `v0.5.0/chore/s48-followups` was fully merged into master; this worktree switched away from it.
- Also committed in I:/Engram (separate repo): one global-feedback row (core/claude-global-shared/references/global-feedback.md).

## Verification state
- Ran: nothing executable (docs only). Reviews: round 1 (lead FIX 5 must · risk FIX 3 must · codex FIX 5 must) → TRD 0.2; round 2 (lead PASS · risk FIX 1 · codex FIX 4) → TRD 0.3; round 3 (risk PASS · codex FIX 3 must + 1 hold + 1 batched; lead not re-called — had no must).
- Not verified: anything at runtime (worker-thread build of static main, foreground on first-paint show, memory numbers AC6). trd.html not updated since TRD 0.1.
- Gate status: TRD 0.3 = gate NOT passed (do not code from it as final).

## Failed approaches (do-not)
- Do not keep fixing Class 1 / Class 2 case by case — three rounds each produced new cases (that is why they are holds).
- UD3(a) "retry on next open" is infeasible: a failed main stays in Tauri's manager (ghost entry) → `WindowLabelAlreadyExists`; tauri-runtime-wry decides WebView2 presence once per process.
- Thread-name assertions cannot separate client-runtime async workers from tokio blocking-pool threads (same name `engram-daemon-client`).

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline origin/master..HEAD` and read `docs/tracking.md` T-149.

## Decisions
User decided:
- (묻지 않음) tray split research · 상황: tray lives in the app process (ADR-0026 reversed ADR-0023 split) · 선택지 없음 · 고른 것 「간단하게 리서칭 해봐」 → survey done (docs/research/tray-process-topology-survey-2026-12-02.md) · 추천과 — .
- Topology · 상황: one client can face several daemons; a central tray vs per-folder pair · 선택지 A per-folder 1:1 ★ / B central tray · 고른 것 「한마디로 지금 1:1로 하고 hidden 만 집중하자는거지? 그래 그냥 그렇게 하자」 · 추천과 같음.
- Hidden boot builds no UI · 상황: today --hidden builds main+pop-outs+spare hidden · 선택지 lazy UI in one process ★ / separate tray process · 고른 것 「그냥 히든모드에서는 클라 UI 로드 자체를 안하면 되는거 아님?」 then 「어 일단 아이콘 띄우기가 하나 있고, 그 상태에서 UI 실행하면 기존하고 동일한 룰로 가면됨」 · 추천과 같음.
- Tray-only entry · 상황: portable folder, no installer/shortcuts (ADR-0100) · 선택지 engram-tray.exe ★ / Start-menu shortcuts / none · 고른 것 「engram-tray.exe로 트레이만 뜨는건 좋다 쳐」 (no objection afterwards) · 추천과 같음.
- daemon.stop on the shell side · 선택지 move / 안 함 · 고른 것 「근데 개념적으로 셸쪽이 맞긴함.」 · 추천과 같음.
- Tray menu · 상황: menu = Start daemon · Stop daemon · Start at sign-in (check item) · Quit; UI opens only by left click · 선택지 add Open item + one state-following daemon item / keep · 고른 것 「메뉴에도 있는게 좋을것같은데? 그리고 데몬 켜기 끄기가 아니라 한 메뉴로 안되나?」 then 「ㅇㅇ」 · 추천과 같음 (Claude agreed after user proposed; precedent Tailscale/Syncthing Tray).
- UD1–UD4 defaults · told "no reply = defaults" · 고른 것 요지: no objection · UD3 later found infeasible → now a hold.
- Proceed autonomously · 고른 것 「나 잘테니깐 할수있는데 까지 쭉 진행해. 한 30프로 남으면 핸드오프하고」.
Claude decided:
- Review intensity deep (lifetime/concurrency/exit risk); codex as cross-family.
- New crate `crates/engram-dashboard-tray-launch` (std only) for engram-tray.exe — to be reported to the user (CLAUDE.md 모듈 rule) when coding starts; CLAUDE.md 「모듈」 + qa binding need lines.
- Stopped before coding because of the class holds (instead of provisional coding).
Undecided (blockers): T-149 Class 1, Class 2; UD3 revised (terminal Failed); H1–H5 (TRD §16); codex round-3 hold: H5 must cover Tauri's own dialog.

## In progress
- None running.

## Worker threads to continue
- codex round-3 thread: session id `01a2381e-1f3e-7f00-947d-0a660b2f759c`, target trd.md @ f94ca693, tokens used 87,787, verdict file `.claude/handoff/attachments/s53-trd-review-2026-12-03/s53-trd-rereview3-codex.md`. After the TRD changes for the class decisions, the target's decisions change → prefer a new codex call.
- Claude TRD author/reviewer agents from this session cannot be resumed in a new session.

## Stop conditions
- Any coding before the user answers T-149 Class 1/2 and UD3.
- Pushing/merging to master (needs CI green + user ask).

## Reference paths
- docs/process/S53-tray-only-launch/{prd.md, trd.md, trd.html, README.md}
- docs/research/tray-process-topology-survey-2026-12-02.md · docs/research/daemon-starter-layer-2026-12-02.md
- docs/tracking.md T-149 (open decisions), T-81
- .claude/handoff/attachments/s53-trd-review-2026-12-03/ (all review rounds, hidden-boot-facts.md code map)
