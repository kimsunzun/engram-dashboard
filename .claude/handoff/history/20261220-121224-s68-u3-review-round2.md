# S68 keyboard shortcuts — U1 and U2 committed; U3 (LLM commands) coded, review round 2 left one must

## What to know first
- Implementation runs unit by unit under /engram-implement (TRD v6 passed a deep review; review record in trd.md). The user said: proceed unless blocked; hand off when beneficial; they will look at the HTML structure page later and give improvements.
- U3's code is **uncommitted and gate-unpassed** in the working tree (see Repo state). Its review round 2 left one must (below). Do not commit it before the fix passes re-review and QA.
- Claude worker agent IDs from this session are not reachable from a new session — spawn fresh workers; the codex thread below can be resumed.
- Before U5 (chat Enter → chat.send) the user must do the Korean-IME measurement (docs/unverified-tests.md row; T-223). Give them simple steps then (a devtools keydown logger in the debug build).

## One-line status · next first action
- Status: U1 (shell store) and U2 (frontend keymap core) committed and pushed, CI green at ba73f2a1. U3 (keybindings.list/set/reset) coded (vitest 3560/3560 by the coder, not by QA); review round 2: lead no must, codex FIX with one must.
- Next first action: spawn a fresh U3 coder (worker-senior) with the U3 round-2 fix list below and the verdict files; then re-review (codex: resume thread for its must; a fresh Claude reviewer for the lead items), then /engram-qa (run table "Frontend": full regression + GUI), then commit U3, then U4.

### U3 round-2 fix list (from .review/S68-v6/u3-codex-r2-verdict.txt and the lead's report)
- must (codex, previous finding unresolved): a row-dependent refusal (set unbind with no area → NOT_FOUND / ambiguity CONFLICT; reset --command <id> NOT_FOUND) still skips the disk check — pull() returns only the published snapshot (keybindings_get never re-reads, ADR-0529). Fix: before answering such a refusal, send a no-op confirmation write (all keep entries) so the shell's disk check publishes an unpublished hand edit; on Stale use the existing retry/re-plan. Tests with an unpublished hand-edit case.
- 권장 codex: apply the noKeyRows candidate filter only to set suggestions (list/reset should still suggest keybindings.*); set's registry help summary must explain deeper[].conditional and "first applicable row wins"; echo() must shorten before quoting and summarize objects by type.
- 권장 lead: parseKey passes keyString.malformed()'s raw, uncut input — quote/cut it; the anchors "// S68 decision C14/C15" violate the code-conventions binding (no TRD pointers) — keep only the reason line; main must record in TRD §5/§7: Command.noKeyRows, the not_bindable problem reason, deeper[].conditional, stillBlocked counting only sure rows.
- hold (lead N3, internal — main may decide): conditional rows are dropped from reset's stillBlocked — recommended: list them with conditional: true, as set's deeper does.
- batched (tests): an unpublished hand-edit refusal case; the conditional-winner fixture needs a gate that can return false.
- Listed, not fixed (closing report): planSet's keep decision uses JS equality (numbers beyond 2^53).
- U3 rework rounds used: 2 of 5.

## Repo state (measured at save, 2026-12-20 12:12)
- Branch v0.5.0/feat/keybindings · HEAD ba73f2a1 · ahead/behind origin 0/0 (before this handoff commit, which comes after).
- Uncommitted (U3, gate-unpassed): docs/process/S68-keybindings/trd.md (main's wording: tray-only UNKNOWN_COMMAND, recovery carried by the answer), prompts/engram-help.md, src/api/keybindingsClient.ts (+test), src/commands/{busCommands.test,contributions,keybindings.test,registry}.ts, src/components/layout/KeybindingNotices.test.tsx, src/components/slot/AgentMonitoringPicker.test.tsx, src/i18n/{en,ko}.ts, src/keymap/rows.ts (+test); untracked src/commands/keybindingsCommands.ts (+test).
- Engram repo (I:/Engram, master): ahead of origin by 8; my commits there this session: 4c3cc91 (implement feedback), cbf78a1 (qa feedback); settings.json and two hooks files are another session's uncommitted changes — not mine.
- Review scratch (kept, git-excluded): .review/S68-v6/ (slices, diffs, codex instructions and verdict files).

## Verification state
- Run: TRD v6 delta review PASS (deep). U1: review deep PASS after 7 rounds, QA PASS (full regression, mutation, GUI a–e), CI green. U2: review deep PASS, QA PASS (full regression backend 8235 / frontend 3495, mutation, GUI a–g via CDP); its CI failed on the Hangul gate → fixed in ba73f2a1, CI green (the daemon ask_user timer test failure was transient). Re-run: per .claude/skill-bindings/qa.md and qa-verify.md.
- Not run / unverified: U3 QA (none yet); real keyboard and Korean IME (docs/unverified-tests.md rows); clippy (no clippy for the pinned toolchain).
- Labels: 「미커밋」 U3 files above. 「게이트 미통과」 U3 code (review FIX, no QA).

## Failed approaches (do-not)
- Do not patch the U1 version scanner per input shape again — it took 5 rounds; the prescriptive rule (the whole run to an explicit delimiter must be a JSON number; base parse rule with the cap lifted) closed it.
- Do not raise as a user question anything docs/reference rules or the app's existing screens settle (the user objected strongly: 「관례를 좀 제발 봐봐 …」). Check docs/reference/ first.
- Do not add an after-selection pending focus to the picker without the user's choice (T-221; review found defects 3 rounds).
- Do not trust a local gates PASS for new untracked files: run node scripts/check-hangul.mjs <files> on them (the gate reads git ls-files).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt4 status --short && git -C I:/Engram/apps/engram-dashboard-wt4 log --oneline -6 && ls I:/Engram/apps/engram-dashboard-wt4/.review/S68-v6/u3-*`

## Decisions
### User decided (this session)
- (묻지 않음) 구현 진행 방식 · 상황: A5 미결, TRD 수정 남은 상태 · 선택지 없음 · 고른 것 「구현은 막히는거 아니면 그냥 진행하면 될것같음」 · — · 조건: 「일단 구현은 쭉 진행하고 나중에 내가 html 구조 보고 개선하던지 하자.」
- (묻지 않음) HTML 구조도 · 상황: TRD 기반 한국어 구조도는 요청 시에만 · 선택지 없음 · 고른 것 「trd 까지 다 끝나고 html 구조도 펼치고」 · — (done: docs/process/S68-keybindings/spec-brief.html)
- (지적) 「관례를 좀 제발 봐봐 이런건 단축키 우리가 창의적으로 새로 창조하는거야? 관례가 있는데」 → A5 was settled by docs/reference/architecture.md:87 (picker onto the shared Modal) and convention research (VS Code visibility pattern: a global Esc row for open non-modal popups), not asked.
- (묻지 않음) 핸드오프 시점 · 상황: 컨텍스트가 커짐, U3 진행 중 · 선택지 없음 · 고른 것 「핸드오프가 이득일때 핸드오프 진행해.」 · —
### Claude decided (this session)
- A5: picker renders through Modal (ADR-0531; docs/reference rule); open non-modal popups register and close via a default global Esc row (ADR-0530, popup research); menus do not register (C28); held-Esc repeats over a terminal accepted (C29).
- Picker after a selection: focus not moved (provisional default; user decision pending T-221) — the one-shot pending focus was removed after review found defects 3 rounds in a row.
- TRD review closed after round 4; the remaining store details were carried into U1/U3/U8 code review.
- C30: keybindings_write takes keep indexes + new rows; the success answer carries recovery { path, promoted } (codex must: JS number precision). Reversed the earlier "U3 infers the copy" choice.
- U1: prescriptive version-scanner rule; staged recovery copy named keybindings.json.corrupt.staged[.N] (never swept).
- U2: the picker holds pauseKeybindings until U8; agent.interrupt has quietKeyFailures for the turn-not-open refusal; keypad/AltGr candidate rules; IME rule 3 built as a key pending the measurement (T-223).
- U3: keybindings.* commands cannot be bound to a key (Command.noKeyRows); no in-window band for the recovery path (the answer carries it); TRD reworded for tray-only UNKNOWN_COMMAND.
### Open (user)
- T-219 copied log-capture test helper · T-220 serde_json key order in rows · T-221 picker focus after a selection · T-222 tabbar vs tab · T-223 IME rule 3 / measurement · T-224 IntlBackslash sharing the backslash (docs/tracking.md).
- Asked in chat, no answer yet: the tab-bar area name (tabbar → recommended tab).
- The user will review spec-brief.html later.
### Open (main follow-ups)
- ADR-0528 Consequences still says a tray-only session gets UNSUPPORTED (actual: UNKNOWN_COMMAND) — fix by link/amend with /engram-adr.
- Unfixed 권장 to list at the closing report: U1 (permission carry-over on atomic replace; startup temp-file cleanup; scanner cutoff by value type), U2 (IntlBackslash; Alt-code with NumLock off may match alt+end; 229 NumpadSubtract/Divide give nothing), U3 (planSet JS equality).
- Notes for later unit briefs: U4 — TerminalSlot root gets data-agent-id; the terminal hook calls handleKeydown (keybindings.ts). U5 — needs the IME measurement; RichSlot marker promise comments. U6 — marker name [data-reference-graph]. U7 — AgentList/TabBar marker comments. U8 — picker onto Modal: remove its own pauseKeybindings hold; SlotContextMenu marker comment. U9 — keyForCommand(rows, index) needs a live-rows wrapper.

## Worker conversations to resume
- Codex U3 review thread 01a29158-251b-7ff2-ba57-59b72b82fb3a · target S68 U3 code (keybindingsCommands) · last tokens used unknown · last verdict .review/S68-v6/u3-codex-r2-verdict.txt · round 2 done (FIX, one must). Resume for its must confirmation; if tokens > 200k start fresh with the findings + incremental diff.

## Stop conditions
- Before U5: stop and ask the user for the IME measurement if it is still undone.
- If a unit exceeds 5 rework rounds, hold that unit and ask at the closing report.

## Reference paths
- docs/process/S68-keybindings/trd.md (§4 resolution, §5 commands, §6 write path, §9 migration, §10 tests, §11 units, §12 decisions)
- docs/decisions/0526–0531 (S68 ADRs), 0505, 0484, 0237
- .claude/skill-bindings/{implement,review,qa,qa-verify}.md
- src/commands/keybindingsCommands.ts (U3) · src/keymap/** (U2) · src-tauri/src/keybindings/** (U1)
- docs/tracking.md T-219…T-224 · docs/unverified-tests.md (IME and real-keyboard rows)
