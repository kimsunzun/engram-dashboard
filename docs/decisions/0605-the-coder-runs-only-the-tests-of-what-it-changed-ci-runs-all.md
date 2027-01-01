# ADR-0605: The coder runs only the tests of what it changed, CI runs all of them before a master merge, and qa repeats neither

- Status: Accepted (2027-01-01, basis: user decision in conversation + measurement)
- Related: Amends ADR-0544 (decision 5, the Rust tests of the changed crates run locally before a push) · ADR-0232 (docs-only pushes start no CI) · `.claude/skill-bindings/qa.md` · `docs/workflow/branch-commit.md`

## Context
One task ran the same tests up to three times: the coder ran the whole changed crates and the whole frontend suite (often twice), the qa agent ran the same again, and the full CI run before the merge ran everything once more. Measured on 2027-01-01: in S100 about 39 of the coder's 53 minutes were checks; in S103 the qa agent repeated 15,777 tests, about 9 of its 36 minutes, while the full CI run of the same commit was running. The user: 「결국 자기가 추가하거나 수정한 부분만 돌리면 되는거잖아.」

## Decision
1. **The coder builds and runs only the tests of what it added or changed**, once before hand-over and once after each fix, plus the cheap CI checks and the generated-file check of the implement binding. [User]
2. **The reviewer only reads.** [User]
3. **The qa agent does not run those tests again.** It takes the coder's commands and output over and runs them only when that result does not hold (no run, or the files' content hashes differ). Its own work is the app, the tests CI cannot run ("Local lanes"), the mutation check and the result page. [User; the exceptions are Claude's]
4. **The full CI run stays once before every master merge.** It starts together with the task's last qa, so main commits and pushes before that qa. [User: before every merge; starting it with qa is Claude's]
5. **Main does not wait for the CI run.** It goes on with the next ordered work, in another worktree while qa is using this one, and comes back to fix, or to merge once the run has passed and the task's qa is closed (`/engram-implement` flow §4). Nothing that CI looks at is pushed to that branch while the run is going, because a push cancels it. [User; the conditions are Claude's]

## Rejected alternatives
- **The coder runs the whole changed crates once** — everything outside its own change is covered by the full CI run on the same branch anyway. Grounds: user decision.
- **The full run once a day** — only CI runs everything now, so a broken master would reach the other worktrees, and a failure would point at about ten merges (50 in the five days from 2026-12-27). Grounds: repository history; ADR-0544 rejected the nightly run for the same reason.
- **qa repeats the tests as an independent check** — the full CI run is that check. Of 16 companies that publish how their coding agents work, one was found whose checking agent runs the tests again, at the end of a milestone; AWS Kiro's is told to reuse the coder's results and not to run the full suite. Grounds: research of 2027-01-01 (public documents only).

## Rationale
- The full CI run takes about 8 minutes (median of 86 runs) on GitHub's machines, and in S100 and S103 it ended before the qa agent did. It names the failing test, and it runs on the branch before the merge, so the cause is normally in that branch.

## Consequences / invariants
- A change that breaks something outside its own tests shows in the full CI run, later than before. How often that will happen was not measured.
- The full CI run is the only place where all tests run. A merge without its pass has no regression check at all.
- `scripts/affected-tests.mjs` stays as a tool for a wider local run that the user asks for; no step of the flow calls it.
