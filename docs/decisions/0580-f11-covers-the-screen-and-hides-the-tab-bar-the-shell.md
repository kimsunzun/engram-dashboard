# ADR-0580: F11 covers the screen and hides the tab bar; the shell remembers the window before it, and F11 also works under a dialog

- Status: Accepted (2026-12-29, basis: user decision in conversation for the hidden tab bar, quoted below; the rest TRD trd-view-keys.md, passed in review, and measurements of 2026-12-29)
- Related: Amends ADR-0540 (decision 1 while a window is full screen) · Amends ADR-0303 (the title row as the only mouse spot while a window is full screen) · Amends ADR-0484 (decision 1, app shortcuts paused except F11) · Amends ADR-0505 (consequence on modal dialogs, except F11) · ADR-0568 (the key) · ADR-0302 (window state is a bus command) · `docs/process/S90-shell-refactor/trd-view-keys.md` C · `docs/process/S90-shell-refactor/measured-zoom-fullscreen.md`

## Context
F11 is full screen in Chrome, Edge, VS Code and Windows Terminal; here it did nothing. What the title row does in it was put to the user: with the tabs left on screen there is hardly a difference from a maximized window 「그러면 확대하고 차이가 없잖아. 터미널 같이 하면 될것같은데」. The title row is also the only place that moves, minimizes and closes a window, and the user wants a window to stay movable under a dialog 「어쨋든 최소화 이동은 되는게 맞음.」.

## Decision
1. F11 covers the window's monitor, taskbar included, and **hides the title row with the tabs**, as Windows Terminal does. F11 again goes back. The tab and slot keys go on working. Each window has its own state.
2. **Leaving gives exactly the window there was**: maximized again, or the old place and size. The shell's model is the memory: while a window is full screen neither its bounds nor its maximized mark is written.
3. **F11 also works while a dialog is open**, alone among the app's keys: with the title row hidden it is the way back to a window that can be moved.
4. It is not kept over a restart or over Close windows.
5. Maximize and unmaximize, placing the window anew and docking it elsewhere leave full screen first. Minimize and hide keep it.
6. An LLM enters and leaves it with bus commands. Entering is refused for a window that is in the background, minimized, hidden or not painted yet: entering brings a window to the front, which an LLM's call must not do (ADR-0302 decision 5).

## Rejected alternatives
- **Leave the title row on screen** (VS Code, by its source) — rejected directly by the user.
- **Show the tab bar when the pointer touches the top edge** — no known product was found that does it. Grounds: research.
- **Esc leaves it** (Edge) — Esc belongs to the programs in the terminals and stops an agent's turn. Grounds: code.
- **Keep it over a restart** (Chrome, Zed) — off by default in VS Code, and in Windows Terminal only with a restored layout; an app that comes back without a title row is hard to read. Grounds: code.
- **Pause F11 under a dialog like the other keys** (VS Code, Windows Terminal by its code) — the window could then not be moved until the dialog is answered. Chrome lets it through by its code. Grounds: code.

## Rationale
- Windows Terminal: tabs hidden by default (`showTabsFullscreen`), maximized comes back as maximized (`IslandWindow.cpp`). Reports: `docs/research/focus-zoom-fullscreen-2026-12-28.md` D, `pane-fill-fullscreen-zoom-2026-12-29.md` 5.
- Measured: entering straight from maximized loses the normal place for good; unmaximizing first in the same main-thread job does not.

## Consequences / invariants
- The title row is hidden with `display: none`, never unmounted: its tab bar installs the page's receiver of `window:frame`.
- `placement::record` asks the window whether it is full screen; events come after the job that enters or leaves, so a flag of the job would be too early.
- The window is not resizable while full screen, else tauri's resize strip takes the presses on the top 4 px.
- The system Restore does nothing in full screen; the shell gets no event for it.
- Not measured: a real taskbar, two monitors, flicker.
