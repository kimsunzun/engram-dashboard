# "Don't ask again" re-enable patterns in desktop apps

- Status: final (light research, source/doc-backed)
- Date: 2026-12-10
- Method: shallow clone of desktop/desktop (commit 45131e33c142f243a2f9139b8d3622afff89e010); raw.githubusercontent.com fetches of microsoft/vscode at commit 702f5b8963fba76982087e2237dc3f9243d2a1e9 (files.contribution.ts, workbench.contribution.ts, terminalConfiguration.ts, debug.contribution.ts, fileActions.ts, extensions/git/package.json; a sparse clone of vscode failed on Windows long paths, so only the files named were read); `gh api` for VS Code issue threads; WebFetch of official docs (Microsoft Learn UX guide, Unity docs, Oracle docs, GNOME HIG, Apple SDK header). Confidence tags: certain = read in code/official doc; likely = official doc but secondary/older; unverified = community post or search summary only.

## Conclusions

1. Both shapes exist in credible products. Per-confirmation toggles (a): VS Code (at least 13 `confirm*` settings in the 5 files sampled) and GitHub Desktop (9 checkboxes in a "Prompts" tab). One global reset (b): Unity ("Reset to defaults" in Editor Preferences, official docs) and Oracle's web apps ("Reset \"Do Not Show Again\" Dialogs"). (certain)
2. Where the "Don't ask again" is only a dialog checkbox with no matching setting, the product has no reset at all: VS Code notification/banner "Don't Show Again" cannot be undone except by deleting stored state (maintainer: "Not possible unless you delete the workspace or global state."), and the issue asking for a reset has been open since 2017 with the maintainer agreeing one should exist. Deleting the state file is therefore the de-facto reset in several apps (also Unreal forum advice) - the user's own habit is common but is the failure case, not the convention. (certain for VS Code; unverified for Unreal)
3. Design guidance says nothing about where to re-enable. Microsoft Windows UX guide: use the checkbox sparingly, exact phrasing "Don't show this <item> again". Apple's NSAlert header: app should check the suppression state itself, no reset location. GNOME HIG: nothing. (certain)
4. VS Code's best pattern: the dialog checkbox writes the same setting that Settings shows (`explorer.confirmDelete` set to false when "Do not ask me again" is ticked), so there is one source of truth and a visible re-enable. This is the cost: one setting per confirm.
5. No peer found that offers (d), a list of suppressed dialogs with individual re-enable. (not found, see below)

## Per-peer findings

### VS Code (per-confirm settings, shape a) - certain
Dialog checkbox label and write-back, `src/vs/workbench/contrib/files/browser/fileActions.ts` (lines 77, 183-184, 202-204 at the commit above):
- `const CONFIRM_DELETE_SETTING_KEY = 'explorer.confirmDelete';`
- `label: nls.localize('doNotAskAgain', "Do not ask me again")`
- `// Check for confirmation checkbox` then `await configurationService.updateValue(CONFIRM_DELETE_SETTING_KEY, false);`
Same label at `fileImportExport.ts` line 1165 (drag and drop).

Settings counted (key: description), from the files sampled only, so a lower bound:
- `files.contribution.ts` 517-540: `explorer.confirmDragAndDrop` ("Controls whether the Explorer should ask for confirmation to move files and folders via drag and drop."), `explorer.confirmPasteNative`, `explorer.confirmDelete` ("Controls whether the Explorer should ask for confirmation when deleting files and folders."), `explorer.confirmUndo` (enum) = 4
- `workbench.contribution.ts` 1035: `window.confirmBeforeClose` = 1
- `terminalConfiguration.ts` 403-414: `terminal.integrated.confirmOnExit`, `terminal.integrated.confirmOnKill` = 2
- `debug.contribution.ts` 663: `debug.confirmOnExit` = 1
- `extensions/git/package.json` lines 3441, 3450, 3571, 3871, 3881: `git.confirmSync`, `git.confirmCommittedDelete`, `git.confirmEmptyCommits`, `git.confirmForcePush`, `git.confirmNoVerifyCommit` = 5; plus `git.ignoreLegacyWarning`, `git.ignoreLimitWarning`, `git.ignoreRebaseWarning` (3 warning suppressions)
- Subtotal 13 `confirm*` plus 3 `ignore*Warning`. Files not sampled (chat, notebooks, remote, extensions) likely add more; total is unverified, "roughly 15-25" is an estimate.
Note VS Code hides these behind Settings search, not a dedicated page, which is how it tolerates the count.

Notification "Don't Show Again" (no reset), GitHub issues via `gh api`:
- microsoft/vscode#109912 "Reset \"Don't show again\"" (closed). Body: "Can I reset/undo that setting somewhere without deleting Visual Studio Code and all other user files? A simple command or a simple button to do that is all we want". Maintainer bpasero: "Not possible unless you delete the workspace or global state. To get it you can run \"F1 > Log Storage Contents\" and check devtools."
- microsoft/vscode#24815 "Allow to reset 'Don't Show Again' preference" (state open at fetch time). bpasero: "Yes there should be a way to reset any of the messages that have this option." Commenters resort to renaming `globalStorage` or editing the SQLite `state.vscdb`.

### GitHub Desktop (per-confirm toggles, shape a) - certain
`app/src/ui/preferences/prompts.tsx` (commit 45131e33): a "Prompts" tab (`preferences.tsx` line 433) with heading at line 238 `Show a confirmation dialog before...` and checkboxes: "Removing repositories", "Discarding changes", "Discarding changes permanently", "Discarding stash", "Checking out a commit", "Force pushing", "Undo commit", "Overriding commit message with generated message", "Removing worktrees", plus "Committing changes hidden by filter" (10 toggles; lines 221-314). Dialogs carry a checkbox `label="Do not show this message again"` (e.g. `discard-changes-dialog.tsx` line 115) that flips the same setting. A dedicated tab keeps the many toggles out of general settings.

### Unity Editor (single reset button, shape b) - certain
- https://docs.unity.com/en-us/engine/6000.6/manual/unity-editor/editor-settings-reference/preferences/general : "Select **Reset to defaults** to reset any dialog boxes you have selected **Don't ask me again** to opt out of alerts."
- https://docs.unity.com/en-us/engine/6000.5/script-reference/unityeditor/dialogoptoutdecisiontype : "Users can reset their choices by clicking the reset button in Editor Preferences." Also "Gives the user the option to stop the dialog box appearing again. This decision applies to the current user only." (scopes: ForThisSession / ForThisUser / ForThisMachine)

### Oracle web application help (single reset, shape b) - certain (doc), peer is minor
https://docs.oracle.com/cd/E80480_01/help/en/user/221702.htm : "Some notification dialog boxes in the application contain a Do Not Show Again check box. In user preferences, you can reset these dialog boxes so that all notifications that you selected not to see are shown to you again." Path: "On the **Preferences** page, select the **Settings** tab." then "In the **Dialogs** section, select the **Reset \"Do Not Show Again\" Dialogs**."

### Unreal Engine (no UI; config file) - unverified
Forum thread https://forums.unrealengine.com/t/how-to-restore-dont-show-this-again-dialog-boxes/540242 : quoted workaround "ProjectFolder>ProjectName>Saved>Config>Windows>EditorPerProjectUserSettings", "Search for \"SuppressableDialogs\"", "Should find DeleteVariableInUse_Warning=True change it to false"; another reply "I solved this issue by simply deleting \"Saved\" folder." Community only; official docs not found. Suggests shape (c).

### Visual Studio - unverified
No official global reset found. Microsoft Q&A (https://learn.microsoft.com/en-us/answers/questions/964718/...) shows a per-dialog route: NuGet package "Options" then "Show preview window". Per-feature re-enable (shape a, hidden). Search summaries also mention Tools > Import and Export Settings > Reset all settings (not verified, and it is a full settings reset).

### Windows UX guide (Microsoft Learn, Windows 7-era, marked as not updated) - certain
- Dialog Boxes (https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box): "Consider using a Don't show this <item> again option to allow users to suppress a recurring dialog box, only if there isn't a better alternative. It is better always to show the dialog if users really need it, or simply eliminate it if they don't." and "Use this specific phrasing replace <item> with the specific item. For example, Don't show this reminder again. When referring to a dialog box in general, use Don't show this message again."
- Warning Messages (.../mess-warn): "If a warning dialog box needs this option, reconsider the warning and its frequency."
- Confirmations (.../mess-confirm): routine confirmations "often have a don't show this message again check box to minimize their annoyance" and "This pattern is usually unnecessary and should be avoided."
- Nothing about re-enabling.

### Apple - certain (header), HIG not retrieved
NSAlert.h (MacOSX10.6 SDK copy on GitHub): "-setShowsSuppressionButton: indicates whether or not the alert should contain a suppression checkbox. This checkbox is typically used to give the user an option to not show this alert again." "the suppression button will have a default localized title similar to @\"Do not show this message again\"." "This setting can then be checked before showing the alert again." The app owns the stored flag; no reset guidance. HIG alerts page returned no body text to the fetcher.

### GNOME HIG - certain (negative)
https://developer.gnome.org/hig/patterns/feedback/dialogs.html : no mention of "don't show again", suppression, or reset.

## Not found / blocked
- JetBrains: intellij-support.jetbrains.com returned 403; official help page for a global reset not found; raw IdeBundle fetch returned a 14-byte stub. Search summary says only per-dialog community threads. Unverified.
- Apple HIG alerts page: empty body. Finder "warning before emptying Trash / changing extension" (per-confirm toggles) not verified.
- Godot, Blender: no official reset doc found (Blender tracker items only request a toggle; Godot only a quit-confirmation PR). Unreal official docs: not found.
- Microsoft Office: only Q&A threads; not read.
- Firefox: search summary says per-pref reset in about:config, no "reset all"; not verified.
- Peer with shape (d) (list with individual re-enable): none found.
- VS Code total count of confirm-type settings: only 5 files sampled.
