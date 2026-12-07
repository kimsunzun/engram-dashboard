# UI teardown while process + tray stay alive — collector branch 1 (direct peers)

## Key conclusion (read first)
Of the shipping apps checked, the ones that really throw the UI away keep the code very small and handle almost none of the edge cases our rejected design covered:
- **Clash Verge Rev (Tauri v2)** destroys only the single `main` WebviewWindow (`let _ = window.destroy();`). It **ignores the destroy result**, does not wait for `Destroyed`, has no generation counter for windows being created, no timeout or "still waiting" report, and no rollback. What it does guard: a 3-state atomic (Normal/In/Exiting) with compare-exchange so entering or leaving twice does nothing; `prevent_exit()` on the ExitRequested that fires when the last window goes; a 625 ms debounce on show/toggle; and a generation counter, but only for its **auto-enter timer** and its listeners, not for windows.
- **Ollama Windows app (Go + webview/WebView2)**: when the native window is closed, the WM_QUIT that the UI window posts is turned into `Terminate()+Destroy()` of the single webview. A mutex plus a nil check makes this safe to call twice. Extra WM_QUITs are drained. A tray click calls `Run()`, which builds a new webview if the pointer is nil. Nothing else is handled.
- **Rancher Desktop (Electron)** lets the main BrowserWindow really close (destroyed) unless quitOnClose is set. `openMain()` → `createWindow()` looks up `windowMapping[name]` → `BrowserWindow.fromId` and makes a new window when that lookup is falsy. There is no teardown state machine. Broadcasts skip `isDestroyed()` windows.
- **Podman Desktop (Electron)** does **not** destroy. It hides on close (`e.preventDefault(); browserWindow.hide()`) and calls `destroy()` only when it is quitting. The code gives no reason (no memory comment).
- In Tauri 2.11.3 itself, `destroy()` only posts a message. It returns Err **only if the event loop proxy cannot send** (the loop is gone). So "roll back to Built if destroy() returns Err" covers a case that in practice only happens during process shutdown. The label stays registered until the `Destroyed` event runs (`manager.on_window_close(label)`), and that is the one race that matters (see T3).
- Implication (hypothesis to verify, not proven to cover every app): mature peers treat teardown as fire-and-forget plus an idempotent state flag, and they rebuild through the same path as a cold start. The edge cases they actually guard are re-entry (double enter/exit), keeping the process alive (prevent_exit), and duplicate close or quit signals.

---

## Findings

### C1. Clash Verge Rev — lightweight mode destroys the main window
- claim: Entering lightweight mode moves an atomic from Normal to In (compare-exchange) and then destroys the main window. A second call is skipped.
- source: https://github.com/clash-verge-rev/clash-verge-rev/blob/cc074d89677ae12edc3cc786d1d03a5362a379f6/src-tauri/src/core/lightweight.rs#L173-L181
- quote: `if !try_transition(LightweightState::Normal, LightweightState::In) { ... "无需进入轻量模式，跳过调用" ... return false; } record_state_and_log(LightweightState::In); WindowManager::destroy_main_window(); true`
- confidence: certain

### C2. Clash Verge Rev — destroy result ignored, no wait for Destroyed
- claim: `destroy_main_window` throws away the Result of `window.destroy()` and reports Destroyed at once. On macOS it also switches to the accessory activation policy (dock icon hidden).
- source: .../src-tauri/src/utils/window_manager.rs#L274-L286 @cc074d8
- quote: `if let Some(window) = Self::get_main_window() { let _ = window.destroy(); logging!(info, Type::Window, "窗口已摧毁"); ... return WindowOperationResult::Destroyed; } WindowOperationResult::Failed`
- confidence: certain
- notes: It destroys one window only (label "main"). The app has no pop-outs or spare windows to sweep.

### C3. Clash Verge Rev — rebuild goes through the normal show path
- claim: Leaving lightweight mode (tray, hotkey, macOS reopen) moves In to Exiting, calls `show_main_window()`, re-arms the auto-timer listeners and sets Normal. `show_main_window` builds a new window when `get_webview_window("main")` is None. The new window is built hidden and shown on PageLoadEvent::Finished.
- source: lightweight.rs#L183-L203; window_manager.rs#L84-L105; utils/resolve/window.rs#L79-L100 @cc074d8
- quote: `WindowState::NotExist => { ... if Self::create_window(true).await { ... tokio::time::sleep(std::time::Duration::from_millis(50)).await; WindowOperationResult::Created`; `.visible(false) // 等待主题色准备好后再展示` ... `.on_page_load(... if payload.event() != PageLoadEvent::Finished { return; } window.show(); window.set_focus())`
- confidence: certain
- notes: `exit_lightweight_mode` sets Normal even when `show_main_window` returned Failed or NoAction (the result is not checked). Visible ignore.

### C4. Clash Verge Rev — debounce limiter on window operations
- claim: Show and toggle are rate-limited to one per 625 ms. A request inside that window is dropped (NoAction) and not queued.
- source: window_manager.rs#L28-L42 @cc074d8
- quote: `const WINDOW_OPERATION_DEBOUNCE_MS: u64 = 625;` / `logging!(debug, Type::Window, "window operation rate limited");`
- confidence: certain (code); likely (that this is its only defence against double clicks and rapid open/close, inference)

### C5. Clash Verge Rev — keeps the process alive after the last window is destroyed
- claim: On ExitRequested it calls `prevent_exit()` while in lightweight mode (unless it is quitting), and also for any user-triggered exit request (code None).
- source: src-tauri/src/lib.rs#L406-L417 @cc074d8
- quote: `if core::lightweight::is_in_lightweight_mode() && !handle::Handle::global().is_exiting() { api.prevent_exit(); } else if code.is_none() { api.prevent_exit(); ...`
- confidence: certain
- notes: This is required because Tauri raises ExitRequested when the window store becomes empty (see T2).

### C6. Clash Verge Rev — generation counter exists, but only for the auto-lightweight timer
- claim: TIMER_GENERATION invalidates stale countdown callbacks and window listeners. Its comment says why: Tauri may defer unlisten while it is delivering an event. Nothing like it exists for window creation in flight.
- source: lightweight.rs#L90, #L220-L265 @cc074d8
- quote: `// Unlisten can be deferred while Tauri is delivering an event.`
- confidence: certain (it exists); "no window-creation generation" is certain for the files read (lightweight.rs, window_manager.rs, resolve/window.rs) and not checked repo-wide.

### C7. Clash Verge Rev — the default close does not destroy
- claim: The main window's CloseRequested is prevented and the window is hidden. Destroying happens only when lightweight mode is entered, either by hand or by the auto timer after N minutes (default 10) hidden.
- source: lib.rs#L299-L303; lightweight.rs#L237-L252 @cc074d8
- quote: `api.prevent_close(); if let Some(window) = WindowManager::get_main_window() { let _ = window.hide(); }`; `auto_light_weight_minutes.unwrap_or(10)`
- confidence: certain

### C8. Clash Verge Rev — visibly ignored (inferred, not tested)
- claim: Open requested during teardown is not handled. If exit is called before Tauri has processed `Destroyed`, `get_webview_window("main")` may still return the old handle. The state would then read Hidden (`is_visible().unwrap_or(false)`) and `activate_window` would run on a dead window, log "partial failure" and return Failed, while lightweight state still ends at Normal.
- source: inference from window_manager.rs#L53-L73,#L110-L121 + T3 below
- confidence: uncertain (reasoned from the code; not reproduced; the 625 ms debounce makes it unlikely in practice)

### O1. Ollama Windows app — native close terminates and destroys the webview, the tray stays
- claim: The tray message loop sees the WM_QUIT the UI window posts. If the UI is running, it calls UITerminate instead of exiting, and drains any further WM_QUITs.
- source: https://github.com/ollama/ollama/blob/5823000cfc7ce4f4d30b291503eeedd0441a9510/app/wintray/eventloop.go#L35-L47
- quote: `// Ignore WM_QUIT messages from the UI window, which shouldn't exit the main app` / `slog.Debug("converting WM_QUIT to terminate call on webview")` / `// Drain any other WM_QUIT messages`
- confidence: certain

### O2. Ollama — Terminate is idempotent through mutex + nil, with destroy outside the lock
- claim: Terminate takes the mutex, returns if the webview is nil, otherwise swaps in nil, unlocks, then calls `wv.Terminate(); wv.Destroy()`. IsRunning is `webview != nil`. No error handling, no wait, no timeout.
- source: app/cmd/app/webview.go#L498-L521 @5823000
- quote: `wv := w.webview\n\tw.webview = nil\n\tw.mutex.Unlock()\n\twv.Terminate()\n\twv.Destroy()`
- confidence: certain

### O3. Ollama — rebuild on demand through Run()
- claim: `Run(path)` (under the same mutex) builds a new webview if nil: created hidden, shown when the page calls the bound `ready`. If the webview exists, it pushes history and shows. A tray click calls `focusUI`, which shows during onboarding and otherwise calls UIRun("/connect").
- source: app/cmd/app/webview.go#L50-L67,#L217-L219,#L486-L495; app/wintray/eventloop.go#L193-L199 @5823000
- quote: `if w.webview == nil { ... wv := webview.New(debug) // start the window hidden hideWindow(wv.Window())`; `wv.Bind("ready", func() { showWindow(wv.Window()) })`
- confidence: certain

### O4. Ollama — the in-page close button hides, the native close destroys
- claim: The JS-bound `close` only hides the window. Teardown happens only on the native close path (WM_QUIT). This mixes hide and destroy depending on which close is used. No reason is given.
- source: app/cmd/app/webview.go#L228-L230 @5823000
- quote: `wv.Bind("close", func() { hideWindow(wv.Window()) })`
- confidence: certain (code); the intent is unknown

### R1. Rancher Desktop — the main window really closes and is recreated by openMain
- claim: Main window 'closed' quits the app only when quitOnClose is set. Otherwise the window is gone and the app stays alive with its tray. `createWindow(name)` reuses or restores `getWindow(name)` (`BrowserWindow.fromId(windowMapping[name])`) and otherwise makes a new BrowserWindow. `openMain` is called from the tray, second-instance and activate.
- source: https://github.com/rancher-sandbox/rancher-desktop/blob/1dfd70a116a0875c99662351bd65507a61d53cbd/pkg/rancher-desktop/window/index.ts#L53-L74,#L117-L138,#L184-L193; background.ts#L144-L150,#L694-L709
- quote: `window.on('closed', () => { const cfg = getSettings(); if (cfg.application.window.quitOnClose) { ... app.quit(); } });`; `let window = getWindow(name); if (restoreWindow(window)) { return window; } window = new BrowserWindow(options);`; `Electron.app.on('window-all-closed', () => { // On macOS, hide the dock icon. Electron.app.dock?.hide(); });`
- confidence: likely. The code is certain. That nothing else prevents close on the main window was checked only in window/index.ts and background.ts greps, so it is not exhaustive.
- notes: Stale `windowMapping` entries are left in place. It relies on `fromId` returning a falsy value for destroyed windows (Electron behaviour not checked here; "uncertain"). Broadcast guard: `if (window && !window.isDestroyed()) window.webContents.send(...)` (index.ts#L727-L733). No teardown state, no in-flight handling seen.

### P1. Podman Desktop — hide-only close-to-tray, destroy only to quit
- claim: On close it calls preventDefault and hides (and hides the macOS dock). It destroys and quits when ExitOnClose is set, when the tray icon is off, or for an update. `before-quit` destroys once, guarded by a `destroyed` flag.
- source: https://github.com/podman-desktop/podman-desktop/blob/c10e08b59ae6a9896bedbb19eb8f15cfe39b8dcf/packages/main/src/mainWindow.ts#L197-L232
- quote: `e.preventDefault(); if (!exitonclose) { browserWindow.hide(); if (isMac()) { app.dock?.hide(); } } else { browserWindow.destroy(); app.quit(); }`; `let exitonclose = isLinux(); // default value`
- confidence: certain
- notes: No reason is stated for hide over destroy. Also `show: false` + ready-to-show with the comment "If you install `show: true` then it can cause issues when trying to close the window" (electron/electron#25012).

### T1. Tauri 2.11.3 — destroy() is a fire-and-forget post; Err only when the event loop is gone
- claim: `Window::destroy` → runtime `destroy()` sends `WindowMessage::Destroy` through the event-loop proxy. The only error is FailedToSendMessage.
- source: ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tauri-runtime-wry-2.11.3/src/lib.rs:2283-2290; tauri-2.11.3/src/window/mod.rs:1798-1801
- quote: `/// Destroys this window. Similar to [`Self::close`] but does not emit any events and force close the window instead.`; `.send_event(Message::Window(self.window_id, WindowMessage::Destroy)).map_err(|_| Error::FailedToSendMessage)`
- confidence: certain
- notes: On the event loop, `WindowMessage::Destroy` → `on_window_close` sets `window_wrapper.inner = None` and, on Windows, `surface.take()` (lib.rs:4371-4373, 4469-4475). The wrapper is removed from the store only on tao `Destroyed`.

### T2. Tauri — destroying the last window raises ExitRequested{code: None}
- claim: On tao Destroyed, the wrapper is removed. If the store is then empty, ExitRequested is raised, and the loop exits unless the app calls prevent_exit.
- source: tauri-runtime-wry-2.11.3/src/lib.rs:4310-4325
- quote: `let removed = windows.0.borrow_mut().remove(&window_id).is_some(); if removed { let is_empty = windows.0.borrow().is_empty(); if is_empty { ... callback(RunEvent::ExitRequested { code: None, tx }); ... if !should_prevent { *control_flow = ControlFlow::Exit; }`
- confidence: certain
- notes: `code: None` is "requested by user interaction" (tauri-2.11.3/src/app.rs:225-233). So "close all windows" lands in the same handler arm as a user-initiated exit. Clash Verge tells the two apart with its lightweight flag (C5).

### T3. Tauri — the label is released only when Destroyed is processed
- claim: The Tauri manager forgets the label in `on_event_loop_event`, when it sees `WindowEvent::Destroyed`. Until then `get_webview_window(label)` can still return the handle, and building a new window with the same label can fail with "a window with label `{0}` already exists".
- source: tauri-2.11.3/src/app.rs:2537-2546; tauri-2.11.3/src/error.rs:38
- quote: `if let RuntimeRunEvent::WindowEvent { label, event: RuntimeWindowEvent::Destroyed } = &event { manager.on_window_close(label); }`
- confidence: certain (mechanism); likely (that the label-collision error is what you hit when open is requested during teardown, inferred and not reproduced)
- notes: This is the one teardown race a Tauri app actually exposes. Among the peers, Clash Verge does not handle it beyond the debounce. Ways to avoid it (hypothesis): use a new label for each build, or treat "build failed: already exists" as retry-later.

---

## Not checked / abstain
- Motrix: `src/main/ui/WindowManager.js` returned 404 at HEAD (the path may have moved); not investigated. unknown.
- Windhawk, PowerToys (separate on-demand UI process model): not checked in this branch. unknown.
- No Tauri issue or discussion about "destroy webview to save memory" turned up in 3 `gh search issues` queries on tauri-apps/tauri (empty results, likely because of query wording). Absence NOT established.
- Spacedrive (local clone) not inspected.
- Whether any of these apps destroys several windows (pop-outs or a spare) in one teardown: none of the apps checked has that shape. Each tears down exactly one webview. Hypothesis to verify: multi-window sweep plus a spare window is beyond what peers show.

## Edge-case matrix (what peers visibly handle vs ignore)
| Edge case (from our rejected design) | Clash Verge | Ollama | Rancher | Podman |
|---|---|---|---|---|
| Re-entrant enter/exit | handled (atomic CAS) | handled (mutex + nil) | n/a | n/a |
| Keep process alive after last window | handled (prevent_exit) | n/a (own tray loop; WM_QUIT intercepted) | Electron default (window-all-closed handler doesn't quit) | n/a (hide) |
| Duplicate close/quit signals | debounce 625 ms | drain WM_QUIT | — | `destroyed` flag on before-quit |
| destroy() Err → rollback | ignored (`let _ =`) | ignored (no error path) | — | — |
| Wait for late Destroyed / timeout report | ignored | ignored | ignored | — |
| Window creation in flight during teardown (generation) | ignored for windows (generation only for timer) | serialized by mutex | ignored | — |
| Open requested during teardown | ignored (see C8, T3) | serialized by mutex | ignored | — |
| Per-window resource cleanup | none seen besides unlisten of close/focus listeners | none | stale mapping left; isDestroyed guard on send | — |
| Build hidden, show on first paint | yes (PageLoad Finished) | yes (`ready` binding) | not seen | yes (ready-to-show) |

Most expensive step this time: tracing Tauri's destroy → Destroyed → label release through the local tauri / tauri-runtime-wry sources.
