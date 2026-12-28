# S92 - stopping an agent asks while it works

"Stop agent" ends the agent's whole process at once: the running turn, its subagents and the commands it started. The user (2026-12-28) wants to be asked first when the agent is really working, and red kept for what removes something.

- **User, 2026-12-28:** 「실제 작업중일때만 물어봐야되는거잖아」 · 「일단 채팅은 하면 되는데 터미널은 음.. 다른데는 어떻게 했는지보고 처리해. 정 뭐하면 버튼을 빼도 되고.」 · 「저 Stop agent는 빨간색으로 할 정도까지는 아닌 느낌」 · 「새 id 키 만들기에서 빨간거 이거 관례 맞음?」
- **Also here:** "되돌릴 수 없습니다." gets its subject (two confirms).
- **Decided:** ask only while the agent really works; a chat agent = while its turn runs; Stop has normal text and keeps its place; no question when it is idle.
- **Terminals:** stage B, measured first, with a TRD of its own (`trd.md` §4). Research: `docs/research/stop-confirmation-and-working-signal-2026-12-28.md`, `docs/research/osc-7501-through-conpty-2026-12-28.md`.
- **Same branch:** the user's feedback on the S79 screens (`ui-feedback-2026-12-29.md`; ADR-0572, ADR-0573).
- **Built so far:** the colours and the wording (43b3a187b, 37d7d72ad) and the feedback batch, reviewed and tested together 2026-12-29; the question before Stop for chat agents (ADR-0576).
- **Follows:** S79 (ADR-0546 decision 7, ui-rules R34 and R42).

## TRD files

- `trd.md` - the question before Stop: stage A (chat) implemented 2026-12-29; stage B (terminals) handed over, measured first.
- `trd-terminals.md` - stage B, terminals: written 2026-12-29, in review, not built.
