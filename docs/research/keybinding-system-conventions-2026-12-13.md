# Keybinding system — conventions per decision (S68 PRD / TRD)

- **Status:** draft for the S68 PRD / TRD. Not cross-family reviewed.
- **Date:** 2026-12-13.
- **Method:** one research worker. I re-checked the sources main had already listed and added new ones. Web primary sources were fetched on 2026-12-13 from the default branches (raw GitHub / official docs): microsoft/vscode-docs (`docs/configure/keybindings.md`, `api/references/contribution-points.md`, `api/references/when-clause-contexts.md`), microsoft/vscode (`keybindingWidgets.ts`, `keyboardConfig.ts`, `keybindingService.ts`, `terminalInstance.ts`), zed-industries/zed (`docs/src/key-bindings.md`, `assets/keymaps/default-windows.json`, `crates/keymap_editor/src/keymap_editor.rs`), code.claude.com/docs/en/keybindings, MicrosoftDocs/terminal `actions.md`, wezterm `docs/config/keys.md`, kitty `docs/mapping.rst`, ghostty.org/docs/config/keybind, w3c/aria-practices (menu-button and dialog-modal patterns), mdn/content (keydown_event), wavetermdev/waveterm `termwrap.ts`. Local clones under `I:/Engram_Workspace/opensource`: paseo `bbe3f17`, t3code `5378f87f9`, orca `df7460af`, vibe-kanban `78580443`, herdr `2ecf19a9`, zellij `bf8d23a`, tmux `5eaf557`.
- **Related report (not redone here):** `docs/research/terminal-focus-shortcuts-2026-12-06.md` (terminal-focus models, xterm.js 6.0.0 encoding, IME guard).
- **Confidence legend:** certain = two independent primary sources agree · likely = one primary source, or several that are not independent · uncertain = partly supported or inferred · unknown = not found.

## D1 — A binding = key + command + area (+ optional args)

**Convention:** a binding is a rule of key + command id + a focus condition, with optional command arguments.

**Sources**
- VS Code `docs/configure/keybindings.md` "Keyboard rules": "Each rule consists of … `key` … `command` … `when`: (optional) clause containing a boolean expression". Arguments appear as an `"args"` field in the same doc (e.g. the `runCommands` example with `"args": { "commands": [...] }`).
- Zed `docs/src/key-bindings.md`: "Within each binding section, a key sequence is mapped to an action"; the section's `"context"` limits where it applies. `default-windows.json` shows the args form: `"ctrl-c": ["terminal::SendKeystroke", "ctrl-c"]`.
- Claude Code docs: "Each block specifies a context and a map of keystrokes to actions."
- t3code `packages/shared/src/keybindings.ts:21`: `{ key: "mod+d", command: "terminal.split", when: "terminalFocus" }`.

**Divergence:** VS Code and t3code use a boolean `when` expression. Zed and Claude Code use a named context. Windows Terminal has no area at all (`{ "keys", "id" }`, actions.md).
**Confidence:** certain (VS Code and Zed are independent primary sources).

## D2 — Resolution: deepest focused area wins; later definition wins within an area

**Convention:** the user's rules override the defaults because they are evaluated later. "Deepest area wins" is Zed's rule. VS Code does not rank by depth: its `when` clauses are written to exclude each other.

**Sources**
- Zed key-bindings.md "Precedence": "Bindings that match on lower nodes in the context tree win … If there are multiple bindings that match at the same level in the tree, then the binding defined later takes precedence. As user keybindings are loaded after system keybindings, this allows user bindings to take precedence over built-in keybindings."
- VS Code keybindings.md: "Rules are evaluated from **bottom** to **top**. The first rule that matches both the `key` and `when` clause, is accepted … The additional `keybindings.json` rules are appended at runtime to the bottom of the default rules, thus allowing them to overwrite the default rules."
- Claude Code docs: bindings are grouped by context ("Each block specifies a context"). It is not documented how contexts rank against each other (not found).

**Divergence:** VS Code has no area tree. A Global rule and an Editor rule on the same key are told apart only by their `when` expressions, and order decides any overlap. t3code follows VS Code: it pairs `terminalFocus` / `!terminalFocus` rules on the same key (`mod+w`, `mod+d`, `mod+n` in DEFAULT_KEYBINDINGS).
**Confidence:** certain that later (user) wins over defaults (Zed and VS Code). Likely that deepest area wins (Zed only).

## D3 — Rebinding an in-use key in the same area: allowed, overrides, user told; no reserved keys

**Convention:** rebinding is allowed, and the editor tells the user about the conflict. GUI editors and terminal apps reserve no keys. Claude Code, a TUI, does reserve some.

**Sources**
- VS Code `src/vs/workbench/contrib/preferences/browser/keybindingWidgets.ts:230`: "1 existing command has this keybinding" / "{0} existing commands have this keybinding".
- Zed `crates/keymap_editor/src/keymap_editor.rs:75-76`: "/// Toggles Conflict Filtering — ToggleConflictFilter"; `FilterState::Conflicts` (l.220-227); `struct KeybindConflict` (l.258).
- orca `src/shared/keybindings.ts:715`: "Settings must warn when it shadows global chords"; `findKeybindingConflictsForDefinitions` (l.2336).
- Claude Code docs "Reserved shortcuts": "These shortcuts cannot be rebound: Ctrl+C Hardcoded interrupt/cancel · Ctrl+D Hardcoded exit · Ctrl+M … Ctrl+[ … Ctrl+I". Its "Validation" section also lists "Duplicate bindings in the same context" as a warning.

**Divergence:** Claude Code treats a duplicate in the same context as a validation warning in the debug log, not as an override shown in the UI. Claude Code reserves keys because it is a TUI that receives control bytes. That reason does not carry over to a GUI host.
**Confidence:** certain that conflicts are shown, not blocked (VS Code and Zed). "No reserved keys in VS Code / Zed / Windows Terminal" is a hypothesis to verify: I found no reserved-key section in the VS Code or Zed docs I fetched, but I did not search their whole doc sets.

## D4 — Unbinding a default; several keys per command

**Convention:** an explicit "unbind" rule in the user file (a `-command` rule or a `null` action). Several keys for one command are written as several rules.

**Sources**
- VS Code keybindings.md: "To remove a keyboard shortcut by using the `keybindings.json` file, add a `-` to the `command` and the rule will be a removal rule" (`{ "key": "tab", "command": "-jumpToNextSnippetPlaceholder" }`). An empty command (`"command": ""`) disables a key.
- Windows Terminal actions.md: "You can disable keybindings or 'unbind' the associated keys from any command … The unbound key will pass to the underlying terminal." `{ "id": "unbound", "keys": "alt+shift+-" }`.
- Zed key-bindings.md "Disabling a binding": "you can use `null` as the action … A `null` binding follows the same precedence rules as normal actions."
- Claude Code docs example: `"ctrl+s": null` ("unbinds Ctrl+S").
- Several keys: t3code DEFAULT_KEYBINDINGS gives `preview.zoomIn` both `mod+=` and `mod++`. orca's file accepts "a string, string array, null, or false" per action (`src/main/keybindings/keybinding-file.ts:103`).

**Divergence:** orca keys its file by action, so it holds one value per action (an array, or null/false). The others hold one rule per key.
**Confidence:** certain (four independent primary sources).

## D5 — Reset per binding and reset all; no presets

**Convention:** a per-binding reset is standard. A reset-all is present in some apps. Keymap presets are an editor feature, and no terminal or agent GUI checked has one.

**Sources**
- VS Code keybindings.md: the editor "enables you to change, remove, or reset their keyboard shortcuts".
- paseo `packages/app/src/hooks/use-keyboard-shortcut-overrides.ts:23`: `resetAll: () => Promise<void>`.
- orca `src/renderer/src/store/slices/keybindings.ts:18`: `resetKeybindingOverride(actionId)`.
- Presets in editors: Zed key-bindings.md "you can change your `base_keymap`"; VS Code keybindings.md "Keymap extensions modify the VS Code shortcuts to match those of other editors".
- No presets: grepping "preset|base_keymap|keymap" over orca `src/shared/keybindings.ts`, t3code `apps/web/src/keybindings.ts`, paseo `packages/app/src/keyboard`, WezTerm keys.md, kitty mapping.rst and Windows Terminal actions.md found no hits.

**Divergence:** none for terminal / agent apps.
**Confidence:** likely. The no-presets claim covers 3 clones and 3 doc pages (Wave was not checked). Treat it as a hypothesis for the wider field.

## D6 — Layout / IME-independent matching

**Convention:** match the character the layout produces. Fall back to the physical key (`KeyboardEvent.code`) only when that character is not Latin. Never fire a shortcut during IME composition.

**Sources**
- t3code `apps/web/src/keybindings.ts:93-108` `resolveEventKeys`: "The physical-position fallback exists for layouts that type non-Latin letters … When the layout already produces a Latin letter, match on it alone; otherwise a remapped physical key triggers shortcuts for two different letters at once".
- orca `src/shared/keybindings.ts:1655-1672`: "layout-aware shortcuts trust real logical keys; physical code is only a fallback when the platform can't report the produced key" and "non-Latin layouts report non-Latin logical keys for physical letters (#6274) … fall back to the physical code". Line 1680: "AltGr surfaces as Ctrl+Alt on Windows/Linux; treat it as text".
- Zed key-bindings.md l.237 (macOS section): "it can always match key-presses against either the ASCII layout or the real layout … in Thai, pressing `ctrl-ๆ` will match bindings associated with `ctrl-q`".
- VS Code: `keyboardConfig.ts:37-43` `keyboard.dispatch` (`code` default) is `included: OS === Macintosh || OS === Linux`. On Windows only `keyboard.mapAltGrToCtrlAlt` is offered (l.44-50). keybindings.md "Keyboard layouts": "Keys are string representations for virtual keys … Reference: Virtual-Key Codes (Windows)". So VS Code dispatches on Windows virtual-key codes, which name Latin letters even under a non-Latin layout. Scan-code bindings (`[KeyA]`) are opt-in ("Keyboard layout-independent bindings"). I could not open `windowsKeyboardMapper.ts` (HTTP 403/429): uncertain how VS Code handles a Korean IME on Windows.
- IME: MDN keydown_event: "To ignore all `keydown` events that are part of composition … `if (event.isComposing || event.keyCode === 229)`", and "`isComposing` is false even when the event is part of composition. However, `keyCode` is still `229`". paseo `packages/app/src/utils/keyboard-ime.ts`: `return Boolean(event.isComposing) || event.keyCode === 229;`. paseo's terminal hook passes composing keys to xterm (`terminal-emulator-runtime.ts:416-417`: `if (event.type !== "keydown" || event.isComposing) return true;`).

**Divergence:** VS Code on Windows matches virtual keys rather than the produced character and offers a physical (scan code) form as an option. Peers in the web stack (t3code, orca) use the produced character first and the physical key only as a fallback.
**Confidence:** certain for the IME guard (MDN and paseo). Likely for produced-character-first with a physical fallback (t3code and orca agree; Zed is similar, but only on macOS).

## D7 — Bound keys shown next to commands in menus and tooltips

**Convention:** every place a command appears shows its current key.

**Sources**
- VS Code `api/references/contribution-points.md` "contributes.keybindings": "every UI representation of the command will now show the key binding you have added".
- VS Code keybindings.md: "All the keyboard shortcuts are rendered in the UI using the current system's keyboard layout".
- t3code: files that mention shortcut labels in tooltips or the command palette (`AppSidebarLayout.tsx`, `CommandPaletteResults.tsx`) — name match only, not opened.

**Divergence:** none found.
**Confidence:** likely (one primary source, VS Code).

## D8 — No multi-keystroke sequences in v1

**Convention:** the field is split. Agent CLIs and multiplexers ship sequences in their defaults. Several terminals allow them only in user bindings. The Windows-first GUI terminal (Windows Terminal) and the web-stack agent GUIs checked have none.

**Sources (spot-checked)**
- kitty mapping.rst "Multi-key mappings": "`map key1>key2>key3 action` … The default mappings to run the hints kitten … are examples of multi-key mappings." (defaults use them)
- Claude Code docs "Chords": "Chords are sequences of keystrokes separated by spaces … Press each keystroke within 3 seconds"; "Claude Code binds these default chords on the `ctrl+x` prefix". (defaults use them)
- tmux `key-bindings.c:354`: `bind -N 'Send the prefix key' C-b { send-prefix }`. (defaults use them)
- zellij `zellij-utils/assets/config/default.kdl`: `bind "Ctrl p" { SwitchToMode ... }` then `bind "n" { NewPane; ... }` — modal, which works like a sequence.
- herdr `CHANGELOG.md:82`: "Use more than one prefix key: `prefix = ["ctrl+space", "ctrl+s"]`".
- WezTerm keys.md "Leader Key": "If leader is specified in the configuration then pressing that key combination will enable a virtual `LEADER`" (user bindings only).
- Ghostty keybind docs: a trigger is "a single key with modifiers, or a sequence of keys" (support confirmed; whether the defaults use sequences is unknown).
- Windows Terminal actions.md: "Keys can have any number of modifiers with one key"; grepping the page for "chord" found nothing. t3code `keybindings.ts`: grepping chord/sequence found only a Mod+B "bold chord" comment, so no sequences.
- VS Code supports sequences ("Chords (two separate keypress actions) are described by separating the two keypresses with a space"), and so does Zed ("Zed will wait for 1 second after you type `ctrl-w`").

**Divergence:** 11 of the 19 surveyed apps support sequences in some form, so leaving them out is the minority choice. It does match the closest Windows peer (Windows Terminal) and t3code / orca.
**Confidence:** likely. I spot-checked 8 of the 19, plus VS Code and Zed.

## D9 — The terminal can claim a key so a global binding does not take it

**Convention:** a terminal-area binding that sends the key to the terminal takes precedence over app bindings. Unclaimed app keys fire inside the terminal.

**Sources**
- Zed `assets/keymaps/default-windows.json:1325-1359`: `"context": "Terminal"` … "// Overrides for conflicting keybindings" `"ctrl-c": ["terminal::SendKeystroke", "ctrl-c"]`, and the same for ctrl-b/e/o/w/q/r, up/down/pageup/pagedown/escape/enter.
- Windows Terminal actions.md: "`unbound` … The unbound key will pass to the underlying terminal". Ctrl+V "will be blocked, with the Windows Terminal paste command taking priority, unless the `unbound` setting is adjusted".
- VS Code `terminalInstance.ts:1170-1182`: `xterm.raw.attachCustomKeyEventHandler` → `this._keybindingService.softDispatch(...)`, plus the `commandsToSkipShell` allow list (see the 2026-12-06 report §2-2).
- See `docs/research/terminal-focus-shortcuts-2026-12-06.md` §0 for the three models (app first / terminal first + allow list / per-binding context).

**Divergence:** VS Code works the other way round: the terminal gets every key except an allow list of app commands.
**Confidence:** likely (Zed is the direct match; Windows Terminal reaches the same result through unbinding).

## D10 — Text inputs keep their editing keys

**Convention:** editing keys are bound in the text-input area, so they win over global bindings there.

**Sources**
- Zed `default-windows.json:58-106`: `"context": "Editor"` → `"ctrl-c": "editor::Copy"`, `"ctrl-v": "editor::Paste"`, `"ctrl-z": "editor::Undo"`, `"ctrl-a": "editor::SelectAll"`. The docs say "`"context": "Editor"` - matches any editor (including inline inputs)", and the deeper node wins (D2).
- VS Code `when-clause-contexts.md`: "`textInputFocus` Any editor has focus" · "`inputFocus` Any text input area has focus (editors or text boxes)" · "`editorTextFocus`"; keybindings.md log example "matched editor.action.commentLine, when: editorTextFocus".
- VS Code `keybindingService.ts:177`: the service does not dispatch "a key in a contenteditable field" (comment, line 177).

**Divergence:** orca's global dispatcher skips editable targets entirely (`use-global-keybindings.ts:191` `if (isEditableTarget(input.target))`). It does not give way key by key.
**Confidence:** certain (Zed and VS Code).

## D11 — Keyboard handling in the UI process; the backend stores the file

**Convention:** matching runs in the renderer, and the main / server process owns the keybindings file.

**Sources**
- orca: the file lives in main, `src/main/keybindings/keybinding-file.ts:26` `join(homePath, '.orca', 'keybindings.json')`, while matching happens in the renderer, `src/renderer/src/app-shell/use-global-keybindings.ts:312`.
- t3code: the server owns `keybindingsConfigPath: join(stateDir, "keybindings.json")` (`apps/server/src/config.ts:142`) and watches it (`apps/server/src/keybindings.ts:548-569`). The web app matches (`apps/web/src/keybindings.ts`).
- VS Code: `keybindingService.ts` is a workbench (renderer) service dispatching from a window keydown listener (l.313).

**Divergence:** paseo keeps its overrides in the UI's own storage (AsyncStorage key `@paseo:keyboard-shortcut-overrides`, `use-keyboard-shortcut-overrides.ts:11`) and has no backend file.
**Confidence:** likely (orca and t3code agree; VS Code covers only the renderer side).

## D12 — A dedicated keybindings file with only the user's changes

**Convention:** a separate `keybindings.json` (or `keymap.json`) holding only the user's rules, layered over the built-in defaults. The file is watched and reloaded when edited. Invalid entries are skipped and reported.

**Sources and file shapes**
| App | File | Shape | Hot reload | Invalid entries |
|---|---|---|---|---|
| VS Code | `keybindings.json` | array of `{key, command, when, args}` rules | "The `keybindings.json` file is watched … editing it while VS Code is running will update the rules at run-time" | editor highlights "misleading keyboard shortcuts" (keybindings.md) |
| Zed | `~\AppData\Roaming\Zed/keymap.json` | array of `{context, bindings: {key: action}}` | not stated in key-bindings.md (unknown) | unknown |
| Claude Code | `~/.claude/keybindings.json` | object `{ $schema, bindings: [ {context, bindings: {key: action}} ] }` | "Changes to the keybindings file are automatically detected and applied without restarting" | warning in the debug log; "Claude Code ignores the whole binding" for a bad modifier; for an unknown action it "skips the binding and keeps any default binding" |
| t3code | `<stateDir>/keybindings.json` | array of `{key, command, when}` | `fs.watch(keybindingsConfigDir)` with debounce (`apps/server/src/keybindings.ts:566-569`) | "ignores invalid entries in runtime and reports them as issues" (`keybindings.test.ts:216`, kind `keybindings.invalid-entry`) |
| orca | `~/.orca/keybindings.json` | JSON object keyed by action id (root or `keybindings` section, plus platform overrides) | no watcher found by grep in `keybinding-service.ts` (only `reload()`, l.70) — hypothesis: reloaded on demand | diagnostics `Shortcut for "<id>" was ignored: …` (`keybinding-file.ts:167`) |
| paseo | AsyncStorage key (no file) | overrides object | n/a | validated read (`readValidatedJson`) |
| Windows Terminal | `settings.json` `keybindings` array | `{id, keys}` | not checked | not checked |
| WezTerm / kitty | main config (`keys` table / `map` lines) | — | not checked | not checked |

**Divergence:** Windows Terminal, WezTerm and kitty keep keys inside the main config.
**Confidence:** certain that a dedicated file is used (VS Code and Claude Code are independent; 6 of 9 apps). Certain for hot reload (VS Code docs, Claude Code docs, t3code source). Likely for "skip and report invalid entries" (Claude Code, t3code, orca).

## D13 — Default keymap table declared apart from command declarations

**Convention:** commands and their default keys are declared in separate places. Contributors (extensions or app parts) add keybinding rows.

**Sources**
- VS Code contribution-points.md: separate `contributes.commands` and `contributes.keybindings`; "Contributing a key binding will cause the Default Keyboard Shortcuts to display your rule".
- Zed: default keymaps are data files (`assets/keymaps/default-windows.json`) separate from action definitions in the crates.
- t3code `packages/shared/src/keybindings.ts:21` `DEFAULT_KEYBINDINGS`; paseo `packages/app/src/keyboard/keyboard-shortcuts.ts:1207` `DEFAULT_BINDINGS`; orca `src/shared/keybindings.ts:203` `KEYBINDING_DEFINITIONS`.

**Divergence:** orca puts the definition and the default key in one table row, keyed by action id. Its default keys are not a separate table.
**Confidence:** certain (VS Code and Zed).

## D14 — One window capture-phase keydown listener plus the terminal's pre-key hook

**Convention:** app shortcuts are caught by a window-level keydown listener. Inside xterm.js, `attachCustomKeyEventHandler` asks the same resolver whether to keep the key from the terminal.

**Sources**
- Capture-phase window listener: paseo `packages/app/src/hooks/use-keyboard-shortcuts.ts:365` `window.addEventListener("keydown", handleKeyDown, true)`; orca `use-global-keybindings.ts:312` `{ capture: true }`; vibe-kanban `packages/web-core/src/shared/hooks/useCommandBarShortcut.ts:30-31` "Use capture phase to intercept before other handlers (like Lexical editor)".
- VS Code `keybindingService.ts:313`: a window keydown handler calls `this._dispatch(keyEvent, …)` (capture or bubble not checked).
- Terminal hook: VS Code `terminalInstance.ts:1170-1177` (`softDispatch`); Wave `frontend/app/view/term/termwrap.ts:264-268` (delegates to `waveOptions.keydownHandler`); t3code `ThreadTerminalDrawer.tsx:745-758` `handleBeforeKey` returns false for terminal toggle/split/new shortcuts; paseo `terminal-emulator-runtime.ts:416`; orca `use-terminal-pane-lifecycle.ts:1082` and `xterm-bypass-policy.ts:15` ("intercept in attachCustomKeyEventHandler and return false").
- Why both: orca `xterm-bypass-policy.ts:158` says "returning false from attachCustomKeyEventHandler does not …" (comment truncated in my grep; not read in full). orca `use-global-keybindings.ts:107`: "Child handlers … share this window capture phase and fire first; bail if they already preventDefault'd".

**Divergence:** none in kind. VS Code's window listener phase was not verified.
**Confidence:** certain (paseo and orca for capture; VS Code and t3code for the terminal hook).

## D15 — Area detected from the focused element's ancestors

**Convention:** `closest()` on the event target or `document.activeElement` finds the area marker.

**Sources**
- paseo `packages/app/src/keyboard/focus-scope.ts`: `element.closest("[data-testid='terminal-surface']") || element.closest(".xterm")` → `"terminal"`.
- orca `src/renderer/src/lib/editable-target.ts:9-16`: "xterm.js focuses a hidden <textarea class="xterm-helper-textarea">" → checked before `isContentEditable`.
- t3code `apps/web/src/lib/terminalFocus.ts`: `activeElement.closest("[data-terminal-owner]")?.dataset.terminalOwner`.
- VS Code exposes the area as context keys (`terminalFocus` "An integrated terminal has focus", when-clause-contexts.md). How focus sets them was not checked.

**Divergence:** none.
**Confidence:** certain (three independent clones agree).

## D16 — Popups and menus take focus when opened

**Convention:** opening a menu or dialog moves focus into it, so its Escape and arrow keys apply there.

**Sources**
- WAI-ARIA APG menu-button pattern: "Enter: opens the menu and places focus on the first menu item." "(Optional) Down Arrow: opens the menu and moves focus to the first menu item."
- WAI-ARIA APG dialog-modal pattern: "When a dialog opens, focus moves to an element inside the dialog." "Escape: Closes the dialog."
- Zed key-bindings.md: contexts form a focus tree where the lower node wins (D2), so a focused popup's context is the deepest.

**Divergence:** none. (The APG menubar pattern URL returned 404 and was not read.)
**Confidence:** likely (APG is one authoritative source; Zed supports it only indirectly).

## Points where the convention argues against the decision

- **D8 (no sequences in v1), soft:** most surveyed apps (11 of 19) support sequences, and the agent CLIs hosted in our panes (Claude Code) ship default chords. Leaving them out of v1 is still in line with Windows Terminal, t3code and orca. The convention does suggest keeping the key-string format able to hold a space-separated sequence later, as VS Code, Zed and Claude Code all do.
- **D11, minor:** paseo keeps overrides in UI storage, not in a backend file. Most peers agree with the decision.
- **D2, framing:** VS Code, the most-copied keymap, does not use "deepest area wins". It uses mutually exclusive `when` clauses plus first match from the bottom. t3code copies VS Code. The decision follows Zed, and a source should be given for that choice.
- No decision is reversed by the conventions.

## Not found

- How VS Code dispatches on Windows with a Korean IME: `windowsKeyboardMapper.ts` could not be fetched (403/429). Only the docs' "virtual keys" statement was read.
- Whether Zed hot-reloads `keymap.json` (not in key-bindings.md) and how it reports invalid entries.
- Whether Windows Terminal, WezTerm and kitty hot-reload keys or report invalid entries (not checked).
- Presets in Wave, Warp and Ghostty (not checked). Warp and Codex sequence support remain unknown, as in the original survey.
- An official "reserved keys" statement for VS Code, Zed or Windows Terminal (absence was not proven with full coverage).
- The phase (capture or bubble) of VS Code's window keydown listener.
- The rest of orca `xterm-bypass-policy.ts:158` (why the terminal hook alone is not enough).
