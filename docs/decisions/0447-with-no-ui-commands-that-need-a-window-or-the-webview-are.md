# ADR-0447: With no UI, commands that need a window or the webview are refused and point to window.showAll

- Status: Accepted (2026-12-04, basis: user decision · research) · partly replaced by ADR-0460 (decision 3)
- Related: Amends ADR-0443 (decision 7) · ADR-0443 (decision 5, requests during a build) · ADR-0446 (failure reporting) · research `docs/research/ui-absent-command-handling-2026-12-04.md` · inventory `.claude/handoff/attachments/s53-trd-review-2026-12-03/pre-ui-command-inventory.md` · TRD `docs/process/S53-tray-only-launch/trd.md` §5-5 · §15 U5 · Amended by ADR-0460 (decision 3)

## Context
In tray-only mode (ADR-0443) the shell runs with no OS window and no webview until the person opens the UI. ADR-0443 decision 7 had window-creating bus commands and a restore accept build the UI hidden first (`Materialize` = `build_ui(Reveal::Hidden)`) and then proceed. The pre-UI command inventory showed that rule did not cover the other paths that need a UI: per-label window actions (minimize, maximize, unmaximize, raise) answered "no OS window", `slot.popout` into an existing pop-out failed, and webview-handled commands are unknown to the daemon until a webview reports them. Covering those by materializing would need a static webview command list and a bounded wait in the view hop.

The survey of 8 tray / on-demand-UI apps found no app that builds its app UI hidden in response to a command; UI commands show the UI visibly, and Orca refuses renderer-only operations with `renderer_unavailable` when no renderer exists. The user then chose refusal: 「그냥 거절할까? 생각해보면 유저가 더블클릭해서 보지도 않았는데 띄우는게 이상한것같기도하고」, and for the reply: 「열려있지 않은 이유를 ai한테 보내면 ai가 열라고 하거나 아니면 그냥 가만히 있겠지. window.ShowAll로 띄우라 그래」.

## Decision
1. **With no UI (`UiHost` phase `Absent` or `Failed`), a bus command that needs an OS window or the webview is refused with nothing changed.** The answer says the UI is not open and names `window.showAll` as the way to open it; the caller (the AI) then opens the UI or stops. No UI is built for the command, hidden or visible.
2. **The refusal sits on the paths, not on each command:** the shell's window ports (every call that would create, move to, or act on an OS window — `window.create`, `slot.popout` to a new or existing pop-out, `tab.detach`, `window.minimize` / `maximize` / `unmaximize` / `raise`), `restore.answer` accept, and the view-command hop for webview-handled commands. A new command on one of these paths gets the same answer with no per-command code.
3. **Unchanged:** commands on shell- or daemon-owned data (layout model, settings, theme, agent spawn and placement) run as today with no UI; `window.close` works on the model as today (a saved pop-out leaves the layout; main is a no-op) and `window.hideAll` stays a no-op (wording corrected 2026-12-04 — the first text called both no-ops); `window.showAll` opens the UI visibly (ADR-0443, TRD §5-2); requests during a `Building` phase keep ADR-0443 decision 5.
4. **Webview-handled commands must read as "UI not open", not "unknown command".** Today the daemon answers `UNKNOWN_COMMAND` before the shell sees them; the TRD picks the cheapest change that makes the answer name the UI state and `window.showAll`.
5. **No hidden materialize:** `WindowHost::ensure_ui`, the per-caller materialize deadline, the `offloaded_handler` re-plug of `window.create` and the `restore_answer` wait for `Built` are dropped from the plan.

## Rejected alternatives
- **Materialize the UI hidden first (ADR-0443 decision 7).** No precedent among the 8 apps surveyed for building the app UI hidden for a command; the person never opened it; it needs a static webview command list and a wait that may not fit the view hop's 4 s budget (not measured). Basis = research; rejected directly by the user.
- **Show the UI visibly on demand** (PowerToys, SyncTrayzor, Windhawk). A UI the person did not open would appear; the AI can still open it explicitly with `window.showAll` after the refusal, one extra call. Basis = research; rejected directly by the user (offered with the hidden and refuse options).
- **Build the UI for any incoming command.** No precedent in the survey; even a read such as `settings.get` would load the WebView and keep it resident, which defeats tray-only mode (ADR-0443 context). Basis = research.

## Rationale
- Research `docs/research/ui-absent-command-handling-2026-12-04.md` (medium, cross-family reviewed): no examined app builds the UI for every command; data commands run in the background; Orca refuses renderer-only operations when no renderer exists (orca-runtime.ts `renderer_unavailable`), and its desktop activation is a separate explicit request — the same split as refusal plus `window.showAll`.
- Fewer moving parts than materializing: one refusal per path and no wait/deadline contract.

## Consequences / invariants
- Every bus path that reaches an OS window or the webview checks the `UiHost` phase first; a path added later must reach the OS window through the same ports so it inherits the refusal.
- The refusal text names `window.showAll`; tests pin it for one window-port verb, `restore.answer` accept and one webview-handled command.
- ADR-0443's hold H4 ("a bus `restore.answer` accept before the UI exists usually answers retry") is replaced by the refusal.
- `Reveal::Hidden` loses its only command-side caller; whether it stays (hidden boot path) is decided in the TRD U5 revision.
- Tray-only mode keeps no WebView memory until the person or an explicit `window.showAll` opens the UI.
