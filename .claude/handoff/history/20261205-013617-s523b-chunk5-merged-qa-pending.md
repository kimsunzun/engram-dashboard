# S52.3b chunks 1-5 committed; chunk 5 merged (898da77d) but its integrated QA is not run; next: QA, then chunk 6 switch-over

## Read first
- Merge commit 898da77d (chunk 5 into the branch) is labelled [qa pending]: review PASS, coder integration tests green, but the full QA run (qa binding) has NOT run on the integrated tree — 게이트 미통과, do not push before it passes.
- Nothing pushed this session: branch is 21 commits ahead of origin before this handoff commit (22 after).
- User style: short answers, first line = the answer, one question at a time with a scene; quick HTML mock-ups for UI talk; plain ASCII drawings. The user delegates decisions as you go ("결정은 너 진행하면서 내도 되니깐") but wants user-visible/policy questions asked.
- Worker briefs and memos live in `.claude/handoff/attachments/20261204-s523b/` (brief-qa4.md is the latest QA brief template; c4b-handoff.md, c5-handoff.md describe the code).

## One-line state · next first action
- State: S52.3b chunk 1 (runtime), 2 (ConPTY), 3 (goldens), 4a (guest claude), 4b (guest codex) committed with review+QA PASS; chunk 5 (PluginHarness: AgentHarness, secret rule, settings 8 MiB, probe runner, held-file mechanism) review PASS and merged, QA pending.
- Next first action: (1) run /engram-qa full regression on HEAD (copy brief-qa4.md, set the target to the merge diff `git diff 6208c332 898da77d`, baseline 6208c332; lanes: usage/probe + platform/src/shell.rs + backend/codex + daemon usage_service are lane paths → claude+codex lanes ON; GUI OFF — nothing wired yet). On PASS, amend nothing — record the QA result with a follow-up empty-or-doc commit or in the next chunk commit. (2) Then chunk 6 (switch-over) from s523b-plan.md §2 + the chunk-6 hand-over list below — new TRD-level decisions are already in the plan; size ~20-28 files, consider splitting 6/6b.

## Repo state (measured 20261205-013617)
- wt3 `v0.5.0/feat/agent-harness-plugins`, HEAD 898da77d, 0 behind / 21 ahead of origin (22 after this commit). Working tree clean except untracked worker briefs in attachments (committed with this handoff).
- Commits this session (newest first): 898da77d merge chunk 5 [qa pending]; 6208c332 chunk 4b; 0a0a5c71 + 2e14c3cd ADR-0453; 9da0e3e8 research plugin-enable-default; 652a96fb chunk 4a; 6c37fe32 chunk 3 [decision pending]; 8c9d7f02 handoff; bf79dac4 / fc8d8243 / bc810e58 ADR-0452 + T-164/T-165; b7fab70f briefing; b5d64e56 chunk 3 r1; 7a1de15c chunk 1; f5a8d6a3 chunk 2.
- Worktree I:/Engram/apps/wt3-c5 (branch s523b-c5, de4afc0d) is fully merged — removable (`git worktree remove I:/Engram/apps/wt3-c5`); also I:/Engram/apps/engram-dashboard/.claude/worktrees/agent-a6ab43d0b1940d988 (c2-conpty-s523b, merged). Not removed.
- I:/Engram master: aa253c0, 5a7f9ad feedback rows (unpushed).

## Verification state
- Chunks 1-2: QA PASS tree a91be091. Chunks 3+4a: QA PASS tree 95a4c90e. Chunk 4b: QA PASS (target blobs unchanged; workspace 7315, guest 59+11, gates 40/40, vitest 3101). Lanes last PASS: claude 2.1.330, codex 0.172.0.
- Chunk 5 merged tree: coder ran plugin-host 97, agent 2053, asset-library 1004, daemon 953, api 5, guest 59+11, harness-word gate, fmt — all green. NOT verified: full regression, gates, frontend, lanes (usage probe and shell.rs changed → lanes ON), mutation.
- Re-run: `gh run list -b v0.5.0/feat/agent-harness-plugins -L 3` (CI has seen none of this session's commits).

## Failed approaches (do not repeat)
- Patching golden-comparison leniency case by case — closed only by the structural rule (rules touch the expected side only; guest output compared exactly).
- Committing docs/ADRs while a QA worker measures the tree changes HEAD and breaks the fingerprint — wait, or compare target blobs (feedback row filed).
- isolation:"worktree" Agent spawns start from the main checkout's branch — use `git worktree add`.
- Workers past ~500k context: get a handoff memo, spawn a fresh worker.

## Resume command
`git log --oneline -6 && git status --short && sed -n 1,60p .claude/handoff/attachments/20261204-s523b/brief-qa4.md`

## Decisions
User decided (this session, after the 23:16 handoff):
- 플러그인 기본 켜짐 방식 · 상황: 플러그인은 사용자 권한으로 프로그램을 실행할 수 있음, 폴더 드롭과 UI 추가 두 경로 · 선택지 A 혼합(UI 추가=켜짐+경고, 폴더 드롭=발견 시 한 번 묻기) ★ / B VS Code식(있으면 켜짐) · 고른 것 「VS 식이 좋아보이는데?」 → 리서치 요청 「리서치 해봐. 어떤게 주도인지」 → 혼합 설명 후 「UI로 설치하면 설치할때 한번 묻는건 자연스럽고」, 「이건 구현 좋은 방향으로해. 그냥 하나하나 떠도 될듯?」 · 같음 · 근거: 「유저 입장에서는 있는지 없는지도 모르잖아. 키려면 학습이 필요한거잫아」 → ADR-0453 (research: no single dominant default; UI install → active with consent at install, hand-placed → asked/enabled)
- 핸드오프 · 고른 것 「26프로 남은거 보니깐 핸드오프 해야겠는데?」「하던거 하고 핸드오프해.」
Earlier this session (see the 23:16 handoff in history/ for the full list): ADR-0452 shared background-work popup; T-165 plugin manager; trust direction.
Claude decided: codex wait-for texts stay "id":1/"id":2 (T-163); initialize-error → timeout accepted (Codex re-judged reference only); host enforces the 8191 console-line limit with a 300-unit shim margin (platform::shell constants); nil resume id → fresh only for held-file harnesses; guest warnings through the host log import (ADR-0216); WIT env-keep wired (ENGRAM_* ignored); held-file observer moved to agent mechanisms (gate).
Open (ask the user):
- qa-verify.md: add the guest-crate CI steps (binding change needs approval; asked 2026-12-04, no answer).
- Token placeholder in command-line args (visible to same-user processes) vs env/files only.
- Profile-env credentials reaching the guest (ADR-0438 allows).
- Briefing c-e: disabled built-in notification + restart; 8 MiB partial notice wording; release ships plugins/ (build-release.ps1 has no plugins line).
- T-163 remaining defaults (chunk-1 shutdown races, chunk-2 suspended start / %ComSpec%).

## References
- `docs/process/S52-agent-harness-plugins/s523b-plan.md` (chunks 6-8), `trd-harness-id.md` §3.7, ADR-0452, ADR-0453, `docs/tracking.md` T-163 (all chunk leftovers), T-164, T-165, `docs/research/plugin-enable-default-2026-12-04.md`.
- Chunk 6 hand-overs (all in T-163 / memos): set_live_bearers before load_modules and boot restore; usage errors → "no data"; per-id chat composition (chat stays native chat.legacy; materialize chat mode must route to native); profile ENGRAM_* re-adding; continues_conversation from the resume decision; settings reads every file under 8 MiB (relevance filter or skip timed-out reads); built-in wasm fuel test of large-listing / masking paths; dev builds show an Error row for the built-in plugin until the switch-over; ADR-0453 trust store comes with T-165 after chunk 6.
