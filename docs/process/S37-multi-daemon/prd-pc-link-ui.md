# S37 PRD — PC-link UI redo, the settings slot and how PCs find each other

- Status: draft 2 · 2026-12-07 · before PRD+TRD review. Draft 2 takes the user's decisions of 2026-12-07 (master switch, three connection methods, no public address lookup, accept-new window, redial, card copy). Spec source: `.claude/explain/2026-11-27-pc-link-ui.html` (the user's approval draft) as changed by those decisions — where they differ, this PRD wins. TRD: `trd-pc-link-ui.md`.
- Parent: `prd.md` / `trd.md` (S37 — daemon↔daemon peer link, built on this branch). This step changes the user-facing side of S37 and the daemon's network behaviour (when the endpoint runs, how PCs are found and dialed, who may connect, deny cooldown).

## 1. What · why

Today everything about other PCs lives in one "PC list" slot (`PeersSlot`) placed by hand, there is no settings screen, the peer endpoint starts as soon as one PC is listed, and it publishes this PC's address to n0's public lookup servers by default. The user approved a redesign:

- A **generic settings slot** opened from a ⚙ button in the tab row, as a popout that docks like any slot; its left tab list is filled per feature. This step fills **PC connection**.
- The PC list slot goes away; everything moves to the PC connection tab.
- **Nothing runs until the user turns it on**: a master switch "PC connection", default off. Three connection methods, each its own toggle, all default off: **same network** (mDNS — find PCs and announce this PC's name, LAN only), **relay** (n0's default relay map or the user's relay URL), **external direct** (ID + ip:port; the receiving side opens the port).
- **No public address lookup**: nothing is published to n0's (or any) pkarr/DNS lookup. A remote PC is dialed by its ID through every relay in this PC's relay map, plus its last known direct addresses.
- **Accepting new PCs is a short, visible window**: 「새 PC 연결 받기」 (Accept new PCs) opens 5 minutes with a countdown. Outside it, unknown PCs are refused at once and only recorded in "PCs that tried to connect". Already-trusted PCs reconnect any time.
- **Adding a PC shows its outcome** in the dialog (connected / the other PC has not added this PC yet / no response).
- **The 10-minute deny cooldown goes**; the request cards use the Android-style Allow / Deny / Deny & don't ask again.
- Approval questions go to the PC connection tab when it is open, otherwise to the OS dialog.
- The agent tree shows other PCs' agents grouped by PC, with a per-slot PC filter.

## 2. Scope / non-goals

In scope: R1–R15 below.

Non-goals:
- Filling the Shortcuts tab, the Right-click menu tab or the App connection section — dimmed "Coming soon" only (T-127 holds app connection; T-131 the command palette).
- Opening a remote agent's chat or terminal from the tree (view only; T-127).
- Any auto-approve option, on a LAN or otherwise.
- Making the redial timing a setting (T-170, settings unification).
- Self-hosted address lookup (pkarr) servers — dropped with public lookup (§5 O13).
- Taskbar flash for a new question (T-126 on this branch).
- Merging S37 into master (see §6).

## 3. Requirements

Settings slot
- R1 — The PC list slot is removed: its content kind, its empty-slot menu entry and LLM fill command, the UI text no longer used and its tests. Nothing it offered is lost — R5–R6 carry every action.
- R2 — A new slot content kind **Settings** holds the open tab. A ⚙ button at the right end of the empty space of every window's tab row opens it as a new popout window; the slot docks into any window like other slots. If a settings slot already exists, ⚙ brings that one forward (window raised, its tab active) instead of opening a second one (§5 O5).
- R3 — The settings slot shows a left tab list built from per-feature registrations (the co-location idea of the slot right-click menu registrations). This step registers PC connection (live), Shortcuts and Right-click menu (dimmed "Coming soon", not selectable).
- R4 — LLM path: one shell bus command opens the settings slot at a given tab (reusing an existing one as in R2), and `layout.setSlotContent` accepts `Settings` with a tab. Unknown tab → an error listing the tab ids. No second surface (ADR-0055 · ADR-0307).

PC connection tab (top to bottom)
- R5 — **Master switch "PC connection"** at the top, default off. A human toggles it directly; an agent may only request it (a card, like a network change). Off = the peer endpoint does not run at all (no listener, no relay, no mDNS); turning it off closes live links at once with a short flush and keeps the trusted list and this PC's ID; turning it on reconnects to the listed PCs by itself. While off, the sections below stay readable and the method toggles stay editable (§5 O14).
- R5a — **Connection methods** under the switch, each a toggle, all default off, each with an always-visible one-line description: **Same network** (find PCs on this LAN and announce this PC's name; LAN only), **Relay** (n0's default relay servers or your own relay URL; both PCs must use the same relay servers), **External direct** (connect by ID + ip:port; the receiving PC must open its port in the firewall).
- R5b — ① **Waiting for you** — shown only when something waits. Two card kinds:
  - Agent request — 「{agent}에서 PC 「{name}」를 추가하도록 허용하시겠습니까?」 (other actions in the same sentence: 네트워크 설정을 변경하도록 / PC 연결을 켜도록 / 새 ID 키를 만들도록 / PC 이름을 바꾸도록 / 새 PC 연결 받기를 열도록), buttons [허용] [거부] [거부 및 다시 묻지 않음]; English "Allow {agent} to add PC “{name}”?" … [Allow] [Deny] [Deny & don't ask again] (Android pattern). The card keeps the full grouped ID and what approving allows below the sentence.
  - Incoming PC (only while the accept-new window is open) — 「「{name}」에서 연결을 요청했습니다. 이 PC를 추가하시겠습니까?」 + the full grouped ID + 「내 PC가 맞는 경우에만 추가하세요」, buttons [추가] [무시]; English "“{name}” asked to connect. Add this PC?" + ID + "Add it only if it is your PC." [Add] [Ignore] (Syncthing ko / KDE Connect). {name} = the name the same network announced for that ID, else the ID end.
  The safety behaviour of today's slot carries over (yes-buttons held 1 s after the layout moves, an answered card kept 3 s, one button width in both languages). The trusted-list and adopt questions are not a third card kind (§5 O15).
- R5c — ② **This PC** — Name (announced on the same network, default = the computer name, editable); ID with [Copy] ("the value to give your other PCs"); the **「새 PC 연결 받기」** button: opens a 5-minute window with a visible countdown, closable early, closed at once after a successful pairing, closed when the PC connection tab closes (§5 O16). Disabled while the master switch is off.
- R5d — ③ **PCs found on this network** — rows: name · ID end · address, [Add] opens R6 prefilled. This PC and trusted PCs are not listed. While Same network is off, one line says so. Below it, **PCs that tried to connect** — unknown PCs refused this run (ID end or announced name, try count, last time), [Add] opens R6 prefilled; no card (Syncthing-style visibility).
- R5e — ④ **Connected PCs** — rows: name and state (Connected · agent count / The other PC has not added this PC yet / Offline / the other existing state words). Expanding shows ID and address with Rename, Edit address, Remove. "+ Add another PC" opens R6 empty; the helper line says a PC on another network is added by pasting its ID (found in that PC's settings under "This PC"), that the other side must add this PC too, and that both need a common connection method.
- R5f — ⑤ **App connection — Coming soon** — dimmed placeholder (T-127).
- R5g — ⑥ **Network** (collapsed, "Advanced") — port (External direct), relay URL (Relay: default or a URL), each with its one-line description, and Apply. Separated below: the destructive "Make a new ID key…" with a confirm dialog whose default button is Cancel. The address-lookup row is gone (R8).

Add-PC dialog
- R6 — Fields: ID, name, optional address (ip:port, used by External direct). Inline format errors: a malformed ID, this PC's own ID. Opened from ③ it is prefilled. After [Add] the dialog stays and shows "Checking the connection…" for at most a bounded wait (§5 O1), then one of: **Connected** (closes by itself), **The other PC has not added this PC yet** (on that PC: press 「새 PC 연결 받기」 and add this PC from the card, or add it from "PCs that tried to connect"), **No response** (check that the other PC is on, has PC connection on with a method in common, and that the ID is right; an address may be needed). In the last two cases the PC stays in ④, and the dialog still turns to Connected if the link comes up while it is open.

Daemon
- R7 — **Endpoint lifecycle**: the endpoint runs while the master switch is on and the identity is ready — whether or not a PC is listed (replaces S37 D7 "only while a trusted PC is registered"; ADR-0392 kept in spirit: nothing runs until the user turns it on). Turning it on makes the identity if there is none.
- R8 — **No public lookup; relay-list dialing**: the endpoint publishes to no address-lookup service. A listed PC is dialed by its ID together with every relay URL of this PC's relay map (Relay on) and its known direct addresses: the user-entered address (External direct on) and the last direct addresses it was reached at (kept across restarts). Limit to state in the UI and docs: two PCs must use the same relay map; a PC on another relay map is reachable only by a direct address.
- R9 — **Same network**: while that method is on, the daemon announces this PC's name on the LAN (mDNS only — never to any server) and keeps a list of nearby Engram PCs (ID, announced name, addresses), excluding this PC and trusted PCs; `peer.list` and the app copy carry it. Names are unauthenticated: the ID end is always shown beside a name; the dialog and the incoming card show the full grouped ID.
- R10 — **Accept-new window**: the daemon holds the window (open, closes-at); `peer.list` shows it. Inside the window an unknown PC's attempt raises an incoming card (R5b); outside it the attempt is refused at once and only recorded in "PCs that tried to connect". Trusted PCs pass any time. Opening the window from an agent is a request (card).
- R11 — **Redial**: backoff 2 s → 60 s cap, forever, hard-coded, with ±20% jitter; a network change (this PC's local addresses change) makes the PCs waiting out a backoff redial at once.
- R12 — **Approval rules**: every trust change still needs a human (no auto-approve, also on a LAN). Closing the OS dialog (X / Esc) = deny, unchanged. The 10-minute refusal after a deny is removed — the next request from that agent is recorded and asked again. The OS dialog uses the agent-request copy of R5b with the three buttons; "Deny & don't ask again" keeps its effect (that agent's gated calls refused until the daemon restarts) and says so in one line. The trusted-list question's "Not now" keeps its own 10-minute hold.
- R13 — **Approval route** (ADR-0410 amended): agent requests and system questions go to the app while it is attached with a settings slot open on the PC connection tab (any window, any layout tab, shown or not); otherwise to the OS dialog. Incoming-PC cards are app only (the window exists only while the tab is open).
- R14 — Agents' help text (`prompts/engram-help.md`) drops the cooldown and the PC list slot, and names the new requests (turn on PC connection, open the accept-new window); it tells the agent to tell the user that a request waits in Settings → PC connection or in a dialog.
- R15 — (separate, last) **Agent tree**: other PCs' agents grouped under their PC (with its state; an offline PC shows its last known list); a per-slot PC filter (multi-select, default all, the last checked PC cannot be unchecked), saved with the layout and settable by the LLM. Remote agents are view only.
- R16 — Every new UI text exists in English (source) and Korean (ADR-0372 · ADR-0373); daemon dialog text stays in the daemon's table (ADR-0406).

## 4. Acceptance criteria

- AC1 — The empty-slot menu has no PC list entry; `layout.setSlotContent --content Peers` is refused as an unknown word; no frontend command `slot.fill.peers` exists.
- AC2 — Clicking ⚙ opens a popout window holding one tab with one settings slot on PC connection; dragging that tab into the main window docks it; ⚙ again with a settings slot open raises that window and opens no second slot.
- AC3 — The tab list shows PC connection, Shortcuts (Coming soon) and Right-click menu (Coming soon); the dimmed entries cannot be selected.
- AC4 — From an agent, `layout.openSettings --tab pc_connection` opens (or brings forward) the settings slot in one call and answers where it is; `--tab nope` is refused with the tab ids. An app restart restores the slot on its tab.
- AC5 — Fresh install: the master switch and all three methods are off, `peer.list` shows the endpoint off, and the daemon opens no UDP socket for the peer link and contacts no relay or lookup server (checked with the OS socket list and a capture).
- AC6 — Turning the switch off with a live link closes it within the short flush; the list and the ID stay; turning it on reconnects without any other action.
- AC7 — An agent's `peer.setNetwork --enabled true` shows an agent-request card with 「…PC 연결을 켜도록 허용하시겠습니까?」 and changes nothing until Allow.
- AC8 — With the endpoint up and Relay on, a network capture shows no pkarr/DNS lookup publish or query to n0; two PCs on different networks with the same relay map link by ID alone.
- AC9 — Two PCs on one LAN with Same network on: each lists the other in ③ with name · ID end · address; renaming in ② changes what the other lists; turning Same network off empties ③ and the PC drops out of the other's ③ within the mDNS expiry.
- AC10 — First pairing: A adds B; B's window is closed → A's dialog shows "has not added this PC yet", B lists A under "PCs that tried to connect" with no card. B presses 「새 PC 연결 받기」 (countdown visible) and A tries again → B shows the incoming card with the full grouped ID → [추가] → both ④ show Connected, B's window closes at once, and A's dialog (if still open) turns to Connected.
- AC11 — The accept-new window closes by itself at 0:00 and on [Close]; after that a new unknown PC raises no card.
- AC12 — Adding an ID no PC answers shows "No response" after the bounded wait; the PC stays in ④. A malformed ID or this PC's own ID shows the inline error and sends nothing.
- AC13 — With a link up, changing this PC's network (Wi-Fi off/on) makes the waiting PCs redial at once rather than after their backoff.
- AC14 — Denying a request (button, X or Esc) and having the agent ask again records a new request and shows it again (OS dialog subject to its rate, §5 O4); "Deny & don't ask again" refuses that agent's next request with the "until the daemon restarts" message.
- AC15 — Card and OS dialog read 「{agent}에서 …허용하시겠습니까?」 with [허용] [거부] [거부 및 다시 묻지 않음] in Korean and the Allow / Deny / Deny & don't ask again equivalents in English.
- AC16 — "Make a new ID key…" opens a confirm dialog whose focused default is Cancel; Enter cancels.
- AC17 — Every method row and ⑥ row shows its description without expansion; ⑤ is dimmed and inert.
- AC18 — Every new string switches with `ui.language` without reload.
- AC19 — (R15) A tree slot lists "This PC" and each connected PC as groups; its PC filter defaults to all, refuses to uncheck the last PC, survives an app restart, and `layout.setSlotContent` can set it.

## 5. Open decisions (main defaults; the user decides at report)

Decided by the user 2026-12-07 (no longer open): the master switch (replaces the old O2), the three methods and their defaults, no public lookup (old O3 widened), the accept-new window (5 min), redial, the card copy.

- O1 — **Bounded wait of the add-PC check**: 10 s. Convention not yet checked — to check before coding (CLAUDE.md "conventions first").
- O4 — **OS dialog rate after a deny**: `DIALOG_RATE` (one new OS dialog per request kind per minute) stays as the spam backstop now the cooldown is gone, so "asks again at once" can be up to a minute later in the OS dialog (the app shows it at once). Main default.
- O5 — **One settings slot**: ⚙ and the LLM command reuse an existing settings slot (VS Code's settings editor is single-instance — named from memory, not re-checked). Main default.
- O6 — **This PC's name** is a network setting (`lan_name`, absent = computer name) behind `peer.setNetwork` — an agent's change is a request. Main default.
- O8 — **Remove** keeps today's two-click confirm; only "Make a new ID key…" gets the confirm dialog. Main default.
- O9 — **Agent count** on connected-PC rows: the app copy gains a count per PC (agent rows stay out of the push). Main default.
- O10 — **Old `peers` slots** in dev state files load as unknown content (kept, warned — ADR-0060's path); no alias. Main default.
- O11 — **Coming-soon tab entries** are not selectable and not accepted by the LLM command. Main default.
- O13 — **Address lookup setting removed entirely**, including a self-hosted pkarr URL (the user's "no public lookup" read as "no lookup service"). A stored lookup value is ignored. Alternative: keep only a user-run lookup URL. Ask user.
- O14 — **While the switch is off** the tab stays fully readable and every setting editable; only ③, the accept-new button and live states are empty or disabled. Alternative: grey the whole tab. Main default.
- O15 — **Trusted-list and adopt questions** (system questions in today's code) are neither of the two card kinds. Default: shown as a state line in ② This PC with their own buttons (Accept the list / Not now / Not this run; Adopt / Start fresh), routed like agent requests (OS dialog when the tab is closed). Alternative: a third card kind in ①. Ask user.
- O16 — **Accept-new window and the tab**: the window closes when the PC connection tab closes (it is an attended mode; incoming cards have nowhere else to show). Alternative: keep it open and show incoming PCs in the OS dialog. Main default.
- O17 — **Incoming attempt inside the window** is still refused at the connection; the card records it, and [추가] adds the PC so this PC dials it back (the accept gate runs before any stream, so a held connection would need a new hold queue). Main default.
- O18 — **Last direct addresses** are kept in a separate small unsigned file beside the trusted list (not trust data — a wrong address only fails a dial, the key is checked by QUIC), and tried when Same network or External direct is on. Alternative: memory only (lost on restart). Main default.
- O19 — **Relay toggle off keeps the chosen relay URL**; External direct off keeps the port and the per-PC addresses (they are just not used). Main default.

## 6. Risks

- **Integration base** — written on `v0.5.0/feat/multi-daemon` (S37), not merged to master (master is at S54). Tracking IDs used on this branch (T-126 … T-131) collide with other items on master (checked: T-126, T-129, T-130). Renumbering and the merge block integration but are outside this step.
- **Defaults all off** — dev users of this branch lose their links after the upgrade until they turn PC connection and a method on (S37 never shipped, so no released user is affected).
- **Same relay map** — a PC on n0's map and one on a private relay cannot meet without a direct address; the UI says so (R5a).
- **Corporate LANs** often block multicast — ③ may stay empty; ID + relay or direct stays the path.
- **Spoofed names** — any LAN host can announce any name and an ID with a matching end; the full grouped ID and 「내 PC가 맞는 경우에만 추가하세요」 are the guard.
- **S25 overlap** — R15 collides with the tree refactor on `v0.5.0/feat/library-screen`; last unit, starts after S25's screen stage merges.
- **T-130** (no row cap on another PC's directory copy) — R15 pushes agent rows to the app; R15 waits for T-130's decision or carries its own cap.
