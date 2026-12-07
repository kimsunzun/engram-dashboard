# S25 UI conventions — branch D: tree/list interaction (O25–O32)

| Item | Value |
|---|---|
| Status | light · 2026-12-08 · feeds S25 `spec-brief.html` branch D (figures 2, 3, 5, 6, 11, 12) |
| Method | One collector. Primary sources: VS Code source on GitHub (`main`, read 2026-12-08), react-arborist as installed in `node_modules`, Spacedrive clone in `I:/Engram_Workspace/opensource/spacedrive`, W3C ARIA APG, Microsoft Learn, Epic docs (UE 5.x online pages), JetBrains docs, Atlassian design guidelines. Anything from memory is marked **미확인**. |
| Not reached | Unreal Engine source (needs Epic GitHub access); Windows File Explorer support page on search (404); Apple HIG menus page (no body returned); Win32 `cmd-menus.md` raw text (the disable/remove quote is reused from `tree-context-menu-order-2026-12-06.md`). |

Source keys used below:

- **VS-fac** = https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/fileActions.contribution.ts
- **VS-fa** = .../files/browser/fileActions.ts
- **VS-viewer** = .../files/browser/views/explorerViewer.ts
- **RA** = `node_modules/react-arborist/dist/module/components/default-container.js` (the version this repo ships; already used by `src/components/agent/AgentList.tsx`)
- **SD** = `I:/Engram_Workspace/opensource/spacedrive/packages/interface/src/routes/explorer/`
- **APG-tree** = https://www.w3.org/WAI/ARIA/apg/patterns/treeview/

---

## O25 — Search scope and results (fig 2)

**Question.** The search box reads "Search in 리뷰" and searches subfolders. Is "current folder + subfolders" the convention, how do results show, how is search cleared?

**Cases**

| Tool | Scope | Results | Source |
|---|---|---|---|
| Spacedrive explorer | Three scopes, default the current folder | — | SD `context.tsx:47` `export type SearchScope = 'folder' \| 'source' \| 'library';` and `:261` `searchScope: 'folder',` |
| VS Code Explorer find (Ctrl+Alt+F) | Whole workspace, including folders not yet expanded (the find provider calls the search service) | Matches shown in the tree itself, with their parent folders added ("phantom parents"); Down moves through matches | VS-viewer `class ExplorerFindProvider` injects `ISearchService` and keeps `phantomParents`; https://code.visualstudio.com/docs/getstarted/userinterface: "press … Ctrl+Alt+F to open the Find control" · "Pressing Down lets you focus on the first matched element and navigate to subsequent matching elements." |
| Unreal Content Browser | Search by name; a "Filter Recursively" setting controls whether filters apply to subfolders | Flat asset view | https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-interface-in-unreal-engine "Use the Search bar to search for Assets by name." · content-browser-settings page: "Filter Recursively: Toggle this option to control whether Asset View filters should apply recursively." Default scope of the search box itself = selected folder + subfolders — **미확인** |
| Windows File Explorer | Current folder and its subfolders; results as a flat list with a folder-path column; Esc / ✕ returns to the folder | — | **미확인** (memory; support page not reached) |

**Recommendation.** Keep the scope as drawn (current folder + subfolders, placeholder "Search in <folder>"). Draw the result state: a flat list (no folders), with a grey path/location column relative to the searched folder, so a hit in a subfolder is placeable; ✕ in the box and Esc clear the query and return to the folder listing. A scope switch (this folder / whole library), as Spacedrive has, is optional and can wait.

**Confidence.** Scope default: likely (Spacedrive source + Explorer/Unreal from memory). Result-row path column: likely. Esc clears: likely (memory, VS Code find widget behaviour not quoted).

---

## O26 — Breadcrumb (fig 2)

**Question.** "default_library › 스킬 › 리뷰": clickable segments, sibling dropdown on ›, editable path?

**Cases**

| Tool | Click segment | Dropdown | Editable | Source |
|---|---|---|---|---|
| Unreal Content Browser | Navigates to that folder | — | — | content-browser-interface page: "This section shows the current folder path. Click any folder to quickly navigate to it." Arrow dropdowns between segments listing subfolders — **미확인** (not in the doc) |
| WinUI BreadcrumbBar (Microsoft guidance for folder managers) | Jump back to that node | Overflow: "an ellipsis replaces the leftmost nodes. Clicking the ellipsis opens a flyout to show the collapsed nodes." | No | https://learn.microsoft.com/en-us/windows/apps/design/controls/breadcrumbbar "lets them quickly jump back to a previous location in the path" · "displays each node in a horizontal line, separated by chevrons" |
| VS Code editor breadcrumbs | Opens a dropdown of that level's siblings | Yes (siblings) + type to filter | No | https://code.visualstudio.com/docs/editing/editingevolved "Selecting a breadcrumb in the path displays a dropdown with that level's siblings"; focus with Ctrl+Shift+. |
| Spacedrive PathBar | Segments navigate | — | Click on empty bar space switches to a text input; Enter navigates, Esc leaves | SD `components/PathBar.tsx` ~L756 "Only enter edit mode if clicking the container itself, not buttons/segments"; `if (e.key === 'Enter') … submitEdit()` / `'Escape' … exitEditMode()` |
| Windows File Explorer address bar | Navigates | › chevron lists child folders | Click on empty space → editable path | **미확인** (memory) |

**Recommendation.** Keep as drawn, and state three behaviours: (1) each segment is a link to that folder (all cases agree); (2) overflow collapses the leftmost segments into "…" with a flyout (WinUI); (3) no editable path — library paths are mount-relative names, not OS paths, so typing a path buys little. A › dropdown of child folders (Explorer style) is optional; skip for v1.

**Confidence.** Clickable segments: certain. Overflow "…": likely (WinUI documents it; others not checked). No editable path: judgement, not convention.

---

## O27 — Keyboard and mouse in tree/list (figs 2, 11)

**Question.** Ctrl/Shift click, marquee, Enter/double-click open, F2, Del, Ctrl+X/C/V, type-ahead, arrows, focus between tree and list.

**Cases**

| Key | VS Code Explorer | ARIA APG tree | react-arborist default (RA) |
|---|---|---|---|
| ↑ ↓ ← → Home End | standard tree (not quoted) | "Up Arrow: Moves focus to the previous node…", Right opens a closed node, Left closes an open node, Home/End first/last | ArrowUp/Down/Left/Right, Home, End, PageUp/PageDown handled |
| Enter | opens the file; on macOS Enter = rename | "Enter: activates a node, i.e., performs its default action." | **starts rename** (`if (e.key === "Enter") { … tree.edit(node) }`) |
| Space | `filesExplorer.openFilePreserveFocus` (VS-fac `primary: KeyCode.Space`) | "Space: Toggles the selection state of the focused node." | leaf: select + activate; folder: toggle |
| F2 | rename (VS-fac `RENAME_ID … primary: KeyCode.F2, mac: { primary: KeyCode.Enter }`) | — | — |
| Delete | move to trash (VS-fac `primary: KeyCode.Delete`; mac Cmd+Backspace) | — | Backspace deletes (mac style) |
| Shift+Delete | delete permanently (VS-fac `primary: KeyMod.Shift \| KeyCode.Delete`) | — | — |
| Ctrl+X / C / V | cut / copy / paste (VS-fac `KeyMod.CtrlCmd \| KeyCode.KeyX/KeyC/KeyV`) | — | — |
| Ctrl+A | — (not quoted) | "Control + A (Optional): Selects all nodes" | **only Meta+A** (`e.key === "a" && e.metaKey`) — Ctrl+A on Windows not handled |
| Type-ahead | type-to-filter / find (not quoted) | "Type-ahead is recommended for all trees, especially for trees with more than 7 root nodes." | prefix match over visible nodes, resets after 600 ms |
| `*` | — | "Expands all siblings that are at the same level as the current node." (optional) | `tree.openSiblings(node)` |
| plain `a` / `A` | — | — | **creates a leaf / folder** when `onCreate` is set |
| Ctrl / Shift click | "Hold Ctrl … and select individual files, or hold Shift to select a range of files." (userinterface doc) | Shift+Arrow / Shift+Space range (optional) | supported (mouse) |
| Marquee (rubber-band) in list/grid | — | — | Spacedrive has it: SD `views/ListView/DragSelect.tsx`, `GridView/DragSelect.tsx`; Windows Explorer details view marquee — **미확인** (memory) |
| Focus between panes | Tab leaves the tree (not quoted) | — | Tab / Shift+Tab move focus out of the tree (`e.key === "Tab"`) |

**Recommendation.** Add a key table to the spec (fig 2 notes) following VS Code + APG, and override three react-arborist defaults: **Enter / double-click = open** (APG "default action"; not rename), **disable plain `a`/`A` create shortcuts**, **Ctrl+A = select all** (RA only binds Meta). Bind F2 = rename, Delete = move to trash, Ctrl+X/C/V, type-ahead on, arrows per APG, Tab / Shift+Tab between tree → list → detail. Leave Shift+Delete unbound (permanent delete is trash-view only and confirmed, C43). Marquee in the list pane only (not the tree).

**Confidence.** VS Code and APG bindings: certain (source / spec). Marquee in list: likely. Override list: certain that the RA defaults differ (read from the installed code).

---

## O28 — Inline vs dialog rename and create (figs 3, 12)

**Question.** "Rename…" (ellipsis = dialog) — inline or dialog? Does a new item open in rename mode?

**Cases**

| Tool | Rename | New item | Source |
|---|---|---|---|
| VS Code Explorer | Inline in the row, F2; validation message shown under the input | A placeholder row appears in the folder in edit mode; Esc/empty removes it | VS-fa: `await explorerService.setEditable(newStat, { validationMessage: value => validateFileName(…), onFinish: async (value, success) => {…` and the same `setEditable(stat, …)` for rename |
| Spacedrive | Inline `InlineNameEdit`: auto-focus + select, Enter saves, Esc cancels, blur cancels | — | SD `components/InlineNameEdit.tsx`: "Auto-focuses and selects text on mount" · "Handles Enter (save), Escape (cancel), and blur (cancel)" · "// Cancel on blur (don't save - following macOS Finder behavior)" |
| JetBrains IDEs | Dialog (Rename refactoring with usages, Preview) | New ▸ kind → a small name popup — **미확인** | https://www.jetbrains.com/help/idea/rename-refactorings.html "Open (Shift+F6) the Rename dialog. Enter a new name of the element to enable the Preview and Refactor buttons." |
| Windows Explorer / Unreal Content Browser | Inline (F2) | New folder / new asset appears with its default name selected in edit mode | **미확인** (memory) |

**Recommendation.** Switch to inline: menu label "Rename" (drop the ellipsis, since no dialog follows), F2; a new item from New ▸ appears in place with its default English name (C21) selected in edit mode, invalid names shown as an inline message under the input (VS Code). Commit on Enter; Esc cancels (and removes a not-yet-created new item). Blur: VS Code commits, Spacedrive/Finder cancels — pick commit (VS Code is the closer peer for developers; the commit-on-blur detail is **미확인**). Keep a dialog only if a rename must show what references it changes (JetBrains' reason for its dialog) — the drawing does not need that today because references follow automatically.

**Confidence.** Inline for file trees: certain (VS Code source, Spacedrive source). New item in rename mode: likely (VS Code source; Explorer/Unreal from memory). Blur behaviour: uncertain (peers differ).

---

## O29 — Drag and drop move/copy (fig 12)

**Question.** Drop look, Ctrl = copy, cross-mount default, Unreal "Move here / Copy here" menu.

**Cases**

| Tool | Default | Copy modifier | Confirm / menu | Drop look | Source |
|---|---|---|---|---|---|
| VS Code Explorer | Move | Ctrl (Windows/Linux), Alt (mac) | Optional confirm on move: "Are you sure you want to move '{0}' into '{1}'?" (setting `explorer.confirmDragAndDrop`); never on copy | Target folder accepts with a Move/Copy effect | VS-viewer L1651 `const isCopy = originalEvent && ((originalEvent.ctrlKey && !isMacintosh) \|\| (originalEvent.altKey && isMacintosh));` · L1653 `(isNative \|\| isCopy) ? ListDragOverEffectType.Copy : ListDragOverEffectType.Move` · L1866 `const confirmDragAndDrop = !isCopy && this.configurationService.getValue<boolean>(FileDragAndDrop.CONFIRM_DND_SETTING_KEY);` |
| Windows Explorer | Same drive = move, other drive = copy | Ctrl = copy, Shift = move; right-drag → Copy here / Move here menu | — | — | `cross-root-move-practice-2026-10-30.md` (likely, secondary sources); right-drag menu **미확인** |
| Asset libraries across libraries (Eagle, Blender) | Copy only | — | — | — | `cross-root-move-practice-2026-10-30.md` (Eagle: "currently only supports copying files and does not provide a move file option") |
| Unreal Content Browser | Drop on folder opens a menu: Copy Here / Move Here / Advanced Copy Here | — | Menu every time | — | **미확인** (memory; Epic docs page does not mention it) |
| Atlassian Pragmatic DnD guidelines | — | — | — | Insertion line only for relative placement: "A drop indicator line should not be used when a draggable item is being dragged over a droppable area"; drop *into* = highlight the target | https://atlassian.design/components/pragmatic-drag-and-drop/design-guidelines |

**Recommendation.** Draw: target folder row highlighted (no insertion line — the tree is name-sorted, so a drop is "into", not "between"); a small cursor badge "Move" / "Copy". Within one mount: move, Ctrl = copy (VS Code). Across mounts: copy by default, Shift forces move (Explorer cross-drive rule; agrees with the copy-only library tools). No confirm on drop (move is undoable / O14), and no Unreal-style menu on every drop. Agent-slot drop targets keep their own rule (out of scope here).

**Confidence.** Ctrl = copy and folder highlight: certain (VS Code source + Atlassian). Cross-mount default copy: likely (Explorer + library tools agree; Explorer from secondary sources). Unreal menu: 미확인 and not followed.

---

## O30 — Disabled vs hidden menu items (fig 3)

**Question.** One rule: Windows removes inapplicable items, IntelliJ disables.

**Cases**

| Source | Rule |
|---|---|
| Windows UX guide (Menus) | "Remove rather than disable context menu items that don't apply to the current context." — quoted in `tree-context-menu-order-2026-12-06.md` from https://learn.microsoft.com/en-us/windows/win32/uxguide/cmd-menus. The same guide disables (not removes) menu-bar items — **미확인** wording. |
| IntelliJ Platform action system | Visibility depends on the menu group: "an action in the menu only appears if its state is both enabled and visible" when `compact` is true; "if the `compact` attribute is `false`, an action in the menu appears if its state is disabled but visible." — https://plugins.jetbrains.com/docs/intellij/action-system.html. Whether the Project view popup is compact is **미확인**. |
| VS Code menus | `when` clause hides an item; `precondition` greys it (e.g. VS-fac rename keybinding `when: … ExplorerRootContext.toNegated(), ExplorerResourceWritableContext`) — the hide-vs-grey semantics of menu `when`/`precondition` are **미확인** (memory). |
| Apple HIG | Not reached (page returned no body) — **미확인**. |

**Recommendation.** Keep as drawn, and write the rule into the figure notes: **an item that can never apply to this kind of row is hidden** (built-in row has no Remove/Rename; ⚠ mount shows only Change folder… / Remove) — Windows; **an item that applies to the row but is unavailable right now is disabled** (⟳ busy row actions; Paste with an empty clipboard) — IntelliJ non-compact / VS Code precondition. This reconciles both peers rather than picking one.

**Confidence.** Likely. Windows rule is quoted; the "transient = disable" half rests on IntelliJ's mechanism and common practice, not an explicit guideline.

---

## O31 — built-in row menu order (fig 3)

**Question.** Drawing: New ▸ | Paste | Refresh | Hide built-in. Earlier research ordered the root row "Hide built-in | Copy". Re-apply after the editable decision (C24).

**Cases**

| Source | Order |
|---|---|
| VS Code Explorer | Root-folder items (`2_workspace`: Add Folder…, Remove Folder) sort right after `navigation` (New File/Folder) and before `5_cutcopypaste`; `7_modification` (Rename/Delete) later. Sort rule: "'navigation' group comes first" then "lexical sort for groups" — quoted in `tree-context-menu-order-2026-12-06.md` (menuService.ts). |
| This spec, C17 (mount row) | New ▸ \| Change folder… · Remove \| Rename… \| Refresh — root group right after New. |
| This spec, C16 (folder row) | New ▸ \| Cut · Copy · Paste \| Show in reference graph \| Rename… · Delete \| Refresh |

**Recommendation.** Change to **New ▸ | Hide built-in | Paste | Refresh**: built-in is now an editable mount, so it takes the mount-row shape (C17) with "Hide built-in" in the root-management slot where a normal mount has Change folder… / Remove; Cut/Copy/Rename/Delete stay hidden (never apply to the mount itself — O30 rule). Paste stays because content can be pasted into it. Side note: C17 mount rows have no Paste although a mount root is a folder; VS Code root folders do offer Paste (**미확인** line-level) — consider adding Paste to C17 for consistency.

**Confidence.** Likely (follows VS Code group order and the spec's own C17; no peer has a "hide this root" item to copy exactly).

---

## O32 — Keyboard reorder (figs 5, 6)

**Question.** Ordered rows have only a ⋮⋮ drag handle. Keyboard alternative?

**Cases**

| Source | Alternative |
|---|---|
| W3C ARIA APG — rearrangeable listbox example | Up / Down buttons with "\"Up\": Alt + Up Arrow", "\"Down\": Alt + Down Arrow"; the moved option keeps focus "enabling all keyboard users to easily perform consecutive move operations". https://www.w3.org/WAI/ARIA/apg/patterns/listbox/examples/listbox-rearrangeable/ |
| Atlassian Pragmatic DnD guidelines | "All draggable items should also have the ability to achieve the same outcomes using assistive technology friendly controls." · "If the item already has a more actions (…) menu, put the move actions inside of the menu." · "If the entity does not have any more actions (…), make the drag handle icon into a menu button." https://atlassian.design/components/pragmatic-drag-and-drop/design-guidelines |
| VS Code editor | Alt+↑/↓ moves the current line — **미확인** (memory; widely known, not quoted here) |

**Recommendation.** Make the ⋮⋮ handle also a menu button (click → Move up / Move down / Move to top / Move to bottom), per Atlassian; and bind Alt+↑ / Alt+↓ on a focused row, focus staying on the moved row, per APG. Drag stays as drawn.

**Confidence.** Certain (two primary guidelines agree; Alt+↑/↓ also matches the VS Code muscle memory developers have).

---

## Gaps

- No Unreal Engine source read; every Unreal behaviour beyond the two Epic doc pages is 미확인 (search default scope, path-bar dropdowns, drop menu, rename-on-create). The online docs are for a newer UE than the studio's 5.5.4, so menu details may differ.
- Windows File Explorer behaviours (search scope, address-bar chevrons/edit, marquee, right-drag menu, new-folder rename mode) come from memory — 미확인.
- Blur-commits-rename in VS Code not verified at line level.
