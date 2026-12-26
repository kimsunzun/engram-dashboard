# S76: make the chat view redraw only what changed — diagnosed and approved, no code written yet

## Know first
- The user opens this session in wt3 to carry out the fix: 「그럼 그쪽 핸드오프 준비해줘 실행하게.」 After the load report, start when they say go; do not ask again whether to fix the chat view.
- User-facing replies: Korean, answer first, one item at a time (「일단 먼저 고칠거 먼저 얘기해봐. 하나씩」), described by what happens on screen. Do not bring in `docs/tracking.md` items when the user asks about the audit findings (they objected on 2026-12-27).
- This folder held the plugin work (S52), merged as f581c66e; its user checks and pending decisions are in `docs/unverified-tests.md` and `docs/tracking.md`, and its last handoff is `.claude/handoff/history/` on branch `v0.5.0/feat/agent-harness-plugins`. An idle S52 session may still be open on this folder; it must not be used while this branch is checked out.
- Other sessions work in the other worktrees (main folder, wt2, wt4, wt-factory). Stay in wt3.
- Few workers at a time: 「세션은 너무 많이돌면 끊기니깐 적당히 돌리고.」 (the audit ran at most two at once).

## One-line status · next first action
Status: cause read in code and cross-reviewed, fix approved, nothing implemented or measured. Next first action (proposal): `/engram-implement "S76: the chat view redraws only what changed — typing does not redraw the conversation, unchanged messages are not parsed again"`, beginning with the "before" measurement of typing delay in a long conversation.

## The problem (read in code at 88faf74b, not measured)
- `src/components/slot/RichSlot.tsx` `LiveRichSlot`: the draft (`input` state) and the conversation (`items` state) are in one component, so every key renders `StructuredTextView` again.
- `src/components/slot/StructuredTextView.tsx`: not memoized, and `onGroupToggle` is a new function on every render.
- `src/components/slot/chat/Markdown.tsx` `Markdown`: not memoized; `remarkPlugins`, `rehypePlugins` and `components` are new on every render, so every answer is parsed again (highlight and math included), and the inline `components` functions remount every code block.
- React Compiler is not on (nothing in `vite.config.ts` or `package.json`).

## What to do
1. Typing does not redraw the conversation. Two ways: memo `StructuredTextView` and give it a stable `onGroupToggle` (smaller; main's preference), or move the draft into its own child component (what the user was told as 「입력창 분리」). The screen result is the same; pick while implementing.
2. An unchanged message is not parsed again: memo `Markdown` by its props (`markdown`, `untrusted`) and move plugins and components to module level.
3. Measure again. Only if it is still heavy: at most one conversation update per animation frame, then hidden tabs drawn when shown. Both change when things are drawn, so tell the user first.

## Must not break
- Language switch: a memoized part does not see the switch from its parent. Parts that call `t()` (the code block's copy button in `PreBlock`, rows of `StructuredTextView`) need `useLanguage()` (`src/i18n/react`; ADR-0373, pattern in `LayoutLeaf.tsx`).
- The textarea is one element that never remounts (ADR-0145); the `chat.send` handler closes over the current draft and absence (ADR-0505); the `onKeyDown` stopPropagation shield stays (T-281); Korean IME input.
- Scroll follow and expanding a tool group (ADR-0242); awaiting, queued input, interrupting (ADR-0044, 0231, 0244).
- `Markdown` has a second user since the merge: `src/slots/library/detail/FileBody.tsx` with `untrusted` (links and images inert) — keep that split when hoisting `components`.
- The message being streamed is still parsed on each update after (1) and (2); that is expected, not a miss.

## Repo state (measured 20261227-022657)
- wt3 = `I:/Engram/apps/engram-dashboard-wt3`, branch `v0.5.0/fix/chat-rerender` cut from origin/master 88faf74b, HEAD f51a03d2 (docs only), 1 ahead / 0 behind origin/master, pushed. Working tree clean. This handoff's commit comes on top.
- `package-lock.json`, `Cargo.lock` and `plugins` do not differ between the old and the new branch, so `node_modules` was left as it is. Nothing was built after the switch.
- wt2 has an unmerged branch (S74) that moves `docs/reference/` and other docs folders; the docs of this branch may conflict with it later.

## Verification state
Run: reading of the code at 88faf74b; cross-family review of the finding (codex, gpt-6.2-sol, high, 2026-12-22 at bb7ed0b3: "partly" — the parsing is real, but several stream frames can share one render).
Not verified:
- How slow it is: no timing exists. Do not state a speed-up before measuring.
- No test, build or app run on this branch.
- Whether a long conversation can be put on screen for measuring without spending tokens (a saved chat, or `src/lab`) — not looked at.
Re-run: `npx tsc --noEmit` · `npm test`; the full list and the GUI measuring procedure = `.claude/skill-bindings/qa.md`, `qa-verify.md`.
Useful tests: `RichSlot.test.tsx`, `StructuredTextView.test.tsx`, `chat/Markdown.test.tsx`, `scrollFollow/*.test.tsx` under `src/components/slot/`. A regression test should count parses or renders, not time.

## Failed approaches (do-not)
- Taking the line numbers in the audit files as current: they are from bb7ed0b3, and the plugin merge changed `RichSlot.tsx` and `StructuredTextView.tsx`. Find places by name.
- Virtualizing the message list: ADR-0242 set it aside as not needed; not part of this.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git status -sb | head -5; git log --oneline -4; git rev-list --left-right --count origin/master...HEAD; grep -rnE 'memo\(' src/components/slot`

## Decisions
User decided:
- 채팅 화면을 입력창 분리와 안 바뀐 메시지 건너뛰기부터 고칠지 · 상황: 글자를 칠 때마다 대화 전체 마크다운을 다시 해석, 얼마나 느린지는 미측정, 수정이 작고 되돌릴 수 있음 · 선택지 고침 ★ / 안 함 · 고른 것 「ㅇㅇ 애초에 잘못만들었네?」 · 추천과 같음 · 근거(Claude): 대화가 길수록 무거워지고 수정이 작음
- 작업 폴더 · 상황: wt3는 플러그인 작업이 master에 합쳐졌고 미커밋이 없음 · 선택지 wt3 ★ · 고른 것 「아 맞다 wt3이 비어있었구나. (…) 그럼 거기서 리팩토리 진행하면 되는건가?」 · 추천과 같음 · 근거(Claude): 비어 있는 폴더
- 작업을 이어 갈 곳 · 상황: 조사와 진단은 이 세션에 있고 wt3는 플러그인 작업이 master에 합쳐져 비어 있음, 새 브랜치라 되돌릴 수 있음 · 선택지 이 세션이 wt3 폴더로 작업 ★ / wt3 새 세션에 핸드오프 · 고른 것 「그럼 그쪽 핸드오프 준비해줘 실행하게.」 · 추천과 갈림
- (묻지 않음) 고칠 항목을 다루는 방식 · 상황: 성능 · 버그 · 리팩토링 후보를 한꺼번에 목록으로 냈음 · 선택지 없음 · 고른 것 「일단 먼저 고칠거 먼저 얘기해봐. 하나씩」 · 추천과 —
- (지적) 「야야 포커스가 다르잖아. 트레킹을 보라는게 아니라 너가 조사해서 나온 것 중에 퍼포먼스나 급하게 수정해야될거, 그리고 리팩토링 할 수 있는거 추리라고 했잖아.」 → 트래킹 항목을 빼고 조사에서 나온 것만으로 목록을 다시 추림
Claude decided:
- Per-frame updates and hidden-tab drawing wait for the second measurement — they change when things are drawn (told to the user, no objection).
- Performance fixes and file splitting go on separate branches, so a fault can be traced to one of them.
- The two survey documents were committed on this branch, because S76 rests on them; they had been uncommitted in the main folder.
Open — the user has not decided these; raise them one at a time after the chat view (main's proposed order):
- Clicking the already focused slot sends the layout to every window again (audit #3).
- An agent that exits by itself stays watched, so its saved session id could be overwritten (audit #5; not reproduced).
- Splitting `dispatch` in `connection_core.rs` (1,046 lines), on its own branch.
- The rest of the audit: output batching, Nagle, kill order, `agents.json` rewrites.

## Stop conditions
- Merging to master: the user's approval each time. Push needs none.
- Load made on purpose (many agents, output floods, CPU pressure): the user's approval first. Typing in one long chat to measure is not that.
- If the "before" measurement shows no noticeable delay, report it and ask before going on.

## Reference paths
- `docs/process/S76-chat-rerender/README.md` — scope and ADRs
- `docs/refactoring/performance-audit-2026-12-22.md` (re-check section) · `docs/refactoring/performance-audit-2026-12-22/perf-C-frontend.md` F1 – F4 · `cross-review.md` claims 1 – 2
