# S92 - stopping an agent asks while it works

"Stop agent" ends the agent's whole process at once: the running turn, its subagents and the commands it started. The user (2026-12-28) wants to be asked first when the agent is really working, and red kept for what removes something.

- **User, 2026-12-28:** 「실제 작업중일때만 물어봐야되는거잖아」 · 「일단 채팅은 하면 되는데 터미널은 음.. 다른데는 어떻게 했는지보고 처리해. 정 뭐하면 버튼을 빼도 되고.」 · 「저 Stop agent는 빨간색으로 할 정도까지는 아닌 느낌」 · 「새 id 키 만들기에서 빨간거 이거 관례 맞음?」
- **Also here:** "되돌릴 수 없습니다." gets its subject (two confirms).
- **Decided:** ask only while the agent really works; a chat agent = while its turn runs; Stop has normal text and keeps its place; no question when it is idle.
- **Terminals:** stage B, measured first, with a TRD of its own (`trd.md` §4). Research: `docs/research/stop-confirmation-and-working-signal-2026-12-28.md`, `docs/research/osc-7501-through-conpty-2026-12-28.md`.
- **Same branch:** the user's feedback on the S79 screens (`ui-feedback-2026-12-29.md`; ADR-0572, ADR-0573).
- **Built so far:** the colours and the wording (43b3a187b, 37d7d72ad) and the feedback batch, reviewed and tested together 2026-12-29; the question before Stop for chat agents (ADR-0576).
- **Follows:** S79 (ADR-0546 decision 7, ui-rules R34 and R42).

## How it was decided

Choices the user made by looking at a comparison page. Open the page to see what they saw; the values built are in `ui-feedback-2026-12-29.md`.

- **How faint the unrelated nodes of the reference graph are** (2026-12-29) - [graph-dimming.html](graph-dimming.html)
  - Problem: 「비활성된 노드? 가 너무 흐릿한데?」 They were drawn at 20%.
  - Shown: 20% (now) · 30% (GitLab) · 50% (Grafana), then 35% and 40% when the user asked for them.
  - Recommended: 50%, then 40%, where the names become readable.
  - Chosen: 30%, against the recommendation, settled together with the node look below.
- **How a node stands out from the background** (2026-12-29) - [graph-nodes.html](graph-nodes.html)
  - Problem: 「노드가 뭔가 배경하고 색이 같아서 그런가 구분이 잘 안되는 것같은데」
  - Shown: now · n8n (lighter node and border) · Blender (a header in the colour of the kind; no longer on the page), then two steps between now and n8n, each at 30%, 35% and 40%.
  - Recommended: Blender's header at first; at the end the step just below n8n, with 30%.
  - Chosen: 「n8n이 깔끔해보이는데?」, then 「30프로에 살짝 옅게 하자.」 - the step just below n8n.
- **Height and details of the tabs** (2026-12-29) - [tab-height-vs-chrome.html](tab-height-vs-chrome.html)
  - Problem: 「탭이 좀 낮은것 같은데」, and of the first drawing at Chrome's height 「뭔가 구글에 비해서 어색하네」.
  - Shown: a capture of Chrome beside three drawings: the first one · the details matched to Chrome · Chrome's colours too.
  - Recommended: the details matched, our colours kept.
  - Chosen: 「세부를 맞춘걸로 하고」

## TRD files

- `trd.md` - the question before Stop: stage A (chat) implemented 2026-12-29; stage B (terminals) handed over, measured first.
