#!/usr/bin/env node
// scripts/affected-tests.mjs — which local checks does the current change need before a push? (ADR-0544 decision 5)
//
// Prints them one per line, with `#` lines for the reason; it runs nothing. The change = everything since the merge base with
//   origin/master, committed or not, untracked files included.
//   - a crate that has a changed file, or whose code or tests read one → its line of "Per-module commands" in
//     `.claude/skill-bindings/qa.md` (the only list of those commands);
//   - the crates that depend on a changed crate (normal, dev and build dependencies, transitive) → compiled with their tests;
//   - frontend files, and files a frontend test reads → the `frontend` line; a changed .rs file → `cargo fmt --check`.
// Who reads a file outside its own crate is found in the sources: a string literal with `../` that leads to an existing path outside the
//   crate (from the file or the crate's folder), an import that leaves `src/`. What code reaches from the repository root by joining names
//   cannot be found that way and stands in ROOT_READS.
// Not covered, left to the full CI run: the daemon test that looks for one variable name in package.json, scripts/, .github/ and launch/ ·
//   the isolation gates · tests of crates that are only compiled here.
// Usage: `node scripts/affected-tests.mjs [--base <ref>]` (cwd-independent). Exit 1 = git, cargo or qa.md could not be read.
// Tests: `src/util/affectedTests.test.ts`.
import { existsSync, readFileSync, statSync } from 'node:fs'
import { join, posix, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const QA = '.claude/skill-bindings/qa.md'

// Two rows of the command table that are not workspace crates.
export const FRONTEND = 'frontend'
export const PLUGIN = 'built-in plugin'
const PLUGIN_DIR = 'plugins/builtin-agent-harnesses'

// They set how every crate is compiled.
const EVERY_CRATE = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']
const FRONTEND_FILES = /^(src\/|public\/|index\.html$|package(-lock)?\.json$|tsconfig[^/]*\.json$|vite(st)?\.config\.)/

// What is read by a path joined from the repository root (a trailing `/` = the folder). A crate that starts to climb to the root and is not
//   here fails `src/util/affectedTests.test.ts`.
export const ROOT_READS = {
  'engram-dashboard-agent': ['runtime.lock.toml', 'plugins/'],
  'engram-dashboard-cli': ['defaults/', 'prompts/'],
  'engram-dashboard-daemon': ['defaults/', 'plugins/', 'prompts/', 'runtime.lock.toml', 'scripts/build-release.ps1'],
  [FRONTEND]: ['scripts/', QA, '.github/workflows/ci.yml', 'src-tauri/tauri.conf.json', 'src-tauri/tauri.dev.conf.json'],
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

/** Who reads which path outside its own folder: `{ owner, path }` (`path` = '' for the repository root). `exists` takes a `/` path. */
export function findReads(files, read, exists, crates) {
  const reads = new Map()
  const add = (owner, path) => reads.set(`${owner.name}\n${path}`, { owner: owner.name, path })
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
    for (const line of read(file).split('\n')) {
      if (/^\s*(\/\/|\*|#(?!\[))/.test(line)) continue
      for (const [, text] of line.matchAll(literal)) {
        const target = text.replace(/\?raw$/, '')
        const bases = target.startsWith('../') ? from : ['.']
        for (const base of bases) {
          const path = posix.normalize(posix.join(base, target)).replace(/\/$/, '')
          if (path.startsWith('..')) continue
          const hit = path === '.' ? '' : (isScript ? [path, `${path}.ts`, `${path}.tsx`] : [path]).find(exists)
          if (hit === undefined || hit === owner.dir || hit.startsWith(`${owner.dir}/`)) continue
          // A folder above the crates (`crates`) is a step on the way, not something read.
          if (hit === '' || !crates.some((c) => c.dir.startsWith(`${hit}/`))) add(owner, hit)
        }
      }
    }
  }
  return [...reads.values()]
}

const covers = (path, file) => (path.endsWith('/') ? file.startsWith(path) : file === path || file.startsWith(`${path}/`))

/** What to run for `changed`. `crates` = `{ name, dir, deps }` of the workspace; `reads` = `findReads`. */
export function plan(changed, crates, reads, commands) {
  const why = new Map() // row owner → the first file that asks for it
  const unread = []
  const ask = (owner, file) => why.has(owner) || why.set(owner, file)
  const edited = new Set()
  for (const file of changed) {
    const before = why.size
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
    for (const { owner: reader, path } of reads) if (path !== '' && covers(path, file)) mark(reader)
    if (!known && why.size === before) unread.push(file)
  }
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
  const order = [...crates.map((c) => c.name), PLUGIN, FRONTEND]
  for (const owner of order.filter((o) => why.has(o))) {
    const lines = commands.get(rowOf(owner))
    if (!lines?.length) throw new Error(`${QA} "Per-module commands" has no command for ${rowOf(owner)}`)
    block(`${rowOf(owner)}: ${why.get(owner)}`, lines)
  }
  if (compile.length > 0) block('they depend on a changed crate: compiled with their tests, not run', [`cargo check --tests ${compile.map((n) => `-p ${n}`).join(' ')}`])
  return { blocks, unread }
}

export function render({ blocks, unread }) {
  const out = blocks.flatMap(({ reason, lines }) => [`# ${reason}`, ...lines])
  if (blocks.length === 0) out.push('# nothing to run: no crate and no frontend check reads a changed file')
  if (unread.length > 0) out.push(`# read by none of these: ${unread.slice(0, 10).join(' · ')}${unread.length > 10 ? ` · and ${unread.length - 10} more` : ''}`)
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
  const exists = (path) => existsSync(join(ROOT, path)) && (!/^(crates|src-tauri)$/.test(path) || !statSync(join(ROOT, path)).isDirectory())
  const reads = findReads(sources, (f) => readFileSync(join(ROOT, f), 'utf8'), exists, crates)
  const result = plan(changed, crates, reads, readCommands(readFileSync(join(ROOT, QA), 'utf8')))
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
