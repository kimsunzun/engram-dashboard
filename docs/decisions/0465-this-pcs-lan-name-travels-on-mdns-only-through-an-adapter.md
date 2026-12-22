# ADR-0465: This PC's LAN name travels on mDNS only, through an adapter wrapper under Engram's own mDNS service name; names are unauthenticated

- Status: Accepted (2026-12-07, basis: S37 PC-link UI TRD draft 3.5 §7 D4 and M20 + PRD O3 (draft 1) and O6 (main defaults) + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0506 (decision 4 incoming card)
- Related: ADR-0388 (no iroh type outside the transport module; accept hook before any stream) · ADR-0464 (lookup by its toggle; endpoint user data empty) · ADR-0463 (same-network toggle) · ADR-0466 (incoming card names) · ADR-0394 (gated network changes) · ADR-0266 (OS code in platform) · `crates/engram-dashboard-transport/src/iroh.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§2 · §3-1 · §4-4 · §7 D4 · D10 · M20 · U2a · U2b) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R5b · R5d · R9 · O6 · O23 · §6) · Amended by ADR-0506 (decision 4 incoming card)

## Context
The approved screen lists nearby Engram PCs by name and tells the user that 「같은 네트워크」 announces this PC's name on the same network, never through a server (PRD R5e, R9). iroh's built-in channel for such data is the endpoint's user data, but iroh publishes it to every address-lookup service on the endpoint (iroh 1.4.1 `socket.rs` `publish_my_addr` — read), so with lookup on the name would also reach n0's or the user's lookup server. iroh's mDNS lookup uses the service name `irohv1` by default (`iroh-mdns-address-lookup` 0.6.1 `N0_SERVICE_NAME` — read), shared by every iroh application on the LAN.

## Decision
1. **The name goes on mDNS only**: a wrapper in the transport iroh adapter, implementing iroh's address-lookup trait around `MdnsAddressLookup`, injects a consumer-given name (a plain string) into what is published on mDNS. The endpoint's user data stays empty. The name is set at build and live; the wrapper republishes the last data on a change. No iroh or mDNS type leaves the module (ADR-0388).
2. **Engram's own mDNS service name** (`MdnsAddressLookupBuilder::service_name`), so only Engram PCs are discovered.
3. **LAN events** (seen: raw key, name, socket addresses; gone: raw key) come from `MdnsAddressLookup::subscribe` and feed a daemon nearby list (memory only, at most 32 rows, this PC and trusted PCs filtered out).
4. **Names are unauthenticated**: the ID end is always shown beside a name; the add dialog and the incoming card show the full grouped ID with 「내 PC가 맞는 경우에만 추가하세요」.
5. **The announced name is never empty**: `lan_name` (a network setting behind the existing gate — an agent's change is a request), else the computer name (from platform) made valid by `check_name`, else `PC-` + the ID end; capped at 63 bytes, cut at a complete UTF-8 character.

## Rejected alternatives
- **The endpoint's user data** (PRD draft 1 O3 alternative, the brief's suggestion) — iroh publishes it to every address-lookup service (`socket.rs` `publish_my_addr` — read), so the name would be resolvable from the lookup server by anyone who knows the ID. Grounds: code.
- **iroh's default mDNS service name `irohv1`** — every iroh application on the LAN uses it (`N0_SERVICE_NAME` — read), so other apps' endpoints would be listed as nearby PCs. Grounds: code.
- **Taking the name from the other PC over the link** — the accept gate runs before any stream (ADR-0388 decision 4), so an unknown PC that is refused never sends one. Grounds: code.
- **An empty name (clearing the announced name)** — `iroh-mdns-address-lookup` 0.6.1 sets the TXT user-data attribute only when user data is present (`lib.rs` — read), so clearing would leave the old name on the LAN. Grounds: code.
- **The name as a free setting agents may change** (PRD draft 1 O6 alternative) — it is what other PCs see and choose by; kept behind the gate like every network change. weak (main default; to be raised to the user).

## Rationale
- Code read in the pinned crates (iroh 1.4.1 `socket.rs`; `iroh-mdns-address-lookup` 0.6.1 `lib.rs`).
- Spoofing is accepted, not prevented: any LAN host can announce any name and an ID with a matching end (PRD §6); the full grouped ID is the guard.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- The PC name never reaches a lookup server: the endpoint user data stays empty (ADR-0464).
- Accepted lag: iroh-mdns 0.6.1 sends `Discovered` only on a record change and only for endpoints not being resolved (read), so the nearby list may show a renamed PC's old name until its record changes.
- mDNS also announces this PC's ID and LAN addresses (iroh's mDNS record); whether the approved copy should say so is open (PRD O23, held for the user).
- mDNS stays unexercised by CI, as today.
