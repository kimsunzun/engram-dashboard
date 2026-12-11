# ADR-0500: Preset editor drafts: undo spans saves, one save at a time, the root generation is re-bound on mount changes, and a save that would drop unreadable lines asks first

- Status: Accepted (2026-12-12, basis: main decisions in S25 step 13 ③ — review findings; the user is asked at the closing report)
- Related: ADR-0338 · ADR-0499 · ADR-0498 · ADR-0400

## Context
S25 step 13 ③ built the shared preset editor (`src/components/preset/`) — in-memory edits saved by [Save] through `preset.save` (persisted drafts wait for TRD hold 23). Review found that overlapping saves, mount changes and the daemon's whole-list replacement (ADR-0338 decision 4: a supplied list replaces the file's list, unmodeled entries included) could save the wrong file, lose edits or drop YAML lines silently.

## Decision
1. **Undo spans saves** (VS Code): a save moves the saved marker; undoing back to the saved snapshot clears ●. After an outside change, the marker points at the snapshot equal to the file, else none.
2. **One save at a time**: [Save] and Ctrl+S are off while a save is out; a refusal stays as "Last save failed: …" until a successful save or Dismiss.
3. **The draft carries the library root generation** (`library.status`) of a read sent after that status answer; every new generation re-binds it through a fresh paired `preset.get` (retried on the next library trigger if it fails); Save needs a bound generation; a stale refusal on a dirty draft asks before saving under the current folders.
4. **No silent loss of unreadable lines**: hooks and folders are left out of a save while unchanged (the daemon keeps the file's lists); for the four required lists, a save that would drop lines the editor cannot show first asks through ConfirmDialog, listing them. The daemon-side fix — each list optional in `preset.save` — is held for the user (T-217).
5. **⋮⋮ uses react-dnd 14 with an editor-scoped manager** listening on the editor element (the library tree's react-arborist backend listens on the window); the editor stops its own drag events from reaching the window backend. react-dnd, react-dnd-html5-backend and dnd-core are declared at the versions already locked under react-arborist.

## Rejected alternatives
- Clear undo history on save — undo / redo cover every unsaved edit and VS Code keeps the stack across saves (grounds: review). weak — default, asked at the closing report.
- Handle overlapping saves case by case — three review rounds each found new overlap races (grounds: review).
- Keep unmodeled entries in the draft and send them back — they never reach `preset.get` rows, many have no `PresetEntryArg` shape, and the daemon refuses unknown backend words (grounds: code).
- A plain `DndProvider` — react-dnd 14 shares one manager per window with the tree's, which then cancels the editor's drags (grounds: code, measured in jsdom with real arborist).

## Rationale
Lead review PASS on all pieces after fix rounds; cross-family review left only held items (a repeated "mount generation" pattern, cycle dimming in "+" / ⇐, unmodeled lines appearing after the read). QA: full regression green; mutation on the dirty check and the one-save guard caught; live run E1–E9 — open, edit/undo/save with the drop-lines confirm, card, add / ⇐ / relink, real ⋮⋮ drag in WebView2 and the tag chip by keyboard, folders, the Settings picker, read-only built-in, and a save after a mount change.

## Consequences / invariants
- A host must key the editor by preset path (`PresetEditorProps.path`).
- Unsaved in-memory edits are lost when the editor unmounts (hold 23).
- Every editable editor reads its preset twice on open (the paired read).
