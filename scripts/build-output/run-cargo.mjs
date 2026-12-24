// ADR-0543: runs cargo once with the same arguments, environment, stderr and exit code, and notes in a record (record.mjs) which unit
//   folders of the worktree's own `target/debug` the build used. Once a day it starts clean.ps1 after cargo has ended.
// Recording and cleaning never change the result of the build: their failures are lines in the log of the state folder.
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { disk, realFolder } from './disk.mjs'
import {
  STATE_DIR,
  howToRun,
  isCleaningDue,
  lastCleaning,
  log,
  noteCleaning,
  parseCommand,
  recordFile,
  unitsOf,
  worktreeRoot,
  writeRecord,
} from './record.mjs'

// How long the output pipe is read after cargo's own end. What cargo left there is one pipe buffer, there to read at once; waiting
//   longer only serves a process that cargo's tests left behind with the pipe in hand, and that one may never end.
const SILENCE_MS = 1_000
const LIMIT_MS = 10_000

/** Resolves to the exit code of cargo. The seams are for tests. */
export async function runCargo(args, seams = {}) {
  const { cargo = ['cargo'], rustc = readRustc, clean = startCleaning, silenceMs = SILENCE_MS, limitMs = LIMIT_MS } = seams
  // Ctrl+C reaches cargo through the console as well; this process stays to pass on how cargo ended.
  process.on('SIGINT', () => {})
  const how = howToRun(args)
  if (how === 'direct') return exitCode(spawn(cargo[0], [...cargo.slice(1), ...args], { stdio: 'inherit' }))

  const isOurs = how === 'record'
  const [subcommand, ...rest] = args
  const withJson = isOurs ? [subcommand, '--message-format=json-render-diagnostics', ...rest] : args
  const child = spawn(cargo[0], [...cargo.slice(1), ...withJson], { stdio: ['inherit', 'pipe', 'inherit'] })
  const recording = startRecording(args, rustc)
  const testExecutables = []

  let isBuilding = true
  let pending = Buffer.alloc(0)
  const take = (chunk) => {
    pending = Buffer.concat([pending, chunk])
    while (isBuilding) {
      const end = pending.indexOf(0x0a)
      if (end < 0) return
      const line = pending.subarray(0, end + 1)
      pending = pending.subarray(end + 1)
      const message = parseMessage(line)
      if (!message || !isOurs) pass(line, child.stdout)
      if (!message) continue
      recording.note(message)
      if (message.executable && message.profile?.test) testExecutables.push(message)
      if (message.reason === 'build-finished') isBuilding = false
    }
    passPending()
  }
  const passPending = () => {
    if (pending.length > 0) pass(pending, child.stdout)
    pending = Buffer.alloc(0)
  }
  child.stdout.on('data', take)
  // Whoever read our output has gone: cargo gets the broken pipe it would have had without us.
  process.stdout.on('error', () => child.stdout.destroy())

  const code = await exitCode(child)
  await readToEnd(child.stdout, silenceMs, limitMs)
  passPending()
  if (code === 0 && isOurs && printsTestExecutables(args)) printTestExecutables(testExecutables)
  const cleanable = recording.cleaningDue()
  if (cleanable) await clean(cleanable)
  return code
}

function parseMessage(line) {
  if (!line.subarray(0, 10).equals(MESSAGE_START)) return null
  try {
    return JSON.parse(line.toString('utf8'))
  } catch {
    return null // not one of cargo's: it is passed on
  }
}
const MESSAGE_START = Buffer.from('{"reason":')

function pass(bytes, source) {
  if (process.stdout.write(bytes) || source.isPaused()) return
  source.pause()
  process.stdout.once('drain', () => source.resume())
}

async function exitCode(child) {
  try {
    const [code] = await once(child, 'exit')
    return code ?? 1
  } catch (err) {
    process.stderr.write(`build-output: could not run cargo - ${err.message}\n`)
    return 1
  }
}

function readToEnd(stream, silenceMs, limitMs) {
  return new Promise((resolve) => {
    if (stream.readableEnded || stream.destroyed) return resolve()
    let silence
    const done = () => {
      clearTimeout(silence)
      clearTimeout(limit)
      stream.destroy()
      resolve()
    }
    const limit = setTimeout(done, limitMs)
    // A paused stream is quiet because our own reader is slow, not because there is nothing left.
    const listen = () => {
      clearTimeout(silence)
      silence = setTimeout(() => (stream.isPaused() ? listen() : done()), silenceMs)
    }
    stream.on('data', listen)
    stream.once('end', done)
    stream.once('close', done)
    listen()
  })
}

function printsTestExecutables(args) {
  const names = parseCommand(args).options.map(([name]) => name)
  return names.includes('--no-run') && !names.some((n) => n === '--quiet' || /^-v*q/.test(n))
}

/** The lines cargo prints after `test --no-run`, except when its output is JSON. */
function printTestExecutables(messages) {
  const below = (folder, file) => {
    const relative = path.relative(folder, file)
    return relative.startsWith('..') || path.isAbsolute(relative) ? file : relative
  }
  for (const { target, manifest_path: manifest, executable } of messages) {
    const isUnitTest = !target.kind.includes('test') && !target.kind.includes('bench')
    const source = `${isUnitTest ? 'unittests ' : ''}${below(path.dirname(manifest), target.src_path)}`
    process.stderr.write(`  Executable ${source} (${below(process.cwd(), executable)})\n`)
  }
}

/** Writes to the log of the state folder. When even that fails, nothing is left to say it with but the build's own output. */
function logQuietly(root, text) {
  try {
    // Only where cargo built: a build redirected elsewhere must not get a target/debug from us.
    const debug = realFolder(disk, root, 'target', 'debug')
    if (debug) log(disk, path.join(debug, STATE_DIR), text)
  } catch {
    // see above
  }
}

const readRustc = () => execFileSync('rustc', ['-vV'], { encoding: 'utf8', windowsHide: true }).trim()

function startRecording(args, rustc) {
  const cwd = process.cwd()
  const units = new Set()
  let root = null
  let state = null
  let problem = null
  let isRecorded = false

  // Nothing here may throw into the build.
  const guarded = (step) => {
    if (problem !== null) return undefined
    try {
      return step()
    } catch (err) {
      problem = err.message
      return undefined
    }
  }
  guarded(() => {
    root = worktreeRoot(disk, cwd)
    if (root === null) throw new Error('not inside a git worktree')
  })
  const debug = root && path.join(root, 'target', 'debug')

  const finish = () => {
    guarded(() => {
      if (units.size === 0) return
      state = path.join(debug, STATE_DIR)
      const now = Date.now()
      const record = { command: args.join(' '), cwd, time: now, rustc: rustc(), units: [...units].sort() }
      writeRecord(disk, state, recordFile({ root, cwd, args, env: process.env }), record)
      isRecorded = true
    })
    if (problem !== null && root !== null) logQuietly(root, `cargo ${args.join(' ')}: not recorded: ${problem}`)
    // With no cleaning on file, the count of days starts here: a day of commands is recorded before anything goes.
    if (isRecorded) withLastCleaning((last) => last === null && noteCleaning(disk, state, Date.now()))
  }

  const withLastCleaning = (step) => {
    try {
      return step(lastCleaning(disk, state))
    } catch (err) {
      logQuietly(root, `last cleaning: ${err.message}`)
      return false
    }
  }

  return {
    note(message) {
      if (message.reason !== 'build-finished') guarded(() => unitsOf(disk, debug, message).forEach((u) => units.add(u)))
      else if (message.success) finish()
    },
    /** The worktree to clean, or null. */
    cleaningDue() {
      if (!isRecorded || process.env.CI || process.platform !== 'win32') return null
      // A target/debug behind a link belongs to someone else as well: clean.ps1 would only leave.
      const isDue = withLastCleaning((last) => realFolder(disk, root, 'target', 'debug') !== null && isCleaningDue(last, Date.now()))
      return isDue ? root : null
    },
  }
}

/** Waits only for the start: clean.ps1 -Launch starts the cleaner proper as a process that inherits no handle, and ends.
 *  Not `detached`: powershell.exe without a console ends at once with exit 0 and has run nothing (measured). */
async function startCleaning(root) {
  const script = fileURLToPath(new URL('./clean.ps1', import.meta.url))
  const args = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, '-Root', root, '-Node', process.execPath, '-Launch']
  const child = spawn('powershell.exe', args, { stdio: 'ignore', windowsHide: true })
  const why = await once(child, 'exit').then(([code]) => (code === 0 ? null : `exit ${code}`), (err) => err.message)
  if (why !== null) logQuietly(root, `cleaning not started: ${why}`)
}
