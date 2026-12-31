// The library slot's right pane — the selected item's detail (PRD R15 · SD16), top to bottom: header (kind icon + name) →
//   location (one short line, with the mount's warning when it cannot be used) → one row of collapsed toggles "Presets N" ·
//   "Agents N" (+ "Files N" for a skill) whose lists open below it, each stopping at 7 rows with its own scroll → the body last,
//   filling the rest and scrolling alone. The toggles' open set is the one Library 1–4 share (`libraryView.setCollapse`).
// Nothing selected = the dimmed guidance line; a folder = name and location only (it is no item, so nothing is read); several =
//   "N items selected", with counts per kind only when every path's kind is known (`selectionCounts`). The body is read through
//   the guards in `useDetailRead`. A refused action or an agent with no open preset slot shows in one status line.
// A preset name goes to that preset (`libraryView.reveal` — its place in the tree, selected); an agent name follows the agent-link
//   rule (`showAgentLink`, SD17): its open preset slot, else its agent tree row, else the status line says neither is there. The
//   header's Graph button (icon + label at its right end, an item only — OD6)
//   shows the item in the reference graph (`showInReferenceGraph` = `referenceGraph.show {item}`); a failure shows in the status line.
// `ItemDetail` is also the preset editor's row card (`DetailFlyout`, PRD R15 — one component): its links come in as callbacks,
//   so it is bound to no library number.

import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { Folder, Network, type LucideIcon } from 'lucide-react'

import type { LibraryReadOk, LibraryStatusOk, SkillMemberRow } from '../../../api/busTypes'
import { openPath, type LibraryFile } from '../../../api/localOs'
import { showAgentLink } from '../../../commands/agentLinks'
import { graphFailureText, isGraphItemKind, showInReferenceGraph } from '../../../commands/referenceGraphCommands'
import { Button, TextLink } from '../../../components/ui/Button'
import { SectionHead } from '../../../components/ui/SectionHead'
import { isPhone } from '../../../device/phone'
import { useRowHeight } from '../../../device/pointer'
import { tapOpens } from '../../../device/tapOpen'
import { t } from '../../../i18n'
import { lastPart } from '../../../lib/libraryPath'
import { EMPTY_TEXT } from '../emptyLook'
import { useFocusToList } from '../focusToList'
import { kindIcon } from '../kindIcon'
import {
  useLibraryList,
  useLibrarySkillMember,
  useLibrarySkillMembers,
  type LibraryQuery,
} from '../libraryQueries'
import { useLibraryCollapse } from '../libraryViewStore'
import { mountStateCue } from '../mountState'
import type { LibraryPaneProps } from '../paneProps'
import { failureWhy } from './detailWords'
import { FileBody } from './FileBody'
import { countsNeedListing, selectionCounts, type SelectionKind } from './selectionCounts'
import { useDetailRead } from './useDetailRead'
import './fileLines.css'

/** A toggle's list shows this many rows, then scrolls (PRD R15 — the number is main's). */
export const TOGGLE_VISIBLE_ROWS = 7
const TOGGLE_ROW_PX = 20

const TOGGLE_IDS = { presets: 'detail.presets', agents: 'detail.agents', files: 'detail.files' } as const

const DIMMED_STYLE = { fontStyle: 'var(--row-dimmed-font-style)' } as const

const COUNT_KEYS = {
  folder: 'libraryDetail.countFolder',
  instruction: 'libraryDetail.countInstruction',
  skill: 'libraryDetail.countSkill',
  hook: 'libraryDetail.countHook',
  settings: 'libraryDetail.countSettings',
  preset: 'libraryDetail.countPreset',
  file: 'libraryDetail.countFile',
} as const satisfies Record<SelectionKind, string>

function parentOf(path: string): string | null {
  const cut = path.lastIndexOf('/')
  return cut < 0 ? null : path.slice(0, cut)
}

export default function LibraryDetailPane({ view, status, actions }: LibraryPaneProps) {
  if (view.selection.length === 0) {
    return (
      <div className="flex h-full items-center justify-center">
        <p className={EMPTY_TEXT}>{t('library.noSelection')}</p>
      </div>
    )
  }
  if (view.selection.length > 1) {
    return <SeveralSelected folder={view.folder} paths={view.selection} kinds={view.selection_kinds} />
  }
  const path = view.selection[0]
  // One path selected: its one kind word, when the list reported it (a reveal leaves the kinds empty — then it reads).
  if (view.selection_kinds.length === 1 && view.selection_kinds[0] === 'folder') {
    return (
      <div className="flex flex-col">
        <Header icon={Folder} name={lastPart(path)} />
        <Location path={path} status={status.data} />
      </div>
    )
  }
  return (
    <ItemDetail
      path={path}
      status={status}
      links={{
        revealPreset: actions.reveal,
        showAgent: async agentId => (await showAgentLink(agentId)) !== 'none',
        setCollapse: actions.setCollapse,
        showInGraph: item => showInReferenceGraph({ item }),
      }}
    />
  )
}

function Header({ icon: Icon, name, action }: { icon: LucideIcon | null; name: string; action?: ReactNode }) {
  const title = (
    <h2 className="m-0 flex min-h-8 min-w-0 shrink-0 items-center gap-2 text-[14px] font-semibold" data-detail-header="">
      {Icon ? <Icon size={16} aria-hidden="true" className="shrink-0" /> : null}
      <span className="truncate">{name}</span>
    </h2>
  )
  if (action === undefined) return title
  return (
    <div className="flex min-w-0 shrink-0 items-center gap-2">
      <div className="min-w-0 flex-1">{title}</div>
      {action}
    </div>
  )
}

/**
 * The folder holding `path` as `<mount> › … ` — a mount itself shows its folder on disk — and the mount's warning when it
 * cannot be used (PRD R8: warning colour, short label, the reason in the tooltip). One line, cut where the pane ends; the whole place is
 * its tooltip (`absolute` = the item's own path on disk, once read).
 */
function Location({ path, status, absolute }: { path: string; status: LibraryStatusOk | undefined; absolute?: string }) {
  const mountName = path.split('/')[0]
  const mount = status?.mounts.find(m => m.name === mountName)
  const parent = parentOf(path)
  const where = parent !== null ? parent.split('/').join(' › ') : (mount?.path ?? '')
  const cue = mountStateCue(mount?.state, mount?.state_why)
  return (
    <p aria-label={t('library.location')} className="m-0 flex min-w-0 shrink-0 gap-1 pb-1 text-muted" title={absolute ?? where}>
      <span className="truncate">{where}</span>
      {cue ? (
        <span className="shrink-0" style={{ color: 'var(--cue-warning)' }} title={cue.tooltip ?? undefined}>
          ⚠ {cue.label}
        </span>
      ) : null}
    </p>
  )
}

function SeveralSelected({ folder, paths, kinds }: { folder: string | null; paths: string[]; kinds: string[] }) {
  return countsNeedListing(kinds) ? (
    <SeveralFromListing folder={folder} paths={paths} kinds={kinds} />
  ) : (
    <SeveralView paths={paths} counts={selectionCounts(paths, kinds, undefined)} />
  )
}

function SeveralFromListing({ folder, paths, kinds }: { folder: string | null; paths: string[]; kinds: string[] }) {
  const listing = useLibraryList(folder, null, null)
  useEffect(() => {
    if (listing.error) console.error(`[LibraryDetailPane] library.list failed — selection counts not shown: ${String(listing.error)}`)
  }, [listing.error])
  return <SeveralView paths={paths} counts={selectionCounts(paths, kinds, listing.data)} />
}

/** `counts` `null` = some path's kind is not known here — the total only. */
function SeveralView({ paths, counts }: { paths: string[]; counts: { kind: SelectionKind; count: number }[] | null }) {
  return (
    <div className="flex flex-col">
      <h2 className="m-0 flex min-h-8 items-center text-[14px] font-semibold">{t('libraryDetail.selectedCount', { n: String(paths.length) })}</h2>
      {counts ? (
        <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
          {counts.map(({ kind, count }) => (
            <li key={kind}>{t(COUNT_KEYS[kind], { n: String(count) })}</li>
          ))}
        </ul>
      ) : null}
    </div>
  )
}

/** What an item's detail does for its links and toggles. Each rejects with the refusal, which the detail shows in its status line. */
export interface ItemDetailLinks {
  /** A preset name: go to that preset's place in the library. */
  revealPreset(path: string): Promise<void>
  /** An agent name: show that agent (its open preset slot, or where the host's rule takes it); resolves whether it was shown. */
  showAgent(agentId: string): Promise<boolean>
  /** Opens or collapses one of the toggles Library 1–4 share (`libraryView.setCollapse`). */
  setCollapse(id: string, open: boolean): Promise<void>
  /**
   * The header's Graph button: shows the item in the reference graph. Left out = no button — the editor row card has none (SD32);
   * its row menu carries the entry instead.
   */
  showInGraph?(path: string): Promise<void>
}

/** One item's detail — header, location, toggles, body (PRD R15 · SD16). */
export function ItemDetail({ path, status, links }: { path: string; status: LibraryQuery<LibraryStatusOk>; links: ItemDetailLinks }) {
  const { data, dataPath, error } = useDetailRead(path)
  if (data !== undefined && dataPath !== null) {
    return <ItemView key={dataPath} path={dataPath} read={data} status={status.data} links={links} />
  }
  return (
    <div className="flex flex-col">
      <Header icon={null} name={lastPart(path)} />
      <Location path={path} status={status.data} />
      {error ? (
        <p role="alert" className="m-0" style={{ color: 'var(--cue-warning)' }}>
          {t('libraryDetail.readFailed', { why: failureWhy(error) })}
        </p>
      ) : null}
    </div>
  )
}

interface Toggle {
  id: string
  label: string
  disabled: boolean
  list: ReactNode
}

function ItemView({
  path,
  read,
  status,
  links,
}: {
  path: string
  read: LibraryReadOk
  status: LibraryStatusOk | undefined
  links: ItemDetailLinks
}) {
  const collapse = useLibraryCollapse()
  const rowPx = useRowHeight(TOGGLE_ROW_PX)
  const kind = read.row.kind ?? null
  const skillFolder = kind === 'Skill' ? read.row.path : kind === 'SkillFile' ? parentOf(read.row.path) : null
  const members = useLibrarySkillMembers(skillFolder)
  // Pages promise no order — the screen sorts (by path).
  const fileRows = useMemo(
    () => (members.data ? [...members.data.rows].sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0)) : null),
    [members.data],
  )
  const [member, setMember] = useState<string | null>(null)
  // The one status line: what the last open, link or toggle press came to when it did not simply work.
  const [note, setNote] = useState<string | null>(null)
  const listIds = useId()
  const rootRef = useRef<HTMLDivElement>(null)
  useFocusToList(rootRef)

  // A phone has no local copy of a PC's file to open.
  const open = isPhone()
    ? null
    : (file: LibraryFile) => {
        setNote(null)
        openPath(file).then(
          outcome => setNote(outcome.outcome === 'revealed' ? t('libraryDetail.revealed') : null),
          (e: unknown) => setNote(t('libraryDetail.openFailed', { why: failureWhy(e) })),
        )
      }
  const goToPreset = (preset: string) => {
    setNote(null)
    links.revealPreset(preset).catch((e: unknown) => setNote(t('libraryDetail.revealFailed', { why: failureWhy(e) })))
  }
  const goToAgent = (agentId: string) => {
    setNote(null)
    links.showAgent(agentId).then(
      found => setNote(found ? null : t('libraryDetail.noPresetSlot')),
      (e: unknown) => setNote(t('libraryDetail.focusFailed', { why: failureWhy(e) })),
    )
  }
  const showInGraph = links.showInGraph
  const graphButton =
    showInGraph !== undefined && isGraphItemKind(kind) ? (
      <Button
        small
        data-detail-graph=""
        title={t('graphLinks.showInGraph')}
        onClick={() => {
          setNote(null)
          showInGraph(path).catch((e: unknown) => setNote(graphFailureText({ item: path }, read.row.name, e, failureWhy)))
        }}
      >
        <Network aria-hidden="true" />
        {t('graphLinks.graph')}
      </Button>
    ) : undefined
  const setToggle = (id: string, open: boolean) => {
    setNote(null)
    links.setCollapse(id, open).catch((e: unknown) => setNote(t('libraryDetail.toggleFailed', { why: failureWhy(e) })))
  }
  const presetLines: LinkLine[] = [
    ...read.presets_direct.map(preset => ({ label: preset, onPress: () => goToPreset(preset) })),
    ...read.presets_indirect.map(preset => ({
      label: t('libraryDetail.indirect', { name: preset }),
      onPress: () => goToPreset(preset),
    })),
  ]
  const agentLines: LinkLine[] = [
    ...read.agents_direct.map(a => ({ label: a.name, onPress: () => goToAgent(a.id) })),
    ...read.agents_indirect.map(a => ({ label: t('libraryDetail.indirect', { name: a.name }), onPress: () => goToAgent(a.id) })),
  ]
  const toggles: Toggle[] = [
    {
      id: TOGGLE_IDS.presets,
      label: t('libraryDetail.presets', { n: String(presetLines.length) }),
      disabled: presetLines.length === 0,
      list: <LinkLines lines={presetLines} />,
    },
    {
      id: TOGGLE_IDS.agents,
      label: t('libraryDetail.agents', { n: String(agentLines.length) }),
      disabled: agentLines.length === 0,
      list: <LinkLines lines={agentLines} />,
    },
  ]
  if (skillFolder !== null) {
    toggles.push({
      id: TOGGLE_IDS.files,
      label: fileRows ? t('libraryDetail.files', { n: String(fileRows.length) }) : t('libraryDetail.filesPending'),
      disabled: fileRows !== null && fileRows.length === 0 && members.data?.unlisted.length === 0,
      list: members.error ? (
        <p style={{ color: 'var(--cue-warning)' }}>{t('libraryDetail.filesFailed', { why: failureWhy(members.error) })}</p>
      ) : (
        <FileLines
          folder={skillFolder}
          rows={fileRows ?? []}
          partial={(members.data?.unlisted.length ?? 0) > 0}
          chosen={member}
          onChoose={setMember}
          onOpen={row => open?.({ path: row.path, skill_folder: skillFolder })}
        />
      ),
    })
  }

  return (
    <div ref={rootRef} className="flex h-full min-h-0 flex-col">
      <Header icon={kindIcon(kind)} name={read.row.name} action={graphButton} />
      <Location path={read.row.path} status={status} absolute={read.absolute} />
      {/* PRD R15: one row, wrapping only in a pane too narrow for it. The margin puts the first chevron under the name's icon. */}
      <div className="-ml-1 flex shrink-0 flex-wrap gap-x-0.5">
        {toggles.map(toggle => {
          const isOpen = collapse[toggle.id] === true
          return (
            <SectionHead
              key={toggle.id}
              open={isOpen}
              aria-controls={`${listIds}-${toggle.id}`}
              disabled={toggle.disabled}
              className="h-7 gap-0.5 font-normal"
              onClick={() => setToggle(toggle.id, !isOpen)}
            >
              {toggle.label}
            </SectionHead>
          )
        })}
      </div>
      {toggles
        .filter(toggle => collapse[toggle.id] === true && !toggle.disabled)
        .map(toggle => (
          <div
            key={toggle.id}
            id={`${listIds}-${toggle.id}`}
            aria-label={toggle.label}
            className="shrink-0 overflow-y-auto border-t border-border"
            style={{ maxHeight: TOGGLE_VISIBLE_ROWS * rowPx }}
          >
            {toggle.list}
          </div>
        ))}
      {note ? (
        <p role="status" className="m-0 shrink-0 py-1 text-muted">
          {note}
        </p>
      ) : null}
      <div className="engram-scrollbar-hides min-h-0 flex-1 overflow-auto border-t border-border pt-2" data-detail-body="">
        {member !== null && skillFolder !== null ? (
          <MemberBody key={member} folder={skillFolder} path={member} onOpen={open} />
        ) : (
          <ItemBody path={path} read={read} onOpen={open} />
        )}
      </div>
    </div>
  )
}

interface LinkLine {
  label: string
  onPress: () => void
}

/** One link per line (PRD R15 — no "show more"). */
function LinkLines({ lines }: { lines: LinkLine[] }) {
  const rowPx = useRowHeight(TOGGLE_ROW_PX)
  return (
    <ul className="m-0 list-none p-0">
      {lines.map((line, i) => (
        <li key={i} className="flex" style={{ height: rowPx }}>
          {/* The focus ring is inside: the list around it cuts what goes past its edge. */}
          <TextLink className="px-1 focus-visible:-outline-offset-2" onClick={line.onPress}>
            <span className="truncate">{line.label}</span>
          </TextLink>
        </li>
      ))}
    </ul>
  )
}

/**
 * A skill's files (PRD SD31): a click shows one in the body, a double-click opens it in the OS. By keyboard the list is one tab
 * stop (the active file); ↑ / ↓ move between files, Enter shows the file, and a fresh Enter on the file shown or Ctrl/⌘+Enter
 * opens it (auto-repeat never opens).
 */
function FileLines({
  folder,
  rows,
  partial,
  chosen,
  onChoose,
  onOpen,
}: {
  folder: string
  rows: SkillMemberRow[]
  partial: boolean
  chosen: string | null
  onChoose: (path: string) => void
  onOpen: (row: SkillMemberRow) => void
}) {
  const rowPx = useRowHeight(TOGGLE_ROW_PX)
  const [active, setActive] = useState(() => Math.max(0, rows.findIndex(row => row.path === chosen)))
  const activeIndex = Math.min(active, rows.length - 1)
  const optionRefs = useRef<(HTMLLIElement | null)[]>([])
  const focusAt = (i: number) => {
    setActive(i)
    optionRefs.current[i]?.focus()
  }
  const onKeyDown = (e: KeyboardEvent<HTMLLIElement>, i: number, row: SkillMemberRow) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      focusAt(e.key === 'ArrowDown' ? Math.min(i + 1, rows.length - 1) : Math.max(i - 1, 0))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      // A held Enter auto-repeats: only a fresh press may open, or holding it would launch the editor on every repeat.
      if (e.ctrlKey || e.metaKey || row.path === chosen) {
        if (!e.repeat) onOpen(row)
      } else onChoose(row.path)
    }
  }
  return (
    <>
      <ul role="listbox" aria-label={t('libraryDetail.filesPending')} className="library-detail-files m-0 list-none p-0">
        {rows.map((row, i) => (
          <li
            key={row.path}
            ref={el => {
              optionRefs.current[i] = el
            }}
            role="option"
            tabIndex={i === activeIndex ? 0 : -1}
            aria-selected={row.path === chosen}
            className="library-detail-file cursor-default truncate rounded-[var(--radius-control)] px-1 hover:bg-[var(--row-hover-bg)]"
            style={{ height: rowPx, lineHeight: `${rowPx}px` }}
            {...tapOpens(
              () => {
                setActive(i)
                onChoose(row.path)
              },
              () => onOpen(row),
            )}
            onKeyDown={e => onKeyDown(e, i, row)}
          >
            {row.path.startsWith(`${folder}/`) ? row.path.slice(folder.length + 1) : row.name}
          </li>
        ))}
      </ul>
      {partial ? <p className="m-0 px-1 text-muted">{t('libraryDetail.filesPartial')}</p> : null}
    </>
  )
}

const MARKDOWN_KINDS = new Set(['Instruction', 'Skill', 'SkillFile'])

function ItemBody({ path, read, onOpen }: { path: string; read: LibraryReadOk; onOpen: ((file: LibraryFile) => void) | null }) {
  const kind = read.row.kind ?? null
  const describes = kind === 'Settings' || kind === 'Preset'
  return (
    <div className="flex flex-col gap-1">
      {describes ? (
        read.row.description ? (
          <p>{read.row.description}</p>
        ) : (
          <p className="text-muted" style={DIMMED_STYLE}>
            {t('libraryDetail.noDescription')}
          </p>
        )
      ) : null}
      {kind === 'Settings' ? (
        <p className="text-muted">
          {read.settings_fields.length > 0
            ? t('libraryDetail.backendFields', { names: read.settings_fields.join(', ') })
            : t('libraryDetail.noBackendFields')}
        </p>
      ) : null}
      {read.text ? (
        <FileBody
          text={read.text}
          markdown={kind !== null && MARKDOWN_KINDS.has(kind)}
          onOpen={read.open && onOpen !== null ? () => onOpen({ path, skill_folder: null }) : null}
        />
      ) : null}
    </div>
  )
}

function MemberBody({ folder, path, onOpen }: { folder: string; path: string; onOpen: ((file: LibraryFile) => void) | null }) {
  const member = useLibrarySkillMember(folder, path)
  if (member.error) {
    return <p style={{ color: 'var(--cue-warning)' }}>{t('libraryDetail.fileFailed', { why: failureWhy(member.error) })}</p>
  }
  if (!member.data) return null
  return (
    <FileBody
      text={member.data.text}
      markdown={/\.(md|markdown)$/i.test(path)}
      onOpen={member.data.open && onOpen !== null ? () => onOpen({ path, skill_folder: folder }) : null}
    />
  )
}
