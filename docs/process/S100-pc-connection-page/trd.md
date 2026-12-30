# S100 TRD — the PC connection page that says why, and a settings window that opens where the person is

- Status: draft 4, reviewed · **Implemented** 2026-12-30 · canonical ADRs: ADR-0585 (piece 1) · ADR-0586 (part A) · ADR-0587 (part B) · ADR-0588 (T-382).
- What · why: `docs/tracking.md` T-377 – T-381, T-370, the PC-link part of T-228. No PRD: the user stated what is wanted there and on 2026-12-30 「ㅇㅇ 쭉 진행해」.
- Evidence: `docs/research/settings-window-and-blocked-page-2026-12-30.md` (cited as RES + part). Pictures shown to the user: `settings-mocks.html`.
- Piece 1 (a new key signs the verified list again) is coded and has its own review.

## What the user decided (2026-12-30)

- The settings window: 970 × 750 (「970 × 750 가 좋아보이고」), opened again in the middle of main (「ㅇㅇ 다시 가운데로 열고」), size remembered.
- The check that finds a list changed outside stays (「어쨋든 있는게 좋다는거잖아. 만들어져도 있고.」). No special notice for it, neither a bar nor the switch card turned into one: no product does the latter, and the state is rare (「다른곳 안했으면 구지 안해도 될것가틍ㄴ데」). The yellow line that is there today gets the button; the user was told that the page is one line longer while it stands.
- No question is answered inside the settings page (「레이아웃이 왜저러냐고 저기 들어가는거 맞아?」); "Requests to confirm" goes from it (「구지 이렇게 해야됨?」).
- A state that changes by itself never changes the page's length (T-384); the block line above is the one exception.
- The switch off: do as real products do; where they split, grey with one line per group (「실제 제품대로 해봐. 니말대로 회색 + 묶음마다가 좋다고 생각되면 그것도 나쁘지 않은듯.」).
- The Windows dialog is cut down (「이건 뭐길레 번잡해」). "Starting…" stands right of the name (T-383). The blue focus frame is not liked (T-382).

## Scope

In: the PC connection page on the PC, the daemon words it needs, the settings pop-out's size, place and minimum, the word beside a starting agent in the tree (T-383), the focus frame of a slot (T-382).
Out: other settings tabs (they get the shared parts, no change of look), other pop-outs, the phone's page beyond what the shared parts bring, light and e-ink looks beyond "a distinction must survive" (T-337), errors as codes outside the PC link (T-228).

## Part A — the page

### A1. One cause for the whole page is said once

- `pageBlock(state)` (frontend, pure, one place) maps the daemon's `state` word to a block or none. `ready` and `no_identity` are none; every other word is a block, an unknown word too (without a button).
- While there is a block, **the state line at the top of "This PC"** (it exists today) says the cause and, at its right, has the button that ends it where a person can. Nothing else on the page says it. The line is there only while the block lasts: the one exception to A7.

| `state` | Button | Opens |
|---|---|---|
| `list_changed_outside` · `list_corrupt` | Review the list… / 목록 확인… | the accept question |
| `adopt_or_fresh` | Choose… / 선택… | the adopt question |
| `key_unreadable` | Make a new key… / 새 키 만들기… | today's new-key confirm |
| `key_transient` · `identity_in_use` · `list_refused` · `unavailable` · `not_started` | none | the sentence says that Engram keeps trying, or what to do outside; `list_refused` by a newer version says to update Engram |

- The sentences stay true for every cause behind a word: "Engram keeps trying" only where the store retries (`key_transient`, `identity_in_use`, `list_refused` after a failed read). The daemon sends beside the word whether it retries (`retrying`), from `PeerStore::retries`.
- **The question's dialog is the approval popup's own dialog, opened by the person**: text on top in full width, buttons at the bottom. One component, so these rules hold: the number of the asking it shows, a question that changed meanwhile (that one holds its first second), a refused answer that stays readable, close when the state ends. **Opened by the person it differs:** no hold of the first second and the focus as in any dialog a person opened (R24, ADR-0547 decision 1); a question already put off shows and can be answered; [Later] is not there once the question is put off; it can be closed without an answer ([Cancel], Esc); it also has "Not this run", which so far stood on the card only. In main it and the popup are one place, so never two dialogs: the popup shows the opened question. A settings window of its own shows it there; the popup may stand in main at the same time, and the first answer ends both. While the line has a button but no question is listed (an answer is being applied, or it failed and is asked again), the button is busy and comes back with the question.
- **The adopt question asks in plain words**: "Do you still use Engram on the old PC?" / 「예전 PC에서도 Engram을 계속 쓰나요?」, answers "Start with a new ID" / 「새 ID로 시작」 and "Keep using the old ID" / 「예전 ID 계속 쓰기」, and [Cancel]. No "Not this run" button there: [Cancel] on the popup that came up by itself sends "not this run", on the dialog a person opened it sends nothing, and either way the button stays on the page. When the saved list cannot be read there is one answer, in words of its own: "The PC list of the old ID can’t be read. Start with a new ID?" / 「예전 ID의 PC 목록을 읽을 수 없습니다. 새 ID로 시작할까요?」 The words why it cannot be read and how the old ID can still be kept (Engram keeps trying, or update Engram) stay with it. The phones that the old ID lets in stay visible in the question (ADR-0552 decision 3), and "Start with a new ID" keeps its second press. The button names in the daemon's text (`approvals/text.rs`) and `en.ts`'s "answer the request below" change with it.
- States with no button: line **and grey** come only after the state has lasted 1 s, so the start of the app flashes neither (Microsoft's InfoBar text, RES B, says not to flash; 1 s is the app's own wait, `daemonWait.tsx`).
- **While blocked, everything the daemon refuses is off and grey, values readable, no reason at the controls:** the switch, Name, Other PCs with [Add PC] and the row menus' Edit and Remove, PCs nearby, asking PCs and phones, Phones, methods. ID, [Copy], a row's Copy ID and "Make a new ID key" (where `NO_REGENERATE` allows it) stay; where it does not, that row stays in its place, greyed.
- When a block ends, the state line's button goes with it: the focus moves to [Copy] of the ID row (R44).
- A dialog open when a block begins keeps what was typed; its main button goes off and the state sentence stands in its error line.
- While `pageBlock` gives a block, a refusal that says `blocked` (A3) is not drawn at its control once the state line is on the screen (for a state without a button that is after its 1 s), one already drawn goes when the line appears, and the setting goes back to the saved value. **With no block on the page every refusal is drawn at its control**, `blocked` too, so none can vanish.

### A2. A system question stays listed while its state lasts

Found in piece 1: "Not this run" puts the accept question into `held_back`, and then nothing on the page can end the state until the daemon restarts (likely what the user saw; T-380 (3)). The adopt question has the same hole.

- In `approvals.rs` an answer that means "not in this run" no longer removes a system question. It stays listed, and is not asked again by itself (popup, OS dialog) in this run. "Later" keeps its 10 minutes.
- **The silence belongs to the kind of question for the run, not to one request**: `held_back` stays for that. A question made anew because the list, the adopt candidate or a failed answer changed it is listed at once, already silenced, under a new number. A running "Later" passes to the new one the same way. A failed apply asks again at once, not at the next state change or the 60 s tick.
- The row says which of the two it is: `put_off` becomes the word `later` or `run` (wire, `peer.list`, the page's sentence, `prompts/engram-help.md`).
- So: **while the state needs a human, exactly one system question is listed.** `peer.list`'s action texts for "put off for this run" follow. Changes ADR-0549 decision 5 (what "Not this run" does), and moves its button from the card to that dialog (A1).
- **The approval popup is the only place that asks an agent's request.** It cannot be closed without an answer and counts the rest. When a popup comes up and none stood before it, the requests waiting at that moment are one fixed set: after each answer the next of the set shows at once. Nothing is added to the set. **After the last answer of a set no agent's request of any kind comes up for 60 s** (the length of today's clock), so an agent that asks again after every Deny, with one kind or several, does not lock the window. System questions are exempt: there is one per kind and no agent can make them (changes ADR-0468 decisions 2 and 3 and ADR-0467 decision 2 for the app, and `ui-rules.md` R29; the OS dialog keeps the clock for all).
- **In the states that A1 calls a block, an agent's request is listed but put forward on neither route** (popup, OS dialog): it could not be applied, and in main it would lie over the button that ends the block. One exception: a new-key request in `key_unreadable`, whose way out is a new key. A request already on the screen when the block begins is withdrawn unanswered, on both routes. Withheld and withdrawn ones come forward once the state is ready. An approve that still arrives is refused without using the request up; a deny works. A `blocked` refusal or a withdrawal closes the popup. The answer to the agent and `peer.list` say that it is shown once the block has ended (`commands.rs`, `prompts/engram-help.md`).
- **An approved change that says something stays readable**: a success with moved fields (ADR-0549 decision 10) or with a new ID stays in the popup with [Close], since the card that showed it is gone. Any other success closes it.
- **The Windows dialog for a list changed outside** (`list_changed_outside` and `list_corrupt`) is one sentence and where to go: "The PC list was changed outside Engram. Open Engram and check it under Settings › PC connection." (for `list_corrupt`: "The PC list is damaged. …" / 「PC 목록 파일이 손상되었습니다. …」) / 「PC 목록이 Engram 밖에서 바뀌었습니다. Engram을 열고 설정 › PC 연결에서 확인하세요.」, with the one button [OK] / [확인]. It has no Accept, no list and no IDs; accepting is done in the app only (replaces ADR-0549 decision 8; "never Accept what is not shown whole" still holds). Closing it is not "Later": the question stays open for the app's popup at once, without the clock that the dialog started, and the dialog does not come again in this run, for the kind and not for one number. The app taking the questions while the dialog stands dismisses it. `ask_user.rs` gets an outcome for that (seen on this route, still open on the other); today any dialog answer removes the question. ADR-0507 asks for a decision where a question is kept off the OS dialog: this is one. ADR-0549's "every sentence of the OS dialog lands in a field" gets an exception for where to go. `commands.rs`'s sentence "the app, or the dialog" follows, and `peer.list` keeps the full list in `changes`.

### A3. Refusals the page can word (T-370, T-228 for the PC link)

- The daemon adds typed reasons to `args` (ADR-0519's rule: from typed values only, never from message text):
  - `blocked` + `state` — only from a status that is not ready (`require_ready`, `ensure_identity`, and the settings patch that cannot be read then).
  - `list_not_writable` — a save the file rules refuse while the status is ready: "The list of PCs couldn’t be saved. Try again." / 「PC 목록을 저장하지 못했습니다. 다시 시도하세요.」, and this one keeps the detail, since its cause lies outside Engram. `LINK_BUSY` gets `link_busy`: "The connection is restarting. Try again in a few seconds." / 「연결을 다시 시작하는 중입니다. 잠시 뒤에 다시 시도하세요.」 The other uses of `Blocked` and `Conflict` keep code and text.
  - `bad_value` + `field` (`relay` · `address_lookup` · `port` · `lan_name` · `name` · `address`) — a value a field's own rule refuses. The check functions return the field with their text instead of text alone; an argument the serde parse refuses for one of these fields counts too.
  - `name_taken` · `already_listed` · `own_id`, with `kind` (`pc` | `phone`) = what the list entry is, since phones pass the same checks; the page words a phone with its own lines (`phones.*`), its name by the phone rules.
- For these the page shows a sentence of its own, en and ko, and **no English detail** (but for `list_not_writable`). For `bad_value` under a field the sentence takes the place of the help line and the typed text stays (RES E: Material; wording Syncthing). Server: "Enter a server address such as https://relay.example.com or http://192.168.0.10:3340, or leave it empty to use the public server." / 「https://relay.example.com이나 http://192.168.0.10:3340 같은 서버 주소를 입력하세요. 비워 두면 공개 서버를 씁니다.」 Port: "Enter a port number from 1 to 65535." / 「1에서 65535 사이의 포트 번호를 입력하세요.」 Address in the PC dialogs: "Enter an IP address and port, for example 203.0.113.5:47120." / 「IP 주소와 포트를 입력하세요. 예: 203.0.113.5:47120」. PC names keep `pcName.ts`'s lines, `own_id` and `already_listed` the lines the Add dialog has (`ownId`, `alreadyAdded`), `name_taken`: "Another PC in the list has this name." / 「목록에 같은 이름의 PC가 있습니다.」
- **The endpoint's own failure** goes the same way: beside `endpoint_error` the daemon sends `endpoint_reason` (`bad_server` + field, `port_in_use`) from `EndpointError`; both switch rows show the page's sentence for it: "The {field} address can’t be used. Correct it under Connection methods." / 「{field} 주소를 사용할 수 없습니다. 연결 방법에서 바로잡으세요.」, "Another program is using port {port}. Choose another one, or close that program." / 「다른 프로그램이 {port} 포트를 쓰고 있습니다. 다른 포트를 넣거나 그 프로그램을 종료하세요.」 `port_in_use` comes from a typed "address in use" of the transport's bind and only with External direct on; every other bind failure stays unknown and keeps its detail.
- Any other refusal stays as ADR-0519 has it: head, action, detail. Agents and logs keep the English text in every case.

### A4. While "Connect with other PCs" is off (T-377)

- Other PCs and PCs nearby are grey and off; the connection methods too, unless phone access is on (it shares them). This PC and Phones stay. Values stay visible.
- In a PC's row menu Copy ID and Remove stay usable, Edit is off. [Add PC] is off.
- **A method whose typed value has not landed stays usable** (refused, or no answer): the switch refuses to go on until that value is corrected (ADR-0548 decision 3), so greying it would leave no way back. It turns grey once the value lands or is taken back. The same for "Allow phones to connect" when both switches are off.
- Basis for grey with a reason: Google's and Microsoft's guidelines; their products split (`docs/research/feature-switched-off-google-microsoft-2026-12-30.md`: ChromeOS multidevice and PowerToys grey, Bluetooth and Wi-Fi pages empty the lists), and the user chose this form for that case. PCs nearby is emptied, as in every product read.
- One line per grey group (RES C; the placement per group is ours): under Other PCs "They connect when you turn on “Connect with other PCs”." / 「「다른 PC와 연결」을 켜면 연결됩니다.」; PCs nearby says in its card "Turn on “Connect with other PCs” to find PCs nearby." / 「「다른 PC와 연결」을 켜면 근처 PC를 찾습니다.」; methods "Turn on “Connect with other PCs” or “Allow phones to connect” to change these." / 「「다른 PC와 연결」이나 「휴대폰 연결 허용」을 켜면 바꿀 수 있습니다.」 in place of the group's note. The line under Other PCs only while the list has a PC; its place is there in every link state (A7), empty when there is nothing to say. The switch's second line (`switchHow`) reads "Once on, choose how under Connection methods." / 「켠 뒤에 아래 「연결 방법」에서 방법을 고릅니다.」 after its first half.
- `turnOnHint` goes, in the Add dialog too (`AddPcDialog`: with the switch off the dialog cannot open; when the link goes down while it is open it says the reason the page has; opened with every method off or on an endpoint error it says that one). With the switch on and every method off, Other PCs says "Turn on a connection method to connect." / 「연결하려면 연결 방법을 하나 켜세요.」; an endpoint error is said by the switch row alone.
- A block (A1) wins over this: its one line, no lines per group.
- Changes ADR-0463 decision 2 as the page shows it (values editable while off). The daemon keeps accepting them: an agent's request and a phone's page do not change.

### A5. Grey groups are one shared part

`SettingsGroup` gets `off`. It sets one context that `Button`, `IconButton`, `Switch`, the fields and `RowMenu` items read as disabled, and one attribute the CSS dims text by (e-ink: no opacity, as `uiParts.css` says). A control can stay usable inside (`<StaysOn>`): the row menu. No screen dims by itself. **The context ends at a dialog:** `Modal` sets it back, as it does for its other contexts, so a confirm opened from a grey group works; a dialog's main button is turned off by the dialog itself (A1).

### A6. Small ones

- T-379: one hook for "what a copy came to", 1.5 s, restarted by a second press, a failure gone after the same time; the chat's button, `peerUi`'s and the row menu's Copy ID line use it (RES D).
- A knock or nearby row without a name has the ID end as its title; its second line then leaves the ID end out.
- Address lookup's second line: "The server gets this PC’s ID and relay address, and its operator can see its IP address." / 「켜면 ID와 릴레이 주소가 서버에 등록되고, 운영자가 IP를 볼 수 있습니다.」 (iroh's pkarr publisher sends relay addresses only: `PkarrPublisher` default filter `relay_only`.)
- Not changed, no outside basis: the tree's short state word beside the page's sentence.
- T-383, agent tree: symbol, name, then "Starting…" right after the name, dimmed. In a narrow tree the word is cut first, then the name (STILL part 3: VS Code, JetBrains).
- T-382, focus frame: 1 px `--grey-field-line` (dark `#737373`) at full strength instead of the accent at 40 %, only while two or more content slots are visible in the tab; e-ink keeps its black line (STILL part 2). ADR-0588 (amends ADR-0168 decision 1). Shown to the user beside the old one on the result page.
- T-301, a PC removed from the list shows under PCs nearby again: after a removal the PC's record is taken from what the mDNS library already holds. Cause and next step in `docs/tracking.md`; a test covers "listed first, then removed" in the library's real event order.

### A7. The page keeps still (T-384)

STILL = `docs/research/still-pages-and-active-pane-2026-12-30.md`; its part 1 table lists every moving part, and its proposals hold but for the rows named here.

- **A state that changes by itself never changes the page's length.** Every text a place can have stands in the same grid cell, all but one with `visibility: hidden`, so the cell is as tall as the longest at every width and in both languages. One shared part in `src/components/ui/`. A PC's state line and warning: one line with an ellipsis, whole in the Edit dialog. A phone's state line has only texts of the page: the shared cell. Nothing needed stands in a tooltip alone (`settings-ui-conventions.md` rule 8).
- The relay hint leaves the PC rows and always stands in the Relay server row, joined with the phone's: "Needed when the other PC or phone is on another network." (changes R31). The second line of a switch row is one cell with this order: "may be stale", the endpoint error, the help text. A refusal, a held-back line or a missing answer after a person's press is the outcome of an act: it stands in a line of its own under that, as today, so neither hides the other (not STILL row 22). A `bad_value` takes the place of the field's help line, and the field keeps its width.
- **PCs and phones asking to connect: one row that is always there**, with a count for each and [Review…], which opens the list in a dialog; "No one is waiting." and the button off when empty. One dialog at a time (`settings-ui-conventions.md` rule 11): [Add] there closes the list and opens the Add dialog, which returns to the page with the focus on that row. When the last row leaves, the dialog says "No one is waiting." until it is closed. No product read has this form (STILL row 11): to be named to the user on the result page.
- **PCs nearby: a box of fixed height** (two rows) with its own scroll; the empty, the off and the blocked text stand in it ("Can’t look for nearby PCs right now." / 「지금은 근처 PC를 찾을 수 없습니다.」 while blocked) (ChromeOS).
- The ID row's place is as tall before the first ID as with one; the Name row's hint always stands.
- Left as they are: the first load, entries a person adds or removes, the outcome of an act on the page (STILL rows 18, 25, 27).
- An endpoint failure the page does not know: a sentence of the page stands in the cell ("The connection could not be started." / 「연결을 시작하지 못했습니다.」) and the daemon's detail opens with `DisclosureButton`, so the page grows on a press only. The cell's height counts that sentence with its button; when the failure ends while the button has the focus, the switch takes it.
- **One exception:** the state line of a block (A1, STILL rows 6 and 7).
- `scrollbar-gutter: stable` on the settings panel.
- Controls keep a fixed place: only text goes into a shared cell, since a hidden control loses the focus. A cell's `aria-describedby` sits on its visible wrapper. Tests find the shown text by a test id, since jsdom also finds the hidden ones.
- The rule goes into `ui-rules.md` for every settings page. The phone's own page has the same parts and is not changed here: T-390 (1).

## Part B — the settings window (T-378)

Applies only to a **settings window**: a pop-out whose only tab holds only the settings slot. Settings docked into another window follow none of this.

1. **Size:** 970 × 750 logical (RES A3), chosen by the user from the mocks; one constant. After the person resized it: the size it had last, remembered over close and restart (qBittorrent, RES A2 case 9). Maximized is not remembered as a size.
2. **Place:** centred on the window the request came from, 45 % of the free height above it, then moved whole into the work area of the monitor that holds most of that window; larger than the work area = cut to it (RES A4). The bus `settings.open` and a request with no window use main.
   - The asking window's rectangle: visible = read from the window now; maximized or full screen = the work area of the monitor it is on now (the model keeps the bounds from before, which can lie on another monitor); minimized or hidden = its normal bounds in the model; none, or on no monitor = the primary monitor's work area.
3. **Seam:** `open_settings` takes `from: Option<&WindowLabel>` (the invoke passes the label of the webview that called, never an argument from the page). `WindowHost` gets `place_over(over: Option<&WindowLabel>, normal: Option<WindowBounds>, size) -> Option<WindowPlace>` (the host reads window and work areas outside the layout lock; today's `monitors()` gives whole monitors), default `None` (phone, tests) = today's place; then `open_at`. The arithmetic is a pure function in `state/landing.rs`, physical position and logical size as its head demands, with the monitor's own scale.
4. **Gear pressed again:** forward only, not moved (all five products). Only a window whose place in the model lies on no monitor is placed as new; a maximized, full-screen or minimized one never is.
5. **Every way a saved settings window comes back** (restart, Close windows, the restore question): as saved, then pulled in and cut like 2, in the one function those paths share for the landing.
6. **Minimum:** 580 × 480 page pixels while it is a settings window, reported by the page through the existing minimum report (the page knows its tabs); the shell never sets a minimum larger than the work area. With another tab in the window: today's minimum. The widen-and-pull of ADR-0303 also does the height for a settings window, so it does not grow off the bottom when it opens or the zoom changes. Moved to a larger monitor at a high zoom level it can: known, left.
7. **Remembered size** lives in the shell's state file as one optional field beside the windows, written by the same saver. It never shipped in another form, so no migration. **Only a person's resize counts:** after each size the shell itself gives the window (opening, cutting, minimum, restore) it reads back what the window got; a later normal size of the same window that differs from that by more than 2 logical pixels is a person's, and from then on every normal size is, also one that comes back to what the shell gave. It is remembered at that resize, so a quit or a crash loses nothing. A move to another scale re-reads. A declined crash copy drops it with the rest of the state.

## Units

| Unit | Holds | Files | After |
|---|---|---|---|
| 2a | A2; A3 daemon side; of A1 the `retrying` field and the adopt question's texts; T-301 | `crates/engram-dashboard-daemon/src/link/peer/**`, `crates/engram-dashboard-daemon/src/ask_user.rs` and its tests, `crates/engram-dashboard-transport/src/iroh.rs` and the transport's check functions, the protocol's peer state and its bindings with `PROTOCOL_VERSION` and the peer catalog version, the page's reads of `put_off` and their fixtures (the build must stay green), `prompts/engram-help.md`, the reason union in `peerUi.tsx` (ADR-0519: together); the places that build `PeerState` field by field: `crates/engram-dashboard-daemon/src/agent_conn.rs`, `src/peer_state/tests.rs` there, `src-tauri/src/daemon_client/peer_cache.rs`, `src-tauri/src/daemon_client/connection/tests.rs` | piece 1 |
| 2b-1 | Shared parts: A5's `off` context, the one-cell part, the copy hook with the chat's button on it, the scrollbar gutter; T-382; T-383 | `src/components/ui/`, `src/components/slot/chat/CopyButton.tsx`, `src/slots/settings/SettingsSlot.tsx`, `src/components/agent/AgentList.tsx`, `src/components/layout/LayoutLeaf.tsx`; the tests that expect the old ring (`ViewLayoutRenderer.test.tsx`, `ShownTabFocus.test.tsx`) | 2a |
| 2b-2 | A1, the question's dialog, the approval popup, "Requests to confirm" off the page, A3's sentences, T-379 at the ID and in the row menu | `src/slots/settings/pcLink/`, `src/slots/settings/phoneLink/PhoneConnectionTab.tsx`, `src/i18n/`, `src/components/ui/dialogReturn.test.tsx`, `src/store/eventBusPeer.test.tsx`, `ui-rules.md` R29 | 2b-1 |
| 2b-3 | A4, the rest of A6, A7 on the page, the height check | as 2b-2; `docs/conventions/ui-rules.md` (new rows beside R37 and R14; the still-page rule; R31, R33 pointers), `settings-ui-conventions.md` rules 5 and 9, `capture-harness/` | 2b-2 |
| 3 | Part B | `src-tauri/src/`, `src/components/layout/titleRow/` | independent of 2; builds one after the other |

## Test plan

- 2a: agent requests while blocked (listed, not put forward, an approve refused and kept, a deny works, forward again once ready), the set (waiting when the popup came up = one after another at once; nothing added; then 60 s without any agent's request, also with two kinds that are asked again after each deny; a system question comes through), closing the Windows dialog leaves the question to the popup and does not repeat it, on the real `ask_user` queue; approvals tests (each "not in this run" keeps the question listed, silent, answerable; accept after it works), one test per reason word through the command table.
- 2b: component tests per `state` word (line, button, what is off), a refusal `blocked` draws nothing under fields, the switch-off table with phones on and off, a refused server and then the switch off and on, Remove from a grey list, a `blocked` refusal while the page has no block, the question's dialog (pressed at once, put off before, no [Later] then, changed, consumed, failed, state ends), the timer; the shared part's test that a control inside an `off` group takes no press by mouse, key or `__engramCmd`.
- 3: the pure function over a table (other monitor with another scale, small main, edge, work area smaller than the size, minimized, maximized on another monitor than its normal bounds, none), the remembered size after a cut and after a person's resize, `open_settings` with a fake host (from, reuse, rescue, two calls at once), state file round trip.
- GUI (qa binding): isolated data folder, link off. New key → no lock (piece 1) · list edited outside by hand → line and button → accept · "Not this run" → the button still ends it · switch off · bad server and port · copy · window cases on this PC's monitors. Results page = `test-result.html`.
- 2b, page height (A7): in a real browser with `capture-harness/`, the panel's `scrollHeight` is the same in every link state and with 0, 1 and 5 asking and nearby PCs, at 970 and 580 px, en and ko. jsdom has no layout.
- With the link on: home, rows in `docs/unverified-tests.md`.

## Decisions

| # | Decision | Kind |
|---|---|---|
| D1 | Size 970 × 750 | user 2026-12-30 「970 × 750 가 좋아보이고」 |
| D2 | Remember size, not place | user 2026-12-30 「ㅇㅇ 다시 가운데로 열고」, the recommended option |
| D3 | The cause of a block once, in the state line of This PC with its button; while the switch is off grey per group with one line | user 2026-12-30 「실제 제품대로 해봐. 니말대로 회색 + 묶음마다가 좋다고 생각되면 그것도 나쁘지 않은듯.」 |
| D4 | The question opens from the state line in a dialog, not as a card in This PC | user 2026-12-30 「저기 들어가는거 맞아?」 |
| D9 | No bar and no notice in the switch card for a block | user 2026-12-30 「다른곳 안했으면 구지 안해도 될것가틍ㄴ데」 |
| D10 | Asking PCs and phones: one row that always stands, the list in a dialog | Claude, from the user's still-page rule; no product found with it |
| D5 | "Not this run" silences but does not hide | Claude: T-380 asks for an [Accept] that is always there |
| D6 | Known refusals show no English detail | user 2026-12-25 「에러는 그냥 코드로 하는게 좋음」 (T-228) |
| D8 | An agent's request is not put forward while the page is blocked, on either route | Claude: it would be used up and fail, and it would cover the button that ends the block |
| D11 | The Windows dialog for a changed list has [OK] only, and closing it is not "Later" | Claude, from the user's 「이건 뭐길레 번잡해」 |
| D12 | The requests waiting when a popup comes up follow each other at once; after them 60 s without any agent's request | Claude: without the pause an agent that asks again after each Deny locks the window (ADR-0467 decision 2) |
| D7 | Turning the switch on still turns Local network on, also for a person who wants the relay only | kept (R31); with the methods grey while off that person has it on for a moment. To tell the user |

## Risks

- A5 touches every settings tab through shared parts: a control that forgets the context stays usable. The shared test covers the parts, and the daemon refuses anyway.
- Two fast presses of the gear: the lock already leaves one settings slot (`open_settings` head); the second must not place a window it then withdraws.
- The minimum report and the shell's widen-and-pull (ADR-0303) run at opening: both must agree with the place of B2, or the window jumps once.

## Review record

- PRD+TRD review of draft 4 passed 2026-12-30 · full, the lead family only (단독 family 리뷰 — cross-family 교차검증 없음: the user's setting for a changed TRD), checker, two re-reviews · PASS · reviewed version ab48edcb4935c8e9a07434e2bc41a0556d45da57. Draft 3 passed with both families at 4968c62b9.
