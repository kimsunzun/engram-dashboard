#!/usr/bin/env node
// scripts/integrate.mjs — merges a branch into master after one full CI run, without a checkout (ADR-0544). What it is for and when to use
//   which command: `docs/handbook/branch-commit.md` "Integration".
//
//   node scripts/integrate.mjs start [<branch>]          starts the full run of the branch (default: the current one) and prints its id
//   node scripts/integrate.mjs status <run id>           exit 0 = passed · 1 = failed · 2 = still running, or it cannot tell
//   node scripts/integrate.mjs merge <branch> --run <run id> --message <file> [--dry-run]
//   node scripts/integrate.mjs merge <branch> --docs-only --message <file> [--dry-run]
//
// What holds the merge to the tested commit: every ref is read once, right after a fetch, and only those SHAs are used from then on; the
//   run is named by its id and must have passed for that commit; the resulting tree may differ from the tested one only in paths CI
//   ignores (`ci-paths.mjs`); master moves by compare-and-swap here and without force on origin.
// It never touches a working tree or an index. The commit hooks do not run on the merge commit; `pre-push` does.
// Exit of start and merge: 0 = done, 1 = refused (one sentence says what to do), 2 = wrong arguments.
// Tests: `src/util/integrate.test.ts` (a temporary repository, a fake `gh` through `tools`).
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

import { WORKFLOW, isExcluded, readPathFilter } from './ci-paths.mjs'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const USAGE = `usage: node scripts/integrate.mjs start [<branch>]
       node scripts/integrate.mjs status <run id>
       node scripts/integrate.mjs merge <branch> (--run <run id> | --docs-only) --message <file> [--dry-run]`

const VERDICT_JOB = 'full suite'
const [PASSED, FAILED, UNKNOWN] = [0, 1, 2]
const POLL_MS = 5000
const POLLS = 24 // two minutes

class Refusal extends Error {}
const refuse = (sentence) => {
  throw new Refusal(sentence)
}
const short = (sha) => sha.slice(0, 8)
const some = (files) => `${files.slice(0, 3).join(', ')}${files.length > 3 ? ` and ${files.length - 3} more` : ''}`
/** The telling line of a program's error output, without control characters. */
const reason = (text) => {
  const lines = text.split(/\r?\n/).filter((l) => l.trim() !== '')
  return (lines.find((l) => /rejected|error|fatal/i.test(l)) ?? lines[0] ?? 'no message').replace(/[\x00-\x1f\x7f]/g, ' ').trim()
}

function openRepo({ git }) {
  const read = (...args) => {
    const r = git(args)
    if (r.status !== 0) refuse(`git ${args[0]} failed (${reason(r.err)}): nothing was changed`)
    return r.out
  }
  const rev = (name) => {
    const r = git(['rev-parse', '--verify', '--quiet', name])
    return r.status === 0 ? r.out.trim() : null
  }
  return {
    read,
    rev,
    commit: (name) => rev(`${name}^{commit}`),
    contains(commit, older) {
      const r = git(['merge-base', '--is-ancestor', older, commit])
      if (r.status !== 0 && r.status !== 1) refuse(`git merge-base failed (${reason(r.err)}): nothing was changed`)
      return r.status === 0
    },
    /** The files that differ and that CI does not ignore. `--no-renames`: a file moved from src/ to docs/ is also a file gone from src/. */
    seenByCi: (from, to, patterns) =>
      read('diff-tree', '-r', '--name-only', '--no-renames', '-z', from, to)
        .split('\0')
        .filter((file) => file !== '' && !isExcluded(file, patterns)),
    patterns: (commit) => readPathFilter(read('show', `${commit}:${WORKFLOW}`)),
  }
}

/** Fetches, then reads every ref once. */
function pinRefs(repo, branch) {
  if (branch === 'master') refuse('master is what branches are merged into: name the topic branch')
  repo.read('fetch', '--quiet', 'origin')
  const [master, localMaster] = [repo.commit('refs/remotes/origin/master'), repo.commit('refs/heads/master')]
  if (!master || !localMaster) refuse('master is missing here or on origin: create it with "git fetch origin master:master"')
  const [tip, local] = [repo.commit(`refs/remotes/origin/${branch}`), repo.commit(`refs/heads/${branch}`)]
  if (!tip) refuse(`there is no branch ${branch} on origin: push it, then start again`)
  if (local && local !== tip) refuse(`${branch} is ${short(local)} here and ${short(tip)} on origin: push or pull until they are the same, then start again`)
  if (repo.contains(master, tip)) refuse(`${branch} has nothing that origin/master does not have: there is nothing to merge`)
  return { master, localMaster, tip }
}

function openCi({ gh }, repo) {
  const url = repo.read('config', '--get', 'remote.origin.url').trim()
  const name = url.match(/github\.com[:/]([\w.-]+\/[\w.-]+?)(?:\.git)?\/?$/)?.[1]
  if (!name) refuse('origin is not a GitHub repository: CI cannot be asked')
  const json = (args) => {
    const r = gh([...args, '-R', name])
    if (r.status !== 0) return { error: reason(r.err) }
    try {
      return { value: JSON.parse(r.out) }
    } catch {
      return { error: 'gh did not answer with JSON' }
    }
  }
  return {
    page: `https://github.com/${name}/actions`,
    dispatch: (branch) => gh(['workflow', 'run', 'ci.yml', '--ref', branch, '-R', name]),
    /** The runs of one event on the branch, newest first, or `{ error }`. */
    runs(branch, event) {
      const fields = 'databaseId,event,headBranch,headSha,url'
      const { value, error } = json(['run', 'list', '-w', 'ci.yml', '-b', branch, '-e', event, '-L', '50', '--json', fields])
      if (error || !Array.isArray(value)) return { error: error ?? 'gh did not answer with a list' }
      return { runs: value.filter((r) => r.event === event && r.headBranch === branch).sort((a, b) => b.databaseId - a.databaseId) }
    },
    /** The run's latest attempt with its verdict; `why` completes "the full suite …". */
    run(id) {
      const { value: run, error } = json(['run', 'view', id, '--json', 'attempt,event,headBranch,headSha,jobs,status'])
      if (error) return { verdict: UNKNOWN, why: `cannot be read: ${error}` }
      if (!/^[0-9a-f]{40}$/.test(run?.headSha) || !Array.isArray(run.jobs)) return { verdict: UNKNOWN, why: 'cannot be read: gh left out the commit or the jobs' }
      const broken = run.jobs.filter((j) => ['failure', 'cancelled', 'timed_out'].includes(j.conclusion)).map((j) => j.name)
      const also = broken.length > 0 ? ` (failed or cancelled: ${broken.join(', ')})` : ''
      if (run.status !== 'completed') return { ...run, verdict: UNKNOWN, why: `is still running${also}` }
      const job = run.jobs.find((j) => j.name === VERDICT_JOB)
      if (!job) return { ...run, verdict: run.jobs.length > 0 ? FAILED : UNKNOWN, why: `has no result: the run ended without that job${also}` }
      if (job.conclusion === 'success') return { ...run, verdict: PASSED, why: 'passed' }
      return { ...run, verdict: FAILED, why: job.conclusion === 'skipped' ? 'was skipped: this is not a full run' : `did not pass${also}` }
    },
  }
}

function start(tools, branchName) {
  const repo = openRepo(tools)
  const branch = branchName ?? repo.read('branch', '--show-current').trim()
  if (branch === '') refuse('no branch is checked out here: name the branch to start')
  const { master, localMaster, tip } = pinRefs(repo, branch)
  if (localMaster !== master) refuse(`local master (${short(localMaster)}) is not origin/master (${short(master)}): run "git fetch origin master:master", or push what only it has, then start again`)
  if (!repo.contains(tip, master)) refuse(`${branch} does not contain origin/master: merge origin/master into it, push, then start again`)

  const ci = openCi(tools, repo)
  const list = (event) => {
    const { runs, error } = ci.runs(branch, event)
    return error ? refuse(`the CI runs cannot be read (${error}): nothing was started, try again`) : runs
  }
  /** Asks until `find` returns something; an error counts as "not yet". */
  const poll = (event, find) => {
    for (let i = 0; ; i++) {
      const hit = find(ci.runs(branch, event).runs ?? [])
      if (hit || i === POLLS) return hit
      tools.wait(POLL_MS)
    }
  }

  // The push run first: one that arrives after the dispatch cancels it (one concurrency group per ref).
  const pushes = list('push')
  if (!pushes.some((r) => r.headSha === tip)) {
    const before = pushes.find((r) => repo.commit(r.headSha) && repo.contains(tip, r.headSha))?.headSha ?? master
    if (repo.seenByCi(before, tip, repo.patterns(tip)).length === 0) {
      tools.say(`no push run to wait for: since ${short(before)} the branch changed only paths CI ignores`)
    } else if (!poll('push', (runs) => runs.find((r) => r.headSha === tip))) {
      refuse(`no push run of ${short(tip)} appeared in two minutes, and a late one would cancel the full run: look at ${ci.page}, then start again`)
    }
  }

  const known = new Set(list('workflow_dispatch').map((r) => r.databaseId))
  const sent = ci.dispatch(branch)
  if (sent.status !== 0) refuse(`GitHub did not take the start (${reason(sent.err)}): try again`)
  const run = poll('workflow_dispatch', (runs) => runs.find((r) => !known.has(r.databaseId) && r.headSha === tip))
  if (!run) refuse(`a full run was asked for, but none of ${short(tip)} appeared in two minutes: look at ${ci.page} before you start again`)
  tools.say(`full run ${run.databaseId} of ${branch} at ${tip}`)
  tools.say(run.url)
  return 0
}

function status(tools, id) {
  let run
  try {
    run = openCi(tools, openRepo(tools)).run(id)
  } catch (e) {
    if (!(e instanceof Refusal)) throw e
    run = { verdict: UNKNOWN, why: `cannot be read: ${e.message}` }
  }
  if (run.headSha) tools.say(`run ${id}, attempt ${run.attempt}: ${run.event} of ${run.headBranch} at ${run.headSha}, ${run.status}`)
  tools.say(`the ${VERDICT_JOB} ${run.why}`)
  return run.verdict
}

function merge(tools, { branch, id, message, dryRun }) {
  let text
  try {
    text = readFileSync(message, 'utf8')
  } catch (e) {
    refuse(`the message file cannot be read (${e.code}): write the merge commit's text to it`)
  }
  if (text.trim() === '') refuse(`${message} is empty: write the merge commit's text to it`)

  const repo = openRepo(tools)
  const { master, localMaster, tip } = pinRefs(repo, branch)
  const holder = repo
    .read('worktree', 'list', '--porcelain')
    .split(/\n\n/)
    .find((entry) => /^branch refs\/heads\/master$/m.test(entry))
  if (holder) refuse(`master is checked out in ${holder.match(/^worktree (.*)$/m)[1]}: run "git checkout --detach" there, then merge again`)
  if (!repo.contains(master, localMaster)) refuse(`local master (${short(localMaster)}) has commits that origin/master lacks: push or drop them, then merge again`)

  const base = repo.read('merge-base', master, tip).trim()
  const again = `merge origin/master into ${branch}, push, and start a new full run`
  let tested = master // --docs-only: the branch adds nothing that CI would look at
  let patterns
  if (id === undefined) {
    patterns = repo.patterns(master)
    const seen = repo.seenByCi(base, tip, patterns)
    if (seen.length > 0) refuse(`${branch} changes ${some(seen)}, which CI looks at: start a full run and merge with --run`)
  } else {
    const run = openCi(tools, repo).run(id)
    if (run.verdict !== PASSED) refuse(`run ${id} gives no pass — the ${VERDICT_JOB} ${run.why}: ${run.verdict === UNKNOWN ? 'try again when "status" says it passed' : 'fix it, push, and start a new full run'}`)
    if (run.event !== 'workflow_dispatch' || run.headBranch !== branch) refuse(`run ${id} is a ${run.event} run of ${run.headBranch}, not a full run started on ${branch}: name the id that "start" printed`)
    tested = run.headSha
    if (!repo.commit(tested)) refuse(`the tested commit ${short(tested)} is no longer in this branch's history here: start a new full run`)
    patterns = repo.patterns(tested)
    const after = repo.seenByCi(tested, tip, patterns)
    if (after.length > 0) refuse(`${branch} changed ${some(after)} after the tested commit ${short(tested)}: start a new full run`)
    const moved = repo.seenByCi(base, master, patterns)
    if (moved.length > 0) refuse(`master moved in ${some(moved)} since ${branch} took it in: ${again}`)
  }

  const merged = tools.git(['merge-tree', '--write-tree', '--no-messages', master, tip])
  if (merged.status === 1) refuse(`${branch} conflicts with master: ${again}`)
  if (merged.status !== 0) refuse(`git merge-tree failed (${reason(merged.err)}): nothing was changed`)
  const tree = merged.out.trim()
  const isTested = base === master ? tree === repo.rev(`${tip}^{tree}`) : repo.seenByCi(tested, tree, patterns).length === 0
  if (!isTested) refuse(`the merge would not give what was tested: ${again}`)

  const commit = repo.read('commit-tree', tree, '-p', master, '-p', tip, '-F', message).trim()
  const what = `${branch} at ${short(tip)} into master ${short(master)} = ${commit}`
  if (dryRun) {
    tools.say(`would merge ${what}; no ref was moved`)
    return 0
  }
  const swap = tools.git(['update-ref', '-m', `merge ${branch}`, 'refs/heads/master', commit, localMaster])
  if (swap.status !== 0) refuse(`local master moved while this ran (${reason(swap.err)}): start again`)
  // --no-follow-tags: a pushed `v*` tag publishes a release.
  const push = tools.git(['push', '--no-follow-tags', 'origin', `${commit}:refs/heads/master`])
  if (push.status !== 0) {
    const back = tools.git(['update-ref', '-m', 'push refused', 'refs/heads/master', localMaster, commit])
    const now = back.status === 0 ? `local master is back at ${short(localMaster)}` : `local master could not be put back to ${localMaster} (${reason(back.err)})`
    refuse(`origin did not take the push (${reason(push.err)}); ${now}: start again`)
  }
  tools.say(`merged and pushed ${what}`)
  return 0
}

function readMergeArgs(args) {
  const asked = {}
  const rest = [...args]
  while (rest.length > 0) {
    const arg = rest.shift()
    if (arg === '--dry-run') asked.dryRun = true
    else if (arg === '--docs-only') asked.docsOnly = true
    else if (arg === '--run') asked.id = rest.shift() ?? ''
    else if (arg === '--message') asked.message = resolve(rest.shift() ?? '')
    else if (arg.startsWith('-') || asked.branch) return null
    else asked.branch = arg
  }
  const isWhole = asked.branch && asked.message && (asked.docsOnly ? asked.id === undefined : /^\d+$/.test(asked.id))
  return isWhole ? asked : null
}

/** `tools` = `{ git, gh, wait, say }`; `git` and `gh` take arguments and return `{ status, out, err }`. */
export function main([command, ...args], tools) {
  try {
    if (command === 'start' && args.length <= 1 && !args[0]?.startsWith('-')) return start(tools, args[0])
    if (command === 'status' && args.length === 1 && /^\d+$/.test(args[0])) return status(tools, args[0])
    const asked = command === 'merge' ? readMergeArgs(args) : null
    if (asked) return merge(tools, asked)
  } catch (e) {
    if (!(e instanceof Refusal)) throw e
    tools.say(`refused: ${e.message}`)
    return 1
  }
  tools.say(USAGE)
  return 2
}

export function program(command, options) {
  return (args) => {
    const r = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, ...options })
    return { status: r.error ? null : r.status, out: r.stdout ?? '', err: r.error?.message ?? r.stderr }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2), {
    git: program('git', { cwd: ROOT }),
    gh: program('gh', { cwd: ROOT }),
    wait: (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms),
    say: (line) => console.log(line),
  })
}
