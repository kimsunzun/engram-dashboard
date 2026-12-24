// ADR-0544: `scripts/ci-test-targets.mjs` — the CI jobs run every crate and test target once — and the events on which `ci.yml` starts its jobs.
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { describe, expect, it } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  readFileSync(path: string, enc: string): string
  createRequire(filename: string): (id: string) => unknown
}
declare const process: { cwd(): string }

const { join } = require('node:path')
const { readFileSync } = require('node:fs')
const { createRequire } = require('node:module')

type Target = { name: string; kind: string[]; test: boolean; src_path: string }
type Package = { name: string; targets: Target[] }
type Job = { id: string; needs: string[]; lines: string[] }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const { check, readJobs, cargoTests } = nodeRequire(join(process.cwd(), 'scripts', 'ci-test-targets.mjs')) as {
  check: (yaml: string, packages: Package[]) => string[]
  readJobs: (yaml: string) => Job[]
  cargoTests: (lines: string[]) => string[][]
}

const target = (kind: string, name: string, src: string, test = true): Target => ({ kind: [kind], name, test, src_path: src })

/** A shell-like crate (lib off, its source again as `lib_unit`), a plain lib with one integration test, a bin-only crate. */
function workspace(): Package[] {
  return [
    { name: 'app', targets: [target('rlib', 'app_lib', 'app/src/lib.rs', false), target('bin', 'app', 'app/src/main.rs'), target('test', 'lib_unit', 'app/src/lib.rs')] },
    { name: 'core', targets: [target('lib', 'core', 'core/src/lib.rs'), target('test', 'socket', 'core/tests/socket.rs'), target('bin', 'fake', 'core/src/bin/fake.rs', false)] },
    { name: 'cli', targets: [target('bin', 'tool', 'cli/src/main.rs'), target('test', 'tool_cli', 'cli/tests/tool_cli.rs')] },
  ]
}

const CORE = '      - run: cargo test --locked -p core\n'
/** A workflow with one job per entry (its step lines) and the two jobs that read their results. */
function workflow(jobs: Record<string, string>, verdictNeeds = Object.keys(jobs)): string {
  const needs = `    needs: [${verdictNeeds.join(', ')}]\n`
  const ids = Object.entries(jobs).map(([id, steps]) => `  ${id}:\n    steps:\n${steps}`)
  return `name: CI\non:\n  push:\njobs:\n${ids.join('')}  full-suite:\n${needs}  release-build:\n${needs}`
}
const GOOD = {
  shell: '      - run: cargo test --locked -p app\n',
  rest: `${CORE}      - run: cargo test --locked -p cli --bins --test tool_cli\n`,
}

describe('ci-test-targets — the jobs against the workspace', () => {
  it('passes when every target runs once', () => {
    expect(check(workflow(GOOD), workspace())).toEqual([])
  })

  it('a crate no job tests', () => {
    expect(check(workflow({ shell: GOOD.shell, rest: CORE }), workspace())).toEqual(['no job tests cli'])
  })

  it('a new target of a crate whose line names its targets', () => {
    const packages = workspace()
    packages[2].targets.push(target('test', 'new_suite', 'cli/tests/new_suite.rs'))
    expect(check(workflow(GOOD), packages)).toEqual(['no job runs the test target new_suite of cli'])
  })

  it('a crate tested twice, in one job or two — but not with other features, a filter or --list', () => {
    expect(check(workflow({ ...GOOD, more: CORE }), workspace())).toEqual(['core is tested twice: jobs rest, more'])
    const others = [
      '      - run: cargo test --locked -p core --all-features\n',
      '      - run: cargo test --locked -p core -- socket::one\n',
      '      - run: cargo test --locked -p core --test socket -- --list\n',
      '      - run: |\n          out=$(cargo test --locked -p core --test "$t" -- --list)\n',
    ]
    expect(check(workflow({ ...GOOD, more: others.join('') }), workspace())).toEqual([])
  })

  it('counts a run with --skip as a run of the whole crate, over continued lines', () => {
    const skips = '      - run: |\n          cargo test --locked -p core -- \\\n            --skip needs_a_program \\\n            --skip needs_another\n'
    const cli = '      - run: cargo test -p cli\n'
    expect(check(workflow({ shell: GOOD.shell, rest: skips + cli }), workspace())).toEqual([])
  })

  // ADR-0174
  it('the unit suite of a lib with test = false is gone', () => {
    const packages = workspace()
    packages[0].targets = packages[0].targets.filter((t) => t.name !== 'lib_unit')
    expect(check(workflow(GOOD), packages)).toEqual([
      'app: the lib has test = false and no [[test]] compiles app/src/lib.rs, so its unit tests run nowhere (ADR-0174)',
    ])
  })

  // ADR-0174
  it('that lib gets its own test target back', () => {
    const packages = workspace()
    packages[0].targets[0].test = true
    expect(check(workflow(GOOD), packages)).toEqual(["app: the lib's own test target is on beside lib_unit, so its unit tests run twice (ADR-0174)"])
  })

  it('a call without one crate, a crate or target that does not exist, a flag it does not know', () => {
    const bad = [
      '      - run: cargo test --locked --workspace\n',
      '      - run: cargo test --locked\n',
      '      - run: cargo test --locked -p gone\n',
      '      - run: cargo test --locked -p cli --test gone\n',
    ]
    const found = check(workflow({ ...GOOD, more: bad.join('') }), workspace())
    expect(found).toHaveLength(4)
    expect(found[0]).toContain('--workspace is not a flag')
    expect(found[1]).toContain('exactly one crate')
    expect(found[2]).toContain('no crate gone')
    expect(found[3]).toContain('cli has no test target gone')
  })

  it('leaves another workspace alone, and text that only mentions the command', () => {
    const other = [
      '      - name: cargo test -p nothing\n        run: cargo test --locked --manifest-path plugins/x/Cargo.toml\n',
      '      # cargo test -p nothing\n      - run: echo "FAIL — cargo test -p nothing"\n',
    ]
    expect(check(workflow({ ...GOOD, more: other.join('') }), workspace())).toEqual([])
  })

  it('a job with tests that a verdict job does not need', () => {
    expect(check(workflow(GOOD, ['shell']), workspace())).toEqual([
      'job rest runs tests but is not in `needs` of full-suite',
      'job rest runs tests but is not in `needs` of release-build',
    ])
  })

  it('a workflow it finds no test line in', () => {
    expect(check('jobs:\n', [])).toEqual(['no cargo test line found — did the layout of the workflow change?'])
  })
})

describe('ci.yml — which jobs an event starts (ADR-0544)', () => {
  const jobs = readJobs(readFileSync(join(process.cwd(), '.github/workflows/ci.yml'), 'utf8'))
  const conditionOf = (id: string) => jobs.find((j) => j.id === id)?.lines.find((l) => /^ {4}if: /.test(l))?.trim().slice(4)
  const FULL_RUN = "github.event_name != 'push' || github.ref == 'refs/heads/master' || github.ref_type == 'tag'"

  it('every job with tests runs in a full run only, and the verdict job always reports on one', () => {
    const testing = jobs.filter((j) => cargoTests(j.lines).length > 0).map((j) => j.id)
    expect(testing.length).toBeGreaterThan(0)
    for (const id of testing) expect(conditionOf(id), id).toBe(FULL_RUN)
    expect(conditionOf('full-suite')).toBe(`always() && (${FULL_RUN})`)
  })

  it('the gates and the frontend run on every event, and both verdict jobs need all of them', () => {
    expect(conditionOf('gates')).toBeUndefined()
    expect(conditionOf('frontend')).toBeUndefined()
    const all = jobs.map((j) => j.id).filter((id) => !['full-suite', 'release-build', 'release-publish'].includes(id))
    for (const id of ['full-suite', 'release-build']) expect([...(jobs.find((j) => j.id === id)?.needs ?? [])].sort(), id).toEqual([...all].sort())
  })
})
