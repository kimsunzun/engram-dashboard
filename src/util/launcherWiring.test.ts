// ADR-0137: call-site wiring gate — checks by source text that **every documented path** that builds debug calls `scripts/build-client-shell.mjs` and has not gone back to a raw `cargo build -p engram-dashboard`.
// ★Why this axis is separate (do not delete)★: the build-artifact comparison (inside that script) runs **only when someone calls the script** — if the call itself disappears no signal is left. It regressed that way once (473e82f: the launcher's `npm run tauri dev` became a raw `cargo build`, dropping the overlay injection entirely while all gates stayed green); this assertion is the only form that catches such a commit.
// Same decision method as the other isolation gates here — source text comparison (core `use tauri` · messaging · net · ADR-0130); "unit tests cannot see wiring" is not true.
// ★Comment lines are not counted★: the files below write "do not go back to a raw cargo build" in comments, so a bare string search would flag that warning itself; only executed lines are looked at.
// The placement rationale (an exception to the colocation convention) is written once in the `devConfigOverlay.test.ts` header — not duplicated here.
import { describe, expect, it } from 'vitest'

// Only this file uses Node standard modules — a file-scope ambient declaration (the `src/store/chatStyleStore.test.ts` way).
declare function require(id: string): {
  readFileSync(path: string, enc: string): string
  readdirSync(path: string): string[]
  join(...parts: string[]): string
}
declare const process: { cwd(): string }

const { readFileSync, readdirSync } = require('node:fs')
const { join } = require('node:path')

const ROOT = process.cwd()

const BUILD_SCRIPT = 'build-client-shell.mjs'
// Catches only the form that builds the client shell directly — sibling crates such as `-p engram-dashboard-daemon`·`-agent` are legitimate, so it matches only when no character follows the name.
// The runner (`build-output/cargo.mjs`, ADR-0543) only passes the command on, so a client-shell build through it is as bare.
const BARE_CLIENT_BUILD = /cargo(?:\.mjs"?)?\s+build\b[^\n]*-p\s+engram-dashboard(?![-\w])/

function read(relPath: string): string {
  return readFileSync(join(ROOT, relPath), 'utf8')
}

// The executed lines of a `.bat` = lines that are not REM/:: comments.
function batExecutableLines(text: string): string {
  return text
    .split(/\r?\n/)
    .filter((line) => !/^\s*(@?rem\b|::)/i.test(line))
    .join('\n')
}

// The executed lines of Markdown = lines inside code fences with the trailing `#` comment removed; prose paragraphs hold warnings, so they are not targets.
function fencedExecutableLines(markdown: string): string {
  const lines = markdown.split(/\r?\n/)
  const out: string[] = []
  let inFence = false
  for (const line of lines) {
    if (/^\s*```/.test(line)) {
      inFence = !inFence
      continue
    }
    if (inFence) out.push(line.replace(/#.*$/, ''))
  }
  return out.join('\n')
}

const LAUNCHERS = ['scripts/run-debug.bat', 'scripts/rebuild-run-debug.bat']

describe('debug launchers build the client shell through the overlay-injecting script', () => {
  for (const relPath of LAUNCHERS) {
    it(`${relPath} calls ${BUILD_SCRIPT}`, () => {
      expect(batExecutableLines(read(relPath))).toContain(BUILD_SCRIPT)
    })

    it(`${relPath} has no bare client-shell cargo build`, () => {
      expect(batExecutableLines(read(relPath))).not.toMatch(BARE_CLIENT_BUILD)
    })
  }
})

describe('the pattern for a bare client-shell build', () => {
  it('finds it with and without the runner, and leaves the sibling packages alone', () => {
    for (const bare of [
      'cargo build -p engram-dashboard',
      'cargo build --locked -p engram-dashboard --features x',
      'node scripts\\build-output\\cargo.mjs build -p engram-dashboard',
      'node "scripts/build-output/cargo.mjs" build -p engram-dashboard',
    ]) {
      expect(bare).toMatch(BARE_CLIENT_BUILD)
    }
    expect('node scripts\\build-output\\cargo.mjs build -p engram-dashboard-daemon').not.toMatch(BARE_CLIENT_BUILD)
  })
})

// ADR-0439: the plugin modules are build outputs — a daemon built on a clean checkout without them starts with no claude or codex harness.
describe('a launcher that builds the daemon builds the plugin modules first', () => {
  const DAEMON_BUILD = /cargo(?:\.mjs"?)?\s+build\b[^\n]*-p\s+engram-dashboard-daemon(?![-\w])/
  // The step with its own errorlevel check right after it, whose branch leaves the script.
  const PLUGIN_STEP = /^\s*node scripts\\build-plugins\.mjs(?: --locked)?\s*\n\s*if errorlevel 1 \([^)]*exit \/b 1\s*\)/m

  const launchers = readdirSync(join(ROOT, 'scripts'))
    .filter((name) => name.endsWith('.bat'))
    .map((name) => ({ name, lines: batExecutableLines(read(`scripts/${name}`)) }))
    .filter(({ lines }) => DAEMON_BUILD.test(lines))

  it('finds the launchers', () => {
    expect(launchers.map(({ name }) => name).sort()).toEqual(['rebuild-run-debug.bat', 'rebuild-run-release.bat'])
  })

  for (const { name, lines } of launchers) {
    it(`${name} stops when the plugin build fails, before the daemon build`, () => {
      expect(lines).toMatch(PLUGIN_STEP)
      expect(lines.search(PLUGIN_STEP)).toBeLessThan(lines.search(DAEMON_BUILD))
    })
  }
})

// ADR-0543: output that no runner recorded is removed a day after it was compiled, and the next build compiles it again.
describe('scripts that build into target/debug go through the recording runner', () => {
  const RUNNER = /build-output(?:[\\/]|', ')cargo\.mjs/

  it('rebuild-run-debug.bat has no cargo build beside it', () => {
    const lines = batExecutableLines(read('scripts/rebuild-run-debug.bat'))
    expect(lines).toMatch(RUNNER)
    expect(lines).not.toMatch(/^\s*cargo\s+(build|test|check)\b/m)
  })

  for (const relPath of ['scripts/build-client-shell.mjs', 'scripts/qa-mutate-test.mjs', 'scripts/run-detached.ps1']) {
    it(`${relPath} calls it`, () => {
      expect(read(relPath)).toMatch(RUNNER)
      expect(read(relPath)).not.toMatch(/(run|spawnSync)\('cargo', \['(build|test|check)'/)
    })
  }
})

describe('the /qa GUI gate procedure builds the client shell the same way', () => {
  const GATE = '.claude/skill-bindings/qa.md'

  it(`${GATE} step 0 calls ${BUILD_SCRIPT}`, () => {
    expect(fencedExecutableLines(read(GATE))).toContain(BUILD_SCRIPT)
  })

  it(`${GATE} runs no bare client-shell cargo build`, () => {
    // The prose-side warning ("do not build with a raw cargo build") is outside the fence so it does not come in here.
    expect(fencedExecutableLines(read(GATE))).not.toMatch(BARE_CLIENT_BUILD)
  })
})
