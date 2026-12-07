# ADR-0460: Close windows unloads the UI in-process with one Unloading phase and keeps the process and the tray

- Status: Accepted (2026-12-06, basis: user decision on hold H7 · TRD S55 §5–§6 0.9 deep review PASS · teardown survey)
- Related: Amends ADR-0443 (decisions 3 and 4) · Amends ADR-0444 (decisions 1 and 9) · Amends ADR-0447 (decision 3) · ADR-0450 · ADR-0446 · `docs/process/S55-tray-followups/trd.md` §5–§6 · `docs/research/ui-teardown-close-windows-2026-12-06.md`

## Context
S55 adds a tray item "Close windows" (PRD R7, R8): free the memory of every window and WebView2 while the tray, the daemon and its agents keep running, and rebuild the UI on "Open main window" as from a tray-only boot. ADR-0443 made the UI build once per process and its `Built` phase terminal, so an in-process unload had no place. The first design (TRD 0.6) kept the process and handled every teardown case found by review (generation fence for creations in flight, roll back to `Built` on a `destroy()` error, a 4 s "still waiting" box, a per-label unloading set); three review rounds kept finding new liveness cases (hold H7). Main proposed ending the app process and relaunching it `--hidden`. The user rejected that: 「앱 프로세스는 놔두고 … 아이콘은 놔두고 UI만 파괴했다가 살리고 하면 되는거잖아」, and asked to follow mature apps instead of handling every case: 「성숙한 것들 보고 무시할건 무시하고 말건 말고」.

## Decision
1. `UiPhase` gains `Unloading`: `Built → Unloading → Absent`, then the existing build-on-demand path builds again. Only `Built` can unload. This amends ADR-0443 decision 3 (`Built` no longer terminal) and decision 4 (one build per process); a Show asked during `Unloading` is remembered once and claimed together with `Absent` in one UiHost lock.
2. The existing gate (`ui_gate` / `require_ui`) refuses `Unloading` like `Absent`, so every window creation is refused while unloading. `build_window`, the one builder of runtime windows, re-checks the phase after `build()` returns and destroys a window that finished late.
3. The unload destroys every window; the existing `Destroyed` cleanup runs, except that `drop_window_in_model` keeps a live model pop-out (entry, number, no tombstone), deciding inside its own layout lock, so the rebuild reopens it from the in-memory model.
4. `Absent` is taken at Tauri's empty-store `ExitRequested { code: None }` (already prevented): the output router is emptied before Unsubscribe, model windows are marked hidden for usage, then `Absent`.
5. A restore and an unload never overlap: "Close windows" is refused and greyed out while the crash-copy question is unresolved, and restore accept requires `Built` on both callers (amends ADR-0447 decision 3 — a restore accept no longer passes during `Building`).
6. Tray menu (amends ADR-0444 decisions 1 and 9): a window item that toggles Hide / Open, then "Close windows" (enabled in `Shown`, `Hidden` and `Unloading` — pressing it again retries); its LLM path is `window.unloadAll`, which answers at once with the state like `window.showAll` (`CONFLICT` while the crash-copy question is unresolved).
7. Not handled on purpose, as the surveyed apps do not: no roll back on a `destroy()` error (log; retry or Quit), no generation fence, no wait box or wait in `window.unloadAll`.

## Rejected alternatives
- End the app process without stopping the daemon and relaunch a tray-only instance — no in-process teardown, but the tray icon blinks and the process boundary changes. Rejected directly by the user (weak on its own; rejected directly by the user).
- TRD 0.6: in-process unload with a generation fence, roll back to `Built`, a 4 s report box and a per-label unloading set — review: three rounds each found new liveness cases; code: Tauri 2.11.3 `destroy()` only posts a message and errs only when the post fails, so the rollback guards an almost unreachable case (review · code).
- Keep the pop-outs by not saving the layout during the unload instead of keeping them in the model — code: the rebuild reads the in-memory model, not the saved file, so a pop-out dropped from memory would not come back (code).

## Rationale
- Survey (medium, cross-family review applied): apps that destroy their UI and keep a tray (Clash Verge Rev, Ollama's Windows app, Rancher Desktop) treat teardown as fire-and-forget with one state flag and rebuild through the cold-start path; mature lifecycle code (VS Code, Firefox, Windows Terminal) logs a failing teardown step and continues without rollback.
- Code facts (read 2026-12-06): every creation already passes one gate; `destroy()` emits no `CloseRequested`, so the `Destroyed` path is the only model-drop path an unload reaches; Tauri frees a label before our `Destroyed` handler runs and raises `ExitRequested { code: None }` after the last one; the crash-copy question only moves from `Awaiting` to `Answered`.
- Review: TRD 0.7 → 0.9 deep (lead, lifetime lens, Codex gpt-6.2-sol high) PASS; the restore/unload class that recurred was closed by the never-overlap rule instead of per case.

## Consequences / invariants
- Code anchors: `ui_host.rs` (phase, gate, `Absent` step), `commands/popout.rs` `build_window` re-check and `drop_window_in_model` keep rule, `lib.rs` `ExitRequested` handler, `state/restore.rs` / `commands/state.rs` accept requires `Built`, `tray` menu state.
- A new window builder that bypasses `build_window` would escape the late-creation re-check and could keep the store non-empty, so `Absent` never comes.
- A new model-drop path reachable during `Unloading` would lose pop-outs on reopen.
- Comments that say main lives as long as the app (`commands/popout.rs`, `lib.rs`, `view_commands.rs`) become false with this change and are rewritten with it.
- Risk carried to QA: reopening while the destroyed windows' WebView2 browser process is still exiting may fail main's creation (phase `Failed`, Quit recovers); not reproduced.
