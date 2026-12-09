# ADR-0455: Sign-in start has one Run value per install, keyed by an ID stored in the data folder

- Status: Accepted (2026-12-06, basis: user decisions 2026-12-05 in `docs/process/S55-tray-followups/README.md` · S55 PRD+TRD review, deep) · partly replaced by ADR-0457 (decisions 3 and 5)
- Related: S55 TRD `docs/process/S55-tray-followups/trd.md` §3 · ADR-0266 (OS code in `platform`) · ADR-0137 (dev and release bundle identifiers) · Amended by ADR-0457 (decisions 3 and 5)

## Context
`tauri-plugin-autostart` wrote one `HKCU\...\CurrentVersion\Run\<productName>` value (`engram-dashboard` for release, `engram-dashboard-dev` for dev). Two installs of the same build overwrote each other, both trays showed the check, and turning it off in one turned it off in both. The plugin's disable deleted only the `Run` value and left the `StartupApproved\Run` value. Deleting a portable folder left a dead entry. The user decided (2026-12-05): a value per install whose ID survives a folder move (「폴더 옮겨도 고유ID로 저장해서 똑같이 적용되게」), delete both values on disable, and remove our own dead entries (「문제만 없으면 됨. 찌꺼기는제거하는게 맞지.」), under the condition that we do not do what others avoid for risk (「뭔가 다른곳에서는 위험때문에 안한다고 하면 우리도 안하는 방향」).

## Decision
1. Value name `engram-dashboard::<id>` (12 lowercase hex, dev and release alike); data `"<exe>" --hidden`. The id and the exe path it was created at live in `<data>/shell/config/install.json`.
2. Enabled = our `Run` value exists and our `StartupApproved\Run` value is not "disabled". Enable writes the "enabled" bytes only if that key exists; disable deletes both values.
3. Reconcile, steps 1–2 inline in setup before the tray and any window: the same file (file identity, or path key off local disks) keeps the id; a missing exe on a local disk is a move (keep the id); a present different file, or a stored path on a network or unknown root, is a copy (new id, starts off); an absent local root counts as a move. If our entry is enabled and its data is not the current exe, rewrite it. Registry is written before the identity file. Old fixed names (`engram-dashboard`, `engram-dashboard-dev`) whose data is exactly this exe (quoted or unquoted) migrate to the new name with the same enabled state.
4. Cleanup, once on a worker after the tray is built: only exact `engram-dashboard::<12 hex>` names that are not ours, whose exe is on a local disk with its root present and is missing; each delete re-reads the value and re-checks the root and the exe under the named mutex and deletes only if nothing changed. Network paths, absent roots and unparsable data are skipped.
5. Every write to a sign-in value and each cleanup re-check + delete run under one per-user named mutex (global namespace, keyed by the user SID) shared by all installs; tray and invoke writers wait at most 2 s, then fail through the existing failure path.
6. Registry and mutex access live in `platform`; the naming and reconcile policy live in the shell behind `AutostartEntry`. When `platform` answers `Unsupported` (other OSes), the shell keeps the plugin path.

## Rejected alternatives
- Keep the plugin and give it a per-install `app_name` — its disable leaves `StartupApproved\Run` behind and it cannot list or clean other entries (code: auto-launch 0.5.0 `disable` deletes only the `Run` value).
- Derive the id from the data folder path (no file) — a folder move changes it; rejected directly by the user (the id must survive a move).
- Leave dead entries, as KeePassXC and SyncTrayzor do — rejected directly by the user.
- Run the reconcile on a worker behind a lock — review rounds 3–4 found main-thread waits (tray dispatch and invokes are synchronous) and a toggle overtaking the migration (review).
- Probe network paths for move/copy and cleanup — a probe can wait on the network inline or under the shared mutex (review); conservative per the user's condition.

## Rationale
S55 PRD+TRD review, deep (Claude lead, Claude lifecycle lens, Codex), five rounds on §3; survey of Electron `setLoginItemSettings` (deletes both values), auto-launch 0.5.0 (leaves StartupApproved), KeePassXC, SyncTrayzor, Greenshot, ShareX in the S55 README. No app was found doing per-install entries or cleanup, and no report of a risk.

## Consequences / invariants
- Only the shell's `sign_in` module names or deletes sign-in values; nothing else writes `Run` for this app on Windows.
- Cleanup never touches a name outside the exact pattern, our own entry, a network path or an absent root.
- Accepted limits (TRD hold H8): a local path linked to a network target can still wait inside a probe; a suspended holder of the mutex delays writers up to the 2 s bound.
