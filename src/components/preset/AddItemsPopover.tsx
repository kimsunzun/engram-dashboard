// The preset editor's add routes (PRD R23 – R25 · R19): the section header's "+" opens this popover — a search of that section's
//   kind where each pick goes into the draft, several per opening, after the insertion point (the last pressed row of the
//   section, R46; else at the end); "⇐" adds the selection of the library slot touched last other than the editor's own (R24);
//   a not-found row's [Relink] opens the same popover headed "Replace <name> with…" (SD41), pre-filled with the old name, and a
//   pick runs `library.relink` — applied to the library at once, no draft — and every draft of the daemon, this one included, follows
//   the reply's pairs through the shell (`followReply`).
// Already added rows show dimmed with "Already added" and a preset cannot pick itself. Deeper cycles and conflicts are not
//   dimmed here: the draft's `preset.check` shows them once added.
// The popover is placed by `FloatingLayer` (ADR-0493) and closes on a press outside it, Esc in its field or a relink pick; the
//   focus goes back to where it came from — the "+" button, the relinked row — else the editor root, never <body>, so the editor's
//   keys (Ctrl+Z …) keep working right after. A relink carries the `root_generation` read when the popover opened.
// LLM path: the same edits are `preset.add` (by path — also what ⇐ adds) and `library.relink`; a person's unsaved draft has none
//   (known gap G52 · M93).
// An agent target (`AgentTargetEditor`) uses the same routes on its Presets area with no draft: a pick or a ⇐ add is attached at once
//   (`agent.attachPreset` — the LLM's command too), and a relink re-points the agent with every other reference to the old path.
//   Its "+" also shows the pinned "Built in" group at the top with `built-in/presets/default.yaml` (PRD R43) — a pick attaches it
//   (`agent.attachPreset {presets: ['built-in/presets/default.yaml']}`, which turns the Default slot on); while the slot is on it is dimmed as
//   already added — and the ordinary results leave it out. Each pick enters the agent's edit queue when it is picked (ADR-0503 d9).
// The result line: a success goes after RESULT_CLEAR_MS or at the next edit; a warning stays until the next action.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'

import type { LibraryKind, LibraryRelinkOk, LibraryStatusOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { libraryNumberAround } from '../../commands/focusScope'
import { t, type StringKey } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { escapeControls } from '../../lib/launchText'
import { lastPart, samePath } from '../../lib/libraryPath'
import { reasonCode } from '../../lib/refusalCode'
import { kindIcon } from '../../slots/library/kindIcon'
import { readLibraryViewFresh, useLibrarySelection } from '../../slots/library/libraryViewStore'
import FloatingLayer from '../ui/FloatingLayer'
import type { Rect } from '../ui/floatingPlacement'
import { BUILT_IN_DEFAULT } from './agentTarget'
import type { AddSelected } from './EditorSection'
import type { SelectedRow } from './PresetEditor'
import { followReply, relinkReplyMap } from './draftReplies'
import type { DraftEdit, DraftLists, DraftSection, EntrySection } from './presetDraft'
import SearchList, { type SearchRow } from './SearchList'

const SECTION_KINDS: Record<EntrySection, LibraryKind> = {
  presets: 'Preset',
  instructions: 'Instruction',
  skills: 'Skill',
  hooks: 'Hook',
  settings: 'Settings',
}

/** The shell's words for a selection's kinds (`ITEM_KINDS`, src-tauri/src/layout/library_view.rs). */
const SELECTION_WORDS: Record<EntrySection, string> = {
  presets: 'preset',
  instructions: 'instruction',
  skills: 'skill',
  hooks: 'hook',
  settings: 'settings',
}

const SEARCH_LABELS = {
  presets: 'presetEditorC.searchPresets',
  instructions: 'presetEditorC.searchInstructions',
  skills: 'presetEditorC.searchSkills',
  hooks: 'presetEditorC.searchHooks',
  settings: 'presetEditorC.searchSettings',
} as const satisfies Record<EntrySection, StringKey>

const ADD_SELECTED = {
  presets: 'presetEditorC.addSelectedPreset',
  instructions: 'presetEditorC.addSelectedInstruction',
  skills: 'presetEditorC.addSelectedSkill',
  hooks: 'presetEditorC.addSelectedHook',
  settings: 'presetEditorC.addSelectedSettings',
} as const satisfies Record<EntrySection, StringKey>

const SELECT_FIRST = {
  presets: 'presetEditorC.selectFirstPreset',
  instructions: 'presetEditorC.selectFirstInstruction',
  skills: 'presetEditorC.selectFirstSkill',
  hooks: 'presetEditorC.selectFirstHook',
  settings: 'presetEditorC.selectFirstSettings',
} as const satisfies Record<EntrySection, StringKey>

function isEntrySection(section: DraftSection): section is EntrySection {
  return section !== 'folders'
}

/** The old name the relink search starts from — the file name without its extension, so a renamed copy still matches. */
function searchName(path: string): string {
  return lastPart(path).replace(/\.(md|ya?ml|json)$/i, '')
}

/** Why a daemon call did not go through — worded from the refusal's reason code, else the transport's message. */
function refusalText(e: unknown): string {
  const code = reasonCode(e)
  switch (code) {
    case null:
      return escapeControls(e instanceof Error ? e.message : String(e))
    case 'not-found':
      return t('presetEditorC.whyItemGone')
    case 'relink-kind-mismatch':
      return t('presetEditorC.whyKindMismatch')
    case 'library-unavailable':
      return t('presetEditorC.whyLibraryUnavailable')
    case 'root-generation-stale':
      return t('presetEditorC.whyStale')
    default:
      return t('presetEditorC.whyOther', { code: escapeControls(code) })
  }
}

/** How long a success line of the add routes stays. */
export const RESULT_CLEAR_MS = 4000

const BuiltInIcon = kindIcon('Preset')

const POPOVER_STYLE: CSSProperties = {
  width: 360,
  padding: 6,
  background: 'var(--bg-secondary)',
  border: '1px solid var(--border)',
  borderRadius: 4,
  boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
  boxSizing: 'border-box',
  zIndex: 1000,
}

export type AddItemsMode =
  /**
   * `presetPath` = the edited preset, which cannot pick itself; `null` = an agent target. `builtIn` = the pinned "Built in" group's
   * `built-in/presets/default.yaml` — its pick, or `null` = already added (dimmed); absent = no group.
   */
  | {
      kind: 'add'
      present: ReadonlySet<string>
      presetPath: string | null
      onAdd: (row: SearchRow) => void
      builtIn?: { pick: (() => void) | null }
    }
  | { kind: 'relink'; from: string; onPick: (row: SearchRow) => void }

export interface AddItemsPopoverProps {
  section: EntrySection
  /** The element rectangle it opens under. */
  anchor: Rect
  mode: AddItemsMode
  /** `outside` = a press outside it, which may have put the focus somewhere itself. */
  onClose: (how: 'outside' | 'escape') => void
}

export default function AddItemsPopover({ section, anchor, mode, onClose }: AddItemsPopoverProps) {
  // ADR-0373: a language switch changes the words and so the size the layer measures.
  useLanguage()
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // Capture phase, as `ContextMenu`: a press on the window-drag area never reaches the bubble phase.
    const onPress = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose('outside')
    }
    document.addEventListener('mousedown', onPress, true)
    return () => document.removeEventListener('mousedown', onPress, true)
  }, [onClose])
  const label = t(SEARCH_LABELS[section])
  const heading = mode.kind === 'relink' ? t('presetEditorC.replaceWith', { name: lastPart(mode.from) }) : null
  return (
    <FloatingLayer
      ref={ref}
      anchor={{ kind: 'side', rect: anchor, side: 'bottom' }}
      role="dialog"
      aria-label={heading ?? label}
      // ADR-0237: while open, the chat area's Esc does not interrupt the turn.
      data-engram-overlay="1"
      style={POPOVER_STYLE}
      // A portal still bubbles React events to the slot: its own right-click menu must not open from here.
      onContextMenu={e => e.stopPropagation()}
    >
      {heading !== null ? <p className="px-1 pb-1 font-semibold">{heading}</p> : null}
      {mode.kind === 'add' && mode.builtIn !== undefined ? (
        <BuiltInGroup
          onPick={mode.builtIn.pick}
          // The search field keeps the keys (Esc, ↑ / ↓) after a pick, also one made from the keyboard.
          focusField={() => ref.current?.querySelector<HTMLElement>('[data-autofocus]')?.focus()}
          onEscape={() => onClose('escape')}
        />
      ) : null}
      {mode.kind === 'add' ? (
        <SearchList
          kinds={[SECTION_KINDS[section]]}
          label={label}
          checked={mode.present}
          blockedBy={row =>
            mode.present.has(row.path)
              ? t('presetEditorC.alreadyAdded')
              : section === 'presets' && row.path === mode.presetPath
                ? t('presetEditorC.cycle')
                : null
          }
          // Pinned above for an agent: not listed twice — by the daemon's path identity, a case-only rename of it included.
          hide={mode.builtIn !== undefined ? row => samePath(row.path, BUILT_IN_DEFAULT) : undefined}
          onPick={mode.onAdd}
          onEscape={() => onClose('escape')}
        />
      ) : (
        <SearchList
          kinds={[SECTION_KINDS[section]]}
          label={label}
          initialQuery={searchName(mode.from)}
          onPick={mode.onPick}
          onEscape={() => onClose('escape')}
        />
      )}
    </FloatingLayer>
  )
}

/**
 * The pinned "Built in" group of an agent's "+" (PRD R43): `built-in/presets/default.yaml` by the Settings picker's name and its description;
 * `onPick` `null` = already added, dimmed with the reason as an ordinary result is (PRD R6) — a press does nothing.
 */
function BuiltInGroup({ onPick, focusField, onEscape }: { onPick: (() => void) | null; focusField: () => void; onEscape: () => void }) {
  const label = t('presetEditorC.builtInGroup')
  const added = onPick === null
  return (
    <div role="group" aria-label={label} className="flex min-w-0 flex-col pb-1">
      <p className="px-1 text-muted">{label}</p>
      <button
        type="button"
        data-builtin-default=""
        // aria-disabled, not disabled: a disabled button would drop a focus it holds to <body>.
        aria-disabled={added ? true : undefined}
        title={added ? t('presetEditorC.alreadyAdded') : BUILT_IN_DEFAULT}
        className="flex min-w-0 items-center gap-1 rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"
        style={added ? { opacity: 0.5 } : undefined}
        // A press keeps the focus in the search field, as a result row's does.
        onMouseDown={e => e.preventDefault()}
        onClick={() => {
          focusField()
          onPick?.()
        }}
        onKeyDown={e => {
          if (e.key !== 'Escape') return
          e.preventDefault()
          e.stopPropagation()
          onEscape()
        }}
      >
        <BuiltInIcon size={14} aria-hidden="true" className="shrink-0" />
        <span className="shrink-0 truncate">{t('presetEditorC.pickerDefault')}</span>
        <span className="min-w-0 flex-1 truncate text-muted">{t('agentPresets.defaultDescription')}</span>
        {added ? <span className="shrink-0 text-muted">{t('presetEditorC.alreadyAdded')}</span> : null}
      </button>
    </div>
  )
}

/** The [Relink] button of a not-found row (R19). */
export function RelinkButton({ name, onOpen }: { name: string; onOpen: (anchor: Element) => void }) {
  return (
    <button
      type="button"
      aria-label={t('presetEditorC.relinkLabel', { name })}
      className="shrink-0 rounded px-1 hover:bg-[var(--row-hover-bg)]"
      style={{ border: '1px solid var(--border)' }}
      onClick={e => {
        e.stopPropagation()
        onOpen(e.currentTarget)
      }}
    >
      {t('presetEditorC.relink')}
    </button>
  )
}

/** An agent attach's outcome: how many went in and the line about the ones the daemon skipped, or why nothing went in. */
export type AttachOutcome = { applied: number; skipped: string | null } | { failed: string }

/** Where an agent target's adds go instead of a draft. */
export interface AgentAttach {
  /**
   * Attaches `paths` — queued now, after the agent's edits before it (ADR-0503 d9) — after `after.current` as it is when its turn
   * comes (else at the end), which then moves to the last one attached. A function gives the paths in that turn from the presets
   * attached then (`built-in/presets/default.yaml` included while the Default slot is on) — ⇐'s reads. Nothing to attach answers 0 applied.
   */
  attach: (paths: string[] | ((attached: ReadonlySet<string>) => Promise<string[]>), after: { current: string | null }) => Promise<AttachOutcome>
  /**
   * `library.relink` (`sendRelink`) — it re-points the agent's reference with every other one — queued at the pick after the agent's
   * edits before it, its mounts awaited in its turn, so an edit pressed after the pick waits for it and sees the agent as the relink
   * left it (ADR-0503 d9). Resolves what `sendRelink` resolved; rejects with the mounts read's failure or the relink's refusal.
   */
  relink: (from: string, to: string, generation: Promise<Generation>) => Promise<RelinkSent>
}

/** A relink's answer, and why the shell's drafts did not follow it (`followReply`); `drafts` `null` = they did. */
export interface RelinkSent {
  answer: LibraryRelinkOk
  drafts: string | null
}

/** The mounts as read when a relink popover opened: their `root_generation` and the daemon's id, or why they could not be read. */
export type Generation =
  | { ok: true; generation: LibraryStatusOk['root_generation']; daemonId: LibraryStatusOk['daemon_id'] }
  | { ok: false; error: unknown }

/**
 * `library.relink` under the mounts read when the popover opened; rejects with that read's failure or the relink's refusal. The
 * shell's drafts of that daemon follow the reply before it resolves (ADR-0525 decision 3 — `followReply`), the open editor's included.
 */
export async function sendRelink(from: string, to: string, generation: Promise<Generation>): Promise<RelinkSent> {
  const mounts = await generation
  if (!mounts.ok) throw mounts.error
  const answer = await agentClient.busCommand('library.relink', { from, to, root_generation: mounts.generation })
  const drafts = await followReply(mounts.daemonId, () => relinkReplyMap(answer))
  return { answer, drafts }
}

export type PresetAddingInput = {
  /** The editor's root — its library slot number is the one ⇐ never takes from. */
  rootRef: RefObject<HTMLElement | null>
  /** The edited preset — a pick cannot be itself; `null` = an agent target. */
  presetPath: string | null
  /** The lists shown — the draft's, or an agent's attached presets; `null` before the first read. */
  lists: DraftLists | null
  selected: SelectedRow | null
  readOnly: boolean
  /** A relink went through: the rows it re-pointed, old path → new (its `fixed` pairs) — the editor's expansion follows them. */
  onRelinked?: (paths: ReadonlyMap<string, string>) => void
} & ({ dispatch: (edit: DraftEdit) => void; agent?: undefined } | { agent: AgentAttach; dispatch?: undefined })

export interface PresetAdding {
  /** "+" and "⇐" for a section header (`EditorSection`); none for folders (piece E) or a read-only editor. */
  sectionProps: (section: DraftSection) => { onAdd?: () => void; addSelected?: AddSelected }
  /** Opens the relink popover for a not-found row, under `anchor`; `null` in a read-only editor. */
  relink: ((section: DraftSection, path: string, anchor: Element) => void) | null
  /** The open popover and the result line of the last ⇐ or relink — rendered once, under the problem list. */
  layer: ReactNode
  /** The next edit: the result line goes. */
  dismissResult: () => void
}

type Popover = {
  section: EntrySection
  anchor: Rect
  /** Where the focus goes back to when it closes. */
  back: Element | null
  relink: { from: string; generation: Promise<Generation> } | null
  /**
   * This opening's insertion point: several picks go in pick order, each after the one before (an agent's after the last one that
   * went in). Its own, so a late answer of an earlier opening cannot move a later one's.
   */
  after: { current: string | null }
}
type Result = { text: string; warn: boolean }
/** A ⇐ selection read: why nothing could be taken, or the paths of the section's kind with the counts of the rest by reason. */
type SelectionRead = { failed: string } | { fitting: string[]; otherKind: number; unread: unknown[] }
/** A ⇐ selection read judged against the list: why nothing could be taken, or the paths to add with the rest by reason. */
type Gathered =
  | { failed: string }
  | { fresh: string[]; otherKind: number; cycle: number; repeated: number; unread: unknown[] }

/** The editor's add routes — what `PresetEditor` wires into its section headers, its not-found rows and its body. */
export function usePresetAdding({
  rootRef,
  presetPath,
  lists,
  selected,
  readOnly,
  onRelinked,
  dispatch,
  agent,
}: PresetAddingInput): PresetAdding {
  const [popover, setPopover] = useState<Popover | null>(null)
  const [result, setResult] = useState<Result | null>(null)
  useEffect(() => {
    if (result === null || result.warn) return
    const id = setTimeout(() => setResult(null), RESULT_CLEAR_MS)
    return () => clearTimeout(id)
  }, [result])
  const [ownNumber, setOwnNumber] = useState<number | null>(null)
  useEffect(() => {
    setOwnNumber(libraryNumberAround(rootRef.current))
  }, [rootRef])
  const summary = useLibrarySelection()
  // PRD R24: the slot touched last other than this one — the summary lists the most recently focused first.
  const source = summary?.libraries.find(row => row.number !== ownNumber) ?? null
  // The ⇐ add and a picked relink finish after an await: they read the lists and the insertion point as they are then.
  const latest = useRef({ lists, selected })
  latest.current = { lists, selected }

  const insertionPoint = (section: EntrySection): string | null => {
    const row = latest.current.selected
    return row !== null && row.section === section && row.chain.length === 0 ? row.path : null
  }
  // A draft add dispatched but not drawn yet — forgotten when other lists are committed (the reducer has applied it by then).
  //   Forgotten at that commit, not compared later: an undo brings an earlier lists object back. At the commit, not during the
  //   render: a render React abandons would forget adds its lists never showed.
  const pendingAdds = useRef<Set<string>>(new Set())
  useLayoutEffect(() => {
    pendingAdds.current = new Set()
  }, [lists])
  const notDrawn = (section: EntrySection, paths: readonly string[]) => {
    for (const path of paths) pendingAdds.current.add(`${section}:${path}`)
  }
  const present = (section: EntrySection) => {
    const paths = (latest.current.lists?.[section] ?? []).map(e => e.path)
    const pending = [...pendingAdds.current].filter(key => key.startsWith(`${section}:`)).map(key => key.slice(section.length + 1))
    return new Set([...paths, ...pending])
  }

  /** Focus to `back` while it is still in the page, else to the editor root. */
  const focusBack = (back: Element | null) => {
    const target = back?.isConnected ? back : rootRef.current
    if (target instanceof HTMLElement) target.focus()
  }

  const openAdd = (section: EntrySection) => {
    const header = rootRef.current?.querySelector(`[data-editor-section="${section}"]`)?.firstElementChild
    if (!header) return
    setResult(null)
    // The header's first button is its "+".
    setPopover({
      section,
      anchor: header.getBoundingClientRect(),
      back: header.querySelector('button'),
      relink: null,
      after: { current: insertionPoint(section) },
    })
  }
  const addPicked = (section: EntrySection, path: string, after: { current: string | null }) => {
    if (agent === undefined) {
      dispatch({ type: 'add', section, entries: [{ path, backend: null }], after: after.current })
      after.current = path
      return
    }
    // Queued at the pick — each goes after the last one of this opening that went in, as that attach leaves `after`.
    void agent.attach([path], after).then(outcome => {
      if ('failed' in outcome) setResult({ warn: true, text: outcome.failed })
      else if (outcome.skipped !== null) setResult({ warn: true, text: outcome.skipped })
    })
  }

  /**
   * What ⇐ takes from library slot `number` for `section`, read now: its selection afresh (a number shown in another window is held
   * here only as of its last read — nothing is taken from the copy held when that read fails) and, for a mixed selection, each
   * path's own row (a read that fails skips only its path — R24). Started at the click, so the selection taken is the clicked one.
   */
  const readSelection = async (section: EntrySection, number: number): Promise<SelectionRead> => {
    // The view from this read itself: a newer notice that landed before its reply holds a selection made after the click.
    const fresh = await readLibraryViewFresh(number)
    if ('failed' in fresh) return { failed: t('presetEditorC.selectionReadFailed', { n: String(number), why: escapeControls(fresh.failed) }) }
    const { view } = fresh
    if (view === null) {
      return { failed: t('presetEditorC.selectionReadFailed', { n: String(number), why: t('presetEditorC.whyNoSelection') }) }
    }
    const { selection: paths, selection_kinds: kinds } = view.state
    const word = SELECTION_WORDS[section]
    let fitting: string[] = []
    const unread: unknown[] = []
    if (kinds.length === 1 && kinds[0] === word) fitting = paths
    else if (kinds.includes(word)) {
      const reads = await Promise.allSettled(paths.map(path => agentClient.busCommand('library.read', { path })))
      reads.forEach((read, i) => {
        if (read.status === 'rejected') unread.push(read.reason)
        else if (read.value.row.kind === SECTION_KINDS[section]) fitting.push(paths[i])
      })
    }
    return { fitting, otherKind: paths.length - fitting.length - unread.length, unread }
  }

  /** The paths a selection read adds to a list holding `present` (judged when they go in), and the rest by reason. */
  const sortOut = (section: EntrySection, read: SelectionRead, present: ReadonlySet<string>): Gathered => {
    if ('failed' in read) return read
    const { fitting, otherKind, unread } = read
    const cycle = section === 'presets' && presetPath !== null ? fitting.filter(path => path === presetPath).length : 0
    const fresh = fitting.filter(path => !(section === 'presets' && path === presetPath) && !present.has(path))
    return { fresh, otherKind, cycle, repeated: fitting.length - cycle - fresh.length, unread }
  }

  const addSelected = async (section: EntrySection, number: number) => {
    setResult(null)
    const got: { value: Gathered | null } = { value: null }
    // An agent's add counts what the daemon attached, and says what it skipped.
    let added = 0
    let daemonSkipped: string | null = null
    const reading = readSelection(section, number)
    if (agent === undefined) {
      // Judged against the draft as it is when the reads land, adds of an earlier ⇐ not drawn yet included.
      got.value = sortOut(section, await reading, present(section))
      if ('fresh' in got.value && got.value.fresh.length > 0) {
        const { fresh } = got.value
        dispatch({ type: 'add', section, entries: fresh.map(path => ({ path, backend: null })), after: insertionPoint(section) })
        notDrawn(section, fresh)
        added = fresh.length
      }
    } else {
      // ADR-0503 d9: queued at the press, the selection read started then and awaited in its turn — an edit pressed after ⇐ waits
      //   for it, and what is attached is judged against the agent as that turn sees it.
      const outcome = await agent.attach(
        async attached => {
          got.value = sortOut(section, await reading, attached)
          return 'fresh' in got.value ? got.value.fresh : []
        },
        { current: insertionPoint(section) },
      )
      if ('failed' in outcome) {
        setResult({ warn: true, text: outcome.failed })
        return
      }
      added = outcome.applied
      daemonSkipped = outcome.skipped
    }
    const gathered = got.value
    // No view yet (an agent's turn came before its first read): nothing was read.
    if (gathered === null) return
    if ('failed' in gathered) {
      setResult({ warn: true, text: gathered.failed })
      return
    }
    const { otherKind, cycle, repeated, unread } = gathered
    // R24: a partial add says in one line what went in and why the rest did not.
    if (otherKind + cycle + repeated + unread.length > 0 || daemonSkipped !== null) {
      const parts = [t('presetEditorC.added', { n: String(added) })]
      if (unread.length > 0) {
        parts.push(t('presetEditorC.skippedUnread', { n: String(unread.length), why: refusalText(unread[0]) }))
      }
      if (cycle > 0) parts.push(t('presetEditorC.skippedCycle', { n: String(cycle) }))
      if (otherKind > 0) parts.push(t('presetEditorC.skippedKind', { n: String(otherKind) }))
      if (repeated > 0) parts.push(t('presetEditorC.skippedPresent', { n: String(repeated) }))
      if (daemonSkipped !== null) parts.push(daemonSkipped)
      // A line that names a failure (a read that failed, a daemon skip) is a warning and stays; one of skips by rule goes by itself.
      setResult({ warn: added === 0 || daemonSkipped !== null || unread.length > 0, text: parts.join(' · ') })
    }
  }

  const openRelink = (section: DraftSection, path: string, anchor: Element) => {
    if (!isEntrySection(section)) return
    setResult(null)
    // The mounts as they are now: a relink picked after one of them moved is refused (`root-generation-stale`), as the list's New.
    const generation: Promise<Generation> = agentClient.busCommand('library.status', {}).then(
      status => ({ ok: true, generation: status.root_generation, daemonId: status.daemon_id }),
      (error: unknown) => ({ ok: false, error }),
    )
    // The relinked row keeps its element (rows are keyed by place), while its [Relink] goes once the item is found.
    const back = anchor.closest('[role="listitem"]') ?? anchor
    setPopover({ section, anchor: anchor.getBoundingClientRect(), back, relink: { from: path, generation }, after: { current: null } })
    // R19: the old folder is read again first, so a name changed outside Engram shows in the search; a change it finds comes back
    //   as `library-changed` and the search re-reads.
    const slash = path.lastIndexOf('/')
    if (slash > 0) {
      const folder = path.slice(0, slash)
      agentClient.busCommand('library.refresh', { folder }).then(
        answer => {
          if (answer.errors.length > 0) {
            const where = answer.errors.map(row => `${escapeControls(row.path ?? folder)}: ${escapeControls(row.why)}`).join('; ')
            setResult({ warn: true, text: t('presetEditorC.rereadPartial', { why: where }) })
          }
        },
        (e: unknown) => setResult({ warn: true, text: t('presetEditorC.rereadFailed', { why: refusalText(e) }) }),
      )
    }
  }

  const relinkTo = async (from: string, to: string, generation: Promise<Generation>, back: Element | null) => {
    setPopover(null)
    focusBack(back)
    try {
      // An agent's relink is queued now, before its mounts are known — an edit pressed after the pick waits for it.
      const { answer, drafts } = agent !== undefined ? await agent.relink(from, to, generation) : await sendRelink(from, to, generation)
      if (answer.fixed.length > 0) onRelinked?.(new Map(answer.fixed.map(pair => [pair.from, pair.to])))
      const parts = [answer.more > 0 ? t('presetEditorC.relinkedMore', { n: String(answer.more) }) : t('presetEditorC.relinked')]
      if (answer.skipped.length === 1) parts.push(t('presetEditorC.relinkSkippedOne'))
      else if (answer.skipped.length > 1) parts.push(t('presetEditorC.relinkSkipped', { n: String(answer.skipped.length) }))
      if (answer.stopped) parts.push(t('presetEditorC.relinkStopped', { code: escapeControls(answer.stopped.code) }))
      if (drafts !== null) parts.push(t('presetDrafts.notFollowed', { why: drafts }))
      setResult({ warn: answer.skipped.length > 0 || Boolean(answer.stopped) || drafts !== null, text: parts.join(' · ') })
    } catch (e) {
      setResult({ warn: true, text: t('presetEditorC.relinkFailed', { why: refusalText(e) }) })
    }
  }

  const back = popover?.back ?? null
  const close = useCallback(
    (how: 'outside' | 'escape') => {
      setPopover(null)
      if (how === 'escape') focusBack(back)
      // A press outside moves the focus itself once its event is done; only a press on nothing focusable leaves it on <body>.
      else
        setTimeout(() => {
          if (document.activeElement === null || document.activeElement === document.body) focusBack(back)
        }, 0)
    },
    // focusBack reads only the stable root ref besides `back`.
    [back],
  )
  const sectionProps = (section: DraftSection): { onAdd?: () => void; addSelected?: AddSelected } => {
    if (readOnly || !isEntrySection(section)) return {}
    const enabled = source !== null && source.kinds.includes(SELECTION_WORDS[section])
    return {
      onAdd: () => openAdd(section),
      addSelected: {
        enabled,
        tooltip: t(enabled ? ADD_SELECTED[section] : SELECT_FIRST[section]),
        run: () => {
          if (source !== null) void addSelected(section, source.number)
        },
      },
    }
  }

  let open: ReactNode = null
  if (popover !== null) {
    const { section, anchor, relink, after } = popover
    const mode: AddItemsMode =
      relink !== null
        ? { kind: 'relink', from: relink.from, onPick: row => void relinkTo(relink.from, row.path, relink.generation, popover.back) }
        : {
            kind: 'add',
            present: new Set((lists?.[section] ?? []).map(e => e.path)),
            presetPath,
            onAdd: row => addPicked(section, row.path, after),
            // An agent's Default slot is no place in its order: the pick goes after no row and moves no insertion point.
            builtIn:
              agent !== undefined && section === 'presets'
                ? {
                    pick: (lists?.presets ?? []).some(e => e.path === BUILT_IN_DEFAULT)
                      ? null
                      : () => addPicked(section, BUILT_IN_DEFAULT, { current: null }),
                  }
                : undefined,
          }
    open = <AddItemsPopover key={`${section}:${relink?.from ?? ''}`} section={section} anchor={anchor} mode={mode} onClose={close} />
  }

  return {
    sectionProps,
    relink: readOnly ? null : openRelink,
    layer: (
      <>
        {result !== null ? (
          <p role="status" className="shrink-0 px-1" style={result.warn ? { color: 'var(--cue-warning)' } : undefined}>
            {result.text}
          </p>
        ) : null}
        {open}
      </>
    ),
    dismissResult: () => setResult(null),
  }
}