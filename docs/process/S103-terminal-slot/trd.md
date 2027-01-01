# TRD: a plain terminal is a thing opened in a slot

- Status: v3, reviewed, Implemented, 2027-01-01. Canonical: ADR-0603 (a terminal in a slot, its life, the exception for agents), ADR-0604 (what its end spares). What the user approved: `README.md` 「Decided」 and `spec-brief.html`.
- Facts this rests on: `docs/research/terminal-slot-code-facts-2027-01-01.md` (code, by file and symbol) and `docs/research/terminal-slot-conventions-2027-01-01.md` (other products, with sources). Below "facts D n / F n" and "conv n" point at their sections.

## 1. Scope
In: PowerShell and Command Prompt opened in a slot of the PC app, shown on a phone, listed / opened / closed by agents. Out: a terminal in a failed agent's slot (only `open` takes a folder), terminals of another PC (nothing crosses the peer link, facts D 6), old text over a restart, tabs named after the running program, shells on Linux and macOS (the kinds are there, the menu shows none; section 4.6).
Nothing shipped needs a migration: v0.4.0 could not make a cmd agent (facts D 0.2).

## 2. Module boundaries

### 2.1 Agent crate: a common session under both
- `session/`: `Session` = one running program: id, epoch, cwd, cols, rows, the one-resize-at-a-time lock, intent, `Arc<OutputCore>`, transport. Methods: start the pump, raw input, resize, subscribe / unsubscribe, snapshot, status, tails, kill, enter_exiting, set_intent.
- `AgentSession` owns a `Session` as a plain field (one owner of the process group, I7) and keeps what only an agent has: backend caps, encoder and submit pacing, reads_messages, continues_conversation, session id latch, mid_turn, launch lease (facts D 1.1). The public fields that others read (`id`, `cwd`, `epoch`, `cols`, `rows`) are read through `session`; `AgentSession::new` keeps its signature.
- Two methods straddle the cut and keep their order: `subscribe_from` puts `continues_conversation` into the reply before `on_ready` (the owner passes it, `false` for a terminal); `write_now` counts the turn and refuses during a user kill before the common raw input.
- `OutputCore` is not split. A terminal builds it with `TurnWiring::detached()` and without `with_queued`; the text at `detached()` that forbids production use names the terminal as its one caller.
- **No behaviour changes in this step**, and it is a commit of its own. The existing tests prove it, unchanged in what they assert (list: facts D 8).

### 2.2 Agent crate: `terminal/`
- `ShellKind { PowerShell, Cmd }`; `TerminalId` = a Uuid of its own type, equal on the wire to `AgentId`.
- `TerminalManager` holds the entries of section 3. It neither calls `AgentManager` nor is called by it; both use `session/` and `transport/`. Registered before the pump starts (I10), ended off the pump thread by a reaper of its own that checks the epoch, with its own status sink, which goes round the mail layer and the peer directory. Opens, starts and ends of one id run in the order they arrived: each takes its place in the id's queue while it is still in the inbound lane and runs off it. The map's lock is never held while a program starts or ends. Once `shutdown_all` has begun, every open and start is refused.
- Epoch: a random draw per run that differs from the one before (I6), never stored.
- The program: PowerShell = `pwsh.exe` if found, else `powershell.exe` (VS Code, Windows Terminal, Zed: conv 5), looked up in PATH, then the standard install folder; Command Prompt = `cmd.exe`. No arguments. The user's home as the start folder unless one is given. Environment and first size: what the native program gets today. The lookup is the platform crate's; on another system it answers "not available", and so does `open`.
- Limit: 64 entries of any state (unverified; a stop against a loop of an agent, no person comes near it). Over it `open` refuses and says the limit.

### 2.3 What dies with a terminal
**Closing ends the shell and everything started from it but window programs** (Notepad with unsaved text must not die by `exit`; in Windows Terminal it lives on, not checked in its source).
- The terminal has the same process group as an agent, kill-on-close included, so a daemon that dies takes everything along, as today.
- Only the regular end differs, on close and on the shell's own exit: the members are ended one by one through their pinned handles (`pin_member`), listed again until a round finds nobody to end (at most 5 rounds), and **before** the pseudo console is closed. The same end is used by `shutdown_all`, so Quit spares them too. Spared are members whose program is built for windows (PE subsystem GUI) and what those started. After that kill-on-close is taken off the group and the group is let go. Where the program file cannot be read, one with a visible window of its own is spared, any other is not.
- So a hidden server or one with a console of its own ends, as with an agent. Closing the console with a writer still attached can hang (ADR-0562 decision 7, S87): that is why the order stays as it is. A spared program can still be attached to the console, and one that a profile script started before the group was there is no member: so the close runs on a thread of its own with a bound of 5 s, the entry ends on the shell's exit code and not on the return of the close, and nothing else waits for it.
- A policy value at `PtyTransport::open` (`EndOfGroup::All | SpareWindowPrograms`), not a second transport. It amends ADR-0434 decision 3 and ADR-0562 decision 7 for terminals.

### 2.4 Daemon
- One lookup, id -> `StreamOwner { Agent(..), Terminal(..) }`, used by Subscribe, Unsubscribe, GetSnapshot, Resize and WriteStdin. Each goes through its owner: the agent keeps its input path (latch, turn count) and its reply; a terminal has raw input and `continues_conversation = false`. The input lease and the phone's cut mark apply to both.
- `shutdown_all` of both managers at all three places (facts D 2). The force policy of `StopDaemon` counts running terminals too.
- The wire messages keep their field `agent_id`; its doc says that it carries a terminal's id too in the five stream messages.

## 3. Life of a terminal

### 3.1 Entries
One entry per terminal, from its open to its end:

| State | When | A slot shows |
|---|---|---|
| `Running { epoch }` | the program runs | the terminal |
| `Ended { epoch, code? }` | it ended with a code other than 0, or with none | the screen as it was, "[process exited with code 1 (0x00000001)]" and "Press Enter to restart." (Windows Terminal's words, conv 3) |
| `Failed { reason }` | it could not start: folder gone, no such program | the reason and "Press Enter to restart." |
| `Stored` | not started yet: just opened by a person, or the daemon was restarted | nothing; the waiting veil if it lasts over 300 ms |

An entry goes when the program ends with 0, or when the terminal is closed (3.3). **Ends while the daemon stops change neither the entries on disk nor the list that is sent**, as the reaper does for agents.

The list has **every** entry in every state, from the greeting on, so that an id that is not in it is an entry that is gone, never one that is "not there yet". It has a revision that grows with every change; list and revision are built and queued under one lock (an exception to I3, named there and at the code). A client ignores a list older than the newest it has seen on this connection, and the answer to an open carries the revision too.

### 3.2 Opening and starting
- `OpenTerminal { id, shell, cwd?, start }`: the id is made by the shell. New id = a new entry, started if `start`, else `Stored`. No such shell, the limit and a stopping daemon are refused at once; what else keeps the shell from starting shows at the start. The same open sent twice answers its row. Only from the app of this PC.
- `ShowTerminal { id }`: the app shows a terminal (again): a pick, a restored screen, every new connection for what its views show. It sets "the app shows it" (3.3), refuses an unknown id and starts nothing. Only from the app.
- `StartTerminal { id, after_epoch? }`: `Stored` or `Failed` = start; `Ended` = start only if `after_epoch` is that end, so that Enter on two devices restarts once; `Running` = its row. Shell and folder are the entry's, never the sender's. From the app and from a phone.
- After a daemon restart each client sends `StartTerminal` for the `Stored` ids in its layout. The slot sends it when it is mounted (hidden tabs too), for a fresh entry and a kept one, so a start into the tray starts nothing: first its size, then the start, on the same connection; without a size after 1 s (unverified; a hidden tab, a phone) it starts without one. Enter on a PC does the same. A shell that is started at 80x24 and made narrower at once can lose its first lines (Command Prompt with the console host of WezTerm, measured 2027-01-01). A start under the same id gets a new epoch and the last known size; after a daemon restart that is the default size until a PC sends its own.

### 3.3 Closing: only by word, never by absence
No set of "what I show" is compared, and nothing ends because a client is silent, starts with an empty screen or cannot read its state file. The safe error is a program that runs on and can be found again, not one that dies.
- **The shell tells a close.** One function compares the terminal ids in all of `mgr.views` before and after a layout write; both ways of writing call it: `SubscriptionSync::resync`, and the system's close of a pop-out (`cleanup_window_core`). Ids that are in no view any more were closed: they go into the shell's state (`closed_terminals`), `CloseTerminal { id }` is sent, and they come out **when the daemon has accepted it** (an unknown id counts as accepted). After a refusal (a full lane) or without an answer they are sent again. Never the router's view (facts F traps T1, T2); a move, a tear-off, a pop-out and a dock keep the id in some view.
- **An id that is in a view is never a closed one**: the write that shows it takes it out of `closed_terminals`, and it is looked up once more before each send. After a "Restore" the lists of both states are joined, less what is in a view. An open without an answer (link lost, time limit) notes its id as closed only if the shell made that id for it; a pick from the picker without an answer leaves the terminal as it was.
- Not a close: hiding to the tray, Close windows, quitting, a crash, a default screen shown because the state file could not be read or is newer, the start question while it is open.
- The start question: "Start new session" closes the old screen's terminals only in a run that saves, i.e. when that screen is given up for good; its text then says that running terminals are closed; one that a present slot shows stays. Accepting replaces the screen: terminals opened meanwhile are closed as by any other write.
- **The daemon ends it when nobody else shows it.** An entry keeps "the app shows it" (true from the open on, false after the app's `CloseTerminal`). On a `CloseTerminal` the program ends if the app does not show it and no **connected** phone other than the sender is subscribed to it (the daemon hands that answer in; the agent crate knows no phones); else it runs on. **To be told to the user:** a phone whose link has ended does not count then (a phone that is only locked counts until its link ends: ADR-0603 decision 6). A phone's shell sends `CloseTerminal` by the same rule, and it ends nothing while the app shows it.
- A phone that goes away without closing ends nothing. The terminal it alone had runs on and is found under "Open terminals" (4.6), on the PC too. When the daemon starts, entries the app does not show are dropped (**to be told to the user:** a terminal only a phone shows is gone after a daemon restart). A `Stored` entry without a slot is in the picker, and picking it starts it.
- An end for everybody: `terminal.close` (4.5).
- The end has the kill order and the time limits of agents (I1).
- Two shells on one data folder happen only when the run lock could not be taken; a close in one then ends what the other shows: accepted.

### 3.4 The file
`<data>/daemon/state/terminals.json`: id, shell, start folder, "the app shows it". Written by one writer that takes its snapshot in its turn, with the atomic write the roster uses, before the list goes out. A failed write is logged; what it can cost is named: a terminal that ended comes back as a new shell, or one opened just before is not there after a daemon restart. A file that cannot be read = no entries, the slots become empty; the file is kept aside and told as the roster's is.
**"The same folder" is the one it was opened in**, not the one the person went to with `cd`: the shell does not tell it. (Windows Terminal, too, knows it only from a prompt that reports it.) To be told to the user.

### 3.5 Does something run
"Busy" = the shell has a child process that is not its console host; a single child named starship or oh-my-posh does not count (VS Code `childProcessMonitor.ts`, conv 1). Asked at close time only. Not seen, as in VS Code: work inside the shell itself (a loop, `Start-Sleep`). A window program counts as busy although it lives on: one question too many. No answer within 1 s, not connected, or a system without the process table = the question is asked.

### 3.6 Size, output, phone
As agents': the last PC that sends a size wins, a phone's Resize has no effect and it draws at the listed size (ADR-0555), a replay is drawn at the sizes it was made in (ADR-0567), the output marks and the phone's cut are the same code (I16). The phone's size notice carries the terminal list too. A restart starts at the last size.

## 4. Wire and shell

### 4.1 Protocol (version 19)
Commands: `OpenTerminal`, `StartTerminal`, `CloseTerminal`, `TerminalsBusy { ids }` (answers which of them would end now and are busy), `ListTerminals`. Event: `TerminalListUpdated { rev, terminals: [{ id, shell, cwd, cols, rows, opened_at, state }] }` after Hello, after every change and as the answer to `ListTerminals`, which the page asks where it asks for the agents after a reconnect. A client that a push did not reach is repaired as for agents: by the next push or the next reconnect.

### 4.2 Phone rights
Stream messages, `StartTerminal`, `CloseTerminal`, `TerminalsBusy`, `ListTerminals`: allowed, each checked against the phone's admission when it runs; of the commands `terminal.list` and `terminal.close` are allowed too, as `Kill` is. `OpenTerminal`: refused (README 6: it picks an open one). Removing a phone or switching access off cuts its subscriptions as today; nothing ends by it.

### 4.3 Slot content
`SlotContent::Terminal { terminal_id, shell }`; v0.4.0 keeps it as unknown content (facts F 1). Lines at every place of facts F 1, the silent ones by name: `output_router::collect_agents`, `observeRoster` and the absence check read the terminal list for such an id.
`is_content_slot` is split: "can be focused, expanded, takes a key command" (empty, agent, terminal) and "an agent opened from the tree may replace it" (empty, agent). So a double click in the tree never closes a terminal.
The shell empties a slot whose id is not in the newest list, unless its open is under way.
The tab's automatic name is "PowerShell" / "Command Prompt" (Korean 명령 프롬프트), `TabWord`.

### 4.4 Opening
- `terminal.open` is the shell's command on the bus (model: `agent.spawnInto`): shell, cwd?, and the place arguments of that model; checks the place, opens without a lock, places under one lock, answers the id and the layout rows. If placing fails it is closed again. A refused open leaves the slot as it was and is told as a refused command is.
- The menu entry calls the same path for the slot it was opened on, but leaves the start to the slot (`start: false`); a failed start shows there. `terminal.open` starts at once, since its slot may be in no window.

### 4.5 Closing
- The question: `closeAsking` gets a second asker beside the preset drafts. One call to the shell with the scope (slot, tab, window) answers which terminals would leave the layout and, from the daemon, which of those would end and are busy. One dialog for all of them, by the shared confirm dialog. Used by slot close, tab close, a pop-out's ✕ and, new, by Empty and by whatever fills a slot over a terminal. Texts from the approved page: "Close the terminal?" / "The program running in it will be ended." [Cancel] [Close]; 터미널을 닫을까요? / 실행 중인 프로그램이 종료됩니다. 취소 · 닫기. No "do not ask again" (not asked for).
- What starts between the answer and the close is ended unasked: accepted, as for preset drafts.
- Not asked: a pop-out closed by the system (Alt+F4, taskbar), which the shell cannot refuse today, as for preset drafts (to be told to the user); Quit, whose own question gets the terminals into its text; a call by an agent.
- An agent's `slot.close`, `tab.close`, `slot.empty`, `window.close`, `layout.setSlotContent`, `slot.assignAgent` close the terminal of that slot like a person's. Their help texts say so.
- `terminal.close { terminal }` (the id) and `terminal.list` are the daemon's and work without the app: the program ends for every device, the entry goes, and every shell empties its slots. By id because a terminal has no name and a number is given anew (ADR-0302 decision 9); by place there is `slot.close`. The answer comes after the end.

### 4.6 Menu
New content ▸ Terminal ▸ PowerShell, Command Prompt. If terminals are open that no slot of this PC shows, a third entry "Open terminals…" / 「열린 터미널…」 opens a picker (the monitoring picker's part): shell, folder, when it was opened. On a phone New content ▸ Terminal… opens that picker with all of them. On a system without these shells the two entries are not there.
A terminal slot's menu: split, expand, pop out, empty, close. Expand is not on the approved page by name; agents' terminals have it, and it belongs to the slot.

### 4.7 Agents may not read or type
No command does (facts D 0.4). `__ENGRAM_AGENT__` becomes a wrapper of its own that refuses a terminal's id in `getSnapshot`, `writeStdin` and `subscribeOutput`; the slots go on using the inner client. The refusal text of `terminal.copy` no longer points there for a terminal. It keeps honest agents out and is no wall: a script in the page can do what the page can. An entry in `llm-command-conventions.md` 「Recorded exceptions」 and an ADR.

### 4.8 `agent.newProgram`
Never shipped, and no screen uses it. It goes from the bus: with it an agent would make the cmd agents this work takes out. `AgentLaunch::Program` stays inside the crate as the launch that tests start a real process with; the two raw frames refuse it. Rows of that kind in development data stay and can still be started. The daemon tests that send it by a raw frame (`connection_core/tests.rs`, `phone/tests.rs`, `ws_e2e.rs`) make their agent through the manager instead.

## 5. Page
- `TerminalSlot.tsx` is cut into the drawing (`TerminalView`: xterm, size step, output, input, paste; given an id, whether typing is off, whether the shell pastes itself) and two shells round it: the agent's (absence cover, last failure, render mode) and `ShellTerminalSlot` (the end lines, Enter, the veil while the daemon is away).
- A store of the terminal list beside the agents', cleared when the daemon is another one.
- PowerShell's own Ctrl+V: a prop from `ShellKind`; for agents the rule by `Program` launch goes with 4.8.
- T-387 (1): `terminal.copy` gets `whileComposing`, as `paste` has: every terminal, claude's too; with nothing selected Ctrl+C goes on interrupting. The user wants terminals like the original; it amends ADR-0597 decision 5.

## 6. Test plan
| What | By |
|---|---|
| The split changes nothing | the existing agent and daemon tests, unmodified asserts; a real claude-free PTY round (`headless`, `session_smoke`, `ws_e2e`) |
| Entries: open twice, start after another end, two devices, phone away, daemon stop keeps them, 3 stored at once, failed start, limit, unreadable file, list order | unit tests of `TerminalManager` with a fake transport and a temp folder |
| Exit 0 / 1 / none, close and `exit` with an endless writer inside, repeated and after a paused viewer (all gone, no hang), a window program that shows no window (lives on), one that writes to the console (nothing waits), the packaged Notepad's file can be looked at, a program with a console of its own (gone), a killed daemon, busy with a child, idle shell | real cmd.exe and powershell.exe in the crate's process tests, no window on the desktop |
| Wire, lookup, phone rights, greeting, Quit does not empty a slot | daemon tests, `ws_e2e` with a terminal |
| Closed or not: close, empty, fill, move, tear off, pop-out, dock, OS close, unload, crash question both ways, unreadable state, not connected then connected; close, open again from the picker, reconnect with the phone away; a pick whose answer is lost; a refused close | `layout_apply` tests with a recording port |
| Menu, question, end lines, Enter, picker, focus from the tree, refusal of the wrapper | page tests; screens in headless Edge with the S100 capture harness |
| Whole way: open, type, close the app, open it again, daemon restart | the daemon and a client without a window (test server); the real window = the user's checklist |

## 7. Units (each ends with a green build and tests)
1. `Session` out of `AgentSession`. Alone.
2. `terminal/` in the agent crate with entries and file, the group policy of the PTY, program lookup and children in the platform crate.
3. Protocol 19, daemon: lookup, frames, list, phone rights, `terminal.list` / `terminal.close`, 4.8.
4. Shell: slot content, closed ids, `terminal.open`, emptying, the check for the question, tab words, texts of Quit and the start question.
5. Page on the PC: split of `TerminalSlot`, slot, menu, picker, question, end lines, wrapper, T-387 (1).
6. Phone: picker, size. Help texts, conventions, architecture map.

## 8. Risks
- The split touches what claude's terminals run on: unit 1 stands alone and is reviewed at `deep`.
- Ending the members one by one instead of the whole group is new; the process tests must show that no writer is left when the console closes.
- A terminal nobody closes runs until the daemon stops: accepted, it can be found (4.6).

## 9. Review record
2026-12-31 to 2027-01-01, `full`: a Claude reviewer (three passes) and a reviewer of another family (first pass); the last must finding is written in. Passed.
