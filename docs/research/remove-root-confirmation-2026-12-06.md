# Remove a registered root: confirm or not? (light)

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-06 |
| Feeds | S25 mount Remove (library tree) |
| Budget | ~11 fetches (GitHub raw API rate-limited mid-run; some items left unconfirmed) |

## Conclusion

There is **no single convention**. What we could confirm splits like this:

- **List-style "unregister" actions, where the item is easy to add back** (VS Code workspace folder, Obsidian vault list): **no confirmation found**. Official docs describe only the command; VS Code source shows the palette action removes the folder directly, with no dialog.
- **Structural removes that break things that depend on the item** (JetBrains module, content root): **confirm with a plain OK/Cancel**. The text says what is removed and that **no files are deleted**. It does **not** list dependents. IntelliJ quietly removes other modules' dependencies on the removed module.
- **Naming dependents ("N projects reference this") in the dialog: not found in any tool checked.** Treat it as unconfirmed, not as common practice.

Interpretation for S25 (not a sourced fact): a mount Remove leaves presets/agents with "missing, skipped" references. That puts it closer to the JetBrains case (dependents break) than to VS Code (nothing downstream). The light-weight precedent is a short confirm that says "No files will be deleted". Adding a dependent count would go beyond the precedents found; it is optional, not a convention. The no-confirm precedents (VS Code, Obsidian) only cover cases with no downstream breakage. Because S25 references come back when the folder is added again, an undo/toast instead of a dialog is also defensible. Confidence: likely, not certain.

## Per tool

| Tool / action | Confirms? | Mentions dependents? | Evidence |
|---|---|---|---|
| VS Code — Remove Folder from Workspace | **No** (certain for the command-palette action; the explorer context-menu command was not verified) | No | Source below; docs mention only the command |
| JetBrains — Remove/Detach Module | **Yes**, OK/Cancel | **No**; dependencies on the module are removed silently | Source below |
| JetBrains — Remove content root | **Yes** (prompt string exists) | No | Source below |
| Visual Studio — Remove project from solution | Unconfirmed (only third-party pages say "click OK on the confirmation dialog") | Unconfirmed | Only old official docs found |
| Lightroom Classic — Remove folder | Unconfirmed (Adobe help returned 403) | Unconfirmed | — |
| Obsidian — Remove from vault list | No confirmation in the docs (behaviour unconfirmed) | No | Docs below |
| Steam — remove library folder / drive | Unconfirmed; community reports say the folder must be empty first (a block, not a confirm) | n/a | Community only |
| Windows Library — Remove location | Unconfirmed | No | Third-party only |
| Unreal Engine — plugin / content mount | Not researched (out of budget) | — | — |

### VS Code
- Docs: "You can remove a folder from a Workspace with the Remove Folder from Workspace context menu command." No confirmation is mentioned. https://code.visualstudio.com/docs/editing/workspaces/multi-root-workspaces
- Source, `RemoveRootFolderAction` (`workbench.action.removeRootFolder`), `run`: picks a folder and then calls `await workspaceEditingService.removeFolders([folder.uri]);`. No `dialogService.confirm` call. https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/actions/workspaceActions.ts
- Unconfirmed: the explorer context-menu handler (`REMOVE_ROOT_FOLDER_COMMAND_ID` in `src/vs/workbench/contrib/files/browser/fileCommands.ts`). We could not read it because of rate limiting.

### JetBrains IntelliJ Platform
- `ModuleDeleteProvider.kt`: `Messages.showOkCancelDialog(getConfirmationText(names, ...), dialogTitle, CommonBundle.message("button.remove"), ...)`; `if (ret != Messages.OK) return`. After that, `removeDependenciesOnModules(moduleNamesToDelete, otherModuleRootModels.values)` runs. Dependents are fixed silently and not named in the dialog. https://github.com/JetBrains/intellij-community/blob/master/platform/lang-impl/src/com/intellij/openapi/roots/ui/configuration/actions/ModuleDeleteProvider.kt
- `ProjectBundle.properties`:
  - `module.remove.confirmation.prompt=Remove {1, choice, 1#module|2#modules} {0} from the project?\nNo files will be deleted.`
  - `project.remove.confirmation.prompt=Would you like to detach the {1, choice, 1#project|2#projects} {0}?`
  - `module.paths.remove.content.prompt=Remove content root \"{0}\"?`
  https://github.com/JetBrains/intellij-community/blob/master/platform/ide-core/resources/messages/ProjectBundle.properties
- Project Structure dialog (`ModulesConfigurator.java`, `JavaUiBundle.properties`): `showYesNoDialog` with `module.remove.confirmation=Remove {1, choice, 1#module ''{0}''|2#{1} modules} from the project?\nNo files will be deleted on disk.`. Removing the last module has its own message (`module.remove.last.confirmation`). https://github.com/JetBrains/intellij-community/blob/master/java/idea-ui/src/com/intellij/openapi/roots/ui/configuration/ModulesConfigurator.java

### Visual Studio
- VS 6.0 docs: "The project will be removed from the current solution; it will not be deleted however, and can still be used in other solutions." https://learn.microsoft.com/en-us/previous-versions/visualstudio/visual-studio-6.0/aa238750(v=vs.60)
- Current dialog text and any warning about project references: unconfirmed. The current Learn page on solutions and projects does not cover it.

### Lightroom Classic
- Unconfirmed. The Adobe help page returned 403. Julieanne Kost's 2024 post covers removing and deleting photos only; the photo dialog is "Delete the selected master photo from disk, or just remove it from Lightroom (Classic)?". https://jkost.com/blog/2024/06/removing-and-deleting-photographs-in-lightroom-classic.html

### Obsidian
- "Removing a vault only removes it from the vault list." The steps end at "Select **Remove from list**." No confirmation is mentioned. https://obsidian.md/help/manage-vaults

### Steam, Windows Library
- Unconfirmed; only community and third-party sources were found. Steam: users report that a library folder must be empty before it can be removed. https://steamcommunity.com/discussions/forum/1/3543798390527890210/ . Windows: the original folder is not deleted (third-party). https://www.tenforums.com/tutorials/8834-remove-included-folder-library-windows-10-a.html
