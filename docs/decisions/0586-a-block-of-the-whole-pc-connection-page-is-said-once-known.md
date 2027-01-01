# ADR-0586: A block of the whole PC connection page is said once, known refusals are worded by the page, and its question never leaves the page

- Status: Accepted (2026-12-30, basis: user 2026-12-30 「현재 pc 밑으로는 다 회색? 느낌으로 되야되는거 아닌가?」, 「레이아웃이 왜저러냐고 저기 들어가는거 맞아?」, 「구지 이렇게 해야됨?」, 「다른곳 안했으면 구지 안해도 될것가틍ㄴ데」, 「실제 제품대로 해봐. 니말대로 회색 + 묶음마다가 좋다고 생각되면 그것도 나쁘지 않은듯.」, 「애초에 두줄이든 한줄이든 스크롤이 늘어나면 안되잖아」; user 2026-12-25 「에러는 그냥 코드로 하는게 좋음」; S100 TRD draft 4 review 2026-12-30, one family. Decisions 3, 6, 7, 8 and 10 are Claude's) · partly replaced by ADR-0592 (decision 9 on entries that come and go, and the dialog of those that ask in its rationale and consequences) · partly replaced by ADR-0593 (decision 5 on what stays usable in the menu of a listed PC) · partly replaced by ADR-0600 (decision 1 for a daemon that is not reached and decision 4 on a request asked again) · partly replaced by ADR-0606 (decision 9 on a state that changes by itself) · partly replaced by ADR-0607 (decision 4 on where and how a refusal without a typed reason is said)
- Related: Amends ADR-0519 (decisions 1 and 3 on reasons and the shown cause) · Amends ADR-0549 (decision 5 on what Not this run does and where it sits and decision 8 on the OS dialog) · Amends ADR-0463 (decision 2 as the page shows it) · Amends ADR-0548 (decision 2 for a refusal of the whole page) · ADR-0389, ADR-0585 (the trusted list) · ADR-0394, ADR-0410 (who answers, and where) · ADR-0507 (a question kept off the OS dialog needs a decision: decision 8) · ADR-0547 (the first-second hold) · ADR-0552 (phones share the endpoint) · `docs/process/S100-pc-connection-page/trd.md` part A · `docs/research/settings-window-and-blocked-page-2026-12-30.md` B, C, E · `docs/research/still-pages-and-active-pane-2026-12-30.md` 1 · `docs/research/feature-switched-off-google-microsoft-2026-12-30.md` · Amends ADR-0467 (decision 2 pace in the app) · Amends ADR-0468 (decision 2 list on the page and decision 3 pace in the app) · Amended by ADR-0592 (decision 9 on entries that come and go, and the dialog of those that ask in its rationale and consequences) · Amended by ADR-0593 (decision 5 on what stays usable in the menu of a listed PC) · Amended by ADR-0600 (decision 1 for a daemon that is not reached and decision 4 on a request asked again) · Amended by ADR-0606 (decision 9 on a state that changes by itself) · Amended by ADR-0607 (decision 4 on where and how a refusal without a typed reason is said)

## Context
While the trusted list was changed outside Engram the daemon refuses every change. The page showed that one cause four times, as an error of each connection method, with red frames as if the typed values were wrong, in Korean and raw English in one line, and with nothing that ended it. The question that ends it was gone: "Not this run" had taken it out of the list until the daemon restarts. Where a question did show, it stood squeezed in a settings row. With the switch off, what the switch governs looked usable. The page grew and shrank whenever another PC connected or dropped.

## Decision
1. **One cause for the whole page is said once, in the state line at the top of "This PC"**, with the button that ends it where a person can. What the daemon refuses then is off and grey with its values readable; no reason stands at the controls. While that line is on the screen, a refusal `blocked` is not drawn at its control; without it every refusal is drawn there.
2. **No question is answered inside the settings page.** The line's button opens the question in the approval popup's own dialog. Opened by a person it has no first-second hold, takes a question that was put off, and can be closed without an answer. An agent's request is asked by the approval popup only; the cards "Requests to confirm" are gone.
3. **While the state needs a human, one system question is always listed.** "Later" (10 minutes) and "Not this run" only silence it, for its kind and not for one request; the row says which (`later` | `run`).
4. **Refusals carry typed reasons** (`blocked`, `bad_value` + field, `name_taken`, `already_listed`, `own_id`, `list_not_writable`, `link_busy`), and so does the endpoint's failure (`bad_server`, `port_in_use`). For these the page has its own sentence and shows no English detail, but for `list_not_writable`. Any other keeps head, action and detail.
5. **With "Connect with other PCs" off, Other PCs, PCs nearby and the connection methods are off and grey**, with one line per group; the methods not while phones may connect. PCs nearby is emptied and says why. Copy ID and Remove stay. A method whose typed value has not landed stays usable, since the switch will not go on before it is corrected.
6. **While the page is blocked, an agent's request is listed but put forward on neither route**, but for a new key in `key_unreadable`. One on the screen when the block begins is withdrawn unanswered; all come forward when it ends.
7. **The requests waiting when a popup comes up follow each other at once.** Nothing is added to that set, and after its last answer no agent's request of any kind comes up for 60 s. System questions are exempt. The OS dialog keeps one question per kind a minute.
8. **The Windows dialog for a changed or damaged list says one sentence and where to go**, with [OK] only. Closing it is not an answer: the question stays open for the app, and the dialog does not come again in this run. The app dismisses it when it takes the questions, though any other open OS dialog stays.
9. **A state that changes by itself never changes the page's length**, on any settings page: its texts share one cell as tall as the longest. PCs and phones that ask stand behind one row that is always there; PCs nearby is a box of fixed height. The one exception is the state line of decision 1.
10. The daemon keeps accepting a method's values while the switch is off: only the page changed.

## Rejected alternatives
- **A bar at the top of the page for the block** (PowerToys, GNOME) — it moves everything below it; rejected directly by the user's rule of decision 9.
- **The card of the switch turned into the notice** — same height, but no product does it and the state is rare; rejected directly by the user.
- **An icon and the reason at every blocked control** (Chrome's managed settings) — the reason is the same everywhere, and nothing at a control can end it. weak, shown to the user as an alternative.
- **Hide the lists while the switch is off** (GNOME, ChromeOS and Android Bluetooth) — a listed PC could not be removed then. Grounds: code. Google's products split: ChromeOS multidevice greys and keeps "forget".
- **Grey without a word** (PowerToys) — the methods stand about 780 px below the switch, so the cause is out of sight. Grounds: measured (`link-off.png`).
- **`blocked` on every refusal of the store** — a save refused while the state is ready would vanish. Grounds: code (review).
- **Grey every method while off, without exception** — a refused server address could not be corrected, and the switch waits for it. Grounds: code (review, both families).
- **Every waiting request at once, without the pause** — an agent that asks again after each Deny would lock the window. Grounds: code (review; ADR-0467 decision 2).
- **[Accept] in the Windows dialog** (ADR-0549 decision 8) — it needs every PC with its ID on it; the user found it cluttered (「이건 뭐길레 번잡해」).

## Rationale
- Google's and Microsoft's guidelines: disable what depends on the switch and say why. Their products split, and the user chose this form for that case.
- Material and Syncthing: the error takes the place of the help line and says what is accepted.
- The one row for those who ask has no product precedent; it follows from decision 9.

## Consequences / invariants
- A new state word needs its line in `pageBlock`; an unknown one is a block without a button.
- A new reason goes into the vocabulary on `refused()`, the page's union and `prompts/engram-help.md` together.
- Nothing may take a system question out of the list while its state lasts.
- With the switch off a PC that asks can be ignored but not added, and the dialog says why; a phone can be added.
- A PC's warning is the daemon's own English: the wire does not tell two copies from a suspicion.
- The grey of a group ends at a dialog opened from it (`Modal` resets the context).
- Whoever changes the pace of decision 7 must keep a gap that an agent cannot fill (ADR-0467).
