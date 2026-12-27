# Clean-up candidates: five most-changed large files (HEAD bb7ed0b3, 2026-12-22)

Read-only audit. Nothing was built, run or edited in the repo. Line numbers are HEAD's. Builds on refactor-debt-measure-1.md sections 5 and 7.
Size: S = under 1 h of edit, M = one sitting, L = several units. "Mechanical" = no behaviour or wire change. "Decision" = the owner or a TRD must choose.

## 0. Blocker for any split: an unmerged branch rewrites all five files
- Branch `v0.5.0/feat/agent-harness-plugins` (worktree I:/Engram/apps/engram-dashboard-wt3) changes, against its merge base with master: agent/commands.rs 2723 changed lines, connection_core.rs 1190, asset-library/lib.rs 252, layout/apply.rs 84, layout/commands.rs 55, plus tests/layout_apply.rs and tests/layout_commands.rs.
- `git status` in that worktree shows all five files as `UU` (a merge with conflicts in progress) at audit time.
- `v0.5.0/feat/keybindings` changes only tests/layout_commands.rs (124 lines). Other worktrees touch none of the five.
- So: move no code in these files until that branch is merged, then re-check every line number and every item below against the merged text.

## 1. Rules every split must follow
- Pattern already used here: `manager.rs` + `manager/`. Keep the parent file name, add a directory, keep public paths by `pub use`. Then outside importers and most docs stay true.
- Child modules see the parent's private items and private fields, so moved functions need at most `pub(super)`. Items used by siblings or other modules need `pub(crate)`.
- `declare_commands!` allows one block per module (command/src/macros.rs:99). Blocks stay whole in the parent file.
- `///` lines on types and fields inside a declaration block are copied into ts-rs bindings; command summaries go into the runtime help/schema. Editing them means regenerating bindings and commands.schema.json (gate at ci.yml:341-361). Plain `//` lines do not.
- ci.yml path lists: only connection_core.rs is named (ci.yml:1368, OS-cfg list) of these five. The agent, asset-library "use tauri" gates scan whole `src/` directories, so splits pass them.

### Source tests that read these files as text
| Test | Reads | Breaks when |
|---|---|---|
| connection_core.rs:2755 both_ws_activation_sites... | every `.activate_profile(` / `.activate_profile_reporting(` line in this one file | If only one site moves, it keeps passing and stops guarding the moved one. Move both and point it at the new file |
| connection_core.rs:2794 the_by_cwd_spawn... | `create_and_start(` line | same |
| connection_core.rs:3509 handle_subscribe_takes... | `handle_subscribe` must be the last method of the impl (body cut at first column-0 brace) | any method added after it, or a move |
| connection_core.rs:8263 / 8271 | text of the SpawnByCwd arm, exact indentation, up to `AgentCommand::ListProfiles` | arm becomes a method |
| src/api/protocolClient.test.ts:11 | connection_core.rs?raw, for INPUT_LOCKED_REFUSAL | the constant moves (line 384) |
| agent/commands.rs:5528 the_bus_cwd_arm... | text from `fn verb_spawn(` to `fn wake_existing(` | the two functions stop being neighbours or move file |
| daemon/lib.rs:1585,1594 | the text `connection_core::library_changed_port(` | the path changes; a re-export keeps it |
None found for layout/commands.rs, layout/apply.rs, asset-library/lib.rs.

### Where inline tests go
connection_core.rs has about 5,860 lines of tests from 2564, agent/commands.rs about 4,670 from 3863, asset-library/lib.rs about 9,480 from 2971, layout/commands.rs 57 from 3160, apply.rs none (tests/layout_apply.rs).
First step for the three big ones: turn `mod tests { }` into `mod tests;` in `<dir>/tests.rs` (`src/tests.rs` for the crate root). Test names stay `tests::...`. `include_str!` paths gain `../`. The `split("mod tests {")` idiom then returns the whole production file, which is what it wants. For connection_core the only OS cfg (3256, 3258) is in a test helper, so ci.yml:1368 must change to the tests file. This step alone removes the largest part of each file with no production change. Size S each, risk low; the whole crate test run covers it.

---

## 2. crates/engram-dashboard-daemon/src/connection_core.rs

### 2a. Split plan
Production is 1-2562. Parent `connection_core.rs` keeps: header, Outbound / SinkError / OutboundSink / DispatchFlow (84-129), INPUT_LOCKED_REFUSAL (384), StopLatch, ConnectionCore, `new`, accessors (1165-1274), and a short `dispatch` match (1308) whose arms are one call each.

| New file under connection_core/ | Items (lines) |
|---|---|
| lanes.rs | DispatchOrder, InboundLane, SATURATED_REFUSAL, inbound_lane, command_request_id, dispatch_order (131-301) |
| session.rs | ConnectionSession (303-355), note_claimed_owner (2370-2408) |
| multiview.rs | MultiViewState, LeasePass, InputLease impl, smallest (357-506) |
| wire.rs | core-to-wire converters (508-606, 659-906, 1014-1064, 1155-1161), notices_to_wire |
| replies.rs | MISSING_BACKEND, by_cwd_refusal, wire_backend_word, store/profile/activation/list/cancel error texts, no_usage_text, send_error, reply (606-657, 908-1012, 1114-1142, 2537) |
| activation.rs | Spawn (1362), SpawnByCwd (1592), SpawnProfile (1776) as methods |
| profiles.rs | List/Create/Delete/AutoRestore/Rename/Reparent (1676-1774, 1853-1959) |
| input.rs | Interrupt, WriteStdin, Resize, Acquire/Release, queued inputs (1425-1476, 1497-1527, 2187-2227) |
| bus.rs | Register/Update/List/Command/CommandOutcome (1988-2185), refuse_names_i_answer (1276), raw-envelope helpers (1066-1121) |
| subscribe.rs | Subscribe/Unsubscribe arms, handle_subscribe, refuse_subscribe (1478-1495, 2269-2367, 2519) |
| fanout.rs | broadcast_*, RosterFanout, library_changed_port, event_json (1144, 2448-2517) |
| log_text.rs | sanitize_for_log, sanitize_within (2410-2446) |

Kill, StopDaemon and the usage / language / peer arms are short enough to stay in the parent.

Must stay together:
- `dispatch` keeps one match with no wildcard (compile error per new variant; comment at 1990).
- lanes.rs: the two exhaustive matches and the five ordering groups explain each other.
- handle_subscribe: Ack, replay, ReplayComplete order (R1), one method.
- The three activation methods, because one source test covers them.
- StopDaemon: latch check, force policy and swap, in that order (ADR-0350).

Visibility: arm methods `pub(super)`. Re-export from the parent everything agent_conn.rs:35, status_fanout.rs:19, peer_state.rs:33, command_roster.rs:28, command_delivery.rs:93, control/* and daemon lib.rs use.
Docs naming the file: docs/reference/structure/{messaging.md:33,66, daemon-link.md:24,69, command-bus.md:38}. They stay true if the parent file remains the entry.
Mechanical, L (3-4 units). Risk: a lost early `return DispatchFlow::Continue` or a swapped reply / broadcast order. Covered by the inline mock-sink tests, tests/ws_e2e.rs and tests/ws_spawn_by_cwd.rs.

### 2b. Simplifications
| # | Where | Wrong | Fix | Kind | Risk / tests | Size |
|---|---|---|---|---|---|---|
| CC-1 | 2107, 2148, 2179, 1326 | `AgentEvent::Error` with two always-None fields written out although `send_error` (2537) does it | call send_error; make `reply` call it for Err | mechanical | none; inline tests match the frames | S |
| CC-2 | 1721, 1747, 1870, 1910, 1949 | five copies of "store refused, build text, reply" and four "profile not found" replies (1406, 1848, 1868, 1901) | two local helpers | mechanical | wording is asserted by tests | S |
| CC-3 | 1133-1137 vs 638-643 | `no_usage_text` repeats `wire_backend_word` | call it | mechanical | none | S |
| CC-4 | 1997-2019 vs 2044-2063 | the register and update arms repeat the owner note, unpack and refusal | helper returning the decls or having replied | mechanical | keep the attached_owner note (ADR-0154) on the helper | S |
| CC-5 | 2449, 2496, 2504, 2513; status_fanout.rs:43,52,61 | seven copies of event_json then broadcast_text | `broadcast_event(fanout, &ev)` | mechanical | none | S |
| CC-6 | 1062 | `core_status_to_wire` only borrows and calls status_to_wire; one caller (status_fanout.rs:40) | make status_to_wire pub(crate), drop the wrapper | mechanical | one test use | S |
| CC-7 | 337-354 | `owner_token` has no production caller (its own doc says so); 15 comment lines for one test-only line | make it `#[cfg(test)]` or have the test call CommandRoster::owner_of; keep a 2-line note + ADR-0150 | decision, small: the doc plans a later use ("slice B") | two test uses | S |
| CC-8 | 1389 vs 1825-1843 | Spawn broadcasts then replies; SpawnProfile replies then broadcasts; no comment gives a reason | write the reason, or choose one order | decision (visible frame order) | order-sensitive tests | S |

Checked and dropped: `kill_agents` ignored at 1568 (documented, kept for protocol); swallowed enqueue errors (documented at 1306 and in the header); no wildcard in converters (deliberate).

### 2c. Comments
483 comment lines of 2,400 non-blank (20%); 46% of characters.
Out of date:
- 1824: names `core::agent::commands::{wake_existing, create_and_start}`. There is no `core` crate (the crate is engram-dashboard-agent). Also, create_and_start is not the "pair" of this path: SpawnByCwd in this same file calls it (1619).
- Related, outside the five: control/agent.rs doc of RosterBroadcast says create+launch notifies "twice"; create_and_start notifies once (agent/commands.rs:2913, 2933, 2946).
Too long for what they guard: 337-351 (15 lines, CC-7), 2410-2426 (17 lines, mostly a list of who calls the sanitizer).
Keep: 163-174 and 258-267 (why Kill bypasses, five ordering groups), 1415 (T-79), 1569-1571 and 1541 (StopDaemon), 1997 (no test catches the revert), 2093-2099 (self-deadlock), 2269-2277, 2319-2321, 2348-2352.

---

## 3. crates/engram-dashboard-agent/src/commands.rs

### 3a. Split plan
Production is 1-3862. Parent `commands.rs` keeps the header, the whole declaration block (56-2037), INPUT_AFFECTING / SHELL_ONLY and `pub use` lines. That is about 2,050 lines and cannot shrink without a macro decision.

| New file under commands/ | Items (lines) |
|---|---|
| host.rs | AgentRosterRow, StartedAgent, AgentCommandHost, RosterChanged, UsageCommandHost, usage_vendor_of, `impl AgentCommandHost for AgentManager` (2057-2321) |
| creation_policy.rs | NEW_AGENT_OUTPUT_FORMAT, policy table, llm_creation_refusal, backend_word, backend_command, output_format (2323-2460), policy_refusal (3024) |
| table.rs | make_table (2462-2603) |
| start.rs | verb_spawn, wake_existing, NewAgent, CreateRefused, create_and_start, texts, verb_new, register*, new_profile, create_error (2745-3180), launch refusal texts (3644-3684) |
| roster_edit.rs | verb_list, verb_resolve, verb_rename, verb_move, set_workspace, duplicate (2633-2743, 3182-3448) |
| turn_input.rs | queued inputs, interrupt (3450-3549), usage verbs (2605-2631) |
| store_errors.rs | store_command_error, store_error_reason, store_error_cause, store_error (3551-3628) |
| resolve.rs | state_of, resolve, resolve_in, candidates, not_found, blanks (3630-3642, 3686-3861) |

Must stay together: the declaration block; `verb_spawn` next to `wake_existing` (source test 5528); the policy table with its question function; create_and_start with CreateRefused and created_but_not_started.
Visibility: verbs `pub(super)`. Keep re-exported at `commands::`: all currently pub items, plus the pub(crate) ones library_commands.rs:36 imports (reject_blanks, resolve, store_error, Blank ...).
Docs naming the file: structure/command-bus.md:47,79 and messaging.md:66. The entry stays true.
Mechanical, M-L. Tests: inline fakes, tests/command_declarations.rs, tests/ts_export.rs (collects declarations by linker, so module path does not matter).

### 3b. Simplifications
| # | Where | Wrong | Fix | Kind | Risk / tests | Size |
|---|---|---|---|---|---|---|
| AC-1 | 2833, 3167, 3198, 3275 (and library_commands.rs:1828) | the same nested store_error(store_command_error(format!(store_error_reason))) with PROFILES_FILE each time | `store_refused(action, &error, lead, tail)` | mechanical | texts are asserted | S |
| AC-2 | 2498-2599 | 13 `insert(...).expect("could not plug X")` blocks and hand-made Arc copies | the shell's `plug` helper (layout/commands.rs:1249) in shape | mechanical | panics only at assembly; command_declarations tests | S |
| AC-3 | 1721-1735, 1799-1812, 1832-1845, 1888-1901; also 1164, 1227-1325, 1576, 1940, 1991, 2021 | 13 "must not differ by a character" notes: answer structs repeated because each command declares its own | let the macro accept a shared answer type | decision (macro + generated TS names; ADR-0155) | bindings, schema, catalog_version | M |

Checked and dropped: the policy refusal arm that is never reached today (3046-3054 explains why it stays, ADR-0219/0279); `AgentCommandHost` forwarding impl (ADR-0012 seam); Blank::OrOmit (used by library_commands.rs).
No unused production function found here.

### 3c. Comments
1,291 comment lines of 3,643 non-blank (35%); 66% of characters. This is the file where comments cost most.
Out of date or contradicting:
- 2163: "waking does not change composition", so a waking verb need not notify. `wake_existing` always notifies (2831) and 2806 / 2829 say it must (ADR-0172); daemon control/agent.rs says not to revive the "wake-up 0 times" reading. Fix: criterion = anything the profile list carries.
- 2464: "both surfaces". The header (3-6) says three.
History that belongs in commits (convention: Comments, Criteria): 57-89 (33 lines, the v3-v9 change log), 160-167 (how codex was opened, including a retracted earlier claim), 2332-2335, 2395-2400. Keep the ADR tokens. 160-167 is a `///` in the block, so the bindings change too (bindings/AgentBackend.ts).
Broken by wrapping, hard to read: 2362-2365, 2495-2497, 2583-2585, 2634-2636, 2648-2649, 3046-3055, 3151-3153, 3301-3304, 3326-3332, 3536-3538. A short fragment is left on its own line. About 90 comment lines are under 28 characters, though many of those are legitimate short docs. Reflow only.
Too long: 2330-2372 (43 lines listing the policy doors and their tests).
Keep: 3042 and 3131-3137, 2979-2983 (INTERNAL vs CONFLICT and undeletable duplicates), 3064-3070 (ADR-0400 d18), 3696-3700 and 3711-3714 (one resolver), 3815-3820.
Size: M for one comment pass. Mechanical except where a line is a binding doc.

---

## 4. src-tauri/src/layout/commands.rs

### 4a. Split plan
Production is 1-3158. Parent keeps header, the block (83-968) and LayoutPorts (970-993).

| New file under commands/ | Items (lines) |
|---|---|
| table.rs | make_table, plug, Offloaded, Targeted, off_thread, without_nulls (995-1369) |
| window_verbs.rs | window create / close / list / act / theme, show_all_reply, unload_all_reply (1408-1537, 1743-1794) |
| tab_verbs.rs | tab create / list / move / dock / detach / switch / close / rename (1373-1406, 1960-2093, 2113-2163), DockSaid, Moved, dock_by_target, moved, dock errors (2694-2821) |
| slot_verbs.rs | split ratio / list, spatial, layout.get, slot.*, slot_content (1539-1604, 2095-2111, 2165-2334, 3091-3157) |
| settings_verbs.rs | settings.*, restore.* and their error maps (1606-1741, 1796-1821) |
| spawn_verb.rs | SpawnInto, verb_spawn_into, notice_rows, spawn errors (1823-1950, 2976-3026) |
| pick.rs | Choice, SlotPick, Assignee, one_of, id_choice, agent_arg (2336-2692) |
| refusals.rs | locate_error, target_error, id_miss, candidates, not_applied, rows (2823-2973) |
| args.rs | text, window_label, optional_*, uuid_arg* (3028-3089) |

Must stay together: the block; locate_error + said_head + candidates (said_head must not be called holding the layout lock, 2868); target_error + id_miss (text pair with the id version, compared in tests/layout_commands.rs).
Visibility: verbs `pub(super)`; show_all_reply stays reachable as `layout::commands::show_all_reply` (commands/window_ctl.rs:195). Inline tests (3160) follow the items they test.
Docs: command-bus.md:43,79. Comments that point at the file: src/commands/tabCommands.ts:20, slotCommands.ts:67, daemon control/mcp_server.rs:123.
Mechanical, M. Tests: tests/layout_commands.rs through the bus envelope, all public paths unchanged.

### 4b. Simplifications
| # | Where | Wrong | Fix | Kind | Risk / tests | Size |
|---|---|---|---|---|---|---|
| LC-1 | 1259-1352 | Offloaded and Targeted are the same adapter; one also strips nulls and carries ports | one adapter with a strip flag | mechanical | null stripping must stay off for the offloaded verbs | S |
| LC-2 | 1001-1215 | 23 `let p = Arc::clone(&ports)` + closure wrappers | give the blocking and offloaded helpers a ports argument, as targeted_handler has | mechanical | do not change which verbs run on the blocking pool (1034, 1198, 1257) | S |
| LC-3 | 1997, 2041, 2101, 2119, 2138, 2244, 2571 | same as_deref / map(window_label) / transpose chain seven times | `resolved_window(ports, field, Option<&str>)` | mechanical | keep the two-step order: shape check first, resolve later | S |
| LC-4 | 1758-1764 and 1783-1789 | same NoAnswer to TIMEOUT / INTERNAL mapping twice | `no_answer_error` | mechanical | none | S |
| LC-5 | 1926 | clones every notice row only so a failure can log it | `LaunchNoticeRow::deserialize(&row)` | mechanical | none | S |
| LC-6 | 2008, 2057, 2084 | Moved copied field by field into three equal answers | same shared-answer decision as AC-3 | decision | bindings | M |

Checked and dropped: Uuid as String, the second DockSide / SlotKind enums (macro limits, documented 7-11, 191); window_label locking before the apply lock (3038 explains).
No unused production function found here.

### 4c. Comments
540 comment lines of 2,986 non-blank (18%); 51% of characters. 53 lines are longer than 200 characters.
Out of date: 11, "so the queries are tab.list, window.list, slot.resolveSpatial". `split.list` (532) and `layout.get` (960) are layout queries too.
History: 64-77, generation notes 22-31, including "daemon.stop joins" / "leaves" and "Peers joins" / "leaves". Move to commits, keep the rule at 61-63 and the ADR tokens.
Unreadable: 78-82, a pile of ADR and TRD numbers attached to nothing in particular. Decision: attach each to the declaration it guards, or drop the TRD ones.
Keep: 15-17 (one true code for every failure), 1257-1258, 1313, 1696, 2258, 2754, 2868, 2977.

---

## 5. crates/engram-dashboard-asset-library/src/lib.rs

### 5a. Split plan
Production is 1-2956. The crate already implements LibraryService in sibling files, and private fields are visible to them. Parent `lib.rs` keeps the (shorter) header, mods, code constants (244-343), RefusalClass, LibraryRefusal, LibraryValues, ChangedPort, the service struct, `new`, plugs and gate entrances (1354-1457).

| New file under src/ | Items (lines) |
|---|---|
| mount_commands.rs | status, add / remove / relocate, named_mount, judge_new_folder, save_*, pointing_at, first_start, default place (1485-1923), their answer types (500-582) and refusal helpers (2802-2863) |
| load_judgement.rs | Judgement, JudgementRun, start_boot_scan, judge_at_load, hold_overlapping, held_overlap, release_overlap, take_mount_change, lock_mount_change (469-498, 1925-2097) |
| mount_stat.rs | stat_reached ... stat_words, scan_stats, rewalk_unusable, unusable_mount, refuse_unusable_mount / _now, mount_unavailable (920-1066, 1269-1352, 2756-2789), ReadStats, mount_key, read_states (2716-2754) |
| item_views.rs | list, list_with, answer, folders, read, row types, row (584-636, 647-712, 1169-1234, 2099-2249, 2324-2413, 2652-2683, 2872-2912, 2942) |
| builtin_views.rs | builtin_* and read_builtin, parent_of, builtin_folders (2415-2610) |
| agent_resolution.rs | Want, resolve_*, settle_resolution, mark_links, first_link, want_of, link_verdict, command_field (638-645, 795-918, 1068-1167, 2622-2641, 2685-2714, 2914-2940) |
| scan.rs | RefreshReport, refresh, first_scan_join, build_scan*, observe, late-merge hand-off (714-741, 1236-1267, 1389-1403, 2251-2322, 2643, 2865) |

Must stay together: judge_at_load with JudgementRun, hold_overlapping and take_mount_change (one state machine and its waiters); stat_held with stat_mount_list / scan_stats (the only two doors that stat a mount, 1007); publish then save in each mount command (ADR-0381).
Visibility: private methods called across the new files become `pub(crate)`; `pub use` the answer types at the root because host.rs, the daemon and tests name them there.
ci.yml:307 says the crate header is canonical for invariants and gates: keep "Dependency rule", "Backend extensibility" and "Gates" in lib.rs.
Mechanical, L. Splitting the service into smaller owners is a separate decision (lock order), as measure-1 says. Tests: the inline suite covers it; external behaviour tests in host.rs and ops.rs.

### 5b. Simplifications
| # | Where | Wrong | Fix | Kind | Risk / tests | Size |
|---|---|---|---|---|---|---|
| AL-1 | 795-833, 1134 | resolve_preset, resolve_agent, resolve_agents and agent_want have no production caller; only lib.rs tests use them (agent_edit.rs:201 uses resolve_wants directly) | move to the `#[cfg(test)] impl` at 2958 | mechanical | builds that only tests use; daemon and other crates checked: no use | S |
| AL-2 | 1357, 1364, 1381, 1410 | service-level with_read, numbers, late_merge, change are pub, but production calls `self.gate.*`; the only callers found are test modules | same, or pub(crate) under cfg(test) | mechanical; the late_merge / numbers docs hold rules, so move the rules to gate.rs | test modules in 6 files use them | S |
| AL-3 | 1045-1057 vs 984-1002 | stat_root repeats stat_mounts for one folder, with its own log and fallback | call stat_mounts with one folder | mechanical | keep "refuse, never abort" (ADR-0293) | S |
| AL-4 | 2110-2115 and 2329-2334 | same `readable` closure | `State::readable(path)` | mechanical | none | S |
| AL-5 | 2538-2545 vs 2780 | built-in refusal rebuilds the text of mount_unavailable because that takes a MountName | let it take the name as &str | mechanical | args shape asserted | S |
| AL-6 | 2230-2237 and 2570-2577 | same excerpt / settings_fields match | helper on ItemContent | mechanical | none | S |
| AL-7 | 1896-1899 vs 2826-2829 | is_default_place is same_folder(folder, default_root) | call it | mechanical | same normalization and fallback in both | S |

Checked and dropped: `builtin_priming_text` (used by bin/roundtrip_smoke.rs); command_field swallowing errors (serde of our own enum); `unreachable!` in remove (closure cannot be called for Remove).

### 5c. Comments
798 comment lines of 2,800 non-blank (29%); 55% of characters. English, no broken wraps.
Out of date:
- 2099-2104, the doc of `folders`: "the built-in mount engram (always Ok)". The code pushes `self.builtin_mount_state()` (2155), which can be Unreadable (2420-2427).
- Same doc: "with no mount registered the tree is empty". The code always adds the built-in mount (2149-2163) and the test at 9224 expects ["engram", "engram/settings"].
Too long: the 175-line header (13.9k characters). Lines 49-165 retell gate.rs, mounts.rs, edit.rs, agent_edit.rs, relink.rs, trash.rs, ops.rs and host.rs, and say for most of them that the rules are in that file's header. Cut to dependency rule, backend rule, gates, one lock-order paragraph and a one-line file index (about 60 lines). Before cutting, check that each sentence exists in the target header. Mechanical once checked, M.
Also long: 1523-1544, 1977-1993, 1269-1280.
Keep: 436-460 (which locks are leaves), 1681-1683, 1843-1844, 1860-1861, 876-877, 1203-1204.

---

## 6. src-tauri/src/layout/apply.rs

### 6a. Split plan
2,529 lines, all production. Parent keeps the header (lock discipline, port rule) and `pub use`.

| New file under apply/ | Items (lines) |
|---|---|
| ports.rs | WindowTabsPayload, SubscriptionSync, LayoutEvents, WindowPlace, MoveStep, MoveFailed, SpareClaim, WindowHost, LabelSource, AgentSpawner, SpawnedAgent, SpawnRefusal (69-252) |
| notices.rs | tabs_payload, owner_tabs, notify, announce (254-285) |
| new_window.rs | new_window_label, withdraw / settle, NewWindow, window_answer, create_window (287-365, 388-434) |
| tabs.rs | create / switch / switch_if / close / rename, name and language updates, sync_titles, close_window*, and the _at tab versions (367-386, 436-546, 643-697, 2323-2400, 2429-2444) |
| slots.rs | split, close, focus, ratio, assign, content, usage and their _at versions, TargetError, Wrote, slot_write_at (548-641, 699-741, 1019-1054, 2166-2321) |
| settings_screen.rs | open_settings and helpers (794-1017); open_reference_graph (743-792) can sit beside it |
| spawn.rs | parse_backend, spawn_into*, SpawnAtError (1056-1310) |
| slot_move.rs | SlotMove, move_slot*, rollback_detached (1312-1536) |
| dock_tab.rs | all docking (1538-2164). Not `dock.rs`: layout::dock exists |
| queries.rs | rows, reports, lists, spatial (2402-2427, 2446-2528) |

Must stay together: move_slot phases A/B/C with the rollback; dock_in_place / dock_into_window / open_new_window / reuse_source_window / finish_docked; the id and _at versions of one write, so their order cannot drift.
Visibility: `pub(super)` for helpers. layout/mod.rs:23 already re-exports most names; tests import `layout::apply::{...}` directly, so the parent re-exports all. NewWindow keeps #[ts(export)]. state/restore.rs:789 uses `announce`, window_ctl.rs:484 uses close_window_in_model.
Comments that point at the file: state/placement.rs:4, src/store/viewStore.ts:45,59, WindowLayout.tsx:221. Still true.
Mechanical, M. Tests: tests/layout_apply.rs with fake ports (7,235 lines), tests/layout_commands.rs.

### 6b. Simplifications
| # | Where | Wrong | Fix | Kind | Risk / tests | Size |
|---|---|---|---|---|---|---|
| AP-1 | 548, 570, 592, 699, 721, 1020 | six id-based slot writes repeat lock, write, snapshot, owner_tabs, resync, notify | private `slot_write(state, subs, events, view, act)`, the id twin of slot_write_at (2209) | mechanical; does not merge id and target versions | focus must keep `subs = None` (ADR-0066); tests assert ordering | S |
| AP-2 | 1031-1044 and 2307-2317 | same "missing flag keeps the current value" merge twice | `merged_usage(mgr, view, slot, ...)` | mechanical | none | S |
| AP-3 | 2424 | `apply::agent_places` has no caller at all, tests included (target::agent_places is the one used) | delete, fix header 29-31 | mechanical | none | S |
| AP-4 | 2418 | `layout_rows_of` is used only by two tests (layout_apply.rs:6895, 6933); its doc warns against the use a caller would want | tests call rows::rows_of_views under their own lock, delete it | mechanical | two test edits | S |
| AP-5 | 1821, 1855, 1904, 1968 vs all other writes | docking recovers a poisoned layout lock and goes on; every other write refuses. No comment or ADR gives the reason (base sync says what recovery means, ADR-0275) | choose one policy, or write the reason | decision | only tests or contained panics can poison today | S |
| AP-6 | 1483 | `let _ = mgr.close_slot(...)`: a failure would leave the content in both places with no log. The check above makes it unlikely | log a warn on Err | mechanical | none | S |
| AP-7 | 1126-1129 and 1211-1214 | same trim / empty-is-absent / parse_backend step in both spawn entrances | let parse_backend take the Option | mechanical | refusal text must stay the same | S |

Checked and dropped: merging id and target versions (lock scope, texts and answers differ: decision, as measure-1 says); many-argument functions (the header uses the argument list to show what a command touches); swallowed notice failures (113).

### 6c. Comments
383 comment lines of 2,380 non-blank (16%); 51% of characters. 88 lines are longer than 200 characters, some over 700, so reviews and diffs show them as one line. Wrap them.
Out of date:
- 20-22: "the ones whose kind can be told apart are four". OpenSettingsError (813, ADR-0462) is a fifth.
- 29-31: "The 8 read-only ones". agent_display_name (2405) is a ninth, and two of the eight have no production caller (AP-3, AP-4).
- 392: "same order as the other two new-window places". The section at 287-289 counts four places, so three others.
Misplaced: 1056-1076 documents spawn_into (ordering, slot policy, failure visibility) but stands above `parse_backend` (1079). Move it to spawn_into_placed (1114), keep only 1067-1077 on parse_backend.
Broken: 2449-2450 ends with a line holding only a full stop.
Keep: 9-18, 104-108, 155-163, 303, 612-613, 1403-1406, 1464, 1476-1477, 1508, 1753-1754.

---

## 7. Recommended order
1. Wait for v0.5.0/feat/agent-harness-plugins to merge (section 0). Re-check line numbers.
2. Wrong comments: AC 2163, AL 2099-2104, AP 20-31 / 392 / 1056 / 2450, LC 11, CC 1824. They mislead the next reader and cost almost nothing.
3. Dead code: AP-3, AP-4, AL-1, AL-2.
4. Move inline tests out of connection_core.rs, agent/commands.rs, asset-library/lib.rs (with ci.yml:1368).
5. connection_core.rs split: highest churn, longest function (784 lines), and the only one where source tests must move in the same commit. Do CC-1..CC-5 after the arms are methods.
6. layout/apply.rs split plus AP-1, AP-2: cheapest split, no inline tests, no source tests.
7. layout/commands.rs split plus LC-1..LC-5.
8. asset-library/lib.rs split plus header cut.
9. agent/commands.rs split and comment pass. Last, because the block (2,000 lines) stays; AC-3 / LC-6 (shared answer types) is the change that would really shrink it and needs a decision first.
Rule for all: one commit moves code only, a later commit changes it, so `git diff --color-moved` can check the move. Add pure moves to .git-blame-ignore-revs.

## 8. Leave alone
- Exhaustive matches without wildcard in connection_core.rs, one resolver, one creation body, one policy table.
- The declaration blocks as single blocks.
- move_slot and docking phase structure.
- LibraryService as one owner of the lock order.

## 9. Not covered
- Declaration bodies were only skimmed: agent/commands.rs 420-1600 and 1935-2050, layout/commands.rs 320-811 . Summaries there were not checked against behaviour.
- ADR bodies were not read one by one; ADR reasons are taken from the comments at the code, and every ADR number cited in the files read by the script has a file in docs/decisions.
- "No caller" means no name match in crates/ and src-tauri/ Rust code. Nothing was compiled.
- Every production function was not checked for callers, only the ones that looked suspicious plus measure-1's list.
- The state of these items on the unmerged branch was not checked.
- Performance was left to the other auditors.
