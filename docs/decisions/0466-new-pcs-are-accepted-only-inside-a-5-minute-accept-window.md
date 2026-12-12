# ADR-0466: New PCs are accepted only inside a 5-minute accept window; outside it unknown PCs are refused at once and recorded

- Status: **Superseded by ADR-0506** — the user chose rows only for unknown PCs (2026-12-09) and removed the accept window (2026-12-10); unknown PCs are listed at any time and raise no card. ~~Accepted (2026-12-07, basis: user decision 2026-12-07 recorded in the S37 PC-link UI PRD §5 (the accept-new window, 5 min) + TRD draft 3.5 §7 D5 and M4, M17, M23, M26 + PRD+TRD review passed (deep) 2026-12-07)~~
- Related: ADR-0388 (decision 4, the accept hook before any stream) · ADR-0390 (pairing by pasted IDs) · ADR-0394 (gated actions) · ADR-0463 (master switch) · ADR-0465 (names) · ADR-0468 (app-only question class) · `crates/engram-dashboard-daemon/src/link/peer/gate.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§3-1 · §4-3 · §4-6 · §7 D5 · M4 · M17 · M23 · M26 · Open) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R5a · R5c · R10 · O16 · O17 · O17a · O21 · O24 · O25)

## Context
In S37 an unknown PC is refused at the gate (`HANDSHAKE_REJECTED`) and recorded as a knock (`gate.rs`, at most `MAX_KNOCKS` = 32 — read); pairing works only by pasting each other's IDs (ADR-0390). The approved screen adds a short, visible way to accept a new PC. Precedents (from the user's brief, not re-checked): Android discoverable 120 s / max 300 s, Zigbee2MQTT `permit_join` 254 s, Matter 3–15 min, WPS about 2 min.

## Decision
1. **「새 PC 연결 허용」 opens a 5-minute window** held by the daemon (open, a generation per opening, opened-at, closes-at; memory only), shown with a countdown and [허용 중지]. It closes at 0:00, on [허용 중지], at once after the first pairing, and when the switch goes off. It no longer depends on the PC connection tab being open (PRD O16).
2. **Outside the window** an unknown PC is refused at once and only recorded under "PCs that tried to connect" (no card). Trusted PCs pass any time.
3. **Inside the window** the attempt is still refused at the connection (the gate runs before any stream); it raises an incoming card, and [추가] adds the PC so this PC dials it back (PRD O17).
4. **Incoming cards are app only** (in-app popup and ①), never the OS dialog (PRD O17a; the `AppOnly` question class, ADR-0468).
5. **Who opens it**: `peer.acceptNew --open true` is gated (an agent's open is a request); closing is open to agents. While the endpoint is not up it answers `CONFLICT` and 「새 PC 연결 허용」 is disabled with the turn-on hint — no countdown runs on a link nobody can reach.
6. **Card admission** (current default, held under PRD O25): cards are derived in `Approvals::sync_state` from the knocks and the window, at most 3 at once, admitted cards stable, the name frozen at admission, all withdrawn on every close; an approve is checked and reserved under the window lock against the same generation and `now < closes_at`; [무시] ignores that ID for the rest of that window only.

## Rejected alternatives
- **No window — pairing only by pasting IDs on both sides** (S37 today, ADR-0390) — the approved screen's first pairing (B sees A's attempt and adds it) cannot happen. weak, rejected directly by the user (PRD §5, the accept-new window decided 2026-12-07).
- **A card for every unknown PC at any time** — any LAN host could raise questions at any time; the window bounds that to an attended period. weak (implied by PRD §1; to be raised to the user).
- **A shorter window, about 2 minutes (WPS, Android's default)** — the user decided 5 minutes, within the precedents' range (PRD §5). weak, rejected directly by the user (PRD §5).
- **The window closes when the PC connection tab closes** (draft 2) — the tab was then the only place for incoming cards; the in-app popup now is one (PRD O16). weak (main default; to be raised to the user).
- **Holding the incoming connection until the user answers** — the accept gate runs before any stream (ADR-0388 decision 4), so a held connection would need a new hold queue (PRD O17). Grounds: code.
- **Incoming cards on the OS dialog** — the OS dialog always has three answers and an incoming card two; a third ("ignore until restart") would be new behaviour (PRD O17a). weak (main default; to be raised to the user).

## Rationale
- User decision 2026-12-07 (PRD §5): the accept-new window, 5 minutes. Precedents above (not re-checked).
- Refusal at the gate stays as in S37, so the window adds a way to accept without loosening what is accepted outside it.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- Open, not decided here (held for the user): PRD O25 — the incoming-card machinery as a class, option (A) cards + in-app popup (current default) or (B) rows only under "PCs that tried to connect" with [추가] / [무시], no popup and no approval-seam route; its held sub-items (an endpoint teardown while the window is open; a knock while the app is absent; the same ID refilling a freed card while its approval is in flight). PRD O21 — "not paired" is retried every 10 min today (`NOT_PAIRED_RETRY`), so an attempt may miss a 5-minute window; default: the 2 → 60 s redial. PRD O24 — the copy 「연결 요청됨 · 상대 수락 대기」 is not true in every case.
- Lock order when an incoming card is approved: `Approvals` → window → store → knocks; the gate never takes the window lock and reads the window from an atomic snapshot.
- A LAN host rotating keys can fill the 3 cards; pasting the ID in the add dialog still works (accepted).
