// ADR-0544: `scripts/integrate.mjs` — what may be merged into master and what stops it — and the path list it reads (`scripts/ci-paths.mjs`).
//   Real git over a temporary origin and a clone; `gh` is a fake, and waiting only steps that fake on. The tests write commits and refs into
//   the two repositories directly: each git process costs up to a tenth of a second. The script's own fetch and push are real.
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
  delimiter: string
}
declare const process: { cwd(): string; execPath: string; env: Record<string, string | undefined> }

const { join, delimiter } = require('node:path')
const { mkdtempSync, writeFileSync, mkdirSync, readFileSync, existsSync, rmSync, cpSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { createRequire } = require('node:module')

type Result = { status: number | null; out: string; err: string }
type Program = (args: string[], input?: string) => Result
type Tools = { git: Program; gh: Program; wait: (ms: number) => void; say: (line: string) => void }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const { main, program, DEADLINE_MS } = nodeRequire(join(process.cwd(), 'scripts', 'integrate.mjs')) as {
  main: (argv: string[], tools: Tools) => number
  program: (command: string, options: { cwd: string; env?: Record<string, string | undefined>; timeout?: number }) => Program
  DEADLINE_MS: Record<string, number>
}
const { readPathFilter, isExcluded } = nodeRequire(join(process.cwd(), 'scripts', 'ci-paths.mjs')) as {
  readPathFilter: (yaml: string) => string[]
  isExcluded: (file: string, patterns: string[]) => boolean
}

vi.setConfig({ testTimeout: 120_000, hookTimeout: 120_000 }) // a hang guard: a test starts some dozens of git processes

const TMP = mkdtempSync(join(tmpdir(), 'integrate-'))
afterAll(() => rmSync(TMP, { recursive: true, force: true, maxRetries: 5 }))

// Without the user's git settings, and without the GIT_* variables a hook would hand down (they would point at this repository).
// The folder of the real git goes first: on Windows the one on PATH is a launcher that starts it, a third of the time of a call.
const GIT_HOME = program('git', { cwd: process.cwd() })(['--exec-path']).out.trim()
const PATH = Object.keys(process.env).find((name) => name.toUpperCase() === 'PATH') ?? 'PATH'
const ENV = {
  ...Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('GIT_'))),
  [PATH]: `${GIT_HOME}${delimiter}${process.env[PATH]}`,
  GIT_CONFIG_NOSYSTEM: '1',
  GIT_CONFIG_GLOBAL: join(TMP, 'no-gitconfig'),
  GIT_AUTHOR_NAME: 'T',
  GIT_AUTHOR_EMAIL: 't@example.invalid',
  GIT_COMMITTER_NAME: 'T',
  GIT_COMMITTER_EMAIL: 't@example.invalid',
}

const WORKFLOW = `name: CI
on:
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
let origin: Program
let said: string[] = []
let runs: Run[] = []
let ghCalls: string[][] = []
/** What GitHub does with a start: by default it lists a new full run of the branch's commit on origin. */
let onDispatch: (branch: string) => void
let waits = 0
let onWait: (n: number) => void

type Job = { name: string; status: string; conclusion: string }
type Run = { databaseId: number; event: string; headBranch: string; headSha: string; status: string; attempt: number; url: string; workflowName: string; jobs: Job[] }

const at = (git: Program, ...args: string[]) => {
  const r = git(args)
  if (r.status !== 0) throw new Error(`git ${args.join(' ')}: ${r.err}`)
  return r.out.trim()
}
/** A ref read from its file — no process, there are many of these — or anything else through git. */
const refIn = (folder: string, ref: string) => (existsSync(join(dir, folder, ref)) ? readFileSync(join(dir, folder, ref), 'utf8').trim() : '')
const sha = (name: string) => refIn('here/.git', `refs/heads/${name}`) || refIn('here/.git', `refs/remotes/${name}`) || at(here, 'rev-parse', name)
const onOrigin = (ref: string) => refIn('origin.git', ref)
const setRef = (folder: string, ref: string, commit: string) => {
  mkdirSync(join(dir, folder, ref, '..'), { recursive: true })
  writeFileSync(join(dir, folder, ref), `${commit}\n`)
}
/** A commit on top of `ref` with these files changed (`null` = deleted), one git process. No working tree takes part. */
function commitOn(git: Program, folder: string, ref: string, files: Record<string, string | null>) {
  const parent = refIn(folder, ref)
  const changes = Object.entries(files).map(([name, text]) => (text === null ? `D ${name}\n` : `M 100644 inline ${name}\ndata ${text.length}\n${text}\n`))
  const stream = `commit ${ref}\ncommitter T <t@example.invalid> 1700000000 +0000\ndata 1\nx\n${parent && `from ${parent}\n`}${changes.join('')}\ndone\n`
  const r = git(['fast-import', '--quiet', '--done'], stream)
  if (r.status !== 0) throw new Error(`git fast-import: ${r.err}`)
  return refIn(folder, ref)
}
/** This PC commits on the topic branch and pushes it. */
function commit(files: Record<string, string | null>, push = true) {
  if (!push) return commitOn(here, 'here/.git', 'refs/heads/topic', files)
  const made = commitOn(origin, 'origin.git', 'refs/heads/topic', files)
  setRef('here/.git', 'refs/heads/topic', made)
  setRef('here/.git', 'refs/remotes/origin/topic', made)
  return made
}
/** Another PC changes master. */
const masterMoves = (files: Record<string, string | null>) => commitOn(origin, 'origin.git', 'refs/heads/master', files)

const FULL = 'full suite'
const job = (name: string, conclusion: string): Job => ({ name, conclusion, status: conclusion === '' ? 'in_progress' : 'completed' })
function run(over: Partial<Run>): Run {
  const databaseId = over.databaseId ?? Math.max(100, ...runs.map((r) => r.databaseId)) + 1
  const made = { event: 'workflow_dispatch', headBranch: 'topic', headSha: sha('origin/topic'), status: 'completed', attempt: 1, workflowName: 'CI', jobs: [job('gates', 'success'), job(FULL, 'success')], ...over }
  return { ...made, databaseId, url: `https://github.com/me/repo/actions/runs/${databaseId}` }
}
/** Lists a run; returns its id as an argument. */
const listed = (over: Partial<Run> = {}) => {
  runs.unshift(run(over))
  return String(runs[0].databaseId)
}

const NO_ANSWER: Result = { status: null, out: '', err: 'no answer in 30 s' }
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
/** Works in the two repositories of one folder. The script reads the GitHub name from the configured URL; git itself goes to the folder. */
function enter(folder: string) {
  dir = folder
  const url = `url.${join(dir, 'origin.git').replace(/\\/g, '/')}.insteadOf`
  // Without the automatic maintenance every fetch and push starts two processes less.
  const env = { ...ENV, GIT_CONFIG_COUNT: '2', GIT_CONFIG_KEY_0: url, GIT_CONFIG_VALUE_0: URL, GIT_CONFIG_KEY_1: 'maintenance.auto', GIT_CONFIG_VALUE_1: 'false' }
  here = program('git', { cwd: join(dir, 'here'), env })
  origin = program('git', { cwd: join(dir, 'origin.git'), env })
}

const TEMPLATE = join(TMP, 'template')
beforeAll(() => {
  mkdirSync(TEMPLATE, { recursive: true })
  const outside = program('git', { cwd: TEMPLATE, env: ENV })
  at(outside, 'init', '-q', '--template=', '--bare', '-b', 'master', 'origin.git')
  at(outside, 'init', '-q', '--template=', '-b', 'master', 'here')
  enter(TEMPLATE)
  at(here, 'remote', 'add', 'origin', URL)
  // One store of objects for what the tests commit; what the script makes stays in the clone until its push.
  mkdirSync(join(dir, 'here/.git/objects/info'), { recursive: true })
  writeFileSync(join(dir, 'here/.git/objects/info/alternates'), '../../../origin.git/objects\n')
  const master = masterMoves({ '.github/workflows/ci.yml': WORKFLOW, 'src/a.txt': 'a\n', 'docs/a.md': 'a\n', 'docs/read-by-a-test.md': 'a\n' })
  for (const ref of ['refs/heads/master', 'refs/remotes/origin/master']) setRef('here/.git', ref, master)
  setRef('origin.git', 'refs/heads/topic', master)
  commit({ 'src/b.txt': 'b\n' })
  at(here, 'checkout', '-q', 'topic')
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
    for (const shape of ["'!*.{md,txt}'", "'!*.md'", "'!src/*'", "'!**/*.md'", "'!docs/**/a.md'", "'!docs/'", "'!/docs/**'", "'!!docs/**'", '!docs/**']) {
      expect(() => readPathFilter(WORKFLOW.replace("'!README.md'", shape)), shape).toThrow('cannot read this line')
    }
  })

  it('a path with unusual characters is never outside `**`', () => {
    const odd = ['src/a\nb.ts', 'src/a b[1].ts', 'src/\xe9.ts', '-x', '.hidden', 'docs\n/a.md']
    expect(odd.filter((f) => isExcluded(f, readPathFilter(WORKFLOW)))).toEqual([])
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
    commit({ 'docs/a.md': 'b\n' })
    expect(main(['start', 'topic'], tools())).toBe(0)
    expect([waits, dispatched()]).toEqual([0, 1])
    expect(said[0]).toContain('no push run to wait for')
  })

  it('a push run that never appears: says so and starts the full run anyway', () => {
    expect(main(['start', 'topic'], tools())).toBe(0)
    expect(said[0]).toContain('starting the full run anyway')
    expect(said[1]).toContain('full run 101 of topic')
    expect([waits, dispatched()]).toEqual([24, 1])
  })

  it('no answer to the start: the list tells whether it was taken', () => {
    listed({ event: 'push' })
    const silent = (isTaken: boolean): Program => (args) => {
      if (args[0] !== 'workflow') return gh(args)
      if (isTaken) gh(args)
      return NO_ANSWER
    }
    expect(main(['start', 'topic'], tools({ gh: silent(true) }))).toBe(0)
    said = []
    expect(main(['start', 'topic'], tools({ gh: silent(false) }))).toBe(1)
    expect(said[0]).toContain('a full run was asked for, but none of')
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
    setRef('origin.git', 'refs/heads/empty', sha('master'))
    expect(refusals(['start', 'empty'])).toContain('nothing to merge')
    commit({ 'src/c.txt': 'c\n' }, false)
    expect(refusals()).toContain('push or pull until they are the same')
    setRef('here/.git', 'refs/heads/topic', sha('origin/topic'))
    const master = masterMoves({ 'docs/a.md': 'moved\n' })
    expect(refusals()).toMatch(/local master .* is behind origin\/master/)
    setRef('here/.git', 'refs/heads/master', master)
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
    expect(status({ workflowName: 'Cross-platform probe' })).toEqual([1, 'the full suite is not in this run: it belongs to the workflow "Cross-platform probe", not to .github/workflows/ci.yml'])
    expect(status({ status: 'in_progress', attempt: 2, jobs: [job('rust', 'failure'), job(FULL, '')] })).toEqual([2, 'the full suite is still running (failed or cancelled: rust)'])
  })

  it('knows ci.yml by the name it has', () => {
    const name = readFileSync(join(process.cwd(), '.github/workflows/ci.yml'), 'utf8').match(/^name: (.*?)\r?$/m)?.[1]
    expect(status({ workflowName: name })[0]).toBe(0)
  })

  it('2 = it cannot tell: an API error, no answer, an answer without its parts', () => {
    expect(main(['status', '999'], tools({ gh: () => NO_ANSWER }))).toBe(2)
    expect(status({ workflowName: '' })[0]).toBe(2)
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
    commit({ 'docs/a.md': 'topic\n' })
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
    expect(refused(['--run', listed({ workflowName: 'Cross-platform probe' })])).toContain('belongs to the workflow')
    expect(refused(['--run', listed()], { gh: () => NO_ANSWER })).toContain('no answer in 30 s')
    expect(refused(['--run', listed({ headBranch: 'other' })])).toContain('not a full run started on topic')
    expect(refused(['--run', listed({ event: 'push' })])).toContain('not a full run started on topic')
    expect(refused(['--run', listed({ headSha: 'a'.repeat(40) })])).toContain('no longer in this branch')
  })

  it('refuses a branch that changed after the tested commit, a file moved into docs/ and one read back in included', () => {
    const id = listed()
    commit({ 'src/a.txt': null, 'docs/moved.md': 'a\n' })
    expect(refused(['--run', id])).toContain('topic changed src/a.txt after the tested commit')
    const next = listed({ headSha: sha('topic') })
    commit({ 'docs/read-by-a-test.md': 'b\n' })
    expect(refused(['--run', next])).toContain('docs/read-by-a-test.md')
    commit({ 'docs/a.md': 'x\n' }, false)
    expect(refused(['--run', next])).toContain('push or pull until they are the same')
  })

  it('refuses when master moved in a path CI sees, a rename out of src/ included, or conflicts', () => {
    const id = listed()
    masterMoves({ 'docs/a.md': 'master\n' })
    commit({ 'docs/a.md': 'topic\n' })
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
    const own = refused(['--run', id])
    expect(own).toMatch(/has commits that origin\/master lacks \([0-9a-f]+ local only\): keep them on a branch and integrate that branch/)
    expect(own).not.toMatch(/push/)
  })

  /** `here` with something else done at one command. */
  const replacing = (command: string, instead: Program): Program => (args, input) => (args[0] === command ? instead(args, input) : here(args, input))

  it('a local master that another worktree moved in between is not overwritten; origin has the merge', () => {
    const id = listed()
    const theirs = at(here, 'commit-tree', 'master^{tree}', '-p', 'master', '-m', 'theirs')
    const git = replacing('update-ref', (args) => {
      setRef('here/.git', 'refs/heads/master', theirs)
      return here(args)
    })
    expect(merge(['--run', id], { git })).toBe(0)
    expect(said[0]).toContain('merged and pushed')
    expect(said[1]).toContain('local master was left alone')
    expect([sha('master'), onOrigin('refs/heads/master')]).toEqual([theirs, sha('origin/master')])
  })

  it('a push that origin rejects: nothing moved', () => {
    const id = listed()
    const master = sha('master')
    let theirs = ''
    const git = replacing('push', (args) => {
      theirs = masterMoves({ 'src/c.txt': 'c\n' })
      return here(args)
    })
    expect(merge(['--run', id], { git })).toBe(1)
    expect(said[0]).toMatch(/origin did not take the push \(.*rejected.*\) and nothing moved/)
    expect([sha('master'), onOrigin('refs/heads/master')]).toEqual([master, theirs])
  })

  it('a push that origin took but that was reported as failed is a finished merge', () => {
    const id = listed()
    const git = replacing('push', (args) => {
      here(args)
      setRef('here/.git', 'refs/remotes/origin/master', sha('master')) // the lost answer
      return { status: 1, out: '', err: 'fatal: the remote end hung up unexpectedly' }
    })
    expect(merge(['--run', id], { git })).toBe(0)
    expect(said).toEqual([expect.stringContaining('merged and pushed')])
    expect(sha('master')).toBe(onOrigin('refs/heads/master'))
    expect(sha('master^2')).toBe(sha('topic'))
  })

  it('no answer from the network is "cannot tell", with nothing moved here', () => {
    const id = listed()
    expect(refused(['--run', id], { git: replacing('fetch', () => NO_ANSWER) })).toContain('git fetch failed (no answer')
    expect(refused(['--run', id], { git: replacing('push', () => NO_ANSWER) })).toContain('cannot tell whether origin took the push')
    let fetches = 0
    const git: Program = (args, input) => (args[0] === 'push' || (args[0] === 'fetch' && ++fetches > 1) ? { ...NO_ANSWER, status: 128 } : here(args, input))
    expect(refused(['--run', id], { git })).toContain('cannot tell whether origin took the push')
  })

  it('stopped between the push and the local move: the same command finishes it', () => {
    const id = listed()
    const stopped = replacing('update-ref', () => {
      throw new Error('stopped')
    })
    expect(() => merge(['--run', id], { git: stopped })).toThrow('stopped')
    const pushed = onOrigin('refs/heads/master')
    expect(sha('master')).not.toBe(pushed)
    expect(merge(['--run', id, '--dry-run'])).toBe(0)
    expect(sha('master')).not.toBe(pushed)
    for (let i = 0; i < 2; i++) {
      expect(merge(['--run', id])).toBe(0)
      expect(said).toEqual([expect.stringContaining('topic is already in origin/master')])
      expect([sha('master'), onOrigin('refs/heads/master')]).toEqual([pushed, pushed])
    }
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
    commit({ 'src/b.txt': null, 'docs/new.md': 'n\n' })
    const master = masterMoves({ 'src/a.txt': 'master\n' })
    expect(merge(['--docs-only'])).toBe(0)
    expect(sha('master^1')).toBe(master)
    expect(at(here, 'show', 'master:src/a.txt')).toBe('master')
    expect(ghCalls).toEqual([])
  })

  it('a message file with a byte order mark and CRLF line ends', () => {
    writeFileSync(join(dir, 'message.txt'), `${String.fromCharCode(0xfeff)}Merge topic\r\n\r\n- what it was\r\n`)
    expect(merge(['--run', listed()])).toBe(0)
    expect(here(['cat-file', 'commit', 'master']).out.split('\n\n').slice(1).join('\n\n')).toBe('Merge topic\n\n- what it was\n')
  })

  it('a path list ci-paths cannot read is a refusal of one sentence', () => {
    commit({ '.github/workflows/ci.yml': WORKFLOW.replace("'!README.md'", "'!*.md'") })
    expect(refused(['--run', listed({ headSha: sha('topic') })])).toMatch(/cannot read this line of on.push.paths: - '!\*\.md': write it/)
    expect(said).toHaveLength(1)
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

describe('integrate — a program that does not answer', () => {
  it('ends at its deadline without a status', () => {
    const node = program(process.execPath, { cwd: TMP, timeout: 200 })
    expect(node(['-e', 'setTimeout(() => {}, 20000)'])).toEqual({ status: null, out: '', err: 'no answer in 0.2 s' })
    expect(DEADLINE_MS).toEqual({ git: 300_000, gh: 30_000 })
    DEADLINE_MS.git = 1
    expect(program('git', { cwd: TMP })(['--version'])).toEqual({ status: null, out: '', err: 'no answer in 0.001 s' })
  })
})
