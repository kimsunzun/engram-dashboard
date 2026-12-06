# S37 TRD — PC-link UI redo and the settings slot

- Status: draft 1 · 2026-12-06 · before PRD+TRD review · canonical ADRs: ADR-0394 and ADR-0410 (both amended by this step — ADRs to write), ADR-0060 (governs the new slot content kind; no change), ADR-0388 (iroh adapter), ADR-0392 (amended only if the user takes PRD §5 O2 (a)), ADR-0055 · ADR-0307 (LLM path), ADR-0372 · ADR-0373 · ADR-0406 (UI text), ADR-0064 · ADR-0065 (co-located registration precedent). New ADRs to write after review: §7 D1 · D2 (and D3 if O2 (a)).
- PRD: `prd-pc-link-ui.md` (draft 1). Parent: `trd.md` (S37). Spec: `.claude/explain/2026-11-27-pc-link-ui.html`.
- ★U3 · U4 depend on PRD §5 O2 / O3 only through U2★; U2 cannot start before the user answers O2 and O3.

## 1. Scope and PRD relation

| Requirement | Unit |
|---|---|
| R8 cooldown removed · third-button copy · "Not now" hold kept · R10 (cooldown text) | U1 |
| R7 same-network discovery and name broadcast · R13 pairing mode (if O2 (a)) · protocol fields for R5a–R5c (`name`, `nearby`, `agent_count`) · `peer.ignoreKnock` (O7) | U2 |
| R2 settings slot · R3 tab registry · R4 LLM command · ⚙ button | U3 |
| R1 PC list slot removed · R5–R5e PC connection tab · R6 add-PC dialog · R9 route · R10 (slot text) | U4 |
| R11 agent tree grouping and PC filter | U5 (gated: starts after S25's screen stage is merged) |
| R12 i18n | every unit with UI text |

Out: PRD §2 non-goals.

## 2. Module boundaries

```
frontend (src/)                                   shell (src-tauri)                         daemon                         transport (iroh adapter)
 TabBar ⚙ ──settings.open──▶ invoke ─────────────▶ layout::apply open_settings ◀── bus layout.openSettings (LLM)
 SettingsSlot ── settings tab registry            SlotContent::Settings{tab}  ──▶ peer_watch: subscribed =
   └ PC connection tab (pcLink/*)                   (persisted, ts-rs)              any Settings{tab=pc_connection}
       peers.* humanOnly ── runAsHuman ─────────── forward (Command) ────────────▶ peer.* (commands.rs) ── Approvals (no cooldown)
       PeerState push ◀─────────────── relay ◀──── PeerStateUpdated ◀──────────── PeerStateHub ◀── PeerLink: Nearby list ◀── LAN events (Seen/Gone)
                                                                                               name → set_lan_name ──────▶ mDNS-only publish wrapper
```

- **transport `iroh.rs`** — gains LAN discovery in backend-neutral terms: a consumer-given LAN service name, a consumer-given LAN name (plain string), a live name setter, and a stream of LAN events with raw 32-byte keys and socket addresses. ★No iroh or mDNS type leaves the module★ (crate head rule, ADR-0388). The name is injected into what the adapter publishes **on mDNS only** (a wrapper implementing iroh's address-lookup trait around the mDNS lookup), never into the endpoint's user data, so pkarr/DNS never carries it (PRD §5 O3 default). The adapter keeps the last published data and republishes on a name change. The isolation gates (crate head ①–⑤) stay as they are; ⑤'s suite list changes only if a new real-socket suite is added (not planned — mDNS is not exercised by CI, as today).
- **platform** — one new function: this computer's name (OS split stays here, ADR-0266).
- **daemon `link/peer/`** — new pure module `nearby.rs` (the nearby list: bounded, newest first, excludes this PC and trusted PCs at read time, names made visible and capped like other outside strings); `runtime.rs` feeds it from the adapter's events (tagged with the endpoint epoch like other endpoint messages) and clears it on teardown; `trusted.rs` `NetworkSettings` gains `lan_name`; `commands.rs` renders the new `peer.list` fields and holds `peer.ignoreKnock`; `gate.rs` gains the knock removal; `approvals.rs` loses the deny cooldown. `mod.rs` keeps its rule (no link adapter types).
- **protocol `peer.rs`** — `PeerState` field additions (§3-1); still word fields, not enums.
- **shell** — `SlotContent::Settings { tab }` and its persistence; the list of openable tab ids (one list, exported with ts-rs); `layout.openSettings` and the Tauri command the ⚙ button calls share one apply function; `peer_watch` switches its test from `Peers` to `Settings{tab = pc_connection}`; `SlotContent::Peers` removed.
- **frontend** — `SettingsSlot` (left tab list + panel) and a DOM-free tab registry beside it (`registerSettingsTab`, the `slotMenu.ts` pattern: registration co-located with each feature; display order by `order`; a coming-soon entry has no panel); the PC connection tab components (replacing `PeersSlot.tsx`); the add-PC dialog; the ⚙ button in `TabBar` (outside the tab drag zone and the strip measure, inside the window drag region rules of `titleRow/dragRegion`).

## 3. Data shapes

### 3-1. Wire — protocol `PeerState` (ts-rs) and `peer.list` (catalog version 2 → 3)

Same field names in both (the existing "one shape" rule and the daemon test that holds them equal).
- `name`: this PC's effective LAN name (the setting, else the computer name made valid; absent when neither yields a valid name).
- `network.lan_name`: the stored setting (absent = computer name).
- `nearby`: rows of `id` (full text), `name` (optional, daemon-made visible — render as text only), `addresses` (`ip:port`), `last_seen_ms`. Empty while discovery is off or the endpoint is down. At most `MAX_NEARBY` (32, the knock-list bound).
- `pcs[].agent_count`: the number of agents in that PC's directory copy — present in the app push, where the rows themselves stay out (`--agents false`).
- All new fields `#[serde(default)]` (an older daemon reads as empty).
- `peer.setNetwork` gains `--lan_name <name|default>` (gated for agents like every network change; ★a name change alone does not restart the endpoint★ — it goes to the adapter live). Name rule: `trusted::check_name` plus a 63-byte cap (well inside iroh's 245-byte user-data limit).
- New `peer.ignoreKnock --id <ID>` — human only (refused for agents like `peer.approve`); drops that PC from the knock list until it knocks again. Its app action is `humanOnly` without `help` (ADR-0394 d3 pattern).
- `Refusal::CoolingDown` and its error text disappear from the agent-facing vocabulary.

### 3-2. Persistent — daemon trusted list body

`NetworkSettings.lan_name: Option<String>` (`skip_serializing_if = None`, default absent) — an older daemon ignores it; the list version does not change (an added optional field, base `file` rules).

### 3-3. Layout (shell types, ts-rs, persisted in `state.json`)

- `SlotContent::Settings { tab: String }` — the open tab as its id word. The shell accepts only ids from its openable list on every write (bus and Tauri); a state file holding an id this version does not know loads as written (forward-compatible — the frontend shows the first openable tab without writing back). Old `peers` slots fold into unknown content (PRD O10).
- Openable ids in this step: `pc_connection`. Coming-soon entries are frontend registrations without a panel and are not ids the shell accepts (PRD O11).
- `layout.setSlotContent`: `SlotContentKind` loses `Peers`, gains `Settings` with an optional `settings_tab` (default `pc_connection`; other kinds refuse it, like `show_claude`). `SlotKind` loses `Peers`, gains `Settings`; rows carry the kind word only (as for `Usage`).
- `layout.openSettings --tab <id>` (new, `Write`): reuses the first settings slot found (main window first) — sets its tab, activates its layout tab, raises its window, focuses the slot — else opens a new popout window with one tab holding one settings slot. Answer: `window`, `window_id`, `number`, `view_id`, `slot_id`, `reused`, `layout` (rows of that tab). Errors: `INVALID_ARGUMENT` for an unknown id (the text lists the openable ids), `CONFLICT` when the window cannot be built. Runs on the blocking pool (the new-window build rule in `layout/commands.rs`). Shell catalog version bumps.
- Auto tab name of a tab focused on a settings slot: "Settings" / "설정" (`ui_text` tab word).
- (U5) `SlotContent::AgentList` gains `pcs: Option<Vec<String>>` (absent = all; words = `this` or PC IDs; never empty) with serde default so older files load.

## 4. Flows and concurrency

### 4-1. Nearby list (U2)
Endpoint up with `mdns` on → the adapter's LAN events go to the actor (epoch-tagged; stale epochs ignored) → `Nearby` updates under its own lock, taken alone and briefly (the knock-list rule in peer-link "Promises") → a change rings `PeerLink::changes` through the same trailing window the knock list uses, so a chatty LAN cannot push a state per packet. `Gone` (mDNS expiry) removes a row. Teardown, `mdns` off, or a status leaving ready clears the list. Trusted PCs and this PC are filtered when the list is read, so a removed PC reappears without waiting for a new announcement.

### 4-2. Name broadcast (U2)
Effective name = `lan_name` else the platform computer name made valid (invalid characters → `-`, capped; nothing valid → no name). Given to the adapter at endpoint build and on change. With `mdns` off nothing is announced (no mDNS lookup is built — today's behaviour).

### 4-3. Pairing mode (U2, only if PRD O2 (a))
The endpoint runs while `PeerStatus::Ready` and (at least one PC is listed **or** the app route says the PC connection tab is open). `PeerStateHub`'s route answer (already computed for `Approvals::route_changed`) also feeds `PeerLink` (a "pairing wanted" input). The PC tab's `peer.list` on mount makes the identity (first-call rule, unchanged). The tab closing with no PC listed tears the endpoint down. No debounce needed (peer_watch never flaps on a move).

### 4-4. Add-PC check (U4, frontend only)
Format check first (the `PeerId::parse` forms: 64 hex, grouped or upper case; equal to `state.id` → own-ID error); then `peers.add` through `runAsHuman`; on success the dialog watches the pushed `PeerState` for that ID: `online` → Connected, auto-close; `refused` → "has not added this PC yet"; still neither at the bound (PRD O1, 10 s) → No response; `endpoint_error` → the error text. A daemon refusal of the add (duplicate, invalid) shows inline and the dialog stays editable.

### 4-5. Approval route (U4)
`peer_watch`: `subscribed` = some window has, in any tab, a settings slot whose `tab` is `pc_connection`. Switching the settings tab is a layout write, so the watcher recomputes on it like on any slot change. Everything else in ADR-0410 (no visibility test, reroute on detach / last slot gone, the hidden-to-tray case) is unchanged. `PeerSubscribe` keeps its one field in U4.

### 4-6. Approvals without the cooldown (U1)
A deny consumes the request and records nothing per (agent, kind). Remaining spam guards: identical-request coalescing, `MAX_PENDING` 8, the per-kind dialog rate `DIALOG_RATE` (kept — PRD O4), deny-and-stop. The system questions' "Not now" hold keeps 10 min under its own constant (`NOT_NOW_HOLD`), since the question would otherwise return at the next `follow` tick.

## 5. Test plan

Rows of `.claude/skill-bindings/qa.md` "돌릴 것 표": U1 · U2 = Rust source → full regression (U2 also changes ts-rs output → the binding sync gate); U3 · U4 · U5 = frontend + Tauri/IPC shape → full regression + GUI. Claude/codex lanes: not triggered by path (`link/peer/**` and `layout/**` are outside both lane lists); the `peer.*` changes are covered by `commands/tests.rs`.

| AC | Verified by |
|---|---|
| AC1 | shell `layout_commands` (Peers refused), `slotContentCommands.test` (menu children), `slotCommands.test` |
| AC2 · AC3 | `SettingsSlot.test` · `TabBar.test` (⚙ present, outside the strip measure); shell `layout_apply` (open / reuse); GUI scene: ⚙ → popout, dock into main, ⚙ again raises |
| AC4 | shell `layout_commands` (`layout.openSettings` new / reused / unknown id with the id list; `setSlotContent Settings`); `lib_unit` state round trip (`schema.rs` shape test gains `settings`); GUI scene: restart restores the slot |
| AC5 | shell `peer_watch` unit tests (Settings{pc_connection} subscribes; another tab does not); `daemon_client/connection/tests.rs` route tests moved from `place_peers`; GUI scene with an agent's request |
| AC6 · AC7 · AC8 | transport unit tests (publish wrapper injects the name on mDNS only and republishes on change; event mapping); daemon `nearby` unit tests (bounds, exclusion at read, epoch); `runtime/tests.rs` (`peer.list` fields with helpers off); **two-PC manual check** by the user (mDNS, multicast, firewall prompt — not runnable in CI, as in S37) |
| AC9 | `AddPcDialog.test` (fake push: online → close, refused, timeout with fake timers, own ID, bad format) |
| AC10 · AC11 | daemon `approvals/tests.rs` (cooldown tests replaced: deny then re-request is recorded; deny-and-stop unchanged; "Not now" hold); `commands/tests.rs` (no cooling-down error); `approvals/text.rs` labels en/ko |
| AC12 · AC13 | `PcConnectionTab.test` (confirm default focus = Cancel, Enter cancels; descriptions rendered; ⑤ inert) |
| AC14 | i18n key-parity test (en ↔ ko) and a language-switch render test |
| AC15 | (U5) `AgentList.test` (grouping, last-one guard), shell `layout_commands` (`pcs` write), state round trip |

GUI scenes follow qa-verify "GUI 조리법" (`__engramCmd`, `forward_daemon_command` for bus commands). A same-PC two-daemon setup (separate `ENGRAM_DATA_DIR`, separate ports) may stand in for AC8 over loopback — not confirmed feasible (mDNS on one host, identity lock per ID); the two-PC check stays the measure.

## 6. Implementation units

Order by file overlap; each ends green. U1 → U2 → U3 → U4 sequential (shared: `en.ts`/`ko.ts`, `prompts/engram-help.md`, `peer/commands.rs`, `layout/commands.rs`). U5 last and separable.

- **U1 — daemon approvals.** Remove the agent deny cooldown (`DENY_COOLDOWN` uses for (agent, kind), the `denied` map, `Refusal::CoolingDown`, its error text, its tests); keep the system-question hold as `NOT_NOW_HOLD` (10 min). Third-button copy en/ko in `approvals/text.rs` + the "until the daemon restarts" line in the dialog body; the app's `denyAndStop` key + helper key (en/ko). `engram-help.md` peer paragraph (no cooldown). Reference: `peer-link.md` approvals bullets. ADR-0394 amendment written before coding.
- **U2 — discovery (transport + platform + daemon + protocol).** Gated on PRD O2 · O3. Transport: LAN service name, LAN name, live setter, LAN events, mDNS-only publish wrapper; crate head and `IrohConfig` docs. Platform: computer name. Daemon: `nearby.rs`, runtime wiring, `lan_name`, `peer.list` v3 fields, `peer.setNetwork --lan_name`, `peer.ignoreKnock`, `agent_count` in the app state, pairing mode (O2 (a)). Protocol fields + bindings. `engram-help.md` peer lines. Frontend: the existing `PeersSlot` only compiles against the new type (no new UI). References: `peer-link.md`, `transport.md`.
- **U3 — settings slot shell.** `SlotContent::Settings`, persistence (`schema.rs` shape test, `convert.rs`), rows / `SlotKind`, tab name word, openable-id list, `layout.openSettings` + Tauri command on one apply function, `setSlotContent Settings`. Frontend: tab registry, `SettingsSlot`, `LayoutLeaf` branch, ⚙ in `TabBar`, `settings.open` frontend command (no `help` — the LLM uses the bus command), the PC connection tab registered with a stub panel and the two coming-soon entries. `engram-help.md` layout lines. `PeersSlot` and the route stay as they are. New reference `structure/settings-slot.md`.
- **U4 — PC connection tab, add-PC dialog, route, PeersSlot removal.** The tab's six sections (carrying `PeersSlot`'s safety rules: 1 s hold, 3 s answered placeholder, one button width, two-click remove), the add-PC dialog (§4-4), the regenerate confirm dialog, `peers.ignoreKnock` and `lan_name` in `peerCommands.ts`; `peer_watch` switch (§4-5); delete `SlotContent::Peers` everywhere (types, persistence, rows, commands, tab name word, connection tests), `PeersSlot.tsx`/`.test`, `slot.fill.peers`, its menu entry and `hideOn` word, unused `peers.*`/`slot.fillPeers` i18n keys (keys still used move to the new namespace). `engram-help.md` content word lists and request hint. ADR-0410 amendment before coding. References: `peer-link.md` (app side), `settings-slot.md`, `architecture.md`.
- **U5 — agent tree grouping and PC filter.** ★Start after S25's screen stage (`v0.5.0/feat/library-screen`) is merged★, and after T-130's decision (or with its own row cap). `AgentList { pcs }`, grouping by PC from the peer state's agent rows, filter popover, `layout.setSlotContent --pcs`. Needs the app to receive agent rows while a tree slot exists: `PeerSubscribe` gains a second flag (state with agent rows) kept apart from the question route; the name → ID resolution site for `--pcs` is settled in U5's own TRD review (default: the shell handler reads `peer.list` at call time). Kept separable: no U1–U4 file depends on it.

## 7. Decisions

- D1 — **Settings slot = one `SlotContent` variant with the tab as data; tabs come from a frontend registry**. Fits ADR-0060 (a structurally new kind → variant; per-feature content → data inside it, not the rejected P2 view-type registry: the shell still owns the openable-id list and validates it). ADR to write (new): settings slot + tab registration + `layout.openSettings` reuse rule.
- D2 — **LAN name on mDNS only, Engram's own mDNS service name, names unauthenticated** (PRD O3 default). ADR to write (new): LAN discovery name broadcast.
- D3 — **Pairing mode** (PRD O2 (a), if chosen). ADR to write (new) amending ADR-0392's impact line and S37 D7 / R13.
- D4 — **Deny cooldown removed; third-button copy; "Not now" hold kept as its own constant; dialog rate kept**. ADR to write: amend ADR-0394 (d4, d6).
- D5 — **Route = settings slot on the PC connection tab**. ADR to write: amend ADR-0410 (d1).
- D6 — ADR-0060 confirmed, not amended: adding `Settings` and removing `Peers` are within its "variants grow" rule; unknown-content folding covers old `peers` slots.
- D7 — `lan_name` is a network setting behind the existing gate (PRD O6); `peer.ignoreKnock` is human-only (O7); `agent_count` in the app push (O9).

## 8. Risks

- ★Stop-and-report items found in code★: (1) S37 D7 / ADR-0392 keep the endpoint down while no PC is listed — discovery and the HTML first-pairing flow need PRD O2; (2) iroh publishes endpoint user data to pkarr/DNS too — PRD O3; (3) the app push carries no agent rows (`--agents false`) and only goes to connections with the PC tab open — R11 needs a second subscription flag (U5); (4) `DIALOG_RATE` delays a re-asked OS dialog up to 60 s — PRD O4.
- Integration base (PRD §6): S37 unmerged; tracking ID collisions with master.
- mDNS on Windows: firewall prompt and multicast blocking (HTML §7) — measured only on two real PCs.
- `PeersSlot.tsx` (1,069 lines) holds safety rules spelled in its head; U4 must carry each one over — the review checks them against the removed file.
- U5 collides with S25's tree refactor (gate above).

Reference files this step updates: `docs/reference/structure/peer-link.md` (U1 · U2 · U4) · `docs/reference/structure/transport.md` (U2) · new `docs/reference/structure/settings-slot.md` (U3, updated in U4) · `docs/reference/architecture.md` "Modules" frontend/shell bullets and "Frontend rules" (U3 · U4) · transport `src/lib.rs` head (U2) · `prompts/engram-help.md` (U1–U4).

## Review record
