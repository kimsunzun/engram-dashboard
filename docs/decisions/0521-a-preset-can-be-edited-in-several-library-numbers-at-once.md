# ADR-0521: A preset can be edited in several library numbers at once and the last save wins

- Status: **Superseded by ADR-0522** — convention research found no precedent for independent per-view drafts; the user chose one shared draft per preset. ~~Accepted (2026-12-18, basis: user decision 「아 라이브러리였음 프리셋은 건들지마. 그냥 각각 수정하면되고 각각 정보 보여주면? 그건 편할대로 하고 저장하면 그쪽기준으로 덮고 그냥 루즈하게 하면 될것같음.」)~~
- Related: ADR-0428 (Library{n} uniqueness, `slot.openUnique` — unchanged) · docs/process/S25-preset-library/trd.md §2-4 holds 19, 21 and 23 (closed by this ADR) · docs/process/S25-preset-library/prd-single-instance.md and trd-single-instance.md (withdrawn by this ADR)

## Context
TRD §2-4 hold 23 asked how unsaved drafts behave when one preset is open in two library numbers (possibly in two windows). The user answered 「일단 음.. 프리셋은 창 1개로 제한하는게 좋을것 같은데. 이걸 좀 공용화로 해서 어떤건 1개이고 어떤건 푸는걸 해야될듯? 내말은 같은 프리셋 말하는거 1,2,3,4는 각각 되야지」. Main read it as "one preset is edited in one place app-wide" and drafted a single-instance PRD and TRD (commit 45363619) that grew claims, selection revisions and a detail-only mark and failed six review rounds on ordering cases. Asked again, the user clarified that the restriction meant the library slot only (Library{n} opens once — already built, ADR-0428) and that presets must not be restricted: 「아 라이브러리였음 프리셋은 건들지마. 그냥 각각 수정하면되고 각각 정보 보여주면? 그건 편할대로 하고 저장하면 그쪽기준으로 덮고 그냥 루즈하게 하면 될것같음.」

## Decision
1. No single-instance rule for presets. The same preset can be selected and edited in Library 1–4 at the same time, in any windows; each number shows its own editor and detail.
2. Each library number keeps its own draft (the draft key keeps the library number). [Save] writes that number's draft over the file; the last save wins. Another number still holding an older draft shows the existing "original changed meanwhile" hint (base `rev`, TRD M96) and is not reloaded or blocked.
3. Main decision (user: 「그건 편할대로」): Save All saves every draft in library-number order, so for one preset with two drafts the higher number's draft is what remains (closes hold 19). Discard All discards every draft, other windows included, after its existing confirmation (closes hold 21 with its default).
4. Main decision: the round-4 edge cases of hold 23 (B2 late flush after a move, B3 rename re-key after `library-config-write-failed`, A-B2 flush acknowledging admission) are accepted as known limits; at worst a later save overwrites, which decision 2 already accepts.
5. The single-instance PRD and TRD are withdrawn. Library{n} uniqueness and the existing reveal (`open_unique` → `reveal_slot` → `bring_up`) stay as built.

## Rejected alternatives
- One preset edited in one library number app-wide (the withdrawn single-instance TRD) — rejected directly by the user (「프리셋은 건들지마」); review measured six rounds of ordering defects from the extra state it needs.
- Hold 23 option (b), a draft restricted to the window that opened it with read-only listing elsewhere — weak (narrative); rejected directly by the user in favour of loose, independent editing.
- Hold 19 default, Save All skipping a preset with two drafts — weak (narrative); adds a special case the user asked to avoid (「그냥 루즈하게」).

## Rationale
The user chose the simplest contract: independent editors and last-save-wins, the same rule the TRD already uses for saves (2026-10-31 user decision G53, "the last save wins"). It removes the state that produced the review loop and unblocks the draft pieces held under hold 23.

## Consequences / invariants
- The draft pieces (TRD step 12a (5) and the draft parts of 13 ③) are unblocked and keep the per-number draft key.
- No code may refuse or redirect opening a preset because another library number has it open.
- Library{n} stays unique per number (ADR-0428).
