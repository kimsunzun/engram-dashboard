# Handoff: S25 client stage — 12a pieces A/B coded and committed locally; next = rework 12a item (6) to serialize block-window requests per agent (user chose option b), then its QA, then step 13

## Know first
- The user woke at ~11:00 (2026-12-11) and said 「ㅇㅇ 쭉 진행하고, 핸드오프가 이득이 될때 핸드오프 하면 될듯.」 — keep going autonomously; hand off when it pays. This handoff was taken because the session context was very large, not because work stopped.
- All work is LOCAL commits on v0.5.0/feat/library-screen; never pushed. Commits with "decision pending" carry tracking rows (T-212, T-213) and TRD holds built with defaults.
- codex reviews ran with `-c model_reasoning_effort="high"` on every call (header verified on the first call: model gpt-6.2-sol, effort high). A codex thread past ~200k tokens used was restarted fresh per the briefing guide.
- Review rule hit in item (6): the same must pattern (concurrent show / close / build / refusal interleavings) kept producing new instances in rounds 2 and 3 → stopped fixing instances, raised the pattern to the user, who chose (b).
- QA cost: most wall time is QA (38–57 min per run); inside QA the cleanup recycle of ~30 wrapper .bat files took 16–23 min in a locked session and once stalled a worker (600 s watchdog). The user was asked whether to change qa.md 「뒷정리」 (keep the .bat files inside $QA_TMP) — no answer yet.

## One-line state · next first action
**First action: rework 12a item (6) per option (b) — serialize every show request for one agent (bus agentPresets.showBlocked and the webview invoke show_launch_blocked) through one per-agent queue / single-flight so the remaining interleavings cannot occur; then light delta review on the change (deep intensity was used for this piece — a re-review must not lower it: lead + codex on the delta, risk-axis rounds are used up), then QA (full regression + live run b1–b9, see .claude/... none — brief text in the previous QA brief, rebuild it from the item description below).** 125c0ffc is a snapshot: review PASS by both Claude reviewers, codex pattern findings moved to the (b) decision, QA run 1 FAIL on dark-theme text (fixed and lead re-reviewed PASS), QA NOT re-run → 게이트 미통과.
- Remaining codex must instances the (b) rework must make impossible (from .review/s25-code/codex-12aB6-r4-verdict.md): M1 residual — a close between view_of and the posted raise still answers Reused; M2 residual — a show that started with no window can overwrite a newer window's list (lead N2 same); new — a fresh refusal discarded when the relay waits and a Running-then-exit happens before send (mark taken before send); new — a waiter's retry can reopen with superseded reasons. Lead N1 (권장): after NoWindow, an open window says "Nothing blocks this launch now." while the agent is still blocked (I asked the coder to empty it — that made the false statement) → close the window on NoWindow or keep its rows.
- QA observations to carry into the (6) rework or report: (i) a closed window re-shown after the cause was fixed opens with the old held reasons first (rule as written; visible to a person) — under (b) consider always running the dry run when no window is open and held reasons are older than…, or keep and report; (ii) open block windows keep the English OS title after a language switch; (iii) window.hideAll leaves block windows visible (hold — TRD defers tray hiding to P11; ADR-0229/0302 say closing main hides all windows); (iv) placement treats content size as outer size (≈9 px invisible border; flip-left overlaps the row ≈7 px; clamp uses full monitor not work area); (v) two unanchored windows open at the same spot (B covers A).
- After (6) passes: 12a is done except the held draft pieces (hold 23). Then step 13 edition 1 rough screens (local commits; the user looks before polish). Step 13 ④ also carries the step-11 hand-overs and the human double-click caller for show_launch_blocked.

## Repo state (measured 20261211-110603)
- Worktree I:/Engram/apps/engram-dashboard-wt1, branch v0.5.0/feat/library-screen, HEAD 125c0ffc (+ this handoff commit). vs origin/master: ahead 85, behind 2 (origin/master = 87a144ed: S63 docs-only — worker-rules and skill bindings translated to English; not merged yet — merge before the next QA or note "base 2 behind").
- This session's commits: f0f031ad (merge origin/master 800153b2; ADR index conflict resolved in number order) · d82725e4 + 40e40475 (piece A QA fix, ADR-0495) · f882ed60 (item 8) · db04b8e0 + b3ba7f92 (item 4, ADR-0496) · 125c0ffc (item 6 snapshot).
- Uncommitted: none of ours. ~50 src-tauri/bindings/*.ts line-ending-only " M" noise (empty `git diff --ignore-cr-at-eol`). Untracked not ours: .claude/explain/2026-11-14-living-reference-structure.html, structure-viewer-mockup.html.
- Leftover temp folders not from this session's QA runs: %TEMP%/engram-qa-20261211-023426, engram-qa-11a2fix-1796886963240 (untouched; no process holds them).

## Verification state
- 40e40475 (piece A fix, tree incl. 9344f13d): QA = full regression PASS (workspace 8340, lib_unit 1875, vitest 3430, gates 34/34), mutation 1 caught + 1 survived (manager.rs update_roster_names `ask <= roster_applied` → `<`, judged equivalent: an ask number is answered once), live run (a)–(f) PASS incl. (e) in five states; (g) closed-UI refusal NOT run → **QA PARTIAL** (piece held; row in docs/unverified-tests.md). Review deep 2 rounds PASS.
- f882ed60 (item 8): review deep 2 rounds PASS; QA PASS (workspace 8353, lib_unit 1884, layout_commands 202, vitest 3438, mutation 2/2, live s1–s6).
- b3ba7f92 (item 4): review deep 4 rounds PASS; QA PASS (workspace 8378, lib_unit 1907, vitest 3440, license generator, mutation 2/2, live l1–l4, l6; l5: a >260-char path reveal fails as os-refused — open 권장).
- 125c0ffc (item 6): QA run 1 = regression PASS (workspace 8421, lib_unit 1948, vitest 3446), mutation 2/2 caught, live b1 FAIL (dark text) → fixed (vitest 3447, lead PASS), b8 not run; **게이트 미통과** until re-QA after the (b) rework.
- Re-run QA: /engram-qa per .claude/skill-bindings/qa.md; briefs this session were written per item (scratchpad, not durable) — rebuild from the binding + the item description.

## Failed approaches (do-not)
- Staging a path list taken from `$` output in the REPL: stderr is merged, so "warning: … LF will be replaced" lines end up in the list and `git add` fails with exit 128 — filter lines starting with "warning:".
- Running an ADR `new` (script commits) while a QA run is measuring: HEAD changes under the fingerprint — run ADR scripts after QA, then compare the code part of the tree with the QA TREE (`git diff --stat <QA TREE> <staged tree>` shows only docs).
- QA recipe for a blocked agent: a missing item does NOT block (ADR-0374 / T-112 — skipped with a notice); use a broken preset YAML (kind broken, yaml-syntax) or a working-folder rule (codex-working-folder-unsafe with '&' in the folder).
- QA no-UI state: window.hideAll keeps the UI; window.unloadAll destroys every webview and the CDP port — a closed-UI check needs the tray.
- createClaudeProfile(name, cwd, …): the roster/tab name is the cwd folder name, not name (feedback row written to engram-qa feedback.md).
- Coder workers near ~500k tokens: hand over to a fresh coder with a brief instead of continuing (done for item 6 round 3).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -8 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short | grep -v 'src-tauri/bindings/'`

## Decisions
User:
- (6) 동시 요청 경합 처리 · 상황: codex가 3라운드째 같은 유형(같은 에이전트 차단 창 요청·닫기·생성·거부 응답이 수 ms 안에 겹칠 때 창 없이 "재사용" 응답 등)의 새 경우를 냄, 데이터 손실·잘못된 파일 열기 없음, 미커밋 아님(125c0ffc 스냅샷) · 선택지 (a) 남은 경우 계속 막기 / (b) 에이전트별 요청 직렬화 ★ / (c) 그대로 둠 · 고른 것 「ㅇㅇ 쭉 진행하고, 핸드오프가 이득이 될때 핸드오프 하면 될듯.」(요지: 추천 (b)에 동의하고 진행) · 같음 · 근거(Claude): 직렬화하면 경합 유형 자체가 사라져 수정 1회·리뷰 1회로 끝남
- (묻지 않음) 자리 비움 중 자율 진행 · 상황: 12a 진행 중, 결정은 기본안 · 선택지 없음 · 고른 것 「자러감. 쭉쭉 진행 하면 될듯.」 · — 
- (묻지 않음) 핸드오프 시점 · 상황: 세션 맥락이 큼 · 선택지 없음 · 고른 것 「핸드오프가 이득이 될때 핸드오프 하면 될듯.」 · —
- (묻지 않음) origin/master 병합 · 상황: 사용자가 「아 Claude.md 인가? 업데이트는 받고」라고 했고 Claude가 origin/master 병합으로 읽어 f0f031ad를 만듦, 사용자는 뒤에 「아냐 잘못 얘기한거야. 다른 세션에 할말을 잘못한거 쭉쭉 진행해.」 — 병합은 유지(되돌리기 제안했으나 답 없음) · 선택지 병합 유지 / 되돌리기 · 고른 것 요지: 계속 진행 · 미상
Main (under the delegation; each needs the user's confirmation on return):
- Piece A name source: shell asks agent.list on link-up (after forgetting the old link's live set) and after each ProfileListUpdated; panel title follows the tree rule (ADR-0495). Rejected: wire AgentProfile name field (protocol + daemon change — weak, narrative), shell re-deriving names (cannot match on-disk canonicalize), per-slot label in ViewSnapshot (stale for unfocused slots).
- Rework-cap count for piece A read as 5 (r1, r2, r3+QA1 combined, QA2, review fix) — the last allowed round; uncertain whether r3 and QA1 fixes were one round in the previous session.
- Item 8: known ids detach-default, mount-remove only (R18 delete-with-references has no "Do not ask me again"; Discard All held). Bus settings.set accepts "" only for id-set keys (T-212 asks). Tab "Agents" built (hold 18 default); key in shell settings (hold 16 default).
- Item 4: hold 22 default built (reveal non-allowlisted types; T-213 asks, with the Explorer icon/NTLM exposure note); ADR-0496 local OS helpers screen-only (LLM exception list updated); locked-file reveal (codex F2) left — needs a daemon wire change (optional text on library.skillMember / open-without-text on library.read); npm @tauri-apps/plugin-dialog removed (package change — report to the user); plain_path also changes normalize_folder near the 260 limit.
- Item 6: argument `agent` (#[agent_ref]) instead of `{agentId}`; answer words Opened/Reused/NotBlocked/NoWindow; NoWindow for any agent with no library preset; anchor in the calling window's CSS px; no-anchor default centred on main; Alt+F4 allowed (codex withdrew after a follow-up).
Open — ask the user:
- Piece A QA PARTIAL: accept with the unverified row, or run (g) with the tray.
- T-212 (item 8): Quit dialog inside the reset? empty value on the bus?
- T-213 (item 4): hold 22 reveal vs refuse.
- ADR-0495 option confirmation; ADR-0496 exception.
- qa.md 「뒷정리」 change to cut recycle time (asked, unanswered).
- Item 6 holds: tray hide / main ✕ leaving block windows visible; human spawn_into refusals not stored; a tab dropped over a block window is lost (LOST_DROP).
- Unfixed 권장 to list: piece A — no test covers apply::ask_agent_roster's new_link branch; asks not coalesced (blocking daemon read per profile broadcast); a stale old-link reply can briefly overwrite names. Item 8 — reset failure shows the shell's English error in the Korean UI; truncated duplicate echo ids. Item 4 — >260-char reveal fails (Explorer refuses \\?\); Tauri reveal re-simplifies a verbatim path with dunce; JoinError reported as os-refused; a refusal racing the limit can come back as io-timeout. Item 6 — outer vs inner position / work area; CLAUDE.md 「Modules」 says "One window (main)" (doc fix).
- Still open from earlier sessions: TRD §2-4 holds 11, 12/15/20, 19/21, 23; T-211; 7de4f5dd QA status; ADR-0490/0492/0493 weak rejected alternatives; spec-brief.html cleanup; test sessions left by QA lanes in ~/.codex and ~/.claude/projects.

## Worker conversations to resume
- codex item-6 reviewer: session 01a26297-d1e7-7ac1-b5c5-ccc31b2005d8 (fresh thread for round 4; tokens used 81,741; last verdict .review/s25-code/codex-12aB6-r4-verdict.md — FIX on the pattern instances). Resume it for the (b) delta re-review (same target).
- Claude reviewers / coders of this session are not resumable across sessions — spawn fresh with the .review/s25-code/ material.

## References
- docs/process/S25-preset-library/trd.md §1-7, §1-9, §2-4, §5-4 step 12a / 13, §6-2; .review/s25-code/trd-12aB.md (extract), trd-12aB6-extra.md.
- .review/s25-code/ (git-excluded): 12aB6-*.patch, codex-12aB6-*-verdict.md (item 6 rounds), 12aB4-*, 12aB8-*, 12aA-qafix-* (other items).
- ADR-0495, ADR-0496; docs/tracking.md T-212, T-213; docs/unverified-tests.md (rows added for (g), Explorer selection).
- src-tauri/src/launch_block.rs (ledger, reasons store, placement), src-tauri/src/commands/launch_block.rs (Tauri host, raise, close), src-tauri/src/first_paint.rs (RaisedActivated), src-tauri/src/commands/agent.rs forward_to_daemon (mark + observe), src/pages/LaunchBlockedPage.tsx.
