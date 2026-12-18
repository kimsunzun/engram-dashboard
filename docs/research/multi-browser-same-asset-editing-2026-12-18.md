# Multi-browser, same-asset editing: industry convention (2026-12-18)

Scope: how apps with several "browser" views of one asset collection handle editing the same asset from two browsers. Collected for the Engram Library slot decision (ADR-0521 currently "loose": independent drafts per library number, last save wins). The reveal/focus step itself is covered in docs/research/reopen-focus-existing-item-2026-12-17.md and is not repeated here.

Method note: no local clones of vscode/unity/godot exist under I:/Engram_Workspace/opensource (checked: cline, gotty, hcom, herdr, mosh, orca, paseo, reason-network, spacedrive, syncthing, t3code, tmux, ttyd, vibe-kanban, zellij). Sources are official docs plus raw GitHub source (VS Code, Godot, IntelliJ Community). Unreal source is not public without an Epic account, so Unreal claims rest on the official API reference only.

## Conclusion

1. **Editing is not inline in the browser pane in the Unreal-like apps; it happens in a separate editor per asset.** Unreal (Content Browser -> asset editor), Godot (FileSystem dock -> scene tab / Inspector), VS Code and JetBrains (Explorer / Project view -> editor tab), Blender (Asset Browser -> open the source .blend) all separate "browse" from "edit". The one exception is Unity, where the Inspector edits the project-window selection in place. Confidence: high (Unreal/VS Code/JetBrains/Godot), medium (Blender, via manual snippets).

2. **Opening an asset already open for editing never creates a second independent editor with its own unsaved state in the convention-setting apps. The result is either (a) focus the existing editor or (b) a second view over one shared in-memory model.** Unreal: (a). Godot scenes: (a). VS Code and JetBrains split views: (b). Unity multiple/locked Inspectors: effectively (b) (interpretation). Confidence: high for Unreal and VS Code; medium for Godot and JetBrains; medium-low for Unity (the doc states the windows, the sharing is inferred).

3. **Dirty state is per asset (document/package/object), not per view.** VS Code keeps exactly one TextFileEditorModel per URI and every editor that resolves the URI gets that instance; JetBrains has one Document per file with many Editors over it (API shape). I found no mainstream precedent for (c) independent per-view drafts with last-save-wins on the same asset. Confidence: high for VS Code, medium for JetBrains, low (absence of evidence) for "no precedent".

4. **The only conflict handling found is on-disk-change protection, which is the opposite of last-save-wins.** VS Code refuses to save a file changed on disk and offers Compare / overwrite / revert. This is the closest thing to a precedent, and it is a guard against (c)-style divergence, not an endorsement of it. Confidence: high (VS Code doc), others unverified.

5. **When an asset is open elsewhere, the browser shows nothing special.** The browsers (Unreal Content Browser, VS Code Explorer, Godot FileSystem) keep a plain list; "open" just focuses. Unity is the exception that shows an editable detail (Inspector) and lets you pin a second one (lock / Properties window). I found no documented "open elsewhere" badge or read-only preview state. Confidence: medium (absence of documentation).

6. **Fit for Engram:** the convention supports model (A) (Unreal, Godot) or (B) (VS Code, JetBrains) and does not support (C). (D) is Unreal's literal structure but conflicts with the current "select = show embedded editor" design. See "Mapping" below.

## Findings per app

### Unreal Engine (thorough; official API docs only, no engine source)

- Up to four Content Browsers can be open at once, used to filter differently or move assets between folders. Source: https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-in-unreal-engine . Fact. High.
- The page fetched does not describe double-click behavior; the double-click-opens-editor flow is shown by other docs (e.g. texture: double-click or right-click Edit opens the Texture Asset Editor, https://dev.epicgames.com/documentation/en-us/unreal-engine/texture-asset-editor-in-unreal-engine). Medium.
- Editing lives in per-asset editors opened through UAssetEditorSubsystem::OpenEditorForAsset(UObject*, ...): "Tries to open an editor for the specified asset", returns true if open, and "If the file is already open in an editor, it will not create another editor window but instead bring it to front." Source: https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Editor/UnrealEd/UAssetEditorSubsystem/OpenEditorForAsset . Fact. High. This is model (a).
- FindEditorForAsset(Asset, bFocusIfOpen): "Returns the primary editor if one is already open for the specified asset"; with bFocusIfOpen it is "brought to the foreground and focused if possible". Source: .../UAssetEditorSubsystem/FindEditorForAsset . High.
- The subsystem also lists CloseAllEditorsForAsset ("Close all active editors for the supplied asset and return the number ... closed") and CloseOtherEditors ("Close any editor which is not this one"), and FindEditorForAsset says "primary". Interpretation: the API tolerates more than one editor per asset (different editor types), but the standard open path is one. Source: https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Editor/UnrealEd/UAssetEditorSubsystem . Medium.
- Which Content Browser you opened from is irrelevant to the editor: the editor is keyed by asset, not by browser. Interpretation from the API above (no browser parameter). Medium.
- Per-asset dirty state (package dirty marker, Save All): not verified in this pass. Unverified.

### Unity

- The Inspector "shows the properties of the item you select in the Hierarchy window, Scene view, or Project window"; "You can open as many Inspector windows as you want". Source: https://docs.unity.com/en-us/engine/current/manual/unity-editor/editor-windows-views-reference/using-the-inspector/inspector-options . Fact. High. So editing is inline in the detail view of the selection (closest to Engram's embedded editor).
- Lock: "click the lock icon in the Inspector window ... locked to the selection"; a focused Inspector (Assets > Properties, Alt+P) "is dedicated to a single GameObject, component, or asset. It always displays the properties of the item you opened it for, even if you select something else". Source: https://docs.unity.com/en-us/engine/current/manual/unity-editor/editor-windows-views-reference/using-the-inspector/inspector-focused . High.
- Dirty tracking is per object: EditorUtility.SetDirty "Marks target object as dirty"; if part of a Scene, the Scene is dirtied. Source: https://docs.unity.com/en-us/engine/current/script-reference/unityeditor/editorutility/setdirty . High.
- Interpretation: two Inspectors on the same asset both edit the same live UnityEngine.Object, so edits mirror and there is one dirty state (model b). The docs fetched do not state this outright. Medium-low.

### VS Code (thorough)

- Splitting creates editor groups; Ctrl-drag copies a tab, so the same file can sit in two groups. Source: https://code.visualstudio.com/docs/getstarted/userinterface . Medium (implied).
- Source evidence for sharing: TextFileEditorModelManager keeps "private readonly mapResourceToModel = new ResourceMap<TextFileEditorModel>()", and doResolve reuses the model if "model = this.get(resource)" exists; any caller resolving the same URI gets the same instance. Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/services/textfile/common/textFileEditorModelManager.ts . Fact (code); editor-side sharing is interpretation. High. This is model (b): two views, one model, one dirty state.
- Dirty indicator is a dot on the tab; unsaved changes are backed up (Hot Exit). Source: https://code.visualstudio.com/docs/editing/codebasics . High.
- Save-conflict guard ("Preventing dirty writes"): VS Code errors when saving a file that changed on disk, offers Compare, and keeps the file dirty until you accept yours or revert. Source: https://code.visualstudio.com/docs/getstarted/tips-and-tricks . High. Counter-example to silent last-save-wins.
- Explorer is a pure browser; clicking a file opens (or reveals) its editor tab. The existing-tab reveal is covered in the prior research doc (not repeated).

### JetBrains (thorough, but official docs are thin)

- Split screen: split right/down, open file in the right split. Source: https://www.jetbrains.com/help/idea/using-code-editor.html . The page does not say whether splits share the document. Fact for the split, unverified for sharing.
- API shape: EditorFactory exposes editors(Document) = "the stream of all editors for the specified document", and createEditor(Document) creates an editor for a document. So many Editors over one Document is the platform's design. Source: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/editor-ui-api/src/com/intellij/openapi/editor/EditorFactory.java . Javadoc does not say it outright. Medium. Model (b).
- Documents are typically one per virtual file: https://plugins.jetbrains.com/docs/intellij/documents.html ("typically corresponding to the text contents of a virtual file"). Medium.
- Project view is a browser; editing is in editor tabs. High.

### Godot (lighter)

- Scenes: EditorNode::load_scene_or_resource checks is_scene_open(path) and, when the open scene exists, does not open another: with change-tab off it returns OK, otherwise open_scene switches. Source: https://raw.githubusercontent.com/godotengine/godot/master/editor/editor_node.cpp (lines ~1823 and ~5014, master as fetched). Fact (code). Medium: the tab-switch inside open_scene was not read. Model (a).
- The Inspector dock "lists all properties of an object, resource, or node" and can open and save file-based resources: https://docs.godotengine.org/en/stable/tutorials/editor/inspector_dock.html . Resources edited in the Inspector are single in-memory objects (interpretation). Medium-low.
- The FileSystem dock is a browser; the intro page does not describe double-click. Unverified.

### Blender (lighter)

- Asset Browser is read-oriented: linked assets are read-only, and editing an asset means opening its source .blend; asset metadata is editable only in the Current File library. Source: search summary of https://docs.blender.org/manual/en/latest/editors/asset_browser.html (direct fetch returned 403, so not read first-hand). Medium-low. Model (d)-like: browser separate from editing.

## Follow-up: inline-editor (master-detail) apps

Why: Engram edits inside the browser (list left, selected item's editor right, Save button, up to four such views, possibly in several windows). The Unreal/VS Code split above is not that shape. This section covers apps whose shape matches. Evidence is thinner than above: many of these are closed source, and several searches returned only forum/issue material. Items without a hard source are marked low or unverified.

### Conclusion (follow-up)

1. **The apps that match our shape mostly avoid the multi-view question by keeping one editing surface per window.** KeePassXC, Bitwarden desktop, Joplin, Insomnia and Bruno each have one list+editor surface per window or tab set. Our "several master-detail views at once" case is rare in this class. Confidence: medium (absence-based).
2. **Where the same item can be shown twice, the dominant pattern is one shared model, not independent drafts.** Bruno stores one draft per item (`item.draft`, no per-tab draft storage), so two tabs of one request share it. Postman's "Duplicate Tab" points at the same saved request, so edits show up in the original. Joplin keeps a per-window selected note, but note status is global, keyed by note ID. Confidence: high for Bruno (code), medium for Postman, medium for Joplin.
3. **Several apps open an existing tab instead of a second one.** Bruno's `addTab` finds a tab with the same uid and activates it; Postman reuses/replaces preview tabs and has an explicit "Open in New Tab" to force a second one. This is model (a) inside a tab strip. Confidence: high (Bruno code), medium (Postman, docs plus issues).
4. **The only mainstream case of true (c)-like divergence is guarded by a conflict check at save.** Postman: editing the same request in two tabs warns before save ("the tab alerts you to a conflict before you can save the changes"); you overwrite or save as a new request. This is last-save-wins made explicit and opt-in, not silent. Confidence: medium (current doc plus a 2018 community thread via search; not reproduced).
5. **Explicit edit mode with a draft (view -> Edit -> Save/Cancel) exists in password managers.** KeePassXC swaps a single `EditEntryWidget` page into the same QStackedWidget as the list (inline, not a dialog); `lock()` asks to discard if `isEditWidgetModified()`, and database reload is refused during an edit. Only one editor can be visible. Bitwarden desktop: edit then save, but the docs fetched are too thin to say more. Confidence: high (KeePassXC code), low (Bitwarden).
6. **Always-live editing (no draft) exists too.** Joplin autosaves every title/body change (`scheduleSaveNote`, with a `formNote`/`hasChanged` buffer flushed before note switch). Insomnia auto-saves edits (feature request reports this). Unity's Inspector applies edits to the live object, with no save button for the object itself (the dirty flag is on the object). Confidence: high (Joplin code), low-medium (Insomnia), medium (Unity).
7. **Two views of one item with a live shared model are where the apps converge; they then need no conflict UI.** Unity locked/focused Inspectors (docs: open "as many as you want", dedicated to one asset) edit the same live object. I found no documentation of any app giving each of two views an independent unsaved buffer for the same item and keeping both quietly. Confidence: medium; the Unity sharing is inferred.
8. **Blocked/read-only second view is also seen, through staleness rules.** Joplin issue #15884 expects a note trashed by sync to become read-only in a secondary window (reported as a bug that it stays editable). That is a "read-only when the underlying item is gone" rule, not a "second view" rule. Confidence: low-medium.
9. **Not verified, so not used:** Obsidian (core docs for tabs returned not-found; only forum opinion that mirrors are expected), Notion, Linear, Apple Notes, OneNote, Outlook, Thunderbird, DBeaver (only a gist and a forum answer suggest it reuses the editor and offers Window > Editor > Clone), Figma, Unreal Details panels (locking and multiple panels exist, no documented mirror/conflict semantics; the SDetailsSplitter is a C++ diff tool), Blender Properties (no source for multi-editor semantics). Confidence: unverified/low.

### Per-app findings

| App | Editor inline in list view? | Same item in two views | Edit mode / draft | Sources and confidence |
|---|---|---|---|---|
| Bruno | Request editor beside the collection tree, tabs for open items | (a) activate existing tab for same uid; if drafted in two places, one shared draft per item | Draft cloned lazily on first edit (`if (!item.draft) item.draft = cloneDeep(item)`); Save writes and clears the draft only if unchanged since | https://raw.githubusercontent.com/usebruno/bruno/main/packages/bruno-app/src/providers/ReduxStore/slices/tabs.js and .../collections/index.js . High (code, fetched; tab rendering not read) |
| Postman | Tabs beside sidebar; dot = unsaved | Preview tab replaced by next open; "Duplicate Tab" = same saved request, edits show up in the original; save-time conflict warning with overwrite / save-as-new | Draft with dot indicator, Save | https://learning.postman.com/docs/getting-started/basics/navigating-postman/ . Medium |
| KeePassXC | Yes: edit page replaces the main view inside one stacked widget | One editor visible at a time (single page reloaded for another entry); no multi-window concept in the file | Explicit edit mode, OK/Cancel; prompts to discard on lock | https://raw.githubusercontent.com/keepassxreboot/keepassxc/develop/src/gui/DatabaseWidget.cpp . High (code); the multi-window point is interpretation |
| Bitwarden desktop | Detail view with edit | Not documented | Edit then save; docs thin | https://bitwarden.com/help/managing-items/ . Low |
| Joplin | Yes: note list + editor; a note can open in a new window | Per-window selected note; autosave from each; note status global by note ID. Conflicts: sync conflict goes to a Conflicts notebook; I found no two-window same-note conflict report | Always-live autosave with a debounced buffer | https://raw.githubusercontent.com/laurent22/joplin/dev/packages/app-desktop/gui/NoteEditor/NoteEditor.tsx ; issues #15884, #16363. Medium |
| Insomnia | Request editor beside tree, tabs since 11.0 | Not documented | Auto-save (feature request describes it) | https://github.com/Kong/insomnia/discussions/6108 (thin), search summary. Low |
| Unity Inspector | Yes (edits project-window selection in place) | Lock icon or "focused Inspector" per asset; many allowed; live object shared (inferred) | Live edit; dirty flag on object; asset saved by Save Project | https://docs.unity.com/en-us/engine/current/manual/unity-editor/editor-windows-views-reference/using-the-inspector/inspector-focused . Medium |
| Unreal Details | Yes, in-panel | Up to several Details windows; lock icon per panel; no documented mirror semantics | Live edit on the asset/actor | Search summary of Epic docs/forum (forums.unrealengine.com/t/multiple-detail-windows/276045). Low |
| Obsidian, Notion, Linear, Apple Notes, OneNote, Outlook, Thunderbird, DBeaver, Figma, Blender Properties | - | - | - | No first-hand source; unverified |

Interpretation of the pattern: in this shape, the item (not the view) owns the unsaved state. Bruno is the cleanest code-level example because it has the same save semantics as ours (explicit Save, draft kept until saved).

## Mapping to Engram (interpretation)

Original mapping (Unreal/VS Code shape), kept for reference:

- (A) one editor per preset app-wide, focus existing. Convention: Unreal, Godot scenes, Bruno tab-per-uid.
- (B) several embedded editors sharing one draft per preset. Convention: VS Code, JetBrains, Bruno (one draft per item), Postman duplicate tab, Unity multiple Inspectors (inferred).
- (C) independent drafts per number, last save wins (ADR-0521 today). Convention: none found as a silent default; Postman allows it only behind a save-time conflict warning, and VS Code refuses to overwrite a changed-on-disk file.
- (D) Unreal-style split. Convention: Unreal, VS Code, JetBrains. Not our shape (we edit inside the browser), so it is a redesign, not a convention fix.

Update for our shape (inline editor in the browser view, explicit Save, up to four views):

- The closest precedent is Bruno plus KeePassXC. Bruno: explicit Save, a draft per item, an existing-uid tab is activated rather than duplicated. KeePassXC: explicit edit mode inside the browser surface, one editing page visible at a time, guard against reload or lock while modified.
- The master-detail apps do not give each view its own buffer. The item owns the draft (Bruno item.draft; Joplin note status keyed by note ID; Postman duplicate tab edits the same request). That points to (B) as the fit for several Library slots showing one preset: all views of the preset share the one draft per preset, so any view's Save writes that draft.
- (A) in our shape would mean the second Library showing the same preset gets a placeholder or a redirect. Bruno activates the existing tab, but a tab strip is one surface; in four peer views, a redirect fights "select = show". Possible variant: second view shows the shared draft read-only and offers "edit here" which focuses the first. Medium fit, no direct precedent found.
- (C) stays unprecedented as a silent default. If kept, use Postman's shape: a save-time check against the base version, with overwrite or save-as-new, not silent last-save-wins.
- The draft-per-library-number storage in the current design is the thing that differs from every example found; the examples key drafts by item.

Reading: for our shape, (B) shared draft per preset is the convention-aligned choice, (C) with a save-time conflict prompt is the cheapest compliant fallback, (A) and (D) are weaker fits.

## Open points

(Follow-up additions are numbered 8 onward.)

1. Whether the embedded detail pane counts as an "editor" (then A/B apply) or as a "preview" (then a read-only mirror plus an explicit open might do).
2. Unity's multi-Inspector sharing is inferred; verify with a quick editor test if Unity is used as the main precedent.
3. Unreal dirty-state granularity (package vs asset) and double-click docs were not confirmed in this pass.
4. JetBrains split/Document sharing is not stated in official prose; confirm via forum or source (Editor/Document wiring) if it matters.
5. Whether any app shows an "open elsewhere" badge in the browser: none found, but absence is not proof.
6. Blender page was read through a search summary only.
7. Under (B), what happens to the persisted per-number draft on restart (migrate to per-preset).
8. Obsidian, Notion, Linear, Apple Notes, Figma, Outlook, Thunderbird, DBeaver have no first-hand source here; a manual test of Obsidian popout and Notion two-tab behavior would settle the live-mirror claims.
9. Bruno tab rendering for two tabs of one item was not read (only the reducers); confirm there is no per-tab buffer in the editor components.
10. Postman's conflict warning was read from current docs plus a 2018 thread; reproduce to confirm wording and options.
