# S37 TRD — PC-link UI redo, the settings slot and how PCs find each other

- Status: draft 3 · 2026-12-07 (the user's decisions after draft 2 folded in: approval route by app presence with an in-app popup, agent card copy, an address-lookup toggle, the audited screen and add / edit dialogs, the redial cap confirmed; every code claim re-read after the master merge `868140c3` · `f220a803`, master `f58937fa`) · before PRD+TRD review · canonical ADRs: ADR-0394 · ADR-0410 · ADR-0392 · ADR-0388 (all amended by this step — ADRs to write, §7), ADR-0060 · ADR-0428 (govern the new slot content kind; no change), ADR-0055 · ADR-0307 (LLM path), ADR-0443 · ADR-0447 (tray-only launch, no-UI refusals), ADR-0446 (failure reporting), ADR-0429 (popups in the top layer), ADR-0372 · ADR-0373 · ADR-0406 (UI text), ADR-0064 · ADR-0065 (co-located registration precedent).
- PRD: `prd-pc-link-ui.md` (draft 3). Parent: `trd.md` (S37). Spec: `.claude/explain/2026-11-27-pc-link-ui.html` (the approved screen).
- Claims marked **(unverified)** were not checked against code or vendor source in this draft; the rest were read in this repo after the merge or in the pinned crates (`iroh` 1.4.1, `iroh-base` / `iroh-relay` / `iroh-dns` 1.5.0, `iroh-mdns-address-lookup` 0.6.1).

## 1. Scope and PRD relation

| Requirement | Unit |
|---|---|
| R12 cooldown removed · Allow / Deny / Deny & don't ask again copy for existing kinds · "Not now" hold kept · R14 (cooldown text) | U1 |
| R8 lookup only by its toggle, Minimal preset, relay-list dialing · R9 LAN name on mDNS only + LAN events · R11 local-address change signal | U2a (transport) |
| R5 master switch · R5e method toggles · R7 lifecycle · R8 last direct addresses + last-connected time · R9 nearby list · R10 accept-new window · R11 redial on network change · protocol fields for the tab · new request kinds and their copy | U2b (platform + daemon + protocol) |
| R2 settings slot · R3 tab registry · R4 `settings.open` · ⚙ | U3 |
| R1 PC list slot removed · R5–R5g tab · R6 add dialog · R6a edit dialog · R13 route (shell report + in-app popup) · R14 (slot text) | U4 |
| R15 agent tree | U5 (gated: after S25's screen stage merges) |
| R16 i18n | every unit with UI text (§3-4) |

Out: PRD §2 non-goals.

## 2. Module boundaries

```
frontend (src/)                              shell (src-tauri)                        daemon link/peer                         transport iroh adapter
 TabBar ⚙ ─settings.open─▶ invoke ─────────▶ layout::apply open_settings ◀─ bus settings.open (LLM)
 SettingsSlot + tab registry                 SlotContent::Settings{tab} (persisted, ts-rs)
   └ PC connection tab (pcLink/*)            UiHost phase Built ─▶ peer_watch: subscribed
 ApprovalPopup (main window) ◀─┐                                     │
      peers.* humanOnly ─ runAsHuman ─────── forward (Command) ──────┼──▶ peer.* ── Approvals (no cooldown; incoming cards)
      PeerState push ◀────────────── relay ◀─ PeerStateUpdated ◀─────┴── hub (app route) ◀─ PeerLink: switch · methods · accept window
                                                                                   gate: trusted → pass; unknown → knock (+ card in window)
                                                                                   Nearby ◀── LAN events ───────────────── mDNS wrapper (name on mDNS only)
                                                                                   dialer: id + direct addrs ─────────────▶ EndpointAddr(id)+relay map+direct
                                                                                   lookup on ─────────────────────────────▶ pkarr publish/resolve (n0 | URL)
                                                                                   addrs file ◀── link up (remote direct addr, time)
                                                                                   redial now ◀── local addrs changed ◀── endpoint address watcher
```

- **transport `iroh.rs`** (U2a) — ★no iroh or mDNS type leaves the module★ (crate head, ADR-0388). Changes: (1) the endpoint is always built from `presets::Minimal` plus our own pieces — relay mode (off / n0 default map / one user URL), address lookup (off / n0's pkarr publisher + resolver and DNS lookup / one user pkarr URL) and the mDNS wrapper. Today `builder` picks `presets::N0` when relay and lookup are both default and otherwise adds `PkarrPublisher` / `PkarrResolver` / `DnsAddressLookup` per `IrohConfig::address_lookup` (read in code); the N0 branch goes, `IrohConfig::address_lookup` (`Helper`: `Disabled` = off) and `check_lookup_url` stay. ★The endpoint's user data stays empty★ — iroh would send it to every lookup service (read in `socket.rs` `publish_my_addr` and `iroh-dns` `endpoint_info.rs`), so the PC name never reaches a lookup server. (2) The dialer adds every relay URL of the endpoint's relay map to the `EndpointAddr` beside the direct addresses it is given (today it adds only the direct ones — read in code; `EndpointAddr` holds several relay URLs — `relay_urls`, read in `iroh-base`). `Endpoint::connect` dials the relay and direct addresses given without a lookup service (iroh `endpoint.rs` `connect` docs, read). A relay forwards a packet only to a client connected to it (`iroh-relay` `server/clients.rs` `send_packet`, read) and each endpoint keeps one home relay (unverified) — hence the same-relay-map limit while lookup is off. The Reason Network precedent (`net.rs` 978–983) is from the brief **(unverified — not in this repo)**. (3) LAN: a consumer-given mDNS service name (`MdnsAddressLookupBuilder::service_name`, read), a consumer-given LAN name (plain string) set at build and live, injected into what is published **on mDNS only** by a wrapper implementing iroh's address-lookup trait around `MdnsAddressLookup`; the wrapper republishes the last data on a name change; a stream of LAN events (seen: raw key, name, socket addresses / gone: raw key) from `MdnsAddressLookup::subscribe` (read). (4) A "local addresses changed" event from the endpoint's own address watcher (`Endpoint::watch_addr` exists — read; that it fires on an interface change is **unverified**; iroh's `Endpoint::network_change` is an input that tells iroh, not an event — read). (5) The remote direct address of a live link, for the last-address store (**unverified** which iroh API gives it). Gates ①–⑤ of the crate head stay; mDNS stays unexercised by CI as today.
- **platform** (U2b) — this computer's name (new; OS split stays here, ADR-0266 — no computer-name function exists today, read).
- **daemon `link/peer/`** (U2b) — `trusted.rs` `NetworkSettings` reshaped (§3-2); `runtime.rs` endpoint lifecycle on the switch, method flags into the adapter config, dial addresses (user address if External direct on; last direct addresses if Same network or External direct on), redial-now on the address event; new pure `nearby.rs`; new pure `accept.rs` (the window: open / closes-at / close on pairing / close on switch off, a manual clock in tests); `gate.rs` keeps recording knocks (`MAX_KNOCKS` 32) and, inside the window, also asks `Approvals` for an incoming card; new `addrs.rs` (per PC a few recent direct addresses and the last link-up time, base `file` rules, unsigned, never trusted for identity); `approvals.rs` new kinds (`Enable` is a network change naming only `enabled`; `AcceptNew`; `Incoming` — a system-raised card, app only); `commands.rs` renders the new `peer.list` fields and holds `peer.acceptNew`. `mod.rs` keeps its rule (no link adapter types). The daemon's route code (`ask_user.rs` → `AppRoute` = `peer_state::PeerStateHub`, "any connection subscribed") does not change; only what the shell's flag means does (§4-6).
- **protocol `peer.rs`** — `PeerState` field changes (§3-1); word fields, not enums. `PROTOCOL_VERSION` 10 → 11 (§7 D12).
- **shell** (U3 · U4) — `SlotContent::Settings { tab }`, its persistence, the openable-id list (ts-rs exported), `settings.open` (bus) and the ⚙ Tauri command on one apply function; `peer_watch` stops reading the layout: `subscribed` = this shell's UI is built (`ui_host.rs` `UiHost` phase `Built`, ADR-0443) — `Absent` and `Failed` report false (PRD O22); `SlotContent::Peers` removed.
- **frontend** (U3 · U4) — `SettingsSlot` + a DOM-free tab registry (`registerSettingsTab`, the `slotMenu.ts` pattern; display by `order`; a coming-soon entry has no panel); the PC connection tab (replacing `PeersSlot.tsx`); the add and edit dialogs; the accept-new countdown; `ApprovalPopup` in the main window only, mounted beside `RestoreModal` in `AppLayout` and following its lock rules (layout `inert`, focus trapped, keybindings paused; other windows not blocked) and ADR-0429 (top layer); the ⚙ button in `TabBar` (outside the tab drag zone and the strip measure, within `titleRow/dragRegion` rules).

## 3. Data shapes

### 3-1. Wire — protocol `PeerState` (ts-rs) and `peer.list` (peer catalog version 2 → 3)
Same field names in both (the existing one-shape rule and the daemon test `the_app_state_serializes_like_the_peer_list_answer` holding them equal). All new fields `#[serde(default)]`.
- `network`: `enabled`, `lan`, `relay_on`, `relay` (default | URL), `direct`, `port` / `listen_port`, `lookup_on`, `address_lookup` (default | URL), `lan_name` (absent = computer name). `mdns` leaves; `relay` / `address_lookup` lose the word `none` (the `*_on` flags carry it). S37 never shipped, so the v2 shape has no outside reader (ADR-0398).
- `name`: this PC's effective LAN name (absent when no valid name).
- `accept_new`: `open`, `closes_in_s` (absent when closed).
- `nearby`: rows `id`, `name` (daemon-made visible, text only), `addresses`, `last_seen_ms`; at most `MAX_NEARBY` (32, the knock-list bound `MAX_KNOCKS`); empty unless Same network is on and the endpoint is up.
- `knocks`: unchanged shape (PCs that tried to connect); gains `name` when the same network announced one for that ID.
- `requests[].kind`: adds `enable`, `acceptNew`, `incoming`. An `incoming` row carries the grouped ID and the card text (`title` / `heading` / `lines`) like the others.
- `pcs[].last_connected_ms`: the last link-up time with that PC (from the addrs file; absent = never linked). No agent count (user decision).
- `peer.setNetwork` arguments become `--enabled`, `--lan`, `--relay_on`, `--relay <default|URL>`, `--direct`, `--port <n|default>`, `--lookup_on`, `--address_lookup <default|URL>`, `--lan_name <name|default>`; gated for agents as today. ★Name-only and accept-window changes do not restart the endpoint★; a method, port, relay or lookup change restarts it as network changes do today; `enabled` off closes links with the short flush and drops the endpoint.
- New `peer.acceptNew --open <true|false>` — gated (an agent's open is a request; close is open to agents — it narrows). Fails with `CONFLICT` while the switch is off.
- New `peer.redial (--name <pc> | --id <ID>)` — dials that listed PC now (the R11 redial-now path for one PC, also clearing a "not paired" wait); open to agents (no trust change); `NOT_FOUND` for an unlisted PC, `CONFLICT` while the switch is off (§7 M7).
- `Refusal::CoolingDown` and its text leave the agent-facing vocabulary.

### 3-2. Persistent — daemon state folder
- Trusted list body `NetworkSettings`: `enabled` (default false), `lan` (default false; replaces `mdns`, whose default today is true), `relay_on` (default false), `relay` (`Default` | `Url`; kept when off), `direct` (default false), `port`, `lookup_on` (default false), `address_lookup` (`Default` | `Url`; kept when off), `lan_name`. A stored `mdns` is read and ignored and gone at the next save. Base `file` rules; MAC as today.
- New `peer-addrs.<account>.<machine>.json` — per listed PC its last direct addresses (bounded, newest first) and last link-up time. Not signed (PRD O18): a planted address can only fail a dial; QUIC checks the key. Rewritten only when the set changes (the time is written at most once per link-up); removed entries follow `peer.remove`.
- Accept-new window, nearby list, knocks: memory only.

### 3-3. Layout (shell types, ts-rs, persisted in `state.json`)
- `SlotContent::Settings { tab: String }` — the shell accepts only openable ids on every write (bus and Tauri); a file holding an id this version does not know loads as written (the frontend shows the first openable tab without writing back). Old `peers` slots fold into unknown content (PRD O10).
- Openable ids: `pc_connection`. Coming-soon entries are frontend registrations without a panel, not ids the shell accepts (PRD O11).
- `layout.setSlotContent`: `SlotContentKind` loses `Peers`, gains `Settings` with optional `settings_tab` (default `pc_connection`; other kinds refuse it). `SlotKind` loses `Peers`, gains `Settings`; rows carry the kind word only (as for `Usage` and `ReferenceGraph` — `LayoutRow` has no content fields, read).
- `settings.open --tab <id>` (new, `Write`; same id as the frontend command — `layout/commands.rs` naming rule): reuses the first settings slot found (main window first) — sets its tab, activates its layout tab, raises its window, focuses it — else opens a new popout with one tab holding one settings slot. Answer: `window`, `window_id`, `number`, `view_id`, `slot_id`, `reused`, `layout`. Errors: `INVALID_ARGUMENT` (unknown id; text lists the ids), `CONFLICT` (window not built; no UI — the ADR-0447 refusal naming `window.showAll`, which it inherits by going through the shell window ports). Blocking pool (the window-creating verbs other than `window.create` run there — ADR-0443 context, TRD S53 F10). Shell catalog version 27 → 28 (U3), → 29 (U4, `Peers` removed).
- Auto tab name: "Settings" / 「설정」 (`ui_text` `TabWord`, also in `TabWord::ALL`).
- (U5) `SlotContent::AgentList` gains `pcs: Option<Vec<String>>` (absent = all; `this` or PC IDs; never empty), serde default.

### 3-4. UI text (en source · ko)
Frontend strings (`src/i18n/en.ts` / `ko.ts`) unless marked *daemon* (`approvals/text.rs`, ADR-0406) or *shell* (`ui_text.rs`). Korean is the user's approved copy; English source strings were drafted by main (§7 M-list). `{…}` = a value.

| Where | en | ko |
|---|---|---|
| tab word (*shell*) | Settings | 설정 |
| settings tabs | PC connection · Shortcuts · Right-click menu · Coming soon | PC 연결 · 단축키 · 우클릭 메뉴 · 준비 중 |
| master switch | Connect with other PCs | 다른 PC와 연결 |
| switch line | Exchange mail and agent lists with your other PCs | 내 다른 PC와 우편과 에이전트 목록을 주고받습니다 |
| ① header | Requests to confirm | 확인이 필요한 요청 |
| agent request heading (*daemon*) | Allow agent “{agent}” to add PC “{name}”? · … to change the network settings? · … to turn on connecting with other PCs? · … to make a new ID key? · … to rename PC “{name}”? · … to allow new PCs? | 에이전트 「{agent}」에서 PC 「{name}」를 추가하도록 허용하시겠습니까? · …네트워크 설정을 변경하도록… · …다른 PC와 연결을 켜도록… · …새 ID 키를 만들도록… · …PC 「{name}」의 이름을 바꾸도록… · …새 PC 연결을 허용하도록… |
| agent request buttons (*daemon* + app) | Allow · Deny · Deny & don't ask again | 허용 · 거부 · 거부 및 다시 묻지 않음 |
| stop line (*daemon*) | “Deny & don't ask again” lasts until the daemon restarts. | 「거부 및 다시 묻지 않음」은 데몬을 다시 시작할 때까지 유지됩니다. |
| dialog title, agent requests (*daemon*) | Engram — approval needed | Engram — 승인 필요 |
| incoming card (*daemon* text, app buttons) | “{name}” asked to connect. Add this PC? · Check that it matches the ID under “This PC” in the other PC's settings. Add it only if it is your PC. · Add · Ignore | 「{name}」에서 연결을 요청했습니다. 이 PC를 추가하시겠습니까? · 상대 PC 설정의 「현재 PC」 ID와 같은지 확인하세요. 내 PC가 맞는 경우에만 추가하세요. · 추가 · 무시 |
| ② | This PC · Name · Shown to other PCs as “{name}” · Copy | 현재 PC · 이름 · 다른 PC에 「{name}」로 표시됩니다 · 복사 |
| ③ | Other PCs · Allow new PCs · Receiving connection requests from other PCs ({m:ss}) · Stop allowing · Add another PC · Edit | 다른 PC · 새 PC 연결 허용 · 다른 PC의 연결 요청 받는 중 ({m:ss}) · 허용 중지 · 다른 PC 추가 · 편집 |
| row states | Connected · Connection requested · waiting for the other PC · Disconnected · Last connected: {when} | 연결됨 · 연결 요청됨 · 상대 수락 대기 · 연결 끊김 · 최근 연결: {when} |
| ④ | PCs nearby · Add · Turn on Same network to find PCs nearby · PCs that tried to connect | 근처 PC · 추가 · 같은 네트워크를 켜면 근처 PC를 찾습니다 · 연결을 시도한 PC |
| ⑤ | Connection methods · Same network · Relay server · External direct connection · Address lookup server · Default (n0) · Port {n} | 연결 방법 · 같은 네트워크 · 릴레이 서버 · 외부 직접 연결 · 주소 조회 서버 · 기본 (n0) · 포트 {n} |
| ⑤ descriptions | Finds PCs on the same router and announces this PC's name on the same network. No server is used. · Connects by ID alone from anywhere, even behind a router. The relay operator sees IDs and IPs but not the content. You can switch to a server you run. · Connects straight to IP:port with no server. The receiving PC's router must open this port. · When on, registers this PC's ID and IP with the lookup server, so PCs on other relays can find it too. | 같은 공유기 안의 PC를 찾고, 이 PC 이름을 같은 네트워크에 알립니다. 서버를 거치지 않습니다. · 공유기가 있어도 어디서나 ID만으로 연결합니다. 릴레이 운영자는 ID와 IP를 알지만 내용은 못 봅니다. 직접 띄운 서버 주소로 바꿀 수 있습니다. · 서버 없이 IP:포트로 바로 연결합니다. 받는 PC의 공유기에서 이 포트를 열어야 합니다. · 켜면 이 PC의 ID와 IP를 조회 서버에 등록합니다. 상대가 다른 릴레이를 쓸 때도 찾을 수 있게 됩니다. |
| ⑥ · key | App connection · Make a new ID key… · The ID changes and every PC must reconnect. | 앱 연결 · 새 ID 키 만들기… · ID가 바뀌어 모든 PC와 다시 연결해야 합니다. |
| add dialog | Add another PC · ID · Copy the ID from Settings › PC connection › This PC on the other PC and paste it here · Name · Address · Add · Close · Cancel · Connecting… · Try again | 다른 PC 추가 · ID · 상대 PC의 설정 › PC 연결 › 현재 PC에서 ID를 복사해 붙여 넣으세요 · 이름 · 주소 · 추가 · 닫기 · 취소 · 연결하는 중… · 다시 시도 |
| add dialog errors | Not a valid ID · This is this PC's own ID · This PC is already added · No response. Check that the other PC is on and the ID is right. · Turn on “Connect with other PCs” and a connection method to connect. | 올바른 ID가 아닙니다 · 현재 PC의 ID입니다 · 이미 추가된 PC입니다 · 응답이 없습니다. 상대 PC가 켜져 있는지, ID가 맞는지 확인하세요. · 연결하려면 「다른 PC와 연결」과 연결 방법을 켜세요. |
| edit dialog | Edit “{name}” · Remove · Save · Remove “{name}”? | 「{name}」 편집 · 제거 · 저장 · 「{name}」를 제거하시겠습니까? |

Strings no longer used by `PeersSlot` and `slot.fillPeers` leave both tables; the existing state words (version mismatch, duplicate identity, endpoint error) and the system-question labels stay.

## 4. Flows and concurrency

### 4-1. Switch and lifecycle (U2b)
Endpoint up ⇔ `enabled` ∧ `PeerStatus::Ready` (replaces "≥ 1 PC listed"). Turning on runs `ensure_identity` first (the `set_network` path already does — per peer-link.md, not re-read). Turning off = the existing teardown (close every link with the short flush, then the endpoint); the list and key stay; the accept window closes. Turning on brings the endpoint up and the link book dials every listed PC. A failure to bring the endpoint up shows at the switch as `endpoint_error` (failure rule a: a person toggled it) and in `peer.list` (rule e).

### 4-2. Dialing (U2a · U2b)
`PeerDialer` resolves, at each dial, the direct addresses to give the adapter (user address when `direct`; last addresses when `lan` or `direct`); the adapter adds the relay map when relay is on, the lookup resolver when lookup is on, and mDNS resolves LAN addresses when `lan` is on. Redial policy unchanged: 2 → 60 s (`BACKOFF_BASE` / `BACKOFF_CAP`), forever, ±20% jitter — ★already the case★ (`runtime.rs` `policy` takes `..ReconnectPolicy::default()`, whose `jitter` is 0.2 — read), so R11 adds only the network-change trigger: on "local addresses changed" the actor makes every handle waiting out its backoff redial now (the re-arm path `LinkBook::rearm_all` a list change already uses — read). ★A "not paired" refusal is not on that backoff★: `book.rs` retries it every `NOT_PAIRED_RETRY` (10 min — read) — PRD O21. On each link up the remote direct address and the time are noted to the addrs store off the actor (blocking pool).

### 4-3. Gate and the accept-new window (U2b)
Gate order: listed PC with `mail` while ready → pass (any time); else refuse at once (`HANDSHAKE_REJECTED`, as today) and record the knock; if the window is open, also raise (or refresh) one `incoming` card per ID (bounded by `MAX_PENDING`'s rule for system cards). The gate runs before any stream (per peer-link.md), so the card has no name from the PC itself — the name comes from the nearby list. [추가] = a human `peer.add` (prefilled), which also re-arms dialing so this PC dials the other back; [무시] = deny the card (the knock row stays). The window closes at its deadline, on [허용 중지], when the switch goes off, and at the first link up with a PC added while it was open — no longer on tab close (PRD O16). Incoming cards are app only — never sent to `AskUser`'s OS dialog (PRD O17a); with no app UI the attempt is a knock only.

### 4-4. Nearby list and name (U2a · U2b)
LAN events → actor (endpoint-epoch tagged) → `Nearby` under its own lock, taken alone and briefly → change rung through the knock list's trailing window. Gone (mDNS expiry) removes a row; teardown or `lan` off clears it; trusted PCs and this PC are filtered at read. Effective name = `lan_name` else the platform computer name made valid (`check_name`: no whitespace, `@` or control characters; plus a 63-byte cap for the mDNS label — `MAX_NAME_BYTES` is 256; nothing valid → no name).

### 4-5. Add and edit dialogs (U4, frontend)
- Add: format check (the `PeerId::parse` forms; equal to `state.id` → own-ID error; already in `state.pcs` → already-added error) → empty name → the ID end → [추가] sends `peers.add` via `runAsHuman` (a daemon refusal reaches the dialog as `BusCommandError` — `peerCommand` replies settle through the `CommandReply` / `busCommand` path; `CONFLICT` "already listed" maps to the same inline error, any other code shows its text inline) → fields read-only, 「연결하는 중…」 → watch the pushed state for that ID: `online` or `refused` → close (the row shows 「연결됨」 / 「연결 요청됨 · 상대 수락 대기」); nothing by the bound (PRD O1) → the no-response inline error, [닫기] keeps the PC listed, [다시 시도] runs `peers.redial` (§3-1, §7 M7) and waits again; `endpoint_error` → its text inline. [취소] while connecting = a human `peer.remove` of the PC this dialog added. With the switch off or no method on, the dialog shows the turn-on error and [추가] adds without waiting (closes).
- Edit: `peers.rename` / `peers.editAddress` on [저장]; [제거] → the confirm dialog → `peers.remove`. A daemon refusal shows inline (failure rule a).

### 4-6. Approval route (U4) and approvals (U1)
- Route (ADR-0410 amended): the shell sends `PeerSubscribe { subscribed }` with `subscribed` = its UI is built (`UiHost` `Built`), recomputed on a phase change and resent on reconnect; the layout no longer matters. The daemon side is unchanged: `PeerStateHub` takes questions while any connection is subscribed, `route_changed` reroutes open questions to the OS dialog when the last one drops. While subscribed, every agent request and system question shows as the in-app popup in the main window (one at a time, oldest first, "{n} more waiting"; Deny the default; Allow and the third answer enabled 1 s after a question appears — the OS dialog's rule; ✕ / Esc = Deny) and in ① of any open PC connection tab; an answer in either consumes the request atomically (existing rule). The popup does not raise or restore the window (ADR-0410 decisions 2 · 3; T-182). No OS dialog where none can show: questions wait and expire (`REQUEST_TTL` 24 h — read; `platform::approval` is Windows-only today, T-174 / T-175).
- Approvals: a deny records nothing per (agent, kind); remaining guards = identical-request coalescing, `MAX_PENDING` 8, `DIALOG_RATE` (kept, PRD O4), deny-and-stop. The system questions' "Not now" hold keeps 10 min, renamed from `DENY_COOLDOWN` to `NOT_NOW_HOLD`. Card copy per kind = one sentence 「에이전트 「{agent}」에서 …하도록 허용하시겠습니까?」 / "Allow agent “{agent}” to …?" as the dialog heading, the popup heading and the card heading; the body keeps the details (full grouped ID, what approving allows, request id) and the stop line (§3-4).

## 5. Test plan

Rows of `.claude/skill-bindings/qa.md` "돌릴 것 표": U1 · U2a · U2b = Rust source → full regression (U2b changes ts-rs output → the binding sync gate; U2a runs the transport module's four lines); U3 · U4 · U5 = frontend + Tauri/IPC shape → full regression + GUI. Claude/codex lanes are not triggered by path (`link/peer/**`, `transport/**`, `layout/**` are outside both lists); `peer.*` changes are covered by `commands/tests.rs`. Shell unit tests run as `cargo test -p engram-dashboard --test lib_unit` (worker rules).

| AC | Verified by |
|---|---|
| AC1 | shell `layout_commands`, `slotContentCommands.test`, `slotCommands.test`, `tabCommands.test` (`SLOT_CONTENT_TYPES` refuses `peers`) |
| AC2 · AC3 | `SettingsSlot.test` · `TabBar.test`; shell `layout_apply` (open / reuse); GUI scene ⚙ → popout, dock, ⚙ again |
| AC4 | shell `layout_commands` (`settings.open` new / reused / unknown id / no UI; `setSlotContent Settings`); `lib_unit` state round trip (the `state/schema.rs` shape test gains `settings`); GUI restart scene |
| AC5 · AC6 | `runtime/tests.rs` (switch off = no endpoint; off closes links, keeps list and key; on redials); `store/tests.rs` (defaults all off; old `mdns` ignored); manual: socket list + capture on a fresh data folder |
| AC7 · AC15 | `approvals/tests.rs` + `approvals/text.rs` (each kind's sentence, en/ko, three labels, title); `commands/tests.rs` (`--enabled true` from an agent = request); `ApprovalPopup.test` |
| AC8 | transport unit tests (builder adds no lookup service when off and the chosen one when on; user data stays empty; dialer adds the relay map); manual two-network check by the user with a capture |
| AC9 | transport unit tests (wrapper injects the name on mDNS only, republishes on change; event mapping); `nearby` unit tests; **two-PC manual check** |
| AC10 · AC11 | `accept` unit tests (deadline, early close, close on pairing / switch off) with a manual clock; `runtime/tests.rs` loopback (window closed → knock, no card; open → card; [추가] → link); `book/tests.rs` (not-paired retry per PRD O21); `PcConnectionTab.test` (countdown, card) |
| AC12 | `AddPcDialog.test` (fake push: online, refused, timeout with fake timers, cancel removes, own ID, already added, bad format, switch off) |
| AC13 | `runtime/tests.rs` with a fake address event (handles in backoff redial now); manual Wi-Fi toggle on two PCs |
| AC14 | `approvals/tests.rs` (cooldown tests replaced: deny then re-request recorded; deny-and-stop unchanged; "Not now" hold) |
| AC16 · AC17 | `PcConnectionTab.test` (confirm default focus Cancel, Enter cancels; descriptions; ⑥ inert) |
| AC18 | `src/i18n` key tests + `koreanRender.test.tsx` gains the settings slot, the tab's states, both dialogs and the popup (ADR-0432) |
| AC19 | (U5) `AgentList.test`, shell `layout_commands` (`pcs`), state round trip |
| AC20 | shell `peer_watch` unit tests (`Absent` / `Built` / `Failed` → flag); daemon `ask_user` route tests unchanged; `ApprovalPopup.test` (one at a time, 1 s hold, ✕ / Esc deny); GUI scene: main hidden to the tray → question → shown in the popup after show; quit → OS dialog (manual) |
| AC21 | `EditPcDialog.test` (rename, remove confirm, cancel keeps) |

GUI scenes follow qa-verify "GUI 조리법". A same-PC two-daemon setup (separate `ENGRAM_DATA_DIR` and ports) may stand in for AC10 over loopback **(unverified — mDNS on one host, the identity lock per ID)**; two real PCs stay the measure for AC8 · AC9 · AC13.

## 6. Implementation units

Order by file overlap; each ends green. U1 → U2a → U2b → U3 → U4 sequential (shared: `en.ts`/`ko.ts`, `prompts/engram-help.md`, `peer/commands.rs`, `peer/runtime.rs`, `layout/commands.rs`). U2a and U3 share no file and may run in parallel if wanted. U5 last and separable. Every unit writes the promises it creates or changes as comments above the code that could break them (implement binding 「레퍼런스」); no new structure doc.

- **U1 — daemon approvals.** Remove the agent deny cooldown (`DENY_COOLDOWN` uses for (agent, kind), the `denied` map, `Refusal::CoolingDown`, its error text, its tests); system-question hold as `NOT_NOW_HOLD`. Copy for the existing kinds in `approvals/text.rs`: the 「에이전트 「{agent}」에서 …허용하시겠습니까?」 / "Allow agent “{agent}” to …?" heading, the title, labels 허용 / 거부 / 거부 및 다시 묻지 않음 and Allow / Deny / Deny & don't ask again, the stop line; the app keys (`approve` / `deny` / `denyAndStop` + helper, en/ko). `engram-help.md` peer paragraph. ADR-0394 amendment before coding.
- **U2a — transport.** Minimal preset only, lookup by config only (the N0 branch removed), user data never set, relay map added to every dial, mDNS wrapper (service name, LAN name, live setter, republish), LAN events, local-address event, link remote address. Crate head and `IrohConfig` docs. The daemon is adjusted only to compile. ADRs (lookup only by toggle, LAN name) before coding.
- **U2b — daemon, platform, protocol.** `NetworkSettings` reshape and defaults, switch lifecycle, method flags, dial address choice, addrs file, redial-now, `nearby.rs`, `accept.rs`, gate + incoming cards, new request kinds (`enable`, `acceptNew`, `incoming`) with their copy, `peer.list` v3, `peer.setNetwork` arguments, `peer.acceptNew`, `peer.redial`, `last_connected_ms`, the not-paired retry per PRD O21, platform computer name, protocol fields + bindings + `PROTOCOL_VERSION` 11 with its doc line, `engram-help.md` peer lines. The frontend `PeersSlot` only compiles against the new type. ADRs (ADR-0392 amendment, accept-new window) before coding.
- **U3 — settings slot shell.** `SlotContent::Settings`, persistence (`state/schema.rs` shape test, `state/convert.rs`), rows / `SlotKind`, `TabWord` (+ `ALL`), openable-id list, `settings.open` + Tauri command on one apply function, `setSlotContent Settings`, catalog 28; the lists the compiler does not check (the `SlotContent` comment, ADR-0428): `SLOT_CONTENT_TYPES` in `tabCommands.ts`, the control-slot `hideOn` in `slotContentCommands.ts`, the content lists in `engram-help.md`; frontend tab registry, `SettingsSlot`, `LayoutLeaf` branch, ⚙ in `TabBar`, frontend `settings.open` (no `help` — the LLM uses the bus command), the PC tab with a stub panel and the two coming-soon entries. `engram-help.md` `settings` section gains `settings.open`. Settings-slot ADR before coding.
- **U4 — PC connection tab, dialogs, route, popup, PeersSlot removal.** Switch, ①–⑥ and the key row in the approved order (carrying `PeersSlot`'s safety rules: 1 s hold, 3 s answered placeholder, one button width; its two-click remove is replaced by the confirm dialog), the two card kinds, the system-question warning line, the accept-new countdown, the add and edit dialogs (§4-5), the regenerate confirm; `ApprovalPopup`; `peerCommands.ts` (`peers.acceptNew`, `peers.redial`, the new `setNetwork` fields); `peer_watch` on the `UiHost` phase (§4-6); delete `SlotContent::Peers` everywhere (types, persistence, rows, commands, `TabWord::Peers`, connection tests, the unchecked lists above), `PeersSlot.tsx`/`.test`, `slot.fill.peers`, its menu entry and `hideOn` word, unused `peers.*` / `slot.fillPeers` keys; catalog 29. `engram-help.md` content words and request hint. ADR-0410 amendment before coding. `architecture.md` frontend / shell bullets and "Frontend rules".
- **U5 — agent tree grouping and PC filter.** ★Start after S25's screen stage (`v0.5.0/feat/library-screen`, not in master as of `f58937fa`) merges★ and after T-186's decision (or with its own row cap). `AgentList { pcs }`, grouping from the peer state's agent rows, filter popover, `layout.setSlotContent --pcs`; `PeerSubscribe` gains a second flag (state with agent rows) kept apart from the question route; the name → ID resolution site for `--pcs` is settled in U5's own review (default: the shell handler reads `peer.list` at call time). No U1–U4 file depends on it.

## 7. Decisions

- D1 — **Settings slot = one `SlotContent` variant with the tab as data; tabs from a frontend registry; the shell owns the openable-id list.** Within ADR-0060 and ADR-0428 (a hard-coded variant until all slot kinds move to a registry; per-feature tabs are data inside the variant). The shell's `settings.*` keys are not shown in it this step (PRD §2). ADR to write (new): settings slot + tab registration + `settings.open` reuse rule.
- D2 — **Master switch replaces "a trusted PC exists"; four method toggles, all default off.** ADR to write: amend ADR-0392 (impact line "with no trusted PC registered nothing runs" → "nothing runs until the user turns 「다른 PC와 연결」 on") and S37 D7 / R13.
- D3 — **Lookup only by its toggle (n0 or a user pkarr URL, never the PC name); Minimal preset always; relay-list dialing; last direct addresses kept; the same-relay-map limit while lookup is off.** ADR to write (new), amending ADR-0388's preset rule (N0 when both helpers are default).
- D4 — **LAN name on mDNS only through an adapter wrapper, Engram's own mDNS service name, names unauthenticated.** ADR to write (new).
- D5 — **Accept-new window**: 5 min, countdown, [허용 중지], close on pairing / switch off; unknown PCs refused at once outside it and only recorded; incoming cards app only. ADR to write (new). Precedents (from the user's brief, not re-checked): Android discoverable 120 s / max 300 s, Zigbee2MQTT `permit_join` 254 s, Matter 3–15 min, WPS ~2 min.
- D6 — **Deny cooldown removed; Allow / Deny / Deny & don't ask again (until the daemon restarts, no unblock); "Not now" hold kept; dialog rate kept.** ADR to write: amend ADR-0394 (d4, d6).
- D7 — **Route = the app while its UI is built (in-app popup in main + ① of an open PC tab), else the OS dialog; no display → wait and expire; incoming cards app only.** User: 「앱이 켜져있으면 앱안에 팝업, 꺼져있으면 os 팝업이 맞지」. ADR to write: amend ADR-0410 (d1; its rejected alternative "the app attached at all" is taken now that the popup gives the question a place) and its consequence line (any UI-built app, not an open slot, keeps questions off the OS dialog — still fail-safe).
- D8 — ADR-0060 confirmed, not amended (`Settings` added, `Peers` removed; unknown-content folding covers old slots).
- D9 — Redial stays hard-coded (2 → 60 s, ±20% jitter, forever) plus redial-now on a local address change; the 60 s cap was confirmed by the user after a 10-source survey (daemons 30–128 s; the survey is not filed in `docs/research/` — sources not re-checked here); a setting is T-170.
- D10 — `lan_name` and `enabled` are network settings behind the existing gate (PRD O6); `peer.acceptNew` open is gated, close is open; no agent count (user).
- D11 — **One name for the open-settings action**: `settings.open` on the bus and in the frontend registry (`layout/commands.rs`: command names reuse the frontend ids; a second spelling gives one action two names — so not `layout.openSettings` beside a frontend `settings.open`). It joins the `settings` help section beside `settings.get` / `set` / `reset` / `schema`.
- D12 — **`PROTOCOL_VERSION` 10 → 11** in U2b: `PeerStateNetwork` drops `mdns` (required for an older shell) and gains fields whose defaults would show an older daemon's running endpoint as switched off — silent malfunction both ways, the protocol crate's bump criterion.

### Main decided — confirm at closing report
- M1 — Screen order follows the approved mock: switch · ① · 현재 PC · 다른 PC · 근처 PC (+ PCs that tried to connect) · 연결 방법 · 앱 연결 · 새 ID 키 만들기; draft 2's collapsed "Network" section is gone — relay URL, port and lookup URL sit in their method rows.
- M2 — A method row's value is edited in place and applied by one Apply shown while it differs (convention to check before coding).
- M3 — The in-app popup lives in the main window only, modal over main like the restore question (`RestoreModal`), one question at a time; ✕ / Esc = Deny (as the OS dialog); 1 s button hold.
- M4 — Incoming cards stay app-only (PRD O17a); the accept window no longer closes on tab close (PRD O16).
- M5 — The add dialog's [취소] removes the PC it just added; [닫기] after no response keeps it listed.
- M6 — An empty name in the add dialog becomes the ID end; the name rule (`check_name`) shows the daemon's refusal inline.
- M7 — [다시 시도] needs a "dial this PC now" action (`peer.edit` with no field answers "nothing to change" today — read); default: a new daemon `peer.redial`, open to agents, and the app's human-only `peers.redial` (§3-1).
- M8 — 「최근 연결」 comes from a last-link-up time kept in the addrs file (PRD O18).
- M9 — With the switch off or no method on, the add dialog says so and adds without waiting.
- M10 — English source strings in §3-4 drafted by main; the agent-request dialog title follows the mock (「Engram — 승인 필요」).
- M11 — Shell `settings.*` keys (theme, language, daemon start) get no tab this step (ADR-0372 LLM-only; T-170).
- M12 — `peers` slots in dev state files stay unknown content, not added to `RETIRED_KINDS` (PRD O10, ADR-0398).
- M13 — The units fold no structure doc into comments beyond the code they change; `docs/reference/structure/peer-link.md` and `transport.md` (pre-S48 leftovers, `architecture.md`) are not updated — where this step makes a sentence in them wrong, that sentence moves into a comment at the changed code and is deleted from the doc.
- M14 — `subscribed` keeps its name and one-flag shape on the wire; only the shell's reading changes (no protocol change for the route).

### Open — ask at closing report
- PRD O20 — unblock UI for "Deny & don't ask again" (noted, not decided).
- PRD O21 — collision: `NOT_PAIRED_RETRY` (10 min) vs the 5-minute accept window; default = the decided 2 → 60 s redial for "not paired" too.
- PRD O22 — collision: tray-only launch (app running, no UI) vs 「앱이 켜져있으면 앱안에 팝업」; default = OS dialog.
- PRD O1 — the add-PC bounded wait (10 s), convention still to check.

## 8. Risks

- ★Found in code, against the decisions★: (1) jitter ±20% is already on for peer redials (`ReconnectPolicy::default`), so "add jitter" changes nothing — recorded, not coded; (2) iroh's `network_change()` is an input, not a change event — the trigger rests on `watch_addr` firing on interface changes (unverified) or a platform change notification; (3) the accept gate runs before any stream, so an incoming card cannot carry the other PC's own name — mDNS name or ID end only (PRD O17); (4) `DIALOG_RATE` delays a re-asked OS dialog up to 60 s (PRD O4); (5) the app push carries no agent rows — U5 needs a second subscription flag; (6) "not paired" retries every 10 min, outside the redial backoff (PRD O21); (7) tray-only launch has no UI to pop up in (PRD O22); (8) `platform::approval` is Windows-only — on other OSes questions wait until the app answers or they expire.
- Same relay map required while lookup is off; each endpoint has one home relay (unverified), so a PC on another map needs a direct address or lookup.
- Integration base (PRD §6): S37 merged with master `f58937fa` but not into master; the T-number allocation rule is open (T-159).
- Dev users of this branch lose links until they turn the switch and a method on.
- mDNS on Windows: firewall prompt and multicast blocking — two real PCs only. Company-network policy (Cato) is the security team's call.
- `PeersSlot.tsx` (1,069 lines) holds safety rules in its head; U4 must carry each over — review checks them against the removed file.
- The popup is a second modal in main beside the restore question; both waiting at once is not designed (restore shows first — assumption, not checked).
- U5 collides with S25's tree refactor (gate above).

Reference files this step updates: `docs/reference/architecture.md` "Modules" frontend / shell / transport bullets and "Frontend rules" (U2a · U3 · U4) · transport `src/lib.rs` head and `iroh.rs` head (U2a) · protocol `lib.rs` `PROTOCOL_VERSION` doc (U2b) · the `SlotContent` comment (U3 · U4) · `prompts/engram-help.md` (U1–U4). No new `docs/reference/structure/` file (S48; M13).

## Review record
