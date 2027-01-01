# ADR-0608: Every time on the screen is worded by one shared function, after the types of Chrome's TimeFormat

- Status: Accepted (2027-01-01, basis: user 2027-01-01 「함수화 시키고 타입에 따라 온오프 공용화 하고」, 「구글애들거로 벤치마킹으로 하면될듯. 방금은 하지말고 말한대로 시간 명확하게 표시하는게 좋고.」, 「타이머를 가진 UUserWidget 이 적절해.」)
- Related: ADR-0373 (words in the UI language) · ADR-0258, ADR-0259 (the reset time of the usage slot) · `docs/conventions/ui-rules.md` R64 · `docs/conventions/ui-conventions.md` C87

## Context
"3 minutes ago" was made in two places with different words: the PC connection page counted seconds, the usage slot said "just now" for a minute. Four files worded times, and three timers redrew them.

## Decision
1. **One function words a time**, by type: elapsed ("3 minutes ago"), remaining ("in 2 h 10 min"), duration ("12s"), clock ("14:30", with the date when it is not today). Options: short or long, one unit or two.
2. **One component shows it and redraws itself** as often as its smallest unit changes. A screen gives the type and the time.
3. **A time is said exactly.** Under a minute it is counted in seconds, from 0; there is no "now", "just now" or "yesterday".
4. **It lives in the frontend only**: the function in `src/lib/`, the component and its timer in `src/components/ui/`, the words in `src/i18n/`. The daemon sends numbers.

## Rejected alternatives
- **"Just now" under a minute** (VS Code under 30 s; our usage slot) — rejected directly by the user.
- **Shared with the daemon** — it words no time for a person, the words are in two languages in the frontend, and a count by the second would be a message a second.

## Rationale
- Chromium `ui/base/l10n/time_format.h`: `FORMAT_ELAPSED`, `FORMAT_REMAINING`, `FORMAT_DURATION`, `LENGTH_SHORT` / `LENGTH_LONG`, one value or two; under a minute it gives seconds. GitHub's `relative-time-element` is one component with the same split. Read in source 2027-01-01.
- The clock is ours: Chromium's class has none.

## Consequences / invariants
- No other file words a time or runs a timer for one. Words inside a longer text or an attribute are made with the same function, and the part that holds them is drawn by the shared clock no later than they change.
- What the usage slot and the chat's wait show stays, but for "just now".
