// Regression net for the harness-word gate (`scripts/harness-word-gate.mjs`, TRD S52.3 §3.6 · ADR-0441 · ADR-0448): which occurrences of
//   a harness id count (code and strings, not comments; not test code) and how the exception list covers them. The gate's functions are
//   pure over a file list and a reader, so each case is an in-memory file.
// Placement exception = the same as `checkHangul.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { describe, expect, it } from 'vitest'

// Node standard modules, declared at this file's scope only (the same way as `checkHangul.test.ts`).
declare function require(id: string): {
  join(...parts: string[]): string
  createRequire(filename: string): (id: string) => unknown
}
declare const process: { cwd(): string }

const { join } = require('node:path')
const { createRequire } = require('node:module')

type Hit = { file: string; line: number; text: string }
type Entry = { target: string; reason: string }
// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const gateModule = nodeRequire(join(process.cwd(), 'scripts', 'harness-word-gate.mjs')) as {
  isOutOfScope: (rel: string) => boolean
  scanFiles: (files: string[], read: (rel: string) => string) => Hit[]
  parseExceptions: (text: string) => { entries: Entry[]; errors: string[] }
  symbolRange: (rel: string, text: string, symbol: string) => [number, number] | null
  gate: (
    files: string[],
    read: (rel: string) => string,
    list: string,
  ) => { uncovered: Hit[]; covered: Hit[]; stale: Entry[]; errors: string[] }
}
const { isOutOfScope, scanFiles, parseExceptions, symbolRange, gate } = gateModule

/** Scans in-memory files; returns `file:line` of each counted occurrence. */
function scan(files: Record<string, string>): string[] {
  return scanFiles(Object.keys(files), (rel) => files[rel]).map((h) => `${h.file}:${h.line}`)
}

describe('harness-word gate — what counts', () => {
  it('Rust: code, strings and attributes count; line, doc and block comments do not', () => {
    const rs = [
      '// claude in a line comment',
      '/// Codex in a doc comment',
      '/* claude',
      '   still a block comment, codex */',
      'const A: &str = "claude";',
      '#[serde(rename = "codex")]',
      'let x = 1; // a trailing comment naming claude',
      'fn codex_thing() {}',
    ].join('\n')
    expect(scan({ 'crates/engram-dashboard-agent/src/a.rs': rs })).toEqual([
      'crates/engram-dashboard-agent/src/a.rs:5',
      'crates/engram-dashboard-agent/src/a.rs:6',
      'crates/engram-dashboard-agent/src/a.rs:8',
    ])
  })

  it('TS and CSS: code and strings count, comments do not', () => {
    const ts = ["// claude", "const id = 'codex'", '/** Claude */', "{/* codex */}", 'const Claude = 1'].join('\n')
    const css = ['/* claude */', '.tint-codex { color: red; }'].join('\n')
    expect(scan({ 'src/a.ts': ts, 'src/b.css': css })).toEqual(['src/a.ts:2', 'src/a.ts:5', 'src/b.css:2'])
  })

  it('a Rust item under a test-only cfg does not count, the code around it does', () => {
    const rs = [
      'const A: &str = "claude";',
      '#[cfg(test)]',
      'mod tests {',
      '    const B: &str = "codex";',
      '}',
      '#[cfg(any(test, feature = "test-support"))]',
      'fn helper() -> &\'static str { "claude" }',
      '#[cfg(not(test))]',
      'const C: &str = "codex";',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:1', 'src-tauri/src/a.rs:9'])
  })

  it('a file a test-only `mod` declaration loads, and a `#![cfg(test)]` file, are test code as a whole', () => {
    const files = {
      'src-tauri/src/client.rs': '#[cfg(test)]\nmod tests;\nfn a() {}',
      'src-tauri/src/client/tests.rs': 'const A: &str = "claude";',
      'src-tauri/src/helpers.rs': '#![cfg(test)]\nconst B: &str = "codex";',
      'src-tauri/src/other.rs': 'const C: &str = "codex";',
    }
    expect(scan(files)).toEqual(['src-tauri/src/other.rs:1'])
  })

  it('test files, fixtures, the lab and paths outside the roots are out of scope', () => {
    for (const rel of [
      'src/a.test.ts',
      'src/b.test.tsx',
      'src/lab/terminal/x.tsx',
      'src/x/testing/golden.ts',
      'crates/engram-dashboard-agent/src/x/fixtures/a.jsonl',
      'src/i18n/a.fixture.ts',
      'src-tauri/src/x_golden.json',
      'crates/engram-dashboard-daemon/src/bin/x.rs',
      'crates/engram-dashboard-daemon/src/experiment/x.rs',
      'crates/engram-dashboard-cli/src/main.rs',
      'scripts/x.mjs',
    ]) {
      expect(isOutOfScope(rel), rel).toBe(true)
    }
    for (const rel of ['src/a.ts', 'src-tauri/src/a.rs', 'crates/engram-dashboard-daemon/src/a.rs']) {
      expect(isOutOfScope(rel), rel).toBe(false)
    }
  })
})

describe('harness-word gate — the exception list', () => {
  it('only the reasons the TRD allows, each with its own stage', () => {
    const { entries, errors } = parseExceptions(
      [
        '# a comment',
        'src/a.ts · display-table · permanent',
        'src/b.ts:3-4 · usage-chain · S52.6',
        'src/c.ts · convenience · permanent',
        'src/d.ts · native-harness · S52.6',
        'src/e.ts display-table permanent',
      ].join('\n'),
    )
    expect(entries.map((e) => e.target)).toEqual(['src/a.ts', 'src/b.ts:3-4'])
    expect(errors).toHaveLength(3)
  })

  it('a symbol entry covers its item — a Rust fn to its closing brace, a TS key to its comma, a registration to its call', () => {
    const rs = ['fn other() {}', 'pub fn usage_slot(a: Option<bool>) -> Result<String, String> {', '    let x = 1;', '}', 'fn after() {}'].join('\n')
    expect(symbolRange('x.rs', rs, 'usage_slot')).toEqual([2, 4])
    const ts = ['const t = {', "  vendorClaude: 'Claude',", "  other: 'x',", '}'].join('\n')
    expect(symbolRange('x.ts', ts, 'vendorClaude')).toEqual([2, 2])
    const reg = ['register({', "  id: 'agentlist.createCodex',", '  run: () => go(),', '})', 'next()'].join('\n')
    expect(symbolRange('x.ts', reg, 'agentlist.createCodex')).toEqual([1, 4])
    expect(symbolRange('x.rs', 'impl Foo {}\nenum Foo { A }', 'enum Foo')).toEqual([2, 2])
  })

  it('an uncovered occurrence fails, and so does an entry that covers nothing', () => {
    const files: Record<string, string> = {
      'src/a.ts': "const a = 'claude'\nconst b = 'codex'",
      'src/b.ts': 'const c = 1',
    }
    const list = ['src/a.ts:1 · usage-chain · S52.6', 'src/b.ts · display-table · permanent'].join('\n')
    const { uncovered, covered, stale, errors } = gate(Object.keys(files), (rel) => files[rel], list)
    expect(errors).toEqual([])
    expect(covered.map((h) => h.line)).toEqual([1])
    expect(uncovered.map((h) => `${h.file}:${h.line}`)).toEqual(['src/a.ts:2'])
    expect(stale.map((e) => e.target)).toEqual(['src/b.ts'])
  })

  it('a symbol entry that names no item is an error', () => {
    const files: Record<string, string> = { 'src/a.ts': "const a = 'claude'" }
    const { errors } = gate(Object.keys(files), (rel) => files[rel], 'src/a.ts@missing · usage-chain · S52.6')
    expect(errors).toHaveLength(1)
  })
})
