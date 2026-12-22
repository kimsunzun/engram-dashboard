# Error message wording conventions for localized daemon refusals

Date: 2026-12-17
Scope: base for mapping daemon error codes (INTERNAL, CONFLICT, ...) to localized sentences (English original, Korean translation) in the Tauri + React app.

## Questions
1. Microsoft guidance on error messages (content, tone, raw codes, where details go, wording patterns).
2. Apple HIG, GNOME HIG, Google Material - same points briefly.
3. How mainstream apps (VS Code, GitHub Desktop, Chrome, Windows) handle unknown/internal errors.
4. Recommended English wording for five cases (conflict, internal write failure, target gone, not connected/no answer, client-checked invalid input).
5. Whether to show the raw code/detail at all.

Verification note: pages below were fetched on 2026-12-17 (WebFetch / raw GitHub). Items marked "search summary" come from a web search summary only and were not read on the page itself. Items marked "convention unverified" could not be confirmed.

## Findings

### Q1. Microsoft
Sources: [Win32 Error Messages](https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error) (note on page: written for Windows 7, "much of the guidance still applies in principle"), [Win32 Error Message Guidelines](https://learn.microsoft.com/en-us/windows/win32/debug/error-message-guidelines), [Windows apps - Writing style](https://learn.microsoft.com/en-us/windows/apps/design/style/writing-style), [Business Central error UX guidelines](https://learn.microsoft.com/en-us/dynamics365/business-central/dev-itpro/developer/devenv-error-handling-guidelines).
- What it must say: "A problem. States that a problem occurred. A cause. Explains why. A solution." (mess-error). The debug guideline asks: "What happened and why? What is the end result for the user? What can the user do to prevent it from happening again?"
- Qualities: relevant, actionable, user-centered ("not in terms of what the code is unhappy with"), brief, clear, specific, courteous ("Users shouldn't be blamed"), rare.
- Tone: "Be warm and relaxed ... Even when things break, don't blame the user ... Your app should take responsibility instead" (Writing style). "Focus on the problem, not the user action that led to the problem, using the passive voice as necessary" (mess-error). No exclamation marks, no ALL CAPS.
- Raw codes / programmer text: "Programmer error messages ... have no meaning or value to users ... conditionally compile all such messages so that they are automatically removed from the release version" (mess-error). "Completely useless" messages = no specific problem and nothing to do. "Do not use technical jargon" (error-message-guidelines). "Whenever possible, replace the generic messages from the system message-table resources with a detailed message that is specific to the problem"; "Write a separate error message for each known cause ... unless you cannot determine the cause" (error-message-guidelines). So: a generic fallback is allowed only for truly unknown causes.
- Where details go: supplemental instruction holds extra details, cause, steps; keep it to about three sentences; full file paths go there, not in the main instruction (mess-error). IT-professional audiences: log files preferred (mess-error). If a message has multiple audiences, "separate text for administrators, end users, and developers" (error-message-guidelines). A "Show details" expander is not mandated by these pages (convention unverified here).
- Wording patterns (main instruction templates, mess-error): "[subject] can't [perform action]", "[subject] can't [action] because [reason]", "'[object]' is currently unavailable", "[Device or setting] isn't [available | found ...]". Sentence-style capitalization, no final period for statements. Title = command/feature or program name, not the problem; do not put "error" in the title (error-message-guidelines). Close button, not OK (OK implies problems are OK).
- Avoid the message entirely: "Can the problem be corrected automatically? If so, handle the problem and suppress the error message." Deleting an already-deleted file is "not an error from the user's point of view" (mess-error).
- Contractions: Business Central guide recommends common contractions (don't, you're) used consistently (search summary, page not re-read).
- "Couldn't ..." phrasing: the Win32 templates use "can't" (present tense, "Use present tense whenever possible"). The exact "Couldn't" pattern and the Microsoft Writing Style Guide error-message page (learn.microsoft.com/style-guide) were not found at the URLs tried (404 on a-z-word-list-term-collections/term-collections/error-messages; the MicrosoftDocs/microsoft-style-guide repo tree showed no error-message page). Convention unverified for "Couldn't"; "can't" is the documented form.

### Q2. Apple, GNOME, Material
- Apple HIG [Alerts](https://developer.apple.com/design/human-interface-guidelines/alerts) (read via developer.apple.com/tutorials/data/design/human-interface-guidelines/alerts.json): "be direct, and use a neutral, approachable tone ... avoid being oblique or accusatory, or masking the severity". Title "clearly and succinctly describes the situation"; "describe what happened, the context in which it happened, and why". "Avoid writing a title that doesn't convey useful information - like 'Error' or 'Error 329347 occurred'." Informative text "only if it adds value", complete sentences.
- GNOME: current HIG [Dialogs](https://developer.gnome.org/hig/patterns/feedback/dialogs.html): "Error dialogs should be avoided where possible, since they are disruptive"; toasts for simple non-critical errors. [Writing style](https://developer.gnome.org/hig/guidelines/writing-style.html): neutral tone, short text, user terms "rather than terms from the underlying system". Retired wiki [Handling errors](https://wiki.gnome.org/Design(2f)HIG(2f)Planning(2f)HandlingErrors.html): "Make clear ... what went wrong, why it went wrong, and what we should do next"; apologetic when the software fails. A Details button is mentioned in the Geary design page ([wiki.gnome.org/Apps/Geary/Design/Notifications](https://wiki.gnome.org/Apps(2f)Geary(2f)Design(2f)Notifications.html)) per search summary only - not a current HIG rule (convention unverified for current HIG).
- Material: current M3 [Text fields](https://m3.material.io/components/text-fields/guidelines): error text "should describe how to avoid the error" (search snippet, page not fully read). Material 1 [Errors](https://m1.material.io/patterns/errors.html) (no longer maintained): "Clearly communicate what is happening", "Describe how a user can resolve it", "do not imply that they are the user's fault", "don't offer an option like 'Try again' in cases where you can detect that the operation will fail", snackbars not for critical/persistent errors. No guidance on raw codes found.

### Q3. Mainstream apps, concrete patterns
- VS Code: [src/vs/base/common/errorMessage.ts](https://github.com/microsoft/vscode/blob/main/src/vs/base/common/errorMessage.ts). `toErrorMessage` returns the exception's own message if present; for Node system errors a wrapper "A system error occurred ({0})"; with nothing usable: "An unknown error occurred. Please consult the log for more details." So: generic localized sentence + pointer to the log; detail is not mapped per code. Stack only when `verbose`.
- GitHub Desktop: [app/src/lib/git/core.ts](https://github.com/desktop/desktop/blob/development/app/src/lib/git/core.ts) `GitError`: message = `gitErrorDescription` (friendly text from dugite `getDescriptionForError`, `isRawMessage=false`) else the raw terminal output (`isRawMessage=true`) else "Unknown error (exit code N)". The full command, stdout/stderr and parsed error go to `log.error` (same file, around lines 395-415). [app/src/ui/dispatcher/error-handlers.ts](https://github.com/desktop/desktop/blob/development/app/src/ui/dispatcher/error-handlers.ts): per-code handlers (PushNotFastForward -> "needs pull" dialog, MergeConflicts, NotAGitRepository / missing repository, LFS mismatch); everything unhandled goes to `defaultErrorHandler` -> `presentError`. Pattern: map known codes to a specific message plus an action; fall back to raw text; log full detail.
- Chrome download errors: [components/download/.../download_ui_model.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/download/download_ui_model.cc) `FailStateDescription` maps each FailState to one string id; default is `IDS_DOWNLOAD_INTERRUPTED_STATUS` = "Download error" ([chrome/app/generated_resources.grd](https://github.com/chromium/chromium/blob/main/chrome/app/generated_resources.grd)). Examples: "Internet disconnected. Please check your internet connection and try again." and "The server could not find the file." No numeric code is shown in this string.
- Chrome error page: [components/error_page/common/localized_error.cc](https://github.com/chromium/chromium/blob/main/components/error_page/common/localized_error.cc): table `net_error_options` maps each net error to heading + summary + suggestions + a Reload button; the raw short code (`net::ErrorToShortString`, e.g. ERR_...) is passed as the separate `errorCode` string, and suggestion details sit under a "Details" button. Pattern: friendly sentence primary, code as secondary line, extra detail behind Details.
- Windows Settings "Something went wrong" + error code: only user Q&A threads were found ([example](https://learn.microsoft.com/en-us/answers/questions/4049621/windows-update-something-went-wrong-try-to-reopen)); no Microsoft design doc or source. Convention unverified (UI source is closed).

### Q4. Recommended wording per case
Derived from the sources above (template "can't ... because ..." from Win32; no blame; sentence case; no "Error:" prefix; next step given). "Couldn't" is a recommendation by analogy to Win32 "can't" present-tense templates; see Q1 caveat.
- (a) Conflict: "Couldn't save your changes because this PC was changed somewhere else. Reload and try again."
- (b) Internal write failure: "Couldn't save the change. Try again. If it keeps failing, check the log." Do not name the peers file or the daemon internals in the main sentence.
- (c) Target gone: if the user's goal is removal, treat as success and refresh the list silently (Win32: not an error from the user's point of view). For edit/other actions: "This PC was already removed. The list has been refreshed."
- (d) Not connected / no answer: "Couldn't reach the daemon. Check that it's running, then try again." (cf. Chrome "Please check your internet connection and try again.") Offer Retry. Do not offer "Try again" when the failure is known to be permanent (Material 1).
- (e) Invalid input checked client-side: show the inline field message ("Enter a name with letters and numbers only."); the daemon refusal for this case should be unreachable. If it still arrives, use a generic "Couldn't save the change because a value isn't valid." (Win32: prevent the error; "explain the correct values").
- Unknown code fallback: "Something went wrong and the change wasn't saved. Try again." (VS Code / Chrome pattern: generic localized sentence + code elsewhere.)

### Q5. Show the raw code/detail?
- Not in the main sentence: Apple names "Error 329347 occurred" as a bad title; Win32 calls code-centric text "programmer error messages" to be removed from releases.
- Where it may live: log (VS Code, GitHub Desktop `log.error`, Win32 for IT audiences), or a secondary line / Details disclosure (Chrome error page code + Details button). A "Copy details" button is not documented by any mainstream source I read (convention unverified).
- Recommendation (my judgment, not a source claim): primary localized sentence; keep code and daemon detail in the log and optionally a muted secondary line (e.g. "Code: CONFLICT") that is selectable; never show the daemon's English detail string as the main text.

## Recommendation summary

| Case | English wording | Source |
|---|---|---|
| Version conflict | Couldn't save your changes because this PC was changed somewhere else. Reload and try again. | Win32 mess-error template "can't ... because ..." |
| Internal write failure | Couldn't save the change. Try again. If it keeps failing, check the log. | VS Code errorMessage.ts ("consult the log"); Win32 error-message-guidelines |
| Target gone | (removal) no error, refresh; (other) This PC was already removed. The list has been refreshed. | Win32 mess-error "already being deleted" |
| Not connected / no answer | Couldn't reach the daemon. Check that it's running, then try again. | Chrome generated_resources.grd network strings; Material 1 Errors |
| Client-checked invalid input | Inline field text stating the valid values; fallback: Couldn't save the change because a value isn't valid. | Win32 mess-error (prevent, explain correct values) |
| Unknown code | Something went wrong and the change wasn't saved. Try again. | VS Code errorMessage.ts; Chrome FailStateDescription default |
| Raw code/detail | Log + optional muted secondary line; never the main text | Apple HIG Alerts; Chrome localized_error.cc; GitHub Desktop core.ts |

## Gaps
- Microsoft Writing Style Guide dedicated error-message page: not found (tried learn.microsoft.com/en-us/style-guide/... path above; GitHub repo tree).
- "Couldn't" vs "can't": Microsoft docs read use "can't"; "Couldn't" unverified.
- Apple HIG: no statement about codes beyond the title rule. GNOME current HIG: Details-button rule unverified. Windows Settings error-code pattern: unverified.
