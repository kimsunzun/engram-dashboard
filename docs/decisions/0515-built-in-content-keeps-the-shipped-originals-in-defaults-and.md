# ADR-0515: Built-in content keeps the shipped originals in defaults and one editable copy in data built-in with a digest record

- Status: Accepted (2026-12-17, basis: user decision)
- Related: ADR-0368 (where the built-ins are found) · ADR-0134 (portable data folder) · docs/process/S25-preset-library/trd.md §2-4 hold 11 (closed by this ADR) · Amends ADR-0400 (read-only mount) · Amends ADR-0368 (The built-in folder)

## Context
Built-in presets, instructions and skills are editable (PRD SD35, the user's decision). Until now they were read in place from `<install root>\builtin` (ADR-0368) and were read-only. Editing needs a place for the user's edits, a pristine original for "Restore default", and an update rule that does not overwrite edits. TRD §2-4 hold 11 waited for the user on the layout. Research: docs/research/builtin-original-and-user-copy-layout-2026-12-07.md (conclusion 4) and docs/research/default-content-folder-naming-2026-12-08.md.

The user asked why the originals do not go under data (「궁금한건 data defaults 하지 않는이유는? 관행임?」), was shown the conventions and the update reason, and decided: 「그렇게해」.

## Decision
1. The shipped originals stay in the distribution's app-owned folder, renamed from `builtin` to `defaults` (`<install root>\defaults\`, outside `data\`). Only an app update writes it; it is not listed in the library.
2. The editable copy is created once in the Engram data folder as `<data>\built-in\` and registered as the reserved mount `built-in`. The library reads and writes only this copy.
3. A small record in the data folder keeps the digest of each file as last shipped. On update a file in the copy is replaced only while its current digest equals the recorded one (unedited); an edited file is kept.
4. "Restore default" copies the shipped original back over one file; "Restore deleted defaults" re-copies the shipped files missing from the copy.

## Rejected alternatives
- Originals under the data folder (`data\defaults`) — an update would have to write inside the user's folder, and restoring a backup of `data\` would bring back old originals; the only gain is one folder for everything (research: Blender portable, PortableApps.com keep originals outside the user folder); rejected by the user after the explanation.
- Orca-style `resources` layout (digest receipt only, originals re-fetched) — disliked by the user earlier; a portable offline app has no package to re-fetch from.
- Originals embedded in the exe — disliked by the user earlier.
- One folder with the original and the copy side by side — an update either overwrites edits or never delivers new originals (research conclusion 1).

## Rationale
Every surveyed product with "reset to default" keeps the original where the app owns it and the user's data where the user owns it, and shows one copy (research conclusion 1: VS Code, Windows Terminal, JetBrains, Blender, OBS, Sublime). For whole files, a copy plus a digest receipt is the norm (dpkg conffiles, Orca). In a portable app the shipped folder next to the exe already is the pristine original, replaced on every update, so no third copy is needed (research conclusion 4 — interpretation). The name `defaults` avoids telling it apart from the mount `built-in` only by a hyphen (naming research).

## Consequences / invariants
- Server work = TRD step 11a (6), unblocked by this ADR.
- `data_dir::find_builtin_dir` and the release zip move from `builtin` to `defaults` (ADR-0368 decision paths).
- The copy step, the digest record and the update rule live in the daemon; the library sees `built-in` as an ordinary editable mount.
