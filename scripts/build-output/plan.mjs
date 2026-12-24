// ADR-0543: what a cleaning of `target/debug` removes — paths relative to it, taken from its listing. It reads Cargo internals (the
//   unit folders, the fingerprint files): a layout it does not recognise means nothing is removed, and an unknown entry stays.
import path from 'node:path'

import { realFolder } from './disk.mjs'
import { isUnitHash } from './record.mjs'

// An incremental session starts between a unit's start and its end; the times come from different calls.
const SLACK_MS = 50

export function planCleaning({ files, root, records, since }) {
  const nothing = (why) => ({ why, kept: 0, units: [], incremental: [] })
  const debug = realFolder(files, root, 'target', 'debug')
  const build = debug && realFolder(files, debug, 'build')
  if (!build) return nothing('target/debug/build is not a real folder of this worktree')
  if (records.length === 0) return nothing('no record')
  const units = readUnits(files, build)
  if (![...units.values()].some((u) => u.fingerprints.length > 0)) return nothing('no unit folder of the known shape')

  const recorded = records.flatMap((r) => r.units).filter((id) => units.has(id))
  const compiledSince = [...units.values()].filter((u) => u.start > since).map((u) => u.id)
  const keep = withDependencies(files, units, [...recorded, ...compiledSince])
  if (keep === null) return nothing('no dependency in the fingerprint files leads to a unit folder')
  return {
    kept: keep.size,
    units: [...units.keys()].filter((id) => !keep.has(id)).map((id) => `build/${id}`),
    incremental: unownedIncremental(files, debug, units, keep, since),
  }
}

/** Units by `<package>/<hash>`. A folder of another shape is left out, and so never removed. */
function readUnits(files, build) {
  const units = new Map()
  for (const pkg of files.list(build)) {
    if (pkg.kind !== 'dir') continue
    for (const hash of files.list(path.join(build, pkg.name))) {
      if (hash.kind !== 'dir' || !isUnitHash(hash.name)) continue
      const id = `${pkg.name}/${hash.name}`
      const unit = readUnit(files, path.join(build, pkg.name, hash.name))
      if (unit) units.set(id, { id, ...unit })
    }
  }
  return units
}

function readUnit(files, dir) {
  const entries = files.list(dir)
  if (entries.some((e) => e.name === 'fingerprint' && e.kind === 'dir')) {
    const home = path.join(dir, 'fingerprint')
    const fingerprints = files
      .list(home)
      .filter((e) => e.kind === 'file' && e.name.endsWith('.json'))
      .map((e) => path.join(home, e.name.slice(0, -'.json'.length)))
    const started =
      files.mtime(path.join(home, 'invoked.timestamp')) ??
      files.mtime(path.join(dir, 'run', 'invoked.timestamp')) ?? // a build script's run
      files.mtime(home)
    return { fingerprints, start: started, end: Math.max(0, ...fingerprints.map((f) => files.mtime(f) ?? 0)) }
  }
  const out = path.join(dir, 'out')
  const isDoctest = entries.length === 1 && entries[0].name === 'out' && entries[0].kind === 'dir' && files.list(out).length === 0
  return isDoctest ? { fingerprints: [], start: files.mtime(out), end: 0 } : null
}

/** `ids` and all they depend on, or null when the fingerprint files name dependencies and not one of them is found. */
function withDependencies(files, units, ids) {
  // A unit's fingerprint file holds its hash; its dependents' .json files name that hash as a number.
  const byFingerprint = new Map()
  for (const unit of units.values()) for (const f of unit.fingerprints) byFingerprint.set(files.read(f), unit.id)
  const keep = new Set(ids)
  let named = 0
  let found = 0
  for (const id of keep) {
    for (const f of units.get(id).fingerprints) {
      for (const hash of dependencyHashes(files.read(`${f}.json`))) {
        named++
        const dependency = byFingerprint.get(hash)
        if (dependency === undefined) continue // compiled again since, or removed by hand
        found++
        keep.add(dependency)
      }
    }
  }
  return named > 0 && found === 0 ? null : keep
}

function dependencyHashes(json) {
  // u64 numbers: a double would round them, so their source text is taken.
  const { deps } = JSON.parse(json, (_key, value, context) => (typeof value === 'number' ? context.source : value))
  return deps.map(([, , , hash]) => {
    const bytes = Buffer.alloc(8)
    bytes.writeBigUInt64LE(BigInt(hash))
    return bytes.toString('hex')
  })
}

/** The name of an incremental folder holds no unit hash. Candidate owners = units with its crate name that were being compiled when
 *  its last session began; it stays when one of them stays, or when that session is newer than the last cleaning. */
function unownedIncremental(files, debug, units, keep, since) {
  const home = realFolder(files, debug, 'incremental')
  if (!home) return []
  const crates = [...units.values()].map((unit) => ({
    unit,
    names: unit.fingerprints.map((f) => path.basename(f).replaceAll('-', '_')),
  }))
  const unowned = []
  for (const folder of files.list(home)) {
    const crate = folder.kind === 'dir' ? /^(.+)-[0-9a-z]+$/.exec(folder.name)?.[1] : undefined
    if (crate === undefined) continue
    const sessions = files
      .list(path.join(home, folder.name))
      .filter((e) => e.kind === 'file' && /^s-.*\.lock$/.test(e.name))
      .map((e) => files.mtime(path.join(home, folder.name, e.name)) ?? 0)
    if (sessions.length === 0) continue
    const last = Math.max(...sessions)
    const isOwner = ({ unit, names }) =>
      names.some((n) => n === crate || n.endsWith(`_${crate}`)) &&
      last >= unit.start - SLACK_MS &&
      (last <= unit.end + SLACK_MS || unit.end < unit.start) // the second = a compile that did not finish
    const isKept = last > since || crates.some((c) => keep.has(c.unit.id) && isOwner(c))
    if (!isKept) unowned.push(`incremental/${folder.name}`)
  }
  return unowned
}
