# UI inventory for the Chrome-style move

Read from the working tree at commit `adcded4a` (merge of origin/master). All paths are relative to `I:/Engram/apps/engram-dashboard`. Nothing was built or run; everything below is from reading code, and "will break" means expected from what the test asserts, not observed.

## 0. Two things that changed under this brief

- **The merge was committed while I was reading.** HEAD was `9c81b66c` at the start and is `adcded4a` now. Source changes in it are comments only (58 files), line numbers here are from after it.
- **"HEAD numbering" of ui-rules is now +6.** `docs/reference/ui-rules.md` is gone; the file is `docs/conventions/ui-rules.md` and old R18 - R35 are **R24 - R41** there (T-298 already says R24 - R41). New R18 - R23 came from master: popups through `FloatingLayer`, one `Modal`, `guard`, one shared hidden-confirmations list, Esc order. **This report uses the new numbers.** `settings-ui-conventions.md` is now under `docs/conventions/`.

| Old | New | Subject |
|---|---|---|
| R18 | R24 | first press works, one 1 s hold |
| R19 | R25 | one shared dialog part |
| R20 | R26 | settings cards |
| R21 | R27 | dark #1f1f1f |
| R22 | R28 | dialog look |
| R23 | R29 | approval popup |
| R24 | R30 | one set of parts |
| R25 | R31 | PC page order, switch turns Same network on |
| R26 | R32 | one-line descriptions |
| R27 | R33 | no Save |
| R28 | R34 | two kinds of button, row menu |
| R29 | R35 | two lists |
| R30 | R36 | direct or relay in the edit dialog |
| R31 | R37 | address field always there |
| R32 | R38 | language choice |
| R33 | R39 | create = start |
| R34 | R40 | tree by PC |
| R35 | R41 | gear |

## 1. Theme

- Tokens: `src/styles/theme.css` (three themes: `dark`, `light`, `e-ink`, chosen by `:root[data-theme]`). `src/index.css` imports it, maps seven tokens to Tailwind names (`@theme inline`) and paints `html, body, #root` with `var(--bg, #0a0a0a)`. Fonts: `src/styles/font.css`.
- Uses of a token = `var(--x)` outside `theme.css`, in non-test files. The seven base tokens are also reached through Tailwind names (second table).

### Token use counts

| Token | Uses | Files | Used inside theme.css |
|---|---|---|---|
| `--bg` | 41 | 20 | 7 |
| `--bg-secondary` | 29 | 19 | 10 |
| `--surface-elevated` | 4 | 4 | 2 |
| `--text` | 47 | 30 | 47 |
| `--text-muted` | 39 | 13 | 19 |
| `--border` | 70 | 35 | 3 |
| `--accent` | 22 | 19 | 4 |
| `--status-running` | 5 | 2 | 3 |
| `--status-blocked` | 11 | 7 | 17 |
| `--scrollbar-thumb` | 5 | 2 | 0 |
| `--status-danger` | 13 | 9 | 14 |
| `--vendor-claude` | 0 | 0 | 3 |
| `--vendor-codex` | 0 | 0 | 3 |
| `--color-scheme` | 1 | 1 | 1 |
| `--tab-bar-bg` | 4 | 2 | 5 |
| `--tab-bar-edge` | 5 | 5 | 0 |
| `--tab-active-bg` | 3 | 1 | 1 |
| `--tab-hover-bg` | 1 | 1 | 0 |
| `--tab-separator` | 1 | 1 | 0 |
| `--tab-button-hover-bg` | 6 | 2 | 3 |
| `--tab-text-inactive` | 3 | 1 | 0 |
| `--tab-text` | 2 | 1 | 0 |
| `--chrome-number-fg` | 1 | 1 | 0 |
| `--caption-fg` | 2 | 1 | 0 |
| `--caption-hover-bg` | 2 | 1 | 0 |
| `--caption-close-hover-bg` | 1 | 1 | 0 |
| `--caption-close-hover-fg` | 1 | 1 | 0 |
| `--chrome-inactive-fg` | 0 | 0 | 4 |
| `--usage-ok` | 0 | 0 | 2 |
| `--usage-warn` | 0 | 0 | 2 |
| `--usage-danger` | 0 | 0 | 2 |
| `--usage-none` | 1 | 1 | 0 |
| `--usage-badge` | 2 | 1 | 0 |
| `--usage-ok-fill` | 0 | 0 | 0 |
| `--usage-warn-fill` | 0 | 0 | 0 |
| `--usage-danger-fill` | 0 | 0 | 0 |
| `--usage-track` | 1 | 1 | 0 |
| `--usage-bar-border` | 1 | 1 | 0 |
| `--usage-danger-border` | 1 | 1 | 0 |
| `--usage-stale` | 1 | 1 | 0 |
| `--usage-vendor-claude` | 1 | 1 | 0 |
| `--usage-vendor-codex` | 1 | 1 | 0 |
| `--band-danger-bg` | 1 | 1 | 0 |
| `--band-danger-border` | 1 | 1 | 0 |
| `--band-warning-bg` | 1 | 1 | 0 |
| `--band-warning-border` | 1 | 1 | 0 |
| `--graph-kind-agent` | 0 | 0 | 0 |
| `--graph-kind-preset` | 0 | 0 | 0 |
| `--graph-kind-instruction` | 0 | 0 | 0 |
| `--graph-kind-skill` | 0 | 0 | 0 |
| `--graph-kind-hook` | 0 | 0 | 0 |
| `--graph-kind-settings` | 0 | 0 | 0 |
| `--graph-kind-folder` | 0 | 0 | 0 |
| `--graph-kind-missing` | 0 | 0 | 0 |
| `--graph-kind-unknown` | 1 | 1 | 0 |
| `--graph-problem` | 9 | 2 | 0 |
| `--graph-mount-state` | 1 | 1 | 0 |
| `--graph-edge` | 2 | 2 | 0 |
| `--graph-edge-lit` | 1 | 1 | 0 |
| `--graph-node-bg` | 1 | 1 | 0 |
| `--graph-selection` | 4 | 1 | 0 |
| `--graph-ring-width` | 2 | 1 | 0 |
| `--graph-flash` | 1 | 1 | 0 |
| `--row-selected-bg` | 5 | 5 | 0 |
| `--row-selected-inactive-bg` | 4 | 4 | 0 |
| `--row-hover-bg` | 32 | 20 | 0 |
| `--row-focus-outline` | 3 | 3 | 0 |
| `--row-selected-font-weight` | 4 | 4 | 0 |
| `--row-dimmed-opacity` | 2 | 2 | 0 |
| `--row-dimmed-font-style` | 3 | 3 | 0 |
| `--cue-warning` | 41 | 18 | 0 |
| `--cue-blocking` | 9 | 6 | 0 |
| `--cue-unsaved` | 4 | 4 | 0 |
| `--cue-edited` | 1 | 1 | 0 |
| `--cue-edited-decoration` | 1 | 1 | 0 |
| `--chat-rail-row-pt` | 4 | 3 | 0 |
| `--chat-wait-strip-h` | 3 | 2 | 0 |
| `--chat-plain-row-pt` | 2 | 2 | 0 |
| `--chat-user-py` | 3 | 2 | 0 |
| `--chat-user-px` | 3 | 2 | 0 |
| `--chat-user-my` | 3 | 2 | 0 |
| `--chat-rail-gutter` | 3 | 3 | 0 |
| `--chat-rail-line-offset` | 4 | 2 | 0 |
| `--chat-rail-dot-top` | 4 | 2 | 0 |
| `--chat-font-size` | 3 | 3 | 0 |
| `--chat-line-height` | 3 | 3 | 0 |
| `--scrollbar-size` | 7 | 2 | 0 |
| `--scrollbar-radius` | 2 | 2 | 0 |

(Counts include mentions in comments, so a count of 1 - 2 can be a comment. A 0 does not mean dead: `--graph-kind-*` names are built at run time (`src/slots/reference-graph/GraphNode.tsx:27`), and so are the `--usage-ok/warn/danger` names and their `-fill` ones (`src/components/slot/UsageSlot.tsx:782`, `:826`). `--vendor-*` and `--chrome-inactive-fg` are used through other tokens.)

| Tailwind name | Token | Uses | Files | As |
|---|---|---|---|---|
| background | `--bg` | 6 | 5 | bg-background 6 |
| surface | `--bg-secondary` | 13 | 7 | bg-surface 13 |
| foreground | `--text` | 22 | 11 | text-foreground 21, bg-foreground 1 |
| muted | `--text-muted` | 88 | 35 | text-muted 87, bg-muted 1 |
| border | `--border` | 19 | 10 | border-border 18, bg-border 1 |
| accent | `--accent` | 9 | 5 | outline-accent 4, border-accent 3, bg-accent 1, text-accent 1 |
| elevated | `--surface-elevated` | 4 | 3 | bg-elevated 4 |

### Hard-coded colours outside theme.css (non-test)

| Where | Value | What |
|---|---|---|
| src/components/preset/AddItemsPopover.tsx:201 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/components/preset/DetailFlyout.tsx:213 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/components/preset/NewAgentPresetPicker.tsx:254 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/components/slot/StructuredTextView.tsx:164 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:165 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:235 | `border-red-500/60` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:259 | `border-red-500` `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:289 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:331 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:343 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/StructuredTextView.tsx:531 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/TerminalSlot.tsx:74 | `#0a0a0a` `#e0e0e0` `#ffffff` | xterm theme (background, text, cursor), same in every theme |
| src/components/slot/TerminalSlot.tsx:338 | `#0a0a0a` | padding around the terminal |
| src/components/slot/UsageSlot.tsx:966 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/components/slot/chat/ChatRow.tsx:22 | `bg-green-500` `bg-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/chat/ToolGroupRow.tsx:37 | `text-red-500` | chat error / tool colour, should be a status token |
| src/components/slot/richBranding.css:26 | `#10a37f` | codex panel tint |
| src/components/slot/structuredItems.css:27 | `rgba(255, 255, 255, 0.04)` | chat code / tool box fill; a white wash that is invisible on the light theme |
| src/components/slot/structuredItems.css:38 | `rgba(255, 255, 255, 0.08)` | chat code / tool box fill; a white wash that is invisible on the light theme |
| src/components/slot/structuredItems.css:83 | `rgba(0, 0, 0, 0.25)` | chat code / tool box fill; a white wash that is invisible on the light theme |
| src/components/ui/ContextMenu.tsx:111 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/components/ui/Modal.tsx:50 | `rgba(0, 0, 0, 0.3)` | dimming behind a modal, 30%; R28 wants 50% |
| src/components/ui/scroll-area.css:37 | `rgba(255, 255, 255, 0.24)` | fallback of a token |
| src/harness-display/ClaudeMascot.tsx:36 | `#c97b5c` | mascot drawing |
| src/harness-display/CodexMascot.tsx:36 | `#10a37f` | mascot drawing |
| src/index.css:29 | `#0a0a0a` | fallback of a token |
| src/index.css:89 | `rgba(255, 255, 255, 0.24)` | fallback of a token |
| src/index.css:110 | `rgba(255, 255, 255, 0.24)` | fallback of a token |
| src/lab/terminal/TerminalView.tsx:37 | `#0a0a0a` `#e0e0e0` `#4a9eff` | lab terminal |
| src/slots/library/tree/UnsavedDrafts.tsx:33 | `rgba(0,0,0,0.3)` | popup shadow, repeated |
| src/themes.ts:12 | `#0a0a0a` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:13 | `#e0e0e0` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:14 | `#1a1a1a` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:15 | `#333333` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:18 | `#f5f5f5` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:19 | `#1a1a1a` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:20 | `#ffffff` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:21 | `#dddddd` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:24 | `#f0ede4` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:25 | `#1a1814` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:26 | `#e8e4d8` | dead file: nothing imports `src/themes.ts` |
| src/themes.ts:27 | `#bbbbbb` | dead file: nothing imports `src/themes.ts` |

`bg-transparent` / `transparent` are not listed. No `hsl()` found. No other Tailwind palette classes found.

### Mirrors of a theme value

- Rust window and webview background: src-tauri/src/theme.rs:64 (`page_background`). A test in that file reads `theme.css` and fails if `--bg` differs, so both change together. src-tauri/src/webview_env.rs:564 asserts the same three values again.
- xterm: src/components/slot/TerminalSlot.tsx:74 and src/components/slot/TerminalSlot.tsx:74. Not tied to the theme: the terminal is dark in light and e-ink too. R27 names the terminal, so it changes; following the theme would be a new decision.
- First paint fallback: src/index.css:29.
- `index.html`: no colour. `tauri.conf.json` / `tauri.dev.conf.json`: no colour (windows are built in Rust). Splash: not found.
- Title bar buttons are HTML (`src/components/layout/titleRow/CaptionButtons.tsx`) and take tokens only; no Rust colour for them.
- Agent CLI colours inside a terminal (ANSI palette): xterm defaults, not set here.

### Tests that assert colours or read theme.css

- Rust: `src-tauri/src/theme.rs` (theme.css parity), src-tauri/src/webview_env.rs:564.
- `src/styles/theme.test.ts`: which row, cue and band tokens exist per theme, e-ink shape rules, band backgrounds must end in `var(--bg-secondary)`. No fixed hex value.
- `src/store/chatStyleStore.test.ts` (`--chat-*` set), `src/components/slot/UsageSlot.test.tsx`, `src/components/layout/titleRow/TitleRow.test.tsx`, `src/slots/settings/SettingsSlot.test.tsx` read theme.css as text.
- src/components/slot/TerminalSlot.test.tsx:474: cursor only.
- `StructuredTextView.test.tsx` (7 places) and `ToolGroupRow.test.tsx` (2) look for `text-red-500` / `bg-red-500` / `bg-green-500` classes.
- `src/util/affectedTests.test.ts` ties `theme.css` to the shell crate: a theme change makes the affected-tests run include `cargo test -p engram-dashboard`.

### Contrast of today's dark values on the new surfaces (computed)

| Colour | on #1f1f1f | on #2a2a2a (card, dialog) | on #333333 (tab bar) |
|---|---|---|---|
| --text #e0e0e0 | 12.49 | 10.87 | 9.57 |
| --text-muted #888 | 4.65 | 4.05 | 3.56 |
| mock muted #a9a9a9 | 7.01 | 6.11 | 5.38 |
| --tab-text-inactive #999 | 5.79 | 5.04 | 4.43 |
| --chrome-inactive-fg #7a7a7a | 3.84 | 3.34 | 2.94 |
| --border #242424 | 1.06 | 1.08 | 1.23 |
| mock field border #737373 | 3.48 | 3.03 | 2.66 |
| --status-danger #f85149 | 4.92 | 4.28 | 3.77 |
| --accent #4a9eff | 5.99 | 5.21 | 4.59 |

So `--text-muted`, `--tab-text-inactive`, `--chrome-inactive-fg`, `--border` and `--bg-secondary` (#141414, now darker than the page) must move with `--bg`. `--bg-secondary` is the raised surface of menus, dialogs, buttons, chat boxes and inputs, but also the whole background of the agent tree (`src/components/agent/AgentList.tsx:878`, `:887`): raised to #2a2a2a, the tree becomes a panel lighter than the content, and its own selection mix (`:250`) shifts with it. One `--border` cannot serve both card lines (faint) and field borders (3:1): a separate field-border token is needed.

Mock values (`ui-all-chrome-style.html`, last rules win): page #1f1f1f, tab bar #333, card/dialog/menu #2a2a2a, dialog border #434343, card line #3a3a3a, field border #737373, ordinary button #343434 with border #3c3c3c (in a dialog #3a3a3a / #444), main #4a9eff with text #08131f, danger fill #d64541, danger text #f08a84, selected tab / row #3d4654, radius 6 (controls), 8 (cards, menus), 10 (dialogs).

## 2. Controls

Counts in non-test files: raw `<button>` 84, `<input>` 21 (3 of them checkboxes), `<textarea>` 1, `<select>` **0**, `role="switch"` 1, `role="tab"` 1 (mapped), `role="button"` 0. The mock's select for the default preset has no counterpart in the code: today it is a button that opens a searchable popup.

"(use of X)" rows are uses of a local component whose own markup is listed where it is defined. Style = the class string, or the constant / inline style that gives the look.

### Settings, PC link, approval

| Where | Element | Style | Target part |
|---|---|---|---|
| src/slots/settings/LeavePrompt.tsx:224 | Btn | `component` | main button; goes with R33 |
| src/slots/settings/LeavePrompt.tsx:232 | Btn | `component` | text link / ordinary; goes with R33 |
| src/slots/settings/LeavePrompt.tsx:241 | PlainButton | `component` | ordinary button; goes with R33 |
| src/slots/settings/SettingsSlot.tsx:49 | button | `{tabStyle(openable, selected)}` | tab |
| src/slots/settings/agents/AgentsTab.tsx:63 | button | `{off ? BUTTON_OFF : BUTTON}` | ordinary button (Reset) |
| src/slots/settings/pcLink/AddPcDialog.tsx:478 | DialogField | `component` | (DialogField label) |
| src/slots/settings/pcLink/AddPcDialog.tsx:479 | input | `{{ ...input, fontFamily: 'var(--font-mono, monospace)' }}` | field (ID, monospace; mock: textarea) |
| src/slots/settings/pcLink/AddPcDialog.tsx:508 | DialogField | `component` | (DialogField label) |
| src/slots/settings/pcLink/AddPcDialog.tsx:509 | input | `{input}` | field (name) |
| src/slots/settings/pcLink/AddPcDialog.tsx:529 | DialogField | `component` | (DialogField label) |
| src/slots/settings/pcLink/AddPcDialog.tsx:530 | input | `{input}` | field (address) |
| src/slots/settings/pcLink/AddPcDialog.tsx:559 | PlainButton | `component` | ordinary button (Cancel) |
| src/slots/settings/pcLink/AddPcDialog.tsx:563 | PlainButton | `component` | ordinary button (Close) |
| src/slots/settings/pcLink/AddPcDialog.tsx:568 | Btn | `component` | main button (Add) |
| src/slots/settings/pcLink/AddPcDialog.tsx:579 | Btn | `component` | main button, waiting |
| src/slots/settings/pcLink/AddPcDialog.tsx:585 | Btn | `component` | main button (Try again) |
| src/slots/settings/pcLink/AddPcDialog.tsx:596 | PlainButton | `component` | ordinary button (Cancel) |
| src/slots/settings/pcLink/ApprovalPopup.tsx:182 | Btn | `component` | icon button (✕; the mock has none) |
| src/slots/settings/pcLink/EditPcDialog.tsx:168 | DialogField | `component` | (DialogField label) |
| src/slots/settings/pcLink/EditPcDialog.tsx:169 | input | `{input}` | field (name) |
| src/slots/settings/pcLink/EditPcDialog.tsx:190 | DialogField | `component` | (DialogField label) |
| src/slots/settings/pcLink/EditPcDialog.tsx:191 | input | `{input}` | field (address) |
| src/slots/settings/pcLink/EditPcDialog.tsx:217 | PlainButton | `component` | ordinary button (Close / Cancel) |
| src/slots/settings/pcLink/EditPcDialog.tsx:221 | Btn | `component` | main button (Save) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:279 | CopyButton | `component` | ordinary button (Copy) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:599 | button | `{{ position: 'relative', flexShrink: 0, width: 28, height: 16, padding: 0, borderRadius: 8, border: '1px solid var(--border)', background: checked ...` | switch |
| src/slots/settings/pcLink/PcConnectionTab.tsx:730 | input | `{{ ...input, flex: '0 1 220px' }}` | field (this PC name) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:813 | Btn | `component` | ordinary button (Add PC) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1132 | Btn | `component` | row menu (Edit) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1135 | Btn | `component` | row menu (Remove) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1183 | Btn | `component` | ordinary button (nearby Add) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1318 | Btn | `component` | main button (knock Add) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1321 | Btn | `component` | ordinary button (knock Ignore) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1358 | input checkbox | `inline style` | checkbox now, switch in the target (methods) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1401 | input | `{{ ...input, flex: '0 1 260px' }}` | field (relay / lookup URL) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1421 | input | `{{ ...input, width: 70 }}` | field (port) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1439 | Btn | `component` | goes with R33 (Discard) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1443 | Btn | `component` | goes with R33 (Save) |
| src/slots/settings/pcLink/PcConnectionTab.tsx:1489 | Btn | `component` | danger-text ordinary button (new ID key) |
| src/slots/settings/pcLink/dialogParts.tsx:30 | button | `{{ background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderStyle: off ? 'dashed' : 'solid', borderRadius: 4, paddin...` | PlainButton: ordinary button |
| src/slots/settings/pcLink/peerUi.tsx:404 | button | `inline style` | Btn: ordinary button |
| src/slots/settings/pcLink/peerUi.tsx:462 | Btn | `component` | ConfirmBtn over Btn: two-step danger |
| src/slots/settings/pcLink/peerUi.tsx:490 | Btn | `component` | ordinary button (Copy) |
| src/slots/settings/pcLink/peerUi.tsx:796 | RequestButtons | `component` | (use of RequestButtons) |
| src/slots/settings/pcLink/peerUi.tsx:837 | Btn | `component` | ordinary (Adopt) |
| src/slots/settings/pcLink/peerUi.tsx:840 | Btn | `component` | ordinary (Not this run) |
| src/slots/settings/pcLink/peerUi.tsx:843 | ConfirmBtn | `component` | two-step danger (Start fresh) |
| src/slots/settings/pcLink/peerUi.tsx:858 | Btn | `component` | ordinary (Accept) |
| src/slots/settings/pcLink/peerUi.tsx:861 | Btn | `component` | ordinary (Not now) |
| src/slots/settings/pcLink/peerUi.tsx:864 | Btn | `component` | third answer (Not this run) |
| src/slots/settings/pcLink/peerUi.tsx:872 | Btn | `component` | ordinary (Allow) |
| src/slots/settings/pcLink/peerUi.tsx:875 | Btn | `component` | ordinary (Deny) |
| src/slots/settings/pcLink/peerUi.tsx:878 | Btn | `component` | third answer: goes with R29 |

### Shared UI parts

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/ui/ConfirmDialog.tsx:151 | DialogButton | `component` | (use of DialogButton) |
| src/components/ui/ConfirmDialog.tsx:202 | input checkbox | `inline style` | checkbox |
| src/components/ui/ConfirmDialog.tsx:264 | button | `{{ background: plain ? 'var(--bg)' : 'var(--bg-secondary)', color: danger ? 'var(--status-danger)' : 'var(--text)', border: '1px solid var(--border...` | ordinary / main / danger button by role |
| src/components/ui/RootErrorBoundary.tsx:56 | button | `"rounded border border-border bg-surface px-3 py-1 hover:bg-elevated"` | ordinary button |
| src/components/ui/RootErrorBoundary.tsx:63 | button | `"rounded border border-border bg-surface px-3 py-1 hover:bg-elevated"` | ordinary button |
| src/components/ui/daemonWait.tsx:289 | button | `{className} + {style}` | WaitButton: unused in production, fold into Button |

### Restore question, notices, launch

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/launch/LaunchNoticePopup.tsx:204 | button | `"shrink-0 rounded px-1 opacity-70 hover:opacity-100"` | icon button |
| src/components/layout/NoticeBand.tsx:50 | button | `"h-5.5 shrink-0 rounded border border-[color:color-mix(in_srgb,var(--text)_35%,transparent)] px-2.5 leading-none enabled:hover:bg-[var(--tab-button...` | ordinary button (on a tinted band) |
| src/components/layout/NoticeBand.tsx:60 | button | `"ml-auto flex size-5.5 shrink-0 items-center justify-center rounded hover:bg-[var(--tab-button-hover-bg)]"` | icon button |
| src/components/layout/RestoreModal.tsx:137 | button | `{BUTTON}` | main button |
| src/components/layout/RestoreModal.tsx:140 | button | `{BUTTON}` | ordinary button |
| src/pages/LaunchBlockedPage.tsx:167 | button | `{{ color: 'var(--text)' }}` | icon button (close) |

### Title row and tabs

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/layout/TabBar.tsx:404 | input | `{{ // ★Fit to content width★: with field-sizing:content the input takes only the draft text's width (a default input is fixed at the ~160px size at...` | field (inline rename) |
| src/components/layout/TabBar.tsx:450 | button | `{BUTTON_HOVER} + {{ ...CLOSE_STYLE, color: fg }}` | window chrome: tab ×, keep |
| src/components/layout/TabBar.tsx:475 | button | `"group/add"` | window chrome: +, keep |
| src/components/layout/TabBar.tsx:497 | button | `"group/settings" + {SETTINGS_STYLE}` | icon button in the title row (gear) |
| src/components/layout/titleRow/CaptionButtons.tsx:30 | CaptionButton | `component` | caption |
| src/components/layout/titleRow/CaptionButtons.tsx:34 | CaptionButton | `component` | caption |
| src/components/layout/titleRow/CaptionButtons.tsx:44 | CaptionButton | `component` | caption |
| src/components/layout/titleRow/CaptionButtons.tsx:48 | CaptionButton | `component` | caption |
| src/components/layout/titleRow/CaptionButtons.tsx:76 | button | `{closesWindow ? DANGER_CLASS : BUTTON_CLASS} + {BUTTON_STYLE}` | window chrome: caption button, keep |
| src/components/layout/titleRow/TitleRow.tsx:101 | CaptionButtons | `component` | (composite of the caption buttons) |

### Agent tree

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/agent/AgentList.tsx:350 | input | `{{ flex: 1, minWidth: '3ch', maxWidth: '180px', font: 'inherit', color: 'var(--text)', background: 'var(--bg)', border: '1px solid var(--accent)', ...` | field (inline rename) |

### Preset editor and agent presets

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/preset/AddItemsPopover.tsx:307 | button | `inline style` | list row (search result) |
| src/components/preset/AddItemsPopover.tsx:340 | button | `"shrink-0 rounded px-1 hover:bg-[var(--row-hover-bg)]" + {{ border: '1px solid var(--border)' }}` | ordinary button (small) |
| src/components/preset/AgentTargetEditor.tsx:355 | button | `{'ml-auto ${HEAD_BUTTON}'}` | toolbar button (icon + text) |
| src/components/preset/AgentTargetEditor.tsx:389 | WorkspaceField | `component` | (composite: folder field) |
| src/components/preset/AgentTargetEditor.tsx:410 | SectionButtons | `component` | (composite: section buttons) |
| src/components/preset/AgentTargetEditor.tsx:463 | button | `"flex items-center gap-0.5 rounded px-0.5 hover:bg-[var(--row-hover-bg)]"` | disclosure header |
| src/components/preset/DetailFlyout.tsx:225 | button | `"absolute rounded px-0.5 hover:bg-[var(--row-hover-bg)]" + {{ top: 6, right: 6 }}` | icon button |
| src/components/preset/EditorRow.tsx:187 | button | `"ml-auto shrink-0 rounded px-0.5 opacity-60 hover:bg-[var(--row-hover-bg)] hover:opacity-100"` | icon button (row remove) |
| src/components/preset/EditorRows.tsx:136 | RelinkButton | `component` | (use of RelinkButton) |
| src/components/preset/EditorSection.tsx:39 | button | `{HEADER_BUTTON}` | icon button |
| src/components/preset/EditorSection.tsx:44 | button | `{HEADER_BUTTON}` | icon button |
| src/components/preset/EditorSection.tsx:64 | SectionButtons | `component` | (use of SectionButtons) |
| src/components/preset/FolderSection.tsx:190 | input text | `"min-w-0 flex-1 rounded px-1" + {{ border: '1px solid var(--border)', background: 'transparent' }}` | field |
| src/components/preset/FolderSection.tsx:202 | button | `{BUTTON} + {{ border: '1px solid var(--border)' }}` | ordinary button |
| src/components/preset/FolderSection.tsx:205 | button submit | `{BUTTON} + {{ border: '1px solid var(--border)' }}` | main button (submit) |
| src/components/preset/NewAgentPresetPicker.tsx:141 | button | `{BUTTON}` | select (opens a searchable popup) |
| src/components/preset/NewAgentPresetPicker.tsx:193 | button | `"w-full rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"` | list row |
| src/components/preset/PresetEditor.tsx:374 | button | `{HEAD_BUTTON}` | icon button, toggle (lock) |
| src/components/preset/PresetEditor.tsx:398 | button | `{'flex items-center gap-0.5 ${HEAD_BUTTON}'}` | toolbar button (icon + text) |
| src/components/preset/PresetEditor.tsx:409 | button | `{HEAD_BUTTON}` | icon button (undo) |
| src/components/preset/PresetEditor.tsx:419 | button | `{HEAD_BUTTON}` | icon button (redo) |
| src/components/preset/PresetEditor.tsx:430 | button | `{HEAD_BUTTON} + {{ border: '1px solid var(--border)' }}` | ordinary button (Revert) |
| src/components/preset/PresetEditor.tsx:440 | button | `{HEAD_BUTTON} + {dirty ? { color: 'var(--accent)', border: '1px solid var(--accent)' } : { border: '1px solid var(--border)' }}` | main button (Save) |
| src/components/preset/PresetEditor.tsx:472 | button | `"shrink-0 rounded px-0.5 hover:bg-[var(--row-hover-bg)]"` | icon button (dismiss) |
| src/components/preset/ProblemList.tsx:83 | button | `"w-full truncate rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"` | list row / text link |
| src/components/preset/ProblemList.tsx:101 | button | `"rounded px-1 text-muted hover:bg-[var(--row-hover-bg)]"` | text link ("more") |
| src/components/preset/QuitHeldQuestion.tsx:186 | button | `{{ background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 4, padding: '1px 8px', fontSize: 12 }}` | ordinary button |
| src/components/preset/SearchList.tsx:98 | input search | `"rounded px-1" + {{ background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)' }}` | field (search) |
| src/components/preset/TagChip.tsx:76 | button | `{'${CHIP_CLASS} hover:bg-[var(--row-hover-bg)]${ // A common row shows its chip only on hover or focus — the mark is for rows kept to one backend (...` | chip that opens a menu (new part) |
| src/components/preset/WorkspaceField.tsx:151 | input text | `"min-w-0 flex-1 rounded px-1" + {{ background: 'var(--bg)', border: '1px solid var(--border)', color: 'var(--text)' }}` | field |
| src/components/preset/WorkspaceField.tsx:176 | button | `{BUTTON} + {{ border: '1px solid var(--border)' }}` | ordinary button (Apply) |
| src/components/preset/WorkspaceField.tsx:187 | button | `{BUTTON} + {{ border: '1px solid var(--border)' }}` | ordinary button (Browse) |

### Library

| Where | Element | Style | Target part |
|---|---|---|---|
| src/slots/library/LibrarySlot.tsx:145 | button | `{BUTTON_CLASS}` | icon button (back) |
| src/slots/library/LibrarySlot.tsx:155 | button | `{BUTTON_CLASS}` | icon button (forward) |
| src/slots/library/LibrarySlot.tsx:166 | button | `{BUTTON_CLASS}` | breadcrumb text button |
| src/slots/library/LibrarySlot.tsx:179 | button | `{BUTTON_CLASS}` | breadcrumb text button |
| src/slots/library/detail/FileBody.tsx:33 | button | `{BUTTON_CLASS}` | text link |
| src/slots/library/detail/LibraryDetailPane.tsx:66 | SeveralSelected | `component` | (component, no control) |
| src/slots/library/detail/LibraryDetailPane.tsx:249 | button | `"flex shrink-0 items-center gap-1 rounded px-1 hover:bg-[var(--row-hover-bg)]"` | toolbar button (icon + text) |
| src/slots/library/detail/LibraryDetailPane.tsx:321 | button | `"flex items-center rounded px-1 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]"` | toolbar button, toggle |
| src/slots/library/detail/LibraryDetailPane.tsx:376 | button | `"max-w-full truncate rounded px-1 text-left hover:bg-[var(--row-hover-bg)] hover:underline"` | text link |
| src/slots/library/list/LibraryListPane.tsx:664 | button | `"shrink-0 rounded px-1 hover:bg-[var(--row-hover-bg)]" + {view.filter.length > 0 ? { color: 'var(--accent)' } : undefined}` | toolbar button that opens a menu |
| src/slots/library/list/LibraryListPane.tsx:674 | input text | `"min-w-0 flex-1 bg-transparent px-1 outline-none"` | field (search) |
| src/slots/library/list/LibraryListPane.tsx:687 | button | `"shrink-0 px-1"` | icon button (clear) |
| src/slots/library/list/LibraryListPane.tsx:707 | button | `"shrink-0 px-1"` | icon button (dismiss) |
| src/slots/library/list/ListTable.tsx:148 | button | `"w-full truncate rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"` | table sort header |
| src/slots/library/list/ListTable.tsx:199 | NameField | `component` | (use of NameField) |
| src/slots/library/list/ListTable.tsx:248 | button | `"max-w-full truncate rounded px-1 text-left hover:underline"` | text link (location) |
| src/slots/library/list/ListTable.tsx:324 | input | `"min-w-0 flex-1 rounded px-1"` | field (inline rename) |
| src/slots/library/tree/LibraryTreePane.tsx:241 | button | `"flex min-w-0 flex-1 items-center gap-0.5 rounded px-0.5 text-left hover:bg-[var(--row-hover-bg)]"` | disclosure header |
| src/slots/library/tree/LibraryTreePane.tsx:252 | IconButton | `component` | (use of IconButton) |
| src/slots/library/tree/LibraryTreePane.tsx:255 | IconButton | `component` | (use of IconButton) |
| src/slots/library/tree/LibraryTreePane.tsx:258 | IconButton | `component` | (use of IconButton; opens a menu) |
| src/slots/library/tree/LibraryTreePane.tsx:286 | IconButton | `component` | (use of IconButton) |
| src/slots/library/tree/LibraryTreePane.tsx:299 | button | `"rounded px-1 hover:bg-[var(--row-hover-bg)]" + {{ border: '1px solid var(--border)' }}` | ordinary button (Add folder) |
| src/slots/library/tree/LibraryTreePane.tsx:349 | button | `{ICON_BUTTON}` | icon button |
| src/slots/library/tree/MountNamePrompt.tsx:84 | input | `{{ ...BUTTON, width: '100%', boxSizing: 'border-box', margin: '0 0 8px' }}` | field |
| src/slots/library/tree/MountNamePrompt.tsx:102 | button | `{BUTTON}` | ordinary button |
| src/slots/library/tree/MountNamePrompt.tsx:105 | button submit | `{{ ...BUTTON, background: 'var(--accent)', color: 'var(--bg)', opacity: canSubmit ? 1 : 0.45 }}` | main button (submit) |
| src/slots/library/tree/UnsavedDrafts.tsx:140 | button | `"flex shrink-0 items-center gap-0.5 rounded px-0.5 hover:bg-[var(--row-hover-bg)]" + {{ color: unwritten ? 'var(--cue-warning)' : 'var(--cue-unsave...` | toolbar button that opens a popup |
| src/slots/library/tree/UnsavedDrafts.tsx:183 | button | `{'${BUTTON} truncate text-left'}` | list row |
| src/slots/library/tree/UnsavedDrafts.tsx:202 | button | `{BUTTON} + {{ border: '1px solid var(--border)' }}` | danger button (Discard all) |
| src/slots/library/tree/UnsavedDrafts.tsx:205 | button | `{BUTTON} + {{ border: '1px solid var(--accent)', color: 'var(--accent)' }}` | main button (Save all) |

### Reference graph

| Where | Element | Style | Target part |
|---|---|---|---|
| src/slots/reference-graph/ReferenceGraphSlot.tsx:646 | input search | `"rg-search"` | field (search) |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:655 | button | `"rg-chip" + {{ '--rg-kind': kindColour(kind) } as CSSProperties}` | chip, toggle |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:669 | button | `"rg-chip"` | chip, toggle |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:678 | button | `"rg-button rg-push"` | ordinary button (Refresh) |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:681 | button | `"rg-button"` | ordinary button (Fit) |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:695 | button | `"rg-button"` | icon button |
| src/slots/reference-graph/ReferenceGraphSlot.tsx:753 | button | `"rg-button rg-focus-chip"` | chip (focus filter, clears) |

### Chat, terminal, usage slots

| Where | Element | Style | Target part |
|---|---|---|---|
| src/components/slot/AgentMonitoringPicker.tsx:127 | input | `{{ margin: '8px', padding: '6px 8px', background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: '4px', fontFa...` | field (search) |
| src/components/slot/QueuedInputList.tsx:50 | button | `"rounded px-1 text-[12px] text-muted hover:text-foreground focus-visible:outline focus-visible:outline-1 focus-visible:outline-accent"` | text link |
| src/components/slot/QueuedInputList.tsx:89 | button | `"flex-none rounded p-0.5 text-muted hover:text-foreground disabled:opacity-40 disabled:hover:text-muted focus-visible:outline focus-visible:outline...` | icon button |
| src/components/slot/RichSlot.tsx:451 | QueuedInputList | `component` | (use of QueuedInputList) |
| src/components/slot/RichSlot.tsx:460 | textarea | `inline style` | field: chat composer, own look, tokens only |
| src/components/slot/RuntimePanels.tsx:147 | button | `"pointer-events-auto rounded border border-border bg-surface px-3 py-1 text-[12px] text-foreground hover:border-accent disabled:opacity-50"` | main button (Start) |
| src/components/slot/StructuredTextView.tsx:241 | button | `"flex w-full items-center gap-2 cursor-pointer select-none py-2 px-2.5 text-left text-muted"` | disclosure header (chat card) |
| src/components/slot/StructuredTextView.tsx:373 | button | `"flex w-full items-center gap-2 cursor-pointer select-none py-2 px-2.5 text-left text-muted"` | disclosure header (chat card) |
| src/components/slot/UsageSlot.tsx:350 | button | `inline style` | whole-slot button, own look |
| src/components/slot/UsageSlot.tsx:389 | RefreshButton | `component` | (use of RefreshButton) |
| src/components/slot/UsageSlot.tsx:428 | RefreshIconButton | `component` | (use of RefreshIconButton) |
| src/components/slot/UsageSlot.tsx:471 | button | `{{ display: 'inline-flex', marginRight, padding: '2px', border: '1px solid var(--border)', borderRadius: '3px', background: 'transparent', color: '...` | icon button (refresh) |
| src/components/slot/UsageSlot.tsx:1030 | input checkbox | `{{ margin: 0, cursor: 'pointer' }}` | checkbox |
| src/components/slot/UsageSlot.tsx:1102 | RefreshIconButton | `component` | (use of RefreshIconButton) |
| src/components/slot/UsageSlot.tsx:1118 | button | `{{ padding: 0, border: 0, background: 'transparent', color: 'var(--accent)', font: 'inherit', cursor: 'pointer', textDecoration: 'underline', }}` | text link |
| src/components/slot/chat/CopyButton.tsx:31 | button | `"absolute top-1.5 right-1.5 opacity-0 group-hover:opacity-100 transition-opacity rounded p-1 text-muted hover:text-foreground hover:bg-surface"` | icon button (overlay) |
| src/components/slot/chat/Markdown.tsx:49 | CopyButton | `component` | (use of chat CopyButton) |
| src/components/slot/chat/ThoughtRow.tsx:26 | button | `{cn( 'flex items-center gap-1 text-[13px] text-muted select-none', interactive ? 'cursor-pointer' : 'cursor-default', )}` | disclosure header (chat) |
| src/components/slot/chat/ToolGroupRow.tsx:72 | button | `{cn( 'flex w-full items-center gap-2.5 select-none text-left', slotId === undefined ? 'cursor-default' : 'cursor-pointer', )}` | disclosure header (chat) |
| src/components/slot/scrollFollow/JumpToBottom.tsx:36 | button | `"absolute bottom-7 left-1/2 z-10 -translate-x-1/2 rounded-full border border-border bg-surface p-1 text-muted shadow-sm hover:text-foreground"` | icon button (round, floating) |

### Existing helpers and who uses them

| Helper | Defined | Used by |
|---|---|---|
| `Btn` (guarded, fixed width, `aria-disabled`) | src/slots/settings/pcLink/peerUi.tsx:377 | PcConnectionTab, AddPcDialog, EditPcDialog, ApprovalPopup, LeavePrompt, peerUi: 26 uses |
| `ConfirmBtn` (press twice) | src/slots/settings/pcLink/peerUi.tsx:439 | 1 use: "Start fresh" of the adopt question |
| `CopyButton` (peer) | src/slots/settings/pcLink/peerUi.tsx:487 | this PC's ID. A different `CopyButton` exists in `src/components/slot/chat/CopyButton.tsx` |
| `PlainButton` | src/slots/settings/pcLink/dialogParts.tsx:13 | AddPcDialog 3, EditPcDialog 1, LeavePrompt 1 |
| `DialogField` | src/slots/settings/pcLink/dialogParts.tsx:58 | AddPcDialog 3, EditPcDialog 2 |
| `DialogButton` | src/components/ui/ConfirmDialog.tsx:244 | ConfirmDialog only |
| `Toggle` (the only switch, 28 x 16) | src/slots/settings/pcLink/PcConnectionTab.tsx:576 | 1 use |
| `WaitButton` | src/components/ui/daemonWait.tsx:256 | **none in production**, only its tests; `WaitLabel` is what screens use |
| `input`, `section`, `heading`, `muted`, `row` style objects | src/slots/settings/pcLink/peerUi.tsx:354 | PC link files, LeavePrompt |
| `BUTTON` / `HEAD_BUTTON` / `HEADER_BUTTON` / `BUTTON_CLASS` / `ICON_BUTTON` constants | one per file, 13 files | RestoreModal, AgentTargetEditor, EditorSection, FolderSection, NewAgentPresetPicker, PresetEditor, WorkspaceField, LibrarySlot, FileBody, LibraryTreePane, MountNamePrompt, UnsavedDrafts, AgentsTab (+ AgentsTab `BUTTON_OFF`) |
| `CHIP_CLASS` / `CHIP_STYLE`, `.rg-chip`, `.rg-button` | `src/components/preset/TagChip.tsx:26`, `src/slots/reference-graph/referenceGraph.css:44` | TagChip, ReferenceGraphSlot |

Two behaviours the shared button must keep: `aria-disabled` instead of `disabled` in dialogs and settings (a focused button that becomes `disabled` drops the focus out of the dialog), and no `not-allowed` pointer (R16). RestoreModal and MountNamePrompt still use `disabled`.

Parts the mock needs that no rule names yet: chip (TagChip, graph kinds), disclosure header (preset sections, chat cards), toolbar button with icon and text (Graph, Filter), list row in a popup, table sort header.

## 3. Dialogs and popups

### Modal users

| Dialog | Where | Title / body / button row | Holds |
|---|---|---|---|
| ConfirmDialog | src/components/ui/ConfirmDialog.tsx:166 | all three are its own (h2 13 px, right-aligned row, Cancel first, confirm last, no filled button) | `hold` prop, `useGeometry`, `useHold`, `useFollowsModal` (src/components/ui/ConfirmDialog.tsx:111), click-time check src/components/ui/ConfirmDialog.tsx:130 |
| RestoreModal | src/components/layout/RestoreModal.tsx:90 | all three its own (Tailwind, title 16 px); [Restore] first, [Start new] second, the mock has them the other way round | `guard` |
| ApprovalPopup | src/slots/settings/pcLink/ApprovalPopup.tsx:164 | title and ✕ its own; body and buttons = `RequestCard` (src/slots/settings/pcLink/peerUi.tsx:733), left-aligned, fixed width 11em | `guard`; no move hold |
| AddPcDialog | src/slots/settings/pcLink/AddPcDialog.tsx:454 | all its own | `useHold` + `MoveClockContext` + `guarded` on [Add], [Try again], swapped [Cancel] |
| EditPcDialog | src/slots/settings/pcLink/EditPcDialog.tsx:143 | all its own; no hold on [Save] | none |
| LeavePrompt | src/slots/settings/LeavePrompt.tsx:203 | all its own; order [Save] [Discard] [Cancel], the reverse of every other dialog | `useGeometry`, `useHold`, `useFollowsModal` |
| QuitHeldQuestion, saving state | src/components/preset/QuitHeldQuestion.tsx:179 | all its own, one button | none |
| MountNamePrompt | src/slots/library/tree/MountNamePrompt.tsx:59 | all its own; the only dialog with a filled main button today | none |
| AgentMonitoringPicker | src/components/slot/AgentMonitoringPicker.tsx:94 | label, search field, list; no button row; closes on an outside press (`lightDismiss`) | none |

### ConfirmDialog users

| Use | Where | hold / danger / hide id |
|---|---|---|
| Remove a PC | src/slots/settings/pcLink/PcConnectionTab.tsx:926 | hold, danger |
| New ID key | src/slots/settings/pcLink/PcConnectionTab.tsx:1495 | hold, danger |
| Close a draft (Save / Don't save / Cancel) | src/components/preset/DraftQuestionHost.tsx:23 | - |
| Quit with unsaved drafts | src/components/preset/QuitHeldQuestion.tsx:200 | - |
| Detach the default preset | src/components/preset/useAgentPresetEdits.tsx:326 | danger, `detach-default` |
| Library tree: remove a folder; second question | src/slots/library/tree/LibraryTreePane.tsx:134, src/slots/library/tree/LibraryTreePane.tsx:158 | `mount-remove` on the first; **no danger flag**, the mock has it red |
| Discard all drafts | src/slots/library/tree/UnsavedDrafts.tsx:106 | danger |

### Non-modal popups

| Popup | Where | Frame drawn by |
|---|---|---|
| Add-items popover | src/components/preset/AddItemsPopover.tsx:246 | itself, on `FloatingLayer` (placement only) |
| Detail card | src/components/preset/DetailFlyout.tsx:195 | itself, on `FloatingLayer` (placement only) |
| Editor row tooltip | src/components/preset/EditorRow.tsx:213 | itself, on `FloatingLayer` (placement only) |
| Default preset picker | src/components/preset/NewAgentPresetPicker.tsx:203 | itself, on `FloatingLayer` (placement only) |
| Unsaved drafts list | src/slots/library/tree/UnsavedDrafts.tsx:156 | itself, on `FloatingLayer` (placement only) |
| Graph popup | src/slots/reference-graph/Popup.tsx:18 | itself, on `FloatingLayer` (placement only) |
| Context menu | src/components/ui/ContextMenu.tsx:306 | itself, on `FloatingLayer` (placement only) |
| Context menu uses | AgentList:992, SlotContextMenu, TagChip, DetailFlyout, LibraryListPane, LibraryTreePane, ReferenceGraphSlot | shared `MENU_STYLE` (src/components/ui/ContextMenu.tsx:103); items take only id, label, disabled, key label, children: **no separator and no red item**, both needed by the mock and the ⋮ menu |
| Usage popup | src/components/slot/UsageSlot.tsx:963 | itself; not on FloatingLayer (R18 says so) |
| Launch notice | src/components/launch/LaunchNoticePopup.tsx:187 | itself, bottom-right column |
| Launch-blocked window | src/pages/LaunchBlockedPage.tsx | a window of its own, not a popup in the page |
| Native | tray Quit question and daemon approval dialog | the OS |

The same popup frame (secondary background, 1px border, radius 4, shadow `0 2px 8px rgba(0,0,0,0.3)`) is written out in 6 files.

### Every hold today (T-302)

1. **Modal guard** (`guard`: approval popup, restore question). Armed on mount (src/components/ui/Modal.tsx:138) and **again** on window focus, page visible (src/components/ui/Modal.tsx:150) and when the modal is on top again (src/components/ui/Modal.tsx:130). R24 keeps only the first. `onAttention` also places the focus, so its two users need that kept for the first show.
2. **Move hold** (`src/components/ui/moveHold.ts`): `useGeometry` listens to scroll, resize, focus, visibility and a ResizeObserver on every `data-peers-geom` box; `useHold` turns any change into a 1 s hold; `MoveClock` refuses the press itself. Users: ConfirmDialog (`hold`), PcConnectionTab (src/slots/settings/pcLink/PcConnectionTab.tsx:211), AddPcDialog, LeavePrompt, and through `MoveClockContext` `Btn`, `PlainButton`, `Toggle`. All of it goes under R24, with `useSlotPlace`.
3. **Follows hold**: `useFollowsModal` (src/components/ui/moveHold.ts:43) in ConfirmDialog and LeavePrompt. R24 keeps it for "a dialog that comes right after another one", but once: today it also holds again when the dialog is on top again. It uses `useHold`'s timer, so it needs a small timer of its own once `useHold` goes. Only these two use it; Add/Edit and the approval popup do not.
4. **Two-step button**: `ConfirmBtn` ignores a second press within 1 s of the first (src/slots/settings/pcLink/peerUi.tsx:470). Its own rule (double click), not a move hold.
5. **Native approval dialog**: allow and the third button are off for 1 s after it appears, once. Already as R24 wants.
6. `MODAL_GUARD_MS` is imported by `WindowLayout.test`, `draftSurfaces.test`, `LibraryTreePane.test`, `UnsavedDrafts.test`, `RestoreModal.test`: keep the export.

## 4. Settings

### Tabs

- Slot: `src/slots/settings/SettingsSlot.tsx` (tab list 180 px left, panel right; the selected tab has only `--bg-secondary`). Registry: `src/slots/settings/settingsTabs.ts`, sorted by `order`. Registrations: `pcLink/register.ts` (10), `agents/register.ts` (15), `registrations.ts:10-11` (shortcuts 20, context_menu 30: no panel, "coming soon").
- The shell knows only two ids: src-tauri/src/layout/types.rs:85 (`pc_connection`, `agents`). A new tab needs that enum, its binding `src-tauri/bindings/SettingsTabId.ts`, the command summaries in `src-tauri/src/layout/commands.rs` and `prompts/engram-help.md:299`.
- **R38 language choice has no home yet**: neither the rule nor the mock says which tab. Agents tab = no shell change; a "General" tab = the shell change above.

### Values and how each is saved today

| Value | Where | Saved | Command |
|---|---|---|---|
| Switch "Connect with other PCs" | src/slots/settings/pcLink/PcConnectionTab.tsx:635 | at once, sends `{ enabled }` only | `peers.setNetwork` → `peer.setNetwork` |
| This PC's name | src/slots/settings/pcLink/PcConnectionTab.tsx:683 | Enter or blur | `peers.setNetwork { lan_name }` |
| Four methods, relay URL, port, lookup URL | src/slots/settings/pcLink/PcConnectionTab.tsx:1382 | **[Save] / [Discard]**, one patch (`useMethodsCard`, src/slots/settings/pcLink/PcConnectionTab.tsx:401) | `peers.setNetwork` |
| New ID key | src/slots/settings/pcLink/PcConnectionTab.tsx:1456 | confirm | `peers.regenerateKey` |
| Add PC / edit / remove / ignore | dialogs, rows | dialog buttons / confirm / at once | `peers.add`, `peers.rename`, `peers.setAddress`, `peers.remove`, `peers.ignore`, `peers.redial` |
| Default preset for new agents | `src/components/preset/NewAgentPresetPicker.tsx` | at once on pick | `agent.newAgentPreset` / `agent.setNewAgentPreset` (daemon) |
| Hidden confirmations | `src/slots/settings/agents/AgentsTab.tsx` | button, at once | `settingsClient.reset('confirm.hidden')` = `settings.reset` (shell) |
| UI language | no screen | - | `settings.set ui.language` (src-tauri/src/settings/registry.rs:85); applied live by `src/i18n/languageSetting.ts`. `settingsClient` can already write it, so R38 is a row and strings only |

What R33 removes: the card drafts in `useMethodsCard` (about 190 lines), [Save], [Discard], and the "ask" and "conflict" steps of `LeavePrompt`. What it does **not** remove: `leaveCheck` also waits for sends still open (a name sent by the blur onto the tab ×), so the leave seam stays with only its waiting and stopped steps. Callers: `src/commands/registry.ts:222`, `slotCommands.ts`, `tabCommands.ts`, `WindowLayout.tsx:306` and `:337`, `draftClose.ts:164`.

Each method change restarts the link once. With [Save] gone, turning on two methods is two restarts instead of one (the subtitle "Changes reconnect this PC." is the only hint).

### PC page order

Set by the JSX order in src/slots/settings/pcLink/PcConnectionTab.tsx:240 - 316: switch, This PC (with system questions inside), agent requests to confirm, PCs that tried to connect, Other PCs, Nearby, app connection (coming soon), Connection methods. R31: switch, PCs asking to connect, this PC, other PCs, nearby, methods.
- R31 and the mock do not mention two sections that exist: **"Requests to confirm" (agents' requests, `pc-requests`)** and **"app connection, coming soon" (`pc-app-connection`)**, nor the system questions in This PC. Someone has to say where the first goes; it cannot be dropped, since a closed popup leaves the request there.
- "A listed PC that does not connect says in its row that the relay server is needed" (R31): no field says "on another network". The row can only combine `online: offline` with `relay_on: false`.

### Daemon side

| Thing | Where |
|---|---|
| Settings struct, all off by default | crates/engram-dashboard-daemon/src/link/peer/trusted.rs:87 (`enabled`, `lan`, `relay_on` + `relay`, `direct` + `port`, `lookup_on` + `address_lookup`, `lan_name`) |
| The link runs only with the switch **and** a method | crates/engram-dashboard-daemon/src/link/peer/trusted.rs:122 |
| Patch and merge | crates/engram-dashboard-daemon/src/link/peer/trusted.rs:298, crates/engram-dashboard-daemon/src/link/peer/trusted.rs:332 |
| "names only enabled: true" / "turns the switch on" | crates/engram-dashboard-daemon/src/link/peer/trusted.rs:318, crates/engram-dashboard-daemon/src/link/peer/trusted.rs:327 |
| Applied | crates/engram-dashboard-daemon/src/link/peer/store.rs:479, as asked: crates/engram-dashboard-daemon/src/link/peer/store.rs:489 |
| Command, arguments to patch | crates/engram-dashboard-daemon/src/link/peer/commands.rs:236, crates/engram-dashboard-daemon/src/link/peer/commands.rs:1148 |
| Agent request kind and question | crates/engram-dashboard-daemon/src/link/peer/approvals.rs:132, crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:611 |
| Wire to the app | crates/engram-dashboard-protocol/src/peer.rs:49 |

On turning the switch on the daemon writes `enabled` and starts the endpoint if a method is on; with none on, nothing runs and nothing says so. `lan` on = mDNS announce and discovery. `relay_on` on = the relay in `relay`. Both only take effect while `enabled`.

**"Switch on turns Same network on too": three places it can go**

| Option | Effect | Cost |
|---|---|---|
| a. Screen sends `{ enabled: true, lan: true }` (src/slots/settings/pcLink/PcConnectionTab.tsx:651) | person only | one line and its tests; an agent's `--enabled true` still turns on nothing |
| b. `patch_of` adds `lan` when the patch turns the switch on and names no `lan` | person and agent | the patch is no longer "enable only", so an agent gets the general "change the network settings" question and kind `setNetwork` instead of `enable`; tests `an_agents_turn_on_is_an_enable_request` (crates/engram-dashboard-daemon/src/link/peer/commands/tests.rs:1440) and the enable questions break |
| c. `applied_to` treats turning on as `lan: true` unless named | person and agent, question kind kept | `methods_starting` (crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:352) must be given the settings **after** the change, today it gets the ones before (crates/engram-dashboard-daemon/src/link/peer/approvals.rs:1159); `check_as_asked` uses `applied_to` too, so it follows |

c fits the rule best (one behaviour for both callers). In every option decide: does turning the switch off and on again turn Same network back on after the person had turned it off? "Only when no method is on" avoids that. The name and ID are then announced on the network by one press, which the switch line should say.

Tests on defaults that stay true: `a_new_list_has_the_switch_and_every_method_off` (crates/engram-dashboard-daemon/src/link/peer/store/tests.rs:1133). Help text to change: `prompts/engram-help.md:519-529` ("Nothing runs until ... at least one method are on").

## 5. Approval popup

Path of the text: `approvals/text.rs` builds title, heading, body and three labels in both languages → `Question` → row in `PeerState.requests` as `title`, `heading`, `lines` (the body split at line breaks) → `peerStore` → `ApprovalPopup` + `RequestCard`. The OS dialog takes the same `QuestionText`.

- Frontend: `src/slots/settings/pcLink/ApprovalPopup.tsx` (204 lines), card and buttons in `src/slots/settings/pcLink/peerUi.tsx` (src/slots/settings/pcLink/peerUi.tsx:733, src/slots/settings/pcLink/peerUi.tsx:809). The settings page shows the same card.
- Text: crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:473 (agent requests), crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:755, crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:828. The final body is put together at crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:710.
- Wire type: crates/engram-dashboard-protocol/src/peer.rs:145. It has **no structured change** (from, to, PC ID): only finished lines. R29's own block for the change, and 「자세히」 for the IDs, cannot be cut out of `lines` reliably. New additive fields are needed (for example change rows `{label, from, to}`, `consequence`, `details`, `show_id`), with the lines kept for the OS dialog and older shells. A protocol comment lists such additive fields as not needing a version bump (`crates/engram-dashboard-protocol/src/lib.rs:110`).
- The button labels in the app come from `en.ts` / `ko.ts` (`peers.approve` ...), those in the OS dialog from `text.rs`: two places to keep the same.
- `heading` is "Allow agent “X” to …?"; R29 wants "X wants to …". Changes `allow_heading` (crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:168) and every caller.

### The third button

It is **three different things** behind one name (`deny_and_stop`):

| Question | Third button | Does | R29 |
|---|---|---|---|
| Agent request | Deny and do not ask again | `peer.deny --stop_asking true`: refuses all of that agent until restart | goes |
| Trusted list changed outside | Not this run | also `stop_asking: true`, holds the question until restart | the mock shows two buttons only; the rule does not say |
| Adopt identity | Start fresh | `peer.approve --start_fresh true`, a real third choice | not in the mock; **must stay**, there is no other way to give this answer in the popup |

So the native dialog and `Answer` / `ApprovalAnswer` cannot simply lose the third choice; it becomes optional.

| Layer | Places |
|---|---|
| UI | src/slots/settings/pcLink/peerUi.tsx:878, src/slots/settings/pcLink/peerUi.tsx:864 (trusted list), `AnswerTag` 'third', label `peers.denyAndStop` in `src/i18n/en.ts:730` and `ko.ts` |
| Page command | `peers.deny` argument `stopAsking`: src/commands/peerCommands.ts:111 |
| Daemon command | crates/engram-dashboard-daemon/src/link/peer/commands.rs:327, crates/engram-dashboard-daemon/src/link/peer/commands.rs:598 |
| Daemon logic | `Decision::DenyAndStop` crates/engram-dashboard-daemon/src/link/peer/approvals.rs:313, mapping crates/engram-dashboard-daemon/src/link/peer/approvals.rs:763, the `stopped` set crates/engram-dashboard-daemon/src/link/peer/approvals.rs:794 and the refusal it causes |
| Daemon text | the "lasts until the daemon restarts" paragraph crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:705, labels crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:718, crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:816, crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs:860 |
| Ask seam | crates/engram-dashboard-daemon/src/ask_user.rs:106, crates/engram-dashboard-daemon/src/ask_user.rs:133 |
| Native dialog | crates/engram-dashboard-platform/src/approval.rs:50, `buttons() -> [TASKDIALOG_BUTTON; 3]` crates/engram-dashboard-platform/src/approval.rs:205 (fixed array of three), `answer_of` crates/engram-dashboard-platform/src/approval.rs:172 |
| Protocol | nothing: the wire has no third-answer field, the page decides by `kind` |
| Help | `prompts/engram-help.md:532` ("Deny & don't ask again" refuses your requests until the daemon restarts) |
| Tests | `approvals/tests.rs`: `deny_and_stop_refuses_that_agent_for_the_run` and 9 more lines; `commands/tests.rs:281`; `ask_user/tests.rs` (2); `platform/src/approval.rs` (4); `ApprovalPopup.test.tsx` (4 places); `PcConnectionTab.test.tsx` (2); `peerCommands.test.ts` (1) |

Open point: R29 removes the button. Whether `peer.deny --stop_asking` stays as a command with no button is not said. Keeping it costs nothing and the trusted-list question still uses it.

Also: the mock has no ✕ on the approval popup; today ✕ and Esc deny. Esc can stay. The mock draws its two buttons in #3d4654 (class `q`), but the last CSS rule overrides them to the ordinary grey, as R34 says.

## 6. Agent tree and create = start

### Files

`src/components/agent/AgentList.tsx` (1026 lines, tree on react-arborist, row menu, inline rename), `mergeTreeNodes.ts` (agents + profiles → forest, one level of nesting), `statusGlyph.ts`, `rosterMarks.ts`, `failureKinds.ts`, `selectOpenTarget.ts`, `useRosterSummary.ts`, `agentGlyph.css`. Selected row: its own mix (src/components/agent/AgentList.tsx:250), not `--row-selected-bg` like the library lists; no hover fill.

### Other PCs' agents today

**They do not reach the page.** The daemon holds a copy per trusted PC (`crates/engram-dashboard-daemon/src/link/peer/directory.rs`), and the wire type has room (crates/engram-dashboard-protocol/src/peer.rs:107: name, id, `live|sleeping`), but every path to the app leaves the rows out: the push builds the state with `agents: Some(false)` (crates/engram-dashboard-daemon/src/link/peer/commands.rs:1399) and the page's own read sends `agents: false` (src/store/peerStore.ts:60). Both comments give the reason: rows of every PC could exceed the shell's message size and stop the approvals too.

### What R40 / PRD R15 / T-232 need that does not exist

| Need | State |
|---|---|
| Agent rows pushed to the app | missing. `PeerSubscribe { subscribed }` (crates/engram-dashboard-protocol/src/messages.rs:392) has one flag, and it also routes approval questions; the TRD (U5) wants a second one |
| A row cap or a frame of its own | missing; T-186 is still open |
| PC group nodes in the tree | missing: `AgentTreeNode.kind` is `running` or `reserved`, one nesting level is enforced for drag; remote nodes must refuse drag, rename, start and open |
| State word and dimming per PC | data exists (`online`, `directory`, `last_connected_ms`), and the words exist in PcConnectionTab (`PcState`) |
| Offline PC keeps its last list | only in the daemon's memory; after a daemon restart `directory: unknown` and no rows |
| Per-slot PC filter, saved, settable by command | `SlotContent::AgentList` has no field (src-tauri/src/layout/types.rs:45); needs `pcs`, its binding, `layout.setSlotContent` and the help text |
| `agentTree.select`, name search for remote agents | takes this PC's agents only |
| T-232 folders, manual order, dropping into folders | nothing in the model or the wire; `disableDrop` blocks reorder because the backend sorts by creation time. Not part of R40 |

R40 without the filter needs: the daemon flag, the shell passing it on, the tree. The filter (R15) adds the slot field and the command.

### Create = start (R39, T-299)

- Menu: src/commands/agentCommands.ts:279: "Create agent" with four children `agentlist.createJson`, `createTerminal`, `createCodex`, `createCodexJson`. All go through `createReservedProfile` (src/commands/agentCommands.ts:34): folder picker → `createHarnessProfile` → list refresh. Nothing starts.
- `agentlist.createAgent` (src/commands/agentCommands.ts:215) is the same with an `outputFormat` argument; no menu item uses it.
- One call that does both exists: `agentClient.spawnAgent(cwd, harness, mode)` (wire `SpawnByCwd`, used by the page command `agent.spawn`, src/commands/agentCommands.ts:53). It makes a saved profile and starts it, so nothing is needed in the daemon. The comment in `AgentList.tsx` that such an agent has no profile is out of date against the protocol's own (crates/engram-dashboard-protocol/src/messages.rs:111).
- Gap: the starting cue and the ⛔ mark after a refused start live in `AgentList`'s own state and are set only by its double-click path. A start from the menu command shows the launch-notice popup, but a refusal is only logged; the created agent then sits asleep in the tree with no reason unless the daemon recorded a last failure. The refusal carries `createdAgentId`, which is enough to mark the row, but someone has to pass it to the tree.
- LLM side: `agent.new` (registers) and `agent.spawn --cwd` (creates and starts) stay. The in-page `agentlist.create*` change meaning for an LLM that calls them through `__engramCmd` (they open a folder dialog, so they are of little use to it).
- Double-click on a sleeping agent stays the way to start it. ADRs to amend: 0018, 0067 decision 3.

## 7. Command surface touched

| Command | Side | Change |
|---|---|---|
| `peers.setNetwork` (page, human only) → `peer.setNetwork` | page, daemon | sent per control; `--enabled true` also turns `lan` on |
| `peers.deny { stopAsking }` → `peer.deny --stop_asking` | page, daemon | loses its button for agent requests; still used by the trusted-list question |
| `peers.approve { startFresh }` → `peer.approve --start_fresh` | page, daemon | stays |
| `peer.list` | daemon | gains direct or relay (R36) and the address in use (R37); command table comment in `commands.rs:55-61` tracks its versions |
| `peers.redial` | page | used by [Try again] only; no change |
| `agentlist.createJson / createTerminal / createCodex / createCodexJson / createAgent` | page | start the agent |
| `agent.new`, `agent.spawn` | daemon | unchanged |
| `settings.set ui.language`, `settings.reset confirm.hidden` | shell | unchanged; the language gets a row |
| `settings.open --tab`, `layout.setSlotContent` (settings `tab`) | shell | only if a new tab is added; `layout.setSlotContent` also for the tree's `pcs` |
| `agent.newAgentPreset`, `agent.setNewAgentPreset` | daemon | unchanged |
| commands with `leaves` (`slotCommands.ts`, `tabCommands.ts`) | page | still ask the leave seam, which only waits for open sends once drafts are gone |

`peers.*` have no `help`, so they are not on the bus; `peerCommands.test.ts` checks that every one is human-only. `prompts/engram-help.md` lines to rewrite: 519-529 (switch and methods), 532 (third answer), 299 (tabs, if one is added).

Direct or relay (R36): nothing in the daemon exposes it. The transport has `remote_direct_addrs` (crates/engram-dashboard-transport/src/iroh.rs:475): the IP addresses in use, empty when only the relay carries the link. crates/engram-dashboard-daemon/src/link/peer/runtime.rs:1992 already calls it to store addresses, so both R36 and the "found automatically" address of R37 can come from that value. Its comment warns that right after connecting it can still be relay-only, so the word must be refreshed, not taken once. `PeerStatePc.address` is only the typed one.

## 8. Tests that will break

Counts: `it`/`test` blocks (an `it.each` counts once). "Queries" = what the file mostly finds elements by. Most text checks go through `t(...)`, so changed wording alone breaks few; changed structure, styles, holds and order do.

| File | Tests | Queries | What breaks |
|---|---|---|---|
| src/slots/settings/pcLink/PcConnectionTab.test.tsx | 158 | test id 282, role 116, selector 44; class 1; style 10 | the most: section order, every hold test, the methods card with [Save]/[Discard], `role=checkbox` → `switch`, [Edit]/[Remove] → menu, card border style, answer button widths, third button |
| src/slots/settings/pcLink/AddPcDialog.test.tsx | 57 | test id 191, role 13, text 2; style 1 | holds, address field now always there, held-button style |
| src/slots/settings/pcLink/EditPcDialog.test.tsx | 29 | test id 109, role 11 | address field always there, [Close] → [Cancel]; new route line |
| src/slots/settings/pcLink/ApprovalPopup.test.tsx | 34 | test id 70, role 12, text 5 | rearm on focus, three answers and their order, ✕, text layout |
| src/slots/settings/pcLink/PcDialogs.test.tsx | 11 | test id 38, role 3, selector 1 | little (focus return); opener is now a menu item |
| src/slots/settings/pcLink/peerUi.test.tsx | 27 | test id 22, role 5, selector 2; style 3 | 39 uses of the hold helpers: most of the file; `fixed` width, held cursor |
| src/slots/settings/LeavePrompt.test.tsx | 30 | test id 17, selector 5, role 4 | ask, conflict and hold cases go; waiting and stopped stay |
| src/slots/settings/SettingsSlot.test.tsx | 15 | test id 9, role 7; style 4 | tab inline styles (`flexDirection`, `alignItems`), theme token of the slot |
| src/slots/settings/agents/AgentsTab.test.tsx | 7 | test id 9, role 3 | little: test ids and `aria-disabled` can stay |
| src/components/ui/Modal.test.tsx | 23 | test id 52, role 2, text 1; style 14 | "the guard" block: rearm on focus, visible, on top |
| src/components/ui/ConfirmDialog.test.tsx | 33 | test id 69, role 25, text 3; style 4 | "the move hold" block; "danger colors only the confirm button" (danger is now a fill) |
| src/components/ui/ContextMenu.test.tsx | 36 | selector 44, test id 6; style 3 | only if markup changes; 44 `querySelector` on `data-*` markers |
| src/components/ui/FloatingLayer.test.tsx | 17 | role 4, selector 1; class 2; style 31 | default font size and colour of the box |
| src/components/ui/RootErrorBoundary.test.tsx | 3 | role 8, test id 3 | none expected (roles) |
| src/components/ui/daemonWait.test.tsx | 30 | test id 12, selector 2 | WaitButton cases if it goes |
| src/components/layout/RestoreModal.test.tsx | 34 | role 15, selector 9, test id 6; style 2 | guard on focus / on top; button order in the Tab test |
| src/components/layout/TabBar.test.tsx | 86 | test id 132, selector 24; class 3; style 78 | gear position and padding; × and + styles must stay (many inline style checks) |
| src/components/layout/titleRow/TitleRow.test.tsx | 27 | test id 17, selector 5; class 5; style 13 | minimum width (42 px drag spot), theme.css text checks |
| src/components/layout/NoticeBand.test.tsx | 5 | role 9, selector 1; style 1 | button look if checked by class: none; roles stay |
| src/components/layout/ConnectionNotice.test.tsx | 19 | role 29, text 7; class 2 | band class strings `bg-[var(--band-danger-bg)]` |
| src/components/layout/KeybindingNotices.test.tsx | 9 | role 16, test id 3, text 2; class 2 | band class strings |
| src/components/layout/StateFileNotice.test.tsx | 14 | role 19, text 2; class 2 | band class strings |
| src/components/launch/LaunchNoticePopup.test.tsx | 32 | selector 5, role 1 | none expected if roles and `data-*` stay |
| src/pages/LaunchBlockedPage.test.tsx | 21 | role 16, selector 8; class 3; style 5 | inline colour of root and close button |
| src/components/agent/AgentList.test.tsx | 143 | selector 144, text 60, role 9; class 7; style 15 | selection background, glyph colours, row padding; 144 `querySelector` on `data-*`; new PC groups |
| src/components/agent/AgentListReparent.test.tsx | 15 | - | tree data shape once groups exist |
| src/components/preset/NewAgentPresetPicker.test.tsx | 19 | role 26, test id 1, selector 1; style 1 | none if the button keeps role, `aria-haspopup` |
| src/components/preset/PresetEditor.test.tsx | 48 | role 119, text 16, selector 12; class 1; style 1 | little: 119 role queries; one class check |
| src/components/preset/AddItemsPopover.test.tsx | 38 | role 73, text 7 | little (roles) |
| src/components/preset/DetailFlyout.test.tsx | 26 | role 27, test id 6, text 6; style 6 | little; popup styles |
| src/components/preset/FolderSection.test.tsx | 18 | role 41, text 2 | little: finds buttons by `aria-label` |
| src/components/preset/TagChip.test.tsx | 12 | role 18, selector 2, text 1; style 2 | chip styles |
| src/components/preset/ProblemList.test.tsx | 7 | role 12, selector 4; class 2; style 2 | class checks (2) |
| src/components/preset/draftSurfaces.test.tsx | 36 | test id 69, role 10, text 1 | uses LeavePrompt and holds after another dialog |
| src/slots/library/LibrarySlot.test.tsx | 25 | role 55, test id 13, selector 10; class 3; style 29 | pane widths only, buttons by role |
| src/slots/library/detail/LibraryDetailPane.test.tsx | 36 | role 71, text 23, selector 10; class 1; style 2 | little (roles) |
| src/slots/library/list/LibraryListPane.test.tsx | 90 | role 91, selector 42, text 28; class 11; style 9 | row height 22 px, class checks (11) |
| src/slots/library/tree/LibraryTreePane.test.tsx | 34 | test id 24, role 20, selector 12; class 1; style 9 | row colours, one class list; red confirm |
| src/slots/library/tree/UnsavedDrafts.test.tsx | 7 | role 12, test id 7, text 1 | popup frame, [Discard all] confirm |
| src/slots/reference-graph/ReferenceGraphSlot.test.tsx | 37 | selector 32, role 14; class 9; style 6 | `.rg-*` classes (9) |
| src/components/slot/UsageSlot.test.tsx | 103 | role 50, selector 44, test id 2; class 1; style 80 | inline styles (80), theme.css text |
| src/components/slot/AgentMonitoringPicker.test.tsx | 19 | test id 7, selector 3, role 1; class 2 | none if `data-*` markers stay |
| src/components/slot/QueuedInputList.test.tsx | 12 | selector 9, role 3, test id 2; class 2 | two class checks |
| src/components/slot/RuntimePanels.test.tsx | 10 | selector 10 | none if `data-*` stays |
| src/components/slot/StructuredTextView.test.tsx | 58 | selector 58, text 47, role 18; class 48; style 5 | `text-red-500`, `bg-green-500` checks (7 places) |
| src/components/slot/chat/ToolGroupRow.test.tsx | 9 | selector 4, text 3, role 1; class 2; style 1 | `text-red-500` (2) |
| src/components/slot/TerminalSlot.test.tsx | 21 | selector 4; class 1 | cursor colour only |
| src/i18n/koreanRender.test.tsx | 17 | selector 39, test id 16; class 1 | renders the PC tab, dialogs and popup in Korean: structure and holds |
| src/commands/agentCommands.test.ts | 56 | calls | the create commands (about 10) expect a profile and no start |
| src/commands/peerCommands.test.ts | 5 | calls | one `stopAsking` row |
| src/styles/theme.test.ts, src/index.css.test.ts | - | file text | only if tokens are renamed or bands leave `--bg-secondary` |

Rust: `approvals/tests.rs` (questions, enable, third answer), `commands/tests.rs` (enable request, stop asking), `ask_user/tests.rs`, `platform/src/approval.rs` tests, `theme.rs` and `webview_env.rs` tests, `protocol/src/peer.rs` samples; for the tree `connection/tests.rs`, `peer_watch.rs` tests, `layout_commands.rs`.

No snapshot or screenshot tests found. jsdom computes no layout, so nothing in the suite sees a broken look: each piece needs a screen check.

## 9. Suggested pieces

Files do not overlap, and the build should stand after each piece in this order. New files under `src/components/ui/` are not listed by name. Three notes first:

- **Strings**: every piece needs `en.ts` / `ko.ts`. To keep files apart, P2 adds all new keys (unused keys are allowed: no test looks for them; en and ko must have the same `{word}` tokens and no "pair" in English), and P10 deletes the dead ones. If a piece finds a wording it missed, it has to touch those two files; run pieces one after another, not in parallel, or accept a merge there.
- **P4 is over 30 files (33)** and cannot be cut without overlap: `Modal` / `ConfirmDialog` / `moveHold` are imported by the settings files, and their hold tests sit in the settings tests. If that is too big for one worker, do it as two commits on the same files: first holds (behaviour only), then look and page order.
- **P3 wire fields**: `PeerStatePc` and `PeerStateRequest` are written out as typed objects in 5 test files; export new fields as optional in TypeScript, or P3 breaks the typecheck before P4.

### P1 Theme and terminal colours (18 files)

R27 (dark #1f1f1f everywhere), R14 status colours. No component markup.

- src/styles/theme.css
- src/styles/theme.test.ts
- src/index.css
- src/index.css.test.ts
- src-tauri/src/theme.rs
- src-tauri/src/webview_env.rs
- src/components/slot/TerminalSlot.tsx
- src/components/slot/TerminalSlot.test.tsx
- src/lab/terminal/TerminalView.tsx
- src/themes.ts
- src/components/slot/richBranding.css
- src/components/slot/structuredItems.css
- src/components/slot/StructuredTextView.tsx
- src/components/slot/StructuredTextView.test.tsx
- src/components/slot/chat/ChatRow.tsx
- src/components/slot/chat/ToolGroupRow.tsx
- src/components/slot/chat/ToolGroupRow.test.tsx
- src/components/ui/scroll-area.css

### P2 Shared parts and all new strings (8 files)

New files under src/components/ui/ (Button, IconButton, TextLink, TextField, Select, Checkbox, Switch, Chip, Dialog title/body/row, SettingsGroup/Row/TabList, RowMenu, PopupSurface) with their tests, plus the look of the existing popup parts. en.ts/ko.ts change only here (see note).

- src/components/ui/ContextMenu.tsx
- src/components/ui/ContextMenu.test.tsx
- src/components/ui/FloatingLayer.tsx
- src/components/ui/FloatingLayer.test.tsx
- src/components/ui/daemonWait.tsx
- src/components/ui/daemonWait.test.tsx
- src/i18n/en.ts
- src/i18n/ko.ts

### P3 Daemon: approval text, two answers, switch turns lan on, route and address in use (20 files)

R29, R31, R36, R37 daemon side. Wire additions are additive; export the new TS fields as optional or the typed fixtures in P4 stop compiling.

- crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs
- crates/engram-dashboard-daemon/src/link/peer/approvals.rs
- crates/engram-dashboard-daemon/src/link/peer/approvals/tests.rs
- crates/engram-dashboard-daemon/src/link/peer/commands.rs
- crates/engram-dashboard-daemon/src/link/peer/commands/tests.rs
- crates/engram-dashboard-daemon/src/link/peer/trusted.rs
- crates/engram-dashboard-daemon/src/link/peer/store.rs
- crates/engram-dashboard-daemon/src/link/peer/store/tests.rs
- crates/engram-dashboard-daemon/src/link/peer/runtime.rs
- crates/engram-dashboard-daemon/src/link/peer/runtime/tests.rs
- crates/engram-dashboard-daemon/src/link/peer/addrs.rs
- crates/engram-dashboard-daemon/src/ask_user.rs
- crates/engram-dashboard-daemon/src/ask_user/fakes.rs
- crates/engram-dashboard-daemon/src/ask_user/tests.rs
- crates/engram-dashboard-platform/src/approval.rs
- crates/engram-dashboard-protocol/src/peer.rs
- crates/engram-dashboard-protocol/src/lib.rs
- crates/engram-dashboard-protocol/bindings/PeerStatePc.ts
- crates/engram-dashboard-protocol/bindings/PeerStateRequest.ts
- prompts/engram-help.md

### P4 Dialog frame, holds, settings slot, PC link dialogs, approval popup (33 files)

R24, R25, R26, R28, R29, R31 - R38, T-302. The big one: holds, frame and the settings files import each other, so no smaller cut keeps the build and tests standing.

- src/components/ui/Modal.tsx
- src/components/ui/Modal.test.tsx
- src/components/ui/ConfirmDialog.tsx
- src/components/ui/ConfirmDialog.test.tsx
- src/components/ui/moveHold.ts
- src/components/layout/RestoreModal.tsx
- src/components/layout/RestoreModal.test.tsx
- src/slots/settings/SettingsSlot.tsx
- src/slots/settings/SettingsSlot.test.tsx
- src/slots/settings/LeavePrompt.tsx
- src/slots/settings/LeavePrompt.test.tsx
- src/slots/settings/agents/AgentsTab.tsx
- src/slots/settings/agents/AgentsTab.test.tsx
- src/components/preset/NewAgentPresetPicker.tsx
- src/components/preset/NewAgentPresetPicker.test.tsx
- src/slots/settings/pcLink/PcConnectionTab.tsx
- src/slots/settings/pcLink/PcConnectionTab.test.tsx
- src/slots/settings/pcLink/AddPcDialog.tsx
- src/slots/settings/pcLink/AddPcDialog.test.tsx
- src/slots/settings/pcLink/EditPcDialog.tsx
- src/slots/settings/pcLink/EditPcDialog.test.tsx
- src/slots/settings/pcLink/PcDialogs.tsx
- src/slots/settings/pcLink/PcDialogs.test.tsx
- src/slots/settings/pcLink/ApprovalPopup.tsx
- src/slots/settings/pcLink/ApprovalPopup.test.tsx
- src/slots/settings/pcLink/dialogParts.tsx
- src/slots/settings/pcLink/cardFields.ts
- src/slots/settings/pcLink/peerUi.tsx
- src/slots/settings/pcLink/peerUi.test.tsx
- src/slots/settings/pcLink/testing/dialogFixtures.tsx
- src/commands/peerCommands.ts
- src/commands/peerCommands.test.ts
- src/i18n/koreanRender.test.tsx

### P5 Preset editor and its popups (28 files)

R25, R28, R30, R34.

- src/components/preset/AddItemsPopover.tsx
- src/components/preset/AddItemsPopover.test.tsx
- src/components/preset/AgentTargetEditor.tsx
- src/components/preset/AgentTargetEditor.test.tsx
- src/components/preset/DetailFlyout.tsx
- src/components/preset/DetailFlyout.test.tsx
- src/components/preset/DraftQuestionHost.tsx
- src/components/preset/EditorRow.tsx
- src/components/preset/EditorRows.tsx
- src/components/preset/EditorSection.tsx
- src/components/preset/FolderSection.tsx
- src/components/preset/FolderSection.test.tsx
- src/components/preset/PresetEditor.tsx
- src/components/preset/PresetEditor.test.tsx
- src/components/preset/ProblemList.tsx
- src/components/preset/ProblemList.test.tsx
- src/components/preset/QuitHeldQuestion.tsx
- src/components/preset/draftSurfaces.test.tsx
- src/components/preset/SearchList.tsx
- src/components/preset/SearchList.test.tsx
- src/components/preset/TagChip.tsx
- src/components/preset/TagChip.test.tsx
- src/components/preset/WorkspaceField.tsx
- src/components/preset/useAgentPresetEdits.tsx
- src/components/preset/editorRow.css
- src/slots/agent-presets/AgentPresetsSlot.tsx
- src/slots/agent-presets/AgentPresetsSlot.test.tsx
- src/slots/agent-presets/AgentPresetsEdits.test.tsx

### P6 Library and reference graph (21 files)

R25, R28, R30, R34.

- src/slots/library/LibrarySlot.tsx
- src/slots/library/LibrarySlot.test.tsx
- src/slots/library/detail/FileBody.tsx
- src/slots/library/detail/LibraryDetailPane.tsx
- src/slots/library/detail/LibraryDetailPane.test.tsx
- src/slots/library/detail/fileLines.css
- src/slots/library/list/LibraryListPane.tsx
- src/slots/library/list/LibraryListPane.test.tsx
- src/slots/library/list/ListTable.tsx
- src/slots/library/list/libraryList.css
- src/slots/library/tree/LibraryTreePane.tsx
- src/slots/library/tree/LibraryTreePane.test.tsx
- src/slots/library/tree/MountNamePrompt.tsx
- src/slots/library/tree/RenamePlanBody.tsx
- src/slots/library/tree/UnsavedDrafts.tsx
- src/slots/library/tree/UnsavedDrafts.test.tsx
- src/slots/reference-graph/ReferenceGraphSlot.tsx
- src/slots/reference-graph/ReferenceGraphSlot.test.tsx
- src/slots/reference-graph/GraphNode.tsx
- src/slots/reference-graph/Popup.tsx
- src/slots/reference-graph/referenceGraph.css

### P7 Title row, notices, launch, usage, chat (29 files)

R14, R30, R41.

- src/components/layout/TabBar.tsx
- src/components/layout/TabBar.test.tsx
- src/components/layout/titleRow/TitleRow.tsx
- src/components/layout/titleRow/TitleRow.test.tsx
- src/components/layout/titleRow/metrics.ts
- src/components/layout/titleRow/metrics.test.ts
- src/components/layout/NoticeBand.tsx
- src/components/layout/NoticeBand.test.tsx
- src/components/layout/ConnectionNotice.test.tsx
- src/components/layout/KeybindingNotices.test.tsx
- src/components/layout/StateFileNotice.test.tsx
- src/components/launch/LaunchNoticePopup.tsx
- src/components/launch/LaunchNoticePopup.test.tsx
- src/pages/LaunchBlockedPage.tsx
- src/pages/LaunchBlockedPage.test.tsx
- src/components/ui/RootErrorBoundary.tsx
- src/components/ui/RootErrorBoundary.test.tsx
- src/components/slot/AgentMonitoringPicker.tsx
- src/components/slot/AgentMonitoringPicker.test.tsx
- src/components/slot/QueuedInputList.tsx
- src/components/slot/QueuedInputList.test.tsx
- src/components/slot/RuntimePanels.tsx
- src/components/slot/RuntimePanels.test.tsx
- src/components/slot/UsageSlot.tsx
- src/components/slot/UsageSlot.test.tsx
- src/components/slot/chat/CopyButton.tsx
- src/components/slot/scrollFollow/JumpToBottom.tsx
- src/components/layout/titleRowUnderModal.test.tsx
- src/components/layout/titleRow/minSizeReport.test.ts

### P8 Create = start (5 files)

R39, T-299. Small; can run any time after P2.

- src/commands/agentCommands.ts
- src/commands/agentCommands.test.ts
- src/commands/requiresContract.test.ts
- src/lib/launchFeedback.ts
- src/lib/launchFeedback.test.ts

### P9 Agent tree: look, PC groups (20 files)

R40, T-232 / PRD R15. Needs P3 merged (peer.rs, peer_state). Protocol + shell + tree.

- src/components/agent/AgentList.tsx
- src/components/agent/AgentList.test.tsx
- src/components/agent/AgentListReparent.test.tsx
- src/components/agent/mergeTreeNodes.ts
- src/components/agent/mergeTreeNodes.test.ts
- src/components/agent/agentGlyph.css
- src/store/peerStore.ts
- src/store/eventBusPeer.test.tsx
- crates/engram-dashboard-protocol/src/messages.rs
- crates/engram-dashboard-daemon/src/peer_state.rs
- crates/engram-dashboard-daemon/src/agent_conn.rs
- crates/engram-dashboard-daemon/src/connection_core.rs
- src-tauri/src/daemon_client/peer_watch.rs
- src-tauri/src/daemon_client/peer_cache.rs
- src-tauri/src/daemon_client/connection.rs
- src-tauri/src/daemon_client/connection/tests.rs
- src-tauri/src/layout/types.rs
- src-tauri/src/layout/commands.rs
- src-tauri/tests/layout_commands.rs
- src-tauri/bindings/SlotContent.ts

### P10 Cleanup

After everything: drop the leave seam's draft parts (`src/slots/settings/leaveCheck.ts` and its test, `src/components/preset/draftClose.ts` only if `blockLeaves` changes), the dead strings in `en.ts` / `ko.ts`, `docs/conventions/settings-ui-conventions.md` rules 2 - 5 and 7, the ADRs (0484, 0394, 0463, 0467, 0512, 0298, 0018, 0067, 0518), and tracking T-291, T-298, T-299, T-302. These touch files of earlier pieces on purpose.

Order: P1 and P2 first. P3 before P4 and P9. P5, P6, P7, P8 need only P1 and P2. P9 last.

Not in any piece, no change expected: `CaptionButtons.tsx`, `RichSlot.tsx`, `Markdown.tsx`, `ThoughtRow.tsx`, terminal and split code.

### Notes per piece

- **P2**: `ContextMenu` needs a separator and a danger item for the ⋮ menu and the mock's right-click menu. `RowMenu` can be a button plus `ContextMenu` with a `rect`, as TagChip does today; focus return and Esc come with it.
- **P7, gear (R41)**: the gear sits in `TabBar` before the 42 px drag spot (src/components/layout/TabBar.tsx:501, `SETTINGS_STYLE` src/components/layout/TabBar.tsx:552). Moving it beside the window number puts it among parts that stay live under a modal; R15 says settings must not work there. Its width (30 px) is not counted in `minWindowSize` (src/components/layout/titleRow/metrics.ts:43).
- **P5**: the preset editor heads are 14 px icons in tight rows; the ordinary button of the mock (padding 5 x 14) will not fit there. A small size is needed or the rows grow.
- **T-298 (5), the layout shaking on a switch**: two things in the code change layout on a switch press: the spinner that appears beside the label after 1 s, and the notice line under the switch. Not reproduced, cause not proven.

## 10. Questions someone has to answer

1. Which settings tab holds the UI language (R38)?
2. Where does "Requests to confirm" go on the PC page, and does "app connection, coming soon" stay (R31)?
3. Trusted-list question: keep "Not this run" or two buttons only as drawn? "Start fresh" of the adopt question has to stay somewhere.
4. Does the switch turn Same network on every time it is turned on, or only when no method is on?
5. Is the terminal to follow the light and e-ink themes, or only move to #1f1f1f?
6. Does `peer.deny --stop_asking` stay as a command without a button?
7. Structured fields for the approval change block (wire), or split the finished text on the page?
8. What a refused start after "create" shows in the tree (R39).

