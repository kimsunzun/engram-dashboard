# Where an apply failure shows after the person clicks Allow in a confirm dialog

Date: 2026-12-21
Scope: research for the daemon approval box ("Allow <change>? [Allow] [Deny]", app window closed). Apply is local and fast (ms) but can fail.

## Question
After Allow, which pattern do mainstream sources use?
- A: dialog stays open ("Applying…", buttons disabled), closes on success, shows the error inside the same dialog (Close / Try again) on failure.
- B: dialog closes on Allow; on failure a separate error dialog/box appears.
- C: dialog closes on Allow; on failure a system notification (toast) appears.

Verification note: pages fetched 2026-12-21 with curl, HTML stripped; quotes are from the stripped text. "Convention unverified" = looked, found no statement; where looked is named. Material 3 guidelines page (m3.material.io) is script-rendered and returned no usable text.

## Context read (repo)
- `docs/reference/failure-reporting-conventions.md` rule a: a person who acted and is waiting gets the failure at that spot; no UI exists -> a native OS box. Rule d: a modal only when the state never recovers without the user. Rule e: person and LLM get the same information.
- `docs/reference/settings-ui-conventions.md` rule 6: a button that waits for the daemon turns off at once, label "<Verb>ing…" after about 1 s, bounded by a 10 s deadline; on failure show the error, keep the input, turn buttons back on, the person may press again. Also one dialog at a time (in-app).
- `docs/research/approved-action-failure-notice-2026-12-21.md` (earlier): MS "Action failure" notification pattern; no guide says a closed modal's follow-up failure should be a second modal; VS Code caveat targets actions the user did not start.

## Findings

### 1. Platform capability for A exists in every Microsoft dialog API (capability, not guidance)
- Win32 TaskDialog: `TDN_BUTTON_CLICKED` — "To prevent the task dialog from closing, the application must return S_FALSE, otherwise the task dialog is closed" (https://learn.microsoft.com/en-us/windows/win32/controls/tdn-button-clicked). `TDM_NAVIGATE_PAGE` "Recreates a task dialog with new contents, simulating the functionality of a multi-page wizard" (https://learn.microsoft.com/en-us/windows/win32/controls/tdm-navigate-page) — a result page in the same dialog. The task dialog also hosts a progress bar (`TDM_SET_PROGRESS_BAR_MARQUEE`, https://learn.microsoft.com/en-us/windows/win32/controls/task-dialogs).
- WinUI ContentDialog: `ContentDialogButtonClickEventArgs.Cancel` — "A true value for Cancel cancels the default behavior"; `GetDeferral()` "can use to respond asynchronously to a button click event" (https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.contentdialogbuttonclickeventargs, https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.contentdialogbuttonclickdeferral). The ContentDialog design page (https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs) does NOT mention deferral or keeping the dialog open during async work (searched the page text). So: API supports A; design guidance does not prescribe it.

### 2. Official guidance on where a failure goes
- Win32 "Error messages" (https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error; page marked as Windows 7 era):
  - "Use in-place errors for delayed error detection, usually errors found by clicking a commit button." In-place errors "don't go away unless the user commits and no other errors are found." Examples are input problems next to a control.
  - "Use modal error handling (task dialogs or message boxes) for all other problems, including errors that involve multiple controls or are non-contextual or non-input errors found by clicking a commit button." -> an apply failure after a commit click that is not an input problem maps to a modal error (B), by this text.
  - Decision list: "Is the problem not related to the current user activity, does it not require immediate user action, and can users freely ignore it? If so, use an action failure notification instead." (C only when it can be ignored.)
  - "Does the problem relate to the status of a background task within a primary window? ... status bar."
- Win32 "Notifications" (https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-notif; from earlier research): "Action failure" = notifies when an asynchronous, user-initiated action fails; alternative "Use a modal dialog box if users must address the failure immediately"; notifications are for asynchronous information, not the immediate result of an interaction.
- Win32 "Dialog boxes" (https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box): "Don't display more than one owned choice dialog at a time from an owner choice dialog"; "For a sequence of related dialogs, consider using a multi-page dialog if possible." Supports A (or at least against stacking a second dialog on a first), but the text is about choice dialogs opened from a dialog, not about success/failure results. Same page: use a notification instead when the event "isn't related to the current user activity, that doesn't require immediate user action, and users can freely ignore."
- WinUI Dialogs: "Don't use dialogs for errors that are contextual to a specific place on the page, such as validation errors ... use the app's canvas itself to show inline errors." Dialog is "modal UI overlays that provide contextual app information".
- GNOME HIG Dialogs (https://developer.gnome.org/hig/patterns/feedback/dialogs.html): "Error dialogs should be avoided where possible, since they are disruptive. For simple non-critical errors, toasts can be a good alternative." Says nothing about keeping a confirm dialog open on failure (convention unverified; page read).
- GitHub Primer, Notification messaging (https://primer.style/product/ui-patterns/notification-messaging/): feedback on a user action goes to a Banner or InlineMessage; "InlineMessages are placed near the action they are related to." Primer Saving (https://primer.style/product/ui-patterns/saving/): "If there is an error saving the data, the user's data should be preserved in the form and they should be given feedback about the failure"; "avoid using a toast for now" on github.com (accessibility). Primer's dialog/ConfirmationDialog pages (https://primer.style/product/components/dialog/, .../confirmation-dialog/) state nothing about async confirm or failure (convention unverified; pages read).
- VS Code UX guidelines, Notifications (https://code.visualstudio.com/api/ux-guidelines/notifications): don't use a modal "for actions that are not explicitly initiated by the user".
- Apple HIG Alerts / Sheets (developer.apple.com/design/human-interface-guidelines/alerts, /sheets, JSON read): "Use alerts sparingly"; nothing on confirm-then-failure or progress inside an alert (convention unverified).
- Material Design dialogs: MDC-Android Dialog.md (https://raw.githubusercontent.com/material-components/material-components-android/master/docs/components/Dialog.md): dialogs "remain on screen until confirmed, dismissed, or a required action has been taken". Confirm-then-failure behaviour: convention unverified (m3.material.io page not readable).

### 3. Concrete behaviors verified in source
- VS Code Explorer delete (https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/fileActions.ts, `deleteFiles`, around lines 220-245 of main at read time): the delete confirm closes; if the delete throws, a NEW `dialogService.confirm` of type warning opens with the error message and a primary "Retry" (or "Delete Permanently" when trash is unavailable), and on confirm re-runs delete with the confirm skipped. = pattern B with retry. Same file, `SaveAllAction.run` catch -> `notificationService.error(...)` (toast) and new-file/new-folder errors -> `onErrorWithRetry` = notification with a Retry button (C) — for actions with no dialog before them.
- Windows Settings (Wi-Fi password, Bluetooth pairing), UAC/credential prompts, macOS Wi-Fi join sheet, Chrome "Add extension", GitHub delete-repository dialog: convention unverified. Closed source or not readable in docs; no claim made. (Earlier report also found nothing for Store, Bluetooth, macOS Software Update.)

## Table

| Source / app | Pattern | Condition stated or visible |
|---|---|---|
| Win32 Error messages: modal for non-input errors from a commit click | B | Error is non-contextual / not an input problem; person just clicked commit |
| Win32 Error messages: in-place after commit | A-like (in same window) | Error is an input problem the person can fix next to the control; window stays open |
| Win32 TaskDialog S_FALSE / TDM_NAVIGATE_PAGE; WinUI Cancel + deferral | A (capability only) | App must do async work before deciding to close; no guidance on when |
| Win32 Dialog boxes: no second owned dialog; use multi-page | A (indirect) | Related sequence of dialogs |
| Win32 "Action failure" notification | C | Async, not tied to current activity, no immediate action, can be ignored |
| GNOME HIG error dialogs / toasts | C (preferred), B (avoided) | Simple non-critical error -> toast; error dialogs "avoided where possible" |
| Primer Notification messaging / Saving | A-like (inline near the action) | Web form; data kept, feedback near the action; toast discouraged on github.com |
| VS Code Explorer delete | B (with Retry) | Confirm closed, delete failed, person waiting on the result |
| VS Code Save All, new file | C (with Retry on new file) | No dialog before; failure surfaces as notification |
| Apple HIG, Material, Windows Settings, Chrome, GitHub delete dialog | convention unverified | - |

## Which fits this case and why
Facts about the case: person just clicked Allow and is looking at the screen (repo rule a); no app window exists (native OS box); apply takes ms; the failure is a non-input error (name taken, file not writable) — the person cannot fix it by editing something in the dialog; the result is only known after the click.

- C does not fit. Every source that backs a toast (Win32 Action failure, GNOME) requires that the failure be ignorable / not tied to the current activity; here the person is waiting. Repo rule a also puts it at that spot, not in a toast.
- B is the best-backed default: Win32 explicitly sends non-input errors from a commit click to a modal; VS Code does exactly close-then-error-dialog for delete; it also matches the user's stated expectation ("usually close and show the error") and repo rule a (native OS box). Cost: two dialogs in sequence and a Retry that must re-ask.
- A is allowed by platform APIs and by the Win32 multi-page/no-second-dialog text, but no mainstream guideline says to keep a confirm dialog open for an async result. It earns its place only when (1) the operation can take seconds (then "Applying…" is needed; repo rule 6 says show it after 1 s) or (2) the person can fix the cause in the same dialog or Try again is cheap. For a ms-scale apply, A mostly adds a state the person never sees.
- Recommendation (judgment, not a source statement): B — close on Allow, on failure a native error box that says what did not happen, why, and what to do (Close only; no Retry unless the daemon can re-run the same approval safely). Take A (TaskDialog: return S_FALSE, show "Applying…" after 1 s, navigate to an error page with Close / Try again) only if the apply can run longer than about 1 s or Try again must be offered in place. C only for failures that arrive when nobody is waiting (rule c).

## Unverified
Apple/macOS and Material confirm-then-failure behavior; Windows Settings, Chrome, GitHub delete-repo behavior; whether Windows ever raises a toast for failed approved installs. No mainstream document found that names the A-vs-B choice directly; the table rows for A are capability or indirect.
