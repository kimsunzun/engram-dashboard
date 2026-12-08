# S25 re-audit branch C — library tree, list, detail and menus

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-09 |
| Feeds | S25 spec-brief re-audit, branch C (items W2-W11, W13, W14 of `reaudit-weak.md`; W12 skipped as a user decision) |
| Method | Source files read through raw.githubusercontent.com (VS Code `main`, intellij-community `master`, Godot `master` and `4.3-stable`), local Spacedrive clone (`I:/Engram_Workspace/opensource/spacedrive`), official docs (Epic, Eclipse, Obsidian help repo). Line numbers are from the copies fetched on 2026-12-09. |

Confidence: **high** = a source line or doc sentence describing that exact element was quoted; **medium** = quoted sources cover the element in part or by close analogy; **low** = no source found.

## Summary

| id | recommendation | confidence |
|---|---|---|
| W2 | keep numbered libraries (up to 4, each with its own view state) — Unreal Content Browser | high |
| W3 | change: Add folder and Refresh become header icon buttons; "…" keeps only the Show built-in toggle — VS Code view-title icons, IntelliJ gear toggles | high |
| W4 | keep last position + own icon; drop the separator line — IntelliJ External Libraries / Scratches | high (separator: no source found) |
| W5 | keep "Search in 리뷰" and recursive search — Spacedrive placeholder, Godot recursive search | medium |
| W6 | keep flat results and Esc to leave search; Location column has no source (user-settled U3) | medium |
| W7 | keep one-line empty text without buttons; align wording to "No results found in '…'" form | medium |
| W8 | change: remove the "Graph" text button from both headers; graph opens from the context menu ("Show in reference graph") — Godot, Unreal, Obsidian | high |
| W9 | keep collapsible sections per referrer type with counts; "via X" has no direct source | medium |
| W10 | keep copy across mounts (modifier = move); change the "+ Copy" text badge to the plain drag label (name or count) plus the copy cursor | medium |
| W11 | keep commit on blur (Enter/blur commit, Esc cancel) — VS Code, Godot | high |
| W13 | no exact source — keep "Change folder…" (closest: Eclipse "Edit..." on the linked-resource property page) | low |
| W14 | keep "Hide built-in" on the row menu, with the header toggle as the way back — VS Code "Hide '{0}'" on the view's own title context menu | medium |

---

## W2 — Numbered library slots "Library 1-4"

Cases:
1. **Unreal Engine, Content Browser doc** (https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-in-unreal-engine): "You can open up to four instances of the Content Browser at the same time. This is useful, for example, if you want to: Have different Asset types filtered in different Content Browsers, such as one that just shows Static Meshes and another th[at …]". The same page: "There are three ways to open the Content Browser: From the Window menu in the top menu bar. From the Create menu on the Main Toolbar. By clicking the Content Drawer button …".
2. No second tool with numbered instances of one browser panel was checked within budget (no source found for others).

The doc gives the count (four) and independent filters per instance. The exact menu labels "Content Browser 1-4" are not quoted in the doc text read.

**Recommendation:** keep — Unreal offers up to four Content Browser instances, each with its own filters.
**Confidence:** high (count and independent view state are quoted; the "1-4" label wording is not).

## W3 — Tree header "…" menu

Cases:
1. **VS Code explorer** (`https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/views/explorerView.ts` lines 1127-1208): New File, New Folder, Refresh, Collapse are all registered as view-title icons:
   `title: nls.localize('createNewFile', "New File..."), … id: MenuId.ViewTitle, group: 'navigation', order: 10`; `createNewFolder` order 20; `title: nls.localize2('refreshExplorer', "Refresh Explorer") … group: 'navigation', order: 30`; `collapseExplorerFolders` order 40. (`navigation` group in `ViewTitle` = inline icon buttons.)
2. **IntelliJ Project view** (`platform/lang-impl/src/com/intellij/ide/projectView/impl/ProjectViewImpl.java` line 1187 `toolWindow.setAdditionalGearActions(actionGroup);`; view toggles are `ToggleOptionAction`s: line 2405 `public static final class ShowExcludedFiles extends Action`, line 2384 `ShowScratchesAndConsoles`). Labels in `ActionsBundle.properties` lines 1466/1479: `action.ProjectView.ShowExcludedFiles.text=Show Excluded Files`, `action.ProjectView.ShowScratchesAndConsoles.text=Show Scratches and Consoles`, grouped under line 1443 `group.ProjectView.ToolWindow.Appearance.Show.text=Show`.
3. **Godot FileSystem dock** (`editor/docks/filesystem_dock.cpp`): toolbar holds icon buttons — line 4625 `button_toggle_display_mode->set_tooltip_text(TTRC("Change Split Mode"))`, line 4288 `button->set_tooltip_text(TTRC("Sort Files"))` (a menu button whose popup holds radio items "Sort by Name (Ascending)" …).
4. **Unreal Content Browser settings** (https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-settings-in-unreal-engine): "Show Engine Content If enabled, shows the Engine Content folder in the Sources panel." — a view toggle in the Settings menu, not a toolbar button.

Pattern: frequent actions (new, refresh, collapse) are header icons; visibility toggles live in the gear/settings menu.

**Recommendation:** change to header icon buttons for Add folder and Refresh; keep only "☑ Show built-in" (and future view toggles) in the "…" menu — VS Code `ViewTitle`/`navigation` icons, IntelliJ gear "Show" toggles, Unreal Settings "Show Engine Content".
**Confidence:** high.

## W4 — built-in mount placement and look

Cases:
1. **IntelliJ External Libraries** (`platform/lang-impl/src/com/intellij/ide/projectView/impl/nodes/ProjectViewProjectNode.java` line 90): `nodes.add(new ExternalLibrariesNode(project, getSettings()));` — added after the module/content nodes (lines 61-84). Icon: `ExternalLibrariesNode.java` line 188 `presentation.setIcon(PlatformIcons.LIBRARY_ICON);`, name line 53 `super(project, "External Libraries", viewSettings);`.
2. **IntelliJ Scratches and Consoles** (`platform/lang-impl/src/com/intellij/ide/scratch/ScratchTreeStructureProvider.java` lines 214-217): `list.addAll(children); if (AdvancedSettings.getBoolean(SCRATCHES_NODE_SETTING)) { list.add(new MyProjectNode(project, settings)); }` — appended last; line 284 `presentation.setIcon(AllIcons.Scope.Scratches);`; hideable by line 205 `if (!settings.isShowScratchesAndConsoles()) return children;`.
3. **Unreal** (content-browser-settings doc): "Show Engine Content If enabled, shows the Engine Content folder in the Sources panel. This folder contains a collection of Unreal Engine stock Assets". Position and separator not stated.
4. Separator line: no source found — neither IntelliJ provider adds a separator node; Unreal doc does not mention one.

**Recommendation:** keep built-in last with its own icon and a visibility toggle; drop the separator line — IntelliJ appends External Libraries / Scratches last with dedicated icons and no separator.
**Confidence:** high for position and icon; separator = no source found (remove it as the simplest form).

## W5 — Search scope and placeholder

Cases:
1. **Spacedrive** (`packages/interface/src/routes/explorer/ExplorerView.tsx` lines 334-337): `placeholder={ currentPath ? 'Search in current folder...' : 'Search...' }`. Scope options (`SearchToolbar.tsx` lines 83-87): `{value: 'folder', label: 'This Folder'}, …source…, {value: 'library', label: 'Library'}`. `useSearchFiles.ts` line 17: `/** Search scope: "folder" (current path) or "library" */`, mapped to `{ Path: { path: currentPath } }` (line 87). Whether the Path scope includes subfolders was not verified in core code.
2. **Godot FileSystem dock** (`filesystem_dock.cpp`): placeholder line 4634 `tree_search_box->set_placeholder(TTRC("Filter Files"));`; the list search runs over the whole project, recursively: line 1159 `_search(EditorFileSystem::get_singleton()->get_filesystem(), &file_list, 10000);` and line 1000 `_search(p_path->get_subdir(i), matches, p_max_items);`.
3. **Unreal** (content-browser-settings doc): "Filter Recursively Toggle this option to control whether Asset View filters should apply recursively."

**Recommendation:** keep "Search in 리뷰" with recursive search — Spacedrive names the scope in the placeholder ("Search in current folder..."); Godot searches all subfolders; Unreal makes recursion an option.
**Confidence:** medium (placeholder form quoted; Spacedrive folder-scope recursion unverified; Explorer not checked).

## W6 — Search-results drawing

Cases:
1. **Godot**: search results replace the file list as a flat list of file names — `filesystem_dock.cpp` lines 1156-1159 `if (!searched_tokens.is_empty()) { // Display the search results. … _search(…)`; items are added with `files->add_item(fname, type_icon, true);` (line 1253). No path column; path only in the item tooltip (line 1287 `files->set_item_tooltip(item_index, tooltip);`).
2. **Spacedrive**: Escape leaves search — `SearchToolbar.tsx` lines 93-95: `// An open popover takes its own Escape. if (event.key === 'Escape' && !event.defaultPrevented) { explorer.exitSearchMode();`. Results reuse the normal views (`views/SearchView/SearchView.tsx` line 42 `return <ColumnView />;`).
3. **VS Code search view**: clearing is an icon in the view title — `searchActionsTopBar.ts` lines 135-147 `title: nls.localize2('ClearSearchResultsAction.label', "Clear Search Results"), … icon: searchClearIcon, … menu: [{ id: MenuId.ViewTitle, group: 'navigation', order: 1`.
4. Location/path column in flat results: no source found (Godot puts the path only in the tooltip).

**Recommendation:** keep flat results in the middle list and Esc to leave search (Spacedrive `exitSearchMode` on Escape); the grey Location column has no source but is user-settled (U3) — keep.
**Confidence:** medium.

## W7 — Empty-state wording and the no-button choice

Cases:
1. **VS Code search** (`searchView.ts` lines 1911/1915): `nls.localize('noResultsIncludes', "No results found in '{0}' - ", includePatternText)`; `"No results found. Review your configured exclusions and check your gitignore files - "` — the trailing "- " is followed by inline links (open settings), not a button.
2. **IntelliJ default empty text** (`StatusText.java` line 599 `return UIBundle.message("message.nothingToShow");`; `UIBundle.properties` line 209 `message.nothingToShow=Nothing to show`).
3. **Nextcloud trash** (`apps/files_trashbin/l10n/en_GB.json` line 22): `"No deleted files"`.
4. **Spacedrive** (`views/MediaView/MediaView.tsx` line 363): `"No images or videos in this folder"`.
5. Explorer "This folder is empty.": no source found.

None of the quoted defaults carries a button; VS Code adds a text link only when a setting can explain the empty result.

**Recommendation:** keep one plain line, no buttons (except "Add folder…"); change the search line to the VS Code form "No results found in '리뷰'"; "Trash is empty." could follow Nextcloud's "No deleted files" form ("No deleted items") — either is fine.
**Confidence:** medium (strings quoted; "This folder is empty." itself has no source).

## W8 — "Graph" text button in detail and agent-slot headers

Cases:
1. **Godot**: owners view opens from the file context menu — `filesystem_dock.cpp` line 3544 `p_popup->add_item(TTRC("View Owners..."), FILE_MENU_OWNERS);`.
2. **Unreal Reference Viewer doc** (https://dev.epicgames.com/documentation/en-us/unreal-engine/reference-viewer-in-unreal-engine): "To open the Reference Viewer: In the Content Browser, select one or more Assets. Right-click the selected Asset(s). Then, from the context menu, select Reference Viewer."
3. **Obsidian help** (`obsidianmd/obsidian-help` `en/Plugins/Graph view.md` line 88): "To open a local Graph view, use the **Open local graph** command."
4. A header button for a graph in a detail/inspector pane: no source found.

**Recommendation:** change — remove the "[Graph]" text button from the detail header and the agent-slot header; open the graph from the context menu item "Show in reference graph" (already drawn, S23) and a command — Godot "View Owners...", Unreal "Reference Viewer", Obsidian "Open local graph".
**Confidence:** high.

## W9 — Detail references section

Cases:
1. **Godot Owners dialog** (`editor/dependency_editor.cpp` 4.3-stable line 393): `set_title(vformat(TTR("Owners of: %s (Total: %d)"), p_path.get_file(), owners->get_item_count()));` — one flat list of direct owners with the total in the title; no indirect owners.
2. **Obsidian Backlinks** (`en/Plugins/Backlinks.md`): "There are two collapsible sections: **Linked mentions** and **Unlinked mentions**." — referrers grouped into collapsible sections by kind.
3. **Unreal Reference Viewer doc**: "Reference Tree Opens the Reference Tree tool. The Reference Tree lists reference chains for a specific Asset. A reference chain is a list of references in which each object in the list references the objects below it in the list." — indirect use shown as a chain, in a separate tool.

**Recommendation:** keep collapsible sections per referrer type with a count in the header (Obsidian sections + Godot "Total: %d"); "via 리뷰어" for indirect agents has no direct source — keep as the simplest one-line form of an Unreal reference chain.
**Confidence:** medium.

## W10 — Cross-mount drag

Cases:
1. **VS Code explorer** (`explorerViewer.ts` lines 1651-1653): `const isCopy = originalEvent && ((originalEvent.ctrlKey && !isMacintosh) || (originalEvent.altKey && isMacintosh)); const effectType = (isNative || isCopy) ? ListDragOverEffectType.Copy : ListDragOverEffectType.Move;` — inside the tree the default is move, Ctrl = copy; a drag that comes from outside the tree (`isNative`) is always copy.
2. **VS Code drag label** (`explorerViewer.ts` lines 1768-1774): `if (elements.length === 1) { … return stat.name; } return String(elements.length);` — the label is the name or the count; the copy/move state is shown only by the drop effect, no "+ Copy" text.
3. **Spacedrive** (`views/GridView/FileCard.tsx` lines 125-136): "While a drag hovers this folder, copy validation says whether the drop could run, so the target badges an error before the drop." — validates as `type: "files.copy"`; it badges errors, not the operation name.
4. **Windows Explorer** cross-drive default: no official Microsoft doc found (only community Q&A on learn.microsoft.com/answers, not used).

**Recommendation:** keep copy across mounts with Shift = move (VS Code: a drop from another source is copy); change the "+ Copy" text badge to the plain drag label (name or count) and the copy drop-effect cursor — no source for a text badge.
**Confidence:** medium (cross-mount rule by analogy; Explorer doc not found).

## W11 — Rename commit on blur

Cases:
1. **VS Code** (`workbench/browser/parts/views/inlineEditInputBox.ts`, used by `explorerViewer.ts` `renderInputBox`): Escape → `this._finish(false);` (line ~98); blur → after waiting out context menus and window-focus loss, `this._finish(inputBox.isInputValid());` (lines 108-134) — blur commits when the name is valid. Aria text (explorerViewer.ts): `"Type file name. Press Enter to confirm or Escape to cancel."`
2. **Godot Tree** (`scene/gui/tree.cpp` lines 3491-3514, `_text_editor_popup_modal_close`): `if (popup_editor->get_hide_reason() == Popup::HIDE_REASON_CANCELED) { return; // ESC pressed, app focus lost, or forced close from code. }` … `_line_editor_submit(line_editor->get_text());` — clicking elsewhere commits; Esc or app focus loss cancels.
3. Spacedrive / Finder "cancel on blur" from the audit: not re-checked here.

**Recommendation:** keep — Enter and clicking elsewhere commit, Esc cancels; an invalid name on blur is not committed (VS Code `isInputValid()`), and switching away from the app does not commit (both sources).
**Confidence:** high.

## W13 — Relocate-mount label "Change folder…"

Cases:
1. **Eclipse linked resources** (https://help.eclipse.org/latest/topic/org.eclipse.platform.doc.user/concepts/concepts-13.htm): "The linked resource target path can be changed by selecting the Edit... button in the File > Properties > Resource property page of the linked resource."
2. **Lightroom Classic "Find Missing Folder"**: the Adobe help page returned HTTP 403; the label could not be quoted from source (no source read).
3. VS Code multi-root: only "Remove Folder from Workspace" exists; no re-point action (no source found for one).

**Recommendation:** no source found for a context-menu label — keep "Change folder…" (plain verb + object; Eclipse uses a generic "Edit..." button on a property page).
**Confidence:** low.

## W14 — "Hide built-in" on the built-in row menu

Cases:
1. **VS Code views** (`workbench/services/views/browser/viewDescriptorService.ts` lines 868-883): `title: localize('hideView', "Hide '{0}'", viewDescriptor.name.value), … menu: [{ id: MenuId.ViewTitleContext, … group: '1_hide', order: 1 }]` — the "Hide" item is on the element's own (title) context menu; the way back is the checkable toggle (`viewPaneContainer.toggleViewVisibility(viewDescriptor.id)`, line 863) in the container menu.
2. **IntelliJ Scratches** root is hidden only through the gear toggle "Show Scratches and Consoles" (`ProjectViewImpl.java` line 2384; `ScratchTreeStructureProvider.java` line 205); no item on the node's own menu found.
3. **Unreal** Engine Content: only the Settings toggle "Show Engine Content" (doc quoted in W4).

**Recommendation:** keep "Hide built-in" on the built-in row menu as a shortcut, with "☑ Show built-in" in the header menu as the way back — VS Code pairs "Hide '{0}'" on the element's own context menu with a checkable toggle.
**Confidence:** medium (VS Code applies it to views, not tree roots).
