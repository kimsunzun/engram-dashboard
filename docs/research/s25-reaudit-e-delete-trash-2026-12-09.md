# S25 re-audit branch E — delete, trash and naming

| Status | Date | Feeds |
|---|---|---|
| light | 2026-12-09 | S25 spec-brief re-audit, branch E (W15, W29, W30, W31, W32; W16 skipped, already fixed by ADR-0386) |

Every claim below is a quoted source line from the named file. Upstream files were read from `master` through raw.githubusercontent.com on 2026-12-09; Spacedrive is the local clone at `I:/Engram_Workspace/opensource/spacedrive`. Where no source was found, the section says so.

## Summary

| id | element | recommendation | confidence |
|---|---|---|---|
| W15 | Trash row menu | keep "Restore · Delete permanently", Restore first | high |
| W29 | Referenced-delete dialog | keep Cancel as the default (Enter deletes nothing); name the destructive button "Delete anyway"; group referrers under the item being deleted | high (default, label) · medium (grouping) |
| W30 | Trash grouping | change to a flat newest-first list with no "Deleted together" headers; restore a whole batch through Undo of that delete | high that the two peers checked do not group · medium that this is the norm |
| W31 | Restore collision | change to: no dialog; restore under a free name using the ADR-0386 rule (`name(1)`), and say the new name in the result line | medium |
| W32 | Mount whose trash cannot be read | no source found — keep simplest: one row per such mount with the reason, the rest of the list still shown | low |

## W15 — trash row menu and labels (figures 3, 11)

Drawing: Restore · Delete permanently (multi-select).

Cases:

1. **Nextcloud trashbin** — `apps/files_trashbin/src/files_actions/restoreAction.ts` (https://github.com/nextcloud/server/blob/master/apps/files_trashbin/src/files_actions/restoreAction.ts):
   `return t('files_trashbin', 'Restore')` · `order: 1,` · `inline: () => true,` · and it has `execBatch`, so it runs on a multi-selection.
2. **Nextcloud delete action in the trash view** — `apps/files/src/actions/deleteUtils.ts`: `// If we're in the trashbin, we can only delete permanently` → `if (view.id === 'trashbin' || !isTrashbinEnabled()) { return t('files', 'Delete permanently') }`; `apps/files/src/actions/deleteAction.ts`: `destructive: true,` `order: 100,`. So Restore (order 1) comes before Delete permanently (order 100).
3. **Spacedrive** — `packages/interface/src/routes/trash/index.tsx`: one row button `Put back`, and the header button `Empty the trash`; no per-row permanent delete.
4. Windows Recycle Bin and macOS "Put Back": no source read in this pass (no doc page fetched).

Recommendation: **keep — "Restore" then "Delete permanently"** (Nextcloud's exact two labels and order; "Put back" is the Spacedrive/macOS wording, not needed).

Confidence: high.

## W29 — referenced-delete dialog: default button, rows, labels (figure 10)

Drawing: Cancel = default (Enter deletes nothing); rows "preset <path>", "agent X — via Y"; scroll.

Cases:

1. **IntelliJ `UnsafeUsagesDialog`** — `platform/lang-impl/src/com/intellij/refactoring/safeDelete/UnsafeUsagesDialog.java` (https://github.com/JetBrains/intellij-community/blob/master/platform/lang-impl/src/com/intellij/refactoring/safeDelete/UnsafeUsagesDialog.java):
   - `setTitle(RefactoringBundle.message("usages.detected"));`
   - `setOKButtonText(RefactoringBundle.message("delete.anyway.button"));`
   - `final Action ignoreAction = getOKAction(); ignoreAction.putValue(DialogWrapper.DEFAULT_ACTION, null);` — the delete button is explicitly **not** the default.
   - `return new Action[]{viewUsagesAction, ignoreAction, new CancelAction()};` and in `ViewUsagesAction`: `putValue(DialogWrapper.DEFAULT_ACTION, Boolean.TRUE);` — the default is the safe "View Usages".
   - The body is a scroll pane (`ScrollPaneFactory.createScrollPane(myMessagePane)`, `JBUI.size(500, 400)`) under the label `the.following.problems.were.found`, one conflict description per entry.
2. **Godot `DependencyRemoveDialog`** — `editor/file_system/dependency_editor.cpp` (https://github.com/godotengine/godot/blob/master/editor/file_system/dependency_editor.cpp):
   - `set_ok_button_text(TTR("Remove"));`
   - Text when owners exist: `"The files being removed are required by other resources in order for them to work.\nRemove them anyway? (Cannot be undone.)…"`
   - Two lists: `TTR("Files to be deleted:")` and `TTR("Owners of files to be deleted:")`.
   - `_build_removed_dependency_tree`: each file being removed is a tree item with the `Warning` icon (`dependency_item->set_icon(0, …SNAME("Warning"))`), and each owner is a child under it (`TreeItem *file_item = owners->create_item(tree_items[rd.dependency]);`), with the owner's class icon.
   - Default button: not determined from this file.
3. Button labels in IntelliJ's `RefactoringBundle` properties (exact English of `delete.anyway.button`, `view.usages`): the key names are quoted above; the properties file was not opened, so the English strings are not quoted here.

Recommendation: **keep Cancel as the default — IntelliJ removes the default from the destructive button and gives it to the safe one**. Change the destructive label to **"Delete anyway"** (IntelliJ key `delete.anyway.button`; Godot "Remove them anyway?"). For rows, **group referrers under the item being deleted** (Godot's tree: deleted item → its owners); the "via Y" form for indirect agents has no source — keep it as the simplest way to say why the agent is listed. A "Show references" button (IntelliJ "View Usages") is an option, not required.

Confidence: high for the default and the label; medium for the grouping (one source).

## W30 — trash grouping (figure 11)

Drawing: flat newest-first list with "▾ Deleted together · 2 items" batch header rows.

Cases:

1. **Nextcloud** — `apps/files_trashbin/lib/Trash/TrashManager.php` `listTrashRoot`: `array_merge($items, $backend->listTrashRoot($user))` over every backend, then `usort($items, function (ITrashItem $a, ITrashItem $b) { return $b->getDeletedTime() - $a->getDeletedTime();` — one flat list, newest first. The view (`files_views/trashbinView.ts`) has columns `originalLocation, deletedBy, deleted` and `defaultSortKey: 'deleted'`; no group column or header.
2. **Spacedrive** — `core/src/ops/files/trash_view/list.rs` pushes one `TrashedItem` per trashed effect, carrying `job` and `sequence`; `routes/trash/index.tsx` renders `items.map((item) => …)` one row each, header `"… Spacedrive trashed, newest first"`. The batch identity (`job`) is kept but **not shown**. Restoring one row reverses only that effect: `effects: [item.sequence]` (UndoModal: `/** Reverse only these effects, by sequence; the trash view restores one item this way. */`). Reversing the whole delete is the job-level Undo (`effects: props.effects ?? null`, title `Undo ${props.label}`).
3. JetBrains Local History, Godot: not checked in this pass.

Recommendation: **change to a flat newest-first list without "Deleted together" headers** — both peers checked list trash flat and newest first; Spacedrive keeps the batch only as the unit of Undo. If a batch restore is wanted, it is Undo (Ctrl+Z) of that delete, not a header row in the trash.

Confidence: high that Nextcloud and Spacedrive do not group (quoted); medium that no mainstream trash groups (two peers only).

## W31 — restore collision (figure 11)

Drawing: dialog "An item with the same name already exists" [Cancel] [Restore as old-review (2)].

Cases:

1. **Nextcloud** — `apps/files_trashbin/lib/Trashbin.php` `restore`: `// we need a  extension in case a file/dir with the same name already exists` → `$uniqueFilename = self::getUniqueFilename($location, $filename, $view);`. `getUniqueFilename`: `$uniqueName = $name . ' (' . $l->t('restored') . ')' . $ext;` then `' (' . $l->t('restored') . ' ' . $i . ')'` from `$i = 2`. **No question asked; auto-renamed** to `name (restored)`, `name (restored 2)`.
2. **Spacedrive** — `core/src/ops/files/undo/preflight.rs`: `Err(Left::Occupied) => … Finding::warning(OCCUPIED, "something now sits where a file would go back to; it is left as it is")`. **No question asked; the occupied target is left and the preflight shows a warning**.
3. **This project** — ADR-0386 decision 8: `pick_suffix`: `bob` → `bob(1)` when no other `bob(n)` exists; the ADR's code facts note `pick_suffix answers 1 for an empty family (so bob(1), not the parent TRD's 「(2)」)`. The drawing's "(2)" contradicts this.
4. Windows Recycle Bin: no source read in this pass.

Recommendation: **change to no dialog: restore under a free name with the ADR-0386 rule (`old-review(1)`) and state the new name in the result** — neither peer asks; Nextcloud auto-renames, and one naming rule for duplicate, paste and restore avoids a second suffix form. (The Spacedrive alternative, skip with a warning, fits an undo journal, not a trash the user restores on purpose.)

Confidence: medium (two sources, which agree on "do not ask" but differ on rename vs skip).

## W32 — a mount whose trash cannot be read (figure 11)

Drawing: row "team-rules  Can't read the trash".

Cases:

1. **Nextcloud** — `TrashManager::listTrashRoot` merges backends with `array_reduce` and no `try`/`catch` around `$backend->listTrashRoot($user)`; the client `services/trashbin.ts` `getContents` has no per-source error path. A failing backend is not shown as its own row.
2. **Spacedrive** — `trash_view/list.rs`: `.trashed().await.map_err(|e| QueryError::Internal(e.to_string()))?;` — a journal read error fails the whole query. Per item, an entry whose file is gone shows dimmed with `" · no longer in the trash"` (`!item.present && "opacity-50"`), which is an item state, not a source state.

No source found for a per-source "could not load" row in a merged trash list.

Recommendation: **no source found — keep simplest: one row per unreadable mount with the reason in plain words, while the other mounts' items still show** (better than both peers, which lose the whole list). Use the same dimmed look as the Spacedrive unrestorable row so it reads as "not actionable".

Confidence: low.
