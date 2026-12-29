# TRD - copy and paste in a terminal (S90 item 8, part 6)

- Status: Implemented · 2026-12-30 · ADR-0584 · ADR-0568 (the bar for a key; VS Code decides where products differ), ADR-0505, 0526 (keymap), 0513 (hidden confirmations), 0055 (LLM control), 0576 (none of its rules change)
- Sources: F = the fact search of 2026-12-29 (to be saved as `docs/research/terminal-copy-paste-2026-12-29.md` with this TRD); R = `focus-zoom-fullscreen-2026-12-28.md` F, `shortcut-precedents-2026-12-28.md` i. VS Code and Windows Terminal were read in source, nothing was run but the four shells of F 6.

## 1. What is wrong today
In a terminal Ctrl+C always interrupts, also with text selected, so nothing can be copied. Ctrl+V sends 0x16: PowerShell pastes by itself (PSReadLine), cmd prints ^V, and a paste of several lines by any other way runs them one by one. The user: all keys by convention (2026-12-28), 「관례 벗어나지 말고」 (2026-12-29); Ctrl+C and Ctrl+V are named in the settled list of the S90 README.

## 2. Decisions
### Keys (Windows; Linux in brackets; no macOS rows)
1. **Ctrl+C with a selection copies and clears it; without one it goes to the program** (VS Code, Windows Terminal). A second press interrupts; ★the repeats of a held press that copied are taken★ (`oncePerPress`), else a held Ctrl+C would copy and then interrupt. [Linux: Ctrl+C always goes to the program.]
2. **Ctrl+Shift+C** copies and keeps the selection, without one it does nothing and does not reach the program or the browser (VS Code) [the same]. **Ctrl+Insert** copies (Windows Terminal; VS Code has no row, xterm sends nothing for it) [none].
3. **Ctrl+V, Ctrl+Shift+V, Shift+Insert paste** (Shift+Insert: Windows Terminal) [Ctrl+Shift+V; Shift+Insert stays the browser's].
4. The rows are in area `terminal`. `terminal.copy` takes a row argument `clear: true` (the Ctrl+C row); its `when` reads that argument, never the key: with `clear` it needs a selection, so the key flows on to xterm else; without it the key is always taken. A registry from the terminal's element to its Terminal serves the `when` (`Terminal` lives only in a ref today).
5. **A person may move the copy keys, but paste can only be unbound or reset** (decision pending, user): an agent can write keybinding rows, and paste on Enter would put the person's clipboard into its terminal; another key also raises no browser paste (decision 12). VS Code lets it be moved. `terminal.paste` and the PowerShell command of decision 9 carry `noKeyRows` (an unbind row still works), `terminal.copy` does not. An unbound Ctrl+Shift+V or Shift+Insert pastes nothing: the listener of decision 12 drops a paste event whose key met an unbind row.

### What a paste does, in this order
6. The agent is gone, its input is off, or the replay is not parsed yet (the mode is not known): nothing. The agent is fixed at the press; if the slot shows another when the text is there, nothing is sent. While a question is open further pastes do nothing.
7. ★Every text the app sends is cleaned first★: C0, DEL and C1 but tab, CR and LF are taken out (Windows Terminal `FilterStringForPaste`): ConPTY reads some ESC sequences as key presses, Enter among them, and 0x03 as Ctrl+C. Into a bracket ESC goes as U+241B instead (xterm.js #5716).
8. **The program has bracketed paste on** (`term.modes.bracketedPasteMode`: bash, claude, codex, most editors): the text goes in the bracket, several lines included, without a question (VS Code `auto`, Windows Terminal `Automatic`). Without decision 7 a clipboard with `ESC[201~` would end the bracket and run what follows. An empty or picture-only clipboard sends the empty bracket (Windows Terminal, "LOAD BEARING"; codex takes a picture by it, claude names Alt+V on Windows: measured in unit 1); not from the phone, whose picture is not the PC's.
   ★The mode must outlive the replay ring★: the ring drops old output from the front (2 MiB or 4,096 events), and the `ESC[?2004h` of a program that runs for long with it, so a view attached later would take claude for a bare shell and send bare line breaks. The ring keeps the state of mode 2004 at its oldest item and puts the sequence in front of the replay as bytes, so the wire and the page stay as they are. A full reset (`ESC c`) and a soft one (`ESC[!p`) clear it, as in xterm.
9. **Ctrl+V in PowerShell without bracketed paste sends 0x16** as VS Code does (`terminal.sendSequence.contribution.ts`): PSReadLine reads the clipboard itself and inserts several lines as one edit, nothing runs. A command and row of its own with a `when`, as VS Code has it: the agent's program (`AgentProfile.command`, base name with or without `.exe`) is `pwsh` or `powershell`, the mode is off, this is not the phone. No profile known = decision 10. Ctrl+Shift+V, Shift+Insert and the menu do not take this way (VS Code), so they also serve a cmd started inside PowerShell. The phone gets a Ctrl+V row that pastes, else xterm's 0x16 would paste the PC's clipboard.
10. **Else the text is pasted; several lines ask first.** One line, or one line and a blank last one (dropped), goes without a question (VS Code `shouldPasteTerminalText`). A line break is CRLF, LF or a lone CR, for the count, the dropped break and [Paste as one line]: VS Code misses the lone CR, which would run the line; Windows Terminal counts it.
11. **The question** (`ConfirmDialog`, VS Code's words): "Are you sure you want to paste {n} lines of text into the terminal?", the first three lines, 30 characters each, "…" where a line or the list is cut, control characters shown escaped; [Paste], the default (`defaultAnswer: 'confirm'`), as in both products; [Paste as one line] = the line breaks go, nothing takes their place, the quiet link at the left (ui-rules R28); [Cancel]; "Do not ask me again", id `terminal-paste`, stored by [Paste] only (VS Code stores it with one line too). After the answer the focus is back in the terminal; what is pasted is the text of the press; if the agent ended or was swapped meanwhile nothing is sent, and if bracketed paste came on meanwhile decision 8 holds.

### How the clipboard is read and written
12. **A key takes the browser's own `paste` event**: no permission question, and in order with the keys typed after it. The keymap needs a way to run a command without preventing the default (today `consume()` always does). A capture listener on the terminal's element takes ★every★ paste event before xterm, whatever made it (a middle click, a system menu; whether a phone's keyboard raises one is not known), prevents its default and applies decisions 6 to 11.
13. **The menu reads through `tauri-plugin-clipboard-manager` `~2.3.3`** (2.4 and later need tauri 2.12; the lock file must not move tauri 2.11.3 or wry 0.55.1), read-text only, for main and the pop-outs (`clipboard-manager:allow-read-text`), the phone too. Not `navigator.clipboard.readText` with wry's `enable_clipboard_access`: that allows every page the webview shows, and a click on a link in an agent's text can load a foreign one; a capability without `remote` holds for the app's own origin (tauri `ipc/authority.rs`, `webview/mod.rs`). "No text" and an empty clipboard come back as errors from it: both count as empty for decision 8, any other failure is told on the band.
14. Copy = `term.getSelection()` through `lib/copyText.ts` (trailing blanks cut, wrapped lines joined, by xterm). A failed copy keeps the selection and says so.

### Menu
15. The slot menu of a terminal starts with **Copy** (dimmed without a selection) and **Paste**, with their keys, in a group of their own (VS Code: Copy, Paste). For it the menu gets a `shown(ctx)` field and `SlotMenuCtx` the facts "a terminal is shown" (not a chat or DOM view), "has a selection", "input off", and the group its place in `GROUP_ORDER`. A right press keeps opening the menu (the app's rule; both products paste on it by default: not taken over). Select All, copy on selection, Copy as HTML: not in this piece.

### An LLM
16. An agent's run of either is refused with a reason that names what it has instead (`__ENGRAM_AGENT__.getSnapshot` and `writeStdin` inside a window; the CLI and the bus have none) (`run` looks at `context.human`; `humanOnly` would also refuse a person's own row, which copy must allow, ADR-0528 decision 4). For paste `noKeyRows` stands beside it (decision 5). The clipboard may hold a password. Recorded as an exception by ADR and in `llm-command-conventions.md`.

## 3. Boundaries
Page: `TerminalSlot.tsx`, a new `src/components/slot/terminal/` part for the paste rule (pure function: text, mode, shell, place → send / ask / 0x16), `src/commands/terminalCommands.ts`, `keybindings.ts` (decision 12), slot menu context, `confirmHidden.ts`, `en.ts` / `ko.ts`. Shell: `settings/registry.rs` (the id), the plugin and its capability (decision 13). Agent crate: `output_core.rs` (the mode at the ring's oldest item, decision 8). `prompts/engram-help.md`: the id.

## 4. Units
0. The ring keeps mode 2004 (agent crate). 1. Keys, paste rule, question. 2. Menu and the clipboard plugin. One review of the whole at the end.

## 5. Tests
- The rule as a table: bracketed on / off × PowerShell / other × this PC / phone × one line, one line and a break, several, empty, picture only, CRLF, a lone CR (counts as a line break), `ESC[201~`, `ESC[13;28;13;1;0;1_`, 0x03, C1, a tab.
- The ring: a view attached after more than 4,096 events of a program with the mode on, off, switched twice, the sequence split between two chunks or joined with others (`ESC[?1049;2004h`), a reset of either kind.
- Keys: Ctrl+C with and without a selection, held, twice; each row on Windows and Linux; keys typed right after Ctrl+V arrive after it; under a dialog; IME composing.
- The question: each answer, the hidden id, the agent ended or swapped meanwhile, focus after it.
- App (separate desktop, its own clipboard content put back afterwards): pwsh, Windows PowerShell, cmd, Git bash; claude and codex, with text and with a picture, only if the user allows starting them (row of `docs/unverified-tests.md` else). Ctrl+V while a Korean syllable composes.

## 6. Risks
- The clipboard is the user's: the app check must save and restore it, or use a window station of its own.
- A program that ends bracketed paste between the press and the answer: decision 11 looks again.
- A program killed without switching the mode off leaves it on, and several lines then run in PowerShell unasked: known limit, Windows Terminal has it too (GH#13014).
- A paste over 2 MiB is refused by the input queue: told on the slot's band, never swallowed.
- Copied files: both products paste their path; the page cannot see it. Not built.
- With mouse tracking on only Shift+drag selects (xterm). A clipboard read by OSC 52 is never to be added.
- WebView2 may treat Ctrl+Shift+C as a browser key (it opens the inspector where dev tools are on): the row must win; measured in unit 1.

## Review record
Passed 2026-12-29 · one reviewer, one family (user setting) · two rounds; the two points left by the second (plugin version, `noKeyRows`) are worked in as proposed.
