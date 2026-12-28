# Architecture

A map for someone who knows nothing yet: which processes and crates exist, how they connect, and which folder to open for what. Facts come from the code — a detail lives in the comment above the code that would break it, a reason in an ADR. Keep this file at that level: add a line only when a process, a crate, a connection or a folder's job changes.

## Processes and connections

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
  link (WS row — on transport) · agent (runtime) · plugin-host (harness plugins, wasm) · command bus (+ peer.* and their approvals)
  · messaging (mail) · control plane (HTTP) · ask_user (app, else the OS approval dialog)
    │  PTY (terminal mode) · ACP over stdio (chat mode)   ║  peer link (link/peer — transport iroh,
    ▼                                                     ║  UDP / QUIC, node keys, trusted PCs only)
[agents N — claude · codex · shell]                       ║
    │  engram.exe (CLI) · MCP tools → HTTP /control/* · /mcp (Bearer token)
    └──▶ daemon control plane                             ╚══▶ [the same user's daemons on other PCs]
```

- The daemon runs the agents; the app only shows them, so agents outlive the app. One daemon per data folder.
- The shell finds the daemon through `daemon.json` and proves itself with this OS account's token file. The local trust boundary is the OS account (ADR-0395).
- Only the app process starts a daemon; the link itself only attaches and reconnects (ADR-0442).
- The app and its tray can run with no window; the shell builds the windows on demand.

## Crates

Arrow = depends on (production graph). What each crate is for = `CLAUDE.md` 「Modules」; its boundary = the header of its `src/lib.rs`.

```text
src-tauri     ─▶ protocol · command · base · platform · transport (ws)      (never on agent)
daemon        ─▶ agent · asset-library · plugin-host · protocol · transport (ws · iroh) · messaging · command · base · platform
plugin-host   ─▶ agent · agent-harness-api · base · platform                (fills the harness port the agent crate defines — ADR-0439 · ADR-0441)
cli           ─▶ agent · command
agent         ─▶ command · base · platform
asset-library ─▶ agent · command · base · platform
base · platform · command · messaging · transport · protocol · agent-harness-api · tray-launch
              ─▶ no workspace crate
```

## Main flows

- **Agent output:** agent process → agent crate (transport → output core, which keeps the replay) → daemon → shell relay → the window's output Channel → `src/api/` → slot. The shell keeps no copy - it only holds the frames of a few milliseconds to send them as one message (`daemon_client/output_batch.rs`); a view that attaches asks for a replay.
- **Two ways to run an agent:** terminal mode = the CLI in a PTY; chat mode = ACP over stdio to an adapter process. claude and codex are harnesses in a built-in wasm plugin; only the plain program launch is native.
- **Starting and waking:** a chat launch whose adapter is not installed yet waits as "preparing" while the runtime store installs Node and the adapter. Waking an agent resumes its stored conversation and never falls back to a new one.
- **Commands:** declared next to the code that runs them, delivered the same way at every hop — own table, then a registered owner, then an error. The user's calls come over the shell's connection; agents call through `engram.exe` on the daemon's local HTTP (`/control/*`); MCP carries mail only (ADR-0132).
- **Mail between agents:** MCP or CLI → daemon ingress → messaging kernel (addresses, waiting, order, reply contracts) → the agent's session, at once or when it goes idle.
- **Other PCs:** the peer link carries mail and each PC's agent directory between the same user's daemons, nothing else (ADR-0390). An agent can only ask for a change that widens trust, and a person approves it; removing a PC runs at once (ADR-0394).
- **Windows and layout:** the shell is the authority for windows, tabs, slots, settings and drafts; pages mirror it.

## Where to look

A path after "daemon" or "the agent crate" is under `crates/engram-dashboard-daemon/src/` or `crates/engram-dashboard-agent/src/`.

| To touch | Open |
|---|---|
| Starting, stopping, resuming and listing agents | `crates/engram-dashboard-agent/src/manager.rs` · `manager/` |
| Terminal mode · chat mode | the agent crate's `transport/` · `acp/` |
| Output, status, replay | the agent crate's `output_core.rs` |
| claude and codex specifics | `plugins/builtin-agent-harnesses/` · loader = `crates/engram-dashboard-plugin-host/` · dispatch = the agent crate's `backend/` |
| Node and adapter install | the agent crate's `runtime/` · daemon `runtime_wiring.rs` · release bundle = `scripts/build-release.ps1` |
| Presets and library | `crates/engram-dashboard-asset-library/` · screens = `src/slots/library/` · `src/slots/agent-presets/` · `src/slots/reference-graph/` |
| Daemon boot and shutdown order | `crates/engram-dashboard-daemon/src/lib.rs` `run` |
| Shell ↔ daemon link | daemon `link/` → `conn_port.rs` → `agent_conn.rs` · `connection_core.rs` · shell `src-tauri/src/daemon_client/` · finding and launching the daemon = `src-tauri/src/discovery/` |
| Message types between shell and daemon | `crates/engram-dashboard-protocol/` |
| Reconnect, keepalive, queues, handshake | `crates/engram-dashboard-transport/` |
| Links to other PCs | daemon `link/peer/` · `peer_state.rs` · screen = `src/slots/settings/pcLink/` |
| Command bus | `crates/engram-dashboard-command/` · daemon `command_roster.rs` · `command_delivery.rs` · `control/` |
| Mail | `crates/engram-dashboard-messaging/` · daemon `messaging_host.rs` · `control/ingress.rs` |
| Approval questions to the user | daemon `ask_user.rs` · OS dialog = `crates/engram-dashboard-platform/` |
| Windows, tabs, slots | `src-tauri/src/layout/` · `src-tauri/src/commands/` · `src-tauri/src/ui_host.rs` · tray = `src-tauri/src/tray/` |
| Saving the screen · settings | `src-tauri/src/state/` · `src-tauri/src/settings/` |
| Page side of the shell and daemon | `src/api/` (clients) · `src/store/` (mirrors of shell and daemon state) |
| Screens | main window = `src/components/layout/AppLayout.tsx` · `src/pages/` (pop-out and launch-block windows) · `src/components/layout/` (window frame, tabs, docking) · `src/components/slot/` (terminal, chat, usage) · `src/slots/` (library, graph, settings, presets) |
| Popups, menus, dialogs | `src/components/ui/` · rules = `conventions/ui-rules.md` |
| Commands and shortcuts of the page | `src/commands/` · `src/keymap/` |

## Runtime invariants

An index, not the text: read the comment before touching the area. If the code disagrees with a line here, find out whether the code regressed or the intent changed, and report it — do not quietly reword the line.

| # | Invariant | Stated in full at |
|---|---|---|
| I1 | Killing an agent shuts its transport down first (child, group, terminal, in that order), then waits up to 5 s for the output pump. | agent transport/pty.rs `PtyTransport::shutdown` · acp/link.rs `AcpLink::shutdown` (its own order) · session.rs `AgentSession::kill` |
| I2 | An agent's terminal transition and its notice happen exactly once; a launch still preparing is settled exactly once by whoever ends it. | agent output_core.rs `OutputCore::finish` · manager/preparing.rs header |
| I3 | Locks are taken in one fixed order, and nothing calls out or sends while holding one, except the exceptions named at the code. | agent manager.rs header (the base rule) · headers of pending_launch.rs, queued_input.rs, acp/link.rs, acp/births.rs, acp/sweep.rs · output_core.rs `record_list_event` · output_pause.rs header · types.rs `OutputSink::send` · daemon connection_core/multiview.rs header |
| I4 | The manager announces Exiting; the pump, or the settler of a preparing launch, announces the end; viewers judge the end from the agent list. | agent output_core.rs `enter_exiting` · pending_launch.rs `one_row_per_agent` |
| I5 | A new subscriber gets the replay before live output, and no output sequence number is ever skipped. | agent output_core.rs `subscribe` · protocol placeholder.rs header · shell daemon_client/frame_relay.rs header · `src/api/protocolClient.ts` header |
| I6 | Each run of an agent carries a random marker (`epoch`), compared only for equality and never restored from disk. | agent profile.rs `AgentProfile::epoch` · `ProfileRegistry::epoch_for_spawn` |
| I7 | Transport owns process and channel, core owns output, status and the waiting-input registry, session owns identity; each process group has one owner. | agent session.rs header · platform group/mod.rs `GroupOwner` |
| I8 | A run's turn observation is removed at exactly two points; a third caller, or a missed one, blocks mail or lets it in mid-turn. | agent turn.rs `TurnObservations::forget` · output_core.rs `apply_turn_signal` |
| I9 | Waiting input is one event stream reduced by the same rule in Rust and TypeScript, and it never counts as turn activity. | agent queued_input.rs header · output_core.rs `emit_batch_without_turn_observation` |
| I10 | A session is registered before its output pump starts. | agent manager.rs `spawn_session` · session.rs `start_pump` |
| I11 | A session id is saved only once the conversation has a first turn, by compare-and-swap, through one latch; the one exception is claude terminal `/clear` tracking. | agent session_id_latch.rs header · profile.rs `commit_session_id` · session_tracker.rs header |
| I12 | Every change to what the library answers signals viewers through one port, or through the agent and profile lists; nothing watches folders or polls. | asset-library lib.rs `ChangedPort` · gate.rs header |
| I13 | Harnesses are reached only through a port the agent crate defines; built-in ids are reserved, and untrusted plugins never run. | agent harness_lookup.rs `HarnessLookup` · daemon harnesses.rs `RESERVED_IDS`, `scan_folders` |
| I14 | Node and adapters run only at the pinned version, from the user's override copy or the data folder's store; a release copies built-ins from its bundle and never downloads them. | agent runtime/store.rs header · daemon data_dir.rs `RELEASE_BUILD` |
| I15 | A viewer that falls behind pauses only its terminal agent, in the reader thread before a read; a stop, the end of the subscription and, on Windows, the child's own end each release it. | agent output_pause.rs header · transport/pty.rs `run_pump` · types.rs `OutputSink::attach_backlog` · daemon output_backlog.rs header |
