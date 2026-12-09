# Edge-case policy in mature app lifecycle / teardown code (collector 3 of 3)

## Key conclusion (read this first)

Mature lifecycle code handles a small, fixed set of cases and reduces everything else to one of four simple rules:

1. **Re-entrancy = return the pending operation.** A second quit/unload request while one is in flight gets the same promise back (VS Code `pendingQuitPromise`, `pendingWillShutdownPromise`, `mapWindowIdToPendingUnload`), or is dropped by a single boolean (`if (this._quitRequested) return;`). No queue, no generation counter.
2. **A failing teardown step is logged and teardown proceeds.** VS Code wraps each shutdown participant in try/catch + `logService.error` and still flushes state; Firefox AsyncShutdown turns a rejecting blocker into a warning ("Make sure that `promise` never rejects"); Windows Terminal wraps `AppHost::Close()` in `CATCH_LOG()` after erasing the window from its list, explicitly accepting a leak to keep the window count deterministic. None of the sources examined roll back to a "built" state on a destroy failure.
3. **Teardown that never completes is bounded by a blunt timeout, then force.** VS Code `kill()`: destroy all windows but "Still do not block more than 1s", then `app.exit()`. Firefox: warn after 10 s, crash the process after 60 s. Windows Terminal: `TerminateProcess` on itself to skip a known XAML teardown crash. Nobody tries to recover or report progress in a richer way than a log line / crash annotation.
4. **Per-window bookkeeping is a central map keyed by window id, entry removed on the platform's "destroyed/closed" event.** Tauri itself does this (`windows.0.borrow_mut().remove(&window_id)` on `TaoWindowEvent::Destroyed`; `manager.on_window_close(label)` removes window + its webviews). Electron's contract: after `closed`, "remove the reference to the window and avoid using it any more". Chromium uses one central KeepAlive registry to decide whether the process lives with zero windows.

Directly relevant to our "Close windows" design:
- In Tauri 2.11.3 `Window::destroy()` returns `Err` **only** when the event-loop proxy send fails (`.map_err(|_| Error::FailedToSendMessage)`), i.e. the event loop is already gone. "Roll back to Built if destroy() returns Err" therefore guards a case where the whole app is exiting anyway. (certain, code read)
- Destroy is fire-and-forget by construction: `destroy()` posts `WindowMessage::Destroy`; the event loop sets `inner = None`; the `Destroyed` event arrives later and removes the store entry. When the store becomes empty Tauri emits `RunEvent::ExitRequested { code: None }` which a tray app must `prevent_exit()`. (certain)
- VS Code's rule for "windows created while teardown runs": a window that is not yet ready is simply allowed to unload, no special path ("Always allow to unload a window that is not yet ready"). (certain)
- Hypothesis to verify: none of the examined projects keep a generation counter for in-flight window creations during teardown, nor a "still waiting after N s" user-facing report. This is not proven exhaustively (6 code bases sampled).

---

## Findings

### F1. VS Code: single quit flag + reuse of pending promise for repeated requests
- claim: Repeated quit requests return the in-flight quit promise; repeated `before-quit` is ignored via a boolean.
- source: https://github.com/microsoft/vscode/blob/4a919354bd8af06fbe6f9cf6ca4e232699e4f485/src/vs/platform/lifecycle/electron-main/lifecycleMainService.ts L288-293, L650-656, L354-356
- quote: `if (this._quitRequested) { return; }` ... `if (this.pendingQuitPromise) { this.trace('Lifecycle#quit() - returning pending quit promise'); return this.pendingQuitPromise; }` ... `if (this.pendingWillShutdownPromise) { return this.pendingWillShutdownPromise; // shutdown is already running`
- confidence: certain
- notes: state = a handful of fields (`_quitRequested`, `pendingQuitPromise`, `pendingWillShutdownPromise`, `phase`), not a full state machine for teardown; there is a `LifecycleMainPhase` enum only for startup phases (Starting/Ready/AfterWindowOpen/Eventually).

### F2. VS Code: per-window unload de-duplicated by a map keyed by window id
- claim: Only one unload per window at a time; second caller gets the same promise; entry removed in `finally`.
- source: same file L525-539
- quote: `// Ensure there is only 1 unload running at the same time` ... `const unloadPromise = this.doUnload(window, reason).finally(() => { this.mapWindowIdToPendingUnload.delete(window.id); });`
- confidence: certain

### F3. VS Code: windows not yet ready are not negotiated with
- claim: A window still loading is unloaded without asking the renderer (the "created during teardown" case collapses to "just close it").
- source: same file L542-547
- quote: `// Always allow to unload a window that is not yet ready` `if (!window.isReady) { return false; }`
- confidence: certain

### F4. VS Code: shutdown participant failures are logged, shutdown proceeds; state flush always runs
- source: same file L362-392
- quote: `// Settle all shutdown event joiners` `try { await Promises.settled(joiners); } catch (error) { this.logService.error(error); }` `// Then, always make sure at the end` `// the state service is flushed.` `try { await this.stateService.close(); } catch (error) { this.logService.error(error); }`
- confidence: certain
- notes: no timeout on the `join()` participants in the normal quit path in this file (`Promises.settled` waits for all). Whether a timeout exists elsewhere (e.g. renderer-side) - unknown.

### F5. VS Code: force path = destroy windows, 1 s cap, then exit; deliberately skips unload
- source: same file L724-767
- quote: `// Still do not block more than 1s` `timeout(1000),` `// Destroy any opened window: we do not unload windows here because` `// there is a chance that the unload is veto'd or long running due` `// to a participant within the window. this is not wanted when we` `// are asked to kill the application.` ... `// Now exit either after 1s or all windows destroyed` `electron.app.exit(code);`
- confidence: certain
- notes: rationale for destroying windows first: `// From extension tests we have seen issues where calling app.exit()` `// with an opened window can lead to native crashes (Linux).`

### F6. VS Code: veto resets the quit request (a single rollback rule, at the decision point, not at destroy)
- source: same file L566-578
- quote: `// a veto resolves any pending quit with veto` ... `// a veto resets the pending quit request flags` `this._quitRequested = false;`
- confidence: certain
- notes: rollback exists only for the user-facing veto (before anything is destroyed). Once a window is past veto it is closed; no rollback of a destroy.

### F7. VS Code: aux (pop-out) window closes during quit are prevented, relying on owner-close to take them down
- source: same file L486-512
- quote: `// When quit is requested, Electron will close all` `// auxiliary windows before closing the main windows.` `// This prevents us from storing the auxiliary window` `// state on shutdown and thus we prevent closing if` `// quit is requested.` ... `// Interestingly, this will not prevent the application` `// from quitting because the auxiliary windows will still` `// close once the owning window closes.`
- confidence: certain
- notes: a simple ordering rule instead of tracking each aux window's teardown.

### F8. VS Code: renderer veto handshake has no main-side timeout in this function
- source: same file L589-612 (`onBeforeUnloadWindowInRenderer`: resolves only on ok/cancel IPC)
- confidence: likely (I read the function; I did not check whether a timeout is applied by a caller or the renderer side)

### F9. Electron: two tiers - negotiated quit vs immediate exit; destroy() guarantees only `closed`
- source: https://github.com/electron/electron/blob/ec6e04945b217e661e38e00daa0a3118077884ac/docs/api/app.md (`app.quit()`, `app.exit()`, events); docs/api/browser-window.md (`win.destroy()`, `closed`)
- quote: app.quit: "Try to close all windows. The `before-quit` event will be emitted first. If all windows are successfully closed, the `will-quit` event will be emitted and by default the application will terminate." app.exit: "Exits immediately with `exitCode`. ... All windows will be closed immediately without asking the user, and the `before-quit` and `will-quit` events will not be emitted." win.destroy: "Force closing the window, the `unload` and `beforeunload` event won't be emitted for the web page, and `close` event will also not be emitted for this window, but it guarantees the `closed` event will be emitted." closed: "After you have received this event you should remove the reference to the window and avoid using it any more."
- confidence: certain
- notes: Electron explicitly does NOT guarantee quit events on Windows session end: "On Windows, this event will not be emitted if the app is closed due to a shutdown/restart of the system or a user logout." -> mature frameworks accept that teardown hooks may not run.

### F10. Electron: window-all-closed is the tray-app hook; default quits only if you don't subscribe
- source: docs/api/app.md, Event 'window-all-closed'
- quote: "If you do not subscribe to this event and all windows are closed, the default behavior is to quit the app; however, if you subscribe, you control whether the app quits or not."
- confidence: certain

### F11. Tauri 2.11.3: destroy() is a message post; Err only if the event loop is gone
- source: ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tauri-runtime-wry-2.11.3/src/lib.rs:2283-2290
- quote: `fn destroy(&self) -> Result<()> { // NOTE: destroy cannot use the \`send_user_message\` function because it accesses the event loop callback self.context.proxy.send_event(Message::Window(self.window_id, WindowMessage::Destroy)).map_err(|_| Error::FailedToSendMessage) }`
- confidence: certain
- notes: `close()` is the same pattern (L2274-2281). So a destroy Err cannot mean "this window refused to die"; it means the event loop closed.

### F12. Tauri 2.11.3: Destroyed event removes the store entry; empty store triggers ExitRequested
- source: tauri-runtime-wry-2.11.3/src/lib.rs:4310-4325 and 4469-4475; tauri-2.11.3/src/app.rs:2540-2548; tauri-2.11.3/src/manager/mod.rs:653-660
- quote: `TaoWindowEvent::Destroyed => { let removed = windows.0.borrow_mut().remove(&window_id).is_some(); if removed { let is_empty = windows.0.borrow().is_empty(); if is_empty { let (tx, rx) = channel(); callback(RunEvent::ExitRequested { code: None, tx }); let recv = rx.try_recv(); let should_prevent = matches!(recv, Ok(ExitRequestedEventAction::Prevent)); if !should_prevent { *control_flow = ControlFlow::Exit; } } } }`; `fn on_window_close(...) { if let Some(window_wrapper) = windows.0.borrow_mut().get_mut(&window_id) { window_wrapper.inner = None; #[cfg(windows)] window_wrapper.surface.take(); } }`; manager: `let window = self.window.windows_lock().remove(label); if let Some(window) = window { for webview in window.webviews() { self.webview.webviews_lock().remove(webview.label()); } }`
- confidence: certain
- notes: Tauri's own per-window cleanup is "central map + remove on Destroyed"; no generation counter, no timeout. The ExitRequested decision uses `try_recv` (synchronous answer required from the RunEvent callback). A late/duplicate Destroyed for an id no longer in the map is a no-op (`if removed`).

### F13. Firefox AsyncShutdown: warn at 10 s, crash at 60 s; hangs are not recovered
- source: https://github.com/mozilla-firefox/firefox/blob/3b9fb2f9da7aca14f092375a815b3194d58f7607/toolkit/components/asyncshutdown/AsyncShutdown.sys.mjs L59-65, L585-590
- quote: `// Display timeout warnings after 10 seconds` `const DELAY_WARNING_MS = 10 * 1000;` `// Crash the process if shutdown is really too long` ... `Services.prefs.getIntPref(PREF_DELAY_CRASH_MS, 60 * 1000); // One minute`; `// Now, spin the event loop. In case of a hang we will just crash without` `// ever leaving this loop.`
- confidence: certain

### F14. Firefox AsyncShutdown: late registrations rejected loudly; blocker errors downgraded to warnings
- source: same file L98-102, L735-738, L786-801
- quote: `// This covers for a possibly rare case, where something may try to add a` `// blocker after wait() is done, that would never be awaited for.`; `throw new Error(\`Phase "${this._name}" is finished, it is too late to register completion condition "${name}"\`)`; `// Make sure that \`promise\` never rejects.` ... `warn(msg, error);` `// The error should remain uncaught, to ensure that it` `// still causes tests to fail.`
- confidence: certain
- notes: policy for "work arriving during teardown" = reject (throw) once the phase is finished; before that, accept and wait.

### F15. Chromium: central KeepAlive registry decides process lifetime; new KeepAlives during shutdown CHECK-fail
- source: https://chromium.googlesource.com/chromium/src/+/main/components/keep_alive_registry/keep_alive_registry.h L19-24, L49-53 (main, fetched 2026-12-06; commit hash not pinned)
- quote: "Centralized registry that objects in the browser can use to express their requirements wrt the lifetime of the browser. ... In particular, this is how the browser process knows when to stop or stay alive." / "True if shutdown is in progress. No new KeepAlive should be registered while shutting down." / "Call when shutting down to ensure registering a new KeepAlive CHECKs."
- confidence: certain
- notes: the tray/background-mode analogue: windows are just one KeepAlive origin; the process lives while any origin is registered. Late registration is a programming error (CHECK), not a handled case.

### F16. Chromium: fast shutdown = skip renderer teardown, report "normal termination"
- source: chrome/browser/lifetime/browser_shutdown.cc L217-220, L251-253, L301-316; content/browser/renderer_host/render_process_host_impl.cc L5827-5840 (main, 2026-12-06)
- quote: "Call FastShutdown on all of the RenderProcessHosts. This will be a no-op in some cases, so we still need to go through the normal shutdown path for the ones that didn't exit here." / "we'd really like to avoid anything which might add further delays to shutdown time." / FastShutdown: "Tell observers that the process exited cleanly, even though it will be destroyed a little bit later. Observers shouldn't rely on this process anymore."
- confidence: certain
- notes: `ShouldIgnoreUnloadHandlers()` returns true for `kEndSession` / `kSilentExit`; desktop non-ChromeOS `ShouldFastShutdownRenderers()` returns false except via that path. Also browser_shutdown.cc L330-332: "WARNING: During logoff/shutdown (WM_ENDSESSION) we may not have enough time to get here." -> accepted, not handled.

### F17. Windows Terminal: central window list + counter; close failures logged, leak accepted; process ends via TerminateProcess
- source: https://github.com/microsoft/terminal/blob/74da6b602c25b333e24261e39fc39a3820ddd0d0/src/cascadia/WindowsTerminal/WindowEmperor.cpp L1119-1191, L1079-1090, L746-751
- quote: "Wrapping it in an exception handler will prevent us from losing track of the window count, at the perceived cost of leaking all the resources. However, the resources were being leaked anyway (since we threw and exited this message handler) so this at least gives back our deterministic window count management." / "We can prevent this by deferring Close() until after the erase() call." / "Posts a WM_QUIT as soon as we have no reason to exist anymore. That basically means no windows and no message boxes." / "There's a mysterious crash in XAML on Windows 10 if you just let _app get destroyed (GH#15410). ... Both problems can be solved and the shutdown accelerated by using TerminateProcess."
- confidence: certain
- notes: order = remove from registry first, then Close() in try/CATCH_LOG. Lifetime = counters (_windowCount, _messageBoxCount) + an `AllowHeadless()` setting (the "keep process alive without windows" mode), not a state machine.

### F18. Qt: quitOnLastWindowClosed is a single boolean; quit can be ignored/held by lockers
- source: https://doc.qt.io/qt-6/qguiapplication.html#quitOnLastWindowClosed-prop
- quote: "This property holds whether the application implicitly quits when the last window is closed. The default is true. If this property is true, the application will attempt to quit when the last visible primary window (i.e. top level window with no transient parent) is closed. Note that attempting a quit may not necessarily result in the application quitting, for example if there still are active QEventLoopLocker instances, or the QEvent::Quit event is ignored."
- confidence: certain
- notes: QEventLoopLocker is a refcount-style keep-alive similar to Chromium's KeepAlive.

## Mapping to the six focus questions

| # | Question | What mature code does | Sources |
|---|---|---|---|
| 1 | Requests during teardown | Same request -> return pending promise / boolean guard. Different late work -> reject loudly (Firefox throw, Chromium CHECK). No queues observed. | F1, F2, F14, F15 |
| 2 | Objects created during teardown | Not-ready window: close without negotiation (VS Code). Registration after shutdown start = programming error. No generation counters observed (hypothesis to verify). | F3, F15 |
| 3 | Destroy/close step fails | Log and continue; remove from registry first. Rollback only at the veto stage, before destruction. | F4, F6, F14, F17 |
| 4 | Teardown never completes | Fixed timeout then force (VS Code 1 s on kill path; Firefox 10 s warn / 60 s crash); TerminateProcess. Electron: OS session end may skip hooks entirely. | F5, F9, F13, F16, F17 |
| 5 | Per-window cleanup | Central map keyed by window id, entry removed on Destroyed/closed (Tauri itself, Windows Terminal, VS Code unload map). | F2, F9, F12, F17 |
| 6 | State machine vs flags | Small set of flags + pending promises/counters (VS Code, WT, Chromium g_trying_to_quit + ShutdownType). Phases exist for ordering (VS Code startup phases, Firefox shutdown phases) rather than for per-window teardown states. | F1, F15, F16, F17 |

## Gaps / not checked
- Spacedrive and other Tauri tray apps: not examined (budget).
- Electron's C++ quit implementation (window_list / browser.cc) not read; Electron statements are from docs only.
- Firefox nsAppStartup quit flow (beyond AsyncShutdown) not read.
- Chromium file refs are to main at fetch time (2026-12-06) without a pinned commit hash; line numbers may drift.
