# S98 — a start whose working folder is not there

An agent whose working folder was deleted started in the user's home folder without a word: `portable-pty` takes the home folder when the given one is not a folder. Commands meant for the project then ran there. A start is now refused with the folder's path (user 2026-12-29 「작업폴더가 없으면 시작하지 않는게 맞지 않음?」). In the same change a start asked for by another agent keeps the reason it was refused for, which until now only a start from the screen did.

- Branch: `v0.5.0/fix/missing-working-folder`, cut from master ae67f7695 on 2026-12-29.
- Tracking: T-374 (1) and (2). No PRD or TRD: the behaviour is the user's, ADR-0583 holds the rules.
