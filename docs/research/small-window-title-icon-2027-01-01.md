# Icon before the title of small secondary windows: who shows one, and which symbol means "preset"

Date: 2027-01-01. Status: research only, no decision (unreviewed).

Question: three small windows of a dark desktop app share a title row with a one-colour icon, the title and a close button: (a) an agent's presets, (b) a "launch blocked" notice, (c) a dockable graph. Does an icon belong there, in all of them or in some? And is the icon used for a preset a known one?

Everything linked below was opened on 2027-01-01. "text" = read in a document, "source" = read in code (head commit of that day), "picture" = seen in an official screenshot. "unverified" = not confirmed in an opened source.

Correction to [small-window-title-bar-look-2027-01-01.md](small-window-title-bar-look-2027-01-01.md): it lists a 16 px icon for the Chrome side panel header. The code creates the icon view but makes it visible only for panels of extensions ([source][c1]). Chrome's own panels have no header icon.

## Guidelines

| Guideline | Main window | Secondary window, dialog, panel | How read |
|---|---|---|---|
| Microsoft Win32 UX guide, [dialog boxes][m1] | icon | "Dialog boxes don't have title bar icons. Title bar icons are used as a visual distinction between primary windows and secondary windows." Exception: a dialog that is itself the primary window and "therefore appears on the taskbar, it does have a title bar icon." | text |
| Same guide, [window management][m2] | icon | "windows that can be minimized require a title bar icon" (said of primary windows and long-running modeless windows) | text |
| Win32 [WS_EX_TOOLWINDOW][m3] | - | "If a tool window has a system menu, its icon is not displayed on the title bar." | text |
| Windows app [title bar page][m4], [TitleBar control][m5] | 16x16 icon; the bar "identifies the app via its icon and title"; the icon opens the system menu | also gives the layout "if neither an icon nor back button are present", so the icon is optional; no rule per kind of window | text |
| Apple HIG [windows][a1], [panels][a2], [toolbars][a3] | no icon mentioned | panels: a title bar and a short noun title; no icon mentioned | text |
| AppKit [representedURL][a4] | icon only when the window stands for a file ("Specific for the file's type") | same | text |
| GNOME HIG [header bars][g1], [windows][g2], [dialogs][g3] | a heading in the centre; no window icon mentioned | same | text |

## Products

| Product, window | Icon before the title | Which, colour | Source | Certainty |
|---|---|---|---|---|
| Windows folder Properties | yes | the item's own icon, coloured | [picture][m6], Windows Vista era | high for then, today unverified |
| Windows owned property windows (Internet Options, Certificate Properties) | none | - | [picture][m6], same era | high for then, today unverified |
| Visual Studio, Manage Window Layouts dialog | none | - | [picture][s1] | high |
| VS Code, main and floating window | yes (Windows, Linux) | the app's icon | [source][v1], [picture][v2] | high |
| VS Code, tabs in a floating window | yes | the file's icon, coloured | [picture][v2] | high |
| VS Code, modal editor | yes, through the label of the open editor | the item's icon; depends on the icon theme | [source][v3] | medium |
| VS Code, message dialog | none in a title row; a status icon stands beside the message | info, warning, error | [source][v4] | high |
| JetBrains, tool window header (also floating) | none in the header; the icon is on the button that opens it | - | [header source][j1], [text][j2] | high for the header |
| JetBrains, dialog | its own title row adds one; none on macOS | the product's icon, 16 | [source][j3], [macOS picture][j4] | medium (when that row is used on Windows was not traced) |
| Chrome, normal tabbed window | none | icons are on the tabs (unverified here) | [source][c2] | high |
| Chrome, popup and web app windows | yes | the page's or the app's icon | [source][c2], [title bar rule][c3] | high |
| Chrome, dialogs and bubbles | off by default (`show_icon = false`), a dialog can turn it on | - | [source][c4] | high for the default |
| Chrome, side panel | extensions only | the extension's icon, coloured | [source][c1], [picture][c5] | high |
| Chrome, picture in picture | yes | a page-information button (a lock in the picture), one colour; security, not decoration | [source][c6], [picture][c7] | high |
| Unity, docked and floating panels | on the tab, when the panel declares one; old picture shows a floating panel whose tab has none | the kind of panel | [tab source][u1], [title source][u2], [picture][u3] | high for the mechanism |
| Unity, Select Preset window (short-lived) | none | the title is made without an icon | [source][u4], [picture][u5] | high |
| Unreal Editor, panels (Outliner, Details) | on the tab | the kind of panel, one colour | [picture][e1] | high for docked; floating unverified |

## Pattern by kind of window

1. Main window: the app's icon, for recognition and the system menu.
2. Tab, or a panel that can become one: an icon is normal (VS Code, Unity, Unreal). It names the kind of content and helps to find one among several. JetBrains is the counter-example: icon on the opening button, none in the header.
3. Dialog, property window, short-lived picker: usually none (Microsoft's rule, Visual Studio, Unity's Select Preset, Chrome's default). JetBrains' own title row puts the product icon there.
4. A window that stands for one item: the item's own icon (Windows Properties, VS Code modal editor, macOS document window). That icon tells items apart; a generic kind icon does not.
5. A notice: the status icon goes beside the message, not in the title (VS Code).

Products do split by kind: Windows, VS Code, Chrome and Unity each show an icon in one kind and leave it out in another. So "some windows yes, some no" is ordinary and not an inconsistency.

## Stated reasons

- Out: telling primary from secondary windows ([Microsoft][m1]). Repetition: "If the title bar caption and icon are already displayed in a prominent way near the top of the window, you can hide the title bar caption and icon to avoid redundancy." ([same page][m1])
- In: identifies the app and opens the system menu ([Microsoft][m4]); shows the file's type and path ([Apple][a4]).
- No opened source says that an icon before a panel title is clutter, or that it speeds recognition. Those remain opinions.

## Which symbol means "preset"

Ours: `kindIcon('Preset')` = lucide `Layers`, used in the library tree and lists, the preset editor and window (a). In the same table `SlidersHorizontal` already stands for Settings.

| Product or set | Thing | Symbol | How read |
|---|---|---|---|
| Unity | preset button and preset files | sliders; the manual says "the slider icon" | [text, picture][u5] |
| VS Code | Profiles editor tab | sliders (codicon `settings`) | [source][p1], [picture][p2] |
| VS Code | a single profile | gear by default; the user picks another | [source][p3], [picture][p2] |
| VS Code | configure a terminal profile | gear | [source][p4] |
| Windows Terminal | Profiles section in settings | a person (glyph E7EE, [OtherUser][p6]) | [source][p5] |
| Windows Terminal | a single profile | its own icon | [text][p7] |
| JetBrains | run configuration templates | the icon of each type, no common one | [picture][j4] |
| Chrome | browser profile | person in a circle | [source][p8] |
| OBS Studio | Profile menu | a menu title without an icon in the form file | [source][p9] |
| darktable | presets menu of a module | three lines | [picture][p10] |
| lucide tags | `layers` | stack, pile, pages, sheets, paperwork, copies, copy | [source][l1] |
| lucide tags | `sliders-horizontal` | settings, filters, controls | [source][l2] |
| lucide tags | `file-sliders` | configuration, preferences, system, admin, edit | [source][l3] |
| Codicon tags | `layers` | stack, sheets, levels, overlay, group | [source][l4] |
| Material Symbols | tag "preset" | only `quick_phrases` and `video_template` | [data][l5] |

There is no single convention. Sliders is the best supported symbol for "saved settings"; a person is used where the profile is an identity. No opened product uses layers for a preset, and no set tags it so. Layers can be defended by meaning only: a preset here is a stack of instructions, skills, hooks and settings.

Candidates from lucide:

1. `SlidersHorizontal`: Unity, VS Code Profiles. Taken by Settings here, so Settings would have to move (a gear is what VS Code uses).
2. `FileSliders`: Unity draws a preset file as a tile with sliders; this is the nearest lucide form, by analogy. It stays distinct from Settings, but the two look alike at 15 px (judgement, not measured).
3. `UserCog`: the person of Windows Terminal and Chrome profiles plus a gear. Fits only if a preset is understood as the agent's role.

## Recommendation (the researcher's, not decided)

| Window | Icon | Why |
|---|---|---|
| (a) presets | leave out | short-lived, owned, cannot dock: Microsoft's secondary window, and Unity's Select Preset is the nearest match. The title already says "presets", and the symbol is not a known one. |
| (b) launch blocked | leave out of the title | a notice; the words already say "blocked". If a symbol is wanted, put it beside the message as VS Code does. |
| (c) graph | keep | its title is a tab and it docks: VS Code, Unity, Unreal. Best if the same icon is on its tab. Against: JetBrains. |

The choice of preset symbol is a separate question for the library tree and lists; leaving the icon out of window (a) removes it from the title only.

If one look for all three matters more, keeping the icon in all is not wrong (JetBrains, WinUI's TitleBar), but then the preset symbol carries more weight.

## Not found or unverified

- Windows 11 Explorer Properties and Task Manager: no current official picture or source opened.
- Visual Studio floating tool windows; Unreal floating panels.
- Photoshop and Lightroom: the help pages refused the request (403), so the preset symbol of both is unverified.
- Figma: pages opened, no statement on panel title icons or a preset symbol.
- Slack, Discord, Docker Desktop: nothing usable opened (Slack 404, Discord connection reset, Docker page without a statement).
- Zed: its settings window sets a title text; whether an icon is drawn was not established.
- Claude desktop: its documentation says a session opens in its own window, without describing the title. Codex app: page opened, nothing on window titles. Cursor: nothing on this found.
- Fluent icon tags: not obtained.

[m1]: https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box
[m2]: https://learn.microsoft.com/en-us/windows/win32/uxguide/win-window-mgt
[m3]: https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles
[m4]: https://learn.microsoft.com/en-us/windows/apps/design/basics/titlebar-design
[m5]: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/title-bar
[m6]: https://learn.microsoft.com/en-us/windows/win32/uxguide/win-property-win
[a1]: https://developer.apple.com/design/human-interface-guidelines/windows
[a2]: https://developer.apple.com/design/human-interface-guidelines/panels
[a3]: https://developer.apple.com/design/human-interface-guidelines/toolbars
[a4]: https://developer.apple.com/documentation/appkit/nswindow/representedurl
[g1]: https://developer.gnome.org/hig/patterns/containers/header-bars.html
[g2]: https://developer.gnome.org/hig/patterns/containers/windows.html
[g3]: https://developer.gnome.org/hig/patterns/feedback/dialogs.html
[s1]: https://learn.microsoft.com/en-us/visualstudio/ide/customizing-window-layouts-in-visual-studio
[v1]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/workbench/browser/parts/titlebar/titlebarPart.ts#L533
[v2]: https://code.visualstudio.com/docs/configure/custom-layout
[v3]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/workbench/browser/parts/editor/modalEditorPart.ts#L507
[v4]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/base/browser/ui/dialog/dialog.ts#L237
[j1]: https://github.com/JetBrains/intellij-community/blob/e7cb120482c5/platform/platform-impl/src/com/intellij/toolWindow/ToolWindowHeader.kt
[j2]: https://plugins.jetbrains.com/docs/intellij/tool-windows.html
[j3]: https://github.com/JetBrains/intellij-community/blob/e7cb120482c5/platform/platform-impl/src/com/intellij/openapi/wm/impl/customFrameDecorations/header/DialogHeader.kt#L43
[j4]: https://www.jetbrains.com/help/idea/run-debug-configuration.html
[c1]: https://github.com/chromium/chromium/blob/89fd79114867/chrome/browser/ui/views/side_panel/side_panel_header_controller.cc#L111
[c2]: https://github.com/chromium/chromium/blob/89fd79114867/chrome/browser/ui/views/frame/browser_view.cc#L570
[c3]: https://github.com/chromium/chromium/blob/89fd79114867/chrome/browser/ui/window_feature_controller/window_feature_controller.cc
[c4]: https://github.com/chromium/chromium/blob/89fd79114867/ui/views/widget/widget_delegate.h#L803
[c5]: https://developer.chrome.com/docs/extensions/reference/api/sidePanel
[c6]: https://github.com/chromium/chromium/blob/89fd79114867/chrome/browser/ui/views/frame/picture_in_picture_browser_frame_view.cc#L232
[c7]: https://developer.chrome.com/docs/web-platform/document-picture-in-picture
[u1]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/GUI/DockArea.cs#L1251
[u2]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Mono/EditorWindow.cs#L313
[u3]: https://docs.unity3d.com/2022.3/Documentation/Manual/CustomizingYourWorkspace.html
[u4]: https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185f/Editor/Modules/PresetsUIEditor/Managed/PresetSelector.cs#L192
[u5]: https://docs.unity3d.com/2022.3/Documentation/Manual/Presets.html
[e1]: https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-editor-interface
[p1]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/workbench/services/userDataProfile/common/userDataProfile.ts#L152
[p2]: https://code.visualstudio.com/docs/configure/profiles
[p3]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/workbench/services/userDataProfile/common/userDataProfileIcons.ts#L10
[p4]: https://github.com/microsoft/vscode/blob/19202fa5a840/src/vs/workbench/contrib/terminal/browser/terminalIcons.ts#L16
[p5]: https://github.com/microsoft/terminal/blob/e5ad526812ff/src/cascadia/TerminalSettingsEditor/Profiles.xaml#L56
[p6]: https://learn.microsoft.com/en-us/windows/apps/design/style/segoe-fluent-icons-font
[p7]: https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-appearance
[p8]: https://github.com/chromium/chromium/blob/89fd79114867/chrome/browser/ui/toolbar/app_menu_model.cc
[p9]: https://github.com/obsproject/obs-studio/blob/master/frontend/forms/OBSBasic.ui
[p10]: https://docs.darktable.org/usermanual/stable/en/darkroom/processing-modules/module-header/
[l1]: https://github.com/lucide-icons/lucide/blob/3a60c05e8923/icons/layers.json
[l2]: https://github.com/lucide-icons/lucide/blob/3a60c05e8923/icons/sliders-horizontal.json
[l3]: https://github.com/lucide-icons/lucide/blob/3a60c05e8923/icons/file-sliders.json
[l4]: https://github.com/microsoft/vscode-codicons/blob/43b423c3ded3/src/template/metadata.json
[l5]: https://fonts.google.com/metadata/icons?key=material_symbols&incomplete=true
