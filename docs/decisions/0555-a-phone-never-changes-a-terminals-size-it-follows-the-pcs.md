# ADR-0555: A phone never changes a terminal's size, it follows the PC's and scrolls sideways

- Status: Proposed (2026-12-27, basis: main session's default, the user decides in the report; the user said on 2026-12-24 that the terminal only has to work) · partly replaced by ADR-0567 (decision 2, the phone draws a replay at the listed size only)
- Related: ADR-0552 · ADR-0046 (full replay) · ADR-0056 (hidden slots) · ADR-0179 · `docs/process/S75-mobile-client/trd-phone-link.md` D9 · Amended by ADR-0567 (decision 2, the phone draws a replay at the listed size only)

## Context

A terminal has one size, and the last viewer that sends a size wins. A phone 45 columns wide would reflow the PC's terminal whenever it looks at it.

## Decision

1. **The daemon ignores a phone's terminal size.** The phone draws the terminal at the size it has and scrolls sideways.
2. After a resize that changed the size the daemon sends the agent list again to phone connections; the phone's terminal takes the size, clears and asks for the full replay, because the program repainted before the size arrived.
3. An agent only ever opened from a phone stays at its launch size.

## Rejected alternatives

- **The smallest visible viewer** (what the research recommended, after T3 Code and tmux `smallest`) - the PC's screen gets narrow while a phone looks, and stays narrow while a phone sleeps with the link open; it needs a new release message. Grounds: code · weak on taste, so the user decides.
- **The last active viewer** (tmux's default) - the PC does not send its size again, so it stays narrow after the phone left; the complaint found for Paseo. Grounds: code.
- **The size inside the output stream** - a change of the stream for one kind of viewer. Grounds: weak.

## Rationale

- User 2026-12-24: 「터미널은 되게만하고 json에 힘주면 되긴함」. Herdr's phone app does not resize either (`docs/research/mobile-port-and-link-conventions-2026-12-27.md` question 14).

## Consequences / invariants

- "Fit to phone" can be added in stage 4 as the phone's own switch without undoing this.
