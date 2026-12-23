// node scripts/build-output/scratch-check.mjs <new or empty folder>
//   Checks recording and cleaning with real cargo runs in a small workspace it creates in that folder (a few minutes, no network).
// ADR-0543: the cleaning rests on Cargo internals — run this again when rust-toolchain.toml moves.
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const SCRIPTS = fileURLToPath(new URL('..', import.meta.url))
const folder = path.resolve(process.argv[2] ?? '')
if (!process.argv[2] || (fs.existsSync(folder) && fs.readdirSync(folder).length > 0)) {
  console.error('usage: node scripts/build-output/scratch-check.mjs <new or empty folder>')
  process.exit(2)
}
const ws = path.join(folder, 'ws')
const debug = path.join(ws, 'target', 'debug')
const state = path.join(debug, '.engram-build-output')
const hold = path.join(folder, 'hold')

// ── The workspace ──

const WAIT = `fn wait(name: &str) {
    if let Some(hold) = std::env::var_os("CHECK_HOLD") {
        let hold = std::path::PathBuf::from(hold);
        std::fs::write(hold.with_extension(name), "").unwrap();
        while hold.exists() { std::thread::sleep(std::time::Duration::from_millis(50)); }
    }
}`
const FILES = {
  'Cargo.toml': '[workspace]\nresolver = "2"\nmembers = ["app", "util", "mac"]\n',
  'mac/Cargo.toml': '[package]\nname = "mac"\nversion = "0.1.0"\nedition = "2021"\n[lib]\nproc-macro = true\n',
  'mac/src/lib.rs':
    'use proc_macro::TokenStream;\n#[proc_macro]\npub fn two(_: TokenStream) -> TokenStream { "2u32".parse().unwrap() }\n',
  'util/Cargo.toml': '[package]\nname = "util"\nversion = "0.1.0"\nedition = "2021"\n[features]\nextra = []\n',
  'util/build.rs': `${WAIT}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CHECK_HOLD");
    wait("building");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("made.rs"), "pub const MADE: u32 = 1;").unwrap();
}\n`,
  'util/src/lib.rs': `include!(concat!(env!("OUT_DIR"), "/made.rs"));
/// \`\`\`
/// assert_eq!(util::made(), 1);
/// \`\`\`
pub fn made() -> u32 { MADE }
/// \`\`\`
${`${WAIT}\nwait("doctest");`.replace(/^/gm, '/// ')}
/// \`\`\`
pub fn waits() {}
#[cfg(test)]
mod tests { #[test] fn made_is_one() { assert_eq!(super::made(), 1); } }\n`,
  'app/Cargo.toml': `[package]
name = "app"
version = "0.1.0"
edition = "2021"
[features]
extra = ["util/extra"]
[lib]
name = "app_lib"
crate-type = ["rlib", "cdylib"]
[dependencies]
util = { path = "../util" }
mac = { path = "../mac" }
[[test]]
name = "arguments"
harness = false
[[bin]]
name = "only_extra"
path = "src/extra.rs"
required-features = ["extra"]\n`,
  'app/src/lib.rs': 'pub fn three() -> u32 { util::made() + mac::two!() }\n',
  'app/src/main.rs': 'fn main() { println!("app {}", app_lib::three()); }\n',
  'app/src/extra.rs': 'fn main() {}\n',
  'app/examples/shown.rs': 'fn main() { println!("{}", app_lib::three()); }\n',
  'app/tests/arguments.rs': 'fn main() { println!("arguments {:?}", std::env::args().skip(1).collect::<Vec<_>>()); }\n',
  'app/tests/whole.rs': `${WAIT}
#[test] fn runs_the_app() {
    assert!(std::process::Command::new(env!("CARGO_BIN_EXE_app")).status().unwrap().success());
}
#[test] #[ignore] fn waits() { wait("testing"); }
#[test] #[ignore] fn fails() { panic!("on purpose"); }\n`,
}
for (const [name, text] of Object.entries(FILES)) {
  fs.mkdirSync(path.dirname(path.join(ws, name)), { recursive: true })
  fs.writeFileSync(path.join(ws, name), text)
}
fs.copyFileSync(path.join(SCRIPTS, '..', 'rust-toolchain.toml'), path.join(ws, 'rust-toolchain.toml'))
fs.mkdirSync(path.join(ws, '.git')) // what makes it a worktree for the runner

// Another worktree, whose path begins like this one's.
const other = `${ws}-other`
for (const name of ['Cargo.toml', 'build.rs', 'src/lib.rs']) {
  fs.mkdirSync(path.dirname(path.join(other, name)), { recursive: true })
  fs.writeFileSync(path.join(other, name), FILES[`util/${name}`])
}

// Cargo starts test executables through this (its "runner" setting). It stretches the gap before one: the executable comes up only
// after the cleaner has had its locks for a moment, so that the cleaner's first look finds nothing.
const GAP = path.join(folder, 'gap.mjs')
fs.writeFileSync(GAP, `import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
const [executable, ...args] = process.argv.slice(2)
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const isLocked = () => { try { fs.readFileSync(${JSON.stringify(path.join(debug, '.cargo-build-lock'))}); return false } catch { return true } }
fs.writeFileSync(process.env.CHECK_HOLD + '.gap', '')
while (!isLocked()) await pause(20)
await pause(1000)
process.exitCode = spawnSync(executable, args, { stdio: 'inherit' }).status
`)

// ── Helpers ──

let failed = 0
function check(name, ok, detail = '') {
  if (!ok) failed++
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${detail === '' ? '' : ` — ${detail}`}`)
}

async function until(what, isDone) {
  for (let i = 0; !isDone(); i++) {
    if (i > 3000) throw new Error(`waited too long for ${what}`) // a hang guard, 10 min
    await sleep(200)
  }
}

const { CI: _, ...CARGO_ENV } = process.env // with CI set, even empty, cargo compiles without incremental folders
const direct = (...args) => {
  const r = spawnSync('cargo', args, { cwd: ws, encoding: 'utf8', env: CARGO_ENV })
  if (r.status !== 0) throw new Error(`cargo ${args.join(' ')}: ${r.stderr}`)
  return r.stdout
}

let runs = 0
async function detached(command) {
  const log = path.join(folder, `run-${++runs}.log`)
  // Through variables: no quoting of this line touches the command.
  const line = '& $env:CHECK_SCRIPT -Command $env:CHECK_COMMAND -WorkDir $env:CHECK_WS -LogFile $env:CHECK_LOG'
  const started = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', line], {
    encoding: 'utf8',
    env: { ...process.env, CHECK_SCRIPT: path.join(SCRIPTS, 'run-detached.ps1'), CHECK_COMMAND: command, CHECK_WS: ws, CHECK_LOG: log },
  })
  if (started.status !== 0) throw new Error(started.stdout + started.stderr)
  const text = () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8') : '')
  await until(`the end of ${command}`, () => /__EXIT=-?\d+/.test(text()))
  fs.rmSync(/BAT=(.*)/.exec(started.stdout)[1].trim())
  return { text: text(), exit: Number(/__EXIT=(-?\d+)/.exec(text())[1]) }
}

const cleanAt = (root, ...switches) => {
  const script = path.join(SCRIPTS, 'build-output', 'clean.ps1')
  const args = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, '-Root', root, '-Node', process.execPath, ...switches]
  const r = spawnSync('powershell.exe', args, { cwd: folder, encoding: 'utf8' })
  return { exit: r.status, text: (r.stdout + r.stderr).trim() }
}
const clean = (...switches) => cleanAt(ws, ...switches)

const stamp = (time) => fs.writeFileSync(path.join(state, 'last-cleaning'), String(time))
const incremental = () => fs.readdirSync(path.join(debug, 'incremental'))
const units = () =>
  fs.readdirSync(path.join(debug, 'build')).flatMap((p) => fs.readdirSync(path.join(debug, 'build', p)).map((h) => `${p}/${h}`))
const records = () => fs.readdirSync(state).filter((n) => n.startsWith('record-')).length
/** How many artifacts a build with JSON output compiled, and how many there were. */
const compiled = (text) => {
  const artifacts = text.split(/\r?\n/).filter((l) => l.startsWith('{"reason":"compiler-artifact"')).map((l) => JSON.parse(l))
  return { all: artifacts.length, notFresh: artifacts.filter((a) => !a.fresh).map((a) => a.target.name) }
}
const checkFresh = (name, text) => {
  const { all, notFresh } = compiled(text)
  check(name, all > 0 && notFresh.length === 0, `${all - notFresh.length} of ${all} fresh ${notFresh.join(' ')}`)
}

// ── The checks ──

console.log(spawnSync('cargo', ['--version'], { cwd: ws, encoding: 'utf8' }).stdout.trim())

direct('build', '--workspace', '--features', 'app/extra')
direct('test', '--workspace', '--features', 'app/extra', '--no-run')
direct('check', '--workspace')
const BUILD = 'cargo build -p app'
const TEST = 'cargo test --workspace'
const build = await detached(BUILD)
const test = await detached(TEST)
check('a recorded build and test run end with 0', build.exit === 0 && test.exit === 0)
check('their logs hold no JSON', !/^\{"reason"/m.test(build.text + test.text))
check('the test results are in the log', (test.text.match(/^test result: ok/gm) ?? []).length >= 3)
check('one record each', records() === 2, `${records()} records`)

const noRun = await detached(`${TEST} --no-run`)
// Cargo sorts them and mixes / and \\ in these lines; its JSON does neither.
const executables = (text) => (text.match(/^ {2}Executable .*$/gm) ?? []).map((l) => l.trimEnd().replaceAll('/', '\\')).sort()
const shown = executables(noRun.text)
const cargosOwn = executables(spawnSync('cargo', ['test', '--workspace', '--no-run'], { cwd: ws, encoding: 'utf8' }).stderr)
check('test --no-run names the executables cargo names', shown.length > 0 && shown.join() === cargosOwn.join(), `${shown.length} lines`)
check('and is the same build', records() === 2)

// Links in the way: one inside a leftover unit, one in the place of a unit.
const outside = path.join(folder, 'outside')
fs.mkdirSync(path.join(outside, 'fingerprint'), { recursive: true })
fs.writeFileSync(path.join(outside, 'precious.txt'), 'x')
const recorded = new Set(
  fs.readdirSync(state).filter((n) => n.startsWith('record-')).flatMap((n) => JSON.parse(fs.readFileSync(path.join(state, n), 'utf8')).units),
)
const leftover = units().find((u) => !recorded.has(u) && fs.existsSync(path.join(debug, 'build', u, 'fingerprint')))
fs.mkdirSync(path.join(debug, 'build', leftover, 'out'), { recursive: true })
fs.symlinkSync(outside, path.join(debug, 'build', leftover, 'out', 'link'), 'junction')
fs.mkdirSync(path.join(debug, 'build', 'linked'))
fs.symlinkSync(outside, path.join(debug, 'build', 'linked', '0123456789abcdef'), 'junction')

stamp(Date.now()) // as if the leftovers were from the day before
const before = units().length
check('there is an incremental folder to remove', incremental().some((n) => n.startsWith('only_extra-')))
const dry = clean('-DryRun', '-Force')
check('a dry run changes nothing', dry.exit === 0 && units().length === before)
check('not again within a day', clean().text.startsWith('left: cleaned less than a day ago'))
const waiting = async (name, args, { cwd = ws, env = {} } = {}) => {
  fs.rmSync(`${hold}.${name}`, { force: true })
  fs.writeFileSync(hold, '')
  const child = spawn('cargo', args, { cwd, stdio: 'ignore', env: { ...CARGO_ENV, CHECK_HOLD: hold, ...env } })
  const ended = once(child, 'exit')
  await until(name, () => fs.existsSync(`${hold}.${name}`))
  return async () => {
    fs.rmSync(hold)
    return (await ended)[0]
  }
}
const endOther = await waiting('building', ['build'], { cwd: other })
const cleaned = clean('-Force')
check('a cargo of another worktree runs meanwhile', (await endOther()) === 0)
check('the leftovers go', cleaned.exit === 0 && units().length < before, `${before} → ${units().length} unit folders; ${cleaned.text}`)
check('the incremental folder nobody owns goes, the others stay', !incremental().some((n) => n.startsWith('only_extra-')) && incremental().length > 5)
check('a removed unit is gone', !units().includes(leftover), leftover)
check('the trash is empty', fs.readdirSync(path.join(state, 'trash')).length === 0)
check('links are not followed', fs.existsSync(path.join(outside, 'precious.txt')) && units().includes('linked/0123456789abcdef'))
const app = spawnSync(path.join(debug, 'app.exe'), { encoding: 'utf8' })
check('the executable at the top still runs', app.stdout.trim() === 'app 3', app.stdout.trim())
checkFresh('the recorded build compiles nothing', (await detached(`${BUILD} --message-format=json`)).text)
checkFresh('the recorded test run compiles nothing', (await detached(`${TEST} --message-format=json`)).text)
check('they are still the same two builds', records() === 2, `${records()} records`)

direct('build', '--workspace', '--features', 'app/extra')
clean('-Force')
checkFresh('an unrecorded build lives until the next cleaning', direct('build', '--workspace', '--features', 'app/extra', '--message-format=json'))

const endBuild = await waiting('building', ['test', '--workspace'])
const duringBuild = clean('-Force')
check('no cleaning while cargo test compiles', duringBuild.text.startsWith('left: .cargo-build-lock is held'), duringBuild.text)
check('which ends normally', (await endBuild()) === 0)

const WAITS = ['test', '-p', 'app', '--test', 'whole', '--', '--ignored', '--exact', 'waits']
const isTestExecutable = /^left: .*\\whole-[0-9a-f]+\.exe runs/
const endTest = await waiting('testing', WAITS)
const duringTest = clean('-Force')
check('nor while a test executable runs', isTestExecutable.test(duringTest.text), duringTest.text)
fs.symlinkSync(ws, path.join(folder, 'link'), 'junction')
check('nor when the worktree is named through a junction', isTestExecutable.test(cleanAt(path.join(folder, 'link'), '-Force').text))
check('nor when it is named by a relative path', isTestExecutable.test(cleanAt('ws', '-Force').text))
check('which ends normally', (await endTest()) === 0)
const RUNNER = 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER'
const endGap = await waiting('gap', WAITS, { env: { [RUNNER]: `node ${GAP}` } })
const duringGap = clean('-Force')
check('nor between two test executables', isTestExecutable.test(duringGap.text), duringGap.text)
check('which ends normally', (await endGap()) === 0)
const endDoctest = await waiting('doctest', ['test', '-p', 'util', '--doc'])
const duringDoctest = clean('-Force')
check('nor during a doctest', duringDoctest.text.startsWith('left: rustdoc.exe runs for this worktree'), duringDoctest.text)
check('which ends normally', (await endDoctest()) === 0)

const failing = await detached('cargo test -p app --test whole -- --ignored --exact fails')
check('a failing test run ends as cargo does', failing.exit === 101 && /^failures:/m.test(failing.text), `__EXIT=${failing.exit}`)
check('and is recorded', records() === 3, `${records()} records`)
const passed = await detached(String.raw`cargo test -p app --test arguments -- "^\s*x[^/]" "a b" "a & b" "q\"q"`)
check('^, blanks and quotes arrive', passed.text.includes(String.raw`arguments ["^\\s*x[^/]", "a b", "a & b", "q\"q"]`), /^arguments.*/m.exec(passed.text)?.[0])
const chained = await detached('cargo --version && cargo --list > nul')
check('a chained line runs as it is', chained.exit === 0 && chained.text.startsWith('cargo '))

const log = path.join(state, 'log.txt')
const logged = fs.readFileSync(log, 'utf8').length
stamp(Date.now() - 25 * 60 * 60 * 1000)
await detached(BUILD)
const added = () => fs.readFileSync(log, 'utf8').slice(logged)
await until('the cleaning a build starts', () => added().includes(' clean: '))
check('a build starts the daily cleaning', added().includes(' clean: removed '), added().trim())

console.log(failed === 0 ? 'scratch-check: all passed' : `scratch-check: ${failed} FAILED`)
process.exitCode = failed === 0 ? 0 : 1
