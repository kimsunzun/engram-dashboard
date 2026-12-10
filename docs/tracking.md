# Tracking items (Deferred / decisions on hold)

Open items found during code implementation that must be revisited later. Split into three (user decision 2026-10-01) — **Main** (big features · direction · security) · **Bug** (defects already hit first, theoretical paths after) · **Minor feature · cleanup** (small features · tests · CI · infra · docs hygiene). Within the Main and Minor feature · cleanup sections, numbers are in descending order.

An item stays only if someone will act on it (user: 「트레킹이 똥통이야?」). Write only what is needed to act — no history or narration; link the ADR · PR · commit · work folder instead.

**Waiting for trigger = an item to pull out when some event arrives** — write it in the status field as `Waiting for trigger — <event>`; `rg -n -i "waiting for trigger" docs/tracking.md` lists them all (user 2026-10-14 — run this when the user says 「트래킹에서 트리거 대기 꺼내」).

When an item is resolved, remove it from here — if another document or code points at its number, move it to [`tracking-archive.md`](tracking-archive.md) as one line; otherwise delete it (the resolution record is carried by the ADR · commit message · work folder `README.md`).

| ID | Title (short) | Area | Status |
|---|---|---|---|
| T-170 | Unified settings system — UI prefs live in the shell `settings.json` (ADR-0265), PC-link settings in the daemon's signed `peers.<account>.<machine>.json`; no shared base. Also make hard-coded tunables settings, first the peer redial cap (`BACKOFF_CAP` 60 s in `link/peer/runtime.rs`; Syncthing exposes its reconnect interval as an advanced option). The settings slot's per-tab data binding is the seam. Related: T-105 | Main | Not started — its own topic (user 2026-12-07) |
| T-207 | Decision pending (held class, cross-family review 2026-12-08): the PC tab's state can be overwritten by order — a broadcast carrying the pre-open state during `peers.acceptNew` discards the confirmed answer, and a read already in flight can replace the answer's window (`peerStore.ts` acceptNewAnswered / read). Default as built: answers applied only when no broadcast/drop came during the call | Main | Waiting for the user (S37 U4 close) |
| T-206 | Decision pending (held class): the approval popup's answered-dialog lifecycle — a reply from an older dialog can clear a newer answer for the same request id after a remount; a failed reply arriving before the row-removing push shows its refusal only until that push (`ApprovalPopup.tsx`). Default as built: answered held per request id until its reply | Main | Waiting for the user (S37 U4 close; with M3) |
| T-205 | Decision pending (held class): endpoint start vs switch-off — a switch-off can land between the final settings check and the endpoint install; the transport accept driver runs from bind until the install; the start dials and announces from the pre-bind read (`runtime.rs` bring_up). Exposure: brief, listed PCs only, torn down on the next pass. Default as built: re-check after bind only | Main | Waiting for the user (S37 U4 close) |
| T-204 | Decision pending (with the open "reconnect vs the popup" question): the peer-state hub can hand a snapshot built before an OS-dialog handoff to a replacement subscriber, so the popup can show a question the OS dialog already holds (`peer_state.rs` / `ask_user.rs`). Default: no change | Main | Waiting for the user (S37 U4 close) |
| T-203 | Flaky (seen twice by a coder, 2026-12-08, not in QA runs): shell `daemon_client::connection::tests::the_first_band_after_a_failed_launch_start_carries_its_cause` ("not reached within 10 s: the next attempt's gap") | Main | Not started |
| T-202 | Platform test fails alone and in a workspace run but passes in the full platform run: `approval::tests::a_dismissal_before_creation_closes_the_window_once_it_exists` (`approval.rs:765` "raised topmost") — reproduces at 3faffa53 (pre-existing; S37 fix-round QA, 2026-12-08) | Main | Not started |
| T-200 | Flaky under a full workspace run: shell `layout_apply` `dock_tab_onto_the_same_place_logs_that_nothing_changed` saw no log lines (`left: []`) — it listens with a thread-local `tracing::subscriber::with_default`; passed alone and in a `--no-fail-fast` workspace run (S37 U4d QA, 2026-12-08). Baseline not measured (disk full) | Main | Not started |
| T-199 | Decision pending: the PC add dialog offers only [Close], no [Cancel], once the peer link goes down while it waits — `peer.remove --entry` would still work then. Default as built: [Close] only (the PC stays listed) | Main | Waiting for the user (S37 U4b review, 2026-12-08) |
| T-187 | Command palette — search and run every command of the `__engramCmd` registry (the same commands LLMs use); right-click menus keep only items about that slot | Main | Waiting for trigger — right-click menus grow (user 2026-11-27) |
| T-186 | Decision pending: a row cap on another PC's agent directory copy (deltas can grow it without bound from a broken trusted PC) | Main | Waiting for the user (S37 U3b review hold, 2026-11-23) |
| T-183 | Client → remote daemon directly with its own per-device identity (no empty daemon on a viewer PC; also daemon-less PCs, mobile, web); local stays WS. Precedents: herdr thin client, Docker CLI, VS Code Remote, orca per-device token registry with scopes | Main | Not started — its own topic (user 2026-11-26) |
| T-182 | Tray launcher process — controls daemon and client separately; taskbar flash for approvals (merges T-81 · T-15) | Main | Not started — its own topic after S37 (user 2026-11-23) |
| T-181 | Opt-in to run on a drive without file permissions (FAT / exFAT) | Main | Waiting for trigger — a user who needs it (user 2026-11-21) |
| T-180 | CI: a Linux compile-check job for the core crates (overlaps T-140's deferred CI gate) | Main | Not started — separate topic (user 2026-11-20) |
| T-179 | Agent-id duplicates when a data folder is copied to another PC | Main | Not started — after S37 (S37 review 2026-11-20) |
| T-178 | Mail attachments (images / files) for local and remote mail | Main | Not started — after S37 (user 2026-11-20) |
| T-177 | Agent mail loop detection (two agents replying to each other without end), local and remote | Main | Not started — after S37 (user 2026-11-20) |
| T-176 | Remote outbox — keep undelivered remote mail and resend on reconnect (also turns over-limit refusals into delays) | Main | Must do, next unit after S37 (user 2026-11-20) |
| T-175 | macOS support — platform unix code landed in S42 (T-140); left: real-Mac launch, signing · notarization | Main | Not started — tracking only (user 2026-11-20) |
| T-174 | Linux support (needed for local LLM) — desktop: app + daemon; server: daemon only (daemon start without the app, human CLI credential, headless approval) | Main | Not started — tracking only (user 2026-11-20) |
| T-173 | Cross-PC fan-out address `name@*` (send to every trusted PC's agent of that name) | Main | Deferred after S37 (Claude, user left the timing to Claude 2026-11-20) |
| T-172 | Slots as plugins — the daemon does all behaviour, client slots only refine and present | Main | Not started — revisit with the UI structure work (user 2026-11-19) |
| T-171 | Agent input layer — urgent vs deferred system inputs (deferred ones ride the next input, no extra turn) | Main | Not started — separate topic (user 2026-11-19) |
| T-190 | Heavy local test runs from several sessions on one PC collide — a machine-wide wait for full regressions | Minor feature · cleanup | Idea — not designed (user 2026-12-08: later) |
| T-189 | Dev apps from several worktrees cannot run at the same time — one dev identifier and one vite port | Minor feature · cleanup | Idea — not designed (user 2026-12-08) |
| T-144 | Agent list row glyph `aria-label` reads the raw status (`Running` / `Reserved`) in Korean mode — intended? | Minor feature · cleanup | Question (user) · found 2026-11-30 by the S44 coder |
| T-143 | The live codex/claude test lanes write their sessions into the user's real `~/.codex` / `~/.claude` | Minor feature · cleanup | Idea — run them with an isolated `CODEX_HOME` / config dir |
| T-148 | Frontend module split | Main | Decision pending (user) — whether and how far; do not start from another session |
| T-147 | Display policy scattered across surfaces (scrollbar · font · color · cursor) | Main | Waiting for trigger — the frontend refactor (T-148) |
| T-146 | Command surface — commands do not declare their owner (webview share by subtraction) | Main | Waiting for trigger — the agent-tree work |
| T-141 | S41 Reference Graph — open follow-ups (dragging, default-edge style, layout tuning, review holds, QA observations) | Main | Decision pending (user — talk later) |
| T-140 | S42 unix port — platform code and test fixtures landed; left: real-machine launches, CI gate later, three held test/design choices | Main | Decision pending (user) — the held items; gate later (user 2026-12-02) |
| T-139 | asset-library in-flight folder calls: remove the entry before filling the answer, so a new ask never reuses a finished call | Bug | Idea — reviewers split; tests use SettledSpawn meanwhile |
| T-137 | S25 step 22 P4 — a lone `hooks.json` delete now asks; a `SKILL.md` arriving in a referenced hook folder asks nothing | Main | Decision pending (user) — current: delete asks, arrival does not |
| T-134 | Agent backends as external modules others can add | Main | Idea — waiting for trigger (after S25) |
| T-133 | S25 step 10b — a writing library command repeated after the CLI's long wait ran out can overlap the first (extra staging) | Main | Recorded — the help tells agents not to repeat |
| T-132 | S25 step 9b U5 review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched |
| T-130 | S25 step 9b U4b review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched |
| T-129 | S25 step 9b U4a review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched |
| T-126 | S25 step 9b U3 review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched |
| T-121 | Step-21 U4a / U4b review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched |
| T-120 | T-112 review recommendations left unfixed (rare cases) | Main | Recorded — revisit when the code is touched (user 2026-11-20: minor items need not be shown) |
| T-105 | Launch folder wait as an advanced setting (once file-based settings loading exists) | Main | Deferred by the user (2026-11-11 — ADR-0360 decision 6) |
| T-110 | Launch waiting cue — ADR-0181 decision 5 never built; launch waits grow to 88 s in S25 step 8 | Main | Deferred by the user to the UI work (2026-11-15) |
| T-109 | The S25 library screen as a plugin-shaped extension (public surfaces only); a plugin system later | Main | Waiting for trigger — S25 client stage (steps 11–13 TRD) |
| T-104 | Library file watcher — show files changed outside Engram without a refresh | Main | Deferred by the user (2026-11-11) — target = UI step 13 or later |
| T-86 | Tray 「데몬 켜기」 reconnects but slots keep the daemon-down icon | Main | Deferred to the tray work (T-182) |
| T-85 | A new window starts a daemon the user stopped (boot start in every window) | Main | Closed by S53 (ADR-0442 — windows only attach; U3 `162db1b1`) |
| T-84 | Update system — replace a version-mismatched daemon | Main | Not started — deferred by the user (ADR-0356) |
| T-77 | LLM control — remaining gaps | Main | Waiting for trigger — close each gap when its feature is touched |
| T-75 | Criterion for separating the shell · webview inner structure (hexagonal, etc.) | Main | To do — after the preset topic (S25) |
| T-74 | A fixed identity per library file (relink candidates) | Main | Later thought — after using S25 |
| T-73 | Library export · import that bundles along dependencies | Main | Deferred beyond S25 — S25 leaves the place to fit it |
| T-72 | Favorites · collections + move log | Main | Deferred beyond S25 — implement after using it |
| T-65 | Slot docking LLM commands (`tab.dock` · `layout.get`) | Main | Implemented (S28) · left = seven TRD §11 user confirmations · GUI measurement · follow-ups |
| T-49 | Slot-side activation of a stopped agent · full resume | Main | Decision pending (user) — still unbuilt |
| T-47 | Crate boundary refactoring | Main | Stages 0–3 landed · next = stage 4 (inner cleanup) |
| T-44 | In-chat approval (codex) | Main | Deferred — next task |
| T-42 | Shortcut key system | Main | Deferred |
| T-36 | Shared handling of re-input before echo | Main | Follow-up topic |
| T-14 | Data storage/memory | Main | Research done · deferred |
| T-13 | Message system full mailbox | Main | MVP landed · full version deferred |
| T-12 | JSON live status display | Main | Deferred — waiting for an option decision |
| T-11 | Per-child permission scope (R7) | Main | Deferred — remote stage |
| T-9 | claude process pooling | Main | Deferred |
| T-6 | cwd workspace validation | Main | Deferred — operations stage |
| T-193 | Clicking a tab while chat text is selected makes the selection blink (grey ↔ blue) | Bug | Open — seen by the user 2026-12-09; cause not traced |
| T-192 | A first large delivery to a freshly started pipe agent on a loaded machine can pass the 5 s input flush budget — error while the bytes still go out (retry may deliver twice) | Bug | Suspected, not measured — product decision if it matters (found by the S57 T-188 diagnosis) |
| T-191 | A refused resume of terminal-mode claude is reported as success if claude takes over 3 s to exit | Bug | Measured idle: exits in 1.6–2.2 s (inside 3 s); under heavy load not measured — margin 0.8–1.4 s |
| T-188 | Tests that time out or misread under local load (S55 · S57 QA) | Bug | Seven tests fixed (S57); open: three QA binding questions (user) |
| T-169 | Flaky shell test `daemon_client::connection::tests::the_first_band_after_a_failed_launch_start_carries_its_cause` under workspace load (S55 QA) | Bug | Fixed in the harness (2026-12-06, reviewed, QA PASS) — the clock advance raced the retry gap's sleep |
| T-168 | S55 tray follow-ups — open holds (sign-in edge cases, roaming profiles, notice form) | Main | S55 merged, checks passed; holds H1–H6, H8–H10 open (defaults applied) — waiting for the user |
| T-160 | S53 tray-only launch — connection band label · U3 review holds | Main | Waiting for the user — S53 merged, checks passed |
| T-167 | S54 flaky tests — holds | Bug | Holds open — two user decisions (late member, member-list rule) |
| T-157 | Flaky Windows test `usage::scratch::tests::drop_retries_a_delete_that_fails_only_briefly` (master CI 2026-12-02) | Bug | Not started · seen once on master CI (attempt 2 green) |
| T-151 | Replay · subscription leftovers — silent head truncation · `resume=false` · mobile sleep mode | Bug | Waiting for trigger — per item |
| T-150 | CI-only replay-order test failure recorded, not fixed (`subscribe_emits_…`) | Bug | Waiting for trigger — recurrence (no local repro) |
| T-149 | Terminal dimension propagation — four send points with their own decisions | Bug | Waiting for trigger — folding the four send points / font settings |
| T-124 | base `write_atomic` opens its temp with `File::create` — a link planted at the temp name is followed and its target truncated | Bug | Not started · pre-existing · found by the S25 step 9b U2a review |
| T-123 | `LibraryService::rewrite_in` does not re-check the file before its write — an outside edit between its read and write is lost | Bug | Not started · pre-existing · found by the S25 step 9b TRD (R11) |
| T-114 | Platform test `escape_reads_up_when_nobody_holds_it` reads the live Esc key state | Bug | Kept as is (user decision) — fails only while Esc is held; rerun it |
| T-113 | Agent tree rename input may remount on every keystroke (suspected, pre-existing) | Bug | Open — not reproduced; found by S35 review |
| T-111 | A stopping daemon releases its instance lock before its launch bodies finish — a successor's boot sweeps can remove an in-progress launch folder | Bug | Open — theoretical path, found in the S25 step 8 review |
| T-78 | In-app codex terminal on codex 0.163.0 — alt-screen · mouse tracking (S21 TRD §6-F) | Bug | Open — user decision on the default |
| T-45 | Duplicate spawn names · codex shown as claude | Bug | Deferred — bundled with the id switch |
| T-39 | Dim failed/rejected usage values | Bug | Deferred — bundled with the usage work |
| T-28 | Freshly spawned recipient does not submit the letter | Bug | Cause identified · not started |
| T-25 | Main window misses the connection banner | Bug | Cause not identified |
| T-41 | Esc does nothing during a hook in the first turn | Bug | Not started · reproduced 3/6 |
| T-20 | Delete during wake-up → revives | Bug | Deferred |
| T-21 | Agent started during shutdown is missed | Bug | Deferred — the gap grows from S25 step 8 |
| T-30 | No `in_flight_targets` backstop | Bug | Registered preventively · follow-up = clear this axis (useless after S29 · amend ADR-0142 first) |
| T-31 | Someone else delivers first → 「대기 중」 reply | Bug | Deferred |
| T-32 | No serialization of registry broadcasts | Bug | Not started · T-16 is a prerequisite |
| T-33 | `agents.json` new kind backward compatibility | Bug | Trigger presumed met · waiting for user judgment · A closes only the new edition's share |
| T-19 | Mail CLI empty response = success | Bug | Deferred |
| T-53 | Spawning — a grandchild that started before being put in the group | Bug | Not started · theoretical path |
| T-54 | Four permanent `taskkill /T` callers | Bug | Not started · pre-existing risk · production caller gone (`TaskKiller` / `daemon_stop` removed in `3592a84d`, S36) — only QA and test callers remain |
| T-55 | Atomic write ignores a folder sync failure and reports 「썼다」 | Porting | Ready to start — trigger fired (S42, `ce32a99b`); the gap is still there |
| T-56 | Five codex terminal real-CLI contract tests fail | Bug | Start-screen wait raised 45 s → 120 s (`a55195b4`, user 2026-11-12); codex lane `backend_contract` 11/11 PASS at 120 s (S25 step 7 P5 QA) — whether to close is open |
| T-57 | Late reap × failed activation → `auto_restore=true` on a dead agent | Bug | Not started · theoretical path · harmless for now because boot auto-restore is OFF |
| T-58 | Menu-originated command · preset change failures are not shown on screen | Bug | Not started · pre-existing (frontend) |
| T-59 | Flake where the Job member list does not become complete within 4 tries because of 「멤버 수 ≠ 명단 수」 | Bug | Not started · pre-existing (platform) · observed once in CI |
| T-83 | Daemon test `ws_e2e case09_slow_consumer_closed_others_unaffected` fails intermittently | Bug | Watch — confirm with a rerun series (S42 `76ffce90` rewrote case09 into paced flood blocks) |
| T-80 | A spewing agent shown in a slot makes the daemon close the connection on a full send queue → reconnect/replay storm | Bug | Not started · pre-existing · left out of 3-3 (replace-only scope, user 2026-11-10) |
| T-94 | A claude that exits right after launch is answered "started" with no failure mark | Bug | Not started · known limit of S25 step 20 (ADR-0348 decision 6) |
| T-95 | A pass-through `--settings` (or instructions / snapshot flag) in claude `extra_args` replaces the one Engram passes | Bug | Not started · pre-existing · found by S25 step 5 review |
| T-96 | No cap on the number of claude `--add-dir` pairs vs the cmd.exe 8191-character line | Bug | Not started · theoretical path · found by S25 step 5 review |
| T-101 | `path_is_cli_safe` does not refuse `!` — a path holding `!` is altered under cmd `DelayedExpansion` | Bug | Not started · pre-existing · theoretical path · found by S25 step 5 review · widened by S25 step 6 (`text_is_cli_safe`, codex cwd guard) |
| T-102 | Codex pass-through `extra_args` are not guarded on the cmd line (odd `"` · cmd metachars) | Bug | Not started · pre-existing · recorded decision (S25 step 6 TRD R10) |
| T-88 | Non-npm codex shims (pnpm · npm ≤ 6 · yarn v1) put `%*` inside `IF ( )` — an unquoted `)` in a `-c` line could break it | Bug | Unverified (from memory) · found by S25 step 6 review |
| T-89 | Codex first-turn delivery is confirmed by the turn window, not by `clientUserMessageId` | Bug | Not started · theoretical path · found by S25 step 6 review |
| T-90 | A mismatched-turnId echo on our thread consumes the codex first-turn report with `false` | Bug | Not started · theoretical path (safe direction) · found by S25 step 6 review |
| T-91 | Codex `thread/resume` deprecation notice — upstream may change resume semantics | Bug | Watch · found by S25 step 6 measurements (TRD R9) |
| T-97 | The daemon's `stopping` latch is per connection — a second `StopDaemon` on another connection does not join | Bug | Not started · pre-existing (master S21) · no harm found · found by the master-merge review |
| T-98 | An in-flight create can outlive the single-instance guard and write the roster after it is released | Bug | Not started · pre-existing · rare ordering · found by the master-merge review |
| T-99 | A spawn during daemon stop leaves an asleep agent with a last-failure mark | Bug | Recorded, not planned (「최소한만 막기」) · pre-existing · found by the master-merge review |
| T-106 | S25 step 7 asset-library — review findings recorded, not fixed (races, edge answers, cost) | Bug | Recorded, not planned (user 2026-11-12 review-fix criterion) · theoretical paths · found by the step-7 code reviews (P5–P9) |
| T-117 | S25 step 9a library edit — review findings recorded, not fixed | Bug | Recorded, not planned · user 2026-11-19 |
| T-159 | Tracking-number collisions with the unmerged `v0.5.0/feat/multi-daemon` branch (T-115 … T-130) | Minor feature · cleanup | Decision pending (user) — number allocation rule; renumber the branch's items on merge |
| T-158 | GitHub Actions Node.js 20 deprecation — bump the pinned `actions/checkout` and `actions/setup-node` | Minor feature · cleanup | Not started |
| T-156 | Observed only — judgment deferred (TERM · vanished app · gate regex name forms · replay focus report …) | Minor feature · cleanup | Observed only |
| T-155 | The QA procedure doc (`qa.md`) is a CI test input — decouple it | Minor feature · cleanup | Waiting for trigger — end of the QA skill work |
| T-154 | Naming · records — `epoch` rename and leftover `epoch` semantic errors · ADR-0058 premise | Minor feature · cleanup | Waiting for trigger — a naming pass |
| T-153 | Gate scope-escape check — a move can take files out of a path-scoped CI gate | Minor feature · cleanup | Decision pending (user) — where the rule goes |
| T-152 | Doc drift — ADR-0175 factual errors · unused `tracing-subscriber` in the daemon manifest | Minor feature · cleanup | Ready to start |
| T-107 | S25 step 7 asset-library — test names that overclaim, placements no test pins, two log lines not reworded | Minor feature · cleanup | Partly done — (5) done by S38 (no Hangul left in `gate.rs`); (1)–(4) remain |
| T-92 | The codex real-terminal cwd guard repeats `& ^ \| < >` instead of using the platform set | Minor feature · cleanup | Not started · found by S25 step 6 review |
| T-93 | The codex live test L5 leaves its temporary folder on every run (os error 32) | Minor feature · cleanup | Not started · found by S25 step 6 QA |
| T-119 | A JSON array argument from Windows PowerShell 5.1 loses its inner quotes (CLI refuses it) | Bug | Not started · pre-existing · found by the step-10a live check |
| T-118 | Improve the agent priming's content (10a only translates it) | Minor feature · cleanup | Decision pending (user) — trigger fired (step 10a frozen `9c47851d`; S25 merged `51c231f8`) |
| T-116 | Drop the CI Hangul check (ADR-0383) once the English habit has settled | Minor feature · cleanup | Decision pending (user) — trigger fired (S25 merged `51c231f8`, 2026-11-26) |
| T-100 | CLAUDE.md 「최소한만 막기」 — add 「그 밖의 막기는 실제로 불편이 생기면 그때 더한다.」 | Minor feature · cleanup | Decision pending (user) — trigger passed (CLAUDE.md revised since, e.g. `0527f0bc` · `cdd8aa09` · `25e10274`; the sentence is still missing) |
| T-71 | Do not point at tracking numbers — just delete when resolved | Minor feature · cleanup | To do — later as an issue |
| T-70 | Criterion for guessing the version ahead of a branch — 0.5.0 side if it is a feature | Minor feature · cleanup | To do — later as an issue |
| T-69 | Step number convention — prefix for miscellany commit titles | Minor feature · cleanup | Partly done · left = the miscellany commit prefix |
| T-68 | Localization — the whole app in another language | Minor feature · cleanup | Partly done — S35 (`36a055da`); left: hardcoded strings, daemon reasons as codes, CLI language policy, shell word table |
| T-61 | Third-party wrapping criterion — check existing code | Minor feature · cleanup | Waiting for trigger — next refactoring round |
| T-60 | Strip the version prefix from branch names (version bundle = tag basis) | Minor feature · cleanup | Waiting for user decision — fix later (2026-10-12) |
| T-51 | Persist slot view mode overrides (formerly P3e) | Minor feature · cleanup | Deferred — when it becomes necessary |
| T-43 | Neutral eventization of claude tool results | Minor feature · cleanup | Deferred |
| T-27 | Shape of the shell logic separation | Minor feature · cleanup | Waiting for user decision |
| T-23 | Human-facing daemon command-line surface | Minor feature · cleanup | Waiting for user decision |
| T-17 | Include GUI measurement in CI | Minor feature · cleanup | Deferred — no scenario |
| T-16 | Frontend exit decision · generation filter | Minor feature · cleanup | Decision pending (user) — circular prerequisite with T-32 |

## Main

### T-186. Row cap on another PC's agent directory copy
- **Status:** waiting for the user (S37 U3b review hold).
- **Case:** a snapshot is bounded by the 4 MiB frame (ADR-0411), but `Copies::delta` keeps adding ids from consecutive deltas, so a broken trusted PC can grow a copy without bound (daemon memory and `peer.list` size). ADR-0391 rejected an entry cap; ADR-0411 already accepts incomplete copies past the frame cap.
- **Options:** cap a copy (extra rows dropped with a warning) / accept the unbounded copy.

### T-183. Client → daemon over iroh for remote and mobile access (local stays WS)
- **Status:** not started — opens with the remote / mobile client stage (user 2026-11-23).
- **Direction:** app ↔ local daemon stays WS. A client reaching a daemon from outside gets iroh as a second carrier behind the transport seam instead of ADR-0029's WSS plan (no certificates or port forwarding; can reuse the peer-link PC trust, ADR-0390 · ADR-0394). The settings 「PC connection」 tab reserves two places for it.
- **Open:** iroh on iOS / Android (not checked); auth and permission scope for a remote client (T-11).
- **Basis:** `docs/research/remote-client-carrier-2026-11-23.md` · ADR-0020 · ADR-0029.

### T-182. Tray launcher — a small tray-only process that starts and controls the daemon and the client separately (merges T-81 · T-15)
- **Status:** not started — its own topic after S37 (user 2026-11-23).
- **Direction (user):** a dedicated tray process comes up at first launch and controls the daemon and the client each on its own; the daemon must not own the tray (it runs with no display). Today the tray lives in the client process (ADR-0026), so restarting the client takes the tray with it. `engram-tray.exe` (S53) is only a launcher that exits.
- **In scope:** taskbar flash for approval questions when the app is connected (user 2026-11-23: direction agreed, not built); a client hidden to the tray has no taskbar button, so the tray icon signals instead. From T-81: how the tray's stop path relates to the shell's single stop path (ADR-0350). From T-15: how many app instances to allow — `tauri-plugin-single-instance` is keyed on the identifier (ADR-0137).
- **Likely joins here when it starts:** T-86.
- **Basis:** `docs/research/tray-process-topology-survey-2026-12-02.md` (a native tray process with an on-demand GUI ships in Windhawk · PowerToys · KDE Connect) · ADR-0026 · ADR-0025 · ADR-0134/0135.

### T-181. Opt-in for drives without file permissions
- **Status:** waiting for trigger — a user who needs to run Engram from a FAT / exFAT drive (user 2026-11-21: refuse for now). Today such a drive is refused before the daemon spawns, with a band message naming NTFS.
- **Shape if needed (designed in S37, dropped):** a shell setting in `settings.json` (refuse by default), passed to the pre-check and as a WMI flag; the daemon picks the mode from a volume query and writes token and control files with the inherited ACL; only if the accept-time account check ships. Precedents: Jupyter `JUPYTER_ALLOW_INSECURE_WRITES`, git `safe.directory`.

### T-180. Linux compile-check job in CI
- **Status:** not started, separate topic (user 2026-11-20). Overlaps T-140's deferred CI gate (the cross-platform probe jobs moving into `ci.yml`, ADR-0397).
- **Why:** every gating CI job runs on `windows-latest`, so Windows-only code outside `platform` is caught only by the manual probe.
- **Shape:** an `ubuntu-latest` job running `cargo check` on the core crates; the Tauri shell later (needs webkit2gtk).

### T-179. Agent-id duplicates on a copied data folder
- **Status:** not started (S37 PRD+TRD review). A copied `agents.json` gives every agent the same id on both PCs; mail between them is refused by the receiver's R8 check with the hint "this agent id also exists on this PC — copied data folder?", and their directory rows are dropped. ADR-0309 says a copied profile must get a new id (not checked).
- **To decide:** detect and re-id copied profiles (keeping sessions resumable) or keep the refusal + hint.

### T-178. Mail attachments
- **Status:** after S37 (user 2026-11-20).
- **Direction talked through:** the body stays text with its 64 KiB cap (`control/ingress.rs` `MAX_BODY_BYTES`); files travel on a separate stream over the same peer connection (`iroh-blobs` — version fit with our iroh unverified), are saved on the receiving PC, and the mail carries the saved path. Local mail has none either. Precedent: Reason Network sends attachments with mail (`daemon/mail.rs`).

### T-177. Agent mail loop detection
- **Status:** after S37 (user 2026-11-20). Per-minute caps do not catch an LLM ping-pong loop (one turn per mail), so per-agent rate limits were dropped from S37.
- **To design:** detect a pair exchanging mail without end over a longer window, local and remote; ground the threshold in measured mail rates.

### T-176. Remote outbox
- **Status:** must do, next unit after S37 (user 2026-11-20). Today no live link → `PEER_OFFLINE` at once (S37 D3).
- **Precedent (read in source):** Reason Network keeps every remote send in a SQLite `outbox` on the sender (`store.rs` `outbox_add` / `outbox_for` / `outbox_done`), flushes it right after the handshake on reconnect (`net.rs`), resends every 30 s, removes an entry on accept or reject, gives up after 7 days.
- **Effects:** "PC off" and "over the receiver's limit" become "kept and sent later"; the receiver needs dedup by mail id; storage (we use JSON files via base `file`) is decided in that unit.

### T-175. macOS support
- **Status:** not started, tracking only (user 2026-11-20). The platform crate has unix implementations since S42 (T-140); the app has never been launched on a Mac.
- **Left:** a GUI check on a real Mac (T-140); macOS backends whose unix version may not fit (window handling → AppKit, key sealing → Keychain); Apple code signing and notarization.
- Shares most of the work with T-174.

### T-174. Linux support
- **Status:** not started, tracking only (user 2026-11-20 — needed for local LLM). Platform unix implementations exist since S42 (T-140); never launched on Linux.
- **Shape (talked through, not decided):** desktop → app + daemon as on Windows; server → daemon only, driven by the CLI and later a remote app.
- **Missing:** starting the daemon on its own on a server (on Windows the app starts it, ADR-0021 — e.g. a systemd user unit); a human CLI credential (T-23), needed for headless approvals. Leading candidate for headless approval: a one-time pairing code printed by the daemon and entered on a GUI PC (orca `orca serve`).
- **Trying it on Windows:** WSL2 + WSLg; WSL2 NAT may block mDNS between WSL and Windows (mirrored networking or a typed address).

### T-173. Cross-PC fan-out address `name@*`
- **Status:** deferred after S37 (timing left to Claude by the user). S37 refuses a bare name found on several PCs, listing `name@pc` candidates.
- **Why explicit:** no precedent fans out implicitly on a name collision (Reason Network `*`, Slack `@channel`, NATS subjects, our `@all` / `@here`).
- **Shape:** a group source over the directory copies (ADR-0104 group seam); `request` opens one contract per recipient; the result names trusted PCs left out because their directory is unknown.

### T-172. Slots as plugins — daemon behaviour, client presentation
- **Status:** not started — revisit with the UI structure work (user 2026-11-19: the daemon does all behaviour, client slots only refine and present; third-party clients / skins later).
- **Missing for real plugins:** a stable, versioned client protocol; per-client authorization (today one token = full authority); loading third-party slots/skins. Related: T-109, T-134.

### T-171. Agent input layer — urgent vs deferred system inputs
- **Status:** separate topic, not started (user 2026-11-19). Today daemon notices are parked and injected at the idle gate (ADR-0104), which wakes an idle agent and costs a turn.
- **Direction (user):** every input has a type; deferred ones are held at the input layer (not in messaging) and prepended to the agent's next input; anything urgent flushes the pile. Concern: deferred items are invisible until flushed.
- **Open:** PTY mode types into a terminal a human may be using — the piggyback may be JSON-only; which notices become deferred.
- **Conventions to start from:** iOS interruption levels; Android channel importance; Claude Code attaches context to the next user turn; Reason Network injects via hooks (PostToolUse `additionalContext`).

### T-189. Dev apps from several worktrees cannot run at the same time
- **Status:** idea (user 2026-12-08). Read from config, not measured: every worktree's debug shell has identifier `com.engram.dashboard.dev` (`src-tauri/tauri.dev.conf.json`, ADR-0137), so single-instance makes a second one exit; `vite.config.ts` pins port 1420 with `strictPort` and `scripts/rebuild-run-debug.bat` reuses a server already on 1420.
- **Direction (not decided):** a per-worktree identifier suffix and vite port in the dev launcher.

### T-193. Clicking a tab while chat text is selected makes the selection blink
- **Status:** open — seen by the user 2026-12-09; cause not traced.
- **Symptom:** in a claude chat view with transcript text selected, each click on the tab flips the selection highlight between inactive (grey) and active (blue). Suspected: the click moves focus away from the chat content and back.

### T-192. A first large delivery to a fresh pipe agent can pass the input flush budget
- **Status:** suspected, not measured (code reading, S57).
- **Case:** `INPUT_FLUSH_BUDGET` (5 s, agent `session.rs`) starts at submit. A message larger than the pipe buffer sent right after a pipe-mode agent starts on a loaded machine may not drain in 5 s: the caller gets an error while the bytes still go out, so a retry could deliver twice. The trade-off comments sit next to the constant.
- **Options when it matters:** measure from when the receiver is ready, or change the budget — a product decision.

### T-191. A refused resume of terminal-mode claude may be reported as success
- **Status:** open — correct on an idle machine, not measured under load.
- **Case:** the resume verdict (`AgentManager::early_activation_verdict`, ADR-0172) fails only on death or a diagnostic within `EARLY_EXIT_WINDOW` (3 s). In PTY mode no diagnostic reaches it (only the pipe stderr reader calls `push_diagnostic`), so only death counts. Measured 2026-12-08 (claude 2.1.330, ConPTY, idle): refusal text at 1.1–1.7 s, exit at 1.6–2.2 s, 6/6 — a margin of 0.8–1.4 s.
- **Next (if load matters):** measure under load; if exit can pass 3 s, use a positive "resume held" signal (e.g. the SessionStart hook) — amends ADR-0172.

### T-188. Tests that fail under local load — QA binding questions left
- **Status:** the seven load-sensitive tests are fixed (S57; the `T-188` comments in code mark the waits). Left: three QA binding questions for the user.
- **Questions:** (1) under the binding's `--target-dir "$QA_TMP/target"` workaround, daemon `tests::the_production_wiring_plugs_the_library_with_the_builtin_priming` fails every time (`find_builtin_dir` walks up from the test exe and never finds the repo) — note it as a known failure under the workaround, or stop the debug app before QA; (2) add `--no-fail-fast` so one failing binary does not hide the rest; (3) `$QA_TMP` on C: reached 62 GB with three target folders and one build died with "no space on device".

### T-168. S55 tray follow-ups — open holds
- **Status:** S55 merged; its user checklist rows passed (S57). Left: holds with defaults applied (TRD `docs/process/S55-tray-followups/trd.md` §12), waiting for the user. H7 and H11 are decided (ADR-0470).
- **H8 — sign-in edge cases (default = accept):** a linked network path can wait inside a probe; two sessions of one user are not serialized; another user in the session can reserve the mutex name; a hard-linked exe elsewhere can be adopted; a failing `Run` delete after the record delete turns a Task-Manager-disabled value on; adoption stores the id before duplicate deletes; a missing `StartupApproved\Run` key during migration writes an enabled value. Alternative = drop cross-install cleanup and adoption.
- **H9 — roaming profiles (default = current):** HKCU `Run` roams; cleanup on another machine deletes a value whose exe exists only on the first. Options: drop step 3, or skip cleanup when the profile roams.
- **H10** — another install's cleanup can delete a moved install's value before it first starts (ADR-0455 decisions 3 and 4). **H3** — a removable drive with no media at start ends as a copy. **H1** — first-hide notice form (native box vs OS notification). **H2** — a failed rebuild after an unload stays terminal. **H4/H5** — old fixed-name values with a dead exe are never cleaned; drive-letter reuse. **H6** — three-button Quit dialog.
- **Failure reporting:** sign-in reconcile failures at start are log-only; failure-reporting rule c asks for a lasting signal — decide with H8.
- **Not fixed 권장 (reviews):** the spare pool logs "the prewarmed window vanished — rebuilding" on every unload although the rebuild is refused; a failed confirm-thread spawn on Quit only logs; after a `destroy()` error leaves the phase in Unloading, main's output Channel and a claimed spare stay registered until Quit; Tauri JS-listener ids keyed by a reused label accumulate per cycle.

### T-160. S53 tray-only launch — open items
- **Status:** S53 merged; GUI and checklist rows passed (S57). Left for the user:
- **Connection band label:** the band says 「다시 연결」 when the daemon is off; convention names a start (Podman Desktop "Run …", SyncTrayzor "Start Syncthing"). The shell cannot tell "daemon off" from "connection lost", so a separate label needs a new status field.
- **U3 code-review holds (default = code as committed):** (1) the driver publishes `Connected` before admission applies the attachment, so a Quit snapshotting `unpublished` in that gap with a missing/malformed `daemon.json` could kill an attached daemon — fix: settle the identity before publishing; (2) a delayed `StartFailed` after a stop-triggered re-add can show the old refusal's cause — fix: ignore start failures older than the re-add; (3) the per-connection identity queue assumes one `Hello` ↔ one routed `LinkUp` — pair by generation or log a mismatch.
- **Not fixed 권장 (U6 review):** a down+up queued before the main thread runs emits `true` twice; the visibility source-scan test misses a `show().is_err()` mutation; the Exit tests pick their expectation by the same platform constant as production.

### T-148. Frontend module split
- **Status:** decision pending — the user owns whether and how far (2026-08-26); other sessions must not start it. T-147 phase 1 waits on it.

### T-147. Display policy scattered across surfaces — scrollbar · font · color · margin · cursor
- **Status:** waiting for trigger — the frontend refactor (T-148; user 2026-08-21).
- **Policy as data:** scrollbar · font · color · margin · scrollback · wrapping are hard-coded per surface (terminal / structured / DOM); hold them as data each renderer applies.
- **Scrollbar — option (B) adopted (user 2026-08-21):** set the xterm scrollbar width to 0 (public option) and draw our own thumb from public xterm APIs; zero space, shown only while scrolling or with the pointer near, draggable. (A) "style each, share the policy" was rejected (two implementations; CSS over xterm breaks on upgrades). Phase 1 = terminal only (also removes the hover-only reveal and the dead `.xterm-viewport::-webkit-scrollbar` block in `index.css`, which two tests assert); phase 2 = app-wide scroll-area seam, reverses ADR-0053 → new ADR. Write phase 1's geometry and drag surface-neutral.
- **Failure reason by clicking the symbol, not row hover** (user 2026-08-23) — settle with ADR-0165's provisional "the log owns the cause" boundary.
- **Terminal cursor as a user setting** (user 2026-09-25) — trigger: terminal settings. One setting = one row of `src-tauri/src/settings/registry.rs` (ADR-0265).

### T-146. Command surface — commands do not declare their owner, so the webview's share is obtained by subtraction
- **Status:** waiting for trigger — the agent-tree work (user 2026-08-26). Partly overtaken by ADR-0270 — re-scope before starting. *Why* = ADR-0176.
- **Open:** no command declares who answers it. `reserved_names` (`src-tauri/src/view_commands.rs`) stays — reason in its doc comment. If an axis is needed, use a field (`category` exists but holds nouns, not owners); an identifier prefix was rejected (ADR-0176). First ask whether the webview copies of `agent.spawn` · `agent.rename` are still needed.

### T-141. S41 Reference Graph — open follow-ups
- **Status:** decision pending (user — "talk later"); the viewer ships with current behaviour.
- **Open (user):** node dragging; default-preset edges drawn thin and dim (main's proposal: keep them dim and add a legend entry "Default preset (auto)"); layout fine-tuning.
- **Held from the U4b review (current behaviour kept):** `select` does not scroll to an off-screen node; keyboard Enter / Space does not count as a touch for "last touched"; error codes are advertised per bridge; `show`'s fit ordering with an active search; an older in-flight fetch can drop a held request; a new backward edge drawn at final border points during the 300 ms move; viewer choice when one tab read fails (reviewers: let the shell's `chosen_graph_slot` choose and drop the TS copy).
- **Unfixed 권장 / QA observations:** a late open / send can be refused as `INTERNAL` while the caller waits; popping out a slot loses last-touched; a self-loop edge is drawn as a forward edge; the minimap covers the unused block; at 640 px Unused / Refresh / Fit sit off-screen; `referenceGraph.show` with no arguments answers `INTERNAL` instead of `INVALID_ARGUMENT`.

### T-140. S42 unix port — make the app run on Linux and macOS
- **Status:** platform unix implementations and unix test fixtures landed (S42); the cross-platform probe is green on ubuntu-latest and macos-latest. Not done: the app has not been launched on either OS (WSL2, a real Mac). CI gate: later (user 2026-12-02) — then move the probe's jobs into `ci.yml` (ADR-0397). Probe = `gh workflow run cross-platform.yml --ref <branch>`; a macOS runner not acquired within 15 min → `gh run rerun <id> --failed`.
- **Decision pending (user), current behaviour kept:** (1) shell discovery skips the data-folder pre-check whenever `ENGRAM_DATA_DIR` is set because WMI does not inherit it — on unix the launch does inherit it, so the skip is wrong there; fixing it needs an OS fact from `platform` (ADR-0266). (2) ws_e2e case09 floods in paced blocks on every OS, so a reader surviving an unpaced flood is no longer exercised on Windows. (3) test fixtures set exec bits with an external `chmod 755` to stay off CI gate 6's `std::os` list; listing the three files there is the alternative.
- **Unfixed review recommendations:** a failed `GroupOwner::terminate` is not retried on drop; Linux `pid_alive` reads a thread id as alive where start time is 0; the SIGCHLD reset in the detached launch has no test; a macOS child exiting within microseconds of spawn may fail its first adopt; a macOS mount enforcing an extended ACL while reporting ACL calls unsupported can expose the token file (ADR-0434 residual); a relative `ENGRAM_DATA_DIR` with auto-launch on unix polls another folder; `AcquireError::Unsupported` is unreachable but public; ws_spawn_by_cwd.rs duplicates ws_e2e's helpers; case45's fake can block on stdin after an unwind; macOS ws_dial dials 127.0.0.1:1; the Windows case45 fake starts PowerShell inside the 10 s handshake budget.
- **Found on the way:** CI gate 4's matcher misses a file whose `cfg_attr` string is longer than about 100–120 characters (rg 14.1.1 + PCRE2); daemon `lib.rs` `start_test_server_inner` says no real CLI starts on that server, but `ws_spawn_by_cwd` starts the real claude where it is installed.
- **Where:** `docs/process/S42-unix-port/` · ADR-0430 · ADR-0434.

### T-137. S25 step 22 P4 — lone hooks.json delete asks; a SKILL.md arriving in a referenced hook folder asks nothing
- **Status:** decision pending (user); committed with the current behaviour (ADR-0424 decision 5).
- **Case 1:** deleting a lone `hooks.json` of a referenced hook folder answers `delete-unconfirmed` with the plan, as a lone `SKILL.md` does (ADR-0339). Options: keep asking (main's recommendation) · let it go without asking.
- **Case 2:** a `SKILL.md` moved or merged into a referenced hook folder turns it into a skill; the hook's references then read not found and nothing asks. Options: ask · keep (main's recommendation — rare).

### T-134. Agent backends as external modules others can add
- **Status:** idea (user 2026-11-24).
- **Today:** per-backend knowledge lives in agent `backend/claude` and `backend/codex` behind ports (ADR-0004, ADR-0334, ADR-0367), but backends are compiled in.
- **Problem (user 2026-11-26):** backend surfaces are not uniform (session id, resume, hook injection, context usage, launch notices), so every live check is written again per backend and mode; Gemini, Grok and API backends are coming. Direction: one backend contract with one shared live scenario every backend runs; user-added backends (DLL or similar) on it.
- **Open:** module form (separate executable + protocol, or loaded plugin), the port contract as a public API, versioning. Related: T-109.

### T-133. S25 step 10b — a repeated writing command can overlap the first after the CLI's wait runs out
- **Status:** recorded — the help tells the agent not to repeat.
- **Case:** on `/control/call` the daemon's own commands run with no delivery seat, reply bound or request-id guard. Under the Launch class the CLI gives up after 94 s with `CONNECT_FAILED` while the command keeps running; a repeated move / copy makes a second staging copy (a temp-named staging may stay).
- **Options:** a request-id seat for the daemon's own writing commands (it must keep the shell-only gate shut: the seat machine's synthetic `ConnId` would make `caller` `Some` at `call_daemon_command`, ADR-0419) · refuse an operation overlapping a running one on the same paths · keep.

### T-132. S25 step 9b U5 review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use. Rules of the unit: ADR-0408, ADR-0409.
- **Items:** (1) the bundle-id form is checked on the address, not on the name on disk — on a case-insensitive volume a crafted address reaches a foreign folder of another spelling (no view produces it; restore the same); (2) restoring an empty-folder fallback row has no test; (3) the read-only junction test makes its link with Windows `attrib` (an OS-specific step in a platform-neutral crate; returns early where the command does not exist); (4) an address through a link answers `not-found` on the record path for a non-root and on the fallback path, where TRD §3.2 says `remaining {path-through-link}`; (5) `judge_in_files`'s message says the record "cannot be read" when it is missing; (6) no per-row log for a remaining row; (7) the view-vs-empty-all test parks the view under the 5 s `IO_LIMIT` (a slow runner could flake).

### T-130. S25 step 9b U4b review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use. Decisions of the unit: ADR-0417.
- **Items:** (1) `stage`'s links-inside branch names any entry existing at the generated temp path as this call's staging (ownership from a stat, not from creation — a temp-name collision could name someone's leftover); (2) the "nothing answers → own folder" fallback also applies under `skip` / none (could refuse instead); (3) no test for the equal-identity branch on volumes without 8.3 names, nor that the hold no longer probes the source; (4) a destination folder removed between the check and the staging answers `not-found` of the item; (5) answer args use the canonical `engram` spelling while `CopyItem.path` keeps the given one; (6) `Copied.trashed` is an `Option`, `Moved.trashed` a `Vec`; (7) in one call an overwrite can trash an earlier item's fresh copy; (8) a copy name follows the client's spelling; (9) a read-only installed built-in gives a read-only copy; (10) a copy into an alias spelling is keyed under the alias until the next scan (moves the same); (11) no test turns red when only the spelling into-itself check of `copy_items` is broken (the disk check also refuses the plain descendant case — QA mutation survived).

### T-129. S25 step 9b U4a review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use. Decisions of the unit: ADR-0416.
- **Items:** (1) every no-follow open queries `FileAttributeTagInfo`; a redirector refusing that query fails every copy from it (query only when the attributes show a reparse point); (2) `detach-refs-invalid` can hide a crossing item's own answer (wider than T-126 (3)); (3) `not_copied` names an entry whose bytes were copied when only its metadata pass failed; (4) a Unix FIFO in the source blocks the copy's open (no `O_NONBLOCK`); (5) `stage` maps a vanished destination folder to `not-found` of the source; (6) the probe fails where the user may remove but not create folders; (7) the staging is not re-listed in the hold, and no folder sync precedes trashing the original; (8) a volume whose file ids change between reads makes every attempt `source-changed`; (9) a mount change during the copy keeps the staging without a client `root_generation` but trashes it with one; (10) a fallback trash row of a staging no longer carries its intended name; (11) no test breaks the destination `.trash` between the copy and the hold for a staged item that is not an overwrite (QA mutation survived at the in-hold re-check's destination half).

### T-126. S25 step 9b U3 review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use. Decisions of the unit: ADR-0415.
- **Items:** (1) no test pins that S's leftover catalog range stays when the empty-only removal of S fails (the next scan restores it anyway); (2) a merge that moved nothing answers done; (3) `detach-refs-invalid` replaces the per-item answers of the whole call; (4) an overwrite's newcomer takes the displaced entry's spelling, and a merge into a different-case folder rewrites D's catalog spelling (cosmetic); (5) 8.3 short names and case-insensitive Unix aliases are not folded (library-wide).

### T-121. Step-21 U4a / U4b review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use (user 2026-11-22: not worth fixing now). Decisions of the units: ADR-0402, ADR-0405, ADR-0407.
- **Items** (TRD `docs/process/S25-preset-library/trd-library-mounts.md`, asset-library):
  - A launch blocked by a needed dead mount also lists later healthy mounts as "not checked" (it stopped before checking them).
  - `unreadable_mounts` re-stats every unusable mount on each relink; `preset_add`'s folders branch stats before its entrance refusal.
  - The read budget is shared across agents in a tree view (U2b design — by intent).
  - A caller with no budget left can start the run's only load-time overlap judgement; every ask answers `not checked`, so mounts are judged on spelling for the whole run (junction overlaps missed until restart). One-line guard: do not start the judgement with zero left. User 2026-11-22: not worth fixing now.
  - Right after start, a row's `why` says "not checked (budget spent)" while the load-time check is still running; an add / relocate whose budget the check ate refuses `library-root-unusable` about the new folder instead of naming the dead mount.
  - No test for a short-budget waiter timing out on the load judgement or for recovery after a panicked judgement (exactly one replacement runner).
  - Every mount stat locks the judgement state mutex to read a flag; an `AtomicBool` / `OnceLock` fast path would avoid it (negligible today).
- **U4b additions:**
  - A held mount's `why` keeps the other mount's old name after that mount is renamed.
  - A file deleted outside Engram is stat'ed once per rename until the next scan.
  - A rename touching a dead share can take longer than the CLI wait; U5 help should say to read `library.status` after a timeout.
  - Two held mounts on one folder can pass the rename-repeat folder check.
- **U5 additions:**
  - `path.rs` `NotUnderRoot` error text still says "library root" (raised by `MountPath::from_disk` — "mount folder" is right).
  - `help.rs` mount-names loop in the new help test repeats the count-pin loop (harmless).
  - Live scenes L4–L6: an assert failing before `kill_and_reap` leaves the child running (same pattern in all three).
  - `codex_l6_…` expects codex's skills list in a rollout developer message (measured on codex-cli 0.163 — research M2); a codex change there fails it for a version reason.
  - With an unreachable share registered, `library.status` / `library.refresh` take about the 5 s stat limit (other commands unaffected — TRD R3).

### T-120. T-112 review recommendations left unfixed (rare cases)
- **Status:** recorded — fix one when its code is touched or it shows up in use (user 2026-11-20: minor items need not be shown).
- **Items** (TRD `docs/process/S25-preset-library/trd-launch-skip-missing.md`, code at `7ea7441d`):
  - A spent budget (`NOT_CHECKED`) or an access-denied share root is reported as `share not reachable` by the share probe (`folder.rs` `stat_all`); the launch still blocks, but the `why` is wrong and `agent.setWorkspace` marks a denied share as clearable.
  - `remembered_connection` (platform `fs.rs`) counts `ERROR_NO_NETWORK` and other query failures as "no connection", so a remembered mapping whose drive type is 0/1 could read as absent when the network stack itself is down — unmeasured.
  - `share_root` (`GetDriveTypeW`, `WNetGetConnectionW`) runs on the caller's thread outside the `BoundedIo` budget and is not cached (TRD R12) — not measured for a remembered but disconnected mapping (cannot be created on the QA machine); unmapped letters took < 40 ms.
  - `ProblemRow` / `AgentPresetsView.problems` say a launch refuses on every non-skipped row; a ④ row for a root that exists but whose first scan keeps failing is shown while a launch runs (handed to step 13).
  - The once-per-agent fingerprint compares `via` as a set (`notice_fingerprint` sorts arrays), so a reversed preset chain for the same missing item is not shown again (documented).
  - An absent claude folder entry whose path the command line cannot carry still blocks with `folder-path-cli-unsafe` (split by kind — TRD c1).

### T-110. Launch waiting cue — ADR-0181 decision 5 never built
- **Status:** deferred to the UI work (user 2026-11-15) — match the convention.
- **Fact:** the tree's reserved-row launch shows a pending row from 0 s (spinner, dimmed, menu disabled) with no ~1 s delay, elapsed time or cancel; command-registry launches (`agent.spawn`, `agent.spawnInto`, `slot.createAgentHere`) show nothing. The shell's launch wait is 88 s (ADR-0369).
- **Convention (light check 2026-11-15):** cue on the item, immediately, action disabled (Podman Desktop, Portainer, GitHub Desktop, Wave); framework indicators wait 150–300 ms with a minimum display time (VS Code `progressService.ts`, IntelliJ 300 ms); failure on the same item with Retry; long waits sometimes add Cancel or an elapsed timer. Nielsen: past 10 s give progress and a way to interrupt.

### T-109. The S25 library screen as a plugin-shaped extension; a plugin system later
- **Status:** waiting for trigger — the S25 client stage (steps 11–13 TRD).
- **Rule until the plugin system exists (user 2026-11-26):** every new slot is built only on public surfaces (daemon bus commands, `__engramCmd`, slot registration), its code in one folder, and the app runs with it off. Slots gather as a **default plugin pack** — the structure viewer, the library screens and the usage display (`src/store/usageStore.ts`). The daemon's library features are always on; the screen is a package that can be turned off (`docs/process/S25-preset-library/trd.md` §1-7).
- **Plugin topic, later:** install / isolation / permissions / API versioning; frontend adds slots, backend registers models / commands (T-134). A registry conversion of `SlotContent` must read the kinds already saved in v0.4.0 `state.json` (ADR-0398 decision 2); touch-point list = the comment on `SlotContent` in `src-tauri/src/layout/types.rs`.

### T-105. Launch folder wait and other internal tunables as settings
- **Status:** deferred (user 2026-11-11 — ADR-0360 decision 6).
- **Direction (user):** a generic settings-file loader lives in `base` (ADR-0269); values live in files (one common file or per crate, decided then); it carries internal tunables generally — the launch folder waits (`LAUNCH_REQUIRED_FOLDER_WAIT_SECS` · `LAUNCH_ADVISORY_FOLDER_WAIT_SECS`), the asset-library read caps and IO budgets. Related: T-170.
- **Pitfalls:** derived values must follow the launch wait (the reply bound, the caller wait, `fits_caller_silence_window`, the shell's pinned copy); a configured wait added to `Instant::now()` needs an upper bound or a checked add.

### T-104. Library file watcher — show files changed outside Engram without a refresh
- **Status:** deferred — its own feature, at the UI step (S25 step 13) or later (user 2026-11-11).
- **Fact:** a file deleted outside Engram stays in the library list until a refresh (`Catalog` changes only through scans, Engram's own changes, `check`'s late merge and `list`'s safety net; the late merge never removes). Launches are not affected.
- **To decide then:** OS notifications vs polling; how events enter `Catalog` under the step-7 rules (ADR-0324); network or removable roots; what the screen shows.

### T-86. Tray 「데몬 켜기」 reconnects but slots keep the daemon-down icon
- **Status:** deferred to the tray work (user 2026-11-10) — likely joins T-182.
- **Observed (user):** kill the daemon → band → ✕ → tray start → a new daemon starts, but slots keep the power-off icon. Not checked: whether the band's 「다시 연결」 clears it. Guess: the tray start reattaches only the shell link; the frontend's re-read of agents and slot state does not run.

### T-85. A new window starts a daemon the user stopped (boot start in every window)
- **Status:** Closed 2026-12-04 by S53 — the app process owns daemon start; windows only attach (ADR-0442, U3 `162db1b1`).
- **Status:** deferred to the multi-daemon topic — user 2026-11-10: 「나중에 다중에이전트 선택할때 결정하는게 좋을듯? 일단은 이대로 유지하자」.
- **Fact (code trace by the S36 PRD+TRD review, not run):** every window runs the boot start (`bootstrapDaemonIfNeeded` → `daemon_start` → `ensure_daemon`, which spawns a daemon when none runs). After a tray 「데몬 끄기」 or LLM `daemon.stop`, opening a popout claims the spare, the rebuilt spare boots, and a daemon starts again; the main window's link reattaches. Pre-existing on master.
- **Decided but not landed:** ADR-0350 decision 5 (boot start in the main window only, R17) and decision 2's attach-after-failed-start (R15) were to land in S21 U5b-2; S36 replaced U5b-2 without them. R17 needs the listener single-flight (parked `4d25dfa7`, `tauriTransport.ts`) with it. R15 looks unnecessary — the boot pulls already create the handle (S21 U5b-1).
- **Next:** decide in the multi-daemon topic which window or component owns starting a daemon.
- **Related:** `docs/research/client-without-daemon-message-2026-11-07.md` — its open note leaves the multi-daemon "no daemon chosen" state to the multi-daemon PRD.

### T-84. Update system — replace a version-mismatched daemon
- **Status:** not started — deferred by the user (2026-11-10). On a mismatch the band only informs (ADR-0356).
- **Next:** design how the app moves to a matching daemon — stop the old, start the new, never downgrade a newer daemon from an older app.

### T-77. LLM control — operations the formal surfaces do not reach yet
- **Status:** waiting for trigger — close each gap when work touches that feature (CLAUDE.md 「LLM-first control」; formal surfaces = daemon bus · `__engramCmd`).
- **Tree selection** — no command changes the agent-tree selection.
- **Interrupting a terminal-mode agent** — `agent.interrupt` answers `CONFLICT` there and the bus has no raw-input command (ADR-0245, accepted by the user).
- **Shell commands only while the shell is attached to the daemon** — every command in `src-tauri/src/layout/commands.rs`.
- **No window position · size · snap commands** (ADR-0302 · ADR-0303 decision 4 · ADR-0304).
- **Global handles outside the bus** — find them with `rg ").__ENGRAM_|).__engram" src/ -g '!*.test.*'` (`__engramCmd` is the formal surface).
- Keybinding remapping = T-42.

### T-75. Criterion for separating the shell · webview inner structure
- **Status:** to do after S25 (user 2026-10-20) — no criterion yet for splitting the inside of `src-tauri` and `src/`.
- **To do:** set the criterion (start from `docs/research/crate-split-checklist-2026-10-20.md`; compare hexagonal · clean · functional core / imperative shell) → check it against the shell and webview → user decision → ADR. Related: T-47.

### T-74. A fixed identity per library file — relink candidates so references do not rely only on the path
- **Status:** later — look again after using the S25 library (user 2026-10-31).
- **To do:** compare OS file identity (NTFS object ID — survives `ReplaceFile`) and hashes (partial hash + size) as relink candidates for files moved outside Engram → user decision. Not candidates: side files or ids inside files (user 2026-11-01, ADR-0339 (E)). Reviving it reopens S25 PRD R19.
- **Basis:** `docs/research/external-file-reference-tracking-2026-11-01.md` · `docs/research/multi-file-rename-crash-safety-practice-2026-10-31.md`. Related: T-72.

### T-73. Library export · import that bundles along dependencies
- **Status:** deferred beyond S25 — a feature that should exist (user 2026-10-31).
- **To do:** on top of asset-library's reference following, add the bundle shape, conflict handling on import (different content at the same path), commands and screen. Survey Unreal 「Migrate」 and Unity 「Export Package」 first.

### T-72. Favorites · collections + move log — revive what was cut from S25 after using it
- **Status:** deferred beyond S25 (user 2026-10-31).
- **Starting points already decided:** collections are client-side (each UI holds its own); a daemon-given fixed id is rejected; 「기본」 cannot be deleted or renamed; delete removes only the list. Design start = a bounded move log per library root (old → new path) + a cursor held by the client (change-feed shape); a stale cursor past truncation → 「찾을 수 없음 · 다시 연결」.
- **Basis:** `docs/research/favorites-follow-rename-practice-2026-10-30.md` · `docs/research/change-feed-sync-practice-2026-10-30.md`. Related: T-74.

### T-65. LLM commands for slot docking (`tab.dock` · `layout.get`) — remaining confirmations and follow-ups
- **Status:** implemented (S28). Left: seven user confirmations (main proceeds with the defaults, `docs/process/S28-llm-layout-commands/trd.md` §11), GUI measurement (never run), follow-ups. When those close, move this to `tracking-archive.md` (code and ADRs cite this number).
- **Confirmations:** ① a multi-area tab moves as a whole ② `tab.dock` share default = the mouse's (0.5 if unknown) ③ `slot.assignAgent` · `layout.setSlotContent` refuse an unresolvable agent ④ three exceptions to not changing the visible tab ⑤ a tab moved by an LLM during a drag and dropped outside the webview creates no window ⑥ an LLM's new window size · share differ slightly from the mouse ⑦ no way to dock one area next to another.
- **Follow-ups:** area-level docking (today `slot.popout` → `tab.dock`); monitor work area; a port raising window frame input to the shell; the 「크면 파일로」 safeguard (ADR-0307 decision 6); `agent.spawnInto` accepting `slot_id` alone (today split + spawn takes 3 calls). User criterion: an LLM scenario should not take several calls.

### T-49. Slot-side activation of a stopped agent · full resume
- **Status:** decision pending (user) — trigger fired (storage system landed); still unbuilt. Today a restored slot pointing at a stopped agent shows only the absence curtain; activating from the tree makes the slot attach (ADR-0280 decision 1).
- **Pitfall:** a slot button reusing `agentClient.spawnProfile` produced cross-surface defects over three review rounds (duplicate activation, shared gate released before refresh, failures invisible in the tree) because the activation progress marker is local state in the tree component (`docs/process/S21-storage/trd.md` §14-18).

### T-47. Crate boundary refactoring — next = stage 4 (inner cleanup)
- **Status:** stages 0–3 landed (stage 3 transport `0f9e88ec`); next = stage 4, order = `docs/refactoring/architecture-discussion-2026-09-26.md` section 10 (cleanup candidates in section 11).
- **Open from 3-3:** the daemon's single-instance open retry (`crates/engram-dashboard-daemon/src/instance.rs`) is a local loop retrying only a sharing violation, not platform `fs::retry_busy` as `trd-3-transport.md` U2 planned.

### T-44. Getting approval in chat — codex approval questions are auto-rejected for now
- **Status:** deferred (user 2026-09-27 — as the next task).
- **Problem:** in JSON mode every codex server request is refused at once (`refuse` in `backend/codex/transport.rs`); with `OnRequest` + `WorkspaceWrite`, writes outside the work folder are all rejected. Terminal-mode codex draws its own prompt; claude runs `bypassPermissions` (ADR-0097).
- **Next:** research how peers answer approval requests in chat → design; then revisit the rejection attribution in `docs/process/S21-chat-ux/trd.md` §4-7 ②-2. Basis: ADR-0241.

### T-42. Shortcut key system — a command table exists but key → command wiring is scattered
- **Status:** deferred (user 2026-09-27).
- **Problem:** `BINDINGS` (`src/commands/keybindings.ts`) holds only `ctrl+tab`; a command's `keybinding` field is a display hint only; chat Enter, popover Esc, rename Esc and chat-area Esc → `agent.interrupt` are wired per area.
- **Pitfall:** the input guard that ignores keys inside inputs · contenteditable · `.xterm` is load-bearing. Esc during a drag belongs to the OS drag loop (rule 「드래그 중 Esc = 끌기 몫」, user 2026-10-16).
- **Next:** scope · priority (global / focused area / input), coexistence with the guard, terminal exceptions, ignore during IME composition, rebinding · saving · LLM control on the command table, make display hints match. Start by moving chat-area Esc to one table line. Basis: ADR-0237 · `docs/research/chat-ux-four-features-2026-09-27.md` §2-2.

### T-36. Re-input before echo — shared handling across the app
- **Status:** follow-up topic (user 2026-09-30).
- **Content:** input arriving again before the echo — duplicate effects (tab `+` twice, splitting a slot twice, simultaneous `spawn_into`) and relative operations from an old value (Ctrl+Tab twice). State · precedents · options = `docs/research/pre-echo-reinput-2026-09-30.md`.

### T-14. Data storage / memory system
- **Status:** research only; trigger = a step that makes agent data persisted · remembered (adjacent to T-11, T-13).
- **Lean (not confirmed):** SQLite + FTS5 first, sqlite-vec if needed, behind a storage trait; order data model → data control. Re-research before starting. Basis: `docs/research/agent-persistence-memory-storage-survey-2026-07-19.md`.

### T-13. Message system — full mailbox
- **Status:** MVP landed (`engram mail` + messaging kernel); the full mailbox (per-agent inbox · persistence · ACK) is deferred (user 2026-07-14). Input = `docs/research/agent-messaging-survey-2026-06-28.md`. Related: T-176.

### T-12. Formal redesign of the JSON live status display
- **Status:** deferred — waiting for an option decision (user). `WaitRow` (`src/components/slot/chat/WaitRow.tsx`) counts seconds from mount only.
- **Goal (user 2026-07-14):** what it is doing (thinking / tool / writing) + elapsed + token flow + completion summary. Prerequisites: partial deltas, a turn id, terminal vs recoverable errors, a defined "elapsed", a multi-turn fixture.
- **Options:** A minimal hardening / B server-authoritative summary footer (turn-id-bearing `ResultSummary`) / C full rich. Basis: ADR-0044/0045 · ADR-0049 · ADR-0263.

### T-11. Per-child permission scope (R7)
- **Status:** deferred — accepted known risk; trigger = trust boundary expansion (mobile / remote daemon, T-183).
- **Problem:** a token passes or fails; there is no per-child authority, so a prompt-injected child can act on sibling agents and the UI.
- **Lean (not confirmed):** the daemon stamps identity per child; authorization by the UI-authoritative `ViewManager` (ADR-0080 shape). Basis: S17 PRD R7 · ADR-0080.

### T-9. claude process pooling — agent boot speed
- **Status:** deferred. A warmed pool needs a cwd change, which headless claude cannot do at runtime.
- **Trigger:** cold spawn → first output is the measured bottleneck (> ~2 s), many concurrent agents, or the headless-main premise changes. Basis: `docs/research/control-surface-and-fleet.md` §6.

### T-6. cwd workspace validation (CwdDenied)
- **Status:** deferred to real multi-agent operation. Spawn accepts any cwd; `PtyError::CwdDenied` is mapped but nothing in production returns it.
- **Next:** decide the allowed cwd policy (e.g. only under the Engram workspace), then validate in the manager or the command layer.

## Bug

### T-169. Flaky shell test under workspace load — `the_first_band_after_a_failed_launch_start_carries_its_cause`
- **Cause and fix (2026-12-06):** `advance_through_retries` waited for `searches() == n + 1 && sleepers() > 0`; the boot hold's 60 s timer already satisfies `sleepers() > 0` and `searches` counts up before the gap's sleep is armed, so the manual clock could be advanced before that sleep existed and the gap never fired (diagnosis: 5/100 isolated failures at HEAD, 5/5 with a 30 ms widening after the count; the fixed condition 100/100 and 20/20 widened). Fix = `ManualClock::sleeper_due_in(d)` (transport `testing.rs`) and the three `sleepers() > 0` waits in `connection/tests.rs` now wait for the gap's own sleep. Test harness only. The same race shape after a fixed real-time pause (`let_*_run` then `clock.advance`, ~11 sites in connection / shutdown / start tests) was not diagnosed — fix if one fails.
- **Status:** Recorded 2026-12-06 by the S55 QA (round 2). In `cargo test --workspace -- --test-threads=4` the `lib_unit` test failed: `connection/tests.rs:116:9: not reached within 10 s: the next attempt's gap` (`wait_for` 10 s limit); 1687 passed, 1 failed. The same run's standalone `cargo test -p engram-dashboard --test lib_unit` passed (1688), and the base point 6215eb94 passed it with `--exact` (isolated, not under load). `src-tauri/src/daemon_client/**` is untouched by S55. Not re-run to pass (ADR-0038). Repro (may need load): `cargo test -p engram-dashboard --test lib_unit -- --exact daemon_client::connection::tests::the_first_band_after_a_failed_launch_start_carries_its_cause`. Fix at the root per the user's rule for flakes (S54).

### T-167. S54 flaky tests — holds
- **Status:** S54 merged (four flakes fixed at the root). Left: two holds with defaults applied, waiting for the user (`docs/process/S54-flaky-tests/`).
- **Hold — late member (ADR-0454):** a process born after the kill's member listing and before `terminate` is killed but not waited for; only reported (`LateMember::Possible`). Alternative = treat growth as "exit not proven" (every spawn during a kill waits the full budget). Residual: a member exiting on its own just before `kill` may be off the PID list but not yet signaled.
- **Hold — job member-list completeness (T-59):** production keeps the strict rule (whole reply AND assigned == listed), so `member_pids` can fail briefly during a member's termination; callers fail closed (ADR-0262 sweep skipped, `TreeRoot::kill` marks coverage incomplete, the usage probe drop waits 2 s). Alternative = trust any whole reply (cargo, hcsshim, VirtualBox).
- **Seen once, not investigated:** agent `refused_items_hold_one_slot_per_id_and_drop_the_oldest_past_the_cap`; daemon `every_frame_is_checked_against_the_list_and_stray_answers_are_dropped`; one full `npm test` with 21 failures in 5 files under load. About 30 asset-library tests use sub-second wall-clock budgets — fix with the S54 U3 pattern (settled IO / `ScriptedSpawn`) when one fails.
- **Not fixed 권장 (S54 U1 review):** list/pin error kinds are dropped from the warning; `kill` reads member facts under the mutex before `terminate`; the slow-exit helpers discard the nested helper's stderr and leak a temp folder on panic; a member under another user's token would make every drop wait 2 s.

### T-157. Flaky Windows test `usage::scratch::tests::drop_retries_a_delete_that_fails_only_briefly`
- **Status:** Not started · recorded 2026-12-02 by the tracking audit (S50).
- **Seen:** master CI run 46736191426 attempt 1 (the S42 merge `ce32a99b`) failed it; attempt 2 was green. `crates/engram-dashboard-agent/src/usage/scratch.rs` was not changed by S42 (last touched by S38). Failure text verbatim: `panicked at crates\engram-dashboard-agent\src\usage\scratch.rs:260:9: still there after the lock was released`.
- **Where:** `crates/engram-dashboard-agent/src/usage/scratch.rs` test `drop_retries_a_delete_that_fails_only_briefly` (`#[cfg(windows)]`) — it opens `held.txt` with share mode 0, a thread drops that handle after `sleep(40 ms)`, and the drop of `ScratchDir` must remove the folder through its `retry_busy` delete (`DELETE_RETRY`).
- **Suspected cause (unverified):** on a loaded runner the thread's release can land after the drop's retry window ends, so the delete gives up while the file is still held.
- **Next:** reproduce under load first; do not fix by raising the sleep (ADR-0038 · debugging conventions) — make the release ordering deterministic instead (e.g. release on a signal from inside the retry).

### T-151. Replay · subscription leftovers
- **Status:** waiting for trigger — per item.
- **Replay head truncated silently** — when the ring (2 MB · 4096 chunks) drops its front, the client still gets it as a complete replay and a TUI drawn from mid-frame breaks. Trigger: first observed truncation.
- **`resume=false` is ignored** — a profile with a session id resumes anyway; intent unclear. Trigger: a design pass.
- **Mobile sleep mode** — a hidden area drops its subscription and reattaches when shown; the PC stays keep-alive (ADR-0056). Trigger: the mobile client. Survey = `docs/research/hidden-tab-terminal-subscription-survey-2026-09-25.md`.

### T-150. CI-only replay-order test failure — recorded, not fixed
- **Status:** waiting for trigger — a recurrence (seen once, CI run 32850418777, 2026-08-25; no local repro).
- **Test:** `subscribe_emits_ack_then_replay_then_complete_in_order` (daemon `connection_core.rs`) got a terminal frame where `ReplayComplete` should be — it guards the replay → live order, so if real it is a defect.
- **On recurrence:** compare the failing and a green runner log (threads, elapsed, `--test-threads`), then measure a failure rate in CI; do not weaken assertions or add sleeps (ADR-0038, user 2026-08-25). Procedure = `docs/reference/debugging-conventions.md`.

### T-149. Terminal dimension propagation — four send points with their own decisions
- **Status:** waiting for trigger — a task folding the four send points (also needed before font settings).
- **Problem:** `resizePty` is sent from window resize, visibility transition (`attachWebgl`), reattach and initial mount, each with its own condition (one was missed on reattach). Hooking xterm's grid-change event once would guarantee grid change ⇒ PTY change. Only initial mount and the reconnect re-send use `sendSizeIfMeasurable` (`TerminalSlot.tsx`).
- **Facts for the fold:** a `display:none` container measures as zero and `fit()` there gives 11×6; cell metrics exist while hidden (OffscreenCanvas). Font settings must go font → cell → grid → PTY. A restore spawn starts at 80×24 until a client attaches (root fix: store dimensions in the profile). `attachWebgl` has no box check (a 0×0 shown container can send 2×1). An agent in a hidden tab keeps its PTY size until shown — the user-chosen rule "do not send dimensions that cannot be measured".

### T-139. asset-library in-flight folder calls — remove the entry before filling the answer?
- **Status:** idea, not decided (raised by the T-138 fix). Tests that count folder ops run on the test-only `SettledSpawn` meanwhile.
- **Case:** the comment in `Completion::drop` (`folder.rs`).
- **Options:** (a) remove first, then fill — the settled tests could return to real threads (lead reviewer's lean); (b) keep — the codex reviewer warned waiters would then depend on the in-flight mutex and could time out after the IO finished. Needs a contract review and an ADR-0360 note either way.

### T-124. base `write_atomic` opens its temp with `File::create`
- **Status:** not started — pre-existing; found by the S25 step 9b U2a review (Codex). 9b's exclude-line write uses its own create-new temp instead.
- **Case:** `write_atomic` / `copy_atomic` (base `file.rs`) write to `<name>.tmp<pid>.<n>` opened with `File::create`, which follows a link already standing at that name and truncates its target. The temp name is predictable; whoever can write the folder can plant the link first.
- **Next:** open the temp with `create_new` and draw another temp name on `AlreadyExists`.

### T-123. `LibraryService::rewrite_in` does not re-check the file before its write
- **Status:** not started — pre-existing; recorded from the S25 step 9b TRD risk R11 (`docs/process/S25-preset-library/trd-file-operations.md` §10).
- **Case:** `rewrite_in` (asset-library) takes a preset file's tag and bytes, rewrites the references, then writes. It does not compare the file's tag again right before the write, so an edit made outside Engram between the read and the write is overwritten. Every reference walk uses it (relink, mount rename, and the 9b delete-detach / move / rename walks).
- **Next:** compare the tag again just before the write (inside the same hold) and answer the item as changed if it differs.

### T-114. Platform test `escape_reads_up_when_nobody_holds_it` reads the live Esc key state
- **Status:** kept as is (user decision, 2026-11-18) — found in S38 QA; predates S38.
- **Symptom:** `crates/engram-dashboard-platform/src/input.rs` `input::portable_tests::escape_reads_up_when_nobody_holds_it` asserts `!escape_down()`, which reads `GetAsyncKeyState(VK_ESCAPE)` — the physical key right now. It failed once in a local full regression on an interactive desktop and passed minutes later on the same tree (likely a user keypress; not proven). CI is not affected (no one types there).
- **Decision:** leave the test unchanged; the local-run rule is the comment above the test.

### T-113. Agent tree rename input may remount on every keystroke (suspected, pre-existing)
- **Status:** open — not reproduced on screen (S35 code review, 2026-11-17). Predates S35.
- **Suspicion:** `AgentList` defines `NodeRenderer` inside its render and passes it to react-arborist `<Tree>` as children; the rename draft is `AgentList` state, so every keystroke re-renders `AgentList` and creates a new `NodeRenderer` identity. If react-arborist mounts it as a component, the row and its rename input remount per keystroke, which could reset the caret or break Korean IME composition. A UI-language switch re-renders the same way.
- **Check first:** rename an agent in the tree typing Korean; watch the caret and composition. If it reproduces, stabilize the renderer identity (e.g. a stable component reading changing values from context or refs).

### T-111. A stopping daemon releases its instance lock before its launch bodies finish
- **Status:** open — theoretical path (S25 step 8 review).
- **Fact:** the instance guard drops when daemon `run()` returns; the runtime is dropped after that and waits for detached `spawn_blocking` launch bodies, so a stop during a launch lingers without the lock (up to about 62–85 s with library presets). The spawn path has no `shutting_down` check. A successor started in the linger runs its boot sweeps (`usage::sweep_stale_scratch`, `launch::sweep_launch_dir`) and can remove the predecessor's in-progress launch folder. Same root as T-98 and T-21.
- **Options:** keep the guard until the runtime has dropped (delays a restart) · stop new launch bodies once shutdown starts · accept.

### T-78. In-app codex terminal on codex 0.163.0 — alt-screen and mouse tracking
- **Status:** open — user decision on the default (`--no-alt-screen` or not; `docs/process/S21-codex-backend/trd.md` §6-F assumed codex runs inline without a flag).
- **Observed (S31/S32 QA):** codex runs in alt-screen with mouse tracking; the xterm has no scrollback; the wheel goes to codex.

### T-45. Duplicate spawn names · a codex agent shown as claude
- **Status:** deferred — bundled with the name → internal id switch (user 2026-09-28).
- **Observed (user, no repro steps):** an agent spawning an agent got an existing name through; that codex agent looked like claude on the main screen.
- **Next:** find the spawn path (bus · CLI · MCP), check name uniqueness on each path, and whether the main screen looks up the backend by name or id.

### T-39. Do not draw the bars · % of a company whose usage query failed or was rejected like current values
- **Status:** deferred — with other usage slot work (user 2026-10-01: dim rather than hide).
- **Problem:** on `Failed` / `Rejected` the bars draw the last value; only the 「!」 badge signals it, and dimming applies only past 30 minutes (ADR-0259). Usage only grows before reset, so the old remaining % errs in the dangerous direction. Claude reports 429 as `Failed` too.
- **Next:** options → user decision → amend ADR-0259. Main's opinion: dim at once on failure · rejection; add 「마지막 값」 next to the age in the popup head.

### T-28. A freshly spawned terminal recipient does not submit the delivered letter
- **Status:** deferred — cause identified, fix not started.
- **Cause (S22 measurement):** the submit CR is written at spawn + ~501 ms but claude finishes MCP initialization ~492 ms after that.
- **Next:** find a 「recipient ready」 signal; do not lengthen the fixed delay (ADR-0038).

### T-25. The main window misses the connection banner (intermittent)
- **Status:** Deferred (root cause not identified · 1 of 2 reproductions, so no guess fixes — at start, follow the ADR-0038 procedure).
- **Problem:** `window.__ENGRAM_AGENT__.connectionError` had a string but the main window notification area was empty (the agent tree window at the same time did show it · S21 deployed build measurement 2026-08-16). Calling `reportConnectionError('TEST-XYZ')` by hand made it appear immediately — the subscription was in place and only the first notification was missed.
- **Next:** Suspicion (unconfirmed) = mount/notification race + suppression of re-notifying the same string (`if (this.connError === next) return`) — if the first notification is missed, there is never a re-notification. Confirm causality first.
- **Rationale:** `src/api/protocolClient.ts` · `src/components/layout/ConnectionNotice.tsx`

### T-41. Esc does nothing during a hook in the first turn of a new agent
- **Status:** not started · minor (user — first turn only). Reproduced 3/6 (claude 2.1.284).
- **Problem:** Esc 0.5–1 s after the first send shows 「중단하는 중…」 but the turn runs to the end. Presumed: the claude turn-open gate opens on the first progress line, which waits for the first turn's `UserPromptSubmit` hook (`GateSlot` doc in `backend/claude/mod.rs`).
- **Next:** reproduce with `RUST_LOG=debug` → user decision on opening the gate earlier; if so, the ADR-0262 episode list must cover that interrupt.

### T-20. An agent deleted during wake-up revives
- **Status:** deferred — a manager lifecycle slice.
- **Problem:** wake-up reads the profile snapshot, then launches; a delete in between makes `register_for_spawn`'s new-id branch register the deleted profile again. Re-checks in `control/` are outside the profiles lock.
- **Next:** let `register_for_spawn` tell re-register from revive and refuse the latter inside the delete's lock; with ADR-0122's undecided delete semantics.

### T-21. An agent started during shutdown is missing from the shutdown list
- **Status:** deferred — the shutdown procedure needs rework (same root as T-98, T-111).
- **Problem:** `shutdown_all` sets `shutting_down` and snapshots sessions; a session inserted after that never dies, and the spawn path does not read `shutting_down` (the prelaunch check can wait on the library lock, widening the gap).
- **Needed:** refuse the insert under the session write lock `shutdown_all` snapshots, or track control tasks and join them first. Shutting the control server first was rejected (reverses the documented order, does not close the gap).

### T-30. `in_flight_targets` has no fail-open backstop
- **Status:** Deferred (registered preventively — there is no reachable stall path in the current code).
- **Problem:** Unlike its two neighboring axes, the target in-flight exclusion has neither fail-open nor a sweep (name axis = `saturating_sub` convergence · busy gate = `BUSY_MAX_TURN`). If a target id gets stuck in that set, that session never receives mail again, and it happens silently.
- **Pitfall:** The only protection is one invariant — on the **path** where `insert` ran, there must be no failure that unwinds (early return · `?` · panic) before the `FlightSettle` that owns the release is created. Read as a line range, an early return on a path where `insert` does not run looks like a counterexample (the review actually caught that misreading).
- **Next:** Re-discussion trigger = a change that brings even one failure point into that path.
- **Rationale:** ADR-0142 decision 2
- **Follow-up — clear this axis (2026-10-29 · S29 · ADR-0309):** The mail key became an id, so the occasion for this axis (two name queues converging on one session) no longer arises — `in_flight_targets` · `deferred_by_target` · `FlightSettle.targets` and the id set of `deferred_flush` have lost their use, and the tests that covered that axis were deleted in S29, leaving code without tests. Clearing it closes this item too. To clear it, amending ADR-0142 comes first (TRD `process/S29-mail-id-keys/trd.md` §3 · §7 Q2).

### T-31. When someone else delivers first, my send reply comes out as "pending"
- **Status:** deferred — no letter is lost, only the reply is wrong.
- **Problem:** if another send's drain delivers my letter first, my report holds only my drain's share, so the row answers `pending` and an extra doorbell rings; a sender LLM may resend.
- **Next:** decide "did my letter go" from the ledger state; check the `delivered` contract (ADR-0088/0111).

### T-32. The frontend roster broadcast crosses threads but has no serialization
- **Status:** open — major design decision: raise options to the user before implementing. Prerequisite for T-16 symptom ②.
- **Problem:** three producers, no ordering lock — two `StatusSink::agent_list_updated` calls (spawn tail in `manager.rs`, reaper thread) + the new-connection greeting frame (`agent_list_event` in `connection_core.rs`, ADR-0154), so a late old snapshot can overwrite the new roster. Also: frame-loss recovery, state notifications vs snapshots, no freshness barrier, attach to an old daemon after upgrade (admission checks only the protocol number). The registry query was promoted to attach authority, so every new caller becomes a detach trigger — decide that first.
- **Read first:** `docs/research/roster-broadcast-ordering.md` (candidates A–E, none chosen). Precedent in-repo: `RosterDiff::dispatch` in `messaging_host.rs` enqueues under the snapshot lock.

### T-33. Backward compatibility after a new backend kind is written into `agents.json`
- **Status:** Deferred (user decision 2026-09-07 — it is in development, so losing the roster is accepted · 0 code changes). ★The reintroduction trigger (「`kind: "Codex"` 가 실린 빌드가 릴리스로 나간다」) appears to be met★ — `profile.rs` at the `v0.3.2` tag already has the `Codex` kind (`git grep -n Codex v0.3.2 -- '*profile.rs'` → `profile.rs:66`). Waiting for user judgment.
- **Problem:** The profile file is parsed as a whole (`crates/engram-dashboard-agent/src/persistence/mod.rs:120`). If even one unknown `kind` exists, the whole parse fails, the file is pushed out as `.corrupt` (`:86-94`), and boot proceeds with an empty roster — if rolled back to an old version, one codex takes everything else with it. A temporary spawn also writes the profile to disk, so it is stamped the moment codex is first launched.
- ★**A amendment (2026-10-11 · ADR-0291 R2 · R9):** Option ② now exists — a file written by a newer edition's `schema_version` is neither read nor overwritten and stays read-only for that whole run. However, it is blocked only if the edition is raised when a new `kind` is added; if the edition is not raised, an old build sees that file as corrupt, copies it to `agents.json.corrupt` just before the first save, and overwrites it with an empty roster (only the copy name changes and the loss is the same — the pushing out as `.corrupt` and the line numbers in "Problem" above describe the state before A). So only the new edition's share of this item is closed (TRD A §8-2 4).★
- **Next:** Three options — ① tolerant parsing (read one by one and skip unknown ones) ② actually read `schema_version` and leave the file untouched if it is an unreadable version (whether reading code exists is unchecked) ③ keep accepting. Whichever option, a regression test for an unknown `kind` (0 now) comes with it.
- **Rationale:** S21 codex backend TRD user decision A

### T-19. The mail CLI query decision treats an empty response as success
- **Status:** deferred — touches the exit-code contract. The CLI comments call it an accepted leniency left untouched (`engram.rs` near `exit_code_for_query_response`).
- **Problem:** a 2xx JSON object that is not a validated error exits 0, so `200 {}` to `mail status` is success; the send decision checks the success shape.
- **Next:** define the query success shapes (`mail status` and `mail pending` differ) and check them.

### T-53. In spawning, a grandchild that started before being put in the group stays outside the group
- **Status:** not started · theoretical path. `transport/spawn.rs` header points here.
- **Problem:** stdio · pty · codex links spawn the child running, then put it in the Job; on Windows the real CLI is a grandchild of `cmd.exe /c`, so one started before the put-in escapes `KILL_ON_JOB_CLOSE`, and `ChildGuard` kills only the direct child.
- **Next:** spawn suspended (platform `spawn::prepare_tree_root` · `TreeRoot`) for stdio · codex; portable-pty cannot, decide separately. Changes the success path → PRD/TRD first.

### T-54. Permanent `taskkill /T` callers can kill other people's processes under a reused parent number
- **Status:** Production caller gone — the shell's daemon-stop fallback (`TaskKiller`, `daemon_stop`) was removed in `3592a84d` (S36); only the QA and test callers below remain (re-measured 2026-12-02). Not started · pre-existing risk (theoretical path — nothing has been seen to happen). The crate boundary A U7 review pointed out the same risk in the spawn failure guard and the guard was changed (U7 amendment of ADR-0291 decision 13 — the guard now does not kill descendants by number), and the callers below were left as is because they are out of scope (main decision (delegated) 2026-10-10).
- **Problem:** `taskkill /T` builds the tree only from the parent number (WMI `ParentProcessId`) and does not look at start times. Processes carrying the number of a dead parent are common (measured on this PC 2026-10-10 · U7 reviewer — read-only investigation). If the root being killed received the number of such a dead parent again, it kills those orphans too (e.g. `explorer.exe` and its tree). Even if the root number itself is checked first, the descendants that `/T` ties in are not checked. Places that use `/T` permanently (counted 2026-10-10 · one-off scripts and `scripts/rebuild-run-*.bat` without `/T` were excluded):
  - Operations: none any more — the shell's daemon-stop fallback (`TaskKiller`, which called platform `process::kill_tree`) was removed with `daemon_stop` in `3592a84d` (S36).
  - QA: GUI measurement teardown — `taskkill /PID <앱 PID> /T /F` in `.claude/skill-bindings/qa.md` 「GUI 뒷정리」 ~338 (the launched app + its WebView2 renderer).
  - Tests: `src-tauri/tests/stop_smoke.rs:72-78` (`kill_tree`, Windows — RAII cleanup of the real-daemon test, called at `:96`) · `crates/engram-dashboard-agent/tests/backend_contract.rs:988-992` (`kill_tree` — shim chain cleanup of the real CLI contract test · call site `:950`).
- **Next:** Prescription candidate = kill only the root without `/T` and leave the descendants to the Job (the daemon puts agents in a `KILL_ON_JOB_CLOSE` Job — the comment at that spot, `discovery/mod.rs:497`, 「데몬 Job 안전망과 겹치나 무해하다」 · this item doubts that 「무해」 · the tests put what they launch into their own Job). ★A path that takes a number snapshot and re-checks the start time of each descendant before killing is not a prescription★ — if the number is handed over after the snapshot and before the re-read, it is the same risk (ADR-0291 「Rejected alternatives」 (g)). Either way it is a behavior change, so a separate slice.
- **Rationale:** ADR-0291 decision 13 · 「Rejected alternatives」 (g) · `crates/engram-dashboard-platform/src/process.rs` (`kill_tree`) · `src-tauri/src/commands/discovery.rs:161`

### T-55. Atomic write ignores a folder sync failure and reports 「썼다」 — at macOS · Linux porting time
- **Status:** Ready to start — trigger fired (S42 unix port, merged `ce32a99b` 2026-12-02); the gap is still there (`crates/engram-dashboard-base/src/file.rs` ~364 「the result is not looked at」, checked 2026-12-02). On Windows the folder sync is a no-op (platform `fs::sync_dir`). Pointed out by the crate boundary A U3 review (codex) and, by user decision (2026-10-10), only recorded until porting.
- **Problem:** The atomic write of base `file` calls the folder sync after the rename (ADR-0291 R10) but discards the result and returns `Written`. On POSIX, if that sync failed and then a power loss occurs, the rename can disappear, yet the caller (e.g. the shell state recorder) thinks the save is already done and does the next thing, such as deleting the copy kept for restore.
- **Next:** At porting time, raise a sync failure as a separate result (or error) and make the caller not delete the restore state then.
- **Rationale:** `crates/engram-dashboard-base/src/file.rs` (rename helper) · TRD A §3-5 R10 · ADR-0291

### T-56. Five codex terminal (PTY) real-CLI contract tests fail — the screen stops at `model: loading`
- **Status:** Not started · pre-existing (found by the QA full of crate boundary A U7 and the same symptom at HEAD `bfd96dbc` — 2026-10-10) · cause not identified.
- **Problem:** The codex terminal rows q4 · q5 · q8 · q11 · q12 of `cargo test -p engram-dashboard-agent --test backend_contract -- --ignored` fail. The screen does not advance past `model: loading … directory: loading`, so the startup modal · composer (`Ask Codex to do anything`) does not appear (the same when run one at a time). At the top of the screen there is a codex warning 「could not create PATH aliases: Refusing to create helper binaries under temporary dir …」 — it may be because the test's sandbox home is under %TEMP% (presumption · codex-cli 0.156.1).
- **Next:** Measure again with the sandbox home outside %TEMP% · if that does not work, separate the codex edition · login state.
- **Rationale:** `crates/engram-dashboard-agent/tests/backend_contract.rs` (near q4 `:1262` · q11 `:2165`)
- **Update 2026-11-12 (S25 step 7 P4 QA):** on codex 0.167 the lane failed q4 / q11 / q12 the same way (screen stuck on "loading" past the 45 s start-screen wait; the baseline `70c35894` fails the same three with 11 tests at 4 threads; q11 once showed codex's own app-server readiness timeout). User: 「아니 그냥하드코딩으로 길게 하던가. 변수하나 바꾸면 되는거잖아. 구지 그걸 트래킹으로해야됨?」 — `a55195b4` raised `STARTUP_TIMEOUT` in `backend_contract.rs` 45 s → 120 s, no new tracking entry. With it the codex lane passed `backend_contract` 11/11 (step 7 P5 QA, `4d920305`). A codex that exits on its own app-server timeout would still fail. Whether this closes T-56 (its q5 · q8 and the 0.156.1 PATH-alias warning were not re-examined) is not decided.

### T-57. When a late reap and a failed activation overlap, `auto_restore=true` is left on a dead agent
- **Status:** not started · theoretical path · harmless while boot auto-restore is off (daemon `lib.rs` startup step 9).
- **Problem:** the reaper clears `auto_restore` only when the dead incarnation's marker equals the profile's current one (ADR-0084); an activation that advanced the marker and then failed makes the late reap skip the clear.
- **Next:** with the redesign that turns boot auto-restore back on — revert the marker on failure, or check whether a live session holds it.

### T-58. Nothing is shown on screen when a command sent from a menu or a preset change fails
- **Status:** not started · pre-existing (frontend).
- **Problem:** a failed menu command (e.g. `agent.spawnInto`) or preset create / delete leaves only a console line; agent-row delete shows a 「실패」 badge — the same failure looks different per surface. A read-only store (ADR-0291 decision 6) is visible only to the LLM via `agent.list`.
- **Next:** user decision on a common display (notification · badge), with the read-only store notice.

### T-59. The Job member list does not become complete within 4 retries, with 「멤버 수 2 · 명단 1」 (flake)
- **Status:** Not started · pre-existing (platform — that code unchanged since 1-3 U3 `6cc06f14`) · observed once on the CI windows runner (2026-10-12 · run `38225403350` · commit `1b3664be` — that commit changed only daemon `lib.rs` and docs) · rerunning the same job was green.
- **Problem:** The test `group::tests::a_dead_parent_held_open_is_off_the_list_and_reads_dead` (`crates/engram-dashboard-platform/src/group/mod.rs:751`) failed at 「끝났지만 핸들이 붙든 멤버가 있어도 명단은 완전해야 한다」 — `member_pids` (`group/windows.rs` · retry limit `MEMBER_LIST_ATTEMPTS` = 4) produced `Job 멤버 명단이 4 번 안에 완전해지지 않았다 — 마지막 답: 멤버 2 · 명단 1 · 물은 칸 512 · 잘린 답 false`. The buffer was large enough (no truncation) and the member count and list count diverged → it looks like a race where the Job's count of a just-finished process and the moment that process lands in the PID list are briefly out of step (inference · not measured).
- **Operational impact:** The claude leftover cleanup (ADR-0262) uses the same function — check what happens when this error occurs there.
- **Next:** Separate the cause by measurement (whether the lack of an interval between retries is the cause · which Windows document allows 「수 ≠ 목록」). ★Do not fit it by raising the limit · wait (ADR-0038)★.

### T-83. `ws_e2e case09_slow_consumer_closed_others_unaffected` fails intermittently
- **Status:** watch — S42 rewrote case09 to flood in paced blocks (T-140 held (2)); whether the Windows flake under `--test-threads=4` is gone is unknown.
- **Symptom:** in a full workspace run the server does not close the slow consumer in time; alone it passes.
- **Next:** find whether the test's wait or the daemon's slow-consumer close is load-sensitive.

### T-80. A spewing agent shown in a slot triggers a reconnect/replay storm
- **Status:** not started · its own topic (3-3 was a pure replacement, user 2026-11-10).
- **Mechanism (daemon log):** an agent writing ~1.5 MB per call fills the per-connection send queue during replay → the daemon closes on saturation → the shell reconnects and re-subscribes → the replay fills it again (67 reconnects in 4 s).
- **Next:** design how the daemon treats a slow / full consumer during a replay burst (backpressure vs close).

### T-94. A claude that exits right after launch is answered "started" with no failure mark
- **Status:** not started · known limit (ADR-0348 decision 6).
- **Problem:** claude runs as `cmd.exe /c claude`, so a missing or broken binary shows as an early exit after `cmd.exe` started; creates answer "started" and clear the last failure. ADR-0201 left claude Fresh early-exit detection out.
- **Next:** an early-exit window for claude Fresh like the resume path, recording last failure through the one create body.

### T-95. A pass-through `--settings` (or instructions / snapshot flag) in claude `extra_args` replaces the one Engram passes
- **Status:** not started · pre-existing · found 2026-11-09 by the S25 step 5 code review (`baf769ff`).
- **Problem:** the claude `build_spec` (`backend/claude/mod.rs`) appends the agent's `command.extra_args` after its own flags. claude takes `--settings`, `--append-system-prompt-file` and `--system-prompt-snapshot` once and keeps the last value (step-5 review — not measured on the real CLI), so a pass-through `--settings <x>` replaces the merged settings file (real materials — S25 step 5); `--append-system-prompt-file` replaces the merged instructions or the priming; `--system-prompt-snapshot on` undoes the real-material `off`. Losing the merged settings drops `allowedMcpServers`, so the Engram MCP tools can go missing when the user's global settings carry `allowedMcpServers: []`.
- **Next:** decide whether to refuse or warn on these flags in `extra_args` (a check at preset/agent edit or at launch) or accept and document it. Related: the S25 TRD §6-3 row on `extra_args` and the default-only preview.

### T-96. No cap on the number of claude `--add-dir` pairs vs the cmd.exe 8191-character line
- **Status:** not started · theoretical path. Estimate: ≈ 70 folder entries of ≈ 100 characters fill the line; only codex has a length budget (`CMD_LINE_LIMIT_UTF16`).
- **Next:** measure how the failure shows (expected: an early exit, T-94), then add a claude length check at `check` time or a cap on folder entries.

### T-101. `path_is_cli_safe` does not refuse `!` — a path holding `!` is altered under cmd `DelayedExpansion`
- **Status:** not started · pre-existing (the rule moved unchanged from daemon `control/priming.rs` to `platform::shell` in S25 step 5) · theoretical path · found 2026-11-09 by the S25 step 5 code review (`baf769ff`).
- **Problem:** `CMD_UNSAFE_CHARS` = `% & ^ | < >` (`crates/engram-dashboard-platform/src/shell.rs`). When cmd delayed expansion is on (registry `DelayedExpansion=1` under `Command Processor` — off by default), cmd expands `!NAME!` and drops a lone `!`, so a path holding `!` reaches claude changed. `console_command` passes `/c` without `/V:OFF`. Affects every path the rule guards (the priming file in daemon `control/priming.rs`, and from S25 step 5 the claude merged instructions, settings file, plugin folder and preset folder entries) — and any other path on the same cmd line.
- **Next:** add `!` to the rule (a folder holding `!` is then refused at `preset.add` and blocks with ②), or pass `/V:OFF` to cmd — check the shim side first (the npm `.cmd` shim runs under cmd too).
- **Widened by S25 step 6** (2026-11-10): `platform::shell::text_is_cli_safe` (the codex preset `-c` lines and the priming value) sits on the same `CMD_UNSAFE_CHARS`, and the codex real-terminal working-folder guard (`backend/codex/cmdline.rs` `cwd_reaches_codex_unchanged` — moved there from `launch.rs` by S25 step 7 P2) repeats the set as a literal (T-92) — adding `!` to the platform set alone would not reach that guard. Nor would it cover a priming with spaces: `backend/codex/cmdline.rs` `priming_value` consults `text_is_cli_safe` only when the text holds no space (a spaced value is quoted), and cmd's delayed expansion is believed to act inside quotes like `%` (not measured) — so `!` in the priming needs its own refusal there, or `/V:OFF`.

### T-102. Codex pass-through `extra_args` are not guarded on the cmd line
- **Status:** not started · pre-existing · a recorded decision of S25 step 6 (`trd-codex-translation.md` R10 — the user's own input; not re-raised by the step-6 code review).
- **Problem:** the codex `build_spec` appends `command.extra_args` before the preset `-c` lines and the priming argument. An argument with an odd number of `"` flips cmd's quote state for every later argument (measured M5), so the priming's `<` `>` can become redirections; a `% & ^ | < >` in it reaches cmd as is — including a `%` that pairs with a lone `%` in the real-terminal working folder, which the folder guard lets through (ADR-0353 decision 3). The preset lines are guarded (odd `"` and the metachars refused), the pass-through is not. The command-line count does include them (an upper bound); the old Noop path, which had no such bound (archived T-87), now runs only in tests.
- **Next:** decide whether `extra_args` get the same guard (refuse at agent edit or at launch) or stay the user's responsibility.

### T-88. Non-npm codex shims may put `%*` inside an `IF ( )` block
- **Status:** unverified (from memory).
- **Problem:** pnpm, npm ≤ 6 or yarn v1 shims are said to put `%*` inside `IF … ( … )`, where an unquoted `)` in a `-c` line could end the block; the guard was measured with the npm shim only.
- **Next:** look at a generated shim; if confirmed, refuse an unquoted `(` / `)` in preset lines, or document npm as the supported install.

### T-89. Codex first-turn delivery is confirmed by the turn window, not by `clientUserMessageId`
- **Status:** not started · theoretical path.
- **Problem:** `note_context_echo` (`backend/codex/transport.rs`) credits any `userMessage` echo in the open carrying turn; a server-originated one would report `true` falsely. Also unverified: a live `userMessage` during the resume handshake would make every resume report `false`.
- **Next:** match `clientUserMessageId` on codex versions that have it; check the resume case in the real CLI lane.

### T-90. A mismatched-turnId echo consumes the codex first-turn report with `false`
- **Status:** not started · theoretical path · safe direction (the next launch re-sends the context once).
- **Next:** only if duplicates show up — let `witness_first_turn` wait for the carrying turn's echo.

### T-91. Codex `thread/resume` deprecation notice
- **Status:** watch — re-check on each codex version change (the codex lane runs live resume L2/L3). Our resume sends `excludeTurns: true`; the risk is upstream changing `thread/resume` semantics.

### T-97. The daemon's `stopping` latch is per connection — a second `StopDaemon` on another connection does not join
- **Status:** not started · pre-existing on master (S21 3-3) · found 2026-11-10 by the review of the master merge into S25 (`bb062838` — codex and lead reviewers independently).
- **Problem:** `AgentConnections::build` (`daemon/src/agent_conn.rs`) creates a new `ConnectionCore` per connection and `ConnectionCore::new` starts `stopping: AtomicBool` at false; the `StopDaemon` arm returns `DispatchFlow::Close`, so one core never sees a second `StopDaemon`. A `StopDaemon` on another connection starts another `shutdown_all` alongside the first. The struct doc ("every field except `llm_policy` is a shared handle"), ADR-0350 decision 4 ("a second StopDaemon only joins") and the tests `a_stop_daemon_before_the_first_shutdown_signals_joins_it` / `a_stop_daemon_after_the_shutdown_signalled_only_answers_and_closes` (one core, two sessions — a shape production never builds) overstate it.
- **Harm:** none found — kills serialize on the transport lock and `run()` runs `shutdown_all` again anyway (ADR-0352). Unreachable from our own clients today (the shell runs one stop flight with joiners).
- **Next:** move the latch to a shared `Arc<AtomicBool>` on `AgentConnections` (and make the tests use two cores), or drop the "joins" claim from the doc, ADR-0350 and the test names.

### T-98. An in-flight create can outlive the single-instance guard and write the roster after it is released
- **Status:** not started · pre-existing (present at the merge base too) · rare ordering · found 2026-11-10 by the lifecycle-axis review of the master merge (`bb062838`).
- **Problem:** the `InstanceGuard` (`daemon/src/lib.rs`) drops when `run()` returns, but `#[tokio::main]` then drops the runtime, which waits for running `spawn_blocking` work — the `SpawnByCwd` / `SpawnProfile` / `Spawn` creates (`connection_core.rs`). A create not yet inserted when the second `shutdown_all` ran finishes after the data-folder lock is released, and its roster writes (last failure ADR-0172, the `auto_restore` raise, the notice fingerprint record) land then. A daemon started in that window (ADR-0352 decision 2 does not hold back 「데몬 켜기」 during a stop) could load `agents.json` and have it overwritten by the old process. The child itself still dies with the old process's Job.
- **Doc gap:** ADR-0352's "the single-instance guard holds `daemon.json` for the daemon's life" and the `lib.rs` comment hold for `run()`'s life, not the process's.
- **Next:** drain or refuse in-flight creates before the guard drops (or hold the guard until the runtime is gone); fix the ADR-0352 wording either way.

### T-99. A spawn that arrives while the daemon is stopping leaves an asleep agent with a last-failure mark
- **Status:** recorded, not planned — not refused under 「Block only the minimum」 (a misleading mark breaks nothing).
- **Next:** only if it bites — refuse creates once `shutting_down` is set, or skip the mark when the kill came from shutdown.

### T-106. S25 step 7 asset-library — review findings recorded, not fixed
- **Status:** recorded, not planned (user 2026-11-12: more conditions leave more room for bugs). Each unit's commit message lists them (P5 `4d920305` · P6 `72effa1d` · P7 `0525a5b5` · P8 `f42d8538` · P9 `d445f03e`); child TRD `trd-asset-library.md` §13.
- **Next:** revisit one only when a real case shows.

### T-117. S25 step 9a library edit — review findings recorded, not fixed
- **Status:** recorded, not planned (user 2026-11-19: 「그냥 미뤄.」). Found by the step-9a code reviews; the U3 (`6aae4b76`) and U4 (`bda7d849`) commit messages list them. Step-9a TRD `docs/process/S25-preset-library/trd-library-edit.md`.
- **Findings** (all in `crates/engram-dashboard-asset-library/src/`; code reading, none reproduced):
  - U3 `agent_edit.rs` `agent_edit`: every agent-preset edit stats the library root before its change, even when the agent has no library preset (the stat is used only when one is attached). A root on an unresponsive share delays that edit by up to `IO_LIMIT` (5 s); outside every lock, so no other request waits. Fix shape: stat only when a library preset is attached — known only inside the change, so the order changes. Re-judge when step 10a routes the commands.
  - U3 `lib.rs` `plug_profile_edit`: the second-plug branch (warn, ignore) has no test; production plugs once.
  - U4 `relink.rs` part (b): the "other missing targets" judgement covers items and folders, the tests only items (coder's note, fix round 1).
- **Re-judged at step 10a (2026-11-20):** the root stat on every agent-preset edit stays as is (step-10a TRD B16).
- **Next:** revisit one when a real case shows; otherwise none.

## Minor feature · cleanup

### T-159. Tracking-number collisions across branches
- **Status:** decision pending (user) — the allocation rule.
- **Open question:** allocate T numbers like S numbers — the max across all refs + 1 (`docs/handbook/branch-commit.md`) — so branches stop colliding. Meanwhile master is canonical and a branch renumbers its colliding items when it merges (done for S37: T-115..T-131 → T-171..T-187).

### T-158. GitHub Actions Node.js 20 deprecation — bump the pinned actions
- **Status:** Not started · recorded 2026-12-02 by the tracking audit (S50).
- **Problem:** `actions/checkout` (pinned `11d5960a326750d5838078e36cf38b85af677262`, v4.4.0) and `actions/setup-node` (pinned `49933ea5288caeca8642d1e84afbd3f7d6820020`) target Node 20; GitHub now forces Node 24 (annotation on cross-platform run 46786347018, 2026-12-02).
- **Where (2026-12-02):** `.github/workflows/ci.yml` — `checkout` at lines 109 · 474 · 1722 · 1818, `setup-node` at 1702 · 1726 · 1964; `.github/workflows/cross-platform.yml` — `checkout` at 39 · 102, `setup-node` at 106. These are the only two workflow files.
- **Next:** bump each pin to a release that targets Node 24 (keep the full-SHA pin + version comment style) and run CI and the cross-platform probe.

### T-156. Observed only — judgment deferred
- **Status:** observed only — a judgment (often an ADR) closes each line.
- **Gate regexes miss other name forms** — the `replay_flight` purity gate (`ci.yml`) and transport gate ③ (`crates/engram-dashboard-transport/src/lib.rs` header) look only for `<name>::`; aliases, final-segment imports and multi-item groups pass (same kind: the base header's grouping limit, platform gate 6). Method undecided (forbid `use <name>` · expand groups · compiler check). Both places point here.
- **`TERM` is not set** — claude inherits or guesses; no problem seen.
- **The app vanished by itself** right after deleting a profile assigned to a live slot (2026-08-20); not reproduced.
- **Two lines of `main_loop` are uncovered** — the replay event apply call and the dispatch of its returned command.
- **No test for incarnation registration before the first signal.**
- **Two serialized types without a shape gate** — `PtyEvent` (agent `types.rs`) · `InjectionRecord` (daemon `experiment/record.rs`).
- **Replay re-sends a focus report to the live agent** — every replay sent `ESC[O` ×3 to stdin (claude v2.1.280); guess: the rewound output re-enables `ESC[?1004h`. No visible harm; fix direction undecided.
- **Every layout snapshot redraws all area bodies** — the `SlotBody` memo compares `node` by reference; fix = `node.id` + `content` compare or structural sharing. No cost measured.

### T-155. The QA procedure doc is a CI test input — decouple it
- **Status:** waiting for trigger — the end of the QA skill work (user 2026-09-26).
- **Problem:** `src/util/launcherWiring.test.ts` reads `.claude/skill-bindings/qa.md` and asserts its build commands (ADR-0137); the CI path filter re-includes that file (ADR-0232 decision 1).
- **Candidate:** move the GUI-measurement prep commands into a `scripts/` script that `qa.md` calls and the test checks; keep the check "every documented build path calls that script" (from incident `473e82f`); then drop the `ci.yml` re-include (new ADR).

### T-154. Naming · records — `epoch` rename and leftover `epoch` semantic errors · ADR-0058 premise
- **Status:** waiting for trigger — a naming pass. Find ADRs by number (file names changed in S43).
- **`epoch` rename — deferred:** it is an unordered incarnation tag; 885 code identifiers + ~1000 prose sites (2026-08-21). TS cannot detach a property name from the wire key, so a partial rename splits the vocabulary. The wire key stays `epoch` even on a retry — an old build missing the key moves the registry aside as `.corrupt` (ADR-0163 decision 5).
- **Leftover semantic errors (ADR-0163 / ADR-0164):** ADR-0084 names a nonexistent `bump_epoch` (real = `epoch_for_spawn`) and requires "new > dead", which ADR-0163 decision 2 forbids; `docs/process/S17-llm-control-surface/spec/trd.md` tells callers to compare sizes; messaging comments in `ledger.rs` · `service.rs` · `mailbox.rs`; test names in `src/api/protocolClient.test.ts` and `reactivate_after_kill_bumps_epoch` (cited by ADR-0127); `src-tauri/bindings/` drift seen 2026-08 — re-check after regeneration.
- **ADR-0058's premise is false, the decision stands** — the daemon launches claude, not a shell; its anchors point at old files (the guard is now `src-tauri/src/layout/apply.rs`). Amending or retitling an ADR is a user decision.
- **ADR lint recommendations:** ADR-0016's partial discard has no reverse link; the `// ADR-0027` anchor in `src-tauri/src/tray/mod.rs` points to a discarded decision.

### T-153. Gate scope-escape check — a move can take files out of a path-scoped CI gate
- **Status:** decision pending (user) — where the rule goes: the ADR trigger wording · a `ci.yml` gate · the qa binding.
- **Problem:** source-scan gates scope by path; a file moved out of the path makes the gate pass with 0 matches (happened twice in the ADR-0175 work).
- **Candidates:** widen the trigger to "a new crate, or a move out of a gate's scope"; check = per gate path, compare the tracked files it covers before vs after the move.

### T-152. Doc drift — ADR-0175 factual errors · unused `tracing-subscriber` in the daemon manifest
- **Status:** Ready to start. Size small–medium. Moved from the former todo list (2026-12-01).
- **Five factual errors in the ADR-0175 body** — which five was never written down; the first step is to build that list.
- **Unused `tracing-subscriber`** in `crates/engram-dashboard-daemon/Cargo.toml` — still declared, 0 uses in the crate (rg 2026-12-01). Removing it changes the manifest → build check.
- **`v0.3.0/chore/misc` is abandoned** — do not reuse it or merge it: it forked before ADR-0175 and conflicts with master's `.claude/skills/` removal. Its unique content was moved to the skill source on 2026-08-26; the branch is kept (no branch deletion convention).

### T-144. Agent list row glyph `aria-label` reads the raw status in Korean mode — intended?
- **Status:** question for the user · found 2026-11-30 by the S44 coder; not a table value.
- **Case:** `src/components/agent/AgentList.tsx` sets the row glyph's `aria-label` to `data.status` outside the pending phase, so a screen reader hears the raw status vocabulary (`Running`, `Reserved`) even when `ui.language` is Korean. The comment above it says 「The heard name stays the state vocabulary as is」 (the failure reason lives in the row `title`; machine reading uses `data-agent-glyph-shape`), which reads as a deliberate choice, but it does not say whether the untranslated word is meant in Korean mode (ADR-0372 · 0373 added the Korean UI language).
- **Question:** is the raw state vocabulary in Korean mode intended? If not, label it through `t()` with a key per status in `en.ts` and `ko.ts`, keeping the comment's reasons.

### T-143. The live codex/claude test lanes write into the user's real `~/.codex` / `~/.claude`
- **Status:** idea.
- **Problem:** `codex_launch_live` and the `codex_` / `claude_` tests of `launch_kits_live` run the real CLIs against the user's state folders, leaving sessions in `~/.codex` and `~/.claude/projects/`.
- **Next:** run them with an isolated `CODEX_HOME` / `CLAUDE_CONFIG_DIR` per run — check how the login carries over first.

### T-107. S25 step 7 asset-library — test names that overclaim, placements no test pins, two log lines not reworded
- **Status:** Partly done — (5) done by S38 (the English log batch; no Hangul left in `gate.rs`); (1)–(4) remain, e.g. `validate.rs` ~250 `check_skill_runs_the_port_with_the_library_parser` is still unrenamed (checked 2026-12-02) · found by the step-7 code reviews and QA (child TRD `docs/process/S25-preset-library/trd-asset-library.md` §13).
- **Problem:** (1) `validate.rs` `check_skill_runs_the_port_with_the_library_parser` promises more than it proves (its doc says so — P4 review, batched); (2) the `listed_at` real-`FsStore` test in `store.rs` survived its mutation in P5 QA — the order is caught by two other tests, its comment says so, the name should say what it pins; (3) P9: the merge test cannot prove the handed-off job waited on the held write lock (P7's blocking write is unchanged); (4) P9: folder-instruction placement for a folder in a nested preset (it goes right after the nested preset's own lines) and for a folder repeated across presets is not pinned by a test (round cap); (5) P9's log wording pass (user 2026-11-13 — `docs/reference/logging-conventions.md` 「Format」) did not reach two P7 debug lines in `gate.rs`: 「라이브러리 늦은 합치기: 읽은 뒤 세대가 움직여 버렸다」 (the late merge) and 「라이브러리 훑기: 훑는 사이 변경 세대가 움직여 다시 훑는다」 (the scan retry) — found by the step-7 doc-pass review.
- **Next:** rename (1) and (2); add the two placement tests (4) — test-only follow-ups. (5) is done (S38).

### T-92. The codex real-terminal cwd guard repeats the cmd metachar set
- **Status:** not started · found 2026-11-10 by the S25 step 6 code review (the cwd-guard delta).
- **Problem:** `backend/codex/cmdline.rs` `cwd_reaches_codex_unchanged` (in `launch.rs` until S25 step 7 P2 moved it into one helper shared by `materialize` and the port's `working_folder_blocks`) writes `& ^ | < >` as a literal instead of using the platform `CMD_UNSAFE_CHARS` (`crates/engram-dashboard-platform/src/shell.rs`), so a change to the platform set (e.g. `!` — T-101) would not reach it. There is also no separate test row for `>`.
- **Next:** expose the set (or a space-aware helper) from `platform::shell` and use it in the guard; add the `>` row.

### T-93. The codex live test L5 leaves its temporary folder on every run
- **Status:** not started · found 2026-11-10 by the S25 step 6 QA (main recycled the leftovers by hand).
- **Problem:** `crates/engram-dashboard-agent/tests/codex_launch_live.rs` L5 cannot remove its temporary folder when the test drops it — os error 32, a codex child process still holds it. Each codex-lane run leaves one folder under the temp directory.
- **Next:** wait for (or kill) the codex child before the cleanup, or retry the removal briefly.

### T-119. A JSON array argument from Windows PowerShell 5.1 loses its inner quotes
- **Status:** not started — pre-existing.
- **What:** `engram preset.add --items '["rules/a.md"]'` from PowerShell 5.1 reaches `engram.exe` as `[rules/a.md]` and is refused `BAD_ARGS`; Git Bash passes it. Every list argument the help teaches is affected; an agent whose shell is PS 5.1 hits it.
- **Options:** accept a bracketed list without quotes for string arrays · a PS-safe spelling in the help · arguments from a file / stdin.

### T-118. Improve the agent priming's content
- **Status:** decision pending (user) — trigger fired (S25 merged).
- **What:** rewrite `builtin/instructions/priming.md` (step 10a only translated it). Weigh the codex terminal command-line bound on its length (asset-library `builtin.rs` test).

### T-116. Drop the CI Hangul check once the English habit has settled
- **Status:** decision pending (user) — trigger fired (S25 merged). The note was light (user 2026-11-19: apply early, drop later).
- **What:** the `gates` step 「Hangul check」 (`node scripts/check-hangul.mjs`, ADR-0383); removing it amends ADR-0383.
- **Weigh:** keeping it costs `hangul-ok` markers; dropping it loses the only guard against Korean code text from Korean briefs. Count how often it fired first.

### T-100. CLAUDE.md 「최소한만 막기」 — add the follow-up rule
- **Status:** Decision pending (user) — trigger passed: CLAUDE.md was revised since (e.g. `0527f0bc`, `cdd8aa09`, `25e10274`) and the sentence is still missing (checked 2026-12-02). Original: record it as feedback, do not edit CLAUDE.md now (user 2026-11-10).
- **Proposal:** append to the 「설계 원칙」 line 「최소한만 막기」 (added in `9969ac60`) the sentence 「그 밖의 막기는 실제로 불편이 생기면 그때 더한다.」 — from the user's follow-up 2026-11-10 「일단 너무 막지 말고 추가로 막는건 실제로 불편하면 막자고」.
- **Next:** when CLAUDE.md is next revised, ask the user once and add it.

### T-71. Do not point at tracking numbers — just delete when resolved
- **Status:** to do — later as an issue (user 2026-10-19). Conflicts with today's header rule (archive a resolved item that is pointed at).
- **To do:** ① rule: code and documents do not point at tracking numbers (tracking → code · docs, one direction) — in the header and CLAUDE.md ② replace the references in other files with the ADR · research · code anchor (ADR bodies are append-only — decide separately) ③ then clear `tracking-archive.md`, not before ④ CLAUDE.md is load-bearing → `/review doc`.

### T-70. Criterion for guessing the version ahead of a branch — 0.5.0 side if it is a feature
- **Status:** to do — later as an issue (user 2026-10-19). Moot if T-60 is adopted.
- **To do:** ① a rule for the branch version (e.g. `feat` = next minor · `fix` · `docs` · `chore` = next patch — SemVer practice) ② what to do when the released number differs (keep the branch name) ③ CLAUDE.md is load-bearing → `/review doc`.

### T-69. Step number convention — prefix for minor commit titles
- **Status:** partly done — each new topic gets an S number (CLAUDE.md 「Branches and commits」). Left: the prefix for commits on a miscellany branch; `docs/handbook/branch-commit.md` waits on this item.
- **Options:** `misc:` (session recommendation) · the last S number at that time (looks tied to another topic).

### T-68. Localization — the whole app in another language
- **Status:** partly done — S35 (`36a055da`): English source + Korean table (`src/i18n/`), `ui.language`, two-language shell words (`src-tauri/src/ui_text.rs`).
- **Left:** ① count hardcoded screen strings outside `t()` ② daemon reasons and warnings as code + arguments the screen translates ③ language policy for the CLI and `/control/help` ④ merge the shell's tab-name word table (`word` in `src-tauri/src/layout/tab_name.rs`, ADR-0301 decision 2) with the web i18n.
- **Not translated:** user files and folder names, format words inside files, command names. Rule for new screens: S25 PRD R49.

### T-61. Third-party library wrapping criterion — check existing code against it
- **Status:** waiting for trigger — the next refactoring round (user 2026-10-14). The criterion lives in `.claude/skill-bindings/code-conventions.md` 「설계」.
- **To do:** check existing code against it — e.g. react-arborist is used only in `src/components/agent/AgentList.tsx` (leave it; make a shared component when the library tree uses it a second time). Basis: `docs/research/third-party-wrapping-criteria-survey-2026-10-14.md`.

### T-60. Strip the version prefix from branch names, and view version bundles by tag
- **Status:** waiting for user decision (2026-10-12: fix later). Until then follow `v<next release>/<type>/<slug>`.
- **Problem:** the convention guesses the next release when cutting a branch; the guess was wrong twice. General practice names branches by topic and decides the version when shipping.
- **Next:** change `docs/handbook/branch-commit.md` to branch = `<type>/<slug>`, miscellany = `chore/misc`, bundle = tag basis (`git log --first-parent --merges --oneline <old tag>..<new tag>`; not yet shipped = `git branch --merged master --no-merged <latest tag>`); `/review doc`. Lost: per-release folder grouping in git GUIs.

### T-51. Persist slot view mode overrides (formerly P3e)
- **Status:** deferred (user 2026-10-07) — trigger = a real need for a manual view mode to survive a restart. Today `renderModeOverride` is per-window frontend memory.
- **If revived:** reopen the design memo in `docs/process/S21-storage/trd.md` §6-0 「슬롯 보기 모드」 (place, wire change, write path, ADR-0056 stamp, ADR-0035 exception list); ask again which values to keep (F19).

### T-43. Make claude tool results neutral events too — clear the frontend's vendor-shaped parsing
- **Status:** deferred (main 2026-09-27).
- **Problem:** claude's `tool_result` arrives as a whole user block and `src/components/slot/StructuredTextView.tsx` parses that vendor shape for the error bit — a leak against 「Backend extension」; codex uses `ToolResult`.
- **Next:** decide whether the claude translator also emits `ToolResult` (frontend parsing as fallback) and whether to move the content into a neutral field; measure the ring cost (claude sends a result per call). Basis: `docs/process/S21-chat-ux/trd.md` §4-7.

### T-27. Shape of the shell logic separation
- **Status:** waiting for user decision (structure only). The shell unit suite runs as `cargo test -p engram-dashboard --test lib_unit` (local, workspace, CI).
- **Undecided:** ① whether and how to split shell logic into a crate (ADR-0012; the motive now is only compiler-enforced dependency direction — 78% of shell lines have no `use tauri`, measured 2026-08-23) ② whether a `cargo check --all-targets` CI gate is worth it ③ whether the `app: None` short-circuit fix needs an ADR. Basis: ADR-0174 · `docs/refactoring/shell-crate-boundary-survey-2026-08-23.md`.

### T-23. The human · script command-line surface for daemon control has become 0
- **Status:** waiting for user decision — not urgent (the screen is the credential, user 2026-08-12). Needed for headless Linux (T-174).
- **Problem:** `engram` needs the per-agent `ENGRAM_TOKEN` issued at spawn, so a shell has no control verbs (ADR-0132 decision 1); `scripts/engram.mjs` remains as a credential-free PoC, a second entrance.
- **Next:** if revived — an admin mode reading `daemon.json`, or a separate human credential from the daemon; that decides `scripts/engram.mjs`.

### T-17. Include GUI measurement in CI — there is no registered scenario
- **Status:** deferred — `scripts/cdp.mjs` has `shot` / `eval` / `info` only, no suites (ADR-0131 open ③).
- **Before it:** whether the runner has WebView2 and opens a window headless (unmeasured); whether to adopt a Tauri WebDriver tool (unresearched). Of 9 desktop apps surveyed, only 1 runs GUI E2E on every PR.

### T-16. The frontend exit decision conflicts with the invariant + no generation filtering
- **Status:** decision pending (user) — circular prerequisite with T-32. User 2026-08-11: keep the invariant, fit the code to it.
- **Symptom ①:** the invariant is "the frontend does not judge terminal from `status_changed` — use `agent-list-updated`" (ADR-0005), but `agentStore.onStatusChanged` writes the status onto the roster entry and slots derive `agentGone` from it. Options: tighten the ADR-0005 wording vs replace the source.
- **Symptom ②:** the status event carries the incarnation marker but `eventBus` drops it (ADR-0007). A filter was tried and reverted (2026-08-26): it over-trusts the roster, whose frames are dropped by design for slow consumers (`broadcast_text` in daemon `link/server.rs`), so a stale roster would hide a live slot.
- **Pitfall:** slot tests set `agents` directly (e.g. `RichSlot.test.tsx`), so green tests do not prove a store-layer filter. **Next:** T-32 first.
