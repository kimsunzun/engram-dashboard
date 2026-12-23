# S68 PRD — keyboard shortcut system

- **Status:** draft (provisional until the closing report) · 2026-12-13 · ADR-0505 · decisions taken with the user in conversation 2026-12-06 … 12-13 · conventions per decision = `docs/research/keybinding-system-conventions-2026-12-13.md` (cited below as "conv Dn") and `docs/research/terminal-focus-shortcuts-2026-12-06.md` (cited as "focus report").

## 1. What · why

Users cannot change shortcuts today, and the app barely has any. The global table (`BINDINGS` in `src/commands/keybindings.ts`) holds one entry (Ctrl+Tab → `tab.next`), and it is ignored whenever focus is in a terminal or a text input — which is almost always in this app. Every other key (chat Enter and Esc, rename Enter/Esc, picker arrows, popup Esc) is wired by hand inside its own component, invisible to the LLM and impossible to rebind (tracking T-42). The picker's keys stay its own after this topic, by design: the picker becomes a modal through the shared `Modal`, whose keys are not shortcuts (TRD A5).

This topic builds the shortcut *system*: one keymap the user can change through the LLM, resolved the same way everywhere, working inside terminals and text inputs and in Korean IME mode. The default key list beyond today's keys is a later topic (user 2026-12-09: "the list comes after the system").

## 2. Scope / non-goals

**In scope**
- Keymap model, resolution, storage of user changes, LLM commands, live update of every window.
- Moving today's keys into the keymap with unchanged behaviour: Ctrl+Tab, chat Esc interrupt, chat Enter send, tab/agent rename Enter/Esc, the Esc close that popups and menus have today, reference-graph node keys. Three changes are intended and recorded in the TRD (§1, §4-7, A5): Ctrl+Tab now also switches tabs while focus is in a terminal or a text input (ADR-0505 decision 3 — xterm.js 6.0.0 sends those panes only a plain Tab for it); the monitoring picker becomes a modal through the shared `Modal` (centered, Tab kept inside it, the rest of the window inert and shortcuts paused while it is open); and rarely typed modifier variants of these keys that the TRD does not list stop working — combinations of two or more modifiers (Shift counted, e.g. Ctrl+Shift+Enter in a rename field) and omitted single-modifier variants (e.g. Alt+Enter on a reference-graph node). Keys of modal dialogs stay with the shared `Modal` — the monitoring picker's keys too: it is a modal with a backdrop of its own today and renders through `Modal` (TRD A5); listeners that only observe keys (scroll follow) stay as they are.
- Menus that do not take focus or close on Esc today (the slot right-click menu) start doing both — new behaviour, following WAI-ARIA (conv D16).
- Showing bound keys next to commands in right-click menus and tooltips.

**Non-goals** (user decisions unless noted)
- A shortcut screen and a searchable shortcut index — they come with the options panel, which does not exist yet.
- Multi-keystroke sequences (Ctrl+K then S) — most checked apps do not ship them (conv D8).
- Keymap presets (conv D5).
- A larger default key list, including which TUI keys the terminal area claims by default — later topic.
- OS-global hotkeys and native menu accelerators (the app has neither today).
- Plugin-contributed keys — only the entry point that a plugin would later use (main's call, conv D13).

## 3. Requirements

- **R1 Binding = key + command + area (+ optional command args).** Areas are kinds, not instances: global, tab bar, agent tree, slot, terminal, chat, reference graph, popup/menu, text input (TRD fixes the names). Conv D1.
- **R2 Default keymap table, separate from command declarations.** The app parts and slot kinds that own commands contribute default rows at startup; a later plugin uses the same entry. Keys attach to commands; a command acts on the slot that has focus. Conv D13.
- **R3 Resolution.** On a key press, search from the deepest area that holds keyboard focus outward (e.g. popup → chat → slot → global). The first area with a binding for the key wins and runs exactly one command; the key is consumed. Within one area the later binding wins — user bindings over defaults, and among the user's own the latest. A key with no binding anywhere reaches the focused element as normal input (terminal → the TUI, input box → text). This is Zed's precedence; VS Code's rule order with mutually exclusive `when` clauses is not followed (ADR-0505). Conv D2.
- **R4 Terminal and text inputs are areas like any other.** An app binding fires inside a terminal or an input box unless a deeper area binds the same key. The terminal area can claim a key for the terminal ("send to terminal") so a global binding does not steal it there; text inputs keep their editing keys (Ctrl+A/C/V/X/Z, arrows, Home/End, Enter/Shift+Enter) over global bindings. Conv D9 · D10, focus report.
- **R5 Layout and IME independence.** A shortcut works the same in Korean (한글) mode as in English mode: match the produced Latin letter, else the physical key position. A key event that is part of an IME composition never triggers a shortcut. Keys are written in English (`ctrl+shift+n`). Conv D6.
- **R6 Overriding and conflicts.** Binding a key that is already bound in the same area is allowed; the new binding wins and the response names what it shadows. No key is reserved. Conv D3.
- **R7 Several keys per command; unbinding a default.** A command may have any number of keys; the user can remove a default binding without adding a new one. Conv D4.
- **R8 Reset.** Reset one binding or command to its default, or reset all. Resetting removes the user's row, so the shadowed default applies again. Conv D5.
- **R9 User changes live in a dedicated keybindings file**, separate from the settings file, holding only what the user changed (layered over the defaults). The shell owns reading and writing it; the daemon does not know about keys. User decision 2026-12-13, conv D11 · D12.
- **R10 LLM control.** Three commands on the existing bus: list (filter by area, key or command), set (bind or unbind), reset (one or all). Each follows `docs/reference/llm-command-conventions.md`: one call per request, words the LLM already knows (command id, key text, area name), the state after the change in the response, errors with candidates. CLAUDE.md "LLM-first control".
- **R11 Live update.** A change made through the app (the LLM commands; later the options screen) applies to every open window (main and pop-outs) immediately, the same way a settings change does today. A hand edit of the file applies at the next app start, or when the next set or reset request picks it up and publishes it — even one that ends as a confirmation or a conflict and writes nothing (TRD A4, §6).
- **R12 Display.** A bound key is shown next to its command in right-click menus and tooltips; the shown key is the one that would actually run that command in that place. Conv D7.
- **R13 Today's keys keep working** after they move into the keymap (scope list above), including: chat Esc does not interrupt while a popup is open; a modal dialog (the shared `Modal`) still blocks shortcuts while it is up.

## 4. Acceptance criteria

- **AC1** Through `engram` CLI, an agent binds a global key (e.g. `ctrl+shift+y` → `tab.next`). Without restarting, the key works in the main window and in a pop-out, including while focus is inside a claude terminal and inside a chat input box.
- **AC2** With the Windows Korean IME in 한글 mode, the same key still works. While a syllable is being composed in the chat box, Enter completes the syllable and does not send.
- **AC3** Binding Ctrl+Tab to another command: the set response names the shadowed default (tab switching); Ctrl+Tab now runs the new command; resetting Ctrl+Tab brings tab switching back.
- **AC4** The same key bound globally and in the chat area: pressing it in a chat runs the chat binding; pressing it in the agent tree runs the global one.
- **AC5** Keys with no binding that applies there behave as before inside a terminal: typing, Ctrl+C (interrupt in claude), Ctrl+R, Esc and Shift+Tab reach the TUI. The default Esc row that closes an open non-modal popup never applies there: such a popup closes as soon as focus moves into a terminal (TRD §4-5).
- **AC6** User bindings survive an app restart; the settings file is unchanged by any keybinding command.
- **AC7** The list command returns the effective bindings, filterable by area, key and command, and marks which rows are user changes.
- **AC8** Right-click menus show the bound key next to each command that has one.
- **AC9** Every key listed in R13 still does what it did before this topic, apart from the three intended changes in §2 (Ctrl+Tab also inside terminals and inputs; the monitoring picker as a modal; modifier variants the TRD does not list, single or combined).

## 5. Open decisions

None waiting for the user. Main's calls taken under the user's "follow the recommendation where it is easy to change" (2026-12-13), each with its convention:
- Area is resolved from keyboard focus in the webview, not the shell's focused slot (conv D15).
- Keys are caught once per window plus the terminal's pre-key hook (conv D14).
- Popups and menus take keyboard focus when opened (conv D16). The usage popup takes it once it is positioned; until then focus stays on its summary button, which opened it (`UsageSlot.tsx`).
- The keybindings file sits next to the settings file in the app data folder (TRD fixes the path).

## 6. Risks

- **xterm.js 6.1 adds the kitty keyboard protocol.** Today xterm.js 6.0.0 sends nothing for Ctrl+Shift+letter, so taking those keys costs the TUIs nothing; with 6.1 the TUIs can see them. `package.json` pins `^6.0.0` (focus report §3).
- **xterm.js under the Korean IME drops Ctrl+letter and Esc** (xtermjs/xterm.js#6065, open). It affects the TUIs' own keys too; our pre-key hook must not make it worse.
- **Unconsumed keys may still trigger WebView2 browser accelerators** (e.g. Ctrl+Shift+I in dev builds) — unverified.
- **Two notions of focus** (shell's focused slot vs DOM focus) can disagree; the area must follow DOM focus.
- **A menu that loses focus without a `focusout`** (its focused item removed): the slot menu and the tree row menu do not register as open popups, so Esc would not close it until an outside press (TRD §13).
