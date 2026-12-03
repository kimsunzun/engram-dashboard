#!/usr/bin/env node
// Harness-word gate — agent harness ids stay out of the code outside the places that exist for them (ADR-0441 · ADR-0448).
//   Prints `file:line: text` for every non-comment occurrence of `claude` or `codex` (any letter case) that no entry of the
//   exception list covers, and every entry that covers nothing; exits 1 if there is any (0 = clean, 2 = usage, I/O or list error).
//
// Usage: node scripts/harness-word-gate.mjs [--all]
//   --all  prints every occurrence in scope with the reason of the entry that covers it (or [none]) — the raw run the list is built from.
//
// Scope (the tracked files under these roots): crates/engram-dashboard-agent/src · crates/engram-dashboard-daemon/src (not bin/ ·
//   experiment/) · crates/engram-dashboard-protocol/src · crates/engram-dashboard-asset-library/src · src-tauri/src · src/.
// Out of scope — test code: Rust items under a test-only cfg (`#[cfg(test)]`, `#[cfg(any(test, …))]`) and the files such a `mod`
//   declaration loads, files carrying `#![cfg(test)]`, `tests/` · `testing/` · `fixtures/` folders, `*.test.ts(x)`, `*.fixture.*`,
//   `*_golden.json`, `*.jsonl` recordings, the vitest setup file, and `src/lab/`.
// Comments: an occurrence inside a comment does not count (Rust/TS `//` · `/* */`, CSS `/* */`, TOML/YAML `#`); code and string text
//   count — Rust attributes included.
//
// The exception list (`scripts/harness-word-gate.txt`): one entry per line, `<target> · <reason> · <until>`; `#` starts a comment.
//   <target> = `<path>` (the whole file — only for a file that exists for the reason; a path ending in `/` = a folder that does),
//   `<path>:<from>-<to>` or `<path>:<line>` (lines, inclusive), or `<path>@<symbol>` (the item that declares <symbol>, from its
//   declaring line to the end of the item — see `symbolRange`). <reason> = a key of REASONS, <until> = its stage. An entry that covers
//   no occurrence fails the gate too, so the list cannot outlive the code it excuses.
//
// The rules live in `isOutOfScope` · `classify` · `rustTestSpans` · `scanText` · `parseExceptions` · `symbolRange` · `covers`; the test
//   (`src/util/harnessWordGate.test.ts`) exercises them. Node standard library only — no dependencies.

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

/** The reasons an entry may give (TRD S52.3 §3.6) → the stage that ends each. */
export const REASONS = new Map([
  ['display-table', 'permanent'],
  ['legacy-command-id', 'permanent'],
  ['native-harness', 'S52.3b'],
  ['launch-notice', 'S52.5'],
  ['usage-chain', 'S52.6'],
])

const COMMENT = 1
const STRING = 2

/** True when the repository-relative path (forward slashes) is outside the gate. */
export function isOutOfScope(rel) {
  if (!ROOTS.some((r) => rel.startsWith(r))) return true
  if (ROOT_EXCLUDES.some((r) => rel.startsWith(r))) return true
  if (rel.startsWith('src/lab/')) return true
  if (/\.test\.tsx?$/.test(rel)) return true
  if (/(^|\/)(tests|testing|fixtures)\//.test(rel)) return true
  if (/\.fixture\.[^/]+$/.test(rel)) return true
  if (/_golden\.json$/.test(rel) || /\.jsonl$/.test(rel)) return true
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

function lexHash(text) {
  const kind = new Uint8Array(text.length)
  let start = 0
  for (const line of text.split('\n')) {
    let quote = null
    for (let j = 0; j < line.length; j++) {
      const c = line[j]
      if (quote) {
        if (c === '\\') j++
        else if (c === quote) quote = null
      } else if (c === '"' || c === "'") quote = c
      else if (c === '#') {
        kind.fill(COMMENT, start + j, start + line.length)
        break
      }
    }
    start += line.length + 1
  }
  return kind
}

/** Per-UTF-16-unit classes of `text` by the file's language (1 = comment, 2 = string); `null` = a language without comments. */
export function classify(rel, text) {
  if (/\.rs$/.test(rel)) return lexRust(text)
  if (/\.(ts|tsx|js|mjs|jsx)$/.test(rel)) return lexJs(text)
  if (/\.css$/.test(rel)) return lexCss(text)
  if (/\.(toml|ya?ml)$/.test(rel)) return lexHash(text)
  return null
}

// ── Rust test-only items ──────────────────────────────────────────────────────────────────────────────

/** True when a `cfg(...)` predicate holds only under test: it names `test` (or the `test-support` feature) and has no `not(`. */
function testOnly(pred) {
  if (/\bnot\s*\(/.test(pred)) return false
  return /(^|[(,\s])test\s*($|[),])/.test(pred) || /feature\s*=\s*"test-support"/.test(pred)
}

/**
 * The character ranges of Rust `text` (classes `kind`) under a test-only cfg, and the module declarations among them that load a
 * file (`mod name;` → `{ name }`, with `#[path = "…"]` → `{ path }`). `whole` = the file carries `#![cfg(test)]`.
 */
export function rustTestSpans(text, kind) {
  const spans = []
  const modFiles = []
  const code = (i) => kind[i] !== COMMENT && kind[i] !== STRING
  const inner = /#!\s*\[\s*cfg\s*\(([^\]]*)\)\s*\]/.exec(text)
  if (inner && code(inner.index) && testOnly(inner[1])) return { spans: [[0, text.length]], modFiles, whole: true }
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
    let k = j + 1
    let nest = 0
    let end = -1
    for (; k < text.length; k++) {
      if (!code(k)) continue
      const c = text[k]
      if (c === '(' || c === '[') nest++
      else if (c === ')' || c === ']') nest--
      else if (nest === 0 && c === ';') {
        end = k + 1
        break
      } else if (nest === 0 && c === '{') {
        let b = 0
        for (; k < text.length; k++) {
          if (!code(k)) continue
          if (text[k] === '{') b++
          else if (text[k] === '}' && --b === 0) break
        }
        end = k + 1
        break
      }
    }
    if (end === -1) end = text.length
    const decl = /(?:#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]\s*)?(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;$/.exec(text.slice(j + 1, end).trim())
    if (decl) modFiles.push(decl[1] ? { path: decl[1] } : { name: decl[2] })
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

/** Scans the in-scope files of `files` (repository-relative) with `read(rel)`. Returns `[{ file, line, text }]`. */
export function scanFiles(files, read) {
  const texts = new Map()
  const spans = new Map()
  const testFiles = new Set()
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
    if (REASONS.get(reason) !== until) {
      errors.push(`exception list line ${at}: reason '${reason}' ends at '${REASONS.get(reason)}', not '${until}'`)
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
    ? new RegExp('(?:^|[^\\w$])' + kw + '\\s+' + s + '\\b', 'gm')
    : new RegExp(
        '(?:^|[^\\w$])(?:fn|const|static|struct|enum|type|trait|impl|mod|interface|function|let|class)\\s+' + s + '\\b' + (rel.endsWith('.rs') ? '' : '|^[ \\t]*' + s + '\\s*:(?!:)') + '|\\bid:\\s*\'' + s + '\'',
        'gm',
      )
  let m
  let pos = -1
  while ((m = re.exec(text)) !== null) {
    const p = m.index + (m[0].length - m[0].trimStart().length)
    if (kind[p] === COMMENT) continue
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

/** True when `entry` covers occurrence line `line` of `file` (`text()` = that file's text, read for a symbol entry). */
export function covers(entry, file, line, text) {
  if (entry.path.endsWith('/') ? !file.startsWith(entry.path) : entry.path !== file) return false
  if (entry.from !== undefined) return line >= entry.from && line <= entry.to
  if (entry.symbol !== undefined) {
    if (entry.range === undefined) entry.range = symbolRange(file, text(), entry.symbol)
    return entry.range !== null && line >= entry.range[0] && line <= entry.range[1]
  }
  return true
}

/** Runs the gate over `files` with `read(rel)` and the list text. Returns `{ uncovered, covered, stale, errors }`. */
export function gate(files, read, listText) {
  const { entries, errors } = parseExceptions(listText)
  const hits = scanFiles(files, read)
  const used = new Set()
  const uncovered = []
  const covered = []
  for (const h of hits) {
    const e = entries.find((en) => covers(en, h.file, h.line, () => read(h.file)))
    if (e) {
      used.add(e)
      covered.push({ ...h, entry: e })
    } else uncovered.push(h)
  }
  for (const e of entries) {
    if (e.symbol === undefined || e.range !== undefined) continue
    try {
      e.range = symbolRange(e.path, read(e.path), e.symbol)
    } catch {
      e.range = null
    }
  }
  for (const e of entries) if (e.range === null) errors.push(`exception list line ${e.lineNo}: no item declares '${e.symbol}' in ${e.path}`)
  const stale = entries.filter((e) => !used.has(e) && e.range !== null)
  return { uncovered, covered, stale, errors }
}

// ── CLI ───────────────────────────────────────────────────────────────────────────────────────────────

function main(argv) {
  const all = argv.includes('--all')
  const unknown = argv.filter((a) => a !== '--all')
  if (unknown.length) {
    console.error(`harness-word-gate: unknown argument ${unknown.join(' ')} (usage: node scripts/harness-word-gate.mjs [--all])`)
    return 2
  }
  const root = join(dirname(fileURLToPath(import.meta.url)), '..')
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
  const { uncovered, covered, stale, errors } = gate(files, read, readFileSync(listPath, 'utf8'))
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
