# UI rules — Engram decisions (engram-dashboard)

**Status:** living document, started 2026-12-19. The UI behaviour Engram settled, one row per rule, with its decision record and how it relates to the researched conventions in `ui-conventions.md` (same, or departs — and why). Add a row whenever a UI rule is settled; a rule that departs from a convention must say why.

| # | Rule | Decided by | Convention | Same / departs |
|---|---|---|---|---|
| R1 | Library{n} opens once app-wide; opening it again reveals the open one (focus, bring its window forward), no notice | ADR-0428; user 「포커스가 가는게 맞아 보이는데? … 알림은 아닌것같고.」 | C1 | same |
| R2 | A preset is not restricted to one library number; every number showing it edits one shared draft per preset (owner = shell) | ADR-0522 | C2 | same. Live mirroring between views is deferred (TRD hold 23 note, 2026-12-18) — until then a second view loads the draft when it opens |
| R3 | The library slot edits in place: list + the selected preset's editor in the right pane (master-detail) | user 「우리가 약간 다른게 브라우져에서 편집? 을 하잖아」 | C3 | departs — asset tools split browser and editor; Engram keeps inline editing; C2 (one shared draft) covers the duplicate-view case instead |
| R4 | Cross-window draft sync, when built: shell owns the draft, whole-draft snapshot per change with `rev`, `edit` and `from`; delivered only to windows showing that preset, not back to the sender; last write wins (rough); draft file on its own ~1 s cadence; no library | user 「일단 동기화는 러프하게 하면 될것같음」 | C4, C5 | same (owner, targeting, cadence); text commit timing = per change |
| R5 | A preset save writes only the lists the user changed and never drops entries the editor cannot show (kept at their index in an edited list); no "drop N lines" confirm | ADR-0523 | C6 | same; keeping bad entries in place inside an edited list has no precedent (our extension) |
| R6 | Undo history spans saves and ends when the editor closes | user 「저장후에 실행 취소 가능.」 (tracking T-217 (1)) | C9 | same (convention unverified) |
| R7 | Quitting the app does not ask (hot exit; ● next start); closing a tab / slot with a draft asks [Save] [Don't save] [Cancel]; discard one = [Revert] without confirm; the tree header 「N unsaved」 list has Save All (no confirm) and Discard All (confirm) | ADR-0338 decision 10; tracking T-217 (5) | C7, C8 | quit = code-editor family (departs from Unreal / asset tools, which ask); the 「N unsaved」 list with Discard All is our combination of known parts |
| R8 | "+" and ⇐ pickers dim candidates that would fail — already added, itself, a cycle, a conflict — with the reason | user 「처음부터 막는게 좋지 않아? B를 누르게 하는 이유가 뭐야?」 (tracking T-217 (4)) | C10 | same (convention unverified) |
| R9 | The built-in folder works like any library folder (edit, new, rename, move, delete to its own trash); the folder itself cannot be removed or renamed | ADR-0520 | — | — |
