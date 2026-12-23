# Detail pane: expanding a metadata toggle above long scrolling content, without the body jumping

- Status: final (light research; official docs and source only)
- Date: 2026-12-09
- Method: curl of official pages and raw.githubusercontent.com files into the scratchpad, then text extraction and quoting. No GitHub code search used. Labels: certain = quoted from a fetched source; likely = inferred from a quoted source; unverified = no source fetched.

## Conclusions first

1. No fetched official guideline forbids content shift on a user-triggered expand. W3C APG describes the accordion as a way "to reduce the need to scroll"; it says nothing about avoiding shift (certain). Plain accordion = push down is the default convention.
2. web.dev/WICG treat shifts right after a click as expected: "Layout shifts that occur within 500 milliseconds of user input will have the hadRecentInput flag set, so they can be excluded from calculations" (certain). The guidance targets UNEXPECTED shift; a click-driven push is expected but only if it is immediate, one step, and bounded.
3. The only fully shift-free peer pattern I could verify in source is tabs (VS Code extension details page: Details / Features / Changelog / Dependencies / Extension Pack, extensionEditor.ts). Obsidian backlinks is a separate sidebar tab with collapsible sections (certain, docs).
4. Bounding long lists: VS Code panes carry minimumBodySize / maximumBodySize and a scrolling body (paneview.ts), so a section cannot grow without limit (certain for the API; the actual default values were not read).
5. Popover/overlay peers (GitHub "Used by", Notion backlinks) could NOT be verified from official docs. Notion docs only say backlinks "automatically appear above the page title and show on hover" (certain), not what expanding does (unverified).

## Recommended option for our pane

Option (c): keep the accordion toggles, but give each expanded list a capped height with its own scroll, so the push-down is one bounded step.
- Short lists (1-3 items): natural height, no inner scroll.
- Long lists (dozens): cap at roughly 6-8 rows (about 160-200 px at a 300-400 px wide pane), inner scroll with a visible scrollbar; the body below moves down by at most that cap, once, immediately on click, and never again while scrolling the list.
- Do not animate height over long durations; keep the body scrollTop unchanged (the body's own scroll position must not be altered by the expansion; anchor it, do not let the browser scroll-adjust).
- Optional upgrade if even the bounded shift is unwanted: (d) tabs, as VS Code does, but that replaces the "one line of toggles" design.
Peers backing this: W3C APG accordion (push-down is the base pattern), VS Code panes (bounded body size + scroll), web.dev (user-initiated shift within 500 ms is the excluded/expected class).
Caveat: (c) is my synthesis of a bounded accordion; I found no peer doc stating "cap the expanded list at N rows". That specific cap is unverified as a convention.

## Mock description (expanded state)

Header and location lines unchanged; the toggle row shows "v Agents 24" with the other two still collapsed "> Presets 2   > Files 3"; directly under it a bordered list box about 7 rows tall (about 180 px) with its own thin scrollbar and the agent names as links; below it the divider and the markdown body, shifted down by exactly that box height, with the body's own scrollbar unchanged.

## Per-peer findings

### (a) Plain accordion, push down
- W3C APG Accordion, https://www.w3.org/WAI/ARIA/apg/patterns/accordion/ (certain): "Accordions are commonly used to reduce the need to scroll when presenting multiple sections of content on a single page." Also: "in some cases, a snippet of the hidden content may also be visually persistent." Keyboard: "Enter or Space: When focus is on the accordion header for a collapsed panel, expands the associated panel." No statement on content shift or max height. User sees: panel opens in flow, content below moves down. Long lists: not addressed.
- Apple HIG Disclosure controls, https://developer.apple.com/design/human-interface-guidelines/disclosure-controls.md (certain): "Clicking or tapping the disclosure triangle switches between these two states, and the view expands or collapses accordingly to accommodate the content." Also "Use a disclosure control to hide details until they're relevant." So the view grows in flow (Finder list view example). Long lists: not addressed.

### (b) Overlay / popover
- GitHub "Used by"/"Contributors" popovers: unverified (no official doc fetched; GitHub docs pages on repository activity and dependencies fetched, no mention).
- Notion backlinks, https://www.notion.com/help/create-links-and-backlinks (certain, partial): "To see a page's backlinks, select {#} backlinks under its title" and "Backlinks automatically appear above the page title and show on hover whenever a page has them." Whether the list pushes the page down or floats: unverified.
- Primer (GitHub design system) lists Popover, AnchoredOverlay, Details, SegmentedControl, UnderlineNav, TreeView as components (certain, nav listing on https://primer.style/product/ui-patterns/progressive-disclosure/); the pattern text itself was not extractable (page is JS-rendered), so no quote.

### (c) Capped height with own scroll
- VS Code paneview, https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/splitview/paneview.ts (certain): options "minimumBodySize?: number; maximumBodySize?: number; expanded?: boolean;" (lines 24-26); `setExpanded(expanded: boolean)` (line 170); header toggles on Enter/Space, Left collapses, Right expands (lines 277-281); layout subtracts header size from the pane size to get body height (line 312). User sees: sections of a side bar share a fixed total height; expanding one takes space from siblings via the split view, not from content beyond the container. Long lists: body scrolls inside the pane (scroll container presence not separately quoted: likely).
- JetBrains tool windows, Finder Get Info: unverified (JetBrains help page fetched, no relevant quote found).

### (d) Tabs / segmented control
- VS Code extension editor, https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/extensions/browser/extensionEditor.ts, renderNavbar (about lines 643-670) (certain): navbar.push for Readme ("Details", tooltip "Extension details, rendered from the extension's 'README.md' file"), Features, Changelog, Dependencies ("Lists extensions this extension depends on"), Extension Pack ("Lists extensions those will be installed together with this extension"). Content area is swapped per tab, so no shift of the header. Notably, list-type metadata (dependencies, pack members) is a tab, not an inline expander.
- Obsidian Backlinks, https://raw.githubusercontent.com/obsidianmd/obsidian-help/master/en/Plugins/Backlinks.md (certain): "To view the backlinks for the active note, click the Backlinks tab in the right sidebar." and "There are two collapsible sections: Linked mentions and Unlinked mentions." Own tab/panel, so nothing in the note body moves.
- Unreal Details, JetBrains, GitHub repo page tabs: unverified.

### (e) Draggable split
- VS Code PaneView (same paneview.ts, class PaneView line 499; PaneDraggable line 365) is the split-view container with resizable panes (certain for existence; sash/drag behaviour from the splitview base: likely). Heavier than our need.

### Guideline text on layout shift
- web.dev CLS, https://web.dev/articles/cls (certain): "Unexpected layout shifts can disrupt the user experience in many ways, from causing them to lose their place while reading if the text moves suddenly, to making them click the wrong link or button." and "Layout shifts that occur within 500 milliseconds of user input will have the hadRecentInput flag set, so they can be excluded from calculations. Caution: The hadRecentInput flag will only be true for discrete input events, such as tap, click, or keypress. Continuous interactions such as scrolls, drags, or pinch and zoom gestures a[re not]..." (cut in my extract).
- WICG Layout Instability, https://raw.githubusercontent.com/WICG/layout-instability/master/README.md (certain): "The hadRecentInput attribute is true when the last input occurred within the past 500 ms. It should be treated as a hint to ignore the layout shift in calculating the DCLS and CLS scores."
- Implication: the reading-position loss risk applies if the expansion happens while the user reads the body; a click on a toggle above is a discrete input, so the shift is in the excluded class.

## Not found / blocked
- Fluent accordion spec (raw URL 404), Material disclosure/expansion guideline, Notion click behaviour of "N backlinks", GitHub Used-by popover docs, JetBrains tool-window sizing, Finder Get Info, Unreal Details: no usable source fetched.
- notion.com/help/backlinks 404 (used create-links-and-backlinks instead). NN/g accordion pages fetched; no text on shift/jump found.
- VS Code default min/max body sizes and CSS scroll container were not read.
