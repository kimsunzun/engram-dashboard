# ADR-0470: The Quit confirmation defaults to Cancel so Enter does not stop the daemon

- Status: Accepted (2026-12-07, basis: user decision 2026-12-07 after a convention survey)
- Related: Amends ADR-0456 (decision 2, buttons Quit / Cancel) · `docs/tracking.md` T-168 (closes hold H11)

## Context
ADR-0456 decision 2 named the Quit confirmation's buttons (Quit / Cancel) but not which one is the default. The U4 code made Quit the default (`nDefaultButton = IDOK`), so Enter or Space on the open dialog stopped the app, the daemon and every agent it runs — an action with no undo. Raised as hold H11 in `docs/tracking.md` T-168. A survey of platform guidelines and app source code was run; the user decided after reading it: 「ㅇㅇ 그럼 리서치대로 하고」.

## Decision
1. In the Windows task dialog (`platform` `dialog::confirm_with_opt_out`) the cancel button is the default: Enter and Space cancel; quitting needs a click on Quit (or moving the focus to it).
2. The plugin OK/Cancel fallback box (used when the process has no comctl32 v6 task dialog or the task dialog fails to open) keeps the plugin's own default; the shell exe always loads v6, so the fallback is not the normal path.

## Rejected alternatives
- Keep Quit as the default (Enter quits) — Windows Terminal (`TerminalPage.xaml` `ConfirmCloseDialog` `DefaultButton="Primary"`) and, likely, VS Code and Firefox do this, but their quit only closes tabs or windows (restored or with nothing running behind them); ours stops the daemon and every agent, which the Microsoft guideline below rules out as a default (rejected directly by the user).
- Give the fallback box a cancel default too — not the normal path: the shell exe always carries the comctl32 v6 manifest, so it runs only when the task dialog fails to open (code: `src-tauri/build.rs`; fallback in `src-tauri/src/tray/quit.rs`); whether the dialog plugin can set a default button was not checked (weak).

## Rationale
- Microsoft Windows UX guidelines (MicrosoftDocs/win32 `desktop-src/uxguide`): Command buttons — "Select the safest (to prevent loss of data or system access) and most secure command to be the default." and "Don't make a destructive action the default command button unless there is an easy way to undo the command."; Dialog boxes — the same with the undo exception; Confirmations — for a risky action the default is "don't proceed (or the safe choice)".
- GNOME HIG (Dialogs): the return key should not activate the affirmative button "if its action is irreversible, destructive or otherwise inconvenient".
- qBittorrent, the closest analog (quitting stops live transfers), defaults its quit confirmation to No (`src/gui/mainwindow.cpp` `setDefaultButton(noBtn)`; read at the source).

## Consequences / invariants
- `confirm_with_opt_out` keeps `nDefaultButton = IDCANCEL`; turning it back makes Enter stop the daemon and its agents.
- No unit test can see the default (the test exe has no task dialog); the check is a row in `docs/unverified-tests.md`.
