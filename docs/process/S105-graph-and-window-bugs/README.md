# S105 — Small bugs of the reference graph and the small windows

Five bugs found while S102 and S104 were built, ordered together by the user on 2027-01-02 (「4번펼치고 나머지 구현하고」). No PRD or TRD: each has one right behaviour.

- T-407: all lines of the reference graph vanish after quick successive updates. How to reproduce it: the numbers in the item; user 「수정 해야됨」.
- T-406: a view left by a search counts as fitted, so the next update with other nodes or edges loses the place.
- T-401: (1) a small window opened by an agent stays dimmed after a page reload; (2) a hovered + or tab × in an unfocused window is hard to see.
- T-394: "Go to location" can move the selection in a window that was not the chosen one.
- T-395: `referenceGraph.show` with a wrong `mode` answers INTERNAL instead of INVALID_ARGUMENT.

Not in it: T-374 (the launch-blocked window after a repair; waits for the user), T-391 (the shared tooltip; handed to another session, user 2027-01-02).

- Branch: `v0.5.0/fix/graph-and-window-bugs`, cut from master 802a60e06 on 2027-01-02.
