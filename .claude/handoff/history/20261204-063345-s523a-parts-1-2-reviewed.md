# S52.3a coding in progress — parts 1-2 implemented and reviewed (part 2 round-3 fixes running); 2026-12-04 user decisions recorded as ADR-0448/0449

## Read first
- The user is away (asleep, said at ~02:40 local: 「나 잘테니깐 알아서 진행해」). Away mode, save threshold 60%. Keep going without asking; questions go to the end report.
- Explain to the user with a scene first; first line = the answer; short. This session the user pushed back three times on long/abstract answers (「하나하나 펼치던지해」, 「좀 짧게」) — unfold ONE item at a time, short.
- Parallel coder rule that worked: one coder per chunk, fresh coder when a coder passes ~500k tokens (coder 1 hit 672k, coder 2 537k).
- 'settingSources' is NOT Claude's to check: it is a user decision waiting in the parent TRD (`trd.md` "User decisions waiting": Claude chat settings sources, default ["project","local"]). I told the user I'd check it myself in S52.5 — correct that in the next report.

## One-line state · next first action
- State: S52.3a part 1 (port, ids, doors, profile/wire, policy removed, harness required) and part 2 (LLM surface says harness) are committed locally with "(review pending)" labels; part 1 review closed (lead PASS, axis PASS, codex PASS after rounds); part 2 review round 2: axis PASS, lead FIX + codex FIX → round-3 fixes given to a fresh coder (running at save time).
- Next first action: when the round-3 coder (agent a59b698b38ca00909) reports, commit, then re-review part 2 by the reviewers who raised: lead (agent afca8af40f61e3490, 280k), axis (agent a61090a326b7db52e — only its 권장 about save-without-harness), codex — NEW call (the thread 01a23db2-41d7-7aa2-8af6-c8a03f79043d is past 200k) with its must about registry fallback-id collision. Then part 3 = frontend wire (send to the same round-3 coder: src/api/types.ts, protocolClient.ts (:893/:953/:974 send old packets), agentClient, fixtures, harness-display module, agentCommands agent.spawn takes harness, tabCommands agent.spawnInto + Tauri spawn_into rename backend/output_format → harness/mode), then the grep gate chunk (allow-list must include the leftover-key guard lines in read.rs/write.rs/library_commands.rs EntryArgs), then QA (/engram-qa: full regression, claude+codex lanes both modes, real run of every creation door, GUI dark), then TRD "Implemented" commit, push, CI.
- The create menu UI (Loading/Error rows) waits for a user mock-up decision (user: 「UI쪽은 나중이고」) — do not build it before asking.

## Repo state (measured at save, 20261204-063345)
- Branch `v0.5.0/feat/agent-harness-plugins`, HEAD 6def7a42, **17 ahead / 0 behind origin (not pushed)**, working tree clean at measure time (the round-3 coder is editing it — uncommitted coder changes appear after this note).
- Local-only branch `wip/s523a-rust-partial` (bbd24674) is now fully absorbed into 543f9aeb; it can be deleted after push.
- I:/Engram master: c81b262 two global-feedback rows (not pushed) — from the previous session.

## Verification state
- Part 1 + 2 by coders: `node scripts/build-plugins.mjs`, `cargo build --workspace`, `cargo test --workspace -- --test-threads=4` → 7271 passed / 0 failed / 55 ignored at 6def7a42; frontend `npx tsc --noEmit` + vitest 3043 passed; `cargo fmt --all -- --check` clean. Re-run: same commands (qa binding `.claude/skill-bindings/qa.md`).
- Not verified: no /engram-qa run yet (no live claude/codex lanes, no real creation-door run, no GUI). **The frontend wire is knowingly stale (part 3) — do not run the GUI on this branch until part 3 lands.** No CI run on these commits (not pushed).
- Labels: everything committed is "review pending" (gate not complete: QA missing) — do not push as final before QA.

## Failed approaches (do not repeat)
- `cargo fmt` over WIP files broke a source-pin test (needles depend on formatting) — after a fmt pass, run the full tests.
- JS template literal containing two backticks (an empty inline-code span) breaks REPL strings — build long messages from an array of plain strings.
- Recording the TRD decisions without cleaning the rest of the TRD left stale lines (llm_create) — after a decision, grep the whole TRD and parent TRD.

## Resume command
`git log --oneline -5 && git status --short && ls docs/process/S52-agent-harness-plugins/`

## Decisions
User decided (2026-12-04 conversation):
- agent.spawn --cwd 하네스 생략 · 상황: bus verb had no harness flag and always created claude, the user's 2026-09-07/08 rule says a missing backend is an error · 선택지 A 생략=claude / B 거절 ★ · 고른 것 「안적으면 거절해. 뭘띄우는지 알아야되잖아.」 · 같음 → ADR-0448 d1
- --backend 이름 · 상황: UI/code move to 「에이전트 하네스」, LLM flags kept backend · 선택지 A 그대로 / B 바꾸고 별칭 ★ / C 바꾸고 거절 · 고른 것 「--harness 바꾸는게 맞는데 옛이름이 안나오는데 그런 예외처리를 왜함?」「애초에 backend 라는 단어 자체를 나올 여지를 없애면 예외처리가 필요없잖아」 · 갈림 · 근거: LLM reads help each session → ADR-0448 d2 (rename, no alias); main read scope = every LLM-visible name (d5)
- llm_create · 상황: LLM_BACKEND_POLICY never refused anything, a false value would also close human doors · 선택지 A LLM만 막음(부른 쪽 구분) / B 칸 없앰 ★(Claude switched to B after the user asked whether false has any use) · 고른 것 「ㅇㅇ 없애도록해」 · 같음 · 근거: 「구지 없어도 될것같은데」 · convention: caller-side spawn allowlists (Claude Code Agent(types), OpenClaw) → ADR-0448 d3
- S52.2 leftovers · 선택지 a+c in S52.3b, b later, d skip ★ / parallel load now · 고른 것 「당연히 지금 구조를 깔아야지 이거 다 구현하면 잊어먹을텐데」「UI쪽은 나중이고 병렬로드 시스템 넣고 보자」 · 갈림 → S52.3b: parallel module load (pool ≥ 2 in the test) + a + c; d skipped; UI later with a mock-up
- (묻지 않음) frontend plugins · 상황: client loads no plugins today (only the daemon depends on plugin-host) · 선택지 없음 · 고른 것 「일단 데몬 부터 만들고 얘기하자」 (ADR-0436 d7 already says frontend plugins later)
- T-159 번호 규칙 · 선택지 A 모든 ref 최대+1 ★ / B 머지 때 재번호 · 고른 것 「트레킹은 알아서해」 → Claude chose A (handbook branch-commit.md 「Adding a tracking item」; next free T-161)
- 약관 게이트 · 상황: Agent SDK text vs adapter on the user's signed-in CLI unclear · 선택지 checklist item ★ / none · 고른 것 「야 우리같은 앱이 얼마나 많은데 그런 실없는 소리를」 · 갈림 → ADR-0449 (no gate; do not ship the CLI binary)
- Session: 「나 잘테니깐 알아서 진행해」 (away; proceed).
Claude decided (recorded): ADR-0448 d4 (door checks at agent.duplicate + bus agent.spawn --cwd, explicit Program duplicate refusal — what the removed policy refused stays refused) and d5 (rename scope incl. preset file key harness:, never in a v* tag so no old-key reader, leftover backend: reported as tag-key-renamed); Loading/Error/Disabled are not door refusals (activation fails with the reason); MISSING_HARNESS constant in the agent crate; catalog generations stay agent 10 / shell 24 (same unreleased stage); `harness.list` source stays PascalCase Builtin|Plugin (bus convention; codex accepted); two port lookups per wake kept (TRD §3.2 allows pre-activation queries; codex withdrew); continue from the WIP rather than restart (scout inventory `docs/process/S52-agent-harness-plugins/s523a-wip-inventory.md`).
Open (ask the user; defaults applied):
- Create menu look for Loading/Error/later-version rows — mock-up + convention check before the frontend coder builds the menu (TRD §3.5 text is Claude's draft, not user-decided).
- Parent TRD user decision still waiting: Claude chat settings sources (S52.5).
- S52.3b hand-overs added to TRD §3.7 "Also" (resume poll error → not settled, asset-library launch check own CallCtx, second view acquisition dropping Unavailable, for_word under read lock).

## In progress (this note is older than their output)
- Round-3 coder (worker-senior, agent a59b698b38ca00909): part-2 fixes — preset.save drops the leftover key only when the draft entry carries a harness, preset.check matches, registry fallback-id collision check as a pure function, help.rs test placement, ENTRY_LISTS cross-check, test rename. It was told to stay available for part 3.

## Worker threads to continue
- Part 2 reviewers: lead afca8af40f61e3490 (280k, last verdict FIX, findings in C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/0c7c8c12-7b81-4898-9935-f1ca9f6c1df6/scratchpad/review-s523a-p2/lead.md), axis a61090a326b7db52e (228k, PASS + one 권장), codex thread 01a23db2-41d7-7aa2-8af6-c8a03f79043d (over 200k → call fresh; its last must: registry.rs ~360 fallback-id collision on Unix lossy names; verdict file C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/0c7c8c12-7b81-4898-9935-f1ca9f6c1df6/scratchpad/review-s523a-p2/codex-verdict-r2.md). Scratchpad may be gone — the findings are restated above.

## References
- `docs/process/S52-agent-harness-plugins/trd-harness-id.md` (stage TRD v4 + 2026-12-04 delta, review PASS at 86321d45), `trd.md` (parent), `s523a-wip-inventory.md`, ADR-0441, ADR-0448, ADR-0449, `docs/handbook/branch-commit.md`.
- Code: agent `commands.rs` (`verb_spawn`, `create_and_start`, `verb_duplicate`, `MISSING_HARNESS`), `harness_lookup.rs`, `manager.rs` (`launch_budget`), `library_commands.rs` (`EntryArgs`), asset-library `backends.rs` (`for_word`), `format/read.rs` (`read_item`), `format/write.rs`, `edit.rs`; daemon `connection_core.rs`, `harnesses.rs`; plugin-host `registry.rs`; src-tauri `layout/apply.rs` (`SpawnChoice`).
