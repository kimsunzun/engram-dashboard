# S25 UI conventions — branch C: names, file kinds and icons (O15–O24)

| Item | Value |
|---|---|
| Status | light · 2026-12-08 · feeds S25 spec-brief branch C (items O15–O24 of the convention work list) |
| Method | Official docs fetched via WebFetch (quotes below), VS Code source on GitHub, local OSS clone `I:/Engram_Workspace/opensource/spacedrive`, this repo's `node_modules/lucide-react` and earlier `docs/research` files. About 3 reads per item. No adversarial review. |
| Confidence words | certain = quoted from source code or an official doc · likely = one source, or several unverified recollections agreeing · uncertain = weak or memory only · **unverified** = from memory, not checked this round |
| Caveats | Unreal docs fetched are the current (5.9) pages; the 5.5.4 editor may differ. Some pages did not contain the needed sentence (noted per item). VS Code `workbench.contribution.ts` fetch returned HTTP 429, so the title separator default is unverified. |

## Summary

| id | recommendation | confidence |
|---|---|---|
| O15 | Hide extensions wherever a kind icon is shown (tree, list, editor title, dialogs, agent slot); show the real file name only in the detail pane's location line and the row tooltip | likely |
| O16 | Columns Name ▲ \| Type \| Refs (Name first, keep Type as text), folders first | likely |
| O17 | Keep as drawn (package = one leaf with kind icon); add a "Show contents" menu item to browse the files inside | likely |
| O18 | Normal (not grey) row + link icon/badge + tooltip "Linked folder → <target>"; explain "not opened here" in the tooltip | likely |
| O19 | Kind-named New ▸ items (Folder, Instruction, Skill, Hook, Settings, Preset) with kind icons; add Skill | likely |
| O20 | Keep as drawn (built-in last, after user mounts) | uncertain |
| O21 | Blue name (or dot) on modified built-in items + "Restore default" on those items only; "Restore deleted defaults" on the built-in row | likely |
| O22 | One monochrome lucide icon per kind, no per-kind colour; colour stays reserved for state | likely |
| O23 | "Go to location" → "Reveal in Library"; keep "Show in reference graph" and "Change folder…" | likely |
| O24 | Subject first, one separator " · " inside slot/tab names ("리뷰봇 · Launch blocked", "정리봇 · Launch notice"); " - " only before the app name in OS window titles | uncertain |

---

## O15 — File extensions shown or hidden (fig 2, 4, 5, 6, 10)

**Question.** One rule for tree, list, editor title, dialog paths and agent slot: hide extensions when a kind icon/Type is shown, or show them?

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| Windows File Explorer | Extensions are an opt-in view option; the help page is written for users who don't see them: "If you don't see file name extensions when you view files in File Explorer: … select View > Show > File name extensions." | https://support.microsoft.com/en-us/windows/common-file-name-extensions-in-windows-da4a4430-8e76-89c5-59f7-1cdbbc75cb01 | likely (the default "hidden" is implied, not stated) |
| Unreal Content Browser | List view shows "thumbnails with names and file types" — type is a separate field, the asset name carries no `.uasset`. | https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-settings-in-unreal-engine | certain (type shown separately); "no .uasset in names" = unverified (memory, consistent with the quote) |
| Unity Project window | "Individual Assets are shown in the right hand panel as icons that indicate their type (for example, script, material, sub-folder)." Extensions not mentioned. | https://docs.unity.com/en-us/engine/6000.0/manual/unity-editor/editor-windows-views-reference/project-view | certain (icon = type); extensions hidden = unverified |
| Obsidian | Notes listed without `.md` | help pages fetched do not say it (https://obsidian.md/help/plugins/file-explorer) | unverified |
| Spacedrive (file manager, OSS) | Always shows the extension: `{file.name}{file.extension && \`.${file.extension}\`}` | `spacedrive/packages/interface/src/routes/explorer/File/Title.tsx:80`, also `views/ColumnView/ColumnItem.tsx:66` | certain |
| VS Code / JetBrains | Show full file names (code editors) | unverified (memory) | — |

**Reading.** Asset-centric tools (Unreal, Unity, Obsidian, Windows default) let the icon/type carry the kind and hide the extension; file-centric tools (VS Code, JetBrains, Spacedrive) show it. Our library is asset-centric — the agent slot and built-in already use extensionless names ("default_library/리뷰어", "built-in/default"), so the mixed drawing is the inconsistency, not either rule.

**Recommendation.** Hide extensions in every place that shows a kind icon (tree, list, editor title, delete dialog rows, agent slot rows); show the real file name ("리뷰어.yaml") in the detail pane location line and in the row tooltip. Inline rename edits the stem only (Spacedrive does this: `components/InlineNameEdit.tsx:17` "Only edits the name portion (excludes extension for files)"). Two items with the same stem and different kinds stay distinguishable by icon.

**Confidence.** likely (the convention split is clear; choosing the asset-centric side is a design call that fits our existing agent-slot naming).

---

## O16 — List columns and sort (fig 2)

**Question.** Column set when an icon shows the kind, default sort, folders first.

**Cases.**

| Tool | Columns / sort | Source | Confidence |
|---|---|---|---|
| Spacedrive list view | Name, Size, Modified, Type — Type kept although icons exist: `row.kind === "File" ? row.extension?.toUpperCase() \|\| "—" : "Folder"` | `spacedrive/packages/interface/src/routes/explorer/views/ListView/useTable.tsx:20-58` | certain |
| Unreal Content Browser | List view = "names and file types"; Columns view = "spreadsheet-like arrangement of properties … The details displayed change depending on the type of Asset", columns toggled in Settings | https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-settings-in-unreal-engine | certain |
| VS Code Explorer | `explorer.sortOrder` default: "Files and folders are sorted by their names. Folders are displayed before files." | `microsoft/vscode src/vs/workbench/contrib/files/browser/files.contribution.ts` | certain |
| Windows Explorer Details | Name, Date modified, Type, Size; Name first, folders first | unverified (memory) | — |

**Recommendation.** Keep the Type column as text (every list view found shows both icon and type) but put Name first: **Name ▲ | Type | Refs**, default sort by name ascending, folders first.

**Confidence.** likely.

---

## O17 — Package folders (skill, hook) (fig 2, 4)

**Question.** Show a package folder as one leaf or as an expandable folder; how to reach the files inside.

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| macOS Finder packages | "A package is any directory that the Finder presents to the user as if it were a single file." … "On the contextual menu for package directories is a Show Package Contents command. Selecting this command displays a new Finder window set to the top level of the package directory." Purpose: "prevents casual users from making changes that might adversely affect the contents of the package." | https://developer.apple.com/library/archive/documentation/CoreFoundation/Conceptual/CFBundles/AboutBundles/AboutBundles.html | certain |
| Claude Code skills | "Every skill needs a SKILL.md file …"; "Skills can include multiple files in their directory" (example tree: `my-skill/SKILL.md`, `reference.md`, `scripts/helper.py`) — so a skill is a folder with real supporting files users may edit | https://code.claude.com/docs/en/skills | certain |
| Unity packages / Unreal plugins | Shown as folders you expand | unverified (memory) | — |

**Recommendation.** Keep as drawn — one leaf with the kind icon; opening it opens SKILL.md / hooks.json in the editor (the macOS package model). Add a context-menu item "Show contents" that lists the package's files in the middle list (Finder's "Show Package Contents"), because skills legitimately carry supporting files.

**Confidence.** likely.

---

## O18 — Linked folder (junction/symlink) (fig 2)

**Question.** Symlink display convention; grey conflicts with C35 (grey = excluded); why it cannot be entered.

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| VS Code Explorer | Decoration only, no colour: `if (fileStat.isSymbolicLink) { return { tooltip: localize('symbolicLlink', "Symbolic Link"), letter: '\u2937' }; }` (⤷). The deemphasized (grey) colour is used only for `isExcluded` | `microsoft/vscode src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts` | certain |
| VS Code file watcher | "By default, all workspace folders will be watched recursively, except for folders that are symbolic links." | `files.contribution.ts` (`files.watcherInclude`) | certain |
| Windows Explorer | Shortcut arrow overlay on the normal icon | unverified (memory) | — |
| Codicons / lucide | Dedicated glyphs exist: codicon `file-symlink-directory` (https://code.visualstudio.com/api/references/icons-in-labels); lucide `folder-symlink` is in this repo's `node_modules/lucide-react/dist/esm/icons` | — | certain |

**Recommendation.** Do not dim the row. Draw it in normal foreground with the `folder-symlink` icon (or a ⤷ badge as VS Code does), tooltip "Linked folder → <target path> — not opened here (links are not followed)". Grey stays reserved for C35 "excluded".

**Confidence.** likely (VS Code "no colour for symlinks" is certain; that we don't follow links is our decision, so the tooltip must say it).

---

## O19 — New ▸ submenu labels (fig 3)

**Question.** Kind-named items vs file-name labels; should a skill/hook be created as a kind?

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| Unity Project window | "Create menu — Displays a list of Assets and other sub-folders you can add to the folder currently selected." (items are asset kinds) | https://docs.unity.com/en-us/engine/6000.0/manual/unity-editor/editor-windows-views-reference/project-view | certain |
| Unreal Content Browser | "Add: Click this button to add existing Assets to your project or create a new Asset." | https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-interface-in-unreal-engine | certain (that the menu lists asset types = unverified detail) |
| JetBrains New ▸ | Kind-named items (Java Class, Markdown File, Directory …) from file templates | help pages tried returned 404 | unverified |
| VS Code | Generic file creation; `nls.localize('newFile', "New Text File")` | `fileActions.contribution.ts` | certain |

**Recommendation.** Use kind names with the kind icon, as asset tools do: New ▸ Folder | Instruction | Skill | Hook | Settings | Preset. Skill and Hook create the package folder plus its SKILL.md / hooks.json (consistent with O17); the new item opens in rename mode with an English default name (C21).

**Confidence.** likely.

---

## O20 — Built-in mount placement (fig 2, 4)

**Question.** Where shipped content sits relative to user content.

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| Unreal Sources panel | "Engine Content — Collection of stock Assets…" shown when "Show Engine Content" is enabled; project folders are "grouped under the project name"; order not stated | https://dev.epicgames.com/documentation/en-us/unreal-engine/sources-panel-reference-in-unreal-engine | certain (exists); position not in docs |
| IntelliJ | External Libraries node below the project root | https://www.jetbrains.com/help/idea/project-tool-window.html does not state the position | unverified (memory) |
| Unity | Packages root below Assets | unverified (memory) | — |

**Recommendation.** Keep as drawn — built-in last, below a separator. All recalled cases put shipped content after the user's own content, but no doc states the order.

**Confidence.** uncertain.

---

## O21 — Built-in modified marker / reset (fig 4)

**Question.** Marker form and where Reset lives for an editable built-in.

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| JetBrains Live Templates | "Restore defaults — This command only appears on the context menus of the modified templates, marked blue." Settings button: "Click this button to restore the deleted live templates." | https://www.jetbrains.com/help/idea/settings-live-templates.html | certain |
| JetBrains File and Code Templates | "Revert the selected template to its original state. You can revert only modified default templates." | https://www.jetbrains.com/help/idea/settings-file-and-code-templates.html | certain |
| Orca built-in skills | Per-file state `unchanged / clean-update / modified / unowned`; modified files are badged and left out of updates | `docs/research/editable-builtin-and-default-preset-setting-2026-12-07.md` (source re-grepped there) | certain |

**Recommendation.** Mark modified built-in items (blue name, matching JetBrains, or a small dot if blue clashes with the theme's link colour); put "Restore default" in the context menu of modified built-in items only, and "Restore deleted defaults" on the built-in mount row menu.

**Confidence.** likely.

---

## O22 — Kind icon set (fig 2)

**Question.** Icon source and distinctness; per-kind colour or not.

**Cases.**

| Tool | Behaviour | Source | Confidence |
|---|---|---|---|
| VS Code | Two separate systems: "These icons are product icons as opposed to file icons"; "The Codicon library contains all the icons used in VS Code views". Product icons are monochrome; file icons (Seti) are coloured per file type | https://code.visualstudio.com/api/references/icons-in-labels | certain (product vs file icons); Seti colours = unverified |
| Unreal | Per-asset-type colour strip on thumbnails | content-browser-settings page has no such text | unverified (memory) |
| This repo | `lucide-react` is a dependency (`package.json:32`); it ships `folder`, `folder-symlink`, `file-text`, `file-cog`, `sparkles`, `webhook`, `package`, `sliders-horizontal`, `trash-2` | `node_modules/lucide-react/dist/esm/icons` | certain |

**Recommendation.** One monochrome lucide icon per kind (e.g. folder → `folder`, instruction → `file-text`, skill → `sparkles`, hook → `webhook`, settings → `file-cog` or `sliders-horizontal`, preset → `package`, link → `folder-symlink`, trash → `trash-2`), no per-kind colour — colour is already used for state (⛔ red, ⚠ yellow, grey = excluded, blue = modified per O21), so kind colours would collide. Game-dev analogy: this is closer to Unity's monochrome type icons than to Unreal's coloured type strips.

**Confidence.** likely (icon names are proposals; check shapes at 16 px before freezing).

---

## O23 — Action labels (fig 3, 12)

**Question.** Reveal-style wording; relocate wording.

**Cases.**

| Tool | Label | Source | Confidence |
|---|---|---|---|
| VS Code | `nls.localize('revealInSideBar', "Reveal in Explorer View")` (and "Reveal in Files View" in the Agents window) | `microsoft/vscode src/vs/workbench/contrib/files/browser/fileActions.contribution.ts` | certain |
| Spacedrive | "Reveal in Finder" (`Settings/pages/GeneralSettings.tsx:133`), "Show in Finder" (`components/Inspector/variants/FileInspector.tsx:994`) | local clone | certain |
| Unreal | "Browse to Asset" (Ctrl+B) | doc page fetched had no such text | unverified |
| JetBrains | "Select In…" (Alt+F1) | doc page fetched had no such text | unverified |

**Recommendation.** "Go to location" → **"Reveal in Library"** (VS Code "Reveal in <view>" form; reads correctly from the graph and the agent slot). Keep "Show in reference graph" (same "Show in <place>" family as "Show in Finder"). Keep "Change folder…" — no relocate precedent was found this round.

**Confidence.** likely.

---

## O24 — Slot / window titles (fig 1)

**Question.** Pick one separator for "Library 1", "정리봇 · Presets", "리뷰봇 — Launch blocked", "Launch notice · 정리봇".

**Cases.**

| Tool | Form | Source | Confidence |
|---|---|---|---|
| VS Code | `window.title` default `${dirty}${activeEditorShort}${separator}${rootName}${separator}${profileName}${separator}${appName}` — subject first, one separator token throughout | `docs/research/window-naming-titlebar-2026-10-17.md` row ③-b | likely; default separator " - " = unverified (fetch 429) |
| Chrome | "<active tab> - Google Chrome" | same file row ③-a | likely |
| Microsoft title bar guidance | No order or separator prescribed | same file row ③-e | certain |
| Our earlier decision | OS window title "<active tab name> - Engram" | same file line 53 | certain (decided) |

**Recommendation.** Inside slot/tab names use one separator " · " and put the subject first: "정리봇 · Presets", "리뷰봇 · Launch blocked", "정리봇 · Launch notice". Keep " - " only before the app name in OS window titles (e.g. "리뷰봇 · Launch blocked - Engram"), so the two levels don't use the same mark.

**Confidence.** uncertain (no convention prescribes the separator; this is a consistency choice following the subject-first pattern).
