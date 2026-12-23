# Unreal Engine "Use Selected Asset from Content Browser" button: behavior research (2026-12-20)

Scope: quick web-only research. The EpicGames source repo is private, so code claims rest on API docs, forum threads and one third-party copy of old (UE 4.11) source. Certainty labels: confirmed / likely / unknown.

## Conclusions

### Q1. Which selection is used when several Content Browsers are open?
- **Likely: a single "primary" content browser's selection, not the union and not the focused window.**
  - API docs: `IContentBrowserSingleton::GetSelectedAssets` returns assets "selected in the primary content browser". A separate `GetAllSelectedAssets` covers all browsers. [1]
  - `SetPrimaryContentBrowser(FName)`, `HasPrimaryContentBrowser()` and `FocusPrimaryContentBrowser()` exist. Eligibility is the `bCanSetAsPrimaryBrowser` config flag. [1][2]
- **Unknown: how the primary browser is chosen automatically** (last focused or last interacted). No public doc says so. Only `ContentBrowserSingleton.cpp` would settle it (private repo). The "last focused" idea is plausible but unverified.
- **Unknown: whether the Details button reads the primary browser's selection through this API.** The only visible implementation (UE 4.11 copy [3]) does not call it. `SPropertyEditorAsset::OnUse` first broadcasts `FEditorDelegates::LoadSelectedAssetsIfNeeded`. It then takes `GEditor->GetSelectedObjects()->GetTop(ObjectClass)`, or `GetSelectedActors()` for actor classes. So in 4.11 it used the editor-global selection (confirmed for that old version only). `GEditor->GetSelectedObjects()` is documented as the selected non-actor objects. Current UE5 may differ.
- The Content Browser doc says only "up to four instances" and says nothing about primary or last used. [4]

### Q2. When the selection does not fit (wrong class, nothing selected, multiple selected)
- **Confirmed (forum reports): no visible reason is given.** The button stays clickable and does nothing.
  - "If the selected widget in the content browser doesn't implement either interface then the button will not do anything." The thread does not describe a disabled state. [5]
  - Another thread reports "does nothing 90% of the time"; no disabled state and no error message mentioned. [6]
- **Likely: no per-selection pre-disable.** The button wiring is `MakeUseSelectedButton(FSimpleDelegate::CreateSP(this, &SPropertyEditorAsset::OnUse), FText(), IsEnabledAttribute)` [3]. The tooltip argument is an empty `FText`, and `IsEnabledAttribute` is the property's own editability (read-only or not), not the selection's compatibility. This is from the 4.11 copy and is plausible but not verified for UE5.
- **Confirmed: validation happens after the click, and it can be wrong.** `FPropertyHandleObject::SetObjectValueFromSelection` (`PropertyHandleImpl.cpp`) checks `MustImplement` metadata. It read the base class's metadata, so a wrong-interface asset was accepted (issue UE-359502, called an "editor-side validation inconsistency"). [5]
- **Unknown: multi-selection.** The 4.11 code uses `GetTop(ObjectClass)`, so it takes one matching object, but this is unconfirmed for UE5.

### Q3. Is a selection from a browser belonging to the same editor or panel ignored?
- **Likely no such rule.** Nothing found in the API docs, forums or the 4.11 code. The 4.11 code reads the global editor selection. There is no per-panel or per-owner exclusion, and nothing about asset editors with embedded browsers. Absence of evidence only; the current source is unreadable here, so this is not confirmed. The user's suspicion is consistent with all findings.

### Q4. Analogues
Not researched. Skipped as optional and not cheap.

### Design implication (our decisions)
- (a) Unreal's precedent is "clickable, silent no-op, validate after the click", with a known flaw (wrong-class accepted, silent failure, forum complaints that it "does nothing"). It is a weak precedent for pre-disabling and a cautionary example for silent failure. If we handle it afterwards, show feedback; if we pre-disable, give a reason tooltip. Unreal does neither.
- (b) No precedent found for excluding the panel's own selection (likely none exists).

## Sources
1. https://dev.epicgames.com/documentation/unreal-engine/API/Editor/ContentBrowser/IContentBrowserSingleton (GetSelectedAssets, GetAllSelectedAssets, SetPrimaryContentBrowser, HasPrimaryContentBrowser, FocusPrimaryContentBrowser)
2. https://dev.epicgames.com/documentation/unreal-engine/API/Editor/ContentBrowser/FContentBrowserConfig (bCanSetAsPrimaryBrowser; seen in search summary only, page not fetched)
3. Third-party copy of UE 4.11 `SPropertyEditorAsset.cpp` (`OnUse`, `MakeUseSelectedButton` call) via cpp.hotexamples.com (project JustDo1989/UnrealEngine4.11-HairWorks). Seen in a search summary; the direct page fetch failed (DNS), so not re-verified. Treat as unverified for UE5.
4. https://dev.epicgames.com/documentation/unreal-engine/content-browser-in-unreal-engine (up to four instances)
5. https://forums.unrealengine.com/t/use-selected-asset-from-content-browser-allows-wbp-with-incorrect-interface-to-be-selected-in-ulistview/2699230 (UE-359502; issues.unrealengine.com returned 403)
6. https://forums.unrealengine.com/t/use-selected-asset-from-content-browser-doesnt-work-anymore/537973 (UE 5.5 report)

## Other tools (follow-up)

Question: how do tools pick the source of a "use the selection from another panel" action, and do they disable it in advance? Same limits as above: public web only, no engine source. Many items are therefore "unknown". Several fetches returned 403 (Blender manual, devtalk); those claims come from search summaries and are marked.

### Per tool

| Tool | Selection model | Source when several panels exist | Button behavior on a non-fitting selection |
|---|---|---|---|
| Unity | **Confirmed (docs):** one editor-wide selection. `Selection` is a static class; `activeObject` returns "the actual object selection"; `selectionChanged` fires when the active/selected item changes [7]. | One global selection, so "most recent change wins" is automatic. Whether Hierarchy and Project share it is likely (search summary [8]), not stated in the docs. | Unknown. No Unity "use selected" button was found. Object fields use drag-and-drop or a picker, not a selection arrow. |
| Godot | **Confirmed (docs):** `EditorSelection` "manages the SceneTree selection" only [9]. The FileSystem dock's selection is separate: `EditorInterface.get_selected_paths()` [10]. So it is per-dock, not global. | A reader must name the dock (scene tree or FileSystem). No "most recent" or primary rule exists. | Inspector resource field "Quick Load" opens a type-filtered QuickOpen dialog. The PR gives no enable/disable condition; both Load and Quick Load were "always handy" [11]. It is not a use-selection button; the type filter is applied in the dialog, not by greying a control. |
| Blender | **Likely (search summary of devtalk [12], page itself 403):** selection is per Outliner area. `context.selected_ids` (2.92) is read from a specific area; two Outliners can hold different selections, and a new one starts empty. Objects have a global select state, but Outliner selection is per area. | The action is run with an explicit area context; there is no shared "most recent" rule. | Unknown. The ID-field eyedropper was not retrievable (manual 403). Operators generally use poll functions, which grey the control when the poll fails; this is general Blender behavior I did not source. |
| Maya | **Confirmed (docs):** one scene selection list. Connection Editor "Reload Left/Right" loads "a node, object, or shader" that you have selected [13]. | The global scene selection, always. Relationship Editor offers "Auto Load Selection" (follow the scene selection automatically) and manual "Load List from Selection" [14]. | Docs for both editors say nothing about disabled states or errors, so unknown. The manual-load button is an explicit action on the global selection. |
| Houdini | Unknown. | The node chooser button opens a dialog with an op filter (e.g. "Bone Only"), so the user picks inside a filtered dialog [15]. No "use current selection" button was found in the docs. | Filtering instead of disabling: non-fitting nodes are simply not offered. |
| Unreal (settled?) | **Likely:** primary content browser concept [1]. | **Still unknown** how primary is chosen; searches for the source (`ContentBrowserSingleton.cpp`) found nothing public. | Clickable, silent no-op (see above). |
| 3ds Max, JetBrains, VS Code | Not found / no real equivalent surfaced; not pursued. | | |

### Overall conclusion
(a) **Choosing the source.** The convention in the tools with sources (Unity, Maya) is **one global selection**. The action reads that single list, so "the most recent selection change wins" is automatic and no own-panel exclusion is needed. Tools with per-panel selections (Godot docks, Blender Outliners) have no "last changed" rule; the caller names the panel. Unreal uses an explicit "primary" designation, with the pick rule unknown. **No precedent found for "last focused panel excluding the editor's own panel".** Your proposal (panel whose selection changed most recently) matches what a global selection gives, but I found no tool that implements it across per-panel selections.

(b) **Disabling in advance vs failing afterwards.** Where documented, the precedent is **not** pre-disabled with a reason. Unreal clicks and silently no-ops [5][6]; Godot and Houdini filter inside a chooser dialog; Maya's load buttons are plain explicit actions and the docs describe no error or disabled state. I found **no tool in this sample that greys the use-selection button with a reason tooltip**. Greying with a reason is therefore our own design choice, not an observed convention. The observed lesson is negative: silent failure draws complaints [6].

Certainty: the Unity single-selection claim is confirmed from docs. The Maya Reload and Godot EditorSelection claims are confirmed from docs. The Blender, Houdini and Unreal-primary claims are likely or unknown. The "no tool greys with a reason" statement reflects only the tools I could read, with several pages blocked.

### Additional sources
7. https://docs.unity.com/en-us/engine/current/script-reference/unityeditor/selection (static `Selection`, `activeObject`, `selectionChanged`)
8. Search summary of Unity forum threads (https://discussions.unity.com/t/keeping-an-object-selected-in-the-hierarchy-help/519673), not verified
9. https://docs.godotengine.org/en/stable/classes/class_editorselection.html
10. https://docs.godotengine.org/en/stable/classes/class_editorinterface.html (`get_selected_paths`, `get_selection`)
11. https://github.com/godotengine/godot/pull/37228 (Inspector Quick Load)
12. https://devtalk.blender.org/t/how-can-i-get-the-collection-that-is-selected-in-the-outliner-in-python/16572 (403 on fetch; search summary only)
13. https://help.autodesk.com/cloudhelp/2022/ENU/Maya-Basics/files/GUID-2622D368-1DD5-45BA-9560-93626A5751FD.htm (Connection Editor, Reload Left/Right)
14. https://download.autodesk.com/us/maya/2011help/files/Basics_Windows_and_Editors_Relationship_Editor.htm (Auto Load Selection, Load List from Selection)
15. https://www.sidefx.com/docs/houdini/hom/hou/qt/NodeChooserButton.html (search summary only)

## Lock / pin convention (follow-up 2)

Public web only. Several official pages returned 403 (Unreal Details docs, Blender manual), so those claims come from search summaries and are marked. Anything I know only from memory is marked unverified.

### Unity Inspector lock
- **Location, icon, behavior: confirmed (manual).** A padlock at the top right of the Inspector; clicking it, or tab menu > Lock, keeps the Inspector on the current item while other items are selected [16][17]. The Unity 6 docs say the lock icon "changes to show that the Inspector is now locked to the selection" (an unlocked and a locked icon state) [17].
- **Multiple Inspectors, per-window lock: confirmed.** Tab menu > Add Tab > Inspector. Lock one, leave the other following the selection [16][17].
- **Locked target deleted, unlock behavior, whole-window tint: unknown.** Neither manual page states them. (From memory, unlocking jumps to the current selection and a deleted target leaves an empty Inspector; unverified.)
- **Shortcut: likely none documented by default; one can be bound.** Edit > Shortcuts has a "Toggle Inspector Lock" entry; community packages bind Ctrl+L or Alt+Q [18]. Treat the binding as a search-summary claim.
- **Drag/assign into a locked Inspector: confirmed as the intended workflow.** Unity's own wording is "keep one item in the Inspector while you work with other items" [17]; a forum answer says the lock makes dragging things into the Inspector easier [19, search summary].

### Unreal Details panel lock
- **Behavior: confirmed (docs, via search summary).** The lock "locks the Details panel so the Actor whose properties are being viewed in the panel does not change based on Actor selection" [20]. Up to four Details panels can be open [20].
- **Icon location: unknown / sources conflict.** One source says top right, one says beside the actor's name (and that it can be pushed off-screen when the panel is narrow), one says upper left [20][21]. Check the editor itself.
- **Unlock, deleted target: unknown.** A forum report says two Details panels, one locked, flicker when the Outliner selection changes (unconfirmed by Epic) [22].
- **"Use Selected" with a locked panel: unknown.** The button reads the Content Browser selection, which has nothing to do with the Details lock, so a locked Details panel presumably still works with it. No source states this.

### Other pin/lock-to-current-item editors
- **Blender Properties editor "Toggle Pin ID": confirmed (manual via search summary).** A pin icon in the editor header; on, the editor stays on the data-block it shows even when the selection changes; off, it returns to following the active item [23]. Older manuals put the pin on the left (2.79) or right (2.81, 2.91) of the header. The pin does not appear on the "Active Tool and Workspace Settings" tab [23, community thread]. What it pins: the ID (data-block), not a selection.
- **Godot: confirmed that no built-in Inspector lock exists in a release I could verify.** There is an open proposal (godot-proposals #13684, "lock" or "pin") and an open PR (godot #109060) [24][25]. PR design: toggle at the bottom of the Inspector, green when locked and white when unlocked (a maintainer suggested standard lock/unlock icons); edits keep applying to the locked node; the locked node being deleted auto-unlocks and clears the reference; unlocking switches the Inspector back to the current selection; no hotkey yet; the maintainer questioned the bottom placement [25]. The proposal's use case matches ours (drag nodes into a parent's array while the Inspector would otherwise change) and discusses whether pinning should be disabled for non-scene resources, tinting a tab as a cue, and calling it "Pin" rather than "Lock" [24]. These are proposals, not shipped behavior.
- **Visual Studio Properties window: no lock/pin found.** Only unrelated features (WinForms "Locked" control property, debugger "pin member") appeared [26].
- **VS Code pinned tabs: confirmed (release notes).** Pin via context menu or `workbench.action.pinEditor`; pinned tabs sort first, shrink to an icon, and survive "Close Others" and the editor limit [27]. **JetBrains "Pin Tab": confirmed (Rider docs).** Pinned tabs are exempt from automatic closing and sit left by default [28]. These pin a *tab/document*, not "follow the selection", so they are only a loose analogy.

### Convention summary
- **Placement.** The lock is a padlock icon at the panel's own top right / header (Unity top right of the tab; Blender pin in the editor header; Unreal conflicting sources, likely near the top). Godot's PR puts it at the bottom and a maintainer questioned that. Treat top-right of the panel header as the established placement.
- **Locked cue.** The icon itself changes (open to closed padlock in Unity; Blender pin toggled; Godot PR green vs white). The sources describe no whole-panel tint or title change; the only extra cue idea (a tinted tab) is a Godot suggestion.
- **Unlock behavior.** Documented only for the Godot PR: unlocking returns to the current selection, and a deleted locked item auto-unlocks. Blender: off means "follows the active item again" [23]. Unity and Unreal docs don't state either; my memory says Unity unlocks to the current selection (unverified). Nobody in the sources keeps showing a stale item after unlock.
- **Name.** "Lock" in Unity and Unreal, "Pin" in Blender; Godot's author argues "Pin" avoids implying read-only. Our feature (editor follows the list but does not edit-lock) leans to "Pin" for that reason; this is judgment, not sourced.
- **Why it exists.** The sources agree on the purpose: keep one item visible while you select other items, including to drag them into it. That is exactly our "⇐ takes items from the same list" scenario.

### Additional sources
16. https://docs.unity3d.com/2020.1/Documentation/Manual/InspectorOptions.html (and 5.5 / docs.unity.cn 4.3 versions; padlock at top right, tab-menu Lock, Add Tab > Inspector; seen in search summary)
17. https://docs.unity.com/en-us/unity-studio/develop/ui-refs/inspector-ref and the Unity 6 Inspector manual page (fetched): lock icon changes to show the Inspector is locked; Add Tab > Inspector for a second window
18. https://openupm.com/packages/com.frecre.easy-shortcut-lock-inspector/ and https://gist.github.com/adrenak/6689804da2b9c74268519f08c57a6091 (community shortcuts; search summary)
19. https://forum.unity.com/threads/how-do-i-add-objects-without-switching-the-inspector-tab.936503/ (search summary; not fetched)
20. https://docs.unrealengine.com/4.27/en-US/BuildingWorlds/LevelEditor/Details/Interface (403 on fetch; search summary)
21. https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface and https://boabclark.wordpress.com/2020/02/14/introducing-unreal-engine-world-outliner-details-panel/ (conflicting icon locations; search summary)
22. https://forums.unrealengine.com/t/details-panel-jittering-when-using-lock-symbol-on-a-second-details-panel/2730380
23. https://docs.blender.org/manual/en/latest/editors/properties_editor.html (403 on fetch; search summary), plus older manuals 2.79 / 2.81 / 2.91
24. https://github.com/godotengine/godot-proposals/issues/13684 (fetched)
25. https://github.com/godotengine/godot/pull/109060 (fetched; open PR)
26. Search results for the Visual Studio Properties window (no lock feature found)
27. https://code.visualstudio.com/updates/v1_46 (fetched)
28. https://www.jetbrains.com/help/rider/Managing_Editor_Tabs.html (search summary)

## Lock placement vs document actions (follow-up 3)

Public web only. The Blender manual and wiki returned 403, and the Apple HIG fetch returned only a title (the text it produced was not source text, so nothing is cited from it). Screenshots could not be read, so left/right order is "unknown" where only text exists.

### Per tool
- **Unity Inspector.**
  - **Window chrome, not component toolbar: confirmed.** Manuals place the padlock "to the top right of the Inspector window", and the "More Items (⋮)" menu is the window's tab menu (Add Tab, Lock) [16][29].
  - **Order of lock vs kebab: unknown.** No text states it. (From memory: padlock then kebab at the far right; unverified.)
  - The Inspector has no document actions (undo/redo/save) in that area, so it gives no ordering precedent against them.
- **Unreal Details panel.**
  - The official element table lists, in order: Lock icon, Friendly Name box, Search Filter box, Property Matrix icon, Display Filter icon, Properties area [30]. **Likely** this is left-to-right, so the lock is the first (leftmost) item, before the name and search. The table gives numbers only; the left/right layout was shown in a screenshot I could not read.
  - This is the panel's own header, not an asset editor's document toolbar. Another source said the lock is beside the selected actor's name [21].
- **Blender Properties.**
  - **Pin in the editor header: confirmed.** The 3.0 manual puts it on the right of the Properties header [23]; the 2.79 manual says left [23]. A Blender commit ("UI: Single tab property search") and wiki page on header anatomy exist, but I could not read them (403), so the relation to the search field is **unknown**.
- **Godot (PR #109060).** The PR text puts the toggle at the **bottom** of the Inspector; a maintainer questioned this. I found nothing about its position relative to the history arrows or resource menu in the top bar [25].
- **VS Code.** Two different things. Pinning a tab is a tab-strip state (pinned tabs sort first, shrink to an icon) [27]. "Lock Group" is not a button: it lives in the editor toolbar's "More Actions ..." menu [31]. So the lock is kept out of the primary action row.
- **JetBrains.** Pin Tab is a tab context-menu item and a tab state (pinned tabs left, can sit on a separate row) [28]. It is not in a document action bar.
- **Figma / Penpot / Visual Studio:** not researched.
- **Microsoft Fluent (Windows command bar).** The control has four areas: a left-aligned content area, primary commands, secondary commands, and a "see more" button; it supports `AppBarSeparator` between groups and `AppBarToggleButton` [32]. I could not extract the exact ordering guidance, so only the separator support is confirmed.
- **Apple HIG toolbars.** Not retrieved. The search snippet says only to prioritize the most important items in the main toolbar area and to move the rest to overflow [33]. No sourced rule about view toggles vs document commands.

### Cases with both document actions and a lock/pin
I found **no** editor in the sources that puts a lock/pin and undo/redo/save in the same row. In every case the lock/pin lives in window or tab chrome (Unity tab menu, Unreal panel header, Blender editor header, VS Code tab strip) or in an overflow menu (VS Code "Lock Group"). There is therefore no direct precedent for the order within one shared row, and no sourced evidence about separators between them.

### Recommendation (judgment based on the above)
- **Preferred: put the lock in the panel's header area, outside the document toolbar** (next to the list/editor pane chrome, like Unity/Unreal/Blender), not among [Undo][Redo][Save]. The sources consistently treat "keep this panel on its current item" as a view-state of the panel, separate from document commands.
- **If it must share the row:** place it at the leading side next to the name (Unreal puts the lock first, before name and search [30]), or before Undo with a divider. Do not put it after Save at the far right: that spot reads as a document action and a user could take it for "save and close". Fluent supports a separator between command groups [32], so a divider between the lock and [Undo][Redo][Save] is consistent with it, but no source says it is required.
- **Certainty:** the "panel chrome, not document toolbar" pattern is likely (consistent across five tools but with no screenshot verification). The exact order and separator choice is our design call; no source settles it.

### Additional sources
29. https://docs.unity3d.com/2020.2/Documentation/Manual/InspectorOptions.html (padlock top right; "More Items (⋮)" menu with Add Tab; search summary)
30. https://dev.epicgames.com/documentation/en-us/unreal-engine/details-panel-ui?application_version=4.27 (fetched: element table order Lock, Friendly Name, Search, Property Matrix, Display Filter)
31. https://code.visualstudio.com/docs/configure/custom-layout (fetched: "Lock Group" in the editor toolbar More Actions dropdown)
32. https://learn.microsoft.com/en-us/windows/apps/design/controls/command-bar (fetched: command bar areas, AppBarSeparator, AppBarToggleButton)
33. https://developer.apple.com/design/human-interface-guidelines/toolbars (search snippet only; page text not retrieved)
