// @vitest-environment node
import ts from 'typescript'
import { describe, expect, it, vi } from 'vitest'

vi.mock('./clientFactory', () => ({ agentClient: {} }))

import { BusCommandError } from './agentClient'
import { folderRefusal, type HostFolderRow, type HostFoldersOk } from './hostFolders'

const source = ts.sys.readFile(`${ts.sys.getCurrentDirectory()}/crates/engram-dashboard-daemon/src/host_folders.rs`) ?? ''

/** The field names between `start` and the closing brace of its block. */
function fields(start: string): string[] {
  const at = source.indexOf(start)
  if (at < 0) throw new Error(`no ${start}`)
  const body = source.slice(at + start.length, source.indexOf('}', at))
  return [...body.matchAll(/^\s*(\w+): /gm)].map(m => m[1])
}

describe('the types of host.folders', () => {
  it('have the fields the daemon declares', () => {
    const row: HostFolderRow = { name: '', path: '', hidden: false }
    const ok: HostFoldersOk = { path: '', display: '', parent: null, entries: [], truncated: false, unspellable: 0 }
    expect(fields('struct HostFolderRow {')).toEqual(Object.keys(row))
    expect(fields('-> ok HostFoldersOk {')).toEqual(Object.keys(ok))
    expect(fields('args HostFoldersArgs {')).toEqual(['path'])
  })
})

describe('folderRefusal', () => {
  it('reads every reason the daemon gives', () => {
    const given = new Set([...source.matchAll(/ErrorCode::\w+,\s*"(\w+)"/g)].map(m => m[1]))
    expect(given.size).toBeGreaterThan(3)
    for (const reason of given) expect(folderRefusal(new BusCommandError({ code: 'CONFLICT', args: { reason } }))).toBe(reason)
  })

  it('a bad path has its own word, and what it does not know is "other"', () => {
    expect(folderRefusal(new BusCommandError({ code: 'INVALID_ARGUMENT' }))).toBe('bad_path')
    expect(folderRefusal(new BusCommandError({ code: 'CONFLICT', args: { reason: 'from_a_newer_daemon' } }))).toBe('other')
    expect(folderRefusal(new Error('daemon not connected'))).toBe('other')
  })
})
