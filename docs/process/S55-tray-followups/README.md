# S55 — tray follow-ups

Follow-ups collected during the user's manual test of S53 (tray-only launch). Tracking: none yet (this folder is the list until the work starts).

## Items

1. **"Start at sign-in" shares one registry entry across installs.** `tauri-plugin-autostart` writes `HKCU\...\CurrentVersion\Run\engram-dashboard` (value name = product name), so two dashboards (two data folders, or dev and release) overwrite each other, both show the check, and turning it off in one turns it off in both. Pre-existing on master. Fix direction: a value name that identifies the install (e.g. a short hash of the install folder); check how other apps name it first.
2. **Centered status texts have no horizontal padding** — the text touches the slot edges when narrow. Places (code read): agent tree empty list (`AgentList.tsx`), agent slot connecting / no target (`LayoutLeaf.tsx`), reference graph status (`.rg-status`), window boot failure and view loading (`WindowLayout.tsx` `centerStyle`). Fix: 8px horizontal padding + centered text like `SlotErrorBoundary` (`p-2 text-center`), one shared style instead of four copies.
3. **Main window: hide and close are both needed.** User decisions 2026-12-05:
   - Title bar unchanged: minimize, maximize, eye-slash = hide all windows. No close button there — a close next to hide invites accidental clicks (user; no app found with a close next to a hide button).
   - Tray menu (convention: one stateful window item — Signal, Telegram, OBS, qBittorrent; Quit last after a separator — OBS, qBittorrent, Podman, Rancher):
     ```
     Hide main window / Open main window   (label follows the window state)
     Close windows                          (new; disabled when no window is loaded)
     ─────
     Start daemon / Stop daemon
     ─────
     ✓ Start at sign-in
     ✓ Start daemon on launch
     ─────
     Quit
     ```
   - "Close windows" (ko 「창 닫기」, no parenthesis — 「그냥 괄호 없는게 맞는것 같은데?」) unloads the windows and webviews; the tray, the daemon and its agents stay — back to the tray-only state; reopen with "Open main window" or by launching the exe. No app was found with such an item (our own feature); quitting the whole app stays in "Quit" (「앱 전체종료는 이미 있잖아?」).
   - The first hide shows one notice that the app keeps running in the tray, once per data folder (persisted flag, as Signal `shown-tray-notice` / qBittorrent `closeToTrayNotified`) — 「같은 방식이면 그렇게하고」.
   - Each new action gets a bus command (LLM-first control).
   - "Quit" asks for confirmation when agents are alive (`is_live`; the shell keeps the count from the daemon's agent list — no protocol change, no overlap with S5x agent-harness-plugins), saying the daemon and N agents stop, with a "Don't ask again" check (OBS `ConfirmOnExit`, qBittorrent `confirmOnExit` are settings). No agents or no daemon link → no dialog. Claude's call at the user's word (「너가 알아서 해」): asking only while agents *work* (OBS, qBittorrent ask only with active work) needs a turn signal that half the backends lack and that the shell does not receive — revisit after the agent-harness-plugins branch merges; asking on every alive agent alone would show almost every time, hence the opt-out. Quit ending the daemon is the S53 decision of 2026-12-03 (PRD R13); the user noted it may surprise users and the dialog makes it visible.
