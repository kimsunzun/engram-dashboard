// The library screens' daemon reads — the one file that imports TanStack Query (TRD S25 T1); everything else reaches the cache
//   through the hooks and `invalidateLibrary` below, which carry no TanStack type. Each read is one typed bus command
//   (`agentClient.busCommand`). Defaults: a local bus read needs no network, so `networkMode: 'always'`; no retry (a refusal is
//   an answer); no refetch on window focus or browser reconnect — re-fetching is explicit (`useLibraryTriggers`, R19 · ADR-0426).
// ADR-0426

import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider, useQuery, type UseQueryResult } from '@tanstack/react-query'

import { agentClient } from '../../api/clientFactory'
import type { BusCommands } from '../../api/agentClient'
import type {
  LibraryFoldersOk,
  LibraryKind,
  LibraryListOk,
  LibraryReadOk,
  LibraryStatusOk,
} from '../../api/busTypes'

const libraryQueryClient = new QueryClient({
  defaultOptions: {
    queries: { networkMode: 'always', retry: false, refetchOnWindowFocus: false, refetchOnReconnect: false },
  },
})

/** Wraps a library screen — every hook below reads the one cache it provides. */
export function LibraryQueryProvider({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={libraryQueryClient}>{children}</QueryClientProvider>
}

/** One read's state. `error` = the bus refusal (`BusCommandError`) or the transport failure; the last data stays while it re-fetches. */
export interface LibraryQuery<T> {
  data: T | undefined
  error: Error | null
  /** No data yet (first fetch running, or disabled). */
  isPending: boolean
  /** A fetch is running — the first or a re-fetch. */
  isFetching: boolean
}

const ROOT = 'library'

function view<T>(q: UseQueryResult<T, Error>): LibraryQuery<T> {
  return { data: q.data, error: q.error, isPending: q.isPending, isFetching: q.isFetching }
}

function useBus<N extends keyof BusCommands>(
  key: readonly unknown[],
  name: N,
  args: BusCommands[N]['args'],
  enabled = true,
): LibraryQuery<BusCommands[N]['ok']> {
  return view(useQuery({ queryKey: [ROOT, ...key], queryFn: () => agentClient.busCommand(name, args), enabled }))
}

/** `library.status` — the mounts with their state, `root_generation`, the daemon id. */
export function useLibraryStatus(): LibraryQuery<LibraryStatusOk> {
  return useBus(['status'], 'library.status', {})
}

/** `library.folders` — every folder of the library, flat (skill / hook flags, mount states). */
export function useLibraryFolders(): LibraryQuery<LibraryFoldersOk> {
  return useBus(['folders'], 'library.folders', {})
}

/**
 * `library.list` — `folder` (`null` = the top), searched by `query` over it and its subfolders when given, narrowed to `kinds`
 * when given (`SkillFile` / `HookFile` match only themselves — the caller sends them beside `Skill` / `Hook`).
 */
export function useLibraryList(
  folder: string | null,
  query: string | null,
  kinds: readonly LibraryKind[] | null,
): LibraryQuery<LibraryListOk> {
  return useBus(['list', folder, query, kinds], 'library.list', { folder, query, kinds: kinds ? [...kinds] : null })
}

/** `library.read {path, text: true}` — one item with its references and its file text; `null` = nothing to read (no fetch). */
export function useLibraryRead(path: string | null): LibraryQuery<LibraryReadOk> {
  return useBus(['read', path], 'library.read', { path: path ?? '', text: true }, path !== null)
}

/** Marks every library read stale and re-fetches the ones a screen shows. */
export function invalidateLibrary(): Promise<void> {
  return libraryQueryClient.invalidateQueries({ queryKey: [ROOT] })
}

/** Tests only: drop every cached read. */
export function clearLibraryQueriesForTest(): void {
  libraryQueryClient.clear()
}
