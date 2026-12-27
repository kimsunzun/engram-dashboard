// ADR-0543: the runner `scripts/build-output/run-cargo.mjs` — what reaches its caller (output, exit code, end) and when it records or
//   starts a cleaning. A real child process runs it over a fake cargo that plays the lines and the exit code a test gives it.
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { afterAll, beforeEach, describe, expect, it, vi } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  dirname(path: string): string
  pathToFileURL(path: string): { href: string }
  mkdtempSync(prefix: string): string
  realpathSync(path: string): string
  symlinkSync(target: string, path: string, type: string): void
  mkdirSync(path: string, opts: { recursive: boolean }): void
  writeFileSync(path: string, data: string): void
  readFileSync(path: string, enc: string): string
  readdirSync(path: string): string[]
  existsSync(path: string): boolean
  linkSync(from: string, to: string): void
  rmSync(path: string, opts: { recursive: boolean; force: boolean; maxRetries: number }): void
  tmpdir(): string
  spawnSync(
    cmd: string,
    args: string[],
    opts: { cwd?: string; encoding: string; env?: Record<string, string | undefined>; maxBuffer?: number; timeout: number },
  ): { status: number | null; stdout: string; stderr: string }
}
declare const process: { cwd(): string; execPath: string; platform: string; env: Record<string, string | undefined>; kill(pid: number, signal: number): void }

const { join, dirname } = require('node:path')
const { pathToFileURL } = require('node:url')
const { mkdtempSync, realpathSync, symlinkSync, mkdirSync, writeFileSync, readFileSync, readdirSync, existsSync, linkSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { spawnSync } = require('node:child_process')

const SCRIPTS = join(process.cwd(), 'scripts')
// Real: on macOS the temporary folder is a link, and a child process reports its working directory without it.
const TMP = realpathSync(mkdtempSync(join(tmpdir(), 'build-output-')))
const HANG_GUARD = 60_000
vi.setConfig({ testTimeout: HANG_GUARD }) // no test here measures time; a cold start of powershell.exe alone can pass the default 5 s

// Plays the file SCENARIO: writes its own arguments, starts the `grandchild` and waits until it is up, prints `out` and `err`, exits
//   with `code`. `thenBreak` = a file the runner writes: once it is there, a folder takes its place before the exit.
const FAKE_CARGO = join(TMP, 'fake-cargo.mjs')
writeFileSync(
  FAKE_CARGO,
  `import fs from 'node:fs'
import { spawn } from 'node:child_process'
const s = JSON.parse(fs.readFileSync(process.env.SCENARIO, 'utf8'))
fs.writeFileSync(process.env.SCENARIO + '.argv', JSON.stringify(process.argv.slice(2)))
if (s.grandchild) spawn(process.execPath, ['-e', s.grandchild], { stdio: ['ignore', 'inherit', 'ignore'], detached: true }).unref()
while (s.grandchild && !fs.existsSync('grandchild-is-up')) await new Promise((r) => setTimeout(r, 20))
if (s.err) fs.writeSync(2, s.err)
process.exitCode = s.code ?? 0
process.stdout.write(s.out, () => fs.writeFileSync('out-is-written', ''))
if (s.thenBreak) {
  while (!fs.existsSync(s.thenBreak)) await new Promise((r) => setTimeout(r, 20))
  fs.rmSync(s.thenBreak)
  fs.mkdirSync(s.thenBreak)
}
`,
)
const DRIVER = join(TMP, 'driver.mjs')
writeFileSync(
  DRIVER,
  `import fs from 'node:fs'
import { runCargo } from '${pathToFileURL(join(SCRIPTS, 'build-output', 'run-cargo.mjs')).href}'
process.exitCode = await runCargo(process.argv.slice(2), {
  cargo: process.env.NO_CARGO ? [process.env.NO_CARGO] : [process.execPath, ${JSON.stringify(FAKE_CARGO)}],
  rustc: () => 'rustc 1',
  clean: (root) => fs.writeFileSync(process.env.SCENARIO + '.cleaned', root),
  ...JSON.parse(process.env.LIMITS ?? '{}'),
})
`,
)

afterAll(() => rmSync(TMP, { recursive: true, force: true, maxRetries: 5 }))

let ws = ''
let state = ''
let scenario = ''
beforeEach(() => {
  ws = mkdtempSync(join(TMP, 'ws-'))
  state = join(ws, 'target', 'debug', '.engram-build-output')
  scenario = join(ws, 'scenario.json')
  mkdirSync(join(ws, '.git'), { recursive: true })
  mkdirSync(join(ws, 'target', 'debug'), { recursive: true })
})

type Scenario = { out: string; code?: number; err?: string; grandchild?: string; thenBreak?: string }

function run(args: string[], play: Scenario, env: Record<string, string | undefined> = {}) {
  writeFileSync(scenario, JSON.stringify(play))
  const { status, stdout, stderr } = spawnSync(process.execPath, [DRIVER, ...args], {
    cwd: ws,
    encoding: 'utf8',
    env: { ...process.env, CI: undefined, SCENARIO: scenario, ...env },
    maxBuffer: 64 * 1024 * 1024,
    timeout: HANG_GUARD,
  })
  return { status, stdout, stderr }
}

const HASH = '0123456789abcdef'
const line = (message: unknown) => `${JSON.stringify(message)}\n`
const unitFile = (pkg: string, hash = HASH) => join(ws, 'target', 'debug', 'build', pkg, hash, 'out', `${pkg}.exe`)
const artifact = (pkg: string, file: string, more: Record<string, unknown> = {}) =>
  line({
    reason: 'compiler-artifact',
    package_id: `path+file:///x/${pkg}#0.1.0`,
    manifest_path: join(ws, pkg, 'Cargo.toml'),
    target: { kind: ['bin'], name: pkg, src_path: join(ws, pkg, 'src', 'main.rs') },
    profile: { test: false },
    filenames: [file],
    executable: null,
    fresh: true,
    ...more,
  })
const FINISHED = line({ reason: 'build-finished', success: true })
const FAILED = line({ reason: 'build-finished', success: false })

const argv = () => JSON.parse(readFileSync(`${scenario}.argv`, 'utf8')) as string[]
const records = () =>
  (existsSync(state) ? readdirSync(state) : [])
    .filter((n) => n.startsWith('record-'))
    .map((n) => JSON.parse(readFileSync(join(state, n), 'utf8')) as { units: string[]; rustc: string })
const log = () => readFileSync(join(state, 'log.txt'), 'utf8')

describe('build-output runner — what the caller sees', () => {
  it('asks cargo for JSON, takes those lines out and records the units, fresh ones included', () => {
    const script = line({ reason: 'build-script-executed', package_id: 'x', out_dir: dirname(unitFile('sys', 'fedcba9876543210')) })
    const out = `a line of a macro\n${artifact('app', unitFile('app'))}${script}${FINISHED}`
    const r = run(['build', '-p', 'app', '--', 'x'], { out, err: 'Compiling\n' })
    expect(r).toEqual({ status: 0, stdout: 'a line of a macro\n', stderr: 'Compiling\n' })
    expect(argv()).toEqual(['build', '--message-format=json-render-diagnostics', '-p', 'app', '--', 'x'])
    expect(records().map((x) => [x.units, x.rustc])).toEqual([[[`app/${HASH}`, 'sys/fedcba9876543210'], 'rustc 1']])
  })

  it('a caller that asked for JSON itself gets every line, and it is the same build', () => {
    const out = `${artifact('app', unitFile('app'))}${FINISHED}`
    run(['build'], { out })
    const r = run(['build', '--message-format=json'], { out })
    expect(r.stdout).toBe(out)
    expect(argv()).toEqual(['build', '--message-format=json'])
    expect(records()).toHaveLength(1)
  })

  it('another format or another output folder: cargo as asked, nothing recorded', () => {
    const out = `${artifact('app', unitFile('app'))}${FINISHED}`
    for (const args of [['build', '--message-format=short'], ['build', '--release'], ['test', '--target-dir', 'x']]) {
      expect(run(args, { out, code: 3 })).toEqual({ status: 3, stdout: out, stderr: '' })
      expect(argv()).toEqual(args)
    }
    expect(records()).toEqual([])
  })

  it('a failing test run: exit code and output of cargo, recorded all the same; nothing is taken out after the build', () => {
    const tests = `{"reason":"a test prints this"}\nfailures:\n    one\ntest result: FAILED. 0 passed; 1 failed`
    const r = run(['test'], { out: `${artifact('app', unitFile('app'))}${FINISHED}${tests}`, code: 101 })
    expect(r).toEqual({ status: 101, stdout: tests, stderr: '' })
    expect(records()).toHaveLength(1)
  })

  it('much output right before the end arrives whole', () => {
    const tests = `${'a line of a test\n'.repeat(200_000)}test result: ok\n`
    const r = run(['test'], { out: `${artifact('app', unitFile('app'))}${FINISHED}${tests}` })
    expect(r.stdout.length).toBe(tests.length)
    expect(r.stdout.endsWith('test result: ok\n')).toBe(true)
  })

  it('a cargo that cannot be started is a failure with a message', () => {
    const r = run(['build'], { out: '' }, { NO_CARGO: join(TMP, 'no-such-cargo.exe') })
    expect(r.status).toBe(1)
    expect(r.stderr).toContain('could not run cargo')
  })

  it('test --no-run names the test executables, which cargo leaves out with JSON on', () => {
    const file = unitFile('app')
    const out = `${artifact('app', file, { executable: file, profile: { test: true } })}${artifact('tool', unitFile('tool'), { executable: 'x' })}${FINISHED}`
    const shown = `  Executable unittests ${join('src', 'main.rs')} (${file.slice(ws.length + 1)})\n`
    expect(run(['test', '--no-run'], { out }).stderr).toBe(shown)
    expect(run(['test', '--no-run', '-q'], { out }).stderr).toBe('')
    expect(run(['test', '--no-run', '--message-format=json'], { out }).stderr).toBe('')
    expect(run(['test', '--', '--no-run'], { out }).stderr).toBe('')
  })
})

describe('build-output runner — a process that keeps the pipe', () => {
  // The grandchild goes on until the file `stop` appears. It writes nothing before cargo has: its text would run into cargo's lines.
  function runWithGrandchild(eachTurn: string, limits: Record<string, number>) {
    const at = (name: string) => JSON.stringify(join(ws, name))
    const grandchild = `const fs=require('fs');process.stdout.on('error',()=>{});fs.writeFileSync(${at('pid')},String(process.pid));fs.writeFileSync(${at('grandchild-is-up')},'');
      const t=setInterval(()=>{if(fs.existsSync(${at('out-is-written')})){${eachTurn}};if(fs.existsSync(${at('stop')})){clearInterval(t);process.exit()}},20)`
    const out = `${artifact('app', unitFile('app'))}${FINISHED}test result: ok\n`
    try {
      const r = run(['test'], { out, code: 5, grandchild }, { LIMITS: JSON.stringify(limits) })
      process.kill(Number(readFileSync(join(ws, 'pid'), 'utf8')), 0) // throws when it is gone: then nothing held the pipe
      return r
    } finally {
      writeFileSync(join(ws, 'stop'), '')
    }
  }

  it('ends after a silence, with the exit code and the last lines of cargo', () => {
    const r = runWithGrandchild('', { silenceMs: 1_000, limitMs: 10 * HANG_GUARD })
    expect([r.status, r.stdout]).toEqual([5, 'test result: ok\n'])
  })

  it('ends at the limit when that process goes on writing', () => {
    const r = runWithGrandchild(`process.stdout.write('.')`, { silenceMs: 10 * HANG_GUARD, limitMs: 2_000 })
    expect(r.status).toBe(5)
    expect(r.stdout).toMatch(/^test result: ok\n\.+$/)
  })
})

describe('build-output runner — what is recorded', () => {
  it('a build that failed keeps the earlier record', () => {
    run(['build'], { out: `${artifact('app', unitFile('app'))}${FINISHED}` })
    run(['build'], { out: `${artifact('tool', unitFile('tool'))}${FAILED}`, code: 101 })
    expect(records().map((r) => r.units)).toEqual([[`app/${HASH}`]])
  })

  it('the same build replaces its record', () => {
    run(['build'], { out: `${artifact('app', unitFile('app'))}${FINISHED}` })
    run(['build', '-v'], { out: `${artifact('tool', unitFile('tool'))}${FINISHED}` })
    expect(records().map((r) => r.units)).toEqual([[`tool/${HASH}`]])
  })

  it('an executable named at the top of target/debug is traced to its unit through the hard link', () => {
    for (const [hash, text] of [['aaaaaaaaaaaaaaaa', '1'], ['bbbbbbbbbbbbbbbb', '2']]) {
      mkdirSync(dirname(unitFile('app', hash)), { recursive: true })
      writeFileSync(unitFile('app', hash), text)
    }
    const top = join(ws, 'target', 'debug', 'app.exe')
    linkSync(unitFile('app', 'bbbbbbbbbbbbbbbb'), top)
    run(['build'], { out: `${artifact('app', top)}${FINISHED}` })
    expect(records().map((r) => r.units)).toEqual([['app/bbbbbbbbbbbbbbbb']])
  })

  it('output that cannot be traced: the earlier record stays, a line in the log, nothing in the output', () => {
    run(['build'], { out: `${artifact('app', unitFile('app'))}${FINISHED}` })
    const top = join(ws, 'target', 'debug', 'tool.exe')
    writeFileSync(top, 'a copy, not a link')
    for (const file of [top, join(TMP, 'elsewhere', 'debug', 'build', 'tool', HASH, 'out', 'tool.exe')]) {
      const r = run(['build'], { out: `${artifact('tool', file)}${FINISHED}` })
      expect(r).toEqual({ status: 0, stdout: '', stderr: '' })
      expect(log()).toContain(`not recorded: no unit folder found for ${file}`)
    }
    expect(records().map((r) => r.units)).toEqual([[`app/${HASH}`]])
  })
})

describe('build-output runner — when a cleaning starts', () => {
  const lastCleaning = () => join(state, 'last-cleaning')
  const cleaned = () => existsSync(`${scenario}.cleaned`)
  const build = (env: Record<string, string> = {}, message = FINISHED) =>
    run(['build'], { out: `${artifact('app', unitFile('app'))}${message}` }, env)

  it('the first record only notes the time', () => {
    const before = Date.now()
    build()
    expect(Number(readFileSync(lastCleaning(), 'utf8'))).toBeGreaterThanOrEqual(before)
    expect(cleaned()).toBe(false)
  })

  it.runIf(process.platform === 'win32')('more than a day after the last one, after a recorded build, outside CI', () => {
    build()
    writeFileSync(lastCleaning(), String(Date.now() - 25 * 60 * 60 * 1000))
    build({}, FAILED)
    expect(cleaned(), 'a build that is not recorded').toBe(false)
    build({ CI: 'true' })
    expect(cleaned(), 'in CI').toBe(false)
    build()
    expect(readFileSync(`${scenario}.cleaned`, 'utf8')).toBe(ws)
  })

  it.runIf(process.platform === 'win32')('a time that cannot be read is a line in the log, not a cleaning', () => {
    const r = run(['build'], { out: `${artifact('app', unitFile('app'))}${FINISHED}`, thenBreak: lastCleaning() }, { CI: undefined })
    expect(r).toEqual({ status: 0, stdout: '', stderr: '' })
    expect(log()).toMatch(/last cleaning: EISDIR/)
    expect(log()).not.toContain('not recorded')
    expect(cleaned()).toBe(false)
  })

  it.runIf(process.platform === 'win32')('not when target is a link to another folder', () => {
    rmSync(join(ws, 'target'), { recursive: true, force: true, maxRetries: 5 })
    mkdirSync(join(ws, 'elsewhere', 'debug'), { recursive: true })
    symlinkSync(join(ws, 'elsewhere'), join(ws, 'target'), 'junction')
    build()
    writeFileSync(lastCleaning(), String(Date.now() - 25 * 60 * 60 * 1000))
    build()
    expect(records()).toHaveLength(1)
    expect(cleaned()).toBe(false)
  })

  it('not within a day', () => {
    build()
    writeFileSync(lastCleaning(), String(Date.now() - 23 * 60 * 60 * 1000))
    build()
    expect(cleaned()).toBe(false)
  })
})

/** Runs `body` with the functions of a PowerShell script and `$data` — only the functions: the scripts start processes or delete. */
function withFunctions(script: string, body: string, data: unknown): unknown {
  const probe = `
$ast = [Management.Automation.Language.Parser]::ParseFile($env:PROBE_SCRIPT, [ref]$null, [ref]$null)
foreach ($f in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] }, $true)) {
  . ([scriptblock]::Create($f.Extent.Text))
}
$data = $env:PROBE_DATA | ConvertFrom-Json
${body}`
  const r = spawnSync('powershell.exe', ['-NoProfile', '-Command', probe], {
    encoding: 'utf8',
    env: { ...process.env, PROBE_SCRIPT: script, PROBE_DATA: JSON.stringify(data) },
    timeout: HANG_GUARD,
  })
  expect(r.stderr).toBe('')
  return JSON.parse(r.stdout)
}

/** The result of the function `name` for each line. */
const perLine = (script: string, name: string, second: string, lines: string[]) =>
  withFunctions(script, `ConvertTo-Json -Compress @($data.lines | ForEach-Object { ${name} $_ $data.second })`, { lines, second })

describe('clean.ps1 — whose cargo, rustc or rustdoc it is', () => {
  it.runIf(process.platform === 'win32')('a command line that names the worktree or a path in it, not a longer name', () => {
    const names = (lines: string[]) => perLine(join(SCRIPTS, 'build-output', 'clean.ps1'), 'Test-NamesFolder', 'I:\\Apps\\my (dash)', lines)
    const own = [
      'rustc --out-dir I:/Apps/my (dash)/target/debug/build/a/0/out',
      'rustdoc --test "I:\\Apps\\my (dash)\\src\\lib.rs"',
      'rustc -C incremental=i:\\apps\\MY (DASH)\\target',
      'cargo build --manifest-path "I:\\\\Apps\\\\my (dash)\\\\Cargo.toml"',
      'cargo -C "I:/Apps/my (dash)" test',
      'cargo -C I:/Apps/my (dash)',
    ]
    const others = ['cargo test -p a', 'cargo -C "I:/Apps/my (dash)-wt5" test', 'rustc I:/Apps/my (dash)2/x.rs', 'rustc I:/Apps/my.rs', '']
    expect(names([...own, ...others])).toEqual([...own.map(() => true), ...others.map(() => false)])
  })

  it.runIf(process.platform === 'win32')('one that runs with an unreadable command line counts, one that has ended meanwhile does not', () => {
    // Each case: the processes of the listing, and those still there when one is asked for again.
    const reasons = (cases: { listed: object[]; again: object[] }[]) =>
      withFunctions(
        join(SCRIPTS, 'build-output', 'clean.ps1'),
        `function Get-CimInstance($Class, $Property, $Filter) { if ($Filter) { $case.again } else { $case.listed } }
ConvertTo-Json -Compress @($data | ForEach-Object { $case = $_; "$(Get-RunningReason 'I:\\ws\\target\\debug\\build\\' @('X:/', 'I:\\ws'))" })`,
        cases,
      )
    const program = (Name: string, CommandLine: string | null, ExecutablePath: string | null = null) => ({ ProcessId: 7, Name, CommandLine, ExecutablePath })
    const cargo = program('cargo.exe', null)
    expect(
      reasons([
        { listed: [cargo], again: [cargo] },
        { listed: [cargo], again: [] },
        { listed: [cargo], again: [program('cargo.exe', 'cargo -C I:/other test')] },
        { listed: [cargo], again: [program('cargo.exe', 'cargo -C X:/crates test')] },
        { listed: [program('node.exe', null)], again: [program('node.exe', null)] },
        { listed: [program('a.exe', null, 'i:\\WS\\target\\debug\\build\\a\\0\\out\\a.exe')], again: [] },
      ]),
    ).toEqual([
      'cargo.exe runs with an unreadable command line (pid 7)',
      '',
      '',
      'cargo.exe runs for this worktree (pid 7)',
      '',
      'i:\\WS\\target\\debug\\build\\a\\0\\out\\a.exe runs (pid 7)',
    ])
  })
})

describe('run-detached.ps1 — which command lines go through the runner', () => {
  const rewritten = (lines: string[]) => perLine(join(SCRIPTS, 'run-detached.ps1'), 'Use-CargoRunner', 'R.mjs', lines)

  it.runIf(process.platform === 'win32')('build, test and check do; a chain, a redirect and everything else stay as they are', () => {
    const through = ['build', 'test -p a -- "^x[^/]" "a & b"', 'check -p a --features ws', 'test -- "a > b|c"']
    const alone = [
      'cargo build && cargo test',
      'cargo test | more',
      'cargo build > x.log',
      'cargo test "a" & echo x',
      'cargo run -p a',
      'cargo tree',
      'cargo builder',
      'cargo +nightly build',
      'cargo-build test',
      'cmd /d /c "set A=1&& cargo build"',
      'node scripts/build-client-shell.mjs',
    ]
    const got = rewritten([...through.map((c) => `cargo ${c}`), ...alone])
    expect(got).toEqual([...through.map((c) => `node "R.mjs" ${c}`), ...alone])
  })
})
