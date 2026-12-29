// ADR-0441 · ADR-0448: regression net for the harness-word gate (`scripts/harness-word-gate.mjs`) — which occurrences of a harness id
//   count (code and strings, not comments; not test code) and how the exception list covers them. The gate's functions are pure over a
//   file list and a reader, so each case is an in-memory file; the command line (`main`) runs over a planted temp repository.
// Placement exception = the same as `checkHangul.test.ts` (the target is in `scripts/`, and vitest only collects `src/**`).
import { afterAll, describe, expect, it, vi } from 'vitest'

// Node standard modules, declared at this file's scope only (the same way as `checkHangul.test.ts`).
declare function require(id: string): {
  join(...parts: string[]): string
  dirname(path: string): string
  createRequire(filename: string): (id: string) => unknown
  mkdtempSync(prefix: string): string
  mkdirSync(path: string, opts: { recursive: boolean }): void
  writeFileSync(path: string, data: string): void
  rmSync(path: string, opts: { recursive: boolean; force: boolean }): void
  tmpdir(): string
  spawnSync(cmd: string, args: string[], opts: { cwd: string }): { status: number | null }
}
declare const process: { cwd(): string }

const { join, dirname } = require('node:path')
const { createRequire } = require('node:module')
const { mkdtempSync, mkdirSync, writeFileSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { spawnSync } = require('node:child_process')

type Hit = { file: string; line: number; text: string }
type Entry = { target: string; reason: string }
// The plain Node loader, not `import` (vite would transform the script — see `devConfigOverlay.test.ts`).
const nodeRequire = createRequire(join(process.cwd(), 'package.json'))
const gateModule = nodeRequire(join(process.cwd(), 'scripts', 'harness-word-gate.mjs')) as {
  isOutOfScope: (rel: string) => boolean
  main: (argv: string[], root?: string) => number
  scanFiles: (files: string[], read: (rel: string) => string) => Hit[]
  parseExceptions: (text: string) => { entries: Entry[]; errors: string[] }
  symbolRange: (rel: string, text: string, symbol: string) => [number, number] | null
  gate: (
    files: string[],
    read: (rel: string) => string,
    list: string,
  ) => { uncovered: Hit[]; covered: (Hit & { entry: Entry })[]; stale: Entry[]; errors: string[] }
}
const { isOutOfScope, main, scanFiles, parseExceptions, symbolRange, gate } = gateModule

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

  it('test files, fixtures, the lab and paths outside the roots are out of scope', () => {
    for (const rel of [
      'src/a.test.ts',
      'src/b.test.tsx',
      'src/lab/terminal/x.tsx',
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
    for (const rel of [
      'src/a.ts',
      'src-tauri/src/a.rs',
      'crates/engram-dashboard-daemon/src/a.rs',
      // fixture data is `fixtures/*.json(l)`: a recording elsewhere, or code in a test-named folder, is not out of scope by its path
      'src/a.jsonl',
      'src/x/testing/golden.ts',
      'src/x/tests/a.ts',
      'crates/engram-dashboard-agent/src/x/fixtures/a.rs',
    ]) {
      expect(isOutOfScope(rel), rel).toBe(false)
    }
  })
})

describe('harness-word gate — the exception list', () => {
  it('only the reasons the TRD allows, each with its own stage, and no line number', () => {
    const { entries, errors } = parseExceptions(
      [
        '# a comment',
        'src/a.ts · display-table · permanent',
        'src/b.ts@x · usage-chain · T-263',
        'src/b.ts:3-4 · usage-chain · T-263',
        'src/b.ts:3 · usage-chain · T-263',
        'src/c.ts · convenience · permanent',
        'src/d.ts · native-harness · S52.6',
        'src/e.ts display-table permanent',
      ].join('\n'),
    )
    expect(entries.map((e) => e.target)).toEqual(['src/a.ts', 'src/b.ts@x'])
    expect(errors).toHaveLength(5)
    expect(errors.filter((e) => e.includes('a line number is refused'))).toHaveLength(2)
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
    const list = ['src/a.ts@a · usage-chain · T-263', 'src/b.ts · display-table · permanent'].join('\n')
    const { uncovered, covered, stale, errors } = gate(Object.keys(files), (rel) => files[rel], list)
    expect(errors).toEqual([])
    expect(covered.map((h) => h.line)).toEqual([1])
    expect(uncovered.map((h) => `${h.file}:${h.line}`)).toEqual(['src/a.ts:2'])
    expect(stale.map((e) => e.target)).toEqual(['src/b.ts'])
  })

  it('a symbol entry that names no item is an error', () => {
    const files: Record<string, string> = { 'src/a.ts': "const a = 'claude'" }
    const { errors } = gate(Object.keys(files), (rel) => files[rel], 'src/a.ts@missing · usage-chain · T-263')
    expect(errors).toHaveLength(1)
  })
})

describe('harness-word gate — test-only Rust code is excluded only as whole items', () => {
  it('a test-only struct field, tuple field or enum variant counts — the gate cannot be sure it is only test code', () => {
    const rs = [
      'struct S {',
      '    #[cfg(test)]',
      '    codex_probe: HashMap<String, u8>,',
      '    name: &\'static str,',
      '}',
      'struct T(#[cfg(test)] fn(), crate::codex::Model);',
      'enum E {',
      '    #[cfg(test)]',
      '    ClaudeProbe,',
      '    Real,',
      '}',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:3', 'src-tauri/src/a.rs:6', 'src-tauri/src/a.rs:9'])
  })

  it('a test-only match arm or literal field counts, and so does the code after it', () => {
    const rs = [
      'fn pick(e: E, n: u8) -> S {',
      '    match e {',
      '        #[cfg(test)]',
      '        E::Probe(_) => { "claude-probe" }',
      '        E::Real => {}',
      '    }',
      '    S {',
      '        #[cfg(test)]',
      '        a: n < 3,',
      '        b: "codex",',
      '        #[cfg(test)]',
      '        c: 1 << 2,',
      '        d: "claude",',
      '    }',
      '}',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:4', 'src-tauri/src/a.rs:10', 'src-tauri/src/a.rs:13'])
  })

  it('whole test-only items are excluded — a module block, fn, impl, const and use', () => {
    const rs = [
      '#[cfg(test)]',
      'mod tests {',
      '    const A: &str = "claude";',
      '}',
      '#[cfg(test)]',
      '#[allow(dead_code)]',
      'pub(crate) fn probe() -> &\'static str { "codex" }',
      '#[cfg(test)]',
      'impl S { fn x() -> &\'static str { "claude" } }',
      '#[cfg(test)]',
      'const B: S = S { a: "codex" };',
      '#[cfg(test)]',
      'use crate::codex::Probe;',
      'const C: &str = "claude";',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:14'])
  })

  it('a test-only fn keeps its generic and where-clause commas — the whole fn is test code', () => {
    const rs = [
      '#[cfg(test)]',
      'fn helper<T>(x: T) -> Result<(), String>',
      'where',
      '    T: Clone,',
      '{',
      '    let _ = "claude";',
      '    Ok(())',
      '}',
      'const A: &str = "codex";',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:9'])
  })

  it('any(test, X) is test-only only when every other arm is a dev-only feature', () => {
    const rs = [
      '#[cfg(any(test, windows))]',
      'const A: &str = "claude";',
      '#[cfg(any(test, target_os = "windows"))]',
      'const B: &str = "claude";',
      '#[cfg(any(test, feature = "ws"))]',
      'const C: &str = "claude";',
      '#[cfg(any(test, feature = "test-harness"))]',
      'const D: &str = "codex";',
      '#[cfg(all(test, windows))]',
      'const E: &str = "codex";',
      '#[cfg(feature = "test-support")]',
      'const F: &str = "codex";',
    ].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:2', 'src-tauri/src/a.rs:4', 'src-tauri/src/a.rs:6'])
  })

  it('#![cfg(test)] marks the file only as its own inner attribute, not inside an inline module', () => {
    const files = {
      'src-tauri/src/inline.rs': 'mod inner {\n    #![cfg(test)]\n}\nconst A: &str = "codex";',
      'src-tauri/src/whole.rs': '//! Test helpers.\n#![allow(dead_code)]\n#![cfg(test)]\nconst B: &str = "claude";',
    }
    expect(scan(files)).toEqual(['src-tauri/src/inline.rs:4'])
  })
})

describe('harness-word gate — comments by language', () => {
  it('TOML: `#` outside strings is a comment, inside a basic, literal or multi-line string it is text; YAML is all code', () => {
    const toml = ['# claude', 'a = "x # codex"', "b = 'y # claude'", 'c = """', '# codex', '"""', 'd = 1 # claude'].join('\n')
    const yaml = ['# claude', 'message: |', '  # codex'].join('\n')
    expect(scan({ 'src/a.toml': toml, 'src/b.yaml': yaml })).toEqual([
      'src/a.toml:2',
      'src/a.toml:3',
      'src/a.toml:5',
      'src/b.yaml:1',
      'src/b.yaml:3',
    ])
  })

  it('TSX: JSX text is text — a `//` or `/*` in it opens no comment; comments in braces and between attributes stay comments', () => {
    const tsx = [
      'const a = <a>https://claude.ai</a>',
      'const b = <code>prompts/*.md</code>',
      "const c = 'codex'",
      'const d = (',
      '  <Tree<Node>',
      '    // a comment between attributes naming claude',
      '    data={x}',
      '  >',
      '    {/* codex */}',
      '    Claude',
      '  </Tree>',
      ')',
      'const e = n < 2 ? 1 : 0 // codex',
    ].join('\n')
    expect(scan({ 'src/a.tsx': tsx })).toEqual(['src/a.tsx:1', 'src/a.tsx:3', 'src/a.tsx:10'])
  })

  it('a TS module in a test-named folder is out of scope only when test code alone imports it', () => {
    const files: Record<string, string> = {
      'src/x/a.test.ts': "import { h } from './testing/helper'\nimport { al } from '@/x/testing/alias'",
      'src/x/testing/helper.ts': "import { c } from './chain'\nexport const h = 'claude'",
      'src/x/testing/chain.ts': "export const c = 'claude'",
      'src/x/testing/alias.ts': "export const al = 'claude'",
      'src/x/main.ts': "import { p } from './testing/prod'",
      'src/x/testing/prod.ts': "export const p = 'codex'",
      'src/x/testing/orphan.ts': "export const o = 'codex'",
    }
    expect(scan(files)).toEqual(['src/x/testing/prod.ts:1', 'src/x/testing/orphan.ts:1'])
  })
})

describe('harness-word gate — a test-support module counts unless only test code can load it', () => {
  const testing = (names: string[]) =>
    Object.fromEntries(names.map((n) => [`src/x/testing/${n}.ts`, `export const ${n} = 'claude'`])) as Record<string, string>
  const fromTest = (names: string[]) => ({
    'src/x/a.test.ts': names.map((n) => `import { ${n} } from './testing/${n}'`).join('\n'),
  })

  it('a production mention the resolver cannot prove makes the module count — a comment in the import, a template, .js, ?query, import()', () => {
    const names = ['commented', 'templated', 'jsExt', 'query', 'dynamic', 'onlyTest']
    const files: Record<string, string> = {
      ...testing(names),
      ...fromTest(names),
      'src/x/main.ts': [
        "import { commented } from /* why */ './testing/commented'",
        'const t = `./testing/templated`',
        "import { jsExt } from './testing/jsExt.js'",
        "import q from './testing/query?raw'",
        "const d = import('./testing/dynamic')",
      ].join('\n'),
    }
    expect(scan(files)).toEqual(names.slice(0, 5).map((n) => `src/x/testing/${n}.ts:1`))
  })

  it('a computed import() anywhere in production code leaves no module certain', () => {
    const files: Record<string, string> = {
      ...testing(['helper']),
      ...fromTest(['helper']),
      'src/x/main.ts': 'export const load = (n: string) => import(`./other/${n}`)',
    }
    expect(scan(files)).toEqual(['src/x/testing/helper.ts:1'])
  })
})

describe('harness-word gate — entries and their resolution', () => {
  it('the most specific covering entry owns a line — a symbol over a file over a folder', () => {
    const files: Record<string, string> = {
      'src/n/a.rs': 'const A: &str = "claude";\nconst B: &str = "codex";',
      'src/n/b.rs': 'const C: &str = "claude";',
      'src/n/c.rs': 'const D: &str = "codex";',
    }
    const list = [
      'src/n/ · native-harness · S52.5',
      'src/n/a.rs · native-harness · S52.5',
      'src/n/a.rs@B · native-harness · S52.5',
      'src/n/b.rs · display-table · permanent',
    ].join('\n')
    const { covered, stale, errors } = gate(Object.keys(files), (rel) => files[rel], list)
    expect(errors).toEqual([])
    expect(stale).toEqual([])
    expect(covered.map((h) => `${h.file}:${h.line} ${h.entry.target}`)).toEqual([
      'src/n/a.rs:1 src/n/a.rs',
      'src/n/a.rs:2 src/n/a.rs@B',
      'src/n/b.rs:1 src/n/b.rs',
      'src/n/c.rs:1 src/n/',
    ])
  })

  it('a TS item whose line ends in => or < goes on to the next line', () => {
    const ts = ['const f = (a: number) =>', "  'claude'", 'const t = a <', '  b', 'const g = 1'].join('\n')
    expect(symbolRange('x.ts', ts, 'f')).toEqual([1, 2])
    expect(symbolRange('x.ts', ts, 't')).toEqual([3, 4])
  })

  it('asset-format is a permanent reason; native-harness ends only at S52.5', () => {
    const { entries, errors } = parseExceptions(
      [
        'src/a.rs · asset-format · permanent',
        'src/b.rs · native-harness · S52.3b',
        'src/c.rs · native-harness · S52.5',
        'src/d.rs · asset-format · S52.5',
      ].join('\n'),
    )
    expect(entries.map((e) => e.target)).toEqual(['src/a.rs', 'src/c.rs'])
    expect(errors).toHaveLength(2)
  })

  it('a symbol resolves only on a declaration in code — not on declaration text inside a string or a comment', () => {
    const ts = ['const note = "const usage = codex"', '// const usage = 0', 'const other = 1', 'const usage = 2'].join('\n')
    expect(symbolRange('x.ts', ts, 'usage')).toEqual([4, 4])
    const rs = ['const NOTE: &str = "fn probe() {}";', 'fn probe() {', '}'].join('\n')
    expect(symbolRange('x.rs', rs, 'probe')).toEqual([2, 3])
  })

  it('a folder entry covers the files under it and no sibling sharing its prefix', () => {
    const files: Record<string, string> = {
      'src/x/a.ts': "const a = 'claude'",
      'src/x/y/b.ts': "const b = 'codex'",
      'src/xy/c.ts': "const c = 'codex'",
    }
    const { uncovered, covered } = gate(Object.keys(files), (rel) => files[rel], 'src/x/ · display-table · permanent')
    expect(covered.map((h) => h.file)).toEqual(['src/x/a.ts', 'src/x/y/b.ts'])
    expect(uncovered.map((h) => h.file)).toEqual(['src/xy/c.ts'])
  })

  it('a symbol entry whose file cannot be read reports the read error', () => {
    const files: Record<string, string> = { 'src/a.ts': "const a = 'claude'" }
    const read = (rel: string) => {
      if (rel in files) return files[rel]
      throw new Error(`EACCES: ${rel}`)
    }
    const { errors } = gate(Object.keys(files), read, 'src/gone.ts@thing · usage-chain · T-263\nsrc/a.ts@a · usage-chain · T-263')
    expect(errors).toEqual(['exception list line 1: cannot read src/gone.ts: EACCES: src/gone.ts'])
  })
})

describe('harness-word gate — a key entry and a block entry name lines without counting them', () => {
  const ui = [
    'const ui = {',
    '  launch: {',
    "    before: 'x',",
    "    codexOmitted: 'Codex a',",
    '    codexLong:',
    "      'a codex text',",
    "    after: 'x',",
    '  },',
    '  other: {',
    "    codexOmitted: 'y',",
    '  },',
    '}',
  ]
  const uiList = ['launch>codexOmitted', 'launch>codexLong', 'other>codexOmitted'].map((k) => `src/ui.ts@${k} · launch-notice · S52.5`).join('\n')
  const cases = [
    'switch (code) {',
    "  case 'plain':",
    '    return 0',
    '  // harness-word-gate-begin codex-cases',
    "  case 'codex-a':",
    '    return 1',
    '  // harness-word-gate-end codex-cases',
    '  default:',
    '    return 2',
    '}',
  ]
  const caseList = 'src/cases.ts@block codex-cases · launch-notice · S52.5'
  /** The gate over one file; `at` · `line` = a line put in before the line `at` (1-based). */
  const run = (rel: string, lines: string[], list: string, at = 0, line = '') => {
    const text = (at ? [...lines.slice(0, at - 1), line, ...lines.slice(at - 1)] : lines).join('\n')
    return gate([rel], () => text, list)
  }
  const CLEAN = { uncovered: [], stale: [], errors: [] }

  it('a key entry covers that key of that item to its comma, a text on the next line included', () => {
    expect(symbolRange('src/ui.ts', ui.join('\n'), 'launch>codexOmitted')).toEqual([4, 4])
    expect(symbolRange('src/ui.ts', ui.join('\n'), 'launch>codexLong')).toEqual([5, 6])
    expect(symbolRange('src/ui.ts', ui.join('\n'), 'other>codexOmitted')).toEqual([10, 10])
  })

  it('a key entry finds its key in a registration, a function and a Rust item, whichever declaration of the name holds it', () => {
    const ts = [
      'interface Store {',
      '  setSlot: (id: string) => void',
      '}',
      'const store = {',
      '  setSlot: (id) => {',
      "    invoke('set_slot', {",
      '      showClaude: id,',
      '    })',
      '  },',
      '}',
      'register({',
      "  id: 'agent.create',",
      '  run: async () => make(HARNESS.claude),',
      '})',
    ].join('\n')
    expect(symbolRange('x.ts', ts, 'setSlot>showClaude')).toEqual([7, 7])
    expect(symbolRange('x.ts', ts, 'agent.create>run')).toEqual([13, 13])
    const rs = ['enum Content {', '    Usage {', '        show_claude: bool,', '        show_codex: bool,', '    },', '}'].join('\n')
    expect(symbolRange('x.rs', rs, 'enum Content>show_codex')).toEqual([4, 4])
  })

  it('a key that is missing, held twice, or only text of a string or comment names nothing', () => {
    const twice = ['const t = {', '  a: {', "    codex: '1',", '  },', '  b: {', "    codex: '2',", '  },', '}'].join('\n')
    expect(symbolRange('x.ts', twice, 't>missing')).toBeNull()
    expect(symbolRange('x.ts', twice, 't>codex')).toBeNull()
    expect(symbolRange('x.ts', twice, 'b>codex')).toEqual([6, 6])
    expect(symbolRange('x.ts', ['const t = {', '  /*', '  codex: 1,', '  */', '}'].join('\n'), 't>codex')).toBeNull()
  })

  it('a word on the line before or after a key is caught, and a line added above it changes nothing', () => {
    expect(run('src/ui.ts', ui, uiList)).toMatchObject(CLEAN)
    expect(run('src/ui.ts', ui, uiList, 1, '// a new line')).toMatchObject(CLEAN)
    expect(run('src/ui.ts', ui, uiList, 3, "    added: 'x',")).toMatchObject(CLEAN)
    for (const at of [4, 5, 7]) {
      expect(run('src/ui.ts', ui, uiList, at, "    planted: 'claude',").uncovered.map((h) => h.line), String(at)).toEqual([at])
    }
  })

  it('a word on the line before or after a block is caught, and a line added above it changes nothing', () => {
    expect(run('src/cases.ts', cases, caseList)).toMatchObject(CLEAN)
    expect(run('src/cases.ts', cases, caseList, 1, '// a new line')).toMatchObject(CLEAN)
    for (const at of [4, 8]) {
      expect(run('src/cases.ts', cases, caseList, at, "  log('claude')").uncovered.map((h) => h.line), String(at)).toEqual([at])
    }
  })

  it('a block is read from Rust and CSS comments too, with CRLF line ends', () => {
    const rs = ['match c {', '    // harness-word-gate-begin usage', '    "claude" => 1,', '    // harness-word-gate-end usage', '}'].join('\r\n')
    expect(symbolRange('x.rs', rs, 'block usage')).toEqual([3, 3])
    const css = ['/* harness-word-gate-begin colors */', ':root { --codex: red; }', '/* harness-word-gate-end colors */'].join('\r\n')
    expect(symbolRange('x.css', css, 'block colors')).toEqual([2, 2])
  })

  it('a block without its end, its begin or its own name, or marked twice, names nothing', () => {
    const begin = '// harness-word-gate-begin b'
    const end = '// harness-word-gate-end b'
    const word = "const a = 'codex'"
    expect(symbolRange('x.ts', [begin, word, end].join('\n'), 'block b')).toEqual([2, 2])
    for (const lines of [
      [begin, word],
      [word, end],
      [end, word, begin],
      [begin, word, '// harness-word-gate-end c'],
      [begin, word, end, begin, word, end],
      ['const s = `', begin, word, end, '`'],
      ['// the marker harness-word-gate-begin b opens a block', word, end],
    ]) {
      expect(symbolRange('x.ts', lines.join('\n'), 'block b'), lines.join(' | ')).toBeNull()
    }
  })

  it('a key or block entry whose lines hold no harness word fails as stale, one that names nothing as an error', () => {
    const list = ['src/ui.ts@launch>before · launch-notice · S52.5', 'src/ui.ts@launch>gone · launch-notice · S52.5'].join('\n')
    const keys = run('src/ui.ts', ui, `${uiList}\n${list}`)
    expect(keys.stale.map((e) => e.target)).toEqual(['src/ui.ts@launch>before'])
    expect(keys.errors).toHaveLength(1)
    const empty = ['// harness-word-gate-begin none', 'const a = 1', '// harness-word-gate-end none']
    expect(run('src/a.ts', empty, 'src/a.ts@block none · launch-notice · S52.5').stale).toHaveLength(1)
  })

  it('a block entry whose markers are missing, reversed or doubled says which two marker lines it needs', () => {
    const [begin, word, end] = cases.slice(3, 7).filter((l) => !l.includes('return'))
    for (const lines of [[word], [begin, word], [word, end], [end, word, begin], [begin, word, end, begin, word, end]]) {
      const { errors } = run('src/cases.ts', lines, caseList)
      expect(errors, lines.join(' | ')).toEqual([
        "exception list line 1: block 'codex-cases' needs exactly one comment line 'harness-word-gate-begin codex-cases' and one later 'harness-word-gate-end codex-cases' in src/cases.ts",
      ])
    }
  })

  it('a block marker that no list entry of its file names is an error at its line', () => {
    const marked = ['const a = 1', '// harness-word-gate-begin left', 'const b = 2', '// harness-word-gate-end left']
    for (const list of ['', 'src/other.ts@block left · launch-notice · S52.5']) {
      const files: Record<string, string> = { 'src/a.ts': marked.join('\n'), 'src/other.ts': cases.join('\n').replace(/codex-cases/g, 'left') }
      const { errors } = gate(list ? Object.keys(files) : ['src/a.ts'], (rel) => files[rel], list)
      expect(errors).toEqual([2, 4].map((n) => `src/a.ts:${n}: no entry of the exception list names the block 'left' — add 'src/a.ts@block left' or remove the marker`))
    }
    expect(run('src/a.test.ts', marked, '').errors).toEqual([])
  })
})

describe('harness-word gate — the command line', () => {
  const roots: string[] = []
  afterAll(() => {
    for (const r of roots) rmSync(r, { recursive: true, force: true })
  })
  /** A git repository with `files` added to its index (the gate lists tracked files). */
  function repo(files: Record<string, string>): string {
    const root = mkdtempSync(join(tmpdir(), 'harness-word-gate-'))
    roots.push(root)
    for (const [rel, text] of Object.entries(files)) {
      mkdirSync(dirname(join(root, rel)), { recursive: true })
      writeFileSync(join(root, rel), text)
    }
    expect(spawnSync('git', ['init', '-q'], { cwd: root }).status).toBe(0)
    expect(spawnSync('git', ['add', '-A'], { cwd: root }).status).toBe(0)
    return root
  }
  function run(argv: string[], root: string): number {
    const log = vi.spyOn(console, 'log').mockImplementation(() => {})
    const err = vi.spyOn(console, 'error').mockImplementation(() => {})
    try {
      return main(argv, root)
    } finally {
      log.mockRestore()
      err.mockRestore()
    }
  }

  it('exits 0 when every occurrence is covered, 1 on an uncovered one, 2 on a bad argument, a missing list or a bad list line', () => {
    // One repository for every case: the gate reads the list from disk, and each git spawn costs tens of ms (more in the full run).
    const root = repo({ 'src/a.ts': "const a = 'claude'" })
    const list = (text: string) => {
      mkdirSync(join(root, 'scripts'), { recursive: true })
      writeFileSync(join(root, 'scripts', 'harness-word-gate.txt'), text)
    }
    expect(run([], root)).toBe(2)
    list('src/a.ts@a · usage-chain · T-263')
    expect(run([], root)).toBe(0)
    list('')
    expect(run([], root)).toBe(1)
    expect(run(['--bogus'], root)).toBe(2)
    list('src/a.ts · convenience · permanent')
    expect(run([], root)).toBe(2)
    // A hang guard: nothing here measures time, and the git processes it starts can alone pass the default 5 s on a slow machine (T-308).
  }, 60_000)
})

describe('harness-word gate — review round 3: unsure counts', () => {

  it('a test-only cfg inside a macro invocation body excludes nothing', () => {
    const rs = ['publish! {', '    #[cfg(test)]', '    fn live() -> &\'static str { "claude" }', '}'].join('\n')
    expect(scan({ 'src-tauri/src/lib.rs': rs })).toEqual(['src-tauri/src/lib.rs:3'])
  })

  it('a testing/ module named through string escapes or from an .mts module counts; import /* c */ (id) leaves no module certain', () => {
    const testing = (names: string[]) =>
      Object.fromEntries(names.map((n) => [`src/x/testing/${n}.ts`, `export const ${n} = 'claude'`])) as Record<string, string>
    const fromTest = (names: string[]) => ({
      'src/x/a.test.ts': names.map((n) => `import { ${n} } from './testing/${n}'`).join('\n'),
    })
    const names = ['unicode', 'hexed', 'braced', 'fromMts', 'onlyTest']
    const files: Record<string, string> = {
      ...testing(names),
      ...fromTest(names),
      // The backslashes stay in the planted text (doubled here), so the gate's own escape decoder is what reads them.
      'src/x/main.ts': [
        "const u = './testing/\\u0075nicode'",
        "const h = './testing/\\x68exed'",
        "const b = './testing/\\u{62}raced'",
      ].join('\n'),
      'src/x/side.mts': "import { fromMts } from './testing/fromMts'",
    }
    expect(scan(files)).toEqual(names.slice(0, 4).map((n) => `src/x/testing/${n}.ts:1`))
    const opaque: Record<string, string> = {
      ...testing(['helper']),
      ...fromTest(['helper']),
      'src/x/main.ts': 'export const load = (id: string) => import /* c */ (id)',
    }
    expect(scan(opaque)).toEqual(['src/x/testing/helper.ts:1'])
  })

  it('a Rust raw C string is a string — a /* inside it opens no comment', () => {
    const rs = ['const A: &CStr = cr#"a "b /* c"#;', 'const B: &str = "codex";'].join('\n')
    expect(scan({ 'src-tauri/src/a.rs': rs })).toEqual(['src-tauri/src/a.rs:2'])
  })

  it('CSS: unquoted url(...) content is raw text — a /* inside it opens no comment', () => {
    const css = ['.a { background: url(data:image/svg+xml;utf8,<svg>/*</svg>); }', '.tint-codex { color: red; }'].join('\n')
    expect(scan({ 'src/a.css': css })).toEqual(['src/a.css:2'])
  })
})

describe('harness-word gate — last round', () => {
  it('an undecodable escape (a code point past U+10FFFF in String.raw) never throws and leaves no module certain', () => {
    const files: Record<string, string> = {
      'src/x/testing/helper.ts': "export const helper = 'claude'",
      'src/x/a.test.ts': "import { helper } from './testing/helper'",
      'src/x/main.ts': 'export const p = String.raw`./other/\\u{110000}`',
    }
    expect(scan(files)).toEqual(['src/x/testing/helper.ts:1'])
  })

  it('CSS: an escaped ) inside an unquoted url(...) does not end it', () => {
    const css = ['.a { background: url(a\\).png/*x); }', '.tint-codex { color: red; }'].join('\n')
    expect(scan({ 'src/a.css': css })).toEqual(['src/a.css:2'])
  })
})

describe('harness-word gate — test-module entries name the files that exist only as test modules', () => {
  const files: Record<string, string> = {
    'src-tauri/src/client.rs': '#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod quiet;',
    'src-tauri/src/client/tests.rs': 'const A: &str = "claude";',
    'src-tauri/src/client/quiet.rs': 'const B: u8 = 1;',
    'src-tauri/src/helpers.rs': '#![cfg(test)]\nconst C: &str = "codex";',
  }
  const run = (list: string) => gate(Object.keys(files), (rel) => files[rel], list)

  it('a test-module entry covers its file, with or without an occurrence in it; a #![cfg(test)] file needs none', () => {
    const { uncovered, covered, stale, errors } = run(
      ['src-tauri/src/client/tests.rs · test-module · permanent', 'src-tauri/src/client/quiet.rs · test-module · permanent'].join('\n'),
    )
    expect(errors).toEqual([])
    expect(uncovered).toEqual([])
    expect(stale).toEqual([])
    expect(covered.map((h) => `${h.file}:${h.line}`)).toEqual(['src-tauri/src/client/tests.rs:1'])
  })

  it('a test-module entry no test-only mod declaration names, or naming no .rs file, is an error', () => {
    const extra: Record<string, string> = { ...files, 'src-tauri/src/client/live.rs': 'const D: u8 = 1;', 'src-tauri/src/x.ts': '' }
    const { errors } = gate(
      Object.keys(extra),
      (rel) => extra[rel],
      [
        'src-tauri/src/client/live.rs · test-module · permanent',
        'src-tauri/src/x.ts · test-module · permanent',
        'src-tauri/src/client/tests.rs@A · test-module · permanent',
      ].join('\n'),
    )
    expect(errors).toHaveLength(3)
    expect(errors.some((e) => e.includes('line 1') && e.includes('no test-only `mod live;`'))).toBe(true)
  })

  it('an unlisted file only a test-only mod declaration loads counts', () => {
    const { uncovered } = run('')
    expect(uncovered.map((h) => `${h.file}:${h.line}`)).toEqual(['src-tauri/src/client/tests.rs:1'])
  })
})

describe('harness-word gate — a test-module entry is tied to its own declaration', () => {
  const check = (files: Record<string, string>, list: string) => gate(Object.keys(files), (rel) => files[rel], list).errors

  it('valid: the parent module file, mod.rs, or the crate root holds a test-only mod of that name', () => {
    const files = {
      'src-tauri/src/lib.rs': '#[cfg(test)]\nmod helpers;',
      'src-tauri/src/helpers.rs': '',
      'src-tauri/src/a/mod.rs': '#[cfg(test)]\npub(crate) mod tests;',
      'src-tauri/src/a/tests/mod.rs': '',
      'src-tauri/src/b.rs': '#[cfg(test)]\n/// docs\nmod tests;',
      'src-tauri/src/b/tests.rs': '',
    }
    const list = ['src-tauri/src/helpers.rs', 'src-tauri/src/a/tests/mod.rs', 'src-tauri/src/b/tests.rs']
      .map((p) => `${p} · test-module · permanent`)
      .join('\n')
    expect(check(files, list)).toEqual([])
  })

  it('the real declaration losing #[cfg(test)] makes the entry an error, even with another test-only mod tests elsewhere', () => {
    const files = {
      'src-tauri/src/conn.rs': 'mod tests;',
      'src-tauri/src/conn/tests.rs': 'const A: &str = "claude";',
      'src-tauri/src/other.rs': '#[cfg(test)]\nmod tests;',
    }
    expect(check(files, 'src-tauri/src/conn/tests.rs · test-module · permanent')).toHaveLength(1)
  })

  it('a macro token that looks like a declaration, or a declaration with #[path], does not validate', () => {
    const files = {
      'src-tauri/src/lib.rs': '#![cfg(test)]\nconst S: &str = stringify!(mod live;);',
      'src-tauri/src/live.rs': '',
      'src-tauri/src/c.rs': '#[cfg(test)]\n#[path = "c/tests.rs"]\nmod tests;',
      'src-tauri/src/c/tests.rs': '',
    }
    const list = ['src-tauri/src/live.rs · test-module · permanent', 'src-tauri/src/c/tests.rs · test-module · permanent'].join('\n')
    expect(check(files, list)).toHaveLength(2)
  })
})
