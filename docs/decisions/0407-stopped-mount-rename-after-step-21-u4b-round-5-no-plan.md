# ADR-0407: Stopped mount rename after step-21 U4b round 5: no plan digest in the stop answer, the repeat re-plans what is left and is confirmed again (amends ADR-0400)

- Status: Accepted (2026-11-23, basis: user 2026-11-23 「ㅇㅇ 어쨋든 old new 폴더 바뀌는게 최종이니깐 아직 안된게 가시적으로 보이고 중지됐으면 다시 실행 가능하다는거잖아. 그거 자체가 히스토리니깐. 진행 ㄱㄱ」 after a light convention check (Terraform 「Saved plan is stale」 after a partial apply, VS Code and IntelliJ re-trigger the rename) · step-21 U4b code review round 5 (lead and Codex, must) · user 2026-11-23 「그대로 둬.」 on the review round-6 hold (old tokens pass when the plan of what is left is the confirmed one — T-122))
- Related: Amends ADR-0400 (decision 12 the same call finishes a stopped rename) · ADR-0405 (decision 1 yes pins what the caller saw; decisions 2 and 3 unread references and a lost mount) · ADR-0335 (relink stop rule, no progress record) · step-21 TRD `docs/process/S25-preset-library/trd-library-mounts.md` · Amends ADR-0405 (decision 3 the repeat after a lost-mount stop asks before it finishes)

## Context
ADR-0400 decision 12 said a stopped rename is finished by "the same call", and a stop at the agents step answers the new `root_generation` for the finishing call. Once ADR-0405 decision 1 made a confirmed rename carry `yes` + `root_generation` + `plan_digest`, review round 4 made the stop answer carry the `plan_digest` of what was left, so the repeat finished in one call. Review round 5 found that digest was computed after the rename's hold was released: a preset edit landing in between could add a file referring to the old name, and the repeat would rewrite a file the caller never saw — breaking ADR-0405 decision 1. Computing it inside the hold kept one-call finishing but needed a further rule for a mount lost during the rename.

## Decision
1. **A stop answer carries no plan digest.** A stopped rename answers what it wrote, skipped and where it stopped, with the current status (root generation); nothing in it confirms a later call.
2. **The repeat after a stop is the ordinary call.** It plans from the current files — files already rewritten no longer refer to the old name and drop out — and a plan that needs confirmation (ADR-0405 decisions 1 and 2) is confirmed with that plan's fresh tokens. A call carrying the tokens of the plan confirmed before the stop is judged like any call: it answers `mount-rename-unconfirmed` (or `root-generation-stale` when the generation moved and the plan of what is left needs confirmation) with the plan of what is left — unless that plan is the confirmed one again (every written file came to refer to the old name again; the digest pins paths, not content, as it does without a stop). There is no resume path and no stored progress (ADR-0335): the old name stays registered until the last step, so what is not done stays visible in the files and the same command can be run again in any session or after a restart.
3. ADR-0400 decision 12's "the same call finishes it" now reads: repeating the call answers the plan of what is left, and confirming that plan finishes it. A stop before any write still answers that failure's refusal.

## Rejected alternatives
- **Stop answer carries the digest of what is left, computed after the hold (round-4 fix as built)** — admits a file edited between the hold and the digest into a confirmation the caller never saw. Basis: review round 5 (lead and Codex, must).
- **Compute that digest inside the hold** — keeps one-call finishing, but a mount lost during the rename then needs its own rule (the repeat could finish leaving that mount's files unread without the caller seeing a plan listing them, ADR-0405 decisions 2 and 3); one more exception for a rare path. weak — rejected directly by the user (after the convention check: no surveyed tool carries a resume token across a failure).
- **Raise the root generation when a stop has written files, so tokens confirmed before a stop never pass again** — the generation would also mean "a rename stopped part-way", and the case it closes (every written file edited back to the old name, nothing else changed) touches only files the caller confirmed. rejected directly by the user (review round-6 hold, T-122).
- **A separate repair or resume command** — there is no progress record to repair (ADR-0335); the same rename re-plans from the files. Flyway's `repair` exists because it keeps a failed-migration history table. weak — explained to the user, the user accepted.

## Rationale
- User decision 2026-11-23 quoted in Status.
- Convention check 2026-11-23 (light): Terraform rejects a saved plan after a partial apply ("Saved plan is stale") and a plain re-run re-plans and prompts; VS Code and IntelliJ have no resume and the user re-triggers the rename with a fresh preview; git rebase `--continue` resumes without re-confirming only because the user resolves the half-done state by hand.
- Step-21 U4b review round 5 (lead and Codex, must).

## Consequences / invariants
- `rename.rs`: `RenameAnswer` carries no digest; no digest is computed after the hold. The confirming-call checks of ADR-0405 decision 1 (at the call and inside the hold) are the only confirmation path, first call or repeat.
- Wire: the `library.renameMount` success answer (with `stopped`) has no digest field; the declaration doc and the help say the repeat answers the plan of what is left to confirm.
- A change that lets a call confirmed before a stop rewrite a file after the stop without a fresh confirmation breaks this decision and ADR-0405 decision 1.
