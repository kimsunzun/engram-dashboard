# S90/S103: zoom box and scroll bars wait for the merge; plain terminals are built and wait for the user

## What to know first
- **The merge of `v0.5.0/feat/zoom-buttons` into master is not done unless `git log origin/master` shows it.** The user had approved it (handoff of 2027-01-01 03:45), review, QA and full CI are green, but the permission check of auto mode refused the call at 05:23. It was asked once more as the last call of this session. If it is still open: tell the user, and run it when they allow it. Do not do it another way.
- **The terminal branch is not to be merged** before the user has looked at it. It is branched from `v0.5.0/feat/zoom-buttons`, because the merge was held up: merge that one first.
- The user asked for one handoff at the very end (「핸드오프는 모두 다 끝나면해.」); this is it. All four steps of the last handoff are done but for that merge.
- The user reads short plain Korean, no English screens to judge. The QA pages are in `I:/Engram/apps/engram-dashboard-qa` (list: 「QA 목록」).

## One-line status · next first action
Everything ordered is built, reviewed, tested, pushed. **Next: the user's answers** to the two pages (`S90-shell-refactor/test-result-zoom-terminal-settings.html` items 16, 17, 19 to 23 are new; `S103-terminal-slot/test-result.html` all 12), then the fixes they ask for, then the merge of the terminal branch on their word.

## What was done
1. **Zoom box** keeps its place on the screen from when it comes up (ADR-0601, R52). Measured per frame: 0 px.
2. **Scroll bars** (ADR-0602, R61, C83): a pane (tree, library, file text, preset fields, chat) shows its bar only while it scrolls; menus, dialogs, settings, boxes cut to a height keep it in view; one thin look.
3. **Merge**: origin/master is in the branch; the merge into master see above.
4. **S103 plain terminals** (ADR-0603, ADR-0604, `docs/process/S103-terminal-slot/trd.md`): common `Session`, `terminal/` with `TerminalManager`, protocol 19, slot content, menu, question, picker, phone, `terminal.open / list / close`; `agent.newProgram` is gone.

## Repo state (measured 20270101-152954, before this handoff's commit)
- wt3: `v0.5.0/feat/terminal-slot` at c29384d07, pushed, clean; 57 ahead of, 0 behind origin/master (aaffc1f6e).
- `v0.5.0/feat/zoom-buttons` at 0b4f4cda3, pushed; 38 ahead, 0 behind. Its tested run: 53026478994 (226a5ac2d; only docs after it).
- QA repository: both pages added to the list and pushed by the script.
- Left behind, the permission check refused a worker to delete them: `I:/engram-qa/engram-qa-20270101-070020`, `target/tmp/*.log` of wt3.

## Verification state
- Zoom branch: review passed (one family, the user's setting), QA passed but for one thing only a real window can show (T-400 (3)), full CI green.
- Terminal branch: each unit reviewed, units 1 to 4, the design and the whole task by two families; QA round 2 PASS (15,777 tests, scenes against the real daemon with real pwsh and cmd in headless Edge), full CI green at 141399f6f (run 53097006169); after it only docs.
- **Not run:** the real app window, a real phone, IME, clipboard, real claude or codex on the split session (only tests, a picture against the old bundle and two reviews say that nothing changed). Rows are in `docs/unverified-tests.md` (S103, S90).
- Re-run: `npm test`, `npx tsc --noEmit`, `cargo test -p engram-dashboard-agent -- --test-threads=4`, `cargo test -p engram-dashboard`, `node scripts/affected-tests.mjs`.

## Failed approaches (do not)
- Ending terminals by comparing the set each client shows: a default screen, an unreadable state file or a late message would end running programs (design review). Only a word ends one.
- Closing the pseudo console with a writer still attached: it hangs (S87, ADR-0562 decision 7).
- Starting a shell at 80x24 and sizing it at once: Command Prompt loses its first lines in a narrow slot with the console host that portable-pty loads from a `conpty.dll` in PATH (WezTerm on this PC).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline -4; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...origin/v0.5.0/feat/zoom-buttons`
The merge: `node scripts/integrate.mjs merge v0.5.0/feat/zoom-buttons --run 53026478994 --message <file>`; the message file = C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/83b551d5-e7de-4716-bc1e-dca2d8813c45/scratchpad/merge-msg.txt (if gone: write it from "What was done" 1 to 3 and ADR-0595 to 0598).

## Decisions
User decided:
- (묻지 않음) 핸드오프를 언제 할지 · 상황: 밤사이 네 단계를 이어서 하는 중, 규칙은 70%에서 자동 저장 · 선택지 없음 · 고른 것 「핸드오프는 모두 다 끝나면해.」 · 추천과 —

Claude decided, to be told to the user (in the report and on the pages):
- Scroll bars stay in view in the settings and in dialogs, where products split; the thumb is faint (about 2:1), decision pending (T-402 (1)).
- After a daemon restart the terminal opens in the folder it was first opened in, not the one reached by `cd`.
- A phone counts as showing a terminal only while connected; one that only a phone shows is gone after a daemon restart.
- Alt+F4 on a pop-out ends its terminals without the question.
- Window programs started from a terminal live on after it (ADR-0604).
- A terminal no slot shows runs on; "Open terminals…" / 「열린 터미널…」 is a third menu entry for it, not on the approved page.
- "Expand" is in the menu of a terminal slot, not on the approved page by name.

Open: T-402 (1); T-403 (known limits; (10) an agent's `terminal.open` into a narrow slot, and whether to stop loading a console host from PATH, which would touch claude's and codex's terminals).

## Stop conditions
- Merging the terminal branch · a tag · deleting the left-behind folders by another way than the user's own command.

## Reference paths
- `docs/process/S103-terminal-slot/README.md`, `trd.md` · ADR-0601 to 0604 · `docs/tracking.md` T-387, T-400, T-402, T-403 · `docs/process/S90-shell-refactor/README.md`
- Harness of the QA (may be cleared): C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/83b551d5-e7de-4716-bc1e-dca2d8813c45/scratchpad/qa, C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/83b551d5-e7de-4716-bc1e-dca2d8813c45/scratchpad/qa103
