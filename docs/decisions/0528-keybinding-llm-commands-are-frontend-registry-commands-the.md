# ADR-0528: Keybinding LLM commands are frontend registry commands, the shell only stores the file, and the frontend validates rows and keeps human-only commands out of user rows

- Status: Accepted (2026-12-20, basis: user decision in conversation, recorded as S68 TRD §12 A1; boundaries TRD §2, §7, C24, B10)
- Related: ADR-0505 (decisions 10 and 11, held as written) · ADR-0307 (LLM command rules) · ADR-0372 (settings change through LLM commands) · ADR-0394 (human-only commands) · `docs/process/S68-keybindings/trd.md` §2, §5, §7, §12 A1 · `docs/research/keybinding-system-conventions-2026-12-13.md` D11

## Context
ADR-0505 decision 10 gives the keybindings file three commands (list, set, reset) on the existing bus, and decision 11 has the shell read and write the file. It does not say where the commands are declared or who validates rows. The settings commands are declared in the shell's table (`settings.get/set/reset`), so a twin there was the obvious copy. The TRD recommended frontend commands; the user: 「프론트 추천안으로 해줘」

## Decision
1. **`keybindings.list`, `keybindings.set` and `keybindings.reset` are frontend registry commands with `help`**, so the existing view-command bridge offers them on the bus; one host window answers each envelope.
2. **The shell only stores the file**: load at start, atomic write with compare-and-swap, broadcast to every webview, log file-level states (missing, newer, unusable, unreadable, write failures). Two Tauri commands (`keybindings_get`, `keybindings_write`). It does not interpret rows: no key grammar, no area or command vocabulary, no row problems, no bus declarations for keys.
3. **The frontend owns all row validation and its reporting** — key, area, command id, required arguments, human-only — and computes shadows and warnings.
4. **User rows cannot bind `humanOnly` commands.** `set` refuses one with CONFLICT naming the reason, and a file row naming one is skipped and reported. Default rows are code and may name them.

## Rejected alternatives
- **Shell-table twins of `settings.*`** — the default rows and the command registry that row ids must name both live in the frontend (`registry.ts`); the shell would need a second table that can drift from them, and it could not name the defaults a user row shadows, list effective rows or offer command-id candidates (llm-command-conventions §1-3). Grounds: code.
- **The shell validates rows** — it would need its own copy of the key grammar, the area table and the command ids; row problems are frontend facts. Grounds: code.
- **Let user rows bind human-only commands** — an agent, through `keybindings.set` or by writing the file it can reach, could put a trust action (today the `peers.*` trust actions) on Enter and have the person approve it while typing; a key run goes through `runAsHuman`, which would let it through (ADR-0394; CLAUDE.md "Block only the minimum" — a security hole). Grounds: code.

## Rationale
- Research D11: matching runs in the renderer and the main or server process stores the file (orca, t3code).
- Webview bus precedent: `referenceGraph.show` is a frontend command offered through the same bridge.
- ADR-0505 decisions 10 and 11 hold as written: the commands are on the existing bus and the shell reads and writes the file.

## Consequences / invariants
- **The keybinding commands answer only while a window is loaded.** A tray-only session gets the bridge's `UNKNOWN_COMMAND` until a window reports its command names, as for every webview command (`UNSUPPORTED` only when the host window goes away between lookup and delivery — `src-tauri/src/view_commands.rs`), and cannot list, set or reset until a window loads.
- The shell never parses a row's key, area or command; adding an area or a command needs no shell change.
- Row problems reach the LLM in `list`'s `problems` and in error replies; the shell reports only file-level states, which it alone sees.
- Resolution skips a user row naming a `humanOnly` command before running it (TRD §4-4), and `set` refuses one.
