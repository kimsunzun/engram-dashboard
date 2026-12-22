# Handoff: S37 PC-link follow-ups — TRD draft 8 reviewed 4 rounds; blocked on the settings-page Apply pattern (user: make a rule); no code written yet

## Know first
- User is Korean, wants short answers, screens over prose, and is fed up with repeated UI questions. Standing criteria said this session: 「판단 필요한건 그냥 멈춰 억지로 구현하지는 말고」 (stop at items that need a user decision; do not build on defaults) · every option shown must carry an app + source (「관례보고 제시하라고 내가 수천번 얘기했잖아」) · decide UI patterns from the app's existing UI / a reference rule instead of asking (「패턴을 정해서 그 방향으로 해야지 왜 자꾸 물어보는데?」 → 「그냥 룰을 만들어」). The user ended the session angry (「말길못알아들어서 그냥 꺼져」) — next session: act, don't quiz.
- Company PC rules loaded; home two-PC tests stay deferred.
- **origin/master moved** to 87a144ed (S63 worker-rules and skill bindings in English) — the branch has not taken it yet.
- Codex usable. Claude reviewer threads from this session are not resumable in a new session.

## One-line state · next first action
TRD draft 8 (af466524) passed lens review r4; lead + Codex r4 findings fixed in draft 8 except the held timeout section. The open blocker is the settings-page Apply pattern. Next first action (user ordered it: 「그냥 룰을 만들어」): read how the app's existing settings/dialog UI saves (src/slots/settings/*, dialogs using en.ts `save`/`apply`), then write `docs/reference/settings-ui-conventions.md` with sources. The user's own leaning (not yet confirmed as final): 「그냥 여기서 Apply 하면 전체적용이고 아니면 빠꾸」 = one page-wide Apply/Reset for every setting on the page (master switch, name, connection methods), actions (Add / Edit / Ignore / new ID key) immediate; pending settings drawn as checkboxes (KDE HIG). Sources for that: Win32 property sheet OK/Cancel/Apply, KDE ModuleView.cpp, JetBrains settings, Syncthing settingsModalView.html (docs/research/settings-mixed-apply-scope-2026-12-11.md). Then apply the rule to the TRD (draft 9), re-review, ADRs, code U1 → U7 with /engram-implement.

## Repo state (measured 20261211-033106)
- Main worktree I:/Engram/apps/engram-dashboard: `v0.5.0/feat/pc-link-followups` == origin at b5e824b5 (pages + research committed). Untracked: .claude/explain/ (old mocks; keep). Branch includes master 76ebfc20 (S59) via c5c3ca25; not master 87a144ed.
- master: S59 shared modal merged 76ebfc20 (this session).
- I:/Engram/apps/engram-dashboard-wt-modal (S59 branch, merged) and I:/Engram/apps/flake-probe (scratch, detached) still exist — removal needs the user's OK (recycle.sh + git worktree prune).
- "0 unpushed" is not claimed for this handoff commit itself.

## Verification state
- Flake fixes 5b8b658f: review light r2 PASS (incl. ea26d379), QA PASS (full regression local: workspace 8139, frontend 3379, gates 34/34, bindings same; mutation 2/2). CI on the branch not checked after push.
- PRD/TRD: deep review rounds 1–4 (Claude lead, Claude trust-boundary lens, Codex). r4: lens PASS; lead FIX (draft-cleanup on whole-tab move, timeout contradictions, read() too strict) and Codex FIX (timeout flow, draft cleanup, Try-again rules) → draft 8 made drafts panel component state (fixes the cleanup class) and the other items; the timeout section (§4-6, PRD R18/AC11, U6 copy) is held for question ⑦. No review of draft 8 yet.
- No code for the follow-ups exists. Nothing 게이트 미통과 is uncommitted.

## Failed approaches (do-not)
- Do not offer options without an app + source for each (the user rejected a page where only the ★ option had a source).
- Do not propose the "Edit… dialog" pattern (d) for connection methods — the user called it alien (「외계인이 만든 패턴같아」).
- Do not design a shell-wide close guard (registry, arm/permits, prevent_close) — replaced by option B in-page prompt; drafts live in the panel component.
- Do not try to fix T-204/T-205 inside this work — split off by the user.
- When building a snapshot name from shell output, do not take line 1 of a git command that prints CRLF warnings (twice sent reviewers a warning as the commit id) — use `git rev-parse --short HEAD` alone.

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -3 && git -C I:/Engram/apps/engram-dashboard log --oneline -1 origin/master`

## Decisions
User decided:
- (묻지 않음) S59 GUI checks · 상황: S59 QA partial, user busy · 선택지 없음 · 고른 것 「화면 확인은 지금 바빠서. 다른거부터 하고 다른거 진행못하면 멈추면 될듯? 해당 항목들 우선 체크리스트로 포함시키던지」 · 추천과 — (S59 merged with its 3 GUI rows in docs/unverified-tests.md)
- accept-new window · 상황: Q8 rows-only left the window no job, knocks are recorded regardless (gate.rs) · 선택지 A remove (Syncthing) ★ / B keep · 고른 것 「A로하는데 이상한애가 있어서 내가 ok누를 수도 있지 않나? 너무 깊게 생각하는건가? 그냥 넣던지.」 · 추천과 같음
- leave-guard scope · 상황: shell-wide guard drew new musts two rounds in a row · 선택지 B in-page human leaves only ★ / A every path · 고른 것 「음? 추천으로하고」 · 추천과 같음
- (묻지 않음) decisions handling · 상황: Claude had just announced "proceed with defaults, ask at the end" · 선택지 없음 · 고른 것 「판단 필요한건 그냥 멈춰 억지로 구현하지는 말고」 · 추천과 —
- T-204 / T-205 · 상황: three review rounds found new gaps · 선택지 A split off ★ / B keep fixing here · 고른 것 「때어내.」 · 추천과 같음
- ① Apply/Reset visibility · 선택지 always visible, enabled when changed ★ / shown only when changed · 고른 것 「야 1에 당연히 1번이지 이걸 질문이라고 한거? 어쨋든 하나라도 입력있으면 apply 뜨는거 아냐」 · 추천과 같음
- ② leave prompt buttons · 선택지 [Discard][Keep editing] (Syncthing) ★ / [Apply][Discard][Cancel] (KDE) · 고른 것 「2번은 2가 좋아보이는데 적용하고, 디스카드 취소 둘중에 하나만 있으면 될것같은데?」 then 「그냥 3개 다 두는방향으로 하자.」 · 추천과 갈림
- (묻지 않음) research partial Apply · 선택지 없음 · 고른 것 「옵션이 어떤건 Apply이고 어떤건 아닌걸 처음보는데 리서치 해봐.」 · 추천과 —
- (지적) 「이딴식으로 하면 내가 알아? 너 그리고 내가 관례보고 제시하라고 내가 수천번 얘기했잖아.」 → every option must carry app + source (feedback logged)
- connection-methods edit dialog (d) · 상황: research named (d) the convention default · 선택지 (d) dialog ★ / (c) Apply inside the card · 고른 것 「D가 맞아보이는데? 그냥 줄내림 말하는거야?」 then 「야 뭔가 괴상한데? 외계인이 만든 패턴같아. 이런 괴상한 건 본적이 없어.」 · 추천과 갈림 (rejected)
- (묻지 않음) settings pattern by rule · 상황: user proposed page-wide Apply (「그냥 여기서 Apply 하면 전체적용이고 아니면 빠꾸 하는건 어떤관례임?」) · 선택지 없음 · 고른 것 「그냥 룰을 만들어」 · 추천과 — · 근거: 「우리 UI 꽤 쌓인거 있지 않음? 패턴을 정해서 그 방향으로 해야지 왜 자꾸 물어보는데?」
Claude decided:
- S59 merged to master (commit-tree, CI green on 91bb5c9e); follow-up branch took master clean.
- Flake fixes root cause (T-200 global AskAlways forced in World::build; T-202 first window); T-203 no change; T-212 / T-213 tracked.
- Draft lifetime = panel component state (any unmount discards) — kills the draft-cleanup review class; consistent with option B.
- Timeout recovery: no outcome inference; ⑦ proposed [Close] only (still open).
- ⑤ PC command deadline 10 s (docs/reference/llm-command-conventions.md shared 7 s / 10 s, ADR-0369).
- PROTOCOL_VERSION stays 11 after the split (remaining wire changes are serde-default removals).
Open (blockers / to ask — only after the settings rule exists; ask only what the rule does not settle, each option with app + source):
- Settings UI rule content (page-wide Apply is the user's leaning) → then ③ revert label (KDE Reset / GNOME Cancel / Syncthing none — report §label), ④ Ignore lifetime (until daemon restart, cap 256, no list ★ vs Syncthing persisted list), ⑥ agents may ignore (open + caller logged ★), ⑦ timeout [Close] only ★ vs [Try again].
- Worktree cleanup (wt-modal, flake-probe) needs the user's OK.

## Worker conversations to resume
- Codex PRD+TRD review: session 01a25f66-c9b8-77f3-804b-b439379e6f4e (round 4 fresh call), last tokens used 100,678, verdict file was in the session scratchpad (codex-trd-verdict4.md — may be gone); target = trd-pc-link-followups.md; next = re-review draft 9 (delta from 6045dc7d).

## Stop conditions
- Any user-visible behaviour not settled by the new settings rule or a cited convention: stop and ask (one item, scene first, every option sourced).
- Before any home / real-network test: wait for 「테스트하자」 at home.

## Reference paths
- docs/process/S37-multi-daemon/prd-pc-link-followups.md · trd-pc-link-followups.md (draft 8; §9 review record)
- docs/research/settings-mixed-apply-scope-2026-12-11.md · settings-instant-switch-vs-apply-field-2026-12-09.md · pc-link-followups-conventions-2026-12-10.md
- docs/process/S37-multi-daemon/questions-pc-link-followups.html (current PC tab mock with ①–⑦) · connection-methods-c-vs-d.html
- docs/tracking.md T-204/T-205 (split off), T-212, T-213
