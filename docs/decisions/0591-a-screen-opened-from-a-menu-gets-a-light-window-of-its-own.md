# ADR-0591: A screen opened from a menu gets a light window of its own, and one shared part owns those windows

- Status: Accepted (2026-12-30, basis: user decisions of 2026-12-30 for decisions 1, 2 and 3, quoted there; decisions 4 to 9 are main (Claude) decisions, of which decision 4, the owner and the menu choice were told to the user without objection; design review by Claude and Codex passed 2026-12-30) · partly replaced by ADR-0594 (decisions 1 4 6 8 and 9 for the reference graph) · partly replaced by ADR-0599 (decision 2, the look of the title row)
- Related: Amends ADR-0503 (decision 7, on a PC the graph window opens instead of the refusal) · Amends ADR-0502 (decisions 9 and 10, windows and commands of the light window part and how a graph comes forward) · Amends ADR-0497 (decision 4, the NoWindow close waits for running edits) · Amends ADR-0499 (decision 1, light windows in the window check and agentPresets.open off the list) · Amends ADR-0493 (decision 5, the graph window is chosen outside the shared chooser) · ADR-0302 (decision 9, a window label carries the run marker) · ADR-0447 (kept, no UI means refused) · ADR-0006 (no OS call under the layout lock) · ADR-0427 (reference graph) · PRD `docs/process/S25-preset-library/prd.md` R30 · SD17 · `docs/process/S102-light-windows/README.md` · `docs/process/S102-light-windows/trd.md` D1 to D15 · `docs/research/light-tool-windows-2026-12-30.md` · Amended by ADR-0594 (decisions 1 4 6 8 and 9 for the reference graph) · Amended by ADR-0599 (decision 2, the look of the title row)

## Context
"Presets…" and "Show in reference graph" filled an empty slot of the tab. With no empty slot the graph was refused (ADR-0503 decision 7). A separate window existed only for a blocked launch: no title row, not movable, with a ledger of its own.

## Decision
On a PC:
1. **A screen opened from a menu opens in a light window, not in a slot** (user 「참조 그래프나 그런것들은 보통 팝업으로 따로 띄워야지」, 「구지 탭있는 전체 버전이 아니라 그냥 닫기만 있는 경량툴팁으로 띄우면 되는거잖아」). First the agent presets and the reference graph; the launch-blocked window joins them. This changes PRD S25 R30 ("one more even if one is already open").
2. **One shared frame: a thin title row with the title and ×, movable** (user 「얇은 제목 줄이 있는 창이 맞아보이고 이거 공용화 해야될것같은데?」, 「제목줄이 있는 큰 창은 추천이 맞아보이고」). A new kind gives title, size and content and copies nothing (user 「나중에 똑같이 복사해서 만들지 말고 최대한 공용화 하라는거임」). Esc closes it, a press elsewhere does not (main's default, told to the user, no objection).
3. **Place: right of what was pressed, else left, else over the middle of the window that asked** (user 「옆에 띄우고 자리 없으면 반대쪽으로 넘기는? 그런룰이라는거지? 다 안되면 그냥 가운데?」). Kept free (main's reading of "what was pressed") = the row for presets and launch-blocked, the whole asking window for the graph. The graph may cover the preset window (user 「일단 프리셋창은 그냥 덮여도 됨」).
4. **One preset window per agent, one graph window.** Open again = brought forward where it stands, never closed and rebuilt. The place is not remembered.
5. **One shell part owns every light window:** ledger, turns, placement, closing. It keeps the promises of ADR-0497 (one show at a time per key, "reused" only for a window found open). Labels are `light-<run marker>-<n>`; the kind comes from the ledger, not from the label.
6. **The owner is the tab window it was asked from.** A light window passes its own owner on; for an LLM it is main. An open window keeps its owner whoever asks next; a minimized or hidden owner is raised first, except by an LLM's `referenceGraph.show`, which raises nothing that is open.
7. **One way to close**, for ×, Esc, `window.close` and the `NoWindow` answer: the page finishes the edits already sent, then closes. A failed edit keeps the window open. A second request closes at once. A folder typed but not applied is dropped.
8. **A person's menu always opens the graph window, also when a graph stands in a slot. An LLM gets the graph touched last**, else the first graph slot, else the window (`viewer=window` asks for it). The shell chooses, outside the shared chooser of ADR-0493.
9. **The commit point of a graph request** is the step under the layout lock that checks the deadline, chooses the viewer and stores the request with it. For a new window the entry goes in there, before the build. After it nothing asks the deadline again.

The phone is unchanged: it has no other windows, so both screens still go into an empty slot, with the refusal of ADR-0503 decision 7.

## Rejected alternatives
- **No title row, as the launch-blocked window had, or the graph's tool row as the title** — the user chose the title row from the mocks. Grounds: weak, rejected directly by the user.
- **A popup at the row that closes on a press elsewhere** — same choice from the mocks. Grounds: weak, rejected directly by the user.
- **The graph always centred on the window that asked, as VS Code, JetBrains and Chrome do** — a 960 px graph over a narrow tree window hides the tree from which the next agent is picked. Grounds: quantitative (tree 325 px in the research report); the user's order puts the middle last.
- **Main as the owner of all** — the windows of a tree that stands alone would vanish when main is minimized. Grounds: Win32 owned-window rules.
- **Close and rebuild a window under the owner that asks now** (Windows cannot change an owner later) — it would not stay where it stands, and running edits could be lost. Grounds: code, decision 4.
- **The bus for "Go to location" to an agent's tree row** — a bus call always goes to main and moves no focus, but the row may be in the graph window's owner. A shell invoke does it. Grounds: code.

## Rationale
- With one owner the race fixes of ADR-0497 hold for every kind instead of being made again per window.
- An LLM keeps to the graph the user is looking at, so exactly one viewer changes; a person who pressed a menu expects the window.
- A typed folder is not applied on close because a half-typed path may name a wrong folder.

## Consequences / invariants
- ★A new light window is a new kind of the shared part★: no second ledger, frame or placement.
- ★A closing window keeps its ledger entry until the main-thread step that issues the destroy★: otherwise a show in between finds a dying window or opens a second one. A show that comes meanwhile cancels the close.
- ★No OS window call under the layout lock★, and every removal names the label: a late `Destroyed` of an earlier window must not take the entry of a new one.
- Edits still running are lost on a second close, when the owner closes, on "Close windows" and when the process is killed.
- Light windows have no keymap: zoom keys do not work in them, and graph keys the user changed do not apply there.
- `layout.setSlotContent` still puts either screen into a slot, and `agentPresets.open` with an area still fills that area.
- Not yet tried when this was written: whether Windows shows a new window whose owner is minimized or hidden, and an owned window with the pop-outs' frame (TRD, Risks).
