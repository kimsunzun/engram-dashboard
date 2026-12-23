# S25 UI conventions — branch A: editor save model (O1–O6)

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-08 |
| Feeds | S25 spec-brief (docs/process/S25-preset-library/spec-brief.html) branch A — figures 5, 6, 7 |
| Inputs | convention-worklist.md branch A table; VS Code source (raw.githubusercontent.com/microsoft/vscode/main, fetched 2026-12-08); VS Code / JetBrains / Unity / Epic docs; local OSS clone vibe-kanban |

Marking: **verified** = quoted from source code or official docs below. **secondary** = non-official pages (blogs, gists, forums). **unverified (미확인)** = from memory, not checked this round — do not rely on it without checking.

Summary

| id | Recommendation | Confidence |
|---|---|---|
| O1 | Keep ● beside the name and add it to the slot tab; Ctrl+S saves; keep Save as the one header button (Unreal asset-editor toolbar); move Revert into a menu ("Revert File") | likely |
| O2 | Drafts survive a crash **and** a normal quit with no prompt (hot exit default) — widen note 1 | likely |
| O3 | VS Code wording and Save / Don't Save / Cancel; ask on closing the editor slot / pop-out / its last window, not on choosing another preset (keep the draft, mark the row ●); several drafts → one dialog with a list + Save All | likely (wording certain) |
| O4 | Keep one component with two modes — the signal is the presence or absence of ● and Save (VS Code Settings UI vs text editor); do not add extra chrome | likely |
| O5 | Keep the text chip; make it clickable → small menu with three choices and a ✓, and repeat it in the row's right-click menu | uncertain (no direct precedent) |
| O6 | Replace the always-visible path input with an "Add folder…" button that opens the folder picker; rows edit in place; missing path = the same ⚠ look as a missing mount | likely |

---

## O1 — Editor header buttons (fig 5)

**Question.** The drawing has "리뷰어.yaml ●" plus header buttons [Save] [Revert]. Convention for the dirty marker, the save action, where Revert lives, and whether the slot tab also shows ●.

**Cases**

1. **VS Code** (verified). Docs, https://code.visualstudio.com/docs/editing/codebasics: "By default, VS Code requires an explicit action to save your changes to disk, ⌘S (Windows, Linux Ctrl+S)." and "When an editor has unsaved changes, a dot indicator is displayed in the editor tab," and "the Explorer view shows a badge indicating the number of unsaved files." Revert File is a command, not a button — `src/vs/workbench/contrib/files/browser/fileActions.contribution.ts`: `appendToCommandPalette({ id: REVERT_FILE_COMMAND_ID, title: nls.localize2('revert', "Revert File"), ...`, also in `MenuId.OpenEditorsContext` (group `2_save`, precondition `OpenEditorsDirtyEditorContext`) and `MenuId.MenubarFileMenu` ("Re&&vert File"). No editor-title button.
2. **JetBrains IntelliJ** (verified). https://www.jetbrains.com/help/idea/saving-and-reverting-changes.html: "IntelliJ IDEA automatically saves changes that you make in your files." Optional tab marker: "the tab of the file in which you have unsaved changes will be marked with a blue dot." (screenshot alt text says "asterisk"). Revert = Ctrl+Z / Local History; no Save or Revert button.
3. **Unreal Engine asset editors** (partly verified). Blueprint editor toolbar doc, https://dev.epicgames.com/documentation/en-us/unreal-engine/toolbar-in-the-blueprints-visual-scripting-editor-for-unreal-engine: Save button "Saves the current Blueprint." — so a pane-level Save button is the Unreal convention for an asset editor docked like a tab. The "*" on the asset-editor tab and on Content Browser thumbnails: **unverified (미확인)** — Epic doc pages rendered empty to the fetcher; a web search summary cites a 4.27 doc for an asterisk on toolbar icons, not checked. No Revert button on the Blueprint toolbar is documented on that page; Content Browser "Revert" for unsaved assets is **unverified**.

**Recommendation.** Keep "●" beside the name and also put ● on the slot tab (VS Code tab dot; the Library slot is the "tab" here). Ctrl+S saves. Keep **Save** as the single header button — it is defensible as the Unreal asset-editor toolbar convention and the user base includes Unreal users; drop the **Revert** button and offer "Revert" in the editor's 「…」 menu and the tab right-click menu (VS Code puts Revert File only in menus, gated on dirty).

**Confidence.** likely (VS Code/JetBrains verified; Unreal tab "*" unverified).

## O2 — Draft survives a crash (fig 5, note 1)

**Question.** Draft lives in a shell-side file and returns with ● after a crash. Convention: survive crash only, or also a normal quit without asking?

**Cases**

1. **VS Code hot exit** (verified). `src/vs/workbench/contrib/files/browser/files.contribution.ts`: `'default': HotExitConfiguration.ON_EXIT`; description "[Hot Exit] controls whether unsaved files are remembered between sessions, allowing the save prompt when exiting the editor to be skipped." and for `off`: "Disable hot exit. A prompt will show when attempting to close a window with editors that have unsaved changes." Docs: "By default, VS Code remembers unsaved changes to files when you exit." Crash side: `src/vs/workbench/services/workingCopy/common/workingCopyBackupTracker.ts` — "Since we always schedule a backup, even when auto save is on", `DEFAULT_BACKUP_SCHEDULE_DELAYS = { ['default']: 1000, ['delayed']: 2000 }` — backups are written ~1 s after each change, which is what survives a crash. (That backups are restored after a crash when hot exit is off: unverified.)
2. **Sublime Text** (secondary). Default-settings comments copied in gists/forums: `"hot_exit": "always"` is the default; other values `only_on_quit`, `disabled`. Official page https://www.sublimetext.com/docs/settings.html only names `hot_exit` as an example setting.
3. **JetBrains** (verified, different model). Autosave — "IntelliJ IDEA automatically saves changes that you make in your files." — so there is no draft to keep; nothing to restore.

**Recommendation.** Widen note 1: the draft survives a crash **and** a normal app quit, with no prompt at quit (hot exit default in VS Code and Sublime). Write the draft file shortly after each change (VS Code: ~1 s debounce). Optionally a setting to turn it off, which then brings back the quit prompt (VS Code `files.hotExit: off`).

**Confidence.** likely.

## O3 — Unsaved-changes prompt (fig 5)

**Question.** Wording and buttons; which actions ask (tab ✕, slot close, choosing another preset, pop-out ✕); several dirty presets on window close.

**Cases**

1. **VS Code** (verified). `src/vs/workbench/services/dialogs/browser/abstractFileDialogService.ts` `doShowSaveConfirm`: message "Do you want to save the changes you made to {0}?" / "Do you want to save the changes to the following {0} files?"; detail "Your changes will be lost if you don't save them." (multi-file prepends the file names list); buttons "&&Save" or "&&Save All", "Do&&n't Save", and Cancel. Selection switching does not ask: `src/vs/workbench/browser/parts/editor/editorGroupView.ts` `onDidChangeEditorDirty`: "// Always show dirty editors pinned" → `this.pinEditor(editor)` — a dirty preview editor is pinned, so opening another file opens a new tab instead of replacing (and losing) the dirty one. Docs (userinterface): preview "reuses an existing tab" and "When you start editing the file … a new tab is dedicated to that file."
2. **vibe-kanban** (verified, local clone). `packages/web-core/src/shared/dialogs/settings/SettingsDialog.tsx` `handleCloseWithConfirmation` asks only when the dialog closes with `isDirty`; strings in `src/i18n/locales/en/settings.json`: title "Unsaved Changes", message "You have unsaved changes. Are you sure you want to close without saving?", buttons "Discard Changes" / "Keep Editing"; inline bar "• You have unsaved changes". Two buttons, no Save in the prompt.
3. **Unreal Editor** (unverified). Closing the editor shows a "Save Content" list of dirty packages with checkboxes and Save Selected / Don't Save (web search summary of Epic docs; pages did not render for checking).
4. **JetBrains Settings** (verified, different model): "click OK to apply the changes and close the dialog or click Apply to keep the dialog open." / "Click Cancel to discard the changes and close the dialog." — switching pages inside the dialog keeps pending changes (switching: unverified from the doc text).

**Recommendation.** Use VS Code wording and the three buttons: "Do you want to save the changes you made to 리뷰어.yaml?" / "Your changes will be lost if you don't save them." / [Save] [Don't Save] [Cancel], Save focused. Ask on: editor slot close, pop-out ✕, closing the last view of that draft. **Do not ask on choosing another preset** — keep the draft (it is already a file, O2) and mark the preset's tree/list row with ● (VS Code pins dirty editors; Explorer shows a dirty badge). With hot exit on (O2), app quit does not ask; if it does ask (hot exit off), one dialog lists all dirty presets with [Save All] [Don't Save] [Cancel].

**Confidence.** likely (wording certain; the no-prompt-on-switch rule is an inference from VS Code pinning).

## O4 — One editor, two save modes (fig 5, 6, 7)

**Question.** Library slot = draft + Save; agent preset slot and blocked window = applied at once, same component. Is mixing conventional, and how is the difference signalled?

**Cases**

1. **VS Code** (verified). Settings editor: "VS Code applies changes to settings directly as you change them." (https://code.visualstudio.com/docs/configure/settings), modified settings marked by "the colored bar on the left of the setting"; the same settings opened as settings.json is a text editor that needs Save (codebasics quote in O1). One product, same data, two surfaces; the signal is that the Settings UI has no dirty dot and no Save.
2. **Unity Inspector** (verified for marking). Prefab instance edits take effect on the instance at once and are marked: "Unity indicates overrides with a blue line on the left of the Inspector window." and "indicated in bold and with a blue line to the left of the property"; pushing to the asset is explicit: "select **Apply All** or **Revert All**." (https://docs.unity.com/en-us/engine/current/manual/working-with-gameobjects/prefabs/override/prefab-instance-overrides). Same Inspector component for asset and instance.
3. **Unreal** (unverified). Details panel edits on a placed actor apply immediately (level becomes dirty), while an asset editor holds changes until Save. Analogy: agent preset slot ≈ Details on a placed actor; library editor ≈ asset editor.
4. **JetBrains Settings** — OK/Apply/Cancel dialog (verified, O3) is the opposite pattern (everything pending).

**Recommendation.** Keep as drawn — one component, two modes, signalled only by the presence of ● + Save in the library slot and their absence in the agent slot (VS Code Settings UI vs settings.json; Unity Inspector instance vs asset). Do not add a "changes apply immediately" banner (no precedent found). Optional, Unity-style: a left accent bar on rows the agent changed vs the attached preset — only if that distinction exists in the model.

**Confidence.** likely.

## O5 — Backend tag on rows (fig 5, 6)

**Question.** Text tag "common / claude / codex" at row end; display (chip vs icon) and how to change it.

**Cases**

1. **rulesync** (verified in docs/research/per-agent-instructions-practice-2026-10-30.md): target is `targets: ["*"]` / `["claudecode"]` in file frontmatter — no UI precedent.
2. **VS Code language mode** (verified): "click on the language indicator - which is located on the right hand of the Status Bar." → "This will bring up the Select Language Mode dropdown where you can select another language for the current file." (https://code.visualstudio.com/docs/languages/overview). Text label that is itself the control for a per-item mode.
3. **Cursor rules** (unverified): rule editor shows a "Rule Type" dropdown (Always / Auto Attached / Agent Requested / Manual) per rule file.

**Recommendation.** Keep the text chip (three values; text beats an icon a reader must learn; colour per backend already drawn). Make the chip clickable → small menu "common / claude / codex" with ✓ on the current one; add the same as "Target ▸" in the row's right-click menu for keyboard users. Draw the menu once in fig 5.

**Confidence.** uncertain — no direct precedent for a per-row target chip; the click-label-to-pick pattern is from VS Code status bar.

## O6 — Folders section (fig 5)

**Question.** Rows "D:\work\shared-docs" × plus a path input + Browse. Convention for editing a path list: add, inline edit, validation, missing-path display.

**Cases**

1. **VS Code settings list widget** (verified). `src/vs/workbench/contrib/preferences/browser/settingsWidgets.ts`: `addButtonLabel: localize('addItem', "Add Item")`, `editActionTooltip: localize('editItem', "Edit Item")`, `deleteActionTooltip: localize('removeItem', "Remove Item")`; invalid rows get a class: "// Mark row as invalid if the key doesn't match propertyNames.pattern" → `rowElement.classList.add('invalid-key')`. A single "Add Item" button; the input appears only while adding/editing.
2. **Windows "Edit environment variable" (Path)** (secondary — not from Microsoft docs this round): list of rows with New, Edit, Browse…, Delete, Move Up, Move Down; Browse picks a folder so the user does not type separators.
3. **This app's own convention** (C8, library-tree-readonly-missing-root-look-2026-12-05): unusable path = ⚠ yellow + "(missing)" + reason tooltip.

**Recommendation.** Replace the always-visible path input with an "Add folder…" button that opens the OS folder picker (Browse); allow editing a row in place (double-click / F2 / pencil on hover) with typed paths validated on commit; show a missing or unreadable path with the same ⚠ + "(missing)" as a mount; keep × and ⋮⋮ (reorder only if order matters to the backend).

**Confidence.** likely.

---

## Not checked / gaps

- Unreal: tab "*", Content Browser unsaved marker, Save Content dialog buttons, Details panel apply-at-once — Epic doc pages rendered empty to the fetcher; all marked unverified.
- VS Code: whether backups are restored after a crash when `files.hotExit` is `off`.
- Sublime `hot_exit` values from secondary sources only.
- Orca (I:/Engram_Workspace/opensource/orca) has an editor with `isDirty` and an external-change banner (`components/editor/ExternalFileChangeBanner.tsx`) — relevant if a preset file changes on disk while a draft exists; not analysed here.
