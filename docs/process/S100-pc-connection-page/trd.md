# S100 TRD — the PC connection page that says why, and a settings window that opens where the person is

- Status: draft 1 · 2026-12-30 · canonical ADRs: ADR-0585 (piece 1). To be written after the review: one for part A (amends ADR-0519 decision 1, ADR-0549 decision 5), one for part B (adds to ADR-0462).
- What · why: `docs/tracking.md` T-377 – T-381, T-370, the PC-link part of T-228. No PRD: the user stated what is wanted there and on 2026-12-30 「ㅇㅇ 쭉 진행해」.
- Evidence: `docs/research/settings-window-and-blocked-page-2026-12-30.md` (cited as RES + part). Pictures shown to the user: `settings-mocks.html`.
- Piece 1 (a new key signs the verified list again) is coded and has its own review.

## Scope

In: the PC connection page on the PC, the daemon words it needs, the settings pop-out's size, place and minimum.
Out: other settings tabs (they get the shared parts, no change of look), other pop-outs, the phone's page beyond what the shared parts bring, light and e-ink looks beyond "a distinction must survive" (T-337), errors as codes outside the PC link (T-228).

## Part A — the page

### A1. One cause for the whole page is said once

- `pageBlock(state)` (frontend, pure, one place) maps the daemon's `state` word to a block or none. `ready` and `no_identity` are none; every other word is a block, an unknown word too (without a button).
- While there is a block, a **bar** stands above the first group: title "PC connection settings can't be changed now" / 「지금은 PC 연결 설정을 바꿀 수 없습니다」, one or two sentences of cause and way out, and the button that ends it where a person can end it. It has no ✕. Look = the notice band's tints and icon in a card's shape (C15, RES B). A new shared part in `src/components/ui/` (`SettingsNotice`), no colours of its own.

| `state` | Button | Opens |
|---|---|---|
| `list_changed_outside` · `list_corrupt` | Review the list… / 목록 확인… | the accept question |
| `adopt_or_fresh` | Choose… / 선택… | the adopt question |
| `key_unreadable` | Make a new key… / 새 키 만들기… | today's new-key confirm |
| `key_transient` · `identity_in_use` · `list_refused` · `unavailable` · `not_started` | none | the sentence says that Engram keeps trying, or what to do outside |

- The state line and the question cards leave "This PC". A question opens in a dialog made of today's `RequestTitle` · `RequestBody` · `RequestButtons` (list form), closed by Esc and by a press on [Cancel] without an answer. The popup stays as it is.
- States with no button show the bar only after they have lasted 1 s (the shared wait's own delay), so the start of the app does not flash one. Basis: Microsoft's InfoBar text (RES B).
- **While blocked, everything the daemon refuses is off and grey, values readable, no reason at the controls:** the switch, Name, Other PCs with [Add PC] and the row menus' Edit and Remove, PCs nearby, asking PCs and phones, Phones, methods. ID, [Copy], a row's Copy ID and "Make a new ID key" (where `NO_REGENERATE` allows it) stay.
- A dialog open when a block begins keeps what was typed; its main button goes off and the bar's title stands in its error line.
- A refusal that says `blocked` (A3) is never drawn under a field or a row: the bar says it. A setting that was being sent goes back to the saved value.

### A2. A system question stays listed while its state lasts

Found in piece 1: "Not this run" puts the accept question into `held_back`, and then nothing on the page can end the state until the daemon restarts (likely what the user saw; T-380 (3)). The adopt question has the same hole.

- In `approvals.rs` an answer that means "not in this run" no longer removes a system question. It stays listed with `put_off`, and is not asked again by itself (popup, OS dialog) in this run. "Later" keeps its 10 minutes.
- So: **while the state needs a human, exactly one system question is listed.** `peer.list`'s action texts for "put off for this run" follow. Changes ADR-0549 decision 5 (what "Not this run" does), keeps where it sits.

### A3. Refusals the page can word (T-370, T-228 for the PC link)

- The daemon adds typed reasons to `args` (ADR-0519's rule: from typed values only, never from message text):
  - `blocked` + `state` — `PeerError::Blocked`, and a list file that must not be written.
  - `bad_value` + `field` (`relay` · `address_lookup` · `port` · `lan_name` · `name` · `address`) — a value a field's own rule refuses. The check functions return the field with their text instead of text alone; an argument the serde parse refuses for one of these fields counts too.
  - `name_taken` · `already_listed` · `own_id`.
- For these the page shows a sentence of its own, en and ko, and **no English detail**. For `bad_value` under a field the sentence takes the place of the help line and the typed text stays (RES E: Material; wording Syncthing). Server: "Enter an address that starts with http:// or https://, for example https://relay.example.com." / 「http:// 또는 https://로 시작하는 주소를 입력하세요. 예: https://relay.example.com」. Port: "Enter a port number from 1 to 65535." / 「1에서 65535 사이의 포트 번호를 입력하세요.」 PC names keep `pcName.ts`'s lines.
- Any other refusal stays as ADR-0519 has it: head, action, detail. Agents and logs keep the English text in every case.

### A4. While "Connect with other PCs" is off (T-377)

- Other PCs and PCs nearby are grey and off; the connection methods too, unless phone access is on (it shares them). This PC and Phones stay. Values stay visible.
- In a PC's row menu Copy ID and Remove stay usable, Edit is off. [Add PC] is off.
- One line per grey group (RES C; the placement per group is ours): under Other PCs "They connect when you turn on “Connect with other PCs”." / 「「다른 PC와 연결」을 켜면 연결됩니다.」; PCs nearby says in its card "Turn on “Connect with other PCs” to find PCs nearby." / 「「다른 PC와 연결」을 켜면 근처 PC를 찾습니다.」; methods "Turn on “Connect with other PCs” to change these." / 「「다른 PC와 연결」을 켜면 바꿀 수 있습니다.」 in place of the group's note.
- `turnOnHint` goes. With the switch on and every method off, Other PCs says "Turn on a connection method to connect." / 「연결하려면 연결 방법을 하나 켜세요.」; an endpoint error is said by the switch row alone.
- A block (A1) wins over this: one bar, no lines per group.
- Changes ADR-0463 decision 2 as the page shows it (values editable while off). The daemon keeps accepting them: an agent's request and a phone's page do not change.

### A5. Grey groups are one shared part

`SettingsGroup` gets `off`. It sets one context that `Button`, `IconButton`, `Switch`, the fields and `RowMenu` items read as disabled, and one attribute the CSS dims text by (e-ink: no opacity, as `uiParts.css` says). A control can stay usable inside (`<StaysOn>`): the row menu. No screen dims by itself.

### A6. Small ones

- T-379: one hook for "what a copy came to", 1.5 s, restarted by a second press, a failure gone after the same time; the chat's button, `peerUi`'s and the row menu's Copy ID line use it (RES D).
- A knock or nearby row without a name has the ID end as its title; its second line then leaves the ID end out.
- Address lookup's second line: "The server gets this PC’s ID and relay address, and its operator can see its IP address." / 「켜면 ID와 릴레이 주소가 서버에 등록되고, 운영자가 IP를 볼 수 있습니다.」 (iroh's pkarr publisher sends relay addresses only: `PkarrPublisher` default filter `relay_only`.)
- Not changed, no outside basis: the tree's short state word beside the page's sentence.

## Part B — the settings window (T-378)

Applies only to a **settings window**: a pop-out whose only tab holds only the settings slot. Settings docked into another window follow none of this.

1. **Size:** 970 × 750 logical (RES A3) — *the user has the mock, answer open; one constant*. After the person resized it: the size it had last, remembered over close and restart (qBittorrent, RES A2 case 9). Maximized is not remembered as a size.
2. **Place:** centred on the window the request came from, 45 % of the free height above it, then moved whole into the work area of the monitor that holds most of that window; larger than the work area = cut to it (RES A4). The bus `settings.open` and a request with no window use main.
   - The asking window's rectangle = its normal bounds in the model; maximized or full screen = its monitor's work area; none known or on no monitor = the primary monitor's work area. So a minimized or hidden main needs no window getter.
3. **Seam:** `open_settings` takes `from: Option<&WindowLabel>` (the invoke passes the label of the webview that called, never an argument from the page). `WindowHost` gets `place_over(over: Option<WindowBounds or work area>, size) -> Option<WindowPlace>`, default `None` (phone, tests) = today's place; then `open_at`. The arithmetic is a pure function in `state/landing.rs`, physical position and logical size as its head demands, with the monitor's own scale.
4. **Gear pressed again:** forward only, not moved (all five products). If no part of its title row that can be grabbed is on a monitor, it is placed as new.
5. **Restore after a restart:** as saved, then pulled in and cut like 2.
6. **Minimum:** 580 × 480 page pixels while it is a settings window, reported by the page through the existing minimum report (the page knows its tabs); the shell never sets a minimum larger than the work area. With another tab in the window: today's minimum.
7. **Remembered size** lives in the shell's state file as one optional field beside the windows, written by the same saver. It never shipped in another form, so no migration.

## Units

| Unit | Holds | Files | After |
|---|---|---|---|
| 2a | A2, A3 daemon side | `crates/engram-dashboard-daemon/src/link/peer/**`, transport check functions | piece 1 |
| 2b | A1, A3 page side, A4 – A6 | `src/components/ui/`, `src/slots/settings/pcLink/`, `src/i18n/`, `src/components/slot/chat/CopyButton.tsx` | 2a |
| 3 | Part B | `src-tauri/src/`, `src/components/layout/titleRow/` | independent of 2; builds one after the other |

## Test plan

- 2a: approvals tests (each "not in this run" keeps the question listed, silent, answerable; accept after it works), one test per reason word through the command table.
- 2b: component tests per `state` word (bar, button, what is off), a refusal `blocked` draws nothing under fields, the switch-off table with phones on and off, the timer; the shared part's test that a control inside an `off` group takes no press by mouse, key or `__engramCmd`.
- 3: the pure function over a table (other monitor with another scale, small main, edge, work area smaller than the size, minimized, maximized, none), `open_settings` with a fake host (from, reuse, rescue, two calls at once), state file round trip.
- GUI (qa binding): isolated data folder, link off. New key → no lock (piece 1) · list edited outside by hand → bar → accept · "Not this run" → bar still ends it · switch off · bad server and port · copy · window cases on this PC's monitors. Results page = `test-result.html`.
- With the link on: home, rows in `docs/unverified-tests.md`.

## Decisions

| # | Decision | Kind |
|---|---|---|
| D1 | Size 970 × 750 | asked, mock shown |
| D2 | Remember size, not place | recommended to the user, no objection asked for; cheap to change |
| D3 | Bar once at the top; grey per group with one line | recommended to the user on the mock page, goes ahead without an objection |
| D4 | The question opens from the bar in a dialog, not as a card in This PC | Claude: the bar has to hold the one way out, and two places would say it twice |
| D5 | "Not this run" silences but does not hide | Claude: T-380 asks for an [Accept] that is always there |
| D6 | Known refusals show no English detail | user 2026-12-25 「에러는 그냥 코드로 하는게 좋음」 (T-228) |
| D7 | Turning the switch on still turns Local network on, also for a person who wants the relay only | kept (R31); with the methods grey while off that person has it on for a moment. To tell the user |

## Risks

- A5 touches every settings tab through shared parts: a control that forgets the context stays usable. The shared test covers the parts, and the daemon refuses anyway.
- Two fast presses of the gear: the lock already leaves one settings slot (`open_settings` head); the second must not place a window it then withdraws.
- The minimum report and the shell's widen-and-pull (ADR-0303) run at opening: both must agree with the place of B2, or the window jumps once.

## Review record

(none yet)
