// The PC link's answer and safety pieces, shared by the PC connection tab (`PcConnectionTab.tsx`), its dialogs and main's
//   approval popup (`ApprovalPopup.tsx`): request cards with their answer buttons, the hold that keeps a yes-button from acting under a
//   pointer something else moved there, the answered placeholders, notices and the words for the daemon's states.
// ★Actions run only on the human path★: a card answers through a `humanOnly` command of `commands/peerCommands.ts` run by the caller
//   through `runAsHuman` (never `run`, never the bus).
// ★Mis-aimed clicks★ — nothing that says yes acts under a pointer that something else moved there:
//   - an answered card keeps its place for [`ANSWERED_MS`] as a placeholder with the outcome ([`RequestList`]), so the next card does
//     not slide under the pointer that just answered;
//   - in the PC connection tab and its dialogs, the buttons that say yes and the two-step buttons are held for [`HOLD_MS`] after
//     anything that can move them — the caller puts each such change in the [`useHold`] key (the cards shown, the UI language,
//     [`useGeometry`]'s counter, its own place in the layout). The look follows React's render; ★the press itself is checked against
//     [`MoveClock`] at click time★, which those changes stamp synchronously, so a click that lands before React has re-rendered the
//     hold is refused too. The answer buttons have one width in every language;
//   - Start fresh needs a second click ([`ConfirmBtn`]), not taken within [`HOLD_MS`] of the first;
//   - ADR-0484: in the dialog form (`asDialog`, the approval popup — a guarded `Modal`) the shared modal's guard holds every button,
//     the plain no and ✕ included, after attention events only (no move hold) and is enforced at the modal boundary; [`Btn`] only
//     shows it (`useModalGuard`). The plain no is marked as the default answer (`data-default-answer`, where the dialog's first Tab
//     lands), and the third answer, a no that stops asking included, is guarded like a yes.
//   What is held: every answer that says yes (Allow, Add, Accept, Adopt, Start fresh), a confirm's acting button, and every control
//     that turns exposure on — the switch "Connect with other PCs", a connection method switched on (an agent may only request
//     these — ADR-0463 d4). What is not: the answers that say no and every control that turns something off (a switch turned off) —
//     a mis-aimed one only narrows what this PC accepts.
// ★Text from outside is data★: PC names, agent names, IDs, the daemon's lines and errors are React text nodes only (no HTML), each in a
//   `<bdi>` so a right-to-left or control character cannot reorder the sentence around it.
// ★Notices are kept as data and translated at render★ (ADR-0373) — a language switch re-words them.
// ADR-0519: ★every peer command is called through [`peerCall`]★, which tags its rejection with the operation ([`PeerOp`]); a refusal
//   reads as that operation's head, an action chosen by code and reason, and the daemon's detail as the cause ([`refusalLine`]).
// ★Style = variables only (theme-compliant)★ like the other slot contents.

// ADR-0394

import { createContext, useContext, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { runAsHuman } from '../../../commands/registry'
import { useDaemonWait, WaitLabel, type DaemonWait, type Refusal, type RunResult } from '../../../components/ui/daemonWait'
import { MODAL_GUARD_MS, useModalGuard } from '../../../components/ui/Modal'
import { getLanguage, t } from '../../../i18n'
import { applyParticles } from '../../../i18n/koParticle'
import type { PlainKey, StringKey } from '../../../i18n'
import { useViewStore } from '../../../store/viewStore'

/** How long the buttons that say yes stay held after the request cards change — the shared modal's guard, so every hold is one length. */
export const HOLD_MS = MODAL_GUARD_MS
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

/**
 * A translated template whose `{word}` values stay isolated text nodes (a value is never parsed as markup or as a placeholder). A
 * Korean particle right after a value takes the form that value needs (`applyParticles`, ADR-0509) — only the text beside the node changes.
 */
export function Sentence({ text, values }: { text: string; values: Record<string, string> }) {
  const parts = applyParticles(text, values, getLanguage()).split(/(\{\w+\})/g)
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
  /** A new ID from a new key that replaced this PC's key (`id_change: new_key`) — every other PC must remove the old ID. */
  | { kind: 'regenerated'; id: string }
  /** A new ID from a fresh start (`id_change: fresh`) — the identity saved under the other machine stays, so no old ID is to be removed. */
  | { kind: 'fresh'; id: string }
  | { kind: 'failed'; refusal: Refusal }
  /** One of this app's own lines, by its key (a no-answer line, a plain "already gone"). */
  | { kind: 'line'; key: LineKey }

/** The lines a notice carries by key — each without placeholders. */
export type LineKey = Extract<StringKey, `pcLink.noAnswer${string}`> | 'pcLink.noLongerWaiting' | 'pcLink.ignoreGone'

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
    case 'fresh':
      body = <Sentence text={t('peers.startedFresh', { id: '{id}' })} values={{ id: groupId(notice.id) }} />
      break
    case 'failed':
      body = <RefusalText refusal={notice.refusal} />
      break
    case 'line':
      body = t(notice.key)
      break
  }
  return (
    <div role="status" style={{ ...muted, marginTop: 4 }}>
      {body}
    </div>
  )
}

// ── refusals: data, worded at render (ADR-0519) ──────────────────────────────

/** Which action a peer command call is — the head of its refusal line. One daemon command serves several (`peers.setNetwork`). */
export type PeerOp =
  | 'add'
  | 'redial'
  | 'addCancel'
  | 'rename'
  | 'setAddress'
  /** The Edit dialog's address, sent after its rename succeeded in the same Save. */
  | 'setAddressAfterRename'
  | 'remove'
  | 'networkSwitch'
  | 'lanName'
  | 'methods'
  | 'answer'
  | 'ignore'
  | 'newKey'

const OP_HEAD = {
  add: 'pcLink.refusedAdd',
  redial: 'pcLink.refusedRedial',
  addCancel: 'pcLink.refusedAddCancel',
  rename: 'pcLink.refusedRename',
  setAddress: 'pcLink.refusedSetAddress',
  setAddressAfterRename: 'pcLink.refusedSetAddressAfterRename',
  remove: 'pcLink.refusedRemove',
  networkSwitch: 'pcLink.refusedSetting',
  lanName: 'pcLink.refusedSetting',
  methods: 'pcLink.refusedSetting',
  answer: 'pcLink.refusedAnswer',
  ignore: 'pcLink.refusedIgnore',
  newKey: 'pcLink.refusedNewKey',
} as const satisfies Record<PeerOp, PlainKey>

/** The operations that send a value the person typed — an `INVALID_ARGUMENT` refusal of one asks to check it. */
const INPUT_OPS: ReadonlySet<string> = new Set<PeerOp>(['add', 'rename', 'setAddress', 'setAddressAfterRename', 'lanName', 'methods'])

/**
 * The daemon's refusal reasons (`args.reason`) this build words — the vocabulary on `refused()` in the daemon's peer commands; a new
 * word goes there and here together. A word not here, or on a code it does not go with, reads as no reason.
 */
type RefusalReason = 'link_off' | 'link_down' | 'reasked' | 'applied_failed'

/** The heads of a `reasked` refusal by its `reask` outcome. */
const REASK_HEAD = {
  asked: 'pcLink.reaskedAsked',
  pending: 'pcLink.reaskedPending',
  not_asked: 'pcLink.reaskedNotAsked',
} as const satisfies Record<string, PlainKey>

function reasonOf(refusal: Refusal): RefusalReason | undefined {
  const word = refusal.args?.reason
  if (word === 'applied_failed') return word
  return refusal.code === 'CONFLICT' && (word === 'link_off' || word === 'link_down' || word === 'reasked') ? word : undefined
}

/** An approved request used up whose apply failed — the answer was recorded, so no line that says otherwise replaces it. */
function appliedFailed(refusal: Refusal): boolean {
  return reasonOf(refusal) === 'applied_failed'
}

/** The request a re-asked refusal names — asked again as, or already waiting as — else `undefined`. */
function reaskedAs(notice: Notice): string | undefined {
  if (notice.kind !== 'failed' || reasonOf(notice.refusal) !== 'reasked') return undefined
  const request = notice.refusal.args?.request
  return typeof request === 'string' ? request : undefined
}

/**
 * A refusal's line as keys: `head` = which action did not happen (by the tagged operation; an untagged or unknown one has the generic
 * head), `action` = what to do, when the code and reason tell it. Some reasons replace the head and have no action.
 */
export function refusalLine(refusal: Refusal): { head: PlainKey; action?: PlainKey } {
  const reason = reasonOf(refusal)
  if (reason === 'applied_failed') return { head: 'pcLink.refusedAppliedFailed' }
  if (reason === 'reasked') {
    const reask = refusal.args?.reask
    const head = typeof reask === 'string' ? lookup(REASK_HEAD, reask) : undefined
    if (head !== undefined) return { head }
  }
  const head = (refusal.tag === undefined ? undefined : lookup(OP_HEAD, refusal.tag)) ?? 'pcLink.refusedOther'
  let action: PlainKey | undefined
  switch (refusal.code) {
    case 'CONFLICT':
      action = reason === 'link_off' ? 'pcLink.refusalLinkOff' : reason === 'link_down' ? 'pcLink.refusalLinkDown' : undefined
      break
    case 'INVALID_ARGUMENT':
      action = refusal.tag !== undefined && INPUT_OPS.has(refusal.tag) ? 'pcLink.refusalCheckValue' : undefined
      break
    case 'NOT_FOUND':
      action = 'pcLink.refusalNotListed'
      break
    case 'INTERNAL':
      action = 'pcLink.refusalTryAgain'
      break
  }
  return action === undefined ? { head } : { head, action }
}

/** A refusal's line: its head, its action, then the daemon's detail as the cause — outside text, English in every language. */
function RefusalText({ refusal }: { refusal: Refusal }) {
  const { head, action } = refusalLine(refusal)
  return (
    <>
      {t(head)}
      {action !== undefined && ` ${t(action)}`}
      {refusal.detail !== '' && (
        <>
          {' '}
          <Outside>{refusal.detail}</Outside>
        </>
      )}
    </>
  )
}

/** A settled run's line, as a leave that waited for it shows it: the caller's line when set, else the refusal's. */
export function RunLine({ result }: { result: RunResult }) {
  const { refusal, label } = result
  // ADR-0519: an approval used up wins over the caller's not-found line.
  if (refusal !== undefined && (label === undefined || appliedFailed(refusal))) return <RefusalText refusal={refusal} />
  return label === undefined ? null : <>{t(label)}</>
}

/**
 * Calls one peer command as operation `op`. A rejection is rethrown as the same object — its class and fields kept, so the
 * `instanceof` and `code` checks still work — with `tag` = `op`, which [`refusalOf`] reads; one that is not an object becomes an
 * `Error` with its text.
 */
// ADR-0519
export async function peerCall<T>(op: PeerOp, call: () => T): Promise<Awaited<T>> {
  try {
    return await call()
  } catch (e) {
    throw Object.assign(typeof e === 'object' && e !== null ? e : new Error(String(e)), { tag: op })
  }
}

/**
 * What one command's answer means for the human — read from the answer, never from what was pressed or the peer state (another window
 * may still show a state this one has left): a new ID comes with `id_change`, the operation the daemon performed — it decides a
 * [Make a new ID key…] or an approved agent request by the state at that moment.
 */
export function noticeOf(command: string, answer: unknown): Notice {
  const a = (answer ?? {}) as { id?: unknown; id_change?: unknown; moved?: unknown }
  switch (command) {
    case 'peers.regenerateKey':
    case 'peers.approve':
      if (Array.isArray(a.moved) && a.moved.length > 0) return { kind: 'moved', fields: a.moved.join(', ') }
      // A new key and a fresh identity answer the new ID with its `id_change` (`new_key` | `fresh`); no other answer carries one.
      if (typeof a.id === 'string') return a.id_change === 'fresh' ? { kind: 'fresh', id: a.id } : { kind: 'regenerated', id: a.id }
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
 * last move ([`MoveClock`]) is refused, whatever the look says yet. Inside a guarded modal it looks off while the guard holds — the
 * modal refuses the press, not this button.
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
  const guardHeld = useModalGuard()
  const looksOff = off || guardHeld
  return (
    <button
      type="button"
      aria-disabled={looksOff || undefined}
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
        borderStyle: looksOff ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
        cursor: looksOff ? 'not-allowed' : 'pointer',
        opacity: looksOff ? 0.45 : undefined,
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

/**
 * What a slot command came to. `noAnswer` = no answer in time — the command may have been applied; `notFound` = the daemon found
 * nothing to act on (`NOT_FOUND`) and the caller gave that its own line.
 */
export type Done = { outcome: 'ok' | 'failed' | 'noAnswer' | 'notFound'; notice: Notice }

/** How a command waits for the daemon (`components/ui/daemonWait.tsx`): its lock group and the caller's lines. */
export type ActOn = {
  wait: DaemonWait
  /** The control that started it — only that one shows its "<Verb>ing…" label ([`WaitLabel`]). */
  tag?: string
  /** The line shown when no answer came in time — also the run's label in its wait scope (`RunResult`). */
  noAnswer: LineKey
  /** The line shown when the daemon answers `NOT_FOUND` (also the run's label there); without it that answer is a failure. */
  notFound?: LineKey
  /** Called once the group admits the command, before it is sent — never for a press while the group waits. */
  admitted?: () => void
  /** Called inside the run when the command succeeded, before the run settles in its wait scope. */
  ok?: () => void
}

/** Runs one human-only command as operation `op` on a lock group — `null` when the group already waits (nothing sent). */
export type RunCommand = (op: PeerOp, id: string, args: Record<string, unknown>, on: ActOn) => Promise<Done | null>

/**
 * The actions of a screen: `act(scope, op, id, args, on)` runs one human-only command as operation `op` ([`peerCall`]) through
 * `runAsHuman` on the lock group of `on` and keeps what it came to as the notice of `scope` (`null` = the caller shows it). It never
 * throws — a failure is a `failed` outcome; `null` when the group already waits (nothing sent, no notice touched).
 */
export function useHumanAct<S extends string>() {
  const [notices, setNotices] = useState<Partial<Record<S, Notice>>>({})
  /** Sets the notice of `scope`, or derives it from the one shown now. */
  const setNotice = (scope: S, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) =>
    setNotices(n => ({ ...n, [scope]: typeof notice === 'function' ? notice(n[scope]) : notice }))
  const act = async (scope: S | null, op: PeerOp, id: string, args: Record<string, unknown> | undefined, on: ActOn): Promise<Done | null> => {
    const send = async (): Promise<Done> => {
      on.admitted?.()
      if (scope) setNotice(scope, undefined)
      const answer = await peerCall(op, () => runAsHuman(id, args))
      on.ok?.()
      return { outcome: 'ok', notice: noticeOf(id, answer) }
    }
    let done: Done
    const result = await on.wait.run(send, on.tag, { noAnswerLabel: on.noAnswer, notFoundLabel: on.notFound })
    if ('busy' in result) return null
    if ('ok' in result) done = result.ok
    else if ('noAnswer' in result) done = { outcome: 'noAnswer', notice: { kind: 'line', key: on.noAnswer } }
    // A `NOT_FOUND` is still a refusal to the waiting piece (a leave waiting on it must not read it as sent); only its line is the
    //   caller's — ADR-0519: not when an approval was used up.
    else if (on.notFound !== undefined && result.failed.refusal.code === 'NOT_FOUND' && !appliedFailed(result.failed.refusal)) {
      done = { outcome: 'notFound', notice: { kind: 'line', key: on.notFound } }
    } else done = { outcome: 'failed', notice: result.failed }
    if (scope) setNotice(scope, done.notice)
    return done
  }
  return { notices, setNotice, act }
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
 * outcome in the card's place for [`ANSWERED_MS`]; one that fails, gets no answer or finds the request no longer waiting hands its line
 * to `setNotice` — the card stays, its answers on again, while the request is listed. The caller keeps the section showing that line
 * while it is set, also once the last card has gone; the next admitted answer clears it. ★Each request's answers are one lock group★
 * (`ListedRequest`): nothing else waits with them. `ghosts` belongs to the caller, so its hold key can count the placeholders.
 */
export function RequestList({
  requests,
  ghosts,
  setGhosts,
  held,
  shownWhile,
  run,
  setNotice,
}: {
  requests: PeerStateRequest[]
  ghosts: Ghost[]
  setGhosts: (update: (ghosts: Ghost[]) => Ghost[]) => void
  held: boolean
  /** While the owner showing the outcomes is mounted — a card's run outlives the card ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  run: RunCommand
  /** `request` = the request the line is about (absent when clearing). */
  setNotice: (notice: Notice | undefined, request?: string) => void
}) {
  // ★The outcome is shown by the caller, not by the card★: a push can take the row away before the reply (the daemon consumes a request
  //   before applying it), and the placeholder or the line must still come — so the card's run stays in the wait scope after the card goes.
  const answer = async (
    wait: DaemonWait,
    r: PeerStateRequest,
    index: number,
    card: HTMLElement | null,
    verdict: Ghost['verdict'],
    command: string,
    args: Record<string, unknown>,
    tag: AnswerTag,
  ) => {
    const height = card?.getBoundingClientRect().height ?? 0
    const done = await run('answer', command, args, {
      wait,
      tag,
      noAnswer: 'pcLink.noAnswerAnswer',
      notFound: 'pcLink.noLongerWaiting',
      admitted: () => setNotice(undefined),
    })
    if (done === null) return
    if (done.outcome !== 'ok') {
      // ADR-0519: a re-asked line is about the request it names, so it stays while that one is listed — the push that lists it can
      //   come after the reply, and a line about the gone request would go at once (`useClearOnNew`).
      setNotice(done.notice, reaskedAs(done.notice) ?? r.request)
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
          <ListedRequest
            key={item.request.request}
            request={item.request}
            held={held}
            shownWhile={shownWhile}
            answer={(wait, ...a) => void answer(wait, item.request, index, ...a)}
          />
        ),
      )}
    </>
  )
}

/** One listed request card with its own lock group. */
function ListedRequest({
  request,
  held,
  shownWhile,
  answer,
}: {
  request: PeerStateRequest
  held: boolean
  shownWhile: () => boolean
  answer: (wait: DaemonWait, ...a: Parameters<Answer>) => void
}) {
  const wait = useDaemonWait({ shownWhile })
  return <RequestCard request={request} held={held} wait={wait} answer={(...a) => answer(wait, ...a)} />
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

/** Which answer button was pressed — its `WaitLabel` tag. The plain no of a dialog (✕, Esc) is `no`. */
export type AnswerTag = 'yes' | 'no' | 'third'

type Answer = (card: HTMLElement | null, verdict: Ghost['verdict'], command: string, args: Record<string, unknown>, tag: AnswerTag) => void

export function RequestCard({
  request: r,
  held,
  wait,
  off,
  answer,
  asDialog,
  headingId,
}: {
  request: PeerStateRequest
  held: boolean
  /** The lock group of this request's answers — they are off while it waits. */
  wait: DaemonWait
  /** Every answer off (the popup's question whose row has gone). */
  off?: boolean
  answer: Answer
  /** The buttons in their dialog form ([`RequestButtons`]). */
  asDialog?: boolean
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
      <div style={row}>
        <RequestButtons
          request={r}
          held={held}
          wait={wait}
          off={off}
          asDialog={asDialog}
          answer={(...a) => answer(card.current, ...a)}
        />
      </div>
    </div>
  )
}

export function RequestButtons({
  request,
  held,
  wait,
  off,
  answer,
  asDialog,
}: {
  request: PeerStateRequest
  held: boolean
  wait: DaemonWait
  off?: boolean
  answer: (verdict: Ghost['verdict'], command: string, args: Record<string, unknown>, tag: AnswerTag) => void
  /** The OS dialog's form (module head): the plain no is the default answer, and the third answer waits out the hold too. */
  asDialog?: boolean
}) {
  const id = request.request
  const busy = wait.waiting || off === true
  // The buttons that say yes wait out the hold; the ones that say no never do — except the third answer in the dialog form.
  const yesOff = busy || held
  const thirdOff = asDialog ? yesOff : busy
  const approve = (tag: AnswerTag, extra: Record<string, unknown> = {}) => answer('approved', 'peers.approve', { request: id, ...extra }, tag)
  const deny = (tag: AnswerTag, extra: Record<string, unknown> = {}) => answer('denied', 'peers.deny', { request: id, ...extra }, tag)
  const label = (tag: AnswerTag, text: string, busyLabel: string) => <WaitLabel wait={wait} tag={tag} label={text} busyLabel={busyLabel} />
  if (request.kind === 'adopt') {
    // Adopt / not this run / start fresh — the third answer is an approve with `start_fresh`, never a deny with `stop_asking`.
    return (
      <>
        <Btn fixed guarded off={yesOff} testId="peers-adopt" onClick={() => approve('yes')}>
          {label('yes', t('peers.adopt'), t('pcLink.adopting'))}
        </Btn>
        <Btn fixed off={busy} defaultAnswer={asDialog} onClick={() => deny('no')}>
          {label('no', t('peers.notThisRun'), t('pcLink.denying'))}
        </Btn>
        <ConfirmBtn
          fixed
          off={yesOff}
          testId="peers-start-fresh"
          warning={t('peers.startFreshConfirm')}
          onConfirm={() => approve('third', { startFresh: true })}
        >
          {label('third', t('peers.startFresh'), t('pcLink.startingFresh'))}
        </ConfirmBtn>
      </>
    )
  }
  if (request.kind === 'acceptList') {
    return (
      <>
        <Btn fixed guarded off={yesOff} testId="peers-accept" onClick={() => approve('yes')}>
          {label('yes', t('peers.acceptList'), t('pcLink.accepting'))}
        </Btn>
        <Btn fixed off={busy} defaultAnswer={asDialog} onClick={() => deny('no')}>
          {label('no', t('peers.notNow'), t('pcLink.denying'))}
        </Btn>
        <Btn fixed guarded={asDialog} off={thirdOff} onClick={() => deny('third', { stopAsking: true })}>
          {label('third', t('peers.notThisRun'), t('pcLink.denying'))}
        </Btn>
      </>
    )
  }
  return (
    <>
      <Btn fixed guarded off={yesOff} testId="peers-approve" onClick={() => approve('yes')}>
        {label('yes', t('peers.approve'), t('pcLink.allowing'))}
      </Btn>
      <Btn fixed off={busy} defaultAnswer={asDialog} testId="peers-deny" onClick={() => deny('no')}>
        {label('no', t('peers.deny'), t('pcLink.denying'))}
      </Btn>
      <Btn fixed guarded={asDialog} off={thirdOff} testId="peers-deny-stop" onClick={() => deny('third', { stopAsking: true })}>
        {label('third', t('peers.denyAndStop'), t('pcLink.denying'))}
      </Btn>
    </>
  )
}
