// The library screens' daemon reads — the one file that imports TanStack Query (TRD S25 T1); everything else reaches the cache
//   through the hooks and `invalidateLibrary` below, which carry no TanStack type. Each read is one typed bus command
//   (`agentClient.busCommand`). Defaults: a local bus read needs no network, so `networkMode: 'always'`; no retry (a refusal is
//   an answer); no refetch on window focus or browser reconnect — re-fetching is explicit (`useLibraryTriggers`, R19 · ADR-0426).
// A change signal never cancels a read in flight (`cancelRefetch: false`); it queues one follow-up read after it instead — TanStack
//   would otherwise join a first read already running, and that read's pre-change answer would clear the staleness.
// ADR-0426

import { useMemo, type ReactNode } from 'react'
import { QueryClient, QueryClientProvider, useQueries, useQuery, type UseQueryResult } from '@tanstack/react-query'

import { agentClient } from '../../api/clientFactory'
import type { BusCommands } from '../../api/agentClient'
import { rereadDrafts } from '../../components/preset/draftSummary'
import { useAgentStore } from '../../store/agentStore'
import type {
  AgentLaunchBlocksOk,
  AgentPresetsOk,
  LibraryFoldersOk,
  LibraryKind,
  LibraryListOk,
  LibraryReadOk,
  LibrarySkillMemberOk,
  LibrarySkillMembersOk,
  LibraryStatusOk,
  PresetHarnessTagsOk,
  PresetCheckArgs,
  PresetCheckOk,
  PresetGetOk,
  PresetPreviewFolderOk,
  SkillMemberRow,
} from '../../api/busTypes'

const libraryQueryClient = new QueryClient({
  defaultOptions: {
    queries: { networkMode: 'always', retry: false, refetchOnWindowFocus: false, refetchOnReconnect: false },
  },
})

/** Wraps a library screen — every hook below reads the one cache it provides. */
export function LibraryQueryProvider({ children }: { children: ReactNode }) {
  // ADR-0554: a hook holds on to the read it began with, also one [`dropLibraryReads`] took out of the cache — what is below starts anew with the daemon.
  const daemon = useAgentStore(s => s.daemon)
  return (
    <QueryClientProvider key={daemon} client={libraryQueryClient}>
      {children}
    </QueryClientProvider>
  )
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

/** What a pane shows of a failed read — the shell rejects a command it could not send with bare text, which reaches `error` as it is. */
export function readErrorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

const ROOT = 'library'

function view<T>(q: UseQueryResult<T, Error>): LibraryQuery<T> {
  return { data: q.data, error: q.error, isPending: q.isPending, isFetching: q.isFetching }
}

/**
 * A read with the instant (`Date.now()` ms) its data was last set — by an answer, also one equal to the last (whose `data` keeps its
 * identity), or by a put; 0 = never — and `errorUpdateCount`, how many of its reads failed (each failed read, a repeat included, adds one).
 */
export type DatedQuery<T> = LibraryQuery<T> & { dataUpdatedAt: number; errorUpdateCount: number }

function dated<T>(q: UseQueryResult<T, Error>): DatedQuery<T> {
  return { ...view(q), dataUpdatedAt: q.dataUpdatedAt, errorUpdateCount: q.errorUpdateCount }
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
 * `enabled` false = no fetch (a search with no term yet).
 */
export function useLibraryList(
  folder: string | null,
  query: string | null,
  kinds: readonly LibraryKind[] | null,
  enabled = true,
): LibraryQuery<LibraryListOk> & {
  /** `data` is the last answer of another search or filter in this folder, kept while this one loads. */
  isPlaceholderData: boolean
  /** Reads this list alone again, unless it is being read. */
  reread(): void
} {
  const q = useQuery({
    queryKey: [ROOT, 'list', folder, query, kinds],
    queryFn: () => agentClient.busCommand('library.list', { folder, query, kinds: kinds ? [...kinds] : null }),
    enabled,
    // A new search term or filter in the same folder keeps the last answer drawn until its own lands (no blank list per key);
    //   another folder starts empty rather than showing the folder left.
    placeholderData: (previous, previousQuery) => (previousQuery?.queryKey[2] === folder ? previous : undefined),
  })
  return {
    ...view(q),
    isPlaceholderData: q.isPlaceholderData,
    reread: () => {
      if (enabled) void q.refetch({ cancelRefetch: false })
    },
  }
}

/** `library.read {path, text: true}` — one item with its references and its file text; `null` = nothing to read (no fetch). */
export function useLibraryRead(path: string | null): LibraryQuery<LibraryReadOk> {
  return useBus(['read', path], 'library.read', { path: path ?? '', text: true }, path !== null)
}

/**
 * `preset.get {path}` — a preset's lists with their state, its problems and how many agents attach it; `null` = no fetch. Keyed by
 * the daemon `library.status` names too, so one daemon's answer never stands for another's (ADR-0525 — a draft is per daemon).
 */
export function usePresetGet(path: string | null): DatedQuery<PresetGetOk> {
  const daemonId = useDaemonId()
  return dated(useQuery({ queryKey: presetKey(path, daemonId), queryFn: () => readPreset(path ?? '', daemonId), enabled: path !== null }))
}

/** The connected daemon's id as `library.status` last said; `null` = not read yet. */
function useDaemonId(): string | null {
  return useLibraryStatus().data?.daemon_id ?? null
}

function presetKey(path: string | null, daemonId: string | null): unknown[] {
  return [ROOT, 'preset', path, daemonId]
}

/** The end of one `preset.get` a watcher took on (`onPresetRead`): its answer or its failure. */
export interface PresetReadEnd {
  done(answer: PresetGetOk): void
  failed(error: unknown): void
}

/** Told when a `preset.get` starts; answers what to tell at its end, `null` = nothing. */
type PresetReadWatcher = (path: string, daemonId: string | null) => PresetReadEnd | null

const presetReadWatchers = new Set<PresetReadWatcher>()

/**
 * Calls `watcher` with the path and the daemon (as keyed) of each `preset.get` this cache starts, and tells the end it answers that
 * read's own answer or failure — the preset editor hands each answer to the shell with what it held at that start. Answers the release.
 */
export function onPresetRead(watcher: PresetReadWatcher): () => void {
  presetReadWatchers.add(watcher)
  return () => presetReadWatchers.delete(watcher)
}

async function readPreset(path: string, daemonId: string | null): Promise<PresetGetOk> {
  const ends: PresetReadEnd[] = []
  for (const watcher of presetReadWatchers) {
    const end = watcher(path, daemonId)
    if (end !== null) ends.push(end)
  }
  let answer: PresetGetOk
  try {
    answer = await agentClient.busCommand('preset.get', { path })
  } catch (e) {
    for (const end of ends) end.failed(e)
    throw e
  }
  for (const end of ends) end.done(answer)
  return answer
}

/**
 * The `usePresetGet` read of each of `paths`, by path, through the same cache: an expanded row draws the same answer, a library
 * change re-reads them, and the last answer stays while a re-read runs. The map is a new one when a read starts or ends (an answer or
 * a failure lands) — not on every render.
 */
export function usePresetGets(paths: readonly string[]): ReadonlyMap<string, LibraryQuery<PresetGetOk>> {
  const daemonId = useDaemonId()
  const results = useQueries({
    queries: paths.map(path => ({ queryKey: presetKey(path, daemonId), queryFn: () => readPreset(path, daemonId) })),
  })
  const landed = results.map(q => `${q.dataUpdatedAt}:${q.errorUpdatedAt}:${q.fetchStatus}`).join('|')
  // eslint-disable-next-line react-hooks/exhaustive-deps -- `landed` stands for `results`, a new array every render
  return useMemo(() => new Map(paths.map((path, i) => [path, view(results[i])])), [paths, landed])
}

/**
 * `preset.check` of a draft — the problems and conflicts a save of it would meet; `null` = no fetch. While a new draft's check
 * runs, the last answer for the same preset stays drawn.
 */
export function usePresetCheck(args: PresetCheckArgs | null): LibraryQuery<PresetCheckOk> {
  return view(
    useQuery({
      queryKey: [ROOT, 'presetCheck', args],
      queryFn: () => agentClient.busCommand('preset.check', args as PresetCheckArgs),
      enabled: args !== null,
      placeholderData: (previous, previousQuery) =>
        (previousQuery?.queryKey[2] as PresetCheckArgs | null | undefined)?.path === args?.path ? previous : undefined,
    }),
  )
}

/** A `preset.check` with `candidates` as it holds now: `failed` = it was refused or did not go through. */
export interface CandidatesCheck {
  answer: PresetCheckOk | null
  failed: Error | null
}

/**
 * `preset.check` with `candidates` — the "+" popover's and ⇐'s dimming; `null` = no fetch. `source` = who asks (⇐'s source row —
 * its number and stamp), part of the key, so a new source never takes another's answer, a failed one included. Nothing holds while the
 * first answer for these candidates and source is asked, nor while one is asked again after a library change or a reconnect (the
 * trigger set re-reads every library query — the old answer is dropped, not shown meanwhile); for new lists with the same candidates and
 * source the last answer holds until the new one lands.
 */
// ADR-0524 d5
export function usePresetCandidates(args: PresetCheckArgs | null, source: string | null = null): CandidatesCheck {
  const q = useQuery({
    queryKey: [ROOT, 'presetCandidates', args, source],
    queryFn: () => agentClient.busCommand('preset.check', args as PresetCheckArgs),
    enabled: args !== null,
    placeholderData: (previous, previousQuery) => {
      const before = previousQuery?.queryKey[2] as PresetCheckArgs | null | undefined
      const same =
        previousQuery?.queryKey[3] === source &&
        before?.path === args?.path &&
        JSON.stringify(before?.candidates) === JSON.stringify(args?.candidates)
      return same ? previous : undefined
    },
  })
  const holds = args !== null && (q.isPlaceholderData || !q.isFetching)
  return { answer: holds && !q.isError ? (q.data ?? null) : null, failed: holds && q.isError ? q.error : null }
}

/** `preset.harnessTags` — the harness ids a preset row's tag may take (the daemon's selectable list). */
export function usePresetHarnessTags(): LibraryQuery<PresetHarnessTagsOk> {
  return useBus(['presetHarnessTags'], 'preset.harnessTags', {})
}

/**
 * `preset.previewFolder {folder}` — what each backend loads from a folder entry (claude's set is a prediction,
 * `PreviewLoadRow.predicted`) and why `preset.add` would refuse it; `null` = no fetch. A folder row's detail card reads it.
 */
export function usePresetPreviewFolder(folder: string | null): LibraryQuery<PresetPreviewFolderOk> {
  return useBus(['previewFolder', folder], 'preset.previewFolder', { folder: folder ?? '' }, folder !== null)
}

/** The `usePresetPreviewFolder` read, run now and through the same cache — the folder section's check before an add. */
export function fetchPresetPreviewFolder(folder: string): Promise<PresetPreviewFolderOk> {
  return libraryQueryClient.fetchQuery({
    queryKey: [ROOT, 'previewFolder', folder],
    queryFn: () => agentClient.busCommand('preset.previewFolder', { folder }),
  })
}

/**
 * `agent.presets {target}` — an agent's attachments, working folder and its lock, and the rows of what it gets; `null` = no fetch.
 * A read that started before the agent's last edit answer was put (`putAgentPresetsView`) answers that view instead of its own —
 * as `usePresetGet`.
 */
export function useAgentPresetsView(agentId: string | null): DatedQuery<AgentPresetsOk> {
  return dated(
    useQuery({ queryKey: agentPresetsKey(agentId), queryFn: () => readAgentPresets(agentId ?? ''), enabled: agentId !== null }),
  )
}

/** Counts `agent.presets` starts and put edit answers together — orders a read against the last edit of its agent. */
let agentClock = 0
/** By agent id: the clock when an edit's answer was last put (`putAgentPresetsView`). */
const agentCommittedAt = new Map<string, number>()

function agentPresetsKey(agentId: string | null): unknown[] {
  return [ROOT, 'agentPresets', agentId]
}

async function readAgentPresets(agentId: string): Promise<AgentPresetsOk> {
  const started = ++agentClock
  const answer = await agentClient.busCommand('agent.presets', { target: agentId })
  const committed =
    (agentCommittedAt.get(agentId) ?? 0) > started ? libraryQueryClient.getQueryData<AgentPresetsOk>(agentPresetsKey(agentId)) : undefined
  return committed ?? answer
}

/** `agent.launchBlocks {target}` — the rows a launch of the agent would be refused with now; `null` = no fetch. */
export function useAgentLaunchBlocks(agentId: string | null): DatedQuery<AgentLaunchBlocksOk> {
  return dated(
    useQuery({
      queryKey: [ROOT, 'agentLaunchBlocks', agentId],
      queryFn: () => agentClient.busCommand('agent.launchBlocks', { target: agentId ?? '' }),
      enabled: agentId !== null,
    }),
  )
}

/** Reads in flight when a change signal came — each gets one more read once it settles. */
const followUps = new Set<string>()

/**
 * Puts an agent preset edit's answer — the agent's view after the change — where `useAgentPresetsView(agentId)` reads it, without a
 * fetch. A read of it already in flight may predate the edit: it answers this view instead of its own, and gets one more read once
 * it settles.
 */
export function putAgentPresetsView(agentId: string, answer: AgentPresetsOk): void {
  const key = agentPresetsKey(agentId)
  const query = libraryQueryClient.getQueryCache().find({ queryKey: key, exact: true })
  if (query !== undefined && query.state.fetchStatus !== 'idle') followUps.add(query.queryHash)
  agentCommittedAt.set(agentId, ++agentClock)
  libraryQueryClient.setQueryData<AgentPresetsOk>(key, answer)
}

libraryQueryClient.getQueryCache().subscribe(event => {
  const hash = event.query.queryHash
  if (event.type === 'removed') {
    followUps.delete(hash)
    return
  }
  if (event.type !== 'updated' || event.query.state.fetchStatus !== 'idle' || !followUps.delete(hash)) return
  void libraryQueryClient.invalidateQueries({ queryKey: event.query.queryKey, exact: true }, { cancelRefetch: false })
})

/** A skill folder's whole member list — every page of `library.skillMembers` joined (pages promise no order; the screen sorts). */
export interface SkillMembers {
  rows: SkillMemberRow[]
  /** Some page said it is partial. */
  partial: boolean
  /** The folders below the skill that could not be listed, from every page. */
  unlisted: string[]
}

/** `library.skillMembers` walked to its last page; `null` = no skill (no fetch). */
export function useLibrarySkillMembers(skillFolder: string | null): LibraryQuery<SkillMembers> {
  return view(
    useQuery({
      queryKey: [ROOT, 'skillMembers', skillFolder],
      queryFn: async () => {
        const all: SkillMembers = { rows: [], partial: false, unlisted: [] }
        let cursor: string | null = null
        do {
          const page: LibrarySkillMembersOk = await agentClient.busCommand('library.skillMembers', {
            folder: skillFolder ?? '',
            cursor,
          })
          all.rows.push(...page.rows)
          all.partial ||= page.partial
          all.unlisted.push(...page.unlisted)
          cursor = page.cursor ?? null
        } while (cursor !== null)
        return all
      },
      enabled: skillFolder !== null,
    }),
  )
}

/** `library.skillMember {folder, path}` — one member's text; either `null` = nothing to read (no fetch). */
export function useLibrarySkillMember(skillFolder: string | null, path: string | null): LibraryQuery<LibrarySkillMemberOk> {
  return useBus(
    ['skillMember', skillFolder, path],
    'library.skillMember',
    { folder: skillFolder ?? '', path: path ?? '' },
    skillFolder !== null && path !== null,
  )
}

/**
 * Marks every library read stale and re-fetches the ones a screen shows; a read already in flight gets one more read after it. The
 * unsaved drafts the screens mark are read again with them (`draftSummary`).
 */
export function invalidateLibrary(): Promise<void> {
  rereadDrafts()
  for (const query of libraryQueryClient.getQueryCache().findAll({ queryKey: [ROOT] })) {
    if (query.state.fetchStatus !== 'idle') followUps.add(query.queryHash)
  }
  return libraryQueryClient.invalidateQueries({ queryKey: [ROOT] }, { cancelRefetch: false })
}

/** Re-reads one preset's `preset.get` (a revert, a draft opened again), of every daemon; a read already in flight gets one more after it. */
export function rereadPreset(path: string): Promise<void> {
  const key = [ROOT, 'preset', path]
  for (const query of libraryQueryClient.getQueryCache().findAll({ queryKey: key })) {
    if (query.state.fetchStatus !== 'idle') followUps.add(query.queryHash)
  }
  return libraryQueryClient.invalidateQueries({ queryKey: key }, { cancelRefetch: false })
}

/** Re-reads one agent's `agent.presets` and `agent.launchBlocks` after an edit of it; a read already in flight gets one more after it. */
export function refreshAgentPresets(agentId: string): Promise<void> {
  const predicate = (query: { queryKey: readonly unknown[] }) =>
    (query.queryKey[1] === 'agentPresets' || query.queryKey[1] === 'agentLaunchBlocks') && query.queryKey[2] === agentId
  for (const query of libraryQueryClient.getQueryCache().findAll({ queryKey: [ROOT], predicate })) {
    if (query.state.fetchStatus !== 'idle') followUps.add(query.queryHash)
  }
  return libraryQueryClient.invalidateQueries({ queryKey: [ROOT], predicate }, { cancelRefetch: false })
}

/**
 * Forgets every read: the link stands for another daemon (`store/daemonReplaced.ts`). A read still out is given up, so its answer lands
 * nowhere. What shows a read starts anew with the daemon's number ([`LibraryQueryProvider`]), so raise that after this.
 */
// ADR-0554
export function dropLibraryReads(): void {
  followUps.clear()
  agentCommittedAt.clear()
  libraryQueryClient.clear()
}

/** Tests only: drop every cached read. */
export const clearLibraryQueriesForTest = dropLibraryReads
