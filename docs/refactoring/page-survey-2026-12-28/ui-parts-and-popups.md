# Page survey: shared UI parts and shared UI behaviour

Source: I:/engram-qa/page-survey, 6b576e2ba. Everything below is READ from code in this run unless marked "inferred". Nothing was built, run or reproduced. Paths are under src/.

## 1. Verdict
S79 did the look: one Button/Field/Dialog/Modal/ContextMenu/PopupSurface, and rawControls.test.ts holds screens to it. What is not shared is popup BEHAVIOUR: only ContextMenu has the full set; five other popups each carry a different part of it, and FloatingLayer does not know about modals. That gap produces wrong behaviour today (F1, F2). The other findings are smaller repeats.

## 2. Popup table
"keymap" = Esc is the `popup.close` row of ADR-0530; "own" = a React keydown handler that needs the focus inside. (!) = differs with no stated reason. No popup closes on window blur; that is the same everywhere.

### Not modal
| Popup | Opens from | Outside press | Esc | Focus leaves | Tab hidden | Phone Back | Focus after closing | Placement | Keyboard inside |
|---|---|---|---|---|---|---|---|---|---|
| ContextMenu: agent row, library tree row and "more", list row/background/filter, preset row, tag chip, graph node, language, RowMenu, phone TabMenu | right click, long press, Menu key, button | closes | keymap, registered | closes | closes, no focus move | closes | opener, then focusFallback, then slot root | FloatingLayer | arrows, Home/End, Enter, Tab closes |
| SlotContextMenu | slot right click, phone "more" | as above | as above | as above | as above | as above | as above | FloatingLayer portal=false (stated, T-280) | as above |
| Usage popup (slot/UsageSlot.tsx UsagePopup 866) | summary button | closes, summary row exempt (stated) | keymap, registered | closes, summary row exempt (stated) | stays, comes back with the tab (!) | closes | button on Esc/Back; stays put on outside press | own placePopup 836, in the slot's DOM (stated as "not yet", ADR-0498) | scroll keys, Tab |
| Add items / Relink (preset/AddItemsPopover.tsx 227) | "+", [Relink] | closes | own, not registered (!) T-286 | stays (!) T-286 | closes | closes | Esc: opener or editor root; outside: same if on body | FloatingLayer, rect copied at opening | search list |
| New-agent preset (preset/NewAgentPresetPicker.tsx Popup 198) | select button | closes, button exempt | own (!) | stays (!) | closes | closes | button; outside: button if on body | FloatingLayer, copied rect | search list, 2 rows |
| Unsaved drafts (slots/library/tree/UnsavedDrafts.tsx 33) | "N unsaved" | closes, button exempt, off while [Discard All] asks (stated) | own (!) | stays (!) | closes | closes | Esc: button; outside: nothing, so body (!) | FloatingLayer, copied rect | Tab only |
| Detail card (preset/DetailFlyout.tsx useDetailCard) | row press | closes, rows and overlays exempt (stated) | keymap presetEditor.closeCard | stays (stated: it accompanies the list) | hidden, returns (ADR-0539) | passed by (rework-notes) | row, else editor root | FloatingLayer fullHeight, live rect | up/down steps rows |
| Dim reason (EditorRow.tsx 212), graph tip (reference-graph/Popup.tsx) | hover, focus | n/a | n/a | n/a | hidden | passed by | n/a | FloatingLayer tooltip | none |
| Launch notice (launch/LaunchNoticePopup.tsx) | by itself | stays (a notice, stated) | own, only when focused (stated: must not take Esc from a terminal) | stays | per window | closes | last element outside the column | BottomRightColumn | x |

### Modal (all through ui/Modal.tsx, so placement, Tab trap, inert, outside press are shared)
| Dialog | Esc | Back | Focus after closing |
|---|---|---|---|
| AgentMonitoringPicker | closes, also outside press (ADR-0537) | closes | opener (own effect); after a choice: open decision ADR-0531 d5 |
| MoveUnderPicker (phone) | closes, also outside press | closes | nothing (!) |
| PC add / edit, phone add / rename (PcDialogHost) | closes unless waiting | same | opener (own effect) |
| PhonePcDialog (PhoneLinkDialogHost) | same | same | opener (a copy of the same effect) |
| LeavePrompt, ApprovalPopup | Cancel / Deny | same | opener (two more copies) |
| BlockedLaunchDialog, FolderPickerDialog (phone) | closes | closes | opener (useFocusBack) |
| Agent delete | cancel | cancel | opener, else tree (known gap T-344) |
| Remove PC/phone, new ID key (2) | cancel unless waiting | same | found again by test id |
| Phone: remove PC (PhoneConnectionTab RemovePc 169) | same | same | only after success; Cancel: nothing (!) |
| Detach default preset | cancel | cancel | origin |
| Library: name prompt, remove mount, rename plan (LibraryTreePane 73-190) | cancel | cancel | nothing (!) |
| Discard all drafts (UnsavedDrafts 98) | cancel | cancel | nothing (!) |
| Draft close, quit held | cancel | cancel | nothing (!); ApprovalPopup, which also comes by itself, does give it back |
| Restore | nothing | must answer | nothing; at startup there is no opener: fine |

### One shared behaviour
`usePopup({ref, owner, onClose(reason), focusBack, paused})`, taken out of ContextMenu.useMenuFocus (174-277) and used by it:
- capture-phase press outside popup+owner closes; focusin outside closes; tab hidden closes without a focus move; Back closes;
- Esc through registerOpenPopup + provideWidgetHandler, with ContextMenu's own-key branch where no keymap acts;
- one focus rule: Esc/Back/choice give it to the opener, else the fallback; an outside press only if the focus ended on the body.
Must keep a difference: detail card (stays with focus outside, passes Back, survives its tab), launch notice (never a popup for Esc), tooltips, usage popup's summary row and drafts' question (`owner` / `paused`), and the pickers that are modals.
Search popovers meet ADR-0530's three conditions once they close on focus leaving: focus starts inside, the owner is a button.

## 3. Findings

### F1. Popups opened inside a dialog are dead (phone: refused start)  [bug, behaviour]
Where: ui/modalStack.ts apply/block (147-176) · ui/FloatingLayer.tsx 149 · device/BlockedLaunchDialog.tsx 23-40 · launch/BlockedAgent.tsx · preset/AddItemsPopover.tsx, DetailFlyout.tsx 536.
Evidence (read): the stack marks every body child added while a modal is open `inert` unless it belongs to a modal; FloatingLayer always portals to the body; BlockedLaunchDialog is a Modal that holds the preset editor. So its [Relink] popover and its row menu get `inert`: no focus, no tap. No exception exists (searched `inert|createPortal|document.body` over src). PhoneDialogs.test.tsx 283 clicks the menu item and passes because jsdom does not enforce inert (modalStack.test.tsx 4 says so). Not reproduced on a device.
Cost: on a phone the dialog exists to fix a refused start, and [Relink], its main repair, cannot be used. The PC window (LaunchBlockedPage) is no modal and is fine.
Change: Modal provides its box through a React context; FloatingLayer portals into that box when there is one. That settles inert, stacking, Tab trap and "outside" together. Esc needs care: Modal pauses the keymap, but isKeymapInstalled() stays true, so in a dialog ContextMenu ignores Esc and the dialog would close instead; "keymap acts here" must mean installed AND not paused.
Gain: menus and popovers become usable in any dialog. Size S-M. Risk: a `position: fixed` box in the scrolling dialog box (no transform there today). Tests: FloatingLayer, modalStack, ContextMenu, PhoneDialogs; add an assertion that the popup has no inert ancestor. Amends ADR-0429's "child of the body". User decision: no. Confirm on the emulator first.

### F2. Popups are painted over dialogs  [bug, visible]
Where: ui/Modal.tsx 177 (z 50) against ContextMenu 1000/1001, AddItemsPopover 200, NewAgentPresetPicker 268, UnsavedDrafts 158, UsageSlot 958 (1000), DetailFlyout 208 (900), EditorRow 221 (950); PopupSurface.tsx 9 leaves z-index to the caller.
Evidence (read): both sides are fixed children of the body, so the numbers compare directly. Menus and the usage popup close when a dialog takes the focus; the other four do not. So a dialog that comes by itself (approval, quit held) opens under an open detail card or search popover, and [Discard All] asks under its own list. (Usage popup sits in the slot and closes by focusin.) Whether they overlap depends on the window's size. Not reproduced.
Cost: a question that must be answered can be partly covered by an inert box; eight hand-picked numbers.
Change: FloatingLayer owns the layer number, below Modal; inside a dialog F1's portal puts it on top. Drop zIndex from the callers.
Gain: order right by construction. Size S. Tests: none guards it; add one. Comments and ADR-0276 say "menus 1000 and above": update. User decision: no.

### F3. One popup behaviour for the three search/list popovers and the usage popup  [behaviour; T-286 (1), T-340 (2)]
Where: AddItemsPopover 231-238, 294-334, 644-656 · NewAgentPresetPicker 145-153, 211-220, 245-249 · UnsavedDrafts 47-74, 162-166 · SearchList 90-95 · UsageSlot 836-843, 890-942 · ContextMenu 174-277.
Known in T-286: Esc works only with the focus inside. New here, what that means:
- a press on a heading, label or padding puts the focus on the body (browser rule, inferred); Esc then does nothing, because coreBindings' popup.close finds no registered popup;
- in the PC's launch-block window the same Esc reaches LaunchBlockedPage onKey (121) and closes the WINDOW instead of the Relink popover;
- after [Discard All] > Cancel nothing takes the focus, so the drafts list stays open and Esc is dead;
- Tab out leaves the popover open behind the focus.
The Esc handler is written 4 times, the outside press 5 times beside ContextMenu, the "focus fell on the body" timer twice (missing in UnsavedDrafts).
Usage popup besides: stays through a tab switch, right click in it opens the slot's menu (LayoutLeaf 109, no stop in the popup), covers the title row (T-340).
Change: usePopup (section 2); usage popup onto PopupSurface with owner = summary row and its ScrollArea kept.
Gain: about 100-150 lines less (estimate), one place for the next popup, T-286 (1) and T-340 (2) closed. Size M. Risk: closing on focusin while [Discard All] asks (needs `paused`); ADR-0530's rule that no text input may be the owner. Tests: ContextMenu.test, UsageSlot.test 691-733 and 1615-1733, AddItemsPopover.test 604-648, NewAgentPresetPicker.test 468-515, UnsavedDrafts.test 94-177. User decision: no (ADR-0530/0539 set the rule); can be split: hook extraction inside ContextMenu now, the four popups with the rework.

### F4. Focus return after a dialog: one hook  [part internal, part behaviour]
Where: the same effect in PcDialogs 33-48, PhoneLinkDialogHost 15-33, LeavePrompt 33-46, ApprovalPopup 73-83; near copies in PhoneDialogs useFocusBack, AgentMonitoringPicker 67-74, AgentList 719-724, PcConnectionTab NewKeyRow 840-845, PhoneConnectionTab NewIdRow 233-238, removal.tsx 102-110.
Missing: LibraryTreePane (prompt, remove, rename plan), UnsavedDrafts [Discard All], MoveUnderPicker, RemovePc on Cancel, DraftQuestionHost, QuitHeldQuestion (no focus call in those files; useConfirm gives none, ConfirmDialog.tsx 216).
Cost: after these the focus is on the body: the library tree's and list's keys do nothing until the next click.
Change: `useDialogReturn(open, fallback?)` in ui/ (record the active element in the opening render, return after unmount via mayTakeFocus), used by the hosts and by useConfirm. It stays with the host, as ADR-0484 d1 wants.
Gain: 4 identical copies to 1, 8 dialogs fixed. Size S. Risk: useAgentPresetEdits already returns focus after ask (skip there or drop its own); a dialog directly after another must not hand focus between them. Tests: PcConnectionTab, SettingsSlot/LeavePrompt, AgentMonitoringPicker tests; none for the library. Merging the four copies = internal, now. User decision: no.

### F5. Enter does nothing in the PC and phone forms  [behaviour]
Where: AddPcDialog, EditPcDialog, AddPhoneDialog, RenamePhoneDialog, PhonePcDialog: TextFields with no form and no Enter handler. MountNamePrompt (74) and FolderSection (188) submit on Enter; ConfirmDialog answers it.
Evidence: searched `<form|onKeyDown|Enter` in slots/settings; only settingControls handles Enter.
Change: optional `onSubmit` on Dialog that wraps body and actions in a form; SendButton type=submit; TextArea keeps its Enter. The input gate already refuses a held Enter only while holding or when begun elsewhere (inputGate.ts); AddPcDialog 93 warns of repeats on [Add]: keep.
Size S. Tests: PcConnectionTab.test. ui-rules has no row for it: a convention source is needed before building (CLAUDE.md), then no user question.

### F6. One submit flow for form dialogs  [internal]
Where: the same run / busy / ok / noAnswer / failed ladder plus "Esc and Back only while not waiting" plus Cancel becoming Close: AddPhoneDialog 37-66, RenamePhoneDialog 37-65, PhonePcDialog 49-81, EditPcDialog 116-163. MountNamePrompt 35-60 and UnsavedDrafts 76-119 have their own busy flag (no "after 1 s" label of settings-ui rule 6, which is app-wide).
Also: WaitButton (ui/daemonWait 273) and SendButton (pcLink/peerUi) are two buttons for one job; NoticeLine, ReadOnlyValue, CopyButton sit in pcLink though phoneLink imports them.
Change: `useDialogSubmit({send, onDone})` returning wait, notice, sent and the Esc/Back props; SendButton and ReadOnlyValue into ui/. AddPcDialog stays out: its phases, repeat and push rules are a real difference, as are removal.tsx's guards that outlive the dialog.
Gain: about 15 lines per dialog, one place for the no-answer rule. PhonePcDialog ignores `noAnswer`; as traced (api/phoneLink.ts is a plain invoke) it cannot get one, so no defect today. Size S-M. Tests: PcConnectionTab.test and the phoneLink tests. No decision. Best together with F5.

### F7. A shared list row and a shared failure line  [visible]
Row: ui/ has none. rawControls.test.ts lets SoftDisabledButton through as "a row of a list" in 5 files: AddItemsPopover 305, NewAgentPresetPicker 222, MoveUnderPicker 38, FolderPickerDialog 24, UnsavedDrafts 179, with padding 6-10 px and gaps that differ; SearchList 144 and AgentMonitoringPicker 168 are near it, and the latter has no listbox/option roles while SearchList does. ui-rules R30: a missing part goes into the set first.
Failure line: `color: var(--cue-warning)` inline 35 times; the exact alert paragraph 11 times (PresetEditor 6, AgentTargetEditor 3, DetailFlyout, LibraryDetailPane); the dismissable form 3 times (PresetEditor 449, LibraryTreePane 300, LibraryListPane 718). The same kind of event, a failed action, is amber there, red in dialogs, settings and fields (NoticeLine, .ui-field-error, RestoreModal 102), and a failed read is grey in the library tree and list (310, 725).
Change: `ListRow` (selected, detail, trailing) and `InlineNotice` (severity, onDismiss) in ui/. Extracting InlineNotice with today's colours is internal; one colour per meaning is visible.
Size S each. Tests: rawControls.test (list shrinks), uiParts.test, theme.test. USER DECISION: which colour a failed action has, and whether a failed read may stay grey.

### F8. Opener wiring  [internal; low value]
Six buttons repeat rect state + four-field copy of getBoundingClientRect + useOpenerPress + aria: TagChip, GeneralTab, LibraryListPane filter, LibraryTreePane more, RelinkButton, SectionButtons (RowMenu and SlotMoreButton are parts already). The rect is copied once, so after a window resize the popup is placed against the button's old place (FloatingLayer keeps the anchor given). `useMenuButton()` with an element anchor removes both. Size S. Do it with F3, not alone.

## 4. Order
Now: F1 (after a check on the emulator), F2, F4's merge, F6, extraction of the hook inside ContextMenu. With the rework: F3's adoption, F4's missing cases, F5, F7.

## 5. Looked at and fine
- Dialogs: every one goes through Modal/Dialog/ConfirmDialog; no hand-made portal, trap or backdrop. The input hold (ADR-0547) is in one place.
- Raw buttons and fields: held by rawControls.test.ts; each exception has a reason.
- Notice bands: one NoticeBand (ADR-0542). Launch notice: rightly not a popup.
- Menus: one ContextMenu; no second menu implementation.
- backLayers beside openPopups: two registries on purpose; Back is not Esc.
- Usage slot's inline styles: a measured table of its own (ADR-0261), not a copy of a shared look.
- Selected row look: one place (rowStates.css). Empty text: one constant. Spinner/LoadingPanel: shared; "Loading..." text lines in the editor are too small to merge.
- AddPcDialog phases, removal guards: complex for a reason.
- SectionHead and DisclosureButton look alike but differ: the second is context-free for chats with hundreds of rows.

## 6. Not looked at / unverified
- Nothing run: F1 on a device, F2 overlap, focus falling to the body on a padding press, resize behaviour.
- Read only in part: knocks.tsx, PcConnectionTab.tsx, LibraryDetailPane, uiParts.css, RichSlot/chat, TabBar rename field, AgentList row markup, SettingsParts, Field.tsx.
- Native OS dialogs and tray menus: out of scope.
- Line savings are estimates.
