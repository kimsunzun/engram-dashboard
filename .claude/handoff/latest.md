# Handoff: S41 Reference Graph — U1–U4a + edge fix committed (QA pending); next = U4b referenceGraph.show, then one full QA

## Know first
- Branch **v0.5.0/feat/structure-viewer** (worktree I:/Engram/apps/engram-dashboard-wt1), HEAD cf24ad75, 0 ahead / 0 behind origin at save (this handoff commit makes it 1 ahead, unpushed). Not merged to master.
- Protocol version is now **9** (U2): an app built from this branch needs a daemon built from this branch.
- A **preview app is still running** (isolated data dir, not the user's): app PID 25176, daemon PID 9208, vite PID 29524 (npm wrapper chain 22300 → 29444 → 29524), CDP 9223, data = C:/Users/kimsunzun/AppData/Local/Temp/claude/5e8357076cb62dd9/63b29430-7cf4-4f53-ba1d-bf298f46d438/scratchpad/s41-view/data. Cleanup, in this order, after checking each ExecutablePath: `MSYS_NO_PATHCONV=1 taskkill /PID 25176 /T /F` · `taskkill /PID 9208 /F` · `taskkill /PID 29524 /F` (then 29444, 22300 if alive). Scratch folder C:/Users/kimsunzun/AppData/Local/Temp/claude/5e8357076cb62dd9/63b29430-7cf4-4f53-ba1d-bf298f46d438/scratchpad/s41-view can go to the recycle bin afterwards.
- User agreed process changes for this topic (2026-11-29): one re-review round max; **full QA once after U4** (each unit committed "QA pending"); small 1–2 line UI tweaks may be done by main directly (small-fix path, review batched).
- Not ours: src-tauri/bindings/*.ts line-ending noise, untracked .claude/explain/.

## One-line state · next first action
S41 = read-only "Reference Graph" slot (agents → presets → items graph). Done and committed: U1 daemon query `library.referenceGraph` (76eacdb5), U2 `LibraryChanged` signal + frontend bus path (e2029e4c), U3 slot kind `ReferenceGraph` + menu "Open reference graph" (e0707a6b), U4a viewer in src/slots/reference-graph/ (0ed04036), edge fix — edges follow dagre's route as a B-spline like mermaid (cf24ad75, review pending). User looked at the running app: "전체적으로 괜찮아 보이긴 했었는데", fine-tuning later.
**Next:** U4b = `referenceGraph.show` (TRD §5 draft 9 — last-touched viewer kept in shell memory, resolve target first, shell holds one pending request per slot, typed CONFLICT/NOT_FOUND through the view-command bridge, monotonic deadline on the open-slot change) → review (include the batched edge-fix commit cf24ad75 and T-136 eff8ee8c) → one full QA (qa.md table: full regression + GUI; include: CLI write produces library-changed frame; themes dark/light/e-ink; real window-focus/visibility triggers; 10 agents with default preset fan-in screenshot) → TRD Implemented + README/tracking updates → integrate (push → CI → --no-ff merge; ask before master push).

## Repo state (measured at save, 14:23)
- HEAD cf24ad75 on v0.5.0/feat/structure-viewer, equal to origin. Uncommitted of ours: none.
- Engram repo (I:/Engram, local only, no push by convention): feedback commits 4239eea, 462e3b4, (deep-trigger row), 6b8476c this session.

## Verification state
- Per unit (coders ran): asset-library 992, agent 1994, daemon lib + control_agent 770, shell lib_unit 1501, layout_commands 158, daemon help 22, CLI help 11, protocol 132, vitest 2973 (+ reference-graph folder 79 after edge fix), tsc clean, cargo fmt clean, npm run build ok, licence generation ok.
- Reviews: PRD+TRD deep 9 rounds PASS (2 rare show cases accepted as known limits); U1 full PASS; U2 full PASS; U3 light FIX→fixed (main diff check); U4a full FIX→fixed→PASS (one round). Edge fix: **not reviewed** (review pending, batched with U4b).
- Seen in the running app: graph renders (17 nodes / 18 edges, no banner) with seeded data; edge fix removes the edge-behind-node look (screenshots C:/Users/kimsunzun/AppData/Local/Temp/claude/5e8357076cb62dd9/63b29430-7cf4-4f53-ba1d-bf298f46d438/scratchpad/s41-view/graph*.png).
- **Not verified:** full QA (none run yet); real daemon round trip of busCommand / library-changed; themes light/e-ink; minimap fitted handling, keyboard Enter/Space in the real app; Tauri focus/IntersectionObserver triggers; 10-agent fan-in; Unix branches.
- Rerun: `npx vitest run src/slots/reference-graph`; Rust per qa.md "모듈별 명령".

## Failed approaches (do-not)
- Edges drawn with React Flow default curves (the official React Flow dagre example does this) → rank-skipping edges pass behind nodes. Catmull-Rom through dagre points with forced horizontal ends → S-curls. Use the B-spline (control points) as mermaid does.
- Reviews: do not run TRD reviews at deep for ordinary dependency adds; rare recoverable timing cases are 권장, not must (feedback filed). Codex kept producing new cross-window timing cases until `show` became send-and-return.
- REPL: `$` templates eat PowerShell `$var` / `$c[0]` (the hook then blocks the command) — write .ps1 files or avoid `$` in PowerShell one-liners.
- U3 TRD assumed three control-slot lists; code already has one allowlist `isContentSlot` — only `hideOn` names the kind.

## Decisions
User:
- Next topic · (묻지 않음) read-only structure viewer before editing UI · 없음 · 「전체 스킬셋이 한눈에 보여야되잖아 … 편집 UI는 그 담에 하자」.
- Click behaviour · 상황: the user said "click focuses one" · A dim rest ★ / B hide rest · 「니 추천대로」 · 같음 · 조건: double-click = hide rest (focus mode).
- Search · 상황: highlight vs filter split among peers · A highlight+fit ★ / B hide · 「A가 맞아보이는데」 · 같음.
- Problems-only toggle · 상황: no peer has it · 빼기 ★ / 두기 · 「ㅇㅇ 빼고」 · 같음.
- Depth sliders · 상황: nesting shallow, no limit in code · 빼기 ★ / 두기 · 「ㅇㅇ」 · 같음.
- Live update · 상황: S25 had "no broadcast" · push on write + Refresh ★ / polling · 「유저가 버튼을 누르거나 llm이 수정할때 쏘는」 · 같음 · ADR-0426.
- Relayout behaviour · 상황: peers (Nx, Kiali) re-layout · B re-layout + anchor ★ / A keep positions · 「B안으로 하되」 · 같음 · 조건: 「관례 확인해보고 우리랑 비슷하면 그렇게 구현하자」.
- Unused items · 보여주기 ★ / 숨기기 · 「A를 하고 끄는걸 추가하고」 · 같음.
- Default preset shown · 보여주기 ★ / 숨기기 · 「ㅇㅇ 보여줘야지」 · 같음 · 조건: on/off UX later.
- D1 slot extension · 상황: ~15 touch points either way · A1 generic plugin kind ★ / A2 hard-coded · 「나머지 하드코딩으로 놔두드니 … 한꺼번에 바꾸는게 좋아보이는데」 · 갈림 · ADR-0428 (existing kinds already shipped in v0.4.0 — conversion must read them).
- No DLL now · 상황: crash would kill daemon + agents · in-tree pair ★ / DLL · 「A로 간다고 치고」 · 같음.
- Naming · (묻지 않음) "structure" reads as struct · 「네이밍은 니 맘대로해. llm이 잘 따를만한걸로」 · — · → referenceGraph everywhere.
- show reach · 상황: two open viewers must not both change · last-touched viewer ★ · 「ㅇㅇ 반영해」 · 같음.
- Popups top layer · (묻지 않음) · 「슬롯안에서 하는건 슬롯안에 사이즈 … 팝업으로 호출되는건 정상적인 사이즈로」 · — · ADR-0429 (tooltips clip — ADR-0431).
- Rare show cases accepted · A accept ★ / B guard · 「받아들이고 넘어가는건 맞고」 · 같음.
- T-136 warn · 올리기 ★ / 안 함 · 「ㅇㅇ 올려도됨」 · 같음 · 조건: 「단순히 올리는거면 나한테 묻지 않아도될듯」.
- T-137 · 그대로 ★ / 바꾸기 · 「따로 건들지마」 · 같음.
- QA timing · A once after U4 ★ / per unit · 「A로 진행해」 · 같음.
- Edge routing · 상황: confirmed practice (mermaid, dagre-d3, webknossos) · dagre route ★ / ELK · 「관례에 맞게 처리해」 · 같음 · then B-spline 「ㅇㅇ 바꿔」.
- Node dragging · 상황: peers unconfirmed; re-layout resets in React Flow/Cytoscape · drag (session-only) ★ / none · 요지: user asked whether peers have pin/drag and noted it would reset anyway · 미정 — revisit after U4b if still wanted.
Main:
- Graph assembled in the daemon (ADR-0427), bare signal, `library.referenceGraph` + `referenceGraph.show`, React Flow + dagre (MIT), `item-ambiguous` refusal (ADR-0427 amends ADR-0386), mount-state rules for unusable mounts, T-139 held, `isContentSlot` kept (no isControlSlot helper), labels sentence style ("Open reference graph" / "Reference graph").
Open: node dragging (above); default-preset edges drawn thin/dim — user questioned it (users may ask why it is grey) but also sees the clutter risk with many agents; main suggested keeping it dim + a legend entry "Default preset (auto)" — user: talk later; U4b; full QA; layout fine-tuning later (user); tracking updates for T-135/T-136/T-137/T-139 + T-109 note (existing kinds shipped) fold into the TRD-implemented commit.

## References
- docs/process/S41-structure-viewer/{prd.md, trd.md (draft 9 + review record), trd.html}; ADR-0426..0429, 0431; docs/reference/structure/reference-graph.md (touch-point list); docs/reference/structure/asset-library.md; .claude/skill-bindings/qa.md + qa-verify.md (GUI recipe).
- Review/brief material (git-excluded): .review-s41/ (u1, u2, u3, u4a bundles; U4b design slice not written yet — cut TRD §5).
