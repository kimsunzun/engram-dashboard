# ADR-0584: Copy and paste in a terminal follow VS Code, every pasted text is cleaned, and paste stays the person's

- Status: Accepted (2026-12-29, basis: the settled list of the user's shortcuts, quoted below; the rest its TRD, passed in review; decision 4 is Claude's, decision pending) · partly replaced by ADR-0597 (decision 7 and the entries of the menu: copy and paste are keys only)
- Related: ADR-0568 (the keys and their bar) · ADR-0505 and ADR-0526 (keymap) · ADR-0513 (hidden confirmations) · ADR-0528 (human-only rows) · ADR-0567 (what the ring keeps) · ADR-0055 (LLM control) · `docs/process/S90-shell-refactor/trd-terminal-copy-paste.md` · Amended by ADR-0597 (decision 7 and the entries of the menu: copy and paste are keys only)

## Context
Ctrl+C always interrupted, also with text selected, so nothing could be copied from a terminal, and Ctrl+V sent 0x16, which only PowerShell answers. The user wants the keys finished by convention 「관례 벗어나지 말고」 (2026-12-29). A paste into a shell can run commands, and the clipboard is the person's: it may hold a password.

## Decision
1. **Ctrl+C copies with a selection and clears it, else it goes to the program**; Ctrl+V pastes. Where products differ VS Code decides (ADR-0568), so in PowerShell without bracketed paste Ctrl+V stays PSReadLine's own.
2. **Several lines ask first unless the program has bracketed paste on**, in VS Code's words. A lone CR counts as a line break.
3. **Every text the app sends is cleaned**: control characters but tab and line breaks go, and inside a bracket ESC becomes U+241B.
4. **Paste can be unbound but not moved to another key**, by a person or an agent.
5. **An agent runs neither command.** Inside a window it has `__ENGRAM_AGENT__.getSnapshot` and `writeStdin`; the CLI and the bus have no way to read or write a terminal today.
6. The replay ring keeps the state of bracketed paste past what it drops.
7. The menu reads the clipboard through the clipboard plugin with a capability for the app's own windows.

## Rejected alternatives
- **`navigator.clipboard.readText` with the webview's clipboard access on** — it allows every page the webview shows, and a link in an answer can load a foreign one. Grounds: code (wry 0.55.1).
- **The paste rule of VS Code as it is** — it misses a lone CR and control characters; ConPTY reads some ESC sequences as key presses, Enter among them. Grounds: code.
- **Paste on any key** (VS Code) — an agent can write keybinding rows, and paste on Enter would put the person's clipboard into its terminal; another key raises no browser paste. Grounds: code.
- **0x16 for every paste into PowerShell** — a cmd started inside it could not be pasted into at all; Ctrl+Shift+V and the menu paste the text. Grounds: code (VS Code does the same).
- **Paste on a right press** (both products' default) — a right press opens the app's menu everywhere. weak.

## Rationale
- `docs/research/terminal-copy-paste-2026-12-29.md`: VS Code, Windows Terminal, xterm.js 6.0.0, wry and tauri read in source; four shells started to see who turns bracketed paste on.

## Consequences / invariants
- Every way a text reaches the terminal goes through the one paste rule; a paste event xterm handles by itself is a hole.
- A clipboard read by OSC 52 is never to be added.
- `tauri-plugin-clipboard-manager` stays at 2.3 until tauri moves to 2.12.
- xterm 6.1 cleans ESC in a bracket itself: look at decision 3 when it is taken in.
- An exception to ADR-0055, listed in `llm-command-conventions.md`.
