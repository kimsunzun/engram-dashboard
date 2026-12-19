# ADR-0522: One shared draft per preset; every library number showing it edits that draft and edits mirror live

- Status: Accepted (2026-12-18, basis: user decision 「일단 수정본 공유?가 일반적인거잖아. 나도 B라고 생각되는데 동기화 구현 관련되서 간단하게 햇을거라는거지 기존 시스템에는」) · partly replaced by ADR-0525 (The mechanism is the TRD)
- Related: Supersedes ADR-0521 · ADR-0428 (Library{n} uniqueness — unchanged) · docs/research/multi-browser-same-asset-editing-2026-12-18.md · docs/process/S25-preset-library/trd.md §2-4 holds 19, 21 and 23 · §1-9 「Edit draft file」 · TRD main decision M96 (base `rev` hint) · Amended by ADR-0525 (The mechanism is the TRD)

## Context
A preset can be selected in several library numbers (Library 1–4, possibly in different windows); each library slot is a master-detail view whose right pane is the preset's editor. ADR-0521 gave each number its own draft with last-save-wins; it was recorded before convention research. The research (docs/research/multi-browser-same-asset-editing-2026-12-18.md) found no app that gives two views of one item separate unsaved buffers and keeps both silently: browser/editor apps keep one editor (Unreal `OpenEditorForAsset`, Godot) or one shared model (VS Code `TextFileEditorModelManager`, JetBrains); master-detail apps keep one draft per item (Bruno `item.draft`, Postman duplicate tab, Joplin). Shown the options, the user chose the shared draft: 「일단 수정본 공유?가 일반적인거잖아. 나도 B라고 생각되는데 동기화 구현 관련되서 간단하게 햇을거라는거지 기존 시스템에는」

## Decision
1. One draft per preset, keyed by (daemon identity, preset path) — the library number is no longer part of the key.
2. Every library number whose selection is that preset shows an editor over the same draft. An edit in any of them appears in all of them, in every window.
3. [Save] in any of them writes the shared draft and clears it everywhere. Discard and Revert act on the shared draft everywhere. Save All and Discard All act on each preset's one draft.
4. The draft has one owner and the views only render it (the Bruno shape — one store, views read it). Same-window views read one store; across windows the shell, which already keeps the persisted draft files, is the owner and relays changes. The mechanism is the TRD's.
5. A change to the file from outside Engram while a draft exists keeps the existing "original changed meanwhile" hint (base `rev`, M96).

## Rejected alternatives
- Independent drafts per number with last-save-wins (ADR-0521) — no precedent found in either research pass (review: research report Conclusions 3 and follow-up 7); rejected directly by the user.
- Independent drafts with a save-time conflict prompt (Postman's guard) — cheaper, but a guard on a divergence the shared draft never creates; weak (narrative); rejected directly by the user.
- One editor per preset app-wide with redirect or placeholder in the second view (withdrawn single-instance TRD) — six review rounds of ordering defects (review); rejected directly by the user (「프리셋은 건들지마」).
- Unreal-style split (library browses, editing in a separate editor slot) — a redesign of the library screen, not a convention fix for our master-detail shape (research follow-up mapping); rejected directly by the user (「우리가 약간 다른게 브라우져에서 편집? 을 하잖아」).

## Rationale
Every surveyed app in our shape lets the item own the unsaved state, not the view (research follow-up Conclusion 2: Bruno code, Postman docs, Joplin). With one draft per preset, "two drafts of one preset" cannot exist, so holds 19 (Save All with two drafts) and 23 (multi-window draft contract edge cases) lose their subject instead of needing rules.

## Consequences / invariants
- The draft key drops the library number (TRD §2-4 F3 direction); persisted draft files are keyed by preset; holds 19, 21 and 23 are re-closed under this ADR.
- No view keeps its own copy of a draft that can diverge; a view's local state is only UI state (scroll, focus, cursor).
- The draft pieces (TRD step 12a (5), the draft parts of 13 ③) are re-specified in the TRD before coding.
- Library{n} stays unique per number (ADR-0428); the single-instance PRD/TRD stay withdrawn.
