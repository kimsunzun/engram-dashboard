#!/usr/bin/env node
// scripts/ci-test-targets.mjs — do the `cargo test` calls of the CI jobs name every crate and every test target, once? (ADR-0544)
//
// The CI jobs name the crates one by one, so a new crate, or a target that a crate loses, would drop out without a red job. This compares
//   the `cargo test` calls in `.github/workflows/ci.yml` with `cargo metadata`; the workflow is the only list. It fails on
//   1. a workspace crate that no job tests, or a test target that no call of its crate selects — also when the target's
//      `required-features` are off in that call, where cargo leaves it out without a word;
//   2. a target that two calls run with the same features (a call with a name filter or `--list` does not count as a run of the crate);
//   3. a crate whose library unit tests run nowhere or twice: a lib with `test = false` needs one `[[test]]` on the same source file, and
//      a lib without it must have none. In the shell package the two are `[lib] test = false` and `lib_unit` (ADR-0174);
//   4. a `--test` or `--bin` name the crate does not have;
//   5. a lib with doc tests in a crate that is only called with named targets: cargo runs doc tests with its default selection alone;
//   6. a call that might not run, or whose failure might not fail the job: another key than `name`, `shell` and `run` on its step (`if`,
//      `continue-on-error` …), an unknown key on its job (`strategy` …), another command in the step of a call that counts;
//   7. a cargo or harness flag it does not know (`--ignored`, `--no-run`, `--exclude` …), and a call it cannot read;
//   8. a run of REQUIRED that is missing;
//   9. a job that is not in `needs` of `full-suite` and `release-build` or has `continue-on-error`: its failure would stop nothing;
//  10. a line in `jobs:` outside the layout this repository writes (see `readJobs`).
// Not seen:
//   - whether a job starts: its `if` is held by `src/util/ciTestTargets.test.ts`, and `full-suite` fails on a skipped job;
//   - tests started another way (a script, a quoted command, another program): their crate counts as untested;
//   - what a run leaves out inside a target: `--skip` names, `#[ignore]`, `#[cfg]`; and a bin, test or example with `test = false`;
//   - the target of a `--test "$variable"` call: cargo itself fails when it is gone.
// Usage: `node scripts/ci-test-targets.mjs` (cwd-independent). Exit 1 = findings, or a file or command that could not be read.
// Tests: `src/util/ciTestTargets.test.ts`.
import { readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const WORKFLOW = '.github/workflows/ci.yml'
// The jobs that read the others' results, and the one behind them.
const VERDICTS = ['full-suite', 'release-build']
const AFTER_VERDICT = 'release-publish'

const ALL_FEATURES = '--all-features'
// Runs that nothing else would miss: the first two test the same targets (the adapters' real-socket files are empty without the
//   features), and the built-in plugin is a workspace of its own, outside `cargo metadata`.
export const REQUIRED = [
  { what: 'engram-dashboard-transport', features: '' },
  { what: 'engram-dashboard-transport', features: ALL_FEATURES },
  { what: 'plugins/builtin-agent-harnesses/Cargo.toml', features: '' },
]

/** The jobs of a workflow file: `{ id, keys, steps }`; `keys` = the job's own keys with the value on their line, a step = `{ keys, run }`
 *  with the lines of its script. Not YAML in general but the layout this repository writes: two spaces a level, plain keys, one `- key:`
 *  a step, `run` on one line or as a `|` block; comments after a value are dropped. Any other line goes to `unread`. */
export function readJobs(yaml) {
  const jobs = []
  const unread = []
  let inJobs = false
  let jobKey = ''
  let stepKey = ''
  for (const line of yaml.replace(/\r\n/g, '\n').split('\n')) {
    if (/^\s*(#|$)/.test(line)) continue
    if (/^\S/.test(line)) {
      inJobs = line === 'jobs:'
      continue
    }
    if (!inJobs) continue
    const indent = line.search(/\S/)
    const isStep = indent === 6 && line.startsWith('- ', 6)
    const [, key, written = ''] = line.slice(isStep ? 8 : indent).match(/^([\w-]+):(?: +(.*))?$/) ?? []
    const value = written.match(/^(?:"[^"]*"|'[^']*')(?= +#)/)?.[0] ?? (/^["']/.test(written) ? written : written.replace(/(^| +)#.*$/, ''))
    const job = jobs.at(-1)
    if (indent === 2 && key && value === '') jobs.push({ id: key, keys: new Map(), steps: [] })
    else if (indent === 4 && key && job && !(key === 'steps' && value !== '')) {
      jobKey = key
      job.keys.set(key, value)
    } else if (indent > 4 && job && jobKey !== 'steps') continue // the value of another job key
    else if (key && job && (isStep || (indent === 8 && job.steps.length > 0))) {
      if (isStep) job.steps.push({ keys: new Map(), run: [] })
      const step = job.steps.at(-1)
      stepKey = key
      step.keys.set(key, value)
      if (key !== 'run' || /^\|[-+]?$/.test(value)) continue
      if (/^([>|&*!]|$)/.test(value)) unread.push(line.trim())
      else step.run.push(value.replace(/^(['"])(.*)\1$/, '$2'))
    } else if (indent > 8 && job?.steps.length > 0) {
      if (stepKey !== 'run') continue // the value of another step key
      const step = job.steps.at(-1)
      if (step.keys.get('run').startsWith('|')) step.run.push(line)
      else unread.push(line.trim())
    } else unread.push(line.trim())
  }
  return { jobs, unread }
}

/** The commands of a script, lines continued with `\` joined. */
const commandsOf = (step) =>
  step.run
    .join('\n')
    .replace(/\\\n\s*/g, '')
    .split('\n')
    .map((l) => l.trim())

const QUOTED = /"[^"]*"|'[^']*'/g

/** The `cargo test` calls of a job: `{ step, line, args }`, without `args` where the call stands in a form this cannot read. A mention
 *  inside quotes is a message, not a call. */
export function testCalls(job) {
  return job.steps.flatMap((step) =>
    commandsOf(step).flatMap((line) => {
      if (!/\bcargo(\.exe)?\s+([-+]\S+\s+)*(test|t|nextest)(?=[\s)]|$)/.test(line.replace(QUOTED, '""'))) return []
      const args = (line.match(/^cargo test(?= |$)(.*)$/) ?? line.match(/^\w+=\$\(cargo test(?= )(.*)\)$/))?.[1].replace(/ 2>&1$/, '')
      if (args === undefined || /[;|&<>()`#]/.test(args.replace(QUOTED, ''))) return [{ step, line }]
      return [{ step, line, args: args.split(/\s+/).filter(Boolean) }]
    }),
  )
}

const VALUE_FLAGS = new Set(['-p', '--package', '--test', '--bin', '--features', '--manifest-path', '--target-dir'])
const PLAIN_FLAGS = new Set(['--locked', ALL_FEATURES, '--bins', '--no-fail-fast'])

/** One call: `{ what, features, targets, whole }`; `what` = the crate, or the manifest path of another workspace (`isOutside`);
 *  `targets` = null for cargo's default selection; `whole` = no name filter and no `--list`. `{ error }` for a call it cannot read. */
export function readCall(args) {
  const split = args.indexOf('--')
  const own = split < 0 ? args : args.slice(0, split)
  const harness = split < 0 ? [] : args.slice(split + 1)
  const call = { crates: [], features: [], targets: [], bins: false, filter: false, manifest: undefined }
  const unknown = (flag) => ({ error: `${flag} is not a flag this script knows` })
  for (let i = 0; i < own.length; i++) {
    const flag = own[i]
    if (PLAIN_FLAGS.has(flag)) {
      if (flag === ALL_FEATURES) call.features.push(flag)
      if (flag === '--bins') call.bins = true
    } else if (VALUE_FLAGS.has(flag)) {
      const value = own[++i]?.replace(/^"|"$/g, '')
      if (value === undefined) return { error: `${flag} without a value` }
      if (flag === '--manifest-path') call.manifest = value
      if (flag === '-p' || flag === '--package') call.crates.push(value)
      if (flag === '--features') call.features.push(...value.split(','))
      if (flag === '--test' || flag === '--bin') call.targets.push({ kind: flag.slice(2), name: value })
    } else if (flag.startsWith('-')) return unknown(flag)
    else call.filter = true
  }
  for (let i = 0; i < harness.length; i++) {
    if (harness[i] === '--skip') {
      if (!harness[++i]?.replace(/["']/g, '')) return { error: '--skip without a name leaves every test out' }
    } else if (harness[i] === '--list' || !harness[i].startsWith('-')) call.filter = true
    else return unknown(harness[i])
  }
  if (call.crates.length !== (call.manifest ? 0 : 1)) return { error: 'it must name exactly one crate with -p — a call over several merges their features' }
  return {
    what: call.manifest ?? call.crates[0],
    isOutside: call.manifest !== undefined,
    features: call.features.includes(ALL_FEATURES) ? ALL_FEATURES : [...new Set(call.features)].sort().join(','),
    targets: call.targets.length === 0 && !call.bins ? null : { bins: call.bins, named: call.targets },
    whole: !call.filter,
  }
}

const JOB_KEYS = new Set(['name', 'if', 'needs', 'runs-on', 'timeout-minutes', 'env', 'permissions', 'steps'])
const STEP_KEYS = new Set(['name', 'shell', 'run'])
const isLax = (keys) => keys.has('continue-on-error') && keys.get('continue-on-error') !== 'false'
/** The keys outside `known`; `continue-on-error: false` is the default written out. */
const oddKeys = (keys, known) => [...keys.keys()].filter((k) => !known.has(k) && (k !== 'continue-on-error' || isLax(keys)))

/** Why a call might not run, or fail unnoticed; empty = it runs and counts. */
function doubts(job, step, isWhole) {
  const odd = [
    ...oddKeys(job.keys, JOB_KEYS).map((k) => `its job has \`${k}\``),
    ...oddKeys(step.keys, STEP_KEYS).map((k) => `its step has \`${k}\``),
  ]
  const commands = commandsOf(step)
  if (isWhole && !(commands.length === 1 && commands[0].startsWith('cargo test'))) odd.push('its step holds more than that one command')
  return odd
}

const isLib = (t) => t.kind.some((k) => ['lib', 'rlib', 'dylib', 'cdylib', 'staticlib', 'proc-macro'].includes(k))
const kindOf = (t) => (isLib(t) ? 'lib' : t.kind[0])

/** The features of a crate that a test call turns on: the asked ones, the defaults, and those its dev-dependency on itself asks for. */
function featuresOn(pkg, asked) {
  const table = pkg.features ?? {}
  if (asked === ALL_FEATURES) return new Set(Object.keys(table))
  const own = (pkg.dependencies ?? []).filter((d) => d.name === pkg.name).flatMap((d) => d.features)
  const on = new Set()
  const queue = ['default', ...asked.split(','), ...own]
  for (const feature of queue) {
    if (!table[feature] || on.has(feature)) continue
    on.add(feature)
    queue.push(...table[feature])
  }
  return on
}

/** The findings, one line each; empty = the jobs and the workspace agree. `packages` = `cargo metadata`'s. */
export function check(yaml, packages, required = []) {
  const { jobs, unread } = readJobs(yaml)
  const found = unread.map((line) => `${WORKFLOW}: cannot read this line in jobs: ${line}`)
  const crates = new Map(packages.map((p) => [p.name, p]))
  const whole = [] // the calls that count
  const runs = new Map() // "crate features kind name" → the jobs
  const covered = new Set() // "crate kind name"
  const isOff = new Map() // "crate kind name" → the missing features, for a selected target that cargo leaves out
  let calls = 0
  for (const job of jobs) {
    for (const { step, line, args } of testCalls(job)) {
      calls++
      const report = (what) => found.push(`job ${job.id}: \`${line}\`: ${what}`)
      const call = args ? readCall(args) : { error: 'a call in a form this script cannot read' }
      if (call.error) {
        report(call.error)
        continue
      }
      for (const doubt of doubts(job, step, call.whole)) report(`${doubt}, so it may not run or fail unnoticed`)
      if (call.whole) whole.push(call)
      if (call.isOutside) continue
      const pkg = crates.get(call.what)
      if (!pkg) {
        report(`no crate ${call.what} in the workspace`)
        continue
      }
      const has = ({ kind, name }) => pkg.targets.some((t) => kindOf(t) === kind && t.name === name)
      for (const named of call.targets?.named ?? []) {
        if (!named.name.includes('$') && !has(named)) report(`${call.what} has no ${named.kind} target ${named.name}`)
      }
      if (!call.whole) continue
      const on = featuresOn(pkg, call.features)
      for (const t of pkg.targets) {
        const kind = kindOf(t)
        const isSelected = call.targets
          ? (kind === 'bin' && call.targets.bins && t.test) || call.targets.named.some((n) => n.kind === kind && n.name === t.name)
          : t.test
        if (!isSelected) continue
        const off = (t['required-features'] ?? []).filter((f) => !on.has(f))
        if (off.length > 0) {
          isOff.set(`${call.what} ${kind} ${t.name}`, off)
          continue
        }
        covered.add(`${call.what} ${kind} ${t.name}`)
        const key = `${call.what} ${call.features} ${kind} ${t.name}`
        runs.set(key, [...(runs.get(key) ?? []), job.id])
      }
    }
    if (VERDICTS.includes(job.id) || job.id === AFTER_VERDICT) continue
    if (isLax(job.keys)) found.push(`job ${job.id} has \`continue-on-error\`: its failure would stop nothing`)
    for (const id of VERDICTS) {
      const needs = jobs.find((j) => j.id === id)?.keys.get('needs') ?? ''
      if (!needs.replace(/^\[|\]$/g, '').split(/,\s*/).includes(job.id)) found.push(`job ${job.id} is not in \`needs\` of ${id}: its failure would not stop it`)
    }
  }
  if (calls === 0) found.push('no cargo test line found — did the layout of the workflow change?')
  for (const { what, features } of required) {
    if (!whole.some((c) => c.what === what && c.features === features && c.targets === null)) found.push(`no job runs all tests of ${what} ${features === '' ? 'without features' : `with ${features}`}`)
  }
  const twice = new Map()
  for (const [key, ids] of runs) {
    const [crate, features] = key.split(' ')
    if (ids.length > 1) twice.set(`${crate} ${features}`, `${crate} is tested twice${features ? ` with ${features}` : ''}: jobs ${ids.join(', ')}`)
  }
  found.push(...twice.values())
  for (const pkg of packages) {
    const testable = pkg.targets.filter((t) => t.test)
    const missing = testable.filter((t) => !covered.has(`${pkg.name} ${kindOf(t)} ${t.name}`))
    const lib = pkg.targets.find(isLib)
    if (testable.length > 0 && missing.length === testable.length) found.push(`no job tests ${pkg.name}`)
    else {
      for (const t of missing) {
        const off = isOff.get(`${pkg.name} ${kindOf(t)} ${t.name}`)
        found.push(`no job runs the ${kindOf(t)} target ${t.name} of ${pkg.name}${off ? `: its call leaves the required features ${off.join(', ')} off` : ''}`)
      }
      if (lib?.doctest && !whole.some((c) => c.what === pkg.name && c.targets === null)) found.push(`no job runs the doc tests of ${pkg.name}: they need a call without target names`)
    }
    if (!lib) continue
    const again = pkg.targets.filter((t) => t.kind[0] === 'test' && t.test && t.src_path === lib.src_path)
    if (!lib.test && again.length === 0) found.push(`${pkg.name}: the lib has test = false and no [[test]] compiles ${lib.src_path}, so its unit tests run nowhere (ADR-0174)`)
    if (!lib.test && again.length > 1) found.push(`${pkg.name}: ${again.map((t) => t.name).join(' and ')} compile the same lib, so its unit tests run twice (ADR-0174)`)
    if (lib.test && again.length > 0) found.push(`${pkg.name}: the lib's own test target is on beside ${again[0].name}, so its unit tests run twice (ADR-0174)`)
  }
  return found
}

function main() {
  const r = spawnSync('cargo', ['metadata', '--no-deps', '--locked', '--format-version', '1'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 })
  if (r.error || r.status !== 0) {
    process.stderr.write(`ci-test-targets: cargo metadata failed\n${r.error?.message ?? r.stderr}\n`)
    return 1
  }
  const { packages } = JSON.parse(r.stdout)
  const found = check(readFileSync(join(ROOT, WORKFLOW), 'utf8'), packages, REQUIRED)
  for (const line of found) console.log(`FAIL — ${line}`)
  if (found.length === 0) console.log(`PASS — the cargo test calls of the CI jobs select every test target of ${packages.length} crates, once for each set of features`)
  return found.length === 0 ? 0 : 1
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main()
