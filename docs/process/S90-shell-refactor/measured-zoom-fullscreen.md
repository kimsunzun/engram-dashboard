# Measured 2026-12-29: zoom and full screen through tauri 2.11.3 / tao 0.35.3 / WebView2 159.0.4402.78

Throwaway probe in a copy of f5ee6436d, debug build, a separate Windows desktop, one monitor 5120x1800 at 125%, no real input. Not measured: a real taskbar, two monitors or mixed scales, visible flicker, real keys, the foreground against another program.

## Zoom (`set_zoom`)
- `innerWidth/Height` and `devicePixelRatio` follow the factor; `clientX` and rectangles are page pixels (the title row was 34 at every factor when measured; it is 40 since ADR-0572); `screen.avail*`, `outerWidth`, `screenX` stay window pixels: screenX = window x + clientX * factor. `innerWidth` is rounded, `getBoundingClientRect` is not.
- Set before the first paint it holds from the first script on, after a reload, and on a prewarmed window taken into use. Windows are independent; a new one starts at 1.
- The engine clamps to 0.25 to 5 and refuses 0, negative, NaN and inf; `set_zoom` answers `Ok` every time, a failure is only a log line of the runtime.
- A terminal over 1600x1000 device px: level -3 315x87, 0 173x49, 1 141x40, 6 52x14. One console resize per step.
- The snap overlay's use of `devicePixelRatio` stays right (at most 1 px outward).

## Full screen (`set_fullscreen`, borderless)
- From normal: covers the monitor exactly, leaving gives the exact old rectangle. Events (Resized, Moved, Resized) come after the whole main-thread job. `placement::record` writes the monitor as the normal place.
- From maximized directly: covers the taskbar strip, but the normal place is lost for good. Unmaximize and full screen in one job, and leave and maximize in one job, are exact (the normal rectangle shows for about 30 ms).
- While on: hide / show and minimize / unminimize keep it. Maximize changes only the flag and the model. Unmaximize and SC_RESTORE do nothing, the shell gets no event for SC_RESTORE. `set_position` / `set_size` move the window with the flag still set. A minimum set now is not applied on leaving.
- The top 4 px go to tauri's resize strip; `set_resizable(false)` in the same job removes it, `true` after leaving brings it back.
- Entering while minimized breaks the window; entering while hidden works.
- Entering activates the window also from the background; `SWP_NOACTIVATE` does not prevent it. Leaving does not activate.
- Close windows while on, then reopening, made a window larger than the monitor (from the wrong record).
