# Handoff: S37 — daemon↔daemon done and pushed; the user wants the PC list slot UI scrapped and redone with them (design first)

## Know first
- Mode: autonomous (user 「일단 진행할건 진행하고 자율로」). Korean, short, big picture first; never coined labels (no "U4", "C3" in user text) — describe what happens. **Explain from the user's side first**: this session the user was frustrated repeatedly by inside-out explanations (lock spans before the concept). Start from what they see, then why, then mechanism.
- **The user did not know the PC list slot UI had been built** (「UI 나하고 얘기도 안하고 만들어뒀다는거잖아. 나는 니가 뭘만드는지도 모르고」). For the UI topic: show a layout (what goes where, 2–3 key states) and get the user's decision BEFORE any coding (feedback recorded in engram-implement).
- Principle the user restated: everything works through the daemon and LLM commands; the slot is only display and the user's own control (true today: peer.* on the daemon bus; approve/deny human-only; OS dialog when no slot).

## One-line state · next first action
S37 code (peer link, remote mail, agent directory, approvals, app slot) is committed and pushed on `v0.5.0/feat/multi-daemon` @ 1e9b32fc; CI green on d5b516f3 (later commits are docs + one test). Remaining: the UI redo (user), the two-PC real test (user, needs a UI), T-130 decision.
**Next first action (proposal):** start the UI topic by asking the user what they want the PC/peer UI to do and look like — present a layout sketch for decision; remove the current PC list slot as part of that topic (user: 「니껀 걷어치우고」). Do not delete code before the user confirms the plan for its replacement (approval routing depends on "a PC list slot is open" — ADR-0410; without a slot every question goes to the OS dialog, which works).

## Repo state (measured 20261124-012857)
- Branch v0.5.0/feat/multi-daemon @ 1e9b32fc, 0/0 with origin (this handoff commit comes after).
- Untracked: `.claude/explain/` (old explain pages + today's `2026-11-24-s37-communication.html`; leave).
- Stale worktree `.claude/worktrees/agent-aa9b381c25983f83e` (U4, merged) — removal needs the user's OK (deletion).

## Verification state
- U3b QA: workspace 5997 passed, gates 32/32, frontend 2948, claude lane 4/5 (the flake → T-128, now test-fixed), mutation 2/2.
- U4 QA (merged tree): workspace 6030, gates, frontend 3031, claude lane, mutation, GUI slot render / approval card / OS dialog reroute / language switch PASS. PARTIAL: WebView2 activating-click order not checked (session locked) → `docs/unverified-tests.md`.
- CI run 45199033570 on d5b516f3: success (gates, frontend, backend).
- **Not run (review pending):** commit 1e9b32fc (test-only fix of `control_send::c2_live_mid_turn_send_parks_and_delivers_after_turn_end`) — build-checked only (`cargo check -p engram-dashboard-daemon --test control_send`); runs with the claude lane at the next QA. Re-run: `cargo test -p engram-dashboard-daemon --test control_send -- --test-threads=4 --exact c2_live_mid_turn_send_parks_and_delivers_after_turn_end`.
- Two-PC real network: never run (TRD §6 U5 row lists the checks).

## Do-not / lessons
- Do not tell agents/users to hand-edit `peers.<account>.<machine>.json` (network settings, addresses): it is MAC-signed; a hand edit flips the feature off until accept_list. Use `engram peer.edit` / `peer.setNetwork`.
- `git commit -- <untracked path>` fails; `git add` first.
- Codex rescue runs read-only: it cannot write result files — save its hand-back yourself.
- The previous handoff claimed round-3 edits on disk; they were not — measure trees, don't infer.

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -5 && gh run list -w ci.yml -b v0.5.0/feat/multi-daemon -L 2`

## Decisions (this session)
User-decided:
- PC list visibility rule for approval routing · 상황: TRD said active tab of a non-minimized window, U4 code used focused window + 30 s fallback, both need visibility reports to the daemon · 선택지 focused + 30 s ★ / TRD rule · 고른 것 「그냥 앱이 있냐없냐만 구분하면 되지 않음? 최소화까지 감지하려면 별도로 데몬에 보내야되잖아.」 · 갈림 → ADR-0410 (Claude narrowed to "attached with a PC list slot open").
- Buried question handling · 상황: app present but window hidden · 선택지 app presence + 30 s fallback to dialog ★ / none · 고른 것 「묻히는건 알아서 유저가 해야지. 아니면 승인 나오면 클라쪽에서 최소화 풀던지」 · 갈림.
- How the app signals a new question · 선택지 taskbar flash ★ / restore window / nothing · 고른 것 「일단 작업표시줄 깜박임으로 한다고 치고 당장은 하지마」 · 같음 · 조건: 「작업표시줄 관련해서 클라쪽 하고 분리해서 따로 가질거거든」 → T-126.
- (묻지 않음) tray launcher · 「작은 전용 트레이 프로세스를 가진다니깐. 이건 나중 주제로」 · 「합쳐서 위로 올리던지」 → T-126 (merged T-81, T-15).
- Directory size bound · 상황: multi-part snapshot buffer unbounded from a trusted broken PC · 선택지 cap the in-progress buffer (20 MiB) ★ / tolerate · 고른 것 「iroh로 보낼때는 그쪽룰로 하면 되는거 아님?」 then 「어 그렇게하면 되긴하는데」 · 갈림 · 근거: QUIC already splits; Reason Network precedent (4 MiB single frame) → ADR-0411.
- (묻지 않음) client↔daemon carrier · 선택지 keep WS locally, iroh for remote/mobile later ★ / switch WS to iroh · 고른 것 「어 항목으로 적고. 다른곳은 어떻게 하는지 리서칭해봐」 · 같음 → T-127 + docs/research/remote-client-carrier-2026-11-23.md.
- (묻지 않음) keep going autonomously · 「일단 진행할건 진행하고 자율로」.
- Tray-hidden app = absent? (T-129) · 선택지 absent → OS dialog ★ / keep · 고른 것 「트레이를 숨김 상태면 앱 없음으로 보는게 이상하잖아 … 클라가 있는데 클라 프로세스 타서 처리해야지 … 최소화 최대화 할때 데몬에 매번 보낼려고?」 · 갈림 → closed, tray signalling noted in T-126.
- Pre-existing send race (T-128) · 선택지 test-only fix ★ / kernel change · 고른 것 「일단 a는 a로 하면 되는데」 · 같음 → test fixed (1e9b32fc, review pending).
- (묻지 않음) PC list slot UI · 「니껀 걷어치우고, 일단 핸드오프하자」 · 근거: 「UI 나하고 얘기도 안하고 만들어뒀다는거잖아」 · 조건: UI is the next topic, discussed first.
Claude-decided: approval route narrowed to "a slot open" (no slot → nowhere to answer); over-cap directory sent cut with a warning; Mail text over 512 KiB refused before queueing (ADR-0413); app copy and slot read without agent rows (16 MiB cap); U4 committed with QA PARTIAL by the earlier user rule (unverified-tests); review holds → T-130.
Open: T-130 (row cap on directory copies); UI redo; U5 two-PC test; stale worktree removal.

## Reference paths
- docs/process/S37-multi-daemon/trd.md (U3b, U4 status lines; §6 U5 row)
- docs/decisions/0410-*.md · 0411-*.md · 0413-*.md
- docs/reference/structure/peer-link.md
- .claude/explain/2026-11-24-s37-communication.html (communication briefing)
- src/components/slot/PeersSlot.tsx (the slot to be redone) · src/commands/slotContentCommands.ts (`slot.fill.peers`)

## Feedback recorded this session
engram-qa (hooksPath literal check), engram-implement (show a layout before coding new screens).
