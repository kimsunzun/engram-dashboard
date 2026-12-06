# Order and grouping of file-tree context menus (light)

| Item | Value |
|---|---|
| Status | light — one collector (main session worker), primary sources read raw (VS Code and IntelliJ source on GitHub, Microsoft Learn) · 2026-12-06 · feeds S25 `spec-brief.html` figure 3 (menus) |
| Conclusion | File-tree item menus run **create → (root management) → transfer (Cut · Copy · Paste) → find / references → modify (Rename · Delete) → reload / other**, with a separator between groups. VS Code and IntelliJ agree on create first and Rename · Delete after the clipboard group; Windows guidance agrees on Cut · Copy · Paste before Delete · Rename. A "find references" item sits above Rename · Delete (IntelliJ Find Usages right after the clipboard group; VS Code Find in Folder just before it). Root-folder items (VS Code "Add Folder to Workspace…" · "Remove Folder from Workspace") form their own group right after the create group. Refresh of the whole view sits in the view header toolbar, not in the item menu (VS Code "Refresh Explorer"); a per-item reload sits low in the item menu (IntelliJ "Reload from Disk"). |

## Applied to S25 figure 3

| Menu | Order (separator = `|`) | Basis |
|---|---|---|
| Folder / item row | New ▸ \| Cut · Copy · Paste \| Show in reference graph \| Rename… · Delete \| Refresh | IntelliJ `ProjectViewPopupMenu` (New → clipboard → Find Usages → Rename/Delete → … → Reload from Disk) |
| Mount row | New ▸ \| Change folder… · Remove \| Rename… \| Refresh | VS Code root items in `2_workspace` right after `navigation` (New); Rename keeps its folder-row slot; Refresh = PRD E6 (a mount row refreshes that mount). No "Show in reference graph" — PRD OD6 names only item / folder rows |
| `engram` row | Hide built-in \| Copy | root group before clipboard (VS Code `2_workspace` < `5_cutcopypaste`) |
| Unusable (⚠) mount row | Change folder… · Remove | root group only |
| Tree header 「…」 | Add folder… \| Refresh \| ☑ Show built-in | VS Code Explorer view title order: New File (10) · New Folder (20) · Refresh (30); view toggles kept in their own group last — the "toggles last" part is 미확인 (inferred, no primary rule found) |
| Trash view row | Restore \| Delete permanently | Windows Recycle Bin item menu leads with Restore (from memory — 미확인); destructive last |
| Agent tree row | Presets… \| Show in reference graph \| Duplicate | Windows order: primary command → secondary → object commands; Duplicate treated as an object command (with Rename/Delete in the Windows list). Unchanged from PRD OD6 ("between Presets… and Duplicate") |
| Empty slot | New content ▸ Library ▸ 1–4 | single item |
| Graph node | Go to location | single item |

## Sources

1. **VS Code — Explorer context menu registration** · https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/fileActions.contribution.ts (read 2026-12-06, `main`)
   - `group: 'navigation'` — New File (order 4), New Folder (6), Open to the Side (10), Open With… (20).
   - `group: '2_workspace'` — `ADD_ROOT_FOLDER_COMMAND_ID` (order 10, `when: ExplorerRootContext …`), `REMOVE_ROOT_FOLDER_COMMAND_ID` (order 30).
   - `group: '3_compare'`; `group: '5_cutcopypaste'` — Cut (8), Copy (10), Paste (20); `'5b_importexport'`; `group: '6_copypath'` — Copy Path, Copy Relative Path; `group: '7_modification'` — Rename (10), Delete / Delete Permanently (20).
   - Rename is not offered on a root (`precondition` excludes root) — 미확인 line-level, not quoted.
2. **VS Code — menu group sort rule** · https://github.com/microsoft/vscode/blob/main/src/vs/platform/actions/common/menuService.ts — "// 'navigation' group comes first" … "// lexical sort for groups". So the Explorer order is navigation → 2_workspace → 3_compare → 4_search → 5_cutcopypaste → 5b_importexport → 6_copypath → 7_modification.
3. **VS Code — Find in Folder** · https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/search/browser/searchActionsFind.ts — `id: MenuId.ExplorerContext, group: '4_search', order: 10, when: ExplorerFolderContext`.
4. **VS Code — Reveal in File Explorer** · https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/electron-browser/fileActions.contribution.ts — `group: 'navigation', order: 20, command: revealInOsCommand` (show-in-another-place items sit in the top group in VS Code).
5. **VS Code — Refresh Explorer in the view title, not the item menu** · https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/views/explorerView.ts — `id: 'workbench.files.action.refreshFilesExplorer', title: "Refresh Explorer", menu: { id: MenuId.ViewTitle, group: 'navigation', order: 30 }`, after New File (10) and New Folder (20); Collapse Folders (40).
6. **IntelliJ Platform — Project view popup menu** · https://github.com/JetBrains/intellij-community/blob/master/platform/platform-impl/resources/idea/LangActions.xml
   - `<group id="ProjectViewPopupMenu">`: `WeighingNewGroup` (New ▸) · separator · `CutCopyPasteGroup` · `ProjectViewEditSource` · separator · `FindUsages` · `FindInPath` · `ReplaceInPath` · separator · `RenameElement` · `ProjectViewPopupMenuRefactoringGroup` · `$Delete` · separator · `ProjectViewPopupMenuModifyGroup` · separator · `SplitRevealGroup` (Open In ▸) · separator · `VersionControlsGroup` · `CacheRecovery` · `SynchronizeCurrentFile` (Reload from Disk) · … · `CompareTwoFiles` · … · `ProjectViewPopupMenuSettingsGroup`.
   - Note: IntelliJ puts "Open In ▸" (reveal in another view) below Rename/Delete, unlike VS Code; for a references view the closer IntelliJ analog is Find Usages (above Rename/Delete).
7. **Microsoft Windows UX guidelines — Menus** · https://learn.microsoft.com/en-us/windows/win32/uxguide/cmd-menus — "Present menu items using the following order: Primary (most frequently used) commands Open Run Play Print <separator> Secondary commands supported by the object <separator> Transfer commands Cut Copy Paste <separator> Object settings <separator> Object commands Delete Rename <separator> Properties". Also: "Within a menu, put the groups in their logical order." · "Remove rather than disable context menu items that don't apply to the current context." · "Avoid using submenus to keep context menus simple".

## Disagreements and gaps

- Find / reveal placement differs: VS Code puts Find in Folder (`4_search`) just before the clipboard group and Reveal in the top group; IntelliJ puts Find Usages right after the clipboard group and Open In ▸ below Rename/Delete; Windows puts secondary commands before transfer. All three keep it **above Rename · Delete** — that is the part applied. S25 follows IntelliJ (clipboard → references), the closest file-tree analog of a references view.
- Windows says remove inapplicable items; IntelliJ and PRD R43 disable them (built-in `engram` rows). Not changed here.
- Windows 11 / File Explorer item menu order and the Recycle Bin item menu were not read from a primary source — 미확인.
- JetBrains documentation page for the Project tool window menu not read; the order above is from the action XML (plugins add items, so a live IDE shows more).
