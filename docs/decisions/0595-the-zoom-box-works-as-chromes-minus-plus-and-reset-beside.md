# ADR-0595: The zoom box works as Chrome's: minus, plus and Reset beside the percentage, held while the pointer is on it

- Status: Accepted (2026-12-31, basis: user decisions quoted below; the source of Chrome read on 2026-12-31; decisions 4 and 6 are Claude's) · partly replaced by ADR-0601 (decision 4 and the first consequence: where the box stands)
- Related: Amends ADR-0589 (decisions 1 and 2: the box has -, + and Reset, holds under the pointer and takes a press) · Amends ADR-0578 (decision 1: Ctrl+wheel zooms the window too) · ADR-0568 (the bar for a convention) · ui-rules R23, R45, R52 · `docs/research/zoom-percentage-default-2026-12-30.md` A2 · Amended by ADR-0601 (decision 4 and the first consequence: where the box stands)

## Context
The box after a zoom key showed the number alone, because 「비율 수동조절? 은 옵션에 있는게 맞아보이고.」 was read as "no buttons". The user looked at Chrome beside it and decided: 「어쨋든 크롬하고 동일하게 하면 될듯.」 They also zoom with the wheel: 「그리고 난 컨트롤 휠로 확대 축소하는데 그것도 넣음?」

## Decision
1. **The box is "120%", [-], [+], [Reset]** (Korean 초기화), in this order. No magnifier icon and no field to type in: Chrome's number is a label, and the user left the icon out. A button does what its key does, in this window only.
2. **Time as in Chrome `zoom_bubble_view.cc`**: 1.5 s; the pointer on it or the focus in it stops the time, leaving starts it again in full; after one of its buttons was pressed the time is 5 s until the box goes. A button never closes it.
3. A press elsewhere in the window closes it, and so does typing. Neither is taken from what it was meant for. The box takes no focus, also not when a button is pressed with the pointer: a terminal goes on getting the keys.
4. **The box has the same size at every zoom and does not move while its buttons are used.** Chrome's is no part of the page; ours is, and would slide [Reset] under a pointer that presses [+] again.
5. **Ctrl+wheel zooms the window**, one step a notch, as Chrome does, also over a terminal, whose program does not get it. The box shows as after a key.
6. Over the reference graph Ctrl+wheel stays the graph's own zoom, as a page that handles the wheel itself keeps it in Chrome. Nothing under a dialog, as the keys.
7. The unit stays one window (ADR-0578). Chrome's is a site, which this app does not have.

## Rejected alternatives
- **The number alone** (ADR-0589) — the user decided for Chrome's box.
- **A field to type a percentage** — Chrome has one in its PDF viewer only; a window's zoom is a step (ADR-0578, ADR-0596).
- **No Ctrl+wheel, as in VS Code** (ADR-0578 decision 1, products split) — the user uses it and named Chrome as the measure.
- **The shared popup hook** (`usePopup`, ui-rules R23) — it takes the focus and Esc from the terminal, and the box comes unasked.

## Rationale
- `ZoomBubbleView`: `kBubbleCloseDelayDefault` 1.5 s, `kBubbleCloseDelayLong` 5 s, `OnMouseEntered` / `OnMouseExited`, `ButtonPressed`, a `Label` for the number.

## Consequences / invariants
- What else is drawn at the top right of a window must leave room for a box that takes presses for 1.5 s or more.
- A new surface that zooms by itself on Ctrl+wheel must keep the event from the window, as the graph does.
