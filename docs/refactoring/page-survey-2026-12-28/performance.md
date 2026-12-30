# Page survey: performance and life cycle

**State on 2026-12-30 (S90):** finding 1 (b) is built as a quiet time of 50 ms between two drawings, `../../process/S90-shell-refactor/measured-chat-quiet-time.md`; finding 2 was measured and left (0.05 to 0.8 ms a drawing up to 400 KB of thinking text, 5 to 6 ms at 4 MB); finding 5 is fixed (one boot order).

Checkout I:/engram-qa/page-survey, master 6b576e2ba. Read only; nothing was run. Labels: [read] = seen in code, [measured] = a number recorded in the repo, [inferred] = my conclusion, not checked.
Library sources (xterm 6.0.0, @tauri-apps/api 2.11.0) were read in node_modules of other worktrees, tauri 2.11.3 in the cargo registry.

## Verdict
The one page cost a user can feel is a long chat while it streams: 39 ms of main thread per delta at 100 turns, 78 ms at 300 [measured, S76 README], also paid in part by chats in hidden tabs. T-347 is probably caused by the form in which Tauri delivers output (a script text per message), not by objects our page keeps; nothing on the page was found that holds terminal output. The rest is small. Listener and timer clean-up is good.

## Old page rows (perf-C-frontend.md)
| Row | State |
|---|---|
| F1 markdown re-parse, typing | fixed by S76: Markdown, ItemRow, StructuredTextView, ToolGroupRow are memo. Left: one setItems per frame (finding 1) |
| F2 hidden chats | open (finding 1) |
| F3 tool-result JSON parsed 2-4 times | gone for tool results; a smaller form is left for thinking rows (finding 2) |
| F4 click redraws every slot | trigger still there (LayoutLeaf.tsx:104-107; shell side is audit #3), but the conversation is now behind memo, so a click no longer costs O(conversation) |
| F5 fit() per resize callback | open: TerminalSlot.tsx:125 |
| F6 one script per frame | fixed by S84 / ADR-0560 |
| F7 chat history without a cap | open: structuredAccumulator.ts items (78), seenUserUuids (87) are only emptied by reset() |
| L1 replay copies the list per frame | open, goes with finding 1 |
| L2 one bundle | open and grown (finding 4) |
| L3 WebGL per tab show, L5 DOM mode | unchanged, still low |
| L4 hidden reference graph refetches | unchanged; library screens do the same (minor) |
| L6 | not re-checked |

## Findings

### 1. A streaming chat renders per message, over all rows, hidden or not
- Where: src/components/slot/RichSlot.tsx chunk callback (setItems([...acc.snapshot()]), refreshQueued, setTurnDone per frame); StructuredTextView.tsx:551-561 (groupToolRuns, kinds, positions, two passes, then rows.map over everything); WindowLayout.tsx tab canvases display:none; protocolClient.ts:507-518 flush loop.
- Evidence: S76 README: main thread per streamed delta after its fix, median / p95: 39 / 61 ms at 100 turns, 78 / 116 ms at 300 [measured, headless Edge]. Rows are memo, so what is left is list work plus browser style and layout of the whole conversation [inferred; the split was not measured]. No visibility check in RichSlot [read]. A hidden tab saves layout, not the React part [inferred]. Frames in one Channel message fall into one task and probably one render, so S84 already helps bursts [inferred].
- How often: every stream message, for each streaming chat of the window. More than about 25 messages a second at 100 turns fills the thread; typing in any slot of that window then lags.
- Change: (a) measure one delta: script against style and layout. (b) Publish at most once per animation frame, one setItems for a whole replay; a timer must stand in where a hidden page gets no frames. (c) While the tab is hidden, feed the accumulator only and publish on show (TabShownContext exists). (d) Make the render cost follow the tail: keep finished turns as memoized blocks, so grouping and rail positions run on the open turn only. (e) If layout dominates, try content-visibility on finished turns; it touches scroll-follow (ADR-0242).
- Gain: (b) and (c) bound the number of renders, (d) and (e) the cost of one. L1 goes away with (b).
- Size: b S, c M, d M, e S to try.
- Risk: turn boundary and interrupt handling must stay per frame in the callback (ADR-0244), awaiting (FIX 5b), first-run screen (ADR-0145), queued rows (ADR-0231). Tests: RichSlot.test, slotReplayRestart, slotTagGate, StructuredTextView, ToolGroupRow; scroll follow.
- Kind: (b), (d) internal, at most a frame later. (c) is behaviour: DOM of a hidden chat is stale for LLM/CDP readers.
- Decision: S76 parked (b) and (c) "only if it is still heavy"; the numbers say yes. Only (c) needs an answer (may a hidden chat's DOM be stale?).

### 2. Thinking rows are JSON-parsed on every render
- Where: StructuredTextView.tsx rowKindOf (370) -> isEmptyThinking (363) -> extractText (67); called for each item from kinds (554) and again inside groupToolRuns (toolRuns.ts runRoleOf) for items after a tool.
- Evidence: JSON.parse of the whole thinking text plus trim, for every thinking item outside a bundle, on every streamed render, outside the memo rows [read]. The S76 bench conversation is described as answers with a code block, so this share is probably not in its numbers [inferred].
- Cost: grows with total thinking text; matters only in long sessions of models that send plain thinking. Not felt in short ones.
- Change: decide it once per item: a WeakMap keyed by item, valid because a changed item is a new object (structuredAccumulator.ts:76), or a flag set in the accumulator.
- Size S. Risk low: rail and DOM must use the same answer (ADR-0051). Tests: StructuredTextView.test, toolRuns tests. Internal. No decision.
- Confirm: extractText self time in a CPU profile of a long thinking session.

### 3. T-347: what one output message leaves behind
Path [read]:
1. Shell: under 1,024 bytes Tauri runs a script "{ message: new Uint8Array([1,2,...]).buffer, index }" (tauri ipc/channel.rs, channel_on). Text is up to about 4 characters per byte, a new script each time. From 1,024 bytes: a small script, then invoke + fetch + promise chain.
2. Channel (api core.js): keeps a message only while an earlier index is missing.
3. splitOutputMessage (outputBatch.ts:26): DataView, array, one slice() copy per frame.
4. raiseOutputFrame (tauriTransport.ts): decodeReplayMarker makes a DataView; peekFrameHeader a second DataView, a Uint8Array for the id, a BigInt for seq; bytesToUuid joins 20 strings per frame (wsFrame.ts:117); then three short-lived objects (header, spread with payload, normalized message).
5. handleOutput: a generator and one chunk object per view. Live frames are not stored.
6. xterm WriteBuffer holds the bytes until parsed, up to 50 more processed chunks while busy. Each scrolled line makes about two ScrollState objects in Viewport._sync. A full scrollback (default, 1,000 lines) recycles its lines.
Who keeps a reference: nobody after parsing. heldFrames and buffer are emptied on flush, detach and overflow. That agrees with the forced collection (about 1,000 MB to 12 MB).
Inference: short-lived page objects die in the engine's cheap young collections and would not pile up to GBs. What piles up must sit in the old or external space: script sources with their compiled code and constant arrays, or array buffers. That points at step 1, not at our decode code. NOT proven.
- How often: only with endless output. Normal agent output will not show it.
- Do first: one heap snapshot without forced collection, or allocation sampling, after 20 s of the S87 spew. It needs the user's approval as load. If "(compiled code)", "(string)" or "system / Script" lead, page tidying will not help and the fix is the delivery form.
- If so: another carrier (own URI-scheme fetch or WebView2 shared buffer) or a later Tauri. tauri#16786 raises the script limit to 16 KiB: fewer scripts but the same text per byte, so it may not lower memory. Size L, touches ADR-0560 (order against events). Decision: does it matter now?
- Cheap page tidying, honest value small: view instead of slice(), one DataView, remember the last id's 16 bytes and string, no throw-away marker decode. Size S, tests outputBatch.test (golden), wsFrame.test, tauriTransport.test. Do it only if the snapshot shows it.

### 4. One bundle of 2.77 MB, up 25 % in two weeks
- Where: LayoutLeaf.tsx:16-20 imports every slot; slots/settings/registrations; pcLink/register.ts:5-6 imports the PC and the phone page both; AppLayout.tsx:10-13 the phone dialogs. No import() or lazy in src [read].
- Evidence: built index-*.js 2,219,469 bytes on Dec 14 (audit), 2,766,632 on Dec 28 in the mobile worktree [measured file size; that build may differ slightly from master]. Minified packages: KaTeX 272 KB, xterm 345 KB + WebGL addon 127 KB, dagre 49 KB.
- How often: once per window. On the PC a new window usually takes the prewarmed one (ADR-0299), so only app start and a second quick pop-out pay. On a phone every cold start pays, on a slower CPU. Not measured in either; may well not be felt on the PC.
- Change: React.lazy at the slot switch for the reference graph (React Flow + dagre) and the settings panels, and the phone parts by isPhone(). These have clean edges: their commands do not import the screens. Library and preset editor are entangled (components/preset <-> slots/library, survey D1), so later. Leave Markdown/KaTeX: chat is a first screen.
- Gain: less script before first paint and less memory in each window, the hidden spare one included. Size not known; the graph and settings are the smaller part of the bundle.
- Size S to M. Risk: a short blank on first open; SlotErrorBoundary must catch a failed load; tests that render these slots synchronously need await. Tests: LayoutLeaf.anotherDaemon, SettingsSlot, ReferenceGraph.
- Kind: a blank for a moment at first open (visible, tiny). No decision. Measure first: evaluation time before webview_painted on PC and phone.

### 5. A PC window starts its event bus only after the daemon attach settles
- Where: src/App.tsx boot effect: phone awaits waitForTransportInit(), PC awaits attachDaemonAtBoot(). initEventBus registers the only layout:updated listener (viewStore.subscribeViewEvents) and __engramCmd.
- Evidence [read]: until the attach answers, a split, focus or content change made in this window has no listener. Afterwards initMainWindowFromBackend pulls only main's tabs and active layout; WindowLayout pulls only layouts it never had. The phone was changed for this reason (its first try takes up to 20 s). How long the PC attach can take with a daemon that hangs was not traced; with none running the link retries by itself and the first try probably fails fast.
- Change: use the phone's order everywhere: bus after transport init, agent and profile pulls after the attach.
- Gain: one boot order instead of two, and no window in which the screen ignores the user. Rare; most starts will not show it.
- Size S. Risk: the "first connected is skipped" rule in eventBus (171 ff.) then sees the first connection and resyncs, as on the phone: one double pull. Tests: App.test, eventBus tests.
- Kind: internal. No decision.

### 6. Terminal fit on every resize callback (old F5)
- Where: TerminalSlot.tsx:108-134. Only the send to the PTY waits 50 ms.
- Cost: during a divider or window drag, per visible terminal and per column crossed, xterm reflows its scrollback (1,000 lines).
- Change: at most one fit per 50 ms while dragging, or one at the end.
- Size S. Visible: the text follows the drag less closely. Wait for the rework. Confirm with one 3 s drag recording over four terminals. Tests: slotInitialResize, slotReconnectResize, TerminalSlot.

### Minor, not worth a topic
- nativeScrollActivity.ts (installed in App.tsx) and the .xterm-viewport rules in index.css: xterm 6 scrolls its own element, and the CSS comment itself says these rules paint nothing. A listener and a test file with no effect. Kept on purpose; removing amends ADR-0053.
- Library slots in hidden tabs re-read all their queries on window focus and list changes (useLibraryTriggers.ts, invalidateLibrary), although showing the tab re-reads anyway. A few local reads per Alt+Tab; not felt.
- Agent list: an update redraws the slots' shells and the tree, cheap now. Not per output, so narrowing the selectors gains nothing visible.

## Looked at and fine
- Store selectors: none returns a new object or array (all useXStore calls listed). Contexts change with rows and tabs, not with output.
- Terminal output causes no React state. TabBar, AgentList and LayoutLeaf do not render per output frame. LayoutLeaf and SlotBody are memo; the divider drag changes four CSS variables.
- Long lists: library list and preset search use react-virtual, both trees react-arborist. The chat is the only long list without it (ADR-0242 context).
- Clean-up: observers, document listeners and intervals listed by search; those opened are released. Once per window: drag, keymap, scroll activity, focus report, library triggers. Per slot with a reason: ResizeObserver, IntersectionObserver, scroll follow.
- Intervals: wait seconds (only while streaming), usage minute tick, runtime poll (only while a panel is not settled).
- Hidden terminals: WebGL given back, parsing goes on by design (ADR-0056).
- Protocol client: buffers capped, timers cleared, one pending entry per request.

## Not looked at / unverified
- No measurement of my own. The T-347 cause, the script/layout split of finding 1 and all start-up times are open.
- T-331 is the daemon's kill lane, not a page matter; not pursued.
- PresetEditor and its rows, TabBar drag code, UsageSlot popup, DetailFlyout: only state, listeners and selectors, not every render path.
- wsTransport.ts (tests), android webview behaviour, CSS cost.
