# S68 keyboard shortcut system — 4 of 5 pre-implementation decisions settled; popup Esc (A5) still open

## What to know first
- S68 is design-only so far: PRD + TRD v5 passed a deep PRD+TRD review (lead · input-routing lens · codex, 5 rounds). **No code written.**
- The user settled A1–A4 of TRD §12 "Ask before implementing" in this session (lines below). **The TRD text still shows the old A3/A4 proposals** (PascalCase area names, notify file watcher) — it must be edited to match the decisions, then the changed parts re-reviewed.
- A5 (Esc of the two small popup windows) is undecided. The user found the explanations confusing and asked to have it explained **as a step-by-step timeline** in the next session. Explain only what is asked; answer questions without appending options or the pending question.

## One-line status · next first action
- Status: waiting on the user for A5; everything else before implementation is decided.
- Next first action: explain A5 to the user as a timeline (facts below), get the decision, then update trd.md (A3, A4, A5) → delta re-review → ADRs for the TRD decisions → `/engram-implement` plan notice → coding.

### A5 facts (verified by reading code, not run)
- Window 1 — the **agent monitoring picker**: slot right-click → "Monitor agent" opens a centered list window over a dimmed full-window backdrop (search box "Search agents (name, path)" + running agents). Choosing an agent puts it into that slot and the window disappears. `src/components/slot/AgentMonitoringPicker.tsx`: a document keydown listener closes it on Esc regardless of focus; clicking the backdrop closes it; focus starts in the search box; there is no focus trap, so Tab moves focus to elements behind the backdrop (e.g. a chat input) while it stays open.
- Window 2 — the **usage details popup**: clicking a usage slot's summary row opens a small "Usage details" popup. `src/components/slot/UsageSlot.tsx`: Esc closes it when focus is in the popup, on the summary row, or nowhere (body); a mousedown outside or focus moving elsewhere closes it at once. Only one can be open at a time (opening another slot's popup is an outside click).
- "Closes" means only that small window disappears (a cancel before choosing). The slot, agents and the Engram client are untouched. After an agent has been chosen the picker is already gone; Esc in a chat slot then keeps its existing meaning (interrupt the running turn, ADR-0237).
- Why it matters: the new system resolves Esc from the focused element. Clicking outside already closes both windows, so the only problem cases are (1) picker open and Tab moved focus behind it, (2) the focused button inside the usage popup disappeared (focus drops to body). In those cases Esc would no longer reach the window.
- Options: (a) ★ keep focus inside — Tab cycles inside the picker while it is open (WAI-ARIA dialog pattern), usage popup takes focus back when its focused element disappears; no redirect rule needed. (b) TRD v5's redirect rule (Esc goes to an open popup; review found defects around it in 3 rounds). (c) leave these two windows' Esc on their existing document listeners (not rebindable, not listed; needs a rule so a user's global Esc row does not swallow it; ADR-0505 exception line). (a) is new since the TRD review → its TRD text needs review.

## Repo state (measured at save)
- Branch `v0.5.0/feat/keybindings` · HEAD `503949bf` · ahead/behind origin 0/0 · working tree clean (before this handoff commit).
- Engram repo (`I:/Engram`, master): commit `3a348cc` (global-feedback row) — not pushed.

## Verification state
- Run: PRD+TRD review — PASS at `eec14551` (TRD v5), recorded in trd.md "Review record". ADR lint clean for ADR-0505.
- Not run / unverified: any code, build or test (none written). How WebView2 reports Ctrl+Shift+letter / bare Esc under the Microsoft Korean IME (planned as the first step of TRD U2). The app's actual Tab order across slots (described from browser/xterm defaults only).
- Labels: nothing uncommitted; nothing gate-unpassed.

## Failed approaches (do-not)
- Do not re-propose the popup "redirect" rule as the default without addressing why it kept failing review (M1 → N1/N5 → user-row Enter case; TRD §4-2 rule 2, A5).
- Do not take area names from external apps before checking the app's existing names (CLAUDE.md "Conventions first" check order puts the app's existing names before research).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt4 log --oneline -3 v0.5.0/feat/keybindings && sed -n '/Ask before implementing/,/Ask at the closing report/p' I:/Engram/apps/engram-dashboard-wt4/docs/process/S68-keybindings/trd.md`

## Decisions
### User decided (this session)
- Where the three LLM keybinding commands (list · set · reset) live · 상황: default keymap and command registry are frontend-owned, a shell copy would need a second table that can drift, tray-only sessions get UNSUPPORTED · 선택지 frontend ★ / shell · 고른 것 「프론트 추천안으로 해줘」 · 같음 · 근거(Claude): only the frontend can name the shadowed default, warn about TUI keys and offer command-id candidates.
- Keybindings file location and shape · 상황: `<data root>/shell/config/` already exists and holds settings.json (`src-tauri/src/discovery/layout.rs` shell_config_dir) · 선택지 `shell/config/keybindings.json` with one row per binding ★ / grouped by area (Zed) · 고른 것 「ㅇㅇ 그럼 거기다 넣어. 다음」 · 같음 · 근거(Claude): VS Code · Zed · Claude Code keep keybindings next to settings; row lists (VS Code, t3code) are easiest for the LLM to add/remove one row.
- Area names · 상황: the app already has the words (render mode `terminal`, command prefixes `chat.` `agentlist.` `referenceGraph.` `slot.` `tab.`), command argument enum words are already case-insensitive (`renderModeCommands.ts` matchDeclaredSpelling rule) · 선택지 Zed/Claude Code PascalCase names / existing command-prefix words ★ · 고른 것 「일단 음.. 기존 명령접두어? 어쨋든 기존 명령걸 유지하는게 좋을듯.」 · 같음 · 근거(Claude): existing app names come before external conventions. Decided differently from the research/TRD recommendation (PascalCase from Zed and Claude Code). Resulting names: `terminal`, `chat`, `agentlist`, `referenceGraph`, `slot` (existing) + `global`, `tabbar`, `popup`, `textInput` (new), `<owner> > textInput` for an owner's input.
- File watcher for hand edits · 상황: changes through the LLM commands (and a future options screen) are written by the shell and broadcast without a watcher, settings.json has no watcher today, a watcher would add the `notify` crate · 선택지 watch (notify) / no watch ★ · 고른 것 「아니 음.. 외부에서 바꾼건 어쩔 수 없지. 이걸 왜 감시해? LLM이 바꾸거나 사람이 옵션에서 바꾸거나하는것만 갱신을 시켜야지.」 · 같음 · 근거: 「LLM이 바꾸거나 사람이 옵션에서 바꾸거나하는것만 갱신을 시켜야지」 · 조건: 「외부에서 바꾼건 어쩔 수 없지」. Decided differently from the research/TRD recommendation (watcher, as VS Code · Claude Code · t3code). External edits apply at the next app start (and the TRD's byte check makes the next keybinding write pick them up, never overwrite them).
- Options-screen keybinding UI later needs no separate system (answered, not a choice): it sits on the same keymap and the same three commands.

### Claude decided (this session)
- Area-name input stays case-insensitive by reusing the existing command enum-word rule — no new rule.
- No crate added (notify dropped with A4).

### Open (user)
- A5 — the Esc of the agent monitoring picker and the usage details popup (above). Default proposal (a).
- TRD §12 "Ask at the closing report" B1–B15 — asked after implementation, built with defaults.
- Codex cross-check of `docs/research/terminal-focus-shortcuts-2026-12-06.md` — needs the user's approval to send to codex (still "review pending" in that report).
- TRD-based Korean HTML structure diagram — only if the user asks (`docs/process/S68-keybindings/structure.html` is the pre-PRD discussion page).

## Worker conversations to resume
- Codex review thread `01a26bc7-80cc-7940-bb38-0041fa3a223b` · target S68 PRD+TRD · last tokens used 191,772 · last verdict PASS (TRD v5, `eec14551`; verdict files were in the session scratchpad and may be gone). Under 200k, so one resume for the TRD v6 delta review is allowed; beyond that start a fresh call with the previous findings + delta.

## Stop conditions
- Do not start coding before A5 is decided and trd.md is updated for A3/A4/A5 and its changed parts pass re-review.

## Reference paths
- `docs/process/S68-keybindings/trd.md` — §12 decisions (A1–A5, B1–B15, C1–C24), §4-1 area table, §4-2 rule 2 (popup redirect), §3-1 file shape, §6 write path.
- `docs/process/S68-keybindings/prd.md` · `README.md` · `structure.html`
- `docs/decisions/0505-keyboard-shortcuts-are-user-rebindable-through-llm-commands.md`
- `docs/research/keybinding-system-conventions-2026-12-13.md` · `docs/research/terminal-focus-shortcuts-2026-12-06.md`
- `src/components/slot/AgentMonitoringPicker.tsx` (Esc listener, backdrop close) · `src/components/slot/UsageSlot.tsx` (popup onKey / onDown / onFocusIn) · `src/commands/keybindings.ts` (today's table and focus guard)
