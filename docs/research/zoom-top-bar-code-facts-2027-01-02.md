# Zoom only what is below the top bar: facts for the design

- Status: used for the decisions of 2027-01-02 (handoff of that day; `docs/process/S90-shell-refactor/zoom-scroll-terminals.html`, `docs/process/S103-terminal-slot/terminal-list-mocks.html`). Sources read, nothing run unless it says so.

Read at 0597bdd2f (v0.5.0/feat/terminal-slot), source reading only: nothing built, started or measured. Paths are from the repo root; "L/" = src/components/layout/, "U/" = src/components/ui/, "RS/" = src-tauri/src/.
Marks: [code] read in the source, [spec]/[blink] read in the CSS draft / Chromium main on 2027-01-02 (installed WebView2 was 159 when last measured), [inferred] follows from those, not tried.
Units: f = zoom factor, W = window px (logical), page px = W / f today.

## 0. Three facts that decide most of it
1. CSS zoom splits the DOM's numbers in two units. Inside an element with CSS zoom z, getBoundingClientRect / getClientRects / clientX / innerWidth stay in page px (z included in the result), while offsetWidth, clientWidth, scrollTop, getComputedStyle lengths, ResizeObserver contentRect and every inline px are in the element's own px (divided by z). devicePixelRatio, media queries and vh/vw do not know z; a vh length is additionally multiplied by z.
   - [spec] css-viewport 4.1 https://drafts.csswg.org/css-viewport/#zoom-om ; [blink] layout/adjust_for_absolute_zoom.h Get / AdjustRectMaybeExcludingCssZoom, resize_observer_utilities.cc AdjustForZoom, events/mouse_event.cc (client_point), css/css_length_resolver.cc ZoomedComputedPixels (vh * Zoom()).
   - Container queries use the container's own px (style_engine.cc UpdateStyleAndLayoutTreeForSizeContainer -> AdjustPhysicalSize).
   - An unregistered custom property holds text: calc(var(--title-row-height)) is read anew, and multiplied by z, where it is used. [inferred]
   - So code that subtracts a rect from clientX AND then compares with a px constant, or writes the result into style.left / width, is wrong by z in a zoomed subtree.
2. Under A that split exists only inside the bar (about ten places, all our own code). Under B it exists in all content, in every floating layer and in four libraries.
3. Under A the page and the shell's message disagree for some frames at each zoom step; under B they cannot. This is A's one hard problem (2.A.1).

## 1. What stands in the top bar, and what is derived from it
### 1.1 Windows
| Window | Top bar | Zoomed today |
|---|---|---|
| main | TitleRow via AppLayout.tsx:37 -> L/WindowLayout.tsx:312 | yes |
| pop-out | same, src/pages/PopoutPage.tsx:48 | yes |
| settings window | a pop-out; only its minimum differs (L/titleRow/metrics.ts:32, :62; L/WindowLayout.tsx:186) | yes |
| prewarmed (spare) window | same row without gear, number, window buttons (L/titleRow/TitleRow.tsx:4, :63) | only when claimed (RS/pc/windows/popout.rs:210) |
| loading / boot failure | same row with a stand-in for the tab bar (L/WindowLayout.tsx:341, :370) | yes |
| launch-block window ("light") | none: own root, heading + X (src/pages/LaunchBlockedPage.tsx:152-157), not in the tab model, no App, no ZoomPercent | never |
| phone | same row, caption.buttons false (RS/mobile/answers.rs:39-44, zoom fixed 1.0) | never (src/App.tsx:54; RS/mobile/invokes.rs:147) |
| RootErrorBoundary screen | replaces everything, bar included (U/RootErrorBoundary.tsx:54) | yes |
Parts, left to right: 12 px inset, tab strip with "+" (L/TabBar.tsx:336-588), 42 px grab gap, gear cell 28, number badge >= 28, three buttons of 46 (L/titleRow/TitleRow.tsx:125-131).

### 1.2 Height and numbers (page px today)
- Height 40 = TOP_GAP 6 + TAB_BAR_H 34 (L/titleRow/metrics.ts:8-15); drawn at TitleRow.tsx:117. Full screen: display none, published height 0 (TitleRow.tsx:66, :70, :114).
- Published as --title-row-height on the root element (TitleRow.tsx:73), and a synthetic window 'resize' is sent when it changes (:75). Readers:
  - dialogs: overlay top and the dimming over the row, U/Modal.tsx:47, :191, :209
  - belowTitleRow(), U/modalStack.ts:37-40 (parseFloat of the inline value, so it must stay a plain number of px) -> floating boxes opened in a dialog (U/FloatingLayer.tsx:81), usage popup (src/components/slot/UsageSlot.tsx:888 and its boundary), zoom box (L/ZoomPercent.tsx:117)
  - Popups outside a dialog use the whole window, viewportRect() (U/floatingPlacement.ts:56): they may lie over the bar.
- Everything else gets the bar's height by flex layout: canvas = flex 1 under the row (WindowLayout.tsx:345). The notice layer hangs in the canvas (absolute, top 0; L/NoticeOverlay.tsx:24-28, max 33vh), so it follows by itself.
- Minimum window size: width 325 with one-digit number (12+45+4+28+42+28+28+138) and height 40+30 (touch more) (metrics.ts:50-64), settings at least 580x480 INCLUDING the row (:30-32); times f, and not under the zoom box 176x42 (L/titleRow/minSizeReport.ts:66-78) -> report_window_min_width -> RS/pc/chrome/book.rs:77-96, :309 (widens, pulls in) -> RS/state/landing.rs:212 fit_min_width, :291 fit_settings_min. Copy of 580x480 for the first placement: RS/layout/settings_window.rs:16, used landing.rs:351-352.

### 1.3 Places that assume one scale for the whole page
Bar code (matters under A):
- L/tabStrip/measure.ts:28-37 measureStrip: row width and "+" width from rects; compared with px constants of L/tabStrip/layout.ts. stripZoneArea :58-59 adds TAB_STRIP_INSET and tabsEnd (bar px) to m.left (page px).
- L/TabBar.tsx:270-278 coveredHead (clientX - rect.left against bounds); :782-801 useStripAvailable. Its ResizeObserver watches the row's own px: at a zoom step under A those do not change, so it would NOT fire and a width measured from a rect in page px would go stale.
- L/tabStrip/useTabDragSource.ts:165-172 (head rect), :283-288, :309-313 (headRoom, grab), :320-331 (x = clientX - stripLeft beside b.x0 and grabOffset in bar px), :336-349 (chromeOf, geometryOf).
- L/dock/judge.ts:60-77 (point.x - strip.left against bounds, grabOffset, thresholds), L/dock/windowDrop.ts:216-254 (zoneInCanvas; sourceStrip.x = point.x - stripLeft), types in L/dock/localDrag.ts:33-46. bands.ts:75 STRIP_ZONE_PX.
- L/titleRow/TitleRow.tsx:90 badge width from a rect added to constants.
- L/titleRow/snapOverlay.ts:53 rect * devicePixelRatio: right under both, but its triggers (resize, ResizeObserver :60-63) must come after the bar is rescaled.
Conversions page -> window: windowZoom() (L/dock/windowFrame.ts:142) is used in useTabDragSource.ts:296-313, useWindowDrop.ts:83 -> windowDrop.ts:198-208, src/api/launchBlocked.ts:26-27, src/commands/zoomWheel.ts:28-29, ZoomPercent.tsx. RS/layout/target.rs:307 divides two windows' factors because canvases are reported in page px.
Content code (matters under B only):
- rects and clientX given to fixed boxes: U/FloatingLayer.tsx:86-93, :141-155; U/ContextMenu.tsx:315-330, :413-418; src/components/preset/DetailFlyout.tsx:141-160; U/RowMenu.tsx:68; AgentList.tsx:208, :416, :594, :1636; LibraryListPane.tsx:1201, :1236, :1355; LibraryTreePane.tsx:241, :280, :484; U/FieldErrorBox.tsx:30; TagChip.tsx:67; AddItemsPopover.tsx:496, :579; GeneralTab.tsx:87; LayoutLeaf.tsx:132; ReferenceGraphSlot.tsx:573, :719, :729.
- clientX / rect against own px: src/slots/library/LibrarySlot.tsx:188, :238-254 (pane widths); U/scrollbarPress.ts:10-13; ReferenceGraphSlot.tsx:191-194; windowDrop.ts:160-165 (canvas rect) beside WindowLayout.tsx:411-413 (contentRect reported to the shell) and DockOverlay (draws those numbers in canvas px); useSplitDrag.ts:160 fallback.
- Unaffected by either: L/Splitter.tsx:183-199 (pure ratio), AgentList.tsx:895 and UsageSlot.tsx:296-307 (contentRect), uiMetricsReport.ts:34 (computed style), @tanstack/react-virtual (borderBoxSize / offsetHeight / scrollTop).
- vh / vw: App.tsx:90, PopoutPage.tsx:39-40, NoticeOverlay.tsx:28, BottomRightColumn.tsx:67, LaunchNoticePopup.tsx:153, ContextMenu.tsx:117-118, UsageSlot.tsx:888, SlotPicker.tsx:146, ApprovalPopup.tsx:232, BlockedLaunchDialog.tsx:37, FolderPickerDialog.tsx:153, MoveUnderPicker.tsx:68, zoomBoxPlace.ts:17-18, RootErrorBoundary.tsx:54.
- Media queries: pointer / hover / reduced motion only (none on width). resolution only in ZoomPercent.tsx:68 and inside xterm. Container queries: LibraryTreePane.tsx:466, :576; ListTable.tsx:145, :167.

## 2. The two techniques
### A. WebView2 zoom stays f; the title row gets CSS zoom 1/f
Content, terminals, dialogs, lists, scroll bars, vh, container queries and every third-party library: exactly as today. What changes:
1. **Same-frame problem (the risk of A).** f reaches the page through window:frame, which can be before or after the page is laid out at the new zoom (ZoomPercent.tsx:6-7, :49-60; the shell does set_zoom and the event in one job, RS/pc/windows/placement.rs:483-517). A bar scaled by windowZoom() would for some frames be drawn at f_new/f_old, up to 1.5 times for one step and more for Reset, and push the canvas down or up: a visible jump of the whole window, and two terminal size changes instead of one if it lasts over the 50 ms rest (TerminalView.tsx:291).
   - It must take f from devicePixelRatio / screen scale, as the zoom box does (useScreenScale, ZoomPercent.tsx:59-88), and be set before that frame is painted. By the HTML rendering order the 'resize' and resolution media-query events run before paint in the same frame; the zoom box's comment says "no event comes in time" (:122-123) and polls each frame. ★These two do not agree; it has to be measured first★, as the whole bar depends on it.
   - Screen scale and zoom are told only as a product. At a move to a monitor of another scale the ratio changes with f unchanged; the box waits 500 ms of rest. A bar needs the right answer at once. A way out to examine: the shell puts the screen scale beside zoom in window:frame. [inferred]
   - Setting f in the page before set_zoom does not remove the gap, it only moves it. [inferred]
2. Sharpness: CSS zoom is a layout zoom, text is rasterised at the final size (no bitmap scaling as with transform). Product (1/f)*f is not always exactly 1: edges may fall 1/64 px off; 1 px lines and the join of active tab and canvas (TabBar.tsx:683-693) are to be looked at with 110 %, 33 % and a screen at 125 %. [inferred]
   - Dividing the constants by f instead of CSS zoom is the worse variant: all inline sizes, Tailwind classes and SVG sizes, and 12/5 px fonts.
3. Code to convert, all in the bar: the list in 1.3. Cleanest cut: measureStrip gives own px for widths (offset/client sizes) and page px for positions, and one function turns clientX into bar px ((clientX - rect.left) * f); judge / sourceStrip / grab use it. Element.currentCSSZoom exists in Chrome 128+ and could supply the factor; jsdom has none.
   - Drag: head.x0/x1, pressed and stripLeft are page px -> * f; w1, TAB_STRIP_INSET, addW are bar px = window px already -> no factor. headRoom loses "/ zoom". Chrome of the new window (viewport - canvas) stays right (rects). original stays right. Canvas bands stay page px; only the strip zone mixes both.
   - Gain: a torn-off window's bar has the same size whatever the zooms are.
4. --title-row-height = 40/f; Modal, FloatingLayer, UsageSlot then work unchanged (page px). TitleRow's synthetic resize (:75) already re-places open popups.
5. Drag image: a label appended to the body (L/dock/dragImage.ts:11-45) is at content zoom with a fixed 10 px offset: it would grow while the tab does not. To be scaled, or decided.
6. Minimum size: width = max(325 bar, content minimum * f), height = 40 + pane * f, settings = max(325, 580 f) x (40 + 440 f). ★Open decision★: today's 325 f is also what keeps the content 325 page px wide. Without it a window can be 325 W wide at 500 %, i.e. 65 page px of content. The 176x42 floor of the zoom box falls away by itself (325 and >= 47).
7. minSizeReport.ts today multiplies both parts by one zoom: it needs the two parts apart.
8. Rust: no behaviour change needed (minimum arrives in window px, canvas in page px, grab in window px). To be edited: help text of window.setZoom "terminals and the title row included ... grows if it is too small for its title row" (RS/bus/mod.rs:611-612; catalogue generation note :102-107), page command help (src/commands/zoomCommands.ts:41), comments in settings_window.rs:15, window_measures.rs:38, book.rs:77, bands.rs. Optional: screen scale in window_facts.rs. SETTINGS_WINDOW_MIN stays right at 100 %.
9. Tests that pin it: TitleRow.test.tsx (height and published 40px :149-173, :216; zoom reports :541, :557), titleRowUnderModal.test.tsx:194-240, minSizeReport.test.ts:280-300, TabBar.test.tsx (14 zoom lines; drag size / grab :1151-1197, :1349), windowDrop.test.ts (9), judge / measure / dragSize tests with the shared golden (bands_golden.json), snapOverlay.test.ts, ZoomPercent.test.tsx (614 lines). Rust tests: only text checks (layout_commands.rs:1336).
   jsdom lays nothing out and has no CSS zoom: these tests can check arithmetic only. The same-frame rule and the drag need the live app.

### B. WebView2 zoom 1; the area below the bar gets CSS zoom f
Bar: nothing to do; its page px are window px, drag math loses its factor, devicePixelRatio = screen scale. Zoom and number come from one React update, so no frame mismatch. Cost is in the content:
1. Terminal (xterm 6.0.0, addon-webgl 0.19.0) breaks:
   - Blurred: cells and glyph atlas are rasterised with window.devicePixelRatio (WebglRenderer.ts:566-607, TextureAtlas.ts:503), without f. The observer then resizes the bitmap to the real pixels (DevicePixelObserver.ts; WebglRenderer.ts:610-620) while glyph quads are fractions of the old size (GlyphRenderer.ts:252-268), so the glyph textures are stretched by f.
   - Selection, links and mouse reports hit the wrong cell by the factor f: clientX - rect.left divided by css cell width (browser/input/Mouse.ts:6-14, :33-49). Also the paste textarea (Clipboard.ts:66) and IME box (CompositionHelper.ts:235).
   - FitAddon itself is right (computed style and cell both own px).
   - Way round: give each terminal CSS zoom 1/f and fontSize 13*f (TerminalView.tsx:241-249). Then xterm is consistent and sharp, but the column count comes from another rounding than today, the scroll bar width and the thumb rule (src/index.css, last rule) are to be scaled, and the font option must change in step with the size in the one-step resize (TerminalView.tsx:147-185, ADR-0564).
2. Floating layers: portals go to document.body, outside a zoomed wrapper (FloatingLayer.tsx:161, Modal.tsx:175-245), so they stay at 100 % unless zoomed too. Zoomed, FloatingLayer must divide left / top / height / caps by f while measuring in page px; ContextMenu flyouts the same. SlotContextMenu is drawn inside the slot (SlotContextMenu.tsx:108, portal false), so it is zoomed in any case.
   --title-row-height in a zoomed dialog is multiplied by f: needs 40/f there.
3. Libraries with a mix of both units, not ours to edit: Radix ScrollArea thumb drag (index.mjs:473, :511, :587-588 against offset sizes), @xyflow/system 1.0.1 (index.js:799-807 pane scale, :913 offsetWidth, :927-933 pointer minus rect, :938-945 handles, :1883) for pan, node and wheel-zoom position, react-arborist compute-drop.js / measure-hover.js (horizontal x against indent px: wrong nesting level on drop). Each needs a counter-zoom island or a wrapper.
4. Our content code of 1.3, second list; every vh in the zoomed part becomes f times too large and needs /f.
5. Native scroll bars are layout boxes and are expected to scale with CSS zoom as with page zoom [inferred, not looked up]. @tanstack/react-virtual and container queries: fine. Media queries: none that matter.
6. Shell: every apply_zoom must give 1 or go: placement.rs:435-476 area (main, pop-outs), popout.rs:210, :396; windowZoom() changes its meaning from "window px per page px" to "window px per content px" and its callers are re-read one by one (launchBlocked.ts, zoomWheel.ts, drag). The zoom must be in the page before the first paint (today the engine holds it, measured); else a flash at 100 %: needs the initialization script or the wait for window:frame. target.rs:307 and the canvas report stay right if the canvas is measured in content px.
7. Tests: all of A's plus FloatingLayer, ContextMenu, DetailFlyout, Modal, LibrarySlot, TerminalView, ReferenceGraph, AgentList; Rust apply_zoom probes (layout_apply.rs:452-454, :2267; layout_commands.rs:339, :3213).

### Side by side
| | A | B |
|---|---|---|
| Bar sharp | expected, hairlines to check | unchanged from 100 % |
| Terminal sharp, mouse right | as today | both broken without a counter-zoom and font change |
| clientX against layout | bar only, own code | all content and 4 libraries |
| Frame mismatch at a step | yes, must be solved | none |
| Dialogs, menus, tooltips, lists | as today | all placement code |
| vh / container / media queries | as today | vh wrong, others fine |
| Shell | texts only | zoom application and first paint |

## 3. What is drawn outside the content's box
"Scale" = natural size with no extra work.
| Thing | Where it is rendered | A | B |
|---|---|---|---|
| Bar's tooltips | native title attributes (TabBar.tsx:502, :533, :559; CaptionButtons.tsx:84; SettingsButton.tsx:26): drawn by the browser, outside the page | no change | no change |
| Menu of a tab | only by long press on a phone (src/device/TabMenu.tsx:1; TabBar.tsx:405); body portal. On a PC the bar opens NO menu | zoomed (phone: always 1) | 100 % |
| Slot menu | inside the slot, fixed (SlotContextMenu.tsx:108) | zoomed | zoomed, but placed wrong without /f |
| Row, tree, library, tag, graph menus; pickers' popups; detail card; our tooltips | FloatingLayer -> body, or the dialog's overlay | zoomed | 100 % |
| Dialogs, agent request popup (ApprovalPopup.tsx:208 = a Dialog), restore, draft, leave and stop questions | Modal -> body, from below the bar; a dimming strip over the bar (Modal.tsx:206-210) | zoomed, strip = 40/f page px | 100 % |
| Notice bands | in the canvas, under the bar | zoomed | zoomed, 33vh too large |
| Launch notices | BottomRightColumn, fixed, child of App (App.tsx:98) | zoomed | 100 % |
| Zoom box | App.tsx:99, fixed, undoes the zoom itself | constant, by its own loop | constant, free |
| Tab drag label | body, off screen (dragImage.ts) | zoomed | 100 % |
| Drop guide over the canvas | in the canvas (WindowLayout.tsx:303) | zoomed (right) | right only with converted numbers |
So A's natural answer is "everything but the bar and the zoom box is zoomed", B's is "only what stands in the canvas box". A mixed wish (e.g. menus constant) costs one CSS zoom on that layer plus /f in its placement under A, too.
Design question left: a dialog's dimming strip and popups may lie over the bar; that stays so under A.

## 4. Size of the work
A, files touched (about 12 source, 8 test, texts):
- New: one source of the page's factor for drawing, taken out of ZoomPercent.tsx's useScreenScale.
- L/titleRow: TitleRow.tsx, metrics.ts, minSizeReport.ts, snapOverlay.ts (trigger order). L/tabStrip: measure.ts, useTabDragSource.ts. L/TabBar.tsx. L/dock: judge.ts or windowDrop.ts + localDrag.ts, dragImage.ts. ZoomPercent.tsx, zoomBoxPlace.ts. Help texts: zoomCommands.ts, RS/bus/mod.rs; ADR that replaces part of ADR-0578 decision 2 and its rejected alternative "Keep the title row at full size", whose stated reason (a second px unit: tab widths, tab drag, dialog edge, minimum size) is exactly the list above.
Risky, by name: the same-frame rule; useStripAvailable (stale width, heads over the buttons); tab drag inside the bar, to another window of another zoom, and to a new window (grab); minimum width of the content at high zoom; monitors of mixed scale; first paint of a claimed prewarmed window.
B: about 30 source files plus three library work-arounds and the shell's zoom path. Risky: terminal size step, React Flow, Radix thumb, first paint.

Zoom box, if the bar keeps its size:
- Place under the bar becomes constant (40 W from the top, 20 from the right), and a normal window is no longer widened by a zoom step (bar 325 constant; if the content minimum of 2.A.6 is not f-dependent). Then the double settle round (ZoomPercent.tsx:134-140) and the 176x42 floor can go.
- Under A it can share the bar's scale: drawn in one constant-scale layer with the bar, it has plain CSS top / right and no arithmetic of its own (zoomBoxPlace.ts goes). Not inside the row element itself: the row is display none in full screen, and inert parts under a dialog.
- The frame loop goes only if (a) the shared factor is right in the same frame by an event, and (b) the box need not follow the screen when the SHELL moves the window. (b) still happens for a settings window (580 f: fit_settings_min moves it, also upwards) and, if the content minimum grows with f, for all. ADR-0601 decision 3 asks for a place on the screen, so without the loop either that decision is narrowed or the loop stays for those cases.
- Under B no loop is needed for the scale at all; only (b) remains.

## 5. To measure before a design is fixed
1. Does 'resize' or matchMedia(resolution) run, and is a style set there painted, in the first frame at the new zoom (WebView2, release build)? Decides A.
2. Hairlines and text of a bar at CSS zoom 1/f for f = 0.33, 0.67, 1.1, 1.75, 5 and screens at 100 / 125 / 150 %.
3. ADR-0578's measured behaviour of clientX and rects inside a CSS-zoomed bar in the installed WebView2 (here from spec and Chromium main only).
4. Tab drag between two windows of different zoom, and the tear-off point.

## 6. Not looked at
- Nothing was run; no visual check, no timing. WebView2's own version of Blink was not read, only Chromium main; the Chrome 128 switch to the standard behaviour was not tested in the app.
- How Chrome, VS Code or others build this (only the ADR's summaries); a separate WebView for the bar; macOS / Linux shells.
- Screen readers, touch, e-ink theme; src/lab pages; native scroll bar behaviour under CSS zoom in the Blink source.
- Rust tests and wire docs were searched by name, not read whole; pages under docs/ other than the named ADRs and the measured note were not read. User docs or pictures that show a zoomed bar were not searched.
