# S37 TRD — PC-link follow-ups (batched questions 2026-12-09)

- Status: draft 2 · 2026-12-10 (user decided PRD O6 = A: the accept-new window is removed) · before PRD+TRD review · canonical ADRs: ADR-0463 (switch and methods — amended) · ADR-0466 (accept-new window — superseded here) · ADR-0468 (approval route — amended here) · ADR-0465 (LAN name — d4 amended) · ADR-0474 (shell peer cache — to Accepted) · ADR-0462 (settings slot — d3 amended) · ADR-0484 (shared Modal, guard) · ADR-0394 (approvals) · ADR-0310 D9 · ADR-0346 d5 (log budget) · ADR-0446 (failure reporting) · ADR-0372 · ADR-0373 (UI text) · ADR-0398 (no migration before a release).
- PRD: `prd-pc-link-followups.md` (draft 1). Parent: `trd-pc-link-ui.md` (§7 "Batched questions decided 2026-12-09" — fixed). Conventions: `docs/research/pc-link-followups-conventions-2026-12-10.md` ("research §n") · `docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md` ("survey finding n").
- Code claims were read on this branch at `c5c3ca25` (S59 merged); claims marked **(unverified)** were not.
- Reference file this work fixes: `docs/reference/architecture.md` "Frontend rules" (a slot with unapplied edits guards its close) and "Windows" (a popout's close request may be held while its page holds unapplied edits). `docs/reference/structure/peer-link.md` sentences this step makes wrong move into code comments and leave the doc (TRD-UI M13).

## 1. Scope and PRD relation

| PRD | What | Unit |
|---|---|---|
| R7 – R9a | incoming-card machinery and the accept-new window removed; knock rows always listed with a bounded ring; `peer.ignore` | U1 (daemon · protocol) · U4 (frontend) |
| R12 – R13 · R19 – R21 | T-204 subscription order + route grace; T-205 serving gate; F4 – F6 | U2 |
| R11 | particle helper (Rust + TS) and its sites | U3 |
| R14 · R15 | T-206 popup answer token; T-207 closed by U1 / U4 removals (no design of its own) | U4 |
| R1 – R6 | batch Apply, leave prompt, pending registry in the shell | U5 |
| R16 – R18 · R22 | add / edit dialog fixes F1 – F3, F7; peer command deadline | U6 |
| R10 | English copy | U7 |
| — | T-200 · T-202 · T-203 flakes | separate piece, already in progress (another worker) — no design here |
| — | review of `ea26d379` (two peer-runtime tests: `every_frame_is_checked_against_the_list_and_stray_answers_are_dropped`, `resync_requests_are_answered_at_most_once_a_second`) | bundled into this step's code review |

M3 (popup engage rule) is resolved by S59 (ADR-0484); nothing here.

## 2. Module boundaries

- **daemon `link/peer/`** — `accept.rs` is deleted (the window, its generation, deadline, first-pairing close, card admission). `gate.rs` keeps one log budget for every refusal (ADR-0310 D9, ADR-0346 d5) and records a row for every refused unknown PC not ignored this run; the change ring moves out of the log budget into a separate network ring limiter (§4-4) shared with the nearby list. An ignored set (ID → nothing, until the daemon restarts) sits beside the rows under the knocks lock. `approvals.rs` loses every incoming and `acceptNew` branch. `commands.rs` loses `peer.acceptNew`, gains `peer.ignore`. `runtime.rs` loses the window plumbing and gains the serving gate (§4-3).
- **daemon `ask_user.rs`** — loses `QuestionClass` (it served only `incoming`: `approvals/text.rs` sets `Any` everywhere else — read). The app picker and pacing stay for agent and system questions.
- **daemon `peer_state.rs`** — per-entry subscription order and the route grace (§4-2).
- **protocol `peer.rs`** — `PeerState.accept_new` and `PeerStateAcceptNew` leave; `incoming` and `acceptNew` leave the kind vocabulary (doc only — kinds are words). ★No `PROTOCOL_VERSION` bump★ (§7 D6).
- **base** — `ko::particle` (pure, Hangul and digits only; no dependency). Consumers: daemon `approvals/text.rs`. The frontend has its own TS twin in `src/i18n/` (two languages, one rule table tested against the same cases).
- **shell** — a pending-edits registry per (window label, slot id), written by the page through one Tauri command; read by the popout close-request branch (`lib.rs`), the tray Quit / Close windows confirmations, and the bus layout / window commands that remove or replace a slot (§4-1). The shell never sees the edits themselves.
- **frontend** — `useNetworkDrafts` becomes a per-window store keyed by slot id (survives a remount in the same window); one leave guard (`confirmDiscard`) on the shared `Modal`; `agentClient.peerCommand` gains the client deadline; `peerStore` loses `acceptNewAnswered`; `ApprovalPopup` holds answers by token; the PC tab loses the accept-new row.

## 3. Data shapes

### 3-1. Wire (protocol v11, never shipped in a `v*` tag — `ae329afb` is not an ancestor of `v0.4.0`, checked)
- `PeerState.accept_new` (and the `PeerStateAcceptNew` binding) removed; `peer.list` likewise (the one-shape rule).
- `peer.acceptNew` removed (bus declaration, agent policy rule, gated-request branch, answer row; frontend `peers.acceptNew`; help text). Peer catalog version +1 (with `peer.ignore` below).
- `requests[].kind` no longer carries `incoming` or `acceptNew`; `requests[].popup` stays (agent and system questions).
- `knocks[]`: unchanged shape (id, name, count, times); every refused unknown PC not ignored this run, at most `MAX_KNOCKS` (32, least recent first — `gate.rs`, read), forgotten when added (`Knocks::forget`, read). Addresses are not added — the frontend shows the `nearby` addresses of the same ID (the gate sees only the key: `accept_if: Fn(&[u8; 32])`, read), and `peer.list` already gives both lists (failure rule e holds).
- New `peer.ignore --id <ID>` — open to agents (it narrows); removes the row and ignores that ID until the daemon restarts; answers `ignored: true`, or `NOT_FOUND` when no row has that ID. Adding the PC later (`peer.add`) drops it from the ignored set. Frontend `peers.ignore` (`humanOnly`, `commands/peerCommands.ts`). Command name per `docs/reference/llm-command-conventions.md` **(unverified — not read this draft)**.
- `peer.deny --stop_asking` stays: agent requests ("Deny & don't ask again") and the adopt question use it (`peerUi.tsx` third button, `peer-link.md` — read); only its incoming meaning goes.

### 3-2. Persisted
- None new in the daemon (rows and the ignored set: memory; the ignored set is bounded by `MAX_IGNORED` 256, oldest dropped — only a human or agent action adds to it, never the network).
- Shell pending registry: memory only, cleared with the window.
- Frontend drafts: memory only (per-window store); never in `state.json`.

## 4. Flows and concurrency

### 4-1. Batch Apply and the leave guard (A)
- Block = the four method switches + relay URL + fixed port + lookup URL. A switch flip or a typed value changes only the draft. Apply sends one `peers.setNetwork` with every field that differs from its saved value; the daemon merges, checks and saves it in one store step (`PeerStore::patch_network`, `peer-link.md` — read), so one restart at most. A refusal shows inline at the block and keeps the drafts (failure rule a). Reset drops the drafts. ★Apply carries the turn-on hold★ when the pending set turns a method on (the hold the method switches had — ADR-0463 d4); Reset and Apply of a turn-off never hold.
- A draft remembers the saved value it started from and goes when that value moves elsewhere (kept from U4a). The ② name keeps its own Save outside the block (§7 M1).
- Master switch: instant, outside the block, never blocked by drafts; it starts the methods as saved.
- ★Drafts live in a per-window store keyed by slot id★ — a remount in the same window (a dock move inside it, a re-render of the layout) keeps them; whether a dock move remounts today is **(unverified)**, the store makes it irrelevant.
- ★Leave = anything that removes the slot from this window or switches its settings tab.★ The page reports "slot S has pending edits" to the shell whenever the block's dirty state flips (one Tauri command, window label from the caller).
  - Person, in the page: settings tab choice (`SettingsSlot` `choose`), `slot.close`, `tab.close`, `window.close` (the web title-bar ✕ — architecture "Windows": window buttons call registry commands; the exact caller **(unverified)**), slot-menu content replacement, a drag to another window. Each runs `confirmDiscard(slots)` before its command when a listed slot is dirty: shared `Modal`, no guard (the person just acted — ADR-0484 d3), focus on [Keep editing], Esc = Keep editing (research §1.2 item 7). Discard drops the drafts, clears the report, then runs the command.
  - Person, outside the page: a popout's OS close request (Alt+F4, taskbar). Today the branch removes the model at once and "a popout's close request is never reverted" (`lib.rs` `CloseRequested` comment and its QA check `rg "prevent[_]close"` = 1 line — read). New: when the registry lists that window, the branch calls `prevent_close` ★before★ any model change and emits `close-blocked` to that window; the model premise holds (nothing removed on a held request). The page answers `close_prompt_shown` within 2 s or the shell clears that window's entries and closes it on that request (a hung page never pins a window). [Discard] closes through `window.close`. The QA check becomes 2 lines.
  - Tray Quit and Close windows (ADR-0460): the quit confirmation (`tray/quit.rs`, `ui_text::quit_confirm_text` — read) gains one line when the registry is not empty; Close windows' confirmation, if it has one, the same **(unverified — not read)**. No second prompt (PRD O4).
  - Main's ✕ hides (ADR-0026, read): the page stays, the drafts stay, no prompt.
  - Agent / bus: shell layout and window commands that would remove or replace a listed slot, or switch its settings tab (`layout.setSlotContent`, `settings.open --tab`, `tab.close`, `window.close`, dock moves), answer `CONFLICT` "the PC connection tab has changes that are not applied — the person applies or discards them first", nothing changed (failure rule b, e). The same check in the frontend registry for a non-human `__engramCmd` call.

### 4-2. Peer-state order (T-204) and the route grace
- ★A subscriber gets only copies built after it subscribed★ (T-204): the hub numbers its builds; `replace` stamps a newly subscribed entry with the current number; `send_once` takes its number before the build and sends only to entries stamped earlier. A new subscriber gets the next build (`replace` already nudges — read). Today `send_once` reads targets after the build on purpose ("a connection that subscribed meanwhile gets this copy too" — read): that is the T-204 path, removed.
- ★Route grace★ (TRD-UI §7 Open "reconnect vs the popup"): `detach` of the last subscribed connection does not reroute at once; the hub keeps `takes_questions` true for `ROUTE_GRACE` (5 s, PRD O9) and reroutes when it ends without a new subscription. An explicit `PeerSubscribe { subscribed: false }` (UI unloaded — `peer_watch`, read) reroutes at once. App quit from the tray stops the daemon too (Q11), so the grace never delays a quit. ADR-0468 d5 is unchanged for a real drop.
- ★T-207 leaves with the window★: both of its paths go through `acceptNewAnswered` (a pre-open broadcast discarding the confirmed answer; a read in flight replacing the answer's window — `peerStore.ts`, read), the only place an answer writes into the store (`commands/peerCommands.ts` — read). With `peer.acceptNew` gone nothing of T-207 remains; the store's counter rule for `read` vs broadcast stays as it is (a broadcast built before a read but delivered after it can show the older state until the broadcast its change already rang — the final state is right). So no `revision` field (draft 1's D4 dropped).

### 4-3. Endpoint start vs switch-off (T-205, F5, F6)
- Today: `bring_up` binds (the accept driver and the gate run from here), subscribes to LAN events, re-checks `want` against what is published, then installs `Running`, re-arms the book and dials with the **pre-bind** `published` (`sync_nodes(published)`), then publishes `Up` (read). A PC removed during the bind is dialed once; links the gate admits before the install are served by a start the settings no longer want.
- ★Serving gate★: `Core` holds `serving: AtomicU64` = the epoch allowed to act. The store's publication (`Core::publish`, under the `published` write lock — read) clears it when the new `want` differs from the running one. After the bind and the LAN subscription, `bring_up` takes the `published` read lock for three steps only — one fresh read, the `want` check, `serving = epoch` — and releases it before the install, the re-arm and the dials, which use that fresh read (no lock held across the book or the registry; `publish` already holds the store lock when it takes the write lock — read — so holding the read lock longer would add an order). The gate refuses every PC and `PeerDialer` dials nothing unless `serving` equals its epoch. So a change published before the check is seen by it (nothing starts), and one published after it clears `serving` under the write lock and stops accepts and dials at once, before the actor's teardown runs.
- F5: the bind-error branch re-checks the published `want` like the success branch; moved → no `EndpointError::Bind` published, the quick-retry count kept, decide again.
- F6: a test — settings change while the bind is held (`bind_hold`, read), the endpoint stays enabled, the replacement bind fails once → quick retry (no error shown), then `Up`.

### 4-4. Knock rows (B) and the network ring
- Gate: listed with `mail` → pass. Else refuse at once (unchanged); log by the one budget — the first refusal in a `LOG_WINDOW` (60 s) is logged, the rest folded into the next line (`gate.rs` head, read; ADR-0310 D9 per-kind batches, ADR-0346 d5 repeated identical failures) — unchanged. If the ID is not ignored this run → record or refresh its row (bounded `MAX_KNOCKS`).
- ★Rows reach the app through a ring limiter, not the log budget★. Today the change signal rides the log line: one ring per `LOG_WINDOW` plus one trailing ring at its end (`PeerCore::gate`, `Knocks::trailing_due` — read), so a second PC's first attempt can take up to 60 s to show; the "every refusal rings while the window is open" path (`runtime.rs` gate, read) leaves with the window. New: a refusal that adds a row or changes one (count, last time) asks a `NetRing` limiter (pure, manual clock in tests) to ring: it rings at once if the last network ring was ≥ `NET_RING_MIN` (2 s) ago, else it arms one trailing ring at that mark (once, however many asked). So knock rows show within 2 s, and the network — any number of PCs or rotating keys — drives at most one peer-state build per 2 s and one log line per 60 s. A refusal of an ignored ID asks nothing.
- F4: the LAN handler asks the same limiter instead of calling `bump` per batch (`runtime.rs` LAN handler, read) — one network budget for knocks and nearby (TRD-UI §4-4's "trailing window" kept in shape, with the 2 s mark instead of 60 s).
- Row lifetime: until the PC is added (`forget`), evicted (least recent first past 32), ignored, or the daemon restarts (memory). No window, no generation, no close-time clearing.
- [Add] → the add dialog prefilled (unchanged path; full grouped ID, its [Add] held after opening — ADR-0465 d4, ADR-0484 d3). [Ignore] → `peers.ignore` → `peer.ignore`.

### 4-5. Approval popup answers (T-206)
- Each answer gets a token (a counter in `ApprovalPopup`); `answered = { request, token, outcome: pending | failed(notice) }`. A reply settles only its own token. A failed reply keeps `answered` with the notice: while the row is listed the dialog shows the refusal with its buttons (answer again); once the row leaves it shows the refusal with ✕ = Close. A success clears it. Today `settled` compares the request id only and a failure with the row still listed clears `answered` (read).

### 4-6. Add / edit dialogs (F1 – F3, F7)
- F1: a phase change holds (HOLD_MS, `useHold` keyed by phase — the key already holds the phase, read) every button whose spot held a different action in the last phase: Close → Cancel (adding → connecting), Add → Try again, Cancel → Close. A button that keeps its action keeps working.
- F2: `down` is left when the pushed `endpoint` is `up` again and the added PC is still listed → `connecting` with a new wait (`bring_up` re-arms and dials listed PCs — read). Q6 ([Close] only while down) unchanged.
- F3: `agentClient.peerCommand` rejects after `PEER_COMMAND_DEADLINE_MS` (10 s, PRD O8) with a timeout error; a late reply is dropped. The add dialog on a timed-out `peers.add` reads the list: the PC listed → the existing "stays listed" outcome with [Close] (no token, so no [Cancel]); not listed → the form with "Engram did not answer in time." and [Try again] / [Close]. Timed-out `peers.redial` / `peers.remove` → the same message in their phase. [Close] (keeps whatever landed) replaces the disabled [Cancel] while adding; Esc and backdrop stay off while busy (Q9).
- F7: `lead()` tests containment against the `Modal` box (`boxRef` — the element that scrolls, read) instead of the inner content box, in both dialogs.

### 4-7. Korean particle (D)
- Rule = research §4.2: last character after dropping closing marks (」 ” ’ ) ]); Hangul syllable → final consonant (ㄹ → 로); digit → Korean reading (finals on 0 1 3 6 7 8; ㄹ on 1 7 8); else pair form.
- Frontend: in Korean only, `t()` interpolation rewrites a particle that is attached to a substituted value (only closing marks between) and followed by a space, punctuation or the end — so ko.ts text stays as written (`「{name}」로`, `「{name}」를` — read). A test lists every ko key where the rewrite fires, so a new site is reviewed.
- Daemon: `approvals/text.rs` sites `PC {}를` (add heading), `{}은(는)` (name note), `name@{old}(으)로` (rename) call the base helper (read). The incoming card's `{}에서` goes with B.

## 5. Test plan

`.claude/skill-bindings/qa.md` "돌릴 것 표": U1 · U2 · U3 = Rust source → full regression (U1 · U2 change ts-rs output → binding sync gate); U4 · U6 · U7 = frontend → full regression + GUI; U5 = frontend + Tauri command → full regression + GUI. No claude / codex lane path is touched. Shell unit tests run as `cargo test -p engram-dashboard --test lib_unit` (worker rules). QA on the managed network keeps the switch and methods off (TRD-UI §5): live knocks and links stay home checks in `docs/unverified-tests.md`.

| AC | Checked by |
|---|---|
| AC1 · AC4 | `PcConnectionTab.test` (pending switch and value send nothing; one `setNetwork` with every changed field; Reset; refusal keeps drafts; Apply held when it turns a method on; master switch acts with drafts pending; no dirty hint); GUI scene: settings popout, toggle Relay + type a URL → Apply / Reset |
| AC2 | `SettingsSlot.test` (tab choice asks), slot / tab / window command tests (human close asks, Discard proceeds, Keep editing / Esc stays); shell `lib_unit` (registry: a listed popout's close request is held and emits; an unanswered prompt closes after 2 s; unlisted closes as today); GUI scene: popout ✕ and Alt+F4 with a pending edit; main hide keeps it |
| AC3 | shell `layout_commands` (`setSlotContent` / `settings.open --tab` / `tab.close` / `window.close` on a listed slot → `CONFLICT`, nothing changed); `ui_text` quit line en/ko |
| AC5 | daemon `gate.rs` tests (a row per refused unknown PC at any time; ignored ID adds no row and asks no ring; `MAX_KNOCKS` eviction kept; the log budget unchanged — 100 keys in one window, one line); `NetRing` tests with a manual clock (first ask rings, asks within 2 s arm one trailing ring, nothing more); `runtime/tests.rs` (a knock rings within 2 s; a 100-key burst gives ≤ 1 ring per 2 s; LAN batches share the budget); `commands/tests.rs` (`peer.ignore` open to agents, `NOT_FOUND`, a later `peer.add` drops the ignore; `peer.acceptNew` unknown); `approvals/tests.rs` no `incoming` / `acceptNew` kind; `ask_user/tests.rs` without class tests; `PcConnectionTab.test` (no accept-new row; knock row: name, ID end, nearby addresses, count, last attempt; Ignore calls `peers.ignore`) |
| AC6 | `src/i18n` key tests; a test that no en string contains "pair" (case-insensitive) |
| AC7 | TS helper unit tests (+ fast-check: the pick equals the rule table for random Hangul); Rust `base` helper tests on the same cases; `koreanRender.test.tsx` (the two dialog strings); `approvals/text.rs` tests for the three sites |
| AC8 | `peer_state` tests (a build started before a subscribe never reaches it; drop + resubscribe within grace → no `route_changed`; past grace → one; explicit false → at once); `runtime/tests.rs` with `bind_hold` (switch-off published after the check → no dial, gate refuses, no `Up`; removed-during-bind PC not dialed) |
| AC9 | `ApprovalPopup.test` (old reply after remount; failure before the removing push survives it; success closes) |
| AC10 | `peerStore.test` with `acceptNewAnswered` tests removed; `peerCommands.test` without `peers.acceptNew` |
| AC11 | `AddPcDialog.test` (swap holds; down → connecting; deadline with fake timers on add / redial / remove; list read after timeout); `EditPcDialog.test` (lead with focus on the Modal box) |
| AC12 | `runtime/tests.rs` (LAN burst ring count with a manual clock; failed bind with moved settings → no `EndpointError`; F6 scenario) |

Mutation checks (qa binding "변이 확인"): the serving-gate check in `PeerDialer`, the build-number filter in `send_once`, the trailing-ring arm in `NetRing`.

## 6. Implementation units

Sequential unless noted; each ends green (full regression for its row). Every unit writes the promises it creates as comments above the code that could break them (implement binding).

- **U1 — daemon: incoming machinery and the accept-new window out, knock rows always, `NetRing`, `peer.ignore`.** Files: `link/peer/{accept.rs (deleted), mod.rs, approvals.rs, approvals/text.rs, approvals/tests.rs, gate.rs, nearby wiring in runtime.rs, runtime.rs, runtime/tests.rs, testing.rs, commands.rs, commands/tests.rs}`, `ask_user.rs`, `ask_user/tests.rs`, `peer_state/tests.rs` and `agent_conn.rs` fixtures, protocol `peer.rs` + `lib.rs` doc (v11 not-a-reason lines) + `bindings/` (`PeerStateAcceptNew.ts` deleted), shell `daemon_client/peer_cache.rs` + `connection/tests.rs` fixtures, `prompts/engram-help.md`. F4 lands here (the limiter is built here). The frontend compiles against the type only. Removal list: §7.
- **U2 — daemon: order and lifecycle.** T-204 (`peer_state.rs` + tests), route grace, T-205 serving gate, F5, F6 (`runtime.rs`, `runtime/tests.rs`). Shares `runtime.rs` with U1 → after U1.
- **U3 — particle helper.** `crates/engram-dashboard-base` (new `ko` module), daemon `approvals/text.rs` (three sites), `src/i18n/index.ts` (interpolation) + new helper file + tests. Shares no file with U2 → may run beside U2; after U1 (`text.rs`).
- **U4 — frontend: rows, popup, accept-new row out.** `peerUi.tsx` (incoming branch out), `PcConnectionTab.tsx` (accept-new row, countdown and `clock()` if unused elsewhere **(unverified)**, system-question test, knock row with nearby addresses and [Ignore]), `commands/peerCommands.ts` (+test: `peers.acceptNew` and `acceptNewOf` out, `peers.ignore` in), `store/peerStore.ts` (+test, `acceptNewAnswered` out), `ApprovalPopup.tsx` (+test, T-206), `PcConnectionTab.test.tsx`, `koreanRender.test.tsx`, `testing/dialogFixtures.tsx`, `ApprovalPopup.test.tsx` fixture, `en.ts` / `ko.ts` (remove `pcLink.allowNew`, `pcLink.receiving`, `pcLink.stopAllowing` from both). After U1 – U3.
- **U5 — batch Apply and the leave guard.** `PcConnectionTab.tsx` (block, Apply / Reset, drafts store), new drafts store and `confirmDiscard` (`src/slots/settings/`), `SettingsSlot.tsx`, `commands/{slotCommands,tabCommands}.ts` (human close paths), dock drag caller **(unverified file)**, shell: registry module + Tauri command, `lib.rs` `CloseRequested` popout branch, `tray/quit.rs`, `ui_text.rs`, `layout/commands.rs` (bus refusals), `architecture.md` "Frontend rules" and "Windows" lines; `en.ts` / `ko.ts` (drop `pcLink.dirtyHint`; add the prompt's four keys and the quit line, ko a plain translation). After U4 (`PcConnectionTab.tsx`, i18n).
- **U6 — add / edit dialogs.** `AddPcDialog.tsx`, `EditPcDialog.tsx` (+tests), `api/agentClient.ts` (deadline) + its test, `en.ts` / `ko.ts` (timed-out key). After U5 (i18n).
- **U7 — English copy.** `en.ts` per research §3.2 and §3.1 (O23 `pcLink.descLan`, O24 `pcLink.stateRequested`), `peers.regenerated` / `startFreshConfirm` / `stateKeyUnreadable` without "pair", daemon `approvals/text.rs` English lines with "pair" (three — read); ko.ts untouched. Last (touches every string file).

## 7. Decisions

### Ask at closing report (user-visible behaviour / policy) — PRD §5
- PRD O1 · `PcConnectionTab` method block · Apply / Reset always shown, off until pending (KDE).
- PRD O2 · leave prompt · [Discard] [Keep editing] (Syncthing).
- PRD O3 · revert label · "Reset" (KDE).
- PRD O4 · what asks · every person close of the tab or its window; main hide no; Quit / Close windows one line in the existing confirmation.
- PRD O5 · agent close of a dirty tab · refused `CONFLICT`.
- PRD O7 · knock row [Ignore] · until the daemon restarts, memory only, no ignored-PCs view (alternatives: Syncthing's persisted Ignore list; Syncthing's Dismiss — research §2.1, §2.3).
- PRD O8 · `PEER_COMMAND_DEADLINE_MS` · 10 s (convention unverified for the value).
- PRD O9 · `ROUTE_GRACE` · 5 s (convention unverified).
- Decided, not asked: PRD O6 · accept-new window · removed (user 2026-12-10).

### Main decided
- M1 · ② name field · keeps its own Save, outside the block; its unsaved text is not guarded by the prompt (research §1.2 item 3 lists the block only).
- M2 · drafts · per-window store keyed by slot id.
- M3 · leave guard boundary · page-reported registry in the shell; the shell never holds the edits.
- M4 · popout OS close with pending edits · held with `prevent_close` before any model change; 2 s answer bound.
- M5 · knock rows · ID end in the row, full grouped ID in the add dialog; addresses from `nearby` (no wire field).
- M6 · `peer.ignore` · open to agents (it narrows); `MAX_IGNORED` 256.
- M7 · `QuestionClass` · removed entirely (only `incoming` was `AppOnly`).
- M8 · `--stop_asking` · kept (agent requests, adopt).
- M9 · F1 · hold the swapped buttons (not a layout change).
- M10 · F3 · deadline at `agentClient.peerCommand` (every peer command), [Close] while adding.
- M11 · particle rewrite · attached-particle rule in `t()`, ko.ts untouched; Rust helper in `base`.
- M12 · O24 copy · "Waiting for the other PC to add this PC" (research §3.1 participle form; matches row states).
- M13 · T-204 · build-number filter; T-205 · serving gate; T-206 · answer token; T-207 · closed by the removal, no `revision`.
- M14 · `NET_RING_MIN` · 2 s, one limiter for knocks and nearby; the log budget (60 s) unchanged.

### Decisions later work leans on (→ ADR; main writes after review)
- D1 → ADR — batch Apply for the method block; master switch instant; leave = every person close of the tab or its window; agent closes refused; the shell's pending registry and the held popout close (amends the `CloseRequested` premise of TRD S21-slot-docking).
- D2 → ADR (new) — **supersedes ADR-0466 in full**: no accept-new window; an unknown PC is refused at once and listed under "PCs that tried to connect" at any time (bounded `MAX_KNOCKS`; rows ring through `NetRing`, log through the one budget); [Add] opens the add dialog; [Ignore] lasts until the daemon restarts; no incoming card.
- D3 → ADR — amend ADR-0468: d4 (question class) removed; "Related: ADR-0466 (incoming cards app only)" goes; d1 gains the route grace on an unexplained drop (explicit unsubscribe reroutes at once); a subscriber gets only copies built after it subscribed. Note (O22, user 2026-12-09): a tray-only launch (no UI built) = OS dialog, no window opened.
- D4 → ADR (amendment notes) — ADR-0463 d4: "and closes the accept window" leaves (turning off closes links, keeps the list and ID); ADR-0465 d4: "the add dialog and the incoming card show the full grouped ID" → the add dialog only; its Related "ADR-0466 (incoming card names)" goes. ADR-0394, ADR-0410, ADR-0474, ADR-0467: no decision names the window or the cards (read) — no edit beyond the known ones.
- D5 → ADR — the peer link acts (accepts, dials) only while the serving epoch equals its own, cleared synchronously by a publication that changes `want`.
- D6 — `PROTOCOL_VERSION` stays 11: v11 never shipped in a `v*` tag (ADR-0398); `accept_new` was `#[serde(default)]` (an older dev shell reads its absence as closed); `incoming` / `acceptNew` are kind words (an older app shows an unknown kind). Measured against the protocol crate's criterion (`lib.rs` doc — read) and recorded in its "not a reason" lines, which also drop `accept_new` and the two kinds.
- D7 → ADR — Korean particle after a variable value: last-character rule, pair-form fallback, in-repo helper (no dependency).
- Known ADR edits: ADR-0474 → Accepted (Q10); ADR-0462 d3 amendment — `settings.open --tab` optional (a reused slot keeps its tab, a new one opens `pc_connection`) and the `pending` answer field (Q10); ADR-0468 O22 note (above).

### Removal list (B and the window — counted on `c5c3ca25`)
- `accept.rs` — the whole file (443 lines: `AcceptWindow`, `Accept`, `AcceptOpen`, `ACCEPT_WINDOW`, `WINDOW_CLOSED`, `incoming_name`, 10 tests) and `mod accept` in `mod.rs`.
- `approvals.rs` — incoming: `MAX_INCOMING`, `Kind::Incoming`, `Asked::Incoming`, `PeerOps::accept_incoming` (trait + 1 impl), per-window `ignored` / approved sets, `sync_incoming`, 3 answer arms; window: `Kind::AcceptNew`, `Change::AcceptNew` (request, apply arm, summary text), `PeerOps::accept_new` (trait + 1 impl), the snapshot's `accept_new` read — 42 matching lines in all (26 + 16).
- `approvals/text.rs` — `incoming_question`, `Asked::AcceptNew` and its question; the four `class: QuestionClass::Any` lines.
- `approvals/tests.rs` — 14 tests (12 card tests + `an_agents_request_to_allow_new_pcs_opens_the_window_when_approved`, `an_approved_request_to_allow_new_pcs_fails_while_the_endpoint_is_not_up`) and the window helpers (`open_window`, `close_window`, `knocked`, `cards`, …).
- `runtime.rs` — `Core::accept`, `PeerLink::accept_new`, `PeerLink::accept_incoming`, `incoming_hold`, the snapshot's `accept_new`, the gate's window-open ring, the window's `set_endpoint_up` calls in `bring_up` / `teardown`, the deadline timer and the first-pairing close (11 window lines + 8 incoming lines); `runtime/tests.rs` — 5 tests (`a_knock_is_a_card_only_while_…`, `while_the_window_is_open_a_folded_knock_rings_…`, `the_window_closes_at_its_deadline_…`, `the_window_opens_only_while_the_endpoint_is_up_…`, `an_approved_cards_name_is_chosen_…`); `testing.rs` — the fakes `accept_new` / `accept_incoming` (5 lines).
- `commands.rs` — `peer.acceptNew` (declaration, args, answer, `PeerAcceptNewRow`, `accept_new_row`, agent policy rule, gated-request branch, `peer.list` field), the incoming action block, doc mentions — 35 matching lines; `commands/tests.rs` — 3 tests (`accept_new_open_with_the_endpoint_not_up_…`, `a_human_opens_and_closes_the_accept_window`, `an_incoming_card_is_listed_…`), 23 matching lines.
- `ask_user.rs` — `QuestionClass` (enum, field, dialog filter, head paragraph); `ask_user/tests.rs` — `app_only` + 2 tests.
- protocol — `PeerState.accept_new`, `PeerStateAcceptNew` (+ `bindings/PeerStateAcceptNew.ts`), the kind docs, 3 `lib.rs` lines; fixtures: daemon `agent_conn.rs` 1, `peer_state/tests.rs` 1, shell `peer_cache.rs` 1, `connection/tests.rs` 2.
- `engram-help.md` — 5 lines touched (the `accept_new` field, the `peer.acceptNew` usage line, its sentence in the paragraph, the gated list, the open-to-agents list) and "also for incoming requests"; `peer-link.md` 3 sentences (M13 rule).
- frontend — `PcConnectionTab.tsx` accept-new row (Allow new PCs, countdown, Stop allowing; 4 matching lines + head comments); `peerUi.tsx` incoming branch (2 sites); `peerCommands.ts` `peers.acceptNew` + `acceptNewOf` (9 lines; test 4); `peerStore.ts` `acceptNewAnswered` (5 lines); `PcConnectionTab.test.tsx` 2 incoming-only tests, the countdown / Allow-new tests (19 matching lines) and the `incoming()` fixture in about 6 hold tests (re-fixtured); fixtures in `dialogFixtures.tsx`, `koreanRender.test.tsx` (2), `ApprovalPopup.test.tsx` (1 + 1 table row).
- i18n — `pcLink.allowNew`, `pcLink.receiving`, `pcLink.stopAllowing` from `en.ts` and `ko.ts` together (ADR-0372 · 0373). `pcLink.ignore` stays (knock row); `pcLink.turnOnHint` stays (add dialog).
- Not removed: `--stop_asking` (M8).

## 8. Risks

- ★Any PC that reaches this one can put up a row at any time★ (the user's worry 「이상한애가 있어서 내가 ok누를 수도」). Kept: a row does nothing by itself; [Add] opens the add dialog that shows the full grouped ID and needs its own held [Add]; `MAX_KNOCKS` caps rows (32); [Ignore] clears a nuisance for the run; the network drives at most one build per 2 s and one log line per 60 s. A stranger rotating keys churns the 32 rows; adding by ID still works.
- The held popout close changes a documented premise (`lib.rs` comment, QA check line count); the 2 s bound is a guess.
- Close windows' own confirmation was not read; the dock-drag caller was not located.
- `ROUTE_GRACE` delays the OS dialog after a shell crash by 5 s.
- The attached-particle rule could rewrite a copula or a word that starts with a particle syllable after a value; the listing test is the guard.
- The serving gate adds an atomic read to every gate call and dial — no lock.
- `NET_RING_MIN` 2 s also slows the nearby list's second change (today every batch rings).

## Review record

(empty)
