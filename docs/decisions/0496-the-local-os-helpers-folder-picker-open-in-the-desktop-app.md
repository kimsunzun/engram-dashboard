# ADR-0496: The local OS helpers (folder picker, open in the desktop app, reveal in Explorer) are screen-only, with no bus or LLM verb

- Status: Accepted (2026-12-11, basis: TRD S25 §1-7, which lists the local OS helpers as "screen only · not commands", reviewed and passed; recorded by the main session while building step 12a item 4)
- Related: ADR-0307 (LLM command rules and the recorded-exception list) · ADR-0492 (library reads and OS open stay inside the mount) · ADR-0494 (detail reads as landed)

## Context
CLAUDE.md asks that every feature be controllable by an LLM, and that a feature deliberately not opened to the LLM be recorded as an ADR and added to the exception list in `docs/reference/llm-command-conventions.md`. Step 12a item 4 adds three shell invokes for the webview: `os_pick_folder` (the OS folder picker), `os_open_path` (open a library file in its desktop app, only for an allowlist of types) and `os_reveal` (select the file in Explorer). The TRD gives them no bus surface, and the exception list did not name them.

## Decision
1. `os_pick_folder`, `os_open_path` and `os_reveal` are webview invokes only: no bus command, no CLI or MCP verb.
2. The LLM reaches the same outcomes through arguments it already has: it passes folder paths directly (for example `agent.new` / `agent.spawn` with a working folder, mount add with a path), and reads file content through the daemon's library reads (`library.read`, `library.skillMember`).
3. The exception list in `docs/reference/llm-command-conventions.md` names these three helpers.

## Rejected alternatives
- A bus verb that opens or reveals a library file on the user's desktop — an agent could launch desktop applications on the person's screen from file content it was given; the TRD review treated an unrestricted open as a widened opener in effect and kept open human-initiated (review: TRD S25 §1-9 trust boundary, review rounds 1–2).
- A bus verb for the folder picker — an agent cannot answer a native dialog, and every command that takes a folder already accepts the path as an argument (code: the existing folder arguments of the agent and library commands).

## Rationale
The person double-clicks a file or presses Browse; the agent never needs a native dialog or a desktop application to do its work, and the daemon reads already give it the same file content. Keeping open and reveal human-initiated keeps the trust boundary of ADR-0492 meaningful.

## Consequences / invariants
- `src-tauri/src/commands/local_os.rs` stays invoke-only; adding a bus or CLI path to it needs a new ADR that supersedes this one.
- The exception list entry must stay in step with this ADR.
