# Esc on a non-modal popup when focus is outside it: conventions

Date: 2026-12-20. Method: primary sources only (source code or official docs, fetched raw; quotes are verbatim). No claim below comes from memory unless marked unverified.

## Question

In the new keymap, a keydown is resolved from the DOM-focused element's ancestors ("areas", deepest first, then `global`). The "Usage details" popup (`UsagePopup`, `src/components/slot/UsageSlot.tsx`) is non-modal. It takes focus on open, closes on mousedown or focusin outside it, but the owner row (summary button and refresh button) does not count as outside. So focus can sit on the owner row, or on `document.body`, while the popup is open. How should Esc close it in that state? (The centered picker is already settled: shared Modal, APG dialog-modal; not researched here.)

## Sources fetched (2026-12-20)

| Source | Version |
|---|---|
| radix-ui/primitives `packages/react/{dismissable-layer,use-escape-keydown,focus-scope}` | main @ 72b4895e768dd6d54ba7e737413b0e48baad43a3 |
| whatwg/html `source` (close requests, popover) | main (raw, 2026-12-20) |
| mdn/content `web/api/popover_api/using/index.md` | main |
| w3c/aria-practices patterns: disclosure, menu-button, menubar/menu, combobox, dialog-modal | main |
| microsoft/vscode-docs `api/references/when-clause-contexts.md` | main |
| microsoft/vscode `suggestController.ts`, `parameterHints.ts`, `notificationsCommands.ts`, `hoverActions.ts` | main @ efda38e70c05a91a89e6d8261990aa2463b935bd |
| zed-industries/zed `assets/keymaps/default-windows.json`, `crates/ui/src/components/{context_menu,popover_menu}.rs` | main @ ea378e1a69fad0984c8507b5dfa1f3e126348d6c |
| Local clones: paseo bbe3f1732, t3code 5378f87f9, orca df7460af4, vibe-kanban 78580443f | as pinned |

Could not open or verify: the Zed docs site pages (only the source files above were read); the Esc keybinding for `HideContentHoverAction` in VS Code (the file read showed the action but its key is declared elsewhere, not located); Radix `FocusScope` unmount focus-restore lines were not read in full.

## 1. Radix UI (DismissableLayer, useEscapeKeydown, FocusScope)

**Where the Esc listener is.** It is on the document, capture phase, not on the layer element:

```
ownerDocument.addEventListener('keydown', handleKeyDown, { capture: true });
```
(`dismissable-layer.tsx`, effect gated by `isHighestLayer`; same call in `use-escape-keydown.tsx`.)

**Topmost-layer check.** The listener is only attached for the highest layer:

```
const isHighestLayer = node ? index === layers.length - 1 : false;
...
React.useEffect(() => {
  if (!isHighestLayer) { return; }
  ownerDocument.addEventListener('keydown', handleKeyDown, { capture: true });
```

**Focus independence.** `handleKeyDown` checks `event.key !== 'Escape'` and IME composition (`event.isComposing || event.keyCode === 229`), then `onEscapeKeyDown?.(event); if (!event.defaultPrevented && onDismiss) { event.preventDefault(); onDismiss(); }`. There is no check that `event.target` is inside the layer. So Esc dismisses the topmost layer wherever focus is (on the trigger, on body, elsewhere). The consumer can veto with `onEscapeKeyDown` + `preventDefault`.

**Outside focus and the trigger.** A separate focus-outside rule dismisses on focus leaving (`useFocusOutside`, `onFocusCapture`/`onBlurCapture` on the layer root, "Listens for when focus happens outside a react subtree"). Radix Popover lets the trigger count as inside via `onInteractOutside`/branches (`context.branches`, `isPointerDownOnBranch`); this is the same owner-row exemption the usage popup implements by hand.

**FocusScope when the focused element is removed.** Only the trapped case repairs focus:

```
// When the focused element gets removed from the DOM, browsers move
// focus back to the document.body. In this case, we move focus to the
// container to keep focus trapped correctly.
function handleMutations(mutations) { ... if (focusedElement !== document.body) return; ... focus(container)
```
(inside `React.useEffect(() => { if (!trapped) { return; } ...`). A non-trapped scope has no such repair, so focus can fall to `body` and Esc still works only because the Esc listener is document-level.

Link: https://github.com/radix-ui/primitives/tree/main/packages/react/dismissable-layer/src/dismissable-layer.tsx (lines 186-230, 646-720); `focus-scope/src/focus-scope.tsx` (lines 144-251).

## 2. HTML spec / MDN popover (`popover="auto"`)

- Spec, close requests: "In an implementation-defined (and likely device-specific) manner, a user can send a close request to the user agent. This indicates that the user wishes to close something that is currently being shown on the screen, such as a popover, menu, dialog, picker, or display mode." Example list: "The Esc key on desktop platforms."
- Spec, the key path: "the user agent will first fire an appropriately-initialized keydown event. If the web developer cancels the event by calling preventDefault(), then nothing further happens. But if the event fires without being canceled, then the user agent proceeds to process close watchers."
- Spec, "process close watchers": takes "the last item in ... groups" and iterates "closeWatcher of group, in reverse order" (topmost first). Nothing in the algorithm mentions focus. The popover's close watcher is established when it is shown (`popover close watcher`).
- Spec note: "Light dismiss means that clicking outside of a popover whose popover attribute is in the Auto or Hint state will close the popover. This is in addition to how such popovers respond to close requests."
- MDN: "The popover can also be closed, using browser-specific mechanisms such as pressing the Esc key." and "when closing the popover via the keyboard (usually via the Esc key), focus returns to the invoker."

So the platform closes the topmost auto popover on Esc regardless of where focus is, and the keydown can be canceled first by page code (the page gets the first chance).

Links: https://html.spec.whatwg.org/multipage/interaction.html#close-requests-and-close-watchers ; https://developer.mozilla.org/en-US/docs/Web/API/Popover_API/Using_popover

## 3. WAI-ARIA APG

- Disclosure pattern keyboard table lists only "Enter" and "Space" (toggle). There is no Esc row. APG does not define Esc for disclosure.
- Menu button: "Enter / Space: opens the menu and places focus on the first menu item." Menu: "Escape: Close the menu that contains focus and return focus to the element or context, e.g., menu button or parent menuitem, from which the menu was opened." The keyboard contract is defined for focus inside the popup, because APG moves focus into the menu on open.
- Combobox: "Escape: Dismisses the popup if it is visible." (The key applies on the combobox input, which is the trigger, with DOM focus there: the popup is visually shown but DOM focus stays on the input via aria-activedescendant.) Also: "users can navigate the set of available choices in a combobox popup or menu and then press escape, which closes the popup or menu without changing previous input."
- Dialog (modal): "Escape: Closes the dialog." Modal only; "Windows under a modal dialog are inert."
- APG has no separate non-modal popover pattern in the files read; the closest are combobox (Esc from the trigger with the popup visible) and menu (Esc from inside, focus returns to the trigger).

Links: https://www.w3.org/WAI/ARIA/apg/patterns/{disclosure,menu-button,combobox,dialog-modal}/

## 4. VS Code (visibility contexts)

`when-clause-contexts.md` lists visibility contexts: `suggestWidgetVisible` ("Suggestion widget (IntelliSense) is visible."), `parameterHintsVisible`, `codeActionMenuVisible`, `notificationCenterVisible`, `notificationToastsVisible` ("Notification toast is visible at the bottom right of VS Code."), `findWidgetVisible`, `renameInputVisible`.

Source, `notificationsCommands.ts` (Esc bound on visibility, with focus only as a priority tiebreak):

```
id: HIDE_NOTIFICATIONS_CENTER,
weight: KeybindingWeight.WorkbenchContrib + 50,
when: NotificationsCenterVisibleContext,
primary: KeyCode.Escape,
...
id: HIDE_NOTIFICATION_TOAST,
weight: KeybindingWeight.WorkbenchContrib - 50, // lower when not focused (e.g. let editor suggest win over this command)
when: NotificationsToastsVisibleContext,
primary: KeyCode.Escape
...
weight: KeybindingWeight.WorkbenchContrib + 100, // higher when focused
when: ContextKeyExpr.and(NotificationsToastsVisibleContext, NotificationFocusedContext),
primary: KeyCode.Escape
```

This is the exact case: a non-modal toast that need not hold focus. Esc closes it by visibility, at lower priority when the toast is not focused so the editor's own Esc consumers win first.

`suggestController.ts`: `handler: x => x.cancelSuggestWidget(), kbOpts: { weight, kbExpr: EditorContextKeys.textInputFocus, primary: KeyCode.Escape, ...}` (the command is guarded by suggest visibility in its precondition, not read in full: unverified). `parameterHints.ts`: `kbExpr: EditorContextKeys.focus, primary: KeyCode.Escape` (editor focus plus a visibility precondition, the precondition line not read: unverified). These popups are driven by editor focus because the editor keeps focus while they show.

Links: https://github.com/microsoft/vscode-docs/blob/main/api/references/when-clause-contexts.md ; https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/notifications/notificationsCommands.ts

## 5. Zed

`default-windows.json`: the first block has no `context` and binds `"escape": "menu::Cancel"` (plus `"ctrl-c": "menu::Cancel"`); other blocks bind Esc by context: `"Editor"` -> `editor::Cancel`, `"BufferSearchBar"` -> `buffer_search::Dismiss`, `"DebuggerHoverMenu"` -> `menu::Cancel`, `"Editor && DebuggerHover"` -> `editor::Cancel`.

Zed dispatches actions through the focus tree, so a popup handles `menu::Cancel` only while focus is inside it. Zed's popovers are built to keep that true:

- `popover_menu.rs`: `let previous_focus_handle = window.focused(cx);` on open; on `DismissEvent`: `if modal.focus_handle(cx).contains_focused(window, cx) && let Some(previous_focus_handle) = ... { window.focus(previous_focus_handle, cx); }`; on open `window.on_next_frame(move |window, cx| { window.focus(&focus_handle, cx); })`.
- `context_menu.rs`: `cx.on_blur(&focus_handle, window, ...)` calls `this.cancel(&menu::Cancel, window, cx)` (blur dismisses it).

So in Zed a popover is closed on blur and focus is moved into it on open: pattern (iii). There is no "popover open" context for Esc.

Links: https://github.com/zed-industries/zed/blob/main/assets/keymaps/default-windows.json ; `crates/ui/src/components/popover_menu.rs`, `context_menu.rs`.

## 6. Local clones

- **vibe-kanban** (78580443f): the central registry (`packages/web-core/src/shared/keyboard/registry.ts`) has rows `{ action: Action.EXIT, keys: 'esc', scopes: [Scope.DIALOG] }`, `Scope.CONFIRMATION`, `Scope.KANBAN`, `Scope.SETTINGS`. The dialog toggles scopes by open state, not focus (`packages/ui/src/components/KeyboardDialog.tsx`): `if (open) { enableScope(DIALOG_SCOPE); disableScope(KANBAN_SCOPE); disableScope(PROJECTS_SCOPE); }`, with `useHotkeys('esc', ..., { enabled: !!open, scopes: [DIALOG_SCOPE] })`. It uses `@radix-ui/react-popover` (`packages/ui/src/components/Popover.tsx`) and Radix dialog for the popups themselves. Pattern (i), by open-state scope, for dialogs.
- **paseo** (bbe3f1732): row-level `when` conditions include open-state flags: `{ id: "agent-interrupt", combo: "Escape", when: { commandCenter: false, focusScope: ["message-input", "other"] } }` and `if (when.commandCenter === false && context.commandCenterOpen) return false;` (`keyboard/keyboard-shortcuts.ts:1141, 1314`). The command center and the menu overlay keep their own Esc: `menu-overlay.tsx`: `if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); onClose(); return true; }` with `restoreFocusRef`. Pattern (i) for suppressing global rows plus (ii) own Esc for overlays.
- **t3code** (5378f87f9): central keybindings with a `when` AST over a context object (`apps/web/src/keybindings.ts`, `terminalFocus`, `terminalOpen`, `previewFocus`); components keep their own capture-phase Esc: `CommandPalette.tsx:506-513` `window.addEventListener("keydown", onEscapeKeyDown, true)` with `preventDefault()+stopPropagation()`. Comment in `ChatView.tsx:6888`: "An unavailable command should not shadow contextual shortcuts such as Escape to close a dialog." Uses `@base-ui/react` for popups. Pattern (ii) beside the keymap.
- **orca** (df7460af4): no keymap condition for popovers; each popover handles Esc on its own element (`DiffCommentPopover.tsx:211`, `e.key === 'Escape' -> e.preventDefault(); onCancel()`, on the textarea that holds focus) and page-level handlers skip when `event.defaultPrevented` (`ArtifactsPage.tsx:68`). Pattern (iii) plus a defaultPrevented courtesy.

No clone ties a non-modal popup's Esc to an "area of the focused element" while focus is elsewhere. Where a popup can be open with focus outside, they either use a document-level capture listener while open (ii) or an open-state flag/scope (i).

## Convergence

1. Esc closing a visible, non-modal popup is not tied to focus being inside it in the platform (HTML close watchers: topmost first, no focus test), in Radix (document-level capture listener for the highest layer), and in VS Code (toast: bound on `NotificationsToastsVisibleContext`, lower priority when not focused).
2. A popup that is the current topmost layer gets Esc before general/global handling: HTML top-of-stack, Radix `isHighestLayer`, VS Code weight ordering, the paseo and vibe-kanban `when`/scope exclusions.
3. The page may veto: `preventDefault` on keydown (HTML close request), `onEscapeKeyDown`+`preventDefault` (Radix), `event.defaultPrevented` guards (orca).
4. Where popups are tied to focus (APG menu, Zed), they make that true by moving focus in on open and restoring it to the trigger on close.

## Divergence

- Focus-tree sources (Zed, APG menu) keep Esc as a focus-inside rule and force focus into the popup; visibility sources (HTML, Radix, VS Code toast) do not.
- Trigger-with-popup-visible (APG combobox) applies Esc with focus on the trigger, but only because DOM focus never left the input.
- Keymap-vs-component: VS Code and vibe-kanban put popup Esc in the central keymap via visibility context or scope; t3code, paseo overlays and Radix keep it in a layer-level listener outside the keymap.
- APG disclosure defines no Esc at all.

## Fit for this app (usage popup)

| Pattern | Sources | Confidence |
|---|---|---|
| (i) keymap row `Esc -> usagePopup.close` with a "popup open" condition, resolved above `global`, lower priority than focused-area rows | VS Code toast rows with `when: NotificationsToastsVisibleContext` and the weight comment "lower when not focused"; vibe-kanban `scopes` enabled by open state; paseo `when.commandCenter` flags | likely: it matches the toast case exactly; the row shape needs the keymap to support a state condition (the app's rows already have `when?`) |
| (ii) layer-level document capture Esc outside the keymap | Radix `DismissableLayer` (confirmed, quoted); HTML close watchers (confirmed); t3code CommandPalette and paseo menu-overlay (confirmed) | confirmed as convention, but it bypasses the one-keymap goal and needs an ordering rule against keymap rows |
| (iii) keep focus inside so the popup's own area resolves Esc | Zed popover focus-in plus blur-dismiss (confirmed); APG menu "return focus" (confirmed); Radix trapped scope repairing body focus (confirmed, trapped only) | likely for focus inside; does not cover the owner-row exemption, which by design lets focus sit outside the popup |

Recommendation: the usage popup is the VS Code toast / Radix non-modal layer case, so pattern (i) is the closest convention that keeps one keymap: a row `{ key: Esc, command: usagePopup.close, area: global, when: usagePopupOpen }`, evaluated after focused-area rows (so an inner Esc consumer, such as a text field or the Modal, wins first), with the popup's own area row also present for focus-inside. Add (iii) as the base behaviour (focus into the popup on open, return to the owner on close, as already done on open), and do not put a layer-level listener in unless the keymap cannot express the condition. Confidence: likely (conventions confirmed; the exact fit to this resolver is a design inference, not a quoted rule).

Caveat: for `document.body` focus after the focused element is removed, only pattern (i) or (ii) covers it; (iii) alone does not, since non-trapped Radix scopes do not repair body focus either.
