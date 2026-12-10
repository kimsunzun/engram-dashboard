// ADR-0419 · ADR-0160: no registered screen command reaches `library.emptyTrash`. Emptying the trash is the person's alone, and an
//   agent reaches every registered command (`__engramCmd`, and the bus bridge for the ones with `help`); the screen sends it only
//   from the confirmed gesture of the trash view. The shell side of the same rule is `no_shell_command_reaches_library_empty_trash`
//   (`src-tauri/tests/layout_commands.rs`).
// What it cannot see: a name built at run time (`'library.' + verb`). Accepted limit (ADR-0419 — the gate guards against
//   mistakes, not an attacker): a process with cdp eval can call `window.__ENGRAM_AGENT__.busCommand('library.emptyTrash')`.

import { describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ label: 'main', close: vi.fn(async () => undefined) }),
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: new Proxy({}, { get: () => vi.fn(async () => undefined) }),
  getAgentClient: vi.fn(),
}))

import './contributions' // side-effect: register all commands
import { list } from './registry'

// Only this file uses Node standard modules here — a file-scope ambient declaration (the `src/util/launcherWiring.test.ts` way).
declare function require(id: string): {
  readFileSync(path: string, enc: string): string
  readdirSync(path: string): string[]
  statSync(path: string): { isDirectory(): boolean }
  join(...parts: string[]): string
  relative(from: string, to: string): string
}
declare const process: { cwd(): string }

const { readFileSync, readdirSync, statSync } = require('node:fs')
const { join, relative } = require('node:path')

const NAME = 'library.emptyTrash'

/** Lines that run — comment lines dropped, so a warning that names the command is not a sender. */
function executableLines(source: string): string[] {
  return source.split(/\r?\n/).filter((line) => !/^\s*(\/\/|\/\*|\*)/.test(line))
}

/** Every script module under `dir`, tests left out. */
function sourceFiles(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) sourceFiles(path, out)
    else if (/\.(ts|tsx|js|mjs)$/.test(name) && !/\.test\.(ts|tsx|js|mjs)$/.test(name)) out.push(path)
  }
  return out
}

describe('library.emptyTrash stays off the registered commands', () => {
  it('no registered command carries its name', () => {
    const ids = list().map((c) => c.id)
    expect(ids.length).toBeGreaterThan(0)
    expect(ids).not.toContain(NAME)
  })

  it('no command module spells its name', () => {
    const dir = join(process.cwd(), 'src', 'commands')
    const modules = readdirSync(dir).filter((f) => f.endsWith('.ts') && !f.endsWith('.test.ts'))
    expect(modules).toContain('contributions.ts')
    const spelling = modules.filter((f) => executableLines(readFileSync(join(dir, f), 'utf8')).join('\n').includes(NAME))
    expect(spelling).toEqual([])
  })

  // A sender spells the name it sends (`busCommand` is typed by name), so the one place allowed is its type in `BusCommands`.
  it('outside tests, only the BusCommands typing spells its name', () => {
    const root = process.cwd()
    const files = sourceFiles(join(root, 'src'))
    expect(files.length).toBeGreaterThan(0)
    const spelled = files.flatMap((path) =>
      executableLines(readFileSync(path, 'utf8'))
        .filter((line) => line.includes(NAME))
        .map((line) => `${relative(root, path).split('\\').join('/')}: ${line.trim()}`),
    )
    expect(spelled).toEqual(["src/api/agentClient.ts: 'library.emptyTrash': { args: LibraryEmptyTrashArgs; ok: LibraryEmptyTrashOk }"])
  })
})
