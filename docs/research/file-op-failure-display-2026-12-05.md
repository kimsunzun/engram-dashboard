# File operation failure — what file trees show (light)

| Item | Value |
|---|---|
| Status | light — 1 collector (source code: VS Code, IntelliJ, Nautilus; docs), main spot check pending none · 2026-12-05 · feeds S25 PRD OD8 (long-operation cue and failure) |
| Conclusion | Apps show a failure as one short line: the operation and the file name/path, with the OS/library error text passed through unchanged (no per-cause guidance, no code-to-advice mapping). Drag-move and delete failures use a modal, paste and rename failures a toast (VS Code). No app shows "N moved, M left" after a failure; multi-file managers (Nautilus, Explorer) stop at the failing item and ask. Buttons: Retry/Try Again and Cancel; Skip only when items remain; VS Code gives only OK for drop/paste failures. Explorer buttons, Finder dialog, Obsidian placement 미확인. |

## Collector notes
# File-operation failure UX in mainstream file trees — convention collect (light)

Question: when move / copy / delete / rename fails in a file tree, where is the message shown, does it name the exact cause, does it report partial progress, and which actions does it offer?

## Bottom line
- Every app checked uses ONE short message: "<verb> failed for <file/folder> + the raw OS or library error text". None writes cause-specific guidance (no "close app X, then try again" style help texts written per cause). Windows Explorer is the only exception, and only for the lock case ("open in another program") — that text comes from the OS shell, not from an app.
- Placement: a modal dialog for drag-drop move or delete (VS Code, IntelliJ, Nautilus, Explorer, Finder); a toast/notification for paste and rename (VS Code). Inline-on-the-row text is used only to validate a name BEFORE the operation runs (VS Code rename input box), never for a failure after the operation.
- Exact cause: yes, but passed through as-is — the file name or path plus the underlying error string (Node errno text such as "EPERM: operation not permitted, rename ..." in VS Code, the GIO error->message in Nautilus, the IOException message in IntelliJ, the numeric error code in Finder). Nobody maps errno values to friendly per-cause explanations.
- Partial progress ("N moved, M left"): no app checked shows a count summary after a failure. Multi-file engines (Nautilus, Explorer) instead stop on the failing item and ask about it (Skip / Skip All / Retry / Cancel). VS Code applies one bulk edit and shows a single error.
- Actions: Retry/Try Again + Cancel is the usual set; Skip / Skip All is added only when more items are left in a multi-file job. VS Code: Retry (delete, rename), "Delete Permanently" when moving to the trash fails, no Retry for a failed drop or paste.

## Evidence

### VS Code (source, microsoft/vscode main)
File: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/fileActions.ts
- Delete failure → modal confirm dialog. Comment at line 222: `// Handle error to delete file(s) from a modal confirmation dialog`. If deleting to the trash failed: `"Failed to delete using the Recycle Bin. Do you want to permanently delete instead?"` with button `"&&Delete Permanently"`; otherwise `errorMessage = toErrorMessage(error, false); primaryButton = ... "&&Retry"` (lines 227–232). The message is the raw error text; no added guidance.
- Rename failure → notification with Retry: `function onErrorWithRetry(...) { notificationService.prompt(Severity.Error, toErrorMessage(error, false), [{ label: nls.localize('retry', "Retry"), run: () => retry() }]` (lines 893–896, used at line 966).
- Paste (copy/cut) failure → plain error toast: `notificationService.error(toErrorMessage(e, false));` (line 1283). No Retry, no counts.
- Rename name validation (before the operation) is shown inline on the row input box, Severity.Error, e.g. `"A file or folder **{0}** already exists at this location. Please choose a different name."` (line 743), `"The name **{0}** is not valid as a file or folder name..."` (line 754).
File: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/views/explorerViewer.ts
- Drag-drop move/copy failure → error dialog: `} catch (error) { this.dialogService.error(toErrorMessage(error)); }` (lines 1833–1834). Only OK, no Retry.
File: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/platform/files/common/fileService.ts
- The message names source and target paths plus the provider error: e.g. `"Unable to move/copy '{0}' because target '{1}' already exists at destination."` (line 1020); `"Unable to write file '{0}' ({1})"` with `ensureFileSystemProviderError(error).toString()` (line 430). OS errors (EPERM/EBUSY) reach the user as Node's errno text — format seen in user reports, exact text for a move failure 미확인 by a live run.
File: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/files/browser/fileImportExport.ts
- Import of dropped files: a count-free summary toast `"Some or all of the dropped files could not be accessed for import."` (line 561) — closest thing to partial-failure reporting, and it gives no N/M.

### JetBrains IntelliJ Platform (source, intellij-community master)
- Copy: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/lang-impl/src/com/intellij/refactoring/copy/CopyFilesOrDirectoriesHandler.java — `catch (final IncorrectOperationException | IOException ex) { Messages.showErrorDialog(project, ex.getMessage(), RefactoringBundle.message("error.title")); }` (lines 285–286). Modal error dialog, raw exception message, OK only.
- Move: https://raw.githubusercontent.com/JetBrains/intellij-community/master/platform/lang-impl/src/com/intellij/refactoring/move/moveFilesOrDirectories/MoveFilesOrDirectoriesUtil.java — IOException is wrapped (`throw new IncorrectOperationException(e);`, lines 83–84) and shown with `CommonRefactoringUtil.showErrorMessage(RefactoringBundle.message("error.title"), message, "refactoring.moveFile", project);` (line 255); fallback text `"cannot.perform.refactoring"` when the message is empty. Pre-checks throw short plain texts such as `"Cannot place directory into itself."` (line 383).

### GNOME Files / Nautilus (source, gitlab.gnome.org main)
File: https://gitlab.gnome.org/GNOME/nautilus/-/raw/main/src/nautilus-file-operations.c
- Copy failure: heading `"Failed to Copy “%s”"`, body `"There was an error copying the file into %s."`, details `error->message` (lines 4802–4805), shown via `show_skip_dialog` (modal, the job pauses). Move: `"Failed to Move “%s”"` / `"There was an error moving the file into %s."` (line 5374).
- Actions: `responses = RESPONSE_CANCEL`; Skip added only if `total_operations > 1`; Skip All added only when more files remain (lines 871–878). Some paths also offer `RESPONSE_SKIP | RESPONSE_SKIP_ALL | RESPONSE_RETRY` (lines 2587, 2695). No N-of-M summary after the fact.

### Windows File Explorer (Microsoft docs)
- IFileIsInUse: https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifileisinuse — "When an application attempts to access a file and finds that file already in use, it can use the methods of this interface to gather information to present to the user in a dialog box." Explorer's "File In Use" dialog can name the app holding the file (GetAppName) and offer to switch to / close it. This is the one case where a cause-specific hint appears, and the OS supplies it.
- Message text (KB 2025703, Microsoft archive blog): https://learn.microsoft.com/en-us/archive/blogs/fixit4me/renaming-a-network-folder-in-windows-7-explorer-fails-with-the-action-cant-be-completed — "The action can't be completed because the folder or a file in it is open in another program. Close the file or folder and try again."
- The "Try Again / Skip / Cancel" buttons of that dialog: widely reported in Microsoft Q&A and community threads (e.g. https://learn.microsoft.com/en-us/answers/a/211981), but no official Microsoft doc page listing them was found — 미확인 at the doc level.
- SHFILEOPSTRUCT: https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-shfileopstructa — the shell engine shows its own error dialogs unless `FOF_NOERRORUI` ("Do not display a dialog to the user if an error occurs"); the only result for partial work is the boolean `fAnyOperationsAborted` ("TRUE if any file operations were aborted before they were completed"), not a count.

### macOS Finder
- Message form "The operation can’t be completed because … (error code -36)" is widely reported (Apple Community: https://discussions.apple.com/thread/251631450, https://discussions.apple.com/thread/255928856; Apple developer forum https://developer.apple.com/forums/thread/64307). The numeric code is shown without an explanation. No official Apple Support page documenting the dialog or its buttons was found — 미확인 at the doc level.

### Obsidian
- No official doc on file-tree operation failure UI found. Forum reports show raw Node error text surfacing to users (e.g. "Error: EPERM: operation not permitted", https://forum.obsidian.md/t/cant-rename-vault-error-eperm-operation-not-permitted/44395) and a generic "unknown reason" failure (https://forum.obsidian.md/t/fail-to-rename-folder-unknown-reason/90233). Placement (Notice toast vs modal) 미확인.

## Implication for the design question
Convention = one short line: what failed (operation + item name) + the underlying error text, in a dialog or toast, with Retry (and Skip only for multi-item jobs). Per-cause friendly guidance text and an "N moved, M left" summary are not mainstream practice; dropping them matches VS Code, IntelliJ and Nautilus.

