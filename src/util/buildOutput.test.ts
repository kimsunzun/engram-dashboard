// ADR-0543: the record and the plan of `scripts/build-output/` — which commands count as one build, when a record goes, and what a
//   cleaning of `target/debug` takes and leaves. Both are driven over a tree in memory; the runner = `buildOutputCargo.test.ts`,
//   real cargo runs and real links = `scripts/build-output/scratch-check.mjs` (by hand).
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { describe, expect, it } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  createRequire(filename: string): (id: string) => unknown
}
declare const process: { cwd(): string }

const { join } = require('node:path')
const { createRequire } = require('node:module')

type Entry = { name: string; kind: 'dir' | 'file' | 'link' }
type Files = {
  list: (dir: string) => Entry[]
  mtime: (file: string) => number | null
  read: (file: string) => string | null
}
type Plan = { why?: string; kept: number; units: string[]; incremental: string[] }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const load = (name: string) => nodeRequire(join(process.cwd(), 'scripts', 'build-output', name))
const { howToRun, recordFile, readRecords, isCleaningDue } = load('record.mjs') as {
  howToRun: (args: string[]) => string
  recordFile: (build: { root: string; cwd: string; args: string[]; env: Record<string, string> }) => string
  readRecords: (files: Files, state: string, now: number) => { live: { name: string }[]; gone: string[] }
  isCleaningDue: (last: number | null, now: number) => boolean
}
const { planCleaning } = load('plan.mjs') as {
  planCleaning: (of: { files: Files; root: string; records: { units: string[] }[]; since: number }) => Plan
}

const ROOT = join(process.cwd(), 'no-such-worktree')
const DAY = 24 * 60 * 60 * 1000

/** A tree in memory from `/` paths below ROOT; folders come from the paths, a path ending in `/` is an empty folder. */
function treeOf(entries: Record<string, { text?: string; at?: number; link?: boolean }>): Files {
  const nodes = new Map<string, { kind: Entry['kind']; text: string | null; at: number }>()
  for (const [name, { text, at = 0, link }] of Object.entries(entries)) {
    const parts = name.split('/')
    for (let i = 1; i < parts.length; i++) {
      const dir = parts.slice(0, i).join('/')
      if (!nodes.has(dir)) nodes.set(dir, { kind: 'dir', text: null, at })
    }
    if (!name.endsWith('/')) nodes.set(name, { kind: link ? 'link' : 'file', text: text ?? '', at })
  }
  const inTree = (path: string) => path.slice(ROOT.length + 1).replace(/\\/g, '/')
  return {
    list: (dir) => {
      const prefix = inTree(dir) === '' ? '' : `${inTree(dir)}/`
      return [...nodes]
        .filter(([name]) => name.startsWith(prefix) && name !== '' && !name.slice(prefix.length).includes('/') && name !== prefix)
        .map(([name, node]) => ({ name: name.slice(prefix.length), kind: node.kind }))
        .filter((e) => e.name !== '')
    },
    mtime: (file) => nodes.get(inTree(file))?.at ?? null,
    read: (file) => nodes.get(inTree(file))?.text ?? null,
  }
}

describe('build-output record — which commands are the same build', () => {
  const file = (command: string, more: { cwd?: string; env?: Record<string, string> } = {}) =>
    recordFile({ root: ROOT, cwd: join(ROOT, more.cwd ?? ''), args: command.split(' '), env: more.env ?? {} })

  it('drops what does not change the build, and everything after --', () => {
    const plain = file('test -p agent')
    for (const same of [
      'test --message-format=json -p agent',
      'test --message-format json -p agent',
      'test -p agent --no-run -vv -q',
      'test -p agent -j 4 --color never --timings --locked --offline',
      'test -j4 -p agent -- --test-threads=4 some_test',
    ]) {
      expect(file(same), same).toBe(plain)
    }
  })

  it('keeps apart subcommands, packages, features and target selectors', () => {
    const commands = [
      'build -p agent',
      'check -p agent',
      'test -p agent',
      'test -p daemon',
      'test -p agent --all-features',
      'test -p agent --features ws',
      'test -p agent --test one',
      'test -p agent --test two',
      'test -p agent --lib',
    ]
    expect(new Set(commands.map((c) => file(c))).size).toBe(commands.length)
  })

  it('a test-name filter is another build than the unfiltered one, whatever its text', () => {
    expect(file('test -p agent one_name')).not.toBe(file('test -p agent'))
    expect(file('test -p agent one_name')).toBe(file('test -p agent other_name'))
  })

  it('the working directory and the environment that changes the build count, other variables do not', () => {
    const plain = file('build')
    expect(file('build', { cwd: 'src-tauri' })).not.toBe(plain)
    for (const name of ['RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'CARGO_BUILD_RUSTFLAGS', 'CARGO_PROFILE_DEV_DEBUG', 'TAURI_CONFIG']) {
      expect(file('build', { env: { [name]: 'x' } }), name).not.toBe(plain)
      expect(file('build', { env: { [name]: 'x' } }), name).not.toBe(file('build', { env: { [name]: 'y' } }))
    }
    expect(file('build', { env: { PATH: 'x', CARGO_HOME: 'y', RUST_LOG: 'z' } })).toBe(plain)
  })

  it('leaves another output folder and a non-JSON format alone', () => {
    const how = (command: string) => howToRun(command.split(' '))
    for (const c of ['--release', '-r', '--profile dev', '--profile=dev', '--target x', '--target-dir=x', '--message-format short']) {
      expect(how(`build ${c}`), c).toBe('direct')
    }
    expect(how('run -p app')).toBe('direct')
    expect(how('test -p agent -- --release')).toBe('record')
    expect(how('build --message-format=json-render-diagnostics')).toBe('own-json')
  })
})

describe('build-output record — when it goes', () => {
  const NOW = 100 * DAY
  const record = (rustc: string, age: number) => ({ text: JSON.stringify({ time: NOW - age, rustc, units: ['a/0'] }) })
  const read = (records: Record<string, { text: string }>) =>
    readRecords(treeOf(Object.fromEntries(Object.entries(records).map(([n, r]) => [`record-${n.repeat(16)}.json`, r]))), ROOT, NOW)

  it('after 14 days without its build', () => {
    const { live, gone } = read({ a: record('1', 0), b: record('1', 14 * DAY - 1), c: record('1', 14 * DAY) })
    expect(live.map((r) => r.name[7])).toEqual(['a', 'b'])
    expect(gone.map((n) => n[7])).toEqual(['c'])
  })

  it('when a newer record was made by another rustc', () => {
    expect(read({ a: record('1', 5), b: record('2', 1), c: record('1', 9) }).gone.map((n) => n[7])).toEqual(['a', 'c'])
  })

  it('when it is dated later than now, and then it does not say which rustc is current', () => {
    expect(read({ a: record('1', 5), b: record('2', -1), c: record('1', 0) }).gone.map((n) => n[7])).toEqual(['b'])
    expect(read({ b: record('2', -1) }).live).toEqual([])
  })

  it('when the file is not a record', () => {
    expect(read({ a: record('1', 5), b: { text: '{"time":' } }).gone.map((n) => n[7])).toEqual(['b'])
  })

  it('a cleaning is due a day after the last one, never without one on file', () => {
    expect(isCleaningDue(NOW - DAY, NOW)).toBe(true)
    expect(isCleaningDue(NOW - DAY + 1, NOW)).toBe(false)
    expect(isCleaningDue(null, NOW)).toBe(false)
  })
})

describe('build-output plan — what a cleaning takes', () => {
  const SINCE = 1_000_000
  const OLD = 1_000
  const hash = (n: number) => n.toString(16).padStart(16, '0')
  // Above 2^53: a hash read as a double would miss its unit.
  const fingerprint = (n: number) => 2n ** 63n + BigInt(n)
  const littleEndian = (value: bigint) =>
    value.toString(16).padStart(16, '0').match(/../g)?.reverse().join('') ?? ''

  /** Unit `n` of `pkg`, compiled from `at` to `at + 100`, that depends on the units `deps`. */
  function unit(pkg: string, n: number, more: { name?: string; at?: number; deps?: number[] } = {}) {
    const { name = `lib-${pkg}`, at = OLD, deps = [] } = more
    const home = `target/debug/build/${pkg}/${hash(n)}`
    const list = deps.map((d) => `[1,"dep",false,${fingerprint(d)}]`).join()
    return {
      [`${home}/fingerprint/invoked.timestamp`]: { at },
      [`${home}/fingerprint/${name}`]: { at: at + 100, text: littleEndian(fingerprint(n)) },
      [`${home}/fingerprint/${name}.json`]: { at: at + 100, text: `{"rustc":1,"deps":[${list}],"local":[]}` },
      [`${home}/out/lib.rlib`]: { at: at + 100 },
    }
  }
  const session = (folder: string, at: number) => ({ [`target/debug/incremental/${folder}/s-x-y.lock`]: { at } })
  const LOCK = { 'target/debug/.cargo-build-lock': {} }
  const plan = (tree: Parameters<typeof treeOf>[0], ...recorded: [string, number][]) =>
    planCleaning({
      files: treeOf({ ...LOCK, ...tree }),
      root: ROOT,
      records: [{ units: recorded.map(([pkg, n]) => `${pkg}/${hash(n)}`) }],
      since: SINCE,
    })

  it('keeps the units of a record with what they depend on, and takes the others', () => {
    const tree = { ...unit('app', 1, { deps: [2] }), ...unit('util', 2, { deps: [3] }), ...unit('leaf', 3), ...unit('app', 4) }
    expect(plan(tree, ['app', 1])).toEqual({ kept: 3, units: [`build/app/${hash(4)}`], incremental: [] })
  })

  it('keeps what was compiled since the last cleaning with its dependencies, compiled before it or not', () => {
    const tree = { ...unit('app', 1), ...unit('tool', 2, { at: SINCE + 1, deps: [3] }), ...unit('leaf', 3), ...unit('tool', 4, { at: SINCE }) }
    expect(plan(tree, ['app', 1]).units).toEqual([`build/tool/${hash(4)}`])
  })

  it('a build script run counts by the time in run/', () => {
    const at = (time: number) => ({
      [`target/debug/build/app/${hash(2)}/fingerprint/run-build-script-x`]: { at: OLD, text: 'x' },
      [`target/debug/build/app/${hash(2)}/run/invoked.timestamp`]: { at: time },
    })
    expect(plan({ ...unit('app', 1), ...at(SINCE + 1) }, ['app', 1]).units).toEqual([])
    expect(plan({ ...unit('app', 1), ...at(OLD) }, ['app', 1]).units).toEqual([`build/app/${hash(2)}`])
  })

  it('takes an empty doctest folder, and leaves every folder of another shape', () => {
    const tree = {
      ...unit('app', 1),
      [`target/debug/build/app/${hash(2)}/out/`]: { at: OLD },
      [`target/debug/build/app/${hash(3)}/out/file.txt`]: { at: OLD },
      [`target/debug/build/app/${hash(4)}/other/`]: { at: OLD },
      'target/debug/build/app/not-a-hash/fingerprint/lib-app': { at: OLD },
      'target/debug/build/app-0123456789abcdef/output': { at: OLD },
      'target/debug/build/file.txt': { at: OLD },
    }
    expect(plan(tree, ['app', 1]).units).toEqual([`build/app/${hash(2)}`])
  })

  it('names nothing outside build/ and incremental/', () => {
    const tree = {
      ...unit('app', 1),
      ...unit('app', 2),
      'target/debug/app.exe': { at: OLD },
      'target/debug/deps/old.rlib': { at: OLD },
      'target/debug/examples/x.exe': { at: OLD },
      'target/release/build/app/0123456789abcdef/fingerprint/lib-app': { at: OLD },
    }
    expect(plan(tree, ['app', 1])).toEqual({ kept: 1, units: [`build/app/${hash(2)}`], incremental: [] })
  })

  it('an incremental folder with two candidate owners stays while one of them stays', () => {
    const tree = {
      ...unit('app', 1, { name: 'lib-my-app' }),
      ...unit('app', 2, { name: 'test-lib-my-app', at: OLD + 20 }),
      ...unit('app', 3, { name: 'lib-my-app', at: OLD + 5_000 }),
      ...session('my_app-1abc', OLD + 50),
      ...session('my_app-2abc', OLD + 5_050),
    }
    expect(plan(tree, ['app', 1]).incremental).toEqual(['incremental/my_app-2abc'])
    expect(plan(tree, ['app', 2]).incremental).toEqual(['incremental/my_app-2abc'])
    expect(plan(tree, ['app', 3]).incremental).toEqual(['incremental/my_app-1abc'])
  })

  it('an incremental folder written since the last cleaning, or of another shape, stays', () => {
    const tree = {
      ...unit('app', 1),
      ...session('gone-1abc', SINCE + 1),
      ...session('gone-2abc', OLD),
      'target/debug/incremental/gone-3abc/other.txt': { at: OLD },
    }
    expect(plan(tree, ['app', 1]).incremental).toEqual(['incremental/gone-2abc'])
  })

  it('a link is not followed, wherever it stands', () => {
    const linked = (name: string) => ({ [name]: { link: true } })
    const tree = {
      ...unit('app', 1),
      ...linked(`target/debug/build/app/${hash(2)}`),
      ...linked('target/debug/build/other'),
      ...linked('target/debug/incremental/app-1abc'),
    }
    expect(plan(tree, ['app', 1])).toEqual({ kept: 1, units: [], incremental: [] })
    const behindLink = planCleaning({
      files: treeOf({ 'target': { link: true } }),
      root: ROOT,
      records: [{ units: [] }],
      since: SINCE,
    })
    expect(behindLink.why).toContain('not a real folder')
  })

  it('takes nothing when the layout is not the known one, or when there is no record', () => {
    const noUnits = plan({ 'target/debug/build/app/x/y': {} }, ['app', 1])
    expect([noUnits.why, noUnits.units]).toEqual(['no unit folder of the known shape', []])
    const others = unit('app', 1, { deps: [7, 8] })
    const unlinked = plan({ ...others, ...unit('util', 2) }, ['app', 1])
    expect([unlinked.why, unlinked.units]).toEqual(['no dependency in the fingerprint files leads to a unit folder', []])
    const none = planCleaning({ files: treeOf({ ...LOCK, ...unit('app', 1) }), root: ROOT, records: [], since: SINCE })
    expect([none.why, none.units]).toEqual(['no record', []])
  })
})
