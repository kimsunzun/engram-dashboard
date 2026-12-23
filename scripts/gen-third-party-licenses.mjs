#!/usr/bin/env node
// scripts/gen-third-party-licenses.mjs — builds the third-party notice (THIRD_PARTY_LICENSES.txt) shipped in the release zip.
//
// ADR-0294: the notice is not committed but built at release build time, and the same generation also runs in push CI · it fails if wrong (fail-closed).
// Two callers: `scripts/build-release.ps1` (every release build — before the long build) · the CI gates job (every push — the result is discarded).
//   Why it runs on push too: so that failures such as a license outside the allowed set or a package with no license text do not first blow up in the release build after the tag is cut.
// Usage: `node scripts/gen-third-party-licenses.mjs <output file path> <runtime bundle folder>` (cwd-independent)
//   The bundle folder is the output of the runtime-bundle builder (build-release.ps1 stage (0); the CI gates job builds one too) — what
//   the release ships as runtime/.
//   Prerequisites: cargo-about at the CARGO_ABOUT_VERSION below · node_modules after `npm ci` (generate-license-file is also installed
//   there as a devDependency — package-lock.json pins its version and its transitive dependencies).
//
// Joins four parts into one file.
//   Part 1 Rust = cargo-about (config licenses/about.toml) over the workspace and over the built-in plugin's guest module (its own
//               workspace, for wasm32-wasip2). Receives JSON, corrects the texts, and prints them as text here.
//   Part 2 npm  = generate-license-file (config licenses/glf.jsonc). Picks only production dependencies and includes NOTICE by itself.
//   Part 3      = bundled items not visible from package metadata (licenses/extra/*.txt — managed by hand).
//   Part 4      = the built-in runtime bundle (ADR-0516 decision 12): Node.js's LICENSE from the pinned archive, and each bundled
//               adapter's npm tree by the rules of Part 2 (one named entry admits a package whose license field is not SPDX).
// Why the handlebars template of cargo-about is not used: the default is HTML escaping, so quotes in the license text
//   break into `&quot;`, and the corrections and decisions below need JSON anyway.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, isAbsolute, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'
import { gunzipSync, inflateRawSync } from 'node:zlib'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
const CONFIG_DIR = join(ROOT, 'scripts', 'licenses')
const GLF_DIR = join(ROOT, 'node_modules', 'generate-license-file')
// The built-in plugin's guest module — its own workspace, built only for this target (ADR-0436).
const GUEST_MANIFEST = join(ROOT, 'plugins', 'builtin-agent-harnesses', 'Cargo.toml')
const GUEST_TARGET = 'wasm32-wasip2'

// If raised, look at the output format again first — on the npm side the text the tool printed is split and read below. If it diverges from the version CI installs (PIN_CARGO_ABOUT_VERSION in ci.yml),
//   it fails loudly here.
const CARGO_ABOUT_VERSION = '0.9.2'
// ★Do not drop `--features cli`★: since 0.9 the executable is behind that feature, so if dropped the install succeeds while only the executable is not produced (measured).
//   You may also put GitHub release's prebuilt x86_64-pc-windows-msvc binary on PATH (CI does that).
const CARGO_ABOUT_INSTALL = `cargo install cargo-about --locked --features cli --version ${CARGO_ABOUT_VERSION}`

function fail(message) {
  process.stderr.write(`gen-third-party-licenses: ${message}\n`)
  process.exit(1)
}

function note(message) {
  process.stderr.write(`gen-third-party-licenses: ${message}\n`)
}

if (process.argv.length !== 4) fail('usage: node scripts/gen-third-party-licenses.mjs <output file path> <runtime bundle folder>')
const OUTPUT = resolve(process.argv[2])
const BUNDLE = resolve(process.argv[3])

const work = mkdtempSync(join(tmpdir(), 'engram-licenses-'))
process.on('exit', () => rmSync(work, { recursive: true, force: true }))

// Puts the license text in one shape — line breaks are LF (changed to CRLF when written) · BOM and trailing spaces removed.
function normalize(text) {
  return text
    .replace(/^﻿/, '')
    .replace(/\r\n?/g, '\n')
    .replace(/[ \t]+$/gm, '')
    .trim()
}

// The accepted of about.toml — the Rust OR-alternative selection and the npm allow decision use the same list (the list lives in that one file only).
function readAccepted() {
  const toml = readFileSync(join(CONFIG_DIR, 'about.toml'), 'utf8')
  const block = toml.match(/^accepted\s*=\s*\[([^\]]*)\]/m)
  if (!block) fail('could not read the accepted list from scripts/licenses/about.toml')
  return [...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1])
}
const ACCEPTED = readAccepted()

// Evaluates an SPDX expression with the leaf decision `leaf(id, exception)` — OR needs any one, AND needs all. An expression it cannot read is null (the caller
//   treats it as a failure).
function evalSpdx(expr, leaf) {
  const tokens = expr.replace(/[()]/g, (p) => ` ${p} `).trim().split(/\s+/)
  let i = 0
  const primary = () => {
    if (tokens[i] === '(') {
      i++
      const v = orExpr()
      if (tokens[i++] !== ')') throw new Error('parenthesis')
      return v
    }
    const id = tokens[i++]
    if (id === undefined || ['AND', 'OR', 'WITH', ')'].includes(id)) throw new Error('identifier position')
    let exception = null
    if (tokens[i] === 'WITH') {
      exception = tokens[i + 1]
      i += 2
    }
    return leaf(id, exception)
  }
  const andExpr = () => {
    let v = primary()
    while (tokens[i] === 'AND') {
      i++
      v = primary() && v
    }
    return v
  }
  const orExpr = () => {
    let v = andExpr()
    while (tokens[i] === 'OR') {
      i++
      v = andExpr() || v
    }
    return v
  }
  try {
    const v = orExpr()
    return i === tokens.length ? v : null
  } catch {
    return null
  }
}
// Whether it is satisfied by the allow list — `X WITH Y` must be in the list in exactly that form.
const satisfies = (expr) => evalSpdx(expr, (id, exception) => ACCEPTED.includes(exception ? `${id} WITH ${exception}` : id))
// Whether the text to ship (the license ids decided as full text within it) covers the declared expression — `X WITH Y` is treated as the base license X.
const coveredBy = (expr, ids) => evalSpdx(expr, (id) => ids.includes(id))

// Text where a standard-text placeholder (`<year>` · `[yyyy]` ...) remains — if it appears outside an item that shipped the standard text instead, it fails.
//   The Apache-2.0 appendix `Copyright [yyyy] [name of copyright owner]` (the old edition has `{yyyy} {name of copyright owner}`) is
//   part of the license full text, so this check ignores it.
const PLACEHOLDER =
  /<\s*(year|yyyy|copyright holders?|owner|organization|name of author)\s*>|\[\s*(year|yyyy|fullname|name of copyright owner|copyright holders?)\s*\]|\{\s*(year|yyyy|name of copyright owner)\s*\}/i
function placeholderIn(text) {
  const m = text.replace(/Copyright [[{]yyyy[\]}] [[{]name of copyright owner[\]}]/g, '').match(PLACEHOLDER)
  return m ? m[0] : null
}

const RULE = '='.repeat(80)
const THIN_RULE = '-'.repeat(80)
const PART_RULE = '#'.repeat(80)

// ── Part 1. Rust: cargo-about ────────────────────────────────────────────────────────────────

const aboutVersion = spawnSync('cargo', ['about', '--version'], { encoding: 'utf8' })
if (aboutVersion.error || aboutVersion.status !== 0) {
  fail(`cargo-about is missing — install: ${CARGO_ABOUT_INSTALL}`)
}
if (aboutVersion.stdout.trim() !== `cargo-about ${CARGO_ABOUT_VERSION}`) {
  fail(`cargo-about ${CARGO_ABOUT_VERSION} is required (installed: ${aboutVersion.stdout.trim()}) — install: ${CARGO_ABOUT_INSTALL}`)
}

// One cargo-about run over the workspace whose root manifest is `manifest`; `extra` = more arguments (a target).
function aboutGenerate(label, manifest, extra) {
  const json = join(work, `rust-${label}.json`)
  note(`cargo about generate (${label}) ...`)
  const about = spawnSync(
    'cargo',
    [
      'about', 'generate', '--format', 'json', '--workspace', '--locked',
      '-c', join(CONFIG_DIR, 'about.toml'),
      '-m', manifest,
      ...extra,
      // -o is required: if output goes to stdout, cargo-about checks whether the parent is PowerShell and refuses (works around an encoding problem).
      '-o', json,
    ],
    { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 },
  )
  if (about.error) fail(`could not run cargo about (${label}) - ${about.error.message}`)
  if (about.status !== 0) fail(`cargo about failed (${label}, exit ${about.status})\n${about.stderr}`)
  // Our crates have no license field so a warning appears every time — only that one is filtered out and the other warnings stay visible. The decision is made from the JSON below.
  const aboutNoise = about.stderr.split('\n').filter((l) => l.trim() !== '' && !l.includes("'engram-dashboard") && !l.includes("'builtin-agent-harnesses"))
  if (aboutNoise.length > 0) process.stderr.write(aboutNoise.join('\n') + '\n')
  return JSON.parse(readFileSync(json, 'utf8'))
}
// The guest module ships inside the release (plugins/…/harnesses.wasm) but is not a workspace member, so it gets its own run with its
//   target (the about.toml `targets` are the host's); cargo-about reads only metadata, so the module need not be built yet.
const aboutRuns = [
  aboutGenerate('workspace', join(ROOT, 'Cargo.toml'), []),
  aboutGenerate('guest', GUEST_MANIFEST, ['--target', GUEST_TARGET]),
]
const rust = { crates: aboutRuns.flatMap((r) => r.crates), licenses: aboutRuns.flatMap((r) => r.licenses) }

// Dropping our workspace crates from the notice is not cargo-about's private ignore (that works only by looking at `publish = false`
//   and our manifests do not have it). A crate with no license field drops out of the result and only a warning remains — our crates drop out thanks to that,
//   but if an external crate had the same shape it would drop out of the notice **silently**. So we tell those two apart here.
// No source = a path dependency = a crate of this repository (the only external origin in Cargo.lock is crates.io — measured 2026-10-15).
const unknownExternal = rust.crates.filter((c) => c.license === 'Unknown' && c.package.source != null)
if (unknownExternal.length > 0) {
  fail(
    `some external crates have no determined license — add a clarify to about.toml:\n` +
      unknownExternal.map((c) => `  ${c.package.name} ${c.package.version}`).join('\n'),
  )
}
const local = rust.licenses.flatMap((l) => l.used_by).filter((u) => u.crate.source == null)
if (local.length > 0) {
  fail(
    `crates of this repository got into the notice (if a license field was added, our crates must be dropped separately):\n` +
      local.map((u) => `  ${u.crate.name} ${u.crate.version}`).join('\n'),
  )
}

// ── Text correction ──
// cargo-about finds license files by name glob, and if it misses `LICENSE_MIT` · `license-mit` · `COPYING` · a `LICENSE` that can be told apart only by content,
//   it ships the standard text (with no copyright line) for that crate and leaves only a debug log (`--fail` does not catch it either —
//   0.9.2 src/generate.rs). For each such item (no source_path) it reads the crate root directly to find the real text.
//   ① a file that holds the full text of the chosen license — files holding a single license first (files holding several next)
//   ② if none, switch to another allowed license in the OR expression that has a full-text file (about.toml order) — a crate like brotli-decompressor
//      with no file for the chosen side (MIT) but only a file for the other side (BSD-3-Clause)
//   ③ if the package has none, the licenses/rust/<crate>.txt replacement file (text moved from the upstream repository · the version is pinned with `// crate: <name> <version>` —
//      it fails if the version diverges. The new version's text may have changed)
//   ④ if still none, leave the standard text as is and mark it "synthesized" — it fails if the crate is not in licenses/synthesized-crates.txt.
const LICENSE_FILE = /^(licen[cs]e|copying)([-_.].*)?$/i
// Which license's **full text** a file is — told apart by content, not by name (the name of `LICENSE` · `COPYING` says nothing).
//   We look at sentences found only in the full text — a declaration like "follows Apache License 2.0" does not match.
const MARKERS = {
  'MIT': { all: [/permission is hereby granted, free of charge/, /shall be included in all copies or substantial portions/] },
  // So that title lines ("Apache License" · "Version 2.0" · "TERMS AND CONDITIONS ...") alone do not suffice, it also requires sentences of the body clauses (copyright · patent grant ·
  //   redistribution conditions) — so that text of another license with just an Apache title stuck on does not pass.
  'Apache-2.0': { all: [/apache license,? version 2\.0/, /terms and conditions for use, reproduction,? and distribution/, /grant of copyright license\. subject to the terms and conditions of this license/, /grant of patent license\. subject to the terms and conditions of this license/, /you may reproduce and distribute copies of the work or derivative works thereof/] },
  // The third clause is worded "Neither the name of …" or, as in uri-js's text (fast-uri, a bundled adapter's dependency — ADR-0516),
  //   "The names of any contributors may not be used to endorse …".
  'BSD-3-Clause': { all: [/redistribution and use in source and binary forms/, /neither the name|names of any contributors may not be used to endorse/] },
  'BSD-2-Clause': { all: [/redistribution and use in source and binary forms/], none: [/neither the name|names of any contributors may not be used to endorse/] },
  'ISC': { all: [/permission to use, copy, modify, and\/or distribute this software for any purpose/, /provided that the above copyright notice and this permission notice appear in all copies/] },
  'Zlib': { all: [/this software is provided 'as-is'/, /altered source versions must be plainly marked/] },
  'CC0-1.0': { all: [/cc0 1\.0 universal/] },
  'MPL-2.0': { all: [/mozilla public license,? version 2\.0/] },
  'Unicode-3.0': { all: [/unicode license v3/] },
  'BSL-1.0': { all: [/boost software license - version 1\.0/] },
  // The three below overlap in sentences with their siblings above, so they are told apart by 「sentences that must be absent」 (MIT-0 = MIT without the copyright notice condition · 0BSD = ISC without the same condition).
  'MIT-0': { all: [/permission is hereby granted, free of charge/], none: [/shall be included in all copies or substantial portions/] },
  '0BSD': { all: [/permission to use, copy, modify, and\/or distribute this software for any purpose with or without fee is hereby granted/], none: [/provided that the above copyright notice and this permission notice appear in all copies/] },
  'Unlicense': { all: [/this is free and unencumbered software released into the public domain/] },
}
function classify(text) {
  const flat = text.toLowerCase().replace(/\s+/g, ' ')
  return Object.entries(MARKERS)
    .filter(([, m]) => m.all.every((re) => re.test(flat)) && !(m.none ?? []).some((re) => re.test(flat)))
    .map(([id]) => id)
}
function readLicenseFiles(dir) {
  return readdirSync(dir, { withFileTypes: true })
    // `.spdx` = SPDX metadata document (tauri family) · THIRD-PARTY = the notice of others' code that crate contains (the NOTICE section below ships it).
    .filter((e) => e.isFile() && LICENSE_FILE.test(e.name) && !/\.spdx$/i.test(e.name) && !/third.?party/i.test(e.name))
    .map((e) => {
      const text = normalize(readFileSync(join(dir, e.name), 'utf8'))
      return { name: e.name, text, ids: classify(text) }
    })
    .sort((a, b) => a.name.localeCompare(b.name))
}
function pickFile(files, id) {
  return files.filter((f) => f.ids.includes(id)).sort((a, b) => a.ids.length - b.ids.length)[0]
}
function orAlternatives(expr) {
  if (!expr || /[()]|\bAND\b|\bWITH\b/.test(expr)) return []
  return expr.split(/\s+OR\s+/).map((s) => s.trim())
}
function readKnownList(file) {
  return new Set(
    readFileSync(join(CONFIG_DIR, file), 'utf8')
      .split('\n')
      .map((l) => l.replace(/#.*/, '').trim())
      .filter((l) => l !== ''),
  )
}
// The shape of hand-placed text files (rust/ · extra/) — the leading `//` lines are management comments and are stripped, and of them `// crate: <name> <version>` is
//   the crate that file is bound to.
function readHandFile(path) {
  const lines = readFileSync(path, 'utf8').replace(/\r\n?/g, '\n').split('\n')
  let i = 0
  const ties = []
  for (; i < lines.length && lines[i].startsWith('//'); i++) {
    const tie = lines[i].match(/^\/\/\s*crate:\s*(\S+)\s+(\S+)\s*$/)
    if (tie) ties.push(`${tie[1]} ${tie[2]}`)
  }
  return { ties, text: normalize(lines.slice(i).join('\n')) }
}

const licenseNames = new Map(rust.licenses.map((l) => [l.id, l.name]))
const knownSynthesized = readKnownList('synthesized-crates.txt')
const RUST_REPLACE_DIR = join(CONFIG_DIR, 'rust')
const rustReplacements = new Map(
  (existsSync(RUST_REPLACE_DIR) ? readdirSync(RUST_REPLACE_DIR).filter((f) => f.endsWith('.txt')) : [])
    .map((f) => [f.slice(0, -'.txt'.length), { file: f, ...readHandFile(join(RUST_REPLACE_DIR, f)), used: false }]),
)
const records = []
const fixes = { file: 0, switched: 0, replaced: 0 }
const badReplacements = []
const unexpectedSynthesized = []
const synthesizedSeen = new Set()
const rustCrates = new Map()
// A crate both runs use (serde · sha2 …) is the same crate at the same version under the same license — recorded once.
const rustUses = new Set()
for (const lic of rust.licenses) {
  for (const u of lic.used_by) {
    const crate = `${u.crate.name} ${u.crate.version}`
    if (rustUses.has(`${lic.id}\0${crate}`)) continue
    rustUses.add(`${lic.id}\0${crate}`)
    const dir = dirname(u.crate.manifest_path)
    rustCrates.set(crate, dir)
    const record = { crate, id: lic.id, text: normalize(lic.text), synthesized: false }
    if (lic.source_path == null) {
      const files = readLicenseFiles(dir)
      const own = pickFile(files, lic.id)
      const alt = own
        ? null
        : ACCEPTED.filter((id) => id !== lic.id && orAlternatives(u.crate.license).includes(id))
            .map((id) => ({ id, file: pickFile(files, id) }))
            .find((a) => a.file)
      const replacement = own || alt ? null : rustReplacements.get(u.crate.name)
      if (own) {
        record.text = own.text
        fixes.file++
      } else if (alt) {
        record.id = alt.id
        record.text = alt.file.text
        fixes.switched++
      } else if (replacement) {
        replacement.used = true
        if (replacement.ties.length !== 1 || replacement.ties[0] !== crate) {
          badReplacements.push(`  rust/${replacement.file}: bound version ${replacement.ties.join(', ') || '(none)'} ≠ ${crate} in the graph`)
        } else if (!classify(replacement.text).includes(lic.id)) {
          badReplacements.push(`  rust/${replacement.file}: not the full text of ${lic.id}`)
        }
        record.text = replacement.text
        fixes.replaced++
      } else {
        record.synthesized = true
        synthesizedSeen.add(u.crate.name)
        if (!knownSynthesized.has(u.crate.name)) unexpectedSynthesized.push(`  ${crate} (${lic.id})`)
        // Even without a full text, if there is a declaration (such as a COPYING holding a copyright line) it is shipped together. A one-line path file (a broken link) is excluded.
        for (const f of files) {
          if (f.text.length >= 40 && !/^\.{1,2}[\\/]/.test(f.text)) record.text += `\n\n--- ${f.name} of the crate ---\n\n${f.text}`
        }
      }
    }
    records.push(record)
  }
}
if (unexpectedSynthesized.length > 0) {
  fail(
    `a new crate without a license text file came in — first find where to get the text (if the package has it, a ` +
      `clarify in about.toml · if the upstream repository has it, scripts/licenses/rust/<crate>.txt). Only when there really is none, add it to ` +
      `synthesized-crates.txt (the standard text is carried):\n${unexpectedSynthesized.join('\n')}`,
  )
}
// An unused replacement file = that crate dropped out of the graph or the version changed (the new version may have started shipping the file) and diverged from the bound version
//   — both mean the file needs another look, so it is raised as a failure.
for (const [name, r] of rustReplacements) {
  if (!r.used) badReplacements.push(`  rust/${r.file}: not used — ${name} is not in the graph or the package now carries the text itself (bound version ${r.ties.join(', ')})`)
}
if (badReplacements.length > 0) {
  fail(`replacement files in scripts/licenses/rust/ diverge from the graph — download that version's text from upstream again or delete them:\n${badReplacements.join('\n')}`)
}
for (const name of knownSynthesized) {
  if (!synthesizedSeen.has(name)) note(`${name} in synthesized-crates.txt no longer uses the standard text — it can be removed from the list`)
}
const rustPlaceholders = records
  .filter((r) => !r.synthesized && placeholderIn(r.text))
  .map((r) => `  ${r.crate} (${r.id}): ${placeholderIn(r.text)}`)

// Groups by same license · same text (even the same MIT is separate if the copyright line differs — the copyright line is part of the notice obligation).
const rustGroups = new Map()
for (const r of records) {
  if (!rustGroups.has(r.id)) rustGroups.set(r.id, { crates: new Set(), entries: new Map() })
  const group = rustGroups.get(r.id)
  group.crates.add(r.crate)
  const key = `${r.synthesized}\0${r.text}`
  if (!group.entries.has(key)) group.entries.set(key, { synthesized: r.synthesized, text: r.text, crates: [] })
  group.entries.get(key).crates.push(r.crate)
}

const rustOut = []
for (const [id, group] of [...rustGroups].sort((a, b) => b[1].crates.size - a[1].crates.size || a[0].localeCompare(b[0]))) {
  const name = licenseNames.get(id)
  rustOut.push(RULE, `${name && name !== id ? `${name} (${id})` : id} - ${group.crates.size} crate(s)`, RULE, '')
  const entries = [...group.entries.values()]
  for (const e of entries) e.crates.sort((a, b) => a.localeCompare(b))
  // In order of the first crate name so the reader can look up by crate name. The group that shipped the standard text instead goes last.
  entries.sort((a, b) => a.synthesized - b.synthesized || a.crates[0].localeCompare(b.crates[0]))
  entries.forEach((e, i) => {
    if (i > 0) rustOut.push(THIN_RULE, '')
    rustOut.push(e.synthesized ? 'Used by (synthesized - no license file in the published crate; standard text shown):' : 'Used by:')
    for (const c of e.crates) rustOut.push(`  - ${c}`)
    rustOut.push('', e.text, '')
  })
}

// Notice files a dependency asks to be distributed together — the NOTICE of Apache-2.0 §4(d), and COPYRIGHT · LICENSE-THIRD-PARTY (the copyright · license of
//   others' code that crate contains). No tool's documentation covers this handling (the npm-side tool ships only NOTICE by itself).
//   Everything at the crate root is shipped regardless of the chosen license — there is no harm in shipping. But a file cargo-about already
//   picked up as license text (source_path — atomic-waker's LICENSE-THIRD-PARTY is one) is in Part 1, so it is not shipped again.
const pathKey = (p) => resolve(p).toLowerCase()
const aboutSources = new Set(
  rust.licenses
    .filter((l) => l.source_path != null)
    .flatMap((l) => l.used_by.map((u) => pathKey(isAbsolute(l.source_path) ? l.source_path : join(dirname(u.crate.manifest_path), l.source_path)))),
)
const rustNotices = []
for (const [crate, dir] of rustCrates) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (aboutSources.has(pathKey(join(dir, entry.name)))) continue
    if (entry.isFile() && /^(notice|copyright|license-third-party)($|[-_.])/i.test(entry.name)) {
      rustNotices.push({ crate, file: entry.name, text: normalize(readFileSync(join(dir, entry.name), 'utf8')) })
    }
  }
}
rustNotices.sort((a, b) => a.crate.localeCompare(b.crate) || a.file.localeCompare(b.file))
if (rustNotices.length > 0) {
  rustOut.push(RULE, 'NOTICE, COPYRIGHT and third-party license files of the Rust crates above', RULE, '')
  for (const n of rustNotices) rustOut.push(`--- ${n.crate}: ${n.file} ---`, '', n.text, '')
}
for (const n of rustNotices) {
  if (placeholderIn(n.text)) rustPlaceholders.push(`  ${n.crate} ${n.file}: ${placeholderIn(n.text)}`)
}
if (rustPlaceholders.length > 0) {
  fail(`some texts still have a standard text placeholder (the copyright line is empty):\n${rustPlaceholders.join('\n')}`)
}

// ── Part 2. npm: generate-license-file ───────────────────────────────────────────────────────

const glfBin = join(GLF_DIR, 'bin', 'generate-license-file')
if (!existsSync(glfBin)) fail('generate-license-file is not in node_modules — run `npm ci` first')
const GLF_VERSION = JSON.parse(readFileSync(join(GLF_DIR, 'package.json'), 'utf8')).version

// The two self-promotion lines the tool attaches before and after are stripped — the "This file" in that text would read as if it pointed at this whole file.
const GLF_CREDIT = 'This file was generated with the generate-license-file npm package!\nhttps://www.npmjs.com/package/generate-license-file\n'

// Prevents the tool from shipping something that is not license text as text — if there is no license file, the one-line identifier in package.json ("MIT")
//   or the URL in the license field, or if `LICENSE.spdx` exists, that SPDX metadata document. All of them lack the permission wording.
//   Group format = 「package list → "...the following license:" → text → (optional) "With the following notices:" → separator line」.
const badBodies = []
const npmPlaceholders = []
function checkNpmBlock(packages, licenseAndNotices) {
  const body = licenseAndNotices.split('\n\nWith the following notices:')[0].trim()
  if (/^[\w.+\-() ]+$/.test(body) || /^(https?:\/\/|www\.)\S+$/.test(body) || body.startsWith('SPDXVersion:')) {
    badBodies.push(`  ${packages.join(', ')} => "${body.split('\n')[0]}"`)
  }
  // Looks at both text and notices. One group is the same text for several packages, so it reports the whole package list.
  const hit = placeholderIn(licenseAndNotices)
  if (hit) npmPlaceholders.push(`  ${packages.join(', ')}: ${hit}`)
}

// The replace of glf.jsonc — read by both the key check (below) and the peer backing. Only whole-line `//` comments are stripped and it is read as JSON
//   (the promise in that file's preamble).
let glfReplace
try {
  const raw = readFileSync(join(CONFIG_DIR, 'glf.jsonc'), 'utf8').split(/\r?\n/).filter((l) => !/^\s*\/\//.test(l)).join('\n')
  glfReplace = JSON.parse(raw).replace ?? {}
} catch (err) {
  fail(`could not read scripts/licenses/glf.jsonc (use only whole-line \`//\` comments) - ${err.message}`)
}

// The license each package declared (license in package.json) — used by both the replacement · peer text check and the allow decision below. It scans node_modules
//   directly to collect name@version → license (even if the same package is installed nested in several versions, they are told apart by version). One map for
//   every tree: a name@version is the same package wherever it is installed. The shipped installs (each tree's non-dev lock entries) then set their
//   own declaration over it, and two shipped installs declaring different licenses for one name@version fail below — one would otherwise decide for both.
const npmLicenses = new Map()
const npmLicenseConflicts = []
const shippedLicenses = new Map()
// The license a package.json declares (`license`, an old `license.type`, or the old `licenses` list joined with OR); null = none.
function declaredLicense(pkg) {
  return typeof pkg.license === 'string' ? pkg.license
    : pkg.license?.type ?? (Array.isArray(pkg.licenses) ? pkg.licenses.map((l) => l.type).join(' OR ') : null)
}
const walk = (dir) => {
  if (!existsSync(dir)) return
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (!e.isDirectory() || e.name.startsWith('.')) continue
    const p = join(dir, e.name)
    if (e.name.startsWith('@')) {
      for (const s of readdirSync(p, { withFileTypes: true })) if (s.isDirectory()) visit(join(p, s.name))
    } else {
      visit(p)
    }
  }
}
const visit = (dir) => {
  const manifest = join(dir, 'package.json')
  if (existsSync(manifest)) {
    const pkg = JSON.parse(readFileSync(manifest, 'utf8'))
    if (pkg.name && pkg.version) npmLicenses.set(`${pkg.name}@${pkg.version}`, declaredLicense(pkg))
  }
  walk(join(dir, 'node_modules'))
}

// Whether the hand-attached text (replace file · peer backing below) covers the license that package declared — prevents the mistake of attaching the wrong file (only MIT text for an Apache-2.0
//   package, etc.). It evaluates the declared expression with the licenses confirmed as full text within the text (the same content decision as the Rust side).
// `ids` is taken as the union of what was decided per file — if several files were joined and decided at once, the 「sentences that must be absent」 condition
//   would let an MIT file hide MIT-0, BSD-3 hide BSD-2 and ISC hide 0BSD, so a legitimate expression like `MIT-0 AND MIT` would fail.
const uncovered = []
function checkCoverage(p, ids, source) {
  const declared = npmLicenses.get(p)
  if (!declared || coveredBy(declared, ids) !== true) {
    uncovered.push(`  ${p}: declared ${declared ?? '(none)'} · full texts confirmed in the text ${ids.join(', ') || '(none)'} — ${source}`)
  }
}

// The production dependencies of every tree's package-lock.json (name@version) — the replace keys must name one of them.
const allLockPackages = new Set()
const missingFromNotice = []

// The notice of one npm tree: `root` holds package.json, package-lock.json and the installed node_modules. `label` names the tree in failures.
//   Returns the tool's text (plus the peer backing) and the shipped packages with their folders.
function npmTree(root, label) {
  const npmTxt = join(work, `npm-${label.replace(/[^\w-]/g, '_')}.txt`)
  note(`generate-license-file ${GLF_VERSION} (${label}) ...`)
  const glf = spawnSync(
    process.execPath,
    [
      glfBin,
      '--input', join(root, 'package.json'),
      '--output', npmTxt,
      '--config', join(CONFIG_DIR, 'glf.jsonc'),
      '--overwrite', '--eol', 'lf', '--ci', '--no-spinner',
    ],
    { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 },
  )
  if (glf.error) fail(`could not run generate-license-file (${label}) - ${glf.error.message}`)
  if (glf.status !== 0) fail(`generate-license-file failed (${label}, exit ${glf.status})\n${glf.stderr}`)
  if (glf.stderr.trim() !== '') process.stderr.write(glf.stderr)
  // A package whose license text was not found leaves only a warning and drops out of the output (exit code 0) — a silent omission, so it is raised as a failure.
  if (glf.stderr.includes('Unable to determine license content')) {
    fail(`generate-license-file could not find a license for some packages of ${label} (warnings above) — supply it with a replace in scripts/licenses/glf.jsonc`)
  }

  let npmText = readFileSync(npmTxt, 'utf8')
  if (!npmText.startsWith(GLF_CREDIT + '\n') || !npmText.endsWith(GLF_CREDIT)) {
    fail(`the generate-license-file output format differs from what is expected — if the format of ${GLF_VERSION} changed, look again at the splitting below first`)
  }
  npmText = npmText.slice(GLF_CREDIT.length + 1, -GLF_CREDIT.length)

  const packages = new Map()
  const blocks = npmText.split('\n-----------\n').filter((b) => b.trim() !== '')
  for (const block of blocks) {
    const start = block.indexOf('the following license:\n\n')
    // The package list is read only before the text — license text also has lines starting with ` - ` (clause lists).
    const listed = start < 0 ? [] : [...block.slice(0, start).matchAll(/^ - (.+)$/gm)].map((m) => m[1])
    if (listed.length === 0) fail(`could not read a group of the generate-license-file output (${label}):\n${block.slice(0, 300)}`)
    listed.forEach((p) => packages.set(p, null))
    checkNpmBlock(listed, block.slice(start + 'the following license:\n\n'.length))
  }

  walk(join(root, 'node_modules'))

  // The groups above are only the packages the tool shipped — we cannot see what the tool left out. generate-license-file 4.2.5 skips packages marked peer
  //   before recording · traversing (resolveNpmDependencies in the installed dist), and also drops a package whose text it could not find with only a warning. So
  //   we count the production dependency set separately from package-lock.json and compare — dropping only `dev` (peer is included), and optional
  //   dependencies not installed (binary packages for other OSes, or every optional one of an adapter installed with omit_optional) are dropped because they are not on disk. Name = the entry's `name` (for a package installed under an alias, write
  //   the real name here — the tool also ships under the real name), otherwise what follows the last `node_modules/` in the path (nested · scope included).
  const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'))
  const lockPackages = new Map()
  for (const [path, entry] of Object.entries(lock.packages ?? {})) {
    if (path === '' || entry.dev) continue
    if (!existsSync(join(root, path, 'package.json'))) {
      if (entry.optional || entry.devOptional) continue
      fail(`production dependency ${path} of ${label}'s package-lock.json is not installed — run \`npm ci\` first`)
    }
    const name = entry.name ?? path.slice(path.lastIndexOf('node_modules/') + 'node_modules/'.length)
    lockPackages.set(`${name}@${entry.version}`, { path, peer: !!entry.peer })
    allLockPackages.add(`${name}@${entry.version}`)
  }
  for (const [p, { path }] of lockPackages) {
    if (packages.has(p)) packages.set(p, join(root, path))
    const manifest = join(root, path, 'package.json')
    const lic = declaredLicense(JSON.parse(readFileSync(manifest, 'utf8')))
    const first = shippedLicenses.get(p)
    if (first === undefined) shippedLicenses.set(p, { lic, manifest })
    else if (first.lic !== lic) npmLicenseConflicts.push(`  ${p}: ${JSON.stringify(first.lic)} (${first.manifest}) and ${JSON.stringify(lic)} (${manifest})`)
    npmLicenses.set(p, first?.lic ?? lic)
  }

  // A production dependency reached only through peer is not seen by the tool at all, so the replace in glf.jsonc is useless too — it is shipped directly here. Text =
  //   that file if glf.jsonc has a replace for that name@version, otherwise all the license full-text files in the package folder (file name · content
  //   decision is the same as the Rust side) · notices = the notice files in the same folder. It goes through the same shape · the same checks as the groups the tool shipped.
  const peerFallback = []
  for (const [p, { path, peer }] of [...lockPackages].sort((a, b) => a[0].localeCompare(b[0]))) {
    if (packages.has(p)) continue
    if (!peer) {
      missingFromNotice.push(`  ${label}: ${p}`)
      continue
    }
    const dir = join(root, path)
    let license
    if (glfReplace[p]) {
      license = normalize(readFileSync(join(CONFIG_DIR, glfReplace[p]), 'utf8'))
    } else {
      const files = readLicenseFiles(dir).filter((f) => f.ids.length > 0)
      if (files.length === 0) {
        fail(`production dependency ${p} of ${label}, reached only as a peer, has no full license text file — put the upstream text in scripts/licenses/npm/ and hook it in the replace of glf.jsonc under the key "${p}" (for this package the generator script, not the tool, reads that key and carries it)`)
      }
      license = files.map((f) => f.text).join('\n\n')
      checkCoverage(p, [...new Set(files.flatMap((f) => f.ids))], `license files of ${path}`)
    }
    const notices = readdirSync(dir, { withFileTypes: true })
      .filter((e) => e.isFile() && /^notice($|[-.])/i.test(e.name))
      .map((e) => normalize(readFileSync(join(dir, e.name), 'utf8')))
    const tail = license + (notices.length > 0 ? `\n\nWith the following notices:\n\n${notices.join('\n')}` : '')
    checkNpmBlock([p], tail)
    packages.set(p, dir)
    peerFallback.push(`The following npm package may be included in this product:\n\n - ${p}\n\nThis package contains the following license:\n\n${tail}\n\n-----------\n\n`)
  }
  for (const p of [...packages.keys()].filter((p) => !lockPackages.has(p)).sort()) {
    note(`a package in the notice of ${label} but not among the production dependencies of its package-lock.json: ${p}`)
  }
  return { label, text: npmText + peerFallback.join(''), packages }
}

const appNpm = npmTree(ROOT, 'the app')

// ── Part 3. Hand-managed bundled-item notices (licenses/extra/*.txt) ───────────────────────────────────

const EXTRA_DIR = join(CONFIG_DIR, 'extra')
const extras = []
for (const file of existsSync(EXTRA_DIR) ? readdirSync(EXTRA_DIR).filter((f) => f.endsWith('.txt')).sort() : []) {
  const { ties, text } = readHandFile(join(EXTRA_DIR, file))
  for (const tie of ties) {
    if (!rustCrates.has(tie)) {
      fail(`licenses/extra/${file}: the crate it is bound to (${tie}) is not in the shipped graph at that version — if the version changed, recheck the bundled material and the notice and fix that line`)
    }
  }
  if (placeholderIn(text)) fail(`licenses/extra/${file} still has a standard text placeholder: ${placeholderIn(text)}`)
  extras.push(text)
}

// ── Part 4. The built-in runtime bundle (ADR-0516 decision 12) ──────────────────────────────────────

// The keys this generator reads from the builder's bundle.toml (the agent crate's `runtime::bundle` is canonical): [node] version and
//   file, and per [[adapters]] table plugin, adapter and archive — '/'-separated paths relative to the bundle folder. Only
//   `key = "string"` lines are read; the builder writes nothing else that this needs.
function readBundleManifest(dir) {
  const path = join(dir, 'bundle.toml')
  if (!existsSync(path)) fail(`no bundle.toml in ${dir} — pass the runtime-bundle builder's output folder`)
  const manifest = { node: {}, adapters: [] }
  let table = null
  for (const line of readFileSync(path, 'utf8').split(/\r?\n/)) {
    const header = line.match(/^\s*(\[\[?)\s*([\w.-]+)\s*\]\]?\s*$/)
    if (header) {
      table = header[1] === '[[' && header[2] === 'adapters' ? {} : header[2] === 'node' ? manifest.node : null
      if (header[1] === '[[' && table) manifest.adapters.push(table)
      continue
    }
    const pair = line.match(/^\s*([\w-]+)\s*=\s*("(?:[^"\\]|\\.)*")\s*$/)
    if (pair && table) table[pair[1]] = JSON.parse(pair[2])
  }
  if (!manifest.node.file || !manifest.node.version) fail(`${path} has no [node] version and file`)
  if (manifest.adapters.length === 0 || manifest.adapters.some((a) => !a.plugin || !a.adapter || !a.archive)) {
    fail(`${path} has no adapters, or one without plugin, adapter and archive`)
  }
  return manifest
}

// A path from an archive or the manifest as its parts under a folder — refused if it would leave that folder.
function insideParts(name, what) {
  const parts = name.split('/').filter((p) => p !== '' && p !== '.')
  if (isAbsolute(name) || /^[a-zA-Z]:/.test(name) || name.includes('\\') || parts.some((p) => p === '..') || parts.length === 0) {
    fail(`${what}: the entry ${JSON.stringify(name)} would leave its folder`)
  }
  return parts
}

// The entries of a tar (ustar, with GNU long names and pax paths) as { name, type, body } — type '0' a file, '5' a folder, others as given.
function* tarEntries(data, what) {
  let off = 0
  let longName = null
  while (off + 512 <= data.length) {
    const h = data.subarray(off, off + 512)
    if (h.every((b) => b === 0)) return
    const field = (at, len) => {
      const b = h.subarray(at, at + len)
      const end = b.indexOf(0)
      return b.subarray(0, end < 0 ? len : end).toString('utf8')
    }
    const size = parseInt(field(124, 12).trim() || '0', 8)
    if (!Number.isFinite(size) || off + 512 + size > data.length) fail(`${what}: a damaged tar header`)
    const type = h[156] === 0 ? '0' : String.fromCharCode(h[156])
    const body = data.subarray(off + 512, off + 512 + size)
    off += 512 + Math.ceil(size / 512) * 512
    if (type === 'L') {
      longName = body.toString('utf8').replace(/\0+$/, '')
      continue
    }
    if (type === 'x') {
      const path = body.toString('utf8').match(/(?:^|\n)\d+ path=([^\n]*)\n/)
      if (path) longName = path[1]
      continue
    }
    if (type === 'g') continue
    // The name prefix only under the POSIX magic "ustar\0"; a GNU header ("ustar  ") keeps other fields there.
    const prefix = h.subarray(257, 263).toString('latin1') === 'ustar\0' ? field(345, 155) : ''
    const name = longName ?? (prefix ? `${prefix}/${field(0, 100)}` : field(0, 100))
    longName = null
    yield { name, type, body }
  }
}

// Unpacks a tar.gz under `dest` — files and folders only: links and other entries carry no license text.
function extractTarGz(archive, dest) {
  for (const { name, type, body } of tarEntries(gunzipSync(readFileSync(archive)), archive)) {
    const target = join(dest, ...insideParts(name, archive))
    if (type === '5') {
      mkdirSync(target, { recursive: true })
    } else if (type === '0' || type === '7') {
      mkdirSync(dirname(target), { recursive: true })
      writeFileSync(target, body)
    }
  }
}

// The text of the one entry of a zip or tar.gz archive whose name `pick` accepts.
function archiveEntryText(archive, pick) {
  const data = readFileSync(archive)
  if (archive.endsWith('.tar.gz')) {
    for (const { name, type, body } of tarEntries(gunzipSync(data), archive)) if (type === '0' && pick(name)) return body.toString('utf8')
    fail(`${archive}: no such entry`)
  }
  // zip: the central directory from the end record (no zip64 — the pinned archives are far below its limits).
  let end = -1
  for (let i = data.length - 22; i >= Math.max(0, data.length - 22 - 0xffff); i--) {
    if (data.readUInt32LE(i) === 0x06054b50) {
      end = i
      break
    }
  }
  if (end < 0) fail(`${archive}: not a zip archive`)
  let at = data.readUInt32LE(end + 16)
  for (let n = data.readUInt16LE(end + 10); n > 0; n--) {
    if (data.readUInt32LE(at) !== 0x02014b50) fail(`${archive}: a damaged zip directory`)
    const method = data.readUInt16LE(at + 10)
    const packed = data.readUInt32LE(at + 20)
    const nameLen = data.readUInt16LE(at + 28)
    const local = data.readUInt32LE(at + 42)
    const name = data.toString('utf8', at + 46, at + 46 + nameLen)
    at += 46 + nameLen + data.readUInt16LE(at + 30) + data.readUInt16LE(at + 32)
    if (!pick(name)) continue
    const start = local + 30 + data.readUInt16LE(local + 26) + data.readUInt16LE(local + 28)
    const raw = data.subarray(start, start + packed)
    if (method === 0) return raw.toString('utf8')
    if (method === 8) return inflateRawSync(raw).toString('utf8')
    fail(`${archive}: ${name} uses zip method ${method}`)
  }
  fail(`${archive}: no such entry`)
}

const bundle = readBundleManifest(BUNDLE)
// Node.js's LICENSE (Node itself and the components it bundles), from the archive the release ships — its single top folder's LICENSE.
const nodeLicense = normalize(
  archiveEntryText(join(BUNDLE, ...insideParts(bundle.node.file, 'bundle.toml')), (name) => /^[^/]+\/LICENSE$/.test(name)),
)
if (!/node\.js is licensed for use as follows/i.test(nodeLicense)) fail(`the LICENSE in ${bundle.node.file} is not Node.js's license text`)

// Each bundled adapter's install folder, unpacked from its archive (top folder = the install folder's name) and read as an npm tree.
const adapterNpm = []
for (const adapter of bundle.adapters) {
  const dest = join(work, 'bundle', adapter.plugin, adapter.adapter)
  extractTarGz(join(BUNDLE, ...insideParts(adapter.archive, 'bundle.toml')), dest)
  const tops = readdirSync(dest)
  if (tops.length !== 1) fail(`${adapter.archive}: not a single top folder`)
  adapterNpm.push({ adapter, ...npmTree(join(dest, tops[0]), `the bundled adapter ${adapter.plugin}/${adapter.adapter}`) })
}

// ADR-0516 decision 12: a bundled package whose license field is not an SPDX expression passes only through a named entry, keyed by
//   name@version with the exact field text, so a version bump fails until the entry is checked again. The entry allows the package, ships
//   its LICENSE.md verbatim as its text — the tool, told "SEE LICENSE IN README.md", ships the whole README instead, so that group's
//   text is replaced — and adds, as its notice, the paragraph of its README that names the Commercial Terms of Service. Any other
//   non-SPDX field still fails the allow decision below.
const NAMED_LICENSES = new Map([
  ['@anthropic-ai/claude-agent-sdk@0.3.333', { field: 'SEE LICENSE IN README.md', section: '### Privacy safeguards', names: 'Commercial Terms' }],
])
const namedNotices = new Map()
for (const [p, entry] of NAMED_LICENSES) {
  const trees = adapterNpm.filter((t) => t.packages.has(p))
  if (trees.length === 0) fail(`the named license entry ${p} matches no bundled package — the version changed or it dropped out; check the new version's terms and fix the entry`)
  if (npmLicenses.get(p) !== entry.field) fail(`${p}: its license field is ${JSON.stringify(npmLicenses.get(p))}, not the named entry's ${JSON.stringify(entry.field)} — check its terms again`)
  // Every tree that ships it gets its text replaced and the notice added.
  for (const tree of trees) {
    const dir = tree.packages.get(p)
    if (!existsSync(join(dir, 'LICENSE.md'))) fail(`${p} has no LICENSE.md — check its terms again`)
    const licenseMd = normalize(readFileSync(join(dir, 'LICENSE.md'), 'utf8'))
    const marker = 'the following license:\n\n'
    const groups = tree.text.split('\n-----------\n')
    const own = groups.findIndex((g) => g.includes(marker) && [...g.slice(0, g.indexOf(marker)).matchAll(/^ - (.+)$/gm)].map((m) => m[1]).join('\n') === p)
    if (own < 0) fail(`${p}: no group of its own in the generate-license-file output of ${tree.label}`)
    const group = groups[own]
    const notices = group.indexOf('\n\nWith the following notices:', group.indexOf(marker))
    groups[own] = group.slice(0, group.indexOf(marker) + marker.length) + licenseMd + (notices < 0 ? '\n' : group.slice(notices))
    checkNpmBlock([p], licenseMd)
    tree.text = groups.join('\n-----------\n')
    const readme = existsSync(join(dir, 'README.md')) ? readFileSync(join(dir, 'README.md'), 'utf8').replace(/\r\n?/g, '\n') : ''
    const lines = readme.split('\n')
    const start = lines.findIndex((l) => l.trim() === entry.section)
    const end = start < 0 ? -1 : lines.findIndex((l, i) => i > start && /^#/.test(l))
    const paragraphs = start < 0 ? [] : lines.slice(start + 1, end < 0 ? undefined : end).join('\n').split(/\n\s*\n/).map((s) => s.trim()).filter((s) => s !== '')
    const paragraph = paragraphs.at(-1)
    if (!paragraph || !paragraph.includes(entry.names)) {
      fail(`${p}: the README paragraph under "${entry.section}" that names the ${entry.names} was not found — check its terms again`)
    }
    namedNotices.set(tree.label, [...(namedNotices.get(tree.label) ?? []), { p, field: entry.field, paragraph: normalize(paragraph) }])
  }
}

// ── The npm checks over every tree (Part 2 and Part 4) ──

if (npmLicenseConflicts.length > 0) {
  fail(`shipped installs of one name@version declare different licenses — check why they differ:\n${npmLicenseConflicts.join('\n')}`)
}

// The replace key is the exact name@version (glf.jsonc preamble). It is decided before the 「not text」 · placeholder checks below — if the key
//   diverges the tool cannot supply the text for that package and those checks blow up too, but the place to fix is the key (the 「package with no license found」
//   check right after the tool runs is even earlier than this, already done above). If no tree's production dependencies have such a name@version = the version changed or
//   the package dropped out so that text is used nowhere — a signal to re-check the new version's text, so it is raised as a failure.
const badReplaceKeys = Object.keys(glfReplace)
  .filter((k) => !/^@?[^@]+@[^@]+$/.test(k) || !allLockPackages.has(k))
  .map((k) => `  ${k}${/^@?[^@]+@[^@]+$/.test(k) ? ' — this version is not among the installed production dependencies' : ' — the key has no version'}`)
if (badReplaceKeys.length > 0) {
  fail(`replace keys in scripts/licenses/glf.jsonc diverge from what is installed — recheck that version's text and fix or delete the key:\n${badReplaceKeys.join('\n')}`)
}
for (const [k, file] of Object.entries(glfReplace)) {
  checkCoverage(k, classify(normalize(readFileSync(join(CONFIG_DIR, file), 'utf8'))), `glf.jsonc → ${file}`)
}
if (uncovered.length > 0) {
  fail(`a hand-supplied text does not cover the license the package declares — supply the full text file of that license:\n${uncovered.join('\n')}`)
}
if (missingFromNotice.length > 0) {
  fail(
    `some production dependencies of a package-lock.json are not in the notice (the tool skipped them). node_modules may have diverged from package-lock.json ` +
      `(a stale install), or they may be packages installed via a link · junction — reinstall with \`npm ci\` first and run again:\n${missingFromNotice.join('\n')}`,
  )
}
if (badBodies.length > 0) {
  fail(`some packages carry something that is not a license text — supply it with a replace in scripts/licenses/glf.jsonc:\n${badBodies.join('\n')}`)
}
if (npmPlaceholders.length > 0) {
  fail(`some npm texts still have a standard text placeholder (the copyright line is empty):\n${npmPlaceholders.join('\n')}`)
}

// The npm-side tool has no allow list — each shipped package's declared license (npmLicenses above) is decided with the accepted of about.toml.
const npmRejected = []
for (const tree of [appNpm, ...adapterNpm]) {
  for (const p of [...tree.packages.keys()].sort()) {
    const lic = npmLicenses.get(p)
    if (lic === undefined) npmRejected.push(`  ${p}: could not find package.json in node_modules (${tree.label})`)
    else if (!lic) npmRejected.push(`  ${p}: there is no license field (${tree.label})`)
    else if (satisfies(lic) !== true && NAMED_LICENSES.get(p)?.field !== lic) npmRejected.push(`  ${p}: ${lic} (${tree.label})`)
  }
}
if (npmRejected.length > 0) {
  fail(
    `some npm packages have a license outside the allowlist (about.toml accepted) — do not add GPL · LGPL · AGPL; first report the path ` +
      `that dragged them in (\`npm ls --omit=dev <package>\`):\n${npmRejected.join('\n')}`,
  )
}

const bundleOut = [
  RULE, `Node.js ${bundle.node.version} - its LICENSE (Node.js and the third-party components it bundles)`, RULE, '',
  nodeLicense, '',
]
for (const tree of adapterNpm) {
  bundleOut.push(RULE, `npm packages of the bundled agent adapter ${tree.adapter.plugin}/${tree.adapter.adapter} (${tree.packages.size})`, RULE, '')
  bundleOut.push(normalize(tree.text), '')
  for (const n of namedNotices.get(tree.label) ?? []) {
    bundleOut.push(THIN_RULE, '', `Additional notice of ${n.p} (license field: "${n.field}"), from its README.md:`, '', n.paragraph, '')
  }
}
const adapterPackages = adapterNpm.reduce((sum, t) => sum + t.packages.size, 0)

// ── Merging ───────────────────────────────────────────────────────────────────────────────────

const now = new Date()
const date = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, '0')).join('-')

const out = [
  'THIRD-PARTY SOFTWARE NOTICES',
  '============================',
  '',
  'This software includes the following third-party components. Their license',
  'texts and notices are reproduced below.',
  '',
  `Generated on ${date} with cargo-about ${CARGO_ABOUT_VERSION} (Rust crates) and`,
  `generate-license-file ${GLF_VERSION} (npm packages); Part 3 is maintained by hand; Part 4 is read from`,
  'the built-in runtime the release ships in its runtime/ folder.',
  'Entries marked "synthesized" show the standard license text because the',
  'published package contains no license file.',
  'Source code of each package is available from its registry:',
  'https://crates.io/crates/<name>/<version> and https://www.npmjs.com/package/<name>/v/<version>.',
  '',
  `  Part 1. Rust crates (${rustCrates.size})`,
  `  Part 2. npm packages (${appNpm.packages.size})`,
  `  Part 3. Other bundled components (${extras.length})`,
  `  Part 4. Built-in runtime: Node.js ${bundle.node.version} and the npm packages of ${adapterNpm.length} agent adapter(s) (${adapterPackages})`,
  '',
  '',
  PART_RULE, 'Part 1. Rust crates', PART_RULE, '',
  ...rustOut,
  '',
  PART_RULE, 'Part 2. npm packages', PART_RULE, '',
  normalize(appNpm.text),
  '',
  '',
  PART_RULE, 'Part 3. Other bundled components', PART_RULE, '',
  extras.join(`\n\n${RULE}\n\n`),
  '',
  '',
  PART_RULE, 'Part 4. Built-in runtime (Node.js and the agent adapters in runtime/)', PART_RULE, '',
  ...bundleOut,
].join('\n')

// Written with CRLF — it is a Windows distribution (by Notepad's convention).
mkdirSync(dirname(OUTPUT), { recursive: true })
writeFileSync(OUTPUT, out.replace(/\n/g, '\r\n'))
const synthesizedCount = records.filter((r) => r.synthesized).length
note(
  `done — Rust crates ${rustCrates.size} (text fixes ${fixes.file} · via an alternative license ${fixes.switched} · replacement files ${fixes.replaced} · standard text ${synthesizedCount}) · ` +
    `npm packages ${appNpm.packages.size} · Rust notice files ${rustNotices.length} · bundled material ${extras.length} · ` +
    `bundled runtime: Node.js ${bundle.node.version} and ${adapterPackages} adapter npm packages → ${OUTPUT}`,
)
