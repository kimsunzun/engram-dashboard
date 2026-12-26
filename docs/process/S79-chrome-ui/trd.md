# TRD - the Chrome-style look, built (S79)

**Status:** draft 1 · 2026-12-27 · ADRs to write after the review: one for the look (amends 0298, 0484 d2, 0394, 0463 d1 and d4, 0512, 0518) and one for create = start (amends 0018, 0067 d3).

What to build is settled: `docs/conventions/ui-rules.md` R24 - R41 (each row = one requirement, called R24 ... below) and the picture `docs/process/S37-multi-daemon/ui-all-chrome-style.html`. No PRD of its own. Values the picture shows win over a survey value; where the picture is silent, Chrome's value from `docs/research/ui-behaviour-basis-2026-12-27.md` §8 (called BB) or `docs/research/undrawn-screens-2026-12-27.md` (called US) is used; where neither has one, the element stays as it is and goes on the "left as is" list in the closing report.

## 1. Scope

- **In:** every screen of the webview, three themes; the daemon and native-dialog changes R29, R31, R36, R37 and R40 need; removal of what the new rules drop.
- **Out:** the per-slot PC filter of the tree (PRD R15 second half) · folders in the tree · T-297, T-300, T-301, T-303, T-228, T-298 (12) · terminal colours following the light and e-ink themes (the terminal stays dark in all three, as today: no decision exists) · chat spacing variables (`--chat-*`: the user tuned them live) · graph layout and node-kind colours · the "coming soon" row of the PC page.

## 2. Tokens (`src/styles/theme.css`; mirrors in `src-tauri/src/theme.rs` and `webview_env.rs`)

Names are fixed here because the pieces run in parallel. Existing names keep their meaning unless listed.

| Token | dark | light | e-ink | Use | Basis |
|---|---|---|---|---|---|
| `--bg` | #1f1f1f | #ffffff | #ffffff | page, active tab, field fill, terminal (dark) | R27; US E |
| `--bg-secondary` | #1f1f1f | #ffffff | #ffffff | panels beside the content (agent tree, library tree): same surface as the page, parted by `--border` | picture (settings nav has no fill of its own) |
| `--surface-elevated` | #2a2a2a | #ffffff | #ffffff | card, dialog, menu, popup, chat box | picture; US E |
| `--elevated-border` (new) | #434343 | #c7c7c7 | #000 | border of dialog, menu, popup, corner notice | picture; US E |
| `--elevated-shadow` (new) | `0 12px 40px #000a` | `0 1px 2px rgb(60 64 67 / .3), 0 2px 6px 2px rgb(60 64 67 / .15)` | none | the same parts; a settings card has a shadow in light only | picture; Chrome elevation 2; US F |
| `--border` | #3a3a3a | #e0e0e0 | #000 | thin lines: rows, panes, title edge | picture |
| `--field-border` (new) | #737373 | #747775 | #000 | inputs, selects, checkbox, switch track: 3:1 | R26; US E |
| `--text` | #ececec | #1f1f1f | #000 | text | picture; US E |
| `--text-muted` | #a9a9a9 | #474747 | #000 | descriptions, secondary text | picture; US E, F |
| `--accent` | #4a9eff | #0b57d0 | #000 | focus, main button, links, switch on | picture; US E |
| `--on-accent` (new) | #08131f | #ffffff | #fff | text on the accent fill | picture |
| `--button-bg`, `--button-border` (new) | #343434, #3c3c3c | #f2f2f2, #e0e0e0 | #fff, #000 | ordinary button | R34 |
| `--button-bg-raised`, `--button-border-raised` (new) | #3a3a3a, #444444 | as above | as above | ordinary button on an elevated surface | R34, picture |
| `--danger-fill`, `--on-danger` (new) | #d64541, #fff | #b3261e, #fff | #000, #fff | main button that removes something | picture; US E |
| `--status-danger` | #f08a84 | #b3261e | #000 | danger text, error text, error border | picture; US G |
| `--status-blocked` | #e3b341 | #b06000 | #000 | warning | picture; US G |
| `--status-running` | #3fb950 | #188038 | muted | running | picture; US G |
| `--row-selected-bg` | #3d4654 | #e8f0fe | #000 with white text | selected row, selected settings tab, hovered menu item | picture |
| `--row-selected-inactive-bg` | #2c2d2e | #ededed | #fff with a 1px border | R10 | BB VS Code; US A |
| `--row-hover-bg` | text at 8% | text at 6% | #fff with an underline or 1px border | row hover | BB, US A |
| `--tab-bar-bg` | #333333 | #e3e3e3 (as today) | as today | title row | picture; US E (Chrome grayscale) |
| `--scrim` (new) | black 50% | black 50% | black 50% | behind a modal | R28 |

- Radii: `--radius-control` 6, `--radius-card` 8, `--radius-dialog` 10 (picture). A pill only for the search field and the switch.
- Every text token keeps 4.5:1 on `--bg` and `--surface-elevated`, field borders 3:1; a test computes it from `theme.css` for the three themes, so a later value cannot break it silently.
- e-ink: no shadow, no opacity dimming of text (dimmed = italic or a strike of the existing kind), no transparent fills (US F). A dialog has a 2px border.
- Hard-coded colours listed in the inventory (chat red / green classes, white washes in `structuredItems.css`, repeated popup shadows, xterm theme) move to tokens. `src/themes.ts` (no importer) is deleted.

## 3. Shared parts (`src/components/ui/`)

| File | Exports | Decides |
|---|---|---|
| `Button.tsx` | `Button { kind: 'ordinary' \| 'main'; danger?; small?; busy? }`, `IconButton { label }`, `TextLink` | two kinds (R34). `small` = 24 high for tight editor heads. `busy` = disabled + 20px spinner before the label (BB). A disabled button keeps the arrow pointer (R16) |
| `Field.tsx` | `TextField`, `TextArea`, `SearchField`, `SelectButton`, `Checkbox` | label, one help line, error line in `--status-danger`; the ID variant is monospace. `SelectButton` is the look of a button that opens a popup list; no native select |
| `Switch.tsx` | `Switch` | 34 x 18 |
| `Dialog.tsx` | `Dialog { title, children, actions, danger?, appearedByItself?, follows? }` | title, body, button row on top of `Modal`; owns the only 1 s hold (R24) |
| `SettingsParts.tsx` | `SettingsPage`, `SettingsGroup { title, action }`, `SettingsRow { name, description, control }`, `SettingsTabs` | R26, R32 |
| `RowMenu.tsx` | `RowMenu { items }` | the ⋮ button + `ContextMenu` (which gains a separator and a red item) |
| `PopupSurface.tsx` | `PopupSurface` | background, border, shadow, radius of every non-modal popup, on `FloatingLayer` |
| `Chip.tsx` | `Chip` | the tag chip: 28 high, radius 8, 12px (US A); 24 when small |

- A screen imports parts and draws no button, field, card or popup frame of its own. A test greps `src/**/*.tsx` for raw `<button`, `<input`, `<textarea`, `<select` outside `src/components/ui/` with an allow list (window caption buttons, tabs, tree and list rows, xterm); the list says why for each.
- **Hold (R24):** `Modal`'s `guard` becomes `Dialog`'s `appearedByItself` / `follows`: presses and Esc are ignored for 1 s from the moment the dialog is on screen, once. Focus, scroll, resize and layout changes no longer start it. `moveHold.ts`, `ConfirmDialog.hold`, `useFollowsModal` as a per-screen helper and the per-screen holds go. The double-click protection (a second click landing on the dialog that follows) is `follows`.

## 4. Settings

- Tabs: **General (new, first)**, PC connection, Agents, Shortcuts, Context menu. General holds one row, Language (R38), applied at once through the existing `ui.language` setting. Basis for the place: PowerToys keeps the language on its General page (BB 5). The shell's tab name list, `settings.open --tab` and the help text get `general`; the page still opens where it does today.
- PC connection order (R31): switch → PCs asking to connect and requests to confirm (only while there are any) → this PC → other PCs → PCs nearby → connection methods → the "coming soon" row as it is.
- No Save, no Discard (R33): a switch is sent on press, a field on Enter or blur; a refused value shows its error under the field and the field keeps what was typed. Each control has its own send in flight; the answer of an older send never overwrites a newer one. The leave prompt stays only for sends still open.
- **The switch turns Same network on** (R31) only when no connection method is on, so a method the person turned off is not turned back on behind their back. It is decided in the daemon where the change is applied (`applied_to` in `trusted.rs`), so the page, the CLI and an agent's request get the same result and the approval question names what really starts. Relay, direct and lookup are never turned on by it.
- PC rows: name, one state line, ⋮ (Edit…, Copy ID, Remove…). A listed PC that does not connect says in its row that the relay server is needed on another network.
- Edit dialog: name, address, ID, connection type (direct / relay, R36), found address (R37). The address field is disabled with its reason while "External direct connection" is off.

## 5. Approval popup and native dialog (R29)

- Wire: `PeerStateRequest` gains optional `subject` (who), `changes: [{ label, from?, to }]`, `consequence`, `details: [{ label, value }]`, `compare_id`. `title`, `heading` and `lines` stay for the OS dialog and an older shell; the page falls back to `lines` when `changes` is missing. Exported to TypeScript as optional.
- Buttons: agent request = Deny, Allow. Trusted list changed outside = Later, Accept. Adopt identity keeps its three answers, because "Start fresh" has no other way in. The native dialog's third button becomes optional.
- `peer.deny --stop_asking` stays as a command (LLM-first control); it only loses its button.
- `peer.list` and `PeerStatePc` gain optional `route: direct | relay` and `address_in_use`, read from the transport's `remote_direct_addrs`, refreshed on every state build, never cached from the connect moment.

## 6. Agent tree (R39, R40)

- `PeerSubscribe` gains `agents: bool` (default false). With it the daemon sends the other PCs' agent rows **in a message of their own**, so a large list can never delay or drop the state message that carries approvals. Rows are cut to fit the shell's existing message limit, with a count of what was left out, shown as "N more" under that PC.
- Tree: this PC's group first, then each listed PC in list order; a PC that is not connected stays, dimmed, with its state word. With no other PC listed, or the switch off, there is no group row and the tree looks as it does today. A remote row takes no drag, rename, start, stop or open; its menu holds only what works (copy mail address).
- Row: 28 high, radius 6, `--row-selected-bg` (picture).
- "Create agent" in the menu creates and starts (`agentClient.spawnAgent`). A refused start marks the created row the same way a refused double-click start does. `agent.new` still registers without starting.

## 7. Screens the picture does not draw

| Screen | Change | Basis | Left as is |
|---|---|---|---|
| Library | three panes on one surface with thin lines; tree at least 200 wide with the existing splitter; rows 36 high, icon 16; search as a pill; column header with one line under it; ⋮ at the row end; centred empty state; detail pane with titled groups of label and value | US A: bookmarks manager, side panel compact row 36, history 36, Files app header and Quick View | drag handle, multi-add popover's behaviour, lock, order of the head (R12) |
| Preset editor | heads and rows on the shared small buttons, chips, sections titled as in US A | US A | row order, drag |
| Chat | user message on its own surface with radius 8; tool rows one quiet line; code block on `--surface-elevated` with radius 8 and the copy button inside; composer field border and radius 8; jump button 24 round | US B: VS Code, Zed | spacing variables, wait strip, queued list behaviour |
| Usage popup | name left, reset time right, percent, 4px bar radius 4, width 320 - 360 | US C: VS Code | "used" or "left" as today, colour bands |
| Reference graph | node on `--surface-elevated`, thin border, radius 8, edges #727272 when lit, controls as ordinary icon buttons | US D: React Flow | layout, kind colours, dimming |
| Notices, launch-blocked, error pages | shared parts | picture, BB infobar | band tint shares |

## 8. Pieces

File lists = the inventory (`docs/process/S79-chrome-ui/ui-inventory.md` §9), corrected here.

| Wave | Piece | Contents |
|---|---|---|
| 1 | P1 | tokens, mirrors, hard-coded colours, contrast test |
| 1 | P2 | shared parts and their strings |
| 1 | P3 | daemon: approval fields, optional third answer, switch + Same network, route and address in use |
| 2 | P4 | dialogs, holds, settings, PC dialogs, approval popup, General tab |
| 2 | P5 | preset editor and its popups, agent presets |
| 2 | P6 | library and reference graph |
| 2 | P7 | title row and gear (R41), notices, launch, usage, chat |
| 3 | P8 | create = start |
| 3 | P9 | other PCs' agents: wire, shell, tree |
| 4 | P10 | raw-control test, dead strings and files, conventions docs, tracking |

Within a wave no file belongs to two pieces except `en.ts` / `ko.ts`: a piece adds keys only under its own prefix. Build, typecheck and the piece's tests are green at the end of each piece.

## 9. Test plan

- Unit: contrast of tokens in three themes · each part's roles, busy, disabled, hold (first press works after a focus change; a press within 1 s of a dialog that appeared by itself does nothing) · settings send per control, refused value, answers out of order · switch rule in the daemon for all three callers · approval fields per question kind, old shape fallback · agent rows message cut at the limit · create = start, refused start.
- GUI (qa binding): the scenes of the capture script in dark, light and e-ink, compared with the "before" pictures and the picture page. PC-link scenes with made-up data fed to the page only; this PC's switch is never turned on.
- Not run here: two real PCs linked (home only) → `docs/unverified-tests.md`.

## 10. Decisions made here

| # | Decision | Basis | User decides later? |
|---|---|---|---|
| D1 | A General tab with the language | PowerToys | cheap to change |
| D2 | The switch turns Same network on only when no method is on | R31 + not undoing a person's own choice | yes, asked in the closing report |
| D3 | "Not this run" leaves the trusted-list question | R29, picture | cheap to change |
| D4 | Agent rows travel in their own message | approvals must not wait behind a long list | internal |
| D5 | Light theme on Chrome's light values with today's grey title row; e-ink black and white without opacity | US E, F | shown in the closing report |
| D6 | Library rows 36 high | Chrome history and side panel | cheap to change |

## 11. Risks

- The restyle touches most test files; roles and texts are what tests should hold, so tests that look for classes are rewritten, not deleted.
- Denser editors lose rows on screen when rows grow; small variants exist for that.
- Another branch (`v0.5.0/fix/chat-rerender`) works on the chat; its merge may conflict with P7.

## Review record

(none yet)
