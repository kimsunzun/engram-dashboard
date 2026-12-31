# ADR-0598: A switch or choice of the settings that could not be saved is said in the notice band for 15 s, not under its row

- Status: Accepted (2026-12-31, basis: user decisions quoted below and a reading of every settings control; decisions 2, 3 and 5 are Claude's; decision 2 for a typed value whose save failed confirmed by the user 2027-01-01)
- Related: Amends ADR-0548 (decision 2 on where a failed change of a switch or a choice is said) · Amends ADR-0586 (decision 1 on where a refusal is drawn while the page is not blocked) · ADR-0592 (the page does not move) · ADR-0287 (the notice layer) · ui-rules R56 · `docs/conventions/settings-ui-conventions.md` 5 · `docs/conventions/failure-reporting-conventions.md` a · `docs/research/setting-save-failure-2026-12-31.md`

## Context
A setting that applies at once and could not be saved left a red line under its row until the next press. The user: 「옵션에서 뭐 넣었는데 에러문구 고정박는건 아무리 생각해봐도 이상함.」 After the survey of other apps they agreed to the notice band: 「공용 띠에 기능추가하는거지? 다른데도 그렇게 하면 그렇게 진행해.」

## Decision
1. **A switch, a choice from a list or [Reset] in the settings that could not be saved, or got no answer, is said once in the notice band at the top of its window**, with the name of the setting. The control goes back to the old value, as before. The band goes by itself after 15 s, or by its ✕.
2. **What stays at its control:** every failure of a typed value, whether the value is wrong or its save failed, because the typed text stays in the field and must not look saved; turning a method on together with its field counts as typed.
3. Also as before, because they are no failed save: a line that names another field to correct first, a setting that could not be read, and "off, but not saved" of the phone switch, where the new value is in force.
4. **The time stands still while the pointer or the focus is on the band or the window is in the background, and under an open dialog, as for the launch notice (ADR-0503 decision 3)**, and starts again in full after it. The other bands have no time and stay until their ✕.
5. A second failure of the same setting replaces its band and starts the time; other settings stack. The band goes early when the setting gets saved, when a newer value is on its way, or when a block of the page takes over (ADR-0586 decision 1). It stays when the settings slot closes. A failure the leave prompt says is not said again.

## Rejected alternatives
- **The red line under the row, as before** — rejected directly by the user. Microsoft's guide says the same: no in-place errors for settings that are committed at once.
- **A typed value also goes back and into the band** (the user's sentence taken literally) — a long server address would be lost by a full disk. Shown to the user on the result page, who confirmed the line under the field.
- **The band stays until its ✕, as the others** — the old value is back, so nothing is left to do about it. Grounds: survey (VS Code hides an error after 15 s).
- **A box of its own at the bottom right** (VS Code's toast) — a second place for the same kind of notice.

## Rationale
- VS Code: an error toast hides after 15 s, not while hovered, focused or in the background (`notificationsToasts.ts`); its settings editor reports a failed write there and draws the old value again (`settingsEditor2.ts`).

## Consequences / invariants
- The band's ✕ and its time never clear the control's own record of the failure: the switch "Connect with other PCs" reads it to hold itself back (ADR-0548 decision 3).
- A new control on a settings page gets this by the shared hook `useSettingSend`; one that reports by itself breaks the rule.
- A phone's shell does not tell a wrong address from a failed save, so its address field keeps every failure under it.
