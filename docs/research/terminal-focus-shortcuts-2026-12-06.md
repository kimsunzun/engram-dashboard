# App shortcuts while a terminal pane or a text input has focus — peer practice

- **Status:** draft — cross-family review **pending** (waiting for the user's approval to send to codex). Until that review runs, this report is **degraded: medium (grounding only — no cross-family check)** and no finding is tagged 「certain」.
- **Date:** 2026-12-06 · **Tier:** medium · **Mode:** design decision (flow §7).
- **Method:** 5 collectors in parallel (IDE terminals · standalone terminals · agent-manager GUIs (source) · TUI conflict surface + xterm.js encoding (source) · chat text inputs). Main checked load-bearing claims against the quoted sources and re-read the local sources (xterm.js 6.0.0 `Keyboard.ts`, orca `keybindings.ts` / `constants.ts` / `package.json`, paseo `keyboard-shortcuts.ts`).
- **Confidence legend:** likely = supported by a source, no independent second source / no review yet · uncertain = partly supported or inferred · unknown = not found.
- **Question (from the shortcut-system design, tracking T-42):** when keyboard focus is inside a terminal pane (xterm.js running Claude Code / Codex) or our chat input, should a shortcut the user has bound fire (the app takes the key) or should the terminal / input always get the key? Today the global table ignores both (`src/commands/keybindings.ts` focus guard).

## 0. Conclusion

1. **No checked peer gives the terminal every key** (likely — 12 terminal-hosting apps with a determined answer: Windows Terminal, WezTerm, kitty, Tabby, VS Code, JetBrains, Zed, orca, paseo, t3code, Wave, vibe-kanban; not a field-wide claim). Every one lets at least some app shortcuts fire while a terminal has focus. Our current behaviour (terminal and inputs get everything) matches none of them.
2. **Peers split into three models** for where the line is drawn (likely):
   - **App first** — a bound key is taken wherever focus is; the user gives a key back per key. Windows Terminal, WezTerm, kitty, Wave, orca (default), vibe-kanban (Ctrl+K only).
   - **Terminal first + allow list** — the terminal gets keys except a list of app commands. VS Code (~170 commands), JetBrains (~85 actions, default on).
   - **Per-binding flag / context** — each binding says whether it works in the terminal. paseo, t3code, Zed. orca adds a global switch ("Orca first / Terminal first") on top of a per-binding `allowInTerminal` flag.
3. **All three models leave plain Ctrl+letter and Alt+letter to the shell by default** — App-first apps by choosing Ctrl+Shift (or Alt on Wave) for their defaults, the others by rule (likely).
4. **Behind our xterm.js 6.0.0, Ctrl+Shift+letter never reaches the TUI** (likely — source read): xterm.js sends no bytes for it, so taking it costs Claude Code / Codex nothing. Ctrl+Tab / Ctrl+Shift+Tab are also lossless (the TUI only ever sees plain Tab / Shift+Tab). **This stops being true with xterm.js 6.1 (kitty keyboard protocol)** — see §3.
5. **Text inputs:** chat apps (Slack, Teams) and VS Code keep editing keys (Ctrl+A/C/V/X/Z, arrows, Enter/Shift+Enter) for the field and let modified non-editing combos act as app shortcuts (uncertain for Slack — the doc does not say they fire while typing). orca diverges: its main dispatcher skips editable targets.
6. **Korean IME must be guarded once, centrally** (`isComposing || keyCode === 229`) — MDN, VS Code PR #328269, paseo (likely).

## 1. Constraints (from CLAUDE.md and decisions so far)

- LLM-first control: rebinding goes through commands only for now (user decision 2026-12-06 — likely on top of `settings.*`; a settings value is one string).
- "Minimal blocking": the backends (Claude Code / Codex TUIs) own their own keys; we only block what breaks execution or security.
- Korean IME is common; the existing focus guard in `keybindings.ts` is load-bearing.
- No settings screen yet; a keymap screen comes with the options panel.

## 2. Findings by peer group

### 2-1. Standalone terminal emulators — app first (likely)

| App | Bound key in focused terminal | Give a key back | Default modifiers | Source |
|---|---|---|---|---|
| Windows Terminal | app takes it | `{"id": "unbound", "keys": ...}` / `null` — "The unbound key will pass to the underlying terminal." | Ctrl+Shift+key; Alt+F4/Enter, F11 | MicrosoftDocs/terminal actions.md; terminal defaults.json |
| WezTerm | app takes it | `DisableDefaultAssignment` — "cause the key press to be propagated through to the tab" | Ctrl+Shift (non-mac), LEADER | wezterm docs keys.md, DisableDefaultAssignment.md |
| kitty | app takes it | `map X no_op` | Ctrl+Shift (`kitty_mod`) | kitty docs mapping.rst, faq.rst |
| Tabby | app takes it; suppressed only while an HTML `input` has focus (`input:focus`) | unknown | unknown | tabby-core hotkeys.service.ts (uncertain — source only, not run) |
| Hyper, Warp | uncertain | uncertain | Hyper mixes Ctrl and Ctrl+Shift | hyper win32.json; docs.warp.dev |

Windows Terminal documents the conflict case directly: Ctrl+V "will be blocked, with the Windows Terminal paste command taking priority, unless the `unbound` setting is adjusted" (actions.md).

### 2-2. IDE terminals — terminal first + allow list (likely)

- **VS Code:** xterm's `attachCustomKeyEventHandler` returns false (app handles) only when the key resolves to a command in `terminal.integrated.commandsToSkipShell` (default ~170: quick open, command palette, editor/panel navigation, tasks, debug F-keys, terminal split/new/kill, zoom), or has Meta, or is a chord. Users remove a default with `-commandId` or flip everything with `sendKeybindingsToShell` ("this will disable keyboard shortcuts like Ctrl+F"). Source: vscode `terminalInstance.ts`, `terminalConfiguration.ts`, `terminal.ts`; docs terminal/advanced.md.
- **Open VS Code issue #339173** (Claude Code users): "VS Code intercepts shortcuts they rely on (like Ctrl+P and Ctrl+Shift+P)"; the skip-list workaround "also disables the corresponding VS Code shortcuts globally". Asks that a TUI in the alternate buffer get all keys.
- **JetBrains:** "Override IDE shortcuts" is on by default → only a hard-coded list (~85 actions: tool windows, Goto*, tabs, terminal actions) reaches the IDE. One global checkbox; no per-action user list found (uncertain). A source comment removed Alt+Left/Right from the list "because a shell uses those keys to move the cursor by a word" (IJAI-2166). Source: intellij-community `TerminalEventDispatcher.kt`, `JBTerminalPanel.java`; JetBrains help settings-tools-terminal.
- **Zed:** keymap `Terminal` context; deeper context wins. The default Terminal block re-sends ctrl-b/c/e/o/w/q/r etc. to the shell with `terminal::SendKeystroke`; app keys kept there are Ctrl+Shift+C/V/F/W, Ctrl+Shift+5. Per key and per context — the finest control of the three. Source: zed default-windows.json, docs key-bindings.md, terminal.md.

### 2-3. Agent-manager GUIs (source reading) — mixed

| App (commit) | Model | Detail | Rebinding |
|---|---|---|---|
| orca (df7460af) | app first by default + global switch | `terminalShortcutPolicy: 'orca-first'` (constants.ts:288). Terminal first keeps only `scope === 'terminal'` or `allowInTerminal` bindings (keybindings.ts:1895-1915) — Ctrl+Tab, Ctrl+PageUp/Down are `allowInTerminal`. Settings row "Shortcuts in Terminal — Decide who first intercepts shortcuts". Shows a notification when Orca-first captures a chord inside a terminal. | yes (overrides + recorder UI) |
| paseo (bbe3f17) | per-binding flag | `terminal?: false` = "disabled when terminal is focused" (keyboard-shortcuts.ts:75-76). On Windows the Ctrl twins of mac Cmd shortcuts carry `terminal: false` (e.g. Ctrl+O, :276-285). Window keydown capture listener; IME guard first. | yes (per binding id) |
| t3code (5378f87f9) | per-binding `when` | `mod+k` palette `when: "!terminalFocus"`; `mod+n` = new terminal in terminal, new chat outside. Not xterm.js at this commit (own surface). | yes (`keybindings.json`) |
| Wave (main 2583a631) | app first | terminal key handler asks the app keymap first and returns false if handled (term-model.ts:699-779); on Windows Wave's "Cmd" modifier is Alt (keyutil.ts:235); toggle `app:disablectrlshiftarrows`. | toggles only (general rebinding unknown) |
| vibe-kanban (78580443) | one global | Ctrl/Cmd+K in window capture phase, no focus guard. | none found (uncertain) |

## 3. Conflict surface: what the TUIs use and what xterm.js can carry

Source: our `node_modules/@xterm/xterm` 6.0.0 (`Keyboard.ts:308-367`, `CoreBrowserTerminal.ts` `_keyDown`) — main re-read; Claude Code docs keybindings.md / interactive-mode.md; openai/codex `codex-rs/tui/src/keymap.rs` (main branch, not a release).

| Family | Used by Claude Code / Codex | What the TUI gets through xterm.js 6.0.0 | Verdict for app shortcuts |
|---|---|---|---|
| Ctrl+Shift+letter | listed in docs (Ctrl+Shift+C copy, Ctrl+Shift+- undo; Codex Ctrl+Shift+Z redo) | **nothing** (except Ctrl+Shift+- → 0x1F, Ctrl+Shift+2 → NUL) | safe today |
| Ctrl+Tab / Ctrl+Shift+Tab | no | plain Tab / Shift+Tab (Ctrl dropped) | lossless |
| Ctrl+0/1/2/9 | no | nothing | safe |
| Ctrl+letter | almost all of A-Z (readline, Ctrl+C/D reserved, Ctrl+R history, Ctrl+T todos/transcript, Ctrl+O ...) | C0 byte | **collides** |
| Alt+letter | Claude Code P/O/T/V/B/F/D/Y; Codex R/B/F/D, Alt+arrows reserved | ESC + letter | **collides** |
| Esc, Shift+Tab | both, reserved | ESC / CSI Z | **collides** |
| F2-F4, F7-F9 | Codex | CSI/SS3 | collides (Codex) |

- The app can claim a key before the PTY sees it: `attachCustomKeyEventHandler` runs before encoding; the IME composition check runs after it, so the app's handler must skip composing events itself (likely — order read in source).
- **xterm.js 6.1 changes this.** orca pins `@xterm/xterm` 6.1.0-beta.287 and has a bypass policy because "when a CLI activates kitty progressive enhancement (CSI > N u), xterm's KittyKeyboard encoder turns every modifier chord" into CSI-u (orca `xterm-bypass-policy.ts:8-17`). Codex requests that protocol; Claude Code detects it. Our `package.json` has `"@xterm/xterm": "^6.0.0"`, so a stable 6.1 would be picked up by the caret range. After that, Ctrl+Shift+letter becomes visible to the TUIs and taking it is no longer free. (likely — main's inference from orca source + collector 4; not run.)
- Under a Korean IME, xterm.js drops Ctrl+letter, Ctrl+Space and bare Esc (open issue xtermjs/xterm.js#6065, Windows 11 + Microsoft Korean IME + xterm 6.0.0). This affects the TUIs' own keys, not only ours.

## 4. Text inputs

- Slack: formatting keys are scoped to the message field ("Make sure your cursor is in the message field to perform these shortcuts"); navigation keys (Ctrl+K, Ctrl+J, Ctrl+N) are listed globally — whether they fire while typing is not stated (uncertain).
- Teams: compose keys (Ctrl+Shift+X expand, Shift+Enter newline, Ctrl+Enter send in expanded box) are separate from global keys (Ctrl+G) (likely).
- VS Code: bindings are global unless a `when` clause scopes them (`editorTextFocus`, `textInputFocus`) (likely).
- paseo / t3code fire most shortcuts inside text inputs (paseo suppresses only `editable: false` bindings); orca skips editable targets so editor keys like Cmd+B (bold) work, but treats xterm's helper textarea as terminal, not as an input.
- IME: MDN recommends `event.isComposing || event.keyCode === 229`; VS Code PR #328269 centralised that after repeated per-site bugs; VS Code #350934 is the same bug in a raw DOM handler (likely).

## 5. Options for our app (design-decision output)

> **Implications — main's inference, one confidence level lower than the findings.** For the reviewer: this section is not sourced fact.

| Option | Peers | User sees | Fits "commands only, one string per setting" | Fits "minimal blocking" | Cost |
|---|---|---|---|---|---|
| **A. App first** — a bound key fires everywhere; defaults use Ctrl+Shift / Ctrl+Tab; binding a Ctrl+letter / Alt+letter / Esc / Shift+Tab is allowed but the `settings.set` answer warns that the terminal will lose it | Windows Terminal, WezTerm, kitty, Wave, orca default | Shortcuts work while typing in a terminal or the chat box. A user who binds Ctrl+R loses Claude's history search inside terminals (warned). | good — key → command only | good for defaults (they cost the TUI nothing on xterm 6.0); user-chosen collisions are the user's call | smallest |
| **B. Terminal first + allow list** | VS Code, JetBrains | Only listed commands work while a terminal has focus; others need a click outside first. | needs a second setting (the list) | best for TUIs | medium; VS Code #339173 shows users still fight the list |
| **C. Per-binding "also in terminal" flag**, default derived from the key family (Ctrl+Shift → yes, Ctrl/Alt+letter → no) | paseo, t3code, Zed; orca's `allowInTerminal` | Same as A for safe keys; a Ctrl+letter binding works only outside terminals. | needs structure per binding (string gets crowded) | good | medium |
| A + global switch (orca) | orca | A, plus one "terminal first" escape hatch | one extra choice setting | good | small on top of A |

Rejected-alternative candidates (for an ADR): **"terminal gets every key" (today's behaviour)** — no checked peer does it, and in this app focus is almost always in a terminal or the chat box.

## 6. Grounding results (main)

| Claim | Result | Basis |
|---|---|---|
| WT intercepts bound keys; `unbound` passes them through | supported | verbatim quotes from actions.md |
| VS Code terminal-first with a skip list; `-command`; `sendKeybindingsToShell` | supported | verbatim source/doc quotes |
| JetBrains default on + allow list | supported | doc quote + `TerminalOptionsProvider.kt` default |
| orca default orca-first; terminal-first keeps only terminal / allowInTerminal | supported | re-read `constants.ts:288`, `keybindings.ts:1895-1915` |
| paseo `terminal: false`; Windows Ctrl twins flagged | supported | re-read `keyboard-shortcuts.ts:75-76, 276-285` |
| xterm.js 6.0.0 sends nothing for Ctrl+Shift+letter | supported | re-read `Keyboard.ts:308-367` (the Ctrl branch requires !shift; the fallback handles only '_' and '@') |
| xterm.js 6.1 kitty encoder changes Ctrl+Shift handling | partly supported | orca comment + pinned 6.1.0-beta; xterm.js 6.1 source not opened |
| Slack app keys fire inside the input | not supported (doc silent) | tagged uncertain |
| Conclusion 1 "no checked peer gives the terminal every key" | supported for the 12 terminal-hosting apps with a determined answer; not a field-wide claim | §2 tables |

## 7. Cross-family review

Pending (needs the user's approval to send this report to codex).

## 8. Limits and gaps

- Not checked: Tabby/Hyper behaviour beyond source hints, Warp TUI conflicts, Discord, Claude / ChatGPT desktop apps, Visual Studio, Eclipse, tmux manual.
- Codex keys are from the main branch, not a release; Claude Code keys are from the docs, installed versions may differ.
- WebView2: whether Ctrl+Shift+letter that xterm does not cancel also triggers browser accelerators (e.g. Ctrl+Shift+I) — not checked.
- IME behaviour of peers' global dispatchers (orca, Wave) — unknown.
- Raw collector notes: session scratchpad (`terminal-focus-keys-collect-1..5.md`), not kept in the repo.
