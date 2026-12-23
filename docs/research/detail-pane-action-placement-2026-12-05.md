# Where "show in reference graph" sits in a detail pane (light)

| Item | Value |
|---|---|
| Status | light — 1 collector (docs), main did not re-open the sources · 2026-12-05 · feeds S25 detail pane (OD6 entry points) |
| Conclusion | Such actions sit as icon buttons at the right edge of the pane/view header (VS Code view toolbar; GitHub file header Raw/Blame), overflow into a "…" menu when many (WinUI CommandBar), or live only in the right-click menu / a command (Unreal "Reference Viewer…" on the asset context menu; Obsidian "Open local graph" command). No precedent found for a blue text link next to the title. JetBrains, Figma, Finder 미확인. |

## Collector notes
# Where "show in graph / reference viewer" actions sit in detail/inspector panes (light collection)

Method: 16 WebFetch calls (slightly over the 8-12 budget; 5 returned nothing usable). Fetch tool summarizes pages, so quotes are as relayed by the tool, not verified verbatim against raw HTML.

## Confirmed (primary docs)

1. Unreal Engine - Reference Viewer entry point (UE 5.9 docs; 5.5.4 not verified)
   - URL: https://dev.epicgames.com/documentation/en-us/unreal-engine/reference-viewer-in-unreal-engine
   - "In the Content Browser, select one or more Assets." / "Right-click the selected Asset(s). Then, from the context menu, select Reference Viewer."
   - Form: right-click context menu only (documented). No header button documented. Folder/multi-select also supported.
   - Size Map page and the older reference-viewer URL returned no body: UNCONFIRMED.

2. Obsidian - local graph
   - URL: https://obsidian.md/help/plugins/graph (raw: obsidianmd/obsidian-help, en/Plugins/Graph view.md)
   - "To open a local Graph view, use the Open local graph command." Global graph: "open the Command palette and run Graph view: Open graph view." Graph settings: "click the cog icon in the upper-right corner of the graph view."
   - Form: command (palette). Docs list no pane-header button for it. Whether a note-tab "..." menu also has it: UNCONFIRMED in docs (from memory only, not cited).

3. VS Code - view actions
   - URLs: https://code.visualstudio.com/api/ux-guidelines/views and .../overview
   - "Views can expose View Actions on the View Toolbar." / "Extensions can expose View-specific actions that appear as buttons on a View Toolbar." / "Be careful not to add too many actions to avoid noise and confusion." / "Using the built-in product icons helps an extension fit in alongside the native UI." / Tree item rule: do not "Add more than three actions to an item".
   - Form: icon buttons on the view header toolbar (right edge). The "..." overflow behavior is not stated on these pages: UNCONFIRMED here.

4. Windows (WinUI) CommandBar - overflow convention
   - URL: https://learn.microsoft.com/en-us/windows/apps/design/controls/command-bar
   - "The 'see more' [...] button is shown on the right of the bar." / "When space is limited, primary commands will move into the SecondaryCommands area."
   - Form: primary commands as icon(+label) buttons, the rest in a right-aligned "..." overflow.

5. GitHub file view
   - URL: https://docs.github.com/en/repositories/working-with-files/using-files/viewing-and-understanding-files
   - "In the upper-right corner of the file view, click Raw." / "Above the file content, click Blame."
   - Form: small text/segmented buttons in the file header bar, right-aligned. (Source for the text-button form, but as a toolbar button, not an inline link.)

6. Figma right sidebar
   - URL: https://help.figma.com/hc/en-us/articles/360039832014-...-right-sidebar
   - "At the bottom of the Properties tab, you can add an export configuration"; layer actions by "Right-click the layer on the canvas".
   - Form: per-section controls plus context menu. No header action convention documented.

## Not confirmed (fetch failed or no relevant text)
- JetBrains tool windows (plugins.jetbrains.com/docs/intellij/tool-windows.html): page has no header toolbar/gear text. Header gear/"..." is common knowledge but UNCONFIRMED here.
- Apple HIG inspectors (404), Material 3 side sheets (no body), Finder Get Info / Windows file properties (not fetched), VS Code tree-views guideline (404).

## Synthesis
- Confirmed pattern A: graph/reference views are opened from the item's context menu (UE) or a command (Obsidian), not from a persistent link in the detail body.
- Confirmed pattern B: secondary actions of a pane/view live in a header toolbar at the right edge as icon buttons (VS Code), with a right-aligned "..." overflow for the surplus (WinUI); GitHub uses right-aligned header buttons.
- No source found that places such an action as an inline blue text link beside the title.
- Inference (interpretation, not a source claim): for this app, an icon button (graph/network glyph with tooltip) at the right edge of the detail pane header, plus the existing right-click menu entry, matches A+B. If more actions are expected later, a header "..." overflow.

Most expensive step: 16 WebFetch calls, of which 8 were fruitless.

