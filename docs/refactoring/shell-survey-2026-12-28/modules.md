> **Main-session check, 2026-12-28:** A3 says `preset_drafts` names nothing in `layout`. It does, once: `preset_drafts/mod.rs:813-817` calls `crate::layout::library_view::virtual_path` and matches its `ViewRefused`. The move needs that path rule put somewhere both can use.

# Shell survey, theme A: module boundaries and refactoring inside the shell

Tree: I:/engram-qa/shell-survey, commit 713d51ad9 (mobile-client; it already contains origin/master and a merge of chrome-ui). Read only; nothing built or run.
Labels: [M] measured by script, [R] read in the code, [I] inferred.

## 1. Verdict
The shell is in good shape below the surface: layout, tab drop, settings, keybindings, restore and most of the daemon client are already free of Tauri behind ports. What is wrong is direction: ten shared modules form one import cycle, and three small moves plus one folder move remove it completely (simulated). The one place where duplication already costs double edits is the layout write layer (id edition beside target edition). A layout crate is not worth it now.

## 2. Method and limits of the import graph
- Scripts: graph.py, sim.py, sim2.py, simpc.py, funcs.py in this folder.
- Comments and strings are stripped, items under cfg(test) and test files dropped; `use crate/super/self` trees and inline `crate::` / `super::` paths are read and grouped by top-level module (pc and mobile also by second level).
- Not seen: dependencies through re-exports (attributed to the re-exporting module), trait objects, Tauri managed state fetched by type, event names, paths a macro assembles. Counts are references, not weights. Lines = non-blank production lines without comments.

Total 43,944 lines [M]: layout 13,610 · pc 11,235 · daemon_client 5,462 · state 3,981 · commands 2,288 · mobile 2,156 · settings 1,110 · keybindings 978 · tab_drop 642 · view_commands 530 · launch_block 482 · shell 379 · the rest under 300 each.

- Fan-in: layout 14 modules, ui_text 9, daemon_client 8, settings 8, output_router 7, theme 7.
- Shared cycle (one component of 10): layout, state, theme, ui_text, ui_language, shell_surface, daemon_client, output_router, output_channel, launch_block.
- pc cycle (one component of 10): app_exit, chrome, commands, run, sign_in, spare, surface, tray, ui_text, windows.
- Outside cycles: settings, keybindings, tab_drop, window_facts, commands, view_commands, pc/daemon, pc/discovery, all of mobile.
- Shared code never names pc or mobile (held by tests/pc_boundary.rs, ADR-0551).

What layout reaches (26 references, 6 modules) [M]:
| Target | From |
|---|---|
| settings, launch_block, state::restore, theme (ThemeControl, ThemeError, UiTheme, WindowTheme) | layout/commands.rs and layout/commands/* only |
| ui_text (Lang, tab_word) | manager.rs:58, tab_name.rs:7, apply/tabs.rs:11, commands/window_verbs.rs:158 |
| theme::UiTheme | manager.rs:57 |
| state::codec::fnv1a_hex, file_hooks::OS_HOOKS | preset_drafts/disk.rs:53, :13 |

On 2026-08-23 layout had no reference to another shell module (shell-crate-boundary-survey). So the direction eroded within four months and nothing guards it.

## 3. Findings

### A1. Break the shared cycle: the command table out of layout, three values to the bottom
- Where: layout/commands.rs + layout/commands/ (3,519 lines); ui_text.rs:10-11 (RefusalSite, SettingsService); theme.rs UiTheme; state/codec.rs:211 fnv1a_hex.
- Evidence: LayoutPorts (layout/commands.rs:941) holds layout, themes, settings, restore, launch blocks: it is the shell's whole bus table, not layout's. It has 53 effect declarations, among them settings.*, restore.*, agent.spawnInto, agentPresets.showBlocked. Simulation [M]:
  | Change | Remaining shared cycle |
  |---|---|
  | none | 10 modules |
  | commands out only | 9 modules (launch_block leaves) |
  | values moved only (ui_text leaf, UiTheme, fnv1a) | 9 modules (ui_text leaves) |
  | commands out + ui_text leaf + UiTheme | 4 modules (layout, state, theme, shell_surface) |
  | all of them | none; layout reaches only file_hooks and ui_text |
- Cost today: layout cannot be read, tested or moved without settings, theme, restore and launch blocks; any module may call any other and nothing reports it. A new non-layout bus command (settings, restore) has to be put in layout/. commands.rs had 27 commits on master since 2026-11-15, the most of the files counted.
- Change: move layout/commands* to a top-level module (for example src/bus/); move RefusalSite into ui_text and Lang::from_settings to ui_language; UiTheme to its own small file; fnv1a_hex to base or beside file_hooks. Then add the allowed imports of layout to a boundary test; tests/pc_boundary.rs already parses the sources with syn.
- Gain: direction enforced by a test, at the price of a move. It also removes the main obstacle to a later crate.
- Size: M (pure move + about 6 call sites of from_settings + the test). Risk low: compiler, tests/layout_commands.rs (213 tests, golden name list), daemon_client tests that import make_table. Must move along: scripts/harness-word-gate.txt lines 125-129 and the path named in comments of agent, daemon and page.
- Branch: iii. layout/commands.rs 10 changed lines on mobile (chrome-ui 7), theme.rs and ui_text.rs also edited by mobile; state/codec.rs and layout/commands/ almost untouched. Do it right after the merge.
- Decision: yes, light. ADR-0155 decision 1 puts a declaration beside its producer, and layout/mod.rs cites it for this place. The new place stays in src-tauri, but the rule needs one sentence. Main can propose it with A2 as T-75's first criterion.

### A2. One edition of each layout write instead of two
- Where: layout/apply/tabs.rs and slots.rs. Pairs: switch_tab, close_tab, rename_tab, focus_slot, close_slot, split_slot, assign_agent, set_slot_content, set_usage_slot, each with an _at twin (9 pairs). The page calls the first (commands/layout.rs), the bus the second (layout/commands/*_verbs.rs).
- Evidence: each pair repeats lock, write, snapshot, tab list, resync, notify. Two commits had to change both sides: fd93efad7 (focus that changes nothing stays silent) and c14011a0e (check_write on settings slots). ADR-0081 rejected "two code paths that must be kept in sync", and the header of commands/layout.rs says a click and an LLM call "land on the same function"; for these nine that is no longer true.
- Cost today: a rule added to one edition only makes a click and an LLM command behave differently, with no compile error. No existing difference in effect was found in the pairs read.
- Change: one private body per write that takes a closure picking the place inside the lock. slot_move.rs move_slot(pick, with_rows) already does exactly this in the same folder. The two public functions stay as thin wrappers, so error texts and layout rows do not change.
- Gain: one place per rule; also closes L7 of the 2026-12-27 survey and AP-1 / AP-2 of the older clean-up list. New here: the id/target pairing and its two commits (the old plan kept the two editions apart).
- Size: S to M. Risk: focus must stay without resync (ADR-0066), order resync in the lock and notify after it (ADR-0006); guarded by tests/layout_apply.rs (181) and layout_commands.rs (213).
- Branch: ii. slots.rs and tabs.rs are untouched by both branches. L7's reason to wait is gone.
- Decision: no.

### A3. preset_drafts out of layout, then split
- Where: layout/preset_drafts/ (2,228 lines; mod.rs 2,025 is the largest production file of the shell).
- Evidence: it names nothing in layout [M]; its outside contacts are file_hooks and fnv1a_hex; it has its own ports (DraftDaemon, DraftEvents, disk, clock). One impl holds restore from disk (read_files 141), save (save_marked 116), structural moves (apply_map 226), checkpoint (209) and the quit hold.
- Cost today: a persistence and sync engine sits in the module everything depends on. apply_map and checkpoint both maintain the same per-entry disk fields (written, superseded, orphans, due), so a change to one has to be checked against the other by reading [I].
- Change: move the folder to the top level; split by subject (entry and files, save, structural, checkpoint, quit). Consider small methods on Entry for the disk-state steps.
- Gain: layout gets 16% smaller and is only layout; a change to saving is made in a file about saving. The split alone is L4 of the last survey; the misplacement is new.
- Size: S for the move, M for the split. Risk medium for the split: lock scopes and the "old file goes last" rule (ADR-0525); guarded by its own tests.rs (2,489 lines).
- Branch: iii, small: mobile changes 27 lines in two files.
- Decision: no.

### A4. pc/commands/spare.rs is window machinery, not a command file
- Where: pc/commands/spare.rs (375 raw lines): one invoke (window_role), ten functions called by pc/windows, pc/run and others (claim, commit, release, opening, spawn_spare_build, is_spare_window ...).
- Evidence: 11 of the 12 references from pc/windows to pc/commands go to this file; the twelfth is tab_drop::push_window_frame (placement.rs:1014).
- Cost today: windows and commands depend on each other, so "commands are thin" cannot be stated or checked on the PC side; the prewarm rules are spread over spare/, commands/spare.rs and windows/popout.rs.
- Change: move all but the invoke to pc/spare/ (or pc/windows/). Optional next steps: a render port for pc::tray::post_render (6 calls from windows) and the first-hide notice out of tray.
- Gain: pc/windows no longer needs pc/commands except for one push. Honest limit [M]: this move alone does not break the pc cycle of 10. With the frame push, HIDDEN_ARG, post_render and notices also cut it falls into groups of 3 and 5.
- Size: S. Risk low; pc/spare/tests.rs and popout tests. Lock order (layout, pool, first-paint gate) is in the file header and must move with it.
- Branch: iii: the file is new on the mobile branch (moved from commands/spare.rs).
- Decision: no.

### A5. Thirteen invokes build their ports by hand
- Where: commands/layout.rs: 13 handlers take app, state, router and client and build RouterSubs and TauriEvents each time; OwnedEvents, OwnedSubs and OwnedSpawner exist only to lend the same logic to the table.
- Cost today: about 10 lines of plumbing per handler, and a new port means editing every signature. No wrong behaviour found.
- Change: manage one Arc of the three layout ports (state, subs, events) at Shell::connect; handlers and LayoutPorts both take it; the borrowed adapters go.
- Do not route the page's layout calls through the bus table: argument shapes, null handling, errors and answers differ on purpose. library_screen_command shows the table route where they are equal.
- Size: S. Risk: the ports exist only when the daemon client was made (ADR-0292); keep open_settings' explicit refusal for that case. No direct test of the invokes; compiler and a run of the app.
- Branch: iii: mobile rewrites 173 lines of the file. Decision: no. Value low; take it with the next change there.

## 4. Answers to the questions
1. Units and cycles: section 2.
2. Spread or mixed jobs: A1 (bus table), A3, A4. manager.rs: 1,642 production lines (its tests start at line 2,143 of 6,871); one job (the model). library_view, find_focus and reference_graph add their own impl blocks beside it, which works.
3. Pure already: 67 of the 207 source files (tests included) match `use tauri` or `tauri::` in a text search that also counts comments, most of them in pc/, commands/ and mobile/. layout has no Tauri type (its matches are comments and strings); tab_drop has none; in daemon_client only events.rs, refusal.rs and one constructor in mod.rs; in state only boot_plugin.rs (landing.rs uses a Tauri type in tests). No business logic was found that needs a window to be tested in the shared part. pc/ was checked by graph and symbols only.
4. Hand-written repeats:
   - Handlers beside the table: same operations are declared twice, but both end in shared services (settings, restore, keybindings has no bus twin). Real cost only in A2.
   - Stores: all use base file (parse, classify, write_policy, write_atomic) and OS_HOOKS. settings and keybindings share the three-lock shape but differ on purpose: merge of changed keys against compare-and-replace with staged recovery (ADR-0528, ADR-0529). A common store would hide those rules; leave it.
   - state/boot.rs BootFiles and saver.rs StateFiles overlap in four methods with equal bodies. About 20 lines; not worth an item.
5. A layout crate: not now.
   - 2026-08-23: 78% without Tauri, no cycle, two crates recommended, undecided. 2026-08-26 / 2026-10-20: split when it can stand alone and the cost is only fixed; when types or ports must move first, only for a real gain.
   - Since then: shell tests run in CI (ADR-0174), so that motive is gone; layout tripled (4,222 lines then, 13,610 now, counted differently); direction eroded; ADR-0551 chose one shell crate and a syn-based boundary test and kept a shared-shell crate possible for later.
   - Cost today: state/convert.rs:357 has an inherent `impl ViewManager`, which another crate cannot have; 37 pub(crate) lines in layout outside commands and drafts; the ts-rs export folder; CI gates that name layout paths. No second consumer; build time was not measured.
   - After A1 and A3 the layout core is about 7,860 lines with contacts only to ui_text and file_hooks. Decide T-27 then. ADR-0151 decision 4 says a test can hold the direction, which A1 gives. For T-75 the working criterion is already visible: rules in modules without Tauri, adapters in commands/, pc/, mobile/; direction held by a test.

## 5. Looked at and fine
- layout/apply ports and lock discipline; layout model files (bands, dock, tree, geometry).
- tab_drop: plan (pure), wire, handler; the mobile branch already took the Tauri half out.
- state/: boot decides, saver writes, restore answers, convert is exhaustive by design; mobile already moved placement.rs to pc/windows. codec, convert and landing were seen by symbols and headers only.
- daemon_client/link/route.rs: RouteState::event is 208 lines, but one state machine with stated rules. connection.rs (2,022 lines): caller side (LinkClient) and actor (Driver) share one ordering contract (the gate); a file split into client and driver is possible, but both branches edit it (mobile 415 changed lines), so not before the merge. No concrete cost was found beyond size.
- settings registry, keybindings service.
- shell.rs connect (105 lines) and pc/run.rs run (280): start-up order in one place.

## 6. Not looked at / unverified
- pc/tray, pc/sign_in, pc/discovery, pc/daemon, mobile/link: graph and names only, bodies not read.
- pc/windows/placement.rs, popout.rs, ui_host.rs: symbols and imports only; whether more of their logic could be pure is open.
- library_view.rs, reference_graph.rs, find_focus.rs bodies; most of restore.rs, saver.rs and preset_drafts save/checkpoint paths.
- No build or test was run: that the moves in A1 compile is inferred from the graph.
- Equality of the nine pairs was judged by reading tabs.rs and slots.rs, not by a test.
- T-27's 209 old tests: not examined.
