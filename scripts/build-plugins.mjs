#!/usr/bin/env node
// scripts/build-plugins.mjs — builds the wasm plugin modules the plugin host loads and checks each one's API version section.
//
// Usage: `node scripts/build-plugins.mjs [--locked]` (cwd-independent). CI passes `--locked`, as on every cargo call there.
// Callers: the CI jobs `rust-daemon` and `rust-plugin-host` before their tests, and the same crates' lines in the qa binding (the tests that
//   load a module fail with "run: node scripts/build-plugins.mjs" when it is missing) · `scripts/rebuild-run-debug.bat` · `scripts/rebuild-run-release.bat`
//   (`src/util/launcherWiring.test.ts` pins both) and `scripts/build-release.ps1`, before the daemon build.
// ADR-0436
// ADR-0438
// ADR-0439
//
// Per plugin workspace below: one `cargo build --release --target wasm32-wasip2`, then for each plugin folder (a folder
//   holding `plugin.toml` — the folders directly under the workspace, or the workspace folder itself for a single
//   plugin) whose manifest has a `wasm` key, the component built from that folder's crate is copied into the
//   folder under that name (gitignored) and its `engram:api-version` custom sections are read: at least one copy, every copy
//   equal to `API_VERSION` of the agent-harness-api crate. That is the CI check that a guest built through
//   `export_harness_plugin!` carries its section (the host picks the binding by it and refuses a mismatch). Any failure
//   exits 1.
//
// ★Target dir = `<repo>/target/wasm` (short on purpose)★: under a plugin folder the build-script paths grow past MAX_PATH
//   and the MSVC linker fails with `LNK1104` (measured in the S52 spike, W6). `<repo>/target/` is gitignored already, the repo's own
//   builds never write a `wasm` folder there, and CI's cargo cache keeps it. Passed as `--target-dir`, so
//   `CARGO_TARGET_DIR` does not move it.
import { copyFileSync, existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const TARGET_DIR = join(ROOT, 'target', 'wasm')
const WASM_TARGET = 'wasm32-wasip2'
const SECTION = 'engram:api-version'
const API_LIB = join(ROOT, 'crates', 'engram-dashboard-agent-harness-api', 'src', 'lib.rs')

// The plugin workspaces this script builds, each a cargo workspace: `single` = the workspace folder is the one plugin
//   folder (its crate is the plugin); otherwise its plugin folders sit directly under `dir`.
const WORKSPACES = [
  { name: 'test plugins', dir: join(ROOT, 'crates', 'engram-dashboard-plugin-host', 'tests', 'plugins'), single: false },
  // ADR-0436: the built-in plugin — its own wasm32-wasip2 crate, not a repo workspace member, built into
  //   `<repo>/plugins/builtin-agent-harnesses/harnesses.wasm` (the name its manifest's `wasm` key gives).
  { name: 'built-in plugin', dir: join(ROOT, 'plugins', 'builtin-agent-harnesses'), single: true },
]

function fail(message) {
  process.stderr.write(`build-plugins: FAIL — ${message}\n`)
  process.exit(1)
}

function note(message) {
  process.stderr.write(`build-plugins: ${message}\n`)
}

const args = process.argv.slice(2)
if (args.some((a) => a !== '--locked')) fail('usage: node scripts/build-plugins.mjs [--locked]')
const LOCKED = args.includes('--locked')

function readApiVersion() {
  const m = readFileSync(API_LIB, 'utf8').match(/^pub const API_VERSION: &str = "([^"]+)";/m)
  if (!m) fail(`could not read API_VERSION from ${API_LIB}`)
  return m[1]
}

// The manifest's top-level `wasm` value, or null when there is none. Only the lines before the first table header are
//   top-level; the plugin host's TOML parser is canonical — this only finds the file name.
function manifestWasm(folder) {
  const lines = readFileSync(join(folder, 'plugin.toml'), 'utf8').split(/\r?\n/)
  let wasm = null
  for (const line of lines) {
    if (/^\s*\[/.test(line)) break
    const m = line.match(/^\s*wasm\s*=\s*"([^"]*)"\s*(#.*)?$/)
    if (m) wasm = m[1]
  }
  if (wasm !== null && !/^[A-Za-z0-9_.-]+\.wasm$/.test(wasm)) fail(`${folder}: wasm = "${wasm}" is not a plain .wasm file name`)
  return wasm
}

function pluginFolders(ws) {
  if (ws.single) {
    if (!existsSync(join(ws.dir, 'plugin.toml'))) fail(`${ws.dir}: a single-plugin workspace without plugin.toml`)
    return [ws.dir]
  }
  const dir = ws.dir
  return readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isDirectory() && existsSync(join(dir, e.name, 'plugin.toml')))
    .map((e) => join(dir, e.name))
}

// Builds the workspace and returns Map(crate folder → the .wasm cargo produced for it), from cargo's JSON messages.
function build(ws) {
  const cargoArgs = ['build', '--release', '--workspace', '--target', WASM_TARGET, '--target-dir', TARGET_DIR,
    '--message-format=json-render-diagnostics']
  if (LOCKED) cargoArgs.push('--locked')
  note(`${ws.name}: cargo ${cargoArgs.join(' ')}`)
  const r = spawnSync('cargo', cargoArgs, { cwd: ws.dir, stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 256 * 1024 * 1024, encoding: 'utf8' })
  if (r.error) fail(`${ws.name}: could not run cargo: ${r.error.message}`)
  if (r.status !== 0) fail(`${ws.name}: cargo build exited ${r.status}`)
  const outputs = new Map()
  for (const line of r.stdout.split(/\r?\n/)) {
    if (!line.startsWith('{')) continue
    const msg = JSON.parse(line)
    if (msg.reason !== 'compiler-artifact' || !msg.target.kind.includes('cdylib')) continue
    const wasm = msg.filenames.filter((f) => f.endsWith('.wasm'))
    if (wasm.length !== 1) fail(`${msg.package_id}: expected one .wasm output, got ${JSON.stringify(msg.filenames)}`)
    outputs.set(normalize(join(msg.manifest_path, '..')), wasm[0])
  }
  return outputs
}

function normalize(p) {
  return p.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

function readLeb(buf, pos) {
  let value = 0
  let shift = 0
  for (;;) {
    if (pos >= buf.length) throw new Error('truncated LEB128')
    const byte = buf[pos++]
    value += (byte & 0x7f) * 2 ** shift
    if ((byte & 0x80) === 0) return [value, pos]
    shift += 7
    if (shift > 35) throw new Error('LEB128 too long')
  }
}

// Every `name` custom section in a component or core module, nested core modules and components included (the version
//   section of a guest sits in its core module, and the component layer may carry a copy). Throws on a malformed binary.
function customSections(buf, name, found = []) {
  if (buf.length < 8 || buf.readUInt32BE(0) !== 0x0061736d) throw new Error('not a wasm binary')
  const isComponent = buf.readUInt16LE(6) === 1
  let pos = 8
  while (pos < buf.length) {
    const id = buf[pos++]
    let size
    ;[size, pos] = readLeb(buf, pos)
    const end = pos + size
    if (end > buf.length) throw new Error('section runs past the end')
    const payload = buf.subarray(pos, end)
    if (id === 0) {
      const [len, at] = readLeb(payload, 0)
      if (at + len > payload.length) throw new Error('custom section name runs past the section')
      if (payload.subarray(at, at + len).toString('utf8') === name) found.push(payload.subarray(at + len))
    } else if (isComponent && (id === 1 || id === 4)) {
      // Component binary format: 1 = core module, 4 = nested component.
      customSections(payload, name, found)
    }
    pos = end
  }
  return found
}

function checkSection(file, expected) {
  const buf = readFileSync(file)
  if (buf.length < 8 || buf.readUInt16LE(6) !== 1) fail(`${file}: not a wasm component (built for ${WASM_TARGET}?)`)
  let copies
  try {
    copies = customSections(buf, SECTION)
  } catch (e) {
    fail(`${file}: malformed wasm binary: ${e.message}`)
  }
  if (copies.length === 0) fail(`${file}: no ${SECTION} section`)
  const values = copies.map((c) => c.toString('utf8'))
  const wrong = values.filter((v) => v !== expected)
  if (wrong.length > 0) fail(`${file}: ${SECTION} = ${JSON.stringify(values)}, expected every copy = "${expected}"`)
  return copies.length
}

const apiVersion = readApiVersion()
for (const ws of WORKSPACES) {
  const outputs = build(ws)
  const used = new Set()
  for (const folder of pluginFolders(ws)) {
    const wasm = manifestWasm(folder)
    const key = normalize(folder)
    const hasCrate = existsSync(join(folder, 'Cargo.toml'))
    if (wasm === null) {
      if (hasCrate) fail(`${folder}: holds a guest crate but its plugin.toml has no wasm key`)
      note(`${ws.name}: ${key.split('/').pop()}: manifest only`)
      continue
    }
    const built = outputs.get(key)
    if (!built) fail(`${folder}: plugin.toml names wasm = "${wasm}" but cargo built no component from this folder`)
    used.add(key)
    const dest = join(folder, wasm)
    copyFileSync(built, dest)
    const n = checkSection(dest, apiVersion)
    console.log(`${ws.name}: ${key.split('/').pop()}/${wasm}: ${SECTION} x${n} = "${apiVersion}"`)
  }
  for (const key of outputs.keys()) {
    if (!used.has(key)) fail(`${key}: cargo built a component but no plugin folder with a wasm key takes it`)
  }
}
console.log('build-plugins: PASS')
