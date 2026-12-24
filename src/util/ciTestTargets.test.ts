// ADR-0544: `scripts/ci-test-targets.mjs` — the CI jobs name every crate and test target once, in calls that count — and the events on which
//   `ci.yml` starts its jobs.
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

type Target = { name: string; kind: string[]; test: boolean; src_path: string; doctest?: boolean; 'required-features'?: string[] }
type Package = { name: string; targets: Target[]; features?: Record<string, string[]>; dependencies?: { name: string; features: string[] }[] }
type Job = { id: string; keys: Map<string, string>; steps: unknown[] }
type Required = { what: string; features: string }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const { check, readJobs, testCalls, REQUIRED } = nodeRequire(join(process.cwd(), 'scripts', 'ci-test-targets.mjs')) as {
  check: (yaml: string, packages: Package[], required?: Required[]) => string[]
  readJobs: (yaml: string) => { jobs: Job[]; unread: string[] }
  testCalls: (job: Job) => unknown[]
  REQUIRED: Required[]
}
const CI = readFileSync(join(process.cwd(), '.github/workflows/ci.yml'), 'utf8').replace(/\r\n/g, '\n')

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

  it('a job that a verdict job does not need, with tests or without', () => {
    expect(check(workflow({ ...GOOD, gates: '      - run: cargo fmt --check\n' }, ['shell']), workspace())).toEqual([
      'job rest is not in `needs` of full-suite: its failure would not stop it',
      'job rest is not in `needs` of release-build: its failure would not stop it',
      'job gates is not in `needs` of full-suite: its failure would not stop it',
      'job gates is not in `needs` of release-build: its failure would not stop it',
    ])
  })

  /** What it says about one more job with these steps. */
  const withJob = (steps: string, packages = workspace()) => check(workflow({ ...GOOD, more: steps }), packages)

  it('a call that might not run, or fail unnoticed: a condition, another key, another command in its step', () => {
    const only = '-p core --test socket --features x'
    expect(withJob(`      - run: cargo test --locked ${only}\n`)).toEqual([])
    const steps = {
      'its step has `if`': `      - if: github.ref == 'x'\n        run: cargo test --locked ${only}\n`,
      'its step has `continue-on-error`': `      - run: cargo test --locked ${only}\n        continue-on-error: true\n`,
      'its step has `working-directory`': `      - working-directory: x\n        run: cargo test --locked ${only}\n`,
      'its step holds more than that one command': `      - run: |\n          if [ -f x ]; then exit 0; fi\n          cargo test --locked ${only}\n`,
    }
    for (const [why, step] of Object.entries(steps)) expect(withJob(step)[0], why).toContain(why)
    const list = `      - run: |\n          out=$(cargo test --locked -p core -- --list)\n          echo "$out"\n        if: x\n`
    expect(withJob(list)[0]).toContain('its step has `if`')
  })

  it('a job whose failure would not count, or that runs in variants', () => {
    const more = `      - run: cargo test --locked -p core --features x\n`
    const yaml = workflow({ ...GOOD, more })
    expect(check(yaml, workspace())).toEqual([])
    const lax = check(yaml.replace('  more:\n', '  more:\n    continue-on-error: true\n'), workspace())
    expect(lax).toContain('job more has `continue-on-error`: its failure would stop nothing')
    expect(check(yaml.replace('  more:\n', '  more:\n    strategy:\n      matrix:\n        x: [1, 2]\n'), workspace())[0]).toContain('its job has `strategy`')
  })

  it('a flag it does not know, a call or a line it cannot read', () => {
    for (const flags of ['-- --ignored', '-- --test-threads=1', '--no-run', '--workspace', '--exclude core', '--example x', '--features=x']) {
      expect(withJob(`      - run: cargo test --locked -p core ${flags}\n`)[0], flags).toContain('is not a flag this script knows')
    }
    for (const line of ['cargo test -p core || true', 'cargo test -p core | tee log', 'X=1 cargo test -p core', 'cargo +nightly test -p core', 'cargo nextest run -p core', 'if cargo test -p core; then exit 0; fi']) {
      expect(withJob(`      - run: ${line}\n`)[0], line).toContain('in a form this script cannot read')
    }
    for (const step of ['      - run: >\n          cargo test -p core\n', '      - run: cargo test\n          -p core\n', '      - { run: cargo test -p core }\n', '      - "run": cargo test -p core\n']) {
      expect(withJob(step)[0], step).toContain('cannot read this line in jobs')
    }
    expect(check(workflow(GOOD).replace('  rest:', '  "rest":'), workspace())[0]).toContain('cannot read this line in jobs')
  })

  it('an empty --skip leaves every test out; the default written out and a comment after a value change nothing', () => {
    for (const skip of ['--skip ""', "--skip ''", '--skip']) {
      expect(withJob(`      - run: |\n          cargo test --locked -p core --features x -- ${skip}\n`)[0], skip).toContain('--skip without a name')
    }
    const more = '      - run: cargo test --locked -p core --features x # why\n        continue-on-error: false\n'
    const yaml = workflow({ ...GOOD, more }).replace('  more:\n', '  more: # a job\n    continue-on-error: false # not lax\n')
    expect(check(yaml.replace(/( {4}needs: \[.*\])/g, '$1 # all of them'), workspace())).toEqual([])
  })

  it('a target whose required features are off in its call, where cargo leaves it out', () => {
    const packages = workspace()
    packages[1].targets.push({ ...target('bin', 'driver', 'core/src/bin/driver.rs'), 'required-features': ['harness'] })
    packages[1].features = { all: ['harness'], harness: [] }
    expect(check(workflow(GOOD), packages)).toEqual(['no job runs the bin target driver of core: its call leaves the required features harness off'])
    packages[1].dependencies = [{ name: 'core', features: ['all'] }]
    expect(check(workflow(GOOD), packages)).toEqual([])
  })

  it('doc tests of a crate that is only called with target names', () => {
    const packages = workspace()
    packages[1].targets[0].doctest = true
    expect(check(workflow(GOOD), packages)).toEqual([])
    packages[2].targets.push({ ...target('lib', 'cli_lib', 'cli/src/lib.rs', false), doctest: true }, target('test', 'units', 'cli/src/lib.rs'))
    expect(check(workflow({ ...GOOD, rest: GOOD.rest.replace('tool_cli', 'tool_cli --test units') }), packages)).toEqual([
      'no job runs the doc tests of cli: they need a call without target names',
    ])
  })

  // ADR-0174
  it('the unit suite of a lib with test = false stands there twice', () => {
    const packages = workspace()
    packages[0].targets.push(target('test', 'lib_again', 'app/src/lib.rs'))
    expect(check(workflow(GOOD), packages)).toEqual(['app: lib_unit and lib_again compile the same lib, so its unit tests run twice (ADR-0174)'])
  })

  it('a run that must be there: gone, narrowed to one target or to a filter', () => {
    const required = [{ what: 'core', features: '' }, { what: 'core', features: '--all-features' }, { what: 'plugins/x/Cargo.toml', features: '' }]
    const more = '      - run: cargo test --locked -p core --all-features\n      - run: cargo test --locked --manifest-path plugins/x/Cargo.toml\n'
    expect(check(workflow({ ...GOOD, more }), workspace(), required)).toEqual([])
    expect(check(workflow({ ...GOOD, more: more.replace('--all-features', '--all-features one_name') }), workspace(), required)).toEqual(['no job runs all tests of core with --all-features'])
    expect(check(workflow({ ...GOOD, more: more.replace('--all-features', '--all-features --test socket') }), workspace(), required)).toEqual(['no job runs all tests of core with --all-features'])
    expect(check(workflow(GOOD), workspace(), required)).toContain('no job runs all tests of plugins/x/Cargo.toml without features')
  })

  it('a workflow it finds no test line in', () => {
    expect(check('jobs:\n', [])).toEqual(['no cargo test line found — did the layout of the workflow change?'])
  })
})

describe('ci.yml — which jobs an event starts (ADR-0544)', () => {
  const { jobs, unread } = readJobs(CI)
  const keyOf = (id: string, key: string) => jobs.find((j) => j.id === id)?.keys.get(key)
  const conditionOf = (id: string) => keyOf(id, 'if')
  const FULL_RUN = "github.event_name != 'push' || github.ref == 'refs/heads/master' || github.ref_type == 'tag'"

  it('every job with tests runs in a full run only, and the verdict job always reports on one', () => {
    expect(unread).toEqual([])
    const testing = jobs.filter((j) => testCalls(j).length > 0).map((j) => j.id)
    expect(testing.length).toBeGreaterThan(0)
    for (const id of testing) expect(conditionOf(id), id).toBe(FULL_RUN)
    expect(conditionOf('full-suite')).toBe(`always() && (${FULL_RUN})`)
  })

  it('the gates and the frontend run on every event, and both verdict jobs need all of them', () => {
    expect(conditionOf('gates')).toBeUndefined()
    expect(conditionOf('frontend')).toBeUndefined()
    for (const { id, keys } of jobs) expect(keys.has('continue-on-error'), id).toBe(false)
    const all = jobs.map((j) => j.id).filter((id) => !['full-suite', 'release-build', 'release-publish'].includes(id))
    for (const id of ['full-suite', 'release-build']) expect((keyOf(id, 'needs') ?? '').replace(/[[\]]/g, '').split(', ').sort(), id).toEqual([...all].sort())
  })

  it('the transport runs and the built-in plugin run cannot leave it unnoticed', () => {
    const missing = (yaml: string) => check(yaml, [], REQUIRED).filter((f) => f.startsWith('no job runs all tests of'))
    expect(missing(CI)).toEqual([])
    const without = (call: string) => {
      const yaml = CI.replace(`        run: ${call}\n`, '        run: echo\n')
      expect(yaml, call).not.toBe(CI)
      return missing(yaml)
    }
    expect(without('cargo test --locked -p engram-dashboard-transport')).toEqual(['no job runs all tests of engram-dashboard-transport without features'])
    expect(without('cargo test --locked -p engram-dashboard-transport --all-features')).toEqual(['no job runs all tests of engram-dashboard-transport with --all-features'])
    expect(without('cargo test --locked --manifest-path plugins/builtin-agent-harnesses/Cargo.toml --target-dir target/wasm')).toEqual([
      'no job runs all tests of plugins/builtin-agent-harnesses/Cargo.toml without features',
    ])
  })
})
