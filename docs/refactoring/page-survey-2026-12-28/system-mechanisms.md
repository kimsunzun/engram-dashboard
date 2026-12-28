# System-level common mechanisms: page, shell, daemon

Checkout: I:/engram-qa/page-survey, 6b576e2ba (confirmed with git rev-parse). Read only. "Measured" = counted by script or grep; "read" = opened in the code; "inferred" = conclusion. Nothing was built or run.

## 1. Verdict

The base layers are good: file rules, shell settings, the command error type, "do not ask again", the PC/phone split and reconnect each exist once. The gaps sit one level up. (a) An error loses its code on two of the three ways to the page. (b) There is no single entry for telling the user something. (c) Every new daemon push is wired by hand through about ten places. These three are what notifications, the background-work popup (T-254) and T-228 need next.

## 2. Findings

### F1. An error loses its code on the way to the page (T-228)
Where:
- Good road: bus commands. command/src/error.rs CommandError {code, message, retry, args}; page BusCommandError (src/api/agentClient.ts:238).
- Road 2, raw frames: protocol messages.rs:847 AgentEvent::Error {request_id, message, launch_blocked, created_agent_id} has no code field. connection_core/replies.rs store_error_text and activation.rs build a CommandError and call .to_string(). protocolClient.ts:749-762 makes a plain Error; src-tauri/src/commands/agent.rs forward_to_daemon returns bare text unless a block or a created id is present.
- Road 3, shell invokes: about 71 of 111 #[tauri::command] functions answer Result<_, String> (script; the phone's twins are included). The shell has the typed errors and already maps them to codes for the LLM: settings_verbs.rs:125 settings_error, window_verbs.rs:87 and :140, docking.rs:103 and :116, library_verbs.rs:14, spawn_verb.rs:155. The person's path drops them: commands/settings.rs:93 off_the_runtime does e.to_string().
Evidence:
- The page sends 15 kinds of raw frame that wait for an answer (kill, delete, rename, move, start, create, interrupt, queued input, ...).
- The same refusal differs by road. Rename with no free name: bus = CONFLICT (roster_edits.rs verb_rename), frame = text without a code (profiles.rs:265). Move refused: bus tells NOT_FOUND from CONFLICT, frame = "reparent rejected (missing/self-parent/cycle/2-level)" (profiles.rs:297-303).
- The page therefore matches sentences: tauriTransport.ts:35-52 (two shell texts, "a declared text contract" pinned by a test); agentCommands.ts:155 INPUT_LOCKED_REFUSAL; agentCommands.ts:172 a regular expression whose own comment says no link of this source tree sends that text. AgentList.tsx:158 causeOf strips prefixes from texts.
- command_bus.rs:256 names the cause itself: "Error has no typed field".
Cost today: an agent-tree or settings failure cannot be worded in Korean without matching English. Rewording a shell sentence can turn "may still finish" into "failed".
How far from T-228: codes and args exist on the bus. Library, presets, PC link, launch blocks and host.folders are worded from them on the page. Raw frames and most shell invokes are not started.
Smallest first step: optional code and args on AgentEvent::Error, filled where a CommandError already exists, passed through CommandFailure::Daemon (protocol_state.rs:179) and forward_to_daemon, read by protocolClient. The message stays as it is. Precedent for an additive optional field: launch_blocked, created_agent_id.
Then: (2) profiles.rs outcomes get a code and a reason; (3) shell invokes return CommandError through the mappers that exist, settings_set first; (4) the two shell texts become OUTCOME_UNKNOWN / TIMEOUT.
Alternative for (2): the page calls agent.rename / agent.move on the bus instead of the raw frame. Not traced for every frame; the bus takes a name or id token and answers differently.
Trap: messages that carry a code already start with "CODE: ", and AgentList prints String(e). A new error class must keep that text until the wording step, or the line shows the code twice.
Gain: one wording place per screen, no sentence matching. Size: step 1 S to M, the whole M to L in slices.
Risk / tests: connection_core/tests.rs (about line 3593 guards that the code does not vanish), protocol messages.rs round-trip tests, tauriTransport.test.ts, agentCommands tests, stale bindings.
Kind: steps 1, 3 and 4 internal if texts are kept; new sentences are visible and wait for the rework.
Decision: none for step 1 (T-228 decided 2026-12-25). The ADR replacing the "English cause" part of ADR-0519 is still to be written.
Holds whatever the look becomes: yes.

### F2. Two spellings for "why" inside a refusal
Where: args = {code, args, line} with kebab-case words: library, presets, agent.setWorkspace (library_commands/refusals.rs coded_error). args = {reason, ...} with snake_case words: PC link (link/peer/commands.rs:1024 reason, vocabulary on refused()), host_folders.rs:687 refused. args = {reason} with kebab-case words: shell graph (src-tauri/src/commands/reference_graph.rs:111 open_refusal, "no-empty-slot").
Evidence: src/lib/refusalCode.ts reasonCode reads args.code only, so for a PC-link or folder refusal it answers the bare CONFLICT. Those screens read it themselves (peerUi.tsx:275 reasonOf, hostFolders.ts:37 folderRefusal with its own list, referenceGraphCommands.ts:138, 295, 297). In workspace-locked, "reason" sits inside args.args and means something else (WorkspaceField.tsx:63).
Cost: a new command picks one by copying a neighbour; the shared reader is silently wrong for the other family.
Change: write the rule in docs/conventions/llm-command-conventions.md (proposal: {code, args}, the shape of launch rows and library refusals) and give the command crate one builder. New commands use it. Let reasonCode read both. Do not rename the PC-link words now: args is an LLM-facing contract and the page and daemon would have to change together.
Size S. Risk low: refusalCode and peerUi tests. Internal. Decision: main session. Do it with F1 step 1, before new reasons are added there.

### F3. No single entry for telling the user something
Where:
- Rule for failures: docs/conventions/failure-reporting-conventions.md decides by who started the action. Clear and used.
- Drawing is shared: NoticeBand, NoticeOverlay; corner = BottomRightColumn registerColumnItem; dialogs = Dialog / ConfirmDialog.
- The state behind the bands is written per source: src/lib/createFailures.ts, src/keymap/keyFailures.ts, src/device/tabMoveFailure.ts (each its own module variable, listener set, subscribe, read, dismiss), each with its own component listed by hand in NoticeOverlay.tsx. Two of the three clear functions are listed in store/daemonReplaced.ts; the tab-move band is not (reasonable: tabs are the phone's own).
- A row line in AgentList, a notice line in LibraryListPane, and native boxes in the shell (refusal.rs:40, tray/actions.rs:416, tray/notices.rs:105, tray/quit.rs:182, windows/ui_host.rs:499).
- OS notification: none (no notification plugin in src-tauri/Cargo.toml, no use in src-tauri/src or crates).
Evidence: a fourth failure source needs a store of about 40 lines, a component, a line in NoticeOverlay and perhaps one in daemonReplaced. eventBus.ts onRestoreResult only writes to the console: a failed restore has no entry to hand itself to.
Cost: each feature chooses the place itself; nothing can answer "what is being told now" for the LLM or for an OS notification.
Change, two parts:
 a. Now, internal: one page store of band entries {id, severity, words(): string, onDismiss?, dropWithDaemon} and one list component; the three stores become calls of it. Keep apart the bands that mirror a state (connection, state file, keybindings file): they are not events. The unlike behaviour stays with the callers: createFailures watches for the agent to appear, keyFailures replaces by key and command, tabMoveFailure keeps only the last one.
 b. With the notification feature: a small shared event type (what happened, about whom, how urgent, where a press leads) decided by shared code, shown per device (S75 README, Notifications). Do not design it before the user has said which events count.
Gain: one place to change how failures look or where they go. Size: a = S, b = part of the feature.
Risk / tests: tests of the three notice components; accessible role and severity must not change.
Kind: a internal; b behaviour. Decision for b: which events notify, and when (window hidden, other tab).
Holds whatever the look becomes: a yes.

### F4. One new daemon push = about ten hand edits, and a missed one is silent
Where, for RuntimeChanged / PeerAgentsUpdated: protocol messages.rs; daemon port (connection_core/fanout.rs, peer_state.rs); shell protocol_state.rs event_reply_request_id; link/route.rs emit_broadcast or connection.rs:1863; the DaemonEvents trait, TauriEmitter, NoDaemonEvents and the recording fake (events.rs); an optional shell cache plus an invoke (peer_cache.rs, commands/peer_state.rs); page tauriTransport.ts listen, protocolClient.ts (callback set, route branch, onX), agentClient.ts interface, eventBus.ts, a store, daemonReplaced.ts.
Evidence: PeerAgents is named in 21 production files (grep, bindings left out). route.rs:1087: "a new broadcast without an arm above is dropped here with no error", then "_ => {}". protocolClient.ts has 12 callback sets of the same three-line subscribe shape for the same purpose. The shell turns one enum into 13 event names and the page turns them back into the enum's shape (tauriTransport.ts:320 rebuilds {RuntimeChanged: ...}).
Cost: work in every feature that shows live daemon state; a forgotten shell arm means a screen that is quietly stale.
Change, small first:
 1. Replace "_ => {}" by the named variants, so a new broadcast does not compile until it is placed. The file phone/rights.rs does exactly this on purpose.
 2. When T-254 or notifications add the next push, add one generic road: the shell emits ("daemon-event", {event, socket_epoch}) for pushes it does not itself interpret; the page has one typed subscribe(kind, callback). Do not move the old ones just for this.
Limits: agent list, profile list, usage and peer state are also read by the shell (tab names, interest, caches), so they keep their arms. The doc of DaemonEvents forbids widening the port beyond "a 1:1 relay of one daemon broadcast"; the generic road is that relay once, but the doc must be changed with it.
Gain: step 1 = no silent loss. Step 2 = about five places fewer per push (inferred).
Size: step 1 S, step 2 M. Risk / tests: route.rs tests, tauriTransport.test.ts, eventBus.test.ts; output frames are not touched.
Internal. No user decision. Holds always.

### F5. The versioned save is written out six times
Where: cap check, load, write_policy, copy aside, write_atomic: agent persistence/mod.rs:441 save; asset-library config.rs write_judged; defaults.rs (digest record, about line 306); daemon link/peer/addrs.rs write; link/peer/trusted.rs write_list; src-tauri/src/mobile/link/store.rs write.
Evidence: the bodies of addrs.rs, trusted.rs and mobile store.rs are the same sequence; only the error type differs.
Not duplicates, for a reason: settings/store.rs (merges keys into what is on disk), keybindings (byte check before every rename, staged recovery copy), state/boot.rs and saver.rs (go on when the copy aside fails, D8), identity.rs (once, else an id for this run), preset_drafts/disk.rs (file per draft, digest name).
Cost: each new file (phone settings, daemon settings, notification marks) copies about 20 lines in which order matters. Leaving out write_policy overwrites a newer version's file. pc/tray/notices.rs and mobile/starts.rs already have no version, with small stakes.
Change: base::file::save(path, spec, claim, bytes, hooks) -> Result<Saved {copied_aside}, SaveError {TooLarge, Newer, Unreadable, Io}>; the callers keep their logs and words. The header of file.rs says "the owner drives the order"; amend that line (ADR-0291 context).
Gain: a new file needs a Spec and one call. Size S. Risk low: each owner has tests for newer, corrupt and unreadable files; keep config.rs fail_writes working.
Internal, can be done now. No decision.

### F6. Settings: the shell side is ready, the page row and the daemon side are not
Where settings live today:
| Store | Holds |
|---|---|
| shell settings.json (settings/registry.rs) | theme, language, start on launch, hidden confirmations, chat style |
| shell keybindings.json | shortcuts |
| shell state.json | windows, tabs, library and agent-preset folds |
| shell notices.json, OS autostart | first-hide notice shown, sign-in start |
| daemon agent-profiles.json | also new_agent_preset, a preference (profile.rs:251) |
| daemon signed peers list | also the network settings and the phone switch |
| daemon library.json | mounts |
| phone phone-link.json | the PC, connection methods |
Page: no preference is persisted in the page. localStorage is not used; sessionStorage holds only the first-paint copies of theme and language (themeMemory.ts, langMemory.ts). Good.
Evidence of handwork: registry.rs says "one setting = one line", true in the shell; it has no boolean kind, so daemon.startOnLaunch is the texts "true" / "false" compared by string (settings/mod.rs starts_daemon_on_launch). On the page a row is bespoke: GeneralTab.tsx:29-52 and AgentsTab.tsx:24-48 each write their own get, subscribe and filter by key. Setting daemon.startOnLaunch has no row in the settings pages (name search in src finds a comment only; the tray has it).
Cost: every switch of the coming settings (notifications) repeats about 25 lines and invents its own boolean.
Change: (1) useShellSetting(key), returning what useSettingSend gives, plus Kind::Bool in the registry (on disk still "true" / "false", since values are an LLM-facing contract). (2) The daemon: no general file now. When the first daemon preference comes that is neither an agent nor a PC, move registry and store into a crate both use instead of adding a third host. This is T-170, "its own topic".
Size: (1) S, (2) M. Risk low: registry tests, GeneralTab and AgentsTab tests; decide whether kind_name for the old key stays "choice".
(1) internal, can be done now or with the first new switch. (2) needs the T-170 decision: which settings belong to a PC and which to the app.

### F7. "Newest wins" is written per store on the page
Where: settingsClient (number per key), keybindingsClient (whole), libraryViewStore (three streams), agentPresetsCollapse, viewStore (per view, per window), presetDraft, phoneLinkStore, LaunchBlockedPage, usageStore and runtimeStore (socket marker plus revision), restoreClient (order of asking), draftSummary (event count), peerStore (broadcasts, drops, sent, taken), uiSettings (a latch). On the shell side usage_interest.rs keeps its own floor.
Same or different: usageStore.merge and runtimeStore.merge are one rule; the comment in runtimeStore says so. The plain "drop when not above" ones are one line each and do not need a helper. The last four exist because the message carries no number: restore:changed, drafts:changed, peer state, theme.
Cost: the peerStore, restoreClient and draftSummary rules are the hardest to read here, and each guards a race with different code.
Change: (1) one pure function for "marker, then floor", used by usage and runtime. (2) A rule for new messages: every state push and its read answer carry the same rising number (the shell's settings, layout and library view do; so do runtime and usage). Do not retrofit peerStore now.
Size S. Risk low: usageStore and runtimeStore tests. Internal. No decision.

### F8. Asking the user: general in the daemon, PC-link only in the app
Where: daemon ask_user.rs takes any Question, knows nothing of its content, chooses app or OS dialog and paces both. The app side is typed to PC link: AppRoute is implemented by peer_state.rs PeerStateHub; questions travel as PeerStateRequest inside PeerState; ApprovalPopup.tsx reads peerStore; answers go by peer.approve / peer.deny. ACP tool permissions are answered by a policy without asking a person (acp/permission.rs answer policy, 5 s deadline).
Cost: nothing today, since all kinds are PC-link kinds. The next kind, for example an agent's tool permission, cannot use the app route without a new road.
Change: only when a second asker is decided: a questions list of its own with ask.answer, and the popup taking its body per kind. Note the pace of one question per kind a minute and the 5 s ACP deadline: both are wrong for tool permissions, so that feature is a decision first.
Size M to L. Behaviour. Decision: does an agent ever ask the user for permission through Engram?

### F9. Long-running work (T-254): one producer has progress, nothing is shared
Exists: the runtime store reports Queued, Downloading with bytes and total, ..., Failed with a reason (protocol RuntimeSnapshot, RuntimePanels.tsx); harness loading is a state in harness.list; library file work has the 106 s reply wait and no progress. runtime/cancel.rs is internal: no command cancels an install. The corner column is ready and names the popup as its next guest (BottomRightColumn.tsx registerColumnItem).
ADR-0452 is accepted: closing never cancels, no percent, actions are commands that exist. So "with cancel" is not in the decided design.
Change: nothing ahead of its TRD. Build it as the first user of F4 step 2. Derive the first batch from RuntimeSnapshot, not a second progress source.
Size M to L. Visible.

## 3. Looked at and fine

- File rules (base::file: Spec, write_policy, write_atomic, copy_aside): one place, OS hooks passed in. The hook constants per crate are forced by the crate boundary.
- "Do not ask again": one id set, one reset, shared by tray and page; the id list is compared by a test. A new one = an id in two lists plus hideId.
- PC / phone: daemon phone/rights.rs (no wildcard, a test over all declared commands); shell pc/ and mobile/ behind traits, held by pc_boundary.rs; page isPhone() plus pcOnly.ts, compared with the daemon's table by a test; pcOnly on a slot menu item. A new daemon command cannot be forgotten.
- Waiting: DeadlineClass in the command declaration, compile-time checks of the deadline chain; the shell's restated numbers and names are pinned by a test. Page: useDaemonWait and WaitButton (1 s before the spinner, "may still finish" apart from "failed") in 18 files; isNoAnswer is the one judge. Reconnect: the transport crate's policy for shell and daemon links. The page's replay ladder, retryAsync, the download retry and the phone's redial rule serve different needs.
- The many page delays (150 to 500 ms) are interaction timings, not one mechanism. LAUNCH_CUE_DELAY_MS and INDEXING_CUE_DELAY_MS are both 300 ms for the same purpose: not worth an item alone.
- Daemon texts for OS dialogs have their own two-language table, as T-228 asks.

## 4. Order

1. F4 step 1, F5, F2 rule: small, internal, now.
2. F1 step 1, then its slices.
3. F3a and F6 (1) before notifications.
4. F4 step 2 with T-254 or notifications, whichever comes first.
F7 (1) when one of the two stores is touched. F8 and F9 wait for decisions.
All of these hold whatever the look becomes.

## 5. Not looked at / unverified

- Nothing was run. Tests named as guards were found by name or comment, not executed; most were not read.
- The count of 71 of 111 handlers comes from a regular expression over signatures. It counts PC and phone twins separately.
- Whether each raw frame could be replaced by its bus command.
- Messaging kernel errors, plugin-host errors, CLI exit codes and texts, direct WebSocket carrier (wsTransport.ts) beyond its error lines.
- The tray's own state handling and the peer directory's delta protocol were only located.
- LayoutError and the other layout refusals were not read variant by variant.
