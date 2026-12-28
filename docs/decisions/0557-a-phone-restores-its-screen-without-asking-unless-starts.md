# ADR-0557: A phone restores its screen without asking unless starts fail in a row

- Status: Accepted (2026-12-27, basis: main session's judgment within the user's order of 2026-12-27, reviewed (one model family)) · partly replaced by ADR-0561 (decision 3 from two unsettled starts in a row)
- Related: ADR-0551 · `docs/process/S75-mobile-client/trd-port.md` E2 and E3 · `docs/research/mobile-port-and-link-conventions-2026-12-27.md` question 8 · Amended by ADR-0561 (decision 3 from two unsettled starts in a row)

## Context

The PC app asks "Restore previous session?" after a run that did not end normally, so that a state that breaks the start does not come back for ever. Android ends apps without telling them as a matter of course: every such end would raise the question.

## Decision

1. **On a phone the saved screen is restored without asking**, whatever its clean-exit mark says.
2. **A count of starts that did not settle guards against a loop.** It is read at boot, then raised at once. A start settles when main has shown its tabs for 10 s with no restore question open, or when the app is suspended while they are shown. Tabs that could not be loaded and the error page never settle.
3. From two unsettled starts in a row on, the PC's rule applies: empty screen, copy aside, question.
4. When the app is suspended, the screen state and the preset drafts are written at once, without closing the session.
5. The PC keeps its rule.

## Rejected alternatives

- **Using the clean-exit mark** - only the final write sets it, and a phone has none. Grounds: code.
- **Never asking** - a state that kills the app would come back at every start. Grounds: code.
- **Settling on the first paint** - a failed screen paints too, and a kill right after the paint would count as good. Grounds: code.

## Rationale

- Android: the system may end the app and the user expects the same screen (Save UI states). Firefox counts crashes since the last clean start and shows its restore page only on repeated ones (`SessionStore.sys.mjs`, `recentCrashes`, `#needsRestorePage`).
- Two starts and 10 s are unverified values.

## Consequences / invariants

- The page reports three things to the shell: tabs shown, tabs not loaded, error page. A new way to fail at start has to report as well.
