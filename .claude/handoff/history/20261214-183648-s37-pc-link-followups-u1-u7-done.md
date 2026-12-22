# Handoff: S37 PC-link follow-ups — U1 – U7 all implemented, committed and pushed; next = CI on 9fb66021, then integrate to master (needs the user's go)

## Know first
- User is Korean, wants short answers, scene-first questions, and decisions made by rule/convention without quizzing. This session the user answered O14 and O15 and asked to "finish what is running, then hand off" (「여기는 하는거 다 하고 핸드오프해」).
- Company PC rules loaded; home two-PC tests stay deferred until the user says 「테스트하자」 at home.
- Codex = gpt-6.2-sol (reasoning effort high), usable. Claude reviewer/coder threads from this session are not resumable.
- QA on the company network keeps "Connect with other PCs" and every connection method off (managed network) — flows that need the endpoint up are home rows in docs/unverified-tests.md.

## One-line state · next first action
All seven units of the follow-ups TRD (draft 18) are Implemented and pushed (U1 b824fd7a, U2 d37f7a38, U3 04fbc80f, U3a 5edc559a, U4 4dd60256, U5 7c9de6ea, U6 950f3c3c, U7 9fb66021), each through deep review (Claude lead + Claude lens + Codex; U3 / U7 full) and QA. Next first action: check CI for 9fb66021 (`gh run list --branch v0.5.0/feat/pc-link-followups --limit 1`), then ask the user before integrating (push → CI green → `--no-ff` merge to master per docs/handbook/branch-commit.md; never check out master).

## Repo state (measured 20261214-183648)
- Main worktree I:/Engram/apps/engram-dashboard: `v0.5.0/feat/pc-link-followups` == origin at 9fb66021 (0 ahead / 0 behind before this handoff commit); 0 behind origin/master. Untracked: .claude/explain/ (old mocks; keep).
- CI: 950f3c3c (U6) success; 7c9de6ea (U5) failure — the backend job log ends abruptly mid-test-list with no failing test (cause not traced — 미검 추정: runner cut); the later U6 run containing the same code passed. 9fb66021 (U7) was in progress at save time.
- Leftover worktrees still exist (not touched): I:/Engram/apps/engram-dashboard-wt-modal (S59, merged), I:/Engram/apps/flake-probe (scratch) — removal needs the user's OK; several .claude/worktrees/agent-* belong to other sessions.
- `.review/` (ignored via .git/info/exclude) holds review material from this session; safe to delete.
- "0 unpushed" is not claimed for this handoff commit itself.

## Verification state
- Per unit QA (local full regression = the three CI jobs + lanes + mutation + GUI): U1 PASS, U2+U3+U3a PASS, U4 PASS, U5 PASS (settings tab-list leave not runnable — only one openable settings entry), U6 PARTIAL (Add dialog connection wait / [Cancel] / [Try again] and Edit address change need a method on → home rows added), U7 PASS (after rustfmt on approvals/text.rs + tests.rs). Last counts: workspace 8165 passed, frontend 3641 passed, gates 34/34, ts-rs bindings in sync.
- Re-run command (full local regression): see .claude/skill-bindings/qa-verify.md "Full regression"; quick: `npm test`, `npx tsc --noEmit`, `cargo test --workspace -- --test-threads=4`.
- Unverified: live two-PC flows (rows in docs/unverified-tests.md: knock rows / Ignore / NetRing burst (U1), Add dialog wait / Cancel / Try again and Edit address (U6)); the startedFresh / newId notices and daemon approval popup lines were checked by unit tests only (no GUI adopt / agent-approval flow).
- Nothing 게이트 미통과 is uncommitted.

## Failed approaches (do-not)
- Do not build "edits survive every push" literally — a draft must end when the saved value equals it (else stale drafts become pending and overwrite changes made elsewhere); this took review rounds 9 – 12 to settle (ADR-0512).
- Do not infer UI notices from store state across windows (a second window can see a stale state) — choose by the button pressed (U7).
- Do not run `cargo fmt` blindly on files with Korean strings outside hangul-ok blocks; check `node scripts/check-hangul.mjs` after (text.rs lines are inside a hangul-ok-begin/end block, so rustfmt was safe there).
- When taking a sha from git output, filter for a 40-hex line — CRLF warnings print first (twice bit this session too).

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -3 && gh run list --branch v0.5.0/feat/pc-link-followups --limit 2`

## Decisions
User decided:
- (묻지 않음) 진행 방식 · 상황: U1 uncommitted from the previous session, review/QA pending · 선택지 없음 · 고른 것 「진행은 쭉하고」 · 추천과 —
- O14 leave prompt [Save] · 상황: review rounds 4 – 6 kept finding musts in the prompt's Save; user had chosen three buttons 2026-12-11 · 선택지 keep [Save] + conflict check / Cancel stops queued saves / one stop rule ★ / [Discard] [Cancel] only (Syncthing) · 고른 것 「해당 탭에서 벗어나면 저장할거냐 나와야지」 · 추천과 같음
- O15 unanswered save vs pushed state · 상황: no PeerState revision, pushes and replies can cross, display-only (daemon state always correct) · 선택지 keep edits after a failed / unanswered Save (settings-ui rule 6) ★ / drop edits and show the daemon value / a revision counter · 고른 것 「save 실패해도 그냥 수정했던값 그대로 남으면 되는거 아님? 문제없으면 ㄱㄱ」 · 추천과 같음 (Claude's recommendation moved from the revision counter to "drop edits" to "keep edits" during the exchange) · 조건: 「문제없으면」
- (묻지 않음) 문구 정리 · 상황: U7 scoped English only in the TRD · 선택지 없음 · 고른 것 「모든 작업 끝나고, 로컬키? 문구들 관례에 맞게 ai틱하지 않게 정리한번 해주면 될듯」 · 추천과 — (Korean rewritten too; TRD U7 note updated)
- (묻지 않음) 핸드오프 시점 · 상황: U6 / U7 still running · 선택지 없음 · 고른 것 「아 다른 세션이었음. 여기는 하는거 다 하고 핸드오프해」 · 추천과 —
Claude decided (grounds in TRD §7 M26 – M30, ADR-0511, ADR-0512, commit bodies):
- ADR-0511: the Korean particle rule runs in t() and in the Sentence filler (t() only would never fire — the ko sites pass the literal {name}).
- ADR-0512 (with the user's O14 / O15): one batched card, instant Name, in-page leave prompt with conflict check and sequential checked patches, a draft only while it differs from the latest pushed value, M26 run results carry text.
- U3a: peerCommand deadline by elapsed time; outcome-unknown typed error; only peerCommand entries wait for their send on a disconnect (others refused at once, as before).
- U4: per-row lock groups, shownWhile so a row's run outlives the row while the panel is mounted; focus moves to the nearest surviving knock row.
- U6: [Close] is never held (TRD M9 amended); Remove outcomes go to the Edit dialog open for that PC, else the Other PCs section line.
- U7: notice by button pressed; stateRequested wording kept (O24 / M12) with the rare refused-fallback imprecision recorded.
Open (blockers / to ask):
- Integrate to master (CI green first) — ask the user.
- T-222 / PRD O12 narrowing (Edit [Remove] after no answer → [Close] only) — decision pending, main default built.
- T-221 agent new-key question vs the operation chosen at approval; reply should name the operation.
- T-220 React Flow English screen-reader text in the Korean UI.
- T-204 / T-205 (state revision / ordering, split off 2026-12-10) — separate topic.
- QA note (U7): the Add dialog shows a raw English daemon error for an invalid name ("Failed: INVALID_ARGUMENT: name: …") — not checked in Korean; not tracked yet.
- Worktree cleanup (wt-modal, flake-probe) needs the user's OK.

## Stop conditions
- Before the master merge: ask the user.
- Any home / real-network test: wait for 「테스트하자」 at home.

## Reference paths
- docs/process/S37-multi-daemon/prd-pc-link-followups.md · trd-pc-link-followups.md (draft 18, all units Implemented; §7 decisions, §9 review record)
- docs/decisions/0511-*.md · 0512-*.md (and 0506 – 0509)
- docs/research/pc-link-copy-2026-12-14.md (copy decisions with sources)
- docs/reference/settings-ui-conventions.md · failure-reporting-conventions.md (S37 exception)
- docs/tracking.md T-220 – T-222 · docs/unverified-tests.md (home rows)
