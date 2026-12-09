# ADR-0457: Sign-in reconcile adopts the value that launches this exe when no identity is usable, and its mutex is session-local

- Status: Accepted (2026-12-06, basis: S55 U1 code review, deep — Claude lead, Claude registry lens, Codex)
- Related: Amends ADR-0455 (decisions 3 and 5) · S55 TRD `docs/process/S55-tray-followups/trd.md` §3 and holds H8–H9

## Context
The U1 code review found that losing `install.json` (data folder deleted, another install's data copied over, a corrupt file) minted a new id and left the old `engram-dashboard::<id>` value that launches this exe enabled, unreachable from the app (all three reviewers). It also found that a predictable `Global\` mutex name can be reserved by another local user, that deleting `Run` before `StartupApproved\Run` loses the retry for the record, and that waiting 2 s per write could delay start by about 6 s.

## Decision
1. When no usable identity exists (no file, an unusable file, or a copy), before minting a new id the reconcile looks for `engram-dashboard::<12 hex>` values whose exe is this exe (file identity when both paths are on present local disks, otherwise the platform path key) and adopts one (an enabled one first, then the lowest name). The other values of this exe are deleted under the mutex after a re-read shows them unchanged. Amends ADR-0455 decision 3.
2. The named mutex is session-local (`Local\<name>-<user SID>`); access denied counts as busy. Amends ADR-0455 decision 5 ("global namespace").
3. Every delete removes the `StartupApproved\Run` record first, then the `Run` value.
4. Steps 1–2 share one 2 s budget for all mutex waits; when it runs out the remaining registry steps are skipped for this start and retried at the next start.
5. Legacy migration re-reads the old value and its record under the mutex and writes our record before our `Run` value; old-name matching uses the platform path comparison, not lower-cased strings. Values keep their registry type and a re-check compares type and data.

## Rejected alternatives
- Keep `Global\` — another local user can pre-create the name and block every write (review).
- Leave the orphan as an accepted limit — the tray shows off while sign-in still starts the app, the exact symptom S55 item 1 removes (review, three reviewers).
- Delete `Run` first — a failing record delete then has no retry, since cleanup enumerates `Run` only (review).

## Rationale
S55 U1 code review rounds 1–2. Round 2 found further environment cases of the same class (hard-linked exes, two sessions of one user, a failing `Run` delete after the record delete turning a Task-Manager-disabled value on, adoption stored before duplicate deletes); per the review's same-class rule they are held for the user as TRD hold H8, with this decision as the default.

## Consequences / invariants
- Adoption and duplicate deletes only touch values whose exe is this exe; they never adopt a value of another exe by path string alone when identities can be read.
- Two sessions of the same user are not serialized against each other (accepted with H8).
- A Task-Manager-disabled value whose `Run` delete fails after its record delete reads as enabled (accepted with H8).
