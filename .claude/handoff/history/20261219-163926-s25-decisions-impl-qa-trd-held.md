# Handoff: S25 — decisions round (built-in edit, shared draft, unsaved/hot exit, selection colour, ADR-0523) implemented & QA'd; three TRD items held after 2 review rounds (T-222)

## Know first
- User was away (🌙 70%) from 「그냥 일단 하나로 하고 쭉쭉 진행해 나 외출할게.」. Standing user rules this session: ask the one-sentence question first in on-screen terms (global-feedback row 2026-12-19, user asked it be recorded); don't ask tiny race-case questions (「이걸 물어보는게 의미가 있음?」); every UI convention / settled UI rule goes into docs/reference/ui-conventions.md / ui-rules.md (CLAUDE.md line added).
- Branch pushed to origin (first push this session). CI result on the pushed commits NOT checked.
- origin/master...HEAD = 43 behind / 162 ahead (measured 20261219-163926, before this handoff commit).

## One-line state · next first action
**Next: ask the user T-222 (one sentence first): the three TRD items (fe5c2166) — 11a (6) editable built-in, draft pieces, 13 ③a — keep producing new must findings of the same kind after 2 rounds; simplify or keep closing?** Recommended simplifications to offer: drafts — the shell performs the save itself (no view leases / view identity on saves); built-in — accept install-interruption / user-edit-equals-new-release cases as known limits. Then the remaining questions below.

## Questions for the user (in this order, one at a time, one-sentence question first)
1. T-222 (above). Reviews: scratchpad trd-rev-codex-out.md, trd-rev-codex-r2.md (codex), lead results only in the conversation — key r2 musts: A path identity callers (profile.rs DEFAULT_PRESET_PATH, library_commands reset), digest sync can't tell user edit from interrupted copy; B save baseline vs dirty one transition, bulk actions need an actor (N unsaved on drafts no view shows), lease released while write runs; C ⇐ across windows has no selection source (LibrarySelectionRow has no paths), eligibility lacks daemon incarnation.
2. TRD B decision pending (main): rough live mirror built now (reverses the 2026-12-18 deferral note) — moot if T-222 simplifies.
3. ADR-0338 d10 amendment needed if B goes ahead: switching presets / link / double-click does not ask (TRD fork).
4. ADR-0523 says an omitted list stays "exactly as on disk", but the whole-file rewrite (ADR-0358) reformats it (indent, flow style, comments) — content kept; confirm wording or note. ADR-0420 lacks an "Amended by ADR-0523" back-link (sent hooks/folders now keep unmodeled entries).
5. Rest of the 「확인 항목 4」 list not yet asked: T-212 (2) empty-value settings.set; TRD §2-4 holds 4, 8, 12, 15, 16, 18, 20; screen look (640 px split, tree vs search mount state).
6. Delete QA leftovers? claude sessions under ~/.claude/projects; codex threads from QA 1216/1217b (see previous handoff in history/) and QA 1219: 01a28d2b-7293-7072-a243-b8c83a666311, 01a28d2b-e5e7-7081-b092-4ad341f012df, 01a28d2c-0c1f-7bd0-97b4-c5e2a0effc70, 01a28d2c-2ff7-7de3-ad09-1d4982235645. Needs approval (deletion).
7. QA rough-screen observations (not filed): second-level flyout flips left over the first menu and hides Pop out / Close when no room; narrow slot (500–640 px) clips list Name column; 177 px detail pane shows editor rows icon-only; two rows with the same path in different sections highlight together (same data-row-key).

## Repo state (measured 20261219-163926)
- Branch v0.5.0/feat/library-screen, HEAD 0d27e6a3 (+ this handoff commit), in sync with origin before this commit. Uncommitted: none (untracked .claude/explain/*.html: 2026-12-18/19 mockups by this session + two older ones — not committed by convention).
- Commits this session (25 since 0270ef72): ADR-0520 (db05c52b), ADR-0521→superseded by ADR-0522 (2f61406c), ADR-0523 (964ed59a); research reports multi-browser-same-asset-editing, multi-window-shared-draft-sync (deep pass), form-editor-unrepresentable-entries, unsaved-quit-and-discard; docs/reference/ui-conventions.md + ui-rules.md (a1468d54…437eecd4); code f834ed31 (selection colour), 3803fcf5 (ADR-0523), fb945da0 (review fixes, protocol v14), de0787a1 (wording); TRD c72fa642, fe5c2166 (held); tracking T-217 (1)–(6) closed, T-211 kept, T-222 added; checklist rows (0d27e6a3).

## Verification state
- Code f834ed31..de0787a1: review full — codex FIX r1 → fixed → lead PASS r2 (codex-only finding 1 withdrawn to wording after follow-up). QA (.review/s25-code/qa-1219-brief.md) on de0787a1, isolated worktree: workspace 8463 pass, per-crate all pass, vitest 4406, tsc 0, gates 34/34, claude + codex lanes pass (q5 incl.), mutation 3/3 caught, GUI 5 scenes pass (CDP, locked session). Also covers d6d2e532 / fc183eba / 5ac7309a / 17143711 (previously 「게이트 미통과」) — now QA'd.
- Not run (→ docs/unverified-tests.md rows): CLI preset.save from inside an agent; real OS focus / real mouse (locked session); write.rs:625 mutation (no compilable operator). Clippy not installed locally (CI doesn't run it).
- 「게이트 미통과」: TRD fe5c2166 items A/B/C (review FIX r2, held). 「미커밋」: none.
- Re-run QA: /engram-qa with .review/s25-code/qa-1219-brief.md (update HEAD).

## Failed approaches (do-not)
- Fixing TRD must findings instance by instance across rounds (single-instance TRD r1–r6, this TRD r1–r2): each fix adds state and the next round finds new cases — apply the review flow's two-rounds same-pattern stop and ask the user.
- Explaining with internal terms / long scenes before the question — the user got lost 5+ times (T-217 (2)(3)(6), single-instance, sync).
- `adr.mjs new` output keys are `num` / `file` (supersede uses `newNum` / `newFile`) — reading the wrong keys made a file named "undefined" (fixed by amend).
- Anchor links (#id) via `cmd start` on file:// don't scroll — extract the scene into a standalone HTML instead.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -12`

## Decisions
User:
- 기본 제공 preset 편집 범위 · 상황: built-in = 닫힌 3-id 보기, 전체 지원은 9파일 ~20곳, PRD R43 · 선택지 A 다른 폴더와 동일 ★ / B 내용 수정만 · 고른 것 「일단 A 디폴트? 편집은 어차피 되돌리기 있으니깐 기존 로직하고 동일하게 가면 될듯.」 · 추천과 같음 · 근거: 「편집은 어차피 되돌리기 있으니깐」 · 조건: 「빌트인은 어차피 회귀있으니 다른 거랑 로직 다르게 안해도 될듯.」
- single-instance 대상 · 상황: 2026-12-17 「같은 프리셋 말하는거 1,2,3,4는 각각 되야지」를 preset 한 곳 편집으로 해석해 TRD 6라운드, Library{n} 유일성은 이미 구현 · 선택지 Library 슬롯만 / preset 편집기 하나 · 고른 것 「아 라이브러리였음 프리셋은 건들지마. 그냥 각각 수정하면되고 각각 정보 보여주면? 그건 편할대로 하고 저장하면 그쪽기준으로 덮고 그냥 루즈하게 하면 될것같음.」 · 추천과 — 
- 같은 preset을 여러 번호에서 편집 · 상황: 관례 조사에서 화면별 독립 수정본 선례 없음, ADR-0521(독립+마지막 저장) 뒤집음 · 선택지 B 수정본 공유 ★ / C' 독립+저장 시 확인 · 고른 것 「일단 수정본 공유?가 일반적인거잖아. 나도 B라고 생각되는데 동기화 구현 관련되서 간단하게 햇을거라는거지 기존 시스템에는」 · 추천과 같음
- (지적) 「뭔소리야? 우리가 약간 다른게 브라우져에서 편집? 을 하잖아. 다른 사례 더 조사해봐.」 → 언리얼식 분리(D) 권장 철회, 목록+편집 칸 앱 추가 조사
- (묻지 않음) 동기화 수준 · 선택지 없음 · 고른 것 「일단 동기화는 러프하게 하면 될것같음.」 · 추천과 —
- 실시간 반영 범위 · 상황: 동기화가 필요한 건 한 preset을 두 번호에 띄울 때뿐 · 선택지 지금 만들기 / 미루기 · 고른 것 「뭔소리야? 지금 preset 에서 필요하다는거야? 필요없으면 그냥 넘어가 본업 작업하면 될듯?」 · 추천과 미상 · (TRD 리뷰 뒤 Claude가 러프 미러를 다시 넣음 — 결정 대기)
- 동기화 공용화 · 선택지 공용 모양(kind,id) ★ / preset 전용 · 고른 것 「그럼 나중에 필요할때만 추가하던지 딱히 공용화 대상이 아니면」 · 추천과 갈림
- T-217 (1) 저장 후 실행 취소 · 선택지 유지 ★ / 저장 시 기록 지움 · 고른 것 「ㅇㅇ 그럼 지금 방식으로 해. 저장후에 실행 취소 가능.」 · 추천과 같음
- T-217 (2) 편집기가 못 보여 주는 줄 · 선택지 절대 안 지움(제자리) ★ / 확인 창 유지 · 고른 것 「틀린줄도 놔두고.」 · 추천과 같음 · 조건: 「너가 리서치좀 해봐.」(조사 후 결정)
- T-217 (3) mount 변경 경계 사례 · 선택지 미룸 ★ / 지금 고침 · 고른 것 「고치지 말아. 뭔지 모르겠지만 필요없어 보이는데.」 · 추천과 같음
- T-217 (4) 순환·충돌 후보 · 선택지 고른 뒤 에러 ★ / 처음부터 흐리게 · 고른 것 「음? 처음부터 막는게 좋지 않아? B를 누르게 하는 이유가 뭐야?」 · 추천과 갈림
- T-217 (5) 종료·버리기 · 선택지 hot exit + [되돌리기] + N unsaved(Save All 바로, Discard All 확인) ★ / 종료 시 묻기 · 고른 것 「오 괜찮아 보이는데? save 는 그냥 되고 discard는 물어보고 할거임?」 · 추천과 같음
- T-217 (6) 바깥 클릭 시 선택 · 선택지 유지 ★ / 해제 · 고른 것 「선택은 되있는데 다른 곳 선택하면 풀리는건 아니고 진한 하이라이트가 옅어지는거 아냐?」 · 추천과 같음
- T-211 경합 · 선택지 그대로 둠 ★ / 막기 · 고른 것 「음? 그냥둬. 이걸 물어보는게 의미가 있음?」 · 추천과 같음
- 새 agent 기본 preset 개수 · 선택지 하나 ★ / 여러 개 · 고른 것 「그냥 일단 하나로 하고 쭉쭉 진행해 나 외출할게.」 · 추천과 같음
- (묻지 않음) UI 관례 적립 · 선택지 없음 · 고른 것 「ㅇㅇ 그런 관례 있을때마다 UI룰에 하나씩 적립해.」 · 추천과 — · 조건: 「범용 룰들 조사한것들 축척하고, 우리정해진룰 따로 저장(어긋날 수도 잇으니) 해서 인사이트 화 시키는것도 좋아보임.」
- (지적) 「그 질문을 해야지 뭐 자꾸 이상한소리만 늘어놔.」 → global-feedback 행(질문 첫 줄 = 화면 동작 한 문장)
Main (Claude): ADR-0520 extras (deleted shipped files tombstoned; missing well-known path → no default / priming skipped with builtin-unavailable); hold 19/21 under ADR-0522 (Save All per preset draft, Discard All every window with confirm); ADR-0523 extended to preset.check and to sent hooks/folders; protocol v14; e-ink bold for selected editor rows; TRD B rough live mirror (결정 대기, held with T-222); research ran deep for draft sync (cross-family, 4 rounds — text per change is the strongest cross-window evidence).
Open: Questions 1–7 above.

## References
- docs/reference/ui-conventions.md, ui-rules.md; ADR-0520, 0522, 0523; docs/process/S25-preset-library/trd.md (11a (6), "12a (5) · 13 ③ — draft pieces", 13 ③a); docs/tracking.md T-217, T-222; docs/research/{multi-browser-same-asset-editing,multi-window-shared-draft-sync}-2026-12-18.md, form-editor-unrepresentable-entries-2026-12-18.md, unsaved-quit-and-discard-2026-12-19.md; .review/s25-code/qa-1219-brief.md, qa-1219-shots/.
