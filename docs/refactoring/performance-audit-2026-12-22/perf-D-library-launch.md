# perf-D: asset library, agent launch, app/daemon startup (read-only audit)

Static reading only: nothing was built, run or measured. Existing dev logs hold no usable timing lines. Paths are relative to I:/Engram/apps/engram-dashboard/.
Short names: AL = crates/engram-dashboard-asset-library/src, AG = crates/engram-dashboard-agent/src, DM = crates/engram-dashboard-daemon/src, SH = src-tauri/src.
Rank = frequency x cost as far as code shows it. "Proven" means the work happens as described; how long it takes is always unmeasured.

## Known item (a) no longer matches the code
DM/connection_core.rs:246-256 classifies Spawn, SpawnProfile, SpawnByCwd and RefreshUsageLimits as DispatchOrder::Detached; DM/agent_conn.rs:307-317 runs them in tokio::spawn. Activation through those frames no longer holds the connection lane. Everything else (Kill, WriteStdin, Subscribe, ...) is still in order. Bus commands (AgentCommand::Command) are classified in-order and handed to delivery; I did not trace whether each one returns to the lane at once.

## Findings

### 1. Each launch re-reads the whole folder of every library skill it uses, not only SKILL.md
- Where: AL/launch.rs:1042-1095 (overlay_read -> build_scan_reading with range = the skill folder and empty tags); AL/catalog.rs:281-380 reads every .md/.yaml/.yml there; AL/catalog.rs:496-503 (kinds).
- What: the range walk is recursive. Every file gets a tag (two opens, see 8); every .md/.yaml is read in full; each one that becomes an item is also copied to a String and SHA-256 hashed. Resolution and the stamp use only the folder's marker file (launch.rs:736-748). The catalog's tags are not consulted (Tags::new()).
- When: per launch check, for each referenced library skill or hook folder, claude and codex. Twice for an ad-hoc create (AG/manager.rs:1267 and 1412) and once more if attachments changed during the check. No cache spans launches.
- Cost: O(files in the skill folder) opens + O(bytes of its .md/.yaml) read, copied, hashed. 16 MiB cap per file, none per folder. On the launch's thread, no library lock held. Outside the 60 s folder budget.
- User effect: launch latency; grows with reference-heavy skills.
- Evidence: proven by code (amount of work). Time needs measurement: time read_overlay and log file count/bytes at debug, for one launch of an agent with the largest real skill.
- Fix: for a folder reference, list one level, pick the marker with folder_marker, read that one file. Reading fresh at launch is deliberate (ADR-0365/0366); reading the siblings is not required by the resolution.
- Kind: small behaviour change (launch would stop refreshing catalog rows of the skill's inner files). Size: small to medium, one function plus tests.

### 2. agents.json is rewritten, under the registry mutex, on every launch even when nothing changed
- Where: AG/manager.rs:1417 -> 1292-1301 -> AG/profile.rs:781-795 (merge_if_present always returns true) -> 621-645 -> AG/persistence/mod.rs:399-458.
- What: one save = clone the profile map, pretty-serialize all profiles, read and parse the current file, write a temp file, sync, rename, sync the folder. All inside the one registry Mutex.
- When: once per launch of an existing agent, unconditionally. Up to four more, only on a change: release_session_id (fresh start with a stored id, manager.rs:1487), notice fingerprint (1912), and at the first submission commit_session_id (590) and record_instructions_hash (635) as two separate saves.
- Cost: O(all profiles) bytes per save; launching N agents writes O(N x profiles). Lock held across disk IO; roster() (mail addressing), list_agents names and library reference counts wait on it. Blocking call on the launching thread.
- User effect: possible stalls when many agents start together.
- Evidence: proven by code; duration needs measurement: log elapsed time and bytes around ProfileStore::save plus a count per launch.
- Not a defect: save-before-commit, re-reading the file before each write and syncing are deliberate (ADR-0291). Only the no-change save is avoidable.
- Fix: return true only if the merged profile differs from the stored one. The two first-submission saves stay separate: the id is saved before the turn and the hash only after delivery (manager.rs:630-637).
- Kind: changes behaviour slightly: today a store that cannot save refuses the launch at this line (ADR-0291 E3), so an unchanged launch would no longer be refused. Size: small.

### 3. codex launches read every SKILL.md of folder entries and native roots, one after another, some only for a notice
- Where: AL/launch.rs:1104-1182 (folder_phase), 1291-1386 (native_roots), 421-441 (FolderReads::read -> read_one); AL/folder.rs:750-771 and 905-911 (one new OS thread per operation); AG/backend/codex/settings.rs:151, 166-194, 269-291, 646-706.
- What: each folder entry is listed recursively (cap 10,000 entries), then each SKILL.md found is read sequentially, each on a fresh thread. Native roots (CODEX_HOME/skills, ~/.agents/skills, project folders up to .git) get the same treatment only for the same-name notice (ADR-0355). In terminal mode the folder set is computed only for the "omitted" notice (settings.rs:189-192).
- When: per launch. Folder part: codex, both modes, only with folder entries. Native part: codex JSON with a settings check, on every launch not already blocked.
- Cost: O(entries) directory reads + S sequential reads and S thread starts. Budget: 60 s required (folder entries), 2 s advisory (native roots), so the notice can add up to 2 s of waiting. No lock held.
- User effect: slower codex launch, worst on a network folder, where every read is a round trip.
- Evidence: proven by code; size needs measurement: log count and elapsed time of native_roots and folder_phase for one codex JSON launch.
- Fix: read the files of one root as one bounded batch; reuse names by content tag across launches; or produce the native-root notice after the spawn.
- Kind: batching is mechanical in effect; moving or caching the notice needs a design decision (ADR-0355, ADR-0360). claude is unaffected (folder_listing_at_launch = false, same_name = None). Size: medium.

### 4. The app starts or attaches to the daemon only after the windows are built
- Where: SH/lib.rs:367-378 (build_ui on the setup/main thread), then tray 388, then launch start or attach 399-411.
- What: the daemon search, spawn and publish wait do not use the webview, but begin only after main, the restored pop-outs and the spare-window step (SH/ui_host.rs:302-356).
- When: once per visible app launch. Not for --hidden.
- Cost: the two waits are added instead of overlapped. The start itself is already on a worker (spawn_blocking).
- User effect: agent content can appear later after opening the app, more so with several restored pop-outs or a cold daemon.
- Evidence: order proven by code; gain needs measurement: with info logging, compare the timestamps of "ui phase Absent -> Building", "ui phase Building -> Built", "start: searching for the daemon" and "start: daemon found" in one normal start.
- Fix: take the start token and spawn the worker before build_ui, after the command table is installed.
- Kind: design decision: the code comment requires "after the command table and after the tray", and a failed main window ends the app, which would then have started a daemon. Size: small code, careful ordering review.

### 5. Move, rename, delete and relink hold the library write lock across all their disk work
- Where: AL/ops.rs:1296, 1912, 2460, 2913; AL/relink.rs:169 and 293-307; AL/edit.rs:1042 and 1100-1180; AL/rename.rs through gate.rs:1069; lock taken at AL/gate.rs:948.
- What: each affected preset file is read, tagged, parsed, written atomically with sync and re-parsed inside the hold; agent references then save agents.json inside the same hold.
- When: per such command (person or LLM), rare.
- Cost: O(affected preset files) synced writes while every reader waits, including launch checks (launch.rs:637 and 650), list and graph.
- Evidence: proven by code; duration needs measurement: log hold time and file count at the end of Gate::held_in.
- Already mitigated: cross-volume copying runs outside the hold; emptying the trash holds no library lock; walks and parsing in scans run outside it.
- Fix: none until measured. ADR-0324 chose this for consistency.
- Kind: design decision. Size: large.

### 6. A mount on a slow or dead share can hold library readers and launches with no time limit
- Where: AL/store.rs:552-692 (scan) and 712 (read) are called directly; only the mount's stat is bounded (AL/lib.rs:1281-1294). Waiters: AL/gate.rs:1278-1293 (wait_first has no deadline), 1256-1268. Launch: AL/launch.rs:1052-1057.
- What: if the stat answers and the share then stalls, the walk keeps its scan ticket. Readers that need the first scan, and all later changes and scans, wait behind it. A launch reading a preset there blocks outside its 60 s budget.
- When: only for a mount on a network or sleeping drive. I found no check that refuses one; the crate states "local by assumption" (lib.rs:39-41).
- Evidence: missing bound proven by code; whether it matters depends on use. Cheap check: does library.status list any non-local mount path.
- Fix: refuse or warn on remote mounts in addMount, or run walks through BoundedIo.
- Kind: design decision. Size: small (refuse) to large (bounded walk).

### 7. library.list recounts references by copying all agents' attachments for every row
- Where: AL/lib.rs:2351-2359 -> AL/refs.rs:72-111 -> registry.attachments() (AG/profile.rs:1194).
- Cost: per call O(rows x (agents + presets)) with one registry lock and one copy of all attachments per row, under the library read lock. children() and is_known() also scan the whole catalog (AL/catalog.rs:602-613, AL/lib.rs:2680-2683).
- When: per library.list or search. No caller in the webview source; it is an LLM/CLI command today.
- User effect: none expected at small sizes. Memory work only, except that each row can wait behind a save from finding 2.
- Evidence: proven by code; relevance needs measurement: time one whole-tree query on the real library.
- Fix: take attachments once per answer and build a count map. Mechanical, small.

### 8. A scan opens every admitted file twice even when nothing changed
- Where: AL/store.rs:631-639 -> 721-724 (fs::metadata, then file_identity, which opens the file again: crates/engram-dashboard-platform/src/fs/identity.rs:28-42).
- When: every daemon start (background job), each Refresh, and per file inside finding 1. Applies to every admitted file, including kinds the library ignores. Unchanged files are not re-read.
- Cost: 2 opens x files; off-lock.
- Evidence: proven by code. Duration is already logged: "library boot scan done elapsed_ms" (AL/lib.rs:1950) at info level.
- Fix: skip files with no library kind before tagging; take metadata and identity from one handle. Mechanical, small; keep the marker-name lists (catalog.rs:262-280) correct.

### 9. A launch reports the library as changed even when the files it read are identical
- Where: AL/launch.rs:677-679 -> AL/gate.rs:1195-1221 -> AL/catalog.rs:927-950 (a newer read_seq always replaces and counts as touched; read_at None also marks the item racy, so the next scan re-reads it).
- When: per launch check that read library items.
- Cost: one LibraryChanged broadcast to all connections and, for each open reference-graph slot, a full graph rebuild and transfer.
- Already mitigated: the slot allows one request in flight plus one follow-up (src/slots/reference-graph/graphSource.ts:26-57), and a launch triggers a re-fetch through the agent list anyway, so the extra load is small.
- Evidence: proven by code.
- Fix: in the late merge, when tag and content are equal, update read_seq and do not report touched. Small; changes the signal's meaning slightly (ADR-0426).

## Checked and fine
- Catalog lock during scans: walking and parsing run outside the lock; the write lock covers only the apply. No code keeps an Arc<Catalog>, so Arc::make_mut does not copy the catalog.
- Refresh bursts: a refresh joins a queued scan that covers it (gate.rs:732).
- Boot scan: background job, not awaited before daemon.json is published (DM/lib.rs:288-299). Launch checks do not wait for the first scan.
- Reference graph: one read lock, memory only, no disk (graph.rs:173-175).
- preset.get reads no preset file, by its documented design (lib.rs:106-107); edits verify by content hash.
- Second read in prepare (launch.rs:534-543): deliberate change detection, limited to the plan's stamped files.
- Process spawns on the launch path: I found none made only to query. The PATH lookup (platform/src/spawn/cmd_lookup.rs) is a file lookup, and its only caller I found is the usage probe.
- claude resume transcript: reads at most the last 4 MiB (claude/mod.rs:1622, 1713-1738).
- Session restore at daemon boot: off (DM/lib.rs:1035-1039).
- Daemon discovery: 50 ms polling only while starting, 5 s limit, on a blocking worker. The tray check reads one small file every 3 s on its own thread.
- Peer link start: own task after publish (DM/lib.rs:1000-1033).
- HTTP/MCP command handlers: use spawn_blocking (DM/control/mcp_server.rs).

## Not covered
- trash.rs and ops.rs bodies beyond lock placement; agent_edit.rs, create.rs, rename.rs details.
- Usage probe schedule (these do spawn CLIs to query usage).
- sign_in::start, settings load and state-file decision before the first window; first_paint and spare pool internals.
- Daemon steps before publish beyond their order: three leftover-folder sweeps run there in sequence and grow only with what a previous run left behind.
- Whether each bus-delivered command leaves the connection lane at once.
