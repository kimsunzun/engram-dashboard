// The preset editor's add routes (PRD R23 – R25 · R19): the section header's "+" opens this popover — a search of that section's
//   kind where each pick goes into the draft, several per opening, after the insertion point (the last pressed row of the
//   section, R46; else at the end); "⇐" adds the selection of the library slot touched last other than the editor's own (R24);
//   a not-found row's [Relink] opens the same popover headed "Replace <name> with…" (SD41), pre-filled with the old name, and a
//   pick runs `library.relink` — applied to the library at once, no draft — then rewrites this draft's rows by the reply's pairs.
// Already added rows show dimmed with "Already added" and a preset cannot pick itself. Deeper cycles and conflicts are not
//   dimmed here: the draft's `preset.check` shows them once added.
// The popover is placed by `FloatingLayer` (ADR-0493) and closes on a press outside it, Esc in its field or a relink pick; the
//   focus goes back to where it came from — the "+" button, the relinked row — else the editor root, never <body>, so the editor's
//   keys (Ctrl+Z …) keep working right after. A relink carries the `root_generation` read when the popover opened.
// LLM path: the same edits are `preset.add` (by path — also what ⇐ adds) and `library.relink`; a person's unsaved draft has none
//   (known gap G52 · M93).
// An agent target (`AgentTargetEditor`) uses the same routes on its Presets area with no draft: a pick or a ⇐ add is attached at once
//   (`agent.attachPreset` — the LLM's command too), and a relink re-points the agent with every other reference to the old path.

import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'

import type { LibraryKind, LibraryRelinkOk, LibraryStatusOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { libraryNumberAround } from '../../commands/focusScope'
import { t, type StringKey } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { escapeControls } from '../../lib/launchText'
import { lastPart } from '../../lib/libraryPath'
import { reasonCode } from '../../lib/refusalCode'
import { readLibraryView, refreshLibraryViewStates, useLibrarySelection } from '../../slots/library/libraryViewStore'
import FloatingLayer from '../ui/FloatingLayer'
import type { Rect } from '../ui/floatingPlacement'
import type { AddSelected } from './EditorSection'
import type { SelectedRow } from './PresetEditor'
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
    case 'mount-read-only':
      return t('presetEditorC.whyReadOnly')
    case 'root-generation-stale':
      return t('presetEditorC.whyStale')
    default:
      return t('presetEditorC.whyOther', { code: escapeControls(code) })
  }
}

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
  /** `presetPath` = the edited preset, which cannot pick itself; `null` = an agent target. */
  | { kind: 'add'; present: ReadonlySet<string>; presetPath: string | null; onAdd: (row: SearchRow) => void }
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
  /** Attaches `paths` after `after` (else at the end), one call after another in call order. */
  attach: (paths: string[], after: string | null) => Promise<AttachOutcome>
  /**
   * `library.relink` — it re-points the agent's reference with every other one — queued after the agent's edits before it, so an edit
   * queued after it sees the agent as the relink left it. Resolves its answer; rejects with its refusal.
   */
  relink: (from: string, to: string, generation: LibraryStatusOk['root_generation']) => Promise<LibraryRelinkOk>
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
} & ({ dispatch: (edit: DraftEdit) => void; agent?: undefined } | { agent: AgentAttach; dispatch?: undefined })

export interface PresetAdding {
  /** "+" and "⇐" for a section header (`EditorSection`); none for folders (piece E) or a read-only editor. */
  sectionProps: (section: DraftSection) => { onAdd?: () => void; addSelected?: AddSelected }
  /** Opens the relink popover for a not-found row, under `anchor`; `null` in a read-only editor. */
  relink: ((section: DraftSection, path: string, anchor: Element) => void) | null
  /** The open popover and the result line of the last ⇐ or relink — rendered once, under the problem list. */
  layer: ReactNode
}

type Generation = { ok: true; generation: LibraryStatusOk['root_generation'] } | { ok: false; error: unknown }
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

/** The editor's add routes — what `PresetEditor` wires into its section headers, its not-found rows and its body. */
export function usePresetAdding({ rootRef, presetPath, lists, selected, readOnly, dispatch, agent }: PresetAddingInput): PresetAdding {
  const [popover, setPopover] = useState<Popover | null>(null)
  const [result, setResult] = useState<Result | null>(null)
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
  // An agent's picks wait for the answer of the one before — each goes after the last one that went in.
  const picking = useRef<Promise<void>>(Promise.resolve())

  const insertionPoint = (section: EntrySection): string | null => {
    const row = latest.current.selected
    return row !== null && row.section === section && row.chain.length === 0 ? row.path : null
  }
  const present = (section: EntrySection) => new Set((latest.current.lists?.[section] ?? []).map(e => e.path))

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
    picking.current = picking.current.then(async () => {
      setResult(null)
      const outcome = await agent.attach([path], after.current)
      if ('failed' in outcome) {
        setResult({ warn: true, text: outcome.failed })
        return
      }
      if (outcome.applied > 0) after.current = path
      if (outcome.skipped !== null) setResult({ warn: true, text: outcome.skipped })
    })
  }

  const addSelected = async (section: EntrySection, number: number) => {
    setResult(null)
    // A number shown in another window is held here only as of its last read, so read it afresh before taking its paths — and
    //   add nothing from the copy held when that read fails.
    const failed = await refreshLibraryViewStates()
    if (failed !== null) {
      setResult({ warn: true, text: t('presetEditorC.selectionReadFailed', { n: String(number), why: escapeControls(failed) }) })
      return
    }
    const view = readLibraryView(number)
    if (view === null) {
      setResult({ warn: true, text: t('presetEditorC.selectionReadFailed', { n: String(number), why: t('presetEditorC.whyNoSelection') }) })
      return
    }
    const { selection: paths, selection_kinds: kinds } = view.state
    const word = SELECTION_WORDS[section]
    let fitting: string[] = []
    const unread: unknown[] = []
    if (kinds.length === 1 && kinds[0] === word) fitting = paths
    else if (kinds.includes(word)) {
      // A mixed selection carries no kind per path: each one's own row says it. A read that fails skips only its path (R24).
      const reads = await Promise.allSettled(paths.map(path => agentClient.busCommand('library.read', { path })))
      reads.forEach((read, i) => {
        if (read.status === 'rejected') unread.push(read.reason)
        else if (read.value.row.kind === SECTION_KINDS[section]) fitting.push(paths[i])
      })
    }
    const otherKind = paths.length - fitting.length - unread.length
    const cycle = section === 'presets' && presetPath !== null ? fitting.filter(path => path === presetPath).length : 0
    const already = present(section)
    const fresh = fitting.filter(path => !(section === 'presets' && path === presetPath) && !already.has(path))
    const repeated = fitting.length - cycle - fresh.length
    // An agent's add counts what the daemon attached, and says what it skipped.
    let added = fresh.length
    let daemonSkipped: string | null = null
    if (fresh.length > 0) {
      if (agent === undefined) {
        dispatch({ type: 'add', section, entries: fresh.map(path => ({ path, backend: null })), after: insertionPoint(section) })
      } else {
        const outcome = await agent.attach(fresh, insertionPoint(section))
        if ('failed' in outcome) {
          setResult({ warn: true, text: outcome.failed })
          return
        }
        added = outcome.applied
        daemonSkipped = outcome.skipped
      }
    }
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
      setResult({ warn: added === 0 || daemonSkipped !== null, text: parts.join(' · ') })
    }
  }

  const openRelink = (section: DraftSection, path: string, anchor: Element) => {
    if (!isEntrySection(section)) return
    setResult(null)
    // The mounts as they are now: a relink picked after one of them moved is refused (`root-generation-stale`), as the list's New.
    const generation: Promise<Generation> = agentClient.busCommand('library.status', {}).then(
      status => ({ ok: true, generation: status.root_generation }),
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
    const mounts = await generation
    if (!mounts.ok) {
      setResult({ warn: true, text: t('presetEditorC.relinkFailed', { why: refusalText(mounts.error) }) })
      return
    }
    try {
      const answer =
        agent !== undefined
          ? await agent.relink(from, to, mounts.generation)
          : await agentClient.busCommand('library.relink', { from, to, root_generation: mounts.generation })
      if (agent === undefined && answer.fixed.length > 0) {
        dispatch({ type: 'applyPathMap', map: Object.fromEntries(answer.fixed.map(pair => [pair.from, pair.to])) })
      }
      const parts = [answer.more > 0 ? t('presetEditorC.relinkedMore', { n: String(answer.more) }) : t('presetEditorC.relinked')]
      if (answer.skipped.length === 1) parts.push(t('presetEditorC.relinkSkippedOne'))
      else if (answer.skipped.length > 1) parts.push(t('presetEditorC.relinkSkipped', { n: String(answer.skipped.length) }))
      if (answer.stopped) parts.push(t('presetEditorC.relinkStopped', { code: escapeControls(answer.stopped.code) }))
      setResult({ warn: answer.skipped.length > 0 || Boolean(answer.stopped), text: parts.join(' · ') })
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
  }
}