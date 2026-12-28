# Page survey: duplicated functions, state, module boundaries

Commit 6b576e2ba, read only. "Measured" = own script (scan.cjs, scan.txt, edges.json beside this file); "read" = opened in the code; "inferred" is marked.
Script limits: TypeScript AST with local names and literals normalised, property names kept. Finds copies of one function or of 3-5 statements in a row; misses the same job written differently. Import counts are import statements (type-only included), tests and fixtures excluded.

## 1. Verdict
The page is in good order: no import cycle between files (measured, 365 files), one place each for "phone" and "finger", one API client, one command registry that menus and most clicks use. The real cost is in one spot: the library's data layer sits inside a screen folder and causes about two thirds of all screen-to-screen imports. After that come a few copied mechanisms (listen-then-read, argument checks, refusal wording, row requests, focus return).

## 2. Findings

### F1. Move the library's data layer out of the library screen (first step of T-148)
- Where: src/slots/library/{libraryQueries.tsx, libraryViewStore.ts, libraryActions.ts, kindIcon.ts, useLibraryTriggers.ts, detail/detailWords.ts}, src/slots/{libraryTriggers.ts, focusReport.ts}, src/components/preset/draftSummary.ts.
- Measured today: 56 imports from one screen folder to another (hosts components/layout and pages not counted), 22 of them preset -> library, 6 library -> preset; 31 host -> screen (normal); 17 from shared folders into screens: commands 9, device 5, store 3. libraryQueries.tsx alone has 26 importers, among them store/daemonReplaced.ts, device/BlockedLaunchDialog.tsx and pages/LaunchBlockedPage.tsx.
- Simulated: moving the first 8 files gives 56 -> 21; with draftSummary.ts 19; moving agentPresetsCollapse.ts and useAgentPresets.ts (one importer each, components/preset/AgentTargetEditor.tsx) into components/preset gives 16. preset -> library falls from 22 to 1 (DetailFlyout.tsx uses LibraryDetailPane's ItemDetail).
- These files import only api, store, lib, i18n and each other (read from the edge list), so nothing else must move.
- Update of survey item D1: preset -> library 22 (was 21), library -> preset 6 (6), store -> components 2 (2) plus store -> slots/library 1 (new, S75), store -> commands 1 (1), commands -> components or slots 9 (9).
- Change: a shared folder (for example src/library/), imports adjusted, no logic touched; then a vitest that reads the imports and holds the remaining ones as a fixed list that may only shrink. The repo has no ESLint or Biome config in its root or package.json.
- Size M (mechanical). Risk: low, module state must stay one instance; guards: tsc, libraryQueries.test.tsx, daemonReplaced.test.ts. Conflicts with any open branch that edits these files.
- Internal only. User decision: yes, T-148 is reserved for the user (criterion and scope).
- Left after it: agent -> layout dragRegion, settings -> layout bandAction, settings -> preset NewAgentPresetPicker, launch -> preset 2 and agent 1, preset -> settings leaveCheck and useSettingSend, slot -> settings leaveCheck and slot -> agent failureKinds, library -> preset 3 and slot Markdown.

### F2. One refusal-to-text function for the library and presets
- Where: refusalText (preset/AddItemsPopover.tsx:112), failureText (preset/presetWords.ts:43), editWhy (preset/useAgentPresetEdits.tsx:38), failureWhy (library/detail/detailWords.ts:9), mountFailureText (library/tree/mountActions.ts:33). No code wording at all: library/list/LibraryListPane.tsx fail :283, rename :467, restore :514 and :527, readErrorText (libraryQueries.tsx:62, used at LibraryListPane:727 and LibraryTreePane:310-311), tree/MountNamePrompt.tsx:48.
- Read: BusCommandError's message is "CODE: text" (api/agentClient.ts:237). So the list pane and the tree's read errors can show the raw code, while the detail pane words the same refusal. 'library-unavailable' has five wordings in en.ts (859, 957, 985, 1096, 1205). Escaping control characters is done inside three of the functions, by the callers of failureWhy in preset and graph, and not in LibraryDetailPane.
- "instanceof Error ? message : String" is written 24 times in 20 files (measured), four of them as named helpers: AgentList:151, daemonWait:66, libraryQueries:62, ReferenceGraphSlot:107.
- Change: lib/refusalText.ts: errorMessage(e), and refusalText(e, words) with a base table; a screen passes only the codes it words differently; escaping inside. Different sentences for one code can be intended (a preset, an item): keep those as overrides.
- Size M. Guards: presetWords.test.ts and the pane tests. The helper is internal; the list pane then shows other text = visible, wait for the rework. No decision.

### F3. "Listen first, then read" is written out five times, and three more places have weaker versions
- Where: settingsClient.ts:132 and keybindingsClient.ts:112 (install, 56 lines, identical in structure, measured), dock/windowFrame.ts:99, restoreClient.ts:143, theme/uiSettings.ts:41 (read). Beside them 9 hand-written tauriIpc adapters (settings, keybindings, restore, presetDrafts, tabDrop, windowFrame, snapOverlay, libraryViewStore, agentPresetsCollapse), each deciding on its own whether to pass the window target.
- Weaker (read): commands/viewCommandBridge.ts:98 listens once without a retry, and when that fails the window takes no bus commands; store/phoneLinkStore.ts:44 and layout/WindowLayout.tsx:137 do not retry the listen either.
- Cost: a fix to the order, retry or dispose rule must be made in each; comments already point at each other ("same clause as"). restoreClient fits only for the listen half: it pulls again until an answer came, on purpose; uiSettings reads once without a retry.
- Change: api/shellMirror.ts: listenThenPull({listen, onEvent, pull, onPulled, tag}) returning the disposer, and two adapters (all windows / this window). The rules for an old answer (rev, seq, pushed flag) stay with each caller; they differ for a reason.
- Size M. Guards: settingsClient, keybindingsClient, restoreClient, windowFrame, uiSettings tests. Internal only, except giving the three a retry (behaviour on failure only). No decision.

### F4. Argument checks of the page commands
- Where: requireCoords twice (slotCommands.ts:25, slotContentCommands.ts:22) and by hand in usageCommands.ts:73; slotId check in chatCommands:28, renderModeCommands:22, scrollCommands:22; optional text and boolean in peerCommands:30, :38 and phoneLinkCommands:12, :19; UUID pattern in agentTreeCommands:30 and tabCommands:257; value quoting: describeArg (tabCommands:40), JSON.stringify elsewhere.
- Difference that matters (read): null as "not given" is accepted by peers' text, settings.open, window.close and referenceGraph.show, but refused by peers' booleans and by both phoneLink helpers. An LLM that sends null for an optional argument gets different answers.
- Change: commands/args.ts (slotCoords, text, optText, optFlag, uuid, quote). Size S. Guards: slotCommands, slotContentCommands and the other command tests (they check the messages). Internal; accepting null everywhere is a small behaviour change for LLM callers. No decision.

### F5. Agent tree: six actions copy rowRequest
- Where: AgentList.tsx rowRequest :886 (3 users) against openInFocusedSlot :930, openByTap's show :957, killAgentGuarded :988, cancelReserved :1008, reparent :1025, commitEdit :1053: each writes busy mark, clear error, call, lost answer, set error, release by hand.
- Cost: the copies already differ: they show String(e), the newer ones errorText(e). Tests pin "Stop failed: Error: boom" (AgentList.test.tsx:1702). How often a real refusal is an Error object was not traced.
- Change: rowRequest takes an optional "may still finish" key and a "then"; about 60 lines less. Size S. Guards: AgentList.test.tsx, AgentListReparent.test.tsx. Internal if String(e) is kept; dropping "Error: " is visible, for the rework. No decision.

### F6. Small copies to fold in passing (S, internal)
- Focus return after a dialog host closes: the same ref and effect in LeavePrompt.tsx:41, PcDialogs.tsx:43, PhoneLinkDialogHost.tsx:28, ApprovalPopup.tsx:77 (read), a variant in device/PhoneDialogs.tsx:13. A hook useReturnFocus(open) beside ui/returnFocus.ts. When the opener is read differs (ApprovalPopup keeps it across questions): the hook takes the element. This is the one a new dialog forgets silently.
- useDebounced (preset/checkDelay.ts:10) = useSettled (LibraryListPane.tsx:103), while another useSettled (detail/useDetailRead.ts:15) behaves differently under the same name.
- parentOf (LibraryDetailPane:64, treeModel:24) beside parentFolder (listRows:98); lastPart exists but the cut is written again at LibraryListPane:421 and listRows:257.
- Box size observer in AgentList:690 and LibraryTreePane:389; reducedMotion in TabBar:572 and DockOverlay:17.

### F7. Two clicks rebuild a command's safety steps by hand
- Where: the tab's close button (WindowLayout.tsx:317) calls confirmLeave, closeAsking and closeTab itself; tab.close (tabCommands.ts:91) has the same through leaves and closeAsking. AgentMonitoringPicker.tsx:85 calls confirmLeave and assignAgent itself.
- Equal today (read). Cost: a third "unsaved" check must be added in both routes, and nothing fails if one is missed.
- Change: the close button calls runAsHuman('tab.close', {window, view}) and keeps its "already gone" handling. The picker has no command that takes an agent; leave it or add one. Size S. Guards: WindowLayout and tab command tests. Internal. No decision.

### F8. Tabs are loaded by two owners at start (low priority)
- Where: store/viewStore.ts subscribeViewEvents and initMainWindowFromBackend (called from eventBus.ts:74, :100) and WindowLayout.tsx:129-170, :208.
- Read: every window hears window:tabs-updated twice; the main window reads list_tabs and the active tab's layout from both; initMainWindowFromBackend has no window check, so a pop-out reads the main window's tabs and layout too. Version checks make it harmless.
- Change: keep WindowLayout's load, drop the other pull. Whether a pop-out needs main's tabs at boot was only looked up by name (the uses found take the window's own label or handle an absent one). Size S, risk medium (boot order). Guards: viewStore.test.ts, eventBus.test.ts, WindowLayout.test.tsx. Internal.

### Adding things: what is forgotten silently
- Store that keeps daemon data: three places by hand: subscription in eventBus.ts, reload in resyncAfterReconnect (:34), drop in daemonReplaced.ts. The test lists today's stores only, so a missing one shows as old data after the phone changes PC. One registerDaemonStore({drop, reconnected}) would tie the last two (S, internal); worth it with the next such store.
- Command: import in contributions.ts (missing = the command does not exist); without help it is left out of the agent bus with no warning (viewCommandBridge.ts offeredCommands), by design; without leaves a command that replaces a slot drops typed settings.
- Dialog: Back, Esc order and inert come from ui/Modal; focus return of a host does not (F6).
- Setting: the shell registry is the table; the page adds a row and, for a live effect, one subscriber. Fine.

## 3. Looked at and fine
- Phone or finger: decided once each (device/phone.ts, device/pointer.ts and presses.ts). isPhone() is asked in 14 files outside phone.ts, nearly always for something the phone cannot do; sizes go by pointer. Two places in the library ask isPhone to drop "Open with the PC's program" (LibraryDetailPane:243, listRows:198): the same rule twice, not worth an item.
- AddPhoneDialog and RenamePhoneDialog, NewKeyRow and NewIdRow look alike (0.61 and 0.60) but differ for reasons (phone gone, two notice places). Leave for the rework.
- usageStore and runtimeStore keep revision rules that look alike; one is per vendor, one a single snapshot.
- peerStore listedPcs beside state: on purpose, it survives "not started".
- Terminal, chat and DOM slot share useAgentAbsence. Agent stop from the slot menu and from the tree use the same client call; the failure shows at a different place by rule.
- attachListKeys, attachEditorKeys, registerFollow: five equal lines each; no gain.
- Mascots: decided in the earlier survey.

## 4. Not looked at / unverified
- How things look, and the UI parts (other investigators). peerUi.tsx (991 lines, 16 importing files) holds general parts such as SendButton, NoticeLine, Sentence and CopyButton: only its exports and importers were listed.
- reference-graph/viewState.ts, dock/, usage slot internals, keybindingsCommands.ts, referenceGraphCommands.ts: script and grep only.
- Whether every daemon bus action has a page counterpart for __engramCmd (for example delete, move in the tree).
- Tests were found by name and grep, none was run. Overlap with open branches was not compared file by file.
