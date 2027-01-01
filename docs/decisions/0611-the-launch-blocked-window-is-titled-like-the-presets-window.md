# ADR-0611: The launch-blocked window is titled like the presets window

- Status: Accepted (2027-01-02, basis: user decision of 2027-01-02 on a proposal of main (Claude), quoted below)
- Related: ADR-0497 (the launch-blocked window) · ADR-0591 (light windows) · ADR-0610 (no icon before the title) · `docs/conventions/ui-rules.md` R60 · `docs/research/window-after-the-problem-is-solved-2027-01-02.md` · `docs/process/S105-graph-and-window-bugs/blocked-window-after-repair.html`

## Context
The window that opens when an agent's start is refused was titled "Launch blocked - <agent>". Repairs in it apply at once and the red reasons vanish, but the title went on saying that the start is blocked (T-374). The user asked whether that title is a custom at all, and whether it is not enough that the red lines go: 「탑바 실행막힘이 관행인지 보고, 이제 시작 할 수 있습니다? 그냥 빨간색만 없애면 되는거아님?」

## Decision
1. **The title is "Presets - <agent>", the one of the presets window, from the moment the window opens** (user 「ㅇㅇ 그렇게 하던지. 관행에 안벗어나면 그렇게하면 될듯.」). It does not change with the state.
2. **The problem stands only in the content**: one red line per reason, which vanishes as it is solved. No success text, no start button; the window does not close by itself. The person starts the agent again from the tree.
3. It stays a kind of its own (what can be edited in it, place, one per agent, what agents are told).

## Rejected alternatives
- **The window closes itself** at the last repair (Unity's Safe Mode) — the person may still be editing the folder or the presets in it. Grounds: weak (products differ).
- **A text that the agent can be started now** (VS Code, GitHub, OBS show a solved state) — 「그냥 빨간색만 없애면 되는거아님?」 Grounds: weak, rejected directly by the user.
- **A [Start] button in the window** (JetBrains' Run, Zed's Retry) — not needed once the reasons are gone; the tree has it. Grounds: weak, shown to the user, who chose the plain way.
- **Keep "Launch blocked"** (Unity's "Exit Safe Mode blocked") — wrong as soon as the problem is solved in the open window. Grounds: weak (guideline and products), rejected directly by the user.

## Rationale
- Microsoft's Win32 guide: "Use the title to identify the command or feature from which the error originated", "Don't use the title to explain or summarize the problem".
- JetBrains, the nearest case: a refused start opens "Edit Configuration", and the error line in it just goes when it is solved.
- The content is the editor of the agent's folder and presets, as in the presets window.

## Consequences / invariants
- ★No light window names a problem in its title★: the title outlives the problem.
- Both windows open for one agent have the same title; agents tell them apart by `kind`.
- The phone's dialog keeps its heading "Launch blocked" until the phone's screens are reworked.
