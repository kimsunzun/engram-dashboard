# ADR-0558: A window host says whether it can open windows, and settings opens as a tab where it cannot

- Status: Accepted (2026-12-27, basis: main session's judgment within the user's order of 2026-12-27, reviewed (one model family))
- Related: Amends ADR-0462 (decision 3 where no second window can open) · Amends ADR-0508 (decision 3 where no second window can open) · ADR-0447 (no UI = refused) · ADR-0551 · `docs/process/S75-mobile-client/trd-port.md` E1

## Context

Settings reuses an open settings slot and otherwise opens a window of its own. A phone has one window: in the spike a second webview covered the first, and closing it left a dead page.

## Decision

1. **`WindowHost` answers `can_open()`.** The PC says yes, the phone no.
2. **Where it says no, settings opens as a tab in main** when no settings slot exists. The reuse rule, the optional tab and the refusal without a UI stay as they are.
3. **Everything else that needs a new window is refused before the model changes:** `window.create`, moving a slot without a target window, docking a tab into a new window. The page hides those items.

## Rejected alternatives

- **Letting `open` fail** - settings would be out of reach, and the page would offer items that never work. Grounds: code.
- **Asking whether it is a phone** - shared code does not know the form factor (ADR-0551). Grounds: weak (principle).

## Rationale

- Settings is where a phone connects to its PC; without it the app is useless.

## Consequences / invariants

- **Invariant:** code that opens a window asks `can_open()` before it changes the layout model.
