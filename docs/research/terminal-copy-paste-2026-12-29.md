# Copy and paste in a terminal: products and what lies under them

Status: record of 2026-12-29 · used by ADR-0584 and `docs/process/S90-shell-refactor/trd-terminal-copy-paste.md` · light: one collector, checked by the design's reviewer · sources are main branches of that day unless a version is given; nothing was run but the four shells of "Bracketed paste"

## Findings
- A terminal copies with Ctrl+C when text is selected and else interrupts: agreed (VS Code, Windows Terminal).
- Several lines ask first only when the program has no bracketed paste: agreed. Buttons and "do not ask again" differ.
- VS Code on Windows does not paste into PowerShell on Ctrl+V: it sends 0x16 and leaves it to PSReadLine.
- xterm.js 6.0.0 leaves ESC in a bracketed paste; `navigator.clipboard.readText` asks for permission in this app.

## xterm.js 6.0.0
- `handlePasteEvent` (`Clipboard.ts`) reads `text/plain` and calls `paste()`: line breaks become CR; with mode 2004 the text stands in `ESC[200~ … ESC[201~`. ESC in the text stays (upstream PR #5716 replaces it by U+241B in the bracket, merged 2026-02-17, in 6.1 betas only).
- A copy event without a selection does nothing; with one it copies and keeps the selection. `getSelection()` cuts trailing blanks, joins wrapped rows, gives CRLF on Windows.
- Output does not clear the selection; input, a change of rows, a buffer switch and a reset do. With mouse tracking on only Shift+drag selects.
- It sends nothing for Ctrl+Insert and Shift+Insert.

## VS Code
- `terminal.clipboard.contribution.ts`: Windows Ctrl+C copy and clear, Ctrl+Shift+C copy, Ctrl+V and Ctrl+Shift+V paste; Linux Ctrl+Shift+C / V, Shift+Insert for the primary selection. `terminal.sendSequence.contribution.ts`: Ctrl+V sends 0x16 when the shell is PowerShell.
- `terminalClipboard.ts` `shouldPasteTerminalText`: split on `\r?\n`; one line pastes; `auto` with bracketed paste pastes; one line and a blank second pastes without the break; else it asks, showing 3 lines of 30 characters: Paste, Paste as one line (breaks go, no space), Cancel, "Do not ask me again".
- Context menu: Copy, Copy as HTML, Paste, Select All, Clear, Kill. A right press on Windows copies or pastes by default.

## Windows Terminal
- `TerminalPage.cpp`: asks when the text holds CR or LF and bracketed paste is off; also above 5 KiB. [Paste anyway] is the default button. An empty clipboard sends the empty bracket ("LOAD BEARING").
- `FilterStringForPaste` (`src/types/utils.cpp`) takes control characters but tab, LF and CR out of every paste. `InputStateMachineEngine.cpp` turns `ESC[…_` into a key press.

## Bracketed paste under ConPTY (started without a profile, startup output read)
| Program | Turns it on | 0x16 |
|---|---|---|
| pwsh 7.5.5, Windows PowerShell 5.1 | no | PSReadLine `Paste`: one edit, nothing runs |
| cmd | no | prints ^V |
| Git bash 5.3 | yes | quoted insert |
| claude, codex | yes (from a repository report; from source) | takes a picture |

## Reading the clipboard
- wry 0.55.1 answers a clipboard question of the page only with `attributes.clipboard` and then for any page (`webview2/mod.rs`). Android's WebView denies it (`aw_permission_manager.cc`).
- `tauri-plugin-clipboard-manager` 2.3.3 fits tauri 2.11.3; 2.4 and later need 2.12. A capability without `remote` refuses a foreign origin (`ipc/authority.rs`).
- Others: VS Code reads in its main process, Tabby through Electron, Wave and Hyper take the paste event, cc-pane (Tauri) the event, then the plugin.

## Not found
That WebView2 lets a page take Ctrl+Shift+C; what claude does with an empty bracket on Windows; whether a phone's keyboard raises a paste event.
