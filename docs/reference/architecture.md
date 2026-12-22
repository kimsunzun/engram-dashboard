# Architecture

Who talks to whom over what, and the runtime invariants. Extracted from the current code — if the invariants and the code disagree, do not quietly fix the invariants to match the code. Work out whether the code is wrong (a regression) or the intent changed, and report it. Canonical member list = the root `Cargo.toml`; canonical boundary and isolation gate of each crate = the header of that crate's `src/lib.rs`; canonical per-file responsibility = that file's header and the `// ADR-NNNN` anchor. Design principles are in `CLAUDE.md` 「설계 원칙」.

## Connection diagram

```text
[tray launcher engram-tray.exe — crates/engram-dashboard-tray-launch, std only]
    │  starts the sibling engram-dashboard.exe with --hidden and exits (app already running → single-instance no-op)
    ▼
[app process engram-dashboard.exe]
  frontend (React, one per window)
    │  Tauri invoke · event · Channel
    ▼
  shell (src-tauri)
    │  WS 127.0.0.1 — one connection, found through daemon.json
    │  (daemon launch = outside the Job — Windows WMI · unix setsid; stop = StopDaemon frame)
    │  (daemon start = the app process only — at launch per daemon.startOnLaunch, the tray item, explicit requests; windows only attach — ADR-0442)
    ▼
[daemon process engram-dashboard-daemon.exe]
  link (WS row — on transport) · agent (runtime) · command bus (+ peer.* and their approvals)
  · messaging (mail) · control plane (HTTP) · ask_user (app, else the OS approval dialog)
    │  PTY (terminal mode) · stdio (JSON mode)            ║  peer link (link/peer — transport iroh,
    ▼                                                     ║  UDP / QUIC, node keys, trusted PCs only)
[agents N — claude · codex · shell]                       ║
    │  engram.exe (CLI) · MCP tools → HTTP /control/* · /mcp (Bearer token)
    └──▶ daemon control plane                             ╚══▶ [the same user's daemons on other PCs]
```

Crate dependencies (arrow = depends on, the production graph):

```text
src-tauri     ─▶ protocol · command · base · platform · transport(ws)      (agent 는 의존하지 않는다)
daemon        ─▶ agent · asset-library · protocol · transport(ws · iroh) · messaging · command · base · platform
cli           ─▶ agent · command
agent         ─▶ command · base · platform
asset-library ─▶ agent · command · base · platform
base · platform · command · messaging · transport · protocol · tray-launch
              ─▶ 워크스페이스 의존 0
```

## Modules

Module responsibilities are not repeated here: the list = `CLAUDE.md` 「모듈」, each crate's boundary and gates = the header of its `src/lib.rs`, and a promise other code relies on = the comment right above the code that would break it.

Not yet folded into code comments (S37 multi-daemon, written before the S48 fold): `structure/daemon-link.md` (shell ↔ daemon link, daemon side) · `structure/peer-link.md` (daemon ↔ daemon peer link over transport `iroh`, cross-PC mail and agent directory — ADR-0388) · `structure/messaging.md` (messaging kernel and daemon host) · `structure/command-bus.md` · `structure/transport.md`. Each is to be folded into the comments above the code it describes and then deleted.

## Runtime invariants

The 「리뷰」 column = what a reviewer checks in a change that touches that area. ★ = check for any agent·daemon runtime change, regardless of area.

| # | Invariant | Review |
|---|---|---|
| I1 | **kill causality (2 verbs):** `transport.shutdown()` (child.kill+wait → group owner `GroupOwner::terminate` → master drop) → `core.join_pump(5s)`. master drop → reader EOF → pump break → `core.finish`. The first line of `kill_agent` is `session.begin_retire()` — it only sets the retirement field and does not withdraw resources, so the causality above is unchanged. (ADR-0001 · ADR-0262) | kill · transport changes |
| I2 | **finalize once:** `OutputCore.finalized.swap(AcqRel)` — terminal transition · notification exactly once (pump alone). (ADR-0005) | ★ |
| I3 | **Lock order:** the sessions RwLock is released right after the Arc clone. No external call while holding the status lock. emit clones subscribers and then sends without a lock (「락 없이 send」). Input path = `input_order → replay → {QueuedInputs, InputsPendingTable}` — the registry · table are leaves. The pump · emit · `finish` do not take `input_order`. codex link = `Announcer.order → {상태 락, replay → …}`. The intended exceptions to that send without a lock are two (emit holding the session `input_order` · codex `order`), and the reason there is no deadlock is the trait contract that `OutputSink::send` does not block. The two leaf locks (`GateCell.state` · `Recorder.inner`) of claude leftover cleanup (`backend/claude/leftover.rs`) are not held overlapping, and while holding one no other lock · log · emit · OS call is made (exception = a monotonic clock read · one `TerminateProcess`). (ADR-0006 · ADR-0231 · ADR-0234 · ADR-0262) | ★ |
| I4 | **State notification division:** transitional `Exiting` = manager (`enter_exiting`), terminal (`Killed`/`Exited`/`Failed`) = pump alone. The frontend does not decide terminal from `status_changed` but from `agent-list-updated`. (ADR-0005) | ★ |
| I5 | **replay→live:** replay is sent while holding the subscribers lock. The frontend corrects the delivery inversion of the live fan-out with seq continuity (only `마지막+1` is delivered · anything at or below is dropped · what follows a hole is held back). So the sink and the shell relay never skip a seq — an event that could not be carried · an unknown tag = placeholder `Error` (`placeholder_error_frame`) · a frame whose seq cannot be read = cut the connection and replay everything. (ADR-0231) | output path · shell relay · `protocolClient` changes |
| I6 | **Incarnation marker (field name `epoch`):** a new 32-bit random number per incarnation — comparison is match/mismatch only (no deriving order). `agents.json` disk serde alone skips on read + writes a `0` placeholder, and it is not widened to the wire (the `0` on the wire is a legitimate value). The trigger for re-attaching is an observation of the authoritative registry, and the marker is not put in the subscription effect deps. (ADR-0163 · ADR-0164) | ★ |
| I7 | **Ownership split:** transport = master/writer/child/shutdown/group · core = subscribers/replay/seq/status/finalized + the waiting input registry · waiting list table · seal · session = id/cwd/epoch/cols/rows + first-submit latch · `mid_turn` · `delivery_ack` · `input_order`. The only way to change the waiting input registry is the one reduction the core feeds inside the replay lock — the session only reads the same `Arc`. The codex link (`TransportOwned`) holds its own input state under a single state lock and emits list events itself (canonical = `State` of `backend/codex/transport.rs`). The group owner (`GroupOwner`) is one per group, not `Clone` — that is as far as the type enforces. That the link owns the agent group is kept by placement (the group of a usage query child is held by that query's `TreeRoot` — `usage/process.rs`). (ADR-0231 · ADR-0234 · ADR-0235 · ADR-0262 · ADR-0275) | ★ |
| I8 | **Turn observation cleanup = two points only:** the forget of `finish` + the finalize recheck of `emit`. Do not add a third caller — if it is missed, a dead agent stays as 「턴 중」 and mail is blocked up to the 30-minute cap. The stop after an error `last_end_failed` is also withdrawn at these two points, and is filtered not by the progress cursor `last_seq` but by its own cursors (`last_end_seq` · `error_seq`). The 30-minute cap is not attached to `inputs_pending` · `last_end_failed`. The disconnect marker `Structured{kind:"interrupted"}` is not counted as progress by the claude classifier. (ADR-0127 · ADR-0231 · ADR-0238 · ADR-0243) | turn classification · `output_core` changes |
| I9 | **Waiting input state = one stream of ring events (`StructuredEvent::QueuedInput`):** the daemon registry and the frontend accumulator use the same reduction rule and both consume the golden `queued_input_golden.json` — if the rule is changed, the golden and the TS edition are changed in the same change. The only waiting input event that enters turn observation is claude `Delivered`, and for codex all of them are `None`. The user speech bubble that the codex link synthesizes and the boundary after a late receipt are emitted with `emit_without_turn_observation` — changing them to a normal emit makes mail blocked or flowing. (ADR-0231 · ADR-0235 · ADR-0241) | waiting input · codex link changes |
| I10 | **Registration order:** the sessions insert comes before the pump start — if reversed, a session that exits immediately is not reaped (the reaper test catches it). (ADR-0019) | spawn path changes |
| I11 | **Session id persistence = one point, the first-submit latch, by compare-and-swap:** the backend session id is persisted to the profile only when the incarnation's first-submit latch commits (it is not an overwrite `observe_session_id`). Do not revive other record paths (issue at spawn and persist, etc.) — a 0-turn id would be persisted and the next activation would fail. Exception = claude `/clear` tracking. In codex JSON mode the link commits with `FirstTurnSink` from the echo of the peer's first user message (it is not persisted before the first turn). A save failure is recorded in the in-memory registry and marked dirty — the next successful save carries it. (ADR-0226 · ADR-0233 · ADR-0291) | session id · profile persistence changes |
| I12 | **Library changed signal:** every daemon path that changes what `library.referenceGraph` answers reaches the library's changed port (`LibraryService::plug_changed` — each change-number raise, each scan apply except a whole scan that leaves the first scan unfinished and changes nothing, a late merge that touched an item (a re-read of identical content counts), a mount state recorded differently) or one of a viewer's other triggers (`agent-list-updated` · `profile-list-updated` · the link connected again · the slot shown or its window focused). The port is called after the library write lock is released; the daemon sends a bare `AgentEvent::LibraryChanged` to every connection (`broadcast_text`, as the roster goes — a connection skipped for a full queue gets none), the shell relays it as the Tauri event `library-changed` (`emit_broadcast` ends in a wildcard arm, so its route test is the guard), and the frontend hears it through `agentClient.onLibraryChanged`. No folder watching, no polling. (ADR-0426) | library writes · scans · shell relay changes |

### Session restore · activation

- Restore relies on the single backend session id stored in the profile — who issues it is up to the backend (claude = we issue it with `--session-id` · codex = received from the thread creation response). (ADR-0008 · ADR-0185)
- Activation is resume only. On failure it does not fall back to a new conversation; it ends in the observed exit state and records the failure in the profile. (ADR-0082 · ADR-0172)
- The activation entries (bus `wake_existing` · WS `SpawnProfile`) and boot restore call the same decision `backend::can_resume_profile`. The explicit WS `resume=true` request does not go through that decision.
- The published `Failed` is only `TerminalReason::Error` (pump panic) — the end point of a resume failure is usually `Exited`, and the failure stands in the activation result (`RestoreOutcome::Failed`) and the profile 「마지막 실패」 axis.
- Per-backend session behaviour = `AgentBackend::assigns_session_id` and `can_resume_profile` in `crates/engram-dashboard-agent/src/backend/mod.rs`.

## Frontend rules

- Agent · daemon communication passes through a single `agentClient`. Only the state the shell owns (layout · window · settings · restore · the preset edit drafts — `draft_*` invokes and `preset-draft:updated` · `drafts:*` events, `src-tauri/src/layout/preset_drafts/`, ADR-0525) uses Tauri invoke/listen directly. `WsTransport` is not used in production (only tests import it).
- The lifetime of subscriptions (callbacks) is owned by `eventBus` through the abstract subscription of `agentClient`, and the side that attaches Tauri `listen` directly owns its own disposer. Do not count the places that attach — find them: `rg "from '@tauri-apps/api/event'" src/`.
- Subscription effect deps = `[viewId, agentId]` (excluding the incarnation marker — I6). Before subscribing `terminal.reset()`.
- The hold caps `HELD_MAX_FRAMES` · `HELD_MAX_BYTES` (`src/api/protocolClient.ts`) are set smaller than the daemon ring caps `REPLAY_MAX_EVENTS` · `REPLAY_MAX_BYTES` — if larger, overflow recovery always ends in truncation. On overflow it goes to `startBuffering`. (ADR-0231)
- The replay boundary = the gen fence success marker (the marker carries the replay head, and flush starts from `max(마지막+1, 머리)`).
- The replay request is made after that window's output Channel is registered (`awaitOutputChannel`) — the shell silently skips the share of an unregistered window.
- The structured view re-checks the waiting list against the daemon at every `'live'` (`ListQueuedInputs` → applied after being delivered up to the snapshot `as_of_seq` · an old answer is dropped by the check generation). (ADR-0231)
- Detaching a Channel is `delete channel.onmessage` (not assigning null) and is a no-op in real Tauri — the frames in the re-registration gap rely on that no-op, so do not make the detach real.
- Terminal resize is debounced at 50ms.
- A popup opened from a slot (menu, tooltip, dialog, detail popup) renders in the window's top layer through a portal, never inside the slot's DOM subtree — at its natural size, kept on screen (flip / shift), and capped at the window size with its own scroll — a tooltip, which takes no pointer, is clipped instead and its content names what it left out. Inside a slot = slot size; a popup = full size. An ancestor's CSS transform breaks a `position: fixed` popup placed inside it (the React Flow canvas; the note in `LayoutLeaf.tsx`). `SlotContextMenu` predates the rule and is audited later. Every popup is placed through `src/components/ui/FloatingLayer.tsx` (one placement rule, `floatingPlacement.ts`); `SlotContextMenu` uses it with `portal={false}` until that audit. Example: `src/slots/reference-graph/Popup.tsx`. (ADR-0429 · ADR-0493)
- Modals render through `src/components/ui/Modal.tsx` (portal, modal stack, backdrop, Tab trap, shortcut pause) — no modal of its own; a press on the backdrop never closes or answers a modal (`settings-ui-conventions.md` rule 12); a popup the user did not open sets `guard` (its buttons and Esc do nothing for 1 s after each attention event). (ADR-0484)
- A yes/no confirmation in the webview is `src/components/ui/ConfirmDialog.tsx` — no confirm of its own. Every "Do not ask me again" lives in the shell's hidden-confirmation set (`confirm.hidden`) under its own id, added through the shell one id at a time (`settings_hide_confirm` · `hide_confirm_and_notify`), never written whole from a copy: the webview dialog's check and the tray Quit's native dialog (`app.quit`, `src-tauri/src/tray/quit.rs`) both write it, and Settings › Agents' reset / `settings.reset confirm.hidden` brings every one back. (ADR-0493 · ADR-0513)
- The PC connection tab's unsaved connection-method edits are asked about only when a person leaves the tab from inside the page — every in-page leave control awaits the one seam `confirmLeave` (`src/slots/settings/leaveCheck.ts`: `runAsHuman` for commands that declare `leaves`, the tab strip's ✕); every other path (agent or bus commands, the OS close, tray, Quit, a tab drag, a reload) discards them silently. (ADR-0512)

## Windows

- The static window is main only — declared in `src-tauri/tauri.conf.json` but `"create": false`, so the shell creates it at the saved position whenever it builds the UI (`ui_host` — built on demand, unloaded by Close windows): at boot, at the first show after a tray-only launch (`--hidden` builds no window), and at the first show after Close windows destroyed every window while the process and the tray stayed. (ADR-0443 · ADR-0460)
- Pop-outs are created at run time (`/popup` route · `PopoutPage` — it owns the tabs, ADR-0057). label = `slot-popup-<실행 표식>-<n>`, so it changes with every run — what points to the same window across restarts is the persistent id. (ADR-0302)
- Launch-block windows are created at run time only on an explicit show request (bus `agentPresets.showBlocked` · invoke `show_launch_blocked`) — `/launch-blocked` route · `LaunchBlockedPage`, rendered without the app root but booting its own daemon attach and library read cache for the agent's preset editor (`noCard` mode); label = `launch-blocked-<n>`, never reused in a run; frameless, owned by main (not always-on-top), at most one per agent (`src-tauri/src/launch_block.rs` — the `Destroyed` arm drops the agent's entry). They are built by the one runtime builder of the pop-outs (`popout::build_runtime_webview`). (ADR-0460)
- All code that creates a window passes through `WebviewEnv::finish` (`src-tauri/src/webview_env.rs` — webview data folder · browser arguments · background · OS frame). On an OS where the app draws the window buttons (currently Windows) the OS frame is withdrawn (`decorations(false)` · `shadow(true)`) and a web title bar stands in its place. (ADR-0054 · ADR-0283)
- The window buttons call registry commands (invoke `window_control`) — the same service as the bus window state commands. OS window title · minimum window size = the shell `chrome` module. (ADR-0300 · ADR-0301 · ADR-0302 · ADR-0303)

## Screen state persistence

- The layout is persisted to `<데이터 루트>\shell\state\state.json`. Boot after a normal exit restores without asking, and after an abnormal exit it copies it aside as `state.crash.json` and starts with the default screen.
- The answer on whether to restore = bus `restore.status` / `restore.answer` · a person = the main window modal. Canonical = `docs/process/S21-storage/trd.md` §6.

## Status

- The regression net is still tied to Windows — the CI runner (the build · test job of `.github/workflows/ci.yml`) and the run scripts are Windows only, and some real-process tests are `#![cfg(windows)]` for the whole file.
