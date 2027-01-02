# A small window after its problem is solved; what its title says; how a list shows an entry that cannot be opened

Date: 2027-01-02. Status: research only, no decision (unreviewed).

Question A: a small "Launch blocked - <agent>" window lists reasons and lets the person repair the agent's presets in place. What should it do once the last reason is gone, and does the problem belong in its title? Question B: its preset list contains presets that cannot be read. Should such a row expand, and how does it show what can be done?

Everything linked below was opened on 2027-01-02. "text" = read in a document, "source" = read in code (head commit of that day, pinned in the link), "picture" = seen in an official picture. Behaviour read in source was not run. "unverified" = not confirmed in an opened source.

## A1. After the last problem is solved

| Product, place | What happens | Words, symbol | Original action | How read | Certainty |
|---|---|---|---|---|---|
| JetBrains, start refused by a broken run configuration | the configuration dialog opens; the error line, its icon and its Fix button are hidden once valid; the dialog stays | nothing replaces the line | the dialog's OK button is named after the action (Run, Debug); pressing it starts. Still broken: "Configuration is still incorrect. Do you want to edit it again?" Edit / Continue Anyway | source [flow][j1], [button][j2], [error line][j3], [texts][j4] | high |
| JetBrains, dialogs in general | validation repeats while open; the error goes, OK becomes enabled | none | the person presses OK | [source][j7] | high |
| JetBrains, Project Structure "Problems" | the list becomes empty, the number beside "Problems" goes | no "all solved" text in the code | none | source [list][j5], [number][j6] | high |
| VS Code, Problems panel | stays open, the badge goes | "No problems have been detected in the workspace." No symbol | none | source [text][v3], [badge][v4] | high |
| VS Code, "Errors exist after running preLaunchTask" | the dialog is answered before any repair: Debug Anyway / Show Errors / Abort | - | not repeated; the person starts again | [source][v1] | high |
| Visual Studio, build errors on run | asks whether to run despite the failure | - | the text describes no repeat | [text][s2] | medium |
| Unity, Safe Mode | leaves the mode by itself when no compile error is left | none documented | opening the project goes on by itself | [text][u1] | high |
| Unity, Play with compile errors | a notice in the Scene view, no window | "All compiler errors have to be fixed before you can enter playmode!" | repeat not seen in this code | [source][u2] | high for the words |
| Unity, Package Manager "Errors and Warnings" page | the page is visible only while it has entries | none | none | [source][u3] | high |
| GitHub, merge box | stays; each section has its own state | solved section: green circle with a check, "No conflicts with base branch", "Merging can be performed automatically." | the person merges; repeated by itself only if auto-merge was turned on before | [picture][h1], [text][h2] | high |
| OBS, Missing Files | stays; counts | "Found %1 of %2"; each row Missing / Found / Replaced / Cleared | the person presses Apply | [source][o1] | high |
| Zed, set up a tool server | closes by itself when the server runs | a toast in the main window: "<name> configured successfully." | the server is already running | [source][z1] | high |
| Zed, agent failed to start | panel with the error stays | "Failed to Launch" and a Retry button | the person presses Retry | [source][z2] | high |
| Zed, agent needs a sign-in | the sign-in panel goes, the conversation view is rebuilt or its error cleared | no success text seen | code comment: "Refreshing credentials must not act as a retry." | [source][z4] | medium |
| goose, provider settings | closes after a successful submit, or hands over to the screen that opened it; an error is shown in a dialog | not traced | none | [source][g1] | medium |
| Inno Setup, program to be replaced is running | the box stays as it was; it does not notice the repair | "Please close all instances of it now, then click OK to continue, or Cancel to exit." | OK checks again, then goes on | source [loop][i1], [text][i2] | high |
| Blender, library path corrected | reports it | "Library path '...' is now valid, please reload the library" | the person reloads | [source][b1] | high |
| Windows, Get Help troubleshooter | stays | "If one of these resolves your problem, close the app and continue working." (documentation, not screen text) | none | [text][m7] | medium |

### Guidelines

| Source | Sentence | Speaks for |
|---|---|---|
| Win32 guide, [error messages][m1] | "Balloons go away when clicked, when the problem is resolved, or after a timeout." | vanishing |
| Windows, [InfoBar][m4] | "Use an InfoBar that is closed by the user or when the status is resolved for scenarios that directly impact app perception or experience." | vanishing |
| Win32 guide, [notifications][m3] | "If resulting from a problem, remove currently displayed notifications immediately once the problem is resolved." | vanishing |
| same page | "Don't notify of successful operations, except ... Recent failure. Users don't take successful operations for granted if they were failing immediately before, so notify users of success when the operation was recently failing." | saying it |
| Apple HIG, [feedback][a2] | "because people typically expect their action or task to succeed, they only need to know when it doesn't." | no success text |
| NN/g, [errors in forms][n1] | "don't go overboard with success indicators"; useful for complex input, with a green check mark | no text for simple repairs |
| NN/g, [visibility of status][n2] | "Whenever users interact with a system, they need to know whether the interaction was successful." | some visible change |
| GNOME HIG, [banners][gn2] | a banner shows a state that lasts; "Don't use a banner to communicate events, one-time messages" | no lasting success banner |

The three "vanishing" sentences are about messages, not about a window in which a person is working. The Win32 dialog guide gives automatic closing only for progress dialogs with an apparent result ([text][m2]). No opened guideline says that a working window should close itself, and none forbids it.

### Is vanishing enough, without a success text?

For: JetBrains (three places), Unity's package page, the VS Code badge, InfoBar, balloons, Apple, and NN/g for simple input.

Against: VS Code says the list is empty, GitHub turns the section green, OBS counts, Zed shows a toast, and Microsoft asks for a success message after a recent failure.

What separates them: where the line just vanishes, nothing else on the surface still claims the problem, and in the JetBrains dialogs the button that goes on stands in the same dialog. A window that still says "Launch blocked" fails the first condition; one without a start button fails the second. The first matters more: the old title contradicts the state.

## A2. What the title says

| Guideline | Sentence | Result |
|---|---|---|
| Win32 guide, [error messages][m1] | "Use the title to identify the command or feature from which the error originated." "Don't use the title to explain or summarize the problem that's the purpose of the main instruction." Its "incorrect" picture is a window titled "Error Renaming File or Folder". | against the problem in the title |
| Win32 guide, [dialog boxes][m2] | "Use the title to identify the command, feature, or program where a dialog box came from." If the person started it: the command or feature name | against |
| same page | "If a modeless dialog box appears on the taskbar, optimize the title for display on the taskbar by concisely placing the distinguishing information first." | state or item first, taskbar only |
| Windows app [dialogs][m5] | "The dialog title is the main instruction and is optional." Example: Title = "No wifi connection" | for (this title is a heading in the content) |
| Apple HIG, [alerts][a1] | "Write a title that clearly and succinctly describes the situation." "Avoid writing a title that doesn't convey useful information - like "Error"" | for (an alert that is answered and gone) |
| GNOME HIG, [dialogs][gn1] | action dialogs have "a heading which describes the action"; no rule found for the title of an error dialog | neutral |

| Product | Title | Kind | How read |
|---|---|---|---|
| JetBrains, start refused by a broken configuration | "Edit Configuration"; asked again: "Change Configuration Settings" | the task; the error is in the content | [source][j4], [use][j1] |
| JetBrains, recent project that is gone | key `dialog.title.reopen.project`, the command; wording not read | the command | [source][j9] |
| VS Code, debug errors | no title is passed, only a message | none | source [1][v1], [2][v2] |
| Inno Setup | the title of Setup itself | the program | [source][i1] |
| Unity | "Enter Safe Mode?" | the command | [picture][u1] |
| Unity | "Exit Safe Mode blocked", "Active Build Profile Required" | the problem | source [1][u4], [2][u5] |
| OBS | "Missing Files" | the problem | [source][o1] |
| Zed, title of an agent's panel | "Error Loading <agent>", "<agent> Exited" | problem and item | [source][z3] |
| Docker Desktop | "Docker Desktop - Unexpected WSL error"; the page calls it an error message and does not say where it stands | program, then problem | [text][d1] |
| Windows MessageBox | "If this parameter is NULL, the default title is Error." | a generic word | [text][m6] |
| Visual Studio, Unreal dialogs | - | unverified | - |

So there is no single custom. "Launch blocked" has relatives (Unity's "Exit Safe Mode blocked" is nearly the same wording), but they are boxes that are answered and gone. The Win32 guide is against it. The nearest product case, a refused start that opens an editor for the repair (JetBrains), names the task and keeps the error in the content. A title that names a problem goes stale when the window outlives the problem.

## B. An entry that cannot be opened

| Product, list | Arrow, expand | What the row shows | Action offered | Click, double click | How read | Certainty |
|---|---|---|---|---|---|---|
| JetBrains, Recent Projects | a leaf anyway | grey name, disabled icon, an "unavailable" text in the tooltip | the Remove button takes the place of the usual menu button | click still answers: an error message that the path does not exist (button for removal from the list in the sibling [action][j9]) | source [row][j8], [message][j11] | high |
| JetBrains, run configurations | a leaf | red cross over the icon | reason line and Fix beside the list, when one exists | select shows the settings | [text][j10], [source][j3] | high |
| JetBrains, Project Structure problems | numbered list | the problem; the place is a link | "[Fix]" link behind the line | the link goes to the place | [source][j5] | high |
| VS Code, workspace folder that cannot be read | folder rows count as expandable; no special case for an error seen | "!" and a colour; tooltip "Unable to resolve workspace folder (...)" | none in the row | - | source [mark][v5], [arrow][v6] | medium |
| Visual Studio, Error List | - | the error | - | "Double-click any entry in the Error List to open the file that contains the problem" | [text][s1] | high |
| Unity, missing script | the component stays | "The associated script can not be loaded ... Fix any compile errors if present or assign a valid script." | the script field stays editable: assign another | - | source [text][u6], [field][u7] | high |
| Unity, missing prefab | not read | "The source Prefab or Model has been deleted." | Open is taken away when the file is not valid; all buttons go when no asset is left; the object field stays | - | [source][u8] | high for the buttons |
| Figma, missing fonts | arrow in the picture (the contents of an opened row were not seen) | font name | a "Replacement" drop-down in the row, then Replace fonts | - | [text, picture][f1] | high |
| OBS, Missing Files | flat table | state "Missing" in bold, the icon of the source; one warning icon over the table | in the row: path field, "..." (browse), × (clear); below: "Search Directory..." | - | source [1][o1], [2][o2] | high |
| Blender, missing library | the lost data is kept as placeholders | broken-library icon | Relocate, in the context menu only | not read | [text][b2], [icon][b3] | high |
| Ableton Live, missing files | flat list | "Offline" in the clip | drop a file on the line; a hot-swap button on each line; automatic search | - | [text][ab1] | high |

Pattern: a broken entry stays visible and selectable, and is marked with an icon or grey text. Commands that need the content are removed or replaced by the repair. The repair is usually visible in the row or right beside it; Blender's context menu is the exception. An arrow stays only where something lies beneath. No opened product opens a row only to say that it could not be read; VS Code may come close, which was not run.

Double-click to the source has a basis (Visual Studio), but there it is the normal use of a list made for jumping. JetBrains makes the jump visible as a link.

## Ways with a real basis

| | Way | Basis | In our window |
|---|---|---|---|
| A-1 | the line vanishes, nothing is said, neutral title | JetBrains run configuration and dialogs; Win32 title rule | title names the command or item; the red lines go; the preset list stays |
| A-2 | the place of the reasons says that it is solved | VS Code, GitHub, OBS; Microsoft's "recent failure" | a quiet line with a check: "No problems. The agent can be started." |
| A-3 | a button that goes on | JetBrains Run, Zed Retry, Inno Setup OK | a Start button, enabled when nothing blocks |
| A-4 | closes by itself | Unity Safe Mode, Zed with a toast | the window goes at the last repair; a wrong × can then no longer be looked at there |
| B-1 | no arrow; grey or marked; only usable actions | JetBrains Recent Projects, Unity prefab | the reason stands in the row; × stays |
| B-2 | visible link or button to the file | JetBrains "[Fix]" and place link; OBS "..." | "Show in library" in the row; double-click stays as a shortcut |
| B-3 | the row opens and the repair is inside | Unity missing script | the opened row has the reason, "Show in library" and × |

## Recommendation (the researcher's, not decided)

A: A-1. Give the window a title that stays true, such as "Start - <agent>", and put "blocked" into the content, where it goes with the reasons. Then no success text is needed; the vanishing line is ordinary. If the title stays "Launch blocked", vanishing alone is not enough. A-2 is a cheap addition, and the better choice if people are found to hesitate. A-3 is the strongest way for "what now", but adds a second place to start. A-4 fits least: the person is still editing in this window. None of the A ways needs an automatic start; of the products read, Unity Safe Mode and GitHub's pre-set auto-merge go on by themselves, and Zed forbids it in a comment.

B: B-1 with B-2. Remove the arrow, leave the row selectable, show the reason in the row, and add a visible "Show in library".

## Not found or unverified

- Unreal (missing references, Message Log, the play dialog with compile errors): the documentation pages came back without content.
- Photoshop, Premiere: the help pages refused the request (403). Relink and Locate are known from search summaries only.
- Windows Security "Actions needed", macOS "Quit & Reopen", Steam, the old Windows network troubleshooter window: no official source with the behaviour was found.
- Docker Desktop: nothing on what its error window does after the repair.
- Claude desktop, Cursor: the pages opened say nothing about an error panel after the repair. Codex app, opencode: not established.
- Installers other than Inno Setup: the Windows Installer pages name a Retry event without describing the behaviour.
- NN/g: no statement found on a working window that closes itself.
- VS Code extensions that failed, JetBrains broken modules, Figma libraries: not read.

[j1]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/execution-impl/src/com/intellij/execution/impl/ExecutionManagerImpl.kt#L882-L966
[j2]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/execution-impl/src/com/intellij/execution/impl/RunDialog.java
[j3]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/execution-impl/src/com/intellij/execution/impl/SingleConfigurationConfigurable.java#L759-L787
[j4]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/execution/resources/messages/ExecutionBundle.properties#L494-L510
[j5]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/java/idea-ui/src/com/intellij/openapi/roots/ui/configuration/ErrorPaneConfigurable.java#L150-L219
[j6]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/java/idea-ui/src/com/intellij/openapi/roots/ui/configuration/SidePanel.java#L113-L120
[j7]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/platform-api/src/com/intellij/openapi/ui/DialogWrapper.java#L554-L562
[j8]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/platform-impl/src/com/intellij/openapi/wm/impl/welcomeScreen/recentProjects/RecentProjectFilteringTree.kt#L1119-L1134
[j9]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/platform-impl/src/com/intellij/ide/ReopenProjectAction.kt#L87-L118
[j10]: https://www.jetbrains.com/help/idea/run-debug-configuration.html
[j11]: https://github.com/JetBrains/intellij-community/blob/9a8679de8689/platform/platform-impl/src/com/intellij/openapi/wm/impl/welcomeScreen/recentProjects/RecentProjectTreeItem.kt#L173-L176
[z4]: https://github.com/zed-industries/zed/blob/a83ce67129ca/crates/agent_ui/src/conversation_view.rs#L2683-L2708
[v1]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/debug/browser/debugTaskRunner.ts#L80-L145
[v2]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/debug/browser/debugService.ts#L1037-L1052
[v3]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/markers/browser/messages.ts#L27
[v4]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/markers/browser/markers.contribution.ts#L711-L719
[v5]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts#L19-L25
[v6]: https://github.com/microsoft/vscode/blob/7af0df64590c/src/vs/workbench/contrib/files/common/explorerModel.ts#L138-L144
[u1]: https://docs.unity3d.com/2022.3/Documentation/Manual/SafeMode.html
[u2]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/SceneView/SceneView.cs#L4771-L4774
[u3]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Modules/PackageManagerUI/Editor/Services/Pages/PageTypes/InProjectErrorsAndWarningsPage.cs
[u4]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Modules/SafeMode/Managed/SafeModeToolbarWindow.cs#L60-L74
[u5]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/BuildPlayerWindow.cs#L65-L67
[u6]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/Inspector/Core/GenericInspector.cs#L27-L28
[u7]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/Inspector/Core/GenericInspector.cs#L209-L234
[u8]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/Inspector/GameObjectInspector.cs#L354-L370
[z1]: https://github.com/zed-industries/zed/blob/a83ce67129ca/crates/agent_ui/src/agent_configuration/configure_context_server_modal.rs#L619-L623
[z2]: https://github.com/zed-industries/zed/blob/a83ce67129ca/crates/agent_ui/src/conversation_view.rs#L3444-L3474
[z3]: https://github.com/zed-industries/zed/blob/a83ce67129ca/crates/agent_ui/src/conversation_view.rs#L2056-L2065
[g1]: https://github.com/block/goose/blob/9bbd8136fd89/ui/desktop/src/components/settings/providers/modal/ProviderConfigurationModal.tsx#L300-L307
[o1]: https://github.com/obsproject/obs-studio/blob/22f30b572873/frontend/dialogs/OBSMissingFiles.cpp#L64-L140
[o2]: https://github.com/obsproject/obs-studio/blob/22f30b572873/frontend/utility/MissingFilesPathItemDelegate.cpp
[b1]: https://github.com/blender/blender/blob/c35d17966fd0/source/blender/editors/space_outliner/outliner_draw.cc#L798-L803
[b2]: https://docs.blender.org/manual/en/latest/files/linked_libraries/link_append.html
[b3]: https://github.com/blender/blender/blob/c35d17966fd0/source/blender/editors/space_outliner/outliner_draw.cc#L2654-L2657
[i1]: https://github.com/jrsoftware/issrc/blob/ff8757ca14f0/Projects/Src/Setup.MainFunc.pas#L3778-L3782
[i2]: https://github.com/jrsoftware/issrc/blob/ff8757ca14f0/Files/Default.isl#L93
[h1]: https://github.blog/changelog/2025-01-30-improved-pull-request-merge-experience-now-in-public-preview/
[h2]: https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/automatically-merging-a-pull-request
[m1]: https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error
[m2]: https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box
[m3]: https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-notif
[m4]: https://learn.microsoft.com/en-us/windows/apps/design/controls/infobar
[m5]: https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs
[m6]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-messagebox
[m7]: https://support.microsoft.com/en-us/support/get-help/windows-troubleshooters
[a1]: https://developer.apple.com/design/human-interface-guidelines/alerts
[a2]: https://developer.apple.com/design/human-interface-guidelines/feedback
[n1]: https://www.nngroup.com/articles/errors-forms-design-guidelines/
[n2]: https://www.nngroup.com/articles/visibility-system-status/
[gn1]: https://developer.gnome.org/hig/patterns/feedback/dialogs.html
[gn2]: https://developer.gnome.org/hig/patterns/feedback/banners.html
[s1]: https://learn.microsoft.com/en-us/visualstudio/ide/reference/error-list-window?view=vs-2022
[s2]: https://learn.microsoft.com/en-us/visualstudio/ide/reference/options-dialog-box-projects-and-solutions-build-and-run?view=vs-2022
[d1]: https://docs.docker.com/desktop/troubleshoot-and-support/troubleshoot/topics/
[f1]: https://help.figma.com/hc/en-us/articles/360039956994-Manage-missing-fonts
[ab1]: https://www.ableton.com/en/manual/managing-files-and-sets/
