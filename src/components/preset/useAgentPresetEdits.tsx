// An agent target's edits of its Presets area (PRD R31 · R32 · SD21 · SD22 · E3): "+" and "⇐" attach presets (`agent.attachPreset`,
//   after the selected attached row, else at the end), × detaches (`agent.detachPreset`; `built-in/presets/default.yaml` is asked first —
//   ADR-0498 d2), ⋮⋮ and Alt+↑ / Alt+↓ reorder (`agent.reorderPresets` with the `base_rev` of the view at the move's turn), and a
//   not-found row's [Relink] re-points it (`library.relink`). Each is one bus command applied at once — the LLM's command too.
// Each but the relink answers the agent's new view: it goes into the shared cache (`putAgentPresetsView`) — every view of that agent
//   in this window shows it, with no read after it (a read already in flight answers that view instead of its own and is followed by
//   one more read). Edits go out one at a time, in press order, each built when its turn comes from the view as it is then (the
//   answer of the edit before it): a second Alt+↓ moves the row on from where the first left it, and a row gone since the press is not
//   sent but said to be stale. A relink reads the agent after it; when the relink fails or that read fails, the next edit reads the
//   agent first. A refused or failed edit says why at the spot (failure-reporting rule a) — an attach
//   on the add routes' result line, the others on the editor's line — and the agent is read again; a stale `base_rev` says the
//   presets changed since they were read.
// Focus: after a detach, the row now in the detached row's place (the one before, for the last), else the editor root; after a move,
//   the moved row; a confirmation closed with Cancel, or an edit that failed, hands it back to where it came from.

import { useEffect, useLayoutEffect, useRef, type ReactNode, type RefObject } from 'react'

import type { AgentPresetsOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { isNoAnswer, reasonCode } from '../../lib/refusalCode'
import { invalidateLibrary, putAgentPresetsView, refreshAgentPresets } from '../../slots/library/libraryQueries'
import { installLibraryViewStore, refreshLibraryViewStates } from '../../slots/library/libraryViewStore'
import { useConfirm } from '../ui/ConfirmDialog'
import { useCloseHold } from '../window/lightWindow'
import { relinkWarns, sendRelink, usePresetAdding, type AgentAttach, type PresetAdding, type PresetAddingInput, type RelinkSent } from './AddItemsPopover'
import { BUILT_IN_DEFAULT } from './agentTarget'
import type { AgentTargetEdits } from './AgentTargetEditor'
import type { SectionActions } from './EditorSection'
import { keyOf } from './EditorRows'
import { focusStillIn } from './lateFocus'
import type { SelectedRow } from './PresetEditor'
import type { DropAt } from './useSectionReorder'
import type { DraftLists, RootGeneration } from './presetDraft'

const NO_LISTS: Omit<DraftLists, 'presets'> = { instructions: [], skills: [], hooks: [], settings: [], folders: [] }

/** Why an agent preset edit, or one preset of it, did not go through — from the refusal's code and args (a skipped row has both). */
export function editWhy(e: unknown): string {
  const code = reasonCode(e)
  switch (code) {
    case null:
      return escapeControls(e instanceof Error ? e.message : String(e))
    // The target agent itself: the roster has no such agent (`NOT_FOUND` with no reason code), or it went while the edit ran.
    case 'NOT_FOUND':
      return t('agentPresetsEdit.whyAgentGone')
    case 'not-found':
      return typeof (e as { args?: { agent?: unknown } | null }).args?.agent === 'string'
        ? t('agentPresetsEdit.whyAgentGone')
        : t('agentPresetsEdit.whyNotFound')
    case 'wrong-kind':
      return t('agentPresetsEdit.whyWrongKind')
    case 'already-present':
      return t('agentPresetsEdit.whyAlreadyPresent')
    case 'item-path-invalid':
      return t('agentPresetsEdit.whyItemPathInvalid')
    case 'library-unavailable': {
      const mount = (e as { args?: { mount?: unknown } }).args?.mount
      return typeof mount === 'string'
        ? t('agentPresetsEdit.whyMountUnavailable', { mount: escapeControls(mount) })
        : t('agentPresetsEdit.whyLibraryUnavailable')
    }
    case 'root-generation-stale':
      return t('agentPresetsEdit.whyStale')
    case 'rev-mismatch':
      return t('agentPresetsEdit.whyRevMismatch')
    case 'reorder-order-mismatch':
      return t('agentPresetsEdit.whyOrderMismatch')
    case 'default-preset-detach':
      return t('agentPresetsEdit.whyDefaultDetach')
    default:
      return t('agentPresetsEdit.whyOther', { code: escapeControls(code) })
  }
}

/** Where the focus goes once an answer is shown: the row `key` (`null` = the editor root); `undefined` = it stays. */
type Refocus = string | null | undefined

/**
 * One edit, built when its turn comes from the view as it is then: what it answered, or `skip` = nothing to send — with the line
 * saying why (`null` = nothing to say); a line means the presets changed since the press, so the agent is read again.
 */
type Step<T> = (now: AgentPresetsOk) => Promise<{ view: AgentPresetsOk; refocus: Refocus; value: T } | { skip: string | null }>

type Sent<T> = { ok: true; value: T } | { ok: false; line: string | null }

/** The paths of the Presets area in order — `built-in/presets/default.yaml` first while the Default slot is on. */
function topPaths(view: AgentPresetsOk): string[] {
  return [...(view.default_preset ? [BUILT_IN_DEFAULT] : []), ...view.presets]
}

/** The row keys of the Presets area in order. */
function topKeys(view: AgentPresetsOk): string[] {
  return topPaths(view).map(path => keyOf('presets', [], path))
}

/** The place of `path` in `list` nearest to `near` (a preset attached twice is there twice); -1 = not there. */
function nearest(list: readonly string[], path: string, near: number): number {
  let best = -1
  list.forEach((p, i) => {
    if (p === path && (best < 0 || Math.abs(i - near) < Math.abs(best - near))) best = i
  })
  return best
}

export interface AgentPresetEditsInput {
  agentId: string
  /** The editor's root — its rows, and where the focus goes when no row is left. */
  rootRef: RefObject<HTMLElement | null>
  /** The last read of `agent.presets`. */
  read: AgentPresetsOk | undefined
  /** `library.status` `root_generation` — sent with each edit; `null` = not known (the current mounts). */
  rootGeneration: RootGeneration | null
  edits: AgentTargetEdits
  /** The editor's selected row — an attached preset row is the insertion point of an attach. */
  selected: SelectedRow | null
  /** Writes the editor's failure line; `null` clears it. */
  say: (line: string | null) => void
  /** A relink went through: the rows it re-pointed, old path → new. */
  onRelinked?: PresetAddingInput['onRelinked']
}

export interface AgentPresetEdits {
  /** The view to show — the read, which an edit's answer replaces in the cache. */
  view: AgentPresetsOk | undefined
  /** × on the Presets row of `path`; `null` = off. */
  detach: ((path: string) => void) | null
  /**
   * ⋮⋮ · Alt+↑ / Alt+↓: move the attached preset `rowKey`, at `from` when the move began — beside the row `drop` names (a drag), else
   * by `to - from` places; `null` = off.
   */
  reorder: ((from: number, to: number, rowKey: string, drop?: DropAt) => void) | null
  /** [Relink] of a not-found row; `null` = off. */
  relink: PresetAdding['relink']
  relinkOpen: PresetAdding['relinkOpen']
  /** "+" and "⇐" of the Presets head; empty = off. */
  head: SectionActions
  /** The add / relink popover with its result line, and the confirmation — rendered once in the editor. */
  layer: ReactNode
}

/** The edits of one agent target. */
export function useAgentPresetEdits({
  agentId,
  rootRef,
  read,
  rootGeneration,
  edits,
  selected,
  say,
  onRelinked,
}: AgentPresetEditsInput): AgentPresetEdits {
  // The view a queued edit builds from when its turn comes: the last read, or an answer put after it — set at once, not at the next
  //   render.
  const now = useRef(read)
  const seenRead = useRef(read)
  if (read !== seenRead.current) {
    seenRead.current = read
    now.current = read
  }
  // Views put since this render (`take`): `read` here is behind them until the next render, which reads them from the cache. Not
  //   `now.current !== read`: the cache keeps the old object for an equal answer, so `read` would never catch up.
  const taken = useRef(0)
  const drawnTaken = taken.current
  // A relink failed (a transport failure may still have applied it) or went through with the read after it failed: `now` may predate
  //   it, so the next edit reads the agent first.
  const stale = useRef(false)
  /** A view newer than the last read — an edit's answer or a read in an edit's turn: the next turn builds from it, every view shows it. */
  const take = (view: AgentPresetsOk) => {
    now.current = view
    taken.current += 1
    putAgentPresetsView(agentId, view)
  }
  const generation = useRef(rootGeneration)
  generation.current = rootGeneration
  // ADR-0503 d9: every edit of this slot — "+" and "Built in" picks, ⇐, ×, the detach-default confirmation's Detach, Alt+↑ / Alt+↓,
  //   a drop, a relink pick — enters this one queue at its press (one in flight, press order) and clears the lines then (`pressed`).
  //   Whatever it must read first (⇐'s selection and rows, the relink's mounts) is started at the press — the clicked selection, the
  //   mounts as the popover opened — and awaited in its own turn, never before it enters: an edit pressed meanwhile would otherwise
  //   overtake it.
  const queue = useRef<Promise<unknown>>(Promise.resolve())
  // The edits queued and not finished — while any is, the drawn list may be behind the view the next turn sees (`reorder`).
  const inFlight = useRef(0)
  /** Runs `work` after everything queued before it — an edit, or a relink. */
  const enqueue = <T,>(work: () => Promise<T>): Promise<T> => {
    inFlight.current += 1
    const done = queue.current.then(work).finally(() => {
      inFlight.current -= 1
    })
    queue.current = done.catch(() => undefined)
    return done
  }
  // ADR-0591: a light window waits for what is queued, and stays open when a line about it has to be read.
  const hold = useCloseHold()
  const confirm = useConfirm()
  // The add routes' result line goes at the next edit (`usePresetAdding`, below).
  const dismissResult = useRef<() => void>(() => {})

  // ⇐ reads the library slots' selections from the shell's view states — this window may show no library slot to have started that.
  //   A failure is kept and logged by the store; ⇐ then stays off.
  const attachOn = edits.attach === true
  useEffect(() => {
    if (attachOn) void installLibraryViewStore().then(listening => (listening ? refreshLibraryViewStates() : undefined))
  }, [attachOn])

  /** An answer moves only a focus still on a row, or dropped to <body> (a closed confirmation, a removed row) — not one the person put elsewhere meanwhile. */
  const mayMoveFocus = () => focusStillIn(rootRef.current, '[data-row-key]')
  const focusBack = (origin: Element | null) => {
    if (!mayMoveFocus()) return
    const target = origin?.isConnected ? origin : rootRef.current
    if (target instanceof HTMLElement) target.focus()
  }

  // The focus the last answer asked for, placed in the first render after it was put (`drawnTaken`), which draws its rows — not on a
  //   change of `read`, which keeps its object for an answer equal to the view drawn.
  const refocusing = useRef<Refocus>(undefined)
  useLayoutEffect(() => {
    const key = refocusing.current
    const root = rootRef.current
    if (key === undefined || !root) return
    refocusing.current = undefined
    if (!mayMoveFocus()) return
    const row = key === null ? undefined : [...root.querySelectorAll<HTMLElement>('[data-row-key]')].find(el => el.getAttribute('data-row-key') === key)
    ;(row ?? root).focus()
  }, [drawnTaken]) // eslint-disable-line react-hooks/exhaustive-deps

  /**
   * A press of an edit: the editor's line and the add routes' result line go now — not when its turn comes, which would erase the
   * answer of an edit queued before it (a relink's "Relinked", a refused ×) before it is seen.
   */
  const pressed = () => {
    say(null)
    dismissResult.current()
  }

  /**
   * Queues one edit after the ones before it. Its answer is put into the cache; a failure reads the agent (and, after a stale root
   * generation, the library status) again and resolves its `failLine` — or, once the edit was sent and got no answer, that it may
   * have been made — written on the editor's line too unless `quiet`. `press`
   * false = a press that moves nothing (`reorder` judges it), which leaves the lines as they are. `partly` = the answer has a line
   * to read though the edit went through.
   */
  const send = <T,>(
    step: Step<T>,
    failLine: (e: unknown) => string,
    quiet = false,
    press = true,
    partly: (value: T) => boolean = () => false,
  ): Promise<Sent<T>> => {
    if (press) pressed()
    const run = async (): Promise<Sent<T>> => {
      let view = now.current
      // No view yet: no control that queues an edit is drawn before the first read.
      if (view === undefined) return { ok: false, line: null }
      let sent = false
      try {
        if (stale.current) {
          view = await agentClient.busCommand('agent.presets', { target: agentId })
          stale.current = false
          take(view)
        }
        sent = true
        const done = await step(view)
        if ('skip' in done) {
          if (done.skip !== null) {
            if (!quiet) say(done.skip)
            void refreshAgentPresets(agentId)
          }
          return { ok: false, line: done.skip }
        }
        refocusing.current = done.refocus
        take(done.view)
        return { ok: true, value: done.value }
      } catch (e) {
        const line = sent && isNoAnswer(e) ? t('pcLink.noAnswerChange') : failLine(e)
        if (!quiet) say(line)
        void (reasonCode(e) === 'root-generation-stale' ? invalidateLibrary() : refreshAgentPresets(agentId))
        return { ok: false, line }
      }
    }
    const sent = enqueue(run)
    hold(sent.then(s => (s.ok ? !partly(s.value) : s.line === null)))
    return sent
  }

  // The add routes show the outcome on their own result line (`usePresetAdding`). `after` is read when the attach's turn comes and
  //   moves to the last preset it attached — a pick queued behind it goes after that one.
  const attach: AgentAttach['attach'] = async (presets, after) => {
    const sent = await send<{ applied: number; skipped: string | null }>(
      async view => {
        // A second "Built in" pick queued before the first answered: the Default slot is on now, so there is nothing to add.
        const paths = view.default_preset ? presets.filter(path => path !== BUILT_IN_DEFAULT) : presets
        if (paths.length === 0) return { skip: null }
        const answer = await agentClient.busCommand('agent.attachPreset', {
          target: agentId,
          presets: paths,
          after: after.current,
          root_generation: generation.current,
        })
        if (answer.applied.length > 0) after.current = answer.applied[answer.applied.length - 1]
        const items = answer.skipped.map(row => t('agentPresetsEdit.skippedItem', { item: escapeControls(row.item), why: editWhy(row) }))
        const skipped = items.length > 0 ? t('agentPresetsEdit.skipped', { n: String(items.length), items: items.join('; ') }) : null
        return { view: answer.view, refocus: undefined, value: { applied: answer.applied.length, skipped } }
      },
      e => t('agentPresetsEdit.attachFailed', { why: editWhy(e) }),
      true,
      true,
      ({ skipped }) => skipped !== null,
    )
    return sent.ok ? sent.value : sent.line === null ? { applied: 0, skipped: null } : { failed: sent.line }
  }

  const detachNow = (path: string, yes: boolean, origin: Element | null) => {
    void send(
      async view => {
        const before = topKeys(view)
        const at = before.indexOf(keyOf('presets', [], path))
        // Gone since the press — detached, or relinked to another path: the agent as it is now is read again.
        if (at < 0) return { skip: t('agentPresetsEdit.detachStale') }
        const next = await agentClient.busCommand('agent.detachPreset', {
          target: agentId,
          presets: [path],
          ...(yes ? { yes: true } : {}),
          root_generation: generation.current,
        })
        const after = topKeys(next)
        return { view: next, refocus: after[Math.min(at, after.length - 1)] ?? null, value: null }
      },
      e => t('agentPresetsEdit.detachFailed', { why: editWhy(e) }),
    ).then(sent => {
      if (!sent.ok) focusBack(origin)
    })
  }
  const detach = (path: string) => {
    const origin = document.activeElement
    if (path !== BUILT_IN_DEFAULT) {
      detachNow(path, false, origin)
      return
    }
    // ADR-0498 d2: the daemon refuses turning the Default slot off without `yes` (CONFLICT `default-preset-detach`).
    void confirm
      .ask({
        testId: 'detach-default',
        title: t('agentPresetsEdit.detachDefaultTitle'),
        body: t('agentPresetsEdit.detachDefaultBody'),
        confirmLabel: t('agentPresetsEdit.detach'),
        hideId: 'detach-default',
      })
      .then(answer => {
        if (answer === 'confirm') detachNow(path, true, origin)
        else focusBack(origin)
      })
  }

  const reorder = (from: number, to: number, rowKey: string, drop?: DropAt) => {
    // The row (an attached preset's row key is its path) and where it goes, as when the move began — beside a row for a drag, by a
    //   distance for a key; where those rows are and the `base_rev` come from the view its turn sees.
    const path = rowKey
    if (from === to) return
    // A key that moves nothing in the drawn list leaves the lines only while no edit is queued and no view was put since the list was
    //   drawn — then the drawn list is the view its turn sees. Otherwise that list may be behind (the clamp below can still move the
    //   row), so the press counts as a move and clears the lines at once (ADR-0503 d9). It is queued either way.
    const moves =
      drop !== undefined || (to >= 0 && to < (read?.presets.length ?? 0)) || inFlight.current > 0 || taken.current !== drawnTaken
    void send(
      async view => {
        const at = nearest(view.presets, path, from)
        if (at < 0) return { skip: t('agentPresetsEdit.reorderStale') }
        const order = [...view.presets]
        order.splice(at, 1)
        if (drop === undefined) {
          // Clamped: already at that end is no move — as Alt+↑ on the first row. `useSectionReorder` sends a key's step unchecked
          //   (its drawn list may be behind this view).
          order.splice(Math.min(Math.max(at + to - from, 0), view.presets.length - 1), 0, path)
        } else {
          const beside = nearest(view.presets, drop.rowKey, to)
          if (beside < 0) return { skip: t('agentPresetsEdit.reorderStale') }
          // Dropped on itself: no move.
          if (beside === at) return { skip: null }
          const place = beside > at ? beside - 1 : beside
          order.splice(drop.side === 'before' ? place : place + 1, 0, path)
        }
        if (order.every((p, i) => p === view.presets[i])) return { skip: null }
        const next = await agentClient.busCommand('agent.reorderPresets', {
          target: agentId,
          order,
          base_rev: view.base_rev,
          root_generation: generation.current,
        })
        return { view: next, refocus: keyOf('presets', [], path), value: null }
      },
      e => (reasonCode(e) === 'rev-mismatch' ? t('agentPresetsEdit.reorderStale') : t('agentPresetsEdit.reorderFailed', { why: editWhy(e) })),
      false,
      moves,
    )
  }

  // What "+" dims as already there (`built-in/presets/default.yaml` while the Default slot is on), and the insertion point: the selected row when
  //   it is an attached preset still there.
  const view = read
  const presets = view ? [...(view.default_preset ? [BUILT_IN_DEFAULT] : []), ...view.presets] : null
  const lists: DraftLists | null = presets ? { presets: presets.map(path => ({ path, backend: null })), ...NO_LISTS } : null
  const after =
    selected !== null && selected.index !== null && selected.chain.length === 0 && view?.presets.includes(selected.path) === true
      ? selected
      : null
  const adding = usePresetAdding({
    rootRef,
    presetPath: null,
    lists,
    selected: after,
    readOnly: !(edits.attach || edits.relink),
    onRelinked,
    agent: {
      attach,
      // The relink answers no view: the agent is read in the same turn, so an edit queued after it builds from what it left. A failed
      //   relink (a transport failure may have applied it) or a failed read after it leaves the next edit to read the agent first
      //   (`stale`).
      relink: (from, to, mounts) => {
        pressed()
        const relinked = enqueue(async () => {
          let sent: RelinkSent
          try {
            sent = await sendRelink(from, to, mounts)
          } catch (e) {
            stale.current = true
            void refreshAgentPresets(agentId)
            throw e
          }
          try {
            const view = await agentClient.busCommand('agent.presets', { target: agentId })
            stale.current = false
            take(view)
          } catch (e) {
            console.error(`[useAgentPresetEdits] agent.presets after library.relink failed: ${escapeControls(String(e))}`)
            stale.current = true
            void refreshAgentPresets(agentId)
          }
          return sent
        })
        hold(relinked.then(sent => !relinkWarns(sent), () => false))
        return relinked
      },
    },
  })
  dismissResult.current = adding.dismissResult
  return {
    view,
    detach: edits.detach ? detach : null,
    reorder: edits.reorder ? reorder : null,
    relink: edits.relink ? adding.relink : null,
    relinkOpen: adding.relinkOpen,
    head: edits.attach ? adding.sectionProps('presets') : {},
    layer: (
      <>
        {adding.layer}
        {confirm.dialog}
      </>
    ),
  }
}