#!/usr/bin/env node
// ADR-0441 · ADR-0448: harness ids stay out of the code outside the places that exist for them — the harness-word gate.
//   Prints `file:line: text` for every non-comment occurrence of `claude` or `codex` (any letter case) that no entry of the
//   exception list covers, and every entry that covers nothing; exits 1 if there is any (0 = clean, 2 = usage, I/O or list error, or a block marker no entry names).
//
// Usage: node scripts/harness-word-gate.mjs [--all]
//   --all  prints every occurrence in scope with the reason of the entry that covers it (or [none]) — the raw run the list is built from.
//
// Scope (the tracked files under these roots): crates/engram-dashboard-agent/src · crates/engram-dashboard-daemon/src (not bin/ ·
//   experiment/) · crates/engram-dashboard-protocol/src · crates/engram-dashboard-asset-library/src · src-tauri/src · src/.
// Out of scope — test code: whole Rust items under a test-only cfg (`#[cfg(test)]`, or `any(…)` of `test` and the dev-only features
//   `test-support` · `test-harness` — see `testOnly` · `wholeItemEnd`), files whose file-level inner attribute is `#![cfg(test)]`,
//   TS/JS modules in a `tests/` · `testing/` · `fixtures/` folder that only test code can load (see `testOnlyModules`), `*.test.ts(x)`,
//   fixture data (`fixtures/*.json(l)`, `*.fixture.*`), `*_golden.json`, the vitest setup file, and `src/lab/`. A Rust file that exists
//   only as a test module is not inferred from `mod` declarations: the exception list names it (reason test-module), and the gate
//   checks its parent module file holds a test-only `mod <name>;` without a path attribute (plain Rust path rules — see `gate`). Where the gate cannot be sure a line is test code it counts it — a field, variant, match arm or literal field
//   under a test-only cfg counts: a counted test line only needs an entry, a hidden production line is a hole.
// Comments: an occurrence inside a comment does not count (Rust/TS `//` · `/* */`, CSS `/* */`, TOML `#`); code, string and JSX text
//   count — Rust attributes included. YAML is lexed as all code: no scanned root holds a YAML file, so its block scalars are not modelled.
//
// The exception list (`scripts/harness-word-gate.txt`): one entry per line, `<target> · <reason> · <until>`; `#` starts a comment.
//   <target> = `<path>` (the whole file — only for a file that exists for the reason; a path ending in `/` = a folder that does),
//   `<path>@<symbol>` (the item that declares <symbol>, from its declaring line to the end of the item), `<path>@<symbol>><key>` (the
//   one `<key>:` inside that item, e.g. a text of the UI table), or `<path>@block <name>` (the lines between the comment lines
//   `harness-word-gate-begin <name>` and `harness-word-gate-end <name>` of the file — for lines no symbol names) — see
//   `symbolRange`. A line number is refused: it slides onto other code when a line is added above it. Where entries overlap, the most
//   specific owns the line (a symbol, key or block, then a file, then the longest folder). <reason> = a key of REASONS, <until> = its
//   stage. An entry that covers no occurrence fails the gate too, so the list cannot outlive the code it excuses — except a
//   test-module entry, which the declaration check above keeps honest instead. A block marker that no entry names is an error.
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

// ADR-0441: the reasons an entry may give → the stages that may end each (native-harness: the named mechanisms and
//   `chat.legacy` at S52.5 — the native settings views, the last S52.3b entries, left in chunk 7c, ADR-0459).
export const REASONS = new Map([
  ['display-table', ['permanent']],
  ['legacy-command-id', ['permanent']],
  ['asset-format', ['permanent']],
  ['test-module', ['permanent']],
  // The built-in harness ids no third-party plugin may claim, even when the built-in plugin folder is missing (ADR-0436 ·
  //   ADR-0441) — the daemon's fixed reserved list.
  ['reserved-id', ['permanent']],
  ['native-harness', ['S52.5']],
  ['launch-notice', ['S52.5']],
  // ADR-0516: the usage rewrite is deferred to tracking T-263.
  ['usage-chain', ['T-263']],
])

const JS_FILE = /\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$/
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

// CSS: `/* */` comments, quoted strings, and unquoted `url(…)` contents — raw text up to the closing paren, backslash escapes
//   honoured (a `/*` there is no comment).
function lexCss(text) {
  const kind = new Uint8Array(text.length)
  let i = 0
  while (i < text.length) {
    const url = /^url\(\s*(?=[^\s'"])/i.exec(text.slice(i, i + 64))
    if (url && !/[\w-]/.test(text[i - 1] ?? '')) {
      const start = i + url[0].length
      let end = start
      while (end < text.length && text[end] !== ')') end += text[end] === '\\' ? 2 : 1 // `\)` is part of the url
      end = Math.min(end, text.length)
      kind.fill(STRING, start, end)
      i = end
    } else if (text[i] === '/' && text[i + 1] === '*') {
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
  if (JS_FILE.test(rel)) return lexJs(text, { jsx: /\.(tsx|jsx)$/.test(rel) })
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

// A whole Rust item (or `let` statement) after a cfg attribute, further attributes and a visibility: its keyword and, where the
//   keyword names something, the name. A field type such as `fn()` or `extern "C" fn()` is no item (no name after `fn`).
const WHOLE_ITEM =
  /^(?:(?:const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*(?:fn\s+[A-Za-z_]|impl\b|(?:struct|enum|union|trait|mod|type)\s+[A-Za-z_]|use\s|const\s+[A-Za-z_]|static\s|let\s|macro_rules!|extern\s+crate\s)/

/**
 * The end (exclusive) of the whole Rust item that starts at `from` (just after its test-only cfg attribute), or -1 when what follows is
 * not certainly a whole item — a field, variant, match arm, literal field or expression, or an item that does not end. Not certain =
 * the code counts: a missed test line only needs an exception entry, a hidden production line is a hole in the gate.
 * An item ends at a depth-0 `;` or where a brace block closes at depth 0 (taking a `;` right after it, and going on over `.` · `?` of
 * a method chain); a closing bracket that drops below depth 0 means the attribute sat inside a list, so it is no item.
 */
function wholeItemEnd(text, from, code) {
  const nextCode = (k) => {
    while (k < text.length && (!code(k) || /\s/.test(text[k]))) k++
    return k
  }
  let head = nextCode(from)
  while (text[head] === '#' && text[nextCode(head + 1)] === '[') {
    // further outer attributes before the item's first word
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
  const at = head + (vis ? vis[0].length : 0)
  if (!WHOLE_ITEM.test(text.slice(at, at + 80))) return -1
  let depth = 0
  for (let k = from; k < text.length; k++) {
    if (!code(k)) continue
    const c = text[k]
    if (c === '{' || c === '(' || c === '[') depth++
    else if (c === '}' || c === ')' || c === ']') {
      depth--
      if (depth < 0) return -1
      if (depth === 0 && c === '}') {
        const n = nextCode(k + 1)
        if (text[n] === ';') return n + 1
        if (text[n] === '.' || text[n] === '?') continue
        return k + 1
      }
    } else if (depth === 0 && c === ';') return k + 1
  }
  return -1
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
 * The character ranges of Rust `text` (classes `kind`) that are whole items under a test-only cfg (see `wholeItemEnd`; an attribute
 * inside a macro body excludes nothing), and `testMods` = the names of the `mod name;` declarations inside those ranges (all of them in
 * a test-only file). `whole` = the file's own inner attribute is `#![cfg(test)]`. Which file a declaration loads is not inferred
 * (path resolution has too many forms) — test-module files are named in the exception list (reason test-module).
 */
export function rustTestSpans(text, kind) {
  const spans = []
  const code = (i) => kind[i] !== COMMENT && kind[i] !== STRING
  // Comments blanked to spaces (positions kept), so `mod live /* x */ ;` reads as a declaration.
  let bare = ''
  for (let k = 0; k < text.length; k++) bare += kind[k] === COMMENT ? ' ' : text[k]
  if (fileIsTestOnly(text, code)) return { spans: [[0, text.length]], testMods: declaredMods(text, bare, code, null), whole: true }
  // The closing bracket that matches the opening one at `k`, over code; -1 = none.
  const closeOf = (k) => {
    const open = text[k]
    const close = { '{': '}', '(': ')', '[': ']' }[open]
    for (let d = 0; k < text.length; k++) {
      if (!code(k)) continue
      if (text[k] === open) d++
      else if (text[k] === close && --d === 0) return k
    }
    return -1
  }
  // Macro invocation and macro_rules! bodies: what an attribute there applies to is the macro's business, so it excludes nothing.
  const macros = []
  const macro = /(?<![\w$])[A-Za-z_]\w*\s*!\s*(?:[A-Za-z_]\w*\s*)?[({[]/g
  let m
  while ((m = macro.exec(bare)) !== null) {
    if (!code(m.index)) continue
    if (!/^macro_rules\s*!/.test(m[0]) && /!\s*[A-Za-z_]/.test(m[0])) continue // `a! b {` is no invocation
    const open = m.index + m[0].length - 1
    const close = closeOf(open)
    macros.push([open, close === -1 ? text.length : close])
  }
  const inMacro = (k) => macros.some(([a, b]) => k > a && k < b)
  const attr = /#\s*\[\s*cfg\s*\(/g
  while ((m = attr.exec(text)) !== null) {
    if (!code(m.index) || inMacro(m.index)) continue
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
    const end = wholeItemEnd(text, j + 1, code)
    if (end === -1) continue
    spans.push([m.index, end])
    attr.lastIndex = end
  }
  return { spans, testMods: declaredMods(text, bare, code, spans), whole: false }
}

/**
 * The names of the test-only file-level `mod name;` declarations of Rust `text` (`bare` = comment-blanked): at bracket depth 0 (not in
 * an inline module, a fn or a macro body), carrying no attribute with a `path =` (`#[path]` · `cfg_attr(…, path = …)` are not
 * modelled), and inside one of `spans` (`null` = the whole file is test-only). A plain read, enough to tie a test-module entry to
 * its declaration (a human reviews the list).
 */
function declaredMods(text, bare, code, spans) {
  const names = new Set()
  const found = []
  const decl = /(?<![\w#])mod\s+([A-Za-z_]\w*)\s*;/g
  let m
  while ((m = decl.exec(bare)) !== null) {
    if (code(m.index) && (!spans || spans.some(([s, e]) => m.index >= s && m.index < e))) found.push(m)
  }
  if (found.length === 0) return names
  const depthAt = new Map()
  let depth = 0
  let next = 0
  for (let k = 0; k < text.length && next < found.length; k++) {
    if (k === found[next].index) depthAt.set(found[next++].index, depth)
    if (!code(k)) continue
    if ('{(['.includes(text[k])) depth++
    else if ('})]'.includes(text[k])) depth--
  }
  const prevCode = (k) => {
    while (k >= 0 && (!code(k) || /\s/.test(text[k]))) k--
    return k
  }
  const openOf = (k) => {
    for (let d = 0; k >= 0; k--) {
      if (!code(k)) continue
      if (text[k] === ']') d++
      else if (text[k] === '[' && --d === 0) return k
    }
    return -1
  }
  for (const d of found) {
    if (depthAt.get(d.index) !== 0) continue
    let k = prevCode(d.index - 1)
    const vis = /pub\s*(?:\([^)]*\))?$/.exec(bare.slice(Math.max(0, k - 40), k + 1))
    if (vis) k = prevCode(k - vis[0].length)
    let path = false
    while (text[k] === ']') {
      const o = openOf(k)
      const h = o < 1 ? -1 : prevCode(o - 1)
      if (text[h] !== '#') break // `#!` (an inner attribute) or no attribute: the declaration's own attributes end here
      if (/\bpath\s*=/.test(bare.slice(o, k + 1))) path = true
      k = prevCode(h - 1)
    }
    if (!path) names.add(d[1])
  }
  return names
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

const TEST_FOLDER = /(^|\/)(tests|testing|fixtures)\//

/**
 * The in-scope TS/JS modules of `files` that are certainly test support: a module in a `tests/` · `testing/` · `fixtures/` folder that
 * test code imports (a relative or `@/` specifier the resolver below proves) and that no production module may load. The folder name
 * only nominates a module; anything the resolver cannot prove counts against it, so the module counts as production:
 * - a production module whose string or template text names the module's file stem as a path word (`'./testing/helper.js'`,
 *   `'…/helper?raw'`, `\`./testing/helper\``, a specifier after a comment) — whether or not it resolves;
 * - any production module with a computed `import(…)` / `require(…)` or `import.meta.glob` — then no module is certain.
 * A module counts as production unless it is itself certain test support (test code, `src/lab/` and other out-of-scope files are not).
 */
export function testOnlyModules(files, read) {
  const candidates = new Set(files.filter((f) => JS_FILE.test(f) && TEST_FOLDER.test(f) && !isOutOfScope(f)))
  if (candidates.size === 0) return candidates
  const resolve = (from, spec) => {
    let base
    if (spec.startsWith('.')) base = posix.normalize(posix.join(posix.dirname(from), spec))
    else if (spec.startsWith('@/')) base = 'src/' + spec.slice(2)
    else return null
    for (const ext of ['', '.ts', '.tsx', '.mts', '.cts', '.js', '.jsx', '.mjs', '.cjs', '/index.ts', '/index.tsx']) if (candidates.has(base + ext)) return base + ext
    return null
  }
  const stemRes = new Map(
    [...candidates].map((c) => {
      const stem = posix.basename(c).replace(/\.[^.]+$/, '')
      const words = stem === 'index' ? [stem, posix.basename(posix.dirname(c))] : [stem]
      return [c, words.map((w) => new RegExp('(?<![\\w$-])' + escapeRe(w) + '(?![\\w$-])'))]
    }),
  )
  const importRe = /\b(?:from|import|require)\s*\(?\s*(['"])([^'"\n]+)\1/g
  const fromTests = new Set() // candidates test code imports
  const imports = new Map() // candidate → the candidates it imports
  const production = [] // [{ rel, strings, computed }] — every in-scope module, candidates included
  for (const rel of files) {
    if (!JS_FILE.test(rel)) continue
    const text = read(rel)
    const kind = classify(rel, text)
    const test = isOutOfScope(rel)
    if (test || candidates.has(rel)) {
      const into = test ? fromTests : new Set()
      let m
      importRe.lastIndex = 0
      while ((m = importRe.exec(text)) !== null) {
        if (kind[m.index] !== 0) continue
        const target = resolve(rel, m[2])
        if (target) into.add(target)
      }
      if (test) continue
      imports.set(rel, into)
    }
    let strings = ''
    for (let k = 0; k < text.length; k++) strings += kind[k] === STRING ? text[k] : kind[k - 1] === STRING ? '\n' : ''
    const decoded = decodeEscapes(strings)
    // Comments blanked to spaces, so `import /* c */ (id)` reads as a call.
    let bare = ''
    for (let k = 0; k < text.length; k++) bare += kind[k] === COMMENT ? ' ' : text[k]
    // an undecodable escape leaves the module unsure, like a computed import
    let computed = decoded === null
    const dyn = /\b(?:import|require)\s*\(|\bimport\.meta\.glob\b/g
    let m
    while ((m = dyn.exec(bare)) !== null) {
      if (kind[m.index] !== 0) continue
      if (m[0].endsWith('glob')) computed = true
      else {
        // computed unless the argument is one plain string literal without escapes: `import('./a')`
        const arg = /^\s*(['"])[^'"\n\\]*\1\s*[,)]/.exec(bare.slice(m.index + m[0].length, m.index + m[0].length + 400))
        if (!arg) computed = true
      }
    }
    production.push({ rel, strings: decoded ?? '', computed })
  }
  if (production.some((p) => p.computed)) return new Set()
  // Shrink to a fixed point: reachable from test code through the set (a chain of test-support modules), and named by no module
  //   outside it.
  let testOnly = new Set(candidates)
  for (;;) {
    const reach = new Set([...fromTests].filter((c) => testOnly.has(c)))
    for (const c of reach) for (const t of imports.get(c)) if (testOnly.has(t)) reach.add(t)
    const next = new Set(
      [...reach].filter((c) => !production.some((p) => p.rel !== c && !reach.has(p.rel) && stemRes.get(c).some((re) => re.test(p.strings)))),
    )
    if (next.size === testOnly.size) return next
    testOnly = next
  }
}

/**
 * Scans the in-scope files of `files` (repository-relative) with `read(rel)`. Returns `[{ file, line, text }]`. `testMods`, when
 * given, collects per Rust file the names of its test-only file-level `mod name;` declarations (see `declaredMods`).
 */
export function scanFiles(files, read, testMods = new Map()) {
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
      testMods.set(rel, r.testMods)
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

/** Parses the exception list. Returns `{ entries: [{ target, path, symbol?, reason, until, lineNo }], errors }`. */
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
    if (/:\d+(?:-\d+)?$/.test(target)) {
      errors.push(`exception list line ${at}: a line number is refused — name the item (<path>@<symbol>, <path>@<symbol>><key> or <path>@block <name>): ${target}`)
      return
    }
    const sym = /^(.+?)@((?:[a-z]+ )?[\w.$-]+(?:>[\w$]+)?)$/.exec(target)
    if (sym) entries.push({ target, path: sym[1], symbol: sym[2], reason, until, lineNo: at })
    else entries.push({ target, path: target, reason, until, lineNo: at })
    const last = entries[entries.length - 1]
    if (reason === 'test-module' && (last.symbol !== undefined || !last.path.endsWith('.rs'))) {
      entries.pop()
      errors.push(`exception list line ${at}: a test-module entry names one .rs file: ${target}`)
    }
  })
  return { entries, errors }
}

/**
 * JS string text with its escapes decoded (4-digit and braced unicode escapes, `x` hex escapes, `\\/` → `/`), so an escaped path still
 * names its file. `null` = an escape that decodes to no character (a malformed `\\u` · `\\x`, a code point past U+10FFFF — legal in
 * `String.raw`) — the caller is then unsure what the text names. Never throws.
 */
function decodeEscapes(s) {
  let bad = false
  const out = s.replace(/\\(?:u\{([0-9a-fA-F]+)\}|u([0-9a-fA-F]{4})|x([0-9a-fA-F]{2})|([ux])|([\s\S]))/g, (_, cp, u, x, malformed, ch) => {
    if (ch !== undefined) return ch
    const n = malformed ? NaN : parseInt(cp || u || x, 16)
    if (!(n <= 0x10ffff)) {
      bad = true
      return ''
    }
    return String.fromCodePoint(n)
  })
  return bad ? null : out
}

const escapeRe = (s) => s.replace(/[.*+?^$()|[\]\\{}]/g, '\\$&')

/**
 * The items in `text` that declare `symbol` (`<keyword> <name>` picks the declarations with that keyword, e.g. `impl Foo`), in order — a
 * Rust/TS declaration (`fn` · `const` · `static` · `struct` · `enum` · `type` · `trait` · `impl` · `mod` · `interface` · `function` ·
 * `let` · `class`), an object key `<symbol>:` at the start of a line, or a command registration `id: '<symbol>'` (the whole
 * `register({ … })` call). `pos` = where the item starts, `keyForm` = it is an object key.
 */
function* declarations(rel, text, kind, symbol) {
  const [kw, name] = symbol.includes(' ') ? symbol.split(' ') : [null, symbol]
  const s = escapeRe(name)
  const re = kw
    ? new RegExp('(?<![\\w$])' + kw + '\\s+' + s + '\\b', 'gm')
    : new RegExp(
        '(?<![\\w$])(?:fn|const|static|struct|enum|type|trait|impl|mod|interface|function|let|class)\\s+' + s + '\\b' + (rel.endsWith('.rs') ? '' : '|^[ \\t]*' + s + '\\s*:(?!:)') + '|\\bid:\\s*\'' + s + '\'',
        'gm',
      )
  let m
  while ((m = re.exec(text)) !== null) {
    let pos = m.index + (m[0].length - m[0].trimStart().length)
    // A declaration is code: its first word and the name after it (text inside a string or a comment declares nothing).
    const nameAt = m[0].lastIndexOf(name) + m.index
    if (kind[pos] !== 0 || (!/\bid:/.test(m[0]) && kind[nameAt] !== 0)) continue
    const keyForm = !kw && /^\s*[\w$.-]+\s*:/.test(m[0]) && !/\bid:/.test(m[0])
    if (/\bid:\s*'/.test(m[0])) {
      const call = text.lastIndexOf('register(', pos)
      if (call !== -1) pos = call
    }
    yield { pos, keyForm }
  }
}

/**
 * The offset of the last character of the item that starts at `pos`: Rust — the end of the brace block it opens, else its `;`; TS — the end
 * of the line where the brackets it opens close and the code does not continue. A key (`keyForm`) ends at its `,`.
 */
function itemEnd(rel, text, kind, { pos, keyForm }) {
  const rust = rel.endsWith('.rs')
  const code = (k) => kind[k] !== COMMENT && kind[k] !== STRING
  // TS has no statement terminator here: a line that ends at depth 0 ends the item unless its last code character continues it.
  const continues = (k) => {
    let j = k - 1
    while (j >= 0 && text[j] !== '\n' && (kind[j] === COMMENT || /\s/.test(text[j]))) j--
    return j >= 0 && text[j] !== '\n' && (/[=|&,({[+\-*/?:.<]/.test(text[j]) || (text[j] === '>' && text[j - 1] === '='))
  }
  let depth = 0
  for (let k = pos; k < text.length; k++) {
    if (!code(k)) continue
    const c = text[k]
    if (c === '{' || c === '(' || c === '[') depth++
    else if (c === '}' || c === ')' || c === ']') {
      depth--
      if (depth < 0) return k - 1
      if (rust && depth === 0 && c === '}') return k
    } else if (depth === 0 && c === ';') return k
    else if (depth === 0 && c === ',' && keyForm) return k
    else if (!rust && depth === 0 && c === '\n' && !continues(k)) return k - 1
  }
  return text.length - 1
}

// A block marker is a whole comment line (Rust/TS `//`, CSS `/* */`, TOML `#`); prose that names a marker marks nothing.
const BLOCK_MARK = /^[ \t]*(?:\/\/|\/\*|#)[ \t]*(harness-word-gate-(begin|end))[ \t]+([\w-]+)[ \t]*(?:\*\/)?[ \t]*\r?$/gm

/** The block markers of `text` (classes `kind`), in order: `[{ edge: 'begin' | 'end', name, line }]` (1-based). */
const blockMarks = (text, kind) =>
  [...text.matchAll(BLOCK_MARK)]
    .filter((m) => kind[m.index + m[0].indexOf(m[1])] === COMMENT)
    .map((m) => ({ edge: m[2], name: m[3], line: text.slice(0, m.index).split('\n').length }))

/** The lines between the begin and the end marker of the block `name`; `null` = not exactly one begin with exactly one end after it. */
function blockRange(text, kind, name) {
  const marks = blockMarks(text, kind).filter((m) => m.name === name)
  if (marks.map((m) => m.edge).join() !== 'begin,end') return null
  return [marks[0].line + 1, marks[1].line - 1]
}

/**
 * The 1-based line range (inclusive) that the `<symbol>` part of an entry names in `text`, `null` = nothing:
 * - `<symbol>` — the first item that declares it (see `declarations` · `itemEnd`);
 * - `<symbol>><key>` — the one `<key>:` at the start of a line inside an item that declares <symbol>, to its `,`. More than one = `null`:
 *   the entry would not say which it excuses;
 * - `block <name>` — see `blockRange`.
 */
export function symbolRange(rel, text, symbol) {
  const kind = classify(rel, text) ?? new Uint8Array(text.length)
  if (symbol.startsWith('block ')) return blockRange(text, kind, symbol.slice('block '.length))
  const lines = (item) => [text.slice(0, item.pos).split('\n').length, text.slice(0, itemEnd(rel, text, kind, item) + 1).split('\n').length]
  const [parent, key] = symbol.split('>')
  if (key === undefined) {
    const first = declarations(rel, text, kind, symbol).next()
    return first.done ? null : lines(first.value)
  }
  const keys = new Set()
  const keyLine = new RegExp('^[ \\t]*(?=' + escapeRe(key) + '\\s*:(?!:))', 'gm')
  for (const item of declarations(rel, text, kind, parent)) {
    const end = itemEnd(rel, text, kind, item)
    keyLine.lastIndex = item.pos + 1
    let m
    while ((m = keyLine.exec(text)) !== null && m.index <= end) {
      const pos = m.index + m[0].length
      if (kind[pos] === 0) keys.add(pos)
      keyLine.lastIndex = pos + 1
    }
  }
  return keys.size === 1 ? lines({ pos: [...keys][0], keyForm: true }) : null
}

/** How specific an entry is: a symbol, key or block, then a file, then a folder (a longer folder path first). */
const specificity = (e) => (e.symbol !== undefined ? 3 : e.path.endsWith('/') ? 1 + e.path.length / 1e6 : 2)

/** True when `entry` covers occurrence line `line` of `file` (a symbol entry by its resolved `range`, `null` = covers nothing). */
export function covers(entry, file, line) {
  if (entry.path.endsWith('/') ? !file.startsWith(entry.path) : entry.path !== file) return false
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
    if (e.range !== null) continue
    const block = /^block (.+)$/.exec(e.symbol)?.[1]
    errors.push(
      block
        ? `exception list line ${e.lineNo}: block '${block}' needs exactly one comment line 'harness-word-gate-begin ${block}' and one later 'harness-word-gate-end ${block}' in ${e.path}`
        : `exception list line ${e.lineNo}: '${e.symbol}' names no item, or more than one key, in ${e.path}`,
    )
  }
  // A marker no entry names excuses nothing, but reads as if it did.
  for (const rel of files) {
    if (isOutOfScope(rel)) continue
    const text = read(rel)
    if (!text.includes('harness-word-gate-')) continue
    const listed = (name) => entries.some((e) => e.path === rel && e.symbol === `block ${name}`)
    for (const m of blockMarks(text, classify(rel, text) ?? []))
      if (!listed(m.name)) errors.push(`${rel}:${m.line}: no entry of the exception list names the block '${m.name}' — add '${rel}@block ${m.name}' or remove the marker`)
  }
  const testMods = new Map()
  const hits = scanFiles(files, read, testMods)
  // A test-module entry names a file that exists only as a test module. Plain Rust path rules tie it to its declaration: `a/b/c.rs` and
  //   `a/b/c/mod.rs` need a test-only `mod c;` without a path attribute in `a/b.rs` or `a/b/mod.rs` — or, right under a crate's `src/`,
  //   in `src/lib.rs` or `src/main.rs`. A file only a `#[path]` declaration loads cannot be listed (resolve it by hand). The entry
  //   stands for the file whether or not it holds an occurrence.
  for (const e of entries) {
    if (e.reason !== 'test-module') continue
    const stem = posix.basename(e.path, '.rs')
    const modDir = stem === 'mod' ? posix.dirname(e.path) : posix.join(posix.dirname(e.path), stem)
    const name = posix.basename(modDir)
    const parent = posix.dirname(modDir)
    const declaring = /(^|\/)src$/.test(parent) ? [`${parent}/lib.rs`, `${parent}/main.rs`] : [`${parent}.rs`, `${parent}/mod.rs`]
    if (!files.includes(e.path)) errors.push(`exception list line ${e.lineNo}: test-module ${e.path} is not a tracked file`)
    else if (!declaring.some((f) => testMods.get(f)?.has(name)))
      errors.push(`exception list line ${e.lineNo}: test-module ${e.path}: no test-only \`mod ${name};\` without #[path] in ${declaring.join(' or ')}`)
  }
  const used = new Set()
  const uncovered = []
  const covered = []
  for (const h of hits) {
    // The most specific covering entry owns the line — a symbol entry inside a whole-file entry gives its lines their own reason and stage.
    const e = entries.filter((en) => covers(en, h.file, h.line)).reduce((best, en) => (best && specificity(best) >= specificity(en) ? best : en), null)
    if (e) {
      used.add(e)
      covered.push({ ...h, entry: e })
    } else uncovered.push(h)
  }
  const stale = entries.filter((e) => !used.has(e) && e.range !== null && e.reason !== 'test-module')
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
  if (all) for (const h of covered) console.log(`${h.file}:${h.line}: [${h.entry.reason} · ${h.entry.until}] ${h.text.trim()}`)
  for (const h of uncovered) console.log(`${h.file}:${h.line}: ${all ? '[none] ' : ''}${h.text.trim()}`)
  for (const e of stale) console.log(`scripts/harness-word-gate.txt:${e.lineNo}: entry covers no occurrence: ${e.target}`)
  for (const e of errors) console.error(e)
  if (errors.length) return 2
  const bad = uncovered.length + stale.length
  console.log(bad ? `FAIL — ${uncovered.length} uncovered occurrence line(s), ${stale.length} stale entr(ies)` : `PASS — ${covered.length} occurrence line(s), all covered`)
  return bad ? 1 : 0
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) process.exitCode = main(process.argv.slice(2))
