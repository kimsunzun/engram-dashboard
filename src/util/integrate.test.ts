// ADR-0544: `scripts/integrate.mjs` — what may be merged into master and what stops it — and the path list it reads (`scripts/ci-paths.mjs`).
//   Real git over a temporary origin with two clones (this PC, another PC); `gh` is a fake, and waiting only steps that fake on.
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  mkdtempSync(prefix: string): string
  writeFileSync(path: string, data: string): void
  mkdirSync(path: string, opts: { recursive: boolean }): void
  readFileSync(path: string, enc: string): string
  existsSync(path: string): boolean
  rmSync(path: string, opts: { recursive: boolean; force: boolean; maxRetries: number }): void
  cpSync(from: string, to: string, opts: { recursive: boolean }): void
  tmpdir(): string
  createRequire(filename: string): (id: string) => unknown
}
declare const process: { cwd(): string; env: Record<string, string | undefined> }

const { join } = require('node:path')
const { mkdtempSync, writeFileSync, mkdirSync, readFileSync, existsSync, rmSync, cpSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { createRequire } = require('node:module')

type Result = { status: number | null; out: string; err: string }
type Program = (args: string[]) => Result
type Tools = { git: Program; gh: Program; wait: (ms: number) => void; say: (line: string) => void }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const { main, program } = nodeRequire(join(process.cwd(), 'scripts', 'integrate.mjs')) as {
  main: (argv: string[], tools: Tools) => number
  program: (command: string, options: { cwd: string; env: Record<string, string | undefined> }) => Program
}
const { readPathFilter, isExcluded } = nodeRequire(join(process.cwd(), 'scripts', 'ci-paths.mjs')) as {
  readPathFilter: (yaml: string) => string[]
  isExcluded: (file: string, patterns: string[]) => boolean
}

vi.setConfig({ testTimeout: 120_000, hookTimeout: 120_000 }) // a hang guard: a test starts some dozens of git processes

const TMP = mkdtempSync(join(tmpdir(), 'integrate-'))
afterAll(() => rmSync(TMP, { recursive: true, force: true, maxRetries: 5 }))

// Without the user's git settings, and without the GIT_* variables a hook would hand down (they would point at this repository).
const ENV = {
  ...Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('GIT_'))),
  GIT_CONFIG_NOSYSTEM: '1',
  GIT_CONFIG_GLOBAL: join(TMP, 'no-gitconfig'),
  GIT_AUTHOR_NAME: 'T',
  GIT_AUTHOR_EMAIL: 't@example.invalid',
  GIT_COMMITTER_NAME: 'T',
  GIT_COMMITTER_EMAIL: 't@example.invalid',
}

const WORKFLOW = `on:
  push:
    branches:
      - '**'
    paths:
      # a comment
      - '**'
      - '!docs/**'
      - '!README.md'
      - 'docs/read-by-a-test.md' # read back in
  pull_request:
    paths:
      - 'src/**'
jobs:
`

let dir = ''
let here: Program
let there: Program
let said: string[] = []
let runs: Run[] = []
let ghCalls: string[][] = []
/** What GitHub does with a start: by default it lists a new full run of the branch's commit on origin. */
let onDispatch: (branch: string) => void
let waits = 0
let onWait: (n: number) => void

type Job = { name: string; status: string; conclusion: string }
type Run = { databaseId: number; event: string; headBranch: string; headSha: string; status: string; attempt: number; url: string; jobs: Job[] }

const at = (git: Program, ...args: string[]) => {
  const r = git(args)
  if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${r.err}`)
  return r.out.trim()
}
/** A ref read from its file — no process, there are many of these — or anything else through git. */
const refIn = (folder: string, ref: string) => (existsSync(join(dir, folder, ref)) ? readFileSync(join(dir, folder, ref), 'utf8').trim() : '')
const sha = (name: string) => refIn('here/.git', `refs/heads/${name}`) || refIn('here/.git', `refs/remotes/${name}`) || at(here, 'rev-parse', name)
const onOrigin = (ref: string) => refIn('origin.git', ref)
/** Commits files (`null` = delete) on the branch that is checked out in that clone, and pushes it. */
function commit(clone: 'here' | 'there', files: Record<string, string | null>, push = true) {
  const git = clone === 'here' ? here : there
  for (const [name, text] of Object.entries(files)) {
    const path = join(dir, clone, name)
    if (text === null) rmSync(path, { recursive: false, force: true, maxRetries: 5 })
    else {
      mkdirSync(join(path, '..'), { recursive: true })
      writeFileSync(path, text)
    }
  }
  at(git, 'add', '-A')
  at(git, 'commit', '-q', '-m', 'x')
  if (push) at(git, 'push', '-q', 'origin', 'HEAD')
  return at(git, 'rev-parse', 'HEAD')
}
/** Another PC changes master. */
const masterMoves = (files: Record<string, string | null>) => {
  at(there, 'pull', '-q', 'origin', 'master')
  return commit('there', files)
}

const FULL = 'full suite'
const job = (name: string, conclusion: string): Job => ({ name, conclusion, status: conclusion === '' ? 'in_progress' : 'completed' })
function run(over: Partial<Run>): Run {
  const databaseId = over.databaseId ?? Math.max(100, ...runs.map((r) => r.databaseId)) + 1
  const made = { event: 'workflow_dispatch', headBranch: 'topic', headSha: sha('origin/topic'), status: 'completed', attempt: 1, jobs: [job('gates', 'success'), job(FULL, 'success')], ...over }
  return { ...made, databaseId, url: `https://github.com/me/repo/actions/runs/${databaseId}` }
}
/** Lists a run; returns its id as an argument. */
const listed = (over: Partial<Run> = {}) => {
  runs.unshift(run(over))
  return String(runs[0].databaseId)
}

const ok = (out: string): Result => ({ status: 0, out, err: '' })
const gh: Program = (args) => {
  ghCalls.push(args)
  if (args[args.length - 1] !== 'me/repo') return { status: 1, out: '', err: 'another repository' }
  const flag = (name: string) => args[args.indexOf(name) + 1]
  if (args[0] === 'run' && args[1] === 'list') return ok(JSON.stringify(runs.filter((r) => r.event === flag('-e'))))
  if (args[0] === 'run' && args[1] === 'view') {
    const found = runs.find((r) => String(r.databaseId) === args[2])
    return found ? ok(JSON.stringify(found)) : { status: 1, out: '', err: 'HTTP 404' }
  }
  onDispatch(flag('--ref'))
  return ok('')
}
const tools = (over: Partial<Tools> = {}): Tools => ({
  git: here,
  gh,
  wait: () => onWait(++waits),
  say: (line) => said.push(line),
  ...over,
})
const dispatched = () => ghCalls.filter((c) => c[0] === 'workflow').length

const URL = 'https://github.com/me/repo.git'
/** Works in the three repositories of one folder. The script reads the GitHub name from the configured URL; git itself goes to the folder. */
function enter(folder: string) {
  dir = folder
  const url = `url.${join(dir, 'origin.git').replace(/\\/g, '/')}.insteadOf`
  // Without the automatic maintenance every fetch and push starts two processes less.
  const env = { ...ENV, GIT_CONFIG_COUNT: '2', GIT_CONFIG_KEY_0: url, GIT_CONFIG_VALUE_0: URL, GIT_CONFIG_KEY_1: 'maintenance.auto', GIT_CONFIG_VALUE_1: 'false' }
  here = program('git', { cwd: join(dir, 'here'), env })
  there = program('git', { cwd: join(dir, 'there'), env })
}

const TEMPLATE = join(TMP, 'template')
beforeAll(() => {
  mkdirSync(TEMPLATE, { recursive: true })
  const outside = program('git', { cwd: TEMPLATE, env: ENV })
  at(outside, 'init', '-q', '--template=', '--bare', '-b', 'master', 'origin.git')
  for (const clone of ['there', 'here']) at(outside, 'init', '-q', '--template=', '-b', 'master', clone)
  enter(TEMPLATE)
  for (const git of [here, there]) at(git, 'remote', 'add', 'origin', URL)
  commit('there', { '.github/workflows/ci.yml': WORKFLOW, 'src/a.txt': 'a\n', 'docs/a.md': 'a\n', 'docs/read-by-a-test.md': 'a\n' })
  at(here, 'fetch', '-q', 'origin')
  at(here, 'checkout', '-q', '-b', 'topic', 'origin/master')
  at(here, 'branch', '-q', 'master', 'origin/master')
  commit('here', { 'src/b.txt': 'b\n' })
  writeFileSync(join(dir, 'message.txt'), 'Merge topic\n\n- what it was\n')
})

beforeEach(() => {
  const folder = mkdtempSync(join(TMP, 'case-'))
  cpSync(TEMPLATE, folder, { recursive: true })
  enter(folder)
  said = []
  runs = []
  ghCalls = []
  waits = 0
  onWait = () => {}
  onDispatch = (branch) => runs.unshift(run({ headBranch: branch, headSha: onOrigin(`refs/heads/${branch}`), status: 'queued', jobs: [] }))
})

describe('ci-paths — which changes start no run', () => {
  it('the last matching pattern decides, and the list of ci.yml is readable', () => {
    const patterns = readPathFilter(WORKFLOW)
    expect(patterns).toEqual(['**', '!docs/**', '!README.md', 'docs/read-by-a-test.md'])
    const excluded = ['docs/a.md', 'docs/x/y.md', 'README.md', 'docs/read-by-a-test.md', 'src/README.md', 'xdocs/a.md'].filter((f) => isExcluded(f, patterns))
    expect(excluded).toEqual(['docs/a.md', 'docs/x/y.md', 'README.md'])
    const real = readPathFilter(readFileSync(join(process.cwd(), '.github/workflows/ci.yml'), 'utf8'))
    expect([isExcluded('docs/README.md', real), isExcluded('.claude/skill-bindings/qa.md', real), isExcluded('src/main.tsx', real)]).toEqual([true, false, false])
  })

  it('a list or a pattern of another shape stops it', () => {
    expect(() => readPathFilter('on:\n  push:\n    branches:\n      - x\n')).toThrow('no list on.push.paths')
    expect(() => readPathFilter(WORKFLOW.replace("'!README.md'", "'!*.{md,txt}'"))).toThrow('cannot read this line')
  })
})

describe('integrate start', () => {
  it('waits for the push run, starts the full run and names that new one', () => {
    listed({ headSha: sha('topic') }) // an earlier pass of the same commit
    listed({ event: 'push', headSha: sha('master') })
    onDispatch = () => {}
    onWait = (n) => {
      expect(dispatched()).toBe(n <= 2 ? 0 : 1)
      if (n === 2) listed({ event: 'push' })
      if (n === 4) listed({ status: 'queued', jobs: [] }) // GitHub lists it a while after the start
    }
    expect(main(['start'], tools())).toBe(0)
    expect([waits, dispatched()]).toEqual([4, 1])
    expect(said).toEqual([`full run 104 of topic at ${sha('topic')}`, 'https://github.com/me/repo/actions/runs/104'])
  })

  it('does not wait for a push run when the branch only changed excluded paths since the last one', () => {
    listed({ event: 'push', headSha: sha('topic') })
    commit('here', { 'docs/a.md': 'b\n' })
    expect(main(['start', 'topic'], tools())).toBe(0)
    expect([waits, dispatched()]).toEqual([0, 1])
    expect(said[0]).toContain('no push run to wait for')
  })

  it('a push run that never appears: nothing is started', () => {
    expect(main(['start', 'topic'], tools())).toBe(1)
    expect(said[0]).toContain('no push run of')
    expect(dispatched()).toBe(0)
  })

  it('does not take a run of another commit or another branch for its own', () => {
    listed({ event: 'push' })
    onDispatch = () => {
      listed({ headSha: sha('master') })
      listed({ headBranch: 'other' })
    }
    expect(main(['start', 'topic'], tools())).toBe(1)
    expect(said[0]).toContain('a full run was asked for, but none of')
  })

  it('refuses a branch without origin/master, unpushed or empty, and a stale local master', () => {
    const refusals = (args = ['start', 'topic']) => {
      said = []
      expect(main(args, tools())).toBe(1)
      return said[0]
    }
    expect(refusals(['start', 'master'])).toContain('name the topic branch')
    expect(refusals(['start', 'nowhere'])).toContain('no branch nowhere on origin')
    at(here, 'push', '-q', 'origin', 'master:refs/heads/empty')
    expect(refusals(['start', 'empty'])).toContain('nothing to merge')
    commit('here', { 'src/c.txt': 'c\n' }, false)
    expect(refusals()).toContain('push or pull until they are the same')
    at(here, 'push', '-q', 'origin', 'topic')
    masterMoves({ 'docs/a.md': 'moved\n' })
    expect(refusals()).toContain('local master')
    at(here, 'fetch', '-q', 'origin', 'master:master')
    expect(refusals()).toContain('does not contain origin/master')
    expect(dispatched()).toBe(0)
  })

  it('CI cannot be read: nothing is started', () => {
    expect(main(['start', 'topic'], tools({ gh: (args) => (args[0] === 'run' ? { status: 1, out: '', err: 'HTTP 502' } : gh(args)) }))).toBe(1)
    expect(said[0]).toContain('HTTP 502')
    expect(dispatched()).toBe(0)
  })
})

describe('integrate status', () => {
  const status = (over: Partial<Run>) => {
    said = []
    return [main(['status', listed(over)], tools()), said[1]]
  }

  it('0 = the full suite passed, 1 = it did not, 2 = running', () => {
    expect(status({})).toEqual([0, 'the full suite passed'])
    expect(said[0]).toContain(sha('topic'))
    expect(status({ jobs: [job('rust', 'failure'), job(FULL, 'failure')] })).toEqual([1, 'the full suite did not pass (failed or cancelled: rust, full suite)'])
    expect(status({ jobs: [job('gates', 'success'), job(FULL, 'skipped')] })[0]).toBe(1)
    expect(status({ jobs: [job('gates', 'success')] })[0]).toBe(1)
    expect(status({ status: 'in_progress', attempt: 2, jobs: [job('rust', 'failure'), job(FULL, '')] })).toEqual([2, 'the full suite is still running (failed or cancelled: rust)'])
  })

  it('2 = it cannot tell: an API error, an answer without its parts', () => {
    expect(main(['status', '999'], tools())).toBe(2)
    expect(main(['status', '999'], tools({ gh: () => ok('<html>') }))).toBe(2)
    expect(main(['status', '999'], tools({ gh: () => ok('{}') }))).toBe(2)
    expect(status({ jobs: [] })[0]).toBe(2)
    at(here, 'remote', 'set-url', 'origin', 'https://example.invalid/me/repo')
    expect(main(['status', '999'], tools())).toBe(2)
  })
})

describe('integrate merge', () => {
  const merge = (args: string[], over: Partial<Tools> = {}) => {
    said = []
    return main(['merge', 'topic', '--message', join(dir, 'message.txt'), ...args], tools(over))
  }
  const moved = () => sha('master') !== before || onOrigin('refs/heads/master') !== originBefore
  let before = ''
  let originBefore = ''
  const refused = (args: string[], over: Partial<Tools> = {}) => {
    before = sha('master')
    originBefore = onOrigin('refs/heads/master')
    expect(merge(args, over)).toBe(1)
    expect(moved()).toBe(false)
    return said[0]
  }

  it('merges the tested commit: master first, the tested tree, the message, no working tree touched', () => {
    const id = listed()
    const master = sha('master')
    writeFileSync(join(dir, 'here', 'src', 'b.txt'), 'being edited\n')
    expect(merge(['--run', id])).toBe(0)
    expect(at(here, 'log', '-1', '--format=%P', 'master')).toBe(`${master} ${sha('topic')}`)
    expect(sha('master^{tree}')).toBe(sha('topic^{tree}'))
    expect(at(here, 'log', '-1', '--format=%B', 'master')).toBe('Merge topic\n\n- what it was')
    expect(onOrigin('refs/heads/master')).toBe(sha('master'))
    expect(at(here, 'status', '--porcelain')).toBe('M src/b.txt')
    expect(at(here, 'branch', '--show-current')).toBe('topic')
  })

  it('--dry-run says what it would merge and moves nothing', () => {
    const id = listed()
    before = sha('master')
    originBefore = onOrigin('refs/heads/master')
    expect(merge(['--run', id, '--dry-run'])).toBe(0)
    expect(said[0]).toContain('would merge topic')
    expect(moved()).toBe(false)
  })

  it('takes later commits and a moved master when they are inside the excluded paths', () => {
    const id = listed()
    commit('here', { 'docs/a.md': 'topic\n' })
    const master = masterMoves({ 'README.md': 'master\n' })
    expect(merge(['--run', id])).toBe(0)
    expect(sha('master^1')).toBe(master)
    expect(at(here, 'ls-tree', '-r', '--name-only', 'master').split('\n')).toEqual(expect.arrayContaining(['README.md', 'src/b.txt']))
    expect(at(here, 'show', 'master:docs/a.md')).toBe('topic')
  })

  it('refuses a run without a pass for this branch', () => {
    expect(refused(['--run', '999'])).toContain('cannot be read')
    expect(refused(['--run', listed({ jobs: [job(FULL, 'failure')] })])).toContain('did not pass')
    expect(refused(['--run', listed({ status: 'in_progress', attempt: 2, jobs: [job(FULL, '')] })])).toContain('still running')
    expect(refused(['--run', listed({ headBranch: 'other' })])).toContain('not a full run started on topic')
    expect(refused(['--run', listed({ event: 'push' })])).toContain('not a full run started on topic')
    expect(refused(['--run', listed({ headSha: 'a'.repeat(40) })])).toContain('no longer in this branch')
  })

  it('refuses a branch that changed after the tested commit, a file moved into docs/ and one read back in included', () => {
    const id = listed()
    commit('here', { 'src/a.txt': null, 'docs/moved.md': 'a\n' })
    expect(refused(['--run', id])).toContain('topic changed src/a.txt after the tested commit')
    const next = listed({ headSha: sha('topic') })
    commit('here', { 'docs/read-by-a-test.md': 'b\n' })
    expect(refused(['--run', next])).toContain('docs/read-by-a-test.md')
    commit('here', { 'docs/a.md': 'x\n' }, false)
    expect(refused(['--run', next])).toContain('push or pull until they are the same')
  })

  it('refuses when master moved in a path CI sees, a rename out of src/ included, or conflicts', () => {
    const id = listed()
    masterMoves({ 'docs/a.md': 'master\n' })
    commit('here', { 'docs/a.md': 'topic\n' })
    expect(refused(['--run', id])).toContain('conflicts with master')
    masterMoves({ 'src/a.txt': null, 'docs/moved.md': 'a\n' })
    expect(refused(['--run', id])).toContain('master moved in src/a.txt')
  })

  it('refuses a result that is not the tested tree', () => {
    const id = listed()
    const wrongTree: Program = (args) => (args[0] === 'merge-tree' ? ok(`${sha('master^{tree}')}\n`) : here(args))
    expect(refused(['--run', id], { git: wrongTree })).toContain('not give what was tested')
    masterMoves({ 'docs/a.md': 'master\n' })
    expect(refused(['--run', id], { git: wrongTree })).toContain('not give what was tested')
  })

  it('refuses while master is checked out somewhere, or holds commits origin lacks', () => {
    const id = listed()
    at(here, 'worktree', 'add', '-q', join(dir, 'held'), 'master')
    expect(refused(['--run', id])).toContain('master is checked out in')
    at(here, 'worktree', 'remove', join(dir, 'held'))
    at(here, 'update-ref', 'refs/heads/master', at(here, 'commit-tree', 'master^{tree}', '-p', 'master', '-m', 'local only'))
    expect(refused(['--run', id])).toContain('has commits that origin/master lacks')
  })

  it('a master that another worktree moved in between is not overwritten', () => {
    const id = listed()
    const theirs = at(here, 'commit-tree', 'master^{tree}', '-p', 'master', '-m', 'theirs')
    const git: Program = (args) => {
      if (args[0] === 'update-ref') at(here, 'update-ref', 'refs/heads/master', theirs)
      return here(args)
    }
    expect(merge(['--run', id], { git })).toBe(1)
    expect(said[0]).toContain('local master moved while this ran')
    expect(sha('master')).toBe(theirs)
    expect(onOrigin('refs/heads/master')).toBe(sha('origin/master'))
  })

  it('a push that origin rejects puts local master back', () => {
    const id = listed()
    const master = sha('master')
    let theirs = ''
    const git: Program = (args) => {
      if (args[0] === 'push') theirs = masterMoves({ 'src/c.txt': 'c\n' })
      return here(args)
    }
    expect(merge(['--run', id], { git })).toBe(1)
    expect(said[0]).toMatch(/did not take the push \(.*rejected.*local master is back at/)
    expect([sha('master'), onOrigin('refs/heads/master')]).toEqual([master, theirs])
  })

  it('a push does not take a version tag along', () => {
    const id = listed()
    at(here, 'config', 'push.followTags', 'true')
    at(here, 'tag', '-a', '-m', 'v', 'v1', 'topic')
    expect(merge(['--run', id])).toBe(0)
    expect(onOrigin('refs/tags/v1')).toBe('')
  })

  it('--docs-only: only for a branch whose whole difference is excluded, also when master moved', () => {
    expect(refused(['--docs-only'])).toContain('topic changes src/b.txt, which CI looks at')
    commit('here', { 'src/b.txt': null, 'docs/new.md': 'n\n' })
    const master = masterMoves({ 'src/a.txt': 'master\n' })
    expect(merge(['--docs-only'])).toBe(0)
    expect(sha('master^1')).toBe(master)
    expect(at(here, 'show', 'master:src/a.txt')).toBe('master')
    expect(ghCalls).toEqual([])
  })

  it('refuses a missing or empty message; wrong arguments print the usage', () => {
    const id = listed()
    writeFileSync(join(dir, 'message.txt'), ' \n')
    expect(refused(['--run', id])).toContain('is empty')
    rmSync(join(dir, 'message.txt'), { recursive: false, force: true, maxRetries: 5 })
    expect(refused(['--run', id])).toContain('cannot be read (ENOENT)')
    for (const args of [[], ['--run', id, '--docs-only'], ['--run', 'x'], ['--docs-only', '--force']]) {
      expect(merge(args)).toBe(2)
      expect(said[0]).toContain('usage:')
    }
  })
})
