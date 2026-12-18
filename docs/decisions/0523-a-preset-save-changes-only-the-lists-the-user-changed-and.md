# ADR-0523: A preset save changes only the lists the user changed and never drops entries the editor cannot show

- Status: Accepted (2026-12-18, basis: user decision 「틀린줄도 놔두고.」 after 「일단 음.. 그게 맞다고 생각되는데 너가 리서치좀 해봐.」)
- Related: Amends ADR-0338 (decision 4 whole list replacement) · ADR-0420 (hooks and folders optional in `preset.save`) · ADR-0358 (keys Engram does not model survive an edit) · docs/research/form-editor-unrepresentable-entries-2026-12-18.md · docs/tracking.md T-217 (2)

## Context
`preset.save` replaces the instructions, skills, settings and presets lists wholesale (ADR-0338 decision 4). A list entry the editor cannot model (problem code `item-shape-invalid`, e.g. a hand-edited mapping where a path is expected) is not a row in the editor, so a save drops it; the editor was built to ask first ("Save and drop N lines this editor cannot show?"). The reader already records such entries (`format/read.rs` `Unmodeled {list, index, line}`, documented "The writer keeps them"), and hooks and folders are already optional in `preset.save` (ADR-0420). Shown the case, the user said the entry must not be overwritten, asked for research (「일단 음.. 그게 맞다고 생각되는데 너가 리서치좀 해봐.」), and after it decided 「틀린줄도 놔두고.」

## Decision
1. `preset.save` takes each of the four lists as optional, like hooks and folders: an omitted list stays exactly as on disk, unmodeled entries included. The editor sends only the lists the user changed.
2. In a list that is sent, unmodeled entries are never dropped: each stays at its original index; the editor's rows fill the other positions in editor order; an entry whose index is past the new end goes to the end, in original order.
3. The "Save and drop N lines" confirm is removed. Unmodeled entries keep showing in the problem list with their line, and fixing them means editing the file.
4. The LLM/CLI `preset.save` follows the same rules (one surface — ADR-0055).

## Rejected alternatives
- Keep the wholesale replacement with a confirm (the built default) — no surveyed form editor drops unrepresentable content after a warning (research Conclusion 4, likely); rejected directly by the user.
- Optional lists only, dropping unmodeled entries in an edited list with a confirm — weak (narrative); rejected directly by the user (「틀린줄도 놔두고.」).
- Refuse to edit a list that holds an unmodeled entry — refusal precedent exists only at file level (VS Code refuses to write settings.json that does not parse; research Conclusion 3); weak (narrative).

## Rationale
Change only what the user changed: VS Code's Settings UI writes one property (`setProperty`), `toml_edit` (behind `cargo add`) aims at "preserving comments, spaces and relative order of items"; whole-file regenerators (Home Assistant UI, Windows Terminal Settings UI) lose content as a reported limitation (research Conclusion 1). Forms hand what they cannot show to the raw editor instead of dropping it (Conclusion 2). Our reader already promises "The writer keeps them".

## Consequences / invariants
- Daemon: `preset.save` distinguishes "list omitted" from "list now empty"; the writer keeps each unmodeled entry's parsed node, not only its position, and re-inserts it per decision 2.
- Editor: dirty tracking per list; the drop-confirm dialog and its strings (en/ko) go.
- `preset.add` / `remove` / `reorder` must keep unmodeled entries too — not checked yet; the TRD confirms it.
