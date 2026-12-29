# TRD - the zoom percentage and a default zoom (S90 item 8, part 7)

- Status: Implemented · 2026-12-30 · ADR-0589 · ADR-0578 (zoom of a window; decisions 1 and 3 change here: "back to 100%" and "any other new window at 0"), ADR-0568 (the bar for a convention)
- Source: R = `docs/research/zoom-percentage-default-2026-12-30.md` (products read in source; nothing was run). User decisions = `README.md` "The zoom percentage" with the pictures `zoom-indicator-mocks.html`.

## 1. What is wrong today
After Ctrl+Plus nobody sees what the zoom is, and a person who wants every window larger has to zoom each new one. Decided by the user: the percentage alone shows for a moment and goes by itself (「저절로 떳다가 사라지는게 맞지」), no icon (「돋보기 아이콘 빼고」), a default zoom in the settings (「비율 수동조절? 은 옵션에 있는게 맞아보이고.」).

## 2. Decisions
### The percentage
1. **When**: a zoom command (`window.zoomIn`, `zoomOut`, `zoomReset`) changed this window's zoom. Nothing at the limit, nor for Ctrl+0 at the default (Chrome, R A2). Not for `window.setZoom`, a restore, a changed setting, or an agent that runs one of the three commands (`context.human` is false): Chrome shows none for a change the person did not make in that window.
   So the answer of `zoom_window` says whether it changed anything (`changed`); the page does not compare numbers of its own.
2. **How long**: 1.5 s; each further press that changes the zoom puts the new number in the same box and starts the 1.5 s again (Chrome `kBubbleCloseDelayDefault`, `Refresh`; user decision).
3. **What**: "120%", nothing else, in the shared popup frame (`PopupFrame`), with a fixed width so that 58% and 299% do not resize it (Chrome `ZoomValue`). `role="status"`. No animation (none in Chrome's files; C30 for e-ink).
4. **Where**: top right of the window, 20 px from the right edge (Chrome without its tool bar, R A2) and 20 px below the title row, or from the top when there is none (`--title-row-height`; the 20 px downwards are our own value, the same as at the side). It is part of the page, so it grows with the zoom like all of it (ADR-0578).
5. **It is in nobody's way**: it takes no focus and no pointer, a press goes to what is under it. Chrome's box holds while the pointer is on it and closes at a press, because it has buttons; this one has none (user decision).
6. Layer: a row of `LAYER` in `layers.ts` (R18) below `modal` and above the notice bands. A zoom key does not run under a dialog (only commands marked `underModal` do, and that is F11 alone).

### The default zoom
7. **A setting `zoom.default`** (beside `theme.default`): a choice of the ten steps there are, written as the percentages a person sees, "58" to "299", default "100". Not free percentages: a window's zoom is a step (ADR-0578), and a drop-down of the steps is what Chrome, Edge and Firefox have (R A4).
8. **Ctrl+0 goes to it** (all products read, R "Where they agree"), and **a new window starts at it**: a new empty window, the settings window, the first window without a saved state. A window made from a tab or slot of another still takes that window's zoom.
9. **When it is changed, a window that stood at the old default moves to the new one; a window with another zoom keeps it.** Chrome and Firefox do so for zoomed pages; VS Code sets every window to the new value. Chosen because a person who zoomed one window did it on purpose, and Ctrl+0 there is one key. **Decision pending (user).**
   "Follows the default" = "has the same step as the default", as in Chrome, which drops an entry equal to the default. So a window's entry stays one number, and the saved form does not change. Limit: a window restored from an old copy, or after `settings.json` was edited by hand while the app was closed, keeps the step it was saved with.
10. It takes effect at once (settings-ui-conventions 1), hidden windows included; a set and a reset alike. The window that says why an agent could not start is outside the tab model and has no zoom (`pc/windows/block_window.rs`).
    - One hook at a time, as `LanguageHook`: it reads the stored value itself. The old default, the new one and the windows that move are decided under one layout lock; `apply_zoom` runs after it is released.
    - A window is opened before it is in the model. If the default changed in between and the window was opened at the old one, the insert writes the new one and the OS window gets it after the lock.
    - At boot the default is set on the new model beside `set_language`, before the run marker and the swap. It moves no restored window; only a main with no saved entry gets it. `adopt_restored` keeps the live default. A stored value that is no step counts as "100", and the file stays as it is.
11. **On the General tab**, a row under Language: name "Default zoom" / "기본 확대/축소" (Firefox, both languages), one line under it: "Windows you zoomed yourself keep their zoom until you press Ctrl+0." / "직접 확대하거나 축소한 창은 그대로 두며, Ctrl+0을 누르면 기본 비율로 돌아갑니다." (our own words: no product says it), a drop-down with "58%" to "299%". The key in the line comes from `useKeyLabels` (`src/keymap/labels.ts`); if a person unbound it: "Windows you zoomed yourself keep their zoom." / "직접 확대하거나 축소한 창은 그대로 둡니다." Not shown on a phone, whose window cannot be zoomed.
12. **An LLM**: `settings.get / set / reset / schema` serve the setting. `window.setZoom` keeps its levels; its help, `zoomReset`'s and `prompts/engram-help.md` say "the default zoom" where they said 100%. `window.getZoom` and the answers get `default_level`, so that a caller can tell a zoomed window.

## 3. Boundaries
Shell: `layout/zoom.rs` (step and percent, the default, what follows it), one holder of the default in the layout model, set before the first window is made and by the settings' hook (`SettingsEvents`); `settings/registry.rs`; `layout/apply/windows.rs` and `settings_screen.rs` (the literal 0); bus texts and answers. Page: `zoomCommands.ts`, one new component mounted once per window beside `BottomRightColumn`, `GeneralTab.tsx`, `en.ts` / `ko.ts`. The daemon and the agent crate are not touched. To change with it: the count of settings (`settings/registry.rs`, `settings/tests.rs`), every implementation of `SettingsEvents`, `catalog_version` (`bus/mod.rs`), the binding `WindowZoom.ts`, the reply in the help of `zoomCommands.ts`, the settings list of `prompts/engram-help.md`, ui-rules and ui-conventions (a row each).

## 4. Units
1. The percentage. 2. The default zoom. One review of the whole at the end.

## 5. Tests
- Shell: `changed` for each step, at both limits, reset at and off the default; the default changed with windows at the old default, at another step, at the new one; new empty, settings, torn-off and first window; a saved state from before; a value that is no step.
- Page: shown after a change, not after `changed: false`, the time starts again, one box, gone after 1.5 s, no focus, no pointer; the setting row in both languages, absent on a phone, a refused change shown at its row.
- App check: headless browser with the page (as for `test-result-terminal-copy-paste.html`), dark, in the main window size and a small one, with full screen, and a zoom key under a dialog, which shows nothing. The real window's zoom is not seen there: row of `docs/unverified-tests.md`.

## 6. Risks
- Each window that moves with the default resizes the consoles of its shown terminals once (ADR-0578, T-358).
- The box covers the top right of a terminal, or the ✕ of a notice band, for 1.5 s; a press goes through it. Accepted with the pictures (the band was not in them).

## Review record
Passed 2026-12-30 · one reviewer, one family (user setting) · one round: one must (the default at boot) and nine recommendations, all worked in as proposed; an agent's run of a zoom command shows no box (decided on the review's question).
