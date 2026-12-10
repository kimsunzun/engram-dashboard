# S37 PRD — PC-link follow-ups (batched questions 2026-12-09)

- Status: draft 4 · 2026-12-10 (review round 2 items 1–6 answered — TRD §9; the leave guard — R4–R6, AC2, AC3, O4, O5, O10 — is on hold for a user decision and unchanged; PRD O6 decided by the user) · before PRD+TRD review round 3. Branch `v0.5.0/feat/pc-link-followups`.
- Parent: `prd-pc-link-ui.md` · `trd-pc-link-ui.md` §7 "Batched questions decided 2026-12-09" (the user's decisions there are fixed and not reopened here). TRD: `trd-pc-link-followups.md`.
- Conventions: `docs/research/pc-link-followups-conventions-2026-12-10.md` (cited "research §n") · `docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md` (cited "survey finding n").

## 1. What · why

The PC connection tab shipped (S37 U4) with held items the user decided on 2026-12-09. This step builds those decisions and removes the root causes behind the held races:

- **Method rows commit with one Apply** (Q1, user: 「그냥 C로 하면서 적용 누르면 되는거아냐? 닫으면 버리겠습니까 띄우고 적용 안되는거고」). Today a method switch acts at once while its URL / port waits for its own Apply, and a page-wide lock stops every turn-on control while a typed value waits — no app found does this (survey finding 5); apps with the same relay / discovery fields batch them (survey finding 4).
- **PCs that try to connect are rows, not cards, and the accept-new window goes** (Q8, option B, user: 「B이면 되긴하는데」; O6 option A, user 2026-12-10: 「A로하는데 이상한애가 있어서 내가 ok누를 수도 있지 않나? 너무 깊게 생각하는건가? 그냥 넣던지.」). The incoming-card machinery (cards through the approval seam, admission, popup) drew new review findings in every round (TRD-UI §7 O25); with cards gone the window had no effect left. Syncthing records unknown-device attempts at any time and shows them with Add / Ignore (research §2.1).
- **English UI copy follows named apps and style guides** (Q7); Korean stays and is redone later in one batch. The Korean particle after a PC name follows the name (Q7).
- **Root-cause fixes** for the held races T-204 – T-206 (T-207 leaves with the window) and the seven unfixed U4 review recommendations (main, project rule: no workaround options).

## 2. Scope / non-goals

In scope: A batch Apply · B knock rows only, accept-new window removed · C English copy · D Korean particle helper · E races T-204 – T-207 · F the seven U4 recommendations · H the review of fix `ea26d379` (bundled into this step's code review).

Separate piece, already in progress (another worker, not designed here): flakes T-200 (shell `layout_apply`), T-202 (platform `approval.rs`), T-203 (shell `daemon_client::connection`).

Non-goals: the Korean copy rewrite (later batch, user decision); U5 agent-tree grouping (waits for S25); an unblock row for "Deny & don't ask again" (O20 decided: none); the shell's own `settings.*` keys in the settings slot (ADR-0462 d5); the daemon-restart-before-reconnect OS dialog (TRD-UI §7 Open, unchanged); home two-PC checks (stay in `docs/unverified-tests.md`).

## 3. Requirements

**A — method block batch Apply**
- R1 — The four method switches and their values (relay URL, fixed port, lookup URL) are pending edits until **Apply**. Apply sends all pending fields in one change; **Reset** drops them. Both sit at the bottom of the method block, always shown, off until something is pending (KDE System Settings — research §1.2 items 1–3). An Apply that gets no answer says "Engram did not answer in time. The changes may have been applied.", keeps the edits and shows the truth with the next state (an edit equal to the new saved value goes).
- R2 — The master switch "Connect with other PCs" stays instant and sits outside the block (survey findings 1–2; research §1.2 item 3).
- R3 — The page-wide lock ("Apply or undo the typed value first") and its hint string are removed; no control is disabled because a value is pending.
- R4 — Leaving the tab with pending edits asks first: title "Discard changes?", body "Your changes to the connection methods have not been applied.", buttons [Discard] [Keep editing]; Esc = Keep editing; Discard applies nothing (research §1.2 items 5–7, Syncthing). It covers every way a person makes the tab leave its window: choosing another settings tab, closing the slot or its layout tab, replacing the slot's content (fill, create agent here, assign an agent), popping it out, dragging it to another window, closing the window that holds it (title-bar ✕ or the OS close). When the action started in another window (a drag dropped there) the prompt shows in the tab's window and the action is not done; after [Discard] the person repeats it. Hiding main to the tray loses nothing and does not ask (research §1.2 item 4, KDE / Syncthing). ★No path loses edits silently★: when the tab's page does not answer within 2 s the edits are kept and the action is not done (a second OS close of an unresponsive window closes it).
- R5 — Tray Quit and Close windows, with pending edits, show one box "Settings › PC connection has changes that are not applied." [Discard and continue] [Cancel] — also when the Quit confirmation is turned off and for Close windows, which shows no box today (PRD O10).
- R6 — An agent (bus or `__engramCmd`) whose command would close, replace, move or switch away from a tab with pending edits — `slot.close`, `slot.popout`, `slot.assignAgent`, `agent.spawnInto` into it, `layout.setSlotContent`, `settings.open --tab` (another tab), `tab.close`, `window.close`, `window.unloadAll` — is refused with `CONFLICT` naming the tab; nothing changes and no box shows (failure rule b, e). The same when the page does not answer.

**B — PCs that tried to connect**
- R7 — No incoming card, no popup and no approval-seam route for unknown PCs. **No accept-new window**: "Allow new PCs", its countdown, [Stop allowing] and `peer.acceptNew` are removed. Every unknown PC that tries to connect is refused at once (as today) and listed under "PCs that tried to connect" at any time.
- R8 — A row shows the announced name (when the same network announced one), the ID end, the addresses known for that ID on the same network, the attempt count and the last attempt time (Syncthing `ObservedDevice` — research §2.1). Name and addresses are unauthenticated (anyone on the network can announce any name — ADR-0465 d4): shown beside the ID end, addresses never prefilled. Within 2 s of any attempt the daemon signals a change, and the state it then sends holds the list as kept at that moment — the 32 most recently heard PCs (`MAX_KNOCKS`); sending and drawing it follow (normally a fraction of a second, not part of the 2 s). With more than 32 PCs knocking, the least recent are not shown. PCs not on the list drive at most one update per 2 s and one log line per 60 s, however many there are.
- R9 — Row actions: [Add] opens the add dialog prefilled with the full ID to confirm and the announced name as its editable label (as today, PRD-UI R6); [Ignore] removes the row and keeps that PC off the list until the daemon restarts (PRD O7). At most 256 PCs can be ignored per run; the next ignore is refused with a message saying a daemon restart clears the list. A row does nothing by itself; nothing is added without [Add] and the dialog's own [Add].
- R9a — An agent can ignore a row too (it only narrows, like `peer.remove` — ADR-0394 d1) — one daemon command, the same one the button runs (CLAUDE.md "LLM-first control"); each call is logged with its caller (PRD O11).

**C — English copy**
- R10 — English strings of the PC tab and the peer request UI change as in research §3.2 (about 20 strings); "pair" leaves every English UI string ("add" and "connect" instead, research §3.2 term note). O23 and O24 take the research §3.1 wording.

**D — Korean particle**
- R11 — In Korean, the particle right after a PC name (을/를, 이/가, 은/는, 으로/로) follows the name's last character: Hangul by its final consonant (ㄹ takes 로), a digit by its Korean reading, anything else the pair form 을(를) · 이(가) · 은(는) · (으)로 (research §4.2). Covers the frontend strings and the daemon's question text.

**E — races**
- R12 — T-204: a page never shows, as the in-app popup, a question an OS dialog holds because it received a state copy built before it subscribed — also a page rebuilt after Close windows reading the shell's cached copy, or a frame sent for the earlier subscription arriving after the reopen. A short shell disconnect does not send the shown question to the OS dialog.
- R13 — T-205: after "Connect with other PCs" is turned off (or the methods change), the peer link starts no accept, dial or same-network announcement and shows no `Up` from the settings before that change — also while the endpoint is starting, and also when the setting is turned back on before the change was handled (no dead link shown as up). Limit: an announcement already made by a running endpoint may still be answered on the network until it shuts down (seconds) — the mDNS library cannot withdraw one.
- R14 — T-206: in the approval popup, a reply from an earlier answer never clears a newer one; a failed answer's refusal stays until the person closes it, also when the request row goes away.
- R15 — T-207: closed by B — both of its paths run through the `peer.acceptNew` answer, which leaves with the window (TRD §4-2).

**F — U4 recommendations**
- R16 — F1: a button that appears where another button with a different meaning was is held (HOLD_MS) before it acts.
- R17 — F2: a peer-link restart while the add dialog waits returns the dialog to waiting when the link is back.
- R18 — F3: every peer command the PC tab awaits has a client deadline; past it the add / edit dialog says "Engram did not answer in time." with [Try again] / [Close] (research §5.3), after reading the PC list; when that read fails too it says the outcome is not known. Edit's [Save] after a partial save keeps only the fields not yet confirmed. [Close] is available while the dialog adds; Esc and the backdrop stay off while it is busy (Q9).
- R19 — F4: PCs-nearby changes ring through the same bounded network ring as knock rows (at most one per 2 s, with a trailing ring), not once per LAN batch.
- R20 — F5: a bind that fails after the settings changed shows no error for the old settings.
- R21 — F6: the quick-rebind path after a start abandoned for changed settings has a test.
- R22 — F7: the add and edit dialogs never move the focus into a field while the dialog box itself holds it.

## 4. Acceptance criteria

- AC1 — Toggle Relay server and type a relay URL: nothing is sent, Apply and Reset turn on; Apply sends one `peers.setNetwork` with both fields and the row shows the saved state; Reset brings back the saved values. (`PcConnectionTab.test`; GUI scene.)
- AC2 — With a pending edit, each person path of R4 shows "Discard changes?" — choosing another settings tab, slot close, slot-menu fill / create agent here / assign agent, pop-out, layout tab close, the popout's ✕ and Alt+F4, and a drag of the tab into main (prompt in the popout, drop not done); [Keep editing] / Esc leave everything as it was; [Discard] proceeds (or, for the drag, lets the person repeat it) and sends nothing. Hiding main shows nothing and keeps the edit. A page that answers after 2 s keeps its edits. (Tests + GUI scenes.)
- AC3 — With a pending edit, each bus command of R6 (`slot.close`, `slot.popout`, `slot.assignAgent`, `agent.spawnInto` into that slot, `layout.setSlotContent`, `settings.open --tab` another tab, `tab.close`, `window.close`, `window.unloadAll`) answers `CONFLICT` naming the PC connection tab and changes nothing; the same with a page that does not answer; `settings.open --tab pc_connection` on that slot still works. Tray Quit (also with its confirmation off) and Close windows show the R5 box.
- AC4 — No string "Apply or undo the typed value first" in `en.ts`; `pcLink.dirtyHint` gone from both languages.
- AC5 — `peer.list` never lists a request of kind `incoming` or `acceptNew` and has no `accept_new`; `peer.acceptNew` is an unknown command; the PC tab has no "Allow new PCs" row. A refused unknown PC appears in `knocks` at any time; within 2 s of its attempt a change ring goes out and the state built for it holds its row (an open tab then shows it); 40 distinct keys in one second give at most 2 change rings in 2 s, one log line, and a list of exactly the 32 most recent. `peer.ignore --id <ID>` removes the row and later attempts add nothing until the daemon restarts; the 257th ignore is `CONFLICT`, nothing changed. (Daemon tests; the live knock is a home check.)
- AC6 — Every English string in research §3.2 marked for change reads as proposed; `rg -i "pair" src/i18n/en.ts` finds nothing.
- AC7 — Korean: a PC named "노트북" reads 「노트북」을 제거하시겠습니까? / 「노트북」으로 표시됩니다; "서울" → 「서울」로; "PC2" → 「PC2」를 (digit 2 = 이 → no final); "Mac" → 「Mac」을(를). (Helper unit tests; `koreanRender.test`.)
- AC8 — Daemon tests: a copy built before a connection subscribed never reaches it; a subscription dropped and back within the grace never reroutes; a switch-off saved between the post-bind check and the install leads to no dial, no accepted link, no announcement and no `up`; an announcement in progress when the switch-off is saved finishes before the switch-off returns, and none starts after; a rename while switched off announces nothing; switch off → on before the daemon handled the off → links resume, the pushed state reads `up` and the same-network announcement is made again. Shell: after Close windows and reopen, the page reads no cached popup until the fresh push, and a state frame queued for the old subscription that arrives after the reopen is neither shown nor cached.
- AC9 — `ApprovalPopup.test`: an older answer's reply after a remount leaves the newer answer pending; a failure that arrives before the row-removing push still shows after it, until ✕.
- AC10 — (T-207) no `acceptNewAnswered` left in `peerStore`; its other tests unchanged.
- AC11 — `AddPcDialog.test`: Close → Cancel and Close → Try again swaps are held; endpoint `off` then `up` during the wait returns to "Connecting…"; a `peers.add` with no reply ends at the deadline with the timed-out message; the list read then decides (listed → "stays listed"; not listed → form; read failed → outcome unknown); focus on the dialog box stays when External direct turns off. `EditPcDialog.test`: rename lands and the address call times out → [Save] sends only the address.
- AC12 — Daemon tests for F4 – F6: a burst of LAN batches rings at most once per 2 s plus one trailing ring; a failed bind with moved settings sets no endpoint error; a transient bind failure after an abandoned start retries quickly and comes up.

## 5. Open decisions (the user's choice · main default)

| # | Question | Default (convention) | Alternative and trade-off |
|---|---|---|---|
| O1 | Apply / Reset visibility | Always shown, off until pending (KDE — research §1.2 item 2) | Shown only while pending (GNOME Settings): less clutter, the layout moves |
| O2 | Leave prompt buttons | [Discard] [Keep editing] (Syncthing; the user's own words) | Add [Apply] (KDE "Apply / Discard / Cancel"): one click saves on the way out, one more button |
| O3 | Revert label | "Reset" (KDE) | "Cancel" (GNOME, Windows) reads as closing; "Undo" has no precedent found (research §1.2 item 1) |
| O4 | When the prompt asks | Every person path that makes the tab leave its window (R4); not on hiding main (nothing is lost); Quit and Close windows per O10 | Ask only on the in-page actions (KDE's page switch and window close): fewer checks, but a drag to another window or an OS close would lose edits |
| O5 | An agent closing a tab with pending edits | Refused (`CONFLICT`), also when the page does not answer | Allowed, edits discarded and logged: an agent's layout command always works, the person's typing can vanish |
| O6 | The accept-new window under rows-only | **Decided 2026-12-10 (user): A — removed**; rows always, like Syncthing (research §2.1). User: 「A로하는데 이상한애가 있어서 내가 ok누를 수도 있지 않나? 너무 깊게 생각하는건가? 그냥 넣던지.」 | — |
| O7 | What [Ignore] lasts for | "Ignore", until the daemon restarts, memory only, no list of ignored PCs, at most 256 per run (the next is refused — no eviction, so nothing ignored comes back before a restart) (the same reach as "Deny & don't ask again", O20 decided) — Syncthing's Ignore is the permanent kind (research §2.1, §2.3) | (a) Permanent ignore list with an "Ignored PCs" view and Unignore (Syncthing): survives restarts, new persisted state and a view. (b) "Dismiss": the row returns on the next attempt (Syncthing's Dismiss) — the other PC redials every ≤ 60 s, so it returns within a minute |
| O8 | Client deadline for a PC-tab command | 10 s — the longer of the app's shared 7 s / 10 s command waits (`docs/reference/llm-command-conventions.md` §5, ADR-0369); NN/g's 10 s attention limit agrees (research §5.2) | Shorter (5 s) shows the timeout sooner on a slow disk save |
| O9 | Grace before a dropped shell's question goes to the OS dialog | 5 s (convention unverified — looked in both research reports and ADR-0468; none) | No grace (today): a shell blip moves the question to the OS dialog and back with up to 60 s wait |
| O10 | Tray Close windows / Quit with unapplied PC-connection edits (review hold H-1) | Always one native box naming them, [Discard and continue] [Cancel] — also when the Quit confirmation is off ("Don't ask again", `app.confirmQuit` — `tray/quit.rs`) and for Close windows, which has no box today (ADR-0460 d6; `tray/mod.rs` comment "no box"). Changes: Close windows and an opted-out Quit then ask when (and only when) such edits exist. Convention: KDE checks unsaved settings on window close (`SettingsBase::queryClose` — research §1.2 item 4); for a tray Quit or OS shutdown the research found none (research §1.2 item 4 — convention unverified; looked: that report and the 2026-12-09 survey) | Keep today's behaviour: Close windows and an opted-out Quit discard the edits silently (the `window.unloadAll` doc already says on-screen drafts are lost, as on quit) |
| O11 | `peer.ignore` open to agents (review hold H-2) | Open, each call logged with its caller — it only narrows, like `peer.remove` (ADR-0394 d1) | Human only: an agent cannot hide a knocking PC from the person, but cannot clear noise either |

## 6. Risks

- Without the window (O6) any PC that reaches this one can put a row up at any time — the user's worry 「이상한애가 있어서 내가 ok누를 수도」. Kept properties: a row does nothing by itself; [Add] opens the add dialog, which shows the full grouped ID ("Add it only if it is your PC" stance, ADR-0465 d4) and needs its own [Add], held after it opens; the list is capped at `MAX_KNOCKS` (32, least recent first); [Ignore] removes a nuisance until the daemon restarts. A stranger rotating keys can churn the 32 rows; adding by ID still works.
- The leave guard asks the page on shell-decided paths (bounded 2 s) and holds a popout's OS close request while it asks; a page that never answers keeps its edits and the action is not done, except a second OS close of that window (TRD §4-1).
- "Reset" may read as "restore defaults" to some (research §1.2 item 1).
- The Korean particle rule reads only the last character; a name ending in Latin letters always gets the pair form.
- Removing the incoming machinery and the window deletes tested code (about 30 tests — TRD §7 removal list); the review checks nothing else used it.
