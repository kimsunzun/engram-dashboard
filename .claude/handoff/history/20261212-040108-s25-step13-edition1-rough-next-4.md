# Handoff: S25 step 13 edition 1 — ⓪ shared parts, ① library slot, ③ preset editor committed (rough); next = step 13 ④ agent preset slot

## Know first
- The user is present and drove this session ("쭉쭉 진행해"); this handoff was taken on the user's go-ahead because the session context was large — work did not stop on a problem.
- All work is LOCAL commits on v0.5.0/feat/library-screen; never pushed. Rough commits stay local until the edition gate (TRD §5-4 13 「the commit, like every rough commit, stays local until gate ③」).
- Rough = built with defaults wherever a user decision was open; every such item is in docs/tracking.md (T-211 … T-217) and the commits say "decision pending". The user asked about this and was told so.
- Review pattern that keeps recurring: the cross-family reviewer (codex) produces a long tail of timing-coincidence races on optimistic UI and save flows; the review rule "same pattern two rounds in a row → hold for the user" was applied three times (T-216 (3)(6), T-217 (3)). Apply it early in ④.
- Coder briefs should state the focus-return rule up front ("closing a card, popover, menu or form you are inside puts the focus back where it came from — never <body>"); it was missing in ③ and cost a fix round on every piece.
- Coders sometimes write broken copies of shared files during their own mutation checks (seen once in ③ — no loss); with parallel coders, tell them not to.

## One-line state · next first action
**First action: start step 13 ④ (agent preset slot) — run one read-only scout inventory like .review/s25-code/13-1-inventory.md / 13-3-inventory.md for the ④ text (trd.md §5-4 item 13, the part from "④ agent preset slot" up to "Reference Graph cross-links"), then plan pieces.** ④ scope (from the TRD line): the agent preset slot on the shared PresetEditor (no undo/redo there — SD26; working-folder area with the four lock reasons; problem list incl. agent.launchBlocks working-folder / command-line blocks; codex-terminal unloadable rows; "No presets attached."; no "Presets…" item for takes_presets:false backends), tree "Presets…" / "Duplicate", built-in/default as the plain first row, slot tab "Presets - <agent>", detach-default ConfirmDialog with "Do not ask me again" (hide id detach-default), the launch-success notice popup + the delivery flip (SpawnByCwd.delivery, agent.noticesShown, PROTOCOL_VERSION 11 → 12 — protocol change), the block window hosting the editor in noCard mode, agent tree marks from the daemon roster summary (⛔ / ⚠), launch cue ⟳ "Starting…", Reference Graph cross-links, and the step-11 / step-12a hand-overs: the agent-tree double-click caller for show_launch_blocked, widening the library screen invoke's window check for launch-blocked-* with only the names the block window needs (ADR-0499; src-tauri/src/commands/library_view.rs check_screen_window), the agent-row fallback for agent links (SD17 — select the agent's tree row when no preset slot is open), a per-host option for "outside press clears the selection" (agent-slot acceptance line L186 vs library L203).
- After ④: step 15a (edition 1 docs — load-bearing, /engram-review doc), then edition 2 (file operations) and 15b.

## Repo state (measured 20261212-040108)
- Worktree I:/Engram/apps/engram-dashboard-wt1, branch v0.5.0/feat/library-screen, HEAD 80bb3b51 (+ this handoff commit). vs origin/master: ahead 101, behind 41 (origin/master moved a lot — not merged; merge before ④'s QA or label "base N behind").
- This session's commits (b97d7302..80bb3b51): b2cdf472 item 6 option b + ADR-0497 · 7f532277 tracking T-214 · 0ca10134 step 13 ⓪ + ADR-0498 · 151ef39e + 6860d004 step 13 ① + ADR-0499 · f1051cb8 + 80bb3b51 step 13 ③ + ADR-0500. One ADR commit message reads "ADR-'0500' body" (shell quoting slip in fc05e702 — cosmetic, local).
- Uncommitted: none of ours. ~50 src-tauri/bindings/*.ts line-ending-only " M" noise (empty `git diff --ignore-cr-at-eol`). Untracked not ours: .claude/explain/2026-11-14-living-reference-structure.html, structure-viewer-mockup.html.

## Verification state
- b2cdf472 (12a item 6, per-agent serialized shows): review deep — lead PASS; codex: 1 must downgraded on follow-up, 2 musts judged not must by the user. QA: regression green except T-214 (agent pty kill timing — user: record and move on), mutation 2/2, live run reuse/close-then-show/NotBlocked/NoWindow/two agents/concurrent shows/focus — PASS.
- 0ca10134 (⓪): review full PASS (3 fix rounds). QA PASS — regression green, mutation 2/2, live G1–G4.
- 6860d004 (①): review P0 deep (lead, risk-axis, codex) + panes full; lead/risk-axis PASS; codex remaining only on held T-216 items. QA: regression green except T-215 (LaunchBlockedPage.test.tsx flaky — passed over provisionally, question to the user), mutation 2/2, live L1–L7 PASS.
- 80bb3b51 (③): review full; lead PASS (A and B–E); codex remaining only on held T-217 items. QA PASS — regression green (vitest 3984, workspace 8429, gates 34/34), mutation 2/2, live E1–E9 PASS (incl. a real ⋮⋮ drag in WebView2 via CDP; the session was locked so no OS clicks).
- Not verified: light / e-ink themes (row-state colours are provisional — ⓪); the OS folder picker (Browse…); "+N more" with >5 problems; double-click → library reveal live; real OS mouse drag.
- Re-run QA: /engram-qa per .claude/skill-bindings/qa.md (briefs this session: .review/s25-code/13-*-qa*-brief.md — rebuild for ④).

## Failed approaches (do-not)
- Do not parallelize coders without fixed contact points written as doc comments on exports (P0 contracts in .review/s25-code/13-1-contracts.md worked; piece A's contact points were module-private until review — fix earlier).
- Shell `$` template with ${String(...)} inside a commit message gets quoted (ADR-'0500'); build messages in a file and use git commit -F.
- QA: a formatting-only gate failure (cargo fmt on test code) stops the run; run `cargo fmt -p <pkg>` before handing to QA.
- Reviewers reading while coders edit: point them at a commit with `git show <hash>:<path>` (snapshot commits "review pending" were used for that).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -8 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short | grep -v 'src-tauri/bindings/'`

## Decisions
User:
- (6) 동시 요청 경합 처리 — continued from the previous handoff: option (b) built and committed (b2cdf472).
- codex가 남긴 must 2건 처리 · 상황: (b)안 재작업 뒤 codex 2건 모두 "창 모두 닫기"와의 타이밍 겹침, 데이터 손실 없음, 재작업 상한(5회) 초과 직전 · 선택지 must 아님으로 처리 ★ / 6번째 재작업 · 고른 것 「ㅇㅇ 고친뒤에 쭉 이어서 해.」 · 같음 · 근거(Claude): 정상 사용 재현 경로가 아님
- T-214 처리 · 상황: agent crate pty 강제 종료 타이밍 테스트 3.37 s(기준 2 s), 이번 변경과 무관, 기준점·워크스페이스 실행에선 통과 · 선택지 기록하고 넘어감 ★ / 지금 고침 · 고른 것 「음? 뭔소리야 출력을 쏟아내는 와중에 종료되는게 강종이었지? 나중에 체크? 보는 사항으로 기록만 하고 넘어가면 될듯?」 · 같음 · 근거: 「나중에 체크? 보는 사항으로 기록만 하고 넘어가면 될듯?」
- step 13 착수 시점 · 상황: 세션 컨텍스트 26%, Claude가 핸드오프 후 새 세션을 권함 · 선택지 핸드오프 후 새 세션 ★ / 지금 착수 · 고른 것 「컨텍스트 쌓인게 없는데? 난 시작한줄 알았는데 시작을 안했네」 → 「쭉쭉 진행해.」 · 갈림 · 근거: 「컨텍스트 쌓인게 없는데?」
- 핸드오프 시점 · 상황: step 13 ⓪①③ 커밋 완료, 컨텍스트 큼 · 선택지 지금 핸드오프 ★ / 계속 · 고른 것 「ㅇㅇ 핸드오프하고 다음차례 하자.」 · 같음
Main (each needs the user's confirmation — listed in the commits and tracking):
- ADR-0497 (item 6): per-agent serialization; Reused only for a window a main-thread check finds open; refusal mark at hand-over to the connection; NoWindow closes the window.
- ADR-0498 (⓪): placement engine = the app's own rule (TRD §2-4 hold 10 closed with its default, no @floating-ui); a failed "Do not ask me again" save keeps the dialog open with an alert; unregistered key rows fall through. The "Preset attached to new agents" picker moved into ③ (shares the add popover — R59).
- ADR-0499 (①): one allowlisted invoke library_screen_command (9 names, windows main / slot-popup-* only, per-name argument keys); TanStack Query with window-level triggers and a follow-up read; react-virtual for the list (react-table installed then removed). Packages added: @tanstack/react-query, @tanstack/react-virtual (MIT).
- ADR-0500 (③): undo spans saves (VS Code); one save at a time; root generation re-bound on mount changes; drop-unreadable-lines confirm; react-dnd 14 editor-scoped manager (react-dnd, react-dnd-html5-backend, dnd-core declared at the locked versions).
- Basic keyboard (list arrows, Enter, F5 refresh without webview reload, Ctrl+F) built in ① rough (lead had held it as a question).
- Library 'unreadable' label with reason tooltip; inline rename right after New (Rename menu item stays edition 2); indexing cue after ~300 ms.
Open — ask the user (one at a time, scene first):
- T-217 (③): undo across saves; the daemon dropping unmodeled lines (optional lists in preset.save — daemon change) vs keep the confirm; the held mount-generation pattern; cycle dimming in "+" / ⇐; double-click / preset link dropping the unsaved draft (hold 23); outside press and selection per host.
- T-216 (①): flat "Library 1–4" rows vs nested submenu; query key without daemon id; invoke argument scope; narrow-slot drag; mixed search counts total-only; New → rename races; indirect marker via-preset.
- T-215 pass-over (flaky LaunchBlockedPage test — fix is await waitFor).
- Rough-screen polish seen by QA (not tracked yet — list for the user's first look): library — raw codes in ⚠ tooltips / broken rows, narrow list clipping and light scrollbars on dark, no active-filter cue, focus leaves the list after an inline rename; editor — search popovers do not focus their field on open, focus drops to <body> after Save / drop-confirm Cancel, tag menu focus on the menu itself, picker leaves focus on its trigger, not-found row name shrinks to one letter in narrow panes, lone skill row has no ⋮⋮ (skills are sorted — by design), folder paths rewritten C:/ → C:\ on save, "Show in reference graph" with no empty slot shows developer text, card header dim right after opening, card ↑/↓ steps onto nested read-only rows.
- Unfixed 권장 lists are in each commit body (search "권장" in the commit messages b2cdf472, 0ca10134, 6860d004, 80bb3b51).
- Still open from earlier sessions: T-211, T-212, T-213, ADR-0495 / ADR-0496 confirmation, piece A QA PARTIAL (12a — (g) closed-UI check needs the tray), qa.md 「뒷정리」 change, item 6 holds (tray hide / main ✕ leave block windows; human spawn_into refusals not stored; a tab dropped over a block window is lost), TRD §2-4 holds 11, 12/15/20, 19/21, 23.

## Worker conversations to resume
- None. All codex threads this session were for finished targets; Claude coders/reviewers are not resumable across sessions.

## References
- docs/process/S25-preset-library/trd.md §5-4 item 13 (④ text), §1-9 / §1-10 (agent preset slot, block window, notice popup), §2-4 holds; prd.md (SD/OD lines cited in the inventories).
- .review/s25-code/ (git-excluded): 13-0-inventory.md, 13-1-inventory.md, 13-1-contracts.md, 13-3-inventory.md (spec extracts per sub-part — reuse their shape for ④), the briefs and verdicts of this session.
- ADR-0497 … ADR-0500; docs/tracking.md T-214 … T-217.
- Code: src/components/preset/ (PresetEditor + pieces; contact points on EditorRow / EditorSection / PresetEditorProps), src/slots/library/ (LibrarySlot, libraryQueries, libraryActions, libraryViewStore), src/components/ui/ (FloatingLayer, floatingPlacement, ConfirmDialog, ContextMenu), src/commands/keybindings.ts + focusScope.ts, src-tauri/src/commands/library_view.rs + layout/library_view.rs (SCREEN_COMMANDS), src/pages/LaunchBlockedPage.tsx.
