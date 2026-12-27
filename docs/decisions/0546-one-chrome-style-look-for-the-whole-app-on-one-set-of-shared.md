# ADR-0546: One Chrome-style look for the whole app on one set of shared parts, dark background #1f1f1f, dialogs dimmed 50%

- Status: Accepted (2026-12-27, basis: user decisions 2026-12-27 recorded in `docs/conventions/ui-rules.md` R25 – R30, R34 + S79 TRD review passed (full, Claude + Codex, third reviewer) 2026-12-27; the 50% dim, the light and e-ink values and the token list are Claude's, on the user's rule that an outside basis is enough)
- Related: Amends ADR-0298 (decision 1 dark bar and active tab colours and decision 6 dark inactive tab text) · Amends ADR-0518 (decision 2 row buttons and decision 3 dimming value) · ADR-0168 (light and e-ink bar principle, tree selection background) · ADR-0261 (the usage popup's table) · ADR-0484 (shared Modal) · ADR-0493 (shared client parts) · ADR-0542 (notice bands) · `docs/conventions/ui-rules.md` R25 – R30, R32, R34 · `docs/conventions/ui-conventions.md` C19 – C21 · `docs/process/S79-chrome-ui/trd.md` (§2, §3, §7, D5) · `docs/process/S37-multi-daemon/ui-all-chrome-style.html` · `docs/research/settings-page-visual-structure-2026-12-27.md` · `docs/research/dialog-look-and-approval-2026-12-27.md` · `docs/research/undrawn-screens-2026-12-27.md` · tracking T-298

## Context
The screens were drawn one by one: each settings tab, dialog and popup had its own cards, buttons, borders and spacing. In the dark theme the parts of a settings page ran together (pane #0a0a0a, section lines 1.28:1, selected tab 1.07:1, tracking T-298 (2); user 「디자인 경계? 가독성이 없어보이는데?」), and ordinary buttons drew more attention than what they sat beside (user 「뭔가 버튼이 너무 확하고 눈에 띄는데」). ADR-0298 rests the dark tab bar on a content surface of #0a0a0a, and ADR-0518 dimmed the window 30% on trial. The user compared drawn alternatives for the dialogs and the buttons and chose the one after Chrome both times.

## Decision
1. **One look for the whole app** (user, 「야 다 크롬으로 하고」): settings pages, dialogs, menus, the agent tree, notices, buttons, fields and switches take colours, sizes and states from one shared set, drawn in `ui-all-chrome-style.html`. Where the picture is silent, Chrome's value from the research is used; where neither has one, the element stays as it is and is listed.
2. **One set of shared parts in `src/components/ui/`** (user, 「공용화? 이런 박스들하고, 공용룰 추가할거 있음 공용룰 추가하고」): a screen gives only its content and draws no button, field, card, dialog frame or popup frame of its own. A part it lacks is added to the set first.
3. **Dark background #1f1f1f in the whole app, the terminal included** (user, 「크롬이 국룰이라는거잖아. 그럼 그렇게 하던지.」; was #0a0a0a). The tab bar becomes #333333 (was #242424) and the dark inactive tab text #c7c7c7 (was #999). ADR-0298's shape stays: the dark bar is lighter than the active tab, which flows into the content.
4. **Settings pages** (user, 「내가 봐도 크롬 방식이 좋아보이네」): a card per group with its title above it, a row = name and description on the left and the control at the right end, a thin line between rows, input borders 3:1, the selected tab clearly filled.
5. **Dialogs** (user, 「야 아무리 봐도 구글이 잘한다.」): text on the left, title 16 px semibold, buttons at the bottom right as wide as their text, the one main button filled at the far right, radius 10, a border and a shadow.
6. **The window behind a dialog is dimmed 50%** in dark and light (Claude; ends the 30% trial of ADR-0518 decision 3). e-ink has no dim: a 2px dialog border carries it.
7. **Two kinds of button** (user, 「크롬 스타일로 하면 되긴할듯.」): ordinary = a quiet grey fill with a border that hardly shows, red text when it removes something; main = filled, at most one per dialog or row, red when it removes something. A list row has no text buttons for edit and remove but one ⋮ menu with them (replaces the [Edit] and [Remove] of ADR-0518 decision 2; Remove still opens one confirm from the page). A row asking for an answer keeps its buttons.
8. **Light and e-ink** (Claude, TRD D5; the user has not seen them yet): light takes Chrome's light values and keeps today's grey title row; e-ink stays black and white with no shadow, no transparent fill and no text dimmed by opacity.

## Rejected alternatives
- **Dialogs like Windows 11, GNOME or GitHub** — drawn beside Chrome's in `dialog-look.html`. weak, rejected directly by the user.
- **Settings pages without boxes, large headings and space (Visual Studio 2026)** — few items in clear groups suit boxes better (Claude's reason). weak, rejected directly by the user.
- **Keep #0a0a0a, or #181818** — most surveyed dark themes sit between #1f1f1f and #333333 (C21). Grounds: survey. Rejected directly by the user.
- **Ordinary buttons as in Windows 11 or VS Code with [Edit] and [Remove] on every row** — drawn beside the ⋮ menu in `button-weight.html`. weak, rejected directly by the user.
- **Keep the 30% dim** — it was the WinUI value on trial; the look is now Chrome's, whose settings pages dim about 60%, and VS Code and goose dim 50%. Grounds: code read in source (`dialog-look-and-approval-2026-12-27.md` §1). Chosen by Claude, open for the user.
- **Keep `#999` for inactive tab text** — 4.43:1 on #333333, under 4.5:1. Grounds: calculation.

## Rationale
- The user's rule for screen changes: 「모든 행동에는 외부 요인이라는 근거가 있어야되. 그거 없으면 리펙토링하면 안되는거고.」 (S69 handoff, commit 9c81b66c). Every value here has a named product or a contrast calculation as its basis, or is marked as our own in the TRD.
- WCAG contrast (calculated): #ececec on #1f1f1f 13.95:1 · #a9a9a9 on #2a2a2a 6.11:1 · field border #737373 on #2a2a2a 3.03:1 · #c7c7c7 on #333333 7.47:1 · bar on active tab 1.30:1 (was 1.28:1).
- The ordinary button departs from Chrome, which outlines it: the quiet grey is Windows' (`ControlFillColorDefault`), the row menu is Chrome's.

## Consequences / invariants
- A new screen imports parts; a test looks for raw `<button>`, `<input>`, `<textarea>` and `<select>` outside `src/components/ui/`, with an allow list that says why.
- Colours are tokens in `src/styles/theme.css`; a test computes the contrast of the pairs really drawn in the three themes. A value that fails is moved to the nearest passing one, so the shipped value can differ from the TRD table.
- `--bg-secondary` becomes the page surface parted by a line. A raised surface uses `--surface-elevated`, or it loses its edge.
- ADR-0298 decisions 2 – 5, 7 and 8 and ADR-0518 decision 1 and the one-dialog rule of its decision 2 stay in force.
- ADR-0261 decision 5 stays: the usage popup is one table with the columns of both vendors aligned, the user's own choice (「ㅇㅇ 나로 해줘.」). It takes only the new frame, colours and bars. VS Code's block layout is shown to the user as an alternative and is not built.
- The terminal stays dark in all three themes (no decision exists).
- The launch-blocked window departs from the picture, which draws a small message dialog with [Close] and [Open preset]. It stays a window of its own that holds the agent's preset editor, where the blocked item is fixed on the spot and which closes with ✕ or Esc (S25 PRD SD28 and its block-window acceptance item, the user's); it takes only the shared parts and colours.
