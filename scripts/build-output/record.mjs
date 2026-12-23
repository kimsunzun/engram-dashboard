// ADR-0543: a record = the unit folders (`target/debug/build/<package>/<hash>/`) one build used, the fresh ones included.
//   One file per distinct build in STATE_DIR; the same build replaces its file.
import { createHash } from 'node:crypto'
import path from 'node:path'

export const STATE_DIR = '.engram-build-output'
const RECORD_FILE = /^record-[0-9a-f]{16}\.json$/
const UNIT_HASH = /^[0-9a-f]{16}$/
const DAY_MS = 24 * 60 * 60 * 1000
const RECORD_LIFE_MS = 14 * DAY_MS

export const isUnitHash = (name) => UNIT_HASH.test(name)

// ── The command ──

// Options whose next word is their value. The list matters for `cargo test`: a word that is nobody's value is the test-name filter.
const TAKES_VALUE = new Set(
  ('-p --package --exclude --bin --example --test --bench -F --features --manifest-path --lockfile-path --config -Z' +
    ' --artifact-dir -j --jobs --color --message-format --profile --target --target-dir').split(' '),
)
// They do not change what is built.
const NEUTRAL = /^(--message-format|--no-run|--verbose|--quiet|-[vq]+|--jobs|-j\d*|--color|--timings|--locked|--offline)$/
const BUILDS = new Set(['build', 'test', 'check'])
const OTHER_OUTPUT = new Set(['--release', '-r', '--profile', '--target', '--target-dir'])

/** The words before `--`: `options` as [name, value?] pairs, `filtered` = `cargo test` got a test-name filter. */
export function parseCommand(args) {
  const end = args.indexOf('--')
  const [subcommand, ...words] = end < 0 ? args : args.slice(0, end)
  const options = []
  let filtered = false
  for (let i = 0; i < words.length; i++) {
    const word = words[i]
    const equals = word.startsWith('--') ? word.indexOf('=') : -1
    if (!word.startsWith('-')) filtered = true
    else if (equals > 0) options.push([word.slice(0, equals), word.slice(equals + 1)])
    else if (TAKES_VALUE.has(word) && i + 1 < words.length && !words[i + 1].startsWith('-')) options.push([word, words[++i]])
    else options.push([word])
  }
  return { subcommand, options, filtered }
}

/** 'record' · 'own-json' (recorded, the caller reads the JSON itself) · 'direct' (another output folder, a non-JSON format, no build). */
export function howToRun(args) {
  const { subcommand, options } = parseCommand(args)
  if (!BUILDS.has(subcommand) || options.some(([name]) => OTHER_OUTPUT.has(name))) return 'direct'
  const formats = options.filter(([name]) => name === '--message-format').map(([, value]) => value ?? '')
  if (formats.length === 0) return 'record'
  return formats.every((f) => f.startsWith('json')) ? 'own-json' : 'direct'
}

const BUILD_ENV = /^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_.*|CARGO_PROFILE_.*|TAURI_CONFIG)$/i

/** The file name of the record of this build. The environment goes in as part of the hash only, never as text. */
export function recordFile({ root, cwd, args, env }) {
  const { subcommand, options, filtered } = parseCommand(args)
  const built = options.filter(([name]) => !NEUTRAL.test(name))
  const variables = Object.entries(env)
    .filter(([name]) => BUILD_ENV.test(name))
    .map(([name, value]) => [name.toUpperCase(), value])
    .sort(([a], [b]) => (a < b ? -1 : 1))
  const from = path.relative(root, cwd).toLowerCase()
  const key = JSON.stringify([from, subcommand, built, filtered, variables])
  return `record-${createHash('sha256').update(key).digest('hex').slice(0, 16)}.json`
}

// ── The units of a message ──

/** The nearest folder upwards with a `.git` — the only one whose `target/debug` is recorded and cleaned. */
export function worktreeRoot(files, cwd) {
  for (let at = path.resolve(cwd); ; at = path.dirname(at)) {
    if (files.list(at).some((e) => e.name === '.git')) return at
    if (path.dirname(at) === at) return null
  }
}

function unitAt(debug, file) {
  const parts = path.relative(debug, file).split(path.sep)
  return parts[0] === 'build' && parts.length > 2 && isUnitHash(parts[2]) ? `${parts[1]}/${parts[2]}` : null
}

// Cargo names an output it linked to the top of target/debug (or examples/) by that name only.
function unitLinkedTo(files, debug, message) {
  const [file] = message.filenames
  const id = file && !path.relative(debug, file).startsWith('..') ? files.id(file) : null
  if (id === null) return null
  // The id carries the package name only where the package's folder is called something else.
  const name = /#([^@]+)@/.exec(message.package_id)?.[1] ?? path.basename(path.dirname(message.manifest_path))
  const home = path.join(debug, 'build', name)
  for (const unit of files.list(home)) {
    if (unit.kind !== 'dir') continue
    const out = path.join(home, unit.name, 'out')
    const same = files.list(out).some(
      (e) => path.extname(e.name) === path.extname(file) && files.id(path.join(out, e.name)) === id,
    )
    if (same) return `${name}/${unit.name}`
  }
  return null
}

/** The units a Cargo JSON message names. Throws when it names output that cannot be traced to a unit of `debug`. */
export function unitsOf(files, debug, message) {
  if (message.reason !== 'compiler-artifact' && message.reason !== 'build-script-executed') return []
  const named = message.reason === 'compiler-artifact' ? message.filenames : [message.out_dir]
  const units = named.map((file) => unitAt(debug, file)).filter((unit) => unit !== null)
  if (units.length > 0) return units
  const linked = message.reason === 'compiler-artifact' ? unitLinkedTo(files, debug, message) : null
  if (linked === null) throw new Error(`no unit folder found for ${named[0] ?? message.package_id}`)
  return [linked]
}

// ── The state folder ──

export function writeRecord(files, state, name, record) {
  files.write(path.join(state, name), `${JSON.stringify(record)}\n`)
}

/** `{ live, gone }`: gone = the names of records made by another rustc than the newest one, of builds not run for 14 days, of
 *  files that are not a record, and records dated later than `now` (the clock was set back): they would name the rustc for ever. */
export function readRecords(files, state, now) {
  const all = files
    .list(state)
    .filter((e) => e.kind === 'file' && RECORD_FILE.test(e.name))
    .map((e) => ({ name: e.name, ...parseRecord(files.read(path.join(state, e.name))) }))
  const isRecord = (r) => r.units && r.time <= now
  const newest = all.filter(isRecord).reduce((a, b) => (b.time > (a?.time ?? 0) ? b : a), null)
  const isLive = (r) => isRecord(r) && r.rustc === newest.rustc && now - r.time < RECORD_LIFE_MS
  return { live: all.filter(isLive), gone: all.filter((r) => !isLive(r)).map((r) => r.name) }
}

function parseRecord(text) {
  try {
    const { time, rustc, units } = JSON.parse(text)
    return Number.isFinite(time) && Array.isArray(units) ? { time, rustc, units } : {}
  } catch {
    return {}
  }
}

const lastCleaningFile = (state) => path.join(state, 'last-cleaning')

/** Milliseconds, or null when none is on file. */
export function lastCleaning(files, state) {
  const time = Number(files.read(lastCleaningFile(state)) ?? NaN)
  return Number.isFinite(time) && time > 0 ? time : null
}

export function noteCleaning(files, state, time) {
  files.write(lastCleaningFile(state), String(time))
}

export const isCleaningDue = (last, now) => last !== null && now - last >= DAY_MS

export function log(files, state, text) {
  const line = text.replace(/[\x00-\x1f]+/g, ' ')
  files.append(path.join(state, 'log.txt'), `${new Date().toISOString()} ${line}\n`)
}
