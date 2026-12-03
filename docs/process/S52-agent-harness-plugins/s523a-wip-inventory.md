<!-- Working note for the S52.3a coders (2026-12-04): inventory of the parked branch wip/s523a-rust-partial (bbd24674) by a read-only scout. Claims are the scout's; the code is the truth. -->

# S52.3a WIP inventory: wip/s523a-rust-partial (bbd24674, base 49678249)

Method: read-only (git show/diff/grep against refs). Nothing was built or run, so "compiles" and "green" are inferred, not verified. The brief's facts match the repo (111 files, base, commit).

## 0. Headline
- The WIP covers TRD chunks 1-6 (rename+port, ids/doors, profile/wire, bus, asset library, shell) almost completely and to a good standard. It predates ADR-0448, so the policy (llm_create), the claude default on bus spawn --cwd and the old flag names are all still in it.
- The shell part the coder was last on (relay HarnessesChanged, spawn changes) is in the commit and looks finished: route.rs, events.rs, protocol_state.rs, test_support.rs, apply.rs, commands/layout.rs, layout/commands.rs gen 24, tests/layout_*.rs.
- Nothing in src/ (frontend), no grep gate, no CI change.
- RISK: the WIP changes the wire (SpawnByCwd.launch, CreateProfile.launch, AgentProfile.command = {kind:"Harness"|"Program"}), but the frontend still sends and reads the old shapes (src/api/protocolClient.ts:893 sends SpawnByCwd{cwd,backend}; :953/:974 send CreateProfile{backend,output_format}; src/api/types.ts:94-96 uses kind 'Claude'/'Codex'/'Shell'). The vitest fixtures use the old shapes too, so tsc and vitest stay green while the running app cannot create agents and misreads profiles. The frontend wire fix must land before anything is merged or run in the GUI.

## 1. TRD S52.3a contract items
| Item | Status | Files |
|---|---|---|
| AgentBackend -> AgentHarness trait; CallCtx and HarnessCallError on guest-bound methods (§3.3) | done | agent backend/harness.rs (new), backend/mod.rs, claude/*, codex/*, shell/mod.rs, settings_check.rs |
| GeminiBackend stub removed | done | backend/gemini/mod.rs deleted |
| HarnessLookup port: get/known/list, HarnessHandle, HarnessUnavailable 5 variants, LOADING_WAIT 2 s, resolve() routes Program natively (§3.2) | done | agent harness_lookup.rs (new), backend/native.rs (new) |
| Daemon registry: native first, reserved ids (claude, codex, shell), plugin harness = NotYetSupported, wait_while_loading, revision + on_change | done | daemon harnesses.rs, lib.rs; plugin-host registry.rs, runtime.rs (StateSignal) |
| harness.list rows: source, selectable(+why), modes, plugin/folder optional | done, BUT the rows also carry llm_create (conflicts with ADR-0448) | agent commands.rs, bindings HarnessRow.ts, HarnessSourceWord.ts, LlmCreateRow.ts |
| HarnessesChanged{revision}, PROTOCOL_VERSION 10, daemon fan-out, shell relay as Tauri event "harnesses-changed" | done (frontend listener missing) | protocol messages.rs, lib.rs; daemon connection_core.rs; src-tauri route.rs, events.rs, protocol_state.rs |
| Activation holds its handle; profile-level queries go through the port; SpawnProfile mode decision moved into spawn_blocking | done (connection_core.rs ~1835) | manager.rs, manager/prelaunch.rs, connection_core.rs |
| CallCtx deadline from the launch budget for spawn/wake | partial: manager.rs:883/1641 use CallCtx::capped() (5 s), not the launch budget | manager.rs |
| Id folding at every entry (wire, profile, usage, settings, for_word) | done, tests present (profile.rs, domain.rs AgentBackendKind trim, native.rs) | profile.rs fold_harness_id, protocol domain.rs |
| Unknown id refused at the doors with today's wording (unknown_id_text, door_ids) | done for agent.new, spawn, CreateProfile, SpawnByCwd. Shell pre-check removed: apply.rs parse_backend gone (SpawnChoice) | commands.rs, connection_core.rs, src-tauri apply.rs |
| launch::backend_word = harness id or "shell" | done + test | agent launch.rs |
| Profile AgentLaunch{Harness{harness,mode,extra_args} / Program}, schema_version 1, no migration, old file copied aside via .corrupt | done | profile.rs, persistence/mod.rs, session.rs, types.rs, turn.rs |
| Wire AgentSpawnCommand Harness/Program; SpawnByCwd/CreateProfile carry launch | done | protocol domain.rs, messages.rs, bindings |
| Usage wire keeps AgentBackendKind; bus usage takes an id string | done | domain.rs, commands.rs usage_vendor_of, daemon usage_service/bus.rs |
| agent.newProgram (R9) | done (verb, schema, help line, ts bindings) | commands.rs, bindings AgentNewProgram*.ts, prompts/engram-help.md |
| Catalog generations bumped (agent 10, shell 24); agent.spawnInto/agent.spawn gain output_format | done (old names) | commands.rs, src-tauri layout/commands.rs |
| Asset library Backends::for_word tri-state (Unknown/Unavailable/Ready); one port shared with the manager | done | asset-library backends.rs, edit.rs, launch.rs, resolve.rs, validate.rs, format/*, lib.rs |
| architecture.md I13 (port contract) | done; still needs the ADR-0448 wording | docs/reference/architecture.md |
| ADR-0448 (1): bus agent.spawn --cwd requires a harness | CONFLICTS: commands.rs:2908 unwrap_or(SPAWN_CWD_DEFAULT_HARNESS="claude"); engram-help.md says "backend omitted = claude" | commands.rs, prompts/engram-help.md |
| ADR-0448 (2): --harness/--mode/preset.setHarness/MISSING_HARNESS, no alias | MISSING: old names everywhere (schema has 85 "backend" hits; help has 19 lines; the daemon const MISSING_BACKEND, which is a const name plus text, not a bus code string) | commands.rs, library_commands.rs, bindings (~25 .ts files name backend), src-tauri layout/commands.rs, prompts/engram-help.md, daemon connection_core.rs |
| ADR-0448 (3): no llm_create / LLM_BACKEND_POLICY | CONFLICTS: re-implemented per-registry (llm_creation_refusal, NO_POLICY_DECLARED, LlmCreate, policy checks in verb_new/create_and_start/duplicate/SpawnByCwd, policy tests incl. every_wire_backend_declares_an_llm_policy, new_advertises_exactly_the_backends_the_llm_policy_opens) | harness_lookup.rs, native.rs, commands.rs, daemon connection_core.rs, harnesses.rs, plugin-host registry.rs + manifest.rs + 11 tests/plugins/*/plugin.toml, src-tauri apply.rs:859 comment |
| §3.5 frontend (harness-display, create menu from harness.list, refresh on event, Disabled notice, i18n templates, wire types) | MISSING | src/ untouched |
| §3.6 grep gate (scripts/harness-word-gate.txt, gate script, CI) | MISSING. A rough count by me (case-insensitive, comment lines and test modules skipped) finds 557 lines in 64 files (base: 572 in 67). Almost all are in allowed exception classes: native folders, usage chain, launch.rs notices, display tables | none |
| §4 tests: door tests for NotYetSupported at each door, the no-policy test, the spawn --cwd refusal, old-flag BAD_ARGS, vitest create menu, live lanes, real door runs, GUI | partial: port, registry, folding and Backends tri-state tests exist; the ADR-0448 tests and the frontend/live/GUI checks are missing | |
| Duplicate of a Program original still refused | not checked | commands.rs verb_duplicate |

## 2. Files changed per crate (flag = needs a look)
- agent (55): new backend/harness.rs (trait+CallCtx), harness_lookup.rs (port), backend/native.rs (registrations, NativeHarnesses, encoder exception). backend/mod.rs shrank to free functions over &dyn AgentHarness; claude/codex/shell modules renamed to the trait with CallCtx. commands.rs (+1515/-…): the verbs take harness ids, harness.list rows, newProgram, usage by string. Also profile.rs, manager.rs (+with_harnesses, resolve once), prelaunch.rs, launch.rs, session.rs, output_core.rs, settings_check.rs (SettingsView), 13 bindings, 14 tests.
  FLAG: llm policy code and tests (harness_lookup.rs:132-210, native.rs:30-56,110, commands.rs:2405-2420,3062,3189,3590 plus tests ~4100-4200, 5353, 5442, 5706, 5750, 7249-7320); SPAWN_CWD_DEFAULT_HARNESS; CallCtx::capped() at spawn/wake; stacked "// ADR-0348 // ADR-0441" marker lines around verb_spawn (cosmetic). No TODO, todo!() or commented-out code was added (the one TODO at manager.rs:1660 comes from S25).
- asset-library (16): backends.rs (AgentBackends::new(port), SettingsAnswer tri-state, native() helper); for_word callers get a CallCtx. FLAG: none. The unimplemented!("word-only fake") calls are test fakes. Open: the error codes backend-tag-unknown, backend-tag-not-allowed and later-backend, and the preset row "backend" fields, sit on the LLM-visible surface (ADR-0448 "grep finds nothing"), so scope needs a decision.
- daemon (17): harnesses.rs (DaemonHarnesses = the port), lib.rs (one port into manager, table and library; on_change -> harnesses_changed_port), connection_core.rs (launch-union arms, door checks, HarnessesChanged fan-out, test updates), control/commands.rs + mod.rs (make_daemon_table takes HarnessLookup), usage_service/bus.rs (id string), bins, 7 tests. FLAG: llm_policy field/tests (connection_core.rs:1208, 5853-5985), harnesses.rs:131 and tests 207-246; MISSING_BACKEND const name.
- plugin-host (2): registry.rs (scan_reserving, wait_while_loading, revision, on_change, admitted), runtime.rs (StateSignal). FLAG: new HarnessRow.llm_create (manifest.rs:48 field from S52.2 must go too, plus 11 test manifests).
- protocol (7): domain.rs (AgentSpawnCommand Harness/Program; AgentBackendKind usage-only, trimmed), messages.rs (launch fields, HarnessesChanged, v10 test), lib.rs (v10), 4 bindings. FLAG: none.
- src-tauri (11): SpawnChoice replaces AgentBackendKind; parse_backend removed; spawnInto output_format; gen 24; HarnessesChanged relay; tests. FLAG: apply.rs:859 stale policy comment; flag names to rename (backend/output_format); SpawnChoice.backend field name.
- docs/prompts (2): architecture.md I13; engram-help.md (newProgram line, wrong spawn --cwd line, old flags).

## 3. Known-failing tests: likely cause
In every case the WIP's committed test code is already edited to match its production code. My inference: the lost log came from a run before these last edits, so each needs a fresh run.
- command_declarations x4 (declared names, catalog gen 9, create verb fields, read/write count): the test file now expects agent.newProgram, generation 10, an open-string backend and 31 Write verbs. All match commands.rs (catalog_version 10). Likely green now (inferred). ADR-0448 will change them again (flag names, setHarness).
- ts_export: the test exports AgentNewProgram* and the binding files exist. If it is a drift check, the cause is checked-in bindings not regenerated after the last commands.rs edit (inferred; HarnessRow.ts/LlmCreateRow.ts are in the commit).
- daemon both_ws_activation_sites…: the activation sites at connection_core.rs 1383 and 1837 are mgr.* inside spawn_blocking within the 4-line window. Probably failed earlier while the mode decision was being moved; looks satisfied now (inferred).
- daemon create_profile_without_a_backend…: asserts MISSING_BACKEND mentions "`launch`" and "harness.list"; the const at :600 does. Likely green (inferred). Will change with MISSING_HARNESS.
- daemon list_commands_merges… / the_daemon_table_holds_every_cli_agent_verb / control_agent the_listing_carries_both_sources…: the expected name lists now include agent.newProgram (count 42). The likely earlier cause was the missing newProgram entry. These change again with preset.setHarness.
- daemon a_table_without_usage_limits… / a_waiting_bus_request…: they pass backend "Claude" and expect the folded "claude" in the text and row. commands.rs:2743 formats the folded id. The likely earlier cause was the switch from the AgentBackend enum to a string (unfolded). They change again with --harness.
- protocol library_changed…version_is_9: renamed in the WIP; the pin moved to harnesses_changed_carries_its_revision_and_the_version_is_10 (messages.rs:1655). Stale name.
- Not in the known list but at risk: ws_e2e, control_send, mail_gate, launch_kits_live, src-tauri layout_apply/layout_commands (all edited; status unknown).

## 4. Remaining work and chunks (each ends with the workspace building and the qa.md test lanes green)
WIP already covers: rename+port, ids/doors, profile/wire, bus, asset library and shell, apart from the gaps below.

Chunk 1: take over the WIP, apply ADR-0448 (3) and (1) (~25 files). First build and run the full suite to get the real failing list. Then delete llm_create / LlmCreate / llm_creation_refusal / NO_POLICY_DECLARED and their door checks and tests; drop the manifest field and the 11 test manifests; make bus agent.spawn --cwd refuse a missing harness and add its door test; fix the apply.rs comment; use the launch budget in CallCtx at spawn/wake.
Files: agent harness_lookup.rs, native.rs, commands.rs, manager.rs, bindings HarnessRow.ts, LlmCreateRow.ts (delete), commands.schema.json, tests/command_declarations.rs; daemon connection_core.rs, harnesses.rs; plugin-host manifest.rs, registry.rs, tests/plugins/*/plugin.toml (11); src-tauri apply.rs.

Chunk 2: ADR-0448 (2) LLM surface rename (~30 files, the size depends on the scope decision below). backend->harness, output_format->mode, preset.setBackend->preset.setHarness, MISSING_BACKEND->MISSING_HARNESS (daemon const and text), catalog generations (agent 11? or keep 10 if never shipped; shell 25), engram-help.md, old-flag BAD_ARGS test.
Files: agent commands.rs, library_commands.rs, bindings (Agent{New,Spawn}Args, Usage*Args/Ok/Row, PresetSetBackend* renamed, Preset*/Preview* rows if in scope, commands.schema.json), tests command_declarations.rs, ts_export.rs; daemon control/commands.rs, connection_core.rs, tests control_agent.rs; src-tauri layout/commands.rs, tests/layout_commands.rs; prompts/engram-help.md; architecture.md. Plus any frontend consumer of renamed binding fields (preset editor, usage).
DECISION NEEDED: whether "LLM-visible surface" includes reply-row fields named backend (preset entry rows, usage row "backend") and the library codes backend-tag-unknown, backend-tag-not-allowed and later-backend. If it does, add asset-library edit.rs/validate.rs/format and the frontend preset UI, and chunk 2 goes past 30 files: split it into 2a (verbs/flags/help) and 2b (row fields and codes).

Chunk 3: frontend wire + display, no new UI (~25 files). src/api/types.ts, protocolClient.ts, agentClient.ts (SpawnByCwd/CreateProfile launch, AgentProfile.command Harness/Program); fix test fixtures (AgentList.test, AgentListReparent.test, mergeTreeNodes.test, richBranding.test, koreanRender.test, monitoringPickerFilter.test, protocolClient.test); src/harness-display/ (harnessDisplay.ts + mascots moved from ClaudeMascot.tsx/CodexMascot.tsx), richBranding.ts/.css, theme.css, font.css (dead --font-claude-*), agentCommands.ts default-id routing. This must land before any GUI run.

Chunk 4: create menu from harness.list (~12 files). This waits for the user's mock-up decision, per TRD §5. Covers harness.list client, the harnesses-changed listener, greyed/Loading/NotYetSupported rows, one Disabled notification + restart action, i18n per-mode templates (en.ts, ko.ts), the plain program entry, vitest.

Chunk 5: grep gate (~6-10 files). Gate script + scripts/harness-word-gate.txt built from a real run, a .github/workflows/ci.yml step, rewording of what stays outside the exception classes. Then QA: live claude/codex lanes in both modes, real door runs (screen create, CLI agent.spawnInto, bus agent.spawn --cwd), GUI dark.

Chunks 1 and 2 overlap heavily (commands.rs, schema, connection_core.rs, help). Run them in sequence. Merge them only if the coder's context allows; commands.rs is ~8.8k lines and was likely what exhausted the last coder.

## 5. Recommendation
Continue from the WIP branch. Reasons:
- Roughly 95% of its 111 files are TRD-conformant work that ADR-0448 does not touch: the trait rename, the port and registry, the profile/wire union, the asset-library tri-state, the HarnessesChanged path and the shell spawn changes. The pieces are consistent with each other (one port wired into manager, table and library; tests rewritten alongside).
- Every listed failing test is already edited to match.
- ADR-0448 asks for subtraction (policy) plus a mechanical rename. Both are cheaper on top of the WIP than redoing a ~100-file rename from base.

Caveats:
- Build state is unverified. Chunk 1 must start with a full build and test run.
- Review the WIP itself (never reviewed) together with chunk 1, focusing on commands.rs and connection_core.rs door paths.
- Keep it as an unmerged branch until chunk 3 lands (frontend wire break).

Most expensive step this time: diffing and reading the large agent commands.rs / daemon connection_core.rs at the WIP ref.
