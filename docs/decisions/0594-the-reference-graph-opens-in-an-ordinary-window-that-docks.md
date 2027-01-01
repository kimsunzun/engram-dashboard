# ADR-0594: The reference graph opens in an ordinary window that docks, with a compact title row while it is alone

- Status: Accepted (2026-12-31, basis: user feedback of 2026-12-31 for the docking and for no tabs, quoted below; the compact row's details and decisions 2 to 7 are main (Claude) decisions; design review by Claude passed 2026-12-31; not yet built when this was written) · partly replaced by ADR-0599 (decision 2, an icon before the title, and the consequence that the row keeps the usual height)
- Related: Amends ADR-0591 (decisions 1 4 6 8 and 9 for the reference graph) · Amends ADR-0303 (decisions 1 to 3, the title row of a pop-out that holds only the graph) · Amends ADR-0300 (decision 5, no number in the compact title row) · Amends ADR-0493 (decision 5, the graph is chosen by the shared chooser again) · ADR-0587 (the settings window, whose opening core is shared) · ADR-0427 (reference graph) · ADR-0006 (no OS call under the layout lock) · `docs/process/S102-light-windows/trd.md` D17 · `docs/research/graph-window-dockable-or-light-2026-12-31.md` · `docs/conventions/ui-rules.md` R60 · Amended by ADR-0599 (decision 2, an icon before the title, and the consequence that the row keeps the usual height)

## Context
ADR-0591 gave the reference graph a light window: a title and ×, no tabs, no docking. It was built. On the test page the user marked it as a problem: 「탭이 끌어지고 도킹이 되면 될듯」. Before that: 「참조그래프는 메인 기능이잖아」. The look without tabs was liked: 「구지 탭 지저분하게 없어도 될것같아서」. The agent presets stay in a light window: 「프리셋 팝업은 탭이 있는게 이상함. 애초에 그냥 잠깐 보는거니깐」.

## Decision
On a PC (the phone is unchanged):
1. **The graph opens in an ordinary pop-out** with one tab that holds only the graph. It docks, has no owner window and comes back after a restart, like any pop-out.
2. **A compact title row while a pop-out holds one tab with only the graph:** the title at the left, × at the right, nothing else (no tab shape, `+`, gear, window number, minimize or maximize). The title is the tab's drag source. The empty part moves the window; a double press there maximizes and restores. A second tab or a split brings the usual row back, and the other way round.
3. **The drop zone of the compact row ends at the title's right edge.** A tab dropped there joins the window.
4. **Place: beside the window that asked, else over its middle**, by the rule of ADR-0591 decision 3, which stays.
5. **For a person, a graph open anywhere comes forward** with the new node, in a slot or a window: the one touched last, else the first. Only with none open does a window open.
6. **For an LLM the same graph is chosen, and nothing that is open changes but the graph's content:** no tab switch, no raise, no focus, no collapse of an expanded slot. With none open the window opens without taking the foreground.
7. **The commit point for a new window** is the check under the layout lock that the deadline holds and no graph is open. The lock is let go for the build. Then, under one insert lock, the shell looks again: it fills the new slot and stores the request, or, if a graph appeared meanwhile, stores the request there and withdraws the new window. A failed build stores nothing.

**The rule for the next screen** (a default, not an order): looked at for a moment and closed = a light window. A main feature one may keep beside other things = an ordinary window that docks, compact while it is alone.

## Rejected alternatives
- **The light window that cannot dock** (ADR-0591, built) — the user changed it on the test page. Grounds: rejected directly by the user.
- **An ordinary tab row with one tab** — clutter: 「구지 탭 지저분하게 없어도 될것같아서」. Grounds: weak, rejected directly by the user.
- **A light window with a "dock" button** — two window kinds and a conversion for one view. Grounds: weak (cost only).
- **The whole row as drop zone** — ADR-0303 decision 6: only where the tabs are. Grounds: rejected directly by the user (2026-10-26).
- **All light windows dockable** — presets are only looked at for a moment (quote in Context). Grounds: weak, rejected directly by the user.

## Rationale
- Most tools read for the research report let their graph view dock; none was found with a fixed window that cannot dock. That Unreal's Reference Viewer docks was not confirmed.
- One window kind with a quiet row gives both the clean look and the docking.
- Every graph viewer is a slot again, so the shared chooser of ADR-0493 covers all of them.

## Consequences / invariants
- ★The compact row is a mode of the usual title row★, not the light window's frame. It keeps the usual height, so nothing jumps at a change.
- ★The minimum window width is that of the usual row in both modes★: otherwise a second tab lands in a window too narrow for its row.
- ★The second look and the store share one lock★: otherwise two graphs open, or a request goes to a window that is withdrawn.
- The window keeps its number; only the marker is hidden. ADR-0300 decision 5 and ADR-0303 hold for every other window, the settings window too.
- The light kind for the graph and `viewer=window` go. Presets and launch-blocked windows stay as ADR-0591 has them.
