# ADR-0563: A phone never holds an agent back while the PC's app views it

- Status: Accepted (2026-12-28, basis: main session's judgment under the user's word that open points are decided and listed; tried on the emulator beside the PC app)
- Related: Amends ADR-0562 (decision 4 for a phone) · ADR-0552 (a phone as a client) · ADR-0046 (full replay) · ADR-0177 (no silent drop) · `docs/process/S75-mobile-client/trd-phone-link.md` D16

## Context

ADR-0562 pauses a terminal agent while any viewer is behind, and left open whether a viewer that is slow but keeps reading needs a limit, "once phones attach". On the emulator a phone that slept held the PC's view until its link was cut, about 20 s; one on a slow line would hold it without a limit.

## Decision

1. **A phone holds an agent only while no PC app views that agent.** A phone that is the only viewer pauses it as any viewer does, so nothing it should see is skipped.
2. **Beside the PC's app** the phone's output waits in its queue up to one whole replay and a live share (4,096 + 1,024 frames, 2 MiB + 500,000 bytes). Then the daemon ends that one subscription, says so behind the last frame (`OutputLost`), and the phone's page asks for the replay once it has read that far.
3. **The phone's link and its other agents go on.** What the ring lost meanwhile is skipped on the phone; the PC loses nothing.

## Rejected alternatives

- **ADR-0562's own cut of a viewer that does not read** - about 20 s of a standing PC, and a slow phone that reads is never cut. Grounds: measured (sleeping phone), code (slow phone).
- **Closing the phone's link when its queue is full** - on a slow line the replay alone starts the next cut, the loop ADR-0562 removed for the PC. Grounds: code.
- **A phone never pauses an agent** - a phone alone would lose output without need. Grounds: weak (judgment).

## Rationale

- Beside the PC app a frozen phone let 4 MB finish on the PC in 8 s and caught up on the same link (emulator, 2026-12-28).

## Consequences / invariants

- **Invariant:** the PC app coming to or leaving an agent changes at once whether a waiting phone holds it; every count still ends in the drop of its permit (ADR-0562).
- `OutputLost` goes to phones only, whose version equals the daemon's (ADR-0552), so the protocol number stays.
- Not shown on a really slow line; below about 200 KB/s a full replay can outlast the page's 10 s watchdog (by reading). Data saving on a mobile line is stage 4.
