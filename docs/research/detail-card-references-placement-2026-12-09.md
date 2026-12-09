# Where peers put references/backlinks relative to long content (2026-12-09)

| Item | Value |
|---|---|
| **Status** | Done (light). Input to the detail-card references-placement decision; supplements PRD R15 basis (docs/research/detail-pane-section-order-2026-10-18.md). |
| **Date** | 2026-12-09 |
| **Method** | Official docs / vendor repos only, fetched with curl to the scratchpad and text-extracted. Peers: Obsidian, Logseq, Notion, VS Code, JetBrains, Unreal, Figma, GitHub, Roam. Quotes are exact. Screenshots were not viewed, so visual placement is taken from the text only. |

## Conclusions first

1. **No peer that was verified pins a references list in a fixed header.** The dominant pattern is a **count or summary near the top of the item** (Notion "{#} backlinks" under the title, VS Code CodeLens, JetBrains "Usages" inlay hint). The summary is a click target that opens the list elsewhere (Peek, a separate window, hover).
2. **The full list lives somewhere other than below a long body by default.** Obsidian: a right-sidebar tab by default. Unreal: a separate Reference Viewer window. VS Code and JetBrains: a peek or separate usages window.
3. **Bottom-of-content placement exists, but is opt-in or secondary.** Obsidian "Backlink in document" is an optional setting. Logseq's Unlinked References sit at the bottom of a page.
4. Tabs and sticky footers: not found in any verified source (not-found list below).
5. Consequence for our card: the summary at the top plus the list below is supported. The bottom-only layout, taken alone, is the weakest of the options.

## Per-peer findings

### Obsidian (certain)
Source: https://raw.githubusercontent.com/obsidianmd/obsidian-help/master/en/Plugins/Backlinks.md (rendered at https://obsidian.md/help/plugins/backlinks).
- Default placement: "To view the backlinks for the active note, click the **Backlinks** tab in the right sidebar." This is a separate pane, not part of the note.
- In-document placement is opt-in: "Instead of showing the backlinks in a separate tab, you can show the backlinks at the bottom of your note." Enabled through **Backlinks: Toggle backlinks in document**, or "enable **Backlink in document** under the Backlinks plugin options".
- Collapsed vs expanded: "There are two collapsible sections: **Linked mentions** and **Unlinked mentions**." Option "**Collapse results** toggles whether to expand each note to display the mentions in it."
- Long-content relation: in the sidebar the list is always visible beside the body. In-document it is at the end of the note, so a long note scrolls it out of view. The docs say nothing about a count.

### Logseq (likely)
Sources: https://raw.githubusercontent.com/logseq/docs/master/pages/Unlinked%20References.md , .../term___backlink.md , .../How%20to%20filter%20linked%20references.md
- "At the bottom of a page, toggle a view of pages that contain a page's name but are not explicitly linked" (Unlinked References.md, Usage). The unlinked list is toggled, so collapsed by default.
- "The [[Unlinked References]] list located below [[Linked References]] on a page" (term___backlink.md). Linked references are therefore also below the page content.
- "Logseq filters can be found next to linked references, recognizable by the funnel symbol." (filter page).
- pages/Linked References.md contains only "- TODO Document this feature #docs", so the official text does not say whether linked references are expanded by default. Unverified.
- Relation to long content: the references sit at the end of the page, after the content, and are reached by scrolling.

### Notion (certain)
Source: https://www.notion.com/help/create-links-and-backlinks , section "Backlinks".
- "To see a page's backlinks, select {#} backlinks under its title, or its properties if it's a database page."
- "Backlinks automatically appear above the page title and show on hover whenever a page has them."
- Both sentences are on the same page. They place a count at the top, by the title, and the list on click or hover. It is not at the bottom.
- Long-content relation: the count is at the top, so it is independent of body length. If a page has no backlinks, "nothing appears".

### VS Code (certain)
Source: https://code.visualstudio.com/docs/editing/editingevolved , section "Reference information".
- "Some languages like C# support inline reference information, that is updated live. This allows you to quickly analyze the impact of your edit or the popularity of your specific method or property throughout your project".
- "**Tip:** Directly invoke the **Peek References** action by clicking on these annotations."
- "Reference information shown in CodeLens can be turned on or off through the `editor.codeLens` setting."
- Relation: a one-line count in line with the symbol (CodeLens annotation). Click opens an inline peek. Nothing is appended to the end of the file. The page text says "inline"; "above the symbol" is not stated in the docs text, and I did not view the screenshot (unverified).

### JetBrains IntelliJ IDEA (certain)
Source: https://www.jetbrains.com/help/idea/find-highlight-usages.html , section "Show inlay hints for usages".
- "Code vision lets you focus on your code, enriched with contextual information and navigation."
- Steps: "go to **Editor | Inlay Hints**. Expand the **Code Vision** section and select the **Usages** checkbox."
- "IntelliJ IDEA will show you the usages of Java symbols. You can click the displayed hint to see and navigate to the needed usage in a separate window."
- The same page has the headings "Show usages in a separate window" and "Source code preview for found usages". The pattern is a count hint plus a separate list window.
- Relation: the same as VS Code.

### Unreal Engine Reference Viewer (certain)
Source: https://dev.epicgames.com/documentation/en-us/unreal-engine/reference-viewer-in-unreal-engine
- Entry point: "In the **Content Browser**, select one or more Assets. Right-click the selected Asset(s). Then, from the context menu, select **Reference Viewer**."
- Result: a separate graph view of referencers and dependencies, not a section of an asset detail pane.
- "You can also open a size map for an Asset and its references from the Content Browser by right-clicking the Asset and sele…" (Size Map, same page). This is a second context-menu entry, not an inline section.
- Not found: an asset-tooltip entry point. The page does not mention one (unverified).

### Figma (not found)
Sources checked: https://help.figma.com/hc/en-us/articles/360038662654-Guide-to-components-in-Figma and the swap-instances article. They describe main components and instances ("Instances are linked to the main component and receive any updates made to the component."). No "used in" panel or placement text was found. Unverified.

### GitHub (not found)
Source checked: https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/autolinked-references-and-urls , section "Avoiding backlinks to linked references". It describes backlink creation only, not where "Referenced in" renders. Unverified.

### Roam (not found)
A raw docs file at the guessed path returned 404. Not looked further.

## Not-found list
- A tab strip "Content | References" in a detail card: no verified peer.
- A sticky footer for references: no verified peer.
- A "N usages" count inside a fixed header of an item-detail card: the closest is Notion's "{#} backlinks" under the title (a page, not a card), plus VS Code and JetBrains annotations (code, not a card).
- Notion exact default expanded or collapsed state of the backlinks list: the docs only say "show on hover".
- Figma "used in", GitHub "Referenced in", Roam linked references: no official text found.
- Obsidian: no count in the pane header per the docs.

## Fit to our card (reasoning, not peer evidence)
- Our references are two short lists (Presets N, Agents N). A one-line count in the fixed header is cheap and matches Notion, VS Code and JetBrains.
- Keeping the full list at the bottom matches Logseq and Obsidian's optional in-document mode.
- Making the header summary a jump link (scroll to the list, or expand the list) has no direct peer. Peers open a separate peek, hover or window. It is a design choice.
