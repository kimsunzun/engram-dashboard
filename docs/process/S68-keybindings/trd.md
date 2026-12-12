# S68 TRD — keyboard shortcut system

- **Status:** version 5 · 2026-12-13 · canonical ADRs: ADR-0505 (amends ADR-0055) · ADR-0237 (chat Esc) · ADR-0244 (one interrupt per turn) · ADR-0484 (the one Modal) · ADR-0394 (human-only trust actions) · ADR-0398 (no migration before a format ships). Conventions are cited per decision as "conv Dn" = `docs/research/keybinding-system-conventions-2026-12-13.md` and "focus report" = `docs/research/terminal-focus-shortcuts-2026-12-06.md`.

## 1. Scope and relation to the PRD

This TRD designs how R1–R13 of `prd.md` are built and how AC1–AC9 are verified. It does not reopen the PRD or ADR-0505. It fixes the area names the PRD's R1 lists (§4-1) and decides how a key-run command learns its target: today a key runs a command with no arguments (`fireAndForget(id)`); here the area chain gives the target (§4-5).

Behaviour that changes on purpose, recorded here so "unchanged" in R13 is not read too widely: Ctrl+Tab now also switches tabs while focus is in a terminal or a text input (ADR-0505 decision 3; xterm.js 6.0.0 sends those panes only a plain Tab for it — focus report §3), the slot right-click menu now closes on Esc, and modifier variants of these keys that §4-7 does not list — combinations of two or more modifiers and omitted single-modifier variants such as the picker's Alt+Down — stop doing what they did.

Out of scope, as in the PRD: a shortcut screen, sequences, presets, the larger default list (including terminal claims), OS-global hotkeys, plugin keys beyond the registration entry.

## 2. Module boundaries

| Process / module | Owns | Does not |
|---|---|---|
| **Frontend** (`src/`, per webview) | Key grammar, the default keymap (code, contributed by owner modules), area chain from DOM focus, matching and resolution, running commands, the three LLM commands `keybindings.list` / `set` / `reset` (registry commands with `help`, so the existing view-command bridge offers them on the bus), **all row validation and its reporting** (key, area, command id, human-only), shadow and warning computation, key labels in menus and tooltips, the in-window notices of §7 | Read or write the file directly |
| **Shell** (`src-tauri`) | The keybindings file: load at start, atomic write, compare-and-swap on `rev` and on the file's bytes, watch for hand edits, broadcast `keybindings:changed` to every webview, log file-level states (missing, newer, unusable, unreadable, write failures). Two Tauri commands (`keybindings_get`, `keybindings_write`) | Interpret rows (no key grammar, no area or command vocabulary, no row problems), declare bus commands for keys |
| **Daemon** | Delivers `keybindings.*` envelopes to the host window like any webview command | Know anything about keys or the file |
| agent · protocol · cli · other crates | — | No change |

Why the LLM commands are frontend commands and not `settings.*`-style shell declarations: the default rows (R2) and the command registry that row ids must name both live in the frontend (`src/commands/registry.ts`), and the responses must name shadowed defaults (R6, AC3), list effective rows (AC7) and offer id candidates (llm-command-conventions §1-3) — the shell holds none of that. ADR-0505 decisions 10–11 hold as written: the commands are on the existing bus, and the shell reads and writes the file. Consequence: they answer only while a window is loaded (the bridge's `UNSUPPORTED`, as for every webview command), so a tray-only session cannot list, set or reset until a window loads. Decision A1.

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
    { "key": "ctrl+enter", "command": null, "area": "Chat > TextInput" }
  ]
}
```

- A row = `key` + `command` + `area` (+ `args`, a JSON object), the shape of VS Code, t3code and Claude Code rules (conv D1). `area` absent = `Global` (a VS Code rule without `when` applies everywhere). Writes always spell it.
- `command: null` = **unbind**: in that area the key does nothing in the app and reaches the focused element, and outer areas' rows for it are not reached (Zed docs: a `null` binding "disables all bindings that would match further up in the tree too"; Windows Terminal `unbound` "will pass to the underlying terminal"; Claude Code `"ctrl+s": null`; conv D4, D9). The same row is how a default is removed (R7) and how the terminal claims a key (R4).
- Order matters only among rows with the same key and area: the later one wins (conv D2). LLM writes keep at most one user row per (key, area); hand edits may hold more.
- `$version` exists so an older app refuses to overwrite a newer file (twin of `settings.json`). No migration or old-shape reader (ADR-0398).
- Unknown fields and rows the frontend cannot use are kept on every write (§6).

### 3-2. Shell ↔ frontend wire (ts-rs, `src-tauri/bindings`)

- `KeybindingsSnapshot { rev: number, file: KeybindingsFile, bindings: unknown[] }` — the answer of `keybindings_get` and `keybindings_write` and the payload of `keybindings:changed`. `bindings` are the file's rows as raw JSON (`serde_json::Value`, typed `unknown` through a `#[ts(type)]` override — ts-rs has no `serde-json-impl` feature here).
- `KeybindingsFile` = `ok` · `missing` · `newer` (`$version` above 1 — rows not applied) · `unusable` (not JSON, wrong top-level shape, over the size cap — rows not applied) · `unreadable` (IO failure — rows of the last good read stay applied).
- `keybindings_write { expectedRev, bindings }` → new snapshot, or a typed error: `Stale` (rev moved, or the file on disk changed since the shell last read or wrote it — §6; `rev` is compared first, also for a confirmation) · `Newer` · `Unreadable` · `Internal` (disk write failed). The frontend builds the whole new row list; the shell checks only that `bindings` is an array and the size cap.
- `rev` starts at 0 per shell start and goes up by 1 per effective change (own write or reload) — the `settings` rule.

### 3-3. Key strings

- Lowercase, `+`-joined; modifiers `ctrl`, `alt`, `shift`, `meta` written in that order (today's `comboOf` order), then one key. Key names follow Zed's and VS Code's spelling: letters, digits, punctuation (`=`, `-`, `[`…), `up` `down` `left` `right` `escape` `enter` `tab` `space` `backspace` `delete` `home` `end` `pageup` `pagedown` `insert` `f1`–`f24` (Zed `default-windows.json` Terminal block: `up/down/pageup/pagedown/escape/enter`; conv D1).
- Input is canonicalized: any case and modifier order; aliases `esc`, `return`, `control`, `win`/`cmd`/`super` (= `meta`), `arrowup`… Shifted symbols are written with their base key (`shift+1`, not `shift+!`) — see §4-3.
- **A space is reserved for sequences** and refused in v1 with a message saying sequences are not supported yet (VS Code, Zed and Claude Code write chords space-separated; conv D8 soft point).

## 4. Resolution

### 4-1. Area kinds, their elements and the values read from them

Names are PascalCase, as Zed (`Editor`, `Terminal`) and Claude Code (`Global`, `Chat`) name contexts. `<Owner> > TextInput` is Zed's `Parent > Editor` form (docs: "`X > Y` to match if an ancestor in the tree matches X and this layer matches Y").

| Area value | Area element (marker) | Target values read (§4-5) |
|---|---|---|
| `Global` | the document; always the outermost | — |
| `TabBar` | TabBar root, `[data-window-label]` | `window` = that attribute |
| `AgentTree` | `[data-agent-list]` | — |
| `Slot` | `.engram-slot-frame[data-slot-id]` | `slotId` = the frame's `data-slot-id`; `viewId` = the closest `[data-view-id]` above the frame (the tab canvas, `WindowLayout.tsx`). Every slot command takes the frame it is in, as the slot menu does today (`slotCommands.ts` — no `hideOn` on close, pop out, split). Only commands that place content (flag `placesContent`: `slot.assignRunningAgent`, `slot.fill.*`, `slot.createAgentHere`) treat a frame that is not a content slot (`isContentSlot`, `selectOpenTarget.ts`; the frame gains a marker of it, `LayoutLeaf.tsx`) as no target, so the focused-slot fallback of §4-5 applies, as a click there does not move the ring (ADR-0066). The menus place these differently — `slot.fill.*` appear only in the empty-slot menu, `slot.createAgentHere` is in no menu (ADR-0067), and only `slot.assignRunningAgent` carries the control-slot `hideOn` (`slotContentCommands.ts`) — the keymap follows `isContentSlot`, not the menus' per-kind lists: a user `slot.fill.usage` key pressed in an agent slot swaps that slot's content, which the bus can already do |
| `Chat` | RichSlot root, `[data-rich-live]` | `agentId` = the root's `data-agent-id` |
| `Terminal` | `.xterm` (its helper textarea included) | `agentId` = `data-agent-id` on the TerminalSlot root (new attribute; the root is an ancestor of `.xterm`, read with `closest`) |
| `ReferenceGraph` | the graph canvas; today it has only the style class `.rg-canvas`, so it gains a data marker and the area does not hang on a class | — |
| `Popup` | `[data-engram-overlay]` (slot menu, tree row menu, monitoring picker; **added** to the usage popup) | — |
| `TextInput` | the target itself when it is `input`, `textarea`, `select` or `isContentEditable`, and not inside `.xterm` | — |
| `Chat > TextInput` · `TabBar > TextInput` · `AgentTree > TextInput` · `Popup > TextInput` | not a marker of its own: a `TextInput` whose nearest enclosing area other than `Slot` is that owner | — |

Each marker carries a one-line promise comment pointing at the area table (implement binding "Reference"). Modal dialogs are not an area: the keymap is paused while one is up (§4-6).

### 4-2. The area chain

The chain is derived from the keydown's target (the focused element) by walking its ancestors and collecting markers, deepest first, then `Global` (paseo `focus-scope.ts`, orca `editable-target.ts`, t3code `terminalFocus.ts` — conv D15). DOM focus decides the area, not the shell's focused slot (PRD §5, conv D15). Two rules on top:

1. **Text inputs are deeper than the area that holds them.** For a text input the chain is `<Owner> > TextInput → TextInput → <Owner> → …outer areas`, where Owner is its nearest enclosing area other than `Slot`; without such an owner it is `TextInput → Slot → Global` (the settings slot). So the editing-key rows of `TextInput` beat every row of the enclosing area (a user `AgentTree` row on `delete` does not fire while renaming; a `Chat` row on `ctrl+a` does not fire in the chat box), and only rows declared for the owner's input — `Chat > TextInput` for send, `TabBar > TextInput` / `AgentTree > TextInput` for rename, `Popup > TextInput` for the picker — sit at the input's depth. This is Zed's layering: the `Editor` context is below its parent, and `"context": "AcpThread > Editor"` binds `enter` to `agent::Chat` at the editor's own depth (Zed `default-windows.json`). Decision B4.
2. **An open popup holds its own keys when they land outside it.** A popup registers when it opens (element, optional owner element, scope) and unregisters when it closes **and in its mount effect's cleanup** (the slot is closed or its content swapped while the popup is open); the most recently opened one counts. A key is **redirected** to that popup only when the `Popup` area itself has a row for it (default: Esc; `Popup > TextInput` rows such as the picker's up/down/enter do not count) and the target is the document body or inside the owner element (scope `owner` — the usage popup; today `UsageSlot.tsx` closes on Esc when `ownerRef.contains(activeElement)`, when focus is in the popup, or nowhere), or anywhere outside the popup (scope `window` — the monitoring picker, which has a backdrop and no focus trap, so Tab can leave it; today its document listener closes it on Esc from anywhere and handles no other key, `AgentMonitoringPicker.tsx`). A redirected key resolves through the `Popup` rows first, then the target's own chain; every other key resolves through the target's own chain as if no popup were open (so Enter in the chat after tabbing out of the picker still sends). The key context records the original target and the reason (`body`, `owner`, `window`). How a redirected key that finds no handler on the popup element resolves is open — decision A5.

### 4-3. Matching one keydown

In order, at both entry points (§4-6):

1. Paused (a Modal holds a pause) → do nothing.
2. IME composition → do nothing; the key reaches the element. The rules run in this order, the first that applies decides (MDN keydown_event; paseo `keyboard-ime.ts`; conv D6):
   1. `event.isComposing`, or the window's composition flag is open → text. The flag is set on `compositionstart` and cleared on `compositionend`, on `focusin`/`focusout`, and on any keydown with `isComposing` false and `keyCode` not 229 — so an input that unmounts mid-syllable (a virtualized tree row, a chat box disabled when the agent exits, an emptied slot, a switched tab) cannot leave it stuck.
   2. `keyCode 229` with ctrl, alt or meta held → a key, matched from `event.code` (the AC2 chord: an idle Korean IME may report Ctrl+Shift+Y as `229` with `code` `KeyY` — cf. xterm.js#6065).
   3. `keyCode 229` whose `code` is a non-character key (Escape, Enter, Tab, arrows, F-keys) → a key matched from `code`, if the U2 measurement shows WebView2 reporting them so (xterm.js#6065 reports Esc dropped under the Korean IME); otherwise text.
   4. Any other `keyCode 229` (an unmodified character key) → text: its keydown precedes `compositionstart` of a new syllable and belongs to the IME.

   U2 starts by measuring rules 2 and 3 (§10). This replaces the per-site checks in RichSlot and `interruptKey.ts`.
3. A bare modifier → do nothing.
4. AltGr (`getModifierState('AltGraph')` and the produced key is not a letter or digit) → text, do nothing (t3code `matchesShortcut`; orca: "AltGr surfaces as Ctrl+Alt on Windows/Linux; treat it as text").
5. Key candidates, t3code's rule (`apps/web/src/keybindings.ts` `shortcutKeyFromEvent` / `resolveEventKeys`): the produced letter when it is `a`–`z`; otherwise the physical code's character for digits and punctuation (`Digit1` → `1`, `Equal` → `=`), which makes `shift+1` match; otherwise the named key; and when the produced character is a non-Latin letter (Hangul `ㅛ` on `KeyY`), the physical letter too. So `ctrl+shift+y` matches in 한글 mode (R5, AC2) and a remapped Latin layout never matches two letters at once (conv D6).

### 4-4. Choosing the row

Walk the chain. In each area take that area's rows for the key candidates, **latest first** — user rows after defaults, and within the user rows the later one in the file (Zed "Precedence", conv D2). The first row that applies decides:

- an unbind row (`command: null`) → stop; the key is not consumed and reaches the element;
- a row whose command is registered, is not `humanOnly` when it is a user row (§7), and whose command `when` holds for this key context → run it and consume the key (`preventDefault` + `stopPropagation`), exactly one command (R3);
- a row whose command is unknown, or whose `when` is false → skipped; the next row (an older one in the same area, then outer areas) is tried. An unknown user row thus leaves the default for that key in place (Claude Code: an unknown action "skips the binding and keeps any default binding").

No area binds the key → nothing happens; the key reaches the element as normal input (R3). Repeated keydowns (key held) resolve like any other (VS Code and Zed fire on repeat; today's Ctrl+Tab does); the key context carries `repeat` for the one command that refuses it (§4-5).

### 4-5. Running a key-run command

- **Target arguments.** The resolver fills `slotId`/`viewId`, `agentId` and `window` from the chain's areas (table §4-1; the deepest area wins a duplicate name), then lays the row's `args` over them. These are the names the commands already take from the LLM (`requireCoords` in `slotCommands.ts`, `agent.interrupt`'s `agentId`, `resolveWindow`), so a key and the LLM run the same handler with the same arguments. **When the chain gives no slot target** (focus on a tab head or the body; or, for a `placesContent` command, a control slot such as the agent tree — §4-1), `slotId`/`viewId` come from the shell's focused slot of this window (`viewStore` `focusedSlotId` and the active view) — ADR-0505 decision 1, "a command acts on the slot that has focus". The area itself is still decided by DOM focus.
- **Key context.** `Command.when` becomes `when(ctx)` with `ctx` = the merged arguments, the key target (the original one for a redirected key), the matched area's element, `repeat` and the redirect reason. It stays a UI gate read only by the keymap (`registry.run` never reads it). The run context gains the same key context; only `runAsHuman` sets it (`run` drops it, as it drops `human`).
- **Widget commands.** Keys that act on one widget instance (send this chat input, commit this rename, close this popup, move in this picker, activate this graph node) become registry commands **without `help`** (window-only, not on the bus). The owning component provides the handler on its element while mounted. The command looks for a handler on the key target and its ancestors up to the matched area element; **for a redirected key it looks on the popup element only**. A handler found = `when` holds; none = the row is skipped and the key flows on. The handler receives the key context: the usage popup's `popup.close` keeps today's `onClose(false)` when the redirect reason is `owner` and `onClose(true)` otherwise. The picker provides `popup.close` on its popup element and `popup.next/previous/choose` on its search input, so a redirected Enter never chooses. Clicks keep calling the component's functions directly.
- **Chat interrupt.** The row's condition (ADR-0237: not a repeat, streaming, not already interrupting, agent available, interrupt capability, no popup open) moves into `agent.interrupt`'s `when`: the chat root publishes whether a turn can be interrupted now, and the `when` also requires `!repeat` (a held Esc whose first press closed a menu must not interrupt — ADR-0244) and no `[data-engram-overlay]` open in the window. Key-shape checks (key, modifiers, IME) are the matcher's. ADR-0237's `defaultPrevented` exception (a Radix layer takes Esc first) guards nothing today — only `@radix-ui/react-scroll-area` is imported; a Radix dismissable layer adopted later gets the Popup marker.
- **Failure.** A key-run command that throws or rejects shows an in-window notice (§7), unless the command declares that failure expected: `quietKeyFailures` is a predicate over the error, and today only `agent.interrupt` has one, matching only the refusal ADR-0237 names (an Esc before the turn opens, refused by the transport) — that stays a warn line. Any other failure of the same command, such as a missing `agentId` (a `Global` row on `agent.interrupt` pressed in the agent tree), still shows the band. A failure on a repeated keydown updates the band already shown for that key and command instead of adding one. A skipped row is not a failure.

### 4-6. Entry points

- **One window capture-phase keydown listener per webview** (paseo `use-keyboard-shortcuts.ts`, orca `use-global-keybindings.ts`, vibe-kanban; conv D14), installed where `installKeybindings` is today (`App.tsx`, both routes). Capture runs before React's delegated handlers and before xterm's textarea listener. It skips events whose target is inside `.xterm`.
- **The terminal pre-key hook** — `attachCustomKeyEventHandler` on each TerminalSlot's xterm — resolves keys aimed at the terminal through the same resolver (VS Code `terminalInstance.ts`, Wave `termwrap.ts`, t3code, paseo, orca; conv D14). It returns `true` for anything but a non-composing keydown (paseo `terminal-emulator-runtime.ts`: `if (event.type !== "keydown" || event.isComposing) return true`), because xterm runs its own IME check only after this hook (focus report §3). On a consumed key it calls `preventDefault` and returns `false`, so neither xterm's encoder nor the textarea's `input` event sends it to the PTY (orca `xterm-bypass-policy.ts`). An unbound or unbind-row key returns `true` (AC5).
- **Modal pause.** `pauseKeybindings()` keeps its name, contract and single caller (the shared `Modal`, ADR-0484); both entry points check it first. Keys inside a modal stay the modal's own (R13).

### 4-7. Default rows in v1

Today's keys, with the modifier combinations today's handlers accept, plus the text-input editing keys R4 names. No terminal claims (later topic).

| Area | Key | Command | Today's place |
|---|---|---|---|
| `Global` | `ctrl+tab` | `tab.next` | `BINDINGS` |
| `Chat > TextInput` | `enter`, `ctrl+enter`, `alt+enter`, `meta+enter` | `chat.send` (widget) | RichSlot textarea: any non-composing Enter without Shift |
| `Chat` | `escape` | `agent.interrupt` (when §4-5) | RichSlot root capture |
| `TabBar > TextInput` · `AgentTree > TextInput` | `enter`, `shift+enter`, `ctrl+enter`, `alt+enter` / `escape`, `shift+escape` | `rename.commit` / `rename.cancel` (widget) | TabBar input · AgentList row div: Enter/Esc with any modifier |
| `Popup` | `escape`, `shift+escape` | `popup.close` (widget) | picker, tree row menu, usage popup: Esc with any modifier |
| `Popup > TextInput` | `down` / `up` / `enter`, `shift+enter`, `ctrl+enter`, `alt+enter` | `popup.next` / `popup.previous` / `popup.choose` (widget; the picker) | picker search input: the key with any modifier |
| `ReferenceGraph` | `enter`, `ctrl+enter` / `shift+enter`, `ctrl+shift+enter`, `space`, `shift+space`, `ctrl+space` | `referenceGraph.activateNode` / `referenceGraph.focusNode` (widget; a focused node) | graph canvas, `nodeKeyAction` (reads key and Shift only) |
| `TextInput` | `ctrl+a/c/v/x/z/y`, `ctrl+shift+z`; `left/right/up/down/home/end/pageup/pagedown` with none, `shift`, `ctrl`, `ctrl+shift`; `backspace`, `delete` with none and `ctrl`; `enter`, `shift+enter` | unbind (the input keeps them) | browser default |

**Recorded changes** (decision B13, default (a)): combinations not in the table stop doing what they did — any modifier variant of these keys the table omits, whether one modifier (e.g. Alt+Down in the picker) or two or more (Shift counted) (e.g. Ctrl+Shift+Enter in a rename field), meta with Esc, Alt on graph keys, and Shift/Ctrl/Alt+Up/Down in the picker (Shift and Ctrl variants now move the text selection like any input). Windows takes most meta and Ctrl/Alt+Esc chords before the page. Ctrl+Tab firing inside terminals and inputs is the intended change of §1.

The editing-key rows are Zed's `Editor` context bindings (`ctrl-c` → `editor::Copy` …) and VS Code's `textInputFocus` scoping expressed as unbind rows, because our inputs are native (conv D10). Defaults are code: each owner module registers its rows through one entry (`contributions.ts` side-effect imports, the entry a plugin would later use — R2, conv D13). A unit test asserts every default row names a registered command.

## 5. LLM commands

Frontend registry commands with `help` (so `offeredCommands` puts them on the bus); one host window answers each envelope (`view_commands.rs`). Names follow the file name (`keybindings.json`, VS Code and Claude Code) and do not collide with any registry or shell-table id. Usage lines go into `prompts/engram-help.md`.

**`keybindings.list`** — read. Args: `area?` (enum of the §4-1 values), `key?`, `command?` (exact id, or a prefix ending with a dot — the `settings.get` precedent), `changed?` (user rows only).
Answer: `rev`, `file` (§3-2 state), `rows` = the effective rows (a shadowed row is not listed), each `{ key, area, command | null, args?, user, shadows? }` where `shadows` names the command a user row hides in its area (`"tab.next"`, or `null` when it hides nothing), and `problems` = the file rows not applied, each `{ index, row, reason }` (§7). AC7. A filter that matches nothing returns empty `rows`; an unknown command id or area is an error with candidates.

**`keybindings.set`** — write. Args: `key`, `command?`, `unbind?` (exactly one of the two), `area?`, `args?` (type `object` — the `engram` CLI parses an object-typed argument as JSON and refuses a non-object, `crates/engram-dashboard-cli/src/bin/engram.rs` `ArgKind::Json`; the handler still refuses a non-object from callers that skip the schema).
- `area` omitted: binding → `Global`; unbinding → the one area where the key is bound now; bound in several → CONFLICT with those areas as candidates; bound nowhere → NOT_FOUND (an unbind that claims a key for a terminal must name `Terminal`).
- Writes one user row, replacing an earlier user row with the same key and area. Same as the state the window holds → still sent through `keybindings_write` as a confirmation (§6): the shell writes nothing when the file is as expected and the answer is `changed: false`; when the file changed underneath, the usual `Stale` → pull → recompute applies, so `set` never reports success against a stale view. The same holds for `reset`.
- **Arguments a key cannot supply.** A command states the argument names its run cannot do without: `help.required` for bus commands, and a new optional `Command.requires` (names only) for window-only commands that have no `help`. **Every window-only command whose run throws on a missing argument declares it** — today at least `tab.switch` (`view`), `tab.rename` (`view`, `name`), the `requireCoords` users in `slotCommands.ts` (`viewId`, `slotId`), `slot.scrollToBottom`, `agent.interrupt`, `agent.cancelQueuedInput`, `agent.rename`, `agent.spawn`, `agent.kill`, `chat.toolGroup.setExpanded`; a contract test over the registry (Tauri and stores mocked) probes each command: with every declared name filled by a stand-in except one, the run must throw naming the one left out (checked for each name in turn — `tab.rename` checks `view` before `name`, `tabCommands.ts`, so leaving out several at once would hide one), and with all of them filled it must not throw for a missing argument; an undeclared name the run throws for fails the test. When neither the row's `args` nor a key press can give a required name (the target names are `slotId`, `viewId`, `agentId`, `window`), `set` refuses with INVALID_ARGUMENT naming them (e.g. `tab.switch` without `view`), and a file row in that state is reported as a problem (§7). When a required target name depends on where focus is — `agentId` comes only from `Chat` or `Terminal` — `set` accepts and warns where the key will work. `slotId`/`viewId` always have the focused-slot fallback; `window` always has one too (`resolveWindow` falls back to the window's own label, `tabCommands.ts`).
- Answer: `rev`, `changed`, the row, `shadows` (what it hides in that area — AC3: `tab.next` for `ctrl+tab`), `deeper` (rows for the same key in areas that win over it where they apply, e.g. `TextInput` keeps `ctrl+c`), and `warnings`.
- **Warnings, not refusals** (no key is reserved — ADR-0505 decision 4; focus report §5 option A): when the row's area reaches terminals (`Global`, `Slot`, `Terminal`) and the key is in a family the TUIs use — `ctrl+<letter>`, `alt+<letter>`, `escape`, `shift+tab`, `tab`, `enter`, `f2`–`f4`, `f7`–`f9` (focus report §3 table) — the warning says terminals no longer receive that key and how to give it back (unbind it in `Terminal`). A key with no `ctrl`/`alt`/`meta` that types a character warns in any area that inputs and terminals there lose that character.
- Errors: malformed key, a space in the key, both or neither of `command`/`unbind`, unknown area, missing required arguments → INVALID_ARGUMENT with the expected form and an example; unknown command id → NOT_FOUND with up to five close ids; a `humanOnly` command → CONFLICT naming the reason (§7); file `newer` or `unreadable`, or a second `Stale` → CONFLICT (retry text as `settings.set`); disk write failed → INTERNAL.

**`keybindings.reset`** — write. Args: `key?`, `area?`, `command?`, `all?`. Removes every user row matching all given filters; `all: true` removes every user row (R8). A `command` filter matches the user rows naming that command **and the user rows (unbinds or other commands) at the (key, area) of each of that command's default rows** — so after unbinding Ctrl+Tab or binding it to another command, `reset {command: "tab.next"}` brings `ctrl+tab → tab.next` back. No filter and no `all` → INVALID_ARGUMENT (`settings.reset` also has no implicit full reset). Answer: `rev`, `removed` rows, `restored` = the default rows now effective again (AC3), and `stillBlocked` = user rows left in deeper areas that keep a restored default from firing there (e.g. `{ctrl+tab, null, Terminal}` — "still blocked in Terminal"). Those are kept: a deeper claim is a separate, deliberate row, and the answer names it so the next call can reset it. `stillBlocked` is reported whenever such rows exist for the defaults the filters cover, also when nothing was removed or restored (e.g. only a `Terminal` claim on `ctrl+tab`). Nothing to remove → success with empty `removed`. A `command` filter naming an id that is neither registered nor in any user row → NOT_FOUND with candidates.

Error codes: a webview failure carries only `CONFLICT` and `NOT_FOUND` today (`WEBVIEW_ERROR_CODES`, `src-tauri/src/view_commands.rs`); anything else reaches the caller as `INTERNAL` + text. This design adds `INVALID_ARGUMENT` to that list so argument mistakes are typed as in `settings.set`. Decision B6. Response format: compact JSON objects (llm-command-conventions §4 leaves the form to main; webview commands return JSON).

## 6. Live update, hand-edit reload, concurrency

- **Write.** The host window builds the new row list from the snapshot it holds (raw rows kept verbatim except the ones the command replaces or removes) and calls `keybindings_write` with that snapshot's `rev`. The shell, under its IO lock: reads the file; **compares `expectedRev` first and answers `Stale` on a mismatch, before anything else** — so a caller whose stale snapshot happens to propose the rows another window already wrote (the same reset done twice) recomputes instead of reporting a `removed` list computed from the old state; a request with the current `rev` whose list equals the file's current rows is a **confirmation** — after the byte check below it writes nothing and leaves `rev` as it is; **if its bytes differ from the bytes the shell last read or wrote, it reloads, bumps `rev`, emits, and answers `Stale`** — so a hand edit saved inside the watcher's debounce, or one whose watcher event was missed, is never overwritten; otherwise it writes the temp file and syncs it, **reads the target's bytes again right before the rename and, on a difference, discards the temp file, reloads and answers `Stale`**, then renames (`engram-dashboard-base::file`), bumps `rev` and emits `keybindings:changed` with the snapshot to every webview (twin of `set_and_notify` and `TauriSettingsEvents`). On `Stale` the frontend pulls once, recomputes the same intent on the new rows and writes again; a second `Stale` is CONFLICT to the caller. This holds whichever way A4 goes. The IO lock does not bind an editor, so a save landing between that last read and the rename is still lost; that sub-step window is an accepted risk (§13) — check-then-write with the same gap is how VS Code detects a file changed on disk before a save (`FileOperationResult.FILE_MODIFIED_SINCE`, microsoft/vscode `src/vs/platform/files/common/files.ts`; not re-read for this TRD).
- **Every window** (main and pop-outs) installs a keymap client like `settingsClient.install()` (`main.tsx`): listen first, then pull, apply a snapshot only when its `rev` is newer; the host applies its own write answer at once (R11, AC1).
- **Hand edits** are hot-reloaded (VS Code: "editing it while VS Code is running will update the rules at run-time"; Claude Code: "automatically detected and applied without restarting"; t3code `fs.watch` with debounce — conv D12). The shell watches the config folder for `keybindings.json`, debounces, re-reads under the IO lock, and when the bytes differ from what it last read or wrote, bumps `rev` and emits. Its own writes do not echo. The watcher is a new dependency (`notify` crate) — decision A4. A missed event is caught by the next write (above), the next `keybindings_get` (which re-reads the same way) or the next start.
- Locks follow the settings order (IO → announce → state); no lock is held across the emit.
- A hand edit saved after an LLM write wins on disk (last writer), as in VS Code; the reload shows it.

## 7. Failure reporting

Per `docs/reference/failure-reporting-conventions.md`. The frontend owns every row-level verdict and its reporting; the shell reports only file-level states, which it alone sees.

| Case | Who initiated | Where it shows |
|---|---|---|
| Bad argument, unknown command or area, missing required arguments, ambiguous unbind, newer or unreadable file, stale twice, disk write failed | LLM (rule b) | Error reply with code, text and candidates (§5). The shell logs its own write failures, and the view-command bridge logs every failed webview outcome at warn (command name and code, no arguments — a new line in `view_commands.rs` `settle`, which today logs none), so a frontend rejection has its rule-b log line. No band. |
| A key-run command throws or rejects | a person pressed a key (rule a) | A band (`NoticeOverlay`) in this window naming the key, the command title and the error text, plus today's `fireAndForget` warn line; one band per key and command (repeats update it). Not for a failure the command declares expected (`agent.interrupt`'s turn-not-opened refusal — ADR-0237 keeps the warn line only; its other failures, such as a missing `agentId`, do show). A skipped row (`when` false, unknown command) shows nothing — the key just flows on. |
| A file row skipped: unknown area, malformed key, unknown command, `humanOnly` command, not an object, missing required arguments (§5) | nobody waits — hand edit, or an app update that removed a command (rule c) | `keybindings.list` `problems` (rule e) and a closable band in each window while the loaded rows have problems, naming the count and pointing to the agent (rule c's lasting signal); a console warn line per applied `rev`. The row stays in the file (ADR-0505 consequences). |
| File `newer` / `unusable` / `unreadable` at load or reload | rule c | Shell log line at warn (state, not content); the same band; `list` `file`. `unusable`: the next write first copies the file aside to `keybindings.json.corrupt`, then writes fresh (twin of `settings.json`, `store.rs`), and its answer says so. `newer`: never overwritten. |

- **Human-only commands never run from user rows.** A user row naming a `humanOnly` command (today the `peers.*` trust actions) is skipped and reported, and `set` refuses it. Otherwise an agent — through `keybindings.set` or by writing the file it can reach — could put a trust action on Enter and have the person approve it while typing; `runAsHuman` would let it through (ADR-0394; CLAUDE.md "Block only the minimum" — this is a security hole). Default rows are code and may name them.
- Departures to confirm with the user (decision B5): the band for row problems follows rule c, while peers show invalid rows only in a log or in the file editor (Claude Code: debug-log warning; t3code: "reports them as issues"; VS Code: highlights in `keybindings.json`); and row problems get no line in the persisted log, only in the window console, because the shell does not interpret rows and no frontend-to-log path exists.

## 8. Display

- Wherever a command appears, its key is shown (R12, conv D7: VS Code "every UI representation of the command will now show the key binding"). The key shown is one that would run **that command in that place**: resolve each key that has a row for the command against the place's chain and keep the keys that land on it (ignoring `when`, which depends on the moment); show the first, deepest area first, latest row first; among several default rows in one area the first declared one is shown (`chat.send` shows `Enter`, not `Ctrl+Enter`).
- Places in v1: the slot right-click menu (chain of the slot it was opened on — its content root), the agent tree row menu (items that run a registered command carry its id; items that call a store directly show none), and the tab bar's tooltips (close, new tab, settings — chain `TabBar → Global`). Format: `Ctrl+Shift+Y`, `Esc`, `Enter`, `Up` right-aligned in menus and `Title (Ctrl+T)` in tooltips (VS Code). Key labels are not translated (VS Code's Korean UI keeps `Ctrl+Shift`).
- `Command.keybinding` (display-only, read by nobody, a second source of truth beside `BINDINGS`) is removed; `list()` drops it.

## 9. Migration of today's handlers

- `src/commands/keybindings.ts` — `BINDINGS`, `comboOf`, `isEditableTarget` and the document listener go; the resolver and window listener replace them; `pauseKeybindings` stays with the same export.
- Ctrl+Tab → Global default row; `tabCommands.ts` loses `keybinding: 'Ctrl+Tab'`. It now also fires in terminals and inputs (§1).
- RichSlot Esc (`onRootKeyDownCapture` + `interruptKey.ts`) → `Chat` row `escape → agent.interrupt` with the §4-5 `when`; `interruptKey.ts` is deleted (its cases move to resolver and `when` tests); the root's `tabIndex={-1}` stays so the chat body can hold focus.
- RichSlot textarea Enter → `Chat > TextInput` rows → `chat.send`; Shift+Enter → `TextInput` unbind row (native newline); the textarea's `onKeyDown` and its `stopPropagation` go; its IME check moves to §4-3.
- TabBar rename Enter/Esc → `TabBar > TextInput` rows `rename.commit`/`rename.cancel`; the input's `onKeyDown` goes; commit on blur stays.
- AgentList rename Enter/Esc → `AgentTree > TextInput` rows. The row div's bubble-phase `stopPropagation` **while editing stays**: it is not a shortcut but the shield that keeps react-arborist's tree container (`default-container.tsx` — Space, arrows, Home/End, PageUp/Down, type-ahead with `preventDefault` and `tree.focus`; its `tree.isEditing` guard does not see our own `editingId`) from eating typed keys and blurring the input. The window listener runs before it, so keymap rows are unaffected.
- AgentList row menu document Esc → the menu takes focus on open, closes when focus leaves, `Popup` row `escape → popup.close`.
- AgentMonitoringPicker document Esc and input arrows/Enter → `Popup` / `Popup > TextInput` rows; it registers as a `window`-scope popup (§4-2 rule 2); both listeners go; the input already takes focus.
- UsageSlot popup document Esc → gains `data-engram-overlay`, registers as an `owner`-scope popup with its summary row element as owner (focus on any button inside it counts), `Popup` row `escape → popup.close` (owner → `onClose(false)`, else `onClose(true)`); its focus-out and outside-press closing stay.
- SlotContextMenu → takes focus on open by focusing the menu element itself (`tabIndex -1`), not the first item — a container row opens its flyout on focus (`SlotContextMenu.tsx` `onFocus={() => setOpen(true)}`); closes when focus leaves; Esc now closes it (new — today Esc does nothing there and must not interrupt the chat, which still holds). Conv D16 (WAI-ARIA APG menu and dialog patterns move focus into the popup).
- Focus return for both menus: on close, focus goes back to the element that had it before opening **only if focus is still inside the menu or on the body** (APG practice) — a menu item that moves focus itself (tree menu Rename mounts an autofocus input; the picker focuses its input) keeps it, so a late return cannot blur the new input and commit it.
- ReferenceGraphSlot canvas Enter/Shift+Enter/Space → `ReferenceGraph` rows; `onCanvasKeyDown` goes; `nodeKeyAction`'s mapping becomes the default rows.
- `useScrollFollow` up-key listener — **stays**: it consumes nothing and only reads the scroll intent of keys the browser scrolls with; it is not a shortcut.
- `Modal` and the PC-link dialogs' `onKeyDown` (`EditPcDialog`, `AddPcDialog`, `ApprovalPopup`, `ConfirmDialog`) — **stay**: the keymap is paused under a modal (R13, ADR-0484).

## 10. Test plan

qa binding run table: Rust source + frontend → **full regression** (three CI jobs locally) + **GUI measurement**. No claude/codex lane path is touched; no free `#[ignore]` lane applies.

| What | By |
|---|---|
| **First step of U2**: under the Windows Microsoft Korean IME in 한글 mode, record `key`/`code`/`keyCode`/`isComposing` of Ctrl+Shift+Y, Ctrl+Tab, bare Esc and bare Enter in a WebView2 window, idle and mid-syllable — decides whether the §4-3 step 2 rules for `229` chords and `229` non-character keys are exercised | manual, by the user (row in `docs/unverified-tests.md`); result written into this TRD |
| Key grammar (canonical form, aliases, space refused), event → candidates (Latin, `KeyY` with Hangul, `shift+1`, AltGr, keyCode 229 with and without a modifier and on a non-character key, in the §4-3 rule order — an idle `229` Ctrl+Shift+`KeyY` fires, an unmodified `229` character stays text —, open composition, bare modifier); composition flag cleared by focus change and by a plain keydown after the composing input unmounted mid-syllable | vitest, keymap units |
| Chain derivation from DOM fixtures (chat body, chat input, xterm helper textarea, rename inputs inside tab bar and tree, settings input, usage popup with body focus and with focus on a button inside the owner, picker with focus tabbed out — Esc closes it, Enter in the chat still sends; a popup unmounted without closing is unregistered; agent-tree focus: no slot target for `placesContent` commands, other slot commands target the tree's own frame) | vitest + jsdom |
| Resolution: depth, `Owner > TextInput` above `TextInput` above owner, latest row wins, unbind stops outer areas, `when` false and unknown command fall through, user `humanOnly` skipped, target filling incl. the focused-slot fallback, redirected handler search on the popup element, pause, interrupt refuses repeat | vitest |
| `keybindings.list/set/reset`: shadow naming (AC3), reset by command after unbind and after rebind, `stillBlocked` with a deeper claim, `deeper`, warnings (incl. `agentId` focus-dependent), missing required arguments from `help.required` and `Command.requires` (`tab.switch` without `view`) on `set` and on file load, unchanged `set` confirming against a hand-edited file, `stillBlocked` with nothing removed, candidates, unbind area resolution, `Stale` retry then CONFLICT, `problems` | vitest with a fake store IPC (the `SettingsIpc` seam pattern) |
| Key-run failure band (one per key and command on repeat; none for `agent.interrupt`'s refusal); file-problem band | vitest (component) |
| Keymap client: listen-then-pull, rev ordering, write answer applied | vitest (twin of `settingsClient.test.ts`) |
| Terminal hook: consumed key returns false and prevents default; unbound, composing and non-keydown return true | `TerminalSlot.test.tsx` |
| Migrated components: chat Enter with each listed modifier / Shift+Enter / Esc (incl. popup open, held Esc), rename Enter/Esc in tab bar and tree incl. Space and arrows typed while renaming in the tree, picker keys, usage popup Esc (popup, owner, body), slot menu focus, flyout not opened, Esc, focus return skipped after Rename; menu and tooltip key labels | existing component tests updated (`keybindings.test.ts`, `interruptKey.test.ts` cases moved, `SlotContextMenu.test.tsx`, `slotMenu.test.ts`) |
| Every default row names a registered command; every window-only command that throws on a missing argument declares `requires` (registry contract test: all declared names filled but one, expect a throw naming that one, for each name in turn) | vitest |
| Shell store: missing, newer (writes refused), unusable (copy aside on write), unreadable, size cap, atomic write, stale `rev`, **bytes changed on disk without an event → reload + Stale; bytes changed between temp-file sync and rename (test hook in the store seam) → temp discarded + Stale**, unknown fields kept, reload on external change, no echo of own writes | `cargo test -p engram-dashboard --test lib_unit` (model: `settings/tests.rs`) |
| ts-rs bindings in sync | `lib_unit` export + CI gate |
| `INVALID_ARGUMENT` advertised for webview commands; a failed webview outcome is logged | `cargo test -p engram-dashboard --test layout_commands` |
| AC1, AC3–AC9 in the real app | GUI measurement (debug build, isolated data folder): `engram` CLI for set/list/reset; CDP `Input.dispatchKeyEvent` with focus in a shell-backend terminal, the chat input, the agent tree, a pop-out window; restart for AC6 (settings file bytes unchanged); a hand edit of the file for reload and the problems band; screenshots for AC8 |
| AC2 (Windows Korean IME, 한글 mode; Enter during composition) | cannot be driven by CDP — row added to `docs/unverified-tests.md` when U5 lands (qa binding "User checklist") |

## 11. Implementation units

Units that touch the same file go in order; build and tests are green at the end of each.

1. **U1 Shell store** — new `src-tauri/src/keybindings/` (store, service, watcher, tests), `src-tauri/src/commands/keybindings.rs`, `lib.rs` (load before the builder, enable writes in setup, handler lines, watcher start), `Cargo.toml` (+`notify`), `view_commands.rs` (+`INVALID_ARGUMENT`, warn line for failed outcomes), generated `bindings/*.ts`.
2. **U2 Frontend keymap core** — starts with the IME measurement (§10). New keymap module (grammar, candidates, areas and chain, popup registration, resolver, defaults entry, labels), keymap client + install in `main.tsx`, `keybindings.ts` rewritten (listener; `pauseKeybindings` kept), `registry.ts` (`when(ctx)`, key context in run context, `requires`, `quietKeyFailures`, `keybinding` removed), `slotCommands.ts` (`requires`), `LayoutLeaf.tsx` (content-slot marker), `dispatch.ts` (key-run failure band), `tabCommands.ts` (Ctrl+Tab row, `requires`), widget-handler seam, bands for key-run failures and file problems (`NoticeOverlay` + `en.ts`/`ko.ts`). After U1.
3. **U3 LLM commands** — `keybindings.list/set/reset` + `contributions.ts` + `prompts/engram-help.md`. After U2.
4. **U4 Terminal** — `TerminalSlot.tsx` hook + `data-agent-id`. After U2; parallel to U3.
5. **U5 Chat** — `RichSlot.tsx`, `interruptKey.ts` (deleted) and its test, `agent.interrupt`'s `when`, `chat.send`. After U2; parallel to U3/U4.
6. **U6 Graph** — `ReferenceGraphSlot.tsx` + marker + rows. After U2; parallel.
7. **U7 Rename** — `TabBar.tsx`, `AgentList.tsx` (rename; the editing shield stays). After U2.
8. **U8 Popups** — `AgentMonitoringPicker.tsx`, `UsageSlot.tsx`, `SlotContextMenu.tsx`, `AgentList.tsx` row menu. After U7 (AgentList).
9. **U9 Display** — `SlotContextMenu.tsx`/`slotMenu.ts`, `AgentList.tsx` row menu, `TabBar.tsx` tooltips. After U8.

Before coding, the decisions later work relies on are written as ADRs after PRD+TRD review (implement binding): at least the area list and chain rules (§4-1, §4-2), unbind semantics (§3-1), the frontend-hosted commands (§2), and human-only rows (§7).

## 12. Decisions

### Ask before implementing

- **A1** LLM commands are frontend registry commands on the bus via the view-command bridge; the shell only stores the file (two Tauri commands) — not shell-table twins of `settings.*`. Basis: defaults and command ids are frontend-owned (R2, `src/commands/registry.ts`); webview bus precedent `referenceGraph.show`; conv D11 (orca, t3code: renderer matches, backend stores). Cost: commands answer only while a window is loaded — a tray-only session cannot list, set or reset until one loads.
- **A2** File shape `{"$version":1,"bindings":[{key, command|null, area, args?}]}` at `<data root>/shell/config/keybindings.json`. Basis: rule arrays of VS Code and t3code, Claude Code's `bindings` object (conv D12), `settings.json`'s `$version`; `null` unbind from Zed and Claude Code (conv D4).
- **A3** Area values `Global`, `TabBar`, `AgentTree`, `Slot`, `Terminal`, `Chat`, `ReferenceGraph`, `Popup`, `TextInput`, plus `Chat > TextInput`, `TabBar > TextInput`, `AgentTree > TextInput`, `Popup > TextInput` (PascalCase as Zed and Claude Code contexts; the `>` form is Zed's). `AgentTree` matches the UI's "Agent tree"; `Popup` is distinct from the product's "Pop out" (`slot.popout`).
- **A4** Hand edits hot-reloaded by a file watcher, adding the `notify` crate to the shell. Basis: VS Code docs, Claude Code docs, t3code `fs.watch` (conv D12). Alternative without a dependency: re-read on window focus (no peer source found — convention unverified). Either way the byte check of §6 keeps writes from overwriting a hand edit.
- **A5** (new) How a popup key that lands outside the popup is handled (pattern raised in three review rounds — M1, N1/N5, and now a user row `Popup: enter → popup.choose` that, redirected from the chat, finds no handler on the picker element and lets Enter type a newline instead of sending). Options:
  - (a) **default** — keep the redirect design (§4-2 rule 2, C6) and add: when a redirected key finds no handler on the popup element, it resolves through the original target's own chain as if no popup were open. Cost: one more branch in the resolver; the popup registration state (element, owner, scope) and its unregister-on-unmount stay; ADR-0505's "every shortcut handler moves" holds as written.
  - (b) v1 leaves the Esc of the picker and the usage popup on their existing document listeners, outside the keymap (the tree row menu takes focus under B9, so its Esc is an ordinary `Popup` row; the keymap handles everything else, including the picker's arrows and Enter inside its input and the slot menu's new Esc, which need no redirect); they move in a later topic. It also needs a priority rule: the window capture listener runs before any document listener, so an applicable user row (e.g. `Global: escape → X`) would consume that Esc first — while either popup is open, the keymap must leave Esc alone (or those two listeners must move to window capture ahead of it). Cost: removes the popup registration, owner, scope and redirect rules (§4-2 rule 2, C6, part of C19) and their tests but adds that priority rule; two ad-hoc `keydown` listeners remain, those Esc keys cannot be rebound and do not show in `keybindings.list`, and ADR-0505's consequence needs an exception line naming them (and the PRD §2 scope line "the Esc close that popups and menus have today" moves to a later topic).

### Ask at the closing report

- **B1** An unbind row both removes a default and keeps the key for the focused element; a terminal claim is an unbind in `Terminal`. Basis: Zed `null`, Windows Terminal `unbound`, Claude Code `null` (conv D4, D9). Alternative: VS Code's `-command` removal plus a separate send-to-terminal action.
- **B2** `set` warns, never refuses, for TUI key families in areas reaching terminals and for plain printable keys anywhere. Basis: focus report §5 option A, ADR-0505 decision 4.
- **B3** Text-input editing keys = default unbind rows in `TextInput` (list §4-7). Basis: R4, Zed `Editor` context, VS Code `textInputFocus` (conv D10).
- **B4** `TextInput` is deeper than the area holding it; only `<Owner> > TextInput` rows sit at the input's depth (§4-2 rule 1). Basis: Zed `Editor` below its parent, `AcpThread > Editor` `enter → agent::Chat` (`default-windows.json`).
- **B5** Row problems shown on a closable band in every window and in `list`, with no persisted log line (console only). Basis: failure-reporting rule c; peers show them only in a log or the editor (Claude Code, t3code, VS Code); the shell does not interpret rows.
- **B6** `INVALID_ARGUMENT` added to `WEBVIEW_ERROR_CODES` (advertised for every webview command). Basis: `settings.set` types format errors; today they would be `INTERNAL` + text.
- **B7** An unusable file is ignored and copied aside on the next write. Basis: `settings.json` (`src-tauri/src/settings/store.rs`).
- **B8** Graph Enter/Space move into the keymap (ADR-0505: every shortcut handler moves). Alternative: keep them as the node's own activation keys.
- **B9** Slot right-click menu and tree row menu take focus (the menu element, not its first item), close when focus leaves, close on Esc (the slot menu's Esc is new), and return focus only if it is still in the menu or on the body. Basis: WAI-ARIA APG menu button and dialog patterns (conv D16); `UsageSlot.tsx` focus-out close.
- **B10** Human-only commands never run from user rows, and `set` refuses them. Basis: ADR-0394; CLAUDE.md "Block only the minimum" (security).
- **B11** Window-only command names `chat.send`, `rename.commit`, `rename.cancel`, `popup.close`, `popup.next`, `popup.previous`, `popup.choose`, `referenceGraph.activateNode`, `referenceGraph.focusNode` (checked against registry and shell-table ids; visible to the LLM in `list`).
- **B14** The view-command bridge logs every failed webview outcome at warn (name and code), for all webview commands, not only `keybindings.*`. Basis: failure-reporting rule b (an error reply + a log line); today a frontend rejection reaches no log. Gap kept: an in-page `window.__engramCmd.run` call (cdp eval) rejects inside `registry.run` and never reaches the bridge, so it gets the error in its eval result and a console line only — the frontend has no path to the persisted log. Alternative: record all frontend rejections as a departure under B5 (console only).
- **B15** (new, accepted risk to confirm) An editor save landing between the shell's final byte read and its rename can be lost; the IO lock cannot bind an editor (§6, §13). Basis: VS Code's save has the same check-then-write gap (`FILE_MODIFIED_SINCE`).
- **B12** Key labels `Ctrl+Shift+Y` in menus, `Title (Ctrl+T)` in tooltips, untranslated. Basis: VS Code.
- **B13** One general rule for modifier combinations (pattern raised in three review rounds — M4, N3, the picker's Alt+Down): (a) **default** — today's handlers that accept a key with any modifiers (chat send, rename, popup Esc, picker arrows and Enter — `AgentMonitoringPicker.tsx` advances on Alt+Down too —, graph keys) accept only the combinations listed in §4-7 afterwards; every other variant — single-modifier ones the table omits (the picker's Alt+Down) as well as combinations of two or more modifiers — stops doing what it did, recorded as one behaviour change (PRD §2, AC9); or (b) add a row for every combination each handler accepts today (about 8–16 rows per key, mostly combinations nobody types). Ctrl+Tab now firing in terminals and inputs is a separate, intended change (ADR-0505 decision 3). Basis: `RichSlot.tsx`, `TabBar.tsx`, `AgentList.tsx`, `AgentMonitoringPicker.tsx`, `nodeKeyAction` as they are.

### Main decided

- **C1** Key grammar and spelling (§3-3); a space is refused and reserved for sequences. Basis: Zed `default-windows.json`, VS Code keybindings.md (conv D1, D8).
- **C2** Event → key candidates by t3code's rule; AltGr is text. Basis: t3code `apps/web/src/keybindings.ts`, orca `src/shared/keybindings.ts` (conv D6).
- **C3** One central IME guard at both entry points, its rules in a fixed order: open composition → text; `229` chord → key from `code`; `229` non-character key → key if measured so; any other `229` → text (§4-3). The composition flag is cleared by focus change and by a plain keydown. Basis: MDN, paseo (conv D6); xterm.js#6065, confirmed or dropped by the U2 measurement.
- **C4** Window capture listener + xterm pre-key hook resolving terminal-target keys; hook ignores non-keydown and composing events and prevents default on consume. Basis: paseo, orca, VS Code, Wave, t3code (conv D14).
- **C5** Area chain from the focused element's ancestors with existing markers; DOM focus, not the shell's focused slot, decides the area. Basis: paseo, orca, t3code (conv D15); PRD §5.
- **C6** Popups register with an owner element and a scope and unregister on close and on unmount; only keys the `Popup` area binds are redirected to the latest popup, for body focus and focus inside the owner (`owner`) or any focus outside it (`window`); the handler search for such a key looks on the popup element. Basis: `UsageSlot.tsx` (`ownerRef.contains`) and `AgentMonitoringPicker.tsx` Esc-only listeners as they are.
- **C7** Latest applicable row decides; unknown-command and `when`-false rows fall through. Basis: Zed precedence (conv D2), Claude Code unknown action.
- **C8** Key-run commands get target arguments from the chain under the LLM argument names; every slot command takes the frame it is in, and only `placesContent` commands treat a control slot as no target; with no slot target the window's focused slot is used; row `args` win. Basis: ADR-0505 decision 1; `slotCommands.ts` `requireCoords` and the menu's `hideOn`; ADR-0066 (`isContentSlot`).
- **C9** `when(ctx)` and an element-scoped handler for widget commands. Basis: `registry.ts` (`when` is the keymap's UI gate); VS Code context keys set by widgets.
- **C10** Repeated keydowns fire, except `agent.interrupt`, whose `when` refuses a repeat. Basis: VS Code, Zed; today's Ctrl+Tab; ADR-0237 `!e.repeat`, ADR-0244.
- **C11** `pauseKeybindings` unchanged. Basis: ADR-0484.
- **C12** `Command.keybinding` removed; display reads the keymap. Basis: `registry.ts` (unread field).
- **C13** Defaults are code, registered through one entry by owner modules; a test checks their ids. Basis: R2, conv D13.
- **C14** `set` area defaults to `Global`; unbind without area picks the single bound area, else CONFLICT with candidates. Basis: llm-command-conventions §1-3.
- **C15** `reset` needs a filter or `all`; a `command` filter also clears the user rows at that command's default positions and reports deeper rows that still block it (`stillBlocked`, also when nothing changed) without removing them. Basis: `settings.reset`; R8; llm-command-conventions §1-4 (state after the change).
- **C16** `list` returns effective rows; user rows name what they shadow. Basis: AC7, R6.
- **C17** Whole-list compare-and-swap on `rev` and on the file's bytes, checked again right before the rename, one automatic retry; an unchanged `set`/`reset` still goes through it as a confirmation; rows kept raw. Basis: `settings` rev; ADR-0505 consequence (unknown rows stay in the file).
- **C18** A file row without `area` = `Global`. Basis: VS Code rule without `when`.
- **C19** Usage popup gains the existing overlay marker. Basis: `interruptKey.ts` `OVERLAY_SELECTOR`.
- **C20** Every window-only command that throws on a missing argument declares `Command.requires` (enforced by a registry contract test); `set` refuses, and file loading reports, a row whose required arguments neither the row nor a key press can give; `set` warns when a required target depends on focus (`agentId`). Basis: llm-command-conventions §1-3; failure-reporting rule a (a key that silently does nothing).
- **C21** A failed key-run command shows a band in the window, one per key and command, except failures a command declares expected (`quietKeyFailures`, a predicate — `agent.interrupt`'s matches only the turn-not-opened refusal). Basis: failure-reporting rule a; ADR-0237 (interrupt refusal is a warn line).
- **C22** (new) `keybindings.set` `args` is an object-typed argument. Basis: `CommandArgSchema` `'object'` (`registry.ts`), the CLI's `ArgKind::Json("object")`.
- **C23** (new) The tree row's bubble-phase `stopPropagation` while renaming stays. Basis: react-arborist `default-container.tsx` key handling.
- **C24** (new) Row validation and its reporting belong to the frontend; the shell reports file-level states only. Basis: §2 boundary (the shell does not interpret rows).

## 13. Risks

- PRD risks stand (xterm.js 6.1 kitty protocol under `^6.0.0`; xterm#6065 under the Korean IME; WebView2 accelerators; two notions of focus; popups not taking focus).
- **The old focus guard is gone by design.** A user row in `Global` now fires inside terminals and inputs; a careless plain-key binding breaks typing. Only a warning protects it (B2).
- **Focus on a tab head or the body**: then only `TabBar`/`Global` rows apply; slot commands still find a slot through the focused-slot fallback (C8). Agent-tree clicks are not this case — react-arborist's container takes focus (`tabIndex=0`, rows `tabIndex=-1`), so they resolve `AgentTree → Slot → Global`.
- **No window, no commands.** With the UI not loaded (tray-only start) the three commands are not advertised; an agent gets the bridge's `UNSUPPORTED` or `UNKNOWN_COMMAND`.
- **Agents can write the file directly**, bypassing validation. Bad rows are skipped and reported; the security case is closed by B10.
- **Watcher behaviour on Windows**: editors that save by replace or rename, or a data folder on a network drive, may deliver odd or no events. The debounce and byte comparison absorb duplicates; a missed event delays the reload until the next write, `keybindings_get` or start, and the byte check keeps that write from overwriting the edit.
- **Save between the last check and the rename.** An editor save landing in the instant between the shell's second byte read and its rename is lost (the IO lock cannot bind an editor). Accepted pending the user's confirmation (B15); VS Code's save has the same check-then-write gap (§6).
- **Capture order shift.** Moving from document bubble to window capture means component handlers can no longer shield keys from the keymap with `stopPropagation`; any key handler left outside §9 must be found during review.
- **IME chords.** If WebView2 reports a chord as `229` while a syllable is open, the chord is ignored by design (R5); the idle case is handled by C3 if the U2 measurement shows it.
- **Focus return after menus**: when the opener left the DOM, focus falls back to the slot's area container (`keepFocusInSlot`).
- **Key-run failure bands** may show for refusals that were silent before (e.g. an interrupt refused because the turn has not opened yet — today a warn line only); the `when` gate filters most of them.

Reference: none — the file and its two Tauri commands stay inside the app process, the new bus names are webview commands on the existing bridge, and the daemon learns nothing (`docs/reference/architecture.md` unchanged).

## Review record

PRD+TRD review passed · 2026-12-13 · deep (lead · input-routing lens · cross-family codex gpt-6.2-sol, effort high) · PASS after 5 rounds · reviewed version eec145513ee0cf366da9d8767a8f3c191f973f65
