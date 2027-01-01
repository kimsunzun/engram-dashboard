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
    ▼                                                     ║  UDP / QUIC, node keys, listed PCs · phones)
[agents N — claude · codex]  [plain terminals — shells]   ║
    │  engram.exe (CLI) · MCP tools → HTTP /control/* · /mcp (Bearer token)
    └──▶ daemon control plane                             ╚══▶ [the same user's daemons on other PCs]
```

- **The phone app** (Android; being built, S75) is one process: the same page and the same shell crate as the PC app, with one window, no tray and no daemon of its own. It keeps a key, the one PC it uses and its connection methods, and reaches that PC's daemon over iroh; without a PC it says so.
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
- **Plain terminals** (PowerShell, Command Prompt) are no agents: the daemon keeps them in a manager of their own beside the agents', with a list of their own that every client gets after the greeting and after every change. Output, input and size go by the same messages as an agent's, and one lookup in the daemon tells whose id it is. The shell opens them into slots, and tells the daemon on every connection which ones its slots show and each one that no slot shows any more. Only a word ends one, never a missing viewer: that close, unless a connected phone still shows it; `terminal.close`; and its own exit. A phone opens none: it picks one of the list, and its subscription says what it shows (ADR-0603).
- **Starting and waking:** a chat launch whose adapter is not installed yet waits as "preparing" while the runtime store installs Node and the adapter. Waking an agent resumes its stored conversation and never falls back to a new one.
- **Commands:** declared next to the code that runs them, delivered the same way at every hop — own table, then a registered owner, then an error. The user's calls come over the shell's connection; agents call through `engram.exe` on the daemon's local HTTP (`/control/*`); MCP carries mail only (ADR-0132).
- **Mail between agents:** MCP or CLI → daemon ingress → messaging kernel (addresses, waiting, order, reply contracts) → the agent's session, at once, when it goes idle, or when a starting terminal takes input.
- **A phone** (being built, S75: the link and both settings pages stand, registering by pasting the ID is provisional) is a client of the daemon like the app: the same messages, served by the same connection server through a door of its own (`link/client/`), over the endpoint the peer link owns. The way in: the endpoint offers two protocols; its gate enters the phone's admission and asks the list of the protocol a link came in on, before any stream; that decision goes with the link; the peer link hands it over; the door asks the list again before it greets (`link/peer/runtime.rs` header). Phones are a list of their own in the signed list file with a switch of their own, and the endpoint runs while PCs or phones may link (ADR-0552). Adding a phone, renaming it and switching access on are for the person at the PC (`phone.*`, ADR-0553). A registered phone may do what the app does except what one table refuses (`phone/rights.rs` — ADR-0553), and removing it cuts its link and drops what it sent and has not begun; what it started goes on, a launch that still prepares included (`phone/admission.rs` — ADR-0552). Command names, approval questions and terminal sizes stay with the PC: the phone's terminal takes the size its list gives and asks for the whole output again when that changes (ADR-0555). What the PC app opens outside its page, the system's folder picker and the window of a refused start, is a dialog of the page there (`src/device/PhoneDialogs.tsx`), the first over the daemon's `host.folders`. On the phone the shared driver (`daemon_client/`) runs over an iroh dialer of its own (`mobile/link/`): after each refusal it does what the phone's rule says, it dials at once when the app comes back to the front or Android reports another network, and another PC is another connection whose first step drops what was kept of the old one, in the shell and in the page (ADR-0554).
- **Other PCs:** the peer link carries mail and each PC's agent directory between the same user's daemons, nothing else (ADR-0390). An agent can only ask for a change that widens trust, and a person approves it; removing a PC runs at once (ADR-0394).
- **Windows and layout:** the shell is the authority for windows, tabs, slots, settings and drafts; pages mirror it.

## Where to look

A path after "daemon" or "the agent crate" is under `crates/engram-dashboard-daemon/src/` or `crates/engram-dashboard-agent/src/`.

| To touch | Open |
|---|---|
| Starting, stopping, resuming and listing agents | `crates/engram-dashboard-agent/src/manager.rs` · `manager/` |
| Terminal mode · chat mode | the agent crate's `transport/` · `acp/` |
| Plain terminals (PowerShell, Command Prompt), which are no agents | the agent crate's `terminal/` · what their end spares = `transport/spare_windows.rs` · their messages = daemon `connection_core/terminals.rs`, whose id it is = `connection_core/stream_owner.rs`, what the phones show = `phone/views.rs` · in the shell: which ones were closed = `src-tauri/src/layout/terminals.rs`, opening, emptying and telling = `layout/apply/terminals.rs` · `follow_terminals.rs`, the daemon's list = `src-tauri/src/terminals.rs`, the invokes = `commands/terminals.rs` · in the page: the slot = `src/components/slot/ShellTerminalSlot.tsx`, the menu = `src/commands/terminalSlotCommands.ts`, the picker of open ones = `src/components/slot/OpenTerminalsPicker.tsx`, the question before a close = `src/components/preset/draftClose.ts` |
| Output, status, replay | the agent crate's `output_core.rs` |
| claude and codex specifics | `plugins/builtin-agent-harnesses/` · loader = `crates/engram-dashboard-plugin-host/` · dispatch = the agent crate's `backend/` |
| Node and adapter install | the agent crate's `runtime/` · daemon `runtime_wiring.rs` · release bundle = `scripts/build-release.ps1` |
| Presets and library | `crates/engram-dashboard-asset-library/` · unsaved edits of presets = `src-tauri/src/preset_drafts/` · screens = `src/slots/library/` · `src/slots/agent-presets/` · `src/slots/reference-graph/` |
| Daemon boot and shutdown order | `crates/engram-dashboard-daemon/src/lib.rs` `run` |
| Shell start-up · what only a PC or only a phone has | phases both share = `src-tauri/src/shell.rs` · the PC's run = `src-tauri/src/pc/run.rs` · PC-only code = `src-tauri/src/pc/` · the phone's run = `src-tauri/src/mobile/run.rs` · phone-only code = `src-tauri/src/mobile/` — shared code names neither folder (ADR-0551) |
| Fingers, a phone's Back | `src/device/` — menus and sizes by the pointer (`pointer.ts` · `touch.css`), what the latest press was (`presses.ts`), what Back closes (`backLayers.ts`), what only a phone's app cannot do (`phone.ts`) |
| The Android app around the shell | Gradle project, activity, icons = `src-tauri/gen/android/` · build = `scripts/build-android.mjs` · how to build, start and look inside = `workflow/android.md` |
| Shell ↔ daemon link | daemon `link/` → `conn_port.rs` → `agent_conn.rs` · `connection_core.rs` · shell `src-tauri/src/daemon_client/` · finding, launching and stopping the daemon = `src-tauri/src/pc/discovery/` · `src-tauri/src/pc/daemon/` |
| Message types between shell and daemon | `crates/engram-dashboard-protocol/` |
| Reconnect, keepalive, queues, handshake | `crates/engram-dashboard-transport/` |
| A phone's link, its rights, its removal | daemon `link/client/` · `phone/` · the phone's end = `src-tauri/src/mobile/link/` · what follows a refusal = `daemon_client/link/after_refusal.rs` · screens = `src/slots/settings/pcLink/phones.tsx` (PC), `src/slots/settings/phoneLink/` (phone), the bands `src/api/connectionBand.ts` · what the page drops for another PC = `src/store/daemonReplaced.ts` |
| Links to other PCs | daemon `link/peer/` · `peer_state.rs` · screen = `src/slots/settings/pcLink/` |
| Command bus | `crates/engram-dashboard-command/` · daemon `command_roster.rs` · `command_delivery.rs` · `control/` · the shell's commands = `src-tauri/src/bus/` |
| Mail | `crates/engram-dashboard-messaging/` · daemon `messaging_host.rs` · `control/ingress.rs` |
| Approval questions to the user | daemon `ask_user.rs` · OS dialog = `crates/engram-dashboard-platform/` |
| Windows, tabs, slots | `src-tauri/src/layout/` · `src-tauri/src/commands/` · `src-tauri/src/pc/windows/` · `src-tauri/src/pc/commands/` · tray = `src-tauri/src/pc/tray/` |
| Saving the screen · settings | `src-tauri/src/state/` · `src-tauri/src/settings/` |
| Page side of the shell and daemon | `src/api/` (clients) · `src/store/` (mirrors of shell and daemon state) |
| Screens | main window = `src/components/layout/AppLayout.tsx` · `src/pages/` (pop-out and launch-block windows) · `src/components/layout/` (window frame, tabs, docking) · `src/components/slot/` (terminal, chat, usage) · `src/slots/` (library, graph, settings, presets) |
| Popups, menus, dialogs | `src/components/ui/` · rules = `conventions/ui-rules.md` |
| Commands and shortcuts of the page | `src/commands/` · `src/keymap/` |

## Runtime invariants

An index, not the text: read the comment before touching the area. If the code disagrees with a line here, find out whether the code regressed or the intent changed, and report it — do not quietly reword the line.

| # | Invariant | Stated in full at |
|---|---|---|
| I1 | Killing an agent or a plain terminal shuts its transport down first (child, group, terminal, in that order), then waits up to 5 s for the output pump. | agent transport/pty.rs `PtyTransport::shutdown` · acp/link.rs `AcpLink::shutdown` (its own order) · session/mod.rs `Session::kill` |
| I2 | An agent's terminal transition and its notice happen exactly once; a launch still preparing is settled exactly once by whoever ends it. | agent output_core.rs `OutputCore::finish` · manager/preparing.rs header |
| I3 | Locks are taken in one fixed order, and nothing calls out or sends while holding one, except the exceptions named at the code. | agent manager.rs header (the base rule) · headers of pending_launch.rs, queued_input.rs, acp/link.rs, acp/births.rs, acp/sweep.rs · output_core.rs `record_list_event` · output_pause.rs header · terminal/manager.rs header · types.rs `OutputSink::send` · daemon connection_core/multiview.rs header · phone/views.rs header |
| I4 | The manager announces Exiting; the pump, or the settler of a preparing launch, announces the end; viewers judge the end from the agent list, a plain terminal's from the terminal list. | agent output_core.rs `enter_exiting` · pending_launch.rs `one_row_per_agent` · terminal/mod.rs `TerminalList` |
| I5 | A new subscriber gets the replay before live output, and no output sequence number is ever skipped. | agent output_core.rs `subscribe` · protocol placeholder.rs header · shell daemon_client/frame_relay.rs header · `src/api/protocolClient.ts` header |
| I6 | Each run of an agent or a plain terminal carries a random marker (`epoch`), compared only for equality and never restored from disk. | agent profile.rs `AgentProfile::epoch` · `ProfileRegistry::epoch_for_spawn` · `next_incarnation_tag` |
| I7 | Transport owns process and channel, core owns identity (id, `epoch`), output, status and the waiting-input registry, session owns folder, size and exit intent; each process group has one owner. | agent session/mod.rs header · platform group/mod.rs `GroupOwner` |
| I8 | A run's turn observation is removed at exactly two points; a third caller, or a missed one, blocks mail or lets it in mid-turn. | agent turn.rs `TurnObservations::forget` · output_core.rs `apply_turn_signal` |
| I9 | Waiting input is one event stream reduced by the same rule in Rust and TypeScript, and it never counts as turn activity. | agent queued_input.rs header · output_core.rs `emit_batch_without_turn_observation` |
| I10 | A session is registered before its output pump starts. | agent manager/spawn.rs `spawn_session` · terminal/manager.rs `publish` · session/mod.rs `Session::start_pump` |
| I11 | A session id is saved only once the conversation has a first turn, by compare-and-swap, through one latch; the one exception is claude terminal `/clear` tracking. | agent session_id_latch.rs header · profile.rs `commit_session_id` · session_tracker.rs header |
| I12 | Every change to what the library answers signals viewers through one port, or through the agent and profile lists; nothing watches folders or polls. | asset-library lib.rs `ChangedPort` · gate.rs header |
| I13 | Harnesses are reached only through a port the agent crate defines; built-in ids are reserved, and untrusted plugins never run. | agent harness_lookup.rs `HarnessLookup` · daemon harnesses.rs `RESERVED_IDS`, `scan_folders` |
| I14 | Node and adapters run only at the pinned version, from the user's override copy or the data folder's store; a release copies built-ins from its bundle and never downloads them. | agent runtime/store.rs header · daemon data_dir.rs `RELEASE_BUILD` |
| I15 | Every connection carries who it is (this PC's app, or a phone with its admission) down to the body it starts; no body starts for a phone after its admission is cut — an agent it started, or one that still prepares, goes on — and it may run only what the rights table lets it. The cut comes first: a removal, access switched off, an endpoint restart and the stop mark the admission in memory before a link is closed or the list file is written, nothing is queued for the phone after the mark, and an endpoint that is to go down lets nobody in from then on. | daemon conn_port.rs `ConnOrigin` · phone/admission.rs header · phone/rights.rs header · link/peer/runtime.rs header |
| I16 | A viewer that falls behind pauses only the terminal agent or plain terminal it watches, in the reader thread before a read; a stop, the end of the subscription and, on Windows, the child's own end each release it. A phone pauses it only while no PC app views it; beside one, its own subscription ends when it is too far behind. | agent output_pause.rs header · transport/pty.rs `run_pump` · types.rs `OutputSink::attach_backlog` · daemon output_backlog.rs header |
| I17 | A letter is written only to the run the gate was asked about, and not while that run's program starts. The start is marked before the session is visible to mail and ended once — the fact first, then the bell — by a sign in the output or a tool call of the agent, never by a clock. | agent turn.rs `begin_starting`, `end_starting` · output_core.rs `input_ready` · manager.rs `submit_stdin_observed_if_epoch` · messaging service/types.rs `DeliveryPort::inject` · service/drain.rs `drain_queue` |
