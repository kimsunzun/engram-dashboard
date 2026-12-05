# S55 — tray follow-ups

Follow-ups collected during the user's manual test of S53 (tray-only launch). Tracking: none yet (this folder is the list until the work starts).

## Items

1. **"Start at sign-in" shares one registry entry across installs.** `tauri-plugin-autostart` writes `HKCU\...\CurrentVersion\Run\engram-dashboard` (value name = product name), so two dashboards (two data folders, or dev and release) overwrite each other, both show the check, and turning it off in one turns it off in both. Pre-existing on master. Fix direction: a value name that identifies the install (e.g. a short hash of the install folder); check how other apps name it first.
2. **Centered status texts have no horizontal padding** — the text touches the slot edges when narrow. Places (code read): agent tree empty list (`AgentList.tsx`), agent slot connecting / no target (`LayoutLeaf.tsx`), reference graph status (`.rg-status`), window boot failure and view loading (`WindowLayout.tsx` `centerStyle`). Fix: 8px horizontal padding + centered text like `SlotErrorBoundary` (`p-2 text-center`), one shared style instead of four copies.
3. **Main window: hide and close are both needed.** User decision 2026-12-05:
   - Keep the eye-slash button = hide all windows (unchanged).
   - Add a close (×) button = close the UI: windows and webviews are unloaded, the tray, the daemon and its agents stay — back to the tray-only state; reopen from the tray or by launching the exe. Quitting the whole app stays in the tray "Quit" (「앱 전체종료는 이미 있잖아?」).
   - The first hide shows one notice that the app keeps running in the tray, once per data folder (persisted flag, as Signal `shown-tray-notice` / qBittorrent `closeToTrayNotified`).
   - Convention survey (2026-12-05): most tray apps hide on close and quit from the tray (Signal, qBittorrent, Telegram, Slack, Rancher Desktop); awareness is handled by a one-time notice (Signal, qBittorrent); none found with separate hide and close buttons.
