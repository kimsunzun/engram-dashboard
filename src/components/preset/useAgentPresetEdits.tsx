// An agent target's edits of its Presets area (PRD R31 · R32 · SD21 · SD22 · E3): "+" and "⇐" attach presets (`agent.attachPreset`,
//   after the selected attached row, else at the end), × detaches (`agent.detachPreset`; `built-in/default` is asked first —
//   ADR-0498 d2), ⋮⋮ and Alt+↑ / Alt+↓ reorder (`agent.reorderPresets` with the `base_rev` of the view at the move's turn), and a
//   not-found row's [Relink] re-points it (`library.relink`). Each is one bus command applied at once — the LLM's command too.
// Each but the relink answers the agent's new view: it goes into the shared cache (`putAgentPresetsView`) — every view of that agent
//   in this window shows it, with no read after it (a read already in flight still lands and is followed by one more read). Edits go out one at a time, in order, each built when its turn comes from the
//   view as it is then (the answer of the edit before it): a second Alt+↓ moves the row on from where the first left it, and a row
//   gone since the press is not sent but said to be stale. A relink runs in the same queue and reads the agent after it. A refused or
//   failed edit says why at the spot (failure-reporting rule a) — an attach on the add routes' result line, the others on the editor's
//   line — and the agent is read again; a stale `base_rev` says the presets changed since they were read.
// Focus: after a detach, the row now in the detached row's place (the one before, for the last), else the editor root; after a move,
//   the moved row; a confirmation closed with Cancel, or an edit that failed, hands it back to where it came from.

import { useEffect, useLayoutEffect, useRef, type ReactNode, type RefObject } from 'react'

import type { AgentPresetsOk, LibraryRelinkOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { reasonCode } from '../../lib/refusalCode'
import { invalidateLibrary, putAgentPresetsView, refreshAgentPresets } from '../../slots/library/libraryQueries'
import { installLibraryViewStore, refreshLibraryViewStates } from '../../slots/library/libraryViewStore'
import { useConfirm } from '../ui/ConfirmDialog'
import { usePresetAdding, type AttachOutcome, type PresetAdding } from './AddItemsPopover'
import { BUILT_IN_DEFAULT } from './agentTarget'
import type { AgentTargetEdits } from './AgentTargetEditor'
import type { AddSelected } from './EditorSection'
import { keyOf } from './EditorRows'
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

/** The row keys of the Presets area in order — `built-in/default` first while the Default slot is on. */
function topKeys(view: AgentPresetsOk): string[] {
  return [...(view.default_preset ? [BUILT_IN_DEFAULT] : []), ...view.presets].map(path => keyOf('presets', [], path))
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
  /** "+" and "⇐" of the Presets head; empty = off. */
  head: { onAdd?: () => void; addSelected?: AddSelected }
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
}: AgentPresetEditsInput): AgentPresetEdits {
  // The view a queued edit builds from when its turn comes: the last read, or an answer put after it — set at once, not at the next
  //   render.
  const now = useRef(read)
  const seenRead = useRef(read)
  if (read !== seenRead.current) {
    seenRead.current = read
    now.current = read
  }
  const generation = useRef(rootGeneration)
  generation.current = rootGeneration
  const queue = useRef<Promise<unknown>>(Promise.resolve())
  /** Runs `work` after everything queued before it — an edit, or a relink. */
  const enqueue = <T,>(work: () => Promise<T>): Promise<T> => {
    const done = queue.current.then(work)
    queue.current = done.catch(() => undefined)
    return done
  }
  const confirm = useConfirm()

  // ⇐ reads the library slots' selections from the shell's view states — this window may show no library slot to have started that.
  //   A failure is kept and logged by the store; ⇐ then stays off.
  const attachOn = edits.attach === true
  useEffect(() => {
    if (attachOn) void installLibraryViewStore().then(listening => (listening ? refreshLibraryViewStates() : undefined))
  }, [attachOn])

  const focusBack = (origin: Element | null) => {
    const target = origin?.isConnected ? origin : rootRef.current
    if (target instanceof HTMLElement) target.focus()
  }

  // The focus the last answer asked for, placed once its rows are drawn.
  const refocusing = useRef<Refocus>(undefined)
  useLayoutEffect(() => {
    const key = refocusing.current
    const root = rootRef.current
    if (key === undefined || !root) return
    refocusing.current = undefined
    // Only a focus still on a row, or dropped to <body> (a closed confirmation, a removed row), is moved — not one the person put elsewhere meanwhile.
    const active = document.activeElement
    if (active !== null && active !== document.body && !(root.contains(active) && active.closest('[data-row-key]') !== null)) return
    const row = key === null ? undefined : [...root.querySelectorAll<HTMLElement>('[data-row-key]')].find(el => el.getAttribute('data-row-key') === key)
    ;(row ?? root).focus()
  }, [read]) // eslint-disable-line react-hooks/exhaustive-deps

  /**
   * Queues one edit after the ones before it. Its answer is put into the cache; a failure reads the agent (and, after a stale root
   * generation, the library status) again and resolves its `failLine` — written on the editor's line too unless `quiet`.
   */
  const send = <T,>(step: Step<T>, failLine: (e: unknown) => string, quiet = false): Promise<Sent<T>> => {
    const run = async (): Promise<Sent<T>> => {
      say(null)
      const view = now.current
      // No view yet: no control that queues an edit is drawn before the first read.
      if (view === undefined) return { ok: false, line: null }
      try {
        const done = await step(view)
        if ('skip' in done) {
          if (done.skip !== null) {
            if (!quiet) say(done.skip)
            void refreshAgentPresets(agentId)
          }
          return { ok: false, line: done.skip }
        }
        now.current = done.view
        refocusing.current = done.refocus
        putAgentPresetsView(agentId, done.view)
        return { ok: true, value: done.value }
      } catch (e) {
        const line = failLine(e)
        if (!quiet) say(line)
        void (reasonCode(e) === 'root-generation-stale' ? invalidateLibrary() : refreshAgentPresets(agentId))
        return { ok: false, line }
      }
    }
    return enqueue(run)
  }

  // The add routes show the outcome on their own result line (`usePresetAdding`).
  const attach = async (paths: string[], after: string | null): Promise<AttachOutcome> => {
    const sent = await send(
      async () => {
        const answer = await agentClient.busCommand('agent.attachPreset', {
          target: agentId,
          presets: paths,
          after,
          root_generation: generation.current,
        })
        const items = answer.skipped.map(row => t('agentPresetsEdit.skippedItem', { item: escapeControls(row.item), why: editWhy(row) }))
        const skipped = items.length > 0 ? t('agentPresetsEdit.skipped', { n: String(items.length), items: items.join('; ') }) : null
        return { view: answer.view, refocus: undefined, value: { applied: answer.applied.length, skipped } }
      },
      e => t('agentPresetsEdit.attachFailed', { why: editWhy(e) }),
      true,
    )
    return sent.ok ? sent.value : { failed: sent.line ?? '' }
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
        danger: true,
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
    void send(
      async view => {
        const at = nearest(view.presets, path, from)
        if (at < 0) return { skip: t('agentPresetsEdit.reorderStale') }
        const order = [...view.presets]
        order.splice(at, 1)
        if (drop === undefined) {
          // Clamped: already at that end is no move — as Alt+↑ on the first row.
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
    )
  }

  // What "+" dims as already there (`built-in/default` while the Default slot is on), and the insertion point: the selected row when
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
    agent: {
      attach,
      // The relink answers no view: the agent is read in the same turn, so an edit queued after it builds from what it left. A
      //   failure reads it again.
      relink: (from, to, rootGeneration) =>
        enqueue(async () => {
          say(null)
          let answer: LibraryRelinkOk
          try {
            answer = await agentClient.busCommand('library.relink', { from, to, root_generation: rootGeneration })
          } catch (e) {
            void refreshAgentPresets(agentId)
            throw e
          }
          try {
            const view = await agentClient.busCommand('agent.presets', { target: agentId })
            now.current = view
            putAgentPresetsView(agentId, view)
          } catch (e) {
            // The relink went through; the cache's re-read shows the agent once it answers. Unverified: an edit queued meanwhile
            //   still builds from the view before the relink.
            console.error(`[useAgentPresetEdits] agent.presets after library.relink failed: ${escapeControls(String(e))}`)
            void refreshAgentPresets(agentId)
          }
          return answer
        }),
    },
  })
  return {
    view,
    detach: edits.detach ? detach : null,
    reorder: edits.reorder ? reorder : null,
    relink: edits.relink ? adding.relink : null,
    head: edits.attach ? adding.sectionProps('presets') : {},
    layer: (
      <>
        {adding.layer}
        {confirm.dialog}
      </>
    ),
  }
}