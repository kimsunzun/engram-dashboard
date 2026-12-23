# S68 keyboard shortcuts — all nine units done, CI green; not merged to master (master moved again, merge order to be asked)

## What to know first
- The user asked for this handoff ("16프로 남았네"). They had not answered the last question: merge `v0.5.0/feat/keybindings` into master and push? **Do not merge without an answer.** Since that question master gained S25 (library screens, merge a529c98e, 2026-12-22 15:19): my statement "no conflicts now" is no longer true.
- Merge order: in another session (wt1) the same day the user said 「이거 끝나고 단축키는 아직 완료안되서 그렇고 wt3 쪽 풀면 되는거지?」 — wt3 (`v0.5.0/feat/agent-harness-plugins`, S52) goes next because the shortcuts were not finished. They are finished now. Ask the order again: S68 first, or wait for wt3. Each lands with big conflicts for the other.
- Correct an old report if it comes up: I once told the user "CI passed up to U6"; that run had failed (daemon test, fixed on master by 940cb885). Corrected to the user already.

## One-line status · next first action
- Status: S68 U1–U9 implemented, reviewed, QA'd, committed and pushed; TRD marked Implemented; an earlier master (f729877a, S37) is already merged in; CI success on 5d727e72, only docs commits after it.
- Next first action (proposal): ask the user the merge order (above). If S68 goes first: merge origin/master into this branch — 28 conflicts, 20 of them code — with a coder (worker-senior) for src/ and src-tauri/, main for docs/, then review (full), QA (full regression + GUI smoke), push, CI green, then the `--no-ff` merge by `docs/handbook/branch-commit.md` with the user's go.

### The S25 merge: what to expect
- Conflicts (measured with `git merge-tree --write-tree --name-only HEAD origin/master` at a529c98e): prompts/engram-help.md; src-tauri/src/lib.rs, view_commands.rs; src/commands/{agentCommands,dispatch,keybindings,referenceGraphCommands,registry,tabCommands}.ts and tests of agentCommands, busCommands, dispatch, keybindings; AgentList.tsx(+test), TabBar.tsx, RichSlot.test.tsx, SlotContextMenu.tsx(+test), UsageSlot.test.tsx, ReferenceGraphSlot.tsx(+test); docs: tracking, tracking-archive, unverified-tests, decisions/README (regenerate with adr.mjs `index --write`), architecture.md, .claude/handoff/latest.md (take ours).
- S25 edited `src/commands/keybindings.ts` and `dispatch.ts`, which S68 rewrote: read what S25 needed there and express it in the keymap.
- S25 brings new key handlers in its screens (many onKeyDown, two window keydown listeners, one root listener — seen by grep, not read). Check each against the keymap: the window capture listener runs first, but by default it consumes only the listed rows (Ctrl+Tab global; Esc only while a popup is registered; chat, rename and graph rows). Moving S25's own shortcuts into the keymap is a separate topic (ADR-0505 says every shortcut handler moves) — raise it, do not do it in the merge.
- Tracking numbers: this branch uses T-250 – T-263; master has none in that range as of a529c98e. ADR numbers do not collide (0534 is S25's).

## Repo state (measured 2026-12-22 16:36, before this handoff commit)
- Branch v0.5.0/feat/keybindings · HEAD 3767c051 · 1 ahead of origin (docs only: IME recorder page) · tree clean. Against origin/master a529c98e: 58 ahead, 214 behind.
- Engram repo (I:/Engram, master): my two feedback commits 6986861, ec527b8 (not pushed; that repo was already ahead); settings.json and two hooks files there are another session's uncommitted changes.
- Review scratch, git-excluded: .review/S68-v6/ (TRD slices, briefs, codex verdicts, snapshots).
- A stray worktree `C:/Users/kimsunzun/AppData/Local/Temp/engram-qa-20261222-130915/main` belongs to another session.

## Verification state
- Run on 5d727e72 (S68 + S37): full regression PASS (Rust 8248, gates 34/34, vitest 4083, tsc), claude lane PASS (CLI 2.1.354), mutation 3/3, GUI smoke a–e PASS; CI run 50970541841 success. Final acceptance on bb20c56b: AC1, AC3–AC7 PASS; AC8, AC9 in the unit runs. Re-run: `.claude/skill-bindings/qa.md`, `qa-verify.md`.
- Caveat: the lock check read "locked" during the last GUI smoke (13:09–13:15); the scenes passed with CDP input, OS foreground focus was not measured. The U8 / U9 GUI run earlier that day was unlocked.
- Not run: AC2 Korean IME, physical keys, Shift+F10 / native menus (user rows in docs/unverified-tests.md); anything with S25 merged in.
- Labels: no 「미커밋」, no 「게이트 미통과」.

## Failed approaches (do-not)
- Do not patch label target-spelling cases one by one (window_id vs label, uppercase UUID, null): new ones appeared every review round; held as T-258.
- Do not patch slot-menu placement in very small windows inside another unit: same pattern, T-259.
- Do not turn off React Flow's keys to fix swallowed Shift+Space: it removes hold-Space panning; inputs keep a bare stopPropagation, source fix = T-260.
- Do not take a tracking number from this branch alone: take the max across all refs (T-159 — third collision).
- Do not report CI from "in progress": read the conclusion of the exact SHA.
- In the REPL, a loop left running after the script returns is stopped; wait for CI inside one awaited shell command. `rm` is blocked by a hook (use ~/.claude/references/recycle.sh, or a new file name).

## Resume command
`cd I:/Engram/apps/engram-dashboard-wt4 && git fetch origin && git status -sb | head -3 && git rev-list --left-right --count HEAD...origin/master && git merge-tree --write-tree --name-only HEAD origin/master | grep -c ^CONFLICT`

## Decisions
### User decided (this session)
- (묻지 않음) 구조도 HTML 브리핑 · 상황: U3 재작업 직전, 기존 spec-brief.html 있음 · 선택지 없음 · 고른 것 「일단 진행은 쭉하고, 구조도 html 브리핑 만들어서 펼쳐봐.」 · 추천과 —
- (묻지 않음) 끊긴 세션 잇기 · 상황: 세션 재시작으로 U6 QA가 중간에 멈춤 · 선택지 없음 · 고른 것 「끊겼는데 이어서 작업하면 될듯.」 · 추천과 —
- (묻지 않음) 남은 일 진행 방식 · 상황: U8·U9 로컬 커밋, U5는 IME 측정 대기, 결정 대기 여러 개 · 선택지 없음 · 고른 것 「할거 쭉쭉 진행하면 됨.」 · 추천과 —
- PC 잠그지 않기 · 상황: 앱 확인이 잠금 때문에 두 번 막힘 · 선택지 잠그지 않음 ★ / 안 함 · 고른 것 「ㅇㅇ pc 잠그지 않을게 쭉쭉 진행해.」 · 추천과 같음 · 근거(Claude): 잠기면 GUI 확인이 막힘
- (묻지 않음) 핸드오프 시점 · 상황: 컨텍스트 16% 남음, master 머지 답 대기 · 선택지 없음 · 고른 것 「야 너 완전 핸드오프 해야겠네 16프로 남았네」 · 추천과 —
### Claude decided (this session)
- U5 without the IME measurement: a 229 non-character key passes as text, the chat's behaviour before S68 (T-254, decision pending). Dropped: waiting for the user.
- Chat and tab-rename inputs keep a bare stopPropagation (U7 regression fixed in U5); dropped: disabling React Flow's keys.
- Menus register as open popups (ADR-0533, amends 0530); key labels show only a key that would act on that place (ADR-0535); default rows list exact combinations (ADR-0536); Modal's lightDismiss for the picker only (ADR-0537, amends 0518 / 0531).
- humanOnly commands stay out of close-id suggestions (llm-command-conventions.md:58). planSet's JS number equality stays (listed only).
- Four keybindings.* English strings reworded after a convention check; "unusable" kept to match the app's state.json notice.
### Open (user) — asked together in the closing report, unanswered
- Master merge and its order (above) · B13 dropped key combinations and graph Space+wheel zoom (ADR-0536) · tab-bar area name `tabbar` / `tab` (T-253) · focus after choosing in the picker (T-252) · label target spellings (T-258) · T-number allocation rule (T-159) · T-250, T-251, T-255.
- TRD §12 "Ask at the closing report" B1–B15 were not walked through one by one; only B13 was named to the user.
### Tracked, not fixed
- T-254, T-256, T-257 (WindowLayout flake, passed over provisionally once — tell the user if it returns), T-259 – T-263.

## Worker conversations to resume
- None needed: every review is closed. A merge of S25 is a new target — use fresh reviewers. (Agent ids did survive a session restart on this machine, but start fresh coders for the merge.)

## Stop conditions
- Before merging into master or pushing master: the user's answer.
- If the S25 merge needs a behaviour decision about its own shortcuts (new areas, moving its handlers into the keymap): ask.

## Reference paths
- docs/process/S68-keybindings/{README,trd,prd}.md · spec-brief.html (Korean, current; its "남은 일" box says only the merge and the user's items remain) · ime-keylog.html
- docs/decisions/0505, 0526–0531, 0533, 0535–0537
- src/keymap/** · src/commands/{keybindings,keybindingsCommands,dispatch,registry,chatCommands,agentCommands}.ts · src-tauri/src/keybindings/**
- docs/handbook/branch-commit.md (integration) · docs/tracking.md T-159, T-250 – T-263
