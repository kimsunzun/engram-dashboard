# ADR-0572: The tab row takes Chrome's own sizes: visible tab 34, row 40, also when maximized

- Status: Accepted (2026-12-29, basis: user decisions 2026-12-29 on a drawing beside a capture of Chrome 157; the drop zone, the press area above a maximized tab and the light separator are Claude's)
- Related: Amends ADR-0298 (decision 3 separator size and decision 5 close and new-tab button sizes) · Amends ADR-0303 (decision 2 tab bar and top margin sizes and decision 6 left end of the tab-bar zone) · ADR-0546 (decision 3 dark bar colours, decision 8 light and e-ink) · `docs/process/S92-stop-asks/ui-feedback-2026-12-29.md` (item 1) · `docs/conventions/ui-rules.md` R45 · `docs/conventions/ui-conventions.md` C54 · `src/components/layout/titleRow/metrics.ts` · `src/components/layout/tabStrip/layout.ts`

## Context
ADR-0298 scaled Chrome's constants by 28/34, because the tab was 28 px high. On the built screens the user found the row low (「여기서 탭이 좀 낮은것 같은데 높이는게 좋을듯?」) and the × too far from the tab's right edge (「x 버튼이 좀더 오른쪽에 붙는게 자연스러워 보이는데?」). A first drawing at 34 px still looked wrong to them (「아 뭔가 구글에 비해서 어색하네.」), so the details were drawn again from a capture of a real Chrome window. They took that one (「ㅇㅇ 세부를 맞춘걸로 하고」).

## Decision
1. **Heights:** the visible tab is 34 px, 6 px of bar show above it, the row is 40 px. Maximized is the same: the row no longer changes height.
2. **Left end:** 12 px are empty before the first tab, and its left flare is drawn there.
3. **Close button:** the circle stays 22 px, the × is 13 px with stroke 3 (lucide units), and the head's right padding is 5, so the glyph and not the circle ends 12 px from the tab's edge.
4. **New-tab button:** circle 28 px, icon 16 px.
5. **Separator:** 1 x 16 px, #4e4e4e in dark. Light has #bababa for the same contrast on the bar, about 1.5:1 (Claude; the user has not seen it). e-ink keeps its black one (ADR-0546 decision 8).
6. **Unchanged:** the colours of the bar and the tabs, the tab width of 160 px, no icon in a tab, and the separator after the last tab.
7. **The 12 px count as the tab bar's drop zone** (Claude), so a tab dragged to the window's left edge is not detached.
8. **While maximized, a head also takes a press in the 6 px above it** (Claude), so the top edge of the screen still chooses the tab.

## Rejected alternatives
- **Keep 28 px and the scaled constants (ADR-0298)** - the user found the row low. Rejected directly by the user.
- **Chrome's tab colours too (dark row, light active tab)** - Chrome's active tab runs on into its toolbar; we have none below, so the tab would seem to float. The user chose the details only.
- **Chrome's condensed row without the top margin when maximized (ADR-0303)** - the row would change height on maximizing. Weak (Claude); the drawing the user took has one height.
- **The first drawing: × at 16 px by Chrome's constant** - the glyph in the capture is about 8 px and bolder. Grounds: measured on the capture.

## Rationale
- Chromium `layout_constants.cc`, `tab_style.cc`, `views/tabs/tab.cc`, and a capture of Chrome 157 (2026-12-29).

## Consequences / invariants
- `titleRow/metrics.ts` and `tabStrip/layout.ts` hold the values. The minimum active tab width (45) and the minimum window size are computed from them and are never written by hand.
- The empty 12 px are padding of the tab bar, not part of its row: x 0 of the row is still the first tab, and the reorder geometry relies on that.
- ADR-0298's other decisions stand, and so does the right end of the drop zone in ADR-0303 decision 6.
