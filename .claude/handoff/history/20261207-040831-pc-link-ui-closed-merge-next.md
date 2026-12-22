# Handoff: S37 PC-link UI redo — UI decided, PRD/TRD draft 2 committed; next = merge master into the S37 branch (user chose), then TRD review → coding

## Know first
- Mode: autonomous; user said 「막히기전까지 진행하고, 너가 추천하는걸로 알아서해」 — proceed through TRD review and coding until blocked. Korean, SHORT (user hates long text; one picture + ≤3 lines). Never coin words (「입구」 drew a feedback row). UI mocks show only real UI (no annotations) — explanations go in chat.
- **Before showing any UI, audit the whole screen against conventions in ONE research pass** (feedback rows 2026-12-07 ×2 in global-feedback.md). Research workers must count only sources opened this session.
- **User chose option A:** merge master into `v0.5.0/feat/multi-daemon` first, then implement. Dry run `git merge-tree --write-tree --name-only master HEAD` → exit 1, **~79 conflicting paths** (Cargo.lock, CLAUDE.md, ci.yml, daemon control/*, protocol, src-tauri daemon_client/*, layout/*, state/*, slotContentCommands, docs/tracking.md, decisions README …). This is a big integration: do it in a temporary worktree with a senior worker, resolve tracking-ID collisions (S37 branch T-126..T-131 differ from master's; next free ID after T-170), gates green, then continue. Do NOT push master; do not merge S37 into master (user did not ask).
- wt1 (S25 library-screen) will touch tree menus — agent-tree PC filter (U5) stays last, after S25 lands and T-130 is decided.

## One-line state · next first action
UI design closed (mock `.claude/explain/2026-11-27-pc-link-ui.html`, UI-only). PRD/TRD draft 2 committed (04d10c43) but **later decisions below are not yet in the TRD**. Next: (1) merge master into this branch (temp worktree, senior worker); (2) update TRD with the "after draft 2" decisions; (3) /engram-review prd+trd; (4) write ADRs; (5) code U1→U4 (U5 gated).

## Repo state (measured 20261207-040831)
```
## v0.5.0/feat/multi-daemon...origin/v0.5.0/feat/multi-daemon [ahead 4]
?? .claude/explain/
04d10c43 S37: docs(prd,trd,tracking): PC-link UI draft 2 after user decisions; T-127/T-118/T-131/T-170 — review pending
b02f7228 S37: docs(prd,trd): PC-link UI redo and settings slot — draft, review pending
ac8cdfdc S37: chore(handoff): PC-link UI design closed; next = TRD (S37 not merged to master)
863c2130 S37: chore(handoff): daemon link done; PC list slot UI to be redone with the user
```
- Untracked: .claude/explain/ (mocks; final = 2026-11-27-pc-link-ui.html; network explainer 2026-11-29-pc-link-network.html; first-pairing 2026-12-06-first-pairing.html; older sketches obsolete — delete only with user OK).
- Unpushed commits on this branch (handoffs + docs). Stale worktrees under .claude/worktrees/ — removal needs user OK.

## Verification state
- No code changed. Mocks checked by headless-Edge screenshots (several last edits not re-screenshotted: names 현재 PC/다른 PC/근처 PC, switch label, close/cancel, ID hint).
- S37 code unchanged from earlier handoff (CI green d5b516f3; 1e9b32fc test-only fix review pending; two-PC test never run).

## Decisions (user-decided unless marked)
In PRD/TRD draft 2 already: settings = a slot (SlotContent::Settings{tab}), ⚙ in tab row → popout, dockable, per-feature tab registry; shortcut/right-click tabs and app-link section shown dimmed 「준비 중」; PeersSlot removed; master switch default OFF, agent may only request it; three methods (same network / relay / external direct) each toggle, default off; no public address lookup by default — dial by ID + whole relay map + last addrs (Reason Network own-relay mode); LAN name via mDNS only; new-PC window 5 min; redial 2→60 s cap forever, hard-coded (T-170 = settings unification + make tunables settings); jitter already exists (worker found ±20% in ReconnectPolicy default); deny cooldown removed; X = deny; agent card + incoming card copy (Android/Syncthing ko).
**After draft 2 (must be added to TRD):**
- Approval route: **app running → in-app popup; app not running → Windows popup** (user 「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」) — replaces "settings PC tab open" (ADR-0410 amend). Headless Linux: waits/expires; answer later via remote app (T-127).
- Agent card copy: 「에이전트 「builder」에서 PC 「회사PC」를 추가하도록 허용하시겠습니까?」 [허용][거부][거부 및 다시 묻지 않음]; "don't ask again" lasts until daemon restart, no unblock UI (Android allows unblock in settings — noted, not decided).
- 4th toggle 「주소 조회 서버」 (default off; on = publish ID+IP to n0 or own lookup URL) — user 「이것도 온오프」.
- Screen (convention audit applied): switch label 「다른 PC와 연결」 (Claude-chosen, not convention); sections 현재 PC (name hint 「다른 PC에 '…'로 표시됩니다」, full ID + 복사) · 다른 PC (was 연결한 PC/내 PC; status 연결됨 / 연결 요청됨 · 상대 수락 대기 / 연결 끊김 · 최근 연결: …; no agent count) above 근처 PC (Syncthing/LocalSend/Android naming); row action = one [편집] → edit dialog with [제거] bottom-left + confirm 「「X」를 제거하시겠습니까?」[취소][제거]; buttons 「새 PC 연결 허용」 (on: 「다른 PC의 연결 요청 받는 중 (4:32)」 [허용 중지]) and 「다른 PC 추가」; system questions (list changed outside / adopt) shown as a warning line in 현재 PC (Claude-decided).
- Add dialog: ID (editable even when prefilled from 근처 PC), 이름 (my label, default = their broadcast name), 주소 only when external direct is on; hint under ID 「상대 PC의 설정 › PC 연결 › 현재 PC에서 ID를 복사해 붙여 넣으세요」; errors inline (bad ID / own ID / 이미 추가된 PC입니다); [추가] → fields read-only, button 「◐ 연결하는 중…」, [취소] aborts (Carbon/HA/Primer); connected OR request-pending → dialog closes, row shows state (Syncthing/KDE/Android); no response → stays with inline error, [닫기][다시 시도]; all other buttons 「닫기」 (only connecting = 취소) — user rule.
- Redial cap 60 s confirmed with 10-source survey (daemons 30–128 s).
Open: tracking ID collision resolution during merge; T-130; two-PC test; Cato/company network policy is the security team's call.

## Resume command
`git -C I:/Engram/apps/engram-dashboard status -sb && git -C I:/Engram/apps/engram-dashboard merge-tree --write-tree --name-only master HEAD | head -5`

## Reference paths
- .claude/explain/2026-11-27-pc-link-ui.html (UI spec) · docs/process/S37-multi-daemon/prd-pc-link-ui.md · trd-pc-link-ui.md
- crates/engram-dashboard-daemon/src/ask_user.rs (route) · link/peer/approvals.rs (DENY_COOLDOWN) · link/peer/runtime.rs (dial policy) · transport/src/iroh.rs
- Feedback rows this session: global-feedback.md (memory-only research; coined term; mock without conventions; whole-screen audit).
