# ADR-0524: Preset editor lock and the ⇐ source - the last selection in any library slot, dimmed when nothing can be added

- Status: Accepted (2026-12-20, basis: user)
- Related: Amends ADR-0493 (the ⇐ source) · amends PRD R24 (S25) · tracking T-217 (4) · research docs/research/ue-use-selected-asset-button-2026-12-20.md

## Context
The preset editor's ⇐ adds the selection of another library slot (PRD R24). Its source was "the library slot focused most recently, excluding the editor's own slot" (ADR-0493 decision 5). The exclusion exists only because the editor sits inside a library slot: clicking the editor focuses its own slot, so without the exclusion ⇐ would always point at the preset being edited. As a result an item in the same list could never be added with ⇐; the user had to open a second library slot.

While reviewing the held ⇐ dimming design (T-222 item 13 ③a), the user asked whether "own slot" is even a meaningful notion: 「일단 자기킨도 포함이란말이 어색한데? 어차피 자기는 안되는거잖아.」, and proposed a way to keep the editor while working elsewhere: 「그거 말고 툴팁으로 띄운다음에 다른곳가서 컨트롤하고 그런 방식도 옵션으로 제공하면 좋으려나?」. The user had already decided on 2026-12-18 that unaddable candidates are blocked up front (T-217 (4): 「음? 처음부터 막는게 좋지 않아? B를 누르게 하는 이유가 뭐야?」), and that rare cases which do not become real bugs are left alone (2026-12-19: 「일단 되게 드문데 그게 실제로 크게 버그로 오지 않으면 그냥 넘기면 되는데?」).

## Decision
1. **Editor lock (user: 「일단 자물쇠 자체는 괜찮은데」).** The library preset editor gets a lock toggle. Locked, the editor stays on its preset while the list selection changes; unlocked, it follows the list selection as today. The cue is the icon only (open / closed padlock). Tooltip: en "Keep this preset in the editor", ko 「이 프리셋 고정」 (both added together — ADR-0372 / 0373).
2. **Placement (user: 「이름 앞에 두는 배치가 맞아보이는데」).** The lock sits at the leading side of the editor head, before the name: `lock · name · ● · Used by N agents … ↶ ↷ Save`. The right group stays the document commands (undo, redo, save).
3. **Lock details (main, from the conventions — cheap to change).** One lock per library number, kept in that number's shell view state with the rest of it and reached by the existing `libraryView.*` command family (LLM path). Unlocking shows the current list selection. If the locked preset is deleted or moved away, the lock is released and the editor follows the list. The agent preset slot and the launch-blocked window have no lock (their target is an agent, not a list selection).
4. **⇐ source (user: 「어쨋든 룰을 그렇게 잡는게 좋을듯.」).** ⇐ takes the selection of the library slot whose selection changed most recently, whichever slot it is. There is no "own slot" exception. With the editor unlocked, its own list's selection is the edited preset, so ⇐ dims by rule 5; locked, the same list can feed ⇐. No library slot with a selection = disabled with the R23 tooltip, as before.
5. **Dimming.** ⇐ is dimmed, with the reason in its tooltip, when nothing in the selection can be added: the edited preset itself, a cycle, a skill-name conflict, already added, or the wrong kind for the section — the same reasons "+" uses (T-217 (4)). When only part of the selection can be added, PRD R24 is unchanged: the addable items go in and a one-line result names the skipped ones.
6. **Rare cases are not handled up front.** If the selection changes at the moment of the press, or the daemon restarts in between, the add goes through the normal path and the problem list shows any ⛔ row afterwards.

## Rejected alternatives
- ⇐ source = the most recently focused other library slot (PRD R24, ADR-0493 decision 5) — needs an own-slot exception that exists only because of our layout; no surveyed tool excludes a panel's own selection (Unity and Maya read one global selection, i.e. the last selection change). weak — rejected directly by the user.
- Lock at the far right after Save — reads as a document command; Unreal's Details panel puts the lock before the name and search, Unity puts it in the window chrome, not in a document toolbar. weak — rejected directly by the user (「좀 쌔하긴 했어」).
- A floating editor window instead of a lock (the user's first idea) — gives the same effect, but the lock is the established form (Unity Inspector, Unreal Details, Blender Properties pin) and smaller. weak — the user chose the lock.
- "Pin" wording and icon (Blender; a Godot proposal argues "Lock" sounds read-only) — the user works in Unreal, where it is a padlock; the tooltip states that the preset stays editable. weak — the user accepted the padlock.
- ⇐ always pressable, unaddable picks shown as ⛔ after the add (today's behaviour) — contradicts the user's up-front rule (T-217 (4)); Unreal's "Use Selected" fails silently and draws complaints. weak — rejected directly by the user.

## Rationale
Research report docs/research/ue-use-selected-asset-button-2026-12-20.md (four rounds, public sources): Unity Inspector lock at the top right of the window, icon changes state (Unity Manual, certain); Unreal Details lock keeps the panel on its actor, listed before the name and search (UE 4.27 docs via search summary, likely); Blender Properties "Toggle Pin ID" in the editor header, unpinning follows the active item again (manual via search summary, likely); Godot PR #109060 (not shipped): unlock returns to the current selection, a deleted target auto-unlocks. Selection source: Unity `Selection` and Maya's selection list are global, so the last selection change wins (certain). No surveyed tool greys a "use selected" button with a reason; greying with a reason here follows our own "+" rule.

## Consequences / invariants
- PRD R24's source clause and ADR-0493 decision 5's last sentence are replaced by decision 4; the rest of R24 (partial adds, agent slot accepts presets only) stands.
- The shell's selection summary must order library numbers by last selection change and carry what the editor needs to compute decision 5 (the selected paths). The find-and-focus recency (focus order) is unchanged for its other callers.
- The S25 TRD (draft pieces, 13 ③a) is revised to this rule before coding; implementation is pending.
- New UI text goes into `src/i18n/en.ts` and `ko.ts` together; the lock is reachable through `libraryView.*` (LLM-first control).
