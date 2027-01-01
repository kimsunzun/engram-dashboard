# ADR-0583: A start whose working folder is not there is refused, and every refused start keeps its reason

- Status: Accepted (2026-12-29, basis: user in conversation 2026-12-29 「작업폴더가 없으면 시작하지 않는게 맞지 않음?」, and yes to showing the reason of a refused start in the same change; the mechanism is Claude's; that the ⊘ of a chat agent does not come back once it started well, decision 5, was confirmed by the user 2026-12-30)
- Related: ADR-0353 (the check and the start use one folder) · ADR-0386 (the folder stat of `agent.setWorkspace`) · ADR-0387 (what blocks a launch) · tracking T-374 · Amends ADR-0348 (a missing cwd as a failure after the add) · Amends ADR-0582 (decision 1 and decision 2 for the refusal before it and for a launch from the bus) · Amends ADR-0172 (decision 4 for a changed working folder) · Amends ADR-0202 (a refusal that a later start disproves)

## Context
An agent whose working folder was deleted or renamed started in the user's home folder, without an error: `portable-pty` replaces a folder that is not there with `USERPROFILE`. This held for every agent on a terminal: programs, claude and codex. What the person or the agent then did "in the project" happened in the home folder, and claude, which keeps its conversations per folder, did not find the earlier one. Chat agents were refused by the operating system, with its own words. And a start asked for by another agent showed ⊘ with "Try again" only, because the rows only the launch finds were kept for starts from the screen alone.

## Decision
1. **A start whose working folder is missing or is not a folder is refused before anything starts,** for every kind of agent, program included, new or resumed, from the screen, the bus and the daemon. The refusal is a launch block with one row that names the path. The app does not create the folder: a renamed folder or a drive that is not plugged in would get an empty twin.
2. **The row is one only the launch finds** (ADR-0582 decision 2): it is recorded, and its mark stays until a start succeeds.
3. **A folder that does not answer in time is not "missing"** and is not refused by this rule.
4. **The terminal link refuses a folder that is not there as well,** so no path into it, and no folder that goes between the check and the start, reaches `portable-pty`'s fallback.
5. **Every refused start keeps its launch-only rows** (`last_refusal`), whoever asked for it. **Rows and the last failure are one record:** a refusal writes both together, and any later failure drops the rows of the refusal before it. So kept rows always give the reason of the last failure, never an older one. What disproves the rows ends the record, both parts of it:
   - A start that opens a process, also on a link that reports ready: ADR-0202 keeps a last failure there because being ready says nothing about it, but a refusal is answered by the start itself. Any other failure is kept as ADR-0202 says.
   - A later block without launch-only rows, since that check looked at them again (amends ADR-0582 decision 1). Not when it refused for a mount that cannot be read: that check ends before most of them.
   - **A changed working folder ends what was said about the old one:** when `agent.setWorkspace` changes the folder, the working-folder rows go, and when no row is left the last failure of that refusal goes too (amends ADR-0172 decision 4, success as the only clearing).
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
- A network share that cannot be reached is not "missing" for the check; the terminal link then refuses with the system's words, and a create leaves its agent behind.
- Known gap: a later block ends a row it could not judge fully - a command line measured without a broken preset's text, a folder that did not answer in time. The next start finds it again.
- Known gap: a change of the folder in the instant between a refusal and its record leaves the old folder's row until the next start.
- Known gap: a folder that goes in the instant between the link's look and `portable-pty`'s own still ends in the home folder.
- An unreadable library mount refuses a launch without folder reads (ADR-0400 decision 19); the look at the working folder is the one exception.
