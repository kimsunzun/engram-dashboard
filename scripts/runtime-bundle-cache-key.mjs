#!/usr/bin/env node
// scripts/runtime-bundle-cache-key.mjs — the cache key of the runtime-bundle builder's output in push CI (ADR-0516 decision 11).
//
// The key covers everything that can change the bundle: the host lock, the built-in plugin's manifest (its id names the archives),
//   lock and npm pairs, the root Cargo.toml (workspace profile and dependency settings), Cargo.lock, rust-toolchain.toml, and the
//   sources (Cargo.toml, build.rs, src/) of every workspace crate in the builder package's resolved normal-dependency graph — derived from `cargo metadata` here, not a hand list. The runner OS and architecture are the caller's
//   part of the key. Files are taken by their git blob hashes, so the key is of the committed tree (CI checks out exactly that).
// Usage: `node scripts/runtime-bundle-cache-key.mjs` (cwd-independent) → one line, a SHA-256 hex. Exit 1 when cargo or git fails.
import { createHash } from 'node:crypto'
import { dirname, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'

const ROOT = fileURLToPath(new URL('..', import.meta.url))
// The package whose bin is the builder (`runtime-bundle`).
const BUILDER_PACKAGE = 'engram-dashboard-agent'

function run(cmd, args) {
  const r = spawnSync(cmd, args, { cwd: ROOT, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 })
  if (r.error || r.status !== 0) {
    process.stderr.write(`runtime-bundle-cache-key: ${cmd} ${args.join(' ')} failed\n${r.error?.message ?? r.stderr}\n`)
    process.exit(1)
  }
  return r.stdout
}

const meta = JSON.parse(run('cargo', ['metadata', '--format-version', '1', '--locked']))
const members = new Set(meta.workspace_members)
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]))
const builder = meta.packages.find((p) => p.name === BUILDER_PACKAGE && members.has(p.id))
if (!builder) {
  process.stderr.write(`runtime-bundle-cache-key: no workspace package ${BUILDER_PACKAGE}\n`)
  process.exit(1)
}
// Normal dependencies only (`kind` null) — dev and build dependencies do not reach the builder's code.
const reached = new Set()
const stack = [builder.id]
while (stack.length > 0) {
  const id = stack.pop()
  if (reached.has(id)) continue
  reached.add(id)
  for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg)
}
const crateDirs = meta.packages
  .filter((p) => members.has(p.id) && reached.has(p.id))
  .map((p) => relative(ROOT, dirname(p.manifest_path)).replaceAll('\\', '/'))
  .sort()
const paths = [
  'runtime.lock.toml',
  'Cargo.toml',
  'Cargo.lock',
  'rust-toolchain.toml',
  'plugins/builtin-agent-harnesses/plugin.toml',
  'plugins/builtin-agent-harnesses/runtime.lock.toml',
  'plugins/builtin-agent-harnesses/runtime',
  ...crateDirs.flatMap((d) => [`${d}/Cargo.toml`, `${d}/build.rs`, `${d}/src`]),
]
// A path git does not track (a crate without build.rs) adds nothing.
const listing = run('git', ['ls-files', '-s', '--', ...paths])
process.stdout.write(createHash('sha256').update(`${crateDirs.join('\n')}\n${listing}`).digest('hex') + '\n')
