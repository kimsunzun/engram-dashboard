# UI teardown: framework mechanics (branch 2 of 3)

Versions read locally (pinned by I:/Engram/apps/engram-dashboard-wt2/Cargo.lock): tauri 2.11.3, tauri-runtime-wry 2.11.3, wry 0.55.1, tao 0.35.3, webview2-com 0.38.2.
Paths below are relative to ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/.

## Key conclusion (read this first)

1. **destroy() is always queued and fire-and-forget.** It only posts a message to the event loop. Its only error is "could not post", which happens only when the event loop is gone (the app is exiting). So "roll back to Built if destroy() returns Err" covers a case that only happens during shutdown. Drop it. (certain)
2. **Teardown takes two hops on Windows, and Destroyed always arrives later.** Hop 1: the queued Destroy message drops the tao Window. Dropping it does not call DestroyWindow. It posts a private message instead. Hop 2: when that message is handled, the window gets WM_DESTROY, and only then do tao/Tauri emit Destroyed. Destroyed is also the point where the runtime frees the webviews (WebView2 controller.Close()) and where Tauri removes the label from its registry. So "late Destroyed" is how the framework works, not a rare edge case. The simple design is to treat Destroyed as the only "gone" signal and keep no state of your own. (certain)
3. **The one real race: rebuilding a label before its Destroyed arrives fails.** \`prepare_window\` returns \`WindowLabelAlreadyExists\` while the old label is still registered. Two simple fixes: wait for Destroyed of the labels you need, or build with fresh labels. A generation counter is not needed for this. The macOS id-reuse bug (tauri#16717) does not apply to Windows as described. Whether Windows HWND reuse can cause the same thing is unknown. (certain on the code; HWND part uncertain)
4. **Commands are processed in order (FIFO).** destroy() and window creation from a non-main thread go through the same tao proxy queue. A creation queued before a destroy is fully handled first, so "creation in flight during teardown" cannot interleave inside the framework. The only race is the label check in point 3, which runs on the calling thread before anything is queued. (likely: the ordering comes from one proxy queue, but I did not test it)
5. **Process exit after the last window: Tauri sends ExitRequested{code: None}, and the app stays alive only if the callback calls \`api.prevent_exit()\` synchronously.** The runtime reads the answer with \`try_recv()\` right after the callback returns. The event fires only when a Destroyed empties the window store. A tray-only boot (store never had a window) never sends it. Electron is the same: subscribing to \`window-all-closed\` stops the default quit. (certain)
6. **Native resources are freed by Drop, and WebView2 cleans up by itself.** \`Close\` is "synchronous". It "cleans up the underlying browser instance … shut down if no other WebViews are using it". It also releases all event handlers. Microsoft gives no figure for how long the browser process takes to exit. Recreating later works without special handling as long as the environment options are the same. wry sets them the same way every time (system language, scroll-bar style). Creation fails only if a *differently configured* environment uses the same user-data folder while the old browser process is still alive. (certain from docs; teardown time unknown)
7. **Some per-webview Tauri state is NOT cleaned on destroy.** JS event-listener registrations keyed by webview label stay in \`Listeners.js_event_listeners\` (nothing removes them per label). Rust \`Channel\`s you keep hold a \`Webview\` handle (a dispatcher, not the native webview). App-level per-window maps (our shown-set, first-paint hold, pending replies) are ours to clear. Tauri does not know about them. One cleanup hook on Destroyed is enough. (certain on code; impact of the stale JS listeners is likely small and keyed by label, so a recreated window with the same label could inherit stale handler ids: uncertain)

What this suggests we can drop: Err rollback for destroy(), the generation counter (FIFO plus a "wait for Destroyed or use a new label" rule covers it), and probably the 4 s "still waiting" report. Destroyed comes from WM_DESTROY of our own HWND, so it never waits on a WebView2 process. I found no framework mechanism that would make it hang, but I did not prove one cannot exist: hypothesis to verify.

---

## Findings

### Tauri / tauri-runtime-wry / tao

**F1. destroy() and close() only post a message to the event loop. They never run synchronously, even on the main thread.**
- Source: tauri-runtime-wry-2.11.3/src/lib.rs:2274-2290
- Quote: \`// NOTE: destroy cannot use the \\\`send_user_message\\\` function because it accesses the event loop callback\` … \`.proxy.send_event(Message::Window(self.window_id, WindowMessage::Destroy)).map_err(|_| Error::FailedToSendMessage)\`
- Confidence: certain
- Notes: Other dispatcher calls use \`send_user_message\`, which runs inline on the main thread (lib.rs:235-255). close/destroy are special and always use the proxy. Public API docs: tauri-2.11.3/src/window/mod.rs:1793-1801: "Destroys this window. Similar to [\`Self::close\`] but does not emit any events and force close the window instead."

**F2. destroy() can return Err only when sending through the proxy fails, which means the event loop has closed.**
- Source: same lines as F1. tao's \`EventLoopProxy::send_event\` returns Err only for a closed loop (tao docs; tao source not re-read for this line).
- Confidence: certain for "the only Err variant is FailedToSendMessage". likely for "only when the loop is closed".
- Notes: If the window is already gone, the queued message just finds no entry and does nothing (\`on_window_close\` uses \`if let Some(...)\`, lib.rs:4469-4475). No error surfaces.

**F3. How the queued Destroy is handled: \`inner = None\` (drops Arc<tao::Window>) and the softbuffer surface is dropped. The webviews are NOT dropped here.**
- Source: tauri-runtime-wry-2.11.3/src/lib.rs:4371-4373 and 4469-4475
- Quote: \`fn on_window_close(window_id, windows) { if let Some(window_wrapper) = windows.0.borrow_mut().get_mut(&window_id) { window_wrapper.inner = None; #[cfg(windows)] window_wrapper.surface.take(); } }\`
- Confidence: certain

**F4. Dropping a tao Window on Windows posts a private message, and DestroyWindow runs on a later message-pump pass. Destroyed is emitted from WM_DESTROY.**
- Source: tao-0.35.3/src/platform_impl/windows/window.rs:1104-1114 and tao-0.35.3/src/platform_impl/windows/event_loop.rs:1070-1079
- Quote: "The window must be destroyed from the same thread that created it, so we send a custom message to be handled by our callback to do the actual work." \`PostMessageW(..., *DESTROY_MSG_ID, ...)\`. Also: \`WM_DESTROY => { ... subclass_input.send_event(Event::WindowEvent { ..., event: Destroyed }); ...}\`
- Confidence: certain
- Notes: So Destroyed arrives at least one more pump iteration after destroy() is processed. Timing in ms: unknown (not measured). The Arc must actually reach zero. If anything else holds an Arc<Window>, the native window lives on. I did not audit every Arc holder.

**F5. On Destroyed, tauri-runtime-wry removes the WindowWrapper. This drops its webviews (WebView2 controller.Close()). If the store becomes empty, it sends ExitRequested{code: None} and exits unless the callback prevents it synchronously.**
- Source: tauri-runtime-wry-2.11.3/src/lib.rs:4310-4325
- Quote: \`TaoWindowEvent::Destroyed => { let removed = windows.0.borrow_mut().remove(&window_id).is_some(); if removed { let is_empty = ...; if is_empty { let (tx, rx) = channel(); callback(RunEvent::ExitRequested { code: None, tx }); let recv = rx.try_recv(); let should_prevent = matches!(recv, Ok(ExitRequestedEventAction::Prevent)); if !should_prevent { *control_flow = ControlFlow::Exit; } } } }\`
- Confidence: certain
- Notes: Because of \`try_recv\`, \`prevent_exit()\` must be called inside the RunEvent callback, not later from another task. The app-level API is at tauri-2.11.3/src/app.rs:90-95. \`prevent_exit\` is ignored for restart: "This is ignored when using [\`AppHandle#method.restart\`]". Meaning of \`code\`: app.rs:225-233: "[\`Option::None\`] when the exit is requested by user interaction, [\`Option::Some\`] when requested programmatically via [\`AppHandle#method.exit\`]". So prevent_exit on \`code == None\` only is the standard tray pattern, and \`app.exit(n)\` still quits. A tray-only boot never sends this event because no Destroyed empties the store.

**F6. Tauri's own label registry is cleared only on Destroyed, through \`manager.on_window_close(label)\`. That call removes the window and its webviews from the manager maps.**
- Source: tauri-2.11.3/src/app.rs:2541-2546. tauri-2.11.3/src/manager/mod.rs:653-660
- Quote: \`if let RuntimeRunEvent::WindowEvent { label, event: RuntimeWindowEvent::Destroyed } = &event { manager.on_window_close(label); }\` … \`let window = self.window.windows_lock().remove(label); if let Some(window) = window { for webview in window.webviews() { self.webview.webviews_lock().remove(webview.label()); } }\`
- Confidence: certain

**F7. Building a window whose label is still registered fails with WindowLabelAlreadyExists. Since F6 clears the label only at Destroyed, destroy-then-rebuild with the same label right away fails.**
- Source: tauri-2.11.3/src/manager/window.rs:70-72 (also manager/webview.rs:437 for webview labels)
- Quote: \`if self.windows_lock().contains_key(&pending.label) { return Err(crate::Error::WindowLabelAlreadyExists(pending.label)); }\`
- Confidence: certain on the code. The race window itself is inferred from F1+F4+F6 (likely, not reproduced).
- Notes: This is the single real "destroy then recreate" hazard on Windows. Mitigations: wait for Destroyed of the needed labels, use new labels, or retry.

**F8. Window creation from a non-main thread is queued on the same proxy and returns before the native window exists. From the main thread it runs inline.**
- Source: tauri-runtime-wry-2.11.3/src/lib.rs:301-335 (Context::create_window → \`send_user_message(Message::CreateWindow(...))\`), lib.rs:235-255. tauri-2.11.3/src/window/mod.rs:390-415 (prepare_window label check, then runtime.create_window, then attach_window)
- Confidence: likely (control flow read; not traced through attach_window or failure handling inside the event loop)
- Notes: The label check and registration in the manager happen on the calling thread right away. Native creation happens later on the loop, in FIFO order with Destroy messages. What happens to the registered handle if native creation fails inside the loop is unknown (not read).

**F9. JS event listeners keyed by webview label are not removed when a webview or window is destroyed.**
- Source: tauri-2.11.3/src/event/listener.rs:63 (\`js_event_listeners: Mutex<HashMap<WebviewLabel, ...>>\`), :222-251 (listen_js / unlisten_js). Grep of tauri-2.11.3/src for \`js_event_listeners\` finds only the declaration, init, listen_js, unlisten_js, has_js_listener and emit_js_filter. None of them removes a label entry.
- Confidence: certain (exhaustive grep in that crate). Impact: uncertain.
- Notes: emit_js_filter only walks live webviews, so stale entries mostly just leak a little memory. A recreated webview with the *same label* would be sent stale handler ids. The JS side probably ignores unknown ids (not checked). \`has_js_listener\` scans all labels, so a stale \`tauri://close-requested\` registration could make \`CloseRequested\` call \`prevent_close\` on a window with that target (manager/window.rs:171-175). uncertain, not reproduced.

**F10. A Rust \`ipc::Channel\` holds a \`Webview<R>\` clone (a handle) and sends by \`webview.eval(...)\`. It does not keep the native webview alive.**
- Source: tauri-2.11.3/src/ipc/channel.rs:134-170
- Confidence: likely
- Notes: After destroy, eval is sent as a message for a window id that is no longer in the store. I expect it to be silently dropped, or to return an error at send time if the loop is gone. The exact outcome is not verified, so treat it as uncertain. Either way, closing such channels is our cleanup, not the framework's.

**F11. WebContext (one per data directory) is removed on Windows when the last webview that references it drops.**
- Source: tauri-runtime-wry-2.11.3/src/lib.rs:2568-2594
- Quote: \`if web_context.referenced_by_webviews.is_empty() { context_store.remove(&self.context_key); }\` (kept alive only on Linux, see tauri#14626 comment in code)
- Confidence: certain

**F12. Known issue: on macOS, a window built right after another is destroyed can be removed by the old window's late Destroyed, because the NSWindow address is reused as the id.**
- Source: https://github.com/tauri-apps/tauri/issues/16717 (open, filed 2026-12-03)
- Quote: "On macOS, a window built right after another window was destroyed can be removed by the **old** window's \`Destroyed\` event." … "tauri-runtime-wry's \`WindowIdStore\` maps tao ids to Tauri ids and is never cleared."
- Confidence: certain that the issue exists and is macOS-scoped as filed. uncertain whether Windows can hit the same thing through HWND reuse. HWND values carry a reuse counter, so immediate reuse is unlikely, but this is not verified.

**F13. Known issue (Windows): crash after all windows are hidden for a long time, with panic \`assertion failed: flush_paint_messages(...)\` in tao.**
- Source: https://github.com/tauri-apps/tauri/issues/14088 (closed 2026-06-02; tauri 2.8.3, tao 0.34.x)
- Quote (reporter): "All windows were hidden in the background using the window.hide() method, and the application crashed approximately 50 minutes later." The reporter partly fixed a related crash "by intercepting the close request".
- Confidence: certain the report exists. Whether it is fixed in tao 0.35.3 is unknown (I did not read the fixing PR).
- Notes: This is about hidden windows, not destroyed ones. It is relevant because "keep windows hidden" is the alternative to destroying them.

**F14. The "Failed to unregister class Chrome_WidgetWin_0" log line at shutdown is noise.**
- Source: https://github.com/tauri-apps/tauri/issues/7606, maintainer comment
- Quote (FabianLars, MEMBER): "This error can be completely ignored. It's something chromium internal ... it's not the _cause_ of the crash but a consequence of it."
- Confidence: certain (maintainer statement)

### wry / WebView2

**F15. wry's WebView2 Drop calls \`controller.Close()\` (and DestroyWindow for child webviews). Teardown is plain RAII.**
- Source: wry-0.55.1/src/webview2/mod.rs:70-78
- Quote: \`impl Drop for InnerWebView { fn drop(&mut self) { let _ = unsafe { self.controller.Close() }; if self.is_child { let _ = unsafe { DestroyWindow(self.hwnd) }; } ... } }\`
- Confidence: certain. The Close error is discarded (\`let _\`).

**F16. Each wry webview creates its own ICoreWebView2Environment unless one is passed in. Same-config environments share one browser process per user-data folder.**
- Source: wry-0.55.1/src/webview2/mod.rs:133-136 (\`let env = if let Some(env) = &pl_attrs.environment { ... } else { Self::create_environment(...) }\`), :283-360. Options: language from \`GetUserDefaultUILanguage\`, scroll-bar style.
- Confidence: certain

**F17. What Close does on the controller (official docs).**
- Source: https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2controller (Close)
- Quote: "Cleaning up the browser instance releases the resources powering the WebView. The browser instance is shut down if no other WebViews are using it." / "After running \`Close\`, most methods will fail and event handlers stop running. Specifically, the WebView releases the associated references to any associated event handlers when \`Close\` is run." / "\`Close\` is implicitly run when the \`CoreWebView2Controller\` loses the final reference and is destructed." / "\`Close\` is synchronous and won't trigger the \`beforeunload\` event."
- Confidence: certain
- Notes: The JS page gets no beforeunload, so page-side "on unload" cleanup will not run. The Rust side must do it.

**F18. The browser process exits when all associated WebViews are closed. It exits "after all resources have been released", and how long that takes is not documented.**
- Source: https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2environment5
- Quote: "The \`BrowserProcessExited\` event is raised when the collection of WebView2 Runtime processes for the browser process of this environment terminate due to browser process failure or normal shutdown (for example, when all associated WebViews are closed), after all resources have been released (including the user data folder)." / "A handler added with this method is called until removed ..., even if a new browser process is bound to this environment after earlier \`BrowserProcessExited\` events are raised."
- Confidence: certain. Teardown duration: unknown (no figure in the docs).
- Notes: The second sentence means MS explicitly supports binding a new browser process to an environment after the old one exited, so recreating after a full teardown is a supported path.

**F19. Recreating while the old browser process is still alive works if the configuration is the same. It fails only if the configuration differs.**
- Source: https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model ("Multiple environment objects")
- Quote: "If you create multiple \`CoreWebView2Environment\` objects that are configured the same way (including sharing the same user data folder), they will represent the same user data folder and the same associated collection of processes." / "If you try to create a \`CoreWebView2Environment\` using a user data folder which another \`CoreWebView2Environment\` is already using, and you don't configure the two \`CoreWebView2Environment\` objects the same, for example if they were created with different \`CoreWebView2EnvironmentOptions.Language\` values, then the second \`CoreWebView2Environment\` will fail to create \`WebView2\` objects."
- Confidence: certain
- Notes: One theoretical hazard: wry reads the OS UI language at creation (F16). If the user changes the Windows display language between close and reopen *and* the old browser process is still exiting, creation could fail. Very unlikely. uncertain, not reproduced.

### Electron (comparison)

**F20. destroy() vs close(), and the closed event.**
- Source: https://www.electronjs.org/docs/latest/api/browser-window
- Quote: destroy(): "Force closing the window, the \`unload\` and \`beforeunload\` event won't be emitted for the web page, and \`close\` event will also not be emitted for this window, but it guarantees the \`closed\` event will be emitted." close(): "Try to close the window. This has the same effect as a user manually clicking the close button of the window. The web page may cancel the close though." 'closed': "Emitted when the window is closed. After you have received this event you should remove the reference to the window and avoid using it any more."
- Confidence: certain (quotes taken from a WebFetch extraction of the page, not the raw markdown)
- Notes: Same model as Tauri: closed/Destroyed is the one guaranteed "gone" signal, and app code drops its references there. The docs do not say whether 'closed' fires synchronously inside destroy(): unknown.

**F21. window-all-closed: subscribing to it turns off the default quit. app.quit() skips it.**
- Source: https://www.electronjs.org/docs/latest/api/app
- Quote: "If you do not subscribe to this event and all windows are closed, the default behavior is to quit the app; however, if you subscribe, you control whether the app quits or not." / "If the user pressed \`Cmd + Q\`, or the developer called \`app.quit()\`, Electron will first try to close all the windows and then emit the \`will-quit\` event, and in this case the \`window-all-closed\` event would not be emitted."
- Confidence: certain (WebFetch extraction)
- Notes: The Tauri equivalent is ExitRequested{code: None} + prevent_exit (F5). With a tray, both frameworks have you just stay alive. Neither offers a "teardown complete" callback beyond the per-window closed/Destroyed events.

---

## Not covered / unknown
- How long WebView2 browser-process teardown takes in ms: not documented, not measured.
- Whether tao 0.35.3 contains the fix for tauri#14088: not checked.
- How Spacedrive or other OSS Tauri apps handle destroy-all: not checked (out of budget). Branch 1/3 may cover it.
- Exact behavior of Channel / eval sent to a destroyed webview: not traced to the end.
- Absence claim "no framework mechanism makes Destroyed hang": hypothesis to verify.
