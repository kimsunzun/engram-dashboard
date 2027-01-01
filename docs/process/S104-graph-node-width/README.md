# S104 — The reference graph's columns fit their text; the light windows lose the title icon

Two remarks of the user on the test result page of S102 (2027-01-01): 「노드가 쓸데없이 너무 커서 공간을 많이 차지하는것 같음.」 and 「아이콘이 있으면 더 좋긴하지만 무조건 넣기엔 애매하네 프리셋 아이콘도 저게 맞는지도 잘 모르겠고.」 No PRD or TRD: the decisions are in the ADRs.

- Branch: `v0.5.0/feat/graph-node-width`, cut from master on 2027-01-01.
- Node width: ADR-0609. Picture of the three ways, with made-up names: `node-width.html`. Research: `docs/research/graph-node-size-2027-01-01.md`.
- Title icon: ADR-0610. Research: `docs/research/small-window-title-icon-2027-01-01.md`.
- Implemented 2027-01-02. What QA saw: `S104-graph-node-width/test-result.html` in the repository `engram-dashboard-qa`. Older faults found on the way: T-406, T-407.
- Left as it is: the preset symbol (lucide `Layers`) in the library and the preset editor. No product was found that uses it for presets; the nearest known one, sliders (Unity), is already our settings symbol, so changing it means changing both.
