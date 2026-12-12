# S68 TRD — keyboard shortcut system

- **Status:** version 1 · 2026-12-13 · canonical ADRs: ADR-0505 (amends ADR-0055) · ADR-0237 (chat Esc) · ADR-0484 (the one Modal) · ADR-0394 (human-only trust actions) · ADR-0398 (no migration before a format ships). Conventions are cited per decision as "conv Dn" = `docs/research/keybinding-system-conventions-2026-12-13.md` and "focus report" = `docs/research/terminal-focus-shortcuts-2026-12-06.md`.

## 1. Scope and relation to the PRD

This TRD designs how R1–R13 of `prd.md` are built and how AC1–AC9 are verified. It does not reopen the PRD or ADR-0505. Two additions the PRD leaves to the TRD:

- **Area list.** R1 lists global, tab bar, agent tree, slot, terminal, chat and popup/menu. R4 makes text inputs an area too, so `TextInput` joins the list. `ReferenceGraph` joins because its slot owns keys today (Enter/Space on a graph node) and every such handler moves into the keymap (ADR-0505 consequences).
- **How a key-run command learns its target.** Today a key runs a command with no arguments (`fireAndForget(id)`). Here the area chain gives the target (§4-5).

Out of scope, as in the PRD: a shortcut screen, sequences, presets, the larger default list (including terminal claims), OS-global hotkeys, plugin keys beyond the registration entry.

## 2. Module boundaries

| Process / module | Owns | Does not |
|---|---|---|
| **Frontend** (`src/`, per webview) | Key grammar, the default keymap (code, contributed by owner modules), area chain from DOM focus, matching and resolution, running commands, the three LLM commands `keybindings.list|set|reset` (registry commands with `help`, so the existing view-command bridge offers them on the bus), validation (key, area, command id), shadow and warning computation, key labels in menus and tooltips | Read or write the file directly |
| **Shell** (`src-tauri`) | The keybindings file: load at start, atomic write, compare-and-swap on `rev`, watch for hand edits, broadcast `keybindings:changed` to every webview. Two Tauri commands (`keybindings_get`, `keybindings_write`) | Interpret rows (no key grammar, no area or command vocabulary), declare bus commands for keys |
| **Daemon** | Delivers `keybindings.*` envelopes to the host window like any webview command | Know anything about keys or the file |
| agent · protocol · cli · other crates | — | No change |

Why the LLM commands are frontend commands and not `settings.*`-style shell declarations: the default rows (R2) and the command registry that row ids must name both live in the frontend (`src/commands/registry.ts`), and the responses must name shadowed defaults (R6, AC3), list effective rows (AC7) and offer id candidates (llm-command-conventions §1-3) — the shell holds none of that. ADR-0505 decisions 10–11 hold as written: the commands are on the existing bus, and the shell reads and writes the file. Consequence: they answer only while a window is loaded (the bridge's `UNSUPPORTED`, as for every webview command). Decision A1.

## 3. Data shape

### 3-1. The keybindings file

Path `<data root>/shell/config/keybindings.json`, next to `settings.json` (`DataLayout::shell_config_dir`). It holds only the user's rows, layered over the defaults (R9, conv D12):

```json
{
  "$version": 1,
  "bindings": [
    { "key": "ctrl+shift+y", "command": "tab.next", "area": "Global" },
    { "key": "ctrl+tab", "command": null, "area": "Global" },
    { "key": "ctrl+r", "command": null, "area": "Terminal" },
    { "key": "alt+1", "command": "tab.switch", "area": "Global", "args": { "view": "..." } }
  ]
}
```

- A row = `key` + `command` + `area` (+ `args`), the shape of VS Code, t3code and Claude Code rules (conv D1). `area` absent = `Global` (a VS Code rule without `when` applies everywhere). Writes always spell it.
- `command: null` = **unbind**: in that area the key does nothing in the app and reaches the focused element, and outer areas' rows for it are not reached (Zed docs: a `null` binding "disables all bindings that would match further up in the tree too"; Windows Terminal `unbound` "will pass to the underlying terminal"; Claude Code `"ctrl+s": null`; conv D4, D9). The same row is how a default is removed (R7) and how the terminal claims a key (R4).
- Order matters only among rows with the same key and area: the later one wins (conv D2). LLM writes keep at most one user row per (key, area); hand edits may hold more.
- `$version` exists so an older app refuses to overwrite a newer file (twin of `settings.json`). No migration or old-shape reader (ADR-0398).
- Unknown fields and rows the frontend cannot use are kept on every write (§6).

### 3-2. Shell ↔ frontend wire (ts-rs, `src-tauri/bindings`)

- `KeybindingsSnapshot { rev: number, file: KeybindingsFile, bindings: unknown[] }` — the answer of `keybindings_get` and `keybindings_write` and the payload of `keybindings:changed`. `bindings` are the file's rows as raw JSON (`serde_json::Value`, typed `unknown` through a `#[ts(type)]` override — ts-rs has no `serde-json-impl` feature here).
- `KeybindingsFile` = `ok` · `missing` · `newer` (`$version` above 1 — rows not applied) · `unusable` (not JSON, wrong top-level shape, over the size cap — rows not applied) · `unreadable` (IO failure — rows of the last good read stay applied).
- `keybindings_write { expectedRev, bindings }` → new snapshot, or a typed error: `Stale` (rev moved) · `Newer` · `Unreadable` · `Internal` (disk write failed). The frontend builds the whole new row list; the shell checks only that `bindings` is an array and the size cap.
- `rev` starts at 0 per shell start and goes up by 1 per effective change (own write or hand-edit reload) — the `settings` rule.

### 3-3. Key strings

- Lowercase, `+`-joined; modifiers `ctrl`, `alt`, `shift`, `meta` written in that order (today's `comboOf` order), then one key. Key names follow Zed's and VS Code's spelling: letters, digits, punctuation (`=`, `-`, `[`…), `up` `down` `left` `right` `escape` `enter` `tab` `space` `backspace` `delete` `home` `end` `pageup` `pagedown` `insert` `f1`–`f24` (Zed `default-windows.json` Terminal block: `up/down/pageup/pagedown/escape/enter`; conv D1).
- Input is canonicalized: any case and modifier order; aliases `esc`, `return`, `control`, `win`/`cmd`/`super` (= `meta`), `arrowup`… Shifted symbols are written with their base key (`shift+1`, not `shift+!`) — see §4-3.
- **A space is reserved for sequences** and refused in v1 with a message saying sequences are not supported yet (VS Code, Zed and Claude Code write chords space-separated; conv D8 soft point).

## 4. Resolution

### 4-1. Area kinds and their markers

Names are PascalCase, as Zed (`Editor`, `Terminal`) and Claude Code (`Global`, `Chat`) name contexts, and as the bus macro spells enum values (`SlotContentKind`).

| Area | Marker (existing unless noted) | Target arguments it gives (§4-5) |
|---|---|---|
| `Global` | always the outermost | — |
| `TabBar` | `[data-window-label]` (TabBar root) | `window` |
| `AgentTree` | `[data-agent-list]` | — |
| `Slot` | `.engram-slot-frame[data-slot-id]` | `slotId`, `viewId` (closest `[data-view-id]`, the tab canvas) |
| `Chat` | `[data-rich-live]` (RichSlot root) | `agentId` (`data-agent-id`) |
| `Terminal` | `.xterm` (also its helper textarea) | `agentId` (new `data-agent-id` on the TerminalSlot root) |
| `ReferenceGraph` | new marker on the graph canvas (`.rg-canvas`) | — |
| `Popup` | `[data-engram-overlay]` (slot menu, tree row menu, monitoring picker; **added** to the usage popup) | — |
| `TextInput` | the focused element is `input`, `textarea`, `select` or `isContentEditable`, and not inside `.xterm` | — |

Each marker carries a one-line promise comment pointing at the area table (implement binding "Reference"). Modal dialogs are not an area: the keymap is paused while one is up (§4-6).

### 4-2. The area chain

The chain is derived from the keydown's target (the focused element) by walking its ancestors and collecting markers, deepest first, then `Global` (paseo `focus-scope.ts`, orca `editable-target.ts`, t3code `terminalFocus.ts` — conv D15). DOM focus decides, not the shell's focused slot (PRD §5, conv D15). Two rules on top:

1. **A text input sits under the area that holds it.** When the target is a text input, the rows of its nearest enclosing area other than `Slot` (Chat, TabBar, AgentTree, Popup) are tried before `TextInput`'s own rows, and `TextInput` comes before every outer area. The chat input box resolves through `Chat → TextInput → Slot → Global`; an input directly in a slot (the settings slot) through `TextInput → Slot → Global`. This is Zed's `Owner > Editor` pattern: `"context": "AcpThread > Editor"` binds `enter` to `agent::Chat` at the editor's own depth, ahead of the editor's `Newline` (Zed `default-windows.json`; docs: "`X > Y` match if an ancestor in the tree matches X and this layer matches Y"). Without it the editing-key rows would hide the chat's Enter → send and the rename Enter → commit. Decision B4.
2. **An open popup holds the keys that fall outside any area.** While a popup is open in the window, a target that is the document body or the popup's owner control (the element that opened it) resolves as if it were inside that popup. This is the usage popup's rule today (`UsageSlot.tsx` closes on Esc when focus is in the popup, on its summary row, or nowhere).

### 4-3. Matching one keydown

In order, at both entry points (§4-6):

1. Paused (a Modal holds a pause) → do nothing.
2. IME composition (`event.isComposing || event.keyCode === 229`) → do nothing; the key reaches the element (MDN keydown_event; paseo `keyboard-ime.ts`; conv D6). This replaces the per-site checks in RichSlot and `interruptKey.ts`.
3. A bare modifier → do nothing.
4. AltGr (`getModifierState('AltGraph')` and the produced key is not a letter or digit) → text, do nothing (t3code `matchesShortcut`; orca: "AltGr surfaces as Ctrl+Alt on Windows/Linux; treat it as text").
5. Key candidates, t3code's rule (`apps/web/src/keybindings.ts` `shortcutKeyFromEvent` / `resolveEventKeys`): the produced letter when it is `a`–`z`; otherwise the physical code's character for digits and punctuation (`Digit1` → `1`, `Equal` → `=`), which makes `shift+1` match; otherwise the named key; and when the produced character is a non-Latin letter (Hangul `ㅛ` on `KeyY`), the physical letter too. So `ctrl+shift+y` matches in 한글 mode (R5, AC2) and a remapped Latin layout never matches two letters at once (conv D6).

### 4-4. Choosing the row

Walk the chain. In each area take that area's rows for the key candidates, **latest first** — user rows after defaults, and within the user rows the later one in the file (Zed "Precedence", conv D2). The first row that applies decides:

- an unbind row (`command: null`) → stop; the key is not consumed and reaches the element;
- a row whose command is registered, is not `humanOnly` when it is a user row (§7), and whose command `when` holds for this key context → run it and consume the key (`preventDefault` + `stopPropagation`), exactly one command (R3);
- a row whose command is unknown, or whose `when` is false → skipped; the next row (an older one in the same area, then outer areas) is tried. An unknown user row thus leaves the default for that key in place (Claude Code: an unknown action "skips the binding and keeps any default binding").

No area binds the key → nothing happens; the key reaches the element as normal input (R3). Repeated keydowns (key held) resolve like any other (VS Code and Zed fire on repeat; today's Ctrl+Tab does).

### 4-5. Running a key-run command

- **Target arguments.** The resolver fills `slotId`/`viewId`, `agentId` and `window` from the chain's areas (table §4-1; the deepest area wins a duplicate name), then lays the row's `args` over them. These are the argument names the commands already take from the LLM (`requireCoords` in `slotCommands.ts`, `agent.interrupt`'s `agentId`, `resolveWindow`), so a key and the LLM run the same handler with the same arguments ("a command acts on the slot that has focus", ADR-0505 decision 1). A command bound in an area that gives no target it needs fails like an LLM call without that argument (logged by `fireAndForget`; the key is consumed).
- **Key context.** `Command.when` becomes `when(ctx)` with `ctx` = the merged arguments, the key target and the matched area's element. It stays a UI gate read only by the keymap (`registry.run` never reads it). The run context gains the matched area element; only `runAsHuman` sets it (`run` drops it, as it drops `human`).
- **Widget commands.** Keys that act on one widget instance (send this chat input, commit this rename, close this popup, move in this picker, activate this graph node) become registry commands **without `help`** (window-only, not on the bus). The owning component provides the handler on its element while mounted; the command looks for a handler on the key target and its ancestors up to the matched area element. A handler found = `when` holds; none = the row is skipped and the key flows on. Clicks keep calling the component's functions directly.
- The chat interrupt row's condition (ADR-0237: streaming, not already interrupting, agent available, interrupt capability, no popup open) moves into `agent.interrupt`'s `when`: the chat root publishes whether a turn can be interrupted now, and the `when` also requires that no `[data-engram-overlay]` is open in the window. Key-shape checks (key, modifiers, IME) are the matcher's.

### 4-6. Entry points

- **One window capture-phase keydown listener per webview** (paseo `use-keyboard-shortcuts.ts`, orca `use-global-keybindings.ts`, vibe-kanban; conv D14), installed where `installKeybindings` is today (`App.tsx`, both routes). Capture runs before React's delegated handlers and before xterm's textarea listener. It skips events whose target is inside `.xterm`.
- **The terminal pre-key hook** — `attachCustomKeyEventHandler` on each TerminalSlot's xterm — resolves keys aimed at the terminal through the same resolver (VS Code `terminalInstance.ts`, Wave `termwrap.ts`, t3code, paseo, orca; conv D14). It returns `true` for anything but a non-composing keydown (paseo `terminal-emulator-runtime.ts`: `if (event.type !== "keydown" || event.isComposing) return true`), because xterm runs its own IME check only after this hook (focus report §3). On a consumed key it calls `preventDefault` and returns `false`, so neither xterm's encoder nor the textarea's `input` event sends it to the PTY (orca `xterm-bypass-policy.ts`). An unbound or unbind-row key returns `true` (AC5).
- **Modal pause.** `pauseKeybindings()` keeps its name, contract and single caller (the shared `Modal`, ADR-0484); both entry points check it first. Keys inside a modal stay the modal's own (R13).

### 4-7. Default rows in v1

Exactly today's keys, plus the text-input editing keys R4 names. No terminal claims (later topic).

| Area | Key | Command | Today's place |
|---|---|---|---|
| Global | `ctrl+tab` | `tab.next` | `BINDINGS` |
| Chat | `enter` | `chat.send` (widget; input box only) | RichSlot textarea |
| Chat | `escape` | `agent.interrupt` (when §4-5) | RichSlot root capture |
| TabBar · AgentTree | `enter` / `escape` | `rename.commit` / `rename.cancel` (widget; rename field only) | TabBar input · AgentList row div |
| Popup | `escape` | `popup.close` (widget) | picker, tree row menu, usage popup document listeners |
| Popup | `down` / `up` / `enter` | `popup.next` / `popup.previous` / `popup.choose` (widget; the picker provides them) | picker search input |
| ReferenceGraph | `enter` / `shift+enter`, `space` | `referenceGraph.activateNode` / `referenceGraph.focusNode` (widget; a focused node) | graph canvas |
| TextInput | `ctrl+a/c/v/x/z/y`, `ctrl+shift+z`; `left/right/up/down/home/end/pageup/pagedown` with none, `shift`, `ctrl`, `ctrl+shift`; `backspace`, `delete` with none and `ctrl`; `enter`, `shift+enter` | unbind (the input keeps them) | browser default |

The editing-key rows are Zed's `Editor` context bindings (`ctrl-c` → `editor::Copy` …) and VS Code's `textInputFocus` scoping expressed as unbind rows, because our inputs are native (conv D10). Defaults are code: each owner module registers its rows through one entry (`contributions.ts` side-effect imports, the entry a plugin would later use — R2, conv D13). A unit test asserts every default row names a registered command.

## 5. LLM commands

Frontend registry commands with `help` (so `offeredCommands` puts them on the bus); one host window answers each envelope (`view_commands.rs`). Names follow the file name (`keybindings.json`, VS Code and Claude Code) and do not collide with any registry or shell-table id. Usage lines go into `prompts/engram-help.md`.

**`keybindings.list`** — read. Args: `area?` (enum), `key?`, `command?` (exact id, or a prefix ending with a dot — the `settings.get` precedent), `changed?` (user rows only).
Answer: `rev`, `file` (§3-2 state), `rows` = the effective rows (a shadowed row is not listed), each `{ key, area, command | null, args?, user, shadows? }` where `shadows` names the command a user row hides in its area (`"tab.next"`, or `null` when it hides nothing), and `problems` = the file rows not applied, each `{ index, row, reason }` (§7). AC7. A filter that matches nothing returns empty `rows`; an unknown command id or area is an error with candidates.

**`keybindings.set`** — write. Args: `key`, `command?`, `unbind?` (exactly one of the two), `area?`, `args?` (a JSON object as text — the bus macro has no nested types).
- `area` omitted: binding → `Global`; unbinding → the one area where the key is bound now; bound in several → CONFLICT with those areas as candidates; bound nowhere → NOT_FOUND (an unbind that claims a key for a terminal must name `Terminal`).
- Writes one user row, replacing an earlier user row with the same key and area. Same as now → `changed: false`, no write.
- Answer: `rev`, `changed`, the row, `shadows` (what it hides in that area — AC3: `tab.next` for `ctrl+tab`), `deeper` (rows for the same key in areas that win over it where they apply, e.g. `TextInput` keeps `ctrl+c`), and `warnings`.
- **Warnings, not refusals** (no key is reserved — ADR-0505 decision 4; focus report §5 option A): when the row's area reaches terminals (`Global`, `Slot`, `Terminal`) and the key is in a family the TUIs use — `ctrl+<letter>`, `alt+<letter>`, `escape`, `shift+tab`, `tab`, `enter`, `f2`–`f4`, `f7`–`f9` (focus report §3 table) — the warning says terminals no longer receive that key and how to give it back (unbind it in `Terminal`). A key with no `ctrl`/`alt`/`meta` that types a character warns in any area that inputs and terminals there lose that character.
- Errors: malformed key, a space in the key, both or neither of `command`/`unbind`, `args` not a JSON object, unknown area → INVALID_ARGUMENT with the expected form and an example; unknown command id → NOT_FOUND with up to five close ids; a `humanOnly` command → CONFLICT naming the reason (§7); file `newer` or `unreadable`, or a second stale `rev` → CONFLICT (retry text as `settings.set`); disk write failed → INTERNAL.

**`keybindings.reset`** — write. Args: `key?`, `area?`, `command?`, `all?`. Removes every user row matching all given filters; `all: true` removes every user row (R8). No filter and no `all` → INVALID_ARGUMENT (`settings.reset` also has no implicit full reset). Answer: `rev`, `removed` rows, `restored` = the default rows now effective again (AC3). Nothing to remove → success with empty `removed`. A `command` filter naming an id that is neither registered nor in any user row → NOT_FOUND with candidates.

Error codes: a webview failure carries only `CONFLICT` and `NOT_FOUND` today (`WEBVIEW_ERROR_CODES`, `src-tauri/src/view_commands.rs`); anything else reaches the caller as `INTERNAL` + text. This design adds `INVALID_ARGUMENT` to that list so argument mistakes are typed as in `settings.set`. Decision B6. Response format: compact JSON objects (llm-command-conventions §4 leaves the form to main; webview commands return JSON).

## 6. Live update, hand-edit reload, concurrency

- **Write.** The host window builds the new row list from the snapshot it holds (raw rows kept verbatim except the ones the command replaces or removes) and calls `keybindings_write` with that snapshot's `rev`. The shell, under its IO lock, re-reads the file's version state, compares `rev`, writes atomically (temp → sync → rename, `engram-dashboard-base::file`), bumps `rev` and emits `keybindings:changed` with the snapshot to every webview (twin of `set_and_notify` and `TauriSettingsEvents`). On `Stale` the frontend pulls once, recomputes the same intent and writes again; a second `Stale` is CONFLICT to the caller.
- **Every window** (main and pop-outs) installs a keymap client like `settingsClient.install()` (`main.tsx`): listen first, then pull, apply a snapshot only when its `rev` is newer; the host applies its own write answer at once (R11, AC1).
- **Hand edits** are hot-reloaded (VS Code: "editing it while VS Code is running will update the rules at run-time"; Claude Code: "automatically detected and applied without restarting"; t3code `fs.watch` with debounce — conv D12). The shell watches the config folder for `keybindings.json`, debounces, re-reads under the IO lock, and when the bytes differ from what it last read or wrote, bumps `rev` and emits. Its own writes do not echo. The watcher is a new dependency (`notify` crate) — decision A4.
- Locks follow the settings order (IO → announce → state); no lock is held across the emit.
- A hand edit saved over the file after an LLM write wins on disk (last writer), as in VS Code; the next reload shows it.

## 7. Failure reporting

Per `docs/reference/failure-reporting-conventions.md`:

| Case | Who initiated | Where it shows |
|---|---|---|
| Bad argument, unknown command or area, ambiguous unbind, newer or unreadable file, stale twice, disk write failed | LLM (rule b) | Error reply with code, text and candidates (§5) + one log line. No band. |
| A file row skipped: unknown area, malformed key, unknown command, `humanOnly` command, not an object | nobody waits — hand edit or an app update that removed a command (rule c) | Shell log line at warn per reload (count, not row text); `keybindings.list` `problems` (rule e); a band in each window, shown while the loaded file has problems and closable, naming the count and pointing to the agent (rule c's lasting signal). The row stays in the file (ADR-0505 consequences). |
| File `newer` / `unusable` / `unreadable` at load or reload | rule c | Same band and log line; `list` `file`. `unusable`: the next write first copies the file aside to `keybindings.json.corrupt`, then writes fresh (twin of `settings.json`, `store.rs`), and its answer says so. `newer`: never overwritten. |
| A key-run command fails | a person pressed a key (rule a) | Today's `fireAndForget` warn line, unchanged (the key path adds no new failure surface). |

- **Human-only commands never run from user rows.** A user row naming a `humanOnly` command (today the `peers.*` trust actions) is skipped and reported, and `set` refuses it. Otherwise an agent — through `keybindings.set` or by writing the file it can reach — could put a trust action on Enter and have the person approve it while typing; `runAsHuman` would let it through (ADR-0394; CLAUDE.md "Block only the minimum" — this is a security hole). Default rows are code and may name them.
- The band is the one departure point to confirm with the user (decision B5): peers show invalid rows only in a log or in the file editor (Claude Code: debug-log warning; t3code: "reports them as issues"; VS Code: highlights in `keybindings.json`), while our rule c asks for a lasting signal. Default = rule c (the band), because a `docs/reference/` rule wins over peers (CLAUDE.md "Conventions first").

## 8. Display

- Wherever a command appears, its key is shown (R12, conv D7: VS Code "every UI representation of the command will now show the key binding"). The key shown is one that would run **that command in that place**: resolve each key that has a row for the command against the place's chain and keep the keys that land on it (ignoring `when`, which depends on the moment); show the first, deepest area first, latest row first.
- Places in v1: the slot right-click menu (chain of the slot it was opened on — its content root), the agent tree row menu (items that run a registered command carry its id; items that call a store directly show none), and the tab bar's tooltips (close, new tab, settings — chain `TabBar → Global`). Format: `Ctrl+Shift+Y`, `Esc`, `Enter`, `Up` right-aligned in menus and `Title (Ctrl+T)` in tooltips (VS Code). Key labels are not translated (VS Code's Korean UI keeps `Ctrl+Shift`).
- `Command.keybinding` (display-only, read by nobody, a second source of truth beside `BINDINGS`) is removed; `list()` drops it.

## 9. Migration of today's handlers

- `src/commands/keybindings.ts` — `BINDINGS`, `comboOf`, `isEditableTarget` and the document listener go; the resolver and window listener replace them; `pauseKeybindings` stays with the same export.
- Ctrl+Tab → Global default row; `tabCommands.ts` loses `keybinding: 'Ctrl+Tab'`.
- RichSlot Esc (`onRootKeyDownCapture` + `interruptKey.ts`) → Chat row `escape → agent.interrupt` with the §4-5 `when`; `interruptKey.ts` is deleted (its cases move to resolver and `when` tests); the root's `tabIndex={-1}` stays so the chat body can hold focus.
- RichSlot textarea Enter → Chat row `enter → chat.send`; Shift+Enter → TextInput unbind row (native newline); the textarea's `onKeyDown` and its `stopPropagation` go; its IME check moves to §4-3.
- TabBar rename Enter/Esc → TabBar rows `rename.commit`/`rename.cancel`; the input's `onKeyDown` goes; commit on blur stays.
- AgentList rename Enter/Esc (row-div `onKeyDown`) → AgentTree rows; the react-window delegation workaround goes with it (the window listener does not depend on React delegation).
- AgentList row menu document Esc → the menu takes focus on open, closes when focus leaves, Popup row `escape → popup.close`.
- AgentMonitoringPicker document Esc and input arrows/Enter → Popup rows; both listeners go; the input already takes focus.
- UsageSlot popup document Esc → gains `data-engram-overlay`, Popup row `escape → popup.close`; its body and summary-row cases are §4-2 rule 2; its focus-out and outside-press closing stay.
- SlotContextMenu → takes focus on open and returns it on close (WAI-ARIA APG menu button: "opens the menu and places focus on the first menu item"; conv D16), closes when focus leaves; Esc now closes it (new — today Esc does nothing there and must not interrupt the chat, which still holds).
- ReferenceGraphSlot canvas Enter/Shift+Enter/Space → ReferenceGraph rows; `onCanvasKeyDown` goes; `nodeKeyAction`'s mapping becomes the default rows.
- `useScrollFollow` up-key listener — **stays**: it consumes nothing and only reads the scroll intent of keys the browser scrolls with; it is not a shortcut.
- `Modal` and the PC-link dialogs' `onKeyDown` (`EditPcDialog`, `AddPcDialog`, `ApprovalPopup`, `ConfirmDialog`) — **stay**: the keymap is paused under a modal (R13, ADR-0484).

## 10. Test plan

qa binding run table: Rust source + frontend → **full regression** (three CI jobs locally) + **GUI measurement**. No claude/codex lane path is touched; no free `#[ignore]` lane applies.

| What | By |
|---|---|
| Key grammar (canonical form, aliases, space refused), event → candidates (Latin, `KeyY` with Hangul, `shift+1`, AltGr, keyCode 229, bare modifier) | vitest, keymap units |
| Chain derivation from DOM fixtures (chat body, chat input, xterm helper textarea, rename inputs, settings input, popup with body or owner focus) | vitest + jsdom |
| Resolution: depth, latest row wins, unbind stops outer areas, `when` false and unknown command fall through, user `humanOnly` skipped, target-argument filling, pause | vitest |
| `keybindings.list/set/reset`: shadow naming (AC3), `deeper`, warnings, candidates, unbind area resolution, `Stale` retry then CONFLICT, `problems` | vitest with a fake store IPC (the `SettingsIpc` seam pattern) |
| Keymap client: listen-then-pull, rev ordering, write answer applied | vitest (twin of `settingsClient.test.ts`) |
| Terminal hook: consumed key returns false and prevents default; unbound, composing and non-keydown return true | `TerminalSlot.test.tsx` |
| Migrated components: chat Enter/Shift+Enter/Esc (incl. popup open), rename Enter/Esc in tab bar and tree, picker keys, usage popup Esc, slot menu focus and Esc, graph keys; menu and tooltip key labels | existing component tests updated (`keybindings.test.ts`, `interruptKey.test.ts` cases moved, `SlotContextMenu.test.tsx`, `slotMenu.test.ts`) |
| Every default row names a registered command | vitest |
| Shell store: missing, newer (writes refused), unusable (copy aside on write), unreadable, size cap, atomic write, stale `rev`, unknown fields kept, reload on external change, no echo of own writes | `cargo test -p engram-dashboard --test lib_unit` (model: `settings/tests.rs`) |
| ts-rs bindings in sync | `lib_unit` export + CI gate |
| `INVALID_ARGUMENT` advertised for webview commands | `cargo test -p engram-dashboard --test layout_commands` |
| AC1, AC3–AC9 in the real app | GUI measurement (debug build, isolated data folder): `engram` CLI for set/list/reset; CDP `Input.dispatchKeyEvent` with focus in a shell-backend terminal, the chat input, the agent tree, a pop-out window; restart for AC6 (settings file bytes unchanged); a hand edit of the file for reload and the problems band; screenshots for AC8 |
| AC2 (Windows Korean IME, 한글 mode; Enter during composition) | cannot be driven by CDP — row added to `docs/unverified-tests.md` when U5 lands (qa binding "User checklist") |

## 11. Implementation units

Units that touch the same file go in order; build and tests are green at the end of each.

1. **U1 Shell store** — new `src-tauri/src/keybindings/` (store, service, watcher, tests), `src-tauri/src/commands/keybindings.rs`, `lib.rs` (load before the builder, enable writes in setup, handler lines, watcher start), `Cargo.toml` (+`notify`), `view_commands.rs` (+`INVALID_ARGUMENT`), generated `bindings/*.ts`.
2. **U2 Frontend keymap core** — new keymap module (grammar, candidates, areas and chain, resolver, defaults entry, labels), keymap client + install in `main.tsx`, `keybindings.ts` rewritten (listener; `pauseKeybindings` kept), `registry.ts` (`when(ctx)`, area in run context, `keybinding` removed), `dispatch.ts`, `tabCommands.ts` (Ctrl+Tab row), widget-handler seam, band for file problems (`NoticeOverlay` + `en.ts`/`ko.ts`). After U1.
3. **U3 LLM commands** — `keybindings.list/set/reset` + `contributions.ts` + `prompts/engram-help.md`. After U2.
4. **U4 Terminal** — `TerminalSlot.tsx` hook + `data-agent-id`. After U2; parallel to U3.
5. **U5 Chat** — `RichSlot.tsx`, `interruptKey.ts` (deleted) and its test, `agent.interrupt`'s `when`, `chat.send`. After U2; parallel to U3/U4.
6. **U6 Graph** — `ReferenceGraphSlot.tsx` + rows. After U2; parallel.
7. **U7 Rename** — `TabBar.tsx`, `AgentList.tsx` (rename). After U2.
8. **U8 Popups** — `AgentMonitoringPicker.tsx`, `UsageSlot.tsx`, `SlotContextMenu.tsx`, `AgentList.tsx` row menu. After U7 (AgentList).
9. **U9 Display** — `SlotContextMenu.tsx`/`slotMenu.ts`, `AgentList.tsx` row menu, `TabBar.tsx` tooltips. After U8.

Before coding, the decisions later work relies on are written as ADRs after PRD+TRD review (implement binding): at least the area list and chain rules (§4-1, §4-2), unbind semantics (§3-1), the frontend-hosted commands (§2), and human-only rows (§7).

## 12. Decisions

### Ask before implementing

- **A1** LLM commands are frontend registry commands on the bus via the view-command bridge; the shell only stores the file (two Tauri commands) — not shell-table twins of `settings.*`. Basis: defaults and command ids are frontend-owned (R2, `src/commands/registry.ts`); webview bus precedent `referenceGraph.show`; conv D11 (orca, t3code: renderer matches, backend stores). Cost: commands answer only while a window is loaded.
- **A2** File shape `{"$version":1,"bindings":[{key, command|null, area, args?}]}` at `<data root>/shell/config/keybindings.json`. Basis: rule arrays of VS Code and t3code, Claude Code's `bindings` object (conv D12), `settings.json`'s `$version`; `null` unbind from Zed and Claude Code (conv D4).
- **A3** Area names `Global`, `TabBar`, `AgentTree`, `Slot`, `Terminal`, `Chat`, `ReferenceGraph`, `Popup`, `TextInput` (PascalCase as Zed and Claude Code contexts and the bus enum spelling). `AgentTree` matches the UI's "Agent tree"; `Popup` is distinct from the product's "Pop out" (`slot.popout`). Two kinds beyond the PRD list (§1).
- **A4** Hand edits hot-reloaded by a file watcher, adding the `notify` crate to the shell. Basis: VS Code docs, Claude Code docs, t3code `fs.watch` (conv D12). Alternative without a dependency: re-read on window focus (no peer source found — convention unverified).

### Ask at the closing report

- **B1** An unbind row both removes a default and keeps the key for the focused element; a terminal claim is an unbind in `Terminal`. Basis: Zed `null`, Windows Terminal `unbound`, Claude Code `null` (conv D4, D9). Alternative: VS Code's `-command` removal plus a separate send-to-terminal action.
- **B2** `set` warns, never refuses, for TUI key families in areas reaching terminals and for plain printable keys anywhere. Basis: focus report §5 option A, ADR-0505 decision 4.
- **B3** Text-input editing keys = default unbind rows in `TextInput` (list §4-7). Basis: R4, Zed `Editor` context, VS Code `textInputFocus` (conv D10).
- **B4** The area holding a text input outranks `TextInput`'s rows (§4-2 rule 1). Basis: Zed `AcpThread > Editor` `enter → agent::Chat` (`default-windows.json`).
- **B5** File problems shown on a closable band in every window, besides the log and `list`. Basis: failure-reporting rule c; peers show them only in a log or the editor (Claude Code, t3code, VS Code).
- **B6** `INVALID_ARGUMENT` added to `WEBVIEW_ERROR_CODES` (advertised for every webview command). Basis: `settings.set` types format errors; today they would be `INTERNAL` + text.
- **B7** An unusable file is ignored and copied aside on the next write. Basis: `settings.json` (`src-tauri/src/settings/store.rs`).
- **B8** Graph Enter/Space move into the keymap (ADR-0505 "every key handler … moves"). Alternative: keep them as the node's own activation keys.
- **B9** Slot right-click menu and tree row menu take focus, close when focus leaves, and close on Esc (the slot menu's Esc is new). Basis: WAI-ARIA APG menu button and dialog patterns (conv D16); `UsageSlot.tsx` focus-out close.
- **B10** Human-only commands never run from user rows, and `set` refuses them. Basis: ADR-0394; CLAUDE.md "Block only the minimum" (security).
- **B11** Window-only command names `chat.send`, `rename.commit`, `rename.cancel`, `popup.close`, `popup.next`, `popup.previous`, `popup.choose`, `referenceGraph.activateNode`, `referenceGraph.focusNode` (checked against registry and shell-table ids; visible to the LLM in `list`).
- **B12** Key labels `Ctrl+Shift+Y` in menus, `Title (Ctrl+T)` in tooltips, untranslated. Basis: VS Code.

### Main decided

- **C1** Key grammar and spelling (§3-3); a space is refused and reserved for sequences. Basis: Zed `default-windows.json`, VS Code keybindings.md (conv D1, D8).
- **C2** Event → key candidates by t3code's rule; AltGr is text. Basis: t3code `apps/web/src/keybindings.ts`, orca `src/shared/keybindings.ts` (conv D6).
- **C3** One central IME guard at both entry points. Basis: MDN, paseo (conv D6).
- **C4** Window capture listener + xterm pre-key hook resolving terminal-target keys; hook ignores non-keydown and composing events and prevents default on consume. Basis: paseo, orca, VS Code, Wave, t3code (conv D14).
- **C5** Chain from the focused element's ancestors with existing markers; DOM focus, not the shell's focused slot. Basis: paseo, orca, t3code (conv D15); PRD §5.
- **C6** Open popup takes body and owner focus (§4-2 rule 2). Basis: `UsageSlot.tsx`.
- **C7** Latest applicable row decides; unknown-command and `when`-false rows fall through. Basis: Zed precedence (conv D2), Claude Code unknown action.
- **C8** Key-run commands get target arguments from the chain under the LLM argument names; row `args` win. Basis: ADR-0505 decision 1; `slotCommands.ts` `requireCoords`.
- **C9** `when(ctx)` and an element-scoped handler for widget commands. Basis: `registry.ts` (`when` is the keymap's UI gate); VS Code context keys set by widgets.
- **C10** Repeated keydowns fire. Basis: VS Code, Zed; today's Ctrl+Tab.
- **C11** `pauseKeybindings` unchanged. Basis: ADR-0484.
- **C12** `Command.keybinding` removed; display reads the keymap. Basis: `registry.ts` (unread field).
- **C13** Defaults are code, registered through one entry by owner modules; a test checks their ids. Basis: R2, conv D13.
- **C14** `set` area defaults to `Global`; unbind without area picks the single bound area, else CONFLICT with candidates. Basis: llm-command-conventions §1-3.
- **C15** `reset` needs a filter or `all`. Basis: `settings.reset`.
- **C16** `list` returns effective rows; user rows name what they shadow. Basis: AC7, R6.
- **C17** Whole-list compare-and-swap on `rev`, one automatic retry; rows kept raw. Basis: `settings` rev; ADR-0505 consequence (unknown rows stay in the file).
- **C18** A file row without `area` = `Global`. Basis: VS Code rule without `when`.
- **C19** Usage popup gains the existing overlay marker. Basis: `interruptKey.ts` `OVERLAY_SELECTOR`.

## 13. Risks

- PRD risks stand (xterm.js 6.1 kitty protocol under `^6.0.0`; xterm#6065 under the Korean IME; WebView2 accelerators; two notions of focus; popups not taking focus).
- **The old focus guard is gone by design.** A user row in `Global` now fires inside terminals and inputs; a careless plain-key binding breaks typing. Only a warning protects it (B2).
- **Focus often sits on the body** after clicks on non-focusable places (tree rows, tabs): then only `Global` rows apply, and a slot command bound in `Global` has no slot to act on.
- **No window, no commands.** With the UI not loaded (tray-only start) the three commands are not advertised; an agent gets the bridge's `UNSUPPORTED` or `UNKNOWN_COMMAND`.
- **Agents can write the file directly**, bypassing validation. Bad rows are skipped and reported; the security case is closed by B10.
- **Watcher behaviour on Windows**: editors that save by replace or rename, or a data folder on a network drive, may deliver odd or no events; the debounce and byte comparison absorb duplicates, a missed event leaves the change for the next reload or restart.
- **Capture order shift.** Moving from document bubble to window capture means component handlers can no longer shield keys with `stopPropagation`; any key handler left outside §9 must be found during review.
- **IME-held modifiers.** When the IME is mid-composition, the first modified key may arrive as keyCode 229 and is ignored by design (R5); AC2 measures the 한글-mode case by hand.
- **Focus return after menus** now taking focus may land somewhere unexpected if the opener left the DOM; return falls back to the slot's area container (`keepFocusInSlot`).

Reference: none — the file and its two Tauri commands stay inside the app process, the new bus names are webview commands on the existing bridge, and the daemon learns nothing (`docs/reference/architecture.md` unchanged).

## Review record
