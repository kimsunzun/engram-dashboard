# S80 — remove unused code, merge duplicates

Production items that nothing calls any more, and blocks written twice, make every reader and every later change pay for them. This topic removes what is confirmed unused and merges true duplicates. Behaviour stays the same.

- In scope (user 2026-12-27 「안쓰는 코드 중복 정리하고 나눌거 나누고 너가 알아서 잘 한다는거잖아」): items with no caller, tests included or tests only; duplicates that say the same thing.
- Not in scope: anything reserved by an ADR or kept on purpose in a comment; protocol changes; the frontend module split (T-148).
- Comes before the split of the large files (S81), so that the moves stay pure.
- Canonical ADRs: ADR-0272 (which command carries which request id) · ADR-0409 decision 8 (the code of an unreadable trash record).
- Tracking: none.

## Documents

- No TRD: no behaviour changes.
