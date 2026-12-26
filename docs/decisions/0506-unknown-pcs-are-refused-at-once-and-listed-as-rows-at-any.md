# ADR-0506: Unknown PCs are refused at once and listed as rows at any time; the accept window and incoming cards are removed; Ignore lasts until the daemon restarts

- Status: Accepted (2026-12-13, basis: user decisions 2026-12-09 (S37 Q8, PRD O25 option B: 「B이면 되긴하는데」), 2026-12-10 (PRD O6, the window removed: 「A로하는데 이상한애가 있어서 내가 ok누를 수도 있지 않나? 너무 깊게 생각하는건가? 그냥 넣던지.」) and 2026-12-12 (PRD O7: 「ignore는 데몬이 다시 켤때까지 숨기면 되지 않을까」; PRD O11: 「구지 막을필요는 없지」) + S37 PC-link follow-ups TRD §7 D2 and M6 + research `docs/research/pc-link-followups-conventions-2026-12-10.md` §2) · partly replaced by ADR-0547 (decision 3 the held Add button)
- Related: Supersedes ADR-0466 · ADR-0388 (decision 4, the accept hook before any stream) · ADR-0390 (pairing by pasted IDs) · ADR-0394 (decision 1, `peer.remove` open to agents) · ADR-0310 · ADR-0346 (one log budget for refusals) · ADR-0507 (question class removed with the incoming card) · `crates/engram-dashboard-daemon/src/link/peer/gate.rs` · `docs/process/S37-multi-daemon/trd-pc-link-followups.md` (§2 · §3-1 · §4-4 · §7 D2 · D6 · M6 · Removal list) · `docs/process/S37-multi-daemon/prd-pc-link-followups.md` (R7 – R9a · AC5 · O6 · O7 · O11 · §6) · `docs/research/pc-link-followups-conventions-2026-12-10.md` (§2) · Amends ADR-0463 (decision 4 accept window close) · Amends ADR-0465 (decision 4 incoming card) · Amended by ADR-0547 (decision 3 the held Add button)

## Context
ADR-0466 accepted new PCs only inside a 5-minute accept window: inside it an unknown PC's attempt raised an incoming card (in-app popup and the PC connection tab), outside it the attempt was only recorded. On 2026-12-09 the user chose PRD O25 option (B) — attempts show only as rows under "PCs that tried to connect" with [Add] / [Ignore], no card, no popup, no approval-seam route (「B이면 되긴하는데」). With rows only, the window guarded nothing a row does, and on 2026-12-10 the user removed it (PRD O6, option A; quote in the status line). Syncthing, read in source, records an unknown device on every attempt, always, with no window, and shows it as a non-modal notice with Add / Ignore / Dismiss (research §2.1).

## Decision
1. **No accept-new window.** An unknown PC is refused at the gate at once, as before (ADR-0388 decision 4), and recorded as a row under "PCs that tried to connect" at any time — bounded by `MAX_KNOCKS` (32, least recently heard evicted first). Refusals are still logged through the one log budget (ADR-0310 D9, ADR-0346 d5); a refusal that adds or refreshes a row rings the change signal through the network ring limiter `NetRing` (`NET_RING_MIN` 2 s, one trailing ring), shared with the nearby list, not through the log budget.
2. **No incoming card.** A row raises no question: nothing in the in-app popup, ①, or the OS dialog. `peer.acceptNew` and the `acceptNew` / `incoming` request kinds are removed.
3. **[Add]** on a row opens the add dialog (full grouped ID shown, its own held [Add]); adding the PC drops its row.
4. **[Ignore]** (`peer.ignore --id <ID>`) removes the row and ignores that ID until the daemon restarts — memory only, no list of ignored PCs, at most `MAX_IGNORED` = 256 per run; the next one is refused with `CONFLICT` and nothing changes (no eviction). An ignored PC's attempt adds no row and rings nothing. `NOT_FOUND` when no row has that ID. Adding the PC later drops it from the set.
5. **`peer.ignore` is open to agents** — it only narrows, like `peer.remove` (ADR-0394 decision 1) — and each call logs its caller (agent id or "human").

## Rejected alternatives
- **Keep the accept-new window (ADR-0466)** — under rows only the window would only gate whether a row appears; the user removed it (PRD O6). Rejected directly by the user (quote in the status line).
- **Incoming cards and an in-app popup for unknown PCs (PRD O25 option A, ADR-0466 decisions 3 and 4)** — rejected directly by the user (S37 Q8, 2026-12-09).
- **A permanent ignore list with an "Ignored PCs" view and Unignore (Syncthing's Ignore, research §2.1)** — needs new persisted state and a view. Rejected directly by the user (PRD O7).
- **Dismiss: the row comes back on the next attempt (Syncthing's Dismiss)** — the other PC redials every 60 s at most (`BACKOFF_CAP`), so a dismissed row returns within a minute. Grounds: code. Also rejected directly by the user (PRD O7).
- **Evict the oldest ignored ID at capacity** — an evicted ID would come back before the restart that [Ignore] promises (TRD §4-4, M6). weak (main default).
- **`peer.ignore` for humans only** — an agent could not hide a knocking PC, but could not clear noise either. Rejected directly by the user (PRD O11).

## Rationale
- User decisions (quotes in the status line): rows only (Q8), the window removed (O6), Ignore until the daemon restarts (O7), `peer.ignore` open to agents (O11).
- Syncthing precedent read in source (research §2.1): unknown devices recorded on every attempt with no window; its Ignore is permanent and its Dismiss returns — ours sits between them, "until the daemon restarts", the same reach as "Deny & don't ask again" (PRD O20).
- ADR-0466's rejected alternative "a card for every unknown PC at any time" does not conflict with this decision: a row raises no question and asks nothing of the person; the person acts only through [Add], which opens the add dialog.
- The user's worry (PRD O6, §6: 「이상한애가 있어서 내가 ok누를 수도」) is met by what stays: a row does nothing by itself; [Add] opens the add dialog with the full grouped ID ("add it only if it is your PC", ADR-0465 decision 4) and its own held [Add].

## Consequences / invariants
- ADR-0463 decision 4: turning the switch off no longer "closes the accept window" — there is none; the rest of decision 4 stands.
- ADR-0465 decision 4: the full grouped ID is shown in the add dialog only — there is no incoming card.
- `PROTOCOL_VERSION` stays 11 (TRD D6): `PeerState.accept_new` was `#[serde(default)]`, request kinds are words, and `peer.acceptNew` / `peer.ignore` are bus commands under the peer catalog version (+1), not wire variants.
- Any LAN host that reaches this PC can put a row up at any time; a stranger rotating keys can churn the 32 rows; adding by pasted ID (ADR-0390) still works (PRD §6, accepted).
- Only a human or an agent call adds to the ignored set, never the network.
- The incoming-card machinery and the window are deleted end to end (TRD §7 removal list: `accept.rs`, the incoming and `acceptNew` branches of `approvals.rs`, `QuestionClass`, the frontend accept-new row and i18n keys).
