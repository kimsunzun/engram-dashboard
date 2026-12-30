# Failure reporting conventions (engram-dashboard)

**Status:** accepted (2026-12-03) — ADR-0446.

How a failure is surfaced, decided by who initiated the action. Out of scope (stays case by case): the wording, whether and how to retry, and which recovery path a surface offers.

## Rules

| # | Who initiated | Where the failure shows |
|---|---|---|
| a | A person who acted and is waiting (tray click, menu item, button, launching the app) | At that spot; in a row of the agent tree a mark stands there and the reason is in the row's tooltip, for a finger the reason as text (`ui-rules.md` R50). No UI exists → a native OS box. UI exists → a band (`NoticeOverlay`) in the window in use. A switch, choice or [Reset] of the settings that could not be saved is said in the band too, not at its row, and that band goes by itself after 15 s (`ui-rules.md` R60, ADR-0598); a typed value keeps its error at its field. |
| b | An LLM or bus caller (`__engramCmd`, daemon bus, `engram` CLI) | An error reply to that caller + a log line. Never a box; never steals focus. |
| c | Nobody waits — background or unattended (boot, sign-in autostart, reconnects) | A log line + a lasting signal (tray icon state, band) + the reason shown when the person next opens the UI. No box. |
| d | Any | A modal or box only when the state never recovers without the user acting. Necessary, not sufficient: when a window exists, such a state still goes on the band, with its action button there (ADR-0342, ADR-0345). |
| e | Any | The person and the LLM get the same information: what a band or box says is also in the error reply or a status query, and a band button runs the same command the LLM calls. |

- "Log" follows `logging-conventions.md` (level, throttling repeated failures, no secrets).
- A failure first caused by an LLM or background request is shown to the person on their next own open (rule a), not when the earlier request failed.

## Exceptions and known limits

- **Exception — ADR-0281 (with ADR-0270 decision 4):** when the daemon refuses the shell's command registration, the shell shows a native error box (non-blocking) although no person initiated it, and the LLM is not told (the cause stays in the log). User decision; it departs from rules c and e.
- **Exception — the `engram-tray.exe` launcher (S53):** when it cannot find or start `engram-dashboard.exe` it ends with exit code 1 and shows nothing, although a person launched it. It links std only and has no UI, so no box is possible; departs from rule a.
- **Exception — a settings tab after a leave not started in the page (S37 follow-ups; every tab since S79, `SettingsPanelHost.tsx`):** a person's own in-page leave waits for the panel's sends still in flight and stops with the error on a refusal or no answer. When the panel is removed by a path other than its in-page leave controls (an agent or bus command, a tab drag to another window, a native window close, Quit, a reload), the outcome of the person's command is not shown: it is logged where the webview survives (an agent or bus command, a tab drag to another window), and a native window close, Quit or a reload can lose it entirely. Also: a Remove answered "removed for this run, not saved" does not stop a person's in-page leave — its restart warning shows in the Other PCs section line if the panel stays and is only logged when the leave goes on. Departs from rule a; `docs/process/S37-multi-daemon/trd-pc-link-followups.md` §4-1, §4-6, §8 (D8).
- **Known limit — framework-owned dialogs we cannot suppress:** in release builds Tauri shows its own modal when the WebView2 runtime is missing (`tauri-runtime-wry` `WebviewRuntimeNotInstalled`), also on a UI build an LLM or background request started.

## Evidence

- ADR-0134 decision 4 (`docs/decisions/0134-put-the-release-data-folder-in-an-engram-data-subfolder-of.md`) — data folder not writable: no fallback, fail clearly and tell the user (a).
- ADR-0138 (`docs/decisions/0138-write-the-release-log-to-a-file-synchronously-stdout-goes.md`) — the log file is written synchronously so the last line before a startup failure survives; the log is the record for b and c.
- ADR-0180 decisions 2, 8 (`docs/decisions/0180-connection-events-are-announced-in-a-strip-and-only-what.md`) — a popup only for a state that never recovers without the user; decided per app, so one lost daemon among several stays a band (d). Both cases it listed have since moved to the band (ADR-0342, ADR-0345).
- ADR-0270 decision 4 (`docs/decisions/0270-the-shell-does-not-depend-on-the-agent-crate-remove-the.md`) · ADR-0281 (`docs/decisions/0281-when-the-daemon-refuses-the-shells-command-registration-the.md`) — the exception above.
- ADR-0276 (`docs/decisions/0276-the-state-file-notice-overlays-the-layout-instead-of-pushing.md`) · ADR-0277 (`docs/decisions/0277-the-connection-lost-notice-also-overlays-the-layout-instead.md`) · ADR-0287 (`docs/decisions/0287-all-strip-notices-stack-in-a-layer-that-covers-the-layout.md`) — every band stacks in one overlay in every window; the band/popup split of ADR-0180 stands (0287 decision 3); the LLM reads the same state-file fact through `restore.status` `saves` (0276 decision 4 — e).
- ADR-0283 decisions 4–5 (`docs/decisions/0283-webview-data-folder-root-webview-static-windows-in-setup-all.md`) — see Open points.
- ADR-0302 decisions 1, 5 (`docs/decisions/0302-window-state-is-a-bus-command-closing-main-hides-all-windows.md`) — a person's button calls the same bus command (e); an LLM show or raise never steals focus (b).
- ADR-0341 decision 5 (`docs/decisions/0341-preset-folder-entry-claude-reads-it-natively-through-add-dir-codex-gets-only-what-it-lacks-a-missing-folder-blocks-launch.md`) — person and LLM callers receive the same launch notice; the daemon log records it every launch (e).
- ADR-0342 (`docs/decisions/0342-daemon-version-mismatch-shows-on-the-existing-connection-failure-surface-no-new-popup.md`) — a version mismatch shows on the existing connection band, no new popup; the shell logs it at warn (a, d).
- ADR-0344 (`docs/decisions/0344-version-mismatch-band-carries-one-confirmed-stop-action-no-automatic-restart.md`) · ADR-0350 (`docs/decisions/0350-connection-band-has-two-kinds-and-the-shell-owns-one-stop-path-3-2-u5.md`) · ADR-0356 (`docs/decisions/0356-version-mismatch-band-only-informs-and-carries-no-stop.md`) — the connection band's two kinds; the band's 「Reconnect」 and the LLM's in-page `connection.reconnect` run the same start (e). The band carries no stop, and no LLM path stops the daemon (ADR-0451): the person stops it from the tray (「Stop daemon」) or with Quit, which run the shell's one stop path with or without a UI.
- ADR-0345 (`docs/decisions/0345-reconnect-action-sits-on-the-disconnected-band-not-a-popup-so-the-app-stays-operable-while-disconnected.md`) — reconnect budget exhausted: a band button, not a popup; the app stays operable (a, d).
- ADR-0346 (`docs/decisions/0346-network-failures-retry-without-limit-on-a-capped-backoff-token-and-version-refusals-stop-at-the-first-refusal.md`) — network failures retry without limit and repeated failures are logged throttled; refusals stop at once and the band shows the cause (c).
- ADR-0361 decision 1 (`docs/decisions/0361-the-launch-block-and-built-ins-a-library-unavailable-block-stands-alone-a-built-in-never-blocks-rows-not-about-a-library-file-carry-a-kind-tag.md`) · ADR-0387 decision 3 (`docs/decisions/0387-a-launch-skips-what-is-absent-and-blocks-on-what-exists-but.md`) — a launch block gives the same row on the screen and to LLM read entrances (e); see Open points.
- `docs/research/blocked-launch-error-display-practice-2026-10-18.md` — NN/g: show the error near its source, modals only for severe errors; Microsoft: dialogs for app-wide errors (a, d).
- `docs/research/relink-and-error-popup-practice-2026-10-18.md` — Microsoft InfoBar: an inline notice that stays until closed for errors that changed app state; JetBrains: brief balloon + retained record (band, c).
- `docs/research/multi-failure-problem-display-practice-2026-10-21.md` — failures gather in one panel with an always-present entry point to reopen it (lasting signal, c).
- `docs/research/state-file-error-notice-practice-2026-10-05.md` — Windows Terminal and VS Code notify on settings load/write failure; the decided shape is a notice plus the LLM learning it through a state query (c, e). Only an uncertain report (Chrome corrupt Preferences) uses a modal.
- VS Code UX guidelines, Notifications (https://code.visualstudio.com/api/ux-guidelines/notifications) — "Don't: Show a modal dialog for actions that are not explicitly initiated by the user"; "Do: Only use modal dialogs if you need immediate user interaction" (b, c, d).

## Open points

- **ADR-0231 decision 6** (`docs/decisions/0231-input-sent-mid-turn-stands-in-a-queue-list-above-the-input.md`) — a person's mid-turn input that is rejected or discarded is erased with no notice (the discard/failure notice was deferred). Departs from rule a.
- **ADR-0283 decision 5** — main window creation failure at launch: error log + app exit, no box. Departs from rule a when a person launched. It applies to the boot build only: a runtime UI build failure (the first UI open after a tray-only launch) does not end the app — ADR-0443 decision 8 (`src-tauri/src/pc/windows/ui_host.rs`): the UI enters `Failed` for the process, the tray and the daemon keep working, and each person's open gets one restart box (at most one on screen; none when Tauri already showed its missing-WebView2 dialog); an LLM or bus open gets the error reply and no box (rule b).
- **ADR-0283 decision 4** — webview data folder not writable: fallback + warn log, no lasting signal. Undecided whether rule c's lasting signal applies to a safe fallback.
- **ADR-0387 decision 3** — the launch-block row text on screen is short and fixed; the cause stays in `args` for the log and the LLM caller. Undecided whether that meets rule e.
