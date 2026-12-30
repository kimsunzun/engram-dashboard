# ADR-0596: A window's zoom is one of Chrome's 17 percentages, and the zoom box always shows the zoom its window has

- Status: Accepted (2026-12-31, basis: user decisions quoted below; the source of Chrome read on 2026-12-31; decisions 2, 3 and 5 are Claude's)
- Related: Amends ADR-0578 (decision 2: the zoom steps are the 17 percentages of Chrome, not 1.2^level) · Amends ADR-0589 (decision 1 on what an agent changes while the box shows, decision 3 on the ten steps) · ADR-0595 (the box) · ADR-0398 (no migration for a format that no `v*` tag shipped) · ADR-0055 (LLM control) · `docs/research/zoom-percentage-default-2026-12-30.md` A2

## Context
The zoom went in steps of a fifth (58, 69, 83, 100, 120 … 299 %). Since the percentage is shown, the odd numbers are seen by the person. The user, who measures the zoom by Chrome, chose its steps: 「크롬 단계로 하면 될듯.」 And while the box showed 120%, an agent could set the window to 144% and the box went on saying 120%: 「뭔소리야? 동기화 되는게 맞지 않나?」

## Decision
1. **The steps are Chrome's 17**: 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500 %. The keys, Ctrl+wheel, the box and the drop-down of the default zoom all use them.
2. **The percentage is the zoom itself**, in the model, in `state.json`, on the wire and in the setting; the factor is the percentage / 100. There is no level number any more. A saved value that is no step opens the window at 100%.
3. `window.setZoom` takes a percentage; one between two steps becomes the nearest step, one out of range the nearest end.
4. **The box always shows the zoom its window has**, whoever changed it. A change by an agent or a setting while the box shows puts the new number in and starts its time again. It never brings the box up.
5. The old `zoom_level` of a `state.json` is not read: no `v*` tag shipped it (ADR-0398).

## Rejected alternatives
- **Keep the ten steps of 1.2^level** (VS Code) — the numbers read as odd, and near 100% the steps are wide. Shown to the user, who chose Chrome's.
- **Keep a level number beside the percentage** (index into the list) — a second name for the same thing in the file, the wire and the help. Grounds: code.
- **Any percentage in `window.setZoom`** — the next key press would have to jump to a step, and "stands at the default" (ADR-0589 decision 4) compares steps. Grounds: code.
- **The box keeps the number it came up with** — Claude's proposal to leave it; rejected directly by the user.

## Rationale
- Chrome: `components/zoom/page_zoom_constants.cc` (the list), `zoom_view_controller.cc` `RefreshIfShowing` (a change while the bubble shows refreshes it).

## Consequences / invariants
- The list stands in `src-tauri/src/layout/zoom.rs`; the setting's choices and the page's follow it, and a test holds them together.
- At 400 and 500 % a page is a fifth of the window wide: a new screen is not expected to fit there, but must scroll or be cut off, not break (the user on cut-off values: 「그냥 잘리면 되는거잔항」).
- ADR-0589 decision 4 (a window zoomed by hand keeps its zoom when the default changes) was confirmed by the user on 2026-12-31 and is no longer pending.
