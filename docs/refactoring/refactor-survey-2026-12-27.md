# Refactoring survey, 2026-12-27

- **Commit surveyed:** db59c7eaa (origin/master, detached checkout). Read only: no build, no test run, no app start, no commit.
- **Method:** own scripts over the tree. Rust: a lexer that blanks comments and strings and drops items under a test cfg; code lines, function lengths, identical runs of 8+ lines, names that occur once in production code. TypeScript: the compiler's AST for size, functions and exports, plus an import graph. i18n keys, npm and cargo dependencies, Tauri handlers and wire variants were checked by name search. History: git log origin/master since 2026-11-15 and since 2026-12-22. Every item below was then opened in the code. Branch overlap = git diff origin/master...origin/v0.5.0/<branch>.
- **Limits of the scripts:** near-duplicates with renamed identifiers are missed; a name that also occurs elsewhere hides an unused item; line counts are not made the same way as in the 2026-12-22 survey, so compare them only roughly.
- **Size now:** Rust 157,546 production code lines in 484 files (plugins, tools and fakes included); frontend about 38,960 in 290 files (en.ts and ko.ts included).

## 1. Open rows of the 2026-12-22 survey

| Row | State now | Evidence |
|---|---|---|
| connection_core.rs dispatch, agent commands.rs, layout/commands.rs, asset-library lib.rs, layout/apply.rs | done (S82) | dispatch is 188 code lines; declaration blocks stay whole |
| ops.rs, service.rs | under way (S85) | - |
| codex/transport.rs, claude/leftover.rs | moot | files are gone; ACP and the plugin replaced them |
| command_request_id twice | done (S80) | AgentCommand::request_id_at |
| Two capped-slot reservations | open, item L5 | command_delivery.rs reserve_local_slot, reserve_resolve_slot |
| Register / Update arms | tried in S82, came out longer | S82 README |
| PresetView / AgentPresetsView answers repeated | open, item L8 | 7 "must not differ by a character" notes in agent commands.rs |
| library_commands.rs table wiring | open, item N2 | insert is 364 code lines |
| PresetSection / ListName same six words | open, not worth it alone | agent library_commands.rs, asset-library format/read.rs |
| Tail of delete / relocate in ops.rs | open, belongs to S85 | identical 13 lines at 1573 and 3259 |
| Per-vendor usage_probe copies | moot | parsers live in the plugin and differ in content |
| createClaudeProfile / createCodexProfile | done | one createHarnessProfile |
| 12-argument constructor agent_conn / connection_core | open, not worth it | a missed argument does not compile |
| agent transport/ and the transport crate share a name | open, not worth it | rename only |
| CommandListEntry.available always true | open, item L9 | catalog.rs sets true at both sites |
| "use tauri" gate regex misses other spellings | open, item L6 | six copies of the same regex in ci.yml |
| child_pids doc names only the test use | moot | all callers found are tests; the doc now also warns about reused parent ids |
| Shell copies the read/write marker | open, not worth it | the comment gives the reason: the webview must send it |
| CreateProfile skips the LLM backend policy | moot | the policy was removed (commands/harness_choice.rs) |
| Clock copies | open, decided: T-231 | transport clock.rs; UsageClock stays apart by ADR-0275 |
| No clippy, eslint, machete or knip in CI | still true, not proposed | S80 removed much by hand; this survey found one more small batch |
| T-148 frontend split | open, ground changed | item D1 |

Clean-up rows of cleanup-E-five-files.md: CC-2, CC-5, CC-7, AC-1, AL-1, AP-3, AP-4 done. Seen still open: AC-2 (in N2), AC-3 (L8), AP-1 (L7), AL-4. The other rows were not re-checked.

## 2. Do now

### N1. The harness-word gate excuses code by line number
- **Where:** scripts/harness-word-gate.txt, 21 entries of the form path:from-to (6 of them in en.ts and ko.ts); parser in scripts/harness-word-gate.mjs.
- **Evidence:** en.ts and ko.ts are the most changed frontend files (63 and 62 commits since 2026-11-15). Any line added above an entry breaks the gate. Commits 0d9e32620, c607b11b3, cdd23ece9, 67dc4aed1 and 7741c5db3 renumbered 38 entries. The mobile branch renumbers the same lines again.
- **Gain:** adding a UI text no longer breaks a gate, and an entry can no longer slide onto other code.
- **How:** path@symbol entries already exist; use them where one symbol covers the lines. For the text ranges, either one entry per key or a begin/end comment marker as check-hangul.mjs has.
- **Size:** S. Behaviour of the app unchanged. No user decision.
- **Risk / guard:** an entry that covers too much hides a new word; src/util/harnessWordGate.test.ts and the gate itself guard it.
- **Branches:** mobile-client, mobile-client-daemon and chrome-ui edit the list. They take the new list and drop their renumbering.

### N2. Split library_commands.rs and plug its table through one helper
- **Where:** crates/engram-dashboard-agent/src/library_commands.rs: 2,033 production lines, 5,691 in all; 39 commits since 2026-11-15.
- **Evidence:** it holds the port types, answer conversions, table wiring, library verbs, preset verbs, agent-preset verbs and refusal texts. S82 split its sibling commands.rs and left this file. Each wired command writes its name twice, once in insert and once in the expect text: 41 such texts here, 17 in commands/table.rs, 10 in the daemon's link/peer/commands.rs. The shell already has a helper, plug (layout/commands/table.rs).
- **Gain:** a library command is changed in a file of its own subject, and a wiring failure can no longer name the wrong command.
- **How:** first a pure move by subject; then a second commit puts plug beside CommandTable in the command crate for the agent crate and the shell.
- **Size:** M. No decision.
- **Risk / guard:** low; the crate's inline tests and tests/command_declarations.rs. src/lib/launchText.test.ts reads this file as text for tag_key_fix, so that function's new place must be given to the test.
- **Branches:** none edit it. Leave link/peer/commands.rs until chrome-ui and mobile are in.

### N3. Split asset-library edit.rs
- **Where:** crates/engram-dashboard-asset-library/src/edit.rs: 2,069 production lines, 5,409 in all; 43 commits since 2026-11-15, the most of any file there except lib.rs.
- **Evidence:** four subjects: building the preset view (preset_get, view_base, view_parts, complete_view); the draft check and its candidates (preset_check is 172 lines, then Candidate, plan_candidates, judge, closes_cycle); the folder preview; the edits and the write path (edit, rewrite_in, add_items, reorder_*).
- **Gain:** a change to the check or the view no longer sits in the file that holds the locked write path.
- **Size:** M, pure move. No decision.
- **Risk / guard:** low if rewrite_in and admit move whole; their order of checks is stated in the file header, which must go with them. Large inline test set.
- **Branches:** none edit it. S85 works in the same crate (ops.rs), so start after it.

### N4. Remove what nothing uses
| What | Evidence |
|---|---|
| agent usage/text.rs display_text, has_word | callers are only their own tests since the usage parsers moved to the plugin; is_unprintable stays (usage/detail.rs) |
| agent backend/hooks.rs rewrite, rewritten | callers are only its own tests; the plugin has its own copy. path_rule stays (asset-library resolve.rs) |
| agent name.rs resolve_display_name | only tests; its doc says manager and daemon share it, which is false |
| agent profile.rs get_presented | one test |
| agent-harness-api type aliases HarnessId, FnName | 0 uses |
| daemon dependency tower | 0 uses; only tower_http is used |
| npm @radix-ui/react-context-menu, react-dropdown-menu, react-tooltip, @xterm/addon-web-links | 0 imports in src, also on chrome-ui and mobile-client-daemon |
| src/App.css (empty) | 0 importers |
| i18n key presetEditorB.graphFailed | same text as graphLinks.graphFailed, read only by a test |
| easeOut (reorderGeometry.ts) | only tests |

- **Gain:** nobody edits the dead copy of a rule by mistake; four packages fewer to update and license.
- **Size:** S to M. No decision.
- **Risk / guard:** the agent's hooks tests cover more placeholder cases than the plugin's two. Move the missing cases to plugins/builtin-agent-harnesses/src/hooks.rs before deleting rewrite. Compiler, tsc and the bindings gate catch the rest.
- **Branches:** one-line overlaps in package.json and daemon Cargo.toml (mobile) and en.ts (mobile, chrome-ui).

### N5. One rule for "this agent cannot be used now"
- **Where:** src/components/slot/TerminalSlot.tsx, DomSlot.tsx, RichSlot.tsx.
- **Evidence:** the same 10 to 15 lines in each: ended status, missing from the loaded list, connection lost, subscription down, preparing. The comments say the decision is the same for all three. Commit 67dc4aed1 had to add "preparing" to all three.
- **Gain:** a new agent state is added once; a slot can no longer accept input where another shows the cover.
- **How:** a hook, for example useAgentAbsence(agentId, phase), returning gone, connected and unavailable.
- **Size:** S, behaviour stays. No decision.
- **Risk / guard:** RichSlot also uses gone alone, and TerminalSlot allows no agent id. Component tests of the slots exist.
- **Branches:** chrome-ui edits TerminalSlot and RichSlot, in other lines.

### N6. trash.rs replace_file repeats base write_atomic (T-214)
- **Where:** crates/engram-dashboard-asset-library/src/trash.rs, one caller (exclude_trash); base file.rs write_atomic.
- **Evidence:** both make a new temp, redraw a taken name, sync, rename with retry and sync the folder. They already differ: the error after all draws is AlreadyExists here and Other in base.
- **Gain:** a fix to safe writing reaches this file too.
- **Size:** S. No decision. Base also creates a missing parent folder; the caller has just made it.
- **Risk / guard:** low; the exclude tests in trash.rs.
- **Branches:** none.

## 3. Do with the next change there

| # | Item | Why not now |
|---|---|---|
| L1 | agent manager.rs: 2,423 production lines, 36 commits since 2026-11-15, open_reserved 255. Move activation / resume verdicts and creation beside manager/preparing.rs | the runtime's order rules; tests in it read its text. Mobile changes 3 lines. First candidate after N2 and N3 |
| L2 | daemon link/peer/runtime.rs (2,536), PcConnectionTab.tsx (1,273), AgentList.tsx (847), PresetEditor.tsx | chrome-ui and mobile-client-daemon rewrite them |
| L3 | asset-library launch.rs launch_check (357 lines) | one long check in a fixed order; split its phases when one changes |
| L4 | shell preset_drafts/mod.rs (2,025): apply_map 226, checkpoint 209; types, restore, save and quit in one file | 7 commits since 2026-11-15; mobile edits it |
| L5 | command_delivery.rs: two capped-slot reservations | mobile edits the file; texts and guards differ |
| L6 | ci.yml: six "use tauri" text gates to one check of direct dependencies, which no spelling can pass | mobile edits ci.yml. The gates job is 1,489 lines, with one pass/fail block copied throughout |
| L7 | layout/apply/slots.rs: split, close, assign and set content repeat lock, write, snapshot, resync, notify | mobile edits the old apply.rs |
| L8 | Shared answer types in declare_commands! (7 repeated structs) | decision: changes generated types and schema |
| L9 | Wire: AcquireInput, ReleaseInput and ListCommands have no sender in shell or page; available is always true | decision: wire change; take it with the next protocol change |
| L10 | Tauri handlers agent_spawn, agent_kill, agent_interrupt, agent_write_stdin, agent_resize, settings_schema: no caller found in the repository | decision: agent.rs names them as an LLM path beside the command bus, which CLAUDE.md speaks against. Whether the bus covers writing input and resize is unverified. Mobile edits these files |
| L11 | cli engram.rs: the checks before a verb's own answer check are the same in the query and agent deciders, and partly in send | small; when an exit code changes |
| L12 | CLAUDE.md "Backend extension" says harness knowledge lives only in the agent crate's backend; it now lives in plugins/builtin-agent-harnesses | one line; mobile edits CLAUDE.md. It can send a change to the wrong place |
| L13 | src/lab/terminal/ (95 lines) has 0 importers | chrome-ui edits TerminalView.tsx and adds src/lab/ui-parts; remove it after that merge |

## 4. Needs a decision

**D1. Frontend split (T-148): a criterion.** The ground has changed: the frontend grew strongly when the library screens were merged (23,003 code lines counted on 2026-12-22, about 38,960 now; counted differently).
- **Proposal:** one folder per screen; a screen imports only shared parts (components/ui, lib, i18n, keymap, api, store) and never another screen; shared parts import no screen.
- **What it would move today:** components/preset imports slots/library 21 times and slots/library imports components/preset 6 times, so the two are one unit or need a shared part between them. store imports components twice (dockedTree.ts, renderMode.ts) and commands once. commands imports components or slots 9 times.
- **Fine already:** no import cycle between files.
- **When:** after chrome-ui, which edits about 27 files in components/preset and 17 in slots/library.

## 5. Not worth it

- Wire types beside the agent's types (DropCause, InputCaps, AgentStatus and others): the crate boundary asks for both.
- find_workspace_root in daemon and shell: a deliberate copy, decided in ADR-0271 (which asks for a test that both give the same path; that test was not opened).
- hooks path_rule in host and plugin: both sides refuse on purpose; a shared home would add a dependency to the agent crate.
- The invisible-character table in host and plugin: the host masks again.
- The two mascots, harness export lists, Debug arms, constructors with many arguments.
- write_stdin_observed_if_epoch, restore_all, set_log_level: no production caller, but kept on purpose in comments or conventions.
- Test counters (tracking_len, live_token_count and others), try_upsert_if, resume_stream, setChatStyle, effectiveOpen: many tests use them, or they are a library's interface.
- src-tauri lib.rs run (427) and daemon lib.rs run (365): start-up order in one place.
- saturation_pilot.rs: a measuring tool.
- common.emptySlot, defaultTabName, duplicatePreview: test seeds for t().

## 6. Looked at and found fine

- No Tauri use in the crates; no file cycles in the frontend.
- OS branches outside platform are held by a fixed file list in CI.
- Harness words outside the plugin are listed with an end (S52.5, T-263).
- No second control surface apart from L10.
- Other i18n keys are read, some through built key names (chat.toolGroup*).
- Adding a setting: the shell registry is the table; no repeated edit found worth an item.

## 7. Not looked at

- Test code, except where it guards an item. The three largest test files after S82 have 6,000 to 10,000 lines each.
- Near-duplicates with renamed identifiers; clippy, cargo-machete and knip were not run.
- PowerShell and batch scripts, docs beyond the ones named, and the Android files of the mobile branch.
- ledger.rs, peer.rs, iroh.rs, acp/, plugin-host, runtime/store.rs: sizes and duplicates only, not read through.
- The remaining rows of cleanup-E-five-files.md (LC-*, AL-2 to AL-7, AP-5 to AP-7).
- The cost of adding a slot kind was not measured: SlotContent and its kinds are named in about 18 shell files and the page's LayoutLeaf, tabs and commands. The type's comment plans a registry (ADR-0428).
