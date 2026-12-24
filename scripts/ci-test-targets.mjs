#!/usr/bin/env node
// scripts/ci-test-targets.mjs — do the CI jobs test every crate and every test target, once? (ADR-0544)
//
// The CI jobs name the crates one by one, so a new crate, or a target that a crate loses, would drop out without a red job. This compares
//   the `cargo test` lines of `.github/workflows/ci.yml` with `cargo metadata`; the workflow is the only list. It fails on
//   1. a workspace crate that no job tests, or a test target that no line of its crate selects;
//   2. a target that two lines run with the same features (a line with a name filter or `--list` does not count as a run of the crate);
//   3. a crate whose library unit tests run nowhere or twice: a lib with `test = false` needs a `[[test]]` on the same source file, and a
//      lib without it must have none. In the shell package the two are `[lib] test = false` and `lib_unit` (ADR-0174), and cargo's default
//      selection says nothing when either changes;
//   4. a `--test` or `--bin` name the crate does not have;
//   5. a job that runs `cargo test` but is not in `needs` of `full-suite` and `release-build`: its failure would stop nothing.
// Not seen: the target of a `--test "$variable"` line (cargo itself fails when it is gone), doc tests, `#[ignore]` and `#[cfg]` on a test.
// Usage: `node scripts/ci-test-targets.mjs` (cwd-independent). Exit 1 = findings, or a file or command that could not be read.
// Tests: `src/util/ciTestTargets.test.ts`.
import { readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const WORKFLOW = '.github/workflows/ci.yml'
// The jobs that read the others' results.
const VERDICTS = ['full-suite', 'release-build']

/** The jobs of a workflow file: `{ id, needs, lines }`, comment lines dropped and lines continued with `\` joined. Reads the layout this
 *  repository writes (jobs indented by two spaces, `needs` on one line), not YAML in general. */
export function readJobs(yaml) {
  const jobs = []
  const text = yaml.replace(/\r\n/g, '\n').replace(/^\s*#.*\n/gm, '').replace(/\\\n\s*/g, '')
  let inJobs = false
  for (const line of text.split('\n')) {
    if (/^\S/.test(line)) inJobs = line.startsWith('jobs:')
    if (!inJobs) continue
    const id = line.match(/^ {2}([\w-]+):\s*$/)?.[1]
    if (id) jobs.push({ id, needs: [], lines: [] })
    const job = jobs.at(-1)
    if (!job) continue
    const needs = line.match(/^ {4}needs:\s*\[?([^\]]*)\]?\s*$/)?.[1]
    if (needs !== undefined) job.needs = needs.split(',').map((n) => n.trim())
    job.lines.push(line)
  }
  return jobs
}

/** The `cargo test` calls in a job's lines, as argument lists — only where a command can start, so not in step names or messages. */
export function cargoTests(lines) {
  return lines
    .flatMap((line) => [...line.matchAll(/(?:^\s*(?:(?:- )?run: )?|\$\(|&&\s*|;\s*)cargo test\b([^)|;&]*)/g)])
    .map(([, args]) => args.replace(/\s\d>.*$/, '').trim().split(/\s+/).filter(Boolean))
}

const VALUE_FLAGS = new Set(['-p', '--package', '--test', '--bin', '--features', '--manifest-path', '--target-dir'])
const PLAIN_FLAGS = new Set(['--locked', '--all-features', '--bins', '--no-fail-fast'])

/** One call: `{ crate, features, targets, whole }`; `targets` = null for cargo's default selection, `whole` = no name filter and no
 *  `--list`. `{ outside: true }` for another workspace, `{ error }` for a call this script cannot read. */
export function readCall(args) {
  const split = args.indexOf('--')
  const own = split < 0 ? args : args.slice(0, split)
  const harness = split < 0 ? [] : args.slice(split + 1)
  const call = { crates: [], features: [], targets: [], bins: false, filter: false }
  for (let i = 0; i < own.length; i++) {
    const flag = own[i]
    if (PLAIN_FLAGS.has(flag)) {
      if (flag === '--all-features') call.features.push('*')
      if (flag === '--bins') call.bins = true
    } else if (VALUE_FLAGS.has(flag)) {
      const value = own[++i]
      if (value === undefined) return { error: `${flag} without a value` }
      if (flag === '--manifest-path') return { outside: true }
      if (flag === '-p' || flag === '--package') call.crates.push(value)
      if (flag === '--features') call.features.push(value)
      if (flag === '--test' || flag === '--bin') call.targets.push({ kind: flag.slice(2), name: value.replace(/^"|"$/g, '') })
    } else if (flag.startsWith('-')) return { error: `${flag} is not a flag this script knows` }
    else call.filter = true
  }
  if (call.crates.length !== 1) return { error: 'it must name exactly one crate with -p — a call over several merges their features' }
  for (let i = 0; i < harness.length; i++) {
    if (harness[i] === '--skip') i++
    else if (harness[i] === '--list' || !harness[i].startsWith('-')) call.filter = true
  }
  return {
    crate: call.crates[0],
    features: call.features.join(','),
    targets: call.targets.length === 0 && !call.bins ? null : { bins: call.bins, named: call.targets },
    whole: !call.filter,
  }
}

const isLib = (t) => t.kind.some((k) => ['lib', 'rlib', 'dylib', 'cdylib', 'staticlib', 'proc-macro'].includes(k))
const kindOf = (t) => (isLib(t) ? 'lib' : t.kind[0])

/** The findings, one line each; empty = the jobs and the workspace agree. `packages` = `cargo metadata`'s. */
export function check(yaml, packages) {
  const found = []
  const jobs = readJobs(yaml)
  const crates = new Map(packages.map((p) => [p.name, p]))
  const runs = new Map() // "crate features kind name" → the jobs
  const covered = new Set() // "crate kind name"
  let calls = 0
  for (const job of jobs) {
    for (const args of cargoTests(job.lines)) {
      calls++
      const line = `cargo test ${args.join(' ')}`
      const call = readCall(args)
      if (call.outside) continue
      if (call.error) {
        found.push(`job ${job.id}: \`${line}\`: ${call.error}`)
        continue
      }
      const pkg = crates.get(call.crate)
      if (!pkg) {
        found.push(`job ${job.id}: \`${line}\`: no crate ${call.crate} in the workspace`)
        continue
      }
      const has = ({ kind, name }) => pkg.targets.some((t) => kindOf(t) === kind && t.name === name)
      for (const named of call.targets?.named ?? []) {
        if (!named.name.includes('$') && !has(named)) found.push(`job ${job.id}: \`${line}\`: ${call.crate} has no ${named.kind} target ${named.name}`)
      }
      if (!call.whole) continue
      for (const t of pkg.targets) {
        const kind = kindOf(t)
        const selected = call.targets
          ? (kind === 'bin' && call.targets.bins && t.test) || call.targets.named.some((n) => n.kind === kind && n.name === t.name)
          : t.test
        if (!selected) continue
        covered.add(`${call.crate} ${kind} ${t.name}`)
        const key = `${call.crate} ${call.features} ${kind} ${t.name}`
        runs.set(key, [...(runs.get(key) ?? []), job.id])
      }
    }
    if (!VERDICTS.includes(job.id) && cargoTests(job.lines).length > 0) {
      for (const id of VERDICTS) {
        const verdict = jobs.find((j) => j.id === id)
        if (!verdict?.needs.includes(job.id)) found.push(`job ${job.id} runs tests but is not in \`needs\` of ${id}`)
      }
    }
  }
  if (calls === 0) found.push('no cargo test line found — did the layout of the workflow change?')
  const twice = new Map()
  for (const [key, ids] of runs) {
    const [crate, features] = key.split(' ')
    if (ids.length > 1) twice.set(`${crate} ${features}`, `${crate} is tested twice${features ? ` with ${features}` : ''}: jobs ${ids.join(', ')}`)
  }
  found.push(...twice.values())
  for (const pkg of packages) {
    const testable = pkg.targets.filter((t) => t.test)
    const missing = testable.filter((t) => !covered.has(`${pkg.name} ${kindOf(t)} ${t.name}`))
    if (testable.length > 0 && missing.length === testable.length) found.push(`no job tests ${pkg.name}`)
    else for (const t of missing) found.push(`no job runs the ${kindOf(t)} target ${t.name} of ${pkg.name}`)
    const lib = pkg.targets.find(isLib)
    if (!lib) continue
    const again = pkg.targets.filter((t) => t.kind[0] === 'test' && t.test && t.src_path === lib.src_path)
    if (!lib.test && again.length === 0) found.push(`${pkg.name}: the lib has test = false and no [[test]] compiles ${lib.src_path}, so its unit tests run nowhere (ADR-0174)`)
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
  const found = check(readFileSync(join(ROOT, WORKFLOW), 'utf8'), packages)
  for (const line of found) console.log(`FAIL — ${line}`)
  if (found.length === 0) console.log(`PASS — the CI jobs test ${packages.length} crates, each test target once`)
  return found.length === 0 ? 0 : 1
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main()
