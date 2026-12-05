# Library tree — how a read-only built-in folder and a missing root are shown (light)

| Item | Value |
|---|---|
| Status | light — 2 collectors (source code, docs), main grounding of the VS Code claims in raw source · 2026-12-05 · feeds S25 PRD OD2 / OD3 (mount rows) |
| Question | Should the built-in read-only mount `engram` look like a normal folder with a "read-only" label (not grey / hatched)? Should a missing or unreadable mount be shown greyed with "(missing)"? |

## Conclusion
- **Read-only / built-in: no tool found greys it.** Two styles: normal look with only actions blocked (VS Code), or a small lock overlay on the normal icon (IntelliJ `ElementBase.FLAGS_LOCKED`, macOS Finder lock badge — Finder from community sources only). Shipped content is set apart as its own node, not by colour (IntelliJ "External Libraries", Unreal "Engine Content"). — 가능성 높음
- **Missing / unreadable root: kept in place and marked as a problem, not greyed.** VS Code: the root stays, a "!" letter, warning-yellow text `list.invalidItemForeground` (whose description is "for invalid items, for example an unresolved root in explorer"), tooltip "Unable to resolve workspace folder (…)"; clears by itself when the folder reads again. Visual Studio: "(unavailable)" after the name, with Reload (archived VS 2008/2010 docs). IntelliJ module settings: missing content root in red with remove. Eclipse: a warning overlay on a broken linked folder, with Edit (relocate) or delete link (files kept). — 확실 for VS Code (main re-read the source), 가능성 높음 for the rest
- **Grey means "de-emphasized / excluded" in VS Code** (`list.deemphasizedForeground`, used for excluded items in `explorerDecorationsProvider.ts`) — using grey for either state collides with that meaning. — 확실

## Main grounding (VS Code raw source, 2026-12-05)
- `src/vs/platform/theme/common/colors/listColors.ts`: `list.invalidItemForeground` "List/Tree foreground color for invalid items, for example an unresolved root in explorer." (#B89500); `list.deemphasizedForeground` "for items that are deemphasized." (#8C8C8C).
- `src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts`: tooltip "Unable to resolve workspace folder ({0})", letter '!', colour `listInvalidItemForeground`; symlink letter '⤷'; unknown '?'; excluded → `listDeemphasizedForeground`. No read-only branch.

## Implication for Engram (inference)
- `engram` mount: normal folder look + a small lock overlay or "read-only" label on the mount row; edit actions disabled in menus (copy allowed).
- Missing / unreadable mount: keep the row, warning colour + ⚠ badge + "(missing)" / "(unreadable)" label + tooltip with the reason, actions "Change folder…" / "Remove"; no children. Not grey.
- Grey stays for nothing in the library tree (or for a future "excluded/hidden" meaning).

## Gaps
- IntelliJ lock icon asset and project-tree look of a missing content root not confirmed; Unreal engine folder icon look not documented; Xcode, Obsidian, Windows Explorer not covered.

## Collector notes
### A — read-only / built-in
# Tree-state collection A: how file trees show READ-ONLY / BUILT-IN folders

Collected 2026-12-05. Collect-only; no recommendation beyond the summary at the end. Confidence levels: certain / likely / uncertain; "UNVERIFIED" = not confirmed from a primary source in this pass.

## Main finding

None of the tools checked greys out read-only or built-in items as their convention. Two patterns appear:
(1) the tree shows read-only items normally, with no visual mark, and the restriction is enforced by disabling actions (VS Code Explorer);
(2) a small corner overlay on the normal icon (IntelliJ lock layer on non-writable PSI elements; Eclipse overlays for linked/virtual resources; macOS Finder padlock badge for Locked files).
Built-in or shipped content gets its own node with its own icon and name (IntelliJ "External Libraries" + LIBRARY_ICON; Unreal "Engine Content" folder, hidden by default). It is not greyed.
Dimmed text exists in VS Code, but it marks EXCLUDED/ignored items, not read-only ones.

## VS Code

1. Explorer has no read-only decoration. CONFIRMED (the earlier check holds). Certain.
   Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts , function provideDecorations.
   The only cases it handles: root error, symbolic link, unknown type, excluded. The doc comment says: "Provides the explorer specific file decorations (symbolic link, unknown file type, excluded, unresolvable root)."
   - Unresolvable/missing workspace root (relevant to the "missing mount" state): `tooltip: localize('canNotResolve', "Unable to resolve workspace folder ({0})", ...), letter: '!', color: listInvalidItemForeground`. That is a red/invalid colour plus a "!" badge and a tooltip with the error. Certain.
   - Excluded items: `if (fileStat.isExcluded) { return { color: listDeemphasizedForeground } }`. Dim text means "excluded", not "read-only". Certain.
2. Read-only is enforced through behaviour in the Explorer: drag-and-drop refuses to move read-only items or drop into a read-only folder, but copying is allowed. Certain.
   Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerViewer.ts , class FileDragAndDrop:
   - `if (!isCopy && items.every((source) => source.isReadonly)) { return false; // Cannot move readonly items unless we copy }`
   - `if (target.isDirectory) { if (target.isReadonly) { return false; } }`
   - `// Do not allow moving readonly items  const movableSources = sources.filter(source => !source.isReadonly);`
3. The official release notes describe read-only mode only by what it blocks; they mention no visual mark in the Explorer. Certain (as to the text).
   Source: https://raw.githubusercontent.com/microsoft/vscode-docs/main/release-notes/v1_79.md , section "Readonly mode": "if a path is considered to be read-only, you cannot modify it from the Explorer (for example, delete it) and the text or notebook editor is read-only." The example use case is node_modules.
4. Lock icon on an editor tab for read-only editors: UNVERIFIED. The `Codicon.lock` uses found in editor.contribution.ts are for "Lock Group" (editor-group locking), which has nothing to do with read-only files (https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/browser/parts/editor/editor.contribution.ts , UNLOCK_GROUP_COMMAND_ID with icon Codicon.lock). The read-only UI in the tab and title was not checked to the end.
5. Git virtual docs / readonly FileSystemProvider UI: UNVERIFIED (GitHub search rate limit reached).

## JetBrains IntelliJ Platform

1. Non-writable PSI elements get a LOCKED flag, which adds an overlay layer to the normal icon. The base icon stays the same. Certain (mechanism).
   Source: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/core-impl/src/com/intellij/psi/impl/ElementBase.java
   - `public static final int FLAGS_LOCKED = 0x800;`
   - `boolean isLocked = BitUtil.isSet(flags, ICON_FLAG_READ_STATUS) && !element.isWritable();  int elementFlags = isLocked ? FLAGS_LOCKED : 0;`
2. The flag is drawn as a layered icon (base + flag layers + provider layers). Certain (mechanism).
   Source: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/ide-core-impl/src/com/intellij/ui/icons/CoreIconManager.kt , createLayeredIcon:
   `for (l in iconLayers) { if (BitUtil.isSet(flags, l.flagMask) && l.icon != null) { result.add(l.icon) } }` and `provider.getLayerIcon(instance, BitUtil.isSet(flags, ElementBase.FLAGS_LOCKED))`.
   That the registered layer for FLAGS_LOCKED is the small padlock (AllIcons.Nodes.Locked) is likely but UNVERIFIED in source: the registerIconLayer call site was not found before the rate limit.
3. The library/SDK container node "External Libraries" uses its own library icon and plain text. It is not greyed. Certain.
   Source: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/lang-impl/src/com/intellij/ide/projectView/impl/nodes/ExternalLibrariesNode.java , update():
   `presentation.setPresentableText(IdeBundle.message("node.projectview.external.libraries"));  presentation.setIcon(PlatformIcons.LIBRARY_ICON);`
   Whether files inside libraries show the lock overlay: UNVERIFIED.

## Eclipse

1. Special folder kinds are shown with lightweight corner overlays on the normal icon: linked resource BOTTOM_RIGHT, symlink TOP_RIGHT, virtual folder BOTTOM_RIGHT. Certain.
   Source: https://raw.githubusercontent.com/eclipse-platform/eclipse.platform.ui/master/bundles/org.eclipse.ui.ide/plugin.xml , extension point org.eclipse.ui.decorators: LinkedResourceDecorator (location="BOTTOM_RIGHT"), SymlinkDecorator (location="TOP_RIGHT"), VirtualResourceDecorator (location="BOTTOM_RIGHT").
   Source: https://raw.githubusercontent.com/eclipse-platform/eclipse.platform.ui/master/bundles/org.eclipse.ui.ide/src/org/eclipse/ui/internal/ide/VirtualResourceDecorator.java :
   `if (element instanceof IFolder && ((IResource) element).isVirtual()) { VIRTUAL_FOLDER.ifPresent(o -> decoration.addOverlay(o, IDecoration.BOTTOM_RIGHT)); }` with icon "icons/full/ovr16/virt_ovr.svg".
2. The org.eclipse.ui.ide decorators list has no read-only decorator. Likely: only the decorators shown in the plugin.xml excerpt were reviewed (Linked, Symlink, Virtual, ContentType, ResourceFilter).

## Unreal Engine (Content Browser)

1. Shipped engine content is its own top-level "Engine Content" folder, hidden by default behind a setting. Plugin content works the same way. Certain (as to the doc text).
   Source: https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-settings-in-unreal-engine , table rows: "Show Engine Content — If enabled, shows the Engine Content folder in the Sources panel. This folder contains a collection of Unreal Engine stock Assets..." and "Show Plugin Content — If enabled, plugin-specific content will display in the Content Browser."
2. The icon, colour or lock look of the engine folder, and whether it is read-only: UNVERIFIED (engine source is not public on GitHub without an account link; the docs say nothing on this).

## macOS Finder

1. Files with "Locked" ticked in Get Info show a small padlock badge on their icon. Likely: only secondary sources were found, no support.apple.com page.
   Sources: https://discussions.apple.com/thread/251127210 ("The lock symbol is for files that have the 'Locked' box checked in Get Info"); https://www.macworld.com/article/231333/ (the Locked option "modifies the item's Finder icon"). The same Apple Community thread reports the badge may show only at small icon sizes (uncertain).

## Windows Explorer

1. A badge or overlay for the read-only attribute: UNVERIFIED (not checked this pass). From memory and unverified: Explorer has no read-only overlay; the attribute shows only in Properties or the Attributes column.

## Xcode / Visual Studio (SDK, framework or dependency nodes)

UNVERIFIED. Not reached within the fetch budget.

## Relevance to the two states asked about

- Built-in read-only mount: no surveyed tool greys out read-only content. The precedents are a normal look plus disabled actions (VS Code), or a normal look plus a small corner lock overlay (IntelliJ, Finder). Built-in or shipped content gets a distinct node identity (IntelliJ External Libraries icon; Unreal Engine Content folder).
- Missing or unreadable mount: VS Code's unresolvable workspace root uses the invalid (error) foreground colour, a "!" letter badge and a tooltip with the error message (explorerDecorationsProvider.ts, canNotResolve). The node stays in the tree. It is not removed and not greyed.
- Greyed or dimmed text in VS Code means "excluded/ignored" (listDeemphasizedForeground). Using grey for read-only would clash with that meaning there.


### B — missing root
# Question B — how file trees show a top-level root whose folder is MISSING or UNREADABLE

Collected 2026-12-05. Collect-only; no recommendation beyond the pattern summary.
Confidence scale: 확실 (quoted from primary source) / 가능성 높음 / 불확실. 미확인 = not checked or not found.

## Main conclusion

In every primary source found, the missing or unreadable root **stays in the tree where it is** (it is never hidden). It is marked as an
**error/warning state**: warning-colored text, a "!" letter badge, a warning overlay icon, red text, or a "(unavailable)" text suffix.
It also carries an **error tooltip or message**. None of the sources uses plain grey/disabled text for "missing", so grey is not the
convention for this state in what was found. The actions offered are **remove the root** (JetBrains: an X button that removes the content root;
Eclipse: delete the link) or **re-point / reload it** (Eclipse: Edit... the link target; Visual Studio: Reload Project or edit the project file).
The VS Code decoration code offers no special relocate action; the root keeps showing with no children.

## 1. VS Code — multi-root workspace folder that cannot be resolved

- **Decoration: letter "!" + invalid-item color + tooltip.** 확실
  Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts — `provideDecorations`
  ```ts
  if (fileStat.isRoot && fileStat.error) {
      return {
          tooltip: localize('canNotResolve', "Unable to resolve workspace folder ({0})", toErrorMessage(fileStat.error)),
          letter: '!',
          color: listInvalidItemForeground,
      };
  }
  ```
  (Same function, for comparison: a symlink gets the arrow letter U+2937 with tooltip "Symbolic Link"; an unknown type gets '?' with "Unknown File Type".)
- **The color is a warning amber, not grey and not red (except in high-contrast light).** 확실
  Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/platform/theme/common/colors/listColors.ts — `listInvalidItemForeground`
  ```ts
  export const listInvalidItemForeground = registerColor('list.invalidItemForeground',
      { dark: '#B89500', light: '#B89500', hcDark: '#B89500', hcLight: '#B5200D' },
      nls.localize('invalidItemForeground', 'List/Tree foreground color for invalid items, for example an unresolved root in explorer.'));
  ```
  Note: the theme token's own description names "an unresolved root in explorer" as its use, so it is a color set aside for exactly this state.
- **The root stays visible and shows no children. Roots get no toast, because the decoration is the notice.** 확실
  Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerViewer.ts — `ExplorerDataSource.getChildren`
  ```ts
  if (element instanceof ExplorerItem && element.isRoot) {
      if (this.contextService.getWorkbenchState() === WorkbenchState.FOLDER) {
          // Single folder create a dummy explorer item to show error
          const placeholder = new ExplorerItem(element.resource, ...);
          placeholder.error = e;
          return [placeholder];
      } else {
          explorerRootErrorEmitter.fire(element.resource);
      }
  } else {
      // Do not show error for roots since we already use an explorer decoration to notify user
      this.notificationService.error(e);
  }
  return []; // we could not resolve any children because of an error
  ```
  The decoration clears itself when the folder resolves again ("Clear previous error decoration on root folder", same function). 확실
- **Action offered:** the decoration path has no relocate or remove action. The generic "Remove Folder from Workspace" context command
  exists for any root, but I did not fetch it in this pass. 미확인 (whether it is offered specifically for broken roots).

## 2. Visual Studio — Solution Explorer "(unavailable)"

- **An unloaded project stays in the tree with the text suffix "(unavailable)"; the actions are Reload Project and Edit project file.** 확실 (for an unloaded project)
  Source: https://learn.microsoft.com/en-gb/previous-versions/visualstudio/visual-studio-2008/ms171487(v=vs.90) — "How to: Edit Project Files"
  > "In Solution Explorer, right-click the project and click Unload Project. The project is marked (unavailable)."
  > "In Solution Explorer, right-click the unavailable project and click Reload Project."
  Source: https://learn.microsoft.com/en-us/previous-versions/visualstudio/visual-studio-2010/kz8aa2es(v=vs.100) — "How to: Unload the Projects in a Solution Folder"
  > "The projects are now marked (unavailable)." ... "When you unload the projects in a Solution Folder, the Solution Folder remains visible in Solution Explorer."
- These are archived docs (VS 2008/2010). I found no primary source for the wording modern VS uses ("(unloaded)", "(load failed)", "(not found)") for a
  project whose file is missing on disk. 미확인. (A web-search summary also said Microsoft's own docs have little on "(load failed)".)

## 3. JetBrains IntelliJ — missing content root (Project Structure > Modules > Sources)

- **A missing content root's header is painted red; an X button removes it.** 확실
  Source: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/lang-impl/src/com/intellij/openapi/roots/ui/configuration/ContentRootPanel.java — `createHeader`
  ```java
  final JLabel headerLabel = new JLabel(toDisplayPath(getContentEntry().getUrl()));
  ...
  if (getContentEntry().getFile() == null) {
    headerLabel.setForeground(JBColor.RED);
  }
  final IconActionComponent deleteIconComponent = new IconActionComponent(AllIcons.Actions.Close, AllIcons.Actions.CloseHovered,
      ProjectBundle.message("module.paths.remove.content.tooltip"), () -> myCallback.deleteContentEntry());
  ```
- **A missing source folder inside a content root gets a red path label instead of a hyperlink.** 확실
  Same file — `createFolderComponent`: the branch for an existing folder makes a clickable hyperlink; the else branch does
  `pathLabel.setForeground(JBColor.RED);`
- Scope caveat: this is the module settings dialog, not the Project tool window tree. How the Project view tree itself
  shows a module whose content root is gone was not found. 미확인.

## 4. Eclipse — broken linked resource

- **A linked resource whose target does not exist gets a warning overlay icon (linkwarn) instead of the normal link overlay.** 확실
  Source: https://raw.githubusercontent.com/eclipse-platform/eclipse.platform.ui/master/bundles/org.eclipse.ui.ide/src/org/eclipse/ui/internal/ide/LinkedResourceDecorator.java — `decorate`
  ```java
  LINK_WARNING = ResourceLocator.imageDescriptorFromBundle(IDEWorkbenchPlugin.IDE_WORKBENCH, "$nl$/icons/full/ovr16/linkwarn_ovr.svg");
  ...
  if (resource.isLinked() && !resource.isVirtual()) {
      ...
      if (fileInfo != null && fileInfo.exists()) {
          LINK.ifPresent(decoration::addOverlay);
      } else {
          LINK_WARNING.ifPresent(decoration::addOverlay);
      }
  }
  ```
  The element stays in the tree with its normal label; only the overlay changes.
- **Actions: re-point the link target (Edit...) or delete the link (deleting a link does not touch the files on disk).** 확실
  Source: https://help.eclipse.org/latest/topic/org.eclipse.platform.doc.user/concepts/concepts-13.htm — "Linked Resources"
  > "The linked resource target path can be changed by selecting the Edit... button in the File > Properties > Resource property page of the linked resource."
  > "Deleting a linked resource will not cause the corresponding resource in the file system to be deleted."
- How Eclipse decorates a closed project: not fetched. 미확인.

## 5. Xcode (missing file reference shown red), Obsidian, other apps with mounted folders

- Xcode: missing file references are commonly said to show in red text, but no Apple primary source was fetched. 미확인.
- Obsidian: closed source; no official doc found in this pass on how the tree shows a missing vault folder. 미확인.

## Pattern table

| Product | Root kept in tree? | Visual signal | Text | Action |
|---|---|---|---|---|
| VS Code (multi-root) | yes, no children | amber `list.invalidItemForeground` + "!" badge | tooltip "Unable to resolve workspace folder (err)" | none specific (auto-clears) |
| Visual Studio | yes | text suffix | "(unavailable)" | Reload Project, Edit project file |
| IntelliJ (settings dialog) | yes | red header/path | — | X = remove content root |
| Eclipse linked resource | yes | warning overlay icon | — | Edit... target, delete link |

## Relevance note for the built-in read-only mount (Question A context)

None of these sources uses grey for "missing". So grey/disabled could mean something else (for example read-only) without
clashing with how the missing state is shown. This file did not research read-only conventions, though. 미확인 for read-only.

## Fetch log (13)
VS Code explorerDecorationsProvider.ts, explorerModel.ts, explorerViewer.ts, listColors.ts; Eclipse LinkedResourceDecorator.java,
concepts-13.htm, ref-icons.htm (a frame page with no useful content); IntelliJ ContentRootPanel.java; MS Learn ms171487, kz8aa2es;
1 web search; 4 GitHub code searches (2 hit the rate limit, 1 failed with a query parse error).


## Addendum (2026-12-05) — text label next to an unavailable root
Conclusion: a short text suffix next to the root name is a real convention in IDE solution/project trees — Visual Studio ("The project node caption has the suffix "(unavailable)"" — Microsoft Learn `_VSProjectUnloadStatus`), JetBrains Rider (unloaded projects "displayed in gray with their state displayed next to them"); VS Code uses no text (letter '!' + colour + tooltip); Eclipse icon only. Not universal; Windows Explorer, IntelliJ, Finder, Obsidian 미확인.

### Collector notes
# Root-unavailable label convention in tree views — light collection

Date: 2026-12-06. Fetches used: 9 (plus 8 web searches). Everything below is either quoted from the page read, or marked **미확인** (not read in the original).

## Conclusion first

A short **text suffix next to the root name** is a real, documented convention, but it is concentrated in **IDE solution/project trees** (Visual Studio, JetBrains Rider). Lighter-weight file explorers (VS Code multi-root) use **badge letter + colour + tooltip only, no text suffix**. Eclipse uses an icon only. No source read here shows a file-manager tree (Windows Explorer nav pane, Finder sidebar) appending a text suffix to the name; Windows shows the state as a separate *text field* (Type/status), not as a suffix — and only as a quoted message in an old KB.

Confidence: VS and VS Code findings = 확실 (primary source quoted). Rider "state next to name" = 확실 that text is shown, exact wording 미확인. Rest = 미확인 or weak.

## Findings by app

| App | Unavailable root shown as | Text next to name? | Source status |
|---|---|---|---|
| Visual Studio Solution Explorer | caption suffix "(unavailable)" / "(pending)"; child node message | **Yes** | 확실 (SDK doc) |
| JetBrains Rider Solution Explorer | gray + state displayed next to name | **Yes** (wording 미확인) | 확실 (help doc) |
| VS Code Explorer (multi-root, unresolved folder) | letter "!" + invalid-item colour + tooltip | **No** | 확실 (source) |
| Eclipse Project Explorer (closed project) | distinct icon | No (icon only) | 확실 for icon; no suffix in doc |
| Windows Explorer mapped drive | "Disconnected Network Drive" message | Separate field, not suffix | weak / 미확인 detail |
| Xcode Project navigator (missing file) | red name | No (colour only) | user forum only; Apple doc 미확인 |
| IntelliJ IDEA missing content root | — | 미확인 | not found in budget |
| macOS Finder sidebar unmounted server | — | 미확인 | not fetched |
| Obsidian | — | 미확인 | not fetched |

### 1. Visual Studio — text suffix "(unavailable)" (확실)

Source: _VSProjectUnloadStatus Enum, Microsoft Learn (VS SDK 2015–2022, updated 2024-05-06)
https://learn.microsoft.com/en-us/dotnet/api/microsoft.visualstudio.shell.interop._vsprojectunloadstatus?view=visualstudiosdk-2022

> "UNLOADSTATUS_UnloadedByUser | 0 | The user unloaded the project. The project node caption has the suffix "(unavailable)"."
> "UNLOADSTATUS_LoadPendingIfNeeded | 1 | ... The project node caption has the suffix "(pending)"."
> "UNLOADSTATUS_StorageNotAvailable | 3 | The project was unloaded because project storage is not available. The project node caption has the suffix "(unavailable)". The item node caption is set to "The project file or web cannot be found.""
> "UNLOADSTATUS_UpgradeFailed | 4 | ... The project node caption has the suffix "(unavailable)". The item node caption is set to "The project has not been converted.""

Notes:
- Pattern: short suffix on the node itself + the *reason* as a child item caption (not only a tooltip).
- Current VS UI may display "(unloaded)" rather than "(unavailable)" for user-unloaded projects; that wording is **미확인** (not in any page read). "(load failed)" was not found in any primary source read — **미확인**.
- User-facing docs (filtered-solutions, updated 2026-04-29) only talk about "unloaded projects" and a Show/Hide Unloaded Projects toggle; they don't quote the suffix:
  https://learn.microsoft.com/en-us/visualstudio/ide/filtered-solutions?view=visualstudio
  > "Right-click on your solution and select **Show Unloaded Projects** or **Hide Unloaded Projects**."
  > "If new projects are added to the original solution after you create the solution filter file, they appear as unloaded projects in **Solution Explorer**."

### 2. JetBrains Rider — gray + state text next to name (확실; exact words 미확인)

Source: https://www.jetbrains.com/help/rider/Solution_filters.html
> "Filtered and unloaded projects will be displayed in gray with their state displayed next to them."

Exact state strings ("unloaded", "not loaded", "load failed") are not in the pages read — **미확인**. https://www.jetbrains.com/help/rider/Extending_Your_Solution.html covers unload/load commands only, no display wording.

### 3. VS Code — "!" badge + colour + tooltip, no text suffix (확실)

Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts

```ts
export function provideDecorations(fileStat: ExplorerItem): IDecorationData | undefined {
	if (fileStat.isRoot && fileStat.error) {
		return {
			tooltip: localize('canNotResolve', "Unable to resolve workspace folder ({0})", toErrorMessage(fileStat.error)),
			letter: '!',
			color: listInvalidItemForeground,
		};
	}
```

The provider returns only tooltip/letter/color; nothing in this file changes the label text. (Whether some other code path appends text to an errored root label: not seen in this file; considered unlikely but strictly **미확인** elsewhere in the codebase.)

### 4. Eclipse — closed project = icon only (확실 for doc)

Source: https://help.eclipse.org/latest/topic/org.eclipse.platform.doc.user/reference/ref-65.htm
> "| ![Closed Project icon](../images/cprj_obj.svg) | Project (closed) |"

"Project (closed)" is the icon-legend description in the doc, not shown as a label suffix (as far as the doc says). Broken linked-resource decorators were not on this page — **미확인**.

### 5. Windows Explorer — disconnected mapped drive (weak)

Source (old KB 932463, page updated 2026-02-19 but describes XP/2003): https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/mapped-network-drive-disconnected
> "you receive the following message for a mapped network drive in Windows Explorer: > Disconnected Network Drive"

Red X overlay and the exact column ("Type"/"Status") where the text appears are **미확인** in a primary source (only community Q&A titles seen). The drive name itself is not documented as getting a suffix.

### 6. Xcode — red file name (user report only)

Source: https://developer.apple.com/forums/thread/679224 (user posts, no Apple engineer)
> "It always shows up in red with no other files in the project navigator when I open Xcode."

That red means "file not found at its referenced path" is not stated by Apple in anything read — **미확인** (widely believed).

### 7. Not covered (미확인)
- IntelliJ IDEA missing module / content root display in Project tool window.
- macOS Finder sidebar for an unmounted server.
- Obsidian vault/folder missing.

## Takeaway for a library tree

- Precedent for "name (missing)"-style suffix: Visual Studio (documented, "(unavailable)"/"(pending)") and Rider ("state displayed next to them"). Both pair the suffix with de-emphasis (gray) and, in VS, a reason line as a child node.
- Precedent for icon/colour + tooltip only: VS Code ("!" + error colour + tooltip with reason), Xcode (red), Eclipse (icon).
- So a short text label next to the root name is a legitimate convention for *project/root-level* nodes in IDE-style trees; it's not universal. Putting the reason in a tooltip (VS Code) or child line (VS) is the common complement.

