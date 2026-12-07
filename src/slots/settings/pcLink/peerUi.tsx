// The PC link's answer and safety pieces, shared by the PC connection tab (`PcConnectionTab.tsx`), the PC list slot
//   (`components/slot/PeersSlot.tsx`) and main's approval popup (`ApprovalPopup.tsx`): request cards with their answer buttons, the hold that keeps a yes-button from acting under a
//   pointer something else moved there, the answered placeholders, notices and the words for the daemon's states.
// ★Actions run only on the human path★: a card answers through a `humanOnly` command of `commands/peerCommands.ts` run by the caller
//   through `runAsHuman` (never `run`, never the bus).
// ★Mis-aimed clicks★ — nothing that says yes acts under a pointer that something else moved there:
//   - an answered card keeps its place for [`ANSWERED_MS`] as a placeholder with the outcome ([`RequestList`]), so the next card does
//     not slide under the pointer that just answered;
//   - the buttons that say yes and the two-step buttons are held for [`HOLD_MS`] after anything that can move them — the caller puts
//     each such change in the [`useHold`] key (the cards shown, the UI language, [`useGeometry`]'s counter, its own place in the layout).
//     The look follows React's render; ★the press itself is checked against [`MoveClock`] at click time★, which those changes stamp
//     synchronously, so a click that lands before React has re-rendered the hold is refused too. The answer buttons have one width in
//     every language;
//   - Start fresh needs a second click ([`ConfirmBtn`]), not taken within [`HOLD_MS`] of the first;
//   - in the dialog form (`asDialog`, the approval popup) the buttons follow the OS dialog: every answer but the plain no — the third one
//     too, a no that stops asking included — waits out the hold, and the plain no is marked as the default answer
//     (`data-default-answer`, first in the dialog's Tab order) and is off while the dialog says so (`noOff`).
//   What is held: every answer that says yes (Allow, Add, Accept, Adopt, Start fresh), a confirm's acting button, and every control
//     that turns exposure on — the switch "Connect with other PCs", a connection method switched on, "Allow new PCs" (an agent may
//     only request these — ADR-0463 d4, ADR-0466 d5). What is not: the answers that say no and every control that turns something
//     off ("Stop allowing", a switch turned off) — a mis-aimed one only narrows what this PC accepts.
// ★Text from outside is data★: PC names, agent names, IDs, the daemon's lines and errors are React text nodes only (no HTML), each in a
//   `<bdi>` so a right-to-left or control character cannot reorder the sentence around it.
// ★Notices are kept as data and translated at render★ (ADR-0373) — a language switch re-words them.
// ★Style = variables only (theme-compliant)★ like the other slot contents.

// ADR-0394

import { createContext, useContext, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { runAsHuman } from '../../../commands/registry'
import { t } from '../../../i18n'
import type { StringKey } from '../../../i18n'
import { useViewStore } from '../../../store/viewStore'

/** How long the buttons that say yes stay held after the request cards change — the dialog holds its acting buttons as long. */
export const HOLD_MS = 1000
/** How long an armed two-step button waits for its second click. */
export const CONFIRM_MS = 4000
/** How long an answered request keeps its place (a placeholder with the outcome). */
export const ANSWERED_MS = 3000
/** One width for a request card's answer buttons in every language — sized for the longer one; the text wraps inside. */
const ANSWER_WIDTH = '11em'

/** When something last moved the buttons that say yes (`performance.now()`) — read at click time (module head). */
export type MoveClock = { last: number }
/** Outside a slot nothing stamps it, so nothing is refused. */
export const MoveClockContext = createContext<MoveClock>({ last: -Infinity })

/** States in which the daemon refuses a new key — the button is not offered then. */
export const NO_REGENERATE = new Set(['key_transient', 'adopt_or_fresh', 'unavailable', 'not_started'])

/** The full ID in space-separated groups of four, for reading — the daemon's own grouping (`PeerId::grouped`). */
export function groupId(id: string): string {
  return id.match(/.{1,4}/g)?.join(' ') ?? id
}

/** The ID end shown beside a name — the daemon's own short label (`PeerId::end`, its last 8 digits). Never an identity check. */
export function idEnd(id: string): string {
  return `…${id.slice(-8)}`
}

/** Outside text, isolated from the sentence around it. */
export function Outside({ children, mono }: { children: string; mono?: boolean }) {
  return (
    <bdi data-outside="" style={{ unicodeBidi: 'isolate', ...(mono ? { fontFamily: 'var(--font-mono, monospace)' } : {}) }}>
      {children}
    </bdi>
  )
}

/** A translated template whose `{word}` values stay isolated text nodes (a value is never parsed as markup or as a placeholder). */
export function Sentence({ text, values }: { text: string; values: Record<string, string> }) {
  const parts = text.split(/(\{\w+\})/g)
  return (
    <>
      {parts.map((part, i) => {
        const m = /^\{(\w+)\}$/.exec(part)
        if (m && m[1] in values) return <Outside key={i}>{values[m[1]]}</Outside>
        return <span key={i}>{part}</span>
      })}
    </>
  )
}

const ONLINE_KEY = {
  online: 'peers.onlineOnline',
  offline: 'peers.onlineOffline',
  refused: 'peers.onlineRefused',
  version_mismatch: 'peers.onlineVersionMismatch',
  duplicate_identity: 'peers.onlineDuplicateIdentity',
  endpoint_error: 'peers.onlineEndpointError',
} as const satisfies Record<string, StringKey>

const KIND_KEY = {
  add: 'peers.kindAdd',
  setNetwork: 'peers.kindSetNetwork',
  regenerateKey: 'peers.kindRegenerateKey',
  rename: 'peers.kindRename',
  acceptList: 'peers.kindAcceptList',
  adopt: 'peers.kindAdopt',
} as const satisfies Record<string, StringKey>

const STATE_KEY = {
  not_started: 'peers.stateNotStarted',
  no_identity: 'peers.stateNoIdentity',
  key_unreadable: 'peers.stateKeyUnreadable',
  key_transient: 'peers.stateKeyTransient',
  adopt_or_fresh: 'peers.stateAdoptOrFresh',
  identity_in_use: 'peers.stateIdentityInUse',
  list_refused: 'peers.stateListRefused',
  list_changed_outside: 'peers.stateListChangedOutside',
  list_corrupt: 'peers.stateListCorrupt',
  unavailable: 'peers.stateUnavailable',
} as const satisfies Record<string, StringKey>

/** The table's key for an outside word, or `undefined` for a word this build does not know. */
function lookup<T extends Record<string, StringKey>>(table: T, word: string): T[keyof T] | undefined {
  return Object.prototype.hasOwnProperty.call(table, word) ? table[word as keyof T] : undefined
}

export function OnlineWord({ word }: { word: string }) {
  const key = lookup(ONLINE_KEY, word)
  return key ? <>{t(key)}</> : <Sentence text={t('peers.onlineUnknown', { word: '{word}' })} values={{ word }} />
}

export function KindWord({ word }: { word: string }) {
  const key = lookup(KIND_KEY, word)
  return key ? <>{t(key)}</> : <Sentence text={t('peers.kindUnknown', { word: '{word}' })} values={{ word }} />
}

export function StateWord({ word }: { word: string }) {
  const key = lookup(STATE_KEY, word)
  return key ? <>{t(key)}</> : <Sentence text={t('peers.stateOther', { word: '{word}' })} values={{ word }} />
}

// ── notices: data, translated at render ──────────────────────────────────────

export type Notice =
  | { kind: 'done' }
  | { kind: 'moved'; fields: string }
  | { kind: 'regenerated'; id: string }
  | { kind: 'removed'; name: string }
  | { kind: 'removedNotSaved'; name: string }
  | { kind: 'failed'; message: string }

export function NoticeLine({ notice }: { notice: Notice | undefined }) {
  if (!notice) return null
  let body: ReactNode
  switch (notice.kind) {
    case 'done':
      body = t('peers.done')
      break
    case 'moved':
      body = <Sentence text={t('peers.networkMoved', { fields: '{fields}' })} values={{ fields: notice.fields }} />
      break
    case 'regenerated':
      body = <Sentence text={t('peers.regenerated', { id: '{id}' })} values={{ id: groupId(notice.id) }} />
      break
    case 'removed':
      body = <Sentence text={t('peers.removed', { name: '{name}' })} values={{ name: notice.name }} />
      break
    case 'removedNotSaved':
      body = <Sentence text={t('peers.removedNotSaved', { name: '{name}' })} values={{ name: notice.name }} />
      break
    case 'failed':
      body = <Sentence text={t('peers.failed', { message: '{message}' })} values={{ message: notice.message }} />
      break
  }
  return (
    <div role="status" style={{ ...muted, marginTop: 4 }}>
      {body}
    </div>
  )
}

/** What one command's answer means for the human — read per command, never by a field that several answers share. */
export function noticeOf(command: string, answer: unknown): Notice {
  const a = (answer ?? {}) as { id?: unknown; moved?: unknown; saved?: unknown; name?: unknown }
  switch (command) {
    case 'peers.remove': {
      const name = typeof a.name === 'string' ? a.name : ''
      return a.saved === false ? { kind: 'removedNotSaved', name } : { kind: 'removed', name }
    }
    case 'peers.regenerateKey':
      return typeof a.id === 'string' ? { kind: 'regenerated', id: a.id } : { kind: 'done' }
    case 'peers.approve':
      if (Array.isArray(a.moved) && a.moved.length > 0) return { kind: 'moved', fields: a.moved.join(', ') }
      // An approved new key or a fresh identity answers the new ID; no other approve carries one.
      if (typeof a.id === 'string') return { kind: 'regenerated', id: a.id }
      return { kind: 'done' }
    default:
      return { kind: 'done' }
  }
}

// ── style ────────────────────────────────────────────────────────────────────

export const section: CSSProperties = { padding: '8px 10px', borderBottom: '1px solid var(--border)' }
export const heading: CSSProperties = { fontWeight: 600, marginBottom: 4 }
export const muted: CSSProperties = { color: 'var(--text-muted)' }
export const row: CSSProperties = { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 6, padding: '2px 0' }
export const input: CSSProperties = {
  background: 'var(--bg)',
  color: 'var(--text)',
  border: '1px solid var(--border)',
  borderRadius: 4,
  padding: '1px 6px',
  fontFamily: 'var(--font-ui)',
  fontSize: 12,
  minWidth: 0,
}

/**
 * A slot button. ★`aria-disabled`, not `disabled`★ — a focused button that becomes unavailable keeps the focus (`disabled` drops it to
 * body); the press is blocked here. The unavailable look is shape and opacity, no color of its own, so it reads in every theme.
 * `fixed` = a request card's answer button: one width in every language (text wraps inside), so a language switch does not move the
 * next button under the pointer — never wider than its slot. `guarded` = a button that says yes: a press within [`HOLD_MS`] of the
 * last move ([`MoveClock`]) is refused, whatever the look says yet.
 */
export function Btn({
  onClick,
  children,
  off,
  fixed,
  guarded,
  testId,
  ariaLabel,
  describedBy,
  defaultAnswer,
}: {
  onClick: () => void
  children: ReactNode
  off?: boolean
  fixed?: boolean
  guarded?: boolean
  /** The answer a dialog gives the focus to (`data-default-answer`). */
  defaultAnswer?: boolean
  testId?: string
  /** A name for a button whose text alone is ambiguous among its kind (one per row). */
  ariaLabel?: string
  describedBy?: string
}) {
  const clock = useContext(MoveClockContext)
  return (
    <button
      type="button"
      aria-disabled={off || undefined}
      aria-label={ariaLabel}
      aria-describedby={describedBy}
      data-default-answer={defaultAnswer ? '' : undefined}
      data-testid={testId}
      onClick={() => {
        if (off) return
        if (guarded && performance.now() - clock.last < HOLD_MS) return
        onClick()
      }}
      style={{
        background: 'var(--bg-secondary)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
        borderStyle: off ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
        cursor: off ? 'not-allowed' : 'pointer',
        opacity: off ? 0.45 : undefined,
        ...(fixed ? { width: ANSWER_WIDTH, maxWidth: '100%', minHeight: '3.2em', whiteSpace: 'normal' as const } : {}),
      }}
    >
      {children}
    </button>
  )
}

/**
 * A button that needs a second click: the first arms it (it says so and shows `warning`), a second one within [`CONFIRM_MS`] acts —
 * ★but not one within [`HOLD_MS`] of the arming★, so a double-click does not pass. Either press is guarded like a yes-button.
 */
export function ConfirmBtn({
  onConfirm,
  children,
  warning,
  off,
  fixed,
  testId,
}: {
  onConfirm: () => void
  children: ReactNode
  warning: ReactNode
  off?: boolean
  fixed?: boolean
  testId?: string
}) {
  const [armedAt, setArmedAt] = useState<number | null>(null)
  useEffect(() => {
    if (armedAt === null) return
    const timer = setTimeout(() => setArmedAt(null), CONFIRM_MS)
    return () => clearTimeout(timer)
  }, [armedAt])
  return (
    <>
      <Btn
        testId={testId}
        off={off}
        fixed={fixed}
        guarded
        onClick={() => {
          if (armedAt === null) {
            setArmedAt(Date.now())
          } else if (Date.now() - armedAt >= HOLD_MS) {
            setArmedAt(null)
            onConfirm()
          }
        }}
      >
        {armedAt !== null ? t('peers.confirmAgain') : children}
      </Btn>
      {armedAt !== null && (
        <div role="alert" style={{ flexBasis: '100%' }}>
          {warning}
        </div>
      )}
    </>
  )
}

export function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Btn
      onClick={() => {
        void navigator.clipboard?.writeText(text).then(
          () => setCopied(true),
          () => setCopied(false),
        )
      }}
    >
      {copied ? t('peers.copied') : t('peers.copy')}
    </Btn>
  )
}

/** What a slot command came to. */
export type Done = { ok: boolean; notice: Notice }

/** Runs one human-only command and says what it came to — the caller's `runAsHuman` with its busy state. */
export type RunCommand = (id: string, args?: Record<string, unknown>) => Promise<Done>

/**
 * The actions of a screen: `act(scope, id, args)` runs one human-only command through `runAsHuman` (busy while it runs) and keeps
 * what it came to as the notice of `scope` (`null` = the caller shows it). It never throws — a failure is `{ ok: false }`.
 */
export function useHumanAct<S extends string>() {
  const [busy, setBusy] = useState(false)
  const [notices, setNotices] = useState<Partial<Record<S, Notice>>>({})
  const setNotice = (scope: S, notice: Notice | undefined) => setNotices(n => ({ ...n, [scope]: notice }))
  const act = async (scope: S | null, id: string, args?: Record<string, unknown>): Promise<Done> => {
    setBusy(true)
    if (scope) setNotice(scope, undefined)
    let done: Done
    try {
      done = { ok: true, notice: noticeOf(id, await runAsHuman(id, args)) }
    } catch (e) {
      done = { ok: false, notice: { kind: 'failed', message: e instanceof Error ? e.message : String(e) } }
    } finally {
      setBusy(false)
    }
    if (scope) setNotice(scope, done.notice)
    return done
  }
  return { busy, notices, setNotice, act }
}

/**
 * This slot's own rectangle in the shell's snapshot (ADR-0227 flat leaves), as a string for a hold key: a compensating split ratio
 * pair moves a slot without resizing it, so no box observer sees it. A string, so the store wakes the caller only when the place
 * changes; `''` while the slot is not known.
 */
export function useSlotPlace(viewId: string | null, slotId: string | null): string {
  return useViewStore(s => {
    const r = viewId !== null && slotId !== null ? s.layouts[viewId]?.slotRects.find(x => x.slot_id === slotId) : undefined
    return r ? `${r.x0},${r.y0},${r.x1},${r.y1}` : ''
  })
}

/**
 * `true` while the buttons that say yes (and the two-step buttons) must not act: from the render in which `key` changes until
 * [`HOLD_MS`] after it. ★Derived during render★ — the very commit that shows changed cards already shows them held. ★Counted by
 * change, not by value★: every change of `key` is a new revision and the timer settles only the revision it was started for, so a
 * return to an already settled key (A → B → A) is held again. The render that sees a change also stamps `clock`.
 */
export function useHold(key: string, clock?: MoveClock): boolean {
  const seen = useRef<{ key: string | null; revision: number }>({ key: null, revision: 0 })
  if (seen.current.key !== key) {
    seen.current = { key, revision: seen.current.revision + 1 }
    if (clock) clock.last = performance.now()
  }
  const revision = seen.current.revision
  const [settled, setSettled] = useState(0)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(revision), HOLD_MS)
    return () => clearTimeout(timer)
  }, [revision])
  return settled !== revision
}

/**
 * A counter that moves whenever the buttons may have moved without the cards changing: a box marked `data-peers-geom` inside `root`
 * (the slot, its sections, the request cards) or the scroll content changes size — a resized split, a card re-worded, an armed warning
 * row, a row added or removed — the scroll `viewport` scrolls, or the window is resized, comes to the front or becomes visible. Part
 * of the hold key; each move also stamps `clock` at once, before React renders. Without `ResizeObserver` only the events count.
 */
export function useGeometry(root: RefObject<HTMLElement | null>, viewport: RefObject<HTMLElement | null>, clock: MoveClock): number {
  const [moves, setMoves] = useState(0)
  // One observer and the boxes it watches, per setup: a Strict Mode re-run disconnects the first observer, so the second must watch
  //   every box again — a set that outlived its observer would skip them.
  const watch = useRef<{ observer: ResizeObserver; watched: WeakSet<Element> } | null>(null)
  useEffect(() => {
    const moved = () => {
      clock.last = performance.now()
      setMoves(n => n + 1)
    }
    const scroller = viewport.current
    scroller?.addEventListener('scroll', moved, { passive: true })
    window.addEventListener('resize', moved)
    window.addEventListener('focus', moved)
    document.addEventListener('visibilitychange', moved)
    if (typeof ResizeObserver !== 'undefined') {
      const sizes = new WeakMap<Element, string>()
      const observer = new ResizeObserver(entries => {
        let changed = false
        for (const entry of entries) {
          const size = `${entry.contentRect.width}x${entry.contentRect.height}`
          if (sizes.get(entry.target) !== size) {
            changed = changed || sizes.has(entry.target)
            sizes.set(entry.target, size)
          }
        }
        if (changed) moved()
      })
      watch.current = { observer, watched: new WeakSet() }
    }
    return () => {
      scroller?.removeEventListener('scroll', moved)
      window.removeEventListener('resize', moved)
      window.removeEventListener('focus', moved)
      document.removeEventListener('visibilitychange', moved)
      watch.current?.observer.disconnect()
      watch.current = null
    }
  }, [root, viewport, clock])
  // Watch new boxes after every render (cards come and go); a box is watched once per observer. The scroll content (the viewport's
  //   child) grows or shrinks on any row added or removed, which moves everything below it without resizing those boxes.
  useEffect(() => {
    const current = watch.current
    const el = root.current
    if (!current || !el) return
    const content = viewport.current?.firstElementChild
    for (const box of [el, ...(content ? [content] : []), ...Array.from(el.querySelectorAll('[data-peers-geom]'))]) {
      if (!current.watched.has(box)) {
        current.watched.add(box)
        current.observer.observe(box)
      }
    }
  })
  return moves
}

/** An answered request's place, kept for [`ANSWERED_MS`] so the next card does not slide under the pointer that just answered. */
export type Ghost = {
  id: string
  index: number
  height: number
  verdict: 'approved' | 'denied'
  /** What was answered, kept as the request's data and worded at render: its translated heading, else its kind and summary. */
  heading: string
  kind: string
  summary: string
  notice: Notice
}

export type Shown = { request: PeerStateRequest } | { ghost: Ghost }

/** The cards in order: an answered request shows as its placeholder, and a placeholder whose request is gone keeps its place. */
export function merged(requests: PeerStateRequest[], ghosts: Ghost[]): Shown[] {
  const byId = new Map(ghosts.map(g => [g.id, g]))
  const out: Shown[] = requests.map(r => {
    const ghost = byId.get(r.request)
    return ghost ? { ghost } : { request: r }
  })
  const listed = new Set(requests.map(r => r.request))
  for (const ghost of [...ghosts].sort((a, b) => a.index - b.index)) {
    if (!listed.has(ghost.id)) out.splice(Math.min(ghost.index, out.length), 0, { ghost })
  }
  return out
}

/** Brings `ref` into view when `requests` holds one not shown before — the attention cue for a new request. */
export function useRevealNew(ref: RefObject<HTMLElement | null>, requests: PeerStateRequest[]): void {
  const listKey = requests.map(r => r.request).join('|')
  const seen = useRef<Set<string>>(new Set())
  useEffect(() => {
    const fresh = requests.some(r => !seen.current.has(r.request))
    seen.current = new Set(requests.map(r => r.request))
    if (fresh) ref.current?.scrollIntoView?.({ block: 'nearest' })
  }, [listKey]) // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * The request cards in order with their answered placeholders ([`merged`]). An answer that succeeds leaves a placeholder with the
 * outcome in the card's place for [`ANSWERED_MS`]; one that fails keeps the card and hands the reason to `setNotice`.
 * `ghosts` belongs to the caller, so its hold key can count the placeholders.
 */
export function RequestList({
  requests,
  ghosts,
  setGhosts,
  held,
  busy,
  run,
  setNotice,
}: {
  requests: PeerStateRequest[]
  ghosts: Ghost[]
  setGhosts: (update: (ghosts: Ghost[]) => Ghost[]) => void
  held: boolean
  busy: boolean
  run: RunCommand
  setNotice: (notice: Notice | undefined) => void
}) {
  const answer = async (
    r: PeerStateRequest,
    index: number,
    card: HTMLElement | null,
    verdict: Ghost['verdict'],
    command: string,
    args: Record<string, unknown>,
  ) => {
    const height = card?.getBoundingClientRect().height ?? 0
    setNotice(undefined)
    const done = await run(command, args)
    if (!done.ok) {
      setNotice(done.notice)
      return
    }
    const ghost: Ghost = { id: r.request, index, height, verdict, heading: r.heading, kind: r.kind, summary: r.summary, notice: done.notice }
    setGhosts(gs => [...gs.filter(g => g.id !== ghost.id), ghost])
    setTimeout(() => setGhosts(gs => gs.filter(g => g !== ghost)), ANSWERED_MS)
  }

  return (
    <>
      {merged(requests, ghosts).map((item, index) =>
        'ghost' in item ? (
          <GhostCard key={`~${item.ghost.id}`} ghost={item.ghost} />
        ) : (
          <RequestCard
            key={item.request.request}
            request={item.request}
            held={held}
            busy={busy}
            answer={(card, verdict, command, args) => void answer(item.request, index, card, verdict, command, args)}
          />
        ),
      )}
    </>
  )
}

export function GhostCard({ ghost }: { ghost: Ghost }) {
  const key = ghost.verdict === 'approved' ? 'peers.answeredApproved' : 'peers.answeredDenied'
  return (
    <div
      data-ghost={ghost.id}
      data-peers-geom=""
      style={{ padding: '6px 0', borderTop: '1px dashed var(--border)', minHeight: ghost.height, boxSizing: 'border-box', ...muted }}
    >
      {/* The summary is the daemon's English — only an older daemon without a heading falls back to it, after the kind word, as its card did. */}
      {ghost.heading === '' && (
        <div>
          <KindWord word={ghost.kind} />
        </div>
      )}
      <Sentence text={t(key, { what: '{what}' })} values={{ what: ghost.heading !== '' ? ghost.heading : ghost.summary }} />
      <NoticeLine notice={ghost.notice} />
    </div>
  )
}

type Answer = (card: HTMLElement | null, verdict: Ghost['verdict'], command: string, args: Record<string, unknown>) => void

export function RequestCard({
  request: r,
  held,
  busy,
  answer,
  asDialog,
  noOff,
  headingId,
}: {
  request: PeerStateRequest
  held: boolean
  busy: boolean
  answer: Answer
  /** The buttons in their dialog form ([`RequestButtons`]). */
  asDialog?: boolean
  /** [`RequestButtons`]' `noOff`. */
  noOff?: boolean
  /** An id for the heading, for a dialog's `aria-describedby`. */
  headingId?: string
}) {
  const card = useRef<HTMLDivElement>(null)
  return (
    <div ref={card} data-request={r.request} data-peers-geom="" style={{ padding: '6px 0', borderTop: '1px dashed var(--border)' }}>
      <div id={headingId} style={{ fontWeight: 600 }}>
        {r.heading !== '' ? <Outside>{r.heading}</Outside> : <KindWord word={r.kind} />}
      </div>
      {/* The one-line summary is the daemon's English; the translated heading and lines say it all — it shows only for an older daemon. */}
      {r.heading === '' && (
        <div style={muted}>
          <Outside>{r.summary}</Outside>
        </div>
      )}
      <div data-testid="peers-request-lines" style={{ marginTop: 4 }}>
        {r.lines.map((line, i) =>
          line === '' ? (
            <div key={i} style={{ height: 6 }} />
          ) : (
            <div key={i}>
              <Outside>{line}</Outside>
            </div>
          ),
        )}
      </div>
      {/* An incoming card has no asker: the PC that tried to connect is named in the daemon's heading and lines. */}
      {r.kind !== 'incoming' && (
        <div style={{ ...muted, marginTop: 4 }}>
          {r.agent_id !== null ? (
            // The system-written id first, then the agent's own name (quoted by the daemon) — as the dialog does.
            r.agent_name !== null ? (
              <Sentence text={t('peers.askedBy', { id: '{id}', name: '{name}' })} values={{ id: r.agent_id.slice(0, 8), name: r.agent_name }} />
            ) : (
              <Sentence text={t('peers.askedByNoName', { id: '{id}' })} values={{ id: r.agent_id.slice(0, 8) }} />
            )
          ) : (
            t('peers.askedBySystem')
          )}
          {r.origin !== null && (
            <>
              {' · '}
              <Sentence text={t('peers.origin', { pc: '{pc}' })} values={{ pc: r.origin }} />
            </>
          )}
        </div>
      )}
      <div style={row}>
        <RequestButtons request={r} held={held} busy={busy} asDialog={asDialog} noOff={noOff} answer={(...a) => answer(card.current, ...a)} />
      </div>
    </div>
  )
}

export function RequestButtons({
  request,
  held,
  busy,
  answer,
  asDialog,
  noOff,
}: {
  request: PeerStateRequest
  held: boolean
  busy: boolean
  answer: (verdict: Ghost['verdict'], command: string, args: Record<string, unknown>) => void
  /** The plain no is off too (the dialog's own hold on it). */
  noOff?: boolean
  /** The OS dialog's form (module head): the plain no is the default answer, and the third answer waits out the hold too. */
  asDialog?: boolean
}) {
  const id = request.request
  // The buttons that say yes wait out the hold; the ones that say no never do — except the third answer in the dialog form.
  const yesOff = busy || held
  const thirdOff = asDialog ? yesOff : busy
  const plainNoOff = busy || Boolean(noOff)
  const approve = (extra: Record<string, unknown> = {}) => answer('approved', 'peers.approve', { request: id, ...extra })
  const deny = (extra: Record<string, unknown> = {}) => answer('denied', 'peers.deny', { request: id, ...extra })
  if (request.kind === 'adopt') {
    // Adopt / not this run / start fresh — the third answer is an approve with `start_fresh`, never a deny with `stop_asking`.
    return (
      <>
        <Btn fixed guarded off={yesOff} testId="peers-adopt" onClick={() => approve()}>
          {t('peers.adopt')}
        </Btn>
        <Btn fixed off={plainNoOff} defaultAnswer={asDialog} onClick={() => deny()}>
          {t('peers.notThisRun')}
        </Btn>
        <ConfirmBtn
          fixed
          off={yesOff}
          testId="peers-start-fresh"
          warning={t('peers.startFreshConfirm')}
          onConfirm={() => approve({ startFresh: true })}
        >
          {t('peers.startFresh')}
        </ConfirmBtn>
      </>
    )
  }
  if (request.kind === 'incoming') {
    // A PC that tried to connect inside the accept-new window (ADR-0466): Add approves it; Ignore is a plain deny — the daemon then
    //   raises no card for that ID for the rest of that window only.
    return (
      <>
        <Btn fixed guarded off={yesOff} testId="peers-incoming-add" onClick={() => approve()}>
          {t('pcLink.add')}
        </Btn>
        <Btn fixed off={plainNoOff} defaultAnswer={asDialog} testId="peers-incoming-ignore" onClick={() => deny()}>
          {t('pcLink.ignore')}
        </Btn>
      </>
    )
  }
  if (request.kind === 'acceptList') {
    return (
      <>
        <Btn fixed guarded off={yesOff} testId="peers-accept" onClick={() => approve()}>
          {t('peers.acceptList')}
        </Btn>
        <Btn fixed off={plainNoOff} defaultAnswer={asDialog} onClick={() => deny()}>
          {t('peers.notNow')}
        </Btn>
        <Btn fixed guarded={asDialog} off={thirdOff} onClick={() => deny({ stopAsking: true })}>
          {t('peers.notThisRun')}
        </Btn>
      </>
    )
  }
  return (
    <>
      <Btn fixed guarded off={yesOff} testId="peers-approve" onClick={() => approve()}>
        {t('peers.approve')}
      </Btn>
      <Btn fixed off={plainNoOff} defaultAnswer={asDialog} testId="peers-deny" onClick={() => deny()}>
        {t('peers.deny')}
      </Btn>
      <Btn fixed guarded={asDialog} off={thirdOff} testId="peers-deny-stop" onClick={() => deny({ stopAsking: true })}>
        {t('peers.denyAndStop')}
      </Btn>
    </>
  )
}

