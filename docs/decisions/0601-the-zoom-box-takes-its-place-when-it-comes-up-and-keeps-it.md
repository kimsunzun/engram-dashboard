# ADR-0601: The zoom box takes its place when it comes up and keeps it on the screen until it goes, also over a notice band

- Status: Accepted (2027-01-01, basis: user decisions quoted below)
- Related: Amends ADR-0595 (decision 4 and the first consequence: where the box stands) · ADR-0589 · ADR-0287 (the notice layer) · ui-rules R14, R52

## Context
The box stood under the notice bands and went down as they and the title row grew with each further zoom, so that a pointer on its way to an X did not land on it. Three rounds of fixes went into that. On the result page the user asked to look at how others do it: 「다른데 확인해봐 저 확대축소가 움직이지는 않을것같은데? 그리고 어차피 놔두면 사라질거라서 x하고 구지 겹치는거 신경 안써도 되고」, and decided: 「ㅇㅇ 띠가 생기든 뭘하던 확대축소 UI가 이동되면 안됨.」

## Decision
1. **The box takes its place when it comes up**, at the top right under the title row, and **keeps it on the screen until it goes**: no band, no further zoom step, no pointer that comes or leaves moves it. When it comes up again it takes a fresh place.
2. It may lie over the X of a notice band and, after a long turn of the wheel, over the window's close button. It goes by itself after 1.5 s, 5 s after one of its buttons.
3. The place is one on the screen and not in the window: the shell widens the window for a larger zoom and at the screen's edge moves it, and [+] must stay under the pointer then too.

## Rejected alternatives
- **Under the notice bands, going down with them until the pointer is on it** (as built for ADR-0595) — rejected directly by the user.
- **A place in the window instead of on the screen** — the box would slide from under the pointer when the shell moves the window for a larger zoom. Grounds: code (`fit_min_width`, `fit_settings_min` of `landing.rs`).

## Rationale
- Chrome's box is no part of the page, so a zoom does not move it (ADR-0595 decision 4). Whether an info bar moves it was not looked up.

## Consequences / invariants
- What is drawn at the top right of a window need not make room for the box.
- The page is not told of a move of its window, so the box reads where the window is while it is up. Without that the box moves with the window.
