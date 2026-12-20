# ADR-0520: The built-in mount works like any user mount for edit, new, rename, move and delete, with its own trash

- Status: Accepted (2026-12-17, basis: user decision 「일단 A 디폴트? 편집은 어차피 되돌리기 있으니깐 기존 로직하고 동일하게 가면 될듯.」) · partly replaced by ADR-0532 (The well-known paths)
- Related: Amends ADR-0400 (decision 20 refused names and no trash) · ADR-0515 (originals in `defaults`, editable copy in `<data>\built-in`, digest record) · ADR-0361 (`builtin-unavailable`) · PRD R43 · SD35 · TRD `docs/process/S25-preset-library/trd.md` §5-4 step 11a (6) · Amended by ADR-0532 (The well-known paths)

## Context
PRD R43 · SD35 made the built-in editable, with edit · move · rename · delete · new working in it "like in any folder". ADR-0515 settled the layout (shipped originals in `defaults`, one editable copy registered as the mount `built-in`). While building step 11a (6) the coder stopped: today the built-in is a closed view of three ids (`AssetRef::BuiltIn`, `builtin.rs`), not scanned into `Catalog`; `AssetRef::parse` refuses any other name under it and the mount has no `.trash` (ADR-0400 decision 20). Full folder parity touches about 20 sites in 9 files (Catalog scan, path parsing, trash, mount listing and virtual rows, reference graph, ops). The user was shown two options: A — the built-in works exactly like a user mount; B — keep the closed view and allow content edits only (no structural operations, which conflicts with R43). The user chose A, citing that edits can be restored anyway.

## Decision
1. The mount `built-in` (the editable copy, ADR-0515 decision 2) is scanned into `Catalog` and treated like any user mount: editing content, creating, renaming, moving and deleting files and folders inside it use the same commands and rules as user mounts.
2. `AssetRef::parse` no longer maps `built-in/…` to a closed set of ids; any path under `built-in` is an ordinary library path. The well-known paths (`built-in/default`, `built-in/priming`, `built-in/settings/default`) are only the names other features look up.
3. Delete moves items into the mount's own `.trash`, the same as user mounts (reverses "has no `.trash`"). Restore from the trash works as for any mount; "Restore deleted defaults" (ADR-0515 decision 4) re-copies shipped files missing from the copy.
4. The mount itself stays reserved: it cannot be removed, renamed or relocated (R43 "never removed as a mount"; rename and relocate kept refused by main, since other features find it by name).
5. Main decision: a shipped file the user deleted is recorded with the digest record, so an app update does not re-create it; only "Restore deleted defaults" brings it back.
6. When a well-known path is missing (deleted, renamed or moved), the features that look it up behave as for an unusable built-in: no preset is attached to new agents by that default, and priming is skipped with the `builtin-unavailable` notice (ADR-0361).

## Rejected alternatives
- B — keep the closed three-id view and allow content edits only — conflicts with PRD R43 (edit · move · rename · delete · new like any folder) and needs a PRD change; cheaper in code, but the user rejected it directly in favour of matching existing mount logic.
- Forbid deleting built-in files (vibe-kanban `CannotDeleteBuiltInConfig`, JetBrains bundled code style schemes) — weak (narrative); rejected directly by the user: a deleted default can be brought back with "Restore deleted defaults", so blocking delete adds a special case without protecting anything that cannot be restored.
- Re-create deleted shipped files on update (Orca's `missing` state means install) — weak (narrative); an update would undo the user's delete. Main decision, following the research's tombstone note.

## Rationale
Orca's bundled skills are the matching precedent: shipped files are installed into user space, can be edited and deleted, and an update leaves modified files alone (docs/research/editable-builtin-and-default-preset-setting-2026-12-07.md, Orca source re-check). Debian conffiles give the same update rule. Using the same code path as user mounts removes the special-case view instead of adding edit-only branches to it, and every destructive action stays recoverable through the trash, "Restore default" and "Restore deleted defaults".

## Consequences / invariants
- Step 11a (6) scope = about 20 sites in 9 files; it must not be briefed as a small change. The TRD step needs revising to this scope before coding.
- The built-in writable flag (step 11a (8), `MountStatusRow.writable`) becomes `true` for `built-in`; the screen derives capabilities from it.
- Mount-level commands (remove, rename, relocate) keep refusing `built-in`.
- Two spellings must not diverge: the shipped folder is `defaults`, the mount is `built-in` (ADR-0515).
