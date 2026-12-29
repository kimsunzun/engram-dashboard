// ADR-0544: `scripts/affected-tests.mjs` — which checks a set of changed files asks for. The mapping is driven over a small tree in memory; the
//   last block runs the scan over this repository: every crate has its commands in the qa binding, and a crate that the scan sees taking the
//   repository root has an entry in ROOT_READS (that the entry is complete is not checked).
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { describe, expect, it } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  readFileSync(path: string, enc: string): string
  existsSync(path: string): boolean
  readdirSync(path: string): string[]
  createRequire(filename: string): (id: string) => unknown
  spawnSync(cmd: string, args: string[], opts: { encoding: string; maxBuffer: number }): { status: number | null; stdout: string }
}
declare const process: { cwd(): string }

const { join } = require('node:path')
const { readFileSync, existsSync, readdirSync } = require('node:fs')
const { createRequire } = require('node:module')
const { spawnSync } = require('node:child_process')

type Crate = { name: string; dir: string; deps: string[] }
type Read = { owner: string; path?: string; lost?: string }
type Plan = { blocks: { reason: string; lines: string[] }[]; unread: string[]; unknown: string[]; blind: string[] }

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const { readCommands, rowOf, climbs, findReads, existsOrRemoved, plan, render, ROOT_READS } = nodeRequire(join(process.cwd(), 'scripts', 'affected-tests.mjs')) as {
  readCommands: (qa: string) => Map<string, string[]>
  rowOf: (owner: string) => string
  findReads: (files: string[], read: (f: string) => string, exists: (p: string) => boolean, crates: Crate[]) => Read[]
  climbs: (source: string, dir: string) => { path?: string; lost?: string }[]
  existsOrRemoved: (changed: string[], onDisk: (p: string) => boolean) => (p: string) => boolean
  plan: (changed: string[], crates: Crate[], reads: Read[], commands: Map<string, string[]>, isIgnored: (f: string) => boolean) => Plan
  render: (p: Plan) => string[]
  ROOT_READS: Record<string, string[]>
}

const QA = readFileSync(join(process.cwd(), '.claude/skill-bindings/qa.md'), 'utf8')
const COMMANDS = readCommands(QA)

const crate = (name: string, ...deps: string[]): Crate => ({
  name: name === 'shell' ? 'engram-dashboard' : `engram-dashboard-${name}`,
  dir: name === 'shell' ? 'src-tauri' : `crates/engram-dashboard-${name}`,
  deps: deps.map((d) => `engram-dashboard-${d}`),
})
const CRATES = [crate('base'), crate('agent', 'base'), crate('daemon', 'agent'), crate('cli', 'agent'), crate('plugin-host'), crate('protocol'), crate('shell', 'protocol', 'daemon')]

const SOURCES: Record<string, string> = {
  'crates/engram-dashboard-agent/src/lib.rs': 'const G: &str = include_str!("../tests/own.json");\n// include_str!("../../engram-dashboard-base/src/lib.rs")',
  'crates/engram-dashboard-daemon/tests/a.rs': '#[path = "../../engram-dashboard-agent/tests/support/fake.rs"]\nmod fake;\nlet p = dir.join("../../plugins");\nlet bad = "../not/there";',
  'crates/engram-dashboard-daemon/src/root.rs': 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")',
  'src-tauri/src/theme.rs': 'let css = include_str!("../../src/styles/theme.css");',
  'src/api/client.ts': "import type { A } from '../../crates/engram-dashboard-protocol/bindings/A'\nimport x from '../lib/x'",
  'src/api/wire.test.ts': "import source from '../../src-tauri/src/wire.rs?raw'",
  'plugins/builtin-agent-harnesses/Cargo.toml': 'api = { path = "../../crates/engram-dashboard-base" }',
}
const PRESENT = new Set([
  'crates/engram-dashboard-agent/tests/own.json',
  'crates/engram-dashboard-agent/tests/support/fake.rs',
  'crates/engram-dashboard-base',
  'crates/engram-dashboard-base/src/lib.rs',
  'crates/engram-dashboard-protocol/bindings/A.ts',
  'plugins',
  'src-tauri/src/wire.rs',
  'src/lib/x.ts',
  'src/styles/theme.css',
])
const readsOf = (sources: Record<string, string>, exists = (p: string) => PRESENT.has(p)) => findReads(Object.keys(sources), (f) => sources[f], exists, CRATES)
const READS = readsOf(SOURCES)
const isIgnored = (file: string) => file.startsWith('docs/')

/** The commands for `changed`, without the reasons. */
const commandsFor = (...changed: string[]) => plan(changed, CRATES, READS, COMMANDS, isIgnored).blocks.flatMap((b) => b.lines)
const FRONTEND = ['npm test', 'npx tsc --noEmit']
const DAEMON = ['node scripts/build-plugins.mjs', 'cargo test -p engram-dashboard-daemon -- --test-threads=4']

describe('affected-tests — who reads a file outside its own folder', () => {
  it('finds existing paths that literals and imports lead to, and nothing in comments, inside the crate or missing', () => {
    expect(READS.map((r) => `${rowOf(r.owner)} <- ${r.path || '(root)'}`).sort()).toEqual([
      'built-in plugin <- crates/engram-dashboard-base',
      'daemon <- (root)',
      'daemon <- crates/engram-dashboard-agent/tests/support/fake.rs',
      'daemon <- plugins',
      'frontend <- crates/engram-dashboard-protocol/bindings/A.ts',
      'frontend <- src-tauri/src/wire.rs',
      'shell <- src/styles/theme.css',
    ])
  })

  it('follows a path from the crate folder: parents, ancestors, joined names, concat!, a let name', () => {
    const paths = (source: string) => climbs(source, 'crates/x').map((c) => c.path?.replace(/\/$/, '') ?? 'lost')
    const M = 'env!("CARGO_MANIFEST_DIR")'
    expect(paths(`PathBuf::from(${M}) // .../crates/x\n    .parent()\n    .and_then(|p| p.parent())\n    .expect("root")\n    .join("prompts/a.md")`)).toEqual(['prompts/a.md'])
    expect(paths(`Path::new(${M}).ancestors().nth(2).unwrap().join("defaults").join(name)`)).toEqual(['defaults'])
    expect(paths(`Path::new(${M}).join("..").join("..").join("a.toml")`)).toEqual(['a.toml'])
    expect(paths(`const F: &str = concat!(\n    ${M},\n    "/../..",\n    "/a.toml",\n);`)).toEqual(['a.toml'])
    const variable = `fn a() {\n    let dir = PathBuf::from(${M});\n    dir.parent().and_then(Path::parent).unwrap().join("b.toml")\n}\n`
    expect(paths(`${variable}fn b() {\n    dir.join("../../not-this-one")\n}`)).toEqual(['crates/x', 'b.toml'])
  })

  it('a path it cannot follow is lost, not left out', () => {
    for (const source of [
      'include!(concat!(env!("OUT_DIR"), "/made.rs"));',
      'concat!(env!("CARGO_MANIFEST_DIR"), $name)',
      'Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().find(|p| p.join(".git").exists())',
      'let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));\nlet root = dir.ancestors().last();',
      'Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../{name}"))',
      'let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));\nlet file = dir.join(&relative);',
    ]) {
      expect(climbs(source, 'crates/x').filter((c) => c.lost), source).toHaveLength(1)
    }
    // Below a folder of the crate a computed name is taken as inside it.
    expect(climbs('Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)', 'crates/x')).toEqual([{ path: 'crates/x/tests' }])
  })
})

describe('affected-tests — what a change asks for', () => {
  it('a crate: its own tests, and a compile check of everything above it, dev dependencies and steps between included', () => {
    expect(commandsFor('crates/engram-dashboard-agent/src/lib.rs')).toEqual([
      'cargo fmt --check',
      'cargo test -p engram-dashboard-agent -- --test-threads=4',
      'cargo check --tests -p engram-dashboard -p engram-dashboard-cli -p engram-dashboard-daemon',
    ])
  })

  it('a file of one crate that another reads: both are tested', () => {
    expect(commandsFor('crates/engram-dashboard-agent/tests/support/fake.rs')).toEqual([
      'cargo fmt --check',
      'cargo test -p engram-dashboard-agent -- --test-threads=4',
      ...DAEMON,
      'cargo check --tests -p engram-dashboard -p engram-dashboard-cli',
    ])
  })

  it('frontend files and configuration; a style sheet the shell compiles in; a Rust file a frontend test reads', () => {
    expect(commandsFor('src/app.tsx')).toEqual(FRONTEND)
    expect(commandsFor('vitest.config.ts', 'package-lock.json')).toEqual(FRONTEND)
    expect(commandsFor('src/styles/theme.css')).toEqual(['cargo test -p engram-dashboard', ...FRONTEND])
    expect(commandsFor('src-tauri/src/wire.rs')).toEqual(['cargo fmt --check', 'cargo test -p engram-dashboard', ...FRONTEND])
  })

  it('files at the repository root and beside the crates', () => {
    expect(commandsFor('prompts/engram-help.md')).toEqual([...DAEMON, 'cargo test -p engram-dashboard-cli --bins --test engram_cli -- --test-threads=4'])
    expect(commandsFor('scripts/check-hangul.mjs')).toEqual(FRONTEND)
    expect(commandsFor('.claude/skill-bindings/qa.md')).toEqual(FRONTEND)
    for (const c of CRATES) expect(commandsFor('Cargo.lock')).toEqual(expect.arrayContaining(COMMANDS.get(rowOf(c.name))!))
  })

  it('the built-in plugin: its own formatting and tests, the crates that load it, one build of the modules', () => {
    const lines = commandsFor('plugins/builtin-agent-harnesses/src/lib.rs')
    expect(lines[0]).toBe('cargo fmt --check --manifest-path plugins/builtin-agent-harnesses/Cargo.toml')
    expect(lines).toEqual(expect.arrayContaining([...DAEMON, ...COMMANDS.get('built-in plugin')!]))
    expect(lines.filter((l) => l === 'node scripts/build-plugins.mjs')).toHaveLength(1)
    expect(lines).not.toContain('cargo fmt --check')
  })

  it('a deleted or renamed file still asks for the crate that names it', () => {
    const fixture = 'crates/engram-dashboard-protocol/tests/golden.json'
    const sources = { 'crates/engram-dashboard-daemon/tests/b.rs': 'include_str!("../../engram-dashboard-protocol/tests/golden.json")' }
    const changed = [fixture, 'crates/engram-dashboard-protocol/tests/renamed.json']
    const reads = readsOf(sources, existsOrRemoved(changed, (p) => p === changed[1]))
    expect(plan(changed, CRATES, reads, COMMANDS, isIgnored).blocks.flatMap((b) => b.lines)).toEqual(expect.arrayContaining(DAEMON))
    // The folder of the last file that went counts too.
    expect(existsOrRemoved([fixture], () => false)('crates/engram-dashboard-protocol/tests')).toBe(true)
  })

  it('the script that builds the plugin modules: every crate whose commands start with it', () => {
    const lines = commandsFor('scripts/build-plugins.mjs')
    for (const row of ['daemon', 'plugin-host', 'built-in plugin', 'frontend']) expect(lines, row).toEqual(expect.arrayContaining(COMMANDS.get(row)!))
  })

  it('nothing relevant: says so and names the files', () => {
    const nothing = plan(['docs/README.md'], CRATES, READS, COMMANDS, isIgnored)
    expect(render(nothing)).toEqual([
      '# nothing to run: no crate and no frontend check reads a changed file',
      '# read by none of these: docs/README.md',
    ])
  })

  it('cannot tell: a file no rule places, and any file CI looks at while a crate builds a path that cannot be followed', () => {
    const unplaced = plan(['docs/README.md', 'launch/x.bat'], CRATES, READS, COMMANDS, isIgnored)
    expect(render(unplaced)).toEqual(['# read by none of these: docs/README.md', '# cannot tell what reads launch/x.bat — start a full CI run'])
    const file = 'crates/engram-dashboard-cli/src/lib.rs'
    const line = 'let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../{name}"));'
    const reads = readsOf({ [file]: line })
    expect(render(plan(['docs/README.md', 'src/app.tsx'], CRATES, reads, COMMANDS, isIgnored)).slice(-2)).toEqual([
      '# cannot tell what reads src/app.tsx — start a full CI run',
      `#   a path it cannot follow: ${file}: ${line}`,
    ])
    // That crate is tested anyway.
    expect(plan([file], CRATES, reads, COMMANDS, isIgnored).unknown).toEqual([])
  })

  it('a crate without a row in the qa binding stops it', () => {
    expect(() => plan(['crates/engram-dashboard-new/src/lib.rs'], [crate('new')], [], COMMANDS, isIgnored)).toThrow('no command for new')
  })
})

describe('affected-tests — over this repository', () => {
  const listed = spawnSync('git', ['ls-files', '-z', '--', 'crates', 'src-tauri', 'plugins', 'src'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  const files = listed.stdout.split('\0').filter((f) => f !== '' && existsSync(f))
  const crates: Crate[] = [...readdirSync('crates').filter((d) => existsSync(`crates/${d}/Cargo.toml`)).map((d) => ({ name: d, dir: `crates/${d}`, deps: [] })), { name: 'engram-dashboard', dir: 'src-tauri', deps: [] }]

  it('every crate has commands in the qa binding', () => {
    expect(listed.status).toBe(0)
    expect(crates.length).toBeGreaterThan(1)
    for (const c of [...crates.map((x) => x.name), 'built-in plugin', 'frontend']) expect(COMMANDS.get(rowOf(c)), c).toBeTruthy()
    for (const [row, lines] of COMMANDS) for (const line of lines) expect(line, row).toMatch(/^(cargo (test|check)|node|npm|npx) /)
  })

  it('a crate that is seen to take the repository root has an entry in ROOT_READS', () => {
    const reads = findReads(files, (f) => readFileSync(f, 'utf8'), existsSync, crates)
    const climbing = reads.filter((r) => r.path === '').map((r) => r.owner)
    expect(climbing).toContain('engram-dashboard-daemon')
    expect(Object.keys(ROOT_READS)).toEqual(expect.arrayContaining(climbing))
    // A hang guard: nothing here measures time, and it reads every source file of the repository, which passed the default 5 s on a slow machine (T-308).
  }, 60_000)
})
