# TRD - F2 and Del in the library list (S90 item 8, part 5)

- Status: draft 3 (after the second review) · 2026-12-29 · canonical: `docs/process/S25-preset-library/prd.md` R17, R18 (what rename and delete mean, already decided), SD22, SD29; ADR-0322, 0339, 0409, 0419 (the commands and the trash), 0525 decision 3 (drafts), 0513 (hidden confirmations), 0538 (library keys), 0568 (the bar for a key)
- The daemon's commands `library.rename` and `library.delete` exist and are tested; no screen calls delete, and rename is called only after New.

## 1. Scope
F2 / "Rename" and Del / "Delete" in the library list, for a mouse, a keyboard and a finger. Not here: move, copy, cut, the trash view and restore on the screen (PRD R17, R18, their own work), the tree's folders and mounts (a mount has its own Rename and Remove), several rows renamed at once.

Departures from the PRD, amended there in the same change: the question always comes (R18 asks only with referrers; basis: the user's "Del asks first"); the draft line's wording; a partial failure is told in the notice line, without [Retry] [Skip] [Cancel] (R17); Del does nothing in the tree (R50). No "Do not ask me again" on any delete: there is no trash view and no undo on the screen yet. When the trash view is built the user decides on it.

User: 「단축키 싹 정리하고 … 관례 벗어나지 말고」, after the offer "F2 renames in place, Del asks first" (2026-12-29).

## 2. Decisions
### Rename
1. **A refused name is a refusal, first of all.** `renameItem` (`newItem.ts`) reads the row's `status`; `conflict` and `failed` are refusals and select nothing. After Enter the field opens again with the typed text and the reason as long as the row is still shown, a search hit from a subfolder included; after a click elsewhere the reason goes to the notice line. Today a taken name counts as done and the other file gets selected.
2. **F2** opens the name field on the focused row if the list shows it; with several selected still that one (VS Code `renameHandler`). The text is selected without the last extension, all of it for a folder and a skill. Enter and a click elsewhere rename, Esc keeps the old name, an unchanged name sends nothing.
3. A changed or dropped extension of a file asks first, letter case ignored: the file can leave the list (`rules.md` to `rules.txt`, or to `rules.yaml` without a `kind`) while its references follow it. [Cancel] [Rename], Cancel the default (Explorer warns on a changed extension: from knowledge, not opened). Files only, a folder `v1.2` never asks; also for the name field after New. It comes before the call, so a referenced `SKILL.md`, `hooks.json` or a well-known file whose extension changes gets the question of decision 4 after it: accepted, rare.
4. A rename that the daemon answers with a question gets its dialog: a referenced `SKILL.md` or `hooks.json` the three buttons of PRD R17; a well-known built-in path (`well-known-unconfirmed`, ADR-0520 decision 6) [Cancel] [Rename] with the role lines. Apart from decision 3 every other rename takes its references along without a question.
5. After a rename the new path is selected and focused if the person has not gone on; if a search or filter no longer shows it, the list has the focus. The history, the open folders of the tree, the editor lock and other library slots keep the old path: known limits.
6. `stopped` and `skipped` in the answer (references not all fixed) are told in the notice line, as the mount rename does (`mountActions.ts`). The same for a delete. A rename that comes back as an error of the command (an invalid name, `root-generation-stale`) is told in words of the app, never as the daemon's code and arguments; an invalid name opens the field again (added by the review of unit 1).

### Delete
7. **The paths are fixed at the press and never read again.** Del takes `currentSelection()` that the list shows at that moment; the menu takes its own row, or the selection if that row was in `currentSelection()` when the menu opened. The plan, the question and the act use this frozen list, whatever an agent, another window or a click does to the shared selection meanwhile. A path inside another chosen one is left out of the count and is not reported.
8. **`root_generation` is pinned** when the name field opens and at the Del press and goes with every call (PRD R9), as New does. `root-generation-stale` ends it with a notice, never a silent retry. With no status read yet the act is refused with that reason.
9. Del works only with the focus on the list body, once per press, one delete at a time per list. Shift+Del does the same (PRD R50). While the plan takes longer than about 0.3 s the list shows its waiting cue. The question is dropped only when the person has gone on by an act of their own meanwhile: to another folder, tab or slot, or to naming an item. What an agent or the program moved drops nothing: the question then comes over what is shown and names each item by its path, and with the slot closed it is told that nothing was deleted. While the question is to come, Enter opens nothing.
10. **A read command `library.deletePlan {paths, root_generation}`** answers what a delete would do and changes nothing: `{items: [{path, would, reason?, plan?}], plan, plan_digest}`, `would` = delete, skip or fail. Its own command, since a command has one answer shape, and a lost flag can never turn the question into a delete. It compares `root_generation` itself, and has its own row in the daemon's phone rights. Each item carries its own referrers, so the dialog can group them (PRD R18); a preset deleted in the same call is no referrer of another chosen item; `plan` is the whole, with the lines for the new-agent preset, the default slot and the roles (ADR-0490, 0520). It does not foresee a file that vanishes, a link or an unusable trash: those are answered by the act.
11. **It always asks, in one dialog that knows the consequences**, Cancel the default (`ConfirmDialog`; PRD SD29). The look is the app's own question, as for deleting an agent (the user, 2026-12-29: 「삭제는 기존 ui룰대로 하면 되는거 아님?」); [Move and remove references too] is the shared dialog's quiet link at the left (ui-rules R28). Pictures: `library-delete-mocks.html`:
   - what goes, by name; two rows of one name, or a hit from a subfolder, with their path; more than ten: ten and "and {n} more"; a folder or skill "and everything in it" (files the list does not show go too);
   - without referrers: "Delete “{name}”?" / "Delete {n} items?", "They are moved to the .trash folder of their library folder.", [Cancel] [Delete];
   - with referrers: PRD R18 as decided, [Cancel] [Move and remove references too] [Delete anyway], plus the line that the setting for new agents is reset (PRD R44) and the role lines; without a reference that can be removed the middle button is left out;
   - unsaved preset edits: "Unsaved changes to {names} will be lost.", from `readDraftList(daemon)`, read for this question, at or under each path; if it cannot be read: "Unsaved changes could not be checked.";
   - a shipped file (`defaultState` not null): "Restore deleted defaults" brings the shipped version back, not edits.
12. **What each button sends**: [Delete] no `yes`, so a referrer that came meanwhile makes the daemon refuse and the dialog comes again: the plan and the drafts are read again for the same frozen paths and generation; [Move and remove references too] `yes`, `detach_refs` and the digest, a changed plan asks again; whatever the button, the drafts are read once more before the call, and unsaved edits the question did not name make it come again; [Delete anyway] plain `yes`, which carries no digest (ADR-0409 UD2): what refers to it by then reads "Not found".
13. After it the next shown row is selected and focused, else the one before, else the list (`AgentList.tsx`; VS Code focuses the next). Rows that stayed are named with the reason in the notice line and stay selected. No answer in time = "may still finish". Drafts follow the answer through one `followReply` (`draftReplies.ts`, `draft_apply_map`): `removed` = `detached` (that path and all under it) and `removed_exact` = `detached_exact` (that path alone: the folder line of a lone `SKILL.md` or `hooks.json`), `written`, `trashed` = the `path` of the `done` rows, so another preset's unsaved draft does not write a removed reference back (PRD R18, ADR-0525 decision 3); a failure is told as `presetDrafts.notFollowedDelete`. A preset file that cannot be read or written stops the reference fix (ADR-0384 decision 8); the answer's `unfixed` names the presets, the agents and the setting it left, and the notice names them.

### Both
14. A mount's top and a row reached through a link show the entries dimmed with the reason, and the keys do nothing.
15. Menu order: Open, New | Show in reference graph | Restore default | **Rename, Delete** | Refresh; Delete in red (ui-conventions C19, ui-rules R34), the keys beside them.
16. Keymap rows `libraryScreen.rename` (f2) and `libraryScreen.delete` (delete, shift+delete), Windows and Linux; macOS keys are PRD R50's and wait for the Mac port.

## 3. Boundaries
- asset-library `ops/delete.rs`, `ops/referrers.rs`: the plan without the act, per item. Agent crate: argument, answer, schema, TS bindings, `prompts/engram-help.md`. Page: `newItem.ts`, `LibraryListPane.tsx`, `ListTable.tsx`, `listCommands.ts`, `deleteItems.ts` (new: the frozen list, the question, the act), the referrer list for the dialogs, a mapper for the delete answer in `src/components/preset/draftReplies.ts`, `en.ts` / `ko.ts`. Daemon: a row in `phone/rights.rs`. Shell: nothing.

## 4. Units
ADR first (the plan command, always asking, frozen paths). 1. The refused rename (decision 1), alone: a bug fix. 2. Rename on the screen, with the referrer list. 3. `library.deletePlan` in the daemon. 4. Delete on the screen.

## 5. Tests
- Daemon: the plan changes nothing on disk, in presets, agents and the trash; per item and whole, a preset and an item it uses chosen together; a stale generation; its digest taken by the act and refused after a change.
- Page, rename: conflict and failed after Enter and after a click elsewhere, also for a search hit; F2 per kind of row, filtered out, several selected; an extension changed or dropped for a file, a preset with a draft, `hooks.json`, after New, a folder with a dot; both dialogs; `stopped`.
- Page, delete: a click then Del at once; a select that failed; `libraryView.select` and a navigation while the question is open; hidden selected rows; the menu on a row outside the selection; a stale generation; each form with its lines, default and what each button sends; drafts: list unread, daemon unknown, draft under a folder, another preset's draft after references were removed; nested paths; partial failure; focus after it; keys left alone in fields, tree, detail, editor.
- App (separate desktop, isolated data folder, copied library): both with and without references, the files in .trash.

## 6. Risks
- The selection outlives navigation (`library_view.rs`): decision 7 is what keeps Del from deleting unseen files.
- References that point at a deleted item read "Not found" and stop a launch only as they do today.
- Dialog wording for the unreferenced case is new: it follows the app's own delete question for agents.

## Review record
Passed 2026-12-29 · full, one family only (no cross-family check: user setting) · PASS on draft 3, its wording notes worked in.
