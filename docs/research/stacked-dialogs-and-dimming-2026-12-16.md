# Stacked dialogs and dimming: convention check (2026-12-16)

Scope: light research for Engram Dashboard (Tauri + React). Question: is a confirm dialog opened over an Edit dialog (Edit -> [Remove] -> "Remove 'office-pc'?") an accepted convention, and is dimming each layer (scrim per layer) one too?

Marking: "(page)" = read only via a summarising fetch (WebFetch). Unmarked = read from raw source (JSON/markdown/code). Confidence: sure / likely / unsure.

## Short answer

1. Stacking is not forbidden, but it is *tolerated, not recommended* by most systems. Rules differ: WinUI forbids it (hard exception), Bootstrap says it does not support it, MUI says two modals with a backdrop are discouraged, Apple says close the first sheet before opening a second sheet. Radix explicitly allows a dialog over a dialog.
2. For destructive actions launched from inside a dialog, guidance says: offer undo if possible, otherwise confirm. A confirm over an edit dialog is a common real-world pattern (Syncthing does exactly this). No source found that mandates inline confirm.
3. "Dim every layer" is *not* an explicit rule anywhere I found. The only explicit statements point the other way: one scrim (MUI: hide the nested backdrop; Syncthing: hide the lower backdrops).

## Q1. Stacked / nested modals

| System | Dialog over dialog? | Scrim | Source |
|---|---|---|---|
| WinUI ContentDialog | No. "only be one ContentDialog open per window at a time. Attempting to open two content dialogs will throw an exception." (sure, verified) | n/a | https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs (page) |
| Bootstrap 5.3 | No. "Bootstrap only supports one modal window at a time. Nested modals aren't supported as we believe them to be poor user experiences." Also "multiple modals cannot be open at the same time" (sure, verified) | n/a | https://getbootstrap.com/docs/5.3/components/modal/ (page) |
| MUI Modal | Allowed but discouraged: "Modals can be nested, for example a select within a dialog, but stacking of more than two modals, or any two modals with a backdrop is discouraged. If you need to nest modals, use the hideBackdrop prop on nested Modals to avoid stacking multiple backdrops, which can obscure the active modal or affect interactions." (sure) | Recommends single backdrop | https://raw.githubusercontent.com/mui/material-ui/master/docs/data/material/components/modal/modal.md |
| Radix Dialog | Yes: "A window overlaid on either the primary window or another dialog window, rendering the content underneath inert." Overlay is a part you render per Dialog; docs do not say how overlays of nested dialogs combine (likely each renders its own) | Per dialog if you render Dialog.Overlay in each (likely, not stated) | https://www.radix-ui.com/primitives/docs/components/dialog (page); code: https://github.com/radix-ui/primitives/blob/main/packages/react/dialog/src/dialog.tsx (uses hideOthers + RemoveScroll) |
| Apple HIG sheets | Sheet over sheet: avoid. "If something people do within a sheet results in another sheet appearing, close the first sheet before displaying the new one. If necessary, you can display the first sheet again after people dismiss the second one." (sure) | Not specified | https://developer.apple.com/tutorials/data/design/human-interface-guidelines/sheets.json |
| Apple HIG alerts | Mail example in the alerts page: cancelling a message being edited shows an action sheet with delete / save / keep editing, i.e. a confirm over an editing surface. Page has no explicit rule on alert-over-sheet (unsure beyond that) | Not specified | https://developer.apple.com/tutorials/data/design/human-interface-guidelines/alerts.json |
| GNOME HIG | "Dialogs should always have a parent window, to which they are modal." Nothing on stacking (sure that it is absent from this page) | Not specified | https://developer.gnome.org/hig/patterns/feedback/dialogs.html (page) |
| libadwaita AdwAlertDialog / AdwDialog | No statement on stacking or dimming in the class docs or adaptive-dialogs page (not found) | Not found | https://gnome.pages.gitlab.gnome.org/libadwaita/doc/main/class.AlertDialog.html (page) |
| Headless UI Dialog | Page does not cover dialog-in-dialog; only says other elements are inert and focus is trapped (not found) | Not found | https://headlessui.com/react/dialog (page) |
| Material Design M2 / M3 | Dialog guideline pages are JS-rendered; fetch returned only the title. Not read. MDC-web README and material-web docs have no stacking statement (not found); MDC markup has one `mdc-dialog__scrim` per dialog | Not found | https://github.com/material-components/material-components-web/blob/master/packages/mdc-dialog/README.md |
| Fluent 2 / Fluent UI React v9 | Not read (story/docs URLs I guessed returned 404). Unknown. | Unknown | - |

## Q2. Confirmation for a destructive action launched inside a dialog

Guidance
- GNOME HIG: "Destructive actions should always be accompanied by either a confirmation dialog or an offer to undo the action"; "undo is typically a better option than a confirmation dialog" because users click through habitually; if undo is impossible "a confirmation dialog is still recommended". https://developer.gnome.org/hig/patterns/feedback/dialogs.html (page)
- NN/g: use a confirmation before actions with serious consequences, not for routine actions; "do go to great lengths to provide undo"; make button labels state the outcome rather than "Are you sure?"; keep a temporary backup as the better design. https://www.nngroup.com/articles/confirmation-dialog/ (page)
- Apple HIG alerts: "Avoid displaying alerts for common, undoable actions, even when they're destructive... when people take an uncommon destructive action that they can't undo, it's important to display an alert". Destructive style for the button the user did not deliberately choose. https://developer.apple.com/tutorials/data/design/human-interface-guidelines/alerts.json
- None of these say whether the confirm may open over a dialog. They only say whether to confirm.

Real examples
- Syncthing (confirmed from source): the Edit Device modal has a [Remove] button with data-target="#remove-device-confirmation", i.e. a second Bootstrap modal opens over the edit modal. https://raw.githubusercontent.com/syncthing/syncthing/main/gui/default/syncthing/device/editDeviceModalView.html . Their modal directive handles the stacking itself, raising z-index per modal and hiding the lower backdrops (`$('.modal-backdrop:not(:last)').removeClass('in')`), so only one scrim shows. https://raw.githubusercontent.com/syncthing/syncthing/main/gui/default/syncthing/core/modalDirective.js
- Not verified (no source read): Windows Settings Bluetooth "Remove device", macOS System Settings, VS Code, Slack/Discord. I make no claim about them.

Nested confirm vs inline confirm vs undo: sources recommend undo first, confirm second. Inline confirm (button turns into "Confirm") appears in NN/g only as the "nonstandard confirm action" idea for very dangerous operations (page); no source treats nested confirm as wrong.

## Q3. Is "dim each layer" an explicit rule?

Not found as a rule in any source read. What was found:
- Libraries differ in implementation: MDC emits one scrim per dialog; Radix leaves the overlay to the app (likely one per dialog).
- Explicit statements recommend a single scrim: MUI (hideBackdrop on nested modals, because stacked backdrops "can obscure the active modal or affect interactions"); Syncthing code (hides all but the topmost backdrop).
- Conclusion (interpretation): per-layer dimming is a side effect of "each modal renders its own overlay", not a convention. Games' "dim the layer below" habit is not mirrored by a written desktop/web rule; the written examples avoid compounding the dim.

## Conclusion for this app

Keep the flow (Edit -> [Remove] -> confirm). It matches Syncthing and is allowed by Radix/MUI; nothing here argues against the user's 2026-12-07 decision. Two adjustments worth considering, as interpretation:
1. Do not compound the scrim: render the 0.55 overlay only for the bottom modal and make the upper modal's overlay transparent (still inert / click-catching), as MUI and Syncthing do. Alternatively keep per-layer dim but accept the Edit dialog going about 80% dark (1 - 0.45^2); that is a visual choice, not a convention.
2. Keep the confirm limited to two layers (MUI's limit) and put the outcome in the buttons ("Remove office-pc" / "Keep").

Undo (remove, then toast with Undo) is the guidance-preferred alternative, but depends on whether removing a PC link is reversible; I do not know that.

## Not found
- M2/M3 and Fluent 2 dialog guidance on stacking (pages not readable by the fetch; Fluent v9 URLs guessed wrong).
- libadwaita behaviour for AdwAlertDialog over AdwDialog (docs silent; source not inspected for it).
- Radix nested overlay behaviour (needs a prototype or issue search).
- Real-app evidence for Windows Settings, macOS, VS Code, Slack/Discord.
