# Shell survey, theme B: extensibility / plugins (shell side)

Tree read: I:/engram-qa/shell-survey, commit 713d51ad9 (detached, v0.5.0/feat/mobile-client). chrome-ui is an ancestor of this commit.
Read only: code, git history, text searches. Nothing was built, tested or started. "Read" = opened here; "inferred" is marked.
Branch status: (i) done by mobile, (ii) open and free, (iii) open, in files the branches edit.

## 1. Verdict

Build no slot registry and no plugin seam in the shell now. The expensive boundary (saved screens) already survives unknown slot kinds, and ADR-0060 leaves room for one generic variant that can be added later. What costs today is smaller: about seven places per slot kind that nothing checks. Two small changes close most of them and pay without plugins.

## 2. Findings

### F1. One checked table of slot kinds on the page
- Where: src/components/layout/LayoutLeaf.tsx (isAgentList .. isAgentPresets, readsPc, hasContent, the render chain, lines 235-335); src/commands/tabCommands.ts SLOT_CONTENT_TYPES (271) and validateSlotContent (305); src/commands/slotContentCommands.ts hideOn (186).
- Evidence (read):
  - The render chain ends in "foreign, else no PC, else the + of an empty slot". A kind without a branch is drawn as an empty slot. No type error, no log.
  - SLOT_CONTENT_TYPES is a plain "as const" list with no link to SlotContent['type']. A missing kind is refused by __engramCmd layout.setSlotContent.
  - hideOn lists every kind except empty and agent. A forgotten kind offers "Monitor agent" on a screen slot, and choosing it replaces the content.
  - validateSlotContent takes {type: string}, so its switch is not checked for completeness.
  - The mobile branch added one more per-kind fact, readsPc, as another hand-written condition.
  - hideOn was edited in five kind-changing commits since 2026-09-29: 846a3e424 (usage), d5b516f3d (peers in), e0707a6bd (reference graph), c14011a0e (settings), 9344f13d6 (library, agent presets); and in 3faffa530 (peers out).
- Cost today: four hand-kept places on the page per kind. I found no case where one was forgotten in a shipped state; this is risk and repeated work, not a known bug.
- Change: a DOM-free table with one entry per kind, typed over SlotContent['type'] (a mapped type with "satisfies"), holding readsPc, takesAgent (replaces hideOn) and the shape check. SLOT_CONTENT_TYPES becomes its keys. The renderers become a second total map beside LayoutLeaf.
- Gain: a missing kind does not compile. One place says how kinds differ. A later registry would start from this table.
- Size: S. Risk: low; keep the declared order and spelling of the types, and the agent branch as it is. Guards: ViewLayoutRenderer.test.tsx, tabCommands.test.ts, slotContentCommands.test.ts.
- Branch: (iii) LayoutLeaf (mobile +43/-18) and slotContentCommands.ts (1 line in each branch). tabCommands.ts is (ii). Do it after the mobile merge.
- Decision: no new one in my reading. ADR-0060 "Consequences" asks for a capability table "when the variants grow" (2 then, 8 now). ADR-0428 forbids moving kinds to a registry one by one; this moves none and covers all.

### F2. A test that ties the slot kinds, the bus words and the help text together
- Where: src-tauri/src/layout/commands.rs enum SlotContentKind; rows.rs SlotKind; types.rs SlotContent, SettingsTabId; prompts/engram-help.md lines 221, 222, 304, 305.
- Evidence (read): a new SlotContent variant forces a SlotKind (match in rows.rs kind), but nothing forces a SlotContentKind. Forgotten, the kind exists and shows in layout.get, but no agent can place it, which breaks "LLM-first control". The settings tab ids are also spelled in two command summaries and three help lines; types.rs lines 76-78 says the compiler does not see them. SettingsTabId::ALL is a hand-kept array: a variant missing there is refused on every write, and the spelling test walks only ALL.
- Measured: all 53 shell commands but one are named in the help file. The one, slot.resolveSpatial, left the help in a rewrite of the window section (caec91982). So the discipline has held so far.
- Change: in tests/layout_commands.rs, compare the two enums' words in the generated schema (SlotKind minus Unknown), and check that the help file and summaries name every word and every tab id; check every command name is in the help, with resolveSpatial as a stated exception.
- Gain: four silent places become a red test. Size: S, tests only. Risk: none for the app.
- Branch: (iii), layout_commands.rs (mobile +32/-7) and the help file; an added test merges easily.
- Decision: no.

### F3. catalog_version: hand-kept number and two hand-kept histories that nothing uses
- Where: src-tauri/src/layout/commands.rs lines 57-99 (generations 22-43 in prose) and "catalog_version: 43"; the same history from 27 on in tests/layout_commands.rs the_catalog_generation_is_pinned_to_the_declaration_set.
- Evidence (read): the daemon only writes the number to a debug log (connection_core/command_bus.rs handle_register_commands), and its comment, the protocol comment (messages.rs RegisterCommands) and inbound.rs all say a receiver must not compare it. It also travels as proto_ver, and a text search found no production code that branches on that. The pin test compares the number with itself, so a changed declaration with no bump stays green.
- Cost today: 20 non-merge commits changed the number since 2026-11-15, each writing the reason twice. Parallel branches collide: the S52 branch's 24 became 40, and the General tab was 41 on its branch (c1703db70) and is 42 here.
- Change: raise the number only when a command is added or removed (that is what "since" needs) and delete both prose histories; git has them.
- Gain: a wording change no longer touches a version, a comment and a test, and stops conflicting at merges.
- Size: S. Risk: low; the names golden stays. The macro doc in crates/engram-dashboard-command/src/macros.rs line 31 states the present rule and must change too; the agent crate (11), peer commands (6) and host_folders (1) follow the same rule.
- Branch: (iii), both files. After the merge.
- Decision: yes, small: change the "raise it on every declaration change" rule (macro contract, TRD §4-1; ADR-0166 applied it).

### F4. ADR-0428 points to a list that no longer exists
- Where: docs/decisions/0428-*.md, Decision bullet 2 and Consequences; types.rs comment on SlotContent.
- Evidence (read): the ADR says the touch points are kept current in docs/reference/structure/reference-graph.md. That file was deleted in e4ff64fb2 (S48). T-109 points to the types.rs comment instead, which names four unchecked places; it lacks SlotContentKind, the fill command and menu entry, and the readsPc / hasContent facts.
- Change: amend the ADR to point to the type's comment, and complete that comment (shorter after F1 and F2). Size: S. Risk: none.
- Branch: (ii) for the ADR; (iii) for types.rs. Decision: no.

### Not a finding, but the answer to "what if plugins come"
See sections 5 and 6: nothing to build now.

## 3. Cost of adding things (question 1)

C = compiler, T = a test or CI gate, S = silent.

### (a) A slot kind
Checked against e0707a6bd (reference graph with a placeholder screen: 24 files, +328/-24).

| Place | Found by |
|---|---|
| layout/types.rs SlotContent variant; agent_id match | C |
| types.rs check_write ("_ => Ok", matters for a kind with data) | S |
| state/convert.rs persisted_content and known_content | C |
| state/schema.rs node_shapes (test) | C (test build), then T |
| layout/tab_name.rs slot_label; ui_text.rs word in two languages | C, plus CI "shell gate 2" |
| layout/rows.rs kind and SlotKind | C |
| layout/find_focus.rs Identity::of (added after that commit) | C |
| layout/commands.rs SlotContentKind | S |
| layout/commands/slot_verbs.rs slot_content | C once SlotContentKind has it |
| command summaries, catalog_version and its history | S |
| bindings/SlotContent.ts | generated |
| page: LayoutLeaf (render, hasContent, readsPc) | S |
| page: SLOT_CONTENT_TYPES, validateSlotContent, hideOn | S |
| page: slot.fill.* command and menu entry | S (visible: nothing to click) |
| page: i18n en, then ko | C for ko once en has the key |
| page: keymap area marker, only if it has keys of its own | S |
| prompts/engram-help.md | S |
| Protocol, daemon | none |

The commit's files match this list. ADR-0428's "about fifteen" is right.

### (b) A shell command
Checked against 4d0de1b75 (libraryView.setLock, mixed with other work).
- Declaration in layout/commands.rs; verb function; one plug line in commands/table.rs (T: the names golden, which also catches declared but not plugged); golden list and count (T); since and catalog_version (S); help file (S).
- If a person's click uses it too: a Tauri invoke in commands/ plus the list in shell.rs (or pc/run.rs and mobile/run.rs) and a client in src/api. A page call that a phone lacks is caught by src/device/phoneInvokes.test.ts.
- A page-only command: register() plus its file in commands/contributions.ts, two texts, and "help" if agents may call it. A new file left out of contributions.ts is silent; missing "requires" is caught by requiresContract.test.ts.
- Protocol, daemon: none. The daemon learns commands at run time.

### (c) A setting
Checked against f882ed60c (confirm.hidden and the Agents tab).
- One row in settings/registry.rs. The table test pins the count (T) and the default's form (T). get, set, reset and schema need nothing more.
- Optional: a key constant where shell or page reads it, a control on a tab, a help line (S; the help sends readers to settings.schema for the full list, so daemon.startOnLaunch, which it does not name, is still findable).
- A new settings tab: SettingsTabId variant, ALL (S), id (C); register.ts and one line in registrations.ts; two summaries and three help lines (S).

### (d) A key-bindable action
Checked against bb20c56bb (chat Enter and Esc).
- register() and one registerDefaultKeybindings row beside it. The shell stores the user's file without judging rows (ADR-0528), so it needs no change. A wrong key or area is logged at start. A new area = AREA plus MARKERS in keymap/areas.ts.

### (e) A harness
- Shell: nothing. layout/apply/spawn.rs passes the id on as typed and says no check may be added.
- Page: harness-display has a neutral look for an unknown id. The create menu (agentCommands.ts agentlist.create*) offers only claude and codex; harnessStore has no view reading it yet. The usage slot is closed over two vendors (section 7).
- Not checked against history: no harness was added since harnesses became plugins.

## 4. SlotContent matches (question 2)

Real per-kind behaviour: OutputRouter (subscribes Agent slots); usage_interest.rs (Usage slots); ViewManager::set_slot_content and slot_move.rs (one holder per library number); find_focus.rs Identity (what "the same content" is); check_write; slot_label (names with a number or an agent); set_usage_slot* (merge of missing fields); fold of bad library numbers in convert.rs; the page's renderers and LayoutLeaf's agent branch.

Plumbing a registry would remove: persisted_content and known_content (copy each variant to itself); rows.rs kind; SlotContentKind and its unit arms; SLOT_CONTENT_TYPES; the type flags in LayoutLeaf; hideOn; most TabWord entries; the node_shapes test; CI "shell gate 2" (about 140 lines of ci.yml that guard one match).

The copies in convert.rs are deliberate: their comment says a new variant must stop the build there so the restore side decides. I would leave them.

ADR-0428 plans: kinds stay enum variants; all move to a registry together in the plugin topic; that conversion must read the shapes saved by v0.4.0 (agent_list, usage); the form of the plugin data half is open. It gives no registry design. Built: no slot registry. Built nearby: registerSlotMenu, registerSettingsTab, registerDefaultKeybindings, the page command registry reported to the daemon at run time.

## 5. What a slot from a plugin would need (question 3)

| Need | Today |
|---|---|
| Saved state of an unknown kind | Done. PersistedContent::Unknown keeps the raw object and writes it back; the slot counts as occupied; moves carry it (manager.rs unknown_content) |
| Naming such a kind while running | Missing. Memory holds Empty plus a side table; the page gets only slot ids (foreign_slots), not the kind or data. ADR-0060 names the way: a Custom { schema_id, state } variant |
| Commands | Page commands: open at run time (view_commands.rs). Shell table: fixed at build |
| Menu entries, default keys | Functions exist; menu targets are typed to known kinds; key areas are a fixed table |
| Settings | Fixed table of static text; unknown keys in the file are kept |
| Settings tab | Page registry open, but the shell refuses ids outside SettingsTabId (ADR-0462) |
| Security of page code | Missing. tauri.conf.json has csp null and withGlobalTauri true; capabilities/launch-blocked.json states the app's own commands are not gated by capabilities. A script in the page can call every invoke, and humanOnly is only a check in the page's registry. Third-party UI would need its own frame or webview and a narrow message port |

Smallest useful first step without plugins: F1, then F2.
Pays only with plugins: the Custom variant, a run-time settings or command table in the shell, open tab ids, an isolated UI host, a versioned client protocol and rights per client (T-172 lists the last two).

## 6. Why waiting is cheap

- Adding a Custom variant later is additive; old files still read (inferred from schema.rs).
- An older build keeps a newer build's unknown kinds. One limit: unknown fields on a known kind are dropped on save (schema.rs PersistedContent), so new data on an old kind is lost by a downgrade. Downgrade is stated as unsupported.
- The user rejected a generic Plugin { name } kind beside the enum (ADR-0428). Nothing found here argues against that.

## 7. Harness words in the shell (question 4)

Only the usage chain: show_claude / show_codex in SlotContent::Usage, its bus arguments, and usage_interest.rs. It is on T-263, waits for a further harness by user decision (2026-12-17), and the harness-word gate lists every place. capabilities/usage-links.json is outside that gate, but UsageSlot.test.tsx compares it with the page's addresses. No harness flags in the shell. Leave it.

## 8. Looked at and fine

- Settings registry; keymap rows; command table wiring; harness id pass-through; unknown slot content; settings tab registry.
- The deliberate double copy in convert.rs.
- CI "shell gate 2": heavy for what it does, but it costs nothing until slot_label moves.

## 9. Not looked at / unverified

- Whether a forgotten place ever reached a user: only commits were checked.
- proto_ver: text search only, not traced through every crate.
- Page markdown safety and whether a CSP would be worth having without plugins.
- Plugin UI practice in other apps; the wasm host's fitness for slots; daemon-side work for T-172.
- Size letters are judgement.
