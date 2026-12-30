# ADR-0505: Keyboard shortcuts are user-rebindable through LLM commands, resolved in each window from the deepest focused area, with user changes in a dedicated keybindings file the shell owns

- Status: Accepted (2026-12-13, basis: user decisions 2026-12-06 … 12-13 in conversation; conventions per decision in research `docs/research/keybinding-system-conventions-2026-12-13.md` and `docs/research/terminal-focus-shortcuts-2026-12-06.md`) · partly replaced by ADR-0529 (decision 11 tells every window when it changes) · partly replaced by ADR-0580 (consequence on modal dialogs, except F11) · partly replaced by ADR-0597 (decision 6: a paste key of a terminal runs also while a syllable is composed)
- Related: ADR-0022 · ADR-0237 (chat Esc moves into the keymap as one row, as that ADR planned) · ADR-0307 (LLM command rules) · ADR-0372 (settings change through LLM commands) · `docs/process/S68-keybindings/` · `docs/tracking.md` T-42 · Amends ADR-0055 (Custom keymap storage and keybinding focus-guard invariant) · Amended by ADR-0529 (decision 11 tells every window when it changes) · Amended by ADR-0580 (consequence on modal dialogs, except F11) · Amended by ADR-0597 (decision 6: a paste key of a terminal runs also while a syllable is composed)

## Context
The app has one global shortcut (Ctrl+Tab → `tab.next` in `BINDINGS`, `src/commands/keybindings.ts`), and its focus guard ignores it whenever focus is inside a terminal or a text input — almost always in this app. Every other key (chat Enter and Esc, rename Enter/Esc, picker keys, popup Esc) is wired by hand in its component, so the user cannot change any of them and the LLM cannot see them. ADR-0055 left custom keymap storage and the when-context model as follow-ups. The user asked for the system first: 「단축키 시스템을 만들자고. 그 시스템이란게 커스텀하게 단축키를 변경하는거. 목록은 그 이후에 하는게 좋을것 같은데?」 (2026-12-06), and to follow conventions throughout: 「처음부터 끝까지 다 관행을 참조해. 단축키에 우리만의 아이디어가 들어갈 필요는 없어」 (2026-12-08).

## Decision
1. **A binding is key + command + area (+ optional command args).** Areas are kinds (global, tab bar, agent tree, slot, terminal, chat, reference graph, popup/menu, text input), not instances. Keys attach to commands; a command acts on the slot that has focus.
2. **Resolution follows Zed's precedence.** Search from the deepest area holding keyboard focus outward; the first area with a binding for the key runs exactly one command and consumes the key. Within one area the later binding wins — user over default, and the user's latest over older. An unbound key reaches the focused element as normal input. There is no separate "top priority" flag: whether a global key fires inside the terminal depends only on whether the terminal area binds that key.
3. **Terminal and text inputs are areas like any other.** The terminal area can claim a key for the terminal so a global binding does not steal it there; text inputs keep their editing keys. Which TUI keys the terminal claims by default belongs to the later default-list topic.
4. **Binding a key already used in the same area overrides it and the response names what it shadows. No key is reserved.** A command may have several keys; a default can be unbound.
5. **Reset one binding or all.** Resetting removes the user's row so the default applies again. No keymap presets — user: 「구지 프리셋까지는 없어도 될것같고 디폴트는 있어야될것 같기도한데」 (2026-12-08).
6. **Layout and IME independence.** Match the produced Latin letter, else the physical key position; an event that is part of an IME composition never triggers a shortcut; keys are written in English.
7. **Bound keys are shown next to their commands in right-click menus and tooltips.**
8. **No multi-keystroke sequences in v1.** User, after the survey: 「ㅇㅇ 필요없을것같음.」 (2026-12-09).
9. **Rebinding goes through LLM commands only until the options panel exists**; a shortcut screen and a shortcut index come with that panel. User: 「A는 옵션에 있어야되는데 일단 옵션 패널이 있어야됨. 아직 만들어야되서.」 and 「ㅇㅇ 알았어 그럼 명령으로만 하는걸로 하자. 일단은.」 (2026-12-06).
10. **User changes live in a dedicated keybindings file, separate from the settings file, holding only what the user changed, with three dedicated commands (list · set · reset) on the existing bus.** User: 「ㅇㅇ 단축키 전용이 있어야지.」 (2026-12-13). This replaces the tentative 2026-12-06 plan to ride on `settings.*`.
11. **Keys are caught and resolved in each window's frontend; the shell reads and writes the keybindings file and tells every window when it changes; the daemon does not know about keys** (it only delivers the LLM's commands).

## Rejected alternatives
- **Ride on `settings.get/set/reset` and the settings file** — a setting today is one string per fixed key (`src-tauri/src/settings/registry.rs`), while a keymap is an open-ended set of key + command + area rows; 6 of 9 checked apps keep keybindings in their own file (VS Code, Zed, Claude Code, t3code, orca, paseo). Grounds: code, quantitative.
- **VS Code-style resolution (the last matching rule wins, filtered by `when`, plus a separate list of commands that skip the terminal)** — our screen nests areas, which Zed's depth rule follows directly; VS Code needs a second mechanism for the terminal, and users of Claude Code inside VS Code report fighting that list (microsoft/vscode#339173). Grounds: review. weak — shown to the user 2026-12-08 next to Zed's rule; the user did not object and moved on.
- **The terminal or text input keeps every key (today's behaviour)** — none of the 12 terminal-hosting apps checked does this, and in this app focus is almost always in a terminal or the chat box (focus report §0). Grounds: review, quantitative.
- **Reserve keys that cannot be rebound (Claude Code)** — VS Code, Zed and Windows Terminal reserve none; our app is not a TUI, and the terminal area's own claims already protect TUI keys. Grounds: review.
- **Let the LLM edit a JSON file directly** — no validation (a mistyped command id makes the key silently do nothing, as the dead Ctrl+Shift+T did per `keybindings.ts`), no live update or conflict notice, and a second control surface (CLAUDE.md "LLM-first control"). Grounds: code.
- **Catch keys in the Rust shell** — key events and the focused element live in the webview; the shell would only see OS-global hotkeys or menu accelerators, which the app does not have. Grounds: code.
- **Multi-keystroke sequences, presets, a shortcut screen now** — rejected directly by the user (decisions 5, 8, 9).

## Rationale
- Zed docs "Precedence": bindings matching lower context nodes win; at the same level the later definition wins, and user bindings load after built-ins. Zed's default Windows keymap has a `Terminal` context that re-sends conflicting keys with `terminal::SendKeystroke`.
- VS Code: user `keybindings.json` rules are appended after the defaults; the key-recording widget warns "1 existing command has this keybinding"; contributed keybindings show wherever the command is shown (`contribution-points.md` "contributes.keybindings").
- xterm.js 6.0.0 (our pin) sends no bytes for Ctrl+Shift+letter and drops the Ctrl of Ctrl+Tab, so app shortcuts on those keys cost the TUIs nothing today (focus report §3).
- Layout and IME: t3code and orca match the logical key first and the physical position only as a fallback; paseo skips shortcuts while `isComposing || keyCode === 229` (MDN's recommendation).
- Full per-decision sources: the two research reports named in the status line.

## Consequences / invariants
- ADR-0055's follow-up "custom keymap storage (localStorage)" is resolved as a shell-owned file, not localStorage, and its keybinding focus guard is replaced by area resolution: an app binding may fire inside a terminal or an input, but only for a bound key, and a deeper area (terminal claim, text-input editing keys) always wins.
- Every shortcut handler that today lives in a component moves into the keymap as a command row, except the keys of modal dialogs (they stay with the shared `Modal`, which also pauses shortcuts) and listeners that only observe keys without consuming them (scroll follow). New UI adds shortcuts only as keymap rows, never as an ad-hoc `keydown` handler. ADR-0237's chat Esc condition moves with its command (`agent.interrupt`'s `when`), not onto a row.
- IME composition events must never reach command resolution.
- The keybindings file holds only user changes; defaults are code. A user row for a command id that no longer exists stays in the file and is reported, not silently dropped (detail in the S68 TRD).
- Risk carried: xterm.js 6.1's kitty keyboard protocol makes Ctrl+Shift+letter visible to TUIs; the `^6.0.0` pin can pick it up.
