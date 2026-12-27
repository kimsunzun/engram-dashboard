# T-80: how open-source terminal hosts handle a viewer that cannot keep up

Read 2026-12-27. Every code link is pinned to the commit that was read. Code was read, not run. "Inference" marks my reading of what code implies. "Unverified" marks what was not opened. Issue text is the reporter's claim unless stated otherwise.

Our side: `handle_subscribe` is in `crates/engram-dashboard-daemon/src/connection_core/subscribe.rs`.

## Conclusion

xterm.js guide (https://xtermjs.org/docs/guides/flowcontrol/, read 2026-12-27): "to keep the emulator snappy for keystrokes under fast input HIGH should not be greater than 500K"; the figure is about xterm's own write buffer, not a socket.

The smallest version found in a product is the Paradev (formerly superset-sh/superset) PTY daemon. It hosts coding agents and has our shape: a daemon, one socket shared by all terminals, a desktop app behind it. It had our failure too: one flooding terminal filled the outbound cap, the shared socket was destroyed, and every terminal blipped. The fix ([Paradev#5747](https://github.com/ParadevAI/Paradev/issues/5747)) pauses the PTY when the connection's own unsent bytes pass 1 MiB and resumes on drain or connection drop. It needs no acks and no protocol change: +79 production lines including comments. Seven weeks later a 30 s limit on the pause was added (+51 lines, [Paradev#7145](https://github.com/ParadevAI/Paradev/issues/7145)).

The same product had earlier built the VS Code style ack scheme ([Paradev#4896](https://github.com/ParadevAI/Paradev/issues/4896), 2026-05-24) and removed it nine days later ([Paradev#5031](https://github.com/ParadevAI/Paradev/issues/5031), 2026-06-02), because missing acks left terminals paused forever.

## Projects

### Paradev / Superset (hosts coding agents; closest match)
1. Daemon to host-service: pause the PTY. [Server.ts:568-598](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L568-L598). Host-service to renderer: close the socket above 8 MiB, then reconnect and replay; the PTY is not paused for that hop: [terminal.ts:370-377](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/host-service/src/terminal/terminal.ts#L370-L377), [terminal.ts:2017-2053](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/host-service/src/terminal/terminal.ts#L2017-L2053). Renderer: one batch in the parser at a time, up to 8 MiB waiting, then drop the oldest bytes with a visible notice: [write-coalescer.ts:95-212](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/apps/desktop/src/renderer/lib/terminal/write-coalescer.ts#L95-L212).
2. Bytes not yet written to the socket (`writableLength`), measured per connection; the pause is recorded per terminal. Pause above 1 MiB, resume when the socket is fully drained, destroy at 8 MiB: [Server.ts:57-74](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L57-L74), [Server.ts:415-418](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L415-L418). "Delivered" = handed to the OS by the sender.
3. Exit while paused: yes, the pause record is cleared, [Server.ts:631-640](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L631-L640); pause/resume are no-ops after exit, [Pty.ts:343-351](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Pty/Pty.ts#L343-L351). Stalled viewer: yes, disconnected after 30 s, [Server.ts:661-681](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L661-L681). No viewer: never paused (only subscribers are checked). Several viewers: paused while any one is congested, [Server.ts:689-708](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/Server/Server.ts#L689-L708). Replay: at once, one frame, same socket, [handlers.ts:185-199](https://github.com/ParadevAI/Paradev/blob/21417faf4c6e7f4d49cab598f8d61776c9b6ab2a/packages/pty-daemon/src/handlers/handlers.ts#L185-L199).
4. History:
   - [Paradev#4868](https://github.com/ParadevAI/Paradev/issues/4868): no limit anywhere; the host process ran out of memory at about 4 GB.
   - [Paradev#4896](https://github.com/ParadevAI/Paradev/issues/4896): acks after the xterm write callback, 100 KB / 5 KB marks.
   - [Paradev#4993](https://github.com/ParadevAI/Paradev/issues/4993): panes froze for good, agents blocked in `write()`.
   - [Paradev#5006](https://github.com/ParadevAI/Paradev/issues/5006) (closed unmerged): with no renderer attached nobody acks, so the PTY stays paused.
   - [Paradev#5031](https://github.com/ParadevAI/Paradev/issues/5031): ack scheme removed.
   - [Paradev#5747](https://github.com/ParadevAI/Paradev/issues/5747): pause returned, driven by the daemon's own socket.
   - [Paradev#7145](https://github.com/ParadevAI/Paradev/issues/7145): a stuck process that kept its socket open froze terminals for everyone, 1-2 times a week. Hence the 30 s limit.
   - [Paradev#9543](https://github.com/ParadevAI/Paradev/issues/9543) (open, older v1 path): the helper exits while its stdout is paused; the last output and the exit code are lost.
5. About 130 production lines in the daemon, comments included. The removed ack version added about 207 across daemon, host and renderer.

Whether this daemon runs on Windows is unverified, so it is no evidence for ConPTY.

### VS Code
1. Pause the PTY read: [terminalProcess.ts:333-340](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/terminalProcess.ts#L333-L340).
2. Characters, per terminal. Pause above 100,000, resume below 5,000, ack every 5,000: [terminal.ts:915-936](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/common/terminal.ts#L915-L936). Counted after xterm has parsed the data (write callback): [terminalInstance.ts:1719-1728](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/workbench/contrib/terminal/browser/terminalInstance.ts#L1719-L1728), batched at [terminalProcessManager.ts:891-906](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/workbench/contrib/terminal/browser/terminalProcessManager.ts#L891-L906).
3. Kill/exit while paused: no flow-control code in `_kill`, [terminalProcess.ts:400-420](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/terminalProcess.ts#L400-L420). On Windows node-pty drains the output pipe on a separate thread because `ClosePseudoConsole` can otherwise deadlock: [windowsConoutConnection.ts:19-30](https://github.com/microsoft/node-pty/blob/5727cd4fa21a94f6fd73a8e7e22b21bfce83d2da/src/windowsConoutConnection.ts#L19-L30). Stalled window: no timeout on the pause found. No viewer: the paused state is not cleared on detach; the grace timer eventually ends the process: [ptyService.ts:849-865](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/ptyService.ts#L849-L865), [ptyService.ts:823-830](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/ptyService.ts#L823-L830). Several viewers: one counter per terminal, no handling found. Replay: a serialized screen in one event, then the counter is reset and the PTY resumed: [ptyService.ts:970-983](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/ptyService.ts#L970-L983); acks are ignored during replay: [localPty.ts:89-94](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/workbench/contrib/terminal/electron-browser/localPty.ts#L89-L94).
4. All still open:
   - [vscode#352720](https://github.com/microsoft/vscode/issues/352720) and PR [vscode#350170](https://github.com/microsoft/vscode/issues/350170): stuck for good when exactly 5,000 characters remain, because ack size equals the low mark and the test is `<`. Seen on Windows, about 1 pause in 5,000. The faulty comparison is still in the commit read: [terminalProcess.ts:611-620](https://github.com/microsoft/vscode/blob/8234b3c8f7582ecdf78bc817d85df5e9ff373cab/src/vs/platform/terminal/node/terminalProcess.ts#L611-L620).
   - [vscode#335982](https://github.com/microsoft/vscode/issues/335982): acks for live output are dropped during replay, leaving the PTY paused. Reported with the Codex CLI.
   - [vscode#338156](https://github.com/microsoft/vscode/issues/338156): the 100k window limits throughput; a 1,000,000 mark cut some benchmark times to 0.29-0.53 of the original.
   - [vscode#342949](https://github.com/microsoft/vscode/issues/342949): on Windows each pause/resume round costs at least one ~15.6 ms timer tick.
5. About 70 lines of logic and constants plus pass-through methods. The first PR ([vscode#114214](https://github.com/microsoft/vscode/issues/114214)) added 141 lines.

### tmux
1. Ordinary client: discard output, then redraw: [tty.c:219-287](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/tty.c#L219-L287), [tty.c:742-750](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/tty.c#L742-L750). Control-mode client (the program-to-program protocol): stop reading the PTY only when every attached client is a control client that cannot take more: [server-client.c:2505-2592](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/server-client.c#L2505-L2592). With `pause-after`, output is discarded and the client told `%pause`; without it the client is dropped after 5 minutes: [control.c:583-615](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/control.c#L583-L615).
2. Bytes. Ordinary: start discarding above 8 bytes per screen cell after 10 ms grace, recheck every 100 ms: [tty.c:79-82](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/tty.c#L79-L82). Control: 512 / 8,192 byte marks on the client's write buffer, plus the age of the oldest block per pane: [control.c:126-137](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/control.c#L126-L137). "Delivered" = written by the server.
3. Pane gone: yes, [control.c:871-879](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/control.c#L871-L879). Stalled: yes (age limit above). No viewer: keeps reading, [server-client.c:2549-2550](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/server-client.c#L2549-L2550). Several viewers: yes, the fastest one decides. Continue after a pause starts at the current position; the skipped output is not sent: [control.c:375-388](https://github.com/tmux/tmux/blob/0731f0dc0d71e412716c5e01c919610456bbb5b5/control.c#L375-L388).
4. [tmux#2217](https://github.com/tmux/tmux/issues/2217) asked for pause, because Ctrl+C had to wait for the backlog. [tmux#5553](https://github.com/tmux/tmux/issues/5553): command replies bypassed the limit and server memory grew; now capped at 64 MiB. [tmux#5444](https://github.com/tmux/tmux/issues/5444): a stuck client kept the server from exiting for over a week.
5. Ordinary path about 80 lines; control mode several hundred.

### ttyd
1. Pause the PTY read. The server reads one chunk, stops, sends it, then reads again: [pty.c:65-77](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/pty.c#L65-L77), [protocol.c:279-284](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/protocol.c#L279-L284).
2. Server: one chunk in flight per connection. Client: every 100,000 bytes it asks for a parse callback; PAUSE above 10 pending, RESUME below 4: [index.ts:206-227](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/html/src/components/terminal/xterm/index.ts#L206-L227), [app.tsx:49-53](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/html/src/components/app.tsx#L49-L53).
3. Close while paused: pause, then kill: [protocol.c:377-384](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/protocol.c#L377-L384). Stalled viewer: no pause timeout found. No viewer / several viewers / replay: not applicable, each connection owns its process.
4. The PAUSE command appears to do nothing (inference, high confidence, not run): `paused` is set to true at spawn ([pty.c:360](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/pty.c#L360), [pty.c:478](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/pty.c#L478)) and never cleared, and `pty_pause` returns at once when it is true ([pty.c:124-135](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/pty.c#L124-L135)). [ttyd#1598](https://github.com/tsl0922/ttyd/issues/1598) (open): RESUME while a chunk is pending overwrites it, losing output and leaking memory. [ttyd#273](https://github.com/tsl0922/ttyd/issues/273): before flow control, `yes` pushed xterm past its 50 MB limit.
5. About 40 lines.

### Wave Terminal (durable sessions)
1. Pause: the reader blocks when the window is full: [streammanager.go:308-324](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L308-L324), [cirbuf.go:65-101](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/cirbuf.go#L65-L101). Ordinary local shells have no ack: [shellcontroller.go:552-568](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/blockcontroller/shellcontroller.go#L552-L568).
2. Bytes, per stream, 64 KiB window: [streammanager.go:16-21](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L16-L21). Counted when the Wave server receives or reads the data, not when the screen parses it: [streamreader.go:132-187](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/streamclient/streamreader.go#L132-L187); the frontend writes to xterm with no signal back: [termwrap.ts:486-509](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/frontend/app/view/term/termwrap.ts#L486-L509).
3. No viewer: switches to a 2 MiB ring that drops the oldest, no pause: [streammanager.go:169-188](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L169-L188). Several viewers: refused, one client: [streammanager.go:105-107](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L105-L107). Stale acks ignored: [streammanager.go:209-214](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L209-L214). Replay in 4 KiB packets within the window: [streammanager.go:382-416](https://github.com/wavetermdev/waveterm/blob/2c128dd47baf4cf2a38153da4d2504c3720832bd/pkg/jobmanager/streammanager.go#L382-L416). Stalled client: no timeout found in this file.
4. [waveterm#2985](https://github.com/wavetermdev/waveterm/issues/2985) (open): Codex in a durable session freezes until reconnect. The symptom fits a stuck stream; the cause is not established.
5. About 840 lines (stream manager 438, ring 187, reader 215).

### Zellij
1. Close the client, as we do. [os_input_output.rs:223-342](https://github.com/zellij-org/zellij/blob/f9f665b2fd9246c91a6071ac755ba2aca4de28fe/zellij-server/src/os_input_output.rs#L223-L342), [lib.rs:1625-1647](https://github.com/zellij-org/zellij/blob/f9f665b2fd9246c91a6071ac755ba2aca4de28fe/zellij-server/src/lib.rs#L1625-L1647). PTY reading does not wait for clients.
2. 5,000 messages (not bytes) per client; counted when the sender thread takes a message.
3. No pause, so pause side handling does not apply. A code comment names redraw-on-backpressure as the better design: [os_input_output.rs:293-302](https://github.com/zellij-org/zellij/blob/f9f665b2fd9246c91a6071ac755ba2aca4de28fe/zellij-server/src/os_input_output.rs#L293-L302).
4. [zellij#2068](https://github.com/zellij-org/zellij/issues/2068): the queue was raised because clients were cut off under load. [zellij#5546](https://github.com/zellij-org/zellij/issues/5546) (open): cleanup after such a cut-off can evict a new client that reused the id.
5. About 120 lines.

### WezTerm mux server
1. Sends changed lines from the server's screen model, not the byte stream, so a slow client skips intermediate states: [sessionhandler.rs:52-151](https://github.com/wezterm/wezterm/blob/5bd1a6af071cb65279e1bd0bd2aa2b455adb0050/wezterm-mux-server-impl/src/sessionhandler.rs#L52-L151). The notification queue is unbounded: [dispatch.rs:49-65](https://github.com/wezterm/wezterm/blob/5bd1a6af071cb65279e1bd0bd2aa2b455adb0050/wezterm-mux-server-impl/src/dispatch.rs#L49-L65). The PTY is not paused for clients.
2. Nothing is counted.
3. No timeout for a stalled client found in the dispatch loop.
4. [wezterm#8233](https://github.com/wezterm/wezterm/issues/8233) (open PR): with a client that never reads, server memory grew about 1.2 MB/s; found with about ten agent panes.
5. About 100 lines for the diff; needs a server-side screen model.

### terminado / JupyterLab
1. Unbounded: output is sent without waiting: [management.py:264-280](https://github.com/jupyter/terminado/blob/52477ea40e834a800c234d8754a2b3c8aecb052d/terminado/management.py#L264-L280), [websocket.py:79-86](https://github.com/jupyter/terminado/blob/52477ea40e834a800c234d8754a2b3c8aecb052d/terminado/websocket.py#L79-L86). JupyterLab writes to xterm without a callback: [widget.ts:542-554](https://github.com/jupyterlab/jupyterlab/blob/88e8203f85997960fa3f6f0a20b7eb7e6921bf49/packages/terminal/src/widget.ts#L542-L554).
2. Nothing. 3. No pause. Replay at once, last 1,000 chunks: [websocket.py:68-77](https://github.com/jupyter/terminado/blob/52477ea40e834a800c234d8754a2b3c8aecb052d/terminado/websocket.py#L68-L77).
4. [terminado#162](https://github.com/jupyter/terminado/issues/162) (open since 2022) asks for flow control. 5. Zero lines.

### Coder reconnecting PTY (buffered backend)
1. Implicit pause: the read loop writes to each connection synchronously while holding the lock: [buffered.go:78-123](https://github.com/coder/coder/blob/26f01bac9cf8a4bc5867afcb41107112512e0315/agent/reconnectingpty/buffered.go#L78-L123). One slow viewer therefore holds up the PTY and all other viewers (inference).
2. Nothing is counted; the limit is the transport's buffers. The browser writes without a callback: [WorkspaceTerminal.tsx:568-573](https://github.com/coder/coder/blob/26f01bac9cf8a4bc5867afcb41107112512e0315/site/src/modules/terminal/WorkspaceTerminal.tsx#L568-L573).
3. No write deadline in this file. Closing takes the same lock first ([buffered.go:146-159](https://github.com/coder/coder/blob/26f01bac9cf8a4bc5867afcb41107112512e0315/agent/reconnectingpty/buffered.go#L146-L159)), so it can wait behind a stuck write (inference). Replay at once, 64 KiB: [buffered.go:223-240](https://github.com/coder/coder/blob/26f01bac9cf8a4bc5867afcb41107112512e0315/agent/reconnectingpty/buffered.go#L223-L240).
4. No matching issue found with a short search. 5. Zero dedicated lines. The `screen` backend was not opened.

### sshx
1. Viewer side: skip. Each viewer reads from a shared 2 MiB ring at its own speed; what was pruned is missed: [session.rs:158-197](https://github.com/ekzhang/sshx/blob/3604e8ec5ce0e741bd4a7de2e339b980ca8a2d40/crates/sshx-server/src/session.rs#L158-L197), [session.rs:269-281](https://github.com/ekzhang/sshx/blob/3604e8ec5ce0e741bd4a7de2e339b980ca8a2d40/crates/sshx-server/src/session.rs#L269-L281). Host side: a bounded queue blocks the PTY loop: [runner.rs:113-130](https://github.com/ekzhang/sshx/blob/3604e8ec5ce0e741bd4a7de2e339b980ca8a2d40/crates/sshx/src/runner.rs#L113-L130).
2. Bytes per terminal in the ring. 3. Several viewers: independent. No pause for viewers, so no stuck state. 4. None found. 5. About 60 lines.

### VibeTunnel (hosts coding agents)
1. PTY never paused; output goes to a file ([pty-manager.ts:643-688](https://github.com/amantus-ai/vibetunnel/blob/f78324f5a6f5617711581cf5b119651094b2d9bc/web/src/server/pty/pty-manager.ts#L643-L688)) and to WebSockets without a buffer check ([ws-v3-hub.ts:660-667](https://github.com/amantus-ai/vibetunnel/blob/f78324f5a6f5617711581cf5b119651094b2d9bc/web/src/server/services/ws-v3-hub.ts#L660-L667)). Only the server-side screen has flow control: [terminal-manager.ts:75-95](https://github.com/amantus-ai/vibetunnel/blob/f78324f5a6f5617711581cf5b119651094b2d9bc/web/src/server/services/terminal-manager.ts#L75-L95).
2. Scrollback lines, 80 % / 50 %. 3. Pause limit 5 minutes, then drop.
4. [vibetunnel#223](https://github.com/amantus-ai/vibetunnel/issues/223) added it. [vibetunnel#720](https://github.com/amantus-ai/vibetunnel/issues/720) proposes removing it, saying it froze narrow sessions for up to 5 minutes and then dropped lines; closed without being merged. 5. About 200 lines.

### Paseo (hosts coding agents)
1. PTY not paused; a backed-up client gets a screen snapshot instead of the missed output: [terminal-session-controller.ts:964-1000](https://github.com/getpaseo/paseo/blob/20c5c9d67c886a821de2a9cf22f70d7fea7d0909/packages/server/src/terminal/terminal-session-controller.ts#L964-L1000).
2. Bytes: more than 256 KiB since the last snapshot and more than 4 MiB unsent on the client's socket: [terminal-restore.ts:10-17](https://github.com/getpaseo/paseo/blob/20c5c9d67c886a821de2a9cf22f70d7fea7d0909/packages/server/src/terminal/terminal-restore.ts#L10-L17).
3. Live output held during a snapshot is limited; past it the stream ends and must be attached again: [terminal-session-controller.ts:1022-1041](https://github.com/getpaseo/paseo/blob/20c5c9d67c886a821de2a9cf22f70d7fea7d0909/packages/server/src/terminal/terminal-session-controller.ts#L1022-L1041). Viewers are independent. Needs a server-side screen model.
4. Not searched in depth. 5. Not measured.

### OpenCode (coding agent)
Unbounded: [pty.ts:148-176](https://github.com/sst/opencode/blob/9161ad38e2d982a393acfc00117d74e246364631/packages/server/src/handlers/pty.ts#L148-L176). 2 MiB replay buffer, not paused: [pty.ts:216-233](https://github.com/sst/opencode/blob/9161ad38e2d982a393acfc00117d74e246364631/packages/core/src/pty.ts#L216-L233). No flow control found.

### Skipped
Crystal: no PTY files matched my filename filter; not searched further. Emdash: it has an outbound scheduler in `packages/wire`; not opened. claude-squad and Tabby: not opened.

## Table

| Project | Slow viewer | Counted | "Delivered" at | Pause time limit | No viewer | Several viewers | Replay |
|---|---|---|---|---|---|---|---|
| Paradev daemon | pause PTY | bytes, per connection, 1 MiB | sent | 30 s, disconnect | runs | any slow one pauses | at once |
| VS Code | pause PTY | chars, per terminal, 100k/5k | parsed by xterm | none found | stays paused if it was | not handled | at once |
| ttyd | pause PTY | 1 chunk (server) | sent | none found | n/a | n/a | n/a |
| Wave (durable) | pause PTY | bytes, per stream, 64 KiB | received | none found | runs, ring drops | one only | 4 KiB pieces |
| Coder | blocks (implicit) | nothing | sent | none found | runs | slow one blocks all | at once |
| tmux control | pause PTY or discard | bytes and age | sent | 5 min, disconnect | runs | fastest decides | no replay |
| tmux ordinary | discard, redraw | bytes per screen size | sent | no pause | runs | independent | redraw |
| Zellij | close client | 5,000 messages | sent | no pause | runs | independent | redraw (unverified) |
| WezTerm | send latest state | nothing | - | no pause | runs | independent | state |
| Paseo | snapshot | bytes, 4 MiB | sent | no pause | runs | independent | snapshot |
| sshx | skip | bytes, 2 MiB ring | - | no pause | runs | independent | from ring |
| VibeTunnel, terminado, OpenCode | unbounded send | nothing | - | no pause | runs | independent | VibeTunnel: file; others: at once |

## Smallest common set

No single set is shared by all the pausing projects. In the smallest product version (Paradev, first version) it is:
1. Pause that terminal's PTY read when unsent bytes pass a high mark.
2. Resume when the backlog drains.
3. Release the pause when the connection drops.
4. Never pause a terminal nobody watches.
5. Forget the pause when the process exits.

Paradev then had to add (6), a time limit on the pause. Items 3 and 4 are where the ack version failed.

## Side handling that almost nobody has, and what its absence cost

| Side handling | Who has it | Cost of absence |
|---|---|---|
| Time limit on a pause | Paradev (30 s), tmux control (5 min) | Paradev: frozen terminals 1-2 times a week before it. VS Code: a stuck pause lasts until reload |
| Release when nobody watches | Paradev, tmux, Wave | Paradev's ack version: permanent freeze |
| Special kill path while paused | none in flow-control code; node-pty has a general ConPTY drain thread | Paradev v1: last output and exit code lost |
| Replay in pieces | Wave; Paseo for clients that support it (terminal-restore.ts:36-75) | no issue found that blames replay size |
| Lost-ack repair | Wave uses absolute positions; VS Code clamps at 0 and resets on replay | VS Code: two open stuck-pause bugs |
| Fair sharing between terminals on one connection | tmux control (splits the space per pane) | no issue found |

## What this means for us (inference)

- The Paradev design fits our daemon-to-shell hop. We need our own signal, since our queue counts frames (`CONN_TX_CAP` = 4,608, `link/server.rs:43`) and frames vary in size. Byte counting is what the pausing projects mostly use.
- It protects only the hop it measures. If the shell accepts data faster than xterm parses it, the backlog moves into the webview. Paradev handles that in the renderer (one batch at a time, 8 MiB limit).
- Replay shares our queue: up to 4,096 events into 4,608 slots. Pausing live output does not shrink the replay, and other terminals' output uses the same slots.
- Kill while paused is ours to solve. `run_pump` must keep reading until `ClosePseudoConsole` returns (`pty.rs:368-405`, T-79), so a paused reader has to wake on shutdown and go back to draining. Our own reader thread has no node-pty drain thread behind it.
- If acks are used, make the ack size smaller than the low mark, resume at `<=`, and do not discard acks for live output during replay.
