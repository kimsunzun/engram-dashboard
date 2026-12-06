# S55 — tray follow-ups

Follow-ups collected during the user's manual test of S53 (tray-only launch). Tracking: T-168 (open holds) · T-169 (flake that blocks the U1+U2 QA gate). ADRs: 0455 · 0456 · 0457.

Files: `prd.md` (draft 0.3) · `trd.md` (§5–§6 reviewed 0.9, rest 0.6 — U1 and U2 implemented; U3 and U4 coded and reviewed, committed as ungated snapshots pending manual tray checks, T-168) · `u3-code-facts.md` · ADR-0460.

## Items

1. **"Start at sign-in" shares one registry entry across installs.** `tauri-plugin-autostart` writes `HKCU\...\CurrentVersion\Run\engram-dashboard` (value name = product name), so two dashboards (two data folders, or dev and release) overwrite each other, both show the check, and turning it off in one turns it off in both. Pre-existing on master. Decisions 2026-12-05 (survey: Electron `SetLoginItemSettings`, auto-launch 0.5.0, KeePassXC, SyncTrayzor, Greenshot, ShareX — sources read):
   - Value name per install: `engram-dashboard::<ID>`; the ID and the exe path it was created at are stored in the data folder (which moves with the exe). On start: stored path's exe missing → the folder moved → keep the ID and rewrite our Run value's path (only if it is enabled); stored path's exe still present → this is a copy → new ID. (No app found doing this; most leave a dead entry — KeePassXC, SyncTrayzor — or read as off after a move — Electron.)
   - Turning it off deletes both our `Run` value and our `StartupApproved\Run` value (Electron does both; auto-launch leaves the latter).
   - On start, delete our own dead entries: exact `engram-dashboard::<ID>` names only, exe path missing, skip when the drive itself is absent (removable media), never this install's own entry. No app found doing it, and no report of a risk; the user: 「문제만 없으면 됨. 찌꺼기는제거하는게 맞지.」
   - Migrate the old fixed name `engram-dashboard` (shipped before) to the new name when it points to this exe.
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
   - "Quit" shows a confirmation that the daemon (and every agent it runs) stops too, whether or not agents run, with a "Don't ask again" check; once checked, Quit exits at once (persisted per data folder). User decision 2026-12-05: 「에이전트 상관없이 데몬이 종료된다고 알리고 다시보지 않기 하는게 더 심플하고 괜찮아 보이는데?」 — simpler than counting agents (no shell state, no turn signal); same opt-out idea as OBS `ConfirmOnExit` / qBittorrent `confirmOnExit`. Quit ending the daemon is the S53 decision of 2026-12-03 (PRD R13); the dialog makes it visible.
