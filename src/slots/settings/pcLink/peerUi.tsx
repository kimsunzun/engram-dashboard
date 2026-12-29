// The PC link's answer and safety pieces, shared by the PC connection tab (`PcConnectionTab.tsx`), its dialogs and main's
//   approval popup (`ApprovalPopup.tsx`): request cards with their answer buttons, the answered placeholders, notices and the words for
//   the daemon's states.
// ★Actions run only on the human path★: a card answers through a `humanOnly` command of `commands/peerCommands.ts` run by the caller
//   through `runAsHuman` (never `run`, never the bus).
// ★A button works on the first press★ (ADR-0547): nothing on a page or in a dialog holds one because the window, the scroll or the rows moved. What
//   keeps a stray press from saying yes:
//   - the approval popup's first second is the shared modal's (`components/ui/inputGate.ts`), every button and Esc included. The plain no is
//     marked as the default answer (`data-default-answer`, where the dialog's first Tab lands);
//   - an answered card keeps its place from the press on, also when a push takes its row before the reply, and then for [`ANSWERED_MS`] as a
//     placeholder with the outcome ([`RequestList`]) — the next card does not slide under the pointer that just answered;
//   - a card whose question changes in the middle of a press or a double click ignores the rest of it ([`useGestureOn`]);
//   - Start fresh needs a second activation of its own ([`ConfirmButton`]), not taken within [`HOLD_MS`] of the first: neither a double click
//     nor a held key passes.
// ADR-0549: ★the question is drawn from the daemon's fields★ ([`RequestBody`]) — title, what changes, the ID to compare, what follows, notes; the
//   IDs and the request number behind Details. An older daemon sends none (`title_text` absent): its finished lines are shown instead. An
//   answer names the asking it read (`presentation`), so one that changed meanwhile is refused and read again.
// ★Text from outside is data★: PC names, agent names, IDs, the daemon's lines and errors are React text nodes only (no HTML), each in a
//   `<bdi>` so a right-to-left or control character cannot reorder the sentence around it.
// ★Notices are kept as data and translated at render★ (ADR-0373) — a language switch re-words them.
// ADR-0519: ★every peer command is called through [`peerCall`]★, which tags its rejection with the operation ([`PeerOp`]); a refusal
//   reads as that operation's head, an action chosen by code and reason, and the daemon's detail as the cause ([`refusalLine`]).
// ADR-0394

import { useContext, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type ReactNode, type SyntheticEvent } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateChange } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateChange'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { Button, type ButtonProps } from '../../../components/ui/Button'
import { tagged, useDaemonWait, type DaemonWait, type Refusal, type RunResult } from '../../../components/ui/daemonWait'
import { DisclosureButton } from '../../../components/ui/DisclosureButton'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { PressHoldContext } from '../../../components/ui/pressHold'
import { SendButton } from '../../../components/ui/SendButton'
import { SettingsRow } from '../../../components/ui/SettingsParts'
import { getLanguage, t } from '../../../i18n'
import { applyParticles } from '../../../i18n/koParticle'
import type { PlainKey, StringKey } from '../../../i18n'
import { copyText } from '../../../lib/copyText'
import { lookup, onlineKey } from '../../../lib/peerWords'
import { usePeerStore } from '../../../store/peerStore'
import type { SettingProblem } from '../settingSender'
import { cardFieldLabel, isCardKey, type CardKey } from './cardFields'

/** A setting that can keep the switch from going on: one under Connection methods, or this PC's Name (ADR-0548 decision 3). */
export type HoldingField = CardKey | 'lan_name'

/** How long after its first press a two-step button takes no second one, and an answered card keeps its place at least — as long as the shared modal's hold. */
export const HOLD_MS = MODAL_GUARD_MS
/** How long an armed two-step button waits for its second click. */
export const CONFIRM_MS = 4000
/** How long an answered request keeps its place (a placeholder with the outcome). */
export const ANSWERED_MS = 3000

/** States in which the daemon refuses a new key — the button is not offered then. */
export const NO_REGENERATE = new Set(['key_transient', 'adopt_or_fresh', 'unavailable', 'not_started'])

/** Other PCs can link now: the endpoint runs, and not for phones alone (ADR-0552). */
export function pcsMayLink(state: PeerState): boolean {
  return state.endpoint === 'up' && state.network?.enabled !== false
}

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

export function OnlineWord({ word }: { word: string }) {
  const key = onlineKey(word)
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
export type LineKey =
  | Extract<StringKey, `pcLink.noAnswer${string}` | `phones.noAnswer${string}`>
  | 'pcLink.noLongerWaiting'
  | 'pcLink.ignoreGone'
  | 'pcLink.copyFailed'
  | 'phones.gone'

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
  const failed = notice.kind === 'failed' || (notice.kind === 'line' && (notice.key.includes('.noAnswer') || notice.key === 'pcLink.copyFailed'))
  return (
    <div role="status" style={{ color: failed ? 'var(--status-danger)' : 'var(--text-muted)' }}>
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
  | 'phoneAccess'
  | 'phoneAdd'
  | 'phoneRename'
  | 'phoneRemove'
  | 'phoneIgnore'
  /** On a phone: the name or address of the PC it uses. */
  | 'phonePcEdit'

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
  phoneAccess: 'pcLink.refusedSetting',
  phoneAdd: 'phones.refusedAdd',
  phoneRename: 'phones.refusedRename',
  phoneRemove: 'phones.refusedRemove',
  phoneIgnore: 'phones.refusedIgnore',
  phonePcEdit: 'phone.refusedEdit',
} as const satisfies Record<PeerOp, PlainKey>

/** The operations that send a value the person typed — an `INVALID_ARGUMENT` refusal of one asks to check it. */
const INPUT_OPS: ReadonlySet<string> = new Set<PeerOp>(['add', 'rename', 'setAddress', 'setAddressAfterRename', 'lanName', 'methods', 'phoneAdd', 'phoneRename'])

/**
 * The daemon's refusal reasons (`args.reason`) and the codes each goes with (`null` = any) — the vocabulary on `refused()` in the daemon's
 * peer commands; a new word goes there and here together. A word not here, or on a code it does not go with, reads as no reason.
 */
// ADR-0586 decision 4: `blocked` carries `state`; `bad_value` `field`; `name_taken` · `already_listed` · `own_id` `kind` (pc | phone).
type RefusalReason =
  | 'link_off'
  | 'link_down'
  | 'link_busy'
  | 'reasked'
  | 'applied_failed'
  | 'question_changed'
  | 'blocked'
  | 'list_not_writable'
  | 'bad_value'
  | 'name_taken'
  | 'already_listed'
  | 'own_id'

const REASON_CODES: Record<RefusalReason, readonly string[] | null> = {
  link_off: ['CONFLICT'],
  link_down: ['CONFLICT'],
  link_busy: ['CONFLICT'],
  reasked: ['CONFLICT'],
  applied_failed: null,
  question_changed: ['CONFLICT'],
  blocked: ['CONFLICT'],
  list_not_writable: ['CONFLICT'],
  bad_value: ['INVALID_ARGUMENT'],
  name_taken: ['CONFLICT', 'INVALID_ARGUMENT'],
  already_listed: ['CONFLICT', 'INVALID_ARGUMENT'],
  own_id: ['INVALID_ARGUMENT'],
}

/** The heads of a `reasked` refusal by its `reask` outcome. */
const REASK_HEAD = {
  asked: 'pcLink.reaskedAsked',
  pending: 'pcLink.reaskedPending',
  not_asked: 'pcLink.reaskedNotAsked',
} as const satisfies Record<string, PlainKey>

/** This page's own reason, never the daemon's: the switch waits for a value that is not the daemon's (ADR-0548 decision 3). */
const FIELD_NOT_SAVED = 'field_not_saved'

/** What the send of the switch, or of Local network, rejects with while `field` holds it back; `refused` = its value has to be corrected, else it is not confirmed. */
export function fieldNotSaved(field: HoldingField, refused: boolean): BusCommandError {
  return new BusCommandError({ code: 'CONFLICT', message: `the value of ${field} is not saved`, args: { reason: FIELD_NOT_SAVED, field, refused } })
}

/** The field a [`fieldNotSaved`] refusal names, else `null`. */
export function notSavedField(refusal: Refusal | undefined): HoldingField | null {
  const field = refusal?.args?.reason === FIELD_NOT_SAVED ? refusal.args.field : undefined
  return field === 'lan_name' || (typeof field === 'string' && isCardKey(field)) ? field : null
}

/** Why the switch does not go on, and what to do about it. */
export function HeldBackText({ field, refused }: { field: HoldingField; refused: boolean }) {
  // Its row is under This PC, not under Connection methods.
  if (field === 'lan_name') return <>{t(refused ? 'pcLink.switchNameHeldBack' : 'pcLink.switchNameNotConfirmed', { field: t('pcLink.name') })}</>
  return <>{t(refused ? 'pcLink.switchHeldBack' : 'pcLink.switchNotConfirmed', { field: cardFieldLabel(field) })}</>
}

function reasonOf(refusal: Refusal): RefusalReason | undefined {
  const word = refusal.args?.reason
  if (typeof word !== 'string' || !Object.prototype.hasOwnProperty.call(REASON_CODES, word)) return undefined
  const reason = word as RefusalReason
  const codes = REASON_CODES[reason]
  return codes === null || (refusal.code !== undefined && codes.includes(refusal.code)) ? reason : undefined
}

/** The answer named an asking that is not the one listed now — nothing was done. */
export function questionChanged(notice: Notice): boolean {
  return notice.kind === 'failed' && reasonOf(notice.refusal) === 'question_changed'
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
  if (reason === 'question_changed') return { head: 'pcLink.questionChanged' }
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
  const field = notSavedField(refusal)
  if (field !== null) return <HeldBackText field={field} refused={refusal.args?.refused === true} />
  const { head, action } = refusalLine(refusal)
  // The daemon's words for a changed question add nothing a person can act on.
  if (head === 'pcLink.questionChanged') return <>{t(head)}</>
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

/** Why a settings control's last send did not land (`../settingSender.ts`): the refusal, else the control's no-answer line. */
export function ProblemText({ problem, noAnswer }: { problem: SettingProblem; noAnswer: LineKey }) {
  return problem.refusal === undefined ? <>{t(noAnswer)}</> : <RefusalText refusal={problem.refusal} />
}

/** A settled run's line, as a leave that waited for it shows it: the caller's line when set, else the refusal's. */
export function RunLine({ result }: { result: RunResult }) {
  const { refusal, label, failureLine } = result
  if (refusal !== undefined && failureLine !== undefined) return <>{failureLine(refusal)}</>
  // ADR-0519: an approval used up wins over the caller's not-found line.
  if (refusal !== undefined && (label === undefined || appliedFailed(refusal))) return <RefusalText refusal={refusal} />
  return label === undefined ? null : <>{t(label)}</>
}

/** Calls one peer command as operation `op`: its rejection carries `tag` = `op` ([`tagged`]). */
// ADR-0519
export function peerCall<T>(op: PeerOp, call: () => T): Promise<Awaited<T>> {
  return tagged(op, call)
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

// ── parts ────────────────────────────────────────────────────────────────────

const muted: CSSProperties = { color: 'var(--text-muted)' }

/** For a button a key must be pressed anew for: a held Enter clicks with every repeat of the key, and without its keydown there is no click. */
export function noKeyRepeat(e: KeyboardEvent): void {
  if (e.repeat) e.preventDefault()
}

/**
 * A button that needs a second activation: the first arms it (it says so and shows `warning`), a second one within [`CONFIRM_MS`] acts —
 * ★but not one within [`HOLD_MS`] of the arming, and never a key repeat★, so neither a double click nor a held Enter passes.
 */
export function ConfirmButton({
  onConfirm,
  children,
  warning,
  ...button
}: Omit<ButtonProps, 'onClick' | 'onKeyDown'> & { onConfirm: () => void; warning: ReactNode }) {
  const [armedAt, setArmedAt] = useState<number | null>(null)
  useEffect(() => {
    if (armedAt === null) return
    const timer = setTimeout(() => setArmedAt(null), CONFIRM_MS)
    return () => clearTimeout(timer)
  }, [armedAt])
  return (
    <>
      <Button
        {...button}
        onKeyDown={noKeyRepeat}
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
      </Button>
      {armedAt !== null && (
        <div role="alert" style={{ flexBasis: '100%' }}>
          {warning}
        </div>
      )}
    </>
  )
}

export function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState<boolean | null>(null)
  return (
    <>
      <Button onClick={() => void copyText(text, 'pcLink').then(setCopied)}>{copied === true ? t('peers.copied') : t('peers.copy')}</Button>
      {copied === false && (
        <div role="alert" style={{ flexBasis: '100%', textAlign: 'right', color: 'var(--status-danger)' }}>
          {t('pcLink.copyFailed')}
        </div>
      )}
    </>
  )
}

/**
 * What a slot command came to. `noAnswer` = no answer in time — the command may have been applied; `notFound` = the daemon found
 * nothing to act on (`NOT_FOUND`) and the caller gave that its own line.
 */
export type Done = {
  outcome: 'ok' | 'failed' | 'noAnswer' | 'notFound'
  notice: Notice
  /** The daemon's answer, with `ok`. */
  answer?: unknown
}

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
      return { outcome: 'ok', notice: noticeOf(id, answer), answer }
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
    // The new question is on its way by push too; the read brings it when this window missed that.
    if (questionChanged(done.notice)) void usePeerStore.getState().read()
    if (scope) setNotice(scope, done.notice)
    return done
  }
  return { notices, setNotice, act }
}

/** An answered request's place, kept from the press on — then for [`ANSWERED_MS`] with its outcome — so the next card does not slide under the pointer that just answered. */
export type Ghost = {
  id: string
  index: number
  /** What was answered, kept as data and worded at render. */
  request: PeerStateRequest
  /** `null` = the answer is on its way, or did not land: the card itself keeps the place. */
  answered: { verdict: Verdict; height: number; notice: Notice } | null
}

/** What an answer came to: `putOff` = "Later", the question is asked again. */
type Verdict = 'approved' | 'denied' | 'putOff'

const VERDICT_KEY = {
  approved: 'peers.answeredApproved',
  denied: 'peers.answeredDenied',
  putOff: 'peers.answeredPutOff',
} as const satisfies Record<Verdict, StringKey>

/** `gone` = its row has left the list; the card only keeps the place. */
export type Shown = { request: PeerStateRequest; gone?: true } | { ghost: Ghost }

/** The cards in order: an answered request shows as its placeholder, and what keeps the place of a request that is gone stays there. */
export function merged(requests: PeerStateRequest[], ghosts: Ghost[]): Shown[] {
  const byId = new Map(ghosts.map(g => [g.id, g]))
  const out: Shown[] = requests.map(r => {
    const ghost = byId.get(r.request)
    return ghost !== undefined && ghost.answered !== null ? { ghost } : { request: r }
  })
  const listed = new Set(requests.map(r => r.request))
  for (const ghost of [...ghosts].sort((a, b) => a.index - b.index)) {
    if (listed.has(ghost.id)) continue
    out.splice(Math.min(ghost.index, out.length), 0, ghost.answered === null ? { request: ghost.request, gone: true } : { ghost })
  }
  return out
}

/** Brings what `find` gives into view when `requests` holds one not shown before — the attention cue for a new request. */
export function useRevealNew(find: () => HTMLElement | null, requests: PeerStateRequest[]): void {
  const listKey = requests.map(r => r.request).join('|')
  const seen = useRef<Set<string>>(new Set())
  useEffect(() => {
    const fresh = requests.some(r => !seen.current.has(r.request))
    seen.current = new Set(requests.map(r => r.request))
    if (fresh) find()?.scrollIntoView?.({ block: 'nearest' })
  }, [listKey]) // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * The request cards in order with their answered placeholders ([`merged`]). ★A card keeps its place from the press of its answer★: a push
 * can take the row away before the reply, and the second click of a double click would land on the next card. An answer that succeeds leaves
 * a placeholder with the outcome there for [`ANSWERED_MS`]; one that fails, gets no answer or finds the request no longer waiting hands its
 * line to `setNotice` — the card stays, its answers on again, while the request is listed; one no longer listed goes [`HOLD_MS`] after the
 * press at the earliest. The caller keeps the section showing that line while it is set, also once the last card has gone; the next admitted
 * answer clears it. ★Each request's answers are one lock group★ (`ListedRequest`): nothing else waits with them. `ghosts` belongs to the
 * caller, which keeps the section up while one stays.
 */
export function RequestList({
  requests,
  ghosts,
  setGhosts,
  shownWhile,
  run,
  setNotice,
}: {
  requests: PeerStateRequest[]
  ghosts: Ghost[]
  setGhosts: (update: (ghosts: Ghost[]) => Ghost[]) => void
  /** While the owner showing the outcomes is mounted — a card's run outlives the card ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  run: RunCommand
  /** `request` = the request the line is about (absent when clearing). */
  setNotice: (notice: Notice | undefined, request?: string) => void
}) {
  // ★The outcome is shown by the caller, not by the card★: the card can be gone before the reply when the panel's list is, and the
  //   placeholder or the line must still come — so the card's run stays in the wait scope after the card goes.
  const answer = async (wait: DaemonWait, r: PeerStateRequest, index: number, card: HTMLElement | null, given: Given) => {
    const height = card?.getBoundingClientRect().height ?? 0
    const place: Ghost = { id: r.request, index, request: r, answered: null }
    const leave = (ghost: Ghost) => setGhosts(gs => gs.filter(g => g !== ghost))
    const pressedAt = Date.now()
    const done = await run('answer', given.command, given.args, {
      wait,
      tag: given.tag,
      noAnswer: 'pcLink.noAnswerAnswer',
      notFound: 'pcLink.noLongerWaiting',
      admitted: () => {
        setNotice(undefined)
        setGhosts(gs => [...gs.filter(g => g.id !== place.id), place])
      },
    })
    if (done === null) return
    if (done.outcome !== 'ok') {
      // ADR-0519: a re-asked line is about the request it names, so it stays while that one is listed — the push that lists it can
      //   come after the reply, and a line about the gone request would go at once (`useClearOnNew`).
      setNotice(done.notice, reaskedAs(done.notice) ?? r.request)
      const rest = pressedAt + HOLD_MS - Date.now()
      if (rest > 0) setTimeout(() => leave(place), rest)
      else leave(place)
      return
    }
    const verdict: Verdict =
      given.command === 'peers.approve' ? 'approved' : (done.answer as { outcome?: unknown } | null)?.outcome === 'put_off' ? 'putOff' : 'denied'
    const ghost: Ghost = { ...place, answered: { verdict, height, notice: done.notice } }
    setGhosts(gs => [...gs.filter(g => g.id !== ghost.id), ghost])
    setTimeout(() => leave(ghost), ANSWERED_MS)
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
            gone={item.gone === true}
            shownWhile={shownWhile}
            answer={(wait, card, given) => void answer(wait, item.request, index, card, given)}
          />
        ),
      )}
    </>
  )
}

/** What a card asks now: another one after the same request was put off or asked again. */
export function askingOf(r: PeerStateRequest): string {
  return `${r.request}#${r.presentation ?? `${r.title_text ?? r.heading}\n${r.lines.join('\n')}`}`
}

/**
 * ★A press answers the question it began on★: handlers for the element around the answers of `asking`. When the question changes in the middle
 * of a gesture — between press and release, between the two clicks of a double click, under a held key — the rest of that gesture does
 * nothing. (In the popup the shared dialog holds a new question.) A click no pointer or key made (a screen reader, a script) is one of its own.
 */
function useGestureOn(asking: string) {
  // The question under the pointer as it went down — the pointerdown, since for a touch the mousedown only comes with the lift — and as the
  //   first press of the latest multi-click did.
  const down = useRef(asking)
  const first = useRef(asking)
  const key = useRef<string | null>(null)
  const refuse = (e: SyntheticEvent) => {
    e.preventDefault()
    e.stopPropagation()
  }
  const presses = (e: KeyboardEvent) => e.key === 'Enter' || e.key === ' '
  return {
    onPointerDownCapture: () => {
      down.current = asking
    },
    onMouseDownCapture: (e: MouseEvent) => {
      if (e.detail <= 1) first.current = down.current
    },
    onClickCapture: (e: MouseEvent) => {
      if ((e.detail > 0 && down.current !== asking) || (e.detail > 1 && first.current !== asking)) refuse(e)
    },
    onKeyDownCapture: (e: KeyboardEvent) => {
      if (!presses(e)) return
      if (!e.repeat) key.current = asking
      else if (key.current !== asking) refuse(e)
    },
    // A button is pressed by the release of Space.
    onKeyUpCapture: (e: KeyboardEvent) => {
      if (e.key === ' ' && key.current !== asking) refuse(e)
      if (presses(e)) key.current = null
    },
  }
}

/** One request card with its own lock group. */
function ListedRequest({
  request,
  gone,
  shownWhile,
  answer,
}: {
  request: PeerStateRequest
  gone: boolean
  shownWhile: () => boolean
  answer: (wait: DaemonWait, card: HTMLElement | null, given: Given) => void
}) {
  const wait = useDaemonWait({ shownWhile })
  const body = useRef<HTMLDivElement>(null)
  const gesture = useGestureOn(askingOf(request))
  return (
    <SettingsRow
      {...gesture}
      data-request={request.request}
      name={<RequestTitle request={request} />}
      control={
        <RequestButtons
          request={request}
          wait={wait}
          off={gone}
          answer={given => answer(wait, body.current?.closest<HTMLElement>('[data-request]') ?? null, given)}
        />
      }
    >
      <div ref={body}>
        <RequestBody request={request} />
        {request.put_off != null && (
          <p style={{ ...muted, margin: '7px 0 0' }}>{t(request.put_off === 'run' ? 'peers.notThisRun' : 'pcLink.putOff')}</p>
        )}
      </div>
    </SettingsRow>
  )
}

export function GhostCard({ ghost }: { ghost: Ghost }) {
  const { request: r, answered } = ghost
  if (answered === null) return null
  const what = r.title_text ?? (r.heading !== '' ? r.heading : r.summary)
  return (
    <SettingsRow
      data-ghost={ghost.id}
      style={{ minHeight: answered.height }}
      // The summary is the daemon's English — only an older daemon without a heading falls back to it, after the kind word, as its card did.
      name={what === r.summary && r.heading === '' ? <KindWord word={r.kind} /> : null}
    >
      <Sentence text={t(VERDICT_KEY[answered.verdict], { what: '{what}' })} values={{ what }} />
      <NoticeLine notice={answered.notice} />
    </SettingsRow>
  )
}

/** Which answer button was pressed — its [`SendButton`] tag. A dialog's Esc is `no`. */
export type AnswerTag = 'yes' | 'no' | 'third'

/** One answer as its command. */
export type Given = { command: 'peers.approve' | 'peers.deny'; args: Record<string, unknown>; tag: AnswerTag }

/** An answer to `request` as it is on screen: it names the asking when the row has a number, and only then (an older daemon refuses it). */
function given(request: PeerStateRequest, command: Given['command'], tag: AnswerTag, extra: Record<string, unknown> = {}): Given {
  const { presentation } = request
  return { command, tag, args: { request: request.request, ...extra, ...(typeof presentation === 'number' ? { presentation } : {}) } }
}

/** The plain no — what Esc answers. */
export function plainNo(request: PeerStateRequest): Given {
  return given(request, 'peers.deny', 'no')
}

/** Who wants to do what — a dialog's title, a card's name. */
export function RequestTitle({ request: r }: { request: PeerStateRequest }) {
  const title = r.title_text ?? r.heading
  return title !== '' ? <Outside>{title}</Outside> : <KindWord word={r.kind} />
}

/** A PC ID as the daemon writes it in a question, in groups of four. */
const GROUPED_ID = /^[0-9a-f]{4}( [0-9a-f]{4}){15}$/

function ChangeLine({ change: { label, from, to } }: { change: PeerStateChange }) {
  return (
    <div>
      {label !== '' && (
        <span style={muted}>
          <Outside>{label}</Outside>{' '}
        </span>
      )}
      {from != null && (
        <>
          <span style={muted}>
            <Outside>{from}</Outside>
          </span>
          {' → '}
        </>
      )}
      {GROUPED_ID.test(to) ? (
        <Outside mono>{to}</Outside>
      ) : (
        <strong className="font-semibold">
          <Outside>{to}</Outside>
        </strong>
      )}
    </div>
  )
}

/** What a request asks, under its title (head). */
export function RequestBody({ request: r }: { request: PeerStateRequest }) {
  const [open, setOpen] = useState(false)
  // In the popup the shared dialog refuses every press of its first second; outside a dialog this is false.
  const held = useContext(PressHoldContext)
  if (r.title_text == null) return <RequestLines request={r} />
  const { changes = [], compare_id: compareId, consequence, notes = [], details = [] } = r
  return (
    <div data-testid="peers-request-body" className="flex flex-col gap-2.5">
      {(changes.length > 0 || compareId != null) && (
        <div className="ui-dialog-block" data-testid="peers-request-changes">
          {changes.map((change, i) => (
            <ChangeLine key={i} change={change} />
          ))}
          {compareId != null && (
            <div data-testid="peers-request-compare-id">
              <Outside mono>{groupId(compareId.split(' ').join(''))}</Outside>
            </div>
          )}
        </div>
      )}
      {consequence != null && consequence !== '' && (
        <p style={muted}>
          <Outside>{consequence}</Outside>
        </p>
      )}
      {notes.map((note, i) => (
        <p key={i} style={muted}>
          <Outside>{note}</Outside>
        </p>
      ))}
      {details.length > 0 && (
        <div>
          {/* No negative margin below: it is the last line of the popup's own scroller, which would count it as 2 px to scroll. */}
          <DisclosureButton open={open} held={held} onClick={() => setOpen(o => !o)} className="mb-0">
            {t('pcLink.details')}
          </DisclosureButton>
          {open && (
            <div className="ui-dialog-block mt-1" data-testid="peers-request-details">
              {details.map(({ label, value }, i) => (
                <div key={i}>
                  <span style={muted}>
                    <Outside>{label}</Outside>{' '}
                  </span>
                  <Outside mono>{value}</Outside>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  )
}

/** The question of a daemon built before the fields: its finished lines, and who asks. */
function RequestLines({ request: r }: { request: PeerStateRequest }) {
  return (
    <>
      {/* The one-line summary is the daemon's English; the translated heading and lines say it all — it shows only for a daemon without them. */}
      {r.heading === '' && (
        <div style={muted}>
          <Outside>{r.summary}</Outside>
        </div>
      )}
      <div data-testid="peers-request-lines">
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
    </>
  )
}

/**
 * A request's answers, the plain no before the yes — ordinary buttons all, so nothing invites an unread press (ADR-0549 decision 3). In a
 * dialog (`asDialog`) the plain no is the default answer (module head). "Not this run" of the accept-the-list question is on its card only
 * (decision 5); a question already put off offers no "Later" there.
 */
export function RequestButtons({
  request,
  wait,
  off,
  answer,
  asDialog,
}: {
  request: PeerStateRequest
  /** The lock group of this request's answers — they are off while it waits. */
  wait: DaemonWait
  /** Every answer off: the row has gone. */
  off?: boolean
  answer: (given: Given) => void
  asDialog?: boolean
}) {
  const send = (tag: AnswerTag, command: Given['command'], extra?: Record<string, unknown>) => ({
    wait,
    tag,
    disabled: off,
    onClick: () => answer(given(request, command, tag, extra)),
  })
  const no = asDialog ? { 'data-default-answer': '' } : {}
  if (request.kind === 'adopt') {
    // The third answer is an approve with `start_fresh`, never a deny with `stop_asking`.
    const fresh = given(request, 'peers.approve', 'third', { startFresh: true })
    const starting = wait.showing && wait.tag === 'third'
    return (
      <>
        <ConfirmButton
          // Armed for one question only.
          key={askingOf(request)}
          testId="peers-start-fresh"
          disabled={off || wait.waiting}
          busy={starting}
          warning={t('peers.startFreshConfirm')}
          onConfirm={() => answer(fresh)}
        >
          {starting ? t('pcLink.startingFresh') : t('peers.startFresh')}
        </ConfirmButton>
        <SendButton {...send('no', 'peers.deny')} {...no} testId="peers-not-this-run" label={t('peers.notThisRun')} busyLabel={t('pcLink.saving')} />
        {/* The daemon would refuse it now; the question's notes say why. */}
        {request.takes_yes !== false && (
          <SendButton {...send('yes', 'peers.approve')} testId="peers-adopt" label={t('peers.adopt')} busyLabel={t('pcLink.adopting')} />
        )}
      </>
    )
  }
  if (request.kind === 'acceptList') {
    return (
      <>
        {!asDialog && (
          <SendButton
            {...send('third', 'peers.deny', { stopAsking: true })}
            testId="peers-not-this-run"
            label={t('peers.notThisRun')}
            busyLabel={t('pcLink.saving')}
          />
        )}
        {(asDialog || request.put_off == null) && (
          <SendButton {...send('no', 'peers.deny')} {...no} testId="peers-later" label={t('peers.notNow')} busyLabel={t('pcLink.saving')} />
        )}
        <SendButton {...send('yes', 'peers.approve')} testId="peers-accept" label={t('peers.acceptList')} busyLabel={t('pcLink.accepting')} />
      </>
    )
  }
  return (
    <>
      <SendButton {...send('no', 'peers.deny')} {...no} testId="peers-deny" label={t('peers.deny')} busyLabel={t('pcLink.denying')} />
      <SendButton {...send('yes', 'peers.approve')} testId="peers-approve" label={t('peers.approve')} busyLabel={t('pcLink.allowing')} />
    </>
  )
}
