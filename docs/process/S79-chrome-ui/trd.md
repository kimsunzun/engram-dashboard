# TRD - the Chrome-style look, built (S79)

**Status:** reviewed · 2026-12-27 · ADRs to write after the review: the look and the hold (amends 0298, 0484 d2 and d3, 0506 d3, 0518) · settings without Save and the switch (amends 0463 d1, 0512, 0372 "no UI control for now") · the approval question (amends 0467 d3 and d4, 0468 d2) · create = start and the tree by PC (amends 0018, 0067 d3).

What to build is settled: `docs/conventions/ui-rules.md` R24 - R41 (each row = one requirement, called R24 ... below) and the picture `docs/process/S37-multi-daemon/ui-all-chrome-style.html`. No PRD of its own. Values the picture shows win over a survey value; where the picture is silent, Chrome's value from `docs/research/ui-behaviour-basis-2026-12-27.md` §8 (called BB) or `docs/research/undrawn-screens-2026-12-27.md` (called US) is used; where neither has one, the element stays as it is and goes on the "left as is" list in the closing report.

## 1. Scope

- **In:** every screen of the webview, three themes; the daemon and native-dialog changes R29, R31, R36, R37 and R40 need; removal of what the new rules drop.
- **Out:** the per-slot PC filter of the tree (PRD R15 second half) · folders in the tree · T-297, T-300, T-301, T-303, T-228, T-298 (12) · terminal colours following the light and e-ink themes (the terminal stays dark in all three, as today: no decision exists) · chat spacing variables (`--chat-*`: the user tuned them live) · graph layout and node-kind colours · the "coming soon" row of the PC page.

## 2. Tokens (`src/styles/theme.css`; mirrors in `src-tauri/src/theme.rs` and `webview_env.rs`)

Names are fixed here because the pieces run in parallel. Existing names keep their meaning unless listed.

| Token | dark | light | e-ink | Use | Basis |
|---|---|---|---|---|---|
| `--bg` | #1f1f1f | #ffffff | #ffffff | page, active tab, field fill, terminal (dark) | R27; US E |
| `--bg-secondary` | #1f1f1f | #ffffff | #ffffff | panels beside the content (agent tree, library tree): same surface as the page, parted by `--border`. **Every place that uses it today as a raised surface (menus, dialogs, buttons, inputs, chat boxes, `--band-*` mixes) moves to `--surface-elevated` or a new token in P1**, or it loses its edge | picture (settings nav has no fill of its own) |
| `--surface-elevated` | #2a2a2a | #ffffff | #ffffff | card, dialog, menu, popup, chat box | picture; US E |
| `--elevated-border` (new) | #434343 | #c7c7c7 | #000 | border of dialog, menu, popup, corner notice | picture; US E |
| `--dialog-shadow`, `--menu-shadow` (new) | `0 12px 40px #000a`, `0 8px 24px #0008` | both `0 1px 2px rgb(60 64 67 / .3), 0 2px 6px 2px rgb(60 64 67 / .15)` | none | dialog; menu, popup, corner notice. A settings card has a shadow in light only | picture; Chrome elevation 2; US F |
| `--border` | #3a3a3a | #e0e0e0 | #000 | thin lines: rows, panes, title edge | picture; light = our own value between Chrome's row line #f0f0f0 and field border #c7c7c7 (a pane edge has to show on white) |
| `--field-border` (new) | #737373 | #747775 | #000 | inputs, selects, checkbox, switch track: 3:1 | R26; US E |
| `--text` | #ececec | #1f1f1f | #000 | text | picture; US E |
| `--text-muted` | #a9a9a9 | #474747 | #000 | descriptions, secondary text | picture; US E, F |
| `--accent` | #4a9eff | #0b57d0 | #000 | focus, main button, links, switch on | picture; US E |
| `--on-accent` (new) | #08131f | #ffffff | #fff | text on the accent fill | picture |
| `--button-bg`, `--button-border` (new) | #343434, #3c3c3c | #f2f2f2, #e0e0e0 | #fff, #000 | ordinary button | R34 |
| `--button-bg-raised`, `--button-border-raised` (new) | #3a3a3a, #444444 | as above | as above | ordinary button in a dialog or popup (a settings card uses the ordinary fill) | R34, picture |
| `--danger-fill`, `--on-danger` (new) | nearest darker value to #d64541 that gives white 4.5:1 (#d64541 is 4.39), #fff | #b3261e, #fff | #000, #fff | main button that removes something | picture; US E |
| `--status-danger` | #f08a84 | #b3261e | #000 | danger text, error text, error border | picture; US G |
| `--status-blocked` | #e3b341 | nearest darker value to #b06000 that passes on a selected and a hovered row | #000 | warning | picture; US G |
| `--status-running` | #3fb950 | #188038 | muted | running | picture; US G |
| `--row-selected-bg` | #3d4654 | #edf2fa | #000 | selected row, selected settings tab, hovered menu item | picture; US E |
| `--row-selected-fg`, `--row-selected-muted-fg`, `--row-selected-danger-fg`, `--row-selected-accent-fg` (new) | #ffffff, #c7c7c7, #f2b8b5, #a8c7fa | `--text`, `--text-muted`, `--status-danger`, `--accent` | all #fff | text, secondary text, danger and links or focus **inside** a selected row. One class sets the selected fill and **redefines the cue, status, text and focus tokens themselves** (`--cue-*`, `--status-*`, `--text`, `--text-muted`, `--accent`, `--row-focus-outline`) for what is inside, so an inline use of a token follows too. A control with its own fill inside such a row (rename field, button, checkbox, switch; a chip has no fill and takes the row's colours) **restores the page's tokens** in the same class file, so its text never takes the row's colour on its own fill. The unfocused selected row does not take them | Chrome roles, BB §8, US G |
| `--row-hover-outline`, `--row-inactive-outline` (new) | none | none | 1px #000 | e-ink shape of a hovered and of an unfocused selected row | US F |
| `--tab-text-inactive`, `--chrome-inactive-fg` | #c7c7c7, #9a9a9a | as today | as today | inactive tab text (4.5:1 on the tab bar), window buttons of an inactive window (3:1) | Chrome secondary text; the 3:1 floor is the token's own comment |
| `--row-selected-inactive-bg` | #2c2d2e | #ededed | #fff with a 1px border | R10 | BB VS Code; US A |
| `--row-hover-bg` | text at 8% | text at 6% | #fff with an underline or 1px border | row hover | BB, US A |
| `--tab-bar-bg` | #333333 | #e3e3e3 (as today) | as today | title row | picture; US E (Chrome grayscale) |
| `--scrim` (new) | black 50% | black 50% | none: the 2px dialog border carries it | behind a modal | R28; US F |

- Radii: `--radius-control` 6, `--radius-card` 8, `--radius-dialog` 10 (picture). A pill only for the search field and the switch.
- A test computes contrast from `theme.css` for the three themes over **the pairs that are really drawn**: text, muted, danger, warning, accent on page, elevated, hovered and selected row (with the in-row tokens), tab bar, `on-*` on its fill, a field and a button inside a selected row = 4.5:1; field border on page and elevated, status dots, window buttons = 3:1. Where a value of the table fails, the coder takes the nearest passing one and reports it.
- e-ink: no shadow, no opacity dimming of text (dimmed = italic or a strike of the existing kind), no transparent fills (US F). A dialog has a 2px border.
- Hard-coded colours listed in the inventory (chat red / green classes, white washes in `structuredItems.css`, repeated popup shadows, xterm theme) move to tokens. `src/themes.ts` (no importer) is deleted.

## 3. Shared parts (`src/components/ui/`)

| File | Exports | Decides |
|---|---|---|
| `Button.tsx` | `Button { kind: 'ordinary' \| 'main'; danger?; small?; busy? }`, `IconButton { label }`, `TextLink` | two kinds (R34). `small` = 24 high for tight editor heads. `busy` = disabled + 20px spinner before the label (BB). A disabled button keeps the arrow pointer (R16) |
| `Field.tsx` | `TextField`, `TextArea`, `SearchField`, `SelectButton`, `Checkbox` | label, one help line, error line in `--status-danger`; the ID variant is monospace. `SelectButton` is the look of a button that opens a popup list; no native select |
| `Switch.tsx` | `Switch` | 34 x 18 |
| `Dialog.tsx` | `Dialog { title, children, actions, danger?, appearedByItself?, questionKey? }` | title, body, button row on top of `Modal`; `Modal` owns the only 1 s hold (R24) |
| `SettingsParts.tsx` | `SettingsPage`, `SettingsGroup { title, action }`, `SettingsRow { name, description, control }`, `SettingsTabs` | R26, R32 |
| `RowMenu.tsx` | `RowMenu { items }` | the ⋮ button + `ContextMenu` (which gains a separator and a red item) |
| `PopupSurface.tsx` | `PopupSurface` | background, border, shadow, radius of every non-modal popup, on `FloatingLayer` |
| `Chip.tsx` | `Chip` | the tag chip: 28 high, radius 8, 12px (US A); 24 when small |

- A screen imports parts and draws no button, field, card or popup frame of its own. A test greps `src/**/*.tsx` for raw `<button`, `<input`, `<textarea`, `<select` outside `src/components/ui/` with an allow list (window caption buttons, tabs, tree and list rows, xterm); the list says why for each.
- **Hold (R24), one input gate in `Modal`:** it applies to a dialog with `appearedByItself` and to one that comes right after another; the second case is **found by the modal stack** (`followsModal`), never passed as a prop, so no screen can forget it.
  - The second starts when that question is first topmost **and** the page is visible (not under another modal, window not minimized), and it never starts again for the same question: not on focus, scroll, resize or layout. A new `questionKey` in a dialog that stays mounted (`DraftQuestionHost`, the approval queue) is a new question and starts it again.
  - A press begun inside the second does nothing even when it is released after it; the same for a held key. Esc is held too.
  - A dialog that appeared by itself puts the focus on its box, not on a button, and gets it back there when it resurfaces, so Enter and Space press nothing.
  - A dialog that comes back on top because the one above it closed is not held again; it only ignores the later clicks of a multi-click (`event.detail > 1`), so the second half of a double click on the upper dialog cannot land on it. The same holds for a dialog the person just opened: only a first press counts, so a double click on what opened it does not answer it. The start of a press is the pointer going down (touch included).
  - `moveHold.ts`, `ConfirmDialog.hold` and every per-screen hold go.
  - Native approval dialog: the same second for all its buttons and Esc; closing it from the program stays possible. (Today Deny and Esc work at once, by a comment in `approval.rs`; if a decision record says so on purpose, that stays and P3 reports it.)

## 4. Settings

- Tabs: **General (new, first)**, PC connection, Agents, Shortcuts, Context menu. General holds one row, Language (R38), applied at once through the existing `ui.language` setting. Basis for the place: PowerToys keeps the language on its General page (BB 5). The shell's tab name list, `settings.open --tab` and the help text get `general`; the page still opens where it does today.
- PC connection order (R31): switch → PCs asking to connect and requests to confirm (only while there are any) → this PC → other PCs → PCs nearby → connection methods → the "coming soon" row as it is.
- No Save, no Discard (R33): a switch is sent on press, a field on Enter or blur. One controller hook (`useSettingSend`) holds the contract for every control:
  - One send in flight per control; a newer value waits and then goes, intermediate ones are dropped. Enter followed by blur commits once.
  - What the control shows = its own unsent or unanswered value, else the daemon's state. A state push or a late read never replaces a value being typed or sent. Reads carry an order number; an older one is dropped.
  - Refused or timed out: the typed value stays with the error under it; a switch goes back to the daemon's state with the error under its row. After a timeout the state is read again before anything is claimed.
  - Leaving (tab, slot, window) commits the focused field first, then waits for open sends; a refusal keeps the view open. The leave prompt stays only for that.
  - **A connection method and its field are one control** (relay + address, lookup + address, direct + port): turning the method on sends the field's text in the same patch, so a method never starts with a stored value the screen does not show. A refusal leaves the method off. **Turning the master switch on first commits the fields of the methods that are on**; while one of them is refused or unanswered the switch stays off and its row says which field to correct.
  - The leave prompt with a refused or unanswered value has Chrome's two answers ("Changes you made may not be saved": [Leave] · [Cancel]); [Leave] drops the typed value, also while the daemon is down.
- **The switch turns Same network on** (R31) when, after the fields named in the same patch are applied, no connection method is on **and** the patch does not name `lan`. It fires only on off → on, not on every patch. So another method the person chose is not joined by one they did not, and an explicit `--lan false` is obeyed. It is decided in the daemon where the change is applied (`applied_to` in `trusted.rs`), so the page, the CLI and an agent's request get the same result; the approval question describes the settings **after** the change. Relay, direct and lookup are never turned on by it.
- The switch's description gets the second line R32 allows: turning it on makes this PC's name and ID visible on the same network.
- PC rows: name, one state line, ⋮ (Edit…, Copy ID, Remove…). A listed PC that does not connect says in its row that the relay server is needed on another network.
- Edit dialog: name, address, ID, connection type (direct / relay, R36), found address (R37). The address field is disabled with its reason while "External direct connection" is off.

## 5. Approval popup and native dialog (R29)

- Wire: `PeerStateRequest` gains optional `title_text` ("Agent builder wants to rename a PC"; the word "agent" and today's capping of agent-given names stay, so a name cannot pass for the system), `changes: [{ label, from?, to }]`, `consequence`, `notes: [string]` (always visible: "this name belonged to another PC", "that PC tried to link", "asked again, nothing was changed", "asks after mail from PC …"), `details: [{ label, value }]` (behind Details), `compare_id` (always visible, whole). One question model in `approvals/text.rs` builds both these fields and the finished text of the OS dialog, with the same words; a test takes every question kind and checks that each sentence of the body lands in a field. The page falls back to `lines` when `title_text` is missing. Exported to TypeScript as optional.
- Buttons: agent request = Deny, Allow. Trusted list changed outside = Later (as today: asks again after its timed hold, ADR-0467 d5), Accept; a put-off question stays in the state with an optional `put_off: true`: the popup, its "N more waiting" count and the OS dialog skip it until its hold ends, then the mark goes and it is asked again; its card in Settings offers Accept and "Not this run", so the repeat can still be silenced. The OS dialog has the two answers. Adopt identity keeps its three answers, because "Start fresh" has no other way in. The native dialog's third button becomes optional.
- `peer.deny`'s `stop_asking` stays (human-only, ADR-0394 d1); for an agent request it only loses its button.
- **Route (R36, R37):** `peer.list` and `PeerStatePc` gain optional `route: direct | relay` and `address_in_use`. The link's own actor holds the value, looks at the connection's paths again while it is linked, and signals a state change when it changes, so an open Edit dialog follows a link that starts over the relay and turns direct. Not linked or not known yet = the field is absent and the dialog shows no route; an empty address list alone is never read as "relay", so the transport crate gets a call that tells the kinds apart (`iroh.rs`; today's drops relay paths).
- The protocol version goes up if `protocol/src/lib.rs`'s own criterion (silent malfunction between versions) says so; the coder of P3 states which way it came out, and P9 applies the same criterion to its own message.

## 6. Agent tree (R39, R40)

- `PeerSubscribe` gains `agents: bool` (default false). With it the daemon sends the other PCs' agent rows in a message of their own: a whole snapshot of every listed PC, sent on subscribe and on change, only the newest kept when several are due, and never queued ahead of a waiting state message. At most 200 rows per PC (internal bound, unverified; far under the 16 MiB frame) with a count of what was left out, shown as "N more" under that PC. A PC no longer listed is absent from the next snapshot; a reconnected shell subscribes again and starts from a snapshot.
- Tree: this PC's group first, then each listed PC in list order; a PC that is not connected stays, dimmed, with its state word and the last list the daemon holds (memory only, as today: after a daemon restart it has none until the PC links). With no other PC listed there is no group row and the tree looks as it does today. A remote row takes no drag, rename, start, stop or open; its menu holds only what works (copy mail address).
- Row: 28 high, radius 6, `--row-selected-bg` (picture).
- "Create agent" in the menu creates and starts (`agentClient.spawnAgent`). A refused start marks the created row the same way a refused double-click start does. `agent.new` still registers without starting.

## 7. Screens the picture does not draw

| Screen | Change | Basis | Left as is |
|---|---|---|---|
| Library | three panes on one surface with thin lines; pane widths and splitters as today; rows 36 high, icon 16; search as a pill; column header with one line under it; ⋮ at the row end; centred empty state | US A: bookmarks manager, side panel compact row 36, history 36, Files app header and Quick View | detail pane order (S25 PRD R15, the user's: header, location, one short line, one toggle row, body), drag handle, multi-add popover's behaviour, lock, order of the head (R12) |
| Preset editor | heads and rows on the shared small buttons, chips, sections titled as in US A | US A | row order, drag |
| Chat | user message on its own surface with radius 6; tool rows one quiet line; code block on `--surface-elevated` with radius 6 and the copy button inside; composer field border and radius 8; jump button 24 high, radius 8 | US B: VS Code, Zed | spacing variables, wait strip, queued list behaviour |
| Usage popup | popup frame, colours, 4px bar radius 4, shared buttons | US C: VS Code | **the one aligned table (ADR-0261 d5, the user's own choice; VS Code's block layout is shown to them as an alternative)**, "used" or "left" as today, colour bands |
| Reference graph | node on `--surface-elevated`, thin border, radius 8, controls as ordinary icon buttons | US D: React Flow (its edge colours belong to its #141414 canvas) | edge contrast as before, layout, kind colours, dimming |
| Notices, launch-blocked, error pages | shared parts | picture, BB infobar | band tint shares |

## 8. Pieces

File lists = the inventory (`docs/process/S79-chrome-ui/ui-inventory.md` §9), corrected here.

| Wave | Piece | Contents | Files beyond or unlike the inventory's list |
|---|---|---|---|
| 1 | P1 | tokens, mirrors, hard-coded colours, contrast test | every file whose `--bg-secondary` meant "raised", except P2's files, which P2 moves; `.rich-tint-codex` also overrides `--surface-elevated` |
| 1 | P2 | new shared parts and their strings; `ContextMenu`, `FloatingLayer`, `daemonWait` | new files only besides those |
| 1 | P3 | daemon and native dialog: approval model, optional third answer, switch rule, route | owns `link/peer/commands.rs` and `peer_state.rs` until it lands; + `crates/engram-dashboard-transport/src/iroh.rs` |
| 2 | P2h | `Dialog` on `Modal`, the hold, `ConfirmDialog`; every per-screen hold removed and every test that holds or waits one adapted | all users of `Modal`, `ConfirmDialog`, `moveHold`, incl. `draftSurfaces.test`, `UnsavedDrafts.test`, `RestoreModal` |
| 3 | P4 | settings, PC dialogs, approval popup, leave prompt, General tab | + `layout/types.rs`, `layout/commands.rs`, their tests and binding, `settingsTabs.ts`, help text, `WindowLayout.test`, the leave parts of `draftSurfaces.test` |
| 3 | P5 | preset editor and its popups, agent presets | without `draftSurfaces.test`: P5 keeps the roles, names and test ids it looks for |
| 3 | P6 | library and reference graph | |
| 3 | P7 | title row and gear (R41), notices, launch, usage, chat | + `RichSlot.tsx`, `chat.css`, `StructuredTextView.tsx`, `structuredItems.css`, `ChatRow`, `ToolGroupRow` |
| 4 | P9 | create = start; other PCs' agents: wire, shell, tree | the inventory's P8 and P9 together: both need `AgentList.tsx` |
| 5 | P10 | raw-control test, dead strings and files, conventions docs, tracking | |

Within a wave no file belongs to two pieces except `en.ts` / `ko.ts`: a piece adds keys only under its own prefix. Build, typecheck and the piece's tests are green at the end of each piece. **Gear:** it moves to the right end next to the window number, stays inert under a modal (R15) and its width counts in `minWindowSize`.

## 9. Test plan

- Unit: contrast of tokens in three themes · each part's roles, busy, disabled, hold (first press works after a focus change; a press within 1 s of a dialog that appeared by itself does nothing) · `useSettingSend`: refused, timed out, answers out of order, Enter then blur, leave with an open field, method + field in one patch · switch rule in the daemon for all three callers with and without a named `lan` · hold: minimized window, covered dialog, press begun in the second, new question in a mounted dialog · approval fields per question kind, old shape fallback · agent rows message cut at the limit · create = start, refused start.
- GUI (qa binding): the scenes of the capture script in dark, light and e-ink, compared with the "before" pictures and the picture page. PC-link scenes with made-up data fed to the page only; this PC's switch is never turned on.
- Not run here: two real PCs linked (home only) → `docs/unverified-tests.md`.

## 10. Decisions made here

| # | Decision | Basis | User decides later? |
|---|---|---|---|
| D1 | A General tab with the language | PowerToys | cheap to change |
| D2 | The switch turns Same network on only when no method is on; R31 says always | not adding a method to one the person chose | decision pending: asked in the closing report, tracked |
| D3 | "Not this run" is on the Settings card only, not in the popup | R29, picture; the repeat stays silenceable | cheap to change |
| D4 | Agent rows travel in their own message | approvals must not wait behind a long list | internal |
| D5 | Light theme on Chrome's light values with today's grey title row; e-ink black and white without opacity | US E, F | shown in the closing report |
| D6 | Library rows 36 high | Chrome history and side panel | cheap to change |

## 11. Risks

- The restyle touches most test files; roles and texts are what tests should hold, so tests that look for classes are rewritten, not deleted.
- Denser editors lose rows on screen when rows grow; small variants exist for that.
- Another branch (`v0.5.0/fix/chat-rerender`) works on the chat; its merge may conflict with P7.

## Review record

Passed 2026-12-27 · full (Claude lead + Codex, checked by a third reviewer) · PASS · reviewed version 17796b31.
