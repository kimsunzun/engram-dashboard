// `host.folders` — the folders of the daemon's PC, one level at a time (`crates/engram-dashboard-daemon/src/host_folders.rs`). ★The PC spells every path★: the page passes one
//   back as it got it and never joins two.
// The daemon crate exports no bindings, so the types are written here; `hostFolders.test.ts` compares their names with the declaration.
// ADR-0553

import { BusCommandError } from './agentClient'
import { agentClient } from './clientFactory'

export interface HostFoldersArgs {
  /** Absolute; absent = where to start (the home folder, then the drives). */
  path?: string
}

export interface HostFolderRow {
  name: string
  path: string
  hidden: boolean
}

export interface HostFoldersOk {
  /** The folder listed; empty for the start list. */
  path: string
  /** `path` for reading, the home folder as `~`. */
  display: string
  /** Absent at a drive's root and for the start list. */
  parent: string | null
  entries: HostFolderRow[]
  truncated: boolean
  /** Folders left out because no path text leads to them. */
  unspellable: number
}

/** Why a folder was not listed — `args.reason` of the refusal; `bad_path` = INVALID_ARGUMENT, `other` = anything else, a lost link included. */
export type FolderRefusal = 'not_found' | 'timed_out' | 'still_waiting' | 'superseded' | 'unreadable' | 'bad_path' | 'other'

const REASONS: readonly string[] = ['not_found', 'timed_out', 'still_waiting', 'superseded', 'unreadable'] satisfies FolderRefusal[]

export function folderRefusal(e: unknown): FolderRefusal {
  if (!(e instanceof BusCommandError)) return 'other'
  if (e.code === 'INVALID_ARGUMENT') return 'bad_path'
  const reason = e.args?.reason
  return typeof reason === 'string' && REASONS.includes(reason) ? (reason as FolderRefusal) : 'other'
}

/** `null` = the start list. */
export function listFolders(path: string | null): Promise<HostFoldersOk> {
  return agentClient.busCommand('host.folders', path === null ? {} : { path })
}
