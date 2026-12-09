# ADR-0444: The tray menu follows the daemon state — Open main window, a four-state daemon item, two check items rendered from their effective values, a stop-end push scoped to the stopped daemon

- Status: Accepted (2026-12-03, basis: user decisions 2026-12-03 S2-D4, S2-D5 and the quit label (TRD §16), main decisions M15, M16, M17, M23, M26, M27, M29, PRD+TRD review passed with holds (cb15d5d1, a8df2d05)) · partly replaced by ADR-0450 (decisions 3 7 and 8 tray liveness inputs) · partly replaced by ADR-0460 (decisions 1 and 9)
- Related: Amends ADR-0352 (decision 2 with a display only daemon operation state) · Amends ADR-0373 (decision 5 tray set_text step) · Amends ADR-0229 (the Context fact that the tray menu has no UI item) · ADR-0442 (one start, the setting) · ADR-0443 (Open main window, UiHost phase) · ADR-0445 (Quit) · ADR-0446 (rule a) · ADR-0026 (tray menu line, no change) · ADR-0281 (non-blocking box) · ADR-0372 (en and ko) · TRD `docs/process/S53-tray-only-launch/trd.md` §6-1 · §6-3 · §9-1 · §9-2 · §16 · PRD R10 · `src-tauri/src/tray/core.rs` · `src-tauri/src/tray/mod.rs` · `src-tauri/src/ui_text.rs` · Amended by ADR-0450 (decisions 3 7 and 8 tray liveness inputs) · Amended by ADR-0460 (decisions 1 and 9)

## Context
The tray menu had separate 「Start daemon」 / 「Stop daemon」 items, one fixed id and one fixed label per language each (`ui_text::tray_label`), and no item for the UI — the left click stood in for it (ADR-0229 Context). The tray knew only liveness (`LivenessState`: the last `alive` plus a suppression window); the probe (`discovery::daemon_status`) reported pid and port but not the start time, and `force_daemon_down` after a tray stop suppressed every `alive` for 5 s whichever daemon it came from. So a start of daemon B while A's stop finished could leave the item on 「Start daemon」 while B ran (codex review round 3, must). A `CheckMenuItem` flips its own mark before the menu event is dispatched (muda 0.19.2 Windows menu), and the `ui.language` hook ended with a tray `set_text` that wrote fixed labels (ADR-0373 decision 5) — a language change would reset any state label (TRD F12).

S53 adds a start at launch (ADR-0442) and a tray-only mode (ADR-0443) in which the tray is the person's main control, so the menu needs an item to open the UI, the start-on-launch setting, and a daemon item that tells the truth while a start or stop runs.

## Decision
1. **Menu, in this order** (S2-D4):

   | Order | en | ko | Kind |
   |---|---|---|---|
   | 1 | Open main window | 메인 창 열기 | `Show(TrayClick)` — the same as a left click |
   | 2 | Start daemon / Starting daemon… / Stop daemon / Stopping daemon… | 데몬 켜기 / 데몬 켜는 중… / 데몬 끄기 / 데몬 끄는 중… | one item, four states; the two "…" states disabled |
   | — | separator | | |
   | 3 | Start at sign-in | 로그인 시 시작 | check item (the autostart registry entry) |
   | 4 | Start daemon on launch | 시작 시 데몬 켜기 | check item (`daemon.startOnLaunch` — ADR-0442) |
   | — | separator | | |
   | 5 | Quit | 종료 | item |

   Labels follow `ui.language` (English default) through pure `ui_text` functions per item and state. The display name stays "Engram" (window title, tooltip).
2. **Item state = pure `(liveness, DaemonOp) → DaemonItem`** in `tray/core.rs`: `Stopping` → Stopping (disabled) · `Starting` → Starting (disabled) · `Idle` + alive → Stop · `Idle` + dead or not yet probed → Start.
3. **`DaemonOp` = `Idle | Starting | Stopping`**, one `watch` in `DaemonClient`, **display only**: it refuses no ensure, makes nothing wait and holds no band (ADR-0352 decision 2's behavior stands). `Starting` = at least one start token alive, until the ensure returns. `Stopping` = set by the stopper's supervisor when a flight starts (tray, bus `daemon.stop`, Quit), cleared on every end — outcome, deadline expiry, task failure — and by a drop guard. `Stopping` wins for display when both apply.
4. **One main-thread render function is the only writer** of every item's text, enabled state and check mark. It is called on every item change (the `DaemonOp` subscriber, `publish_daemon_liveness` on a liveness change), by the `ui.language` hook with the current item, by the check hooks and after every check-item click. ADR-0373 decision 5's tray step becomes a call to it.
5. **The daemon item acts on the item last rendered** — the action the person read: Start → the one start (origin `Tray`, ADR-0442), Stop → the tray stop (`StopPlan::User`). A click while `DaemonOp` is not `Idle` is a no-op with a log line. No fresh probe at click time.
6. **Check items re-render from the effective value.** 「Start daemon on launch」: one settings-service toggle on a blocking worker — inside the service's shared write serialization (the `io` lock that `settings_set` / `settings_reset` and the bus verbs take) it reads the effective value and writes its inverse, never `!is_checked()`. 「Start at sign-in」: read `is_enabled` → write the inverse → re-render, under one tray-side lock. The mark is re-rendered from the result on success and on failure; a change from any writer (tray, invoke `settings_set`, bus `settings.set` / `settings.reset`) fires a `SettingsEvents` hook that posts `set_checked`.
7. **Failures of a tray click follow ADR-0446 rule a.** A tray Start that fails with no visible window — none built, `Failed`, or all hidden — and a failed check-item write each open one native box with the cause; with a visible window the cause shows in band ①. "Visible" comes from the `UiHost` phase and the show / hide visibility marks, never from OS getters on a worker. Every tray box is non-blocking (the dialog plugin's `show`, never `blocking_show`) and opens after the start token and the start serialization are released. A start refused because Quit closed launch admission shows no box.
8. **The stop-end "down" push carries the stopped daemon** (S2-D5). Each flight end carries a monotonically increasing sequence number, the outcome and the stopped identity (pid + start time resolved at flight start). The subscriber applies each end once; when the watch coalesced ends it applies only the latest, then re-probes. `Closed` / `Killed` push "daemon X is down", other ends probe, whatever the stop's origin — this replaces the tray-only `AfterStop::ForceDown`. The probe reports the live daemon's pid and start time (`daemon_status` also returns the start time from `daemon.json`). The push is ignored when the last known live daemon is a different one; otherwise it publishes down and suppresses `alive` of X only, for 5 s; an `alive` of another identity passes at once and ends the suppression. The subscriber applies the push before it renders.
9. **`MenuAction` gains `OpenMainWindow`, `ToggleDaemon`, `ToggleStartOnLaunch`.** Every item has an LLM path on the existing surfaces: open = `window.showAll`; start = invoke `daemon_start` / in-page `connection.reconnect` (UI open); stop = bus `daemon.stop`; start at sign-in = invoke `set_autostart` / `get_autostart`; start daemon on launch = `settings.set`; quit = invoke `quit_app`.

## Rejected alternatives
- **Drop the transitional states instead of fixing the down push** (the masking would disappear with them). User: 「전환 중 표시는 괜찮음」, and the cause was fixed instead (S2-D5 "A" — no verbatim words recorded). Convention: SyncTrayzor (`CanStart` / `CanStop`), WireGuard (disabled while Activating), Rancher Desktop (a "starting" state line). weak — rejected directly by the user.
- **Keep the down push that suppresses every `alive` for 5 s** (today's `force_daemon_down`). A start of B while A's stop finishes leaves the item on 「Start daemon」 while B runs. The same review required each flight end to be consumed once. Basis = review (codex round 3, must).
- **Read the new check state from the clicked item's mark** (`!is_checked()` or the mark at dispatch). muda flips the mark before the event is dispatched, so the mark is not the setting; two rapid clicks or a click racing an LLM `settings.set` would apply out of order. Basis = code (TRD F12).
- **A fresh liveness probe at click time.** It could turn a click on 「Stop daemon」 into a start; acting on the rendered item does what the person read, and a stale label is harmless (Stop with no daemon ends `no_target`; Start with a live daemon attaches). **weak** (main decision M16).
- **A blocking tray box** (`blocking_show`). A box left open would hold the start token and the serialization, keeping 「Starting daemon…」 and any other start waiting; the non-blocking pattern is ADR-0281's (`daemon_client/refusal.rs`). Basis = code.
- **Keep the quit label "Quit Engram"** (Rancher Desktop "Quit Rancher Desktop", Ollama "Quit Ollama"). The user set "Quit" / 「종료」 on 2026-12-03: the menu belongs to the Engram tray icon, so the app name is not repeated — no verbatim words recorded. weak — rejected directly by the user.

## Rationale
- User decisions 2026-12-03 (TRD §16): S2-D4 (menu, labels, four states, order, left click = Open main window; transitional states — 「전환 중 표시는 괜찮음」), the quit label "Quit" / 「종료」, S2-D5 (stop-end push scoped to the stopped daemon, consumed once).
- Conventions: names from Rancher Desktop ("Open main window" / 「메인 창 열기」); one state-following item and disabled transitional states in SyncTrayzor, WireGuard, Rancher Desktop, Tailscale Linux systray.
- Main decisions M15, M16, M17, M23, M26, M27, M29.
- Code facts TRD §2 F7, F12, F15; review rounds (codex round 3 must on the down push).

## Consequences / invariants
- The render function is the only writer of menu text, enabled state and check marks; a language change can never reset a state label. A second writer (a `set_text` in a hook) brings the reset back.
- `DaemonOp` stays display only — attaching refusals or waits to it reopens the stopping mode ADR-0352 removed. ADR-0352 decision 2 now reads with this display-only operation state.
- ADR-0229's Context fact "the tray menu has no 「UI 보이기·숨기기」 item" no longer holds; the stale comments (`tray/core.rs` header, `build_tray` doc) are fixed with it.
- ADR-0026's tray menu line (daemon on/off · UI show/hide · full exit) matches the menu again; no text change.
- Today's ko labels 「부팅 시 자동 시작」 and 「완전 종료」 and the en "Quit Engram" change (TRD §16 C3).
- A tray-only launch with the setting off shows a gray icon and 「Start daemon」 (PRD AC10).
- Code: `tray/core.rs`, `tray/mod.rs`, `tray/actions.rs`, `ui_text.rs`, `daemon_client/shutdown.rs` (flight end with identity), `discovery/mod.rs` (`daemon_status` start time), `settings/mod.rs` (toggle-and-notify entry).
