# Should the reference graph be a light window or an ordinary, dockable one?

Read 2026-12-31. Builds on [light-tool-windows](light-tool-windows-2026-12-30.md) (S102), which chose a light window for "Presets..." and "Show in reference graph"; this one asks about the graph again. Sources were opened, no app was run. "Unverified" = not seen in a page opened in this run. "Inferred" = our reading of a page that does not say it outright.

## Conclusion

**B: an ordinary window of the app with one tab, which can be split and docked.** It is our judgement from the pattern below, not a rule any source states for graphs.

- Every graph or map found that is a tool in its own right is a tab, a document or a tool window that docks or can at least be moved into the layout. None was found as a fixed, non-dockable utility window.
- The quick forms found (popup, peek) are short looks tied to the spot they were asked from, and they sit **beside** a full form; they do not replace it.
- Unity's and Microsoft's rules send anything that must dock, persist, or be worked beside to an ordinary window.

**What speaks against it**

- The user finds the light window cleaner, and the sources give no measure that overrides taste. A tab strip with one tab is visible clutter.
- "Show in reference graph" from a menu is often a quick look. JetBrains keeps a popup for exactly that, next to the editor tab.
- A light window is legitimate for a single-purpose view: VS Code's Process Explorer is one (previous report), though it is not a graph.
- We could not confirm in Epic's own pages that the Unreal Reference Viewer docks, and it is the closest thing to our graph.

**If the look is what matters** (our proposal, no source): keep the window ordinary and make the strip quiet while it holds one tab. That keeps one window kind. **C** (light first, a "Dock" button) has good precedents for popups (below) but needs two window kinds and a conversion for one view. **A** takes away "keep it beside other things" by docking, leaving only a separate window on top or beside.

## The tools

| Tool | Form | Docks | One or many | Quick version | Source | Certain? |
|---|---|---|---|---|---|---|
| Unreal, Reference Viewer | "a new window"; it is a tab | inferred (Slate tabs float and dock) | several tabs, one per asset selection, a console variable, default true | none found | [assets](https://dev.epicgames.com/documentation/unreal-engine/working-with-assets-in-unreal-engine), [cvar, third party](https://unrealdirective.com/resources/console-variables/assetmanagereditor-openreferenceviewerinnewtab/), [Slate](https://dev.epicgames.com/documentation/unreal-engine/slate-overview-for-unreal-engine) | tab and count: third party; docking: unverified |
| Unreal, Size Map; Blueprint graph | unverified | unverified | unverified | unverified | the Epic pages came back empty | no |
| Unity, Profiler and Animator | ordinary editor windows; "Any window you add from the main menu opens as a new tab" | yes (tabs can be moved, floated) | `GetWindow` returns the one already open | none | [workspace](https://docs.unity.com/en-us/engine/current/manual/extending-the-editor/customizing-your-workspace), [GetWindow](https://docs.unity.com/en-us/engine/current/script-reference/unityeditor/editorwindow/getwindow) | docking yes; that these two use GetWindow: unverified |
| Unity, Search Dependency Viewer | a window under Window > Search; follows the selection | unverified | unverified | none found | [package wiki](https://github.com/Unity-Technologies/com.unity.search.extensions/wiki/dependency-viewer) (an example package) | partly |
| Visual Studio, Code Map | document (`.dgml`), listed as a "model designer" | yes (document windows dock and float) | many files | none found | [code maps](https://learn.microsoft.com/en-us/visualstudio/modeling/map-dependencies-across-your-solutions), [patterns](https://learn.microsoft.com/en-us/visualstudio/extensibility/ux-guidelines/application-patterns-for-visual-studio), [layouts](https://learn.microsoft.com/en-us/visualstudio/ide/customizing-window-layouts-in-visual-studio) | yes |
| Visual Studio, Class Diagram | file (`.cd`) in Class Designer | inferred (a document) | many files | none found | [class designer](https://learn.microsoft.com/en-us/visualstudio/ide/class-designer/designing-and-viewing-classes-and-types) | inferred |
| Visual Studio, Call Hierarchy | "Call Hierarchy window", a tool window | yes (tool windows) | unverified | none found | [call hierarchy](https://learn.microsoft.com/en-us/visualstudio/ide/call-hierarchy), layouts | docking from the general rule |
| JetBrains, diagrams | editor tab ("Show Diagram") or popup ("Show Diagram Popup") | tab: yes; popup: no | unverified | **yes**, the popup; turning it into a tab or pinning it: not found | [Spring diagrams](https://www.jetbrains.com/help/idea/spring-diagrams.html), [popups](https://plugins.jetbrains.com/docs/intellij/popups.html) | two commands: yes; switching: unverified |
| Rider, project dependency diagram | editor tab | yes (an editor tab) | unverified | unverified | [help](https://www.jetbrains.com/help/rider/Architecture__Project_Dependencies_Exploration.html) | tab: yes |
| ReSharper, type dependency diagram | new tab of the Hierarchy tool window, pinnable | inferred (tool window) | many tabs | popups for type details only | [diagram](https://www.jetbrains.com/help/resharper/Exploring_Type_Dependency_Graph.html), [Hierarchy window](https://www.jetbrains.com/help/resharper/Reference__Windows__Type_Hierarchy_Window.html) | tab: yes |
| VS Code, call hierarchy | side bar view, or "peek" inside the editor | view: yes; peek: no | one view; unverified for peek | **yes**, "Peek Call Hierarchy"; a button from peek to view: not found | [Java editing](https://code.visualstudio.com/docs/java/java-editing), [C++](https://code.visualstudio.com/docs/cpp/cpp-ide), [layout](https://code.visualstudio.com/docs/configure/custom-layout) | two forms: yes |
| Obsidian, graph view | tab; the local graph can be dragged to a side bar | yes (split, side bar, new window) | many tabs allowed | none found | [tabs](https://raw.githubusercontent.com/obsidianmd/obsidian-help/master/en/User%20interface/Tabs.md), [forum](https://forum.obsidian.md/t/how-to-open-a-local-graph-view-pane-on-the-right-sidebar/7190) | general tab rules; not said of the graph by the help |
| GitLens, Commit Graph | editor tab or bottom panel; "Open ... in New Window" | yes | both layouts at once | none found | [help](https://help.gitkraken.com/gitlens/gl-commit-graph/) | yes |
| GitKraken Desktop, Fork | graph inside the main window | unverified | repository tabs | Fork: a commit details popup (not the graph) | [GitKraken](https://help.gitkraken.com/gitkraken-desktop/interface/), [Fork notes](https://git-fork.com/releasenoteswin) | unverified |

## From a quick popup to the full version

No graph was found with a documented button that turns its popup into the full view. Elsewhere it is common:

- JetBrains Quick Documentation: popup first; Ctrl+Q again moves it into the tool window ([help](https://www.jetbrains.com/help/idea/documentation-tool-window.html)).
- JetBrains Show Usages: popup with an "Open in Find Tool Window" button, Alt+F7 ([help](https://www.jetbrains.com/help/webstorm/find-highlight-usages.html)).
- Apple: "You can make a popover detachable in macOS, which becomes a separate panel when people drag it"; offer it when people want to see other things while it stays ([popovers](https://developer.apple.com/design/human-interface-guidelines/popovers)).
- VS Code peek: clicking the file name opens it in the editor behind ([editing](https://code.visualstudio.com/docs/editing/editingevolved)).

## Rules the sources give

- **Unity:** "If your function requires a dockable window, use the default window that has a tab and a window menu"; the same for persistence across restarts ([Foundations, windowing](https://www.foundations.unity.com/patterns/windowing)). A utility window "is, however, not dockable to the editor", stays in front of normal windows and hides when another application is active ([ShowUtility](https://docs.unity.com/en-us/engine/current/script-reference/unityeditor/editorwindow/showutility)).
- **Microsoft, Visual Studio:** "Modeless dialogs are discouraged"; most "are, by definition, floating tool windows and should be implemented that way". Allowed when a docked tool window would be too small, or the user would likely move it to a second monitor. A large modeless dialog is single-instance ([patterns](https://learn.microsoft.com/en-us/visualstudio/extensibility/ux-guidelines/application-patterns-for-visual-studio)). The second-monitor case fits a graph; a docking app covers it with a floating tab too.
- **Apple:** a panel floats above the other windows with supplementary controls or information about the current selection, and needs a title bar ([panels](https://developer.apple.com/design/human-interface-guidelines/panels)). A main feature is not supplementary (inferred).
- **JetBrains:** popups have no close button and disappear on focus loss, optionally movable and resizable ([popups](https://plugins.jetbrains.com/docs/intellij/popups.html)). So A, with a close button and staying open, is not a JetBrains popup.
- **Unreal Slate:** tabbed panels can be "rearranged and docked into virtually any layout imaginable" ([overview](https://dev.epicgames.com/documentation/unreal-engine/slate-overview-for-unreal-engine)). An Epic rule for dockable versus plain window: not found.

## Asked again

Unity's `GetWindow` brings back the open one. Unreal by default opens another tab per asset selection (third party). For us one graph, brought forward and centred on the new item, is the simpler start (our proposal).

## Unverified

Unreal: that the Reference Viewer docks, Size Map and Blueprint graph forms. Unity: Dependency Viewer docking. JetBrains: any pin or "open as tab" on the diagram popup. VS Code: a button from peek to view. GitKraken Desktop and Fork: detaching the graph. Rider: "Show on Diagram" from the usages popup (search summary only).
