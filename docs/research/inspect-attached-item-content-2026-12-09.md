# Inspecting the content of attached items without leaving the entity editor

Status: research complete (light), not reviewed. Date: 2026-12-09.
Method: official docs and source fetched via raw.githubusercontent.com and vendor doc sites on 2026-12-09 (scratch copies outside the repo). Memory not used as evidence. Confidence tags: certain = quoted from fetched source; likely = inferred from quoted source; unverified = not fetched.

## Conclusions (first)

1. Three mechanisms recur: (a) a transient inline/popup view that does not replace the referencing view (VS Code Peek, JetBrains Quick Documentation, Obsidian hover, macOS Quick Look); (b) a preview slot that is reused and replaced on the next single click (VS Code preview tab, Telescope previewer); (c) a history-based "inspect in the same pane" with back/forward (Godot Inspector).
2. Stepping to the next item is always cheap in peers: arrow keys while the preview stays open (Quick Look Left/Right; Telescope moves selection in the results list while the previewer follows) or a single click that replaces the preview (VS Code preview tab). None needs a double-click or an external app.
3. Peers keep "peek" and "open for real" as two levels: VS Code peek is single-gesture and Escape-dismissed, double-click/filename click promotes to the full editor. This matches our single click = card, double click = navigate. What differs: the peek/preview shows the FULL content, ours shows ~200 chars.
4. Peek content is often editable (VS Code peek: "make quick edits right there"); Quick Look, Obsidian hover, Telescope are read-only. Open WebUI uses a blocking modal per item (click, read, close, click next) - the weakest peer for our "one after another" need.
5. I found no peer that makes the user leave the app to read a referenced item's body. The OS-editor-only path in our design has no precedent in what I fetched.

## Candidate designs (ranked)

A. Make the existing single-click card a full-content, read-only, scrollable viewer (same floating card; rendered markdown; for a skill folder show SKILL.md body plus file list), and let Up/Down in the editor's item list move the selection while the card follows. Esc closes; double-click still navigates. Rests on: Telescope previewer follows selection (certain, doc architecture text), Quick Look arrow-key browsing (certain), VS Code peek Esc dismissal (certain). Cost: a read-only markdown/text viewer component (likely reuse of whatever already renders the card description) plus list keyboard navigation. Lowest cost, directly answers the user's one-by-one use case.

B. Preview-tab behaviour in the library slot: single click on an attached row navigates the slot to that file in a "preview" (replaceable) state, the right pane shows the full read-only body, back with the existing left arrow; double-click (or edit) pins. Rests on: VS Code preview tab "reuses an existing tab" with italics, double-click makes it dedicated (certain); Godot Inspector "<" ">" history (certain). Cost: moderate; changes the meaning of single click (contradicts current design, see below) and loses the preset editor view while viewing.

C. Add a "Peek" toggle: Space (Quick Look style) or a row action opens the full body in a larger overlay with Left/Right to step through the sibling items of the same kind, Esc to close. Rests on: Quick Look Space bar + Left/Right (certain), VS Code Peek (certain). Cost: new overlay component with sibling navigation; largest of the three but also the best for stepping across kinds if wanted.

Not recommended: Open WebUI style blocking modal per item (certain it is click-open-close, no stepping), or hover-only preview (Obsidian) - hover is poor for reading a long body and is not keyboard friendly, and the preset editor already uses single click.

## Per-peer findings

### VS Code Peek (certain)
- User: Peek Definition / Go to References inside an editor.
- Appears: "we embed the result inline" in the editor.
- Dismiss: "the peek window is closed if you press Escape or double-click in the peek editor region. You can disable this behavior with the editor.stablePeek setting".
- Editable: "You can navigate between different references in the peeked editor and make quick edits right there."
- Promote: "Clicking on the peeked editor filename or double-clicking in the result list will open the reference in the outer editor."
- Motivation quote: "We think there's nothing worse than a big context switch when all you want is to quickly check something."
- Source: https://raw.githubusercontent.com/microsoft/vscode-docs/main/docs/editing/editingevolved.md lines 96-104.
- Also: Search Editor single/double-click behaviour is configurable, "For example, to open a peek definition window or to open the source location." (docs/editing/codebasics.md, search.searchEditor.singleClickBehaviour / doubleClickBehaviour).

### VS Code preview tab (certain)
- Source: https://raw.githubusercontent.com/microsoft/vscode-docs/main/docs/editing/getting-started/userinterface.md lines 444-455.
- "When you single-click or select a file in the Explorer view, it is shown in a preview mode and reuses an existing tab (preview tab)... When you start editing the file or use double-click to open the file from the Explorer, a new tab is dedicated to that file." "Preview mode is indicated by italics in the tab heading". Settings workbench.editor.enablePreview and workbench.editor.enablePreviewFromQuickOpen.
- Step to next: single-click the next file, the same tab is reused. Editable once opened (editing pins it).

### Telescope.nvim previewer (certain for existence and keys; likely for behaviour)
- Source: https://raw.githubusercontent.com/nvim-telescope/telescope.nvim/master/doc/telescope.txt lines 51-60: "5 Previewer: preview of context of selected entry". README lines 190-193: "<C-u> Scroll up in preview window", "<C-d> Scroll down in preview window".
- User moves the selection in the results list; the previewer shows the selected entry's content next to it. Read-only (preview buffer). Dismiss = close the picker. (The "follows the selection" reading is from "preview of context of selected entry"; likely.)

### JetBrains Quick Documentation (certain, partial)
- Source: https://www.jetbrains.com/help/idea/viewing-reference-information.html
- "Hover over the necessary symbol in the editor. Place the caret at the symbol and press Ctrl+Q... To open the documentation in a dedicated tool window, press Ctrl+Q one more time." Popup vs tool window = two levels, as in VS Code.
- JetBrains has an action named "Quick Preview" (ActionsBundle.properties line 509: "action.QuickPreview.text=Quick Preview") and "action.BookmarksView.OpenInPreviewTab.text=Enable Preview Tab" (line 1345). Their user-facing behaviour I did not verify.
- Search Everywhere preview: the official page https://www.jetbrains.com/help/idea/searching-everywhere.html contained no "preview" text in the fetched copy. unverified.

### Obsidian Page Preview (certain)
- Source: https://raw.githubusercontent.com/obsidianmd/obsidian-help/master/en/Plugins/Page%20preview.md
- "lets you preview a page when you hover the cursor over an internal link, without needing to navigate to that page." Works in File explorer, Search, Backlinks. In Editing view "press Ctrl (or Cmd on macOS) while hovering". "Preview is on by default."
- Hover popup, transient, read-only (read-only is likely; the page does not say). No stepping other than hovering the next link.

### macOS Quick Look (certain)
- Source: https://support.apple.com/guide/mac-help/view-and-edit-files-with-quick-look-mh14119/mac
- "Quick Look offers a fast, full-size preview of nearly any kind of file without opening the file." "select one or more items, then press the Space bar." Stepping: "Browse items (if you selected multiple items): Click the arrows near the top-left of the window or press the Left Arrow or Right Arrow key." "Open an item: Click Open with [ App ]." Light editing only for media (markup, trim).
- This is the closest match for "look at A, then B, then C quickly".

### Godot Inspector (certain)
- Source: https://raw.githubusercontent.com/godotengine/godot-docs/master/tutorials/editor/inspector_dock.rst lines 29-45: 'The "<" and ">" arrows let you navigate through your edited object history. The button next to them opens the history list for a quicker navigation.'
- Resource picker menu has "Inspect" (read-only objects) / "Edit", "Quick Load...", "Show in FileSystem": https://raw.githubusercontent.com/godotengine/godot/master/editor/inspector/editor_resource_picker.cpp lines 309-376.
- Mechanism: choosing a referenced resource replaces the inspector's subject; back/forward history returns. The same shape as our "double-click navigates, back with left arrow".

### Unity Inspector (partial)
- https://docs.unity3d.com/Manual/InspectorOptions.html: "Inspector windows... as many... as you want, and reposition, dock"; "To lock the window on a specific item, or open an Inspector dedicated to that item, refer to Focus an Inspector window." Mechanism = a second, locked Inspector window beside the first. I could not fetch the "Focus an Inspector window" page (focus-inspector.html returned an unusable page), so lock-on-item details are unverified.

### Open WebUI model editor, Knowledge items (certain)
- Source: https://raw.githubusercontent.com/open-webui/open-webui/main/src/lib/components/workspace/Models/Knowledge.svelte lines 243-252 and 157-158: a row button with on:click sets selectedItemIdx, showItemModal = true and renders <FileItemModal bind:show bind:item edit={true} />. Row has a Tooltip with description || name || id.
- FileItemModal.svelte (src/lib/components/common/) renders content by type (PDF, Excel, DOCX, PPTX, markdown via MarkdownDocument, line 14; markdown rendering is a user setting renderMarkdownInPreviews, line 401) in a container "max-h-[75vh] overflow-auto" (line 334); edit controls only if edit (line 325).
- Mechanism: single click opens a modal over the editor, full content; no prev/next; close, then click the next row. Modal is blocking. Note: it is click = full content, the reverse of ours.

### Unreal Content Browser / Details (unverified)
- https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-in-unreal-engine fetched (can open up to four Content Browsers; Content Drawer opens with Ctrl+Space). No text found about double-clicking an asset opening its editor in the fetched page text, so the claim "asset editor opens in its own tab while Details stays" is unverified here. Local prior research already notes "Browse to '[x]' in Content Browser" as likely.

### Cursor / Continue / Claude rule editors (not found)
- https://docs.cursor.com/context/rules returned a JS app page (about 300 KB) with no usable rules-UI text. Nothing found. Continue not checked.

## Where I looked and found nothing
- VS Code Quick Open preview: docs state only the setting name enablePreviewFromQuickOpen; the quickInput.ts source gave no preview-pane text. Nothing about a side preview in Quick Open itself.
- JetBrains Search Everywhere preview and Quick Definition (Ctrl+Shift+I) docs: not present in the fetched pages.
- Unreal asset-editor-from-Details: not confirmed. Cursor/Continue: nothing usable. vscode-docs user-interface.md / tabs.md paths 404 (moved to docs/editing/getting-started/userinterface.md).

## Contradictions with the current design
1. Summary-only on click (~200 chars): every peer that offers a quick look shows the FULL content (Peek, Quick Look, Open WebUI modal, Telescope). Peers that show only a summary tooltip (Open WebUI row Tooltip, JetBrains hover popup of docs) pair it with a one-step route to full content in the app.
2. Full body only via the OS default editor: no precedent found; peers keep full content in-app (read-only at least).
3. Single click = transient, double click = open is consistent with VS Code (single peek/preview, double promote). Not a contradiction, it is supported.
4. Local prior research claim "Unity Inspector click = ping" etc. is about locating, not inspecting content, and does not help this question.

Most expensive step: fetching and stripping the JetBrains/Unity/Unreal doc pages, which yielded little.
