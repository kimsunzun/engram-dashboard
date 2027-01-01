# ADR-0606: A settings row has a least height and grows with its text; no room is kept for a longer one

- Status: Accepted (2027-01-01, basis: user on items 8 and 17 of the S100 result page, 「그냥 관행대로 처리하도록 변경. 스크롤바 움직이는것도 관행이라면 따로 처리 안해도 될듯.」, 「문구가 텍스트 입력 기준으로 위아래로 있어서 어색함.」; decision 3 picks one of the two forms the user named, 「안되면 그냥 설명 밑이나 위에 다 적던지」, and is Claude's: decision pending)
- Related: `docs/conventions/ui-rules.md` R32, R47, R56, R57 · `docs/conventions/settings-ui-conventions.md` rules 5 and 8 · `docs/process/S100-pc-connection-page/state-text-wraps-common-vs-now.png`, `method-rows-text-above-or-below.png` · Amends ADR-0592 (decisions 1, 3 and 5 on texts that change by themselves) · Amends ADR-0586 (decision 9 on a state that changes by itself) · Amends ADR-0573 (the help line under a field)

## Context
ADR-0592 kept the page still while a text changes: every text a place can have stood hidden in one grid cell, as tall as the longest. Each place had to be wrapped by hand with all its texts, and in a narrow window an empty line stood under "Connected" all the time. The user asked what others do. No settings page was found that does it.

## Decision
1. **A settings row has a least height and grows with its text.** When a text wraps into another line the row gets taller and what is under it moves. No place is kept for a text that is not shown.
2. **Nothing holds the scroll position or the page's length.** What the browser does by itself (scroll anchoring) is left alone.
3. **In a row with a field all text stands above the field, and only an error stands under it.** The field takes the width of the row, but for a port. The switch stands at the row's first line.

## Rejected alternatives
- **All texts in one cell, as tall as the longest** (ADR-0592) — own technique; no settings page found with it, and every new place needs it by hand. Rejected directly by the user.
- **A fixed height of one line with an ellipsis** (VS Code's agent list) — it cuts texts; the user wants a long one to go down a line (2026-12-30).
- **Name and help at the left, the field at the right in a row of its own** — shown as a picture; rejected directly by the user: 「입력이 메인이어야되는데 설명이 메인같잖아」.
- **The field first, all text under it** (Material's supporting text, Fluent's hint) — shown as the second picture. The text that says what the switch does would stand under the field. weak.

## Rationale
- Least height, growing with wrapped text, read in source 2027-01-01: Android `preference_material.xml` (`minHeight`, `maxLines="10"`), Chrome `settings_toggle_button.css` (`--cr-section-two-line-min-height`, 64 px), Windows Community Toolkit `SettingsCard.xaml` (`MinHeight` 68, `TextWrapping="Wrap"`). GNOME `adw-action-row.ui` wraps without a limit of lines.
- Text above, field, error under it: VS Code `settingsTree.ts`, Chrome `privacy_page/security/secure_dns.html.ts` and `secure_dns_input.html.ts` (a switch with a server to type, as here).
- At the default width of 970 px the page's length differed by 1 px between the states once the kept room was taken out, by up to 9 px with an empty name or ID line, which the least height covers (measured with the capture harness). At 580 px a state can take a line more.

## Consequences / invariants
- `OneCellText` is gone; a screen gives one text and no list of the others.
- The least height lives in the shared row (`src/components/ui/SettingsParts.tsx`, `uiParts.css`), no screen sets one.
- Still in force from ADR-0592: an entry that comes or goes may change the page's length.
