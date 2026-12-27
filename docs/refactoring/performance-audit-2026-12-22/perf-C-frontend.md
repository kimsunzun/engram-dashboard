# Frontend performance audit (area C) - read-only, HEAD bb7ed0b3

Nothing was run, built or measured. "Proven by code" means the work demonstrably happens; it does not say how many ms it takes.

Build facts: no React Compiler. vite.config.ts:10 uses plain `react()`; babel-plugin-react-compiler is not installed (react-compiler-runtime is only a transitive dependency of @xyflow/react). React 19.2.7, Vite production defaults, no manual chunks. So nothing memoizes automatically. The only `memo()` in src are LayoutLeaf, SlotBody, GraphNode, RoutedEdge.

## Ranked findings

### F1. Every chat frame, and every keystroke in the chat box, re-renders the whole conversation and re-parses all its markdown
- Where: src/components/slot/RichSlot.tsx:192 (setItems per frame), :71 and :462 (input text is state of the same component), :398 (StructuredTextView not memoized, gets a new onGroupToggle each render); src/components/slot/StructuredTextView.tsx:650-714 (maps all rows, no memo, no virtualization), :551; src/components/slot/chat/Markdown.tsx:61-77.
- What: react-markdown 9.1.0 `Markdown()` builds a new unified processor and calls parse + runSync on every render, with no cache (node_modules/react-markdown/lib/index.js). The pipeline here is gfm + math + KaTeX + highlight.js "common" languages. Every finished assistant text is redone, not only the growing one.
- When: per rendered batch of frames while streaming (claude runs with --include-partial-messages, crates/engram-dashboard-agent/src/backend/claude/mod.rs:232; codex emits agentMessage deltas); per keystroke in the input box, streaming or not; on pin/unpin, status and agent-list changes.
- Cost: O(total conversation text) on the UI thread per render. Over one streamed answer the growing message alone is O(length x renders). `components={{pre: inline fn}}` (Markdown.tsx:69-72) also gives new component types each render, so code-block DOM under `pre`/`code` is remounted, not updated, even for finished messages (inferred effect, not observed: a text selection inside a code block is lost on each render).
- Limits checked: React batches setState calls that land before a render, so a slow render lowers the render count instead of queueing one per delta; the claude decoder merges neighbouring deltas only within one decode. Neither bounds the cost of one render. A keystroke render is synchronous.
- Effect: typing lag and dropped frames that grow with conversation length. Size of the lag not measured.
- Evidence: the work is proven by code; milliseconds need measurement. Cheap check: React Profiler (or a performance.now pair around StructuredTextView) on an existing long conversation, typing 10 characters while idle. Needs no load generator.
- Fix, in order:
  1. Mechanical, small: memo Markdown on its string, hoist plugins/components to module constants. A memo boundary over `t()` text must call useLanguage() (ADR-0373), because PreBlock shows a translated label.
  2. Mechanical, small-medium: move the input box and its state into a child component; memo StructuredTextView with a stable onGroupToggle.
  3. Behaviour change, small: coalesce frames to one setItems per animation frame (visible only; see F2).
  4. Design decision, large: virtualization. ADR-0242 rejected it as "not needed now", and scroll-follow relies on real content height. Do 1-3 and measure first.

### F2. Chats in hidden tabs do all of F1 too
- Where: src/components/layout/WindowLayout.tsx:261-275 (all tabs stay mounted, display:none, ADR-0056); RichSlot has no visibility check.
- When: per frame of every JSON-mode agent placed in any tab of the window. Cost: F1 x number of streaming chat slots, visible or not, on one UI thread per window.
- Not true of terminals: xterm pauses rendering when not intersecting (RenderService.ts:133-149) and TerminalSlot releases WebGL; only parsing continues.
- Effect: a background agent can slow typing in the visible tab.
- Evidence: proven by code. Magnitude: same Profiler check with a second streaming chat in another tab.
- Fix: keep feeding the accumulator, but skip setItems while hidden and publish once on show. Changes behaviour: scroll-follow, the DOM markers read by LLM/CDP tooling, turnDone and interrupt handling must still work hidden. Medium.

### F3. Each render JSON-parses every tool result again, up to four times
- Where: StructuredTextView.tsx:666 (buildToolResultMap over all items), :670 (rowKindOf via groupToolRuns), :673 (kinds), :561 (renderItem); parse at :112-126. RichSlot.tsx:318 adds more until the first rendered row is found.
- What: claude tool results arrive as Structured "user" items holding the full result JSON (file reads, command output). parseToolResult runs JSON.parse on the whole string and joins its content, though collapsed rows show none of it. Each structured item is parsed 2-3 times per render, plus once more when it follows a tool call inside a run.
- When: every F1 render. Cost: O(total bytes of tool results held) x 2-4, on the UI thread. shortArgs (:143) also parses arguments for each drawn tool row.
- Evidence: proven by code; share of render time needs measurement (same Profiler run, look at parseToolResult self time).
- Fix: parse once per item, in the accumulator or a WeakMap keyed by item (items are replaced, not mutated, when they change). Mechanical, small. Memoizing Markdown (F1.1) does not remove this cost.

### F4. Any click inside a slot re-renders every slot body in that tab, including full chats
- Where: LayoutLeaf.tsx:88-91 (focusSlot on every click, no "already focused" check); src-tauri/src/layout/manager.rs:1087-1095 (always bumps the version) and layout/apply.rs:592-609 (always emits layout and tab snapshots); LayoutLeaf.tsx:111 (memo compares `node` by reference, snapshots are new objects).
- Partly known: docs/tracking.md:841 already records that every snapshot redraws all bodies, "no cost measured". New here: clicks on the already focused slot trigger it, and each redraw carries the F1 + F3 cost for every chat in the tab.
- When: per click in a slot with content; per split, resize commit, rename. The same fan-out, across all tabs, follows each agent-list or profile-list update, because SlotBody and RichSlot select the whole `agents` and `profiles` arrays (LayoutLeaf.tsx:130-135, RichSlot.tsx:92, 112). Those come on spawn, exit and profile changes, not per output chunk.
- Cost: O(slots x conversation) per click. Evidence: proven by code; ms need measurement.
- Fix: skip focusSlot when already focused (small; check first that nothing relies on the repeat emit); memo RichSlot/TerminalSlot on (viewId, agentId) with a useLanguage() call inside (mechanical, small); narrow selectors to the one agent/profile (mechanical, small).

### F5. Dragging a divider or window edge refits every visible terminal and re-lays out every visible chat per frame
- Where: TerminalSlot.tsx:82-105 - `fitAddon.fit()` at :95 runs in each ResizeObserver callback; only the PTY resize at :100 is debounced (50 ms). Splitter.tsx:170 limits previews to one per animation frame.
- Cost: fit() reads computed styles each time; when cols/rows change it clears the renderer and resizes the xterm buffer, which reflows scrollback on a column change (default scrollback, none is set). FitAddon skips the resize when cols/rows are unchanged, so it is per cell crossed, not per pixel. Chats: the browser re-lays out every row, as there is no virtualization or content-visibility.
- When: only while dragging, x visible slots. Evidence: needs measurement. Check: DevTools Performance recording of one 3-second divider drag with 4 terminals; look for long tasks under fit.
- Fix: throttle fit during a drag, or fit once at the end. Changes how the terminal looks while dragging. Small.

### F6. One WebView script call per output frame
- Where: src/api/tauriTransport.ts:358-388 receives one Channel message per frame; src-tauri/src/output_channel.rs:30-58 sends each frame on its own. In tauri 2.11.3 src/ipc/channel.rs:163-184, a raw body under 1024 bytes is turned into a JSON number array and run through webview.eval; a larger one costs an eval plus a fetch round trip.
- When: per output frame x windows showing the agent. Cost: O(frames) script evaluations; small frames grow several-fold as decimal text.
- Evidence: the path is proven by code; whether it matters needs measurement. Check: count channel.onmessage calls per second during normal output, and compare script-evaluation time with render time in a Performance recording.
- Fix: batch frames per window in the shell. Design decision (frame format, ordering, replay marker). Medium-large. Shell side belongs to another auditor.

### F7. Chat history in memory has no cap
- Where: structuredAccumulator.ts:76 (items) and :87 (seenUserUuids); nothing trims them.
- When: grows for as long as the slot stays mounted, hidden tabs included. Freed on unmount or a new incarnation. Cost: O(session), including full tool-result text; it also multiplies F1 and F3. The daemon ring is capped at 2 MB / 4096 events (output_core.rs:1304-1308), so a long-lived view holds more than a reload would restore.
- Evidence: growth proven by code; size needs measurement (heap snapshot of a day-old window).
- Fix: cap or collapse old items. Design decision: the user would lose scrollback. Medium. F1 and F3 first.

## Low priority
- L1. Replay copies the item array once per frame: RichSlot.tsx:192 inside the synchronous loop at protocolClient.ts:426-437. O(events x items) reference copies, up to 4096 events, then one render. Once per attach or reconnect, so it matters mainly during the known reconnect storm. F1.3 removes it.
- L2. One JS bundle: the existing dist (built Dec 14) has a single index-*.js of 2,219,469 bytes and src has no dynamic import(). KaTeX, highlight.js, xterm + WebGL, React Flow, dagre and the settings UI are parsed before first paint in every window. Once per window. Needs measurement (DevTools: script evaluation before first paint). Fix: React.lazy for the reference graph and settings slots; small, adds a loading state.
- L3. Showing a tab rebuilds a WebGL context per terminal in it (TerminalSlot.tsx:145-197). Deliberate (ADR-0056, 16-context browser limit). The glyph atlas is shared only while another live terminal holds the same config, so switching between terminal tabs may rebuild it. Needs measurement: Performance recording of one tab switch. A grace period before release would be a behaviour change.
- L4. A reference graph in a hidden tab still refetches on each roster, profile, library or window-focus event (slots/reference-graph/triggers.ts:16-41). Requests are coalesced to one in flight; the events are rare. dagre layout runs on the UI thread only when the structure changed.
- L5. DOM view mode copies up to 200,000 characters and re-lays out one <pre> per chunk (DomSlot.tsx:106-109). Only when someone turns that mode on.
- L6. writeStdin sends bytes as a JSON number array (protocolClient.ts:937). Negligible per key; several-fold size on large pastes.

## Checked and fine
- Terminal output: written straight to xterm, no React state per chunk (TerminalSlot.tsx:241); xterm slices parsing into about 12 ms steps.
- WebGL seats: only visible terminals hold one; released explicitly.
- Terminal resize to the PTY: 50 ms debounce; hidden terminals return early.
- Divider drag, React side: one preview per animation frame; SlotBody does not re-render because its `node` is unchanged.
- Tab or window updates: WindowLayout re-renders, but memoized LayoutLeaf stops it since rects keep identity.
- Agent tree: react-arborist virtualizes rows; the merge is O(profiles x agents) on roster changes only.
- Zustand: no whole-store subscription found, and no selector that returns a fresh object. The issue is width (whole arrays), see F4.
- Scroll follow: publishes React state only when a value changes.
- Timers: wait counter 1 s, inside a small component, only while streaming; usage slot has one tick timer. No other setInterval in src. Observers and listeners reviewed have cleanup.
- protocolClient buffers: replay capped at 4 MB / 8192 frames, live hold at 1 MB / 2048, all above or below the ring caps as documented.
- toolGroupStore / interruptStore: small per-slot records. toolGroupStore keeps entries of closed slots, which is tiny.
- Reference graph rendering: nodes and edges memoized; the 300 ms animation runs only on structural change.

## Not covered
- No runtime measurement. Lines marked "needs measurement" are open.
- PcConnectionTab, AddPcDialog, daemonWait, and the UsageSlot popup were only searched for timers and listeners. The tab-drag and dock code was only partly read (TabBar, useWindowDrop).
- App.tsx:56-65 starts the event bus (layout listener, command registry) only after the daemon attach attempt settles. How long that takes without a daemon was not traced. WindowLayout pulls its own tabs, so first paint does not wait for it.
- wsTransport.ts skipped: tests only.
