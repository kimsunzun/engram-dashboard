# Branch and Commit Procedure

The rules are in `../../CLAUDE.md` 「브랜치·커밋」. This document is the procedure you open when you start a topic (getting `S<n>`) and when you integrate.

## Starting a topic — getting `S<n>`

- When you cut your own topic branch, you get a number. Use that number together in the commit prefix · the work folder `docs/process/S<n>-<슬러그>/`.
- How to pick = after `git fetch`, take the largest integer n across all refs and use n + 1. Sources = `S<n>:` commit titles · `docs/process/S*` folder names · the frozen step-log headings (old numbers only) — the three lines below, in that order. Looking only at the current branch gives the same number in different worktrees. n is the integer part (`S20.19` = 20).
  ```bash
  git log --all --format=%s | grep -oE '^S[0-9]+' | tr -d S | sort -n | tail -1
  git log --all --name-only --format= -- docs/process | grep -oE 'docs/process/S[0-9]+' | tr -dc '0-9\n' | sort -n | tail -1
  for r in $(git for-each-ref --format='%(refname)' refs/heads refs/remotes); do MSYS_NO_PATHCONV=1 git show "$r:docs/process/step-log.md" 2>/dev/null | grep -oE '^## S[0-9]+'; done | tr -dc '0-9\n' | sort -n | tail -1
  ```
- Once you have it, commit and push the new work folder's `README.md` right away to claim it (git does not carry empty folders).
- Step numbers inside a topic (`S<n>.<m>`, stage names) continue from that topic's `README.md` TRD list and its `S<n>:` commit titles — not from the step-log.
- Small commits on a miscellany branch (`v<다음 릴리스>/chore/misc`) do not get a new number — use the number that branch has been using, and for a newly cut miscellany branch use the largest number at that time (until `docs/tracking.md` T-69 decides).
- When work that was going on in a miscellany branch grows into a topic, split it off into its own branch at that point and get a number.
- Do not rename existing `docs/process/S21-*` folders — code comments and handoff records point to those paths.

## Adding a tracking item — getting `T<n>`

- Same rule as `S<n>` (decided 2026-12-04, T-159): after `git fetch`, take the largest `T-<n>` across all refs' `docs/tracking.md` and `docs/tracking-archive.md` and use n + 1. Looking only at the current branch gives the same number on two branches. If two branches still collide at a merge, master's item keeps the number.
  ```bash
  for r in $(git for-each-ref --format='%(refname)' refs/heads refs/remotes); do for f in docs/tracking.md docs/tracking-archive.md; do MSYS_NO_PATHCONV=1 git show "$r:$f" 2>/dev/null; done; done | grep -oE 'T-[0-9]+' | tr -d T- | sort -n | tail -1
  ```

## Integration — push → full CI run → `--no-ff` merge

An ordinary push runs only the gates and the frontend checks. The full suite runs once, right before the merge, and only its pass is merged (ADR-0544). `scripts/integrate.mjs` does both ends; a refusal is one sentence that says what to do.

1. Merge origin/master into the branch if it is not in there. Push.
2. `node scripts/integrate.mjs start` — starts the full run of the branch and prints its run id. It can wait a little over two minutes for the push run first.
   - **Do not wait for the run.** Right after `start`, leave this in the background; its end is the report (rc 0 = passed, 1 = failed, 2 = still not known after 30 minutes):
     ```bash
     i=0; while node scripts/integrate.mjs status <run id>; rc=$?; [ $rc -eq 2 ] && [ $i -lt 60 ]; do i=$((i+1)); sleep 30; done; echo "rc=$rc"
     ```
   - Meanwhile go on with the next ordered work on another branch — in another worktree while qa is using this one. On this branch push nothing that CI looks at: it cancels the run, and `merge` refuses files changed after the tested commit.
   - **Merge when the run has passed and the task's qa is closed (`/engram-implement` flow §4)** — the script checks only the run. `merge` touches no working tree, so call it from wherever you are.
3. `node scripts/integrate.mjs status <run id>` — exit 0 = passed · 1 = failed · 2 = still running, or it cannot tell (an API error is never a verdict).
4. `node scripts/integrate.mjs merge <branch> --run <run id> --message <file>` — merges and pushes master. With `--dry-run` it stops before master moves. If it was interrupted or cannot tell, run the same command again.

- The message file = the merge commit's title and body. List as items what went into the merge — it is this body, not the branch name, that records 「그 덩어리가 무슨 작업이었나」 (what work that chunk was).
- Do not delete merged branches.

### What the script holds, and why

- **The new run, by its id.** A run of the same commit can already exist, passed or failed. `start` first waits for the push run of that commit, because one that arrives later cancels the full run, and names the run that appeared after its own start. GitHub starts no push run for some pushes (an amended message); then the full run starts anyway.
- **One set of commits from the check to the push.** Several PCs and worktrees push. The script fetches, reads every ref once and works with those SHAs; the tree it merges must be the tested one, except for paths CI ignores.
- **Changes after the test only in paths CI ignores.** The list = `on.push.paths` in `.github/workflows/ci.yml` (ADR-0232), applied in its order; a file moved out of `src/` into `docs/` counts as a change in `src/`. The same rule covers a master that moved during the run.
- **Always a merge commit, master as its first parent** — the chunk boundary stays in the graph and `--first-parent` follows master.
- **Nobody's master is overwritten.** Origin's master moves first, without force, and local master after it, only from the value that was read. So nothing has to be taken back when origin refuses, and a stop in between leaves only local master behind.
- **No checkout.** No working tree is touched, so the commit hooks do not run on the merge commit (`pre-push` does). It refuses while a worktree has master checked out — holding it keeps the others from integrating.

Do not judge a run by its own `conclusion`, by a green push run or by `gh run watch`: skipped jobs leave a run at `success`.

### Merging without a full run

- **A branch that changes only paths CI ignores** — `merge <branch> --docs-only --message <file>`. The script measures it; do not decide 「문서만 고쳤다」 ("I only changed docs") from memory.
- **A local run never authorizes a master merge**, not even every CI job run by hand (`.claude/skill-bindings/qa-verify.md`): it measures one PC and its working tree, not a commit. If CI cannot be used, ask the user.
