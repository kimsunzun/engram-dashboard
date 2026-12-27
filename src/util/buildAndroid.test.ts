// ADR-0556: the decisions of `scripts/build-android.mjs` — which end of the Tauri CLI counts as the refused symbolic link, what stops a build before it
//   starts, that tracked files come back, which device is taken — and the values the script shares with the CI job and the Android project.
//   The build itself is not run here.
// Placement exception = the same as `devConfigOverlay.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

declare function require(id: string): {
  join(...parts: string[]): string
  mkdtempSync(prefix: string): string
  writeFileSync(path: string, data: string): void
  readFileSync(path: string, enc: string): string
  rmSync(path: string, opts: { recursive?: boolean; force: boolean }): void
  tmpdir(): string
  createRequire(filename: string): (id: string) => unknown
}
declare const process: { cwd(): string }

const { join } = require('node:path')
const { mkdtempSync, writeFileSync, readFileSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { createRequire } = require('node:module')

type Args = { isRelease: boolean; target?: string; isRun: boolean; error?: string }
type Target = { triple: string; cli: string; arch: string; abi: string }
type Env = Record<string, string | undefined>

// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const ROOT = process.cwd()
const { readArgs, refusal, toolEnv, cliEnd, gradleArgs, keepingFiles, pickDevice, targetOfAbis, startApp, TARGETS, NDK_VERSION } = createRequire(join(ROOT, 'package.json'))(
  join(ROOT, 'scripts', 'build-android.mjs'),
) as {
  readArgs: (argv: string[]) => Args
  refusal: (env: Env) => string | undefined
  toolEnv: (env: Env, exists: (folder: string) => boolean) => { env?: Env; error?: string }
  cliEnd: (status: number | null, output: string) => 'done' | 'symlink' | 'failed'
  gradleArgs: (target: Target, isRelease: boolean) => string[]
  keepingFiles: <T>(files: string[], work: () => Promise<T>) => Promise<T>
  pickDevice: (listing: string, wanted?: string) => { serial?: string; error?: string }
  targetOfAbis: (abis: string) => string | undefined
  startApp: (run: (args: string[]) => { status: number | null; stdout: string; stderr: string }, serial: string, component: string) => void
  TARGETS: Record<string, Target>
  NDK_VERSION: string
}

// The end of a real run on a PC without Developer Mode (tauri-cli 2.11.2), the paths shortened.
const LINK_REFUSED = `    \x1b[1m\x1b[92m    Finished\x1b[0m \`dev\` profile [unoptimized + debuginfo] target(s) in 3m 14s
        Info symlinking lib "I:\\\\x\\\\libengram_dashboard_lib.so" in jniLibs dir "I:\\\\x\\\\jniLibs/x86_64"
failed to build Android app: Failed to create a symbolic link from "I:\\\\x\\\\a.so" to file "I:\\\\y\\\\a.so"
Creation symbolic link is not allowed for this system.

For Windows 10 or newer:
You should use developer mode.
       \x1b[1;31mError\x1b[0m failed to build Android app: Failed to create a symbolic link from "I:\\\\x\\\\a.so" to file "I:\\\\y\\\\a.so"
Creation symbolic link is not allowed for this system.
`

describe('cliEnd — how the Tauri CLI ended', () => {
  it('exit 0 is done, whatever was printed', () => {
    expect(cliEnd(0, '')).toBe('done')
    expect(cliEnd(0, LINK_REFUSED)).toBe('done')
  })

  it('the refused link alone is the case the script goes on from', () => {
    expect(cliEnd(1, LINK_REFUSED)).toBe('symlink')
    expect(cliEnd(1, LINK_REFUSED.replace(/\n/g, '\r\n'))).toBe('symlink')
    // A warning that speaks of an error is not one.
    expect(cliEnd(1, `warning: unused variable: \`error\`\n${LINK_REFUSED}`)).toBe('symlink')
  })

  it.each([
    ['a compile error', 'error[E0432]: unresolved import'],
    ['a page build error', '       Error beforeBuildCommand `npm run build` failed with exit code 2'],
    ['a Gradle failure', 'FAILURE: Build failed with an exception.'],
  ])('%s is a failure, also beside the refused link', (_, line) => {
    expect(cliEnd(1, line)).toBe('failed')
    expect(cliEnd(1, `${line}\n${LINK_REFUSED}`)).toBe('failed')
  })

  it('a link that failed for another reason, a killed CLI and a silent end are failures', () => {
    expect(cliEnd(1, 'Error failed to build Android app: Failed to create a symbolic link from "a" to file "b"\nThe disk is full.')).toBe('failed')
    expect(cliEnd(null, '')).toBe('failed')
    expect(cliEnd(1, '')).toBe('failed')
  })
})

describe('what stops a build before it starts', () => {
  it('refuses an inherited TAURI_CONFIG', () => {
    expect(refusal({ TAURI_CONFIG: '{"identifier":"x"}' })).toContain('TAURI_CONFIG')
    expect(refusal({ TAURI_CONFIG: '' })).toBeUndefined()
    expect(refusal({})).toBeUndefined()
  })

  it('reads its arguments and refuses what it does not know', () => {
    expect(readArgs([])).toEqual({ isRelease: false, target: undefined, isRun: false })
    expect(readArgs(['--release', '--target', 'x86_64'])).toEqual({ isRelease: true, target: 'x86_64', isRun: false })
    expect(readArgs(['--target', 'armv7']).error).toContain('--target')
    expect(readArgs(['--target']).error).toContain('--target')
    expect(readArgs(['--target', 'toString']).error).toContain('--target')
    expect(readArgs(['--relase']).error).toContain('--relase')
    expect(readArgs(['--run', '--release']).error).toContain('--run')
  })

  it('finds the tools, lets the caller\'s folders win, and names what is missing', () => {
    const everything = () => true
    const usual = toolEnv({ LOCALAPPDATA: 'L', ProgramFiles: 'P' }, everything).env
    expect(usual?.NDK_HOME).toBe(join('L', 'Android', 'Sdk', 'ndk', NDK_VERSION))
    const own = toolEnv({ LOCALAPPDATA: 'L', ANDROID_HOME: 'sdk', NDK_HOME: 'ndk', JAVA_HOME: 'java' }, everything).env
    expect([own?.ANDROID_HOME, own?.NDK_HOME, own?.JAVA_HOME]).toEqual(['sdk', 'ndk', 'java'])
    expect(toolEnv({ ANDROID_HOME: 'sdk' }, () => false).error).toContain('SDK')
    expect(toolEnv({ ANDROID_HOME: 'sdk', JAVA_HOME: 'java' }, (f) => !f.includes('ndk')).error).toContain(NDK_VERSION)
    expect(toolEnv({ ANDROID_HOME: 'sdk' }, (f) => f.startsWith('sdk')).error).toContain('JAVA_HOME')
  })
})

describe('keepingFiles', () => {
  let dir = ''
  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), 'build-android-'))
  })
  afterEach(() => rmSync(dir, { recursive: true, force: true }))

  it('puts back what the build changed or removed, after a success and after a failure', async () => {
    const [changed, removed] = [join(dir, 'a.json'), join(dir, 'b.json')]
    const spoil = () => {
      writeFileSync(changed, 'android')
      rmSync(removed, { force: true })
    }
    for (const fails of [false, true]) {
      writeFileSync(changed, 'one\r\n')
      writeFileSync(removed, 'two')
      const run = keepingFiles([changed, removed], async () => {
        spoil()
        if (fails) throw new Error('build failed')
        return 'apk'
      })
      if (fails) await expect(run).rejects.toThrow('build failed')
      else expect(await run).toBe('apk')
      expect(readFileSync(changed, 'utf8')).toBe('one\r\n')
      expect(readFileSync(removed, 'utf8')).toBe('two')
    }
  })
})

describe('pickDevice — the one device to install on', () => {
  const listing = (...rows: string[]) => ['List of devices attached', ...rows, ''].join('\r\n')

  it('takes the one that is ready', () => {
    expect(pickDevice(listing('emulator-5580\tdevice'))).toEqual({ serial: 'emulator-5580' })
    expect(pickDevice(listing('PHONE\tunauthorized', 'emulator-5580\tdevice'))).toEqual({ serial: 'emulator-5580' })
  })

  it('takes none when none or several are ready, and says what it saw', () => {
    expect(pickDevice(listing()).error).toContain('none')
    expect(pickDevice(listing('PHONE\tunauthorized')).error).toContain('PHONE (unauthorized)')
    expect(pickDevice(listing('PHONE\tdevice', 'emulator-5580\tdevice')).error).toContain('ANDROID_SERIAL')
  })

  it('ANDROID_SERIAL names one, and nothing else is taken instead', () => {
    const two = listing('PHONE\tdevice', 'emulator-5580\tdevice')
    expect(pickDevice(two, 'emulator-5580')).toEqual({ serial: 'emulator-5580' })
    expect(pickDevice(two, 'emulator-5554').error).toContain('emulator-5554')
  })

  it('builds for the first ABI of the device that it can', () => {
    expect(targetOfAbis('arm64-v8a,armeabi-v7a\n')).toBe('arm64')
    expect(targetOfAbis('x86_64,arm64-v8a')).toBe('x86_64')
    expect(targetOfAbis('armeabi-v7a')).toBeUndefined()
  })
})

describe('startApp — whether the app started', () => {
  const said = 'Starting: Intent { cmp=com.engram.dashboard/.MainActivity }\n'
  const start = (status: number, stdout: string, stderr: string) => () =>
    startApp(() => ({ status, stdout, stderr }), 'emulator-5580', 'com.engram.dashboard/com.engram.dashboard.MainActivity')

  it('an error fails the run, whichever stream carries it and whatever the exit code', () => {
    const error = 'Error type 3\nError: Activity class {x} does not exist.\n'
    expect(start(0, said, error)).toThrow('does not exist')
    expect(start(0, said + error, '')).toThrow('does not exist')
    expect(start(1, said, error)).toThrow('does not exist')
    expect(start(1, said, '')).toThrow('did not start')
  })

  it('a start, and an app that already runs, are no failure', () => {
    expect(start(0, said, '')).not.toThrow()
    expect(start(0, said, 'Warning: Activity not started, intent has been delivered to currently running top-most instance.\n')).not.toThrow()
  })
})

describe('the script and what it shares values with', () => {
  const read = (...path: string[]) => readFileSync(join(ROOT, ...path), 'utf8')

  it('names its Gradle tasks as the project does and leaves out those that call the CLI', () => {
    const plugin = read('src-tauri', 'gen', 'android', 'buildSrc', 'src', 'main', 'java', 'com', 'engram', 'dashboard', 'kotlin', 'RustPlugin.kt')
    for (const { arch, abi, cli } of Object.values(TARGETS)) {
      for (const name of [arch, abi, cli]) expect(plugin).toContain(`"${name}"`)
    }
    expect(gradleArgs(TARGETS.x86_64, false)).toEqual([
      'assembleUniversalDebug',
      '-x', 'rustBuildUniversalDebug',
      '-x', 'rustBuildX86_64Debug',
      '-PabiList=x86_64',
      '-ParchList=x86_64',
      '-PtargetList=x86_64',
    ])
    expect(gradleArgs(TARGETS.arm64, true)).toContain('rustBuildArm64Release')
  })

  it('CI checks with the same NDK', () => {
    expect(read('.github', 'workflows', 'ci.yml')).toContain(`PIN_ANDROID_NDK_VERSION: '${NDK_VERSION}'`)
  })
})
