# ADR-0492: Library file reads and OS open stay inside the mount

- Status: Accepted (2026-12-10, basis: TRD review passed at `53398e92` (full, 6 rounds; containment and the OS-call recheck from review rounds 1 to 5); the open allowlist waits on hold 22) · partly replaced by ADR-0494 (decisions 2 3 5 and 6 as landed)
- Related: TRD `docs/process/S25-preset-library/trd.md` 11a (2) · 1-9 「Local OS requests」 · 2-4 hold 22 · PRD R15 · SD16 · SD31 · ADR-0365 (links inside the library) · ADR-0270 (shell does not depend on agent or asset-library) · ADR-0325 (file identity) · Amended by ADR-0494 (decisions 2 3 5 and 6 as landed)

## Context
The library screen shows file bodies and a skill's Files list, and lets the user open a file in the OS (PRD SD31: a double-click opens externally) or reveal it. The webview is trusted code but shows untrusted file content, and the webview's opener permission today covers only `opener:allow-open-url` for two usage pages. An unrestricted `os_open_path` would be a widened opener in effect. A path-key comparison checks spelling, not where a junction leads (review rounds 1 and 2). The detail body also needs a daemon-side read (11a (2)), since `library.read` today answers the row, the absolute path, references, an excerpt and settings fields but not the file text.

**Status note.** The containment rules below are Accepted. The **open allowlist** (the last decision item) rests on §2-4 hold 22 and is **Proposed** until the user answers; the ADR status line is Accepted for the rest.

## Decision
1. **Mount-relative identities only.** The webview passes a daemon-resolved identity (mount name plus the path inside the mount, as `library.read`, `library.list` and the skill member listing reported it), never a raw absolute path. Listing, preview, open and reveal use the same identity and the same check.
2. **The daemon resolves under the store's link policy** (`store.rs`: only a mount's folder itself may be a link, nothing below it is followed, `LibraryStore::first_link`; names under the `admits` rule) and checks that the canonical final path lies under the canonical mount folder. A target outside the skill folder is refused. From the same resolution it answers the mount root, the original mount-relative path and the canonical target (the canonical path alone loses the component chain a no-follow check walks), or a refusal with code and args. The shell opens or reveals only what the daemon answered.
3. **The shell re-checks immediately before the OS call.** It walks the original mount-relative path from the answered mount root (no link below the mount folder), checks that the canonical result lies under the canonical mount root, and requires that recomputed target to **equal the daemon's canonical target** (a mount root that is itself a link may have changed between the two checks). Otherwise it refuses; only then does it hand the result to the OS. This is one shared function in `engram-dashboard-base` (`base::file`, name at implementation), written with std `symlink_metadata` like the store's link rule. Any OS-specific identity check stays in `engram-dashboard-platform` (`file_identity`). The shell does not depend on the agent or asset-library crates (ADR-0270).
4. **The race left is accepted.** Between that check and the OS open, changing what the path resolves to needs local write access to the mount folder, which is already control of the files the user would open.
5. **Read contract** (11a (2)): `library.read` gains, when asked, the text up to 64 KB with a truncated flag and a text or non-text verdict (non-text = not valid UTF-8 or holding NUL; the answer then carries only the size). A parse-failure line is paired with the bytes returned and a line past the cut is answered as "past the cut", never marked on a wrong line. A skill or hook folder row reads as its target file (`SKILL.md`, `hooks.json`).
6. **Paged skill listing.** A new read (`library.skillFiles {folder, cursor?}`, name placeholder) lists every file of a skill folder (name, mount-relative path, size, whether it is a catalog item), because `library.read` needs a catalog hit and the catalog drops unrecognised file types. Pages follow the store's traversal order (no path order is promised; the cursor records the walk position and the screen sorts the rows it has). A page cap, a continuation cursor, an explicit `partial` flag, and a per-request **traversal budget** (entries visited): when the budget ends before the page fills, the reply returns what it has, possibly no rows, with `partial` and a cursor that resumes where the walk stopped. A link below the mount is skipped from the listing and refused as a target.
7. **No disk I/O under the library lock**: the catalog lock is held only to resolve the item, its mount and the mount's state; every file read happens after release (the §1-4 rule).
8. Links inside a rendered body never reach `local_os`; the markdown renderer's link handler does not call it. The webview's opener permission is not widened.
9. **(Proposed — hold 22) Open allowlist.** External open is limited to text (`.txt` `.md` `.markdown`), YAML (`.yaml` `.yml`), JSON (`.json`), TOML (`.toml`), images (`.png` `.jpg` `.jpeg` `.gif` `.webp` `.bmp`) and PDF (`.pdf`); the list lives in `local_os.rs`. Every other type is revealed in its folder instead, and the shell says so. Default awaiting the user's answer; items 1 to 8 do not depend on it.

## Rejected alternatives
- **Webview passes a raw absolute path, or the opener permission is widened** — the webview shows untrusted content (rendered bodies, a skill's Files list), so an unrestricted open is a widened opener in effect. Grounds: `review` (rounds 1 and 2) and `code` (`capabilities/usage-links.json` grants only `opener:allow-open-url`).
- **A path-key comparison as the containment check** — it checks spelling, not where a junction leads. Grounds: `review` (round 2).
- **Trust the daemon's answer alone, no shell re-check** — the shell must not open something the daemon resolved earlier if the mount root or a component changed in between. Grounds: `review` (rounds 3 and 4).
- **Answer only the canonical path** — it loses the component chain a no-follow check walks. Grounds: `review` (round 4).
- **Recheck without comparing to the daemon's canonical target** — a mount root that is itself a link may have changed between the two checks. Grounds: `review` (round 5).
- **Close the remaining race fully (an OS-level handle-based open)** — not done; the residual needs local write access to the mount folder, which already means control of the files. Grounds: `review` (argument by access level, no measurement), so it is weak; it is accepted risk, not shown to the user as an option.
- **Page the skill listing in path order** — the store walk does not sort siblings, so no order can be promised; traversal order plus a cursor and a budget is stable for one cursor. Grounds: `code` (store walk, review rounds 2 to 4).
- **Open any file type externally (SD31 read literally)** — an executable or script in a skill folder would run. Grounds: weak (the TRD gives the risk, no measurement). This is hold 22; the user has not yet rejected it directly.
- **Hold the catalog lock across file reads** — violates the §1-4 rule of no disk I/O under the library lock. Grounds: `code`.

## Rationale
- Only an identity the daemon resolved under the same link policy as the store can be trusted to name a file inside a mount; the webview supplies a name, never authority.
- The two checks (daemon, then shell with target equality) cut the window to a point only a local writer could use, who already controls the files.
- Bounded pages with a traversal budget keep a huge or hostile skill folder from stalling the daemon or flooding the screen; the 64 KB cap and "Open in editor" bound the preview.
- Review: TRD review passed 2026-12-10, full, lead Claude plus cross-family codex, 6 rounds.

## Consequences / invariants
- Hold 22 is open; if the user wants a different list, only item 9 changes, via amendment.
- The shared containment function lives in `engram-dashboard-base`; the store and the shell must both use it, not their own copies.
- The new read and the `library.read` widening change the agent declarations (catalog 9 to 10); `engram help` lines and bindings are regenerated.
- A test must cover a link below the mount, a link as the mount root changed between the checks, a target outside the skill folder, and a budget that ends before a page fills.
