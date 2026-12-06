# S37 PRD — PC-link UI redo and the settings slot

- Status: draft 1 · 2026-12-06 · before PRD+TRD review. Spec source: `.claude/explain/2026-11-27-pc-link-ui.html` (the user's final-approval draft; every screen and copy in it is decided unless §5 lists it). TRD: `trd-pc-link-ui.md`.
- Parent: `prd.md` / `trd.md` (S37 — daemon↔daemon peer link, built on this branch). This step changes the user-facing side of S37 and two daemon behaviours (deny cooldown, same-network discovery).

## 1. What · why

Today everything about other PCs lives in one "PC list" slot (`PeersSlot`) that the user has to place by hand from the empty-slot menu, and there is no settings screen at all (settings are reachable only through files and LLM commands). The user reviewed a redesign and approved it:

- A **generic settings slot** opened from a ⚙ button in the tab row, as a popout window that docks like any slot. Its left tab list is filled by registration, feature by feature; this step fills only **PC connection**.
- The PC list slot goes away; all of it moves to the PC connection tab, reorganised top to bottom (waiting requests → this PC → PCs found on this network → connected PCs → app connection (coming soon) → network).
- **Same-network discovery**: PCs on the same LAN show up by name, so the first pairing no longer needs an ID copied by hand. This PC announces a user-chosen name (default = computer name).
- **Adding a PC shows its outcome** in the dialog (connected / the other PC has not added this PC yet / no response) instead of closing at once.
- **The 10-minute deny cooldown goes**: a deny (or closing the dialog) denies that request only; asking again shows the question again. The third button becomes "Deny and don't ask again" (until the daemon restarts).
- Approval questions go to the PC connection tab when it is open, otherwise to the OS dialog (was: the PC list slot).
- The agent tree shows other PCs' agents grouped by PC, with a per-slot PC filter.

## 2. Scope / non-goals

In scope: R1–R13 below.

Non-goals:
- Filling the Shortcuts tab, the Right-click menu tab or the App connection section — they show as dimmed "Coming soon" only (T-127 holds app connection; T-131 the command palette).
- Opening a remote agent's chat or terminal from the tree (view only; T-127).
- Any auto-approve option, on a LAN or otherwise.
- A settings screen for the shell settings keys (`settings.*`) — the slot is ready for such tabs; none is added now.
- Taskbar flash for a new question (T-126 on this branch).
- Merging S37 into master (see §6).

## 3. Requirements

Settings slot
- R1 — The PC list slot is removed: its content kind, its empty-slot menu entry and LLM fill command, the UI text no longer used and its tests. Nothing it offered is lost — R5–R6 carry every action.
- R2 — A new slot content kind **Settings** holds the open tab. A ⚙ button at the right end of the empty space of every window's tab row opens it as a new popout window; the slot docks into any window like other slots. If a settings slot already exists, ⚙ brings that one forward (its window raised, its tab active) instead of opening a second one (§5 O5).
- R3 — The settings slot shows a left tab list built from per-feature registrations (the same co-location idea as the slot right-click menu registrations). This step registers: PC connection (live), Shortcuts and Right-click menu (dimmed "Coming soon", not selectable).
- R4 — LLM path: one shell bus command opens the settings slot at a given tab (reusing an existing settings slot as in R2), and `layout.setSlotContent` accepts `Settings` with a tab. Unknown tab → an error that lists the tab ids. `layout.get` rows name the kind. No second surface (ADR-0055 · ADR-0307).

PC connection tab (HTML §2; sections in this order)
- R5 — ① **Waiting for you** — shown only when something waits: agents' trust requests (Approve / Deny / Deny and don't ask again), PCs that tried to connect (name if known from the same network, else the ID end; try count; [Add] opens R6 prefilled, [Ignore] drops it from the list until it tries again), and system questions (accept list, adopt). Questions route here while this tab is open (R9). The safety behaviour of today's slot carries over (yes-buttons held 1 s after the layout moves, answered card kept 3 s, one button width in both languages).
- R5a — ② **This PC** — Name: the name shown to PCs on the same network, default = the computer name, editable; ID with [Copy] and the line "the value to give your other PCs".
- R5b — ③ **PCs found on this network** — each row: name · ID end · address, [Add] opens R6 prefilled with ID and name. Already-connected PCs and this PC are not listed. When same-network discovery is off, one line says so (§5 O12).
- R5c — ④ **Connected PCs** — each row: name and state (Connected · agent count / The other PC has not added this PC yet / Offline / the other existing state words). Expanding a row shows ID and address with Rename, Edit address, Remove. "+ Add another PC" opens R6 empty; the helper line says a PC on another network is added by pasting its ID, found in that PC's settings under "This PC", and that the other side must add this PC too.
- R5d — ⑤ **App connection — Coming soon** — dimmed placeholder only (T-127).
- R5e — ⑥ **Network** (collapsed, "Advanced") — port, relay server, address lookup, "Find PCs on this network" toggle, each with an always-visible one-line description (HTML text; no "learn more" links), and Apply. Separated below: the destructive "Make a new ID key…" with a confirm dialog whose default button is Cancel.

Add-PC dialog (HTML §3)
- R6 — Fields: ID, name, optional address (ip:port). Inline format errors under the field: a malformed ID, this PC's own ID. Opened from ③ or ① it is prefilled. After [Add] the dialog stays and shows "Checking the connection…" for at most a bounded wait (§5 O1), then one of: **Connected** (the dialog closes by itself), **The other PC has not added this PC yet** (with where to do it there), **No response** (check that the other PC is on and the ID is right; an address may be needed). In the last two cases the PC stays in ④.

Daemon
- R7 — **Same-network discovery**: while the "Find PCs on this network" setting is on, the daemon announces this PC's name on the LAN and keeps a list of nearby Engram PCs (ID, announced name, addresses), excluding this PC and PCs already on the trusted list; `peer.list` (and the app's copy) carries it. Names are unauthenticated: the app always shows the ID end beside a name, and the add dialog shows the full grouped ID. The name goes to the LAN only — never to the relay or address-lookup servers (§5 O3). Turning the setting off stops both the announcement and the list.
- R8 — **Approval rules**: every trust change still needs a human (no auto-approve, also on a LAN). Closing the OS dialog (X / Esc) = deny, unchanged. The 10-minute refusal after a deny is removed — the next request from that agent is recorded and asked again. The third choice reads "Deny and don't ask again" (Korean 「거절하고 다시 묻지 않기」) with the helper "until the daemon restarts"; its effect is unchanged (that agent's gated calls refused until the daemon restarts). The trusted-list question's "Not now" keeps its own 10-minute hold.
- R9 — **Approval route** (ADR-0410 amended): questions go to the app while it is attached with a settings slot whose open tab is PC connection (any window, any layout tab, shown or not); otherwise the OS dialog.
- R10 — Agents' help text (`prompts/engram-help.md`) stops mentioning the cooldown and the PC list slot; it tells the agent to tell the user that a request waits in Settings → PC connection or in a dialog.
- R11 — (separate, last) **Agent tree**: other PCs' agents appear grouped under their PC (with its state; an offline PC shows its last known list); each tree slot has a PC filter (multi-select, default all, the last checked PC cannot be unchecked), saved with the layout in the slot content and settable by the LLM. Remote agents are view only.
- R12 — Every new UI text exists in English (source) and Korean; shell-made text goes in the shell table (ADR-0372 · ADR-0373); daemon dialog text stays in the daemon's table (ADR-0406).
- R13 — (from §5 O2, pending the user) While no PC is on the trusted list, the peer endpoint also runs while the PC connection tab is open, so a fresh PC can be seen on the LAN and can receive the other PC's first connection attempt.

## 4. Acceptance criteria

- AC1 — The empty-slot menu has no PC list entry; `layout.setSlotContent --content Peers` is refused as an unknown word; no frontend command `slot.fill.peers` exists.
- AC2 — Clicking ⚙ in the tab row opens a popout window holding one tab with one settings slot on PC connection; dragging that tab into the main window docks it; clicking ⚙ again with a settings slot open raises that window and opens no second slot.
- AC3 — The tab list shows PC connection, Shortcuts (Coming soon) and Right-click menu (Coming soon); the two dimmed entries cannot be selected.
- AC4 — From an agent, `layout.openSettings --tab pc_connection` opens (or brings forward) the settings slot in one call and answers where it is; `--tab nope` is refused with the list of tab ids. Closing and reopening the app restores the settings slot on its tab.
- AC5 — With an agent's pending `peer.add` request and the PC connection tab open, ① shows the card and no OS dialog appears; closing the settings slot moves the open question to the OS dialog.
- AC6 — ② shows the computer name by default; renaming it there changes what a second PC on the same LAN lists in ③ (two-PC check).
- AC7 — Two PCs on one LAN with discovery on: each lists the other in ③ with name · ID end · address; after one adds the other, it leaves the adder's ③; turning discovery off on one PC empties its ③ and it disappears from the other PC's ③ within the expiry time.
- AC8 — First pairing on one LAN as in HTML §6: A adds B from ③ → the dialog shows "The other PC has not added this PC yet" and B is in A's ④; B's ① shows "PC that tried to connect: A" → [Add] → B's dialog shows Connected and closes; both ④ show Connected.
- AC9 — Adding an ID no PC answers to shows "No response" after the bounded wait; the PC stays in ④. A malformed ID or this PC's own ID shows the inline error and sends nothing.
- AC10 — Denying a request (button, X or Esc) and having the agent ask again records a new request and shows the question again (subject to the OS dialog rate, §5 O4); "Deny and don't ask again" refuses that agent's next request with the "until the daemon restarts" message.
- AC11 — The OS dialog's third button reads "Deny and don't ask again" / 「거절하고 다시 묻지 않기」 and the dialog says it lasts until the daemon restarts.
- AC12 — "Make a new ID key…" opens a confirm dialog whose focused default is Cancel; Enter cancels.
- AC13 — ⑥ shows every description line without any expansion; ⑤ is dimmed and inert.
- AC14 — Every new string switches with `ui.language` (English ↔ Korean) without reload.
- AC15 — (U5) A tree slot lists "This PC" and each connected PC as groups; its PC filter defaults to all, refuses to uncheck the last PC, survives an app restart, and `layout.setSlotContent` can set it.

## 5. Open decisions (main defaults; the user decides at report)

- O1 — **Bounded wait of the add-PC check**: 10 s (HTML §7). Convention not yet checked in this draft — to check before coding (CLAUDE.md "conventions first"). Shorter misreads a slow relay path as no response; longer keeps the user waiting on a wrong ID.
- O2 — **Endpoint while no PC is listed** — ★conflicts with S37 D7 / R13 and ADR-0392★ ("with no trusted PC registered nothing runs and nothing is contacted"). Without a change, a fresh PC neither announces itself nor receives the first connection attempt, so ③ is empty on a fresh install and the HTML §6 first-pairing flow (B sees "PC that tried to connect: A") does not happen. Options: (a) **default** — "pairing mode": the endpoint also runs while the PC connection tab is open and this PC has an identity, with the configured network settings (helper servers included), and stops when the tab closes and no PC is listed; users who never open the tab still contact nothing. (b) Run only mDNS (no endpoint) while unpaired — ③ works, but B still cannot receive A's attempt, so ① never shows A and the first pairing needs IDs typed on both sides. (c) Keep D7 — ③ appears only after the first manual pairing. Ask user.
- O3 — **How the name reaches the LAN** — the brief names iroh's endpoint user data (`user_data_for_address_lookup`), but iroh publishes endpoint user data to **every** address-lookup service, including n0's public DNS (pkarr) when address lookup is "default" — the name would be resolvable by anyone who knows the ID, against the HTML copy ("tells this PC's name to the same network"). Default: the transport adapter injects the name into what it publishes **on mDNS only** (a wrapper around the mDNS lookup), and Engram uses its own mDNS service name so other iroh apps on the LAN are not listed. Alternative: endpoint user data as briefed (simpler; name public via n0 DNS). Ask user.
- O4 — **OS dialog rate after a deny**: the per-kind limit of one new dialog per minute (`DIALOG_RATE`) stays as the spam backstop now that the cooldown is gone, so "asks again at once" can mean up to a minute later in the OS dialog (the app tab shows it at once). Alternative: drop the rate too (an agent loop can then pop a dialog per request). Main default.
- O5 — **One settings slot**: ⚙ and the LLM command reuse an existing settings slot (VS Code's settings editor is single-instance — named from memory, not re-checked). Alternative: always open a new one. Main default.
- O6 — **This PC's name** is a network setting (`lan_name`, absent = computer name) set through `peer.setNetwork`, so an agent's change is a request a human approves, like every other network change. Alternative: a free setting agents may change. Main default.
- O7 — **[Ignore] on a PC that tried to connect** is a daemon command (human only) that drops it from the knock list until it knocks again — LLM-reachable for reading, consistent across windows. Alternative: hide it in the app only. Main default.
- O8 — **Remove** keeps today's two-click confirm; only "Make a new ID key…" gets the confirm dialog (HTML §2 ⑥). Main default.
- O9 — **Connected-PC row shows an agent count** (HTML "에이전트 4"): the app copy of the peer state gains a count per PC (agent rows stay out of the push). Main default.
- O10 — **Old `peers` slots** in dev state files load as unknown content (kept, warned — ADR-0060's path); no alias to Settings. No release ever wrote `peers` (S37 is unmerged). Main default.
- O11 — **Coming-soon entries are not selectable** and not accepted by the LLM command. Main default.
- O12 — **③ while discovery is off** shows one line "Same-network discovery is off — turn it on under Network" instead of hiding the section. Main default.

## 6. Risks

- **Integration base** — this step is written on `v0.5.0/feat/multi-daemon` (S37), which is not merged to master (master is at S54). Tracking IDs used on this branch (T-126 … T-131) collide with different items on master (checked: T-126, T-129, T-130 exist on master with other meanings). Renumbering and the merge are outside this step but block integration.
- **Corporate LANs** often block multicast — ③ may stay empty there (HTML §7); manual add by ID stays the path.
- **Spoofed names** — any LAN host can announce any name and an ID whose last characters match; the full grouped ID in the dialog and the existing "check every group" hint are the guard.
- **S25 overlap** — the agent tree work (R11) collides with the tree refactor on `v0.5.0/feat/library-screen`; it is the last unit and starts only after S25's screen stage is merged.
- **T-130** (no row cap on another PC's directory copy) — R11 pushes agent rows to the app; an unbounded copy can grow one push past the shell's 16 MiB message cap. R11 waits for T-130's decision or carries its own cap.
