# How do desktop apps show one item's settings, or a graph, opened from a menu?

Read 2026-12-30 for S102: "Presets…" and "Show in reference graph" get a light window of their own. Sources were opened, no app was run. VS Code links are pinned to dfb3aff1, JetBrains to 726898b7. "Unverified" = no source found or opened in this run.

## Conclusion

- **Settings of one item:** a window of its own that is not modal and has a title bar, near the item it was opened from. It keeps its item when the selection changes, and another item gets a window of its own (Finder "Get Info", Unity "Properties", Windows property sheets). Asked again for the same item, Microsoft's management console brings the open one to the front.
- **A graph:** no common form. JetBrains offers both a popup and an editor tab for the same diagram. The closest window of the wanted kind is VS Code's Process Explorer: only one, 800 x 500, no tab row, brought back if open, and it remembers its place.
- **Title bar:** Apple says a floating panel needs one so that people can move it. Nothing that stays open was found without a way to move it.
- **Closing on a press elsewhere** belongs to short edits (Figma's "Edit style" menu, JetBrains popups by default, VS Code's settings overlay), not to a window one works beside.
- **Esc** closes an active dialog, modeless ones included (Microsoft).

## (a) Settings of one item

| App | Form | Title bar, move, resize | Asked again · another item | Modal | Place | Press elsewhere · Esc | Source |
|---|---|---|---|---|---|---|---|
| Finder, Get Info | own window | regular window by Apple's guideline; resize unverified | same item: unverified · one window per item | no (guideline) | unverified | unverified | [Mac guide](https://support.apple.com/guide/mac-help/mchlp1774/mac) ("A separate information window opens for each item"), [HIG, panels](https://developer.apple.com/design/human-interface-guidelines/panels) ("Info window — which always maintains the same contents … use a regular window, not a panel") |
| Unity, "Properties" of an object or asset | floating window | "reposition, dock, and resize like any other window" | same item: unverified · "as many … as you want" | no | unverified | stays when something else is selected · Esc unverified | [manual](https://docs.unity3d.com/Manual/InspectorFocused.html) |
| Windows property sheet (guideline; Explorer itself: unverified) | modeless dialog box | title bar with Close | Explorer: unverified · MMC brings the open sheet of the same item to the front | no | near the object, "offset down and to the right", not covering it | stays (modeless) · Esc closes | [property windows](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-property-win), [dialog boxes](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box), [window management](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt), [MMC](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/legacy/ms692760(v=vs.85)) |
| Visual Studio, Properties | one tool window that follows the selection, can float | title bar; move, resize, dock | follows the selection | no | where it was docked or left | stays; a floating one minimizes with the main window (default) · Esc unverified | [Properties](https://learn.microsoft.com/en-us/visualstudio/ide/properties-window?view=vs-2022), [layouts](https://learn.microsoft.com/en-us/visualstudio/ide/customizing-window-layouts-in-visual-studio?view=vs-2022) |
| VS Code, Settings and Keyboard Shortcuts (of the app, not of an item) | overlay inside the window (`workbench.editor.useModal`, default "some") | header; move, resize | - | yes | centered | closes · Esc closes | [setting:414](https://github.com/microsoft/vscode/blob/dfb3aff1de5fda21ab77c9fd965aa7011b233c26/src/vs/workbench/browser/workbench.contribution.ts#L414), [modalEditorPart.ts:228-234, 262, 728](https://github.com/microsoft/vscode/blob/dfb3aff1de5fda21ab77c9fd965aa7011b233c26/src/vs/workbench/browser/parts/editor/modalEditorPart.ts#L228-L234) |
| JetBrains, popups (quick documentation) | popup | header; both opt-in in the popup builder, on for quick documentation | unverified | no | unverified | closes by default · Esc closes by default | [ComponentPopupBuilder.java](https://github.com/JetBrains/intellij-community/blob/726898b7f9478f621922c6c7737bdffe74291182/platform/platform-api/src/com/intellij/openapi/ui/popup/ComponentPopupBuilder.java#L56-L159), [DocumentationManager.java:845-849](https://github.com/JetBrains/intellij-community/blob/726898b7f9478f621922c6c7737bdffe74291182/platform/lang-impl/src/com/intellij/codeInsight/documentation/DocumentationManager.java#L845-L849) |
| Figma, "Edit style" | menu beside the panel | unverified | unverified | unverified | unverified | "Click outside the menu … to close the menu" · Esc unverified | [help](https://help.figma.com/hc/en-us/articles/7938814091287-Add-descriptions-to-styles-components-and-variables) |
| Unreal, details of an object | the engine has a call for "a details view with its own top level window"; which menus use it: unverified | unverified | unverified | unverified | unverified | unverified | [FPropertyEditorModule](https://dev.epicgames.com/documentation/unreal-engine/API/Editor/PropertyEditor/FPropertyEditorModule?lang=en-US) |

## (b) A graph or map

| App | Form | Notes | Source |
|---|---|---|---|
| Unreal, Reference Viewer | called "the Reference Viewer window"; opened from an asset's context menu | tool bar at its top, search panel at the upper left. Whether it is a tab or a window of its own, and reuse: unverified | [doc](https://dev.epicgames.com/documentation/en-us/unreal-engine/reference-viewer-in-unreal-engine) |
| JetBrains, class diagram | two menu items: "Show Diagram" (editor tab) and "Show Diagram Popup" (popup) | the popup's title, size, Esc and press elsewhere: unverified (the plugin's source is closed) | [diagrams](https://www.jetbrains.com/help/idea/class-diagram.html), [database](https://www.jetbrains.com/help/idea/database-tool-window.html) |
| Obsidian, graph view | the help names a command and no window; notes can go to a pop-out, which closes with its main window | whether the graph can: unverified | [graph](https://github.com/obsidianmd/obsidian-help/blob/470806064063320db1336cf748d74d2479edc650/en/Plugins/Graph%20view.md), [pop-outs](https://github.com/obsidianmd/obsidian-help/blob/470806064063320db1336cf748d74d2479edc650/en/User%20interface/Pop-out%20windows.md) |
| Figma, prototype preview | window over the canvas | resized at its edge, closed with X; move: unverified | [help](https://help.figma.com/hc/en-us/articles/360040318013-Play-your-prototypes) |
| VS Code, Process Explorer (not a graph; its nearest single-purpose window) | floating window in compact mode, only one | 800 x 500 at first, then the last place and size; revealed if open; always on top | [processExplorer.contribution.ts:94-120](https://github.com/microsoft/vscode/blob/dfb3aff1de5fda21ab77c9fd965aa7011b233c26/src/vs/workbench/contrib/processExplorer/browser/processExplorer.contribution.ts#L94-L120) |
| VS Code, Issue Reporter (same) | window with the system's title bar, only one | 700 x 800, centered on the window that asked; open = focused | [issueFormService.ts:502-516, 666-676](https://github.com/microsoft/vscode/blob/dfb3aff1de5fda21ab77c9fd965aa7011b233c26/src/vs/workbench/contrib/issue/browser/issueFormService.ts#L502-L516) |

## Rules that settle the rest

- Contextual window: "always display it near the object that it was launched from. Place it out of the way so that the source object isn't covered". Owned window: centered on its owner at first, 45 % of the space above ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt), written for Windows 7).
- An owned window is always above its owner, hidden when the owner is minimized and destroyed with it ([Win32](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)). Visual Studio's floating tool windows are owned by default; "None" is a setting.
- "Because a panel often floats above other open windows in your app, it needs a title bar so people can position it where they want." Its minimize button is best left out ([Apple](https://developer.apple.com/design/human-interface-guidelines/panels)).
- "Use resizable windows whenever practical to avoid scroll bars and truncated data" (Microsoft, window management).
- A window whose edits apply at once needs no OK, Cancel or Apply (Microsoft, property windows).

## Not found

Whether Explorer opens a second "Properties" of the same file; how a current Unreal version places and reuses the Reference Viewer (seen in the editor in a minute, not in the docs).
