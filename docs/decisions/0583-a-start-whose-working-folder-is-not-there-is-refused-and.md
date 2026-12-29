# ADR-0583: A start whose working folder is not there is refused, and every refused start keeps its reason

- Status: Accepted (2026-12-29, basis: user in conversation 2026-12-29 「작업폴더가 없으면 시작하지 않는게 맞지 않음?」, and yes to showing the reason of a refused start in the same change; the mechanism is Claude's)
- Related: ADR-0353 (the check and the start use one folder) · ADR-0386 (the folder stat of `agent.setWorkspace`) · ADR-0387 (what blocks a launch) · tracking T-374 · Amends ADR-0348 (a missing cwd as a failure after the add) · Amends ADR-0582 (decision 2 a launch from the bus keeps no refusal rows)

## Context
An agent whose working folder was deleted or renamed started in the user's home folder, without an error: `portable-pty` replaces a folder that is not there with `USERPROFILE`. This held for every agent on a terminal: programs, claude and codex. What the person or the agent then did "in the project" happened in the home folder, and claude, which keeps its conversations per folder, did not find the earlier one. Chat agents were refused by the operating system, with its own words. And a start asked for by another agent showed ⊘ with "Try again" only, because the rows only the launch finds were kept for starts from the screen alone.

## Decision
1. **A start whose working folder is missing or is not a folder is refused before anything starts,** for every kind of agent, program included, new or resumed, from the screen, the bus and the daemon. The refusal is a launch block with one row that names the path. The app does not create the folder: a renamed folder or a drive that is not plugged in would get an empty twin.
2. **The row is one only the launch finds** (ADR-0582 decision 2): it is recorded, and its mark stays until a start succeeds.
3. **A folder that does not answer in time is not "missing"** and is not refused by this rule.
4. **The terminal link refuses a folder that is not there as well,** so no path into it, and no folder that goes between the check and the start, reaches `portable-pty`'s fallback.
5. **Every refused start keeps its launch-only rows** (`last_refusal`), whoever asked for it. The last refusal wins.
6. A create with a folder that is not there is refused before the agent is registered, like every other launch block (ADR-0348 decision 2).

## Rejected alternatives
- **Only the check in the terminal link** — the person would get an operating-system style text instead of the row with the path, and the create would leave an agent behind. Grounds: code.
- **Start in the home folder and say so** — the commands still run in the wrong place. Rejected directly by the user.
- **Create the folder** — see decision 1. Not offered by VS Code or Windows Terminal either. Grounds: code of both.
- **Let the roster summary look at every agent's working folder,** so the mark comes and goes without a start — one more disk question per agent on every read of the summary, network shares included. weak

## Rationale
- VS Code refuses: `Starting directory (cwd) "{0}" does not exist` ([terminalProcess.ts:263-276](https://github.com/microsoft/vscode/blob/5a56265bc564145b0f4ca5a774abff090fe89144/src/vs/platform/terminal/node/terminalProcess.ts#L263-L276)). Windows Terminal: `Could not access starting directory "{0}"` ([Resources.resw:219-222](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/TerminalConnection/Resources/en-US/Resources.resw#L219-L222)).
- The fallback stands in `portable-pty` 0.8.1, `cmdbuilder.rs` `current_directory`.

## Consequences / invariants
- ★No start may hand `portable-pty` a folder nobody looked at★: a second way to open a terminal needs the same refusal.
- A folder that comes back does not take the mark away by itself; the next start does.
