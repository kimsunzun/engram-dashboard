# S37 PRD — PC-link UI redo, the settings slot and how PCs find each other

- Status: draft 3.1 · 2026-12-07 · before PRD+TRD review. Draft 3 takes the user's decisions made after draft 2 (approval route, agent card copy, an address-lookup toggle, the screen and the add-PC dialog after the convention audit, the redial cap confirmed) and re-reads the code after the master merge (`868140c3` · `f220a803`, master `f58937fa`). Spec source: `.claude/explain/2026-11-27-pc-link-ui.html` (the user's approved screen) — where it and this PRD differ, this PRD wins. TRD: `trd-pc-link-ui.md`.
- Parent: `prd.md` / `trd.md` (S37 — daemon↔daemon peer link, built on this branch). This step changes the user-facing side of S37 and the daemon's network behaviour (when the endpoint runs, how PCs are found and dialed, who may connect, deny cooldown, where questions are asked).

## 1. What · why

Today everything about other PCs lives in one "PC list" slot (`PeersSlot`) placed by hand, there is no settings screen, the peer endpoint starts as soon as one PC is listed, it publishes this PC's address to n0's public lookup servers by default, and approval questions reach the app only while a PC list slot is open. The user approved a redesign:

- A **generic settings slot** opened from a ⚙ button in the tab row, as a popout that docks like any slot; its left tab list is filled per feature. This step fills **PC connection** (「PC 연결」).
- The PC list slot goes away; everything moves to the PC connection tab.
- **Nothing runs until the user turns it on**: a master switch 「다른 PC와 연결」 (Connect with other PCs), default off. Four connection methods, each its own toggle, all default off: **same network** (mDNS — find PCs and announce this PC's name, LAN only), **relay server** (n0's default relay map or the user's relay URL), **external direct** (ID + ip:port; the receiving side opens the port), **address lookup server** (publish this PC's ID and IP to n0's lookup or the user's own lookup URL — user: 「이것도 온오프」).
- **No address lookup unless that toggle is on**: with it off nothing is published to any pkarr/DNS lookup. A remote PC is dialed by its ID through every relay in this PC's relay map, plus its last known direct addresses.
- **Accepting new PCs is a short, visible window**: 「새 PC 연결 허용」 (Allow new PCs) opens 5 minutes with a countdown. Outside it, unknown PCs are refused at once and only recorded in "PCs that tried to connect". Already-trusted PCs reconnect any time.
- **Adding a PC shows its progress** in the dialog (connecting → closes when connected or when the request is pending on the other PC; stays with an inline error on no response).
- **The 10-minute deny cooldown goes**; requests use the Android-style Allow / Deny / Deny & don't ask again.
- **Approval questions**: app running → an in-app popup; app not running → the OS (Windows) dialog (user: 「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」). This replaces "the PC list slot / PC connection tab is open" as the route.
- The agent tree shows other PCs' agents grouped by PC, with a per-slot PC filter.

## 2. Scope / non-goals

In scope: R1–R16 below.

Non-goals:
- Filling the Shortcuts tab, the Right-click menu tab or the App connection section — dimmed 「준비 중」 (Coming soon) only (T-183 holds app connection; T-187 the command palette).
- A settings UI for the shell's existing `settings.*` keys (theme, UI language, daemon start on launch) — they stay LLM-only in this step (ADR-0372, ADR-0167 decision 5); a later tab is T-170's.
- Opening a remote agent's chat or terminal from the tree (view only; T-183).
- Any auto-approve option, on a LAN or otherwise.
- Making the redial timing a setting (T-170, settings unification).
- Running a lookup server of our own (the toggle uses n0's or a URL the user runs).
- An unblock UI for "Deny & don't ask again" (§5 O20).
- Taskbar flash or restoring the window for a new question (T-182 on this branch).
- Merging S37 into master (see §6).

## 3. Requirements

Settings slot
- R1 — The PC list slot is removed: its content kind, its empty-slot menu entry and LLM fill command, the UI text no longer used and its tests. Nothing it offered is lost — R5–R6a carry every action.
- R2 — A new slot content kind **Settings** holds the open tab. A ⚙ button at the right end of the empty space of every window's tab row opens it as a new popout window; the slot docks into any window like other slots. If a settings slot already exists, ⚙ brings that one forward (window raised, its tab active) instead of opening a second one (§5 O5).
- R3 — The settings slot shows a left tab list built from per-feature registrations (the co-location idea of the slot right-click menu registrations). This step registers PC connection (live), Shortcuts and Right-click menu (dimmed 「준비 중」, not selectable).
- R4 — LLM path: one shell bus command `settings.open` opens the settings slot at a given tab (reusing an existing one as in R2), and `layout.setSlotContent` accepts `Settings` with a tab. Unknown tab → an error listing the tab ids. With no UI open (tray-only launch) it is refused and names `window.showAll` (ADR-0447). No second surface (ADR-0055 · ADR-0307).

PC connection tab (top to bottom, as the approved screen)
- R5 — **Master switch 「다른 PC와 연결」** at the top, default off, with the line 「내 다른 PC와 우편과 에이전트 목록을 주고받습니다」. A human toggles it directly; an agent may only request it (a card, like a network change). Off = the peer endpoint does not run at all (no listener, no relay, no mDNS, no lookup); on with every method off runs nothing either (R7); turning it off closes live links at once with a short flush and keeps the trusted list and this PC's ID; turning it on reconnects to the listed PCs by itself. While off, the sections below stay readable and the method toggles stay editable (§5 O14).
- R5a — **① 「확인이 필요한 요청」** (Requests to confirm) — shown only when something waits. The same questions as the in-app popup (R13), answerable in either place. Two card kinds:
  - Agent request — 「에이전트 「builder」에서 PC 「회사PC」를 추가하도록 허용하시겠습니까?」 (other actions in the same sentence: 네트워크 설정을 변경하도록 / 다른 PC와 연결을 켜도록 / 새 ID 키를 만들도록 / PC 이름을 바꾸도록 / 새 PC 연결을 허용하도록), buttons [허용] [거부] [거부 및 다시 묻지 않음]; English "Allow agent “{agent}” to add PC “{name}”?" … [Allow] [Deny] [Deny & don't ask again] (Android pattern). The full grouped ID and what approving allows stay below the sentence.
  - Incoming PC (only while the accept-new window is open) — 「「{name}」에서 연결을 요청했습니다. 이 PC를 추가하시겠습니까?」 + the full grouped ID + 「상대 PC 설정의 「현재 PC」 ID와 같은지 확인하세요. 내 PC가 맞는 경우에만 추가하세요.」, buttons [추가] [무시]; English "“{name}” asked to connect. Add this PC?" … [Add] [Ignore] (Syncthing ko / KDE Connect). {name} = the name the same network announced for that ID, else the ID end.
  Incoming cards: at most 3 at once (an attempt beyond that stays a row under "PCs that tried to connect"); every incoming card is withdrawn when the window closes for any reason, and an answer to a withdrawn card changes nothing; [무시] keeps that ID from raising another card for the rest of that window (its row stays). [추가] answers the card itself, so a late press after withdrawal adds nothing.
  The safety behaviour of today's slot carries over (yes-buttons held 1 s after the layout moves, an answered card kept 3 s, one button width in both languages).
- R5b — **② 현재 PC** (This PC) — 이름 (announced on the same network, default = the computer name, editable) with the hint 「다른 PC에 「{name}」로 표시됩니다」; the full ID with [복사]. System questions about the peer state (the trusted list changed outside Engram or damaged; adopt this account's identity) show here as a warning line with their own buttons (Claude-decided).
- R5c — **③ 다른 PC** (Other PCs) — header buttons 「새 PC 연결 허용」 and 「다른 PC 추가」. 「새 PC 연결 허용」 opens a 5-minute window; while open the line 「다른 PC의 연결 요청 받는 중 (4:32)」 counts down with [허용 중지]; it also closes at 0:00 and at once after a successful pairing (§5 O16). Disabled while the master switch is off. Rows: name and one state — 「연결됨」 / 「연결 요청됨 · 상대 수락 대기」 (the other PC answered but has not added this PC; it lists this PC as an incoming card or under "PCs that tried to connect", where adding it is the acceptance) / 「연결 끊김」 (· 「최근 연결: 2시간 전」 when known) / the other existing state words; no agent count. One row action [편집] opens the edit dialog (R6a). 「다른 PC 추가」 opens the add dialog (R6) empty.
- R5d — **④ 근처 PC** (PCs nearby) — rows: name · ID end · address, [추가] opens R6 prefilled. This PC and trusted PCs are not listed. While Same network is off, one line says so. Below it, **PCs that tried to connect** — unknown PCs refused this run (ID end or announced name, try count, last time), [추가] opens R6 prefilled; no card (Syncthing-style visibility).
- R5e — **⑤ 연결 방법** (Connection methods) — four toggles, each with its always-visible one-line description and its value in the row:
  - 같은 네트워크 — 「같은 공유기 안의 PC를 찾고, 이 PC 이름을 같은 네트워크에 알립니다. 서버를 거치지 않습니다.」
  - 릴레이 서버 [기본 (n0) | URL] — 「공유기가 있어도 어디서나 ID만으로 연결합니다. 릴레이 운영자는 ID와 IP를 알지만 내용은 못 봅니다. 직접 띄운 서버 주소로 바꿀 수 있습니다.」
  - 외부 직접 연결 [포트 47120] — 「서버 없이 IP:포트로 바로 연결합니다. 받는 PC의 공유기에서 이 포트를 열어야 합니다.」
  - 주소 조회 서버 [기본 (n0) | URL] — 「켜면 이 PC의 ID와 IP를 조회 서버에 등록합니다. 상대가 다른 릴레이를 쓸 때도 찾을 수 있게 됩니다.」
- R5f — **⑥ 앱 연결 — 준비 중** — dimmed placeholder (T-183).
- R5g — At the bottom, separated: the destructive 「새 ID 키 만들기…」 with 「ID가 바뀌어 모든 PC와 다시 연결해야 합니다.」 and a confirm dialog whose default button is Cancel.

Add-PC and edit dialogs
- R6 — **Add dialog** 「다른 PC 추가」. Fields: **ID** (editable even when prefilled from ④), with the hint 「상대 PC의 설정 › PC 연결 › 현재 PC에서 ID를 복사해 붙여 넣으세요」; **이름** (this PC's label for it; default = the name it announced on the same network); **주소** (ip:port) only while External direct is on. Inline errors: a malformed ID, this PC's own ID, 「이미 추가된 PC입니다」. [추가] → the fields turn read-only and the button reads 「◐ 연결하는 중…」; [취소] aborts and removes only the entry this dialog added (not one re-added meanwhile from elsewhere) (Carbon / Home Assistant / Primer). Connected **or** request pending on the other PC → the dialog closes and the row shows the state (Syncthing / KDE Connect / Android). No response within the bounded wait (§5 O1) → the dialog stays with the inline error 「응답이 없습니다. 상대 PC가 켜져 있는지, ID가 맞는지 확인하세요.」 and [닫기] [다시 시도]. Every other dismiss button reads 「닫기」; only the connecting state's is 「취소」 (user rule).
- R6a — **Edit dialog** 「「{name}」 편집」 — ID (read-only), 이름, 주소 (only while External direct is on); [제거] at the bottom left, [닫기] [저장] at the right. [제거] asks 「「{name}」를 제거하시겠습니까?」 [취소] [제거].

Daemon
- R7 — **Endpoint lifecycle**: the endpoint runs while the master switch is on, at least one method is on, and the identity is ready — whether or not a PC is listed (replaces S37 D7 "only while a trusted PC is registered"; ADR-0392 kept in spirit: nothing runs until the user turns it on). Turning it on makes the identity if there is none (so does any network edit while it is off — §5 O14). The listen port is fixed (`port`, default 47120) only while External direct is on; otherwise the endpoint binds a random port.
- R8 — **Lookup only by the toggle; relay-list dialing**: with Address lookup server off, the endpoint publishes to and queries no lookup service. With it on, it publishes this PC's ID and addresses to, and resolves other PCs through, n0's lookup or the user's lookup URL — never the PC name (that stays on mDNS). A listed PC is dialed by its ID together with every relay URL of this PC's relay map (Relay on) and its known direct addresses: the user-entered address (External direct on) and the last direct addresses it was reached at (kept across restarts). Limit to state in the UI and docs: with lookup off, two PCs must use the same relay map; a PC on another relay map is reachable only by a direct address or with lookup on.
- R9 — **Same network**: while that method is on, the daemon announces this PC's name on the LAN (mDNS only — never to any server) and keeps a list of nearby Engram PCs (ID, announced name, addresses), excluding this PC and trusted PCs; `peer.list` and the app copy carry it. This PC's announced name is never empty (`lan_name`, else the computer name, else the ID end). Names are unauthenticated: the ID end is always shown beside a name; the dialog and the incoming card show the full grouped ID.
- R10 — **Accept-new window**: the daemon holds the window (open, closes-at); `peer.list` shows it. Inside the window an unknown PC's attempt raises an incoming card (R5a); outside it the attempt is refused at once and only recorded in "PCs that tried to connect". Trusted PCs pass any time. Opening the window from an agent is a request (card).
- R11 — **Redial**: backoff 2 s → 60 s cap, forever, hard-coded, with ±20% jitter (cap confirmed by the user after a 10-source survey: daemons use 30–128 s); a network change (this PC's local addresses change) makes the PCs waiting out a backoff redial at once.
- R12 — **Approval rules**: every trust change still needs a human (no auto-approve, also on a LAN). Closing a question (✕ / Esc, in the OS dialog or the in-app popup) = deny. The 10-minute refusal after a deny is removed — the next request from that agent is recorded and asked again. The in-app popup is paced like the OS dialog — one new popup per request kind per `DIALOG_RATE` (60 s), the rest wait their turn — while ① lists every request at once (ADR-0394 rejected a per-agent cooldown alone because `agent.new` evades it; the per-kind rate is the backstop on both routes). The OS dialog and the in-app popup use the agent-request copy of R5a with the three buttons (dialog title 「Engram — 승인 필요」); "Deny & don't ask again" keeps its effect (that agent's gated calls refused until the daemon restarts — no unblock UI) and says so in one line. The trusted-list question's "Not now" keeps its own 10-minute hold.
- R13 — **Approval route** (ADR-0410 amended): while the app is running with its UI (any window — shown, minimized or hidden to the tray, ADR-0410 / T-185), agent requests and system questions show as an **in-app popup** and in ① of any open PC connection tab; otherwise the **OS dialog**. Where no OS dialog can show (headless Linux, no desktop; non-Windows until T-174 / T-175 build theirs) a question waits until it expires; answering it later from a remote app is T-183. Incoming-PC cards stay in the app only (§5 O17a). The tray-only launch (app running, no UI) is §5 O22.
- R14 — Agents' help text (`prompts/engram-help.md`) drops the cooldown and the PC list slot, names the new requests (turn on 「다른 PC와 연결」, allow new PCs) and the new commands `settings.open` and `peer.redial`, and tells the agent to tell the user that a request waits in the Engram app or a dialog.
- R15 — (separate, last) **Agent tree**: other PCs' agents grouped under their PC (with its state; an offline PC shows its last known list); a per-slot PC filter (multi-select, default all, the last checked PC cannot be unchecked), saved with the layout and settable by the LLM. Remote agents are view only.
- R16 — Every new UI text exists in English (source) and Korean (ADR-0372 · ADR-0373); daemon dialog text stays in the daemon's table (ADR-0406).

## 4. Acceptance criteria

- AC1 — The empty-slot menu has no PC list entry; `layout.setSlotContent --content Peers` is refused as an unknown word; no frontend command `slot.fill.peers` exists.
- AC2 — Clicking ⚙ opens a popout window holding one tab with one settings slot on PC connection; dragging that tab into the main window docks it; ⚙ again with a settings slot open raises that window and opens no second slot.
- AC3 — The tab list shows PC connection, Shortcuts (준비 중) and Right-click menu (준비 중); the dimmed entries cannot be selected.
- AC4 — From an agent, `settings.open --tab pc_connection` opens (or brings forward) the settings slot in one call and answers where it is; `--tab nope` is refused with the tab ids; with no UI open it is refused naming `window.showAll`. An app restart restores the slot on its tab.
- AC5 — Fresh install: the master switch and all four methods are off, `peer.list` shows the endpoint off, and the daemon opens no UDP socket for the peer link and contacts no relay or lookup server (checked with the OS socket list and a capture).
- AC6 — Turning the switch off with a live link closes it within the short flush; the list and the ID stay; turning it on reconnects without any other action.
- AC7 — An agent's `peer.setNetwork --enabled true` shows an agent-request card and popup 「에이전트 「…」에서 다른 PC와 연결을 켜도록 허용하시겠습니까?」 and changes nothing until Allow.
- AC8 — With the endpoint up, Relay on and lookup off, a network capture shows no pkarr/DNS lookup publish or query; two PCs on different networks with the same relay map link by ID alone. With lookup on, this PC's record is published to the chosen server and carries no PC name.
- AC9 — Two PCs on one LAN with Same network on: each lists the other in ④ with name · ID end · address; renaming in ② changes what the other lists; turning Same network off empties ④ and the PC drops out of the other's ④ within the mDNS expiry.
- AC10 — First pairing: A adds B while B's accept window is closed → A's dialog closes and A's row reads 「연결 요청됨 · 상대 수락 대기」; B lists A under "PCs that tried to connect" with no card. B presses 「새 PC 연결 허용」 (countdown visible); at A's next attempt B shows the incoming card (popup and ①) with the full grouped ID → [추가] → both rows read 「연결됨」, B's window closes at once and every other incoming card on B is withdrawn. (How soon A's next attempt comes is §5 O21.)
- AC11 — The accept-new window closes by itself at 0:00 and on [허용 중지]; after that a new unknown PC raises no card.
- AC12 — Add dialog: an ID no PC answers shows the no-response inline error with [닫기] [다시 시도] after the bounded wait; [취소] while connecting leaves no new row, and leaves a row that was removed and re-added elsewhere during the connect untouched; a malformed ID, this PC's own ID and an already listed ID show their inline error and send nothing.
- AC13 — With a link up, changing this PC's network (Wi-Fi off/on) makes the waiting PCs redial at once rather than after their backoff.
- AC14 — Denying a request (button, ✕ or Esc) and having the agent ask again records a new request, lists it in ① at once and pops it up again subject to the per-kind rate (OS dialog and popup alike, §5 O4); "Deny & don't ask again" refuses that agent's next request with the "until the daemon restarts" message.
- AC15 — Card, popup and OS dialog read 「에이전트 「{agent}」에서 …허용하시겠습니까?」 with [허용] [거부] [거부 및 다시 묻지 않음] in Korean and the Allow / Deny / Deny & don't ask again equivalents in English.
- AC16 — 「새 ID 키 만들기…」 opens a confirm dialog whose focused default is Cancel; Enter cancels.
- AC17 — Every method row shows its description without expansion; ⑥ is dimmed and inert.
- AC18 — Every new string switches with `ui.language` without reload.
- AC19 — (R15) A tree slot lists "This PC" and each connected PC as groups; its PC filter defaults to all, refuses to uncheck the last PC, survives an app restart, and `layout.setSlotContent` can set it.
- AC20 — Route: with the app running (main shown, minimized or hidden to the tray) an agent request shows the in-app popup and no OS dialog; after quitting the app the open question moves to the OS dialog; ✕ or Esc on the popup denies.
- AC21 — Edit dialog: renaming saves; [제거] asks 「「{name}」를 제거하시겠습니까?」 and only [제거] there removes the row.
- AC22 — Inside the window: a fourth unknown PC raises no card (it is a row under "PCs that tried to connect"); [무시] on a card raises no new card from that ID while the window stays open; when the window closes, the open incoming cards disappear and a [추가] pressed after that adds nothing.

## 5. Open decisions (main defaults; the user decides at report)

Decided by the user 2026-12-07 (no longer open): the master switch (old O2), the connection methods and their defaults, no lookup by default with a lookup toggle (old O13 — the toggle takes n0's or the user's lookup URL), the accept-new window (5 min), redial (cap 60 s confirmed), the card copy, the approval route (app running → in-app popup, else OS dialog), the screen (sections, labels, [편집] + edit dialog with remove confirm — old O8; no agent count — old O9), the add dialog flow. Claude-decided in that audit and taken as defaults: the switch label 「다른 PC와 연결」 and system questions as a warning line in 현재 PC (old O15). Main defaults the merge or these decisions opened are listed in TRD §7 "Main decided".

- O1 — **Bounded wait of the add-PC check**: 25 s — at least the daemon's connect deadline (`CONNECT_TIMEOUT` 20 s) plus a margin for the push; a shorter wait would call a dial still in progress "no response". Convention not yet checked — to check before coding (CLAUDE.md "conventions first").
- O4 — **Dialog and popup rate after a deny**: `DIALOG_RATE` (one new OS dialog or in-app popup per request kind per minute) stays as the spam backstop now the cooldown is gone, so "asks again at once" can be up to a minute later in the popup or dialog; ① lists the request at once. Main default.
- O5 — **One settings slot**: ⚙ and the LLM command reuse an existing settings slot (VS Code's settings editor is single-instance — named from memory, not re-checked). Main default.
- O6 — **This PC's name** is a network setting (`lan_name`, absent = computer name) behind `peer.setNetwork` — an agent's change is a request. Main default.
- O10 — **Old `peers` slots** in dev state files load as unknown content (kept, warned — ADR-0060's path); no alias, and not master's retired-kind list (`state/schema.rs` `RETIRED_KINDS`, used for `preset_palette`) — `peers` never shipped (ADR-0398). Main default.
- O11 — **Coming-soon tab entries** are not selectable and not accepted by the LLM command. Main default.
- O14 — **While the switch is off** the tab stays fully readable and every setting editable; only ④, the accept-new button and live states are empty or disabled. A setting edited while off creates this PC's identity key (`patch_network` runs `ensure_identity` — read), as R7's turn-on does; nothing is contacted. Alternative: grey the whole tab. Main default.
- O16 — **Accept-new window and the tab**: the window no longer closes when the PC connection tab closes (draft 2 tied it to the tab because the tab was the only place for incoming cards; the in-app popup now is one). It closes at 0:00, on [허용 중지], at the first pairing, when the switch goes off. Main default.
- O17 — **Incoming attempt inside the window** is still refused at the connection; the card records it, and [추가] adds the PC so this PC dials it back (the accept gate runs before any stream, so a held connection would need a new hold queue). Main default.
- O17a — **Incoming cards stay app-only** (popup and ①); with no app UI an attempt is only recorded under "PCs that tried to connect". The OS dialog always has three answers and an incoming card has two; a third ("ignore until restart") would be a new behaviour. Main default.
- O18 — **Last direct addresses and the last-connected time** are kept in a separate small unsigned file beside the trusted list (not trust data — a wrong address only fails a dial, the key is checked by QUIC), and tried when Same network or External direct is on; the time feeds 「최근 연결: …」. Alternative: memory only (lost on restart; 「최근 연결」 blank after a restart). Main default.
- O19 — **A method toggled off keeps its value**: Relay keeps its URL, External direct its port and per-PC addresses, lookup its URL (just not used). Main default.
- O20 — **Unblocking an agent after "Deny & don't ask again"**: none — it lasts until the daemon restarts (decided). Android lets the user undo "don't ask again" in settings — noted by the user, not decided. Ask user whether to add an unblock row later.
- O21 — **How often a PC that the other side has not added yet retries** (collision with the code — TRD §7 Open): today a "not paired" refusal is retried every 10 min (`NOT_PAIRED_RETRY`), so that PC's attempt may never fall inside the other side's 5-minute window. Default: use the decided redial (2 s → 60 s, forever) for that case too, so the next attempt comes within a minute. Alternative: keep 10 min and tell the user to allow new PCs first, or to add the PC from "PCs that tried to connect". Ask user.
- O23 — **What Same network announces** (held for the user, copy unchanged): besides the name, mDNS also announces this PC's ID and LAN addresses (iroh's mDNS record); the approved description mentions only the name. Ask user whether the copy should say so.
- O22 — **Tray-only launch** (app running with no UI — ADR-0443) — collision between 「앱이 켜져있으면 앱안에 팝업」 and "no UI is built for a command" (ADR-0447). Default: no UI = the OS dialog (the shell reports "takes questions" only once its UI is built). Alternative: show the UI and the popup on a new question. Ask user.

## 6. Risks

- **Integration base** — written on `v0.5.0/feat/multi-daemon` (S37), merged with master `f58937fa` (`868140c3`) but not merged into master. The branch's colliding tracking numbers were renumbered on that merge (T-171..T-187, T-159); the allocation rule that would stop new collisions is still the user's open question (T-159).
- **Defaults all off** — dev users of this branch lose their links after the upgrade until they turn 「다른 PC와 연결」 and a method on (S37 never shipped, so no released user is affected).
- **Same relay map** — with lookup off, a PC on n0's map and one on a private relay cannot meet without a direct address; the UI says so (R5e).
- **Corporate LANs** often block multicast — ④ may stay empty; ID + relay or direct stays the path. Whether the company network (Cato) may carry relay, UDP or mDNS traffic is the security team's call, not decided here.
- **Spoofed names** — any LAN host can announce any name and an ID with a matching end; the full grouped ID and 「내 PC가 맞는 경우에만 추가하세요」 are the guard.
- **The popup covers main** — a question blocks the main window until answered (popup modal over main, like the restore question); other windows stay usable.
- **Two-PC checks** — AC8 · AC9 · AC10 · AC13 need two real PCs; not yet scheduled.
- **S25 overlap** — R15 collides with the tree refactor on `v0.5.0/feat/library-screen` (not in master yet); last unit, starts after S25's screen stage merges.
- **T-186** (no row cap on another PC's directory copy) — R15 pushes agent rows to the app; R15 waits for T-186's decision or carries its own cap.
