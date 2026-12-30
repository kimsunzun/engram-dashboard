# What desktop apps do when a changed setting cannot be written to disk

Read on 2026-12-31 from the default branch of each repository; links are pinned to that branch's head commit. No product was run. "Inference" = follows from the code read, not observed. "Unverified" = no source found.

## Summary

| Product | Shown? Where? | Value kept or back | Retry by itself | After restart (inference) |
|---|---|---|---|---|
| Chrome | Nothing for a failed write. A dialog only at start, if the file could not be read | Kept, works for the session | A few quick tries at replacing the file, then only when another setting changes | Old value, if no later write worked |
| VS Code | Error notification (toast), not under the row | Goes back; new value not used (inference) | Not for disk full or no permission | Old value |
| Windows Terminal | Dialog after pressing Save | Editor keeps it; the running terminal does not use it | No; press Save again | Old value |
| Firefox | Nothing found in the pref writer | Kept, works for the session (inference) | Yes, about 0.5 s after each failure, no limit seen | Old value, if no write ever worked |
| Edge, Windows Settings, Slack | Unverified | Unverified | Unverified | Unverified |

- Agree: none of the four puts the write error under the setting's own row.
- Agree: where there is a message (VS Code, Windows Terminal), it is app-level: toast or dialog.
- Split on telling the person: VS Code and Windows Terminal tell; Chrome and Firefox stay silent.
- Split on the value: Chrome and Firefox keep and use it; VS Code goes back; Windows Terminal keeps it in the editor only.
- Split on retry: only Firefox keeps trying by itself.

## Chrome (Chromium)

- (a) Failed write: only a debug log. "Failed to replace " ... [important_file_writer.cc L396](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L396); failed temp file [L309](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L309). No UI call in the writer or in JsonPrefStore.
- (a) Failed read at start is a different case and does show a dialog: ShowProfileErrorDialog, [chrome_pref_service_factory.cc L694-716](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/chrome/browser/prefs/chrome_pref_service_factory.cc#L694-L716), a warning message box [profile_error_dialog.cc L73](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/chrome/browser/ui/profiles/profile_error_dialog.cc#L73).
  - Title: "Profile error occurred" / 「프로필 오류가 발생했습니다.」 (generated_resources.grd L14211; generated_resources_ko.xtb L265)
  - Text: "Your preferences can not be read. Some features may be unavailable and changes to preferences won't be saved." / 「환경설정을 읽을 수 없습니다. 일부 기능을 사용할 수 없으며 환경설정의 변경사항이 저장되지 않습니다.」 [google_chrome_strings.grd L619](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/chrome/app/google_chrome_strings.grd#L619), [ko L15](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/chrome/app/resources/google_chrome_strings_ko.xtb#L15)
  - In that session the store is read only and later changes are not written: "read_only_ = true" [json_pref_store.cc L682-688](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/components/prefs/json_pref_store.cc#L682-L688); ScheduleWrite returns early [L773-775](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/components/prefs/json_pref_store.cc#L773-L775).
- (b) Observers are told of the new value before the write is even scheduled: [L582-592](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/components/prefs/json_pref_store.cc#L582-L592). Nothing in the failure path undoes it, so the value stays in memory and in use (inference for the visible control).
- (c) Writes are batched for 10 s (kDefaultCommitInterval, [L51](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L51)). On Windows the final file replace is retried up to 5 times, 100 ms apart ([L55-63](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L55-L63), [L357](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L357)). After that nothing reschedules: the pending write is cleared when the write is posted ([L478](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/base/files/important_file_writer.cc#L478)). The next changed setting writes the whole store, including the earlier value ([json_pref_store.cc L739](https://github.com/chromium/chromium/blob/2056d878872fc8db7340d3e6de8df18bccbecaa3/components/prefs/json_pref_store.cc#L739)).
- (d) No message for a failed write. The start dialog is closed by the person.
- (e) Reads the file, so the old value if no later write worked (inference).

## VS Code

- (a) Settings editor: "ConfigurationService displays the error if this fails." [settingsEditor2.ts L1355](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/contrib/preferences/browser/settingsEditor2.ts#L1355). A general write error goes to notificationService.error(error.message): [configurationEditing.ts L299-300](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/services/configuration/common/configurationEditing.ts#L299-L300).
  - Text: "Error while writing to {0}. {1}" [L252](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/services/configuration/common/configurationEditing.ts#L252), where {0} is "User Settings" and {1} the reason. Korean pack: 「{0}에 쓰는 동안 오류가 발생했습니다. {1}」 (vscode-loc main.i18n.json L38557)
  - Settings file has unsaved edits: error with buttons "Save and Retry" / 「저장 및 다시 시도」 and "Open Settings" [L341-350](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/services/configuration/common/configurationEditing.ts#L341-L350). The settings editor itself passes handleDirtyFile 'save' ([settingsEditor2.ts L1373](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/contrib/preferences/browser/settingsEditor2.ts#L1373)), so it normally saves that file first instead.
  - Settings file has broken JSON: error with "Open Settings" [L317-321](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/services/configuration/common/configurationEditing.ts#L317-L321).
- (b) After the attempt the configuration is reloaded ([configurationService.ts L1306-1313](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/services/configuration/browser/configurationService.ts#L1306-L1313)) and the editor is made to redraw: "Force a render afterwards" ([settingsEditor2.ts L1356](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/contrib/preferences/browser/settingsEditor2.ts#L1356), L1380). So the control should return to the old value and the new one is not used (inference). Unverified: the edit may stay in the unsaved settings.json buffer and be saved along with the next change.
- (c) Only one case is redone by itself: the file on disk was newer (L297-298). Disk full and no permission are not.
- (d) An error toast hides after 15 s ([notificationsToasts.ts L54-57](https://github.com/microsoft/vscode/blob/19d8695c7850ce9de247e151530a3effdb22649f/src/vs/workbench/browser/parts/notifications/notificationsToasts.ts#L54-L57)), not while hovered, focused, sticky, or the window is in the background. That it then stays in the notification center: unverified. It is not tied to the setting being saved later.
- (e) Old value from the file (inference).

## Windows Terminal

Its settings page has an explicit Save button, so failure comes at Save, not at each control.

- (a) SaveButton_Click: if WriteSettingsToDisk fails, ShowLoadWarningsDialog is raised [MainPage.cpp L826-833](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalSettingsEditor/MainPage.cpp#L826-L833); a ContentDialog with one OK button [TerminalWindow.cpp L489-519](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalApp/TerminalWindow.cpp#L489-L519).
  - Text: "We could not write to your settings file. Check the permissions on that file to ensure that the read-only flag is not set and that write access is granted." / 「설정 파일에 쓸 수 없습니다. 파일에 있는 사용 권한을 확인하여 읽기 전용 플래그가 설정되지 않았는지와 쓰기 권한이 부여되었는지 확인합니다.」 [en L708](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalApp/Resources/en-US/Resources.resw#L708), [ko L708](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalApp/Resources/ko-KR/Resources.resw#L708)
  - The title is shared with load problems: "Encountered errors while loading user settings" / 「사용자 설정을 로드하는 동안 오류가 발생했습니다.」 (L149)
  - The same text is used whatever the cause: catch (...) [CascadiaSettingsSerialization.cpp L1629-1638](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalSettingsModel/CascadiaSettingsSerialization.cpp#L1629-L1638).
  - Outside the settings page it is silent: the "do not ask again" box on the close dialog ignores the result [TerminalPage.cpp L987-988](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalApp/TerminalPage.cpp#L987-L988).
- (b) The page edits a copy (_settingsClone, MainPage.cpp L105); the failure path does not reset it, so the edits stay on the page. The terminal reloads settings when the file changes ([AppLogic.cpp L280-308](https://github.com/microsoft/terminal/blob/1d425d295a6ea8913dad6ac5af5e7da5d65259e8/src/cascadia/TerminalApp/AppLogic.cpp#L280-L308)), so unsaved values are not used (inference).
- (c) No retry; the person presses Save again.
- (d) OK closes the dialog. A later clean reload also dismisses it (TerminalWindow.cpp L785-787).
- (e) Old value; the edits on the page are lost (inference).

## Firefox

- (a) In the pref writer, only a debug-build warning: "failed to save prefs file! possible data loss" [Preferences.cpp L4173-4177](https://github.com/mozilla-firefox/firefox/blob/17b72f45ebe39e6fa7839f3abeedad01e197e6b8/modules/libpref/Preferences.cpp#L4173-L4177). No UI in this file; whether another part of Firefox shows something was not searched (unverified).
- (b) The write is a snapshot of prefs in memory, and failure does not undo them, so the value stays in use (inference).
- (c) Yes: "a failed write is retried via HandleDirty()" [L4304-4319](https://github.com/mozilla-firefox/firefox/blob/17b72f45ebe39e6fa7839f3abeedad01e197e6b8/modules/libpref/Preferences.cpp#L4304-L4319); HandleDirty schedules a save after PREF_DELAY_MS = 500 [L4094-4106](https://github.com/mozilla-firefox/firefox/blob/17b72f45ebe39e6fa7839f3abeedad01e197e6b8/modules/libpref/Preferences.cpp#L4094-L4106). No limit seen. Saved again at shutdown [L5111-5125](https://github.com/mozilla-firefox/firefox/blob/17b72f45ebe39e6fa7839f3abeedad01e197e6b8/modules/libpref/Preferences.cpp#L5111-L5125).
- (d) No message.
- (e) Old value if no write ever worked (inference). Writing goes through a temp file, so the old file is left intact (L4129, L4165-4166).

## Edge, Windows Settings, Slack

- Edge: no official page on a failed settings write. Only a user post on Microsoft Q&A about a start-up popup, "Can't read your preferences" (the author's own rough translation): https://learn.microsoft.com/en-us/answers/questions/3974926/cant-read-your-preferences-problem . Edge is Chromium based, so it may act as Chrome does: unverified.
- Windows Settings: one search, no official text found. Unverified.
- Slack: one search and one help page, nothing on it. Unverified.

## Guidance

- Win32 UX guide, Error messages (written for Windows 7), https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error
  - The closest rule to this question: "Use in-place errors for delayed error detection, usually errors found by clicking a commit button. (Don't use in-place errors for settings that are immediately committed.)" It sits under "User input errors".
  - "Use modal error handling (task dialogs or message boxes) for all other problems, including errors that ... are non-contextual or non-input errors found by clicking a commit button."
  - "Generally, you should prefer to use the lightest weight presentation that does the job well."
  - "Don't clear incorrect input. Instead, leave it so that the user can see and correct the problem" (about wrong input, not failed saves).
- Windows app design, InfoBar, [infobar.md L19-55](https://github.com/MicrosoftDocs/windows-dev-docs/blob/b71781ecae073a85f8ed9bc032f6f23e9433e5c6/hub/apps/develop/ui/controls/infobar.md#L19-L55): app-wide status messages, closed by the user or when the status is resolved. Listed example: "Error while saving a document when triggered automatically, not related to specific user action". For "information in context of a specific UI element" it points to a Flyout.
- Windows app settings, [L112](https://github.com/MicrosoftDocs/windows-dev-docs/blob/b71781ecae073a85f8ed9bc032f6f23e9433e5c6/hub/apps/design/app-settings/guidelines-for-app-settings.md#L112): "When a user changes a setting, the app should immediately reflect the change". It says nothing on failed saves.
- Apple HIG, Feedback, https://developer.apple.com/design/human-interface-guidelines/feedback : "When status feedback is available near the items it describes, people get important information without having to take action or leave their current context." Alerts are for "critical - and ideally actionable - information". No rule on settings. (Read through a page summarizer.)
- Material 1, Errors, https://m1.material.io/patterns/errors.html : errors under a field are for wrong input; app errors not caused by input get a snackbar if peripheral, a dialog if they block use; snackbars are not for critical or persistent errors. (Older version; paraphrase from a page summarizer.)
- Agree: a message beside the control is mainly described for wrong input. Split: Apple favours status near the item; the Win32 guide advises against in-place errors for settings applied at once.
