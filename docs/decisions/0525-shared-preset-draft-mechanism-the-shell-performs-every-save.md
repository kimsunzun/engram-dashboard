# ADR-0525: Shared preset draft mechanism - the shell performs every save, structural replies rewrite every draft of the daemon, switching presets does not ask

- Status: Accepted (2026-12-20, basis: user)
- Related: Amends ADR-0338 (same window) · Amends ADR-0522 (The mechanism is the TRD) · amends ADR-0338 decision 10 (switching presets) · tracking T-222 · docs/process/S25-preset-library/trd.md 「12a (5) · 13 ③ — draft pieces」

## Context
ADR-0522 settled one shared draft per preset and left the mechanism to the TRD. Two TRD designs (view leases, view identity, a save actor window) kept producing new review findings of the same kind. The user decided on 2026-12-19/20 to simplify: 「일단 되게 드문데 그게 실제로 크게 버그로 오지 않으면 그냥 넘기면 되는데?」, and then 「그냥 넘어가. … 유저가 인지하는 버그는 왠만하면 그냥 넘어가면될것같아. 지가 2개 들고 왔다갔다 저장하는데 날라갈 수 있다는건 당연 인지하겠지」. The TRD was rewritten to that standard and passed review (lead PASS; codex's last finding is the T-217 (3) relocate limit).

## Decision
1. **The shell performs every save** (main). [Save] in any view, Save All and the close question's [Save] ask the shell, which sends `preset.save` with only the changed top-level fields over its own daemon connection. No view leases, no view identity on saves, no actor window for bulk actions. The draft is stored in the `preset.save` wire shape.
2. **Saves check the daemon, not the mount generation** (main, T-217 (3)). The shell refuses a save when the connected daemon is not the draft's (`daemon-changed`, re-reading an unknown id first). There is no root-generation guard; a viewless Save All first compares the file with the draft's baseline.
3. **Structural replies rewrite every draft of the daemon** (main — amends ADR-0338 decision 8, which applied them to the issuing window's drafts only). Move, rename, relink and delete replies go to one shell operation that rewrites current and baseline (baseline only for files the daemon rewrote), honours folder prefixes, rekeys every affected draft open or not, forgets displaced or deleted drafts after the confirmation names them, and tells every view so undo stacks follow.
4. **Switching presets does not ask** (user, T-217 (5): 「오 괜찮아 보이는데? save 는 그냥 되고 discard는 물어보고 할거임?」 — amends ADR-0338 decision 10). Choosing another preset, a double-click or a link keeps the draft per preset; the close question stays for closing a tab, a slot or a pop-out with a draft.
5. **Rough live mirror** (main, decision pending). Whole-draft snapshot per change, last write wins (ui-rules R4).
6. **Known limits** (user standard above). Losses that only the user's own overlapping actions across two views, or rare timing, can cause are not designed for; the TRD block lists them (e.g. a delete in one window while another edits, a late save landing after a newer one, a mount relocate).

## Rejected alternatives
- View leases and a save actor window (the 2026-12-19 TRD) — every review round added state and found new cases; rejected directly by the user (simplify).
- Root-generation guard on saves — refused routine saves after a daemon restart or a folder add, and guarded the mount-change cases the user chose to leave (T-217 (3): 「고치지 말아」). grounds: review.
- Structural replies applied to the issuing window's drafts only (ADR-0338 decision 8) — a viewless draft or another window's draft kept old paths and later wrote them back. grounds: review.
- Asking on every preset switch (ADR-0338 decision 10) — drafts persist per preset, so there is nothing to lose; rejected directly by the user (T-217 (5)).

## Rationale
docs/research/multi-window-shared-draft-sync-2026-12-18.md (one owner, windows are clients — Tauri, Electron, VS Code); docs/research/unsaved-quit-and-discard-2026-12-19.md (hot exit, Revert). Review record: TRD 「draft pieces」 review-pass line (2026-12-20, full).

## Consequences / invariants
- The shell draft store (src-tauri) owns save, refresh, structural rewrite and persistence; views never call `preset.save` for a library draft.
- The agent crate stays out of the shell (ADR-0270): the shell compares JSON values and knows only the list items' `path` field.
- ADR-0338 decisions 8 and 10 are amended as above; its other decisions stand.
