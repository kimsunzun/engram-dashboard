# Handoff: S37 PC-link UI redo — all UI questions closed, final draft HTML ready; next = TRD (user away, autonomous)

## Know first
- Mode: autonomous; user is away (said 「쭉 진행해 나 외출할게」). Auto-save threshold 60%. Korean, short, answer first; explain from the user's side; draw screens as HTML when the user is confused (they asked for one-page-per-screen, then "all in the settings window").
- **Branch `v0.5.0/feat/multi-daemon` (S37) is NOT merged to master.** master is at S54 (f58937fa). tracking.md IDs collide: S37 branch T-126..T-131 are different items from master's T-126..T-139. Decide with the user: continue the UI redo on the S37 branch (it is S37's remaining item) vs merge S37 into master first (renumber tracking items). Do not merge to master without the user.
- wt1 (`I:/Engram/apps/engram-dashboard-wt1`, v0.5.0/feat/library-screen, S25 screen stage) will refactor tree right-click menus / agent tree — the agent-tree PC filter must not overlap: put it as the last unit, start after S25 lands.
- CLAUDE.md: user decision → TRD → user decision → implement. TRD not yet written; coding only after the user approves the TRD.

## One-line state · next first action
UI design interview finished; final approval draft = `.claude/explain/2026-11-27-pc-link-ui.html` (untracked). The user did not explicitly approve the whole page but said 「이정도면 쭉쭉 진행할 정도」 and told me to proceed.
**Next first action:** /engram-implement for the PC-link UI redo — read `.claude/skill-bindings/implement.md`, write PRD+TRD (in docs/process/S37-multi-daemon/ or a new S<n> folder per the branch decision above), run PRD+TRD review, then STOP for the user's TRD decision. Copy research for "add device" finished after the last report (Syncthing: button "+ Add Remote Device", field "Device ID", helper says where to find the ID on the other device and that the other side must add you too) — the user already picked 「+ 다른 PC 추가」.

## Repo state (measured 20261206-144248)
```
## v0.5.0/feat/multi-daemon...origin/v0.5.0/feat/multi-daemon [ahead 1]
 M docs/tracking.md
?? .claude/explain/
863c2130
```
- Ahead 1 = the previous handoff commit (unpushed). This handoff commit comes after.
- **Uncommitted (not gate-related, docs only):** docs/tracking.md — T-127 rewritten (app → remote daemon directly with per-device identity, shape B, own topic), T-118 (headless approval candidate = one-time pairing code, orca precedent), new T-131 (command palette). These IDs will collide with master on merge.
- Untracked: .claude/explain/ (sketch pages; final = 2026-11-27-pc-link-ui.html; network explainer = 2026-11-29-pc-link-network.html; older sketches and the 2026-11-27-pc-link-ui/ folder are obsolete — delete only with the user's OK).
- Stale worktrees under .claude/worktrees/ — removal needs the user's OK.

## Verification state
- No code changed this session. Draft HTML checked by headless-Edge screenshots (last full check before the copy edits; copy edits not re-screenshotted).
- S37 code state unchanged from the previous handoff (CI green on d5b516f3; 1e9b32fc test-only fix still review pending; two-PC real test never run).

## Do-not / lessons
- When writing HTML by string replace of `</style>`, re-add `</style>` — I blanked the page twice this session. Screenshot after writing.
- Research workers may answer from memory: require "only sources opened this session count" (feedback row filed in global-feedback.md, committed in Engram 658dff1).
- Do not assume app UI pieces exist: there is no floating in-window slot; popout (`slot.popout`) exists and is dockable.

## Resume command
`git -C I:/Engram/apps/engram-dashboard status -sb && git -C I:/Engram/apps/engram-dashboard log --oneline -3 && git merge-base --is-ancestor v0.5.0/feat/multi-daemon master; echo merged=$?`

## Decisions (this session)
User-decided:
- (묻지 않음) slot extensibility · 「여기서 플러그인 시스템을 설계할건 아니고 … 대비해서 작업」 · then 「수정이 크지 않은 방향으로만」 → T-116 stays; prepare only (one folder per slot, data via daemon commands).
- Same-LAN auto-approve · 선택지 keep human approval ★ / LLM auto-approve · 고른 것 「어쨋든 승인 유지해. 에이전트 기준에서는 연결했으니? ok 누르시면 됩니다」 · 같음 · 조건: no option to turn approval off (Claude recommended, user did not object).
- Client→remote daemon shape · 상황: no empty-daemon precedent (Docker, VS Code Remote, herdr, orca) · 선택지 A empty daemon on viewer PCs / B app connects directly ★ (after research) · 고른 것 「일단 자리만 만들어두고 클라 연결은 별도 주제」 · 같음 → T-127.
- Settings location · 고른 것 「설정UI에 탭만 추가」 + settings = a slot, opened by ⚙ in the tab row as a popout, dockable (「팝아웃하면 되는거아냐? … 슬롯으로 띄우라니깐」); generic settings shell with per-feature tab registration (「옵션 패널도 만들어줘 껍데기만」).
- ⚙ placement · 선택지 tab-row empty space ★ / menu slot · 고른 것 「니말대로 좋아보이네 탭줄에 빈 공간 있으니」 · 같음; command palette → T-131 later.
- Old PC list slot (PeersSlot) · 선택지 remove ★ / keep · 고른 것 「몰라 없애」 · 같음 · consequence: approval route becomes "settings PC tab open → app, else OS dialog" (ADR-0410 change).
- Agent tree · other PCs grouped; per-slot PC filter (default all, last one cannot be unchecked, saved with layout) · 고른 것 「PC별 필터」 · 조건: avoid overlap with wt1 refactor.
- Same-network discovery · 선택지 include ★ / later · 고른 것 「같은망 찾기 넣어」 · 같음 · name broadcast via iroh user data (≤245 B), user-set name default = computer name, show ID suffix.
- Add-PC confirmation step · user: 「UI 디자인은 … 너가 채워줘서 html 보고 때 함께」 → Claude designed (wait ≤10 s, 3 results, PC stays in list) — 10 s convention unchecked.
- Deny cooldown · 상황: no source uses a timer after one deny (Chromium embargo only after 3 dismissals) · 고른 것 「x닫기든 뭐든 거절이 맞는데 다시 시키면 팝업 다시 뜨는게 맞지」 → X = deny, remove the 10-min cooldown (ADR-0394 change).
- 「준비 중」 placeholders shown dimmed in the real app (app-link section, shortcut/right-click tabs) · 「실제 앱에서 흐리게 해서 준비 중이라고 짧막하게」.
- Field help · always-visible one-line descriptions (VS Code/Windows/GNOME/Obsidian), no 「? 자세히」 links · 「어차피 상대방도 클로드에 물어볼거라서」.
- Button copy 「+ 다른 PC 추가」 · 「다른 pc 추가가 맞음」; deny-forever copy → Claude decided 「거절하고 다시 묻지 않기」 + helper (Android "Don't allow & don't ask again") per user 「리서치 해서 결정」.
Claude-decided: regenerate key = destructive button + confirm dialog, default Cancel (GNOME); network section collapsed; discovered PCs already paired are not listed.
Open: branch base (S37 vs merge first); TRD; T-130 (S37 directory row cap); two-PC test; tracking ID collision.

## Reference paths
- .claude/explain/2026-11-27-pc-link-ui.html (final draft — the spec source for PRD/TRD)
- .claude/explain/2026-11-29-pc-link-network.html
- src/components/slot/PeersSlot.tsx (to remove) · src-tauri/src/layout/types.rs `SlotContent` · src/commands/slotMenu.ts `registerSlotMenu`
- crates/engram-dashboard-daemon/src/link/peer/approvals.rs (`DENY_COOLDOWN`) · ask_user.rs:378 (Closed → Deny) · transport/src/iroh.rs (`MdnsAddressLookup`)
- iroh-1.4.1 endpoint.rs:648 `user_data_for_address_lookup` · iroh-mdns-address-lookup-0.6.1 lib.rs `subscribe` / `DiscoveryEvent`
- docs/decisions/0394, 0410, 0060 (to supersede/amend)
