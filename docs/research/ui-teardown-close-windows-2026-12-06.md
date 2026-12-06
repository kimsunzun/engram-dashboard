# "Close windows" — how mature apps tear down the UI while the process and tray stay alive (survey)

- Status: medium · 2026-12-06 · 3 collectors (Claude worker-scout ×3: peers, framework mechanics, lifecycle edge-case policy) + main grounding (Tauri 2.11.3 source lines re-read locally) + 1 cross-family review (GPT gpt-6.2-sol via codex exec, effort high, level 2–3, verdict **fail** on the draft → findings applied below; main re-checked the load-bearing counter-evidence in the pinned sources). No decision yet — input for re-designing S55 TRD §5 (hold H7, `docs/tracking.md` T-168).
- Confidence legend: certain (source read; cross-checked) / likely (single source or inferred from code) / uncertain. "Implications for our design" is main's inference — one level lower.
- Collector files (raw, with all quotes): kept beside this report under `docs/research/ui-teardown-close-windows-2026-12-06/`.

## Bottom line
1. **Peers that really destroy their UI — each has a single window — keep teardown fire-and-forget plus one idempotent state flag, and rebuild through the cold-start path.** Clash Verge Rev (Tauri v2) calls `let _ = window.destroy();` on its single main window, ignores the result, never waits for `Destroyed`, guards only double enter/exit (3-state atomic), `prevent_exit()` and a 625 ms debounce on show (certain, source @cc074d8). Ollama's Windows app terminates/destroys its single WebView2 under a mutex + nil check and rebuilds via `Run()` (certain, @5823000). Rancher Desktop lets its BrowserWindow close and recreates it in `openMain()` (certain). Podman Desktop only hides (certain; no reason given).
2. **Mature lifecycle code reduces edge cases to four rules** (VS Code, Electron, Firefox AsyncShutdown, Windows Terminal, Chromium, Qt; certain for the files read): repeated requests get the pending operation or are dropped by a boolean; a failing teardown step is logged and teardown continues (no rollback once past the user's veto); a teardown that never completes is cut by a blunt timeout then force (VS Code kill: 1 s; Firefox: warn 10 s, crash 60 s); per-window bookkeeping is a central map whose entry is removed on the platform's closed/Destroyed event.
3. **Tauri 2.11.3 (our pin) makes two of our previous edge cases moot** (certain, main re-read the lines):
   - `destroy()` only posts `WindowMessage::Destroy` to the event-loop proxy; its only error is `FailedToSendMessage` (tauri-runtime-wry-2.11.3/src/lib.rs:2283-2290). So "roll back to Built if destroy() returns Err" guards a moment when the event loop is already gone (likely: tao's `send_event` fails only for a closed loop — tao line not re-read).
   - `Destroyed` always arrives later (two hops on Windows: drop tao Window → posted DESTROY_MSG → WM_DESTROY) and is where the webviews are freed and the label leaves Tauri's registry (lib.rs:4310-4325; tauri-2.11.3/src/manager/mod.rs:653-660). A "late Destroyed" is the normal path, not an edge case.
4. **The one real race on Windows: re-creating a label before its `Destroyed` arrives** fails with `WindowLabelAlreadyExists` (tauri-2.11.3/src/manager/window.rs:70-72; certain on code, not reproduced). Fix = wait for `Destroyed` of the labels to reuse, or use fresh labels.
5. **When the window store becomes empty, Tauri raises `RunEvent::ExitRequested { code: None }`**; the process exits unless `prevent_exit()` is called synchronously in that callback (`rx.try_recv()` right after; lib.rs:4313-4323; certain). A tray-only boot never raises it. Electron's `window-all-closed` is the same contract.
6. **What the framework does not clean up:** our own per-window maps (shown-set, first-paint hold, pending replies, channels) and Tauri's JS-listener entries keyed by webview label (tauri-2.11.3/src/event/listener.rs — no per-label removal; certain; impact uncertain). WebView2 `Close` is synchronous and frees the browser instance when no other webview uses it; re-creating later with the same environment options is supported (Microsoft docs; certain). How long the browser process takes to exit is not documented (unknown).

## Evidence table — what peers handle vs ignore

| Edge case (our previous TRD §5) | Clash Verge Rev | Ollama Win | Rancher | VS Code / Firefox / WT | Verdict for us |
|---|---|---|---|---|---|
| destroy() returns Err → roll back to Built | ignored (`let _`) | ignored | n/a | no rollback after veto; log and continue | **drop** (Err only when the loop is gone) |
| Wait for every Destroyed before "gone" | no | no | no | central map removed on closed/Destroyed | **keep, as the single "gone" signal** (needed for label reuse) |
| "Still waiting after 4 s" report / tray box | no | no | no | VS Code kill 1 s → exit; Firefox 10 s warn | **drop the box**; at most one log line (hypothesis: Destroyed of our own HWND cannot hang) |
| Window creation in flight during teardown (generation counter) | no counter for windows | n/a (single webview) | n/a | VS Code: a not-ready window is just unloaded | **drop the counter** — see implication 3 |
| Open requested during teardown | dropped by 625 ms debounce | mutex serialises | n/a | pending promise returned | **one "show after" flag or refuse** |
| Double unload request | atomic compare-exchange no-op | mutex + nil | n/a | pending promise / boolean | **idempotent flag** |
| Last window gone → process exit | `prevent_exit()` | n/a | Electron window-all-closed | Qt quitOnLastWindowClosed | **required** — check our ExitRequested handler |
| Per-window cleanup | Tauri does it | Destroy() | `isDestroyed()` skip | central registry | **one Destroyed hook** (we already have it for pop-out close) |
| Several windows at once (main + pop-outs + spare) | not covered (single window) | not covered | not covered | VS Code: aux windows close with their owner | hypothesis: no checked peer tears down many windows at once |

## Implications for our design (main's inference — one level lower; revised after review)
1. **Ignore / simplify:** the "still waiting after 4 s" tray box (keep only a bounded reply for `window.unloadAll` inside the daemon's 7 s budget and a log line); roll-back-to-Built as a special recovery path (a `destroy()` Err is rare — the Windows message queue would have to be full — so report it and leave "Close windows" enabled for a retry); the per-label "unloading set" beyond what close ownership needs.
2. **Not ignorable (our app has several windows, the peers have one):**
   - Windows still being created: Tauri registers a label only after the runtime returns (`attach_window` after `create_window`, tauri-2.11.3/src/window/mod.rs:390-420 — main re-read; reviewer finding 1), so a snapshot of Tauri's window list misses them. Simplest replacement for the generation counter = serialization: refuse new creations once unload is requested, wait until creations already admitted have finished, then destroy everything.
   - Waiting for `Destroyed` before reopening (label reuse; certain).
   - Immediate reopen while the WebView2 browser process is still exiting can fail (WebView2Feedback #2495, reviewer-cited; Microsoft `BrowserProcessExited` docs) — measure in QA; retry once if it fails.
   - The model-drop paths: a pop-out's model is dropped on `CloseRequested` and on `Destroyed` (`src-tauri/src/lib.rs:408`, `commands/popout.rs:448`, reviewer finding 5). `destroy()` emits no `CloseRequested` (tauri-2.11.3/src/window/mod.rs:1793-1801), so only the `Destroyed` path needs the unload check — confirm in the TRD.
3. `ExitRequested { code: None }` is not enough to declare "UI absent" (creations may still be outstanding); the existing `prevent_exit()` (`src-tauri/src/lib.rs:555`) stays.

## Review result (cross-family, verdict fail on the draft)
- Accepted after main re-check: in-flight creations are not in Tauri's list until attached (finding 1); `destroy()` Err can occur in a live process when `PostMessageW` fails, e.g. a full queue (tao-0.35.3/src/platform_impl/windows/event_loop.rs:570-585 maps any failure to `EventLoopClosed`; finding 2); empty-store `ExitRequested` is not an "absent" signal (finding 4); immediate WebView2 reopen risk (finding 6); Clash Verge Rev's debounce is frequency limiting, not teardown protection, and it has a Windows blank-window regression on reopen from lightweight mode (#5028; finding 8); Ollama's mutex dedups termination but does not serialize reopen against destroy (finding 9); VS Code's 1 s cap covers only the kill path (finding 7).
- Reviewer-cited, not checked by main: Tauri #16609 (Windows deadlock when a close overlaps WebView2 creation, reported on a newer version); Flameshot / Hermes Desktop as extra peers (finding 11).
- Corrected in the bottom line: "fire-and-forget" describes the single-window peers only.

## Limits / gaps
- No checked peer tears down several windows (pop-outs + spare) at once; Motrix (path 404), Windhawk, PowerToys, Spacedrive not read.
- WebView2 browser-process exit time: undocumented, not measured.
- tauri#14088 (crash after windows hidden ~50 min, tao 0.34) — fix status in tao 0.35.3 not checked; matters only for the "hide instead" alternative.
- tauri#16717 (late Destroyed removes a new window via id reuse) is filed for macOS; Windows HWND reuse not verified.
- Chromium links point at main (no pinned commit).
