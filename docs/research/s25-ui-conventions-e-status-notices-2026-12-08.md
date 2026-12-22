# S25 UI conventions, branch E: status, notices and empty states

| Field | Value |
|---|---|
| Topic | Status light |
| Date | 2026-12-08 |
| Feeds | S25 spec-brief branch E (items O33-O37; figs 6, 7, 8 + undrawn empty states) |
| Method | Official docs and OSS source first (fetched 2026-12-08, raw pages kept in the session scratchpad). Anything from memory is marked 미확인. No adversarial review. |

Source index (all fetched 2026-12-08):
- VS Code source: `src/vs/workbench/browser/parts/notifications/notificationsToasts.ts`, `notificationsCommands.ts`, `src/vs/workbench/contrib/files/browser/views/emptyView.ts` (raw.githubusercontent.com/microsoft/vscode/main/...)
- VS Code docs: https://code.visualstudio.com/api/ux-guidelines/notifications , https://code.visualstudio.com/api/references/contribution-points (viewsWelcome)
- JetBrains: https://www.jetbrains.com/help/idea/notifications.html , https://www.jetbrains.com/help/idea/tool-windows.html , https://plugins.jetbrains.com/docs/intellij/empty-state.html
- Microsoft: https://learn.microsoft.com/en-us/windows/apps/design/controls/infobar , .../dialogs-and-flyouts/dialogs , .../flyouts
- Carbon: https://carbondesignsystem.com/patterns/notification-pattern/ , /patterns/disabled-states/ , /patterns/empty-states-pattern/
- Primer: https://primer.style/product/ui-patterns/degraded-experiences/
- Existing repo research: docs/research/relink-and-error-popup-practice-2026-10-18.md, library-empty-state-first-run-survey-2026-10-15.md, launch-missing-component-practice-2026-10-18.md

---

## O33. Launch notice: placement, dismissal, history (fig 8)

**Question.** Where does the "Launch notice" appear, does it auto-hide or stay, where can it be re-read, and how does it relate to the bottom-right background-operation popup (fig 9)?

**Cases**
1. VS Code toasts auto-hide by severity and stay while in use. `notificationsToasts.ts`: `PURGE_TIMEOUT = { [Severity.Info]: 10000, [Severity.Warning]: 12000, [Severity.Error]: 15000 }`, `MAX_NOTIFICATIONS = 3`. The purge check never hides a notification when `item.sticky || notificationList.hasFocus()` (comment: "never hide sticky notifications", "never hide notifications with focus"). A toast that vanishes is still in the Notification Center (`notificationsCommands.ts`: `SHOW_NOTIFICATIONS_CENTER = 'notifications.showList'`, `CLEAR_ALL_NOTIFICATIONS`). Doc guidance (ux-guidelines/notifications): "Respect the user's attention by only sending notifications when absolutely necessary", "Show one notification at a time", "Don't send repeated notifications".
2. JetBrains: "you will see a notification balloon that pops up in the bottom right corner ... You can also access all notifications and events in the Notifications tool window." Popup type "Balloon" = "appear on the screen for a short period of time and then disappear automatically" (help/notifications.html). Same shape: transient popup bottom-right plus a retained record.
3. Carbon notification pattern: "Toast notifications without actions can disappear automatically or can be dismissed by user. Toast notifications with actions persist until dismissed by user." Inline notifications "persist until the message is resolved or dismissed by user".
4. Microsoft InfoBar (from the existing relink survey, checked against the original text): inline notification stays "until closed by the user" and "will not cover up other content or float on top of it". InfoBar is not for "time-sensitive alerts" or "non-essential messages".

**Recommendation.** Keep as drawn (a popup with an × and no action), and set the behaviour as: appears bottom-right in the main window in the same stack as the fig 9 background popup (one stack, not a second popup surface); auto-hides after about 12 s (VS Code Warning timeout), paused while hovered or focused; × closes. Record = the agent preset slot, which already shows the same facts as the grey line plus "will be skipped" rows (fig 6), so no separate history list is needed for v1. Because "once per agent" means the toast cannot be re-triggered, state in the spec that the slot is the place to re-read. The merge into one stack with fig 9 is my inference, not a sourced convention (VS Code and JetBrains each keep one toast area, which supports it).

**Confidence.** Auto-hide with a retained record: high (VS Code source, JetBrains doc). The 12 s value and stack-merging: medium (borrowed constant, inference).

---

## O34. Informational notice styling (fig 6, grey top line)

**Question.** How should an informational capability notice ("The codex terminal can't load preset instructions or skills: ...") be styled, given that grey already means "excluded / not loaded" (C35)?

**Cases**
1. Microsoft InfoBar: "If no Severity is set, the default informational styling is applied"; severities are Informational, Success, Warning, Error with a severity icon; the bar is inline, takes layout space, and is closable by default (`IsClosable` default true) (infobar page).
2. Carbon notification pattern lists status "Informational, Success, Warning, Error" and type "Inline" for "nondisruptive feedback or the status of an action"; inline persists until resolved or dismissed.
3. Carbon disabled-states pattern: a temporarily disabled item that "affects multiple items or the primary action of the flow" gets "an inline warning notification ... describe how the user can enable or re-enable the disabled component". This says a capability limit can justify warning level, but our case (backend limitation, permanent for that terminal type, nothing to fix) is informational, not warning.
4. VS Code info icon and colour for this level: 미확인 (not fetched).

**Recommendation.** Keep it inline and persistent as drawn (InfoBar-like), but do not use plain grey text. Give it an info icon (ⓘ) and a tinted informational background distinct from the dimmed "excluded" grey rows, and keep ⚠ yellow for the "will be skipped" rows. Grey stays reserved for "not loaded".

**Confidence.** Inline + informational severity + icon: high (two design-system docs). The exact tint: low (taste; no source fixes a colour).

---

## O35. Disabled field with a reason (fig 6, Working folder)

**Question.** Lock icon + reason text under a locked field: is inline helper text conventional vs tooltip?

**Cases**
1. Primer degraded-experiences, Accessibility: "Never disable an interactive control that is non-functional due to availability issues. A common (but inaccessible) pattern is to show a tooltip with more information when a user hovers an error message or a disabled button. However, tooltips may only be used on focusable elements."
2. Carbon disabled-states: default disabled "is not read by a screen reader"; Read-only: "The user cannot interact with it but content is still readable and accessible to a screen reader"; disabled "should never fully disappear from the user's view"; hover none, cursor not-allowed. Carbon text-input usage: disabled states "are not focusable, are not read by screen readers ... making them inaccessible if they need to be interpreted."
3. Carbon adds an inline notification near a disabled primary control to say how to re-enable it (see O34 case 3), i.e. the reason is shown in the page, not hidden in a hover.
4. JetBrains disabled-field comment and Material helper text: 미확인 (the JetBrains guideline URL tried returned 404; Material not fetched).

**Recommendation.** Keep as drawn: reason as always-visible text under the field, with the wording that says what to do ("create a new agent to change it"). Change the semantics: draw the path as a read-only field (selectable, focusable, readable by screen readers), not a dimmed disabled one; only Browse… is disabled. Lock icon stays as the read-only cue.

**Confidence.** High for inline text over tooltip (Primer + Carbon agree); medium for the read-only vs disabled split (Carbon wording, no desktop-tool example fetched).

---

## O36. Blocked window dismiss rules (fig 7)

**Question.** Closes only by ✕ or Esc, outside click does not close, one window per agent: is that conventional for an owned non-modal window?

**Cases**
1. Microsoft dialogs: ContentDialog is closed by "The user presses the ESC button on the keyboard" (returns the same result as the CloseButton); dialogs "block user interaction". Flyouts are the "light dismiss" type ("a flyout is a light dismiss container"), closing on outside click. So Esc-closes is standard for dialogs; outside-click-closes is for transient light-dismiss surfaces. Our window is neither: it is an editing surface that must survive clicks elsewhere.
2. JetBrains tool windows (non-modal, owned by the IDE): "To change focus from a tool window to the last caret location in the editor, press Escape"; hiding the tool window is a different key, "Hide Active Tool Window Shift+Escape". So Esc there moves focus, it does not close.
3. VS Code transient surfaces: Esc is bound to hide notification toasts (`primary: KeyCode.Escape`, `when: NotificationsToastsVisibleContext`), at lower weight when not focused ("lower when not focused (e.g. let editor suggest win over this command)") and higher when the notification has focus. Esc is context-scoped, never global.
4. Visual Studio tool windows and WinUI floating windows: 미확인.

**Recommendation.** Keep as drawn (✕ and Esc close, outside click does not, one window per agent), with two refinements for the spec: Esc acts only when focus is inside the window and first dismisses any inner popup or edit (relink popover, inline edit) before closing the window; since the window edits live data (no draft), closing never prompts. A tool-window-style alternative (Esc returns focus to the previous slot, close only by ✕) is the JetBrains convention; pick it if Esc closing proves accidental, but a window that is short-lived and spawned by an action fits the dialog-style Esc.

**Confidence.** Medium. Esc-closes for dialogs is certain; for a non-modal tool window the two precedents disagree (JetBrains moves focus, VS Code closes transient items), so the choice is a design call.

---

## O37. Empty and no-result states (undrawn)

**Question.** Text and actions for: no mounts, empty folder, no search results, empty trash, nothing selected in detail, agent with no presets.

**Cases**
1. JetBrains empty-state guideline (plugins.jetbrains.com/docs/intellij/empty-state.html): fill empty states of "tool windows, lists, trees, tables, master-detail layouts" with "A reason why the container is empty", "Actions to fill in the area", "A link to the corresponding help topic". "The default pattern is No [entity] added." "Use one or two actions. Three or more actions would make it harder to choose."
2. VS Code: the Explorer has a dedicated empty view (`emptyView.ts`: `NAME = "No Folder Opened"`, `shouldShowWelcome(): boolean { return true; }`). Extension docs (viewsWelcome): "Welcome content only applies to empty tree views ... By convention, any command links that are on a line by themselves are displayed as a button." Existing repo survey (library-empty-state-first-run-survey): one sentence plus Open / Create buttons inside the pane.
3. Carbon empty-states: "User action empty states ... A message showing there are no search results ... Explain the reason for seeing the message and providing any follow up steps ... if there are no search results suggest adjusting the search or filters." Title "Where possible, write this as a positive statement", body explains the next action.
4. Windows Explorer "This folder is empty" and Unreal Content Browser empty text: 미확인 (memory only).

**Recommendation.** Add one empty state per case, shown in the pane's own content area, one short sentence plus at most two actions, no illustration. Proposed copy (English source, in the "No [entity] added" pattern):

| State | Text | Action |
|---|---|---|
| No mounts (tree) | No folders added. | [Add folder...] (+ create new per first-run survey) |
| Empty folder (list) | This folder is empty. | [New ▸] opens the same menu as right-click |
| No search results | No results for "xyz" in 리뷰. | [Clear search] ; hint "Try another word or change the Filter" |
| Empty trash | Trash is empty. | none (Empty trash button disabled) |
| Nothing selected (detail) | Select an item to see details. | none |
| Agent with no presets | No presets attached. | [＋] and [⇐] as drawn in the Presets section header |

The sentences are my proposal; the structure (reason, one or two actions, search-specific hint) is sourced.

**Confidence.** Structure: high (JetBrains + Carbon + VS Code). Exact wording: low (proposal, not a convention).

---

## Summary

| Id | Recommendation | Confidence |
|---|---|---|
| O33 | Keep popup; bottom-right, ~12 s auto-hide paused on hover/focus, × closes; the agent preset slot is the retained record | high / medium (value and merge) |
| O34 | Keep inline persistent; add ⓘ and a tint that is not the "excluded" grey | high / low (tint) |
| O35 | Keep inline reason text; make the path read-only instead of dimmed disabled | high / medium |
| O36 | Keep ✕ + Esc, no outside click; Esc only in-window, inner popups first | medium |
| O37 | Add six empty states, reason + at most two actions, proposed copy above | high (structure) / low (wording) |

Most expensive work this run: fetching and grepping about 20 design-system and VS Code/JetBrains pages (the orca/spacedrive local clones gave no usable toast or empty-state convention).
