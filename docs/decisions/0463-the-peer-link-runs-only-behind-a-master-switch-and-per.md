# ADR-0463: The peer link runs only behind a master switch and per-method toggles, all off by default

- Status: Accepted (2026-12-07, basis: user decisions 2026-12-07 recorded in the S37 PC-link UI PRD §5 (old O2 master switch, methods and defaults, old O13 lookup toggle) + TRD draft 3.5 §7 D2 + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0506 (decision 4 accept window close) · partly replaced by ADR-0548 (decision 1 same network off by default) · partly replaced by ADR-0552 (decision 1 one switch means the endpoint runs) · partly replaced by ADR-0586 (decision 2 as the page shows it)
- Related: Amends ADR-0392 (decision 2 helper values and the helper-setting and nothing-runs consequences) · ADR-0464 (lookup by its toggle, endpoint config) · ADR-0465 (LAN name) · ADR-0466 (accept-new window) · ADR-0394 (gated network changes) · ADR-0398 · `crates/engram-dashboard-daemon/src/link/peer/trusted.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§3-1 · §3-2 · §4-1 · §7 D2 · D10 · D12 · M15 · M16 · U2b) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (§1 · R5 · R5e · R7 · O14 · O19) · `docs/process/S37-multi-daemon/prd.md` (D7 · R13) · Amended by ADR-0506 (decision 4 accept window close) · Amended by ADR-0548 (decision 1 same network off by default) · Amended by ADR-0552 (decision 1 one switch means the endpoint runs) · Amended by ADR-0586 (decision 2 as the page shows it)

## Context
ADR-0392 decision 2 sets the helper settings as `relay` / `address_lookup` = `default` | `none` | a URL, and its consequences say the setting must keep `default` | `none` | URL and that with no trusted PC registered nothing runs and nothing is contacted (S37 PRD D7, R13). In the code the endpoint starts as soon as one PC is listed and `mdns` defaults to on (`trusted.rs` `mdns_default` — read). A fresh PC therefore can neither announce itself nor receive a first connection attempt, so the first-pairing flow of the approved screen cannot happen (PRD draft 1 O2). The user was offered (a) a pairing mode while the tab is open, (b) mDNS only while unpaired, (c) keeping D7, and decided instead on a master switch with per-method toggles, all off by default (PRD §5, 2026-12-07; the wording of that decision is not quoted in the sources — unverified premise). For the lookup the user said 「이것도 온오프」 (PRD §1).

## Decision
1. **Master switch** `enabled` (「다른 PC와 연결」 / Connect with other PCs), default off, and **four method toggles** — `lan` (same network, replaces `mdns`), `relay_on`, `direct` (external direct), `lookup_on` — each default off. The endpoint runs ⇔ `enabled` ∧ at least one method on ∧ the identity is ready, whether or not a PC is listed. This replaces "with no trusted PC registered nothing runs" with "nothing runs until the user turns 「다른 PC와 연결」 and a method on" — ADR-0392 kept in spirit.
2. **Helper values**: `relay` / `address_lookup` = `default` | URL, plus the on/off flag of its role; the word `none` leaves. A method switched off keeps its value (relay URL, port and per-PC addresses, lookup URL — PRD O19). A stored `"none"` (dev files only) reads as `default` with its method off — one parse arm (TRD M16).
3. **Listen port** fixed (`port`, default 47120 release / 47121 dev) only while external direct is on; otherwise port 0 (TRD M15).
4. **Who toggles**: a human directly; an agent's `peer.setNetwork --enabled true` is a gated request like any network change (ADR-0394 decision 1). Turning off closes live links with the short flush, keeps the trusted list and this PC's ID, and closes the accept window; turning on dials every listed PC. Turning on, or editing any network setting while off, creates the identity key if missing (`ensure_identity`) and contacts nothing.
5. ADR-0392 decisions 1, 3, 4 and the rest of decision 2 (no Engram server; the user's own servers without a code change) are unchanged.

## Rejected alternatives
- **Keep S37 D7: the endpoint runs only while a trusted PC is listed** (PRD draft 1 O2 (c)) — the people list stays empty on a fresh install and the first pairing needs IDs typed on both sides before anything can be seen. weak, rejected directly by the user (PRD §5).
- **A pairing mode: the endpoint also runs while the PC connection tab is open** (PRD draft 1 O2 (a), the main's default then) — weak, rejected directly by the user (PRD §5).
- **Only mDNS while unpaired** (PRD draft 1 O2 (b)) — a PC still could not receive the first attempt, so the first pairing needs IDs typed on both sides. weak, rejected directly by the user (PRD §5).
- **Methods on by default** (today's `mdns` default true and n0 helpers by default) — the user chose all-off defaults (PRD §5). weak, rejected directly by the user (PRD §5).
- **Keep `none` as a helper value beside the flags** — off would have two spellings, and a toggle that keeps its value while off (PRD O19) needs the value apart from the flag. weak (main's reasoning; to be raised to the user).
- **An endpoint while the switch is on but every method is off** — no method means no relay, no announced LAN address, no fixed port and no lookup record, so nothing could reach it (TRD M15). weak (main default; convention not checked; to be raised to the user).

## Rationale
- User decisions 2026-12-07 (PRD §5): master switch, the methods and their all-off defaults, the lookup toggle (「이것도 온오프」).
- The first-pairing flow needs an endpoint before any PC is listed; the switch gives that without running anything the user did not turn on.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- ADR-0392's consequence lines now read: the helper-server setting keeps `default` | URL with an on/off flag per role, and swapping servers never needs a code change; nothing runs and nothing is contacted until the switch and a method are on (fresh install: no peer UDP socket, no relay or lookup contact — PRD AC5).
- Wire: `PeerStateNetwork` drops `mdns` and gains the flags; `PROTOCOL_VERSION` 10 → 11 (TRD D12); `peer.list` catalog 2 → 3.
- Every new network field gets its from → to line in the approval text (ADR-0394 decision 6), with a test per field.
- Dev users of this branch lose their links after the upgrade until they turn the switch and a method on (S37 never shipped).
