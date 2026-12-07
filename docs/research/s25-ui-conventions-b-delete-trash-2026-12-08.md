# S25 UI conventions — branch B: delete / confirm dialogs / trash

| Status | Date | Feeds |
|---|---|---|
| Light | 2026-12-08 | S25 spec-brief branch B (O7–O14) |

Sources: VS Code source (microsoft/vscode, main, fetched 2026-12-08), Spacedrive local clone (`I:/Engram_Workspace/opensource/spacedrive/packages/interface/src`), vendor docs. Anything marked **(미확인)** is from memory and was not verified in this pass. Unreal's Delete Assets dialog could not be confirmed from the official docs pages fetched (no hit for "referenc" or "delete" in the Content Browser and Asset Management pages), so every Unreal claim below is 미확인.

## O7 — Delete of an unreferenced item: confirm or not

**Question.** Should moving an unreferenced item to the app trash ask first?

**Cases.**
- VS Code asks by default and lets the user turn it off. `files.contribution.ts`: `'explorer.confirmDelete': { ... "Controls whether the Explorer should ask for confirmation when deleting files and folders." 'default': true }`. The trash dialog carries a checkbox: `fileActions.ts` `checkbox: { label: nls.localize('doNotAskAgain', "Do not ask me again") }`; ticking it runs `updateValue(CONFIRM_DELETE_SETTING_KEY, false)`.
- VS Code's dialog detail says what happens: "You can restore this file from the Recycle Bin." (Windows) / "...from the Trash." The primary button is named for the action: "Move to Recycle Bin" / "Move to Trash". The permanent-delete path has no checkbox and always asks (`fileActions.ts`, the `// Confirm for deleting permanently` branch).
- Spacedrive's explorer is trash-first with a restore view ("restore through undo", `routes/trash/index.tsx` header comment); I did not find a confirm in the paths I searched, only the trash view's confirm for emptying (not a full audit).
- Windows 10+ Explorer deletes to the Recycle Bin without a prompt by default (미확인). Obsidian "Obsidian trash" / "System trash" options exist (`obsidianmd/obsidian-help` Manage notes.md) with no confirm mentioned there.

**Recommendation.** Keep as drawn: no dialog for an unreferenced item because the item is recoverable from the trash; ask only when references would break (O8) and always when deleting permanently. Convention: confirm tracks irreversibility; VS Code's default-on confirm is the outlier, and even it offers opt-out.

**Confidence.** Medium (trash-without-confirm is common but not universal; VS Code does the opposite by default).

## O8 — Referenced-delete dialog layout

**Question.** Button set, labels, default button, long-list cap for "Delete X? Referenced by ...".

**Cases.**
- JetBrains Safe Delete: "Before IntelliJ IDEA deletes a file or a symbol, it searches for usages and if they are found, IntelliJ IDEA lets you check them ... it displays the Usages Detected dialog" (https://www.jetbrains.com/help/idea/safe-delete.html). The button names in that dialog ("View Usages", "Delete Anyway", "Cancel") are 미확인.
- VS Code list cap: `dialogs.ts` `const MAX_CONFIRM_FILES = 10;` then "...{0} additional files not shown". Dialog button = verb of the action ("Move to Trash", "Delete Permanently", "Retry"), message names the target, detail explains recoverability.
- VS Code also uses a warning dialog before deleting files with unsaved changes: "You are deleting {0} with unsaved changes. Do you want to continue?" / detail "Your changes will be lost if you don't save them." (`fileActions.ts`).
- Unreal Delete Assets shows referencers with Force Delete / Replace References (미확인).

**Recommendation.** Keep the three buttons ([Cancel] [Move and remove references too] [Move to trash]); button labels are verb phrases, which matches VS Code. Change: (1) cap the reference list at about 10 rows then "...N more" (VS Code `MAX_CONFIRM_FILES = 10`), or make the list scroll; (2) make Cancel the default/focused button because the safe choice should win on Enter (no source found for the default-button rule, design judgement); (3) drawing it as a window-covering overlay is not required by any case; a centered modal is the common form (VS Code, JetBrains).

**Confidence.** Medium for labels and list cap (source-backed), low for default focus (judgement).

## O9 — Detach confirm with "Don't ask again"

**Question.** When does removal from a list deserve a confirm, and how does "don't ask again" work and reset?

**Cases.**
- VS Code: checkbox "Do not ask me again" appears only on the recoverable (trash) delete; it writes the setting `explorer.confirmDelete = false` explicitly, so it can be reset in Settings (`files.contribution.ts`, `fileActions.ts`). Permanent delete shows no checkbox.
- VS Code undo prompts follow the same idea with a level setting: `explorer.confirmUndo` enum verbose / default / light ("Explorer will prompt before destructive undo operations.").
- JetBrains "Do not ask again" checkboxes are reset in Settings (미확인 which page).

**Recommendation.** Keep as drawn: checkbox on a reversible action only, label "Do not ask me again" (VS Code wording; "Don't ask again" is equivalent), and add one setting that holds the choice so it can be turned back on (e.g. "Confirm before detaching a preset", default on). Never put the checkbox on an irreversible action.

**Confidence.** High for the mechanism (code), medium for exact wording.

## O10 — Restore name collision

**Question.** Ask vs auto-rename vs Replace/Skip/Keep both.

**Cases.**
- VS Code paste/duplicate: `explorer.incrementalNaming` default `'simple'`; "disabled" = "If two files with the same name exist you will be prompted to overwrite the existing file." So default is auto-rename without asking (`files.contribution.ts`).
- Spacedrive restore is an undo of the trash job through an undo dialog (`routes/trash/index.tsx`, `openUndo({ job, label: "trashing ..."`); I did not find collision handling in the files read (unknown).
- Windows Recycle Bin restore onto an existing name shows a replace/skip/keep-both style dialog (미확인). macOS Put Back asks about the conflict (미확인).

**Recommendation.** Keep as drawn (ask, with [Cancel] [Restore as <new name>]) and do not add Replace: restore is a safe operation and Replace would overwrite a live item. Auto-rename without asking is also conventional (VS Code default) and lower friction; choose it if a dialog on a rare case is considered noise. Show the exact new name in the button (drawn already).

**Confidence.** Low-medium (no source for restore-specific behaviour; auto-rename vs ask both have precedent).

## O11 — Copy naming and spacing

**Question.** One rule for Duplicate and restore-collision names, with spacing.

**Cases.**
- VS Code simple mode, `fileActions.ts` `incrementFileName`: "name copy 5(.txt) => name copy 6(.txt)", "name copy(.txt) => name copy 2(.txt)", "name(.txt) => name copy(.txt)". The extension stays at the end, a space precedes the suffix and the number.
- VS Code smart mode: "file.txt=>file.1.txt", "1.txt=>2.txt".
- Windows Explorer "name - Copy", "name - Copy (2)" and macOS Finder "name copy", "name copy 2" (both 미확인). Unreal Duplicate suffix scheme 미확인.

**Recommendation.** Always put a space before the suffix, so the drawn "원래 이름(1)" (no space) changes. Use one incrementer for Duplicate, paste collisions and restore collisions: "<name> copy", then "<name> copy 2" (VS Code simple, source-backed; also the macOS form per memory). If "copy" reads wrong for a restored item, the equally spaced fallback is "<name> (2)" for restore only, but that is two rules.

**Confidence.** Medium (VS Code source-verified; Windows/macOS 미확인).

## O12 — Trash view layout

**Question.** Columns, grouping, date format, label for unrestorable rows.

**Cases.**
- Spacedrive trash list (`routes/trash/index.tsx`): flat list "newest first"; per row name, "was in {parent} · {new Date(trashed_at).toLocaleString()} · folder|size", button "Put back"; row `opacity-50` and button disabled when `!item.present`, text " · no longer in the trash". Empty text: "Nothing Spacedrive trashed is waiting."
- Windows Recycle Bin columns Name, Original Location, Date Deleted, Size, Item type, Date modified (미확인, memory).
- Notion trash is a flat searchable list with filters (docs page https://www.notion.com/help/duplicate-delete-and-restore-content mentions "Find pages in Trash"; column detail not read). Google Drive trash is a flat list (layout not read).
- JetBrains Local History groups by change events (https://www.jetbrains.com/help/idea/local-history.html: "restore deleted files, bring back separate changes"); grouping by deletion batch in a trash view I found in no case.

**Recommendation.** Keep columns Name | Original location | Deleted, sorted newest first. Drop the per-mount top grouping if a flat list reads fine; keep batch headers only for multi-item deletes (the batch is the restore unit here), since no mainstream trash groups by batch. Change dates "11-28 14:02" (no year) to the locale full date-time as Spacedrive does (`toLocaleString()`), or add the year when it differs from the current year. Unrestorable rows: dim the row, disable Restore, and say why in text ("no longer in the trash" pattern).

**Confidence.** Medium for columns and dim-with-reason, low for dropping grouping (own design call).

## O13 — Trash auto-purge

**Question.** Adopt 30-day purge, make it a setting, or none?

**Cases.**
- Notion: "By default, pages stay in Trash for 30 days. ... After that, the page is permanently deleted" (https://www.notion.com/help/duplicate-delete-and-restore-content).
- Google Drive: "Files you move to the Trash are deleted forever after 30 days." (https://support.google.com/drive/answer/2375102).
- Obsidian offers a `.trash` folder in the vault with no retention mentioned (obsidian-help Manage notes.md). Spacedrive trash view has only manual "Empty the trash" (+ "Remove for good" confirm); I saw no purge setting in the files read.
- Apple Photos 30 days: already in docs/research/in-app-trash-access-practice-2026-10-20.md (not re-checked).
- Local History in JetBrains has a retention period and size cap ("retention period and maximum size", local-history doc).

**Recommendation.** Not drawn, and the existing rule is human-only emptying (R18). Keep no auto-purge for now; the 30-day purge is a cloud-service convention that exists to bound server storage, while local tools with a vault trash (Obsidian, Spacedrive) do not purge. If added later, make it a setting off by default.

**Confidence.** Medium (facts source-verified; the recommendation is a product decision).

## O14 — Undo of file operations

**Question.** Ctrl+Z after move / rename / delete in the library tree.

**Cases.**
- VS Code: `'explorer.enableUndo'` default true, "Controls whether the Explorer should support undoing file and folder operations."; delete dialog detail "You can restore this file using the Undo command."; undo label "Delete {0}"; `MAX_UNDO_FILE_SIZE = 5000000; // 5mb` (undo of a delete restores content up to 5 MB, and for folders/unknown types the dialog says "This action is irreversible!").
- Spacedrive: trash restore is done by undoing the trash job (`routes/trash/index.tsx`).
- JetBrains Local History restores deleted files independently of VCS (local-history doc).
- Windows Explorer Ctrl+Z undoes delete/move/rename (미확인 — memory). Unreal undo of asset deletes: 미확인.

**Recommendation.** Not drawn; add one line to the brief rather than a figure: Ctrl+Z right after Delete/Move/Rename reverses it (delete = same as Restore). If scope is too large for v0.5, state "no undo; use Trash" explicitly so the omission is a decision. Folder/package deletes should stay restorable from the trash, not only by undo.

**Confidence.** Medium (VS Code, Spacedrive source-verified; rest 미확인).

---
이번에 가장 비쌌던 작업: VS Code fileActions.ts / files.contribution.ts 원문 취득 및 해당 구간 grep (Unreal 공식 문서는 Delete Assets 대화상자 내용을 찾지 못함).
