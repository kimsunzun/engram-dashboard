# PRD — Tray follow-ups (S55)

- Status: draft 0.3 · 2026-12-06 (PRD+TRD review rounds 1–2 applied) · every user-visible choice was decided by the user on 2026-12-05 (recorded in `README.md`) · no decision open · tracking: none (this folder is the list).

## 1. What · why

The user's manual test of S53 (tray-only launch) found four problems:

1. **"Start at sign-in" is shared by every install.** `tauri-plugin-autostart` writes one `HKCU\...\CurrentVersion\Run\engram-dashboard` value (value name = product name). Two dashboards (two data folders, or dev and release) overwrite each other, both show the check, and turning it off in one turns it off in both. Deleting a portable folder leaves a dead entry behind. Pre-existing on master.
2. **Centered status texts touch the slot edges** when the slot is narrow — no horizontal padding.
3. **No way to go back to the tray-only state.** Once the UI is built it can only be hidden (still resident); S53 made the tray-only state but nothing returns to it. The tray menu also has no "hide" for the main window.
4. **Quit silently stops the daemon and its agents.** That is the S53 decision (PRD R13), but nothing tells the user.

## 2. Scope / non-goals

Scope:
- Per-install sign-in autostart entry, kept correct across a moved folder and a copied folder, with cleanup of our own dead entries and migration of the old fixed name.
- One shared padded style for the centered status texts.
- Tray menu: stateful hide/open item, new "Close windows", separators as in R7.
- "Close windows": unload every window and webview, keep the tray, the daemon and its agents (back to the tray-only state of S53).
- First-hide notice, once per data folder.
- Quit confirmation naming the daemon stop, with "Don't ask again", persisted per data folder.
- A bus command for each new action (LLM-first control).

Non-goals:
- Changing the title bar (minimize, maximize, eye-slash stay; no close button there).
- Counting busy agents for a narrower Quit confirmation (the turn signal is not available to the shell; revisit after agent-harness-plugins merges).
- A settings screen (none exists — ADR-0372).
- Per-install entries on other OSes: the product ships Windows only (CI and release are windows-x64); elsewhere the plugin path stays as it is.
- Two release installs running at the same time: the single-instance lock is the bundle identifier (`{identifier}-sim`, ADR-0029/0137), so only one release install runs at a time — pre-existing, not changed. At sign-in with two release entries on, the first one started runs; the later `--hidden` launches reach it and are ignored.
- Changing what Quit does (it still stops the daemon — S53 R13).

## 3. Requirements

Autostart (item 1):
- R1. Each install has its own sign-in entry. The value name is `engram-dashboard::<ID>`; the ID is created once and stored in the data folder together with the exe path it was created at.
- R2. On start: if the stored exe path no longer exists, the folder moved — keep the ID and, only if our entry is enabled, rewrite our Run value's path to the current exe. If the stored exe path still exists and is a different file from the current exe, this is a copy — create a new ID (the copy starts with sign-in off).
- R3. The tray check shows only this install's entry.
- R4. Turning it off deletes this install's `Run` value and its `StartupApproved\Run` value.
- R5. On start, delete our own dead entries: only exact `engram-dashboard::<ID>` names whose exe path is missing; skip an entry whose drive is absent (removable media) or on a network path; never this install's own entry. On start, an old fixed-name value (`engram-dashboard` from release builds, `engram-dashboard-dev` from dev builds) that points to this exe is migrated to this install's new name.

Status texts (item 2):
- R6. The centered status texts (agent tree empty list, agent slot connecting / no target, reference graph status, window boot failure, view loading) get 8px horizontal padding and centered text, from one shared style.

Tray and windows (item 3):
- R7. Tray menu, top to bottom: one window item whose label follows the main window state ("Hide main window" when shown, "Open main window" otherwise); "Close windows" (disabled when no window is loaded); separator; the daemon item; separator; the two check items; separator; Quit.
- R8. "Close windows" (ko 「창 닫기」) unloads every window and webview. The tray, the daemon and its agents keep running. The app is then in the S53 tray-only state; "Open main window" or launching the exe builds the UI again.
- R9. The first time the user hides the windows (title-bar eye-slash, closing main, or the tray item — not a hide by a bus/LLM command), one notice says the app keeps running in the tray. It is shown once per data folder; the flag is persisted.
- R10. Quit shows a confirmation that the daemon and every agent it runs stop too, whether or not agents run, with a "Don't ask again" check. Once checked, Quit exits at once; the choice is persisted per data folder. Cancel leaves everything running.
- R11. Each new action is reachable as a bus command, following `docs/reference/llm-command-conventions.md`: Close windows gets one; hide/open already have `window.hideAll` / `window.showAll`. Quit stays a person's action (ADR-0451); only its "Don't ask again" choice is reachable, as a setting through `settings.*`.
- R12. New UI texts exist in English and Korean (ADR-0372 · 0373).

## 4. Acceptance criteria

- AC1. Two installs (two folders, run one after the other) each turn sign-in on: the Run key holds two values `engram-dashboard::<ID1>` and `engram-dashboard::<ID2>` pointing to their own exe; each tray shows its own check; turning one off removes only its `Run` and `StartupApproved\Run` values.
- AC2. Move an install folder with sign-in on, start it: its Run value now points to the new path; the ID is unchanged; no new value appears.
- AC3. Copy an install folder (the original still on disk, not running), start the copy: the copy shows sign-in off; the original's value is untouched.
- AC4. Delete a folder whose sign-in was on, start another install: the dead value is gone. A value whose drive is absent stays. Values not matching `engram-dashboard::<ID>` exactly stay.
- AC5. An old `engram-dashboard` (release) or `engram-dashboard-dev` (dev) value pointing to this exe becomes `engram-dashboard::<ID>` after start; the check stays on.
- AC6. In a narrow slot the status texts have 8px left/right space and wrap centered.
- AC7. Tray menu shows the items of R7 in order; the window item's label flips with hide/open; "Close windows" is greyed out in the tray-only state.
- AC8. "Close windows" with agents running: all windows and WebView2 processes are gone, the tray stays, the daemon and the agents still run; "Open main window" rebuilds the layout as at a launch.
- AC9. First user hide in a fresh data folder shows the notice once; later hides and a restart do not show it again; a `window.hideAll` bus call neither shows it nor uses it up.
- AC10. Quit shows the confirmation; Cancel keeps the app, daemon and agents; OK exits and stops the daemon; with "Don't ask again" checked the next Quit exits with no dialog, also after a restart.
- AC11. `window.unloadAll` has the same effect as the tray "Close windows"; `settings.set app.confirmQuit true` brings the Quit confirmation back.

## 5. Open decisions

None — all user-visible choices were made on 2026-12-05 (`README.md`). Placement and form of the notice and dialog are TRD choices; they follow the conventions cited in the README.

## 6. Risks

- Writing the Run key directly bypasses `tauri-plugin-autostart`; the plugin and our code must not fight over the same value (the plugin's own value name is the old fixed name).
- Deleting registry values belonging to other installs: limited to the exact name pattern and a missing exe; an absent drive is skipped.
- Unloading every webview while the daemon link and output routing assume a window may exist — the S53 zero-window state must be reached the same way as a tray-only boot.
- Losing unsaved screen state when windows are unloaded — layout and window state must be saved first.
- A modal confirmation with no window loaded must still be shown (native dialog, not the webview).
