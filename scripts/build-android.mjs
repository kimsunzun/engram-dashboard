#!/usr/bin/env node
// scripts/build-android.mjs — builds the Android app of the shell; with `--run` also installs and starts it (`npm run android`).
//
// Usage: node scripts/build-android.mjs [--release] [--target arm64|x86_64] [--run]
//   Debug and arm64 are the defaults. A release APK is unsigned. `--run` takes the one ready device or ANDROID_SERIAL, builds for
//   its ABI and is debug only. What has to be installed: docs/workflow/android.md.
//   stdout = on success exactly one line, the path of the APK; everything else goes to stderr.
//
// ADR-0556 — the Tauri CLI builds the app. Its last step links the library into the Gradle project, which Windows allows with
//   Developer Mode only. When the CLI ends with that message and no other error, this script copies the library and the config instead
//   and runs the Gradle task the CLI would have run, without the tasks that would call the CLI again. Any other failure is a failure.
// After an update of the Tauri CLI look at `cliEnd`, `gradleArgs` and the generated project again.
// Tests: `src/util/buildAndroid.test.ts`.
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawn, spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const PROJECT = join(ROOT, 'src-tauri', 'gen', 'android')
const LIBRARY = 'libengram_dashboard_lib.so'
/** The Android CI job installs the same one. */
export const NDK_VERSION = '27.2.12479018'

/** `triple` = the Rust target, `cli` = its name for the Tauri CLI, `arch` and `abi` = its names in the Gradle project. */
export const TARGETS = {
  arm64: { triple: 'aarch64-linux-android', cli: 'aarch64', arch: 'arm64', abi: 'arm64-v8a' },
  x86_64: { triple: 'x86_64-linux-android', cli: 'x86_64', arch: 'x86_64', abi: 'x86_64' },
}

const USAGE = 'usage: node scripts/build-android.mjs [--release] [--target arm64|x86_64] [--run]'

/** `{ isRelease, target, isRun }` (`target` undefined = not given), or `{ error }`. */
export function readArgs(argv) {
  const args = { isRelease: false, target: undefined, isRun: false }
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--release') args.isRelease = true
    else if (argv[i] === '--run') args.isRun = true
    else if (argv[i] === '--target') {
      args.target = argv[++i]
      if (!Object.hasOwn(TARGETS, args.target ?? '')) return { error: `--target takes ${Object.keys(TARGETS).join(' or ')}` }
    } else return { error: `unknown argument ${argv[i]}\n${USAGE}` }
  }
  if (args.isRelease && args.isRun) return { error: '--run installs the debug app: a release APK is unsigned' }
  return args
}

/** Why this environment cannot build, or undefined. */
export function refusal(env) {
  // ADR-0137: an inherited overlay would stamp another identifier than the Java folders have.
  if ((env.TAURI_CONFIG ?? '') !== '') return 'TAURI_CONFIG is set; run again from a shell without it'
  return undefined
}

/** The environment of the CLI and of Gradle. What the caller set wins over the usual places; `exists` = whether a folder is there. */
export function toolEnv(env, exists) {
  const first = (...folders) => folders.find((folder) => folder && exists(folder))
  const sdk = first(env.ANDROID_HOME, env.ANDROID_SDK_ROOT, env.LOCALAPPDATA && join(env.LOCALAPPDATA, 'Android', 'Sdk'), env.HOME && join(env.HOME, 'Android', 'Sdk'))
  if (!sdk) return { error: 'no Android SDK found; set ANDROID_HOME' }
  const ndk = first(env.NDK_HOME, join(sdk, 'ndk', NDK_VERSION))
  if (!ndk) return { error: `no NDK ${NDK_VERSION} in ${sdk}; install it with sdkmanager "ndk;${NDK_VERSION}" or set NDK_HOME` }
  const java = first(env.JAVA_HOME, env.ProgramFiles && join(env.ProgramFiles, 'Android', 'Android Studio', 'jbr'))
  if (!java) return { error: 'no JDK found; set JAVA_HOME (Android Studio brings one in its folder jbr)' }
  return { env: { ...env, ANDROID_HOME: sdk, NDK_HOME: ndk, JAVA_HOME: java } }
}

// tauri-cli 2.11.2 (cargo-mobile2) on Windows without Developer Mode: the error line, and the sentence below it.
const SYMLINK_FAILED = /failed to create a symbolic link from/i
const SYMLINK_REFUSED = /^creation symbolic link is not allowed/im
// eslint-disable-next-line no-control-regex
const ANSI = /\x1b\[[0-9;]*m/g

/** How the CLI ended: 'done', 'symlink' (only the link of its last step was refused) or 'failed'. */
export function cliEnd(status, output) {
  if (status === 0) return 'done'
  const text = output.replace(ANSI, '')
  const errors = text.split(/\r?\n/).filter((line) => /^\s*(error\b|failed\b|FAILURE:)/i.test(line))
  return SYMLINK_REFUSED.test(text) && errors.every((line) => SYMLINK_FAILED.test(line)) ? 'symlink' : 'failed'
}

const profileOf = (isRelease) => (isRelease ? 'Release' : 'Debug')

/** The Gradle call that ends the build the way the CLI's own does. */
export function gradleArgs({ arch, abi, cli }, isRelease) {
  const profile = profileOf(isRelease)
  const archTask = arch[0].toUpperCase() + arch.slice(1)
  return [
    `assembleUniversal${profile}`,
    '-x', `rustBuildUniversal${profile}`,
    '-x', `rustBuild${archTask}${profile}`,
    `-PabiList=${abi}`,
    `-ParchList=${arch}`,
    `-PtargetList=${cli}`,
  ]
}

export const apkPath = (isRelease) =>
  join('app', 'build', 'outputs', 'apk', 'universal', isRelease ? 'release' : 'debug', isRelease ? 'app-universal-release-unsigned.apk' : 'app-universal-debug.apk')

/** Runs `work`, then writes back each of `files` that it changed or removed, also when it throws. */
export async function keepingFiles(files, work) {
  const before = files.map((file) => ({ file, bytes: readFileSync(file) }))
  try {
    return await work()
  } finally {
    for (const { file, bytes } of before) {
      if (!existsSync(file) || !readFileSync(file).equals(bytes)) writeFileSync(file, bytes)
    }
  }
}

/** The device to install on: `{ serial }` or `{ error }`. `listing` = the output of `adb devices`, `wanted` = ANDROID_SERIAL. */
export function pickDevice(listing, wanted) {
  const devices = listing
    .split(/\r?\n/)
    .map((line) => line.match(/^(\S+)\t(\S+)/))
    .filter(Boolean)
    .map(([, serial, state]) => ({ serial, state }))
  const seen = devices.map((d) => `${d.serial} (${d.state})`).join(', ') || 'none'
  const ready = devices.filter((d) => d.state === 'device' && (!wanted || d.serial === wanted))
  if (ready.length === 1) return { serial: ready[0].serial }
  if (wanted) return { error: `device ${wanted} (ANDROID_SERIAL) is not ready; seen: ${seen}` }
  return { error: `${ready.length === 0 ? 'no device is ready' : 'more than one device is ready, name one with ANDROID_SERIAL'}; seen: ${seen}` }
}

/** The target name for the first ABI of a device this script can build. */
export const targetOfAbis = (abis) =>
  abis
    .split(',')
    .map((abi) => Object.keys(TARGETS).find((name) => TARGETS[name].abi === abi.trim()))
    .find(Boolean)

// ── The run ────────────────────────────────────────────────────────────────────────────────

const note = (line) => process.stderr.write(`build-android: ${line}\n`)

class Failure extends Error {}

/** A program with its output on stderr as it comes; answers its exit code and that output. */
function stream(command, args, options) {
  return new Promise((done, broken) => {
    const child = spawn(command, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'] })
    let output = ''
    for (const pipe of [child.stdout, child.stderr]) {
      pipe.setEncoding('utf8')
      pipe.on('data', (text) => {
        output += text
        process.stderr.write(text)
      })
    }
    child.on('error', broken)
    child.on('close', (status) => done({ status, output }))
  })
}

function read(command, args, options) {
  const r = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, ...options })
  if (r.error || r.status !== 0) throw new Failure(`${command} ${args[0]} failed: ${(r.error?.message ?? r.stderr).trim()}`)
  return r.stdout
}

async function build({ target, isRelease }, env) {
  const names = TARGETS[target]
  const tracked = read('git', ['ls-files', '-z', '--', 'src-tauri/gen/schemas'], { cwd: ROOT }).split('\0').filter(Boolean)
  const apk = join(PROJECT, apkPath(isRelease))
  // An APK of an earlier build must not pass for this one's.
  rmSync(apk, { force: true })
  // The CLI and its children end on Ctrl-C by themselves; this process stays to put the files back.
  const onInterrupt = () => note('interrupted')
  process.on('SIGINT', onInterrupt)
  try {
    await keepingFiles(tracked.map((file) => join(ROOT, file)), async () => {
      const cli = [join(ROOT, 'scripts', 'tauri-cli.mjs'), 'android', 'build', ...(isRelease ? [] : ['--debug']), '--apk', '--target', names.cli, '--ci']
      const { status, output } = await stream(process.execPath, cli, { cwd: ROOT, env })
      const end = cliEnd(status, output)
      if (end === 'failed') throw new Failure(`the Tauri CLI failed (exit ${status})`)
      if (end === 'symlink') await assemble(names, isRelease, env)
    })
  } finally {
    process.off('SIGINT', onInterrupt)
  }
  if (!existsSync(apk)) throw new Failure(`the build ended well but there is no ${apk}`)
  return apk
}

async function assemble(names, isRelease, env) {
  note('symbolic links are off (Windows Developer Mode); copying the library and running Gradle')
  const metadata = read('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: ROOT, env })
  const library = join(JSON.parse(metadata).target_directory, names.triple, isRelease ? 'release' : 'debug', LIBRARY)
  if (!existsSync(library)) throw new Failure(`the Tauri CLI left no ${library}`)
  const main = join(PROJECT, 'app', 'src', 'main')
  const libraries = join(main, 'jniLibs', names.abi)
  mkdirSync(libraries, { recursive: true })
  rmSync(join(libraries, LIBRARY), { force: true })
  copyFileSync(library, join(libraries, LIBRARY))
  mkdirSync(join(main, 'assets'), { recursive: true })
  copyFileSync(join(ROOT, 'src-tauri', 'tauri.conf.json'), join(main, 'assets', 'tauri.conf.json'))
  // The wrapper itself is Java, so no batch file is needed on Windows.
  const wrapper = ['-classpath', join(PROJECT, 'gradle', 'wrapper', 'gradle-wrapper.jar'), 'org.gradle.wrapper.GradleWrapperMain']
  const { status } = await stream(join(env.JAVA_HOME, 'bin', 'java'), [...wrapper, ...gradleArgs(names, isRelease)], { cwd: PROJECT, env })
  if (status !== 0) throw new Failure(`Gradle failed (exit ${status})`)
}

/** Starts `component` on the device; throws with what `am` said when it did not. `run` takes the arguments of adb and answers `{ status, stdout, stderr }`. */
export function startApp(run, serial, component) {
  const { status, stdout, stderr } = run(['-s', serial, 'shell', 'am', 'start', '-n', component])
  // `am` can end with 0 when it could not start the activity, and it writes its errors to stderr (to stdout only with -W).
  const said = `${stdout}\n${stderr}`
  if (status !== 0 || /^Error/m.test(said)) throw new Failure(`the app did not start: ${said.trim()}`)
}

function installAndStart(apk, adb, serial) {
  const { identifier } = JSON.parse(readFileSync(join(ROOT, 'src-tauri', 'tauri.conf.json'), 'utf8'))
  // The classes keep the package; the application id can carry the debug suffix (ADR-0556), so it is read from what Gradle built.
  const { applicationId } = JSON.parse(readFileSync(join(dirname(apk), 'output-metadata.json'), 'utf8'))
  note(`installing on ${serial}`)
  read(adb, ['-s', serial, 'install', '-r', apk])
  const run = (args) => {
    const r = spawnSync(adb, args, { encoding: 'utf8' })
    if (r.error) throw new Failure(`${adb} ${args[0]} failed: ${r.error.message}`)
    return r
  }
  startApp(run, serial, `${applicationId}/${identifier}.MainActivity`)
  note('started')
}

async function main() {
  const args = readArgs(process.argv.slice(2))
  const refused = args.error ?? refusal(process.env)
  if (refused) throw new Failure(refused)
  const tools = toolEnv(process.env, existsSync)
  if (tools.error) throw new Failure(tools.error)
  const adb = join(tools.env.ANDROID_HOME, 'platform-tools', process.platform === 'win32' ? 'adb.exe' : 'adb')
  let serial
  let { target } = args
  if (args.isRun) {
    const picked = pickDevice(read(adb, ['devices']), process.env.ANDROID_SERIAL)
    if (picked.error) throw new Failure(picked.error)
    serial = picked.serial
    target ??= targetOfAbis(read(adb, ['-s', serial, 'shell', 'getprop', 'ro.product.cpu.abilist']))
    if (!target) throw new Failure(`${serial} runs none of ${Object.values(TARGETS).map((t) => t.abi).join(', ')}`)
  }
  const apk = await build({ target: target ?? 'arm64', isRelease: args.isRelease }, tools.env)
  if (args.isRun) installAndStart(apk, adb, serial)
  process.stdout.write(`${apk}\n`)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((err) => {
    note(err instanceof Failure ? err.message : (err.stack ?? err))
    process.exitCode = 1
  })
}
