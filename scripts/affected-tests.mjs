#!/usr/bin/env node
// scripts/affected-tests.mjs — which crates does the current change reach, and with which tests? For a wider local run the user asks for;
//   the normal flow runs only the tests of the change itself and leaves the rest to the full CI run (ADR-0605).
//
// Prints them one per line, with `#` lines for the reason; it runs nothing. The change = everything since the merge base with
//   origin/master, committed or not, untracked files included.
//   - a crate that has a changed file, or whose code or tests read one → its line of "Per-module commands" in
//     `.claude/skill-bindings/qa.md` (the only list of those commands);
//   - the crates that depend on a changed crate (normal, dev and build dependencies, transitive) → compiled with their tests;
//   - frontend files, and files a frontend test reads → the `frontend` line; a changed .rs file → `cargo fmt --check`.
// Who reads a file outside its own crate is found in the sources: a string literal with `../` that leads to a path outside the crate (from
//   the file or the crate's folder), a Rust path that climbs from `CARGO_MANIFEST_DIR` (see `climbs`), an import that leaves `src/`. The path
//   exists, or the change removed it. A crate that only takes the repository root that way and joins names later: what it reads stands in
//   ROOT_READS, by hand. A script that stands in a crate's commands is an input of that crate.
// "cannot tell what reads X — start a full CI run" = no rule places X and CI does not ignore it, or a source builds a path that the scan
//   sees and cannot follow, so its crate might read X.
// Not covered, left to the full CI run:
//   - a root path that ROOT_READS does not name, when X has another reader (the daemon test that looks for one variable name in
//     package.json, scripts/ and .github/ is one);
//   - a path in a form the scan does not see, and so does not report: the crate's folder behind a const or from a helper function, a
//     `p.pop();` of its own, `env::var("OUT_DIR")`, a computed name that climbs from another folder than the crate's;
//   - the isolation gates, and tests of crates that are only compiled here;
//   - a crate that compiles only with the features of its neighbours: the compile check is one call, which merges them.
// Usage: `node scripts/affected-tests.mjs [--base <ref>]` (cwd-independent). Exit 1 = git, cargo or qa.md could not be read.
// Tests: `src/util/affectedTests.test.ts`.
import { existsSync, readFileSync, statSync } from 'node:fs'
import { join, posix, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

import { WORKFLOW, isExcluded, readPathFilter } from './ci-paths.mjs'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const QA = '.claude/skill-bindings/qa.md'

// Two rows of the command table that are not workspace crates.
export const FRONTEND = 'frontend'
export const PLUGIN = 'built-in plugin'
const PLUGIN_DIR = 'plugins/builtin-agent-harnesses'

// They set how every crate is compiled.
const EVERY_CRATE = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']
const FRONTEND_FILES = /^(src\/|public\/|index\.html$|package(-lock)?\.json$|tsconfig[^/]*\.json$|vite(st)?\.config\.)/

// What is read by a path joined from the repository root (a trailing `/` = the folder). `src/util/affectedTests.test.ts` fails when a crate
//   climbs to the root and has no entry; whether the entry names everything it reads is not checked.
export const ROOT_READS = {
  'engram-dashboard-agent': ['runtime.lock.toml', 'plugins/'],
  'engram-dashboard-cli': ['defaults/', 'prompts/'],
  'engram-dashboard-daemon': ['defaults/', 'plugins/', 'prompts/', 'runtime.lock.toml', 'scripts/build-release.ps1'],
  'engram-dashboard-plugin-host': [], // the root is only where a hand-run test keeps its scratch folder
  [FRONTEND]: ['scripts/', QA, WORKFLOW, 'src-tauri/tauri.conf.json', 'src-tauri/tauri.dev.conf.json'],
}

/** The table under "Per-module commands" → Map(row name → its commands). A row = names split by ` · `, then the commands, each in
 *  backticks and nothing else in backticks; `<name>` = the row name. */
export function readCommands(qa) {
  const section = qa.replace(/\r\n/g, '\n').split(/^### /m).find((s) => s.startsWith('Per-module commands\n'))
  if (!section) throw new Error(`${QA} has no section "Per-module commands"`)
  const commands = new Map()
  for (const line of section.split('\n')) {
    const row = line.match(/^\| ([^|]+) \| (.+) \|$/)
    if (!row || /^(Module|-+)$/.test(row[1])) continue
    for (const name of row[1].split(' · ')) {
      commands.set(name, [...row[2].matchAll(/`([^`]+)`/g)].map(([, command]) => command.replaceAll('<name>', name)))
    }
  }
  return commands
}

/** A crate's row name in that table. */
export const rowOf = (owner) => (owner === 'engram-dashboard' ? 'shell' : owner.replace(/^engram-dashboard-/, ''))

const ownerOf = (file, crates) => {
  const crate = crates.filter((c) => file.startsWith(`${c.dir}/`)).sort((a, b) => b.dir.length - a.dir.length)[0]
  if (crate) return crate
  if (file.startsWith(`${PLUGIN_DIR}/`)) return { name: PLUGIN, dir: PLUGIN_DIR }
  return file.startsWith('src/') ? { name: FRONTEND, dir: 'src' } : null
}

// What may follow a path in an expression: a step of no effect, or one that changes the path.
const PATH_STEPS = [
  [/^(?:[\s)?]+|\.(?:unwrap|to_path_buf|to_owned|as_path|canonicalize)\(\)|\.expect\(\s*"[^"]*"\s*,?\s*\)|\.map\(\|(\w+)\| \1\.to_path_buf\(\)\))/, (path) => path],
  [/^\.(?:parent\(\)|and_then\(\|(\w+)\| \1\.parent\(\)\)|and_then\((?:\w+::)*Path::parent\))/, (path) => posix.join(path, '..')],
  [/^\.ancestors\(\)\s*\.nth\((\d+)\)/, (path, n) => posix.join(path, '../'.repeat(Number(n)))],
  [/^\.join\(\s*"([^"\\]*)"\s*,?\s*\)/, (path, name) => posix.join(path, name)],
]

/** `path` after the steps that open `code`; `rest` = what follows them. `isLost` = another way up follows, or a computed name while the path
 *  is still the crate's folder `dir`: that name may hold `../`. Behind any other folder a computed name counts as inside it. */
function follow(path, code, dir) {
  let rest = code
  for (;;) {
    const step = PATH_STEPS.map(([shape, apply]) => [rest.match(shape), apply]).find(([m]) => m)
    if (!step) return { path, rest, isLost: /^\.(parent|ancestors|and_then|map|pop)\b/.test(rest) || (path === dir && rest.startsWith('.join(')) }
    const [[text, ...groups], apply] = step
    path = apply(path, groups[0])
    rest = rest.slice(text.length)
  }
}

/** The paths a Rust source builds from its crate's folder `dir`, as `{ path }` from the repository root or `{ lost }` = the line of one this
 *  cannot follow. It looks at expressions that start with `CARGO_MANIFEST_DIR` or `env!("OUT_DIR")` and at the uses of a `let` name such an
 *  expression gives, in the same function; the forms it does not see are listed at the top. */
export function climbs(source, dir) {
  const code = source.replace(/\r\n/g, '\n').replace(/(^|\s)\/\/.*$/gm, '$1')
  const found = []
  const lineAt = (index) => code.slice(code.lastIndexOf('\n', index) + 1).split('\n', 1)[0].trim()
  for (const m of code.matchAll(/env!\(\s*"OUT_DIR"\s*,?\s*\)/g)) found.push({ lost: lineAt(m.index) })
  for (const m of code.matchAll(/env!\(\s*"CARGO_MANIFEST_DIR"\s*,?\s*\)|\benv::var(?:_os)?\(\s*"CARGO_MANIFEST_DIR"\s*\)/g)) {
    const before = code.slice(0, m.index)
    let start = dir
    let after = code.slice(m.index + m[0].length)
    if (/\bconcat!\(\s*$/.test(before)) {
      const pieces = after.match(/^((?:\s*,\s*"[^"\\]*")*)\s*,?\s*\)/)
      if (!pieces) {
        found.push({ lost: lineAt(m.index) })
        continue
      }
      start += [...pieces[1].matchAll(/"([^"]*)"/g)].map(([, text]) => text).join('')
      after = after.slice(pieces[0].length)
    }
    const { path, rest, isLost } = follow(posix.normalize(start), after, dir)
    found.push(isLost ? { lost: lineAt(m.index) } : { path })
    const name = before.match(/\blet (?:mut )?(\w+)(?:: [^=;]+)? =[^;{}]*$/)?.[1]
    if (isLost || !name || !rest.startsWith(';')) continue
    const scope = rest.split(/\n\s*(?:pub(?:\([\w ]+\))? )?(?:async )?fn /, 1)[0]
    for (const use of scope.matchAll(new RegExp(`\\b${name}(?=\\s*\\.(?:parent|ancestors|join)\\()`, 'g'))) {
      const next = follow(path, scope.slice(use.index + name.length), dir)
      found.push(next.isLost ? { lost: lineAt(code.length - rest.length + use.index) } : { path: next.path })
    }
  }
  return found
}

/** Who reads which path outside its own folder: `{ owner, path }` (`path` = '' for the repository root), or `{ owner, lost }` for a path
 *  that cannot be followed (`lost` = the place). `exists` takes a `/` path. */
export function findReads(files, read, exists, crates) {
  const reads = new Map()
  const add = (owner, path) => reads.set(`${owner.name}\n${path}`, { owner: owner.name, path })
  /** The first of the names that exists, when it lies outside the owner's folder. */
  const note = (owner, names) => {
    const hit = names[0] === '.' ? '' : names.find(exists)
    if (names[0].startsWith('..') || hit === undefined || hit === owner.dir || hit.startsWith(`${owner.dir}/`)) return
    // A folder above the crates (`crates`) is a step on the way, not something read.
    if (hit === '' || !crates.some((c) => c.dir.startsWith(`${hit}/`))) add(owner, hit)
  }
  for (const file of files) {
    const owner = ownerOf(file, crates)
    if (!owner) continue
    const isRust = file.endsWith('.rs')
    const isScript = owner.name === FRONTEND && /\.tsx?$/.test(file)
    // A guest crate's manifest names its path dependencies the same way; those of a workspace crate are cargo's to know.
    const isGuest = file.endsWith('/Cargo.toml') && file !== `${owner.dir}/Cargo.toml` || file === `${PLUGIN_DIR}/Cargo.toml`
    if (!isRust && !isScript && !isGuest) continue
    const from = [posix.dirname(file), ...(isRust ? [owner.dir] : [])]
    const literal = isScript ? /['"]((?:\.\.\/)+[^'"\n]*|(?:crates|src-tauri)\/[^'"\n]*)['"]/g : /"\/?((?:\.\.\/)+[^"\\\n]*)"/g
    const source = read(file)
    for (const { path, lost } of isRust ? climbs(source, owner.dir) : []) {
      if (lost) reads.set(`${file}\n${lost}`, { owner: owner.name, lost: `${file}: ${lost}` })
      else note(owner, [path.replace(/\/$/, '')])
    }
    for (const line of source.split('\n')) {
      if (/^\s*(\/\/|\*|#(?!\[))/.test(line)) continue
      for (const [, text] of line.matchAll(literal)) {
        const target = text.replace(/\?raw$/, '')
        const bases = target.startsWith('../') ? from : ['.']
        for (const base of bases) {
          const path = posix.normalize(posix.join(base, target)).replace(/\/$/, '')
          note(owner, isScript ? [path, `${path}.ts`, `${path}.tsx`] : [path])
        }
      }
    }
  }
  return [...reads.values()]
}

const covers = (path, file) => (path.endsWith('/') ? file.startsWith(path) : file === path || file.startsWith(`${path}/`))

/** `onDisk`, and also true for what the change removed: a reader of a deleted or renamed file still names the old path. */
export const existsOrRemoved = (changed, onDisk) => {
  const removed = changed.filter((file) => !onDisk(file))
  return (path) => onDisk(path) || removed.some((file) => covers(path, file))
}

/** What to run for `changed`. `crates` = `{ name, dir, deps }` of the workspace; `reads` = `findReads`; `isIgnored` = CI ignores the file. */
export function plan(changed, crates, reads, commands, isIgnored) {
  const why = new Map() // row owner → the first file that asks for it
  const order = [...crates.map((c) => c.name), PLUGIN, FRONTEND]
  const lost = reads.filter((r) => r.lost)
  const unplaced = []
  const ask = (owner, file) => why.has(owner) || why.set(owner, file)
  const edited = new Set()
  for (const file of changed) {
    let known = false
    const mark = (owner) => {
      known = true
      ask(owner, file)
    }
    const owner = ownerOf(file, crates)
    if (owner && owner.name !== FRONTEND) {
      mark(owner.name)
      if (owner.name !== PLUGIN) edited.add(owner.name)
    }
    if (FRONTEND_FILES.test(file)) mark(FRONTEND)
    if (EVERY_CRATE.includes(file)) for (const c of crates) mark(c.name)
    if (file === 'rust-toolchain.toml') mark(PLUGIN)
    for (const [reader, paths] of Object.entries(ROOT_READS)) if (paths.some((p) => covers(p, file))) mark(reader)
    for (const { owner: reader, path } of reads) if (path && covers(path, file)) mark(reader)
    for (const reader of order) if (commands.get(rowOf(reader))?.some((command) => command.split(' ').includes(file))) mark(reader)
    if (!known) unplaced.push(file)
  }
  const blind = lost.filter((r) => !why.has(r.owner))
  const unknown = changed.filter((file) => !isIgnored(file) && (blind.length > 0 || unplaced.includes(file)))
  const unread = unplaced.filter((file) => !unknown.includes(file))
  const dependents = new Set()
  const queue = [...edited]
  while (queue.length > 0) {
    const name = queue.pop()
    for (const c of crates) {
      if (!c.deps.includes(name) || dependents.has(c.name) || c.name === name) continue
      dependents.add(c.name)
      queue.push(c.name)
    }
  }
  const compile = [...dependents].filter((name) => !why.has(name)).sort()
  const blocks = []
  const said = new Set()
  const block = (reason, lines) => {
    const fresh = lines.filter((l) => !said.has(l) && said.add(l))
    if (fresh.length > 0) blocks.push({ reason, lines: fresh })
  }
  const rust = changed.filter((f) => f.endsWith('.rs'))
  if (rust.some((f) => !f.startsWith(`${PLUGIN_DIR}/`))) block('a .rs file changed', ['cargo fmt --check'])
  if (rust.some((f) => f.startsWith(`${PLUGIN_DIR}/`))) block('a .rs file of the built-in plugin changed', [`cargo fmt --check --manifest-path ${PLUGIN_DIR}/Cargo.toml`])
  for (const owner of order.filter((o) => why.has(o))) {
    const lines = commands.get(rowOf(owner))
    if (!lines?.length) throw new Error(`${QA} "Per-module commands" has no command for ${rowOf(owner)}`)
    block(`${rowOf(owner)}: ${why.get(owner)}`, lines)
  }
  if (compile.length > 0) block('they depend on a changed crate: compiled with their tests, not run', [`cargo check --tests ${compile.map((n) => `-p ${n}`).join(' ')}`])
  return { blocks, unread, unknown, blind: blind.map((r) => r.lost) }
}

export function render({ blocks, unread, unknown, blind }) {
  const some = (files) => `${files.slice(0, 10).join(' · ')}${files.length > 10 ? ` · and ${files.length - 10} more` : ''}`
  const out = blocks.flatMap(({ reason, lines }) => [`# ${reason}`, ...lines])
  if (blocks.length === 0 && unknown.length === 0) out.push('# nothing to run: no crate and no frontend check reads a changed file')
  if (unread.length > 0) out.push(`# read by none of these: ${some(unread)}`)
  if (unknown.length > 0) out.push(`# cannot tell what reads ${some(unknown)} — start a full CI run`)
  if (unknown.length > 0) out.push(...blind.map((place) => `#   a path it cannot follow: ${place}`))
  return out
}

function run(cmd, args) {
  const r = spawnSync(cmd, args, { cwd: ROOT, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 })
  if (r.error || r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed\n${r.error?.message ?? r.stderr}`)
  return r.stdout
}
const list = (args) => run('git', args).split('\0').filter(Boolean)

/** The workspace crates with their folder and the workspace crates they depend on, of every kind. */
export function workspaceCrates(metadata) {
  const root = metadata.workspace_root.replaceAll('\\', '/')
  const dirOf = (path) => path.replaceAll('\\', '/').slice(root.length + 1)
  const names = new Set(metadata.packages.map((p) => p.name))
  return metadata.packages.map((p) => ({
    name: p.name,
    dir: posix.dirname(dirOf(p.manifest_path)),
    deps: [...new Set(p.dependencies.filter((d) => d.path && names.has(d.name) && d.name !== p.name).map((d) => d.name))],
  }))
}

function main(argv) {
  const usage = 'usage: node scripts/affected-tests.mjs [--base <ref>]'
  if (argv.length !== 0 && (argv.length !== 2 || argv[0] !== '--base')) throw new Error(usage)
  const ref = argv[1] ?? 'origin/master'
  const base = run('git', ['merge-base', 'HEAD', ref]).trim()
  const changed = [
    ...new Set([
      ...list(['diff', '--name-only', '--no-renames', '-z', base]),
      ...list(['diff', '--name-only', '--no-renames', '-z', '--cached', base]),
      ...list(['ls-files', '-z', '--others', '--exclude-standard']),
    ]),
  ].sort()
  const crates = workspaceCrates(JSON.parse(run('cargo', ['metadata', '--no-deps', '--format-version', '1'])))
  const sources = list(['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', 'crates', 'src-tauri', 'plugins', 'src']).filter((f) => existsSync(join(ROOT, f)))
  const text = (f) => readFileSync(join(ROOT, f), 'utf8')
  const onDisk = (path) => existsSync(join(ROOT, path)) && (!/^(crates|src-tauri)$/.test(path) || !statSync(join(ROOT, path)).isDirectory())
  const reads = findReads(sources, text, existsOrRemoved(changed, onDisk), crates)
  const patterns = readPathFilter(text(WORKFLOW))
  const result = plan(changed, crates, reads, readCommands(text(QA)), (f) => isExcluded(f, patterns))
  console.log(`# ${changed.length} changed file(s) since ${base.slice(0, 8)} (merge base with ${ref})`)
  for (const line of render(result)) console.log(line)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2))
  } catch (e) {
    process.stderr.write(`affected-tests: ${e.message}\n`)
    process.exitCode = 1
  }
}
