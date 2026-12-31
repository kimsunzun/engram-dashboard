// Removing an entry of the PC's lists — a PC or a phone ([`Removal`]): the panel's guards, the one confirm, the section's line, and where the focus goes
//   when a row leaves with it.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'

import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait, type DaemonWait } from '../../../components/ui/daemonWait'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import { DialogLine, groupId, NoticeLine, Outside, peerCall, Sentence, useForgetNotice, type LineKey, type Notice } from './peerUi'
import { sectionOf } from './rowParts'

/** What a list holds: its remove command and the words for it. One object per list, for the whole run. */
export interface Removal {
  command: 'peers.remove' | 'phones.remove'
  op: 'remove' | 'phoneRemove'
  /** The confirm's `testId`. */
  testId: string
  title: 'pcLink.removeTitle' | 'phones.removeTitle'
  body: 'pcLink.removeBody' | 'phones.removeBody'
  /** The confirm shows the whole ID: the name alone does not say which one it is. */
  showsId: boolean
  gone: LineKey
  notSaved: 'pcLink.removeNotSaved' | 'phones.removeNotSaved'
  /** The attribute of a row that holds its entry's ID, and the `testId` of the row's ⋮. */
  row: string
  more: string
  /** What takes the focus when the row it was in has gone ([`heirOf`]). */
  heir: string
}

export const PC_REMOVAL: Removal = {
  command: 'peers.remove',
  op: 'remove',
  testId: 'pc-remove',
  title: 'pcLink.removeTitle',
  body: 'pcLink.removeBody',
  showsId: false,
  gone: 'pcLink.ignoreGone',
  notSaved: 'pcLink.removeNotSaved',
  row: 'data-pc',
  more: 'pc-more',
  heir: 'pc-add',
}

// ADR-0553: the ID beside the name — two phones can have been given names that say little.
export const PHONE_REMOVAL: Removal = {
  command: 'phones.remove',
  op: 'phoneRemove',
  testId: 'phone-remove',
  title: 'phones.removeTitle',
  body: 'phones.removeBody',
  showsId: true,
  gone: 'phones.gone',
  notSaved: 'phones.removeNotSaved',
  row: 'data-phone',
  more: 'phone-more',
  heir: 'phone-access',
}

/** Where the focus goes when a row of the list has gone. A phone's page has no [Add PC] over the other PCs: there it is the ⋮ of the PC they are read from. */
function heirOf(page: RefObject<HTMLElement | null>, what: Removal): HTMLElement | null {
  return sectionOf(page, what.heir) ?? sectionOf(page, 'phone-pc-more')
}

/** The ⋮ of the row of `id`; with no such row, the list's heir — WAI-ARIA APG dialog pattern: the focus goes to the invoking element, or to one in the
 *  logical work flow when it no longer exists. */
export function rowOrHeir(page: RefObject<HTMLElement | null>, what: Removal, id: string | null): HTMLElement | null {
  const row = [...(page.current?.querySelectorAll<HTMLElement>(`[${what.row}]`) ?? [])].find(el => el.getAttribute(what.row) === id)
  return row?.querySelector<HTMLElement>(`[data-testid="${what.more}"]`) ?? heirOf(page, what)
}

interface Removable {
  id: string
  name: string
}

/** What a row needs for its Remove…. */
export interface RowRemoval {
  /** Off while its Remove waits. */
  off: boolean
  ask: () => void
  /** Called as the row goes with the focus inside it — before the browser drops that focus (`useLostFocus`). */
  onFocusLost: () => void
}

/** The rows of one list with their Remove, the confirm included. `entries` = the list as shown. */
export function RemovableRows<E extends Removable>({
  what,
  entries,
  page,
  showLine,
  children,
}: {
  what: Removal
  entries: readonly E[]
  page: RefObject<HTMLElement | null>
  showLine: (line: RemovalLine | undefined) => void
  children: (entry: E, removal: RowRemoval) => ReactNode
}) {
  // The entry whose remove confirm is open, named as its row showed it when Remove… was pressed.
  const [asking, setAsking] = useState<Removable | null>(null)
  // A row went with the focus inside it (its ⋮ after a confirm closed, say): the focus goes to the list's heir, not to the body.
  const focusLost = useRef(false)
  useLayoutEffect(() => {
    if (!focusLost.current) return
    focusLost.current = false
    const heir = heirOf(page, what)
    if (heir && heir.closest('[inert]') === null) heir.focus({ preventScroll: true })
  })
  const asked = useRef<string | null>(null)
  if (asking !== null) asked.current = asking.id
  useDialogReturn(asking !== null, { fallback: () => rowOrHeir(page, what, asked.current) })
  const listed = entries.map(entry => entry.id)
  return (
    // The open confirm's entry keeps its guard once no longer listed, so its [Remove] can be pressed again after no answer (`RemoveConfirm`).
    <RemoveGuards what={what} ids={asking === null ? listed : [...listed, asking.id]} showLine={showLine}>
      {removals => (
        <>
          {entries.map(entry => {
            const guard = removals.guardOf(entry.id)
            return children(entry, {
              off: guard === undefined || guard.wait.waiting,
              ask: () => setAsking({ id: entry.id, name: entry.name }),
              onFocusLost: () => (focusLost.current = true),
            })
          })}
          {asking !== null && (
            <RemoveConfirm
              key={asking.id}
              what={what}
              entry={asking}
              listed={listed.includes(asking.id)}
              removals={removals}
              showLine={showLine}
              onClose={() => setAsking(null)}
            />
          )}
        </>
      )}
    </RemoveGuards>
  )
}

/** The line of a list's last Remove; `forget` takes it away for good. */
export function RemovalNotice({ what, line, forget }: { what: Removal; line: RemovalLine | undefined; forget: () => void }) {
  useForgetNotice(line?.kind === 'removeNotSaved' ? undefined : line, forget)
  return line?.kind === 'removeNotSaved' ? <div role="status">{t(what.notSaved)}</div> : <NoticeLine notice={line} />
}

/**
 * The confirm of one entry's Remove, opened from its row — one dialog at a time (settings-ui rule 11). While it is open it shows the
 * Remove's outcome: removed (saved or not) or no longer listed closes it, the warnings going to the section's line; a refusal or no
 * answer shows in it with its buttons on again, so [Remove] can be pressed again (settings-ui rule 6 — T-222).
 * ★Once its entry has left the list it never acts on a listed one again★ — the command names only the ID, so it would remove an entry
 * added again meanwhile. It closes, sending nothing, when its entry is not listed and no Remove it sent may have removed it (none sent, or
 * the last one refused), and whenever the same ID is listed again after leaving; only a Remove waiting or unanswered keeps it open while
 * the entry is not listed (the T-222 retry). The line it shows as it closes goes to the section's line, and it does not come back.
 */
function RemoveConfirm({
  what,
  entry,
  listed,
  removals,
  showLine,
  onClose,
}: {
  what: Removal
  entry: Removable
  /** Its entry is in the list. */
  listed: boolean
  removals: Removals
  /** Sets the section's line — where this confirm's line goes when it closes on its own. */
  showLine: (line: RemovalLine) => void
  onClose: () => void
}) {
  const guard = removals.guardOf(entry.id)
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const blocked = useBlocked()
  useForgetNotice(notice, () => setNotice(undefined))
  // Set as the Remove is sent; a refusal removed nothing, so only no answer keeps it.
  const [mayHaveRemoved, setMayHaveRemoved] = useState(false)
  const close = useRef(onClose)
  close.current = onClose
  const { listen } = removals
  useEffect(
    () =>
      listen(entry.id, outcome => {
        if ('close' in outcome) {
          close.current()
          return
        }
        setNotice(outcome.notice)
        setMayHaveRemoved(outcome.noAnswer)
      }),
    [listen, entry.id],
  )
  // Sticky: its entry left the list while this confirm was open.
  const [left, setLeft] = useState(false)
  if (!listed && !left) setLeft(true)
  const stale = (!listed && !mayHaveRemoved) || (left && listed)
  const shown = useRef({ notice, showLine })
  shown.current = { notice, showLine }
  // Gone in the very commit that makes it stale; the panel forgets it before paint, and its line moves to the section's.
  useLayoutEffect(() => {
    if (!stale) return
    const { notice: line, showLine: show } = shown.current
    if (line !== undefined) show(line)
    close.current()
  }, [stale])
  // Placed before the row could open this confirm, and kept while it is open ([`RemovableRows`]).
  if (guard === undefined || stale) return null
  return (
    <ConfirmDialog
      testId={what.testId}
      title={<Sentence text={t(what.title, { name: '{name}' })} values={{ name: entry.name }} />}
      body={
        what.showsId ? (
          <div className="flex flex-col gap-2.5">
            <p>{t(what.body)}</p>
            <div className="ui-dialog-block" data-testid={`${what.testId}-id`}>
              <Outside mono>{groupId(entry.id)}</Outside>
            </div>
          </div>
        ) : (
          t(what.body)
        )
      }
      confirmLabel={t('peers.remove')}
      danger
      actingOff={blocked}
      notice={(notice !== undefined || blocked) && <DialogLine notice={notice} />}
      onAnswer={answer => {
        if (answer !== 'confirm') {
          onClose()
          return
        }
        setNotice(undefined)
        setMayHaveRemoved(true)
        guard.remove()
      }}
      waiting={{ wait: guard.wait, busyLabel: t('pcLink.removing') }}
    />
  )
}

/** A section's line — a Remove's outcome ([`RemoveGuards`]). */
export type RemovalLine = Notice | { kind: 'removeNotSaved' }

/** What a Remove came to, as the remove confirm open for that entry is told. */
type RemoveOutcome =
  /** Removed (saved or not) or no longer listed: the confirm closes — a warning shows in the section. */
  | { close: true }
  /** Refused, or no answer in time: shown in the confirm, or in the section's line when the confirm closes itself. */
  | { notice: Notice; noAnswer: boolean }

/** The panel's Remove guard of one entry. */
interface RemoveGuard {
  /** Its lock group — waiting while its Remove is on its way. */
  wait: DaemonWait
  /** Sends the remove on it; nothing while it waits. */
  remove(): void
}

/** The panel's Remove guards, as the rows and the remove confirm reach them. */
interface Removals {
  /** The guard of a placed entry — `undefined` until [`RemoveGuards`] has placed it. */
  guardOf(id: string): RemoveGuard | undefined
  /** Makes `show` the receiver of that entry's Remove outcomes until the returned call — the remove confirm open for it. */
  listen(id: string, show: (outcome: RemoveOutcome) => void): () => void
}

/**
 * ★The panel's per-row Remove guards★: one lock group per entry, held here and not in the confirm, so a Remove outlives the confirm that
 * sent it and counts in the panel's wait scope. A guard is placed for every one in `ids` and stays while its Remove waits — also after
 * the push that drops the row (the daemon drops the entry before it saves). ★Where the outcome shows★: in the remove confirm open
 * for it then (`listen`) — a refusal or no answer; removed (saved or not) or no longer listed (`NOT_FOUND`) closes it.
 * `showLine` gets a refusal or no answer while no confirm for that entry is open, and "not saved" / "no longer in the list" always; a send clears
 * it. Removed and saved says nothing: the row has gone (ADR-0600 decision 5). Removed but not saved is not a failure (a leave waiting on it goes
 * on), so it is also logged — the line goes with the panel such a leave removes (`docs/conventions/failure-reporting-conventions.md` exception).
 */
function RemoveGuards({
  what,
  ids,
  showLine,
  children,
}: {
  what: Removal
  /** The IDs to place a guard for. */
  ids: string[]
  showLine: (line: RemovalLine | undefined) => void
  children: (removals: Removals) => ReactNode
}) {
  const [waits, setWaits] = useState<ReadonlyMap<string, DaemonWait>>(() => new Map())
  const listeners = useRef(new Map<string, (outcome: RemoveOutcome) => void>())
  const line = useRef(showLine)
  line.current = showLine
  const publish = useCallback((id: string, wait: DaemonWait | null) => {
    setWaits(m => {
      const next = new Map(m)
      if (wait === null) next.delete(id)
      else next.set(id, wait)
      return next
    })
  }, [])
  const listen = useCallback((id: string, show: (outcome: RemoveOutcome) => void) => {
    listeners.current.set(id, show)
    return () => {
      if (listeners.current.get(id) === show) listeners.current.delete(id)
    }
  }, [])
  const removals = useMemo<Removals>(() => {
    const send = (id: string, wait: DaemonWait) => {
      let saved = true
      let notFound = false
      void wait
        .run(
          async () => {
            line.current(undefined)
            try {
              const answer = await peerCall(what.op, () => runAsHuman(what.command, { id }))
              saved = (answer as { saved?: unknown } | null)?.saved !== false
            } catch (e) {
              notFound = e instanceof BusCommandError && e.code === 'NOT_FOUND'
              throw e
            }
          },
          undefined,
          { noAnswerLabel: 'pcLink.noAnswerChange', notFoundLabel: what.gone },
        )
        .then(result => {
          if ('busy' in result) return
          const show = listeners.current.get(id)
          if ('ok' in result) {
            show?.({ close: true })
            if (!saved) {
              console.warn(`[RemoveGuards] ${what.command}: removed for this run, not saved:`, JSON.stringify(id))
              line.current({ kind: 'removeNotSaved' })
            }
          } else if (notFound) {
            show?.({ close: true })
            line.current({ kind: 'line', key: what.gone })
          } else {
            const notice: Notice = 'noAnswer' in result ? { kind: 'line', key: 'pcLink.noAnswerChange' } : result.failed
            if (show) show({ notice, noAnswer: 'noAnswer' in result })
            else line.current(notice)
          }
        })
    }
    return {
      guardOf: id => {
        const wait = waits.get(id)
        return wait === undefined ? undefined : { wait, remove: () => send(id, wait) }
      },
      listen,
    }
  }, [waits, listen, what])
  const placed = new Set(ids)
  for (const [id, wait] of waits) if (wait.waiting) placed.add(id)
  return (
    <>
      {[...placed].map(id => (
        <RemoveGuard key={id} id={id} publish={publish} />
      ))}
      {children(removals)}
    </>
  )
}

/** One entry's Remove guard — renders nothing; hands its lock group to [`RemoveGuards`] whenever it changes. */
function RemoveGuard({ id, publish }: { id: string; publish: (id: string, wait: DaemonWait | null) => void }) {
  const wait = useDaemonWait()
  // The hook's object is new each render; it is handed on only when what it says changes.
  useLayoutEffect(() => publish(id, wait), [id, publish, wait.waiting, wait.showing, wait.tag, wait.run]) // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(() => () => publish(id, null), [id, publish])
  return null
}
