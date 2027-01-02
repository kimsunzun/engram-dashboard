# S105 — Small bugs of the reference graph and the small windows

Bugs found while S102 and S104 were built, ordered together by the user on 2027-01-02 (「4번펼치고 나머지 구현하고」, 「버그 시작하는건 맞는데」). No PRD or TRD: each has one right behaviour; the one decision is ADR-0611.

- Implemented 2027-01-02: T-407, T-406 (reference graph), T-401, T-394 (small windows, "Go to location"), T-395 (wrong arguments of page commands; the rest stays in the item), T-374 (the launch-blocked window after a repair).
- The launch-blocked window is titled like the presets window: ADR-0611, picture `blocked-window-after-repair.html`, research `docs/research/window-after-the-problem-is-solved-2027-01-02.md`.
- Waits for the user: what a preset that cannot be read shows in its row (T-367), picture `broken-preset-row.html`.
- Not in it: T-391 (the shared tooltip; handed to another session, user 2027-01-02).
- What QA saw: `S105-graph-and-window-bugs/test-result.html` in the repository `engram-dashboard-qa`. The Windows session was locked all the time; what that left open is in `docs/unverified-tests.md`.
- Small difference kept: with a search that matches nothing, an update that adds a node keeps the view instead of fitting the whole graph; clearing the search fits it.
- Branch: `v0.5.0/fix/graph-and-window-bugs`, cut from master 802a60e06 on 2027-01-02.
