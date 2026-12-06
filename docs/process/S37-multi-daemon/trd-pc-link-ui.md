# S37 TRD — PC-link UI redo, the settings slot and how PCs find each other

- Status: draft 2 · 2026-12-07 (the user's decisions of 2026-12-07 folded in: master switch, three connection methods, no public lookup with relay-list dialing, accept-new window, redial, card copy) · before PRD+TRD review · canonical ADRs: ADR-0394 · ADR-0410 · ADR-0392 · ADR-0388 (all amended by this step — ADRs to write, §7), ADR-0060 (governs the new slot content kind; no change), ADR-0055 · ADR-0307 (LLM path), ADR-0372 · ADR-0373 · ADR-0406 (UI text), ADR-0064 · ADR-0065 (co-located registration precedent).
- PRD: `prd-pc-link-ui.md` (draft 2). Parent: `trd.md` (S37). Spec: `.claude/explain/2026-11-27-pc-link-ui.html` as changed by the 2026-12-07 decisions.
- Claims marked **(unverified)** were not checked against code or vendor source in this draft; the rest were read in this repo or in the pinned crates (`iroh` / `iroh-base` / `iroh-relay` 1.4.1, `iroh-mdns-address-lookup` 0.6.1).

## 1. Scope and PRD relation

| Requirement | Unit |
|---|---|
| R12 cooldown removed · Allow / Deny / Deny & don't ask again copy for existing kinds · "Not now" hold kept · R14 (cooldown text) | U1 |
| R8 no public lookup, Minimal preset, relay-list dialing · R9 LAN name on mDNS only + LAN events · R11 local-address change signal | U2a (transport) |
| R5 master switch · R5a method toggles · R7 lifecycle · R8 last direct addresses · R9 nearby list · R10 accept-new window · R11 redial on network change · protocol fields for the tab · new request kinds and their copy | U2b (platform + daemon + protocol) |
| R2 settings slot · R3 tab registry · R4 LLM command · ⚙ | U3 |
| R1 PC list slot removed · R5–R5g tab · R6 add-PC dialog · R13 route · R14 (slot text) | U4 |
| R15 agent tree | U5 (gated: after S25's screen stage merges) |
| R16 i18n | every unit with UI text |

Out: PRD §2 non-goals.

## 2. Module boundaries

```
frontend (src/)                              shell (src-tauri)                        daemon link/peer                         transport iroh adapter
 TabBar ⚙ ─settings.open─▶ invoke ─────────▶ layout::apply open_settings ◀─ bus layout.openSettings (LLM)
 SettingsSlot + tab registry                 SlotContent::Settings{tab} ─▶ peer_watch: subscribed =
   └ PC connection tab (pcLink/*)              (persisted, ts-rs)           any Settings{tab=pc_connection}
      peers.* humanOnly ─ runAsHuman ─────── forward (Command) ──────────▶ peer.* ── Approvals (no cooldown; incoming cards)
      PeerState push ◀────────────── relay ◀─ PeerStateUpdated ◀──────── hub ◀─ PeerLink: switch · methods · accept window
                                                                                   gate: trusted → pass; unknown → knock (+ card in window)
                                                                                   Nearby ◀── LAN events ───────────────── mDNS wrapper (name on mDNS only)
                                                                                   dialer: id + direct addrs ─────────────▶ EndpointAddr(id)+relay map+direct
                                                                                   last-addr file ◀── link up (remote direct addr)
                                                                                   redial now ◀── local addrs changed ◀── endpoint address watcher
```

- **transport `iroh.rs`** (U2a) — ★no iroh or mDNS type leaves the module★ (crate head, ADR-0388). Changes: (1) the endpoint is always built from `presets::Minimal` plus our own pieces — relay mode (off / n0 default map / one user URL) and the mDNS wrapper; ★no pkarr publisher or resolver and no DNS lookup, ever★ (today `builder` picks `presets::N0` when relay and lookup are both default and otherwise adds `PkarrPublisher` / `PkarrResolver` / `DnsAddressLookup` — read in code); `IrohConfig::address_lookup`, `check_lookup_url` go. (2) The dialer adds every relay URL of the endpoint's relay map to the `EndpointAddr` beside the direct addresses it is given (today it adds only the direct ones — read in code; `EndpointAddr` holds several relay URLs — read in `iroh-base`). `Endpoint::connect` dials the relay and direct addresses given without a lookup service (iroh `endpoint.rs` `connect` docs, read). A relay forwards a packet only to a client connected to it (`iroh-relay` `server/clients.rs` `send_packet`, read) and each endpoint keeps one home relay (unverified) — hence the same-relay-map limit. The Reason Network precedent (`net.rs` 978–983) is from the brief **(unverified — not in this repo)**. (3) LAN: a consumer-given mDNS service name, a consumer-given LAN name (plain string) set at build and live, injected into what is published **on mDNS only** by a wrapper implementing iroh's address-lookup trait around `MdnsAddressLookup` (the endpoint's user data stays empty; iroh would otherwise send it to every lookup service — read in `socket.rs` `publish_my_addr` and `iroh-dns` `endpoint_info.rs`); the wrapper republishes the last data on a name change; a stream of LAN events (seen: raw key, name, socket addresses / gone: raw key) from `MdnsAddressLookup::subscribe`. (4) A "local addresses changed" event from the endpoint's own address watcher (`Endpoint::watch_addr` exists — read; that it fires on an interface change is **unverified**; iroh's `Endpoint::network_change` is an input that tells iroh, not an event — read). (5) The remote direct address of a live link, for the last-address store (**unverified** which iroh API gives it). Gates ①–⑤ of the crate head stay; mDNS stays unexercised by CI as today.
- **platform** (U2b) — this computer's name (OS split stays here, ADR-0266).
- **daemon `link/peer/`** (U2b) — `trusted.rs` `NetworkSettings` reshaped (§3-2); `runtime.rs` endpoint lifecycle on the switch, method flags into the adapter config, dial addresses (user address if External direct on; last direct addresses if Same network or External direct on), redial-now on the address event; new pure `nearby.rs`; new pure `accept.rs` (the window: open / closes-at / close on pairing / close on tab close, a manual clock in tests); `gate.rs` keeps recording knocks and, inside the window, also asks `Approvals` for an incoming card; new `addrs.rs` (the last-address file: per PC a few recent direct addresses, base `file` rules, unsigned, never trusted for identity); `approvals.rs` new kinds (`Enable` is a network change naming only `enabled`; `AcceptNew`; `Incoming` — a system-raised card, app only); `commands.rs` renders the new `peer.list` fields and holds `peer.acceptNew`. `mod.rs` keeps its rule (no link adapter types).
- **protocol `peer.rs`** — `PeerState` field additions (§3-1); word fields, not enums.
- **shell** (U3 · U4) — `SlotContent::Settings { tab }`, its persistence, the openable-id list (ts-rs exported), `layout.openSettings` and the ⚙ Tauri command on one apply function; `peer_watch` switches from `Peers` to `Settings{tab = pc_connection}`; `SlotContent::Peers` removed.
- **frontend** (U3 · U4) — `SettingsSlot` + a DOM-free tab registry (`registerSettingsTab`, the `slotMenu.ts` pattern; display by `order`; a coming-soon entry has no panel); the PC connection tab (replacing `PeersSlot.tsx`); the add-PC dialog; the accept-new countdown; the ⚙ button in `TabBar` (outside the tab drag zone and the strip measure, within `titleRow/dragRegion` rules).

## 3. Data shapes

### 3-1. Wire — protocol `PeerState` (ts-rs) and `peer.list` (catalog version 2 → 3)
Same field names in both (the existing one-shape rule and the daemon test holding them equal). All new fields `#[serde(default)]`.
- `network`: `enabled`, `lan`, `relay_on`, `relay` (default | URL), `direct`, `port` / `listen_port`, `lan_name` (absent = computer name). `address_lookup` and `mdns` leave (PRD O13; S37 never shipped, so the v2 shape has no outside reader).
- `name`: this PC's effective LAN name (absent when no valid name).
- `accept_new`: `open`, `closes_in_s` (absent when closed).
- `nearby`: rows `id`, `name` (daemon-made visible, text only), `addresses`, `last_seen_ms`; at most `MAX_NEARBY` (32, the knock-list bound); empty unless Same network is on and the endpoint is up.
- `knocks`: unchanged shape (PCs that tried to connect); gains `name` when the same network announced one for that ID.
- `requests[].kind`: adds `enable`, `acceptNew`, `incoming`. An `incoming` row carries the grouped ID and the card text (`title` / `heading` / `lines`) like the others.
- `pcs[].agent_count`: agents in that PC's directory copy (rows stay out of the push, `--agents false`).
- `peer.setNetwork` arguments become `--enabled`, `--lan`, `--relay_on`, `--relay <default|URL>`, `--direct`, `--port <n|default>`, `--lan_name <name|default>`; gated for agents as today. ★Name-only and accept-window changes do not restart the endpoint★; a method or port change restarts it as network changes do today; `enabled` off closes links with the short flush and drops the endpoint.
- New `peer.acceptNew --open <true|false>` — gated (an agent's open is a request; close is open to agents — it narrows). Fails with `CONFLICT` while the switch is off.
- `Refusal::CoolingDown` and its text leave the agent-facing vocabulary.

### 3-2. Persistent — daemon state folder
- Trusted list body `NetworkSettings`: `enabled` (default false), `lan` (default false; replaces `mdns`, whose old default was true), `relay_on` (default false), `relay` (`Default` | `Url`; kept when off), `direct` (default false), `port`, `lan_name`. A stored `address_lookup` / `mdns` is read and ignored and gone at the next save. Base `file` rules; MAC as today.
- New `peer-addrs.<account>.<machine>.json` — per listed PC its last direct addresses (bounded, newest first). Not signed (PRD O18): a planted address can only fail a dial; QUIC checks the key. Rewritten only when the set changes; removed entries follow `peer.remove`.
- Accept-new window, nearby list, knocks: memory only.

### 3-3. Layout (shell types, ts-rs, persisted in `state.json`)
- `SlotContent::Settings { tab: String }` — the shell accepts only openable ids on every write (bus and Tauri); a file holding an id this version does not know loads as written (the frontend shows the first openable tab without writing back). Old `peers` slots fold into unknown content (PRD O10).
- Openable ids: `pc_connection`. Coming-soon entries are frontend registrations without a panel, not ids the shell accepts (PRD O11).
- `layout.setSlotContent`: `SlotContentKind` loses `Peers`, gains `Settings` with optional `settings_tab` (default `pc_connection`; other kinds refuse it). `SlotKind` loses `Peers`, gains `Settings`; rows carry the kind word only (as for `Usage` — `LayoutRow` has no content fields, read).
- `layout.openSettings --tab <id>` (new, `Write`): reuses the first settings slot found (main window first) — sets its tab, activates its layout tab, raises its window, focuses it — else opens a new popout with one tab holding one settings slot. Answer: `window`, `window_id`, `number`, `view_id`, `slot_id`, `reused`, `layout`. Errors: `INVALID_ARGUMENT` (unknown id; text lists the ids), `CONFLICT` (window not built). Blocking pool (the new-window rule in `layout/commands.rs`). Shell catalog version bumps.
- Auto tab name: "Settings" / "설정" (`ui_text` tab word).
- (U5) `SlotContent::AgentList` gains `pcs: Option<Vec<String>>` (absent = all; `this` or PC IDs; never empty), serde default.

## 4. Flows and concurrency

### 4-1. Switch and lifecycle (U2b)
Endpoint up ⇔ `enabled` ∧ `PeerStatus::Ready` (replaces "≥ 1 PC listed"). Turning on runs `ensure_identity` first (the `set_network` path already does — per peer-link.md, not re-read). Turning off = the existing teardown (close every link with the short flush, then the endpoint); the list and key stay; the accept window closes. Turning on brings the endpoint up and the link book dials every listed PC.

### 4-2. Dialing (U2a · U2b)
`PeerDialer` resolves, at each dial, the direct addresses to give the adapter (user address when `direct`; last addresses when `lan` or `direct`); the adapter adds the relay map when relay is on, and mDNS resolves LAN addresses when `lan` is on. Redial policy unchanged: 2 → 60 s, forever, ±20% jitter — ★already the case★ (`runtime.rs` `policy` takes `..ReconnectPolicy::default()`, whose `jitter` is 0.2 — read), so R11 adds only the network-change trigger: on "local addresses changed" the actor makes every handle waiting out its backoff redial now (the path an address edit already uses — read in `runtime.rs`). On each link up the remote direct address is noted to the last-address store off the actor (blocking pool).

### 4-3. Gate and the accept-new window (U2b)
Gate order: listed PC with `mail` while ready → pass (any time); else refuse at once (`HANDSHAKE_REJECTED`, as today) and record the knock; if the window is open, also raise (or refresh) one `incoming` card per ID (bounded by `MAX_PENDING`'s rule for system cards). The gate runs before any stream (per peer-link.md), so the card has no name from the PC itself — the name comes from the nearby list. [추가] = a human `peer.add` (prefilled), which also re-arms dialing so this PC dials the other back; [무시] = deny the card (the knock row stays). The window closes at its deadline, on [Close], when the PC connection tab closes (route answer from `PeerStateHub`), when the switch goes off, and at the first link up with a PC added while it was open. Incoming cards are app only — never sent to `AskUser`'s OS dialog.

### 4-4. Nearby list and name (U2a · U2b)
LAN events → actor (endpoint-epoch tagged) → `Nearby` under its own lock, taken alone and briefly → change rung through the knock list's trailing window. Gone (mDNS expiry) removes a row; teardown or `lan` off clears it; trusted PCs and this PC are filtered at read. Effective name = `lan_name` else the platform computer name made valid (`check_name` + 63-byte cap; nothing valid → no name).

### 4-5. Add-PC check (U4, frontend)
Format check (the `PeerId::parse` forms; equal to `state.id` → own-ID error) → `peers.add` via `runAsHuman` → watch the pushed state for that ID: `online` → Connected, auto-close; `refused` → "has not added this PC yet" (keeps watching; turns to Connected if the link comes up); nothing by the bound (PRD O1) → No response; `endpoint_error` → its text. With the switch off the dialog says so before sending.

### 4-6. Approval route (U4) and approvals (U1)
`peer_watch`: `subscribed` = a settings slot with `tab = pc_connection` in any tab of any window; a settings-tab switch is a layout write, so it recomputes. The rest of ADR-0410 holds. Approvals: a deny records nothing per (agent, kind); remaining guards = identical-request coalescing, `MAX_PENDING` 8, `DIALOG_RATE` (kept, PRD O4), deny-and-stop. The system questions' "Not now" hold keeps 10 min as `NOT_NOW_HOLD`. Card copy per kind = one sentence 「{agent}에서 …하도록 허용하시겠습니까?」 / "Allow {agent} to …?" as the dialog heading and the card heading; the body keeps the details (full grouped ID, what approving allows, request id) and one line for "Deny & don't ask again — until the daemon restarts".

## 5. Test plan

Rows of `.claude/skill-bindings/qa.md` "돌릴 것 표": U1 · U2a · U2b = Rust source → full regression (U2b changes ts-rs output → the binding sync gate; U2a runs the transport module's four lines); U3 · U4 · U5 = frontend + Tauri/IPC shape → full regression + GUI. Claude/codex lanes are not triggered by path (`link/peer/**`, `transport/**`, `layout/**` are outside both lists); `peer.*` changes are covered by `commands/tests.rs`.

| AC | Verified by |
|---|---|
| AC1 | shell `layout_commands`, `slotContentCommands.test`, `slotCommands.test` |
| AC2 · AC3 | `SettingsSlot.test` · `TabBar.test`; shell `layout_apply` (open / reuse); GUI scene ⚙ → popout, dock, ⚙ again |
| AC4 | shell `layout_commands` (`layout.openSettings` new / reused / unknown id; `setSlotContent Settings`); `lib_unit` state round trip (`schema.rs` shape test gains `settings`); GUI restart scene |
| AC5 · AC6 | `runtime/tests.rs` (switch off = no endpoint; off closes links, keeps list and key; on redials); `store/tests.rs` (defaults all off; old `mdns` / `address_lookup` ignored); manual: socket list + capture on a fresh data folder |
| AC7 · AC15 | `approvals/tests.rs` + `approvals/text.rs` (each kind's sentence, en/ko, three labels); `commands/tests.rs` (`--enabled true` from an agent = request) |
| AC8 | transport unit tests (builder never adds a lookup service; dialer adds the relay map); manual two-network check by the user with a capture |
| AC9 | transport unit tests (wrapper injects the name on mDNS only, republishes on change; event mapping); `nearby` unit tests; **two-PC manual check** |
| AC10 · AC11 | `accept` unit tests (deadline, early close, close on pairing / tab close / switch off) with a manual clock; `runtime/tests.rs` loopback (window closed → knock, no card; open → card; [추가] → link) ; `PcConnectionTab.test` (countdown, card) |
| AC12 | `AddPcDialog.test` (fake push: online, refused then online, timeout with fake timers, own ID, bad format, switch off) |
| AC13 | `runtime/tests.rs` with a fake address event (handles in backoff redial now); manual Wi-Fi toggle on two PCs |
| AC14 | `approvals/tests.rs` (cooldown tests replaced: deny then re-request recorded; deny-and-stop unchanged; "Not now" hold) |
| AC16 · AC17 | `PcConnectionTab.test` (confirm default focus Cancel, Enter cancels; descriptions; ⑤ inert) |
| AC18 | i18n key-parity test + a language-switch render test |
| AC19 | (U5) `AgentList.test`, shell `layout_commands` (`pcs`), state round trip |

GUI scenes follow qa-verify "GUI 조리법". A same-PC two-daemon setup (separate `ENGRAM_DATA_DIR` and ports) may stand in for AC10 over loopback **(unverified — mDNS on one host, the identity lock per ID)**; two real PCs stay the measure for AC8 · AC9 · AC13.

## 6. Implementation units

Order by file overlap; each ends green. U1 → U2a → U2b → U3 → U4 sequential (shared: `en.ts`/`ko.ts`, `prompts/engram-help.md`, `peer/commands.rs`, `peer/runtime.rs`, `layout/commands.rs`). U2a and U3 share no file and may run in parallel if wanted. U5 last and separable.

- **U1 — daemon approvals.** Remove the agent deny cooldown (`DENY_COOLDOWN` uses for (agent, kind), the `denied` map, `Refusal::CoolingDown`, its error text, its tests); system-question hold as `NOT_NOW_HOLD`. Copy for the existing kinds in `approvals/text.rs`: the 「{agent}에서 …허용하시겠습니까?」 / "Allow {agent} to …?" heading, labels 허용 / 거부 / 거부 및 다시 묻지 않음 and Allow / Deny / Deny & don't ask again, the "until the daemon restarts" body line; the app keys (`approve` / `deny` / `denyAndStop` + helper, en/ko). `engram-help.md` peer paragraph. Reference `peer-link.md`. ADR-0394 amendment before coding.
- **U2a — transport.** Minimal preset only, lookup services and `address_lookup` config removed, relay map added to every dial, mDNS wrapper (service name, LAN name, live setter, republish), LAN events, local-address event, link remote address. Crate head and `IrohConfig` docs; `transport.md`. The daemon is adjusted only to compile (lookup setting mapped away). ADRs (no public lookup, LAN name) before coding.
- **U2b — daemon, platform, protocol.** `NetworkSettings` reshape and defaults, switch lifecycle, method flags, dial address choice, last-address file, redial-now, `nearby.rs`, `accept.rs`, gate + incoming cards, new request kinds (`enable`, `acceptNew`, `incoming`) with their copy, `peer.list` v3, `peer.setNetwork` arguments, `peer.acceptNew`, `agent_count`, platform computer name, protocol fields + bindings, `engram-help.md` peer lines. The frontend `PeersSlot` only compiles against the new type. `peer-link.md`. ADRs (ADR-0392 amendment, accept-new window) before coding.
- **U3 — settings slot shell.** `SlotContent::Settings`, persistence (`schema.rs` shape test, `convert.rs`), rows / `SlotKind`, tab word, openable-id list, `layout.openSettings` + Tauri command on one apply function, `setSlotContent Settings`; frontend tab registry, `SettingsSlot`, `LayoutLeaf` branch, ⚙ in `TabBar`, `settings.open` (no `help` — the LLM uses the bus command), the PC tab with a stub panel and the two coming-soon entries. `engram-help.md` layout lines. New `structure/settings-slot.md`. Settings-slot ADR before coding.
- **U4 — PC connection tab, add-PC dialog, route, PeersSlot removal.** Switch, method toggles, ①–⑥ (carrying `PeersSlot`'s safety rules: 1 s hold, 3 s answered placeholder, one button width, two-click remove), the two card kinds, the system-question state line (PRD O15), the accept-new countdown, the add-PC dialog (§4-5), the regenerate confirm; `peerCommands.ts` (`peers.acceptNew`, the new `setNetwork` fields); `peer_watch` switch (§4-6); delete `SlotContent::Peers` everywhere (types, persistence, rows, commands, tab word, connection tests), `PeersSlot.tsx`/`.test`, `slot.fill.peers`, its menu entry and `hideOn` word, unused `peers.*` / `slot.fillPeers` keys. `engram-help.md` content words and request hint. ADR-0410 amendment before coding. `peer-link.md` (app side), `settings-slot.md`, `architecture.md`.
- **U5 — agent tree grouping and PC filter.** ★Start after S25's screen stage (`v0.5.0/feat/library-screen`) merges★ and after T-186's decision (or with its own row cap). `AgentList { pcs }`, grouping from the peer state's agent rows, filter popover, `layout.setSlotContent --pcs`; `PeerSubscribe` gains a second flag (state with agent rows) kept apart from the question route; the name → ID resolution site for `--pcs` is settled in U5's own review (default: the shell handler reads `peer.list` at call time). No U1–U4 file depends on it.

## 7. Decisions

- D1 — **Settings slot = one `SlotContent` variant with the tab as data; tabs from a frontend registry; the shell owns the openable-id list.** Within ADR-0060 (per-feature content is data inside a variant, not the rejected P2 registry). ADR to write (new): settings slot + tab registration + `layout.openSettings` reuse rule.
- D2 — **Master switch replaces "a trusted PC exists"; three method toggles, all default off.** ADR to write: amend ADR-0392 (impact line "with no trusted PC registered nothing runs" → "nothing runs until the user turns PC connection on") and S37 D7 / R13.
- D3 — **No public lookup; Minimal preset; relay-list dialing; last direct addresses kept; the same-relay-map limit.** ADR to write (new), amending ADR-0388's preset rule (N0 when both helpers are default).
- D4 — **LAN name on mDNS only through an adapter wrapper, Engram's own mDNS service name, names unauthenticated.** ADR to write (new).
- D5 — **Accept-new window**: 5 min, countdown, early close, close on pairing / tab close / switch off; unknown PCs refused at once outside it and only recorded; incoming cards app only. ADR to write (new). Precedents (from the user's brief, not re-checked): Android discoverable 120 s / max 300 s, Zigbee2MQTT `permit_join` 254 s, Matter 3–15 min, WPS ~2 min.
- D6 — **Deny cooldown removed; Allow / Deny / Deny & don't ask again; "Not now" hold kept; dialog rate kept.** ADR to write: amend ADR-0394 (d4, d6).
- D7 — **Route = settings slot on the PC connection tab; incoming cards app only.** ADR to write: amend ADR-0410 (d1).
- D8 — ADR-0060 confirmed, not amended (`Settings` added, `Peers` removed; unknown-content folding covers old slots).
- D9 — Redial stays hard-coded (2 → 60 s, ±20% jitter, forever) plus redial-now on a local address change; a setting is T-170.
- D10 — `lan_name` and `enabled` are network settings behind the existing gate (PRD O6); `peer.acceptNew` open is gated, close is open; `agent_count` in the app push (O9).

## 8. Risks

- ★Found in code, against the decisions★: (1) jitter ±20% is already on for peer redials (`ReconnectPolicy::default`), so "add jitter" changes nothing — recorded, not coded; (2) iroh's `network_change()` is an input, not a change event — the trigger rests on `watch_addr` firing on interface changes (unverified) or a platform change notification; (3) the accept gate runs before any stream, so an incoming card cannot carry the other PC's own name — mDNS name or ID end only (PRD O17); (4) today's code has system questions (accept list, adopt) beside agent requests — not one of the two decided card kinds (PRD O15); (5) `DIALOG_RATE` delays a re-asked OS dialog up to 60 s (PRD O4); (6) the app push carries no agent rows and only goes to connections with the PC tab open — U5 needs a second subscription flag.
- Same relay map required; each endpoint has one home relay (unverified), so a PC on another map needs a direct address.
- Integration base (PRD §6): S37 unmerged; tracking ID collisions with master.
- Dev users of this branch lose links until they turn the switch and a method on.
- mDNS on Windows: firewall prompt and multicast blocking — two real PCs only.
- `PeersSlot.tsx` (1,069 lines) holds safety rules in its head; U4 must carry each over — review checks them against the removed file.
- U5 collides with S25's tree refactor (gate above).

Reference files this step updates: `docs/reference/structure/peer-link.md` (U1 · U2b · U4) · `docs/reference/structure/transport.md` (U2a) · new `docs/reference/structure/settings-slot.md` (U3, updated in U4) · `docs/reference/architecture.md` "Modules" frontend/shell/transport bullets and "Frontend rules" (U2a · U3 · U4) · transport `src/lib.rs` head (U2a) · `prompts/engram-help.md` (U1–U4).

## Review record
