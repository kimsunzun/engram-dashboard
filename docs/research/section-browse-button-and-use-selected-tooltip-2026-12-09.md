# Section-header "browse" button and the tooltip for "use selected from browser" - peer practice

- **Status:** research complete (light) - recommendation below, awaiting user decision
- **Date:** 2026-12-09
- **Method:** light. Official docs and public source read by fetch (raw.githubusercontent.com, official doc sites). No adversarial review. Epic source files were NOT read (see Limits): Unreal strings come from Epic forum quotes only.
- **Confidence legend:** certain = source/doc text quoted; likely = single partial source; unverified = no source reached.

## Conclusions

1. **No precedent found for a SECTION/FIELD-level button that, instead of adding, opens or filters a separate browser to a type.** Looked at Unreal, Unity, Godot, Blender, Open WebUI, Figma, JetBrains, VS Code. Verdict: not found (not "does not exist").
2. What peers do have is two other shapes: (a) a PER-ITEM locate action that reveals the already-attached item in the browser (Unreal "Browse to '[x]' in Content Browser", Godot "Show in FileSystem", Unity inspector click = ping); (b) a field-level button that opens a type-limited PICKER (popover/window), not the separate browser (Godot Quick Load, Figma "Apply styles and variables", Open WebUI pickers). Our "+" is (b); our row magnifier is (a).
3. Closest to a section-level "go to the browser" is Open WebUI **Manage** next to each picker: it navigates to the workspace page where those items are created. It navigates, it does not set a filter, and it is one control per picker, not a second control beside add.
4. The "use selected from browser" arrow has a real precedent in Unreal: tooltip "Use Selected Asset from Content Browser" (label confirmed by Epic forum posts, likely; Epic source not read). Unity and Godot have no equivalent arrow (certain for Godot source; Unity not found).
5. Tooltip convention: show on hover after a delay of roughly 0.1-0.7 s (VS Code 500 ms Win/Linux, 1500 ms Mac; Win32 default = double-click time, about 500 ms; Radix 700; MUI 100) AND on keyboard focus (WAI-ARIA APG, Radix, MUI focus-visible).

## Recommendation

- **Section-header magnifier: remove.** The user's unease matches the evidence: no peer has it, and it overloads one icon for two meanings (header = "set filter in other slot", row = "reveal this file"). Keep "+" (type-limited picker, matches Godot/Figma/Open WebUI shape), keep "<=" (Unreal precedent), keep the per-row magnifier (Unreal/Godot/Unity precedent).
- If a way to browse a kind is still wanted: do not add a third header icon. Cheaper variants with some precedent: a "Browse in library" / "Manage" text link at the end of the "+" popover (Open WebUI puts Manage inside the picker, next to Clear); or let "+" popover footer say "Open library filtered to Skills". Precedent for the popover-footer placement: Open WebUI (certain, doc quote below). The filter-setting part itself has no precedent (not found).
- **<= tooltip:** "Add the item selected in the library slot" (Engram wording of Unreal's "Use Selected Asset from Content Browser"; kind-limited variant: "Add the selected Skill from the library slot"). Precedent: Unreal label, likely.

## Q1 - buttons next to a field / section, and what each does

| App | Controls beside the attached-item field | Exact behaviour | Confidence |
|---|---|---|---|
| Unreal Details (object reference) | arrow "Use Selected Asset from Content Browser"; magnifier "Browse to '[x]' in Content Browser" | arrow: assigns the asset selected in Content Browser to the field. magnifier: selects/opens the current asset in Content Browser. Both are per-field, none is per-type | likely (forum quotes) |
| Unity Inspector object field | circle "select" opens an object picker window; clicking the field pings the asset in Project window | ping documented as "Ping an object in the Scene like clicking it in an inspector." No arrow-from-Project button found | likely (ping doc; picker from memory = unverified) |
| Godot Inspector resource picker | button opens menu: "Quick Load...", "Load...", "Inspect"/"Edit", "Clear", "Make Unique", "Show in FileSystem" | Quick Load = type-limited in-place picker; Show in FileSystem = per-item reveal in the FileSystem dock. No "use selected from FileSystem" item; no per-type browse | certain (source) |
| Open WebUI model editor | per picker: searchable picker, **Clear**, **Manage** | Manage = navigate to the workspace page where those items are created (not a filter) | certain (doc) |
| Blender data-block selector | browse dropdown, New/Add (files icon), Open File (folder icon), Unpack, Unlink | operate on the data-block; no jump to Asset Browser filtered by type in the doc page read | likely |
| Figma fill/stroke section | "Apply styles and variables" opens the Libraries picker | field-level button that opens a type-limited picker popover, not a separate pane | certain (doc) |
| JetBrains / VS Code | not a field-with-attached-items shape; the browser-locate analog is "Always Select Opened File" (auto-sync, a toggle on the browser, not on the target) | | certain for JetBrains doc, VS Code not checked |

Quotes:
- Godot, https://raw.githubusercontent.com/godotengine/godot/master/editor/inspector/editor_resource_picker.cpp :
  `edit_menu->add_icon_item(get_editor_theme_icon(SNAME("LoadQuick")), TTR("Quick Load..."), OBJ_MENU_QUICKLOAD);` and
  `edit_menu->add_icon_item(get_editor_theme_icon(SNAME("ShowInFileSystem")), TTR("Show in FileSystem"), OBJ_MENU_SHOW_IN_FILE_SYSTEM);`
- Open WebUI, https://raw.githubusercontent.com/open-webui/docs/main/docs/features/workspace/models.md :
  "**Pickers**: **Knowledge**, **Tools**, **Skills**, **Filters** and **Actions** open a searchable picker. **Clear** removes every selected item and **Manage** opens the workspace page where those items are created."
- Figma, https://help.figma.com/hc/en-us/articles/360049283914-Apply-styles-and-variables : "Select Apply styles and variables to open the Libraries picker."
- Unity, https://docs.unity3d.com/ScriptReference/EditorGUIUtility.PingObject.html : "Ping an object in the Scene like clicking it in an inspector."
- Blender, https://docs.blender.org/manual/en/latest/interface/controls/templates/data_block.html : "New/Add (files icon) Creates a new data-block (or duplicates the current one) and selects it. Open File (folder icon) Opens the File Browser ... (Unlink Data-block) Clears the link."
- JetBrains, https://www.jetbrains.com/help/idea/project-tool-window.html : "Always Select Opened File If this option is on, IntelliJ IDEA automatically locates documents that you open in the editor in the current view of this window."
- Unreal, https://forums.unrealengine.com/t/use-selected-asset-from-content-browser-doesnt-work-anymore/537973 (user post, 2022-04-24): "In the latest version of UE5, this button seems to do nothing 90% of the time. Browsing to selected asset works, but if I then change to the asset I actually want to use and click 'Use Selected Asset from Content Browser', it does nothing." A reply: "...use the 'Browse to '[x]' in Content Browser' button first thing after opening the project."

Section/field-level "open or filter the browser to this type": **not found.** Looked at: Unreal, Unity, Godot (picker source above), Blender data-block doc, Open WebUI model docs, Figma apply-styles doc, JetBrains project tool window doc.

## Q2 - exact tooltip texts

- "Use selected from browser" arrow, Unreal: **"Use Selected Asset from Content Browser"** - likely (the string appears quoted as a button label in the Epic forum thread above; Epic docs/source not reached. A GitHub code search listing places the string in Engine/Source/Editor/PropertyEditor/Private/PropertyCustomizationHelpers.cpp, but I did not open the file).
- Per-item locate magnifier, Unreal: **"Browse to '[x]' in Content Browser"** ([x] = asset name) - likely (same forum thread). A web search summary also names "Browse to Asset" in Epic's Reference Viewer doc - unverified.
- Godot per-item: menu item text "Show in FileSystem" (certain, source above). Godot has no use-selected arrow.
- Unity: no tooltip text found for either; unverified.

## Q3 - tooltip trigger convention for icon-only buttons

| Source | Delay | Keyboard focus | Evidence | Confidence |
|---|---|---|---|---|
| VS Code | `workbench.hover.delay` default `isMacintosh ? 1500 : 500`; comment: "Testing has indicated that on Windows and Linux 500 ms matches the native hovers most closely. On Mac, the delay is 1500." | not checked | https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/browser/workbench.contribution.ts | certain |
| Win32 tooltip | "The default duration of this timeout is controlled by the user's double click time and is typically about one-half second." (TTM_SETDELAYTIME changes it) | not stated on that page | https://learn.microsoft.com/en-us/windows/win32/controls/tooltip-controls | certain |
| Radix Tooltip | `const DEFAULT_DELAY_DURATION = 700;` | trigger `onFocus` calls `context.onOpen()` unless the pointer is down (opens immediately, no delay) | https://raw.githubusercontent.com/radix-ui/primitives/main/packages/react/tooltip/src/tooltip.tsx | certain |
| MUI Tooltip | `enterDelay = 100`, `enterNextDelay = 0` | `handleFocus` opens only `if (isFocusVisible(event.target))` (keyboard-style focus) | https://raw.githubusercontent.com/mui/material-ui/master/packages/mui-material/src/Tooltip/Tooltip.js | certain |
| WAI-ARIA APG | none given | "A tooltip is a popup that displays information related to an element when the element receives keyboard focus or the mouse hovers over it." | https://www.w3.org/WAI/ARIA/apg/patterns/tooltip/ | certain |
| macOS native | - | - | not reached | unverified |

Reading: 500 ms is the desktop-native norm (VS Code, Win32); web libraries range 100-700 ms; all that were read open on keyboard focus. For a Tauri app on Windows, 500 ms hover plus open on focus-visible fits.

## Where I looked but found nothing

- Section/field-level "filter/open browser to this type" button: none in Unreal (forum/search summaries only), Unity (scripting docs), Godot (picker source), Blender (data-block doc), Open WebUI (model docs), Figma, JetBrains (project tool window doc), VS Code (not searched in depth).
- Unity doc pages for the object picker (docs.unity3d.com/Manual/ObjectPicker.html) returned "page missing"; Unity's object-field arrow behaviour unverified.
- Epic documentation page text (Details panel, 4.27 object reference) came back empty (JS-rendered/403); the Epic blog page was empty.
- macOS tooltip delay: no official doc reached.

## Limits

- A fetch of the Unreal Engine source content through the GitHub API was blocked by the permission classifier (Epic repo access is gated), so I stopped there and did not retry. Unreal strings are therefore "likely", not "certain". The path listing from code search is the only source-side hint.
- light level, single collector, no cross-family review.
