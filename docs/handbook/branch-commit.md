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

- Same rule as `S<n>` (decided 2026-12-04, T-159): after `git fetch`, take the largest `T-<n>` across all refs' `docs/tracking.md` and `docs/tracking-archive.md` and use n + 1. Looking only at the current branch gives the same number on two branches.
  ```bash
  for r in $(git for-each-ref --format='%(refname)' refs/heads refs/remotes); do for f in docs/tracking.md docs/tracking-archive.md; do MSYS_NO_PATHCONV=1 git show "$r:$f" 2>/dev/null; done; done | grep -oE 'T-[0-9]+' | tr -d T- | sort -n | tail -1
  ```

## Integration — push → full CI run → `--no-ff` merge

An ordinary push runs only the gates and the frontend checks. The full suite runs once, right before the merge, and only its pass is merged (ADR-0544).

1. The branch contains master (merge it in if it does not). Push.
2. Start the full run once the push's own run is listed — a push run that arrives later cancels it. If the push changed only excluded paths, no run appears and the loop ends after a minute.
   ```bash
   B='<branch>'; SHA="$(git rev-parse "$B")"
   for i in $(seq 12); do [ "$(gh run list -w ci.yml -c "$SHA" -e push --json databaseId --jq length)" -gt 0 ] && break; sleep 5; done
   gh workflow run ci.yml --ref "$B"
   ```
3. Read the `full suite` job of a `workflow_dispatch` run of that exact SHA. One line `completed success` = pass; anything else, or no line, is not a pass:
   ```bash
   for id in $(gh run list -w ci.yml -c "$SHA" -e workflow_dispatch --json databaseId --jq '.[].databaseId'); do gh run view "$id" --json jobs --jq '.jobs[] | select(.name == "full suite") | "\(.status) \(.conclusion)"'; done
   ```
4. Merge. If master moved since step 1, merge it into the branch and start again — unless `git diff --name-only "$(git merge-base <branch> master)" master` is entirely inside the excluded paths (below).

- Do not judge by a run's own `conclusion` or by a green push run: skipped jobs leave it at `success`. `gh run watch <id>` exits 0 on a failed run unless you pass `--exit-status`.
- A pass counts for its SHA only. A later push to the branch cancels a running full run; start a new one.
- Do not fast-forward — the merge commit leaves the chunk boundary in the graph.
- List as items what went into the merge commit body — it is this body, not the branch name, that records 「그 덩어리가 무슨 작업이었나」 (what work that chunk was).
- Do not delete merged branches.

### Exception: merging without a new full run — a change touching only paths the path filter excludes

The excluded paths = `on.push.paths` in `.github/workflows/ci.yml` (ADR-0232). Do not decide 「문서만 고쳤다」 ("I only changed docs") from memory; measure it as below.

- A branch with no full run at all: `git diff --name-only master...<브랜치>` must be entirely inside the excluded paths.
- Otherwise: the changes after the last SHA whose `full suite` passed (`git diff --name-only <SHA> <브랜치>`) must be entirely inside the excluded paths.
- If the decision is ambiguous, start the full run.

### Merging without a checkout

No worktree keeps master checked out permanently — holding it keeps other worktrees from integrating. If you hold it, let go with `git checkout --detach`.

Capture the old master SHA first (step 3 uses it).

1. `git merge-tree --write-tree master <브랜치>` → the first line is the tree hash. Only exit code 0 is clean — even on a conflict a tree hash is printed, and that tree contains `<<<<<<<` markers. On a conflict, stop and resolve it with a plain `git merge` in a temporary worktree (`git worktree add`).
2. `git commit-tree <트리> -p master -p <브랜치> -F <본문파일>` — the parent order is master first (reversed, `--first-parent` rides the topic).
3. `git update-ref -m "<사유>" refs/heads/master <새 커밋> <옛 master SHA>` — if you leave out the fourth argument (the old SHA), you overwrite a master another worktree moved in the meantime, and someone else's merge disappears.

- Do not `update-ref` while master is checked out — that worktree goes out of sync.
- Check before pushing: are both parents ancestors (`git merge-base --is-ancestor`) · is the first parent the old master (`git rev-list --parents -n1 master` → the second of three tokens) · is the tree the same as the hash from step 1 (`git rev-parse master^{tree}`) · did the actual files get carried (`git ls-tree`).
- This path skips the commit hooks (`pre-commit` · `commit-msg` · `pre-merge-commit`, etc.). The push `pre-push` hook still runs.
