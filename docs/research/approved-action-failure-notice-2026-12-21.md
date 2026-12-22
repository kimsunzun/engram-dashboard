# Where a failure shows when an approved action fails later in the background

Date: 2026-12-21
Scope: research for the daemon approval box ("Allow ...? [Allow] [Deny]", app window closed). After the person clicks Allow the daemon applies the change; apply can fail (name taken, settings file not writable) or turn out to mean something else. Today only the log records it.

## Question
What do mainstream apps/OS do when an action a person approved or started later fails in the background and the main window may be closed? Where does the failure show: toast, dialog, in-app banner/badge on next open, status/history page, tray icon state, or nothing?

Verification note: pages fetched on 2026-12-21 with curl (HTML stripped) unless marked. "Convention unverified" = looked, did not find a statement; where I looked is named. Closed-source UI behaviour (Windows Update toasts, Store, Bluetooth, macOS) could not be confirmed from the pages read.

## Context read (repo)
- `docs/reference/failure-reporting-conventions.md`: rules a-e. a = person who acted and waits: at that spot, no UI -> native OS box; b = LLM/bus caller: error reply + log, never a box; c = nobody waits: log + lasting signal (tray icon state, band) + reason when the person next opens the UI, no box; d = modal only when state never recovers without the user; e = person and LLM get the same information. A failure first caused by an LLM request is shown on the person's next own open.
- `docs/research/error-message-wording-2026-12-17.md`: wording only (Win32 "can't ... because ...", no raw code in main sentence); not about placement.

## Findings

### 6. Official guidance (read first, it frames the rest)
- Microsoft Win32 "Notifications (Design basics)" (https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-notif; page states it was written for Windows 7 and "much of the guidance still applies in principle"):
  - Notifications are "for asynchronous information only"; information that is the immediate result of the user's interaction belongs inside the app.
  - It lists a pattern literally named "Action failure": "Notifies users when an asynchronous, user initiated action fails." Show when: upon failure of an asynchronous task; once. Annoyance: "Low if useful and relevant; high if the problem will immediately resolve itself or users otherwise don't care." Alternative: "Use a modal dialog box if users must address the failure immediately." Example given as correct: Windows activation notifying of failure.
  - "Is the information critical? Is immediate action required? If so ... modal dialog box or message box." If the program is not active, flash the taskbar button. "Is the information useful and relevant? ... If not, either don't display the information or put it in a status window or log file." IT-professional audiences prefer log files.
  - Success: notify "only if they are likely to be waiting for completion, or after recent failures"; alternative is an icon (or icon change) in the notification area while the operation runs.
  - Notifications are queued while the user is inactive and shown on return.
- Microsoft "Notifications design basics" (https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-ux-guidance): notifications "should not be noisy"; a suppressed notification goes straight into Notification Center "without an alert"; Notification Center lets the user "view and respond to notifications after they have been displayed". Says nothing specific about failures (convention unverified for failure-specific toast guidance; looked in that page and the app-notifications overview).
- Apple HIG, Alerts (https://developer.apple.com/design/human-interface-guidelines/alerts, read as JSON via developer.apple.com/tutorials/data/design/human-interface-guidelines/alerts.json): "Use alerts sparingly"; "Avoid using an alert merely to provide information" (informative but not actionable). Apple HIG, Managing notifications (.../managing-notifications.json): interruption levels Passive / Active / Time Sensitive (e.g. "an account security issue") / Critical; "Make sure badging isn't the only method you use to communicate essential information ... make important information easy for people to find as soon as they open your app." No statement found on failure of a user-approved background action (convention unverified; looked in both pages).
- VS Code UX guidelines, Notifications (https://code.visualstudio.com/api/ux-guidelines/notifications): modal only "if you need immediate user interaction"; Don't "show a modal dialog for actions that are not explicitly initiated by the user"; Don't use modals "for showing messages that don't require an action from the user". Progress notifications: "Show a link to see more details (like logs)".
- Net: no mainstream guide says a closed modal's follow-up failure should be a second modal. The Microsoft pattern for exactly this case is a non-blocking notification ("Action failure"), with a modal only if the user must act right now. The VS Code caveat targets actions the user did not start; here the user did click Allow, so the point is open, not settled.

### 1. Windows
- OneDrive (https://support.microsoft.com/en-us/office/what-do-the-onedrive-icons-mean-11143026-8000-44f8-aaa9-67c985aa49b3): a red circle with a white cross on the notification-area icon "means that a file or folder can't be synced"; "Select the ... OneDrive icon in the notification area to learn more about the problem" (the flyout lists the errors). So: lasting tray icon state + a per-item status list. Whether an OS toast also fires on a sync error: convention unverified (page does not say).
- Windows Update (https://support.microsoft.com/en-us/windows/troubleshoot-problems-updating-windows-188c2b0f-10a7-d72f-65b8-32d177eb136c): failure is handled in Settings > Windows Update (error codes such as 0x80070002 "Update failed to install", troubleshooter there). Whether a toast announces the failure and whether "Update history" lists it: convention unverified (the history article URL I tried returned no matching text).
- UAC-approved install failing, Microsoft Store download failing, Bluetooth pairing failing after the PIN confirm: convention unverified. Looked at: Store and Bluetooth support pages (https://support.microsoft.com/en-us/windows/fix-bluetooth-problems-in-windows-723e092f-03fa-858b-5c80-131ec3fc8e7e and the Store fix page) — they are troubleshooting steps, not UI behaviour. No claim made.

### 2. macOS
- Software Update / App Store / System Settings failures and Notification Center use: convention unverified. Tried https://support.apple.com/en-us/102571 and two mac-help URLs; no failure-placement text found (one returned nothing). Only the HIG text under item 6 is verified.

### 3. Chrome / Edge
- Chrome: each interrupted download maps to a localized status string, default "Download error" (chromium `chrome/browser/download/download_ui_model.cc` FailStateDescription; `chrome/app/generated_resources.grd` IDS_DOWNLOAD_INTERRUPTED_STATUS) — read in the 2026-12-17 research, not re-fetched today. The failure is stored on the download item, so it shows wherever the downloads list shows (chrome://downloads, bubble). That the bubble/shelf and chrome://downloads show the failed state: convention unverified from a help page today (Chrome help answers 95759 and 95669 returned no matching text); known to me only from product use. Extension install approval failing: convention unverified (not looked beyond the Chrome help pages above). Edge: not checked.

### 4. VS Code
- Extension install failure (https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/extensions/browser/extensionsWorkbenchService.ts `promptInstallFailure` and `extensionsActions.ts` `PromptExtensionInstallFailureAction`): the failure is always written to the log (`logService.error`), then by cause: unsupported -> dialog with "More Information"; incompatible / malicious / deprecated / not allowed -> info dialog; release version not found -> error dialog with "Install Pre-Release"; if the prompt itself fails -> `notificationService.error(error)` (toast in the window). So VS Code uses dialogs for failures of an install the user just clicked, where the window is open, and a notification as fallback. Window-closed case does not exist there (convention unverified).
- Background task failure: VS Code guideline above (notification with a "details/logs" link; modal discouraged).

### 5. GitHub Desktop / Docker Desktop
- Docker Desktop (https://docs.docker.com/desktop/settings-and-maintenance/settings/): notifications types include "Error notifications — Always Enabled (cannot be changed)"; "Notifications appear briefly in the lower-right of the Docker Desktop Dashboard, then move to the Notifications drawer, accessible from the top-right of the Dashboard." So: transient in-app toast + a retained drawer; error notifications cannot be turned off. Whether an OS-level toast also appears when the Dashboard is closed: convention unverified (page says Dashboard only).
- GitHub Desktop: source `app/src/lib/stores/notifications-store.ts` shows OS notifications (`showNotification`) for background events such as PR checks failed. For a failure of a user-initiated background git action the UI path is `app/src/ui/dispatcher/error-handlers.ts` -> error dialog in the open window (from the 2026-12-17 research). Closed-window behaviour of such failures: convention unverified. The GitHub docs troubleshooting URL I tried returned no content.

## Summary table
| App | Where the failure shows | Source |
|---|---|---|
| Microsoft guidance ("Action failure") | Non-blocking notification once; modal only if the user must act now; log/status window if the user would not change behaviour | win32/uxguide/mess-notif |
| Windows notifications guidance | Suppressed toast lands in Notification Center, no alert; noisy toasts discouraged | app-notifications-ux-guidance |
| OneDrive | Tray icon state (red cross) + flyout list of problems; toast unverified | support.microsoft.com OneDrive icons |
| Windows Update | Settings > Windows Update page with error codes; toast/history unverified | support.microsoft.com 188c2b0f |
| Apple HIG | Alerts sparingly, not for non-actionable info; badge never the only signal, essential info findable on next open | HIG Alerts, Managing notifications |
| Chrome downloads | Status string on the download item ("Download error" default); UI surfaces unverified today | download_ui_model.cc, generated_resources.grd |
| VS Code | Log always; dialog per cause (window open); notification fallback; modal discouraged for non-user-initiated | extensionsActions.ts, UX guidelines |
| Docker Desktop | In-app toast then Notifications drawer; error notifications cannot be disabled | docs.docker.com settings |
| GitHub Desktop | OS notification for background CI events; error dialog for user git actions in the open window | notifications-store.ts, error-handlers.ts |
| macOS, Store, Bluetooth, UAC | Convention unverified | — |

## Options that fit rules a-e, and who backs them
Starting point: the person clicked Allow, but the request came from an LLM/bus caller. Rule b gives the caller an error reply; rule e says the person gets the same information; the repo line "a failure first caused by an LLM or background request is shown on the person's next own open" already covers the next-open case.

1. Error reply to the requesting agent plus log (rules b, e). Required in every option. Backing: VS Code (log always), Win32 (log for non-critical).
2. Lasting signal plus reason on next open: tray icon state and a band (rules c, d). Backing: OneDrive (tray icon + list), Docker (retained drawer), Apple HIG (important info findable on open), repo research `multi-failure-problem-display-practice-2026-10-21.md`. Fits rule c as written; no box.
3. One non-blocking OS toast at failure time, naming what did not happen and what to do, clicking opens the band/page. Backing: Win32 "Action failure" (once, asynchronous, user-initiated), Windows toast guidance (Notification Center keeps it). Rules a-e do not list a toast; rule a says "native OS box" when no UI exists, so a toast is a rule amendment. No source found where Docker or OneDrive fire an OS toast with the window closed (unverified).
4. Second native box ("Could not apply ...") — rule a reading (person acted, no UI). Backing: Win32 only as the alternative "if users must address the failure immediately"; VS Code uses dialogs for install failures in an open window. Against: VS Code and Win32 discourage modals for information the user need not act on immediately; rule d requires "never recovers without the user acting", which a taken name or unwritable file may not meet. Weakest fit.
5. Nothing (log only; today's state). No mainstream source found that recommends it; Win32 allows log-only only for information users would not act on, which does not apply to a change the person just approved.

Recommended core (my judgment, not a source claim): 1 + 2, with 3 as the open decision.

## Gaps
macOS, Windows Update toasts/history, Store, Bluetooth, UAC, Chrome bubble/shelf, Edge, extension-approval failure, GitHub Desktop closed-window failures, and Docker/OneDrive OS-toast behaviour with the window closed are unverified.
