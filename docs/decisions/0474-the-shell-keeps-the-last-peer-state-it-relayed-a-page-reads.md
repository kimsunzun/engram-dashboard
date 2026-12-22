# ADR-0474: The shell keeps the last peer state it relayed; a page reads it after attaching its listener; the app never reads peer.list at boot

- Status: Accepted (2026-12-09, basis: S37 batched questions 2026-12-09, Q10 (main) — decision 1 unchanged; Proposed 2026-12-08 by main in the S37 U4c review)
- Related: ADR-0468 (the route that makes the daemon push at subscribe) · ADR-0389 (decision 3 — the first `peer.*` call makes this PC's ID) · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (U4, §4-6)

## Context
With ADR-0468 the shell subscribes to the daemon's peer state as soon as its UI is built, and the daemon pushes the current state at that moment. That push usually arrives before main's page has attached its event listener, so the in-app approval popup and the PC connection tab would show nothing until the next change. The U4c coder first made main read `peer.list` once after attaching; but any `peer.*` call makes this PC's identity on first use (ADR-0389 decision 3), so every user would get a peer key at first run without ever using the PC link.

## Decision
1. The shell keeps the last peer state it relayed to the webviews (`daemon_client/peer_cache.rs`), written on the connection driver's one serialized relay path right before it emits the same copy, and cleared when that connection ends.
2. A page reads that copy through a read-only Tauri command (`peer_state_cached`) only after its listeners are registered (`tauriTransport.ts`); a later push replaces it as usual.
3. A read never asks the daemon. The app makes no `peer.*` call at boot; the first one happens when the person opens the PC connection tab or acts on PC link.

## Rejected alternatives
- **Main reads `peer.list` once after attaching** (the U4c coder's first version) — creates this PC's identity at first run for every user (ADR-0389 decision 3 — code: the first `peer.*` call makes the key). Rejected on code grounds.
- **The daemon re-pushes when a page attaches** — the daemon knows connections, not pages; a per-page re-push needs a new wire message and the shell to report page attaches. Not measured — weak.

## Rationale
- No identity is created by merely starting the app (ADR-0389 decision 3 kept).
- No protocol change: the cache lives in the shell, which already relays every peer state.
- Ordering: the copy is written on the same relay path that emits it, so a read is never older than a state a page already saw (module head of `peer_cache.rs`); cross-family review of U4c (2026-12-08) checked the relay order and the per-connection clear.

## Consequences / invariants
- Code that adds a page-start read of peer state must use `peer_state_cached`, never a daemon `peer.*` call.
- `peer_cache.rs` must stay written only from the connection driver's relay path and cleared on that connection's end — a write from elsewhere could serve a state older than one a page saw, or a stale copy of an ended connection.
- A new window opened later reads the same copy, so it starts from the last relayed state without a daemon round trip.
