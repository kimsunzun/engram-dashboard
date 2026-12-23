// The parts of a cleaning that clean.ps1 asks for. One JSON line on stdout, errors on stderr with exit 1.
//   node cli.mjs real-path <folder>         { path } without junctions and subst drives
//   node cli.mjs plan <worktree> [--force]   under Cargo's locks: { leave } or the plan (plan.mjs) with the records to drop;
//                                            --force = also when the last cleaning is less than a day old
//   node cli.mjs empty-trash <worktree>      deletes what clean.ps1 moved out: { left } = folders that could not be deleted
import fs from 'node:fs'
import { rm } from 'node:fs/promises'
import path from 'node:path'

import { disk, realFolder } from './disk.mjs'
import { planCleaning } from './plan.mjs'
import { STATE_DIR, isCleaningDue, lastCleaning, readRecords } from './record.mjs'

function plan(root, force) {
  const state = path.join(root, 'target', 'debug', STATE_DIR)
  const now = Date.now()
  const since = lastCleaning(disk, state)
  if (since === null) return { leave: 'no cleaning time on file' }
  if (!force && !isCleaningDue(since, now)) return { leave: 'cleaned less than a day ago' }
  const { live, gone } = readRecords(disk, state, now)
  const { why, ...planned } = planCleaning({ files: disk, root, records: live, since })
  return why === undefined ? { ...planned, records: gone } : { leave: `nothing removed: ${why}` }
}

async function emptyTrash(root) {
  const trash = realFolder(disk, root, 'target', 'debug', STATE_DIR, 'trash')
  let left = 0
  for (const cleaning of trash ? disk.list(trash) : []) {
    if (cleaning.kind !== 'dir') continue // not from clean.ps1
    const home = path.join(trash, cleaning.name)
    for (const folder of disk.list(home)) {
      // A link inside is removed as a link: rm follows none, at any depth.
      await rm(path.join(home, folder.name), { recursive: true, force: true }).catch(() => left++)
    }
    if (disk.list(home).length === 0) await rm(home, { recursive: true })
  }
  return { left }
}

const [command, root, option] = process.argv.slice(2)
if (command === 'real-path') console.log(JSON.stringify({ path: fs.realpathSync.native(root) }))
else if (command === 'plan') console.log(JSON.stringify(plan(root, option === '--force')))
else if (command === 'empty-trash') console.log(JSON.stringify(await emptyTrash(root)))
else throw new Error(`unknown command: ${command}`)
