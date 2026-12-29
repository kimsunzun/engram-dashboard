# ADR-0581: A delete in the library always asks with its consequences, over paths fixed at the press; library.deletePlan answers them without deleting

- Status: Accepted (2026-12-29, basis: the user took the offer "F2 renames in place, Del asks first", quoted below; the rest its TRD, passed in review)
- Related: ADR-0322 and ADR-0409 (the trash, UD2: plain `yes` carries no digest) · ADR-0339 (what happens to references) · ADR-0419 (the commands) · ADR-0513 (hidden confirmations) · ADR-0525 (decision 3, drafts) · ADR-0568 (the keys) · `docs/process/S90-shell-refactor/trd-library-rename-delete.md`

## Context
The library list had no rename and no delete on the screen, though the daemon has both. The user wants the keys finished by convention 「단축키 싹 정리하고 최적화 쪽으로 넘어가면 될듯. 어차피 단축키는 관례가 있어서 그 방향으로 다 하고 관례 벗어나지 말고.」. A delete there touches real files, presets and agents that use them, and unsaved edits; the list's selection is shared with other windows and agents, and there is no trash view and no undo on the screen yet.

## Decision
1. **A delete always asks**, in one dialog that names what goes, what refers to it and which unsaved edits are lost. No "Do not ask me again" until the trash view exists; then the user decides.
2. **The paths and the root generation are fixed at the press.** Nothing reads the shared selection again before the act. A selected row the list does not show is not part of it.
3. **`library.deletePlan` is a read command of its own**: per item and as a whole it answers what a delete would do and changes nothing.
4. [Delete] sends no `yes`, so a referrer that came meanwhile is refused by the daemon and the dialog comes again; only [Move and remove references too] carries the digest.
5. A rename that changes or drops a file's extension asks first; a refused name keeps the field and selects nothing.

## Rejected alternatives
- **No question without referrers** (PRD R18, Windows Explorer) — both have a trash the person can open; here it is not on the screen yet. Grounds: code.
- **A `dry_run` flag of `library.delete`** — a command has one answer shape, and a lost flag would turn the question into a delete. Grounds: code.
- **Ask first, and a second dialog when the daemon refuses** — two questions in a row for one act. weak.
- **Delete the shared selection at the time of the act** — an agent or another window can change it while the question is open. Grounds: code.

## Rationale
- VS Code asks before it moves to the recycle bin and warns of unsaved changes (`fileActions.ts`, read 2026-12-29).

## Consequences / invariants
- The PRD's R18 and R50 are departed from where the TRD lists it; the PRD changes with the code.
- Drafts follow the answer through `followReply`, else a removed reference is written back by the next save of another preset.
