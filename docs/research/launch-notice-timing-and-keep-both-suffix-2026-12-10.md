# Launch-notice popup timing and keep-both name suffix — convention research (2026-12-10)

Scope: two questions from main. Every claim carries a source; "unverified" marks what could not be read at the source. Sources fetched 2026-12-10 from default branches (line numbers may drift).

## Q1. Launch-notice popup timing

### Findings

| App / project | Behaviour | Source |
|---|---|---|
| VS Code notification toasts | Auto-hide by severity: Info 10 s, Warning 12 s, Error 15 s (`PURGE_TIMEOUT`). The timer is not paused: when it fires and the toast is sticky, has keyboard focus, or the mouse is over it, a new full timer is scheduled (`hideAfterTimeout()`), so elapsed time is not carried over. Also waits while the window is unfocused. No length scaling. | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/notifications/notificationsToasts.ts (lines ~54-58, ~386-418) |
| VS Code notification model | `sticky` getter: error with actions is sticky; a toast that got expanded is sticky; running progress is sticky. Message capped at 1000 chars (`MAX_MESSAGE_LENGTH`), not tied to timing. Missed toasts stay in the Notification Center. | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/common/notifications.ts |
| Fluent UI React v9 Toast | Default `timeout: 3000` ms; options `pauseOnHover`, `pauseOnWindowBlur` (timer pauses and resumes); `intent` info/success/error/warning only drives styling and politeness (assertive for error/warning); same default timeout for all intents. | https://github.com/microsoft/fluentui/blob/master/packages/react-components/react-toast/library/src/state/vanilla/createToaster.ts (line 30) · .../state/types.ts · .../components/ToastContainer/useToastContainer.ts |
| Radix Toast | `duration` default 5000 ms; "Pauses closing on hover, focus and window blur"; Esc closes a focused toast; Space/Enter on Action/Close closes. Docs: an auto-closing toast "should not be held open to acquire a user response"; when a response is needed use an `AlertDialog` styled as a toast. | https://www.radix-ui.com/primitives/docs/components/toast |
| Sonner | `TOAST_LIFETIME = 4000`; hover pauses (timer effect checks `expanded`/`interacting`/hidden document); only `loading` toasts and `Infinity` skip the timer; error/warning have the same timer as success; an action click dismisses unless default is prevented. Timer is not paused by focus alone. | https://github.com/emilkowalski/sonner/blob/main/src/index.tsx |
| WCAG 2.2 SC 2.2.1 Timing Adjustable | Time limits set by content need turn off / adjust / extend (extend: at least 20 s warning and a simple action; adjust up to 10x). Auto-disappearing content falls under SC 2.2.2 (auto-updating content needs pause/stop/hide); the page does not mention toasts, so applying it to toasts is an inference. | https://www.w3.org/WAI/WCAG22/Understanding/timing-adjustable.html · https://www.w3.org/WAI/WCAG22/Understanding/pause-stop-hide.html |
| Windows app notifications | `duration` attribute is `short` or `long` (no default stated); docs of the older WinRT overview: long toast stays 25 s (secondary reading: short about 5-7 s). | https://learn.microsoft.com/en-us/uwp/schemas/tiles/toastschema/element-toast · https://learn.microsoft.com/en-in/previous-versions/windows/apps/hh779727(v=win.10) (seconds only via web-search excerpt; page text did not show them) |
| JetBrains IDE balloons | Balloons "appear for a short period of time and then disappear automatically"; sticky balloons stay until closed; every notification stays in the Notifications tool window until cleared. Platform-default timed balloon about 10 s and "suggestions" are sticky (from a search excerpt of the plugin SDK docs, not read on the page). | https://www.jetbrains.com/help/idea/notifications.html · https://plugins.jetbrains.com/docs/intellij/notifications.html (redirects to informing-users.html — not read) |
| Material Design 3 snackbar | Snackbar with an action stays until the user acts or dismisses; one without disappears on its own (search excerpt of the guidelines; page body is JS-rendered and was not fetchable). The 4-10 s range is a commonly cited number I could not confirm at the source. | https://m3.material.io/components/snackbar/guidelines |
| GitHub Primer | No published toast/timeout guidance found. Primer Banner has `onDismiss` (shows a dismiss button), no auto-dismiss prop. A toast proposal (never finalised, closed stale) lists configurable auto-dismiss time, a switch to disable it, and "if keyboard shortcut is used, it should not auto-dismiss". | https://primer.style/product/components/banner/ · https://github.com/primer/react/issues/674 |

### Answers to the specific questions
- Default duration, info vs warning: only VS Code differentiates (10 s vs 12 s vs 15 s). Libraries use one default (Fluent 3 s, Sonner 4 s, Radix 5 s) and treat severity as styling and screen-reader politeness.
- Warnings/errors stay until dismissed: not as a rule. VS Code makes only error-with-actions sticky; JetBrains and Material make action/suggestion notifications persistent.
- Pause on hover/focus: Radix (hover, focus, window blur), Fluent (hover, window blur; focus via shortcut), Sonner (hover, hidden tab), VS Code (hover and focus, but restarts the full timer).
- Scaling with text length: none of the sources read does it. unverified for Android (`AccessibilityManager` recommended timeout) — not checked.
- Keyboard dismissal: Radix Esc on a focused toast; Fluent and VS Code expose focus movement only (no dismiss key in the files read).
- Toasts with actions: persist in VS Code (errors) and Material; Radix says do not use a toast when a response is required.

### Recommendation
Keep main's draft: warning-level notice, about 12 s auto-hide, timer held while hovered or keyboard-focused (restart the full 12 s on leave, as VS Code does; resuming the remainder as Fluent/Radix do is equally acceptable), close with the × button, and Esc when the toast has focus. Reason: 12 s is exactly VS Code's warning timeout, the nearest desktop-IDE precedent, and pause-on-hover/focus plus a close control is what Radix, Fluent and Sonner ship and what WCAG 2.2.1/2.2.2 asks of auto-disappearing content. Do not scale by text length (no precedent); if a notice is multi-line and must not be lost (for example "terminal omitted instructions"), also keep it re-readable (the agent view or a log row), as VS Code's Notification Center and JetBrains' Notifications tool window do, instead of making the toast sticky. Make it sticky only if the toast gains an action button.

### Unverified
- Material snackbar 4-10 s, Windows toast short/long seconds (5-7 s / 25 s), and JetBrains 10 s timed balloon: seen only in search excerpts or older docs, not on a readable primary page.
- Primer has no timing guidance to cite; Fluent story page (storybooks.fluentui.dev) was not readable, defaults taken from source.
- Whether SC 2.2.1 formally covers toasts is an inference (the Understanding page does not mention them).

## Q2. Restore / keep-both name suffix

### (a) Findings in other products

| App | Taken name behaviour | First suffix · spacing | Source |
|---|---|---|---|
| KDE Dolphin / KIO | Rename suggestion appends " (1)", then increments an existing " (n)". | (1) · space | https://github.com/KDE/kcoreaddons/blob/master/src/lib/io/kfileutils.cpp (`makeSuggestedName`, `suggestName`); used by https://github.com/KDE/kio/blob/master/src/core/copyjob.cpp (lines ~1502, ~1815, ~3132) |
| GNOME Files (Nautilus) | Copy into a taken name gets a copy-style name via `nautilus_filename_for_copy` (count argument). Translation catalogs carry `" (copy)"` and `"%s (another copy)%s"`, so the pattern is "name (copy)", "name (another copy)", then ordinals. The function body itself was not read. | words, not a number | https://gitlab.gnome.org/GNOME/nautilus/-/blob/main/src/nautilus-file-operations.c (`get_unique_target_file`, line ~3442) · po files of https://github.com/GNOME/nautilus |
| VS Code explorer (paste/duplicate) | Default `simple` naming: "name copy", then "name copy 2" (no parentheses; first numbered suffix is 2). `smart` mode increments a trailing number. | "copy", then 2 · space | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/files/browser/fileActions.ts (`incrementFileName`, lines ~355-380) |
| Windows Explorer, "Keep both" | The post confirms a number is added to the copied file's name but gives no format. The "name (2)" form and the "name - Copy" form for pasting into the same folder are from knowledge. unverified | (2) · space (unverified) | https://devblogs.microsoft.com/oldnewthing/20190604-00/ (no format stated) |
| Windows Recycle Bin restore into a taken name | unverified: no source found; the repo's own research also marks it unconfirmed (`docs/research/s25-ui-conventions-b-delete-trash-2026-12-08.md` line 57). | unverified | — |
| macOS Finder, "Keep Both" | Community reports only: a copy gets "name 2", a move gets "name copy". unverified (no Apple page) | 2, no parentheses (unverified) | search excerpts (macworld hints thread); no primary source |
| JetBrains | Not found; not checked beyond search. unverified | — | — |

Take-away: no single convention. Explorer-family and our current code use "(2)" with a space for the second item; KDE starts at "(1)"; VS Code and GNOME use the word "copy" and no parentheses.

### (b) What our code does today
- Restore: `crates/engram-dashboard-asset-library/src/ops.rs` `put_back` (line ~2125): loop `n in 1..=KEEP_BOTH_TRIES` (1,000); `n == 1` is the original path, `n >= 2` is `numbered(path, n, file)` = `" ({n})"` inserted before the last extension for a file, appended for a folder. Result: `review (2).md`, `review (3).md` … With `keep_both` false a taken name is that row's `conflict` `name-exists`; never overwrites.
- Move / copy `on_conflict=KeepBoth`: `keep_both` (line ~4095) loops `n in 2..=KEEP_BOTH_TRIES` through `kept_name` → `numbered`: same `name (2)`, `name (3)`.
- Copy into its own folder: `copy_name` (line ~5233) via `place_copy_named` (line ~2748): n=1 ` - Copy`, n>=2 ` - Copy (n)` (ADR-0409 decision 3 / UD3, English regardless of UI language).
- Agent duplicate: `crates/engram-dashboard-agent/src/manager.rs` `pick_suffix` (line ~336), reached through `assign_new_name` (line ~1029) from the `agent.duplicate` body (ADR-0386 decision 8; rule in ADR-0115 / ADR-0123): observed maximum + 1, first suffix 1, no space: `bob` → `bob(1)` → `bob(2)`; a family that empties restarts at 1.
- Docs agree for files: S25 TRD (`docs/process/S25-preset-library/trd.md`, `trd-file-operations.md` line ~106, `trd-file-commands.md` line ~58) and the `library.restore` help text in `prompts/engram-help.md` all say `name (2)`. There is no code/TRD conflict for files; the conflict is only between the file domain (" (2)" with space, first 2) and the agent domain ("(1)" without space, first 1).

### (c) Recommendation
Keep "name (2)" for restore (and move/copy KeepBoth); do not align it with the agent "(1)" form. Reason: the file operations already share one `numbered` helper and one numbering rule (original is the first, the kept one is the second), which matches the Explorer-style convention people see for files, and the agent family is a different domain (live roster handles with a no-space `name(n)` that is addressed by name and reuses numbers after death, ADR-0115). Only change if the UI wants "name (1)" for KDE-like users — no precedent among the products checked requires it.

### Unverified
Windows Explorer and Recycle Bin exact suffix, macOS Finder naming (no Apple source), JetBrains behaviour, and the body of Nautilus `nautilus_filename_for_copy`. Suggest a 2-minute manual check on this Windows machine (TRD U3 already plans one) before the wording is frozen.
