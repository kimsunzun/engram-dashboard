# TRD - stage 3: the phone's link to the PC (S75)

**Status:** Implemented · 2026-12-28 · builds on `trd-structure.md` and `trd-port.md`. ADRs to write after the review: a phone is a client of the daemon with its own key and list (answers T-183, narrows T-11; takes the name 0388 d2 reserved; a list of its own instead of the `control` permission 0390 d1 reserved; the lists shown by the questions of 0389 d6 and 0394) · what a phone may not do, and what stays with the PC app (0150, 0307 exceptions) · what the two switches mean (amends 0463) · a phone keeps asking after a refusal (0346 asks for an ADR) · terminal size on a phone.

What to build is settled in `README.md` and `structure.html` (approved 2026-12-27): the phone attaches to each PC's daemon directly over iroh with the PC app's own messages; it is registered like a PC is linked today (paste the PC's ID, press Add on the PC); phone access is off by default; a phone can be removed and is cut at once; registering a phone and approving another PC happen on the PC only; one PC at a time. Conventions: `docs/research/mobile-port-and-link-conventions-2026-12-27.md` (MC with its question number).

## 1. Scope

- **In:** transport (two protocols on one endpoint, what Android needs) · daemon (phone list, accept path, rights, routing) · shell (`mobile/link/`, retry and return to the front) · page (phone rows on the PC, "PC connection" on the phone, state texts, folder picker).
- **Out:** QR, notifications, several PCs at once, data saving and resuming output, file preview, the phone's name on the PC, the phone's own screens (stage 4) · iOS · a relay of our own · tolerance between protocol versions (D13).

## 2. The path

```text
page ─ shell (shared daemon_client) ─ dialer over iroh, protocol engram/shell/1 ═══ one endpoint of the daemon (its PC ID)
                                                                                   ├ engram/peer/1  → peer link (other PCs: mail, agent list)
                                                                                   └ engram/shell/1   → gate: is this key a registered phone, is phone access on
                                                                                                      → link/client/ → Server (same as the PC app's WS links)
                                                                                                      → ConnectionCore with origin = phone
```

## 3. Decisions

| # | Decision | Basis · rejected |
|---|---|---|
| D1 | **One endpoint, two protocols.** The PC keeps one key and one ID for other PCs and phones. The iroh adapter takes a list of protocols, each with its own frame limit (peer 4 MiB as today, app 16 MiB = the WS link's), a dialer is made for one of them, and an accepted link says which one it is. The gate runs before any stream, per protocol. Both kinds share the 16 accept permits; only listed keys can take one | iroh accepts a list and names the protocol before the accept decision (map-phonelink 1.3). Rejected: a second endpoint - a second ID the user would have to tell apart, a second port |
| D2 | **Same server above the link, a separate door.** An accepted phone link goes to the connection server that serves the PC app (same registry of connections, same teardown and stop order) through an entrance of its own that takes a typed *admission* (section 4.1), not a bare link. The local entrance keeps its account check and its token; neither door can be reached through the other. The peer link owns the endpoint and hands phone links over through a port that is bound after start: before it is bound, and once the server began to stop, a phone link is closed with "going away" and the phone dials again | The code above the socket knows no WS (map 2.3). Rejected: a second server - two connection registries, and the command bus relies on ids unique in the process |
| D3 | **Identity = the phone's key, proven by TLS.** The first frame is the same `Auth` frame with an empty token; on this path only the protocol version is checked. The path is chosen by the protocol the link came in on, never by the token being empty | ADR-0388. The local token stays what it is: proof of the same OS account on the same PC |
| D4 | **Phones are a list of their own** beside `peers` in the PC's signed list file: `phones: [{ id, name }]` and `phone_access`. "Last connected" is kept where the PCs' is, in the unsigned file (ADR-0464 d4), so that a connection does not rewrite the trust file; the clean-up of that file keeps the entries of both lists. A key can be in one of the two lists only. Phones count only while the store is ready. **Both questions about the list** ("changed outside", "from another machine") show every phone, uncut, with "can do everything this app does", and the access switch: one Accept must not let an unseen phone in | A PC may exchange mail, a phone may do what the app does; approved. The file never shipped (no `v*` tag has it), so an older daemon needs no path; it would drop the phones, which only narrows access |
| D5 | **Asking.** With phone access on, a key that is not listed is refused before a stream and shown as a row "wants to connect" with its kind (Phone), its ID and [Add] [Ignore], exactly as an unknown PC today; [Add] shows the whole ID and asks for a name (ADR-0506). With access off, a listed phone is refused as "access off"; an unlisted one gets the plain refusal and makes no row. The refusals have **codes of their own** (not added · access off · version, with the daemon's number), read by the phone; the text is never shown (ADR-0342 d2) | Same flow as PCs (user: 「똑같이」); MC 10 - 12. The row has no phone name: reading a name means taking data from a stranger before the user has said yes; the QR of stage 4 brings it (departs from MC 11). Rejected: a compare code - the ID is the proven key and is shown on both screens |
| D6 | **Switch "Allow phones to connect"**, off, on the PC connection page, and three separate questions in the daemon instead of the one `enabled` answers today: *does the endpoint run* (PCs or phones on, and a method on) · *may PCs link* · *may phones link*. Each reader gets one of them: teardown and re-reading of settings, the checks for a bad relay address and the log use the first; dialing, accepting PCs, rows for unknown PCs use the second; section 4 uses the third. The approval questions use the first **and** the second: with phones on, a request that turns PCs on starts no endpoint but still opens PC linking, and the text names the methods it will use. **PCs off while phones are on closes the PC links, stops dialing and refuses PCs without a row** - today only the endpoint's end does that. Switching **on** goes through the same settings change as `peer.setNetwork`: it creates the PC's identity on first use, validates the methods that are on, and follows the "Same network goes on with it" rule S79 settled; its description says that the PC's name becomes visible on the same network. Switching **off** validates nothing and cuts first (4.1). While PCs may not link the endpoint does not offer `engram/peer/1` (the list of offered protocols can change while it runs), so another PC reads "disconnected" and not "waiting to be added", which would send its user looking for a row that is never made. The PC still announces itself nearby: accepted. While the relay is off the page says "Away from this network, phones need the relay server" beside the relay switch | MC 12, 13. One switch for both would open full control when the user wanted mail between PCs |
| D7 | **What a phone may not do**, decided in the daemon by the connection's origin (section 4) | user: registering and approving on the PC only. The two network commands are added by us: a phone could cut itself off or open the PC to the internet |
| D8 | **Command names, answers and questions stay with the PC app.** A phone's registration of command names is answered `Ack` and kept nowhere, so agents go on moving the PC's screen; names another shell owns are not run for a phone; a phone's answer to a command (`CommandOutcome`) is refused, and an answer is taken only from the connection the command went to. A phone does not count as "the app is there" for approval questions, and neither the pushed state nor `peer.list` gives it the open questions. The dialog language it sends has no effect | Today the last shell wins every name and takes it away on disconnect: a phone that comes and goes would break the PC app's commands (map 3.4). Agents not moving a phone's screen is an exception to ADR-0307, recorded; naming a device in a command can come later |
| D9 | **A phone never changes a terminal's size.** It shows the terminal at the size it has (the agent list carries columns and rows) and scrolls sideways; the daemon ignores a phone's `Resize`. Today a resize is not announced, so **after a resize that changed the size (also the one when a viewer leaves) the daemon sends the agent list again, to phone connections only**, gathered over 250 ms because dragging a window edge sends many (unverified value). The program has repainted for the new size by then, so the phone's terminal takes the new size, clears and asks for the full replay again; the last repaint in it then fits. A list that differs in sizes only is no reason for the phone's page to read the library again (`libraryTriggers.ts` treats any list push as one). An agent only ever opened from a phone stays at its launch size. "Fit to phone" can come in stage 4 | The proposal of 2026-12-22, and what Herdr's phone app does (MC 14). Rejected: carrying the size inside the output stream - a change of the stream for one viewer. Rejected for now: the smallest visible viewer (MC 14's recommendation) - it narrows the PC's screen, needs a new release message on hide, and leaves the PC narrow when a phone only sleeps. The user said the terminal only has to work and chat matters (2026-12-24). **Decision pending**: products split; cheap to change later |
| D10 | **Refusals the phone lives with.** The shared driver stops for good when refused; a runner can give it a rule per refusal code (section 5.1). The PC keeps today's rule | MC 10 (T3 Code: every 4 s, 150 times, then more slowly); the slow step is the peer link's own cap, 60 s (`NOT_PAIRED_RETRY_CAP`) |
| D11 | **Return to the front:** tell iroh the network may have changed, dial at once if waiting; if the app was away longer than the link's idle limit (30 s), drop the link and dial again without waiting for the timeout. Android's network callback does the same while the app is in front | MC; survey 2026-12-13 item 6. Clocks stop while the phone sleeps, so the limit is measured with the wall clock |
| D12 | **The phone keeps** its key, the PC it uses (id, name, optional address, "was connected once") and its own connection methods in the app's private folder; backup is off. Its methods start off as on a PC; **adding a PC turns "Same network" on, whatever methods are on**, the rule the PC's switches have (user 2026-12-28, ADR-0548 decision 5), and the Add dialog says when a relay is needed and that both ends must use the same one. A key file that cannot be read is set aside, a new key is made, and the phone says that it has to be added again. Sealing the key with Android Keystore is a follow-up before the app is handed to others | MC 13, 19: a private file is common (five of nine) and enough for a build that is not handed out. Rejected for now: a Kotlin keystore plugin - one more moving part before the link works |
| D13 | **Versions must be equal**, as between app and daemon today; the refusal code carries the daemon's number, and the phone names the side to update. A daemon from before this stage does not know the protocol at all and reads as "could not connect" | MC 17. A range is better once phone and PC are published apart; tracked |
| D14 | **Folder picker:** a daemon command lists one folder level (section 6); the page uses its own picker on a phone in the one place all screens call (`pickFolder`) | MC 15 (Orca's sheet plus a typed path) |
| D15 | New daemon functions are bus commands and defaulted fields of the peer state: no protocol bump | the version's own criterion (map 7) |
| D16 | **A phone never slows an agent down for the PC's app** (2026-12-28, with S87 in the tree). S87 pauses a terminal agent while any viewer is behind; a phone holds it only while no PC app views that agent. Beside the PC's app the phone's output waits in its queue up to one whole replay and a live share (4,096 + 1,024 frames, 2 MiB + 500,000 bytes); then the daemon ends that one subscription and says so behind the last frame (`OutputLost`), and the phone's page asks for the replay again once it has read that far. The link and the phone's other agents go on; what the ring lost meanwhile is skipped on the phone | ADR-0562 decision 4 cuts only a viewer that does not read (about 20 s), and a slow one that reads held the agent without a limit (T-349). Rejected: closing the phone's link when its queue is full - on a slow line the replay alone starts the next cut, the loop S87 removed for the PC. No version bump: the event goes to phones only, and their version equals the daemon's (D13) |

## 4. Rights of a phone

### 4.1 The admission

An accepted phone gets an admission: phone ID, a number that is never used twice, and a revoked mark. It travels with the connection's origin into the frame handler and the command bus (`Caller::Phone`), so no entrance can take a phone for the person at the PC.

1. The link is entered under its phone ID **first**, then the gate is asked again, then the connection is greeted. A removal at any point in between hits the link or the second question.
2. The mark is set by: Remove · access off · the endpoint going down or restarting · the server stopping. It is set in memory before the link is cut and before the file is written.
3. It is read before each queued frame, at the top of the frame handler, and in the command runner right before the body starts, also on the detached and the blocking paths. **A body that has started finishes; nothing starts after the mark** (a launch that still prepares counts as started: it is in the agent list and can be stopped). A revoked connection drops its queue instead of draining it.
4. Adding the same phone again gives a new number; an old link cannot come back to life through it.
5. **An admission stays in the book until its last queued, detached or waiting body has ended, also when the link is long gone.** Otherwise a phone that sends a full queue and hangs up could not be stopped.
6. If the file cannot be written, the phone stays cut for this run, and the page says that it will be back after a restart - as for a PC today.

### 4.2 The table

One table in the daemon, asked at the three entrances (raw frames · daemon-owned command names · names owned by another shell). It classifies **every** frame variant and **every** declared command by its full name; an unclassified one is refused, and a test fails until it is classified (families below are shorthand of this document only; `agent.spawnInto`, for one, belongs to the PC's shell and is refused).

| Class | What |
|---|---|
| Allowed | subscribe, unsubscribe, input, spawn, kill, interrupt, launches, lists, usage interest, `ListCommands` · command families `agent.*`, `library.*` (with `emptyTrash`, a person's command), `preset.*`, `usage.*`, `harness.*`, `runtime.*`, `host.folders`, `phone.list`, `peer.list` (without questions), `peer.edit`, `peer.remove`, `peer.redial`, `peer.ignore` |
| Answered, no effect | `RegisterCommands`, `UpdateCommands`, `SetUiLanguage`, `Resize` · `PeerSubscribe` works but does not count for questions |
| Refused: the PC keeps running | `StopDaemon` |
| Refused: registering is for the person at the PC | `phone.add`, `phone.setAccess`, `phone.rename`, `phone.remove`, `phone.ignore` |
| Refused: approving another PC | `peer.add`, `peer.approve`, `peer.deny` |
| Refused: cuts the phone off, or opens the PC (**our addition, shown to the user in the report**) | `peer.setNetwork`, `peer.regenerateKey` |
| Refused: belongs to the PC app or to all clients | `CommandOutcome`, `SetEnvelopeFormat`, `AcquireInput`, `ReleaseInput`, names owned by another shell |

A refused request gets an `UNSUPPORTED` command error with its request id (the code the bus uses for "not from here" today); a raw frame gets an `Error` with its id where it has one. The page knows from its own copy of the table what to hide, and shows "This can only be done on the PC." for the rest.

- **The table binds what comes over the phone's link. It does not bind programs a phone starts:** a registered phone equals the PC account, as the app does (ADR-0395 d1). That is what the user approved, and why registering stays on the PC and removing cuts at once.
- **New commands of the PC side:** `phone.list` (agents may read), `phone.remove` and switching access off (agents may), `phone.add`, `phone.rename`, `phone.ignore` and switching access on (a person only; a name is what the person goes by when a phone is lost, so an agent must not swap two). The remove question shows the ID beside the name. An agent asking for those is refused, not turned into a question: exception to ADR-0307. On the page they follow ADR-0394 d3: person only, not in the help, not in the shell's table.
- Two people typing into one terminal at once interleave, as two PC windows do today (ADR-0179 leaves it open).

## 5. Phone side (`src-tauri/src/mobile/link/`)

- Endpoint: made at start and made anew when the phone's methods or key change; accepts nothing. The JVM context for iroh's DNS is installed before it (ADR-0292: a caught panic inside iroh would otherwise meet our panic hook). mDNS needs the multicast permission and lock; held only while a search runs.
- Endpoint source: the stored PC, or "no PC added". Dialer: iroh, protocol `engram/shell/1`, dial limit 20 s as the peer link. No account check (TLS proved the key), a process identity of zero, a sink that does nothing.
- Commands of the phone's page (invokes, phone only): read and change the stored PC, own ID, connection methods. They work with no PC connected.
- **Another PC is another connection.** Changing the ID or address, or removing the PC, ends the present link first: waiting requests fail with "not connected", subscriptions and the page's copies of agents, output, library and settings of that PC are dropped (the "agents loaded" and "profiles loaded" marks as well, or slots say "No target" while the new PC still connects), then the new one is dialed. **Tabs belong to the phone and stay when the PC changes**: a slot whose agent the present PC does not have shows what a slot of a missing agent shows on the PC today, nothing empties it, and going back to the first PC fills it again. Rejected: a set of tabs per PC - the state file and its writer would have to be swapped while the app runs, for a case stage 4 designs anew (several PCs on one screen). A short loss of the same PC keeps what is on the screen.
- Output is replayed in full after a reconnect, as on the PC (ADR-0046) and as approved. On a slow line that can fill the daemon's queue for the connection (4608 frames) and start over (map 1.4, inferred): measured in the end-to-end test with a throttled line; if it happens the queue limit for a phone is counted in bytes instead of frames. Resuming is part of data saving in stage 4.

### 5.1 What the phone does after each answer

| Answer | State shown | Tries again | Ends it |
|---|---|---|---|
| not reachable, link lost, going away | connecting / reconnecting / could not connect | as today: 0.5 s doubling to 10 s, without end while the app is in front | - |
| not added, never connected to this PC | "Waiting for the PC to add this phone", with: turn on "Allow phones to connect" there, then press Add next to this ID (while access is off the PC shows no row, and the phone cannot know) | every 4 s for 10 min, then every 60 s, while in front | [Cancel] removes the stored PC |
| not added, was connected before (the mark goes when the phone makes a new key) | "This phone was removed on the PC" | no | [Ask again] starts the waiting row |
| access off | "Phone access is turned off on the PC" | every 60 s while in front | - |
| version | the side to update | no | coming back to the front tries once |

Coming back to the front, or a network change, tries at once in every row but "removed". When phone access is off and PC linking is off as well, the endpoint is down and the phone can only say "could not connect": accepted.

## 6. Folder listing

`host.folders { path? } → { path, display, parent?, entries: [{ name, path, hidden }], truncated, unspellable }` in the daemon: no path = home folder first, then the drives; one level; folders only; at most 1000 entries; 5 s limit for a dead network share; unreadable folders are listed and fail when opened. Paths are spelled by the PC, the phone never joins them; a path past the 1000 is typed. One listing at a time per connection: a newer one gives the older one up; while a read of that drive or share is stuck past its 5 s, the answer is "still waiting" at once, so tries do not pile up; the same answer comes when no place for a read came free within 5 s (2 reads per drive, 1 of them per caller, 16 in all). `unspellable` counts names that are not valid Unicode and are left out. `hidden` is decided by the daemon: a leading dot, or the hidden attribute on Windows. Agents may call it. (1000: unverified; 5 s: the library's own limit for a folder.)

## 7. What the user sees

Wording and Korean = MC 21.

- **PC, Settings › PC connection** (order after S79: switch · asking · this PC · other PCs · nearby · methods): the "Coming soon" row becomes the group "Phones": switch, "Phones asking to connect" (only while there are any), the list with name, "Connected" or "Last connected: …", ⋮ Rename, Remove (asks once).
- **Phone, Settings › PC connection:** "PC" with [Add PC] (ID, optional address, as the PC's dialog) or the PC in use with its state and ⋮ (Edit, Remove, Copy ID) · "This phone" (its ID with Copy) · connection methods (same network, relay server) with the PC page's rows.
- **Where the PC's page shows the daemon's peer state** (other PCs), the phone shows the same list read from the PC, below its own part, titled "Other PCs of {PC}".
- **States** in the notice band: none set → "No PC added yet" [Add PC] in the empty screen · connecting · hidden for 800 ms, then "Reconnecting…" · after 3 failed tries "Could not connect to {PC}…" [Try again] · "No internet connection" when Android reports none · "Waiting for the PC to add this phone" with this phone's ID [Cancel] · "This phone was removed on the PC" [Ask again] · "Phone access is turned off on the PC" · version texts naming the side.
- What was loaded stays readable while the link is down; sending is refused with the state's words, as on the PC.
- **A write or a start that fails** (key, list, settings, endpoint) is told where the person is waiting, in the row they used; a command gets the same reason in its answer and the log has it; what fails unattended stays as a state of the page (failure-reporting rules a - e).
- **LLM path:** the PC's side is on the bus and in `engram.exe` (`phone.*`); the phone's own page has `__engramCmd` entries for its settings.

## 8. Pieces

| Piece | Contents | Can start |
|---|---|---|
| L2a | daemon: origin, admission mark in the frame handler and the command runner, rights table, names and answers, language, resize and the size notice, `host.folders` | at once. One arm is shared with S79: `PeerSubscribe` in `connection_core.rs` / `messages.rs` |
| L4a | shell driver over the in-memory network: rule per refusal code (the handshake waits for the close code and does not turn an early `Error` into its own refusal), return to the front, replacing the PC | after stage 1 and the piece of stage 2 that brings "no PC" |
| L1 | transport: protocol list that can change while the endpoint runs, limits per protocol, protocol on the link, refusal codes end to end (today every code but one reads as "could not connect" and is retried by the transport, and a refusal cannot carry a number), network-change call, Android context | after S79's daemon piece (`iroh.rs`) |
| L3 | daemon: the three questions of D6, phone list, commands, gate, hand-over, cut on removal, questions about the list, approval route, `peer.list` without questions for a phone, `engram.exe phone …` | after S79's daemon pieces (`link/peer/*`, `peer_state.rs`) |
| L4b | shell: `mobile/link/` with key, store, endpoint, dialer | after L1 and stage 2 |
| L5 | page: both settings sides, states, folder picker, terminal at a foreign size, refused starts (the launch-block reasons) as a dialog in main | after S79 is in master |

## 9. Test plan

- Transport: two protocols on one endpoint, wrong protocol refused, limits per protocol, gate sees the protocol, each refusal code arrives.
- Doors: an empty token on the local WS is refused; a link without socket ends does not pass the local account check; a phone link before the port is bound and after the stop began.
- Daemon, in one process over loopback (as the peer link's suite): not listed → refused and a row → Add → next try connects · access off: listed gets the reason, unlisted no row · **remove, access off and endpoint restart: a queue full of starts runs none of them after the mark, on the lane, detached and blocking paths; a removal between gate, entry and greeting; add again while the old link still closes; a full queue, then the phone hangs up, then Remove** · PCs off with phones on: PC links close, no dialing, no rows, the other PC shows "disconnected", true question texts · first switch-on of a fresh PC · both list questions show every phone · PC key on the shell protocol and phone key on the peer protocol refused · every row of section 4 refused with its request id, every unclassified frame refused · agent command `tab.create` still reaches the PC app with a phone connected, and after it left · question goes to the OS dialog when only a phone is connected · a phone's resize changes nothing · the PC resizes a terminal the phone shows: the phone's screen has the same content as the PC's afterwards; no library read on the PC app.
- Shell driver over the in-memory network: each row of 5.1, return after short and long absence, changing from PC A to PC B with requests under way, and back: the slots of A fill again.
- End to end: emulator against a real daemon with its own data folder on this PC, by ID and address; agents, chat, terminal, library, approval while only the phone is connected; airplane mode on and off; relay with both ends on the relay only; a throttled line with a full replay and a busy agent.
- Real phone, mobile network, home and company PC: rows in `docs/unverified-tests.md`.

## 10. Risks

- iroh's public relays are for development and hobby use and limited our two-PC test three times (T-303).
- LAN discovery on Android phones varies by maker; the address field is the way around it.
- A typed ID of 64 characters is a chore on a phone: it is pasted, and shown in groups; QR is stage 4.
- The largest frame and a replay over a relay are unmeasured; both are measured in the end-to-end test.

## Reference

`docs/architecture.md` (processes, crates, main flows "Phone", invariants: origin and rights) · `docs/conventions/llm-command-conventions.md` (exception list) · head comments of `link/client/`, `mobile/link/`.

## Review record

Passed 2026-12-27 · deep (Claude lead + Codex on the first draft, one-sided findings checked by a third reviewer; later rounds Claude) · PASS · reviewed version = the commit that adds this line.
