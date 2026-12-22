# S55 U3 "Close windows" — code facts (read-only investigation)

Tree: I:/Engram/apps/engram-dashboard-wt2 as-is (uncommitted changes included). Tauri sources: ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/{tauri-2.11.3, tauri-runtime-wry-2.11.3}.
Paths below are relative to src-tauri/src unless prefixed (tauri: / wry: = the registry crates).

Brief line-number check: all pointers matched, with one small offset — the brief's popout.rs ~540-560 is the *test* for claim_with_ui; the function itself is commands/popout.rs:119-125.

---

## Q1. Creations that passed the gate before unload starts — is the UI phase checked again when the window is done?

**Answer: no. All four paths check the UI phase once, at the start, and never again once the native window exists.** If unload starts after that first check, the window is finished and kept: nothing destroys it, and in three of the four paths it also enters the model or the pool. Most likely it is also missed by an unload sweep that listed windows earlier.

### 1a. Spare (prewarm)
Path: spawn_spare_build (commands/spare.rs:215-222) → worker → build_with_ui(require_ui(..).is_ok(), ..) (spare.rs:218, 225-230) → build_spare (spare.rs:234-248) → SpareState::build (spare/mod.rs:241-296): pool.reserve() (spare/pool.rs:218-237, checks only the pool's own exiting/disabled/awaiting/occupied flags, not UiHost) → labels.next_label() → pool.assign → build_spare_window (commands/popout.rs:302-304) → build_window (popout.rs:366-392; WebviewWindowBuilder::build, hidden, no phase check) → pool.mark_built (pool.rs:249-263) → Slot::Built.
- Checks: only the require_ui at the worker's entry (spare.rs:224 comment: "A spare already being built may finish (it stays hidden)").
- If unload starts mid-build: the window is finished, kept hidden, and marked Built in the pool. Nothing destroys it. Certain.
- If the unload destroys it *during* the build (label already assigned): Destroyed → on_spare_window_destroyed (spare.rs:50-57) → SpareState::on_destroyed → pool.destroyed (pool.rs:436-454) empties the slot and returns rebuild = !exiting && !disabled → spawn_spare_build → require_ui at the worker entry. A new Unloading phase that ui_gate refuses would skip that rebuild. mark_built then returns false and the result is SpareBuild::Vanished (mod.rs:287-295). Likely. Whether Tauri registers the label before build() returns, so that an unload sweep could see it, was not checked: uncertain.
- A leaked spare after unload: the window stays alive and hidden. The ExitRequested{code:None} "all windows gone" signal (see Q7) never fires while it lives. On the next build, build_spare is refused with NoBuild::Occupied (pool.rs:228-230), so the old spare is reused. Likely.

### 1b. Pop-out (new window / claim spare / dock)
Path (window.create): apply::create_window (layout/apply.rs:394-432) → new_window_label (apply.rs:291-299) → host.claim_spare() = claim_with_ui(require_ui, spare::claim) (commands/popout.rs:76-80, 119-125), or labels.next_label() → host.open(label) = require_ui then open_new_window (popout.rs:65-68, 129-186) → Fresh: build_window + first_paint::hold_built; or Claimed: place_claimed (popout.rs:195-238; no gate) → model insert mgr.create_window (apply.rs:404-412) → announce + settle_new_window (apply.rs:427-428, 310-315).
- Checks: require_ui once at claim/open (popout.rs:66, 71, 77). Moves check once at the top (apply.rs:1167). Nothing after the native build.
- What a check-failure branch would have to undo: today the only failure after the build is the model insert failing (tombstone or duplicate). It calls withdraw_new_window (apply.rs:302-307): a claimed spare goes back to the pool (release_spare), a fresh window is destroyed (host.close → destroy_window, popout.rs:395-402). No model entry is made. Labels are never reused (PopupCounter is monotonic, popout.rs:38-56), so a destroyed fresh label just disappears. A released spare keeps its label in the pool. Certain.
- A late finish during unload: the window is built after the unload sweep, inserted into the model (no tombstone, if the unload skips drop_window_in_model), and left alive and visible at first paint (hold_built). Certain that nothing prevents this today.

### 1c. Restore accept (state/restore.rs:615-662)
- Gate: the bus path checks require_ui once, before the answer ticket (layout/commands.rs:1635-1641). **The human invoke path commands/state.rs:24-33 has no require_ui** (it relies on the call coming from a live page). Certain.
- Inside accept, nothing reads the UI phase: open_hidden_popouts (restore.rs:828-847) → TauriRestoreWindows::open_hidden (state/placement.rs:893-946: build_runtime_window, hold_window_unarmed) → commit (adopt_restored, restore.rs:704-745) → after_commit (restore.rs:747-796).
- If unload runs during an accept, after_commit does three things unload must care about:
  1. place_main / record_placement / focus act only if main exists, so they do nothing (placement.rs:871-881, 961-968).
  2. main_shown = visibility(main) != Some(false) (restore.rs:771). With main gone, visibility is None, so main_shown is **true** → set_shown(label, true) → first_paint::reveal_held. **A pop-out made after the sweep is shown on screen with no main.** Certain from code.
  3. Pop-outs whose OS window vanished between ② and ④ (for example, destroyed by the unload) are **removed from the model** by forget_vanished → drop_window_gone (restore.rs:773-775, 789-793, 799-825). That is a second model-removal path outside the Destroyed handler. Certain.
- On failure before commit, the windows created so far are destroyed (destroy_all, restore.rs:652, 839, 855-879). Their labels were issued by the runtime issuer (restore.rs:516-517) and are not reused.
- The restore ports are a OnceLock (restore.rs:518, 555-561). A second UI build's attach_restore_ports logs "tried to plug in ... twice — using the first one" and keeps the first ports. Those ports hold only an AppHandle (ui_host.rs:529-543), so they still work. Certain (behaviour); the warn line will appear on every rebuild.

### 1d. Main build (state/placement.rs:403-447, called from restore_windows 326-356 ← TauriBuildSteps::open_windows ui_host.rs:488-497 ← UiCore::run_claimed ui_host.rs:205-258)
- run_claimed's cut() and the Built publish read **only the exiting flag** (ui_host.rs:208-216, 244-250). An unload that changed the phase while Building would be **overwritten by Built at ui_host.rs:247**, and the spare would then be built (256). Certain.
- open_restored_popouts gets the exiting closure only (ui_host.rs:223, placement.rs:88-186). If unload destroyed a pop-out mid-build, the open would fail and **drop_window_gone would remove it from the model** (placement.rs:130-138, 164-178), unless the closure also reports unloading. Certain.
- restore_windows assumes main does not exist yet ("a second call fails creating it", placement.rs:324). If a rebuild starts before main's label has left the Tauri manager, build_static → WindowLabelAlreadyExists (tauri: manager/window.rs:71) → MainWindowFailed → phase Failed, which is **terminal** (ui_host.rs:2, 224, 1089-1099), and a TrayClick gets the restart box. So Absent must be published only after main's Destroyed has been processed. Certain.

---

## Q2. Where a pop-out leaves the layout model; does destroy() emit CloseRequested?

**Answer: both handlers remove it.** CloseRequested (lib.rs:408-421 → close_requested_popup_window, commands/popout.rs:481-496) and Destroyed (lib.rs:429-447 → cleanup_popup_window, popout.rs:450-477) both call drop_window_in_model (popout.rs:501-533).

**Tauri's destroy() does not emit CloseRequested.** Certain:
- tauri: window/mod.rs:1798-1801 and webview/webview_window.rs:2221-2224 document it: "does not emit any events and force close the window".
- wry: lib.rs:2283-2290 sends WindowMessage::Destroy. The handler at wry: lib.rs:4371-4373 calls on_window_close directly (drops the tao window, 4469-4475). Compare close(), which goes through on_close_requested (4368-4370, 4438-4467).
- The tao Destroyed that follows is delivered as WindowEvent::Destroyed (wry: lib.rs:514).
- Every destroy in the shell goes through try_destroy_window → WebviewWindow::destroy (popout.rs:405-416).

**So the one place that needs the "unloading → keep in model" check is the Destroyed path**: lib.rs:429-447 / cleanup_popup_window / drop_window_in_model with DropCause::Destroyed. Certain.

What drop_window_in_model does inside one layout lock (popout.rs:512-532), all of which the check would skip:
- cleanup_window_core (output_router.rs:140-158): drop_window_gone (manager.rs:944-946, removes the entry and frees the number) + router.rebuild.
- release_closing (manager.rs:473-475).
- **mark_closed(label)**: the tombstone (manager.rs:1481-1483). closed_labels is insert-only; nothing in production clears it (grep found no remove).
- client.unsubscribe for 1→0 agents.
- client.usage_window_destroyed.

The check must skip the **whole call, tombstone included**. A tombstone left on a pop-out that stays in the model makes Seam/TabBar docks into that window answer "missing" after the rebuild (manager.rs:1479-1483, 1352, 6180-6196). Certain.

Other lines in the Destroyed arm (Q8) are per-window caches, not model state, and should still run.

Saved state: no write is tied to Destroyed. The saver polls the in-memory model and writes it after a debounce (state/saver.rs:215-274, 452). A removal from the model reaches state.json at the next write. Certain.

Other model-removal paths unload must also stop:
- open_restored_popouts' failed-open removal (placement.rs:164-178).
- restore after_commit's forget_vanished (restore.rs:799-825).
- The window_ctl close of a window outside the model tombstones it (manager.rs:1479 doc). That is command-driven, not caused by unload.

---

## Q3. Main window: what its close and Destroyed paths do today

- **CloseRequested(main)** → api.prevent_close() + hide_main_ui (lib.rs:405-407). That is hide-instead-of-close (ADR-0026). Unload does not go through it, because destroy() emits no CloseRequested (Q2).
- **Destroyed(main)**, lib.rs:424-450:
  - Runs for main: note_shown(false) (426), chrome::forget (428), on_spare_window_destroyed (449; NotOurs for main, pool.rs:450-453).
  - Skipped for main: the whole is_popup_label block (429-447). That means no model drop, no tombstone, no Channel unregister, no first-paint cancel, no deferred-maximize forget, no frame-book forget.
  - cleanup_popup_window and drop_window_in_model return early for main anyway (popout.rs:459-461, 509-511). The model refuses to remove main (MainNotClosable, manager.rs:949-951).
- No quit is tied to main: nothing on main's Destroyed calls exit. Certain.
- **Nothing in main's Destroyed branch has to be skipped during unload.** It does no model drop, tombstone or quit. Certain.
- What unload may want to **add** for main, since it is never cleaned today:
  - first_paint::cancel_hold("main"): a stale Armed hold is harmless, because hold_window overwrites it with a new ticket (first_paint.rs:108-121) and stale deadline timers compare the ticket (245-261). Likely harmless.
  - DeferredMaximize "main" entry: place_main takes and re-writes it (placement.rs:704-744). Likely harmless.
  - FrameBook "main": a stale entry can suppress the first window:frame push when the value is equal (tab_drop/mod.rs:543-569), but the page pulls on mount (573-583). Likely harmless; uncertain without GUI.
  - Output Channel "main": re-register overwrites it (output_channel.rs:57-64), and a send to a dead Channel removes it (30-55). Harmless.
- Code comments that assume main lives as long as the app and will become stale:
  - popout.rs:458 "main is never a cleanup target (invariant 4 — hide only, no Destroyed)".
  - lib.rs:423 "main is never a target (it is only hidden above)".
  - view_commands.rs:216 "Closing main only hides it ..., so its lifetime equals the app's". The bridge recovers lazily through prune_dead and is_alive (view_commands.rs:147-163, 294-308), so after unload webview commands answer UNSUPPORTED or are re-picked once a new main reports. Likely fine.

---

## Q4. Spare pool: does a spare's Destroyed rebuild a spare, and is that gated?

**Answer: yes — the rebuild goes through the gate.** Every Destroyed (any label) calls on_spare_window_destroyed (lib.rs:449 → spare.rs:50-57). If the label is the pool's (Building / Built / Claimed / Closing), pool.destroyed empties the slot and returns rebuild = !exiting && !disabled (pool.rs:436-449). An adopted window still waiting to be shown also counts as a rebuild completion (450-451). On true → spawn_spare_build → worker → **require_ui at the worker's entry** (spare.rs:215-222). Certain.

- During unload the pool's own exiting flag is false. It is set only by on_app_exiting (spare.rs:203-207, pool.rs:210-212) and is permanent, so it must not be reused for unload.
- The rebuild is therefore stopped only if ui_gate refuses the new Unloading phase. Then the build is skipped ("spare build skipped: no UI") and the slot stays Empty. Certain.
- Other rebuild triggers that use the same gated spawn_spare_build:
  - on_adopted_window_shown (spare.rs:61-68).
  - The reveal safety deadline (spare.rs:162-200).
  - spare::claim when the pool is empty (spare.rs:74-79). It is reached only after claim_with_ui (popout.rs:76-80).
  - UiBuildSteps::build_spare after Built (ui_host.rs:256, 547-549).
- A window_role adoptable=false close (spare.rs:32-38) destroys a pool window with no rebuild (I16).
- After unload + rebuild: run_claimed calls build_spare after Built (ui_host.rs:256), so a fresh spare is built if the slot is Empty. Certain.

---

## Q5. What the build-on-demand path reads to recreate windows

**Answer: the in-memory layout model. The rebuild does not read the file.**
- open_restored_popouts reads layout.0.lock().windows (placement.rs:93-107).
- restore_windows reads mgr.window_attrs(MAIN) for main's placement (placement.rs:334-343).
- The disk file is read only at boot, by the boot plugin, which fills the model before any window (lib.rs:163-172, 185-187 comments).
So a pop-out removed from the in-memory model does **not** come back on rebuild, even if state.json still lists it. The saver also writes the removal to disk at its next write (saver.rs:215-274). Certain.

Corollary: keeping pop-outs in the model during unload is both necessary and sufficient for them to reopen with the same label (and number: the model entry keeps its number, manager.rs:455-468). The run marker in the label is per process (popout.rs:33-38), so the same-process labels are valid. Certain.

Also, usage interest at rebuild: run_claimed first calls mark_usage(true) → mark_model_windows(visible=true) (ui_host.rs:219, 449-464, 482-486).

---

## Q6. UiHost phases today and every match site

- Phases: UiPhase { Absent (default), Building, Built, Failed } (ui_host.rs:28-35). Exiting is a separate flag in UiState (ui_host.rs:110-115), not a phase. The doc says Built and Failed are terminal (ui_host.rs:2).
- Production sites that match, compare or set the phase:
  1. ui_gate (ui_host.rs:75-80): Absent|Failed → Err(UI_NOT_OPEN); Building|Built → Ok. Used by UiHost::require_ui (304-307) → ui_host::require_ui (436-447). Callers of require_ui:
     - commands/popout.rs:66, 71, 77, 100, 113-114 (WindowHost open, open_at, claim_spare, move_window, require_ui).
     - commands/layout.rs:232-233 (OwnedWindowHost) → layout/apply.rs:1167 (moves) and layout/commands.rs:1636-1640 (restore accept).
     - commands/window_ctl.rs:44, 106 (apply, apply_unmodeled).
     - commands/spare.rs:218 (spare build).
     - tray/actions.rs:788 (report_start_failure box routing).
  2. decide (ui_host.rs:91-102): an exhaustive request × phase table; the exiting flag overrides every cell with Nothing.
  3. UiCore::request_seen (130-144): StartBuild sets phase = Building; returns RequestFound::Phase(phase) or Exiting.
  4. UiCore::build (187-202): claims only if phase == Absent && !exiting.
  5. UiCore::run_claimed (205-258): sets Failed on a main failure (224) and Built if !exiting (244-250).
  6. UiCore::fail_claimed (182-184): sets Failed.
  7. UiCore::phase (154-156).
  8. RequestFound enum (84-87).
  9. request_llm_show (424-433) returns RequestFound; its fallback without a managed host is Phase(Built) (430).
  10. show_step (commands/window_ctl.rs:126-134): an exhaustive match on RequestFound — Absent→Answer(Building), Building→PostShow, Built→RunShow, Failed→Answer(Failed), Exiting→Answer(Quitting). Consumed by TauriWindowControl::show_all (55-83). show_ran maps a Skipped job in Built to Quitting (147-148), on the assumption that only exiting skips in Built.
  11. gate (ui_host.rs:410-420) and run_request (388-407) act on UiAction, not on the phase directly.
  12. Box logic: claim_box, box_may_show, failure_shows_box (159-179, 106-108) read only exiting/box_open.
- Tray menu: **does not read the phase.** MenuAction has OpenMainWindow, ToggleDaemon, ToggleAutostart, ToggleStartOnLaunch and QuitApp (tray/core.rs:21-28, 44-50). tray/mod.rs has no ui_host reference (rg). The tray reaches the phase only through gate (show_main_ui_on_click actions.rs:203, show_main_ui_no_steal 238, hide_main_ui 302) and require_ui (788). There is no "Close windows" MenuAction in this tree yet. Certain.
- Tests that list phases or tables and must grow:
  - ui_host.rs: PHASES const (563-568), the 3×4 table test (577-604, asserts table.len() == 3*4), the exiting override test (607-617), the gate test (695-716), RequestFound tests (~725-800), only_an_absent_ui_starts_a_build (1089-1099).
  - commands/spare.rs:263-274 and commands/popout.rs:543-560 (per-phase gate tables).
  - commands/window_ctl.rs:~620-640 (show_step table).
- Other assumptions an Unloading phase touches:
  - mark_exiting_holding fixes the lock order layout → UiHost (ui_host.rs:342-348).
  - open_restored_popouts relies on the exiting flag being set under the layout lock (placement.rs:86). An "unloading" read used the same way would need the same lock discipline.

---

## Q7. ExitRequested: is exit prevented when the last window is destroyed?

**Answer: yes, it is prevented.**
- wry raises RunEvent::ExitRequested{code:None} exactly when the tao window store becomes empty on a Destroyed (wry: lib.rs:4310-4324). It exits unless the request is prevented.
- run → on_exit_request: None → only prevent (api.prevent_exit()), and no exiting marker is set (lib.rs:70-77, 556-568). The tests exit_request_without_a_code_is_prevented_and_sets_no_exiting_marker (lib.rs:627-629) and the ADR-0443 comment (lib.rs:71) state "zero windows never end the app".
- Code(Some) — tray Quit app.exit(0), boot main failure — marks spare exiting + UiHost exiting (lib.rs:563-566). Certain.
- Possibly useful: ExitRequested{None} is a ready "all tao windows are gone" signal. It is raised after the last Destroyed's listeners have run. It will not fire while a leaked late spare or pop-out lives (Q1). This is my reading of the wry code; it was not run.
- Other "zero windows" assumptions:
  - No production code tests webview_windows().is_empty() (rg over src-tauri/src: no hit outside tests).
  - The run Exit arm's comment (lib.rs:573) assumes the startup-failure path has no main. That path is unrelated to unload.
  - view_commands.rs:216 assumes main's lifetime equals the app's (Q3).
  - I found nothing that treats zero windows as quitting. Likely (search-based).

---

## Q8. Per-window cleanup on Destroyed — one function or several?

**Answer: several places, all inline in the lib.rs Destroyed arm (lib.rs:424-450). Main and pop-outs do not share one function.**

| Cleanup | Where | main? | pop-out? |
|---|---|---|---|
| ShownWindows (tray "shown" set) | note_shown(false) lib.rs:426 → tray/actions.rs:159-181 | yes | yes |
| chrome title/min-size ledger | chrome::forget lib.rs:428 → chrome/mod.rs:140-144 | yes | yes |
| deferred maximize | forget_deferred_maximize lib.rs:431 (placement.rs:848) | no | yes |
| first-paint hold | first_paint::cancel_hold lib.rs:432 (first_paint.rs:416-424) | no | yes |
| window:frame book | tab_drop::forget_window_frame lib.rs:433 (commands/tab_drop.rs:178; FrameBook::forget tab_drop/mod.rs:544) | no | yes |
| model drop + router + unsubscribe + usage forget + tombstone + number | cleanup_popup_window → drop_window_in_model lib.rs:435-443 (popout.rs:450-533) | no | yes |
| output Channel registry | output_channel::unregister_window, inside cleanup_popup_window popout.rs:470 | no | yes, only if state is present |
| number-only fallback | layout::release_window_number lib.rs:444-446 | no | yes, when the client is missing |
| spare pool entry / rebuild | on_spare_window_destroyed lib.rs:449 | yes (NotOurs) | yes |

- Tab-drop ledger (DropBook) is keyed by drag id, not label (tab_drop/mod.rs:105-110). It has no Destroyed hook. Not label-sensitive.
- Pending webview replies (ViewCommandBridge) are keyed by request_id with a recorded target label. They expire at the deadline, and dead reporters are pruned via is_alive (view_commands.rs:147-163, 245-308, 414-428). There is no Destroyed hook.

**Rebuilding the same label right after Destroyed:**
- Tauri side: app.rs on_event_loop_event calls manager.on_window_close(label) on Destroyed **before** the builder's on_window_event listeners run (tauri: app.rs:2537-2548; wry: lib.rs:4278-4286 calls the callback first, then the listeners; tauri: manager/window.rs:97-104 wires the builder listeners). So inside our Destroyed handler the label is already free in the Tauri manager, and a build with that label no longer hits WindowLabelAlreadyExists (tauri: manager/window.rs:71, manager/webview.rs:437). Likely (source reading, not run).
- Shell caches keyed by label that matter if the label returns:
  1. **Tombstone** (closed_labels): never cleared. If drop_window_in_model ran (no unloading check), the rebuilt label's window reads as missing to docks. Certain — this is why the check must skip mark_closed.
  2. **closing map / number**: release_closing runs only in Destroyed. If the check skips drop_window_in_model, the model entry keeps its number (intended).
  3. FirstPaintGate: hold_window and hold_built overwrite with a new ticket (first_paint.rs:108-121). But **hold_window_unarmed keeps an existing entry** (or_insert, first_paint.rs:124-130, 367-372). A leftover main entry would only matter if main were ever held unarmed — only restore pop-outs and spare claims use it, and pop-outs are cancelled on Destroyed. Likely harmless.
  4. FrameBook: pop-outs forgotten, main not (see Q3).
  5. Output Channel: overwritten on register.
  6. chrome ledger: forgotten for all labels.
  7. DeferredMaximize: pop-outs forgotten; main's entry is re-taken by place_main.
  8. ShownWindows: cleared for all.
- Spare "lost" set: pool.destroyed inserts a claimed label into lost (pool.rs:438-442). Spare labels are never models' rebuilt labels unless adopted. Not relevant to main or model pop-outs. Likely.

---

## Q9. Output routing / daemon subscriptions when the last window goes

**What a tray-only boot has:**
- Router empty: OutputRouter::new (output_router.rs:61-66) is created in setup (lib.rs:279-282). router.rebuild runs only in the build's resync step (ui_host.rs:510-526) or on layout writes. The TrayOnly branch does no resync (lib.rs:364-370).
- No wire Subscribe: per ADR-0046, Subscribe is sent only by a view's replay request (daemon_client/connection.rs:1151-1177). That request refuses when router.targets(agent) is empty (1155-1163). The frontend's own Subscribe is dropped (commands/agent.rs:178). With no views, no subscriptions.
- Usage interest marked hidden for every model window: lib.rs:363-370 → ui_host::mark_model_windows(.., false) (ui_host.rs:449-464). A window with no OS window counts as visible otherwise (ui_host.rs:449 doc).
Certain.

**What unload with "keep in model" leaves behind, unless it is done explicitly:**
1. Router still maps agents → labels, and the daemon still holds the Subscribes the views made. 1→0 Unsubscribe is sent only from router.rebuild deltas (send_subscription_delta commands/layout.rs:36-40; drop_window_in_model popout.rs:527-529). Skipping drop_window_in_model means **no Unsubscribe is sent**: output keeps streaming to this client, and send_to_windows drops it because no Channel is registered (output_channel.rs:30-55, after pop-out unregister at popout.rs:470). To match a tray-only boot, unload has to send Unsubscribe for every agent in the router's current set and leave the router empty (or make the next rebuild's delta come out right). Unsubscribe never blocks and may be sent under the layout lock (daemon_client/mod.rs:511-514). Certain that nothing does this today; exact mechanics are a design choice.
2. Usage interest: skipping drop_window_in_model also skips usage_window_destroyed (popout.rs:531). Main's Destroyed never touches usage. So **every model window stays "visible" in usage interest**, and the usage subscription stays on. Unload should call mark_model_windows(layout, client, false) like the tray-only boot (lib.rs:364-369). The next build re-marks them visible first (ui_host.rs:219). Certain.
3. Layout writes during tray-only state (LLM bus commands that don't need UI) call resync → router.rebuild against whatever router state unload left (commands/layout.rs:79-84). If unload empties the router, those rebuilds give correct deltas. Likely.

---

## Cross-cutting items the chosen direction must cover (from the facts above)
- Every UI phase read that today treats only "exiting" as stop also has to treat "unloading" as stop:
  - run_claimed cut() and the Built publish (ui_host.rs:208-250).
  - open_restored_popouts' exiting closure (placement.rs:113, 166).
- Model removals that happen outside the Destroyed handler:
  - placement.rs:164-178 (failed restored opens).
  - restore.rs:799-825 (forget_vanished).
- Late creations need a check after the native window is built, or a sweep after Unloading is published:
  - spare.rs:245-247 / mod.rs:264-275.
  - popout.rs:129-186 then apply.rs:404-428.
  - placement.rs:893-946 / restore.rs:632-660.
  - placement.rs:403-412.
  - Today none re-checks (Q1).
- Absent must be published only after main's Destroyed has run, or a rebuild fails into terminal Failed (placement.rs:324, ui_host.rs:224).
- A second attach_restore_ports logs a "twice" warning on every rebuild (restore.rs:555-561).
