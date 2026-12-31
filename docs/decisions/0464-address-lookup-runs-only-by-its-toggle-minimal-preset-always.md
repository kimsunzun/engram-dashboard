# ADR-0464: Address lookup runs only by its toggle; Minimal preset always; a PC is dialed by ID through the relay map plus its last direct addresses

- Status: Accepted (2026-12-07, basis: user decisions 2026-12-07 recorded in the S37 PC-link UI PRD §5 (old O13, no lookup by default with a lookup toggle) + TRD draft 3.5 §7 D3 + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0600 (decision 4 on which time is kept)
- Related: Amends ADR-0388 (decision 1 helper config values) · ADR-0463 (master switch and method toggles) · ADR-0465 (LAN name on mDNS only) · ADR-0392 (accepted cost of n0's helpers) · `crates/engram-dashboard-transport/src/iroh.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§2 · §3-2 · §4-2 · §7 D3 · M8 · U2a) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (§1 · R8 · O18 · O19 · AC8) · Amended by ADR-0600 (decision 4 on which time is kept)

## Context
ADR-0388 decision 1 builds the endpoint from plain config values, including relay = default | none | URL and address lookup = default | none | URL. The adapter's `builder` picks iroh's `presets::N0` when both helpers are default (`iroh.rs` — read; its doc comment attributes this rule to ADR-0388, but ADR-0388's body has no such clause), and `N0` adds n0's pkarr publisher and resolver (iroh 1.4.1 `endpoint/presets.rs` — read). So by default this PC published its ID and addresses to n0's public lookup (PRD §1). Draft 2 proposed removing the lookup setting entirely; the user kept it as a toggle: 「이것도 온오프」 (PRD §1).

## Decision
1. **The endpoint is always built from `presets::Minimal`** plus our own pieces; the `N0` branch goes. Per role the config is off | default | URL: relay mode off / n0's default relay map / one user relay URL; address lookup off / n0's pkarr publisher and resolver with DNS lookup / one user pkarr URL; and the mDNS wrapper (ADR-0465). This replaces "relay = default | none | URL · address lookup = default | none | URL" in ADR-0388 decision 1.
2. **Lookup only by its toggle**: with it off the endpoint publishes to and queries no pkarr or DNS lookup. With it on it publishes this PC's ID and addresses to, and resolves other PCs through, n0's lookup or the user's URL — never the PC name (the endpoint's user data stays empty; ADR-0465).
3. **Relay-list dialing**: a listed PC is dialed by its ID together with every relay URL of this PC's relay map (relay on) and its known direct addresses — the user-entered address (external direct on) and the last direct addresses it was reached at (same network or external direct on).
4. **Last direct addresses and the last link-up time** are kept per listed PC in a separate small unsigned file beside the trusted list (`peer-addrs.<account>.<machine>.json`, bounded, newest first, rewritten only when the set changes); never trusted for identity. The time feeds 「최근 연결」.
5. **Stated limit**: with lookup off two PCs must use the same relay map; a PC on another relay map is reachable only by a direct address or with lookup on. The UI and docs say so.
6. The rest of ADR-0388 (iroh behind the transport seam, no iroh type outside the module, framing, no 0-RTT, the accept hook, close mapping, liveness, tie-break, the mail deadline) is unchanged.

## Rejected alternatives
- **Keep `presets::N0` when both helpers are default** — `N0` adds n0's pkarr publisher and resolver (iroh 1.4.1 `presets.rs` — read), so a default PC would publish its ID and IP to n0 without the user turning lookup on. Grounds: code.
- **Remove the lookup setting entirely, a user-run URL included** (PRD draft 2 O13) — rejected directly by the user: 「이것도 온오프」.
- **Lookup on by default** (today's behaviour) — the user chose no lookup by default (PRD §5, old O13); n0's lookup server sees this PC's ID and IP (ADR-0392 accepted cost). weak, rejected directly by the user (PRD §5).
- **Dial by ID alone and let a lookup find the peer's home relay** — `Endpoint::connect` dials only the relay and direct addresses it is given when no lookup service is set (iroh `endpoint.rs` `connect` docs, per TRD §2 — read there, not re-read here). Grounds: code.
- **Last direct addresses in memory only** (PRD O18 alternative) — lost on restart, and 「최근 연결」 is blank after a restart. weak (main default; to be raised to the user).
- **Last direct addresses inside the signed trusted list** — they are not trust data: a wrong address only fails a dial, and QUIC checks the key (ADR-0388). weak (implied by PRD O18; to be raised to the user).

## Rationale
- Code read: `iroh.rs` `builder` (N0 branch); iroh 1.4.1 `presets.rs` (`N0` = `Minimal` + n0 pkarr publisher and resolver).
- A relay forwards a packet only to a client connected to it (`iroh-relay` `server/clients.rs`, per TRD §2), hence the same-relay-map limit while lookup is off; that each endpoint keeps one home relay is unverified (TRD §2).
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- With lookup off, a network capture shows no pkarr or DNS lookup publish or query (PRD AC8); with it on, the published record carries no PC name.
- The daemon maps a method switched off to the adapter's `Disabled` even when its kept value is `Default` (the adapter treats `Default` as on); a test pins that mapping.
- Stored addresses mostly go stale when the other PC restarts with external direct off (random port); they mainly help PCs with external direct on.
- No iroh type leaves the adapter (ADR-0388); the daemon passes plain values.
