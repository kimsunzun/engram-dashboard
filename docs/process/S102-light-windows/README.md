# S102 — "Presets…" and the reference graph open in a light window of their own

★The reference graph's part below is replaced by `trd.md` D17 / ADR-0594★: it opens in an ordinary window that docks.

Both went into an empty slot of the tab and refused when there was none. The user decided on 2026-12-30 that a screen opened from a menu does not belong into a slot: 「참조 그래프나 그런것들은 보통 팝업으로 따로 띄워야지」, 「구지 탭있는 전체 버전이 아니라 그냥 닫기만 있는 경량툴팁으로 띄우면 되는거잖아」. If the window is already open it is brought to the front.

- Branch: `v0.5.0/feat/light-windows`, cut from master on 2026-12-30.
- Earlier words of the user on the same screen: 2026-10-20 on the launch-blocked window 「단독 슬롯으로되야함. 왜냐하면 창 크기에 막히면 안되니깐. 그냥 독단적으로 툴팁같이 뜨면됨」.
- Changes ADR-0503 decision 7 (a refusal decided by Claude) and PRD S25 R30 ("one more even if one is already open").
- Mocks: `mocks.html` (the windows), `mocks-tree-window.html` (the tree in a window of its own). Guidance for `ui-rules.md`: `window-rules-draft.md`. How other apps do it: `docs/research/light-tool-windows-2026-12-30.md`.

## Decided by the user, 2026-12-30

- Preset window and graph window = A of `mocks.html`: a thin title row with the title and a close button, can be moved. 「얇은 제목 줄이 있는 창이 맞아보이고 이거 공용화 해야될것같은데?」, 「제목줄이 있는 큰 창은 추천이 맞아보이고」
- One shared frame, and the shared UI parts inside. The guidance in the UI rules is no order: 「나중에 똑같이 복사해서 만들지 말고 최대한 공용화 하라는거임」
- Place, for both: right of what was pressed, else left, else over the middle of the window that asked. No special place for the graph asked from the preset window; it may cover it. 「일단 프리셋창은 그냥 덮여도 됨. 근데 옆에 띄우고 자리 없으면 반대쪽으로 넘기는? 그런룰이라는거지? 다 안되면 그냥 가운데?」 ★ The pictures of the graph in `mocks-tree-window.html` still say "narrower than the graph"; this order replaces that.

## Main's defaults, told to the user, not objected to

- Open again = brought to the front where it stands; one preset window per agent, one graph window. A press elsewhere does not close them; Esc does.
- The place is not remembered. No detail card in the preset window; a double click goes to the item in the library. The launch-blocked window gets the same title row.
- The owner is the tab window it was asked from: minimized and closed with it.

## For the TRD

- Map of the code (windows, commands, LLM answers, tests, phone): `code-map.md`.
- `origin/v0.5.0/fix/pc-connection-page` (S100) changes `ports.rs`, `settings_screen.rs`, `placement.rs`, `popout.rs`, `AgentList.tsx` and has reusable placement with work areas (`WindowHost::place_over`, `on_a_monitor`, `state/landing.rs`): take it in first if it is on master by then.
- Seen while reading, not tried: today's block window is placed without leaving out the taskbar (`placement::monitors`); "hide all windows" may leave it on the screen (`ui_windows`).
- The shared tooltip of the app is T-391: not part of this topic's first step, but it is to stand on the same placement.
- `trd.md`: Implemented, 2027-01-01 (D17 the docking graph, D18 the title row). What QA saw: `S102-light-windows/test-result.html` in the repository `engram-dashboard-qa`. Start there; it says what not to read again.
