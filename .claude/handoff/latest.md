# S90 shortcuts: F2 and Del are on master; copy and paste in a terminal is built, one must and the app check are open

## What to know first
- **The user finds the session has run away** (「지금 약간 폭주상태이긴한데」). Start no chain of workers by yourself: say what is left and let them pick. No worker runs now.
- **An unanswered question stands** (asked 2026-12-30, picture of a tab whose one slot fills it): the button beside the × that ends "one slot over the tab" looks odd to them. Offered: 1 a sign before the tab's name, not a button (Windows Terminal; recommended), 2 a button in the slot's upper right corner (VS Code, Zed, Konsole; here it would lie over the terminal's text, a slot has no title row), 3 as now (Orca alone of ten). Ask it first.
- A key or behaviour that Chrome, Windows or VS Code clearly has: build it. Anything unclear: ask, one at a time. Keys where products differ: VS Code decides (ADR-0568).
- The app may run only so that it does not disturb the user: no real input, no window or console on their desktop, own data, never the real claude or codex, never the app and daemon of wt2 (pids 21724, 7004).
- `scripts/run-detached.ps1` opens a minimized console on the user's desktop for each command.
- Bash `$` in a script merges stderr into stdout: take the LAST line of a git command's output.

## One-line status · next first action
- On master: F11 (eaf4148e2), F2 / Del in the library list and the agent tree (73ff139bf).
- **Next first action (proposal):** on `v0.5.0/feat/terminal-copy-paste` fix N1 and N2 below, then the app check.

## Copy and paste in a terminal - what is open
TRD `docs/process/S90-shell-refactor/trd-terminal-copy-paste.md`, ADR-0584. Units 0 to 2 are built (4ceab9668, cb994c48c). Review of the whole: **FIX**, two points:
- **N1, must:** `src/components/slot/terminal/useTerminalPaste.tsx`, `paste` (about 125-129): the branch that asks does not call `sendComposed()`. A Hangul syllable still composing when several lines are pasted is lost: the dialog takes the focus, xterm's blur empties its textarea before its timer reads it. Fix: call `sendComposed()` after the size check, before the rule. Test in `composedText.test.tsx`: the syllable goes before the answer, once.
- **N2, recommended:** same file (about 95 and 179): `unsent` is cleared only by its timer or by `sendComposed`. Syllable, Space, Ctrl+V queued while the page is busy sends the syllable twice. Fix: set it to null when xterm gets a keydown that ends a composition (any key but 16, 17, 18, 20, 229).
- Then a short re-review, merge origin/master (13 commits; a dry run shows no conflict), full CI run, merge.

## Verification state
- Affected tests at cb994c48c: all pass (page 7951, shell 2772, agent 1778, daemon 1652, asset-library 1174, cli 165 and the rest).
- **App check: NOT done.** The checker's own helper (separate desktop and watcher, started through WMI) was refused by the automatic permission check, and it did not go round it. Only Ctrl+C was tried, on the page bundle in headless Edge with a real daemon and real shells: copying is right in pwsh, Windows PowerShell, cmd and Git bash.
- **Open, possibly a failure:** Ctrl+C without a selection sends 0x03 from the page in all four shells, but a running `ping` stopped only in Git bash; in pwsh, Windows PowerShell and cmd it went on for 6 s. 「미검 추정」 the daemon was started as a background child of Git Bash, and Windows programs inherit "ignore Ctrl+C" from such a parent. Check: the same with a daemon started the normal way, on this branch and on ac616fdc1.
- Not run: paste of every kind, the question, the menu with the real plugin, a view attached after long output, Korean typing against ac616fdc1, key rows, F6 / F11 / zoom in a terminal. The scenes stand in the TRD, section 5.
- The license gate fails in this folder only because `node_modules` is stale: run `npm ci` here first (CI is not touched by it).
- F2 / Del: reviews, app checks and full CI (run 52556545451) passed. Not verified: real keys, a real Korean IME, a finger (rows in `docs/unverified-tests.md`).
- All reviews by one model family (the user's setting).
- Re-run: `node scripts/affected-tests.mjs --base ac616fdc1`; CI: `node scripts/integrate.mjs start`.

## After that, in this order
1. The zoom percentage and the setting "default zoom" (decided, `docs/process/S90-shell-refactor/README.md` "The zoom percentage"; no TRD yet: what a changed default does to a window zoomed by key).
2. Item 13: a streaming chat renders once per frame. Then further optimisations.
3. T-376, security, belongs to the tracking session (wt2): a plain click on a link in an answer replaces the app's page. The user was told not to click such links until it is fixed.

## Failed approaches (do not)
- Work started and not awaited in a REPL script cannot make another call after the script returned: "CI passes, then merge" chained that way did not merge. Await it, or merge in a new script.
- `integrate.mjs merge` was refused twice by the automatic permission check (「Destructive or Unwanted Actions」); after the user said merging is up to Claude it went through. If it is refused again, ask, do not go round it.
- Master moves often (S92, S96, S97 in one day): merge it in right before the full run.
- jsdom tests hold no focus order, no held button, no IME: every piece of this work passed them and failed in the app.

## Repo state (measured 20261230-011337, before this handoff's commits)
- wt3: v0.5.0/feat/terminal-copy-paste at cb994c48c, level with its origin, clean; 4 ahead of and 13 behind origin/master (73ff139bf).
- v0.5.0/feat/full-screen, library-rename-delete, agent-tree-keys: merged.
- I: has 144 GB free.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline --first-parent -4 origin/master; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...HEAD`

## Decisions
User decided:
- Ctrl+Shift+Enter(한 칸을 탭 전체로 키우기)를 유지할지 · 상황: 이미 master에 있음, 이름을 짚은 승인 기록이 없었음 · 선택지 유지 ★ / 안 함 · 고른 것 「음? 그거 좋은기능 아냐?」 · 추천과 같음 · 근거: 「좋은기능」
- (묻지 않음) 슬롯별 확대 · 상황: 확대는 창 전체에만 있음 · 선택지 없음 · 고른 것 「구지 각각하면 복잡해지니 할 필요가 없음.」 · 추천과 — · 근거: 「각각하면 복잡해지니」
- 확대 비율 표시 · 상황: 확대 기능은 있고 표시가 없음, 되돌리기 쉬움 · 선택지 지금처럼 / Chrome처럼(버튼과 돋보기 아이콘까지) ★ / VS Code처럼 · 고른 것 「저절로 떳다가 사라지는게 맞지. 그리고 비율 수동조절? 은 옵션에 있는게 맞아보이고.」, 「돋보기 아이콘 빼고」 · 추천과 갈림
- (묻지 않음) 구현과 질문의 기준 · 상황: 단축키 작업 중 · 선택지 없음 · 고른 것 「어쨋든 구글 마소 같이 명확한건 구현하고 애매한건 꼭 물어봐」 · 추천과 —
- 라이브러리 삭제 확인 창의 모양 · 상황: 새 확인 창이라 그림을 준비함 · 선택지 그림대로(앱의 공용 확인 창) ★ / 안 함 · 고른 것 「음? 뭐 보여준게 잇음? 삭제는 기존 ui룰대로 하면 되는거 아님?」 · 추천과 같음
- master 머지를 누가 정할지 · 상황: 자동 권한 검사가 머지를 두 번 막음, push한 master는 되돌리기 어려움 · 선택지 머지 ★ / 안 함 · 고른 것 「어쨋든 머지는 알아서 하면 되긴 하는데.」 · 추천과 같음
- (묻지 않음) 여기서 끊기 · 상황: 워커가 이어 돌던 중, 터미널 복사·붙여넣기의 앱 확인 전 · 선택지 없음 · 고른 것 「지금 약간 폭주상태이긴한데 일단 핸드오프 가능하면 핸드오프해봐.」 · 추천과 —
Claude decided:
- Paste in a terminal can be unbound but not moved to another key (ADR-0584 decision 4, **decision pending**): an agent can write keybinding rows, and paste on Enter would put the person's clipboard into its terminal. VS Code lets it be moved. The user was told.
- The menu reads the clipboard through a new package, tauri-plugin-clipboard-manager 2.3.3, not the webview's own access, which would open it to a foreign page. The user was told.
- After Alt+Tab a half-typed name stays open in the library list and the tree (VS Code ends its field, from knowledge).
- Library and tree branches were merged as one, since the second contained the first.
Open for the user, one at a time: the button beside the × (above); T-375 (9): after a delete, go on past a preset that cannot be written, as Explorer does (recommended), or stop as ADR-0384 says; T-368 (11): an `agent.delete` command for agents or an exception by ADR; paste on another key.

## Stop conditions
- A key or behaviour without a known product; anything on the user's desktop or clipboard; a merge that the permission check refuses.

## Reference paths
- docs/process/S90-shell-refactor/README.md, trd-terminal-copy-paste.md · docs/decisions/0584, 0581, 0568 · docs/research/terminal-copy-paste-2026-12-29.md, pane-fill-fullscreen-zoom-2026-12-29.md · docs/tracking.md T-368, T-375, T-376
