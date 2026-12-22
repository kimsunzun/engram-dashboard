# Editing a small multi-value attribute on a list row (harness targeting)

| Item | Value |
|---|---|
| Status | light · 2026-12-09 · feeds S25 preset editor harness targeting |
| Question | How do real tools let users set a per-row multi-select attribute (tags / labels / platforms / targets) in a list or editor? Is "right-click a row → Harness ▸ submenu with checkboxes" the industry way? |
| Method | One collector, 17 fetches/searches. Primary sources are official docs (GitHub Docs, Primer, Notion Help, Unity Manual, Epic docs, JetBrains Help, VS Code docs, Godot docs). Source code was not read (no repo checkout in budget). Anything from secondary sources or memory is marked **미확인**. |
| Not reached | Linear docs (404 on `linear.app/docs/labels`; content seen only through a search summary); Jira labels pages (two 404s); Apple Xcode docs pages (JS-rendered, no body returned) |

## Conclusion

1. **The common affordance is a visible control that opens a checkbox list or multi-select popover**, placed either (a) in a field of the selected item's sidebar/inspector (GitHub Labels, Linear sidebar, Xcode Target Membership, Unity Plugin Inspector), or (b) on the value itself on the row: click the cell/chip to edit it (Notion multi-select cell, Linear label chip). Neither puts the *primary* path behind right-click.
2. **Right-click / overflow menus appear for single-choice categories or commands, not for editing a multi-value set.** JetBrains "Mark Directory As" (one category per folder) and the VS Code Manage-gear menu (enable/disable commands) are the closest context-menu cases. No case found where a multi-value set is primarily edited through a context submenu of checkboxes.
3. **Default = all has a precedent with an explicit "any" switch.** Unity's Plugin Inspector has an **Any Platform** option that, when on, flips the per-platform checkboxes from include to exclude logic. Xcode shows every target with a checkbox (all visible, checked state is the value).
4. **Strongest analogies:** Xcode Target Membership (per file, multi-select of build targets, checkboxes in the inspector), Unity Plugin Inspector platform selection (per asset, "Any Platform" plus per-platform checkboxes), GitHub Labels (sidebar trigger → filterable multi-select panel, Primer SelectPanel).

**Suggested shape for the S25 preset editor (derived, not sourced):** keep the restricted chip `[claude, gemini]` on the row and make *the chip itself* the trigger: click opens a checkbox popover with an "All harnesses" item on top (Unity "Any Platform" semantics) and one checkbox per registry harness. For unrestricted rows, show no chip at rest and reveal a muted "All harnesses" / target icon on row hover or focus so the control is discoverable without clutter. Keep the right-click submenu only as a secondary shortcut. If the editor has a selected-row detail pane, the same checkbox list goes there as a field (Xcode / Unity pattern).

## Per-case findings

| Case | Where the control lives | Control type | Restricted value shown on the row | Default / empty display |
|---|---|---|---|---|
| GitHub issue/PR labels | Right sidebar field of the open item | Filterable multi-select dialog (Primer SelectPanel) | Label pills (**미확인** from docs; known UI) | "None yet" text (**미확인**) |
| Primer SelectPanel (component) | Anchored to a trigger button | "filterable dialog for … selecting one or more items" | Trigger text can list selected names, comma-separated | Placeholder text when nothing selected |
| Linear issue labels | Issue sidebar label field; label chip; keyboard `L` | Multi-select popover (**미확인** type) | Label chips on rows and in sidebar | No chip (**미확인**) |
| Notion multi-select property | The table cell itself (inline) | Tag picker: type + Enter; edit options via "•••" in the opened field | Colored tags in the cell | Empty cell (**미확인**) |
| Xcode Target Membership | File inspector of the selected file | One checkbox per target; "+" → Choose Targets dialog in newer Xcode | Not on the navigator row (inspector only) | All targets listed, unchecked ones not members |
| Unity Plugin Inspector | Inspector of the selected plug-in asset | "Any Platform" option + per-platform selections (checkbox type **미확인** from docs) | Not on the Project row (inspector only) | Path-based defaults; "Any Platform" flips to exclude logic |
| Unreal Plugins | Plugins browser list entry | "Enabled" checkbox per plugin; platform allow list lives in `.uplugin` (UI **미확인**) | Enabled state in list entry | Descriptor sets enabled-by-default |
| JetBrains Mark Directory As | Right-click folder in Project tool window; toolbar in Project Structure | Context menu, single category | Folder icon/color | Regular folder |
| VS Code extensions | Manage gear button → context menu | Commands (Enable/Disable, Ignore Recommendation) | — | — |
| Godot export | Export dialog | Dropdown to add a preset per platform; checkboxes for template install | Preset list | "completely empty" export menu |

## Evidence

### GitHub labels + Primer SelectPanel
- GitHub Docs, *Managing labels* (https://docs.github.com/en/issues/using-labels-and-milestones-to-track-work/managing-labels): "In the right sidebar, click Labels, then click a label." Editing label definitions happens elsewhere: "In the labels list, to the right of the label you want to edit, click Edit."
- Primer, *SelectPanel* (https://primer.style/product/components/select-panel/): "A filterable dialog for navigating and selecting one or more items from a list." "Anchored by default, SelectPanel can be opened as a modal." Placeholder prop: "Text used in anchor when there are no selected items." The custom-anchor example builds the trigger text from the selected item names, comma-separated (summary of the example, not a quote).
- Reading: the trigger is a labelled field in a sidebar, the editor is a checkbox-style multi-select with filter. The label pills on list rows are display; editing on the row itself is not described (**미확인**).

### Linear
- Docs page returned 404 to the fetcher; a search summary of the official Labels page says labels "can be applied to any issue with the shortcut L" and via the label field in the issue sidebar; labels inside a label group are single-choice (**미확인** wording, secondary via search). Third-party cheat sheets list Shift+L for remove (**미확인**).

### Notion multi-select
- Notion Help, *Database properties* (https://www.notion.com/help/database-properties): Multi-select = "Choose one or more options from a list of tags." "you'll be prompted to add tags by typing what you want and pressing enter after each." "Edit tag names and colors, or delete them by clicking on the property field (i.e. the table cell), then ••• that appears."
- Reading: the value lives inline in the row's cell and clicking the cell is the edit affordance.

### Xcode Target Membership
- Apple docs pages returned no body. Search summary of Apple's *Configuring a new target in your project* (https://developer.apple.com/documentation/xcode/configuring-a-new-target-in-your-project): select the file in the Project navigator, open the File inspector, click "+" under Target Membership, pick targets in a Choose Targets dialog (**미확인** wording). Older Xcode: one checkbox per target in the File inspector section (community sources, **미확인**). Apple Developer Forums thread 28603 / 662596 users with many targets ask for select-all, implying per-target checkboxes (**미확인**).

### Unity Plugin Inspector
- Unity Manual, *Plug-in Inspector* (https://docs.unity.com/en-us/engine/current/manual/programming-environment/plug-ins/plug-in-inspector): "To view and change plug-in settings in the Inspector, select the plug-in file in the **Project** window." "**Select platform for plugin** and **Platform settings** specify in which builds Unity includes the plug-in." "**Any Platform**: Allows the plug-in to work with any platforms, including those that aren't installed yet. If selected, this option changes the following individual platform selections from include to exclude logic."
- Default: "If the path doesn't match any pattern, Unity applies the Editor platform default settings to the plug-in."
- Reading: closest precedent for "default = all, optionally restrict". The checkbox control type is not stated on the page (**미확인**, known UI shows checkboxes).

### Unreal Engine plugins
- Epic, *Plugins in Unreal Engine* (https://dev.epicgames.com/documentation/en-us/unreal-engine/plugins-in-unreal-engine): "toggling the **Enabled** check box under the Plugin's description." Platform allow lists are descriptor fields (`.uplugin`), no UI editor described (**미확인**).

### JetBrains Mark Directory As
- JetBrains Help, *Content roots* (https://www.jetbrains.com/help/idea/content-roots.html): "In the Project tool window (Alt+1), right-click a folder and select Mark Directory As." "Excluded folders are marked with the [icon]." Single category per folder, so a context menu fits; not a multi-value case.

### VS Code
- VS Code docs, *Extension Marketplace* (https://code.visualstudio.com/docs/configure/extensions/extension-marketplace): "select the Manage gear button to display the context menu," then "Select the Ignore Recommendation menu item." The menu is a visible gear on the item, holding commands, not a value set.

### Godot
- Godot docs, *Exporting projects* (https://docs.godotengine.org/en/stable/tutorials/export/exporting_projects.html): "click the **Add…** button at the top of the export menu." "This will open a drop-down list of platforms to choose from for an export preset." Platform is a preset-level choice, not a per-file attribute.

## Gaps
- No source code was read; the Primer SelectPanel and GitHub label picker behaviour is from docs only.
- Linear, Jira and Xcode claims rest on search summaries or memory (**미확인**).
- No case examined shows a hover-revealed "+" on a list row for a multi-value attribute with a primary source; that pattern (common in Linear/Asana-style lists) is **미확인** here.
