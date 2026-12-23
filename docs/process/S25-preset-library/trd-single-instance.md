# TRD — One place app-wide (single-instance open)

> **Withdrawn 2026-12-18 (ADR-0521)** — the user's restriction meant the library slot only (Library{n} opens once, already built — ADR-0428); presets are not restricted to one number: every number showing a preset edits its one shared draft (ADR-0522, which replaced ADR-0521). Kept for history; do not implement.

| Field | Value |
|---|---|
| **Status** | **Draft r6 — 2026-12-17 · written against `5b8aa3e0` · review rounds 1–5 and main's re-brief A–E applied; r6 = round-5 rules: a non-explicit write onto a held path keeps its real kinds and gets a `detail_only` mark instead; a claim never sticks (any failed kind read drops it, a repeated explicit open re-reads); the claim / holder check applies only to preset candidates · canonical ADR: none yet — the decisions of §3 and §10 that later work relies on (the table, the derived editor, step vs explicit, `detail_only`, the claim, the selection revision) go into one new ADR after the PRD+TRD review and before coding (implement binding); builds on ADR-0428 · ADR-0493 · ADR-0299 · ADR-0447** |
| PRD | `prd-single-instance.md` |
| Research | `docs/research/reopen-focus-existing-item-2026-12-17.md` (cited as "research §C n" = its Conclusion item n) |
| Parent | `trd.md` §5-4 12a (1)·(3) (`Library{n}` uniqueness · `slot.openUnique`) and §2-4 holds 19 · 21 · 23 |

## 1. Scope and relation to the PRD

This TRD covers PRD R1–R15. The user decisions it implements are quoted in PRD §1 and are settled:
「일단 음.. 프리셋은 창 1개로 제한하는게 좋을것 같은데. 이걸 좀 공용화로 해서 어떤건 1개이고 어떤건 푸는걸 해야될듯? 내말은 같은 프리셋 말하는거 1,2,3,4는 각각 되야지」 · 「포커스가 가는게 맞아 보이는데? … 알림은 아닌것같고.」 · 「어쨋든 공용기능이니깐 다른데도 쓸 수 있도록 공용화하고」 · 「알아서 구현까지 진행해.」

Not covered until the user answers F2: the agent preset slot. The recorded decision of 2026-10-15 (`.claude/handoff/attachments/20261012-preset-decisions.md` line 163) is "if one is already open it may simply open ANOTHER one (no dedupe — 「유저들이 알아서」)"; `agentPresets.open` keeps that.

## 2. What exists today (code read at `5b8aa3e0`)

- **Two places for one preset.** A library slot's edit area is not a slot kind: `LibrarySlot.tsx` `RightPane` renders `PresetEditor` when the number's view state has exactly one selected path and `selection_kinds == ['preset']`. Selection lives per number in the shell (`layout/library_view.rs` `LibraryViewState.selection` · `selection_kinds`, written by `libraryView.select` and `libraryView.reveal`). Nothing stops two numbers selecting the same preset.
- **Every list step is a select.** `LibraryListPane.tsx` `selectTo` serves a plain click, arrow keys, Home / End and Shift ranges; Ctrl-click toggles through the same `select`. Each one sends `libraryView.select` with the kinds the list knows, so a step onto a preset sends `([p], ['preset'])` exactly like a click. Enter and a double-click on a preset row do nothing today (`listRows.ts` `doubleClickAction` → `null` for `Preset`).
- **A path-only open lands on the detail.** `libraryView.reveal` sets the selection to `[p]` and empties the kinds ("the shell does not read files", `library_view.rs`), so `RightPane` shows the detail until the user selects the row again (`LibrarySlot.tsx` comment above `RightPane`). This is a lasting state, not a moment.
- **Every select call site in the list** (`LibraryListPane.tsx`): the `select` helper; `selectTo` (plain click, arrow keys, Home / End, Shift range); Ctrl-click toggle; the selection of a newly made item (after `library.newFile` / `newFolder`); the rename re-key; a right-click on an unselected row (before its menu opens); Ctrl+A; a click on empty space (`select([])`). All go through `libraryActions.select(paths, kinds)`.
- **The list reads a filtered listing** (`useLibraryList(folder, term, filterWireKinds(view.filter))`), so a path outside the filter is not in it.
- **The daemon answers one path's kind, unfiltered**: `library.read {path}` → `row` (its `ListRow`, kind included) or `NOT_FOUND` `not-found` when the item or its file is gone.
- **Library notices carry one global revision** (`Panels::notice_rev`, raised by every view / selection / collapse notice); `change_view` answers no news when the saved state and the history are unchanged. `library-view:updated` is one stream per number and reaches only the windows showing that number (`libraryViewStore.ts` head).
- **Window numbers are reused**: a new pop-out takes the smallest free number (`numbering.rs` `smallest_free`), so window-number order is not creation order.
- **`libraryView.reveal` already opens a closed number** (in the first empty area of main's visible tab) and selects the path — one call.
- **`LibraryViewRow.open`** already means "an area shows the number now".
- **The list keeps a pending selection.** `pending.current` is set by every `select` and cleared only when `view.selection` changes (or on a failed write); `currentSelection()` and the rename re-key read it.
- **Rename re-key.** After `library.rename` the list sends `select([renamed])` when the renamed item was the selection. The shell hears no file operation itself (rename, move, delete and overwrite go to the daemon).
- **Existing uniqueness = `Library{n}` only**, in three places: `ViewManager::set_slot_content` refuses `LayoutError::LibraryHeld`; restore folds repeats (`fold_repeated_libraries`, from `state/convert.rs`); the pop-out move revalidates in phase C (`apply::move_slot`). `manager.rs` header invariant 6 states it.
- **The reveal already exists and is shared.** `apply::open_unique` → `same_content_slot` → `reveal_slot` (`switch_tab` if the tab is hidden, `set_focused_slot`, `touch_slot`) → `finish_reveal` (notices, then `WindowAction::Raise`). `window_ctl::bring_up`: `raise_without_activation` → `show` if hidden → `unminimize` if minimized → `apply_deferred` → `set_focus` only when `foreground_is_ours()`. No monitor move, no flash. This is what the user and research §C1–C5 ask for; this piece routes the preset editor through it.
- **Layout notices already pull library news.** The Tauri layout-events adapter (`commands/layout.rs`) calls `commands::library_view::publish_selection` after each layout notice, because opening, closing or moving a library slot changes the selection summary.
- **What is not there**: no keyboard-focus move after a reveal (only the ring, `LayoutLeaf.tsx`); no handling of a zero-size slot (research §C9).

## 3. Module boundary and data shape

### 3-1. One facility, in the shell (R1 · R13)

New file `src-tauri/src/layout/unique.rs` — the only place that answers "is this kind one-place app-wide, and who holds this key". Under the layout lock like every `ViewManager` method. The webview has no copy of the table (R1).

```rust
/// What may be open in only one place app-wide — kind + key.
pub enum OpenKey {
    Library(u8),          // the number (1–4)
    PresetEditor(String), // the preset's virtual path (`<mount>/…`)
}

/// The table: one row per slot kind (an exhaustive match on SlotContent, so a new kind cannot compile without a row — R13).
/// Some(key) = one place app-wide; None = several places allowed.
pub fn slot_key(content: &SlotContent) -> Option<OpenKey>;
//   Library{n} → Library(n)
//   AgentPresets → None (off until the user answers F2 — 「유저들이 알아서」, memo line 163)
//   Agent · AgentList · Usage · ReferenceGraph · Settings · Empty → None

pub struct Holder { pub window: WindowLabel, pub view: ViewId, pub slot: Uuid, pub number: Option<u8> }

impl ViewManager {
    /// The live holder of `key` (a slot in a window, any tab), skipping `except` (a slot). Library keys go through the
    /// find-and-focus candidate core (`candidates`); PresetEditor = the live library slot of the number that derives `editing` on that path (§3-2).
    pub fn holder_of(&self, key: &OpenKey, except: Option<Uuid>) -> Option<Holder>;
    /// Restore's fold over every slot key (replaces `fold_repeated_libraries`); the restored open numbers are then stamped in window order (§3-2).
    pub(crate) fn fold_repeated_keys(&mut self) -> Vec<Folded>;
}
```

- `library_holder` becomes a thin call of `holder_of(Library(n))` or its callers move (`library_view.rs` `closed_library_number` · `library_slot`, `commands.rs`).
- `LayoutError::LibraryHeld { number, slot }` becomes `LayoutError::Held { key: OpenKey, slot }`; the message names the command that shows the holder (`libraryView.open n`).
- `same_content_slot` (`slot.openUnique`'s per-call "reveal if open", for every kind) stays as it is; the table is the stronger, always-on rule.
- `manager.rs` header invariant 6 is rewritten from "one holder per library number" to "one holder per `OpenKey` (`unique.rs`)", naming the enforcement places (comment, same commit).

### 3-2. The editor role — derived, never stored (R4 · R7–R11)

- **Preset candidate.** A selection of exactly one path `p` is a preset candidate when its kinds are `["preset"]` or unknown (`[]`). A selection whose kinds name a known non-preset kind (instruction, skill, hook, settings, folder, file) is never a candidate: it is never redirected, never marked and never blocked by a claim (round-5 rule 3). Kinds are always stored as given — nothing erases them.
- **Rule.** Number n **edits** `p` iff n is open in a window (any tab — `LibraryViewRow.open`), its selection is exactly `[p]`, and either (kinds `["preset"]` and no `detail_only` mark) or it holds a **claim** on `p`. `editing` is computed whenever rows are built (`library_row`, the notice builder) and by `holder_of(PresetEditor(p))`, under the layout lock; nothing stores it. The writes below keep at most one such number per path; if two ever met the rule, the older `selection_rev` wins (a guard, not a hand-over).
- **`detail_only` (round-5 rule 1).** A per-number memory mark (`Panels`, not saved). A write that is **not an explicit open** — a key step, a range, a Ctrl selection, Ctrl+A, a right-click, the rename re-selection, a new item's selection, a number becoming open, restore — whose selection is a preset candidate `[p]` while another open number edits `p` keeps its real kinds and sets `detail_only`: the number shows `p`'s detail and is never an editor candidate. Any later write of that number clears the mark (and sets it again if the same condition holds). So when the editing number lets go (closes, moves its selection, finds the file gone), **nobody is promoted**; another number takes `p` only through an explicit open — fork F15. The row carries `detail_only`. Everything that reads kinds keeps reading them unchanged — the editor's ⇐ (`AddItemsPopover` `readSelection` / its enabled state, over `library-views:selection`) and the R24 validation — so a preset selected in a `detail_only` number can still be added with ⇐.
- **Explicit open** (`libraryView.select` with `explicit: true`, the default; `libraryView.reveal`) of one path `p` into an **open** number m, when the selection is a preset candidate:
  - an open number k ≠ m edits `p` (kinds or claim — by path) → no write to m; k's slot is revealed (`reveal_slot` + `finish_reveal`); the answer carries `revealed` (`reveal` answers `number` = k, overriding a given `number`);
  - m itself edits `p` with kinds `["preset"]` → no-op (kinds and `selection_rev` kept — re-brief D); m's slot is shown;
  - m holds a claim on `p`, or m's selection is `[p]` with unknown kinds and no claim (e.g. restored that way, or a dropped claim) → **re-claim**: a new `selection_rev`, so the slot runs the kind read again (round-5 rule 2);
  - otherwise the selection is written; with kinds `["preset"]` m edits `p` at once; with unknown kinds (a path-only open — `reveal`, or an LLM select without kinds) m gets a **claim** on `p`.
  An explicit write whose kinds name a known non-preset kind is written as is (rule 3).
- **Claim.** A per-number memory flag (`Panels`, not saved) meaning "this explicit open waits for its kind". From the claiming write on, m is `p`'s editor for every check: a concurrent non-explicit preset-candidate write of `p` elsewhere gets `detail_only`; an explicit preset-candidate open elsewhere is redirected to m; a write with a known non-preset kind is unaffected. The row carries `kind_pending: true`; `RightPane` shows the detail until the kind is known. **A claim never sticks** (round-5 rule 2): the kind read ends it every way — `preset` → kinds `["preset"]`, the claim becomes a plain editor; a non-preset kind → kinds `[<kind>]`, claim dropped; not-found **or any other error** → kinds `[]`, claim dropped. Every other write of m clears it too.
- **Into a closed number** (round-4 rule 4 — this branch comes first): `libraryView.select` only stores the selection with its kinds, reveals nothing and makes no claim; `detail_only` is set when it is a preset candidate another open number edits. A closed number edits nothing. When it opens later, the arrival applies the `detail_only` rule again (a number becoming open is not an explicit open).
- **`selection_rev`** — per number, memory only, drawn from one shell-wide counter in `Panels` (values never repeat). It is taken anew on every write that changes that number's selection, kinds, claim or mark, on a re-claim, and when the number becomes open. A write equal to the current state takes nothing (no-op). The row carries it.
- **Restore (round-4 rule 3).** Boot restore (`from_persisted`) and a runtime restore that replaces `Panels` (`adopt_restored`, the `restore.answer` accept) install the saved panels first; then, from the **live** counter, each restored open number is stamped in window order (window number → tab row → tree preorder — `target::windows_in_order`) and the `detail_only` rule is applied in that order: the first that names `p` with kinds `["preset"]` edits it, later preset candidates get the mark. Stamps, marks and claims are never imported from the temporary model or the file. A restored `[p]` with unknown kinds (a claim is not saved) shows its detail and is completed on its first explicit open (re-claim). One log line at info when a later number got the mark.
- **Compare-and-set** — `libraryView.select` gains `if_selection_rev: Option<u64>`: when given, the write applies only if the number's `selection_rev` still equals it; otherwise nothing changes and the answer is `applied: false` with the current row — not an error; the caller drops its follow-up. A revision, not the selection value, so `p → q → p` is told apart (re-brief C). Every select the screen sends after waiting carries it (§3-2a).
- **Kind completion (R10)** — in `LibrarySlot`, only for a claim (`kind_pending`), once per (path, `selection_rev`): the slot reads `library.read {path}` (no `text`, unfiltered) and sends `select {paths: [p], kinds: [<row kind as a selection kind>] (or [] on any error), explicit: false, if_selection_rev: <the rev it read>}` — ending the claim as above. A number without a claim is never completed.
- **Rename / move / overwrite (R11)** — the shell hears no file operation; the role follows the selection writes after one:
  - the screen's re-key `select([renamed], explicit: false, if_selection_rev)` is non-explicit: when the new path is already edited elsewhere (an overwrite of `q` by `p` while Library 2 edits `q`), it keeps its kinds and gets `detail_only` — Library 2 keeps `q`, the renaming number shows its detail;
  - an operation by the LLM, another window or the outside leaves selections on their old paths; the number on the gone path follows the deleted rule, the number on the overwritten path stays its editor and re-reads it (existing `library-changed` re-read).
- **Deleted** — when the editing number's `PresetEditor` reads its preset gone (`preset.get` not-found, first read or a `library-changed` re-read), the slot sends `select {paths: [p], kinds: [], explicit: false, if_selection_rev}`: the selection stays (the detail shows the not-found state) and the role is gone. Other numbers on `p` carry `detail_only`, so nobody takes it. The coder confirms the editor's not-found signal in `PresetEditor`.
- **Notices — all four rows at once** (re-brief B): `library-view:updated` becomes `{revision, rows: [LibraryViewRow; 4]}`, sent to **every** window (the rows are small). It goes out after every `libraryView.*` write that changed anything, and after every layout notice when the four rows differ from the last ones told (`Panels` keeps them, as `told_selection` does for the selection summary) — the layout-events adapter in `commands/layout.rs` already calls `publish_selection` there and also calls the new `publish_views`. `libraryViewStore.ts` drops its per-number revision streams for one revision.
- Unchanged: the private `write_slot_content` stays unchecked (the pop-out's phase A copy — ADR-0428); a pop-out or tab move keeps the number open, so nothing is stamped or changed; `libraryView.back` / `forward` change the folder only.

### 3-2a. Every select the screen sends (no call site inherits the bus default)

`libraryActions.select(paths, kinds, { explicit, ifSelectionRev? })` makes `explicit` a required TypeScript argument, so a new call site cannot fall back to `true` silently.

| Call site | `explicit` | `if_selection_rev` |
|---|---|---|
| plain click on a row (`onRowClick` → `selectTo`, no modifier) | true | — |
| Enter / double-click on a preset row (new — `doubleClickAction` gains it for `Preset`) | true | — |
| arrow keys, Home / End (`moveTo` → `selectTo`) | false | — |
| Shift+click, Shift+arrows (`selectTo` extend) | false | — |
| Ctrl-click toggle | false | — |
| Ctrl+A | false | — |
| right-click on an unselected row (`openRowMenu`) | false | — |
| click on empty space (`select([])`) | false | — |
| selection of a newly made item (after `library.newFile` / `newFolder`) | false | the rev when the gesture started |
| rename re-key (after `library.rename`) | false | the rev when the rename started |
| kind completion of a claim (`LibrarySlot`, after `library.read`) | false | the rev it read |
| not-found release (`PresetEditor` in a library slot) | false | the rev it read |

In-app links (a preset name in the detail pane, an agent preset slot row, a graph node) go through `libraryView.reveal` — explicit by nature.

### 3-3. Where each key is enforced

| Entrance | `Library(n)` | `PresetEditor(p)` (derived) |
|---|---|---|
| Open verbs (`libraryView.open` · `slot.openUnique` · `libraryView.reveal`) | holder → reveal (unchanged path) | `reveal`: editing number → reveal it, no write; else write + claim |
| `libraryView.select` | — | closed number → store only (`detail_only` when held); a known non-preset kind → written as is; open + explicit + edited path → reveal the editor, no write; claiming / unknown-kind `[p]` in m → re-claim; else write (`detail_only` for non-explicit onto a held path; claim for explicit without kinds) if `if_selection_rev` matches |
| `set_slot_content` (invoke · `layout.setSlotContent` · `apply.rs` `set_slot_content(_at)`) | holder elsewhere → `CONFLICT` `Held` (unchanged) | a number becoming open is stamped and the `detail_only` rule applied; rows told after the layout notice |
| slot / window close | — | nothing to do — derived; no promotion |
| restore (`from_persisted` · `adopt_restored` · `restore.answer`) | fold + warning (unchanged) | install panels, then stamp from the live counter and apply the `detail_only` rule in window order |
| Pop-out / tab move (`apply::move_slot` phase C, `dock_tab`) | revalidate (unchanged, now through `holder_of`) | the number stays open — nothing changes |

### 3-4. Wire (bus · invoke · events)

| Command | Change |
|---|---|
| `libraryView.select` | args gain `explicit: Option<bool>` (default `true`) and `if_selection_rev: Option<u64>`; ok gains `applied: bool` and `revealed: Option<{number, window, window_id, view_id, slot_id, pending}>`; doc: "into a closed number it only stores the selection (no reveal); in an open number, one path another number is editing is not selected here — that number is shown instead (`revealed`); `explicit false` selects it here as its detail (`detail_only`, kinds kept); `if_selection_rev` applies the write only while the number's selection_rev is that value (`applied false` otherwise). It does not open a closed number — to open a preset use `libraryView.reveal`." |
| `libraryView.reveal` | answer shape unchanged; doc: "the way to open an item, a preset in its editor, in one call: a preset an open number is editing is shown there (`number` = that one); otherwise the number is opened if needed, the item selected, and a preset's editor opens once the area has read its kind" |
| every `libraryView.*` answer's `state` · `libraryView.get` | row gains `editing: bool`, `detail_only: bool`, `kind_pending: bool` and `selection_rev: u64` (`open` keeps its meaning — the reason the select argument is `explicit`) |
| `library-view:updated` | `{revision, rows}` — all four rows, every window |
| `agentPresets.open` · `layout.setSlotContent` · `slot.openUnique` | unchanged (F2) |
| catalog | `layout/commands.rs` `catalog_version` 35 → next, one bump per landing commit (catalog comment rule); regenerate `bindings/*.ts` and `src/api/libraryScreenCommand.ts` |
| Tauri event `slot-revealed {slot_id}` (only if F1 stays yes) | emitted by `finish_reveal` to the window holding the slot, after the layout notice |

- No new bus command (`llm-command-conventions.md` §1-1: "open preset p" is one existing call — `libraryView.reveal --path p`; nothing advertises `libraryView.select` as an open; §1-4: answers carry where it was shown). Both new select arguments default to the LLM's meaning. `prompts/engram-help.md` lines for `libraryView.select` · `reveal` · `get` are updated.
- No daemon change (`library.read` exists), no `PROTOCOL_VERSION` change.

### 3-5. Frontend

- `LibrarySlot.tsx` `RightPane`: editor iff `view.editing && !view.kind_pending` (its comment rewritten); the kind completion of a claim (§3-2) lives here.
- `libraryViewStore.ts`: one `library-view:updated` stream of four rows; its head comment ("one stream per number", "reaches only windows showing that number") rewritten.
- `libraryActions.ts` `select`: the options of §3-2a; it returns the answer (`applied`, `revealed`, `state`).
- `LibraryListPane.tsx`: each call site of §3-2a passes its class. `pending.current` is cleared when an answer carries `revealed` or `applied: false` (the shell kept another selection, so no `view.selection` change would clear it). The focused row stays where the gesture put it.
- `PresetEditor` (library target only): the not-found release of §3-2.
- *(F1)* A listener for `slot-revealed` in `LibrarySlot` focuses the `PresetEditor` root when `editing`, else the list. Focus moves inside the webview only; the shell's `bring_up` alone decides OS activation (research §C4).
- Nothing in the webview checks uniqueness or infers `editing` (R1).

## 4. Concurrency

- Every check and write runs under one layout lock (`lock_for(state)`), and `editing` is computed under it: of two concurrent explicit opens of one path, the second finds the first's editor or claim and is redirected; a step racing a claim gets `detail_only`.
- The OS raise runs after the lock (`finish_reveal` — unchanged); a raise failure is `ShowSlotError::NotRaised` (state stands, INTERNAL on the bus — unchanged).
- A late follow-up is decided by `if_selection_rev` under the lock: computed before any newer selection write of that number → dropped (`applied: false`).

## 5. Reference line

- `docs/reference/architecture.md` 「Frontend rules」 gains one line: "What may be open in only one place app-wide, and which library number edits a preset (`editing`, derived), is the shell's (`src-tauri/src/layout/unique.rs`); the webview sends the open and follows the answer — it never refuses or redirects an open, or infers the editor, on its own. (ADR-<new>)". The rules inside the shell go in code comments only (`unique.rs` head, `manager.rs` invariant 6, above `set_slot_content`, `move_slot` phase C, the row builder that derives `editing`, the `selection_rev` stamp).
- ADR-0428's touch-point list (the comment above `SlotContent` in `layout/types.rs`) gains "the `unique.rs` table row".

## 6. Risks

- **Kind completion is one daemon read** after a path-only open; the claim holds the path meanwhile and the detail shows; any failed read drops the claim (the number stays on the detail; a click or Enter re-claims and reads again).
- **No hand-over** (F15): when the editing number lets go, a number showing the preset's detail stays on the detail until the user clicks it or presses Enter.
- **Two numbers can show one preset** — one as its editor, the other `detail_only` on its detail with its kinds kept (a step, a reopened number, a rename onto it, restore). By design (R8 · R9).
- **A deleted preset keeps its editor role** until its editor reads it gone; an open of a re-created file at that path in the meantime goes to that number, which re-reads it — one place still.
- **The shell trusts the reported kinds** — an LLM `select` with `kinds: [preset]` on a non-preset path makes that number "edit" it; the editor then shows its read error. Harmless, and the same trust as today.
- **Virtual desktops** — the raise does not switch desktops; whether `set_focus` pulls the user over is not measured (research §C6). Manual row.
- **Zero-size slot** — the layout model can hold a slot of area 0 (`manager.rs` ratio rule ⑤); a reveal focuses it but it stays unseen (F9). A narrow library slot can also draw its detail pane at 0 px (`fitPaneWidths`).

## 7. Test plan

qa binding table: Rust source + frontend + an IPC answer shape change → **full regression + GUI (dark)** per landing commit (`.claude/skill-bindings/qa.md` 「돌릴 것 표」 rows "Rust 소스", "프론트", "Tauri command · IPC 응답 형식").

Shell (`cargo test -p engram-dashboard --test lib_unit` · `--test layout_apply` · `--test layout_commands`):
- table: `slot_key` per kind (on: Library; off: AgentPresets and the rest); `agentPresets.open` twice still gives two slots.
- derived rule: `editing` only for an open number with exactly `[p]` and (kinds `[preset]` without `detail_only`, or a claim); two paths, kinds `[instruction]`, unknown kinds without a claim, or `detail_only` → false; a closed number → false.
- `detail_only` (round-5 rule 1): Library 1 edits `p`; Library 2 steps onto `p` (`explicit: false`, kinds `[preset]`) → stored with kinds `[preset]` and `detail_only`, `editing` false, no reveal, and `library-views:selection` lists Library 2's kinds as `[preset]`; the same for a range, Ctrl, right-click and rename re-key write; Library 2's next write (to `q`) clears the mark.
- no hand-over: then Library 1 closes, or steps to `q`, or releases `p` as not-found → Library 2 keeps `detail_only`, not editing; an explicit select of `[p]` in Library 2 then edits it.
- round-4 ACs: Library 1 edits `p`, Library 2 stepped onto `p`; in Library 1 ↓ to `q` then ↑ back to `p` (both `explicit: false`) → Library 1 edits `p`; in Library 1 click `q` then click `p` (both `explicit: true`) → Library 1 edits `p`, no `Raise`, no tab switch.
- explicit: explicit `[p]` in 2 while 1 edits `p` → 2 unchanged, 1 revealed, `revealed` in the answer; the same with 1 on a hidden tab of another window (`switch_tab` + focused slot + one `Raise` on the fake `WindowControl`); explicit **without kinds** → the same; omitted `explicit` = `true`.
- non-preset kinds (round-5 rule 3): explicit or step `[p]` with kinds `[instruction]` while 1 edits or claims `p` → written as is, no reveal, no mark; a claim on `p` in 3 does not block a skill selection of `p` elsewhere.
- no-op into the holder (D): explicit `[p]` without kinds into 1 while 1 edits `p` with kinds `[preset]` → kinds and `selection_rev` unchanged, 1 still edits, its slot shown.
- claim (round-4 rule 2 · round-5 rule 2): `libraryView.reveal --path p` (unheld) into 3 → 3 `editing`, `kind_pending`; a concurrent step onto `p` in 2 → `detail_only`; an explicit preset-candidate select of `p` in 2 → redirected to 3; completion `preset` → 3 edits, `kind_pending` false; completion `instruction` → kinds `[instruction]`, claim dropped; not-found or a read error (`[]`) → claim dropped, 3 on the detail; a second explicit open of `p` in 3 (claiming or dropped) → re-claim with a new `selection_rev`; a completion with an old `if_selection_rev` → dropped.
- closed number (round-4 rule 4): `select` into closed 3 → stored, no reveal, no claim; with `p` edited by open 1 → stored with its kinds and `detail_only`; opening 3 later with kinds `[preset]` while 1 edits `p` → arrival sets `detail_only`.
- restore (round-4 rule 3): two restored numbers naming `p` with kinds `[preset]` → the first in window order edits, the second has `detail_only` with its kinds kept; the stamps come from the live counter after the panels are installed (above every value before the restore; nothing imported from the temporary model); the same through `adopt_restored`; a restored `[p]` with unknown kinds → detail, and its first explicit open re-claims.
- compare-and-set (C): `if_selection_rev` older than the current → `applied: false`, nothing changed; `p → q → p` with the first `p`'s rev → dropped; matching → applied.
- reveal: `libraryView.reveal --number 3` of an edited path → `number: 1`, `reused`, 3 not opened.
- rename / overwrite: 1 edits `p`, 2 edits `q`; 1's re-key `select([q], explicit: false, if_selection_rev)` → 1 `detail_only` on `q` with kinds kept, 2 still edits `q`.
- notices (B): every `libraryView.*` write and every layout notice that changes a row sends one `library-view:updated` with four rows to every window; an arrival that sets `detail_only` is in it; a layout notice that changes no row sends none.
- concurrency: two threads, explicit opens of `p` in 1 and 2 → exactly one edits, the other is redirected.
- `Library{n}`: the existing tests pass through `holder_of` (no behaviour change).

Frontend (`npm test` · `npx tsc --noEmit`):
- `LibraryListPane`: one test per row of §3-2a — the `explicit` value and `if_selection_rev` each call site sends (right-click on an unselected row → `explicit: false`); a `revealed` or `applied: false` answer clears `pending.current` — a following Ctrl+click builds on the shell's selection.
- `libraryViewStore`: a four-row notice updates every number; an older revision is dropped.
- `LibrarySlot`: `RightPane` editor iff `editing` and not `kind_pending` (kinds `[preset]` with `detail_only` → detail); the completion runs only for `kind_pending`, reads `library.read` once per (path, rev) and sends `[p], [preset], explicit: false, if_selection_rev` — also with the list filter set to instructions; not-found or any read error → sends kinds `[]`; a row without a claim → nothing read or sent.
- `AddItemsPopover` (⇐): a preset selected in a `detail_only` number is offered and added like any other selection (kinds unchanged).
- `PresetEditor` in a library slot: a not-found read sends the release once, with `if_selection_rev`.
- *(F1)* `LibrarySlot` focuses its editor on `slot-revealed` for its own slot id only.

GUI (dark — qa binding 「GUI 실측」; channels per qa-verify):
- G1 (AC1) main with two tabs: Library 1 on the hidden tab editing `p`, Library 2 visible; click `p` in Library 2 → screenshot: tab switched, ring on Library 1, Library 2 unchanged, no band.
- G2 (AC2) Library 1 in a minimized pop-out; click `p` in main's Library 2 → pop-out restored at its old rect (rect read before and after), focused.
- G3 (AC3 · AC8b) arrow keys and a right-click in Library 2 (main) onto `p` edited by Library 1 (pop-out) → detail shown, no window or tab change, `document.activeElement` still in the list (menu open for the right-click); Enter → G1's result.
- G4 (AC4 · AC5 · AC6 · AC8a) through `forward_daemon_command`: the reveal and select answers; a path-only reveal of an unheld preset ending in its editor with Library n's filter on instructions (screenshot); closing Library 1 leaves Library 2 on the detail, a click on `p` in Library 2 then opens the editor (screenshots).
- G6 (AC11 · AC12) in Library 1 editing `p` with Library 2 stepped onto `p`: ↓ / ↑ and click `q` / click `p` in Library 1 → Library 1's editor shows `p`, no window or tab change.
- G5 (AC10, if F1) after G1, keys sent through CDP land in the editor.

`docs/unverified-tests.md` rows added when the unit lands: AC9 (LLM reveal with another app in front raises without taking the foreground); a target pop-out on another virtual desktop; AC7 through the screen's overwrite once the library screen has a move / overwrite gesture (today only the bus has it — the unit test covers the rule).

## 8. What this changes in holds 19 · 21 · 23 (`trd.md` §2-4)

- **Removed by this piece**: two live editors of one preset (hold 23's "second writers") — at most one live number has `editing` on a path.
- **Removed only if the draft key drops the library number** (F3 — asked with hold 23, not coded): hold 19 (Save All when one preset has two drafts) and the `#2`-suffix collisions of §1-9 ⑥ between two numbers. With the key (daemon id, preset path) one preset has one draft; the number that next edits the path (derived) picks it up; the holder window of §1-9 ① is the one `holder_of(PresetEditor)` names.
- **Remains**: hold 21 (Discard All while another window holds a draft open — the holder is still another window, though now found by the shell's lookup); hold 23's round-4 cases B2 (a tab move's flush hand-off), B3 (mount-rename re-key with `library-config-write-failed`) and A-B2 (flush acknowledges admission, not the write).
- Hold 23 option (b) ("restrict a draft to the window that opened it") comes closer to what single-instance already gives, but a moved tab still changes the holder's window.

## 9. Implementation units (sequential — they share `unique.rs` · `manager.rs` · `library_view.rs` · `apply.rs` · `commands.rs`; build + tests green at the end of each)

1. **Facility + `Library` onto it** — `unique.rs` (table, `OpenKey`, `holder_of`, `fold_repeated_keys`), `Held` error, invariant-6 comment, callers of `library_holder` / `fold_repeated_libraries` moved; no behaviour change (existing tests are the net). The ADR is written before this unit.
2. **Preset editor role** — shell: `selection_rev` (one counter; stamped on selection writes, re-claims and on becoming open; restore stamps from the live counter after installing the panels), the `detail_only` mark and the claim flag, `editing` derived in the row builder and `holder_of`, preset candidates only (known non-preset kinds untouched), `select` `explicit` · `if_selection_rev` · `applied` · `revealed` with the closed-number branch first, the path-keyed redirect, the holder no-op and the re-claim, the reveal redirect and claim, the four-row `library-view:updated` with `publish_views`, help text, catalog bump; webview in the same unit (the shell's default `explicit: true` would otherwise redirect plain arrow steps): `RightPane` on `editing` / `kind_pending`, the store's one stream, the §3-2a classes with `explicit` required in `libraryActions`, Enter / double-click, `pending` clear, the claim's kind completion through `library.read` (any error drops it), the editor's not-found release; TS types; tests.
3. **Keyboard focus after a reveal** (F1 default) — `slot-revealed` + the `LibrarySlot` listener + tests + GUI G5. Dropped if the user answers "ring only".
4. **Docs** — `architecture.md` line (§5); `README.md` TRD list gains this file (main, at the solidifying commit).

(The former unit "`AgentPresets` one per agent" is withdrawn until F2 is answered; if the user says yes it comes back as one unit after 2: the table row, `agentPresets.open` through `open_unique` + `reused`, the `set_slot_content` / restore / move coverage, PRD R30 amended.)

## 10. Decisions (fork list)

### Ask without implementing
- **F2** The agent preset slot one per agent — the 2026-10-15 user decision says another may open: "if one is already open it may simply open ANOTHER one (no dedupe — 「유저들이 알아서」)" (memo line 163); the new 「프리셋은 창 1개로 제한하는게 좋을것 같은데」 may or may not cover a slot that edits an agent's attached list. Today's behaviour stays and the table row stays off until the user answers.
- **F3** Hold 23: key a draft by (daemon id, preset path), dropping the library number — default yes (§8). Not coded; the draft pieces stay held until the user answers hold 23.

### Implement the default, ask in the closing report
- **F1 — 결정 대기** Keyboard focus moves into the revealed content (the preset editor) — default yes (research §C7 · §Findings 3: VS Code moves keyboard focus with the revealed editor unless `preserveFocus`). Unit 3; cheap to drop.
- **F13** Only an explicit open redirects — a plain click, Enter, a double-click, a preset link, an LLM / bus `select` or `reveal`; every other select the screen sends (§3-2a) is a step that shows the detail and keeps the focus in the list (main decision; cheap to change — one class per call site). Carried by `libraryView.select`'s `explicit` argument (default `true`), not a second command (`llm-command-conventions.md` §1-1; the LLM's call needs no new word). Named `explicit`, not `open`, because `LibraryViewRow.open` already means "an area shows the number".
- **F15** No hand-over without a gesture: a non-explicit preset-candidate write onto a path another number edits keeps its kinds and gets `detail_only` (round-5 rule 1 — replaces r5's kind erasure), so when the editing number lets go nobody is promoted — the user clicks the row or presses Enter (PRD §5 item 5).

### Main decides
- **F4** The table is code (an exhaustive match), not a user setting — VS Code's `Singleton` / `ForceReveal` capability is per editor type in code (research §Findings 1).
- **F5** Kinds off: `AgentPresets` (F2), `Agent` (invariant 5 — several views of one agent are intended), `AgentList`, `Usage`, `ReferenceGraph` (find-and-focus already routes to the last-touched graph), `Settings` (the ⚙ path already reuses one through `open_settings`). The launch-block window is outside the table.
- **F6** An explicit open of a path edited elsewhere leaves the asking number unchanged and reveals the holder — no `CONFLICT` to the screen or the LLM (user 「포커스가 가는게 맞아 보이는데」; research §C1–C2, §C5). The check is by path for preset candidates (kinds `[preset]` or none), so a select without kinds is covered, and a known non-preset kind is never redirected; when the asking number is the editor, nothing is written and its slot is shown; `libraryView.reveal` with an explicit `number` is overridden by the editor.
- **F7** `editing` is never stored — computed from open + selection + kinds + `detail_only` + claim whenever rows are built (re-brief A); the writes keep it unique; the older `selection_rev` is only a guard. Only preset candidates (kinds `[preset]` or unknown) take part (round-5 rule 3). An explicit select into the number that already edits the path is a no-op (re-brief D); one into a claiming or unknown-kind `[p]` re-claims (round-5 rule 2); `libraryView.select` into a closed number only stores (re-brief E · round-4 rule 4); restore stamps from the live counter after installing the panels, in window order (round-4 rule 3).
- **F8** *(withdrawn in r2 — the agent slots' "Presets" header collapse is one shared, persisted user choice, memo line 203; a reveal does not change it)*.
- **F9** A zero-size slot or a 0-px detail pane is not enlarged by a reveal — the window's size is the user's; no peer resizing a split to reveal was found in the research.
- **F10** No taskbar flash or `requestUserAttention` when the target window cannot be activated (user 「알림은 아닌것같고」; research §C4, Open point 1).
- **F11** No new bus command; the one-call open of a preset is the existing `libraryView.reveal --path` (it already opens a closed number); `libraryView.select` is not advertised as an open (re-brief E). A path-only open claims the path at once and its kind comes from the daemon's unfiltered `library.read {path}`, read by the library slot (rejected: the drawn listing — a filter or search hides the path; the shell asking the daemon — shell handlers run under the layout lock and the shell never reads library files; a `kind` argument on `reveal` — the LLM rarely knows it).
- **F12** `architecture.md` gets one 「Frontend rules」 line (§5); the rest stays in code comments (implement binding 「레퍼런스」).
- **F14** The rename / move / overwrite / delete rule of §3-2: the role follows the selection writes that follow a file operation (the re-key is a new, younger selection; the editor's not-found release drops the kinds); the shell learns no file operation.
- **F16** Every select sent after waiting carries `if_selection_rev` (compare-and-set on the number's selection revision; mismatch = dropped, `applied: false`) — a revision, not the selection value, so `p → q → p` is caught (re-brief C).
- **F18** A claim never sticks: the kind read ends it on every outcome (preset → editor; non-preset, not-found or any error → dropped through `if_selection_rev`); a repeated explicit open re-claims and re-reads (round-5 rule 2).
- **F17** `library-view:updated` carries all four rows to every window after every view write and after every layout notice that changes a row (re-brief B) — no per-number stream or untold set.

## 11. Review log

(none yet)
