// The preset editor's add routes (PRD R23 – R25 · R19): the section header's "+" opens this popover — a search of that section's
//   kind where each pick goes into the draft, several per opening, after the insertion point (the last pressed row of the
//   section, R46; else at the end); "⇐" adds the selection of the library slot whose selection changed last, any slot — this editor's
//   own included (ADR-0524 d4 · `library-views:selection`'s first row with a selection); a not-found row's [Relink] opens the same
//   popover headed "Replace <name> with…" (SD41), pre-filled with the old name, and a pick runs `library.relink` — applied to the
//   library at once, no draft — and every draft of the daemon, this one included, follows the reply's pairs through the shell
//   (`followReply`).
// What cannot be added dims with the reason (ui-rules R8 · ADR-0524 d5): already added · the edited preset itself · another kind ·
//   "Would create a cycle" · "Conflicts with <name>" — the cycle and the conflict from the daemon (`preset.check` `candidates`). The
//   popover asks once per opening (a pick re-judges only "already added") and again on a library change or a reconnect while it stays
//   open; ⇐ asks when its source or the lists change (debounced as the draft check), a clean draft too, and waits for that answer —
//   the answer gives each selected path's kind. Until an answer, and on a failed one, the popover dims only what it knows itself.
//   A pick before the answer, or a ⇐ press between a list change and its answer, goes in and the draft's problem list shows any ⛔
//   (ADR-0524 d6). Known limits of the same kind:
//   - a conflict that only changes which backend a same-name skill loads on, inside an already-conflicting group, is not dimmed.
//   - a candidate on a mount gone since the daemon's last scan is judged from its catalog until the next scan.
//   - different spellings (case) of one path in a hand-written preset file are not dimmed as already added.
// The popover opens under the button pressed (`PopupSurface`, ADR-0493) and closes on a press outside it, Esc or a relink pick; the
//   focus goes back to where it came from — the "+" button, the relinked row — else the editor root, never <body>, so the editor's
//   keys (Ctrl+Z …) keep working right after. It also closes when the focus goes elsewhere (`useNonModalPopup`) and when its tab stops
//   being shown, and then moves no focus. A relink carries the `root_generation` read when the popover opened.
// LLM path: the same edits are `preset.add` (by path — also what ⇐ adds) and `library.relink`; the dimming is `preset.check`
//   `candidates`; a person's unsaved draft has none (known gap G52 · M93).
// An agent target (`AgentTargetEditor`) uses the same routes on its Presets area with no draft: a pick or a ⇐ add is attached at once
//   (`agent.attachPreset` — the LLM's command too), and a relink re-points the agent with every other reference to the old path.
//   Its "+" also shows the pinned "Built in" group at the top with `built-in/presets/default.yaml` (PRD R43) — a pick attaches it
//   (`agent.attachPreset {presets: ['built-in/presets/default.yaml']}`, which turns the Default slot on); while the slot is on it is dimmed as
//   already added — and the ordinary results leave it out. Each pick enters the agent's edit queue when it is picked (ADR-0503 d9).
//   Its ⇐ asks nothing: it dims only when the summary's known kinds hold no preset or every selected path is attached, and a press
//   sends every selected path — `agent.attachPreset` skips what it cannot attach and names it (PRD R24). Its "+" dims only what is
//   attached.
// The result line: a success goes after RESULT_CLEAR_MS or at the next edit; a warning stays until the next action.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'

import type { LibraryKind, LibraryRelinkOk, LibraryStatusOk, PresetCheckArgs, PresetCheckOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { isKeymapInstalled } from '../../commands/keybindings'
import { useRowHeight } from '../../device/pointer'
import { t, type StringKey } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { escapeControls } from '../../lib/launchText'
import { lastPart, pathKey, samePath } from '../../lib/libraryPath'
import { isNoAnswer, reasonCode } from '../../lib/refusalCode'
import { kindIcon } from '../../slots/library/kindIcon'
import { usePresetCandidates } from '../../slots/library/libraryQueries'
import { useLibrarySelection } from '../../slots/library/libraryViewStore'
import { Button } from '../ui/Button'
import { DIMMED } from '../ui/dimmed'
import type { Rect } from '../ui/floatingPlacement'
import { useNonModalPopup } from '../ui/nonModalPopup'
import { useOpenerPress } from '../ui/openerPress'
import { PopupSurface } from '../ui/PopupSurface'
import { SoftDisabledButton } from '../ui/SoftDisabledButton'
import { BUILT_IN_DEFAULT } from './agentTarget'
import type { AddSelected, SectionActions } from './EditorSection'
import type { SelectedRow } from './PresetEditor'
import { PRESET_CHECK_DELAY_MS, useDebounced } from './checkDelay'
import { followReply, relinkReplyMap } from './draftReplies'
import { entryArgs, type DraftEdit, type DraftLists, type DraftSection, type EntrySection } from './presetDraft'
import SearchList, { SEARCH_ROW_HEIGHT, type SearchRow } from './SearchList'

const SECTION_KINDS: Record<EntrySection, LibraryKind> = {
  presets: 'Preset',
  instructions: 'Instruction',
  skills: 'Skill',
  hooks: 'Hook',
  settings: 'Settings',
}

/** The shell's words for a selection's kinds (`ITEM_KINDS`, src-tauri/src/layout/library_view.rs) — an agent's ⇐ reads them. */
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

/** One path of a `preset.check` `candidates` answer. */
type CandidateRow = PresetCheckOk['candidates'][number]

/** Why a path cannot go into a section — the R8 reasons, and a path with no item. */
type SkipWhy = 'present' | 'itself' | 'cycle' | 'conflict' | 'kind' | 'missing'

/** The daemon's reason as the dimmed row's words: "Would create a cycle", "Conflicts with <name>". */
function blockedText(row: CandidateRow): string {
  if (row.code === 'preset-cycle') return t('presetEditorC.wouldCycle')
  const args = row.args as { name?: unknown } | null
  const name = typeof args?.name === 'string' ? args.name : (row.code ?? '')
  return t('presetEditorC.conflictsWith', { name: escapeControls(name) })
}

/** The words of each reason a path is skipped. */
function skipText(why: SkipWhy, row: CandidateRow): string {
  switch (why) {
    case 'present':
      return t('presetEditorC.alreadyAdded')
    case 'itself':
      return t('presetEditorC.cycle')
    case 'kind':
      return t('presetEditorC.otherKind')
    case 'missing':
      return t('presetEditorC.notInLibrary')
    case 'cycle':
    case 'conflict':
      return blockedText(row)
  }
}

/** ⇐'s selection judged for one section from the check's answer: the paths to add, in selection order, and the rest with why. */
interface Judged {
  fresh: string[]
  skipped: { why: SkipWhy; text: string }[]
}

/**
 * ⇐ for `section` (ui-rules R8 · ADR-0524 d5): a path fits by the kind the daemon answered, then is skipped when it is the edited
 * preset itself, already in the list, or blocked (a cycle, a skill-name conflict).
 */
function judgeSelection(section: EntrySection, rows: readonly CandidateRow[], presetPath: string | null, present: ReadonlySet<string>): Judged {
  const fresh: string[] = []
  const skipped: Judged['skipped'] = []
  for (const row of rows) {
    const why: SkipWhy | null =
      row.kind == null
        ? 'missing'
        : row.kind !== SECTION_KINDS[section]
          ? 'kind'
          : section === 'presets' && row.path === presetPath
            ? 'itself'
            : present.has(row.path)
              ? 'present'
              : row.code === 'preset-cycle'
                ? 'cycle'
                : row.code != null
                  ? 'conflict'
                  : null
    if (why === null) fresh.push(row.path)
    else skipped.push({ why, text: skipText(why, row) })
  }
  return { fresh, skipped }
}

/** How long a success line of the add routes stays. */
export const RESULT_CLEAR_MS = 4000

const BuiltInIcon = kindIcon('Preset')

const POPOVER_STYLE: CSSProperties = { width: 360, padding: 8, zIndex: 1000 }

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
      /** The daemon's dims of this opening, by `pathKey` → the reason; absent = none known (no answer yet, a failed one, an agent). */
      blocked?: ReadonlyMap<string, string>
    }
  | { kind: 'relink'; from: string; onPick: (row: SearchRow) => void }

export interface AddItemsPopoverProps {
  section: EntrySection
  /** The rectangle of the button it opens under. */
  anchor: Rect
  mode: AddItemsMode
  /** `outside` = a press outside it, which may have put the focus somewhere itself, or the focus went elsewhere; `tabHidden` = its tab is no longer shown. */
  onClose: (how: 'outside' | 'escape' | 'tabHidden') => void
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
  useNonModalPopup({ popup: ref, open: true, onEscape: () => onClose('escape'), onFocusLeft: () => onClose('outside') })
  // ADR-0539 decision 4: where the keymap runs, Esc is its `popup` row.
  const onOwnEscape = () => {
    if (!isKeymapInstalled()) onClose('escape')
  }
  const label = t(SEARCH_LABELS[section])
  const heading = mode.kind === 'relink' ? t('presetEditorC.replaceWith', { name: lastPart(mode.from) }) : null
  return (
    <PopupSurface
      ref={ref}
      anchor={{ kind: 'side', rect: anchor, side: 'bottom' }}
      role="dialog"
      aria-label={heading ?? label}
      // ADR-0237: while open, the chat area's Esc does not interrupt the turn.
      data-engram-overlay="1"
      style={POPOVER_STYLE}
      onTabHidden={() => onClose('tabHidden')}
      onBack={() => onClose('escape')}
      // A portal still bubbles React events to the slot: its own right-click menu must not open from here.
      onContextMenu={e => e.stopPropagation()}
    >
      {heading !== null ? <p className="px-1 pb-2 text-[13px] leading-5 font-semibold">{heading}</p> : null}
      {mode.kind === 'add' && mode.builtIn !== undefined ? (
        <BuiltInGroup
          onPick={mode.builtIn.pick}
          // The search field keeps the keys (Esc, ↑ / ↓) after a pick, also one made from the keyboard.
          focusField={() => ref.current?.querySelector<HTMLElement>('[data-autofocus]')?.focus()}
          onEscape={onOwnEscape}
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
                : (mode.blocked?.get(pathKey(row.path)) ?? null)
          }
          // Pinned above for an agent: not listed twice — by the daemon's path identity, a case-only rename of it included.
          hide={mode.builtIn !== undefined ? row => samePath(row.path, BUILT_IN_DEFAULT) : undefined}
          onPick={mode.onAdd}
          onEscape={onOwnEscape}
        />
      ) : (
        <SearchList
          kinds={[SECTION_KINDS[section]]}
          label={label}
          initialQuery={searchName(mode.from)}
          onPick={mode.onPick}
          onEscape={onOwnEscape}
        />
      )}
    </PopupSurface>
  )
}

/**
 * The pinned "Built in" group of an agent's "+" (PRD R43): `built-in/presets/default.yaml` by the Settings picker's name and its description;
 * `onPick` `null` = already added, dimmed with the reason as an ordinary result is (PRD R6) — a press does nothing.
 */
function BuiltInGroup({ onPick, focusField, onEscape }: { onPick: (() => void) | null; focusField: () => void; onEscape: () => void }) {
  const label = t('presetEditorC.builtInGroup')
  const added = onPick === null
  const rowHeight = useRowHeight(SEARCH_ROW_HEIGHT)
  return (
    <div role="group" aria-label={label} className="flex min-w-0 flex-col pb-1">
      <p className="px-2 pb-0.5 text-muted">{label}</p>
      <SoftDisabledButton
        data-builtin-default=""
        disabled={added}
        title={added ? t('presetEditorC.alreadyAdded') : BUILT_IN_DEFAULT}
        className="flex min-w-0 items-center gap-1.5 rounded-[var(--radius-control)] px-2 text-left hover:bg-[var(--row-hover-bg)]"
        style={{
          height: rowHeight,
          ...(added ? DIMMED : {}),
        }}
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
        <BuiltInIcon size={16} aria-hidden="true" className="shrink-0" />
        <span className="shrink-0 truncate">{t('presetEditorC.pickerDefault')}</span>
        <span className="min-w-0 flex-1 truncate text-muted">{t('agentPresets.defaultDescription')}</span>
        {added ? <span className="shrink-0 text-muted">{t('presetEditorC.alreadyAdded')}</span> : null}
      </SoftDisabledButton>
    </div>
  )
}

/** The [Relink] button of a not-found row (R19); `open` = its popover is. */
export function RelinkButton({ name, open, onOpen }: { name: string; open: boolean; onOpen: (anchor: Element) => void }) {
  const opener = useOpenerPress(open)
  return (
    <Button
      small
      aria-label={t('presetEditorC.relinkLabel', { name })}
      aria-haspopup="dialog"
      aria-expanded={open}
      onPointerDown={opener.onPointerDown}
      onClick={e => {
        e.stopPropagation()
        if (opener.closes(e)) return
        onOpen(e.currentTarget)
      }}
    >
      {t('presetEditorC.relink')}
    </Button>
  )
}

/** An agent attach's outcome: how many went in and the line about the ones the daemon skipped, or why nothing went in. */
export type AttachOutcome = { applied: number; skipped: string | null } | { failed: string }

/** Where an agent target's adds go instead of a draft. */
export interface AgentAttach {
  /**
   * Attaches `paths` — queued now, after the agent's edits before it (ADR-0503 d9) — after `after.current` as it is when its turn
   * comes (else at the end), which then moves to the last one attached. Nothing to attach answers 0 applied.
   */
  attach: (paths: string[], after: { current: string | null }) => Promise<AttachOutcome>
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
  /** The editor's root — where the sections' "+" are found and the focus goes back to. */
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
  sectionProps: (section: DraftSection) => SectionActions
  /** Opens the relink popover for a not-found row, under `anchor`; `null` in a read-only editor. */
  relink: ((section: DraftSection, path: string, anchor: Element) => void) | null
  /** The relink popover of that row is open. */
  relinkOpen: (section: DraftSection, path: string) => boolean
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
  /** This opening's dimming check — the lists as they were when it opened, every item of the section; `null` = none asked. */
  check: PresetCheckArgs | null
}
type Result = { text: string; warn: boolean }

const NOTHING = () => {}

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
  const summary = useLibrarySelection()
  // ADR-0524 d4: the slot whose selection changed last, any slot — the summary lists it first; this editor's own list too.
  const source = summary?.libraries.find(row => row.paths.length > 0) ?? null
  // The source row's identity: its number and stamp name one selection change, so a new source with the same paths asks anew.
  const sourceKey = source === null ? null : JSON.stringify([source.number, source.stamp, source.paths])
  const draft = agent === undefined && !readOnly
  // ADR-0524 d5: ⇐'s check — the lists shown (a clean draft's too) with the source's paths, asked again when either changes; the
  //   source identity goes through the debounce and the query key beside it.
  const selectionAsk = useMemo<{ args: PresetCheckArgs; source: string } | null>(() => {
    if (!draft || presetPath === null || lists === null || sourceKey === null) return null
    const [, , paths] = JSON.parse(sourceKey) as [number, number | null, string[]]
    return { args: { path: presetPath, ...entryArgs(lists), candidates: { section: null, paths } }, source: sourceKey }
  }, [draft, presetPath, lists, sourceKey])
  const settled = useDebounced(selectionAsk, PRESET_CHECK_DELAY_MS)
  const selectionCheck = usePresetCandidates(settled?.args ?? null, settled?.source ?? null)
  // Only an answer for the source shown now counts: it gives the kinds. Lists changed since it was asked (same source) still count.
  const forSource = settled !== null && settled.source === sourceKey
  const selectionAnswer = forSource ? selectionCheck.answer : null
  const selectionFailed = forSource ? selectionCheck.failed : null
  // An agent's ⇐ or pick and a picked relink finish after an await: they read the lists and the insertion point as they are then.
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
    // The section's first button is its "+".
    const plus = rootRef.current?.querySelector(`[data-editor-section="${section}"] button`)
    if (!plus) return
    setResult(null)
    const shown = latest.current.lists
    // ADR-0524 d5: one check per opening — only presets and skills can close a cycle or bring a conflict.
    const check: PresetCheckArgs | null =
      draft && presetPath !== null && shown !== null && (section === 'presets' || section === 'skills')
        ? { path: presetPath, ...entryArgs(shown), candidates: { section, paths: null } }
        : null
    setPopover({
      section,
      anchor: plus.getBoundingClientRect(),
      back: plus,
      relink: null,
      after: { current: insertionPoint(section) },
      check,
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

  /** ⇐ on a draft: adds the paths the answer lets in, after the insertion point, and names the rest in one line (PRD R24). */
  const addFromSelection = (section: EntrySection, rows: readonly CandidateRow[]) => {
    setResult(null)
    // Judged against the draft as it is at the press, adds of an earlier ⇐ not drawn yet included.
    const { fresh, skipped } = judgeSelection(section, rows, presetPath, present(section))
    if (fresh.length > 0) {
      dispatch?.({ type: 'add', section, entries: fresh.map(path => ({ path, backend: null })), after: insertionPoint(section) })
      notDrawn(section, fresh)
    }
    if (skipped.length === 0) return
    const count = (...whys: SkipWhy[]) => String(skipped.filter(skip => whys.includes(skip.why)).length)
    const parts = [t('presetEditorC.added', { n: String(fresh.length) })]
    if (count('itself', 'cycle') !== '0') parts.push(t('presetEditorC.skippedCycle', { n: count('itself', 'cycle') }))
    if (count('conflict') !== '0') parts.push(t('presetEditorC.skippedConflict', { n: count('conflict') }))
    if (count('kind') !== '0') parts.push(t('presetEditorC.skippedKind', { n: count('kind') }))
    if (count('missing') !== '0') parts.push(t('presetEditorC.skippedMissing', { n: count('missing') }))
    if (count('present') !== '0') parts.push(t('presetEditorC.skippedPresent', { n: count('present') }))
    // Skips by rule go by themselves; a press that added nothing stays.
    setResult({ warn: fresh.length === 0, text: parts.join(' · ') })
  }

  /** ⇐ on an agent: every selected path is sent; the daemon skips what it cannot attach and names it (PRD R24 · ADR-0503 d9). */
  const attachSelection = async (section: EntrySection, paths: string[]) => {
    if (agent === undefined) return
    setResult(null)
    const outcome = await agent.attach(paths, { current: insertionPoint(section) })
    if ('failed' in outcome) setResult({ warn: true, text: outcome.failed })
    else if (outcome.skipped !== null) {
      setResult({ warn: true, text: [t('presetEditorC.added', { n: String(outcome.applied) }), outcome.skipped].join(' · ') })
    }
  }

  /** "⇐" of `section`: on, or off with why (ui-rules R8 · R23 · ADR-0524 d5). */
  const addSelectedOf = (section: EntrySection): AddSelected => {
    const off = (tooltip: string): AddSelected => ({ enabled: false, tooltip, run: NOTHING })
    if (source === null) return off(t(SELECT_FIRST[section]))
    if (agent !== undefined) {
      // The agent slot asks nothing: it dims only on what the summary tells — empty kinds (a reveal not reported yet) are unknown.
      const { kinds, paths } = source
      const attached = present(section)
      if (kinds.length > 0 && !kinds.includes(SELECTION_WORDS[section])) return off(t('presetEditorC.otherKind'))
      if (paths.every(path => attached.has(path))) return off(t('presetEditorC.alreadyAdded'))
      return { enabled: true, tooltip: t(ADD_SELECTED[section]), run: () => void attachSelection(section, paths) }
    }
    if (selectionFailed !== null) return off(t('presetEditorC.selectionCheckFailed', { why: refusalText(selectionFailed) }))
    // Waiting for the answer for this source: off, with its usual words.
    if (selectionAnswer === null) return off(t(ADD_SELECTED[section]))
    const rows = selectionAnswer.candidates
    const { fresh, skipped } = judgeSelection(section, rows, presetPath, present(section))
    if (fresh.length === 0) return off([...new Set(skipped.map(skip => skip.text))].join(' · '))
    return { enabled: true, tooltip: t(ADD_SELECTED[section]), run: () => addFromSelection(section, rows) }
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
    setPopover({ section, anchor: anchor.getBoundingClientRect(), back, relink: { from: path, generation }, after: { current: null }, check: null })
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
      // With no mounts read the relink was never sent.
      const sent = (await generation).ok
      setResult({ warn: true, text: sent && isNoAnswer(e) ? t('pcLink.noAnswerChange') : t('presetEditorC.relinkFailed', { why: refusalText(e) }) })
    }
  }

  const back = popover?.back ?? null
  const close = useCallback(
    (how: 'outside' | 'escape' | 'tabHidden') => {
      setPopover(null)
      if (how === 'escape') focusBack(back)
      // A press outside moves the focus itself once its event is done; only a press on nothing focusable leaves it on <body>.
      else if (how === 'outside')
        setTimeout(() => {
          if (document.activeElement === null || document.activeElement === document.body) focusBack(back)
        }, 0)
    },
    // focusBack reads only the stable root ref besides `back`.
    [back],
  )
  const sectionProps = (section: DraftSection): SectionActions => {
    if (readOnly || !isEntrySection(section)) return {}
    return {
      onAdd: () => openAdd(section),
      addOpen: popover !== null && popover.relink === null && popover.section === section,
      addSelected: addSelectedOf(section),
    }
  }
  const relinkOpen = (section: DraftSection, path: string) => popover !== null && popover.section === section && popover.relink?.from === path

  // ADR-0524 d5: the popover's dims — the blocked rows of its opening's answer, while that answer holds.
  const popoverCheck = usePresetCandidates(popover?.check ?? null)
  const blocked = useMemo(
    () => new Map((popoverCheck.answer?.candidates ?? []).filter(row => row.code != null).map(row => [pathKey(row.path), blockedText(row)])),
    [popoverCheck.answer],
  )
  useEffect(() => {
    if (popoverCheck.failed !== null) console.error(`[AddItemsPopover] preset.check candidates failed: ${escapeControls(refusalText(popoverCheck.failed))}`)
  }, [popoverCheck.failed])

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
            blocked,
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
    relinkOpen,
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