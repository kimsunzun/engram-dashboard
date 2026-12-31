# ADR-0562: A terminal agent that outruns the app is paused, the app link is not closed

- Status: Accepted (2026-12-28, basis: user decisions in conversation 2026-12-27/28 + survey + design review) · partly replaced by ADR-0563 (decision 4 for a phone) · partly replaced by ADR-0604 (decision 7)
- Related: Amends ADR-0310 (decision 22, the outgoing queue of 4608) · ADR-0177 (terminal bytes are never dropped for a slow consumer) · ADR-0231 (sequence and replay) · ADR-0006 (lock order) · ADR-0001 (kill order) · ADR-0003 (the core knows no transport) · `docs/process/S87-output-pause/trd.md` · `docs/research/terminal-output-backpressure-2026-12-27.md` · Amends ADR-0434 (decision 3, the group sweep on Windows) · Amended by ADR-0563 (decision 4 for a phone) · Amended by ADR-0604 (decision 7)

## Context
The app has one link to the daemon and all agents' output shares its outgoing queue. A terminal agent that wrote faster than the app took it filled the queue; the daemon closed the link, the app came back, the replay filled the queue again, and every agent's screen dropped each time (T-80: 67 reconnects in 4 s; 6 and 24 in the S78 GUI QA). The user: 「일단 보통 끊는 방식은 안한다는거잖아. 보통 국룰은 뭐임?」, then 「그 방식으로 하고」.

## Decision
1. **When an agent's unsent output passes a mark, the daemon stops reading that agent's terminal until it has gone out.** The pipe fills and the program waits in its own write. Other agents and the link go on. [User]
2. **"Unsent" is counted when the frame has been written to the link**, per subscription, in bytes and in frames. The screen does not acknowledge what it drew. [User, on the survey]
3. **The wait stands only in the terminal's reader thread.** `OutputSink::send` still never blocks. The gate and the backlog are leaf locks. [Claude]
4. **Nothing holds an agent that nobody receives**: no subscription, a closed link and a stop each release it. So does the child's own end on Windows, where closing the terminal needs a reader; elsewhere the agent stays `Running` until the viewer has caught up, then ends with its last output and code. An app that does not read is cut by the existing write deadline (about 20 s). [User: the three parts; the mechanism is Claude's]
5. **Terminal agents only.** Chat agents write little and are read differently; they stay as they are. [Claude's proposal, shown to the user]
6. **The outgoing queue grows from 4,608 to 82,480 frames** (16 agents, each a full replay and its live share, plus 512), so that replays of several shown agents do not close the link by themselves. Closing on a full queue stays as the last resort. [Claude]
7. **On Windows the rest of the group is ended before the terminal is closed at a natural exit** (amends ADR-0434 decision 3). A descendant that writes without end kept `ClosePseudoConsole` from returning although the pump read (3 of 26 runs without a pause, 21 of 41 after one; 0 of 120 per test since). The Job ended the same processes moments later before, so who survives does not change; they no longer get the console's close event first. Processes outside the Job (T-53) are not reached. [Claude]

## Rejected alternatives
- **Keep closing the link** — hits every agent and loops through the replay. Grounds: measured (above).
- **A larger queue alone** — an agent that stays faster than the link fills any size, and the screen lags by what is queued. Grounds: quantitative (18 MB at 4 KiB per frame today, against marks of 100,000 characters in VS Code and at most 500K in xterm.js's guide).
- **Acknowledgements from the screen, as in VS Code** — needs a new message through webview, shell and daemon, and a lost one stops the agent for good: Superset, an app of our shape, built it and removed it nine days later (Paradev#5031). Grounds: code and issues read (research).
- **Drop the backlog and redraw, as tmux does** — the daemon does not know the screen's state; dropping bytes breaks it (ADR-0177). Grounds: code.
- **Send a replay in pieces** — touches the order of Ack, replay and live output; the larger queue holds it. Grounds: weak (not measured; TRD §4 measures the queue).

## Rationale
- Superset, VS Code, ttyd, Wave and Coder pause the terminal. Superset's fix for the same bug counts unsent bytes in its daemon and changed about 80 lines (Paradev#5747).

## Consequences / invariants
- The marks (500,000 / 100,000 bytes, 1,024 / 256 frames) stay as chosen. The measurement of TRD §7 (2026-12-28) gave no numbers to compare: a viewer on the same PC took the output faster than the console made it, so no backlog built up. A slow viewer was not measured.
- A program that writes asynchronously keeps its output in its own memory while paused.
- What the webview has taken and not drawn is not counted. Live test (release builds, 60 s of endless output): 0 link drops in four runs against 4 and 16 without this change. The page kept up, so the pause itself is shown by the automated tests only. The page's memory grows meanwhile, with and without this change (T-347).
- macOS: a program that ends while paused loses its last output (T-345).
- One outgoing turn of the transport writes at most 32 frames and then lets waiting inbound frames in. An unbounded turn made every command wait for the whole queue and could cut a viewer that read slowly but steadily.
- A viewer that is slow but keeps reading holds the agent at its speed. Whether that needs a limit is open and matters once phones attach.
- On Windows a paused terminal takes 683 resizes, then the next one waits for the viewer or a stop (measured). Accepted: the view sends a size only once it has stood for 50 ms, so that many inside one pause take over 34 s. A resize therefore never runs on an async worker, where it could hold up the writer that ends the pause.
- A count must end in the drop of its permit; a count kept anywhere else can leave an agent paused for good.
