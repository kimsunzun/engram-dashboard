#!/usr/bin/env node
// ADR-0441 · ADR-0448: harness ids stay out of the code outside the places that exist for them — the harness-word gate.
//   Prints `file:line: text` for every non-comment occurrence of `claude` or `codex` (any letter case) that no entry of the
//   exception list covers, and every entry that covers nothing; exits 1 if there is any (0 = clean, 2 = usage, I/O or list error).
//
// Usage: node scripts/harness-word-gate.mjs [--all]
//   --all  prints every occurrence in scope with the reason of the entry that covers it (or [none]) — the raw run the list is built from.
//
// Scope (the tracked files under these roots): crates/engram-dashboard-agent/src · crates/engram-dashboard-daemon/src (not bin/ ·
//   experiment/) · crates/engram-dashboard-protocol/src · crates/engram-dashboard-asset-library/src · src-tauri/src · src/.
// Out of scope — test code: Rust items under a test-only cfg (`#[cfg(test)]`, or `any(…)` of `test` and the dev-only features
//   `test-support` · `test-harness` — see `testOnly`) and the files such a `mod` declaration loads, files whose file-level inner attribute
//   is `#![cfg(test)]`, TS/JS modules in a `tests/` · `testing/` · `fixtures/` folder that only test code imports, `*.test.ts(x)`,
//   fixture data (`fixtures/*.json(l)`, `*.fixture.*`), `*_golden.json`, the vitest setup file, and `src/lab/`.
// Comments: an occurrence inside a comment does not count (Rust/TS `//` · `/* */`, CSS `/* */`, TOML `#`); code, string and JSX text
//   count — Rust attributes included. YAML is lexed as all code: no scanned root holds a YAML file, so its block scalars are not modelled.
//
// The exception list (`scripts/harness-word-gate.txt`): one entry per line, `<target> · <reason> · <until>`; `#` starts a comment.
//   <target> = `<path>` (the whole file — only for a file that exists for the reason; a path ending in `/` = a folder that does),
//   `<path>:<from>-<to>` or `<path>:<line>` (lines, inclusive), or `<path>@<symbol>` (the item that declares <symbol>, from its
//   declaring line to the end of the item — see `symbolRange`). <reason> = a key of REASONS, <until> = its stage. An entry that covers
//   no occurrence fails the gate too, so the list cannot outlive the code it excuses.
//
// The rules live in `isOutOfScope` · `classify` · `rustTestSpans` · `testOnlyModules` · `scanText` · `parseExceptions` · `symbolRange` ·
//   `covers`; the test (`src/util/harnessWordGate.test.ts`) exercises them. Node standard library only — no dependencies.

import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, join, posix } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

import { lexJs, lexRust } from './check-hangul.mjs'

export const ROOTS = [
  'crates/engram-dashboard-agent/src/',
  'crates/engram-dashboard-daemon/src/',
  'crates/engram-dashboard-protocol/src/',
  'crates/engram-dashboard-asset-library/src/',
  'src-tauri/src/',
  'src/',
]
const ROOT_EXCLUDES = ['crates/engram-dashboard-daemon/src/bin/', 'crates/engram-dashboard-daemon/src/experiment/']

// ADR-0441: the reasons an entry may give → the stages that may end each (native-harness: terminal policy at S52.3b, the named
//   mechanisms and `chat.legacy` at S52.5).
export const REASONS = new Map([
  ['display-table', ['permanent']],
  ['legacy-command-id', ['permanent']],
  ['asset-format', ['permanent']],
  ['native-harness', ['S52.3b', 'S52.5']],
  ['launch-notice', ['S52.5']],
  ['usage-chain', ['S52.6']],
])

const COMMENT = 1
const STRING = 2

/** True when the repository-relative path (forward slashes) is outside the gate. */
export function isOutOfScope(rel) {
  if (!ROOTS.some((r) => rel.startsWith(r))) return true
  if (ROOT_EXCLUDES.some((r) => rel.startsWith(r))) return true
  if (rel.startsWith('src/lab/')) return true
  if (/\.test\.tsx?$/.test(rel)) return true
  if (/(^|\/)fixtures\/[^/]+\.jsonl?$/.test(rel)) return true
  if (/\.fixture\.[^/]+$/.test(rel)) return true
  if (/_golden\.json$/.test(rel)) return true
  return rel === 'src/i18n/vitest.setup.ts'
}

function lexCss(text) {
  const kind = new Uint8Array(text.length)
  let i = 0
  while (i < text.length) {
    if (text[i] === '/' && text[i + 1] === '*') {
      const e = text.indexOf('*/', i + 2)
      const end = e === -1 ? text.length : e + 2
      kind.fill(COMMENT, i, end)
      i = end
    } else if (text[i] === '"' || text[i] === "'") {
      const q = text[i]
      const start = i
      let j = i + 1
      while (j < text.length && text[j] !== q && text[j] !== '\n') j += text[j] === '\\' ? 2 : 1
      i = j + 1
      kind.fill(STRING, start, Math.min(i, text.length))
    } else i++
  }
  return kind
}

// TOML: `#` opens a comment outside strings — basic `"…"`, literal `'…'` and their multi-line forms `"""…"""` · `'''…'''`.
function lexToml(text) {
  const kind = new Uint8Array(text.length)
  let i = 0
  while (i < text.length) {
    const c = text[i]
    if (c === '#') {
      const e = text.indexOf('\n', i)
      const end = e === -1 ? text.length : e
      kind.fill(COMMENT, i, end)
      i = end
    } else if (c === '"' || c === "'") {
      const start = i
      const triple = text.startsWith(c.repeat(3), i)
      let j = i + (triple ? 3 : 1)
      for (;;) {
        if (j >= text.length || (!triple && text[j] === '\n')) break
        if (c === '"' && text[j] === '\\') j += 2
        else if (triple ? text.startsWith(c.repeat(3), j) : text[j] === c) {
          j += triple ? 3 : 1
          break
        } else j++
      }
      i = Math.min(j, text.length)
      kind.fill(STRING, start, i)
    } else i++
  }
  return kind
}

/** Per-UTF-16-unit classes of `text` by the file's language (1 = comment, 2 = string); `null` = a language without comments. */
export function classify(rel, text) {
  if (/\.rs$/.test(rel)) return lexRust(text)
  if (/\.(ts|tsx|js|mjs|jsx)$/.test(rel)) return lexJs(text, { jsx: /\.(tsx|jsx)$/.test(rel) })
  if (/\.css$/.test(rel)) return lexCss(text)
  if (/\.toml$/.test(rel)) return lexToml(text)
  return null
}

// ── Rust test-only items ──────────────────────────────────────────────────────────────────────────────

// Cargo features that exist only for tests (declared in the crates' Cargo.toml and turned on from dev-dependencies only).
const DEV_FEATURES = new Set(['test-support', 'test-harness'])

/** Parses a `cfg(...)` predicate into `{ name, value?, args? }` nodes; `null` = not a predicate this parser reads. */
function parseCfg(pred) {
  const tokens = pred.match(/"(?:[^"\\]|\\.)*"|[A-Za-z_][\w-]*|[(),=]|\S/g) ?? []
  let t = 0
  const node = () => {
    const name = tokens[t++]
    if (!name || !/^[A-Za-z_]/.test(name)) return null
    if (tokens[t] === '=') {
      t++
      const v = tokens[t++]
      return v?.startsWith('"') ? { name, value: v.slice(1, -1) } : null
    }
    if (tokens[t] !== '(') return { name }
    t++
    const args = []
    while (tokens[t] !== ')') {
      const a = node()
      if (!a) return null
      args.push(a)
      if (tokens[t] === ',') t++
      else if (tokens[t] !== ')') return null
    }
    t++
    return { name, args }
  }
  const root = node()
  return root && t === tokens.length ? root : null
}

/**
 * True when a `cfg(...)` predicate holds only under test: `test`, a dev-only feature, `all(…)` with such an arm, or `any(…)` whose
 * every arm is one (`any(test, windows)` also holds in a Windows build, so it is production code).
 */
function testOnly(pred) {
  const holdsOnlyInTest = (n) => {
    if (n.args) {
      if (n.name === 'all') return n.args.some(holdsOnlyInTest)
      if (n.name === 'any') return n.args.length > 0 && n.args.every(holdsOnlyInTest)
      return false
    }
    if (n.value !== undefined) return n.name === 'feature' && DEV_FEATURES.has(n.value)
    return n.name === 'test'
  }
  const root = parseCfg(pred)
  return root !== null && holdsOnlyInTest(root)
}

const ITEM_KEYWORD = /^(?:fn|impl|struct|enum|union|trait|mod|use|const|static|type|extern|unsafe|async|macro_rules|let)\b/

/**
 * The end (exclusive) of the Rust item, field, variant, match arm or statement that starts at `from` (just after its cfg attribute).
 * One depth counter over `{}` `()` `[]`: a closing bracket that drops below depth 0 (the enclosing list or block closes) ends it
 * before that bracket; a depth-0 `;` ends it; a depth-0 `,` ends a field, variant, arm or literal field (an item keyword — `fn`,
 * `impl`, … — makes the commas of a `where` clause part of the item); a brace block that closes at depth 0 ends it unless the code goes
 * on (`=> …` of a match arm, `.` or `?` of a method chain), taking a `,` or `;` right after it. Generic arguments (`HashMap<K, V>`)
 * are counted as brackets before the first depth-0 `=` (or throughout a `type` alias) so their commas do not end it.
 */
function itemEnd(text, from, code) {
  const nextCode = (k) => {
    while (k < text.length && (!code(k) || /\s/.test(text[k]))) k++
    return k
  }
  let head = nextCode(from)
  while (text[head] === '#' && text[nextCode(head + 1)] === '[') {
    // skip further outer attributes to find the item's first word
    let d = 0
    let k = nextCode(head + 1)
    for (; k < text.length; k++) {
      if (!code(k)) continue
      if (text[k] === '[') d++
      else if (text[k] === ']' && --d === 0) break
    }
    head = nextCode(k + 1)
  }
  const vis = /^pub\b\s*(?:\([^)]*\)\s*)?/.exec(text.slice(head, head + 40))
  const afterVis = head + (vis ? vis[0].length : 0)
  const word = text.slice(afterVis, afterVis + 12)
  const item = ITEM_KEYWORD.test(word)
  let typeContext = !/^let\b/.test(word)
  const keepTypeContext = /^type\b/.test(word)
  let depth = 0
  let angle = 0
  for (let k = from; k < text.length; k++) {
    if (!code(k)) continue
    const c = text[k]
    if (c === '{' || c === '(' || c === '[') depth++
    else if (c === '}' || c === ')' || c === ']') {
      depth--
      if (depth < 0) return k
      if (depth === 0 && c === '}') {
        const n = nextCode(k + 1)
        if (n >= text.length) return text.length
        if (text[n] === ',' || text[n] === ';') return n + 1
        if ((text[n] === '=' && text[n + 1] === '>') || text[n] === '.' || text[n] === '?') continue
        return k + 1
      }
    } else if (depth === 0 && c === ';') return k + 1
    else if (depth === 0 && c === ',' && angle === 0 && !item) return k + 1
    else if (depth === 0 && c === '=' && !keepTypeContext && text[k + 1] !== '=') {
      typeContext = false
      angle = 0
    } else if (depth === 0 && typeContext && c === '<') angle++
    else if (depth === 0 && typeContext && c === '>' && text[k - 1] !== '-' && angle > 0) angle--
  }
  return text.length
}

/** True when the file's inner attributes (before its first item) include a test-only `#![cfg(...)]`. */
function fileIsTestOnly(text, code) {
  let k = 0
  for (;;) {
    while (k < text.length && (!code(k) || /\s/.test(text[k]))) k++
    const m = /^#!\s*\[/.exec(text.slice(k, k + 8))
    if (!m) return false
    let d = 0
    let e = k + 2
    for (; e < text.length; e++) {
      if (!code(e)) continue
      if (text[e] === '[') d++
      else if (text[e] === ']' && --d === 0) break
    }
    const cfg = /^#!\s*\[\s*cfg\s*\(([\s\S]*)\)\s*\]$/.exec(text.slice(k, e + 1))
    if (cfg && testOnly(cfg[1])) return true
    k = e + 1
  }
}

/**
 * The character ranges of Rust `text` (classes `kind`) under a test-only cfg, and the module declarations among them that load a
 * file (`mod name;` → `{ name }`, with `#[path = "…"]` → `{ path }`). `whole` = the file's own inner attribute is `#![cfg(test)]`.
 */
export function rustTestSpans(text, kind) {
  const spans = []
  const modFiles = []
  const code = (i) => kind[i] !== COMMENT && kind[i] !== STRING
  if (fileIsTestOnly(text, code)) return { spans: [[0, text.length]], modFiles, whole: true }
  const attr = /#\s*\[\s*cfg\s*\(/g
  let m
  while ((m = attr.exec(text)) !== null) {
    if (!code(m.index)) continue
    let depth = 0
    let j = m.index + 1
    for (; j < text.length; j++) {
      if (!code(j)) continue
      const c = text[j]
      if (c === '[' || c === '(') depth++
      else if (c === ']' || c === ')') {
        depth--
        if (depth === 0) break
      }
    }
    const pred = /^#\s*\[\s*cfg\s*\(([\s\S]*)\)\s*\]$/.exec(text.slice(m.index, j + 1))
    if (!pred || !testOnly(pred[1])) continue
    const end = itemEnd(text, j + 1, code)
    let decl = ''
    for (let k = j + 1; k < end; k++) if (kind[k] !== COMMENT) decl += text[k]
    // A file-loading declaration is the whole span: further attributes, a visibility, `mod name;` — nothing before or after it.
    const mod = /^((?:#\s*\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;$/.exec(decl.trim())
    if (mod) {
      const path = /#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]/.exec(mod[1])
      modFiles.push(path ? { path: path[1] } : { name: mod[2] })
    }
    spans.push([m.index, end])
    attr.lastIndex = end
  }
  return { spans, modFiles, whole: false }
}

/** The files a `mod` declaration in Rust file `rel` may load. */
export function modPaths(rel, decl) {
  const dir = posix.dirname(rel)
  const base = posix.basename(rel, '.rs')
  if (decl.path) return [posix.normalize(posix.join(dir, decl.path))]
  const own = ['lib', 'main', 'mod'].includes(base) ? dir : posix.join(dir, base)
  return [posix.join(own, decl.name + '.rs'), posix.join(own, decl.name, 'mod.rs')]
}

// ── Scanning ──────────────────────────────────────────────────────────────────────────────────────────

/**
 * The counted occurrence lines of one file: `[{ line, text }]` (1-based, the raw line without `\r`), one per line. `skip` =
 * character ranges that do not count (test-only items).
 */
export function scanText(rel, text, skip = []) {
  const kind = classify(rel, text)
  const word = /claude|codex/gi
  const hits = []
  let lastLine = -1
  let m
  while ((m = word.exec(text)) !== null) {
    const at = m.index
    if (kind && kind[at] === COMMENT) continue
    if (skip.some(([a, b]) => at >= a && at < b)) continue
    const start = text.lastIndexOf('\n', at - 1) + 1
    const line = text.slice(0, start).split('\n').length
    if (line === lastLine) continue
    lastLine = line
    const e = text.indexOf('\n', at)
    const raw = text.slice(start, e === -1 ? text.length : e)
    hits.push({ line, text: raw.endsWith('\r') ? raw.slice(0, -1) : raw })
  }
  return hits
}

const JS_FILE = /\.(ts|tsx|js|jsx|mjs)$/
const TEST_FOLDER = /(^|\/)(tests|testing|fixtures)\//

/**
 * The in-scope TS/JS modules of `files` that are test support: a module in a `tests/` · `testing/` · `fixtures/` folder that at least one
 * file imports and that no production module imports (directly or through another such module). The folder name only nominates a
 * module; the imports decide — a production module placed in such a folder still counts. Imports = static `import … from` /
 * `export … from` / `import('…')` / `require('…')` of a relative or `@/` specifier.
 */
export function testOnlyModules(files, read) {
  const candidates = new Set(files.filter((f) => JS_FILE.test(f) && TEST_FOLDER.test(f) && !isOutOfScope(f)))
  if (candidates.size === 0) return candidates
  const resolve = (from, spec) => {
    let base
    if (spec.startsWith('.')) base = posix.normalize(posix.join(posix.dirname(from), spec))
    else if (spec.startsWith('@/')) base = 'src/' + spec.slice(2)
    else return null
    for (const ext of ['', '.ts', '.tsx', '.js', '.jsx', '.mjs', '/index.ts', '/index.tsx']) if (candidates.has(base + ext)) return base + ext
    return null
  }
  const importers = new Map([...candidates].map((c) => [c, []]))
  const importRe = /\b(?:from|import|require)\s*\(?\s*(['"])([^'"\n]+)\1/g
  for (const rel of files) {
    if (!JS_FILE.test(rel)) continue
    const text = read(rel)
    const kind = classify(rel, text)
    let m
    importRe.lastIndex = 0
    while ((m = importRe.exec(text)) !== null) {
      if (kind[m.index] !== 0) continue
      const target = resolve(rel, m[2])
      if (target) importers.get(target).push(rel)
    }
  }
  const testOnly = new Set([...candidates].filter((c) => importers.get(c).length > 0))
  for (let changed = true; changed; ) {
    changed = false
    for (const c of testOnly) {
      if (importers.get(c).some((f) => !isOutOfScope(f) && !testOnly.has(f))) {
        testOnly.delete(c)
        changed = true
      }
    }
  }
  return testOnly
}

/** Scans the in-scope files of `files` (repository-relative) with `read(rel)`. Returns `[{ file, line, text }]`. */
export function scanFiles(files, read) {
  const texts = new Map()
  const spans = new Map()
  const testFiles = testOnlyModules(files, read)
  for (const rel of files) {
    if (isOutOfScope(rel)) continue
    const text = read(rel)
    texts.set(rel, text)
    if (rel.endsWith('.rs')) {
      const r = rustTestSpans(text, lexRust(text))
      if (r.whole) testFiles.add(rel)
      spans.set(rel, r.spans)
      for (const d of r.modFiles) for (const p of modPaths(rel, d)) testFiles.add(p)
    }
  }
  const hits = []
  for (const [rel, text] of texts) {
    if (testFiles.has(rel)) continue
    for (const h of scanText(rel, text, spans.get(rel) ?? [])) hits.push({ file: rel, ...h })
  }
  return hits
}

// ── Exceptions ────────────────────────────────────────────────────────────────────────────────────────

/** Parses the exception list. Returns `{ entries: [{ target, path, from?, to?, symbol?, reason, until, lineNo }], errors }`. */
export function parseExceptions(text) {
  const entries = []
  const errors = []
  text.split('\n').forEach((raw, i) => {
    const line = raw.replace(/\r$/, '').replace(/(^|\s)#.*$/, '').trim()
    if (!line) return
    const at = i + 1
    const parts = line.split(' · ').map((s) => s.trim())
    if (parts.length !== 3 || parts.some((p) => !p)) {
      errors.push(`exception list line ${at}: expected '<target> · <reason> · <until>': ${line}`)
      return
    }
    const [target, reason, until] = parts
    if (!REASONS.has(reason)) {
      errors.push(`exception list line ${at}: unknown reason '${reason}' (allowed: ${[...REASONS.keys()].join(', ')})`)
      return
    }
    if (!REASONS.get(reason).includes(until)) {
      errors.push(`exception list line ${at}: reason '${reason}' ends at '${REASONS.get(reason).join("' or '")}', not '${until}'`)
      return
    }
    const range = /^(.+?):(\d+)(?:-(\d+))?$/.exec(target)
    const sym = /^(.+?)@((?:[a-z]+ )?[\w.$-]+)$/.exec(target)
    if (range) {
      const from = Number(range[2])
      const to = Number(range[3] ?? range[2])
      if (to < from) errors.push(`exception list line ${at}: empty range ${target}`)
      else entries.push({ target, path: range[1], from, to, reason, until, lineNo: at })
    } else if (sym) entries.push({ target, path: sym[1], symbol: sym[2], reason, until, lineNo: at })
    else entries.push({ target, path: target, reason, until, lineNo: at })
  })
  return { entries, errors }
}

const escapeRe = (s) => s.replace(/[.*+?^$()|[\]\\{}]/g, '\\$&')

/**
 * The 1-based line range of the first item in `text` that declares `symbol` (`<keyword> <name>` picks the declaration with that keyword,
 * e.g. `impl Foo`) — a Rust/TS declaration (`fn` · `const` · `static` ·
 * `struct` · `enum` · `type` · `trait` · `impl` · `mod` · `interface` · `function` · `let` · `class`), an object key `<symbol>:` at the
 * start of a line, or a command registration `id: '<symbol>'` (the whole `register({ … })` call). The range runs from the declaring
 * line to the end of the item: Rust — the brace block it opens, else its `;`; TS — the line where the brackets it opens close and
 * the code does not continue (an object key ends at its `,`). `null` = no line declares it.
 */
export function symbolRange(rel, text, symbol) {
  const kind = classify(rel, text) ?? new Uint8Array(text.length)
  const [kw, name] = symbol.includes(' ') ? symbol.split(' ') : [null, symbol]
  const s = escapeRe(name)
  const re = kw
    ? new RegExp('(?<![\\w$])' + kw + '\\s+' + s + '\\b', 'gm')
    : new RegExp(
        '(?<![\\w$])(?:fn|const|static|struct|enum|type|trait|impl|mod|interface|function|let|class)\\s+' + s + '\\b' + (rel.endsWith('.rs') ? '' : '|^[ \\t]*' + s + '\\s*:(?!:)') + '|\\bid:\\s*\'' + s + '\'',
        'gm',
      )
  let m
  let pos = -1
  while ((m = re.exec(text)) !== null) {
    const p = m.index + (m[0].length - m[0].trimStart().length)
    // A declaration is code: its first word and the name after it (text inside a string or a comment declares nothing).
    const nameAt = m[0].lastIndexOf(name) + m.index
    if (kind[p] !== 0 || (!/\bid:/.test(m[0]) && kind[nameAt] !== 0)) continue
    pos = p
    break
  }
  if (pos === -1) return null
  const keyForm = !kw && /^\s*[\w$.-]+\s*:/.test(m[0]) && !/\bid:/.test(m[0])
  if (/\bid:\s*'/.test(m[0])) {
    const call = text.lastIndexOf('register(', pos)
    if (call !== -1) pos = call
  }
  const from = text.slice(0, pos).split('\n').length
  const lineAt = (k) => text.slice(0, k + 1).split('\n').length
  const rust = rel.endsWith('.rs')
  const code = (k) => kind[k] !== COMMENT && kind[k] !== STRING
  // TS has no statement terminator here: a line that ends at depth 0 ends the item unless its last code character continues it.
  const continues = (k) => {
    let j = k - 1
    while (j >= 0 && text[j] !== '\n' && (kind[j] === COMMENT || /\s/.test(text[j]))) j--
    return j >= 0 && text[j] !== '\n' && /[=|&,({[+\-*/?:.]/.test(text[j])
  }
  let depth = 0
  for (let k = pos; k < text.length; k++) {
    if (!code(k)) continue
    const c = text[k]
    if (c === '{' || c === '(' || c === '[') depth++
    else if (c === '}' || c === ')' || c === ']') {
      depth--
      if (depth < 0) return [from, lineAt(k - 1)]
      if (rust && depth === 0 && c === '}') return [from, lineAt(k)]
    } else if (depth === 0 && c === ';') return [from, lineAt(k)]
    else if (depth === 0 && c === ',' && keyForm) return [from, lineAt(k)]
    else if (!rust && depth === 0 && c === '\n' && !continues(k)) return [from, lineAt(k - 1)]
  }
  return [from, text.split('\n').length]
}

/** True when `entry` covers occurrence line `line` of `file` (a symbol entry by its resolved `range`, `null` = covers nothing). */
export function covers(entry, file, line) {
  if (entry.path.endsWith('/') ? !file.startsWith(entry.path) : entry.path !== file) return false
  if (entry.from !== undefined) return line >= entry.from && line <= entry.to
  if (entry.symbol !== undefined) return entry.range !== null && line >= entry.range[0] && line <= entry.range[1]
  return true
}

/** Runs the gate over `files` with `read(rel)` and the list text. Returns `{ uncovered, covered, stale, errors }`. */
export function gate(files, read, listText) {
  const { entries, errors } = parseExceptions(listText)
  for (const e of entries) {
    if (e.symbol === undefined) continue
    let text
    try {
      text = read(e.path)
    } catch (err) {
      e.range = null
      errors.push(`exception list line ${e.lineNo}: cannot read ${e.path}: ${err.message}`)
      continue
    }
    e.range = symbolRange(e.path, text, e.symbol)
    if (e.range === null) errors.push(`exception list line ${e.lineNo}: no item declares '${e.symbol}' in ${e.path}`)
  }
  const hits = scanFiles(files, read)
  const used = new Set()
  const uncovered = []
  const covered = []
  for (const h of hits) {
    const e = entries.find((en) => covers(en, h.file, h.line))
    if (e) {
      used.add(e)
      covered.push({ ...h, entry: e })
    } else uncovered.push(h)
  }
  const stale = entries.filter((e) => !used.has(e) && e.range !== null)
  return { uncovered, covered, stale, errors }
}

// ── CLI ───────────────────────────────────────────────────────────────────────────────────────────────

/** The command line: `argv` = the arguments, `root` = the repository. Returns the exit code (0 · 1 · 2, see the head comment). */
export function main(argv, root = join(dirname(fileURLToPath(import.meta.url)), '..')) {
  const all = argv.includes('--all')
  const unknown = argv.filter((a) => a !== '--all')
  if (unknown.length) {
    console.error(`harness-word-gate: unknown argument ${unknown.join(' ')} (usage: node scripts/harness-word-gate.mjs [--all])`)
    return 2
  }
  const ls = spawnSync('git', ['ls-files', '-z', '--', ...ROOTS], { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 })
  if (ls.status !== 0) {
    console.error(`harness-word-gate: git ls-files failed: ${ls.stderr || ls.error?.message || ls.status}`)
    return 2
  }
  const files = ls.stdout.split('\0').filter((p) => p !== '' && existsSync(join(root, p)))
  const listPath = join(root, 'scripts', 'harness-word-gate.txt')
  if (!existsSync(listPath)) {
    console.error('harness-word-gate: scripts/harness-word-gate.txt is missing')
    return 2
  }
  const read = (rel) => readFileSync(join(root, rel), 'utf8')
  let result
  try {
    result = gate(files, read, readFileSync(listPath, 'utf8'))
  } catch (err) {
    console.error(`harness-word-gate: ${err.message}`)
    return 2
  }
  const { uncovered, covered, stale, errors } = result
  if (all) for (const h of covered) console.log(`${h.file}:${h.line}: [${h.entry.reason}] ${h.text.trim()}`)
  for (const h of uncovered) console.log(`${h.file}:${h.line}: ${all ? '[none] ' : ''}${h.text.trim()}`)
  for (const e of stale) console.log(`scripts/harness-word-gate.txt:${e.lineNo}: entry covers no occurrence: ${e.target}`)
  for (const e of errors) console.error(e)
  if (errors.length) return 2
  const bad = uncovered.length + stale.length
  console.log(bad ? `FAIL — ${uncovered.length} uncovered occurrence line(s), ${stale.length} stale entr(ies)` : `PASS — ${covered.length} occurrence line(s), all covered`)
  return bad ? 1 : 0
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) process.exitCode = main(process.argv.slice(2))
