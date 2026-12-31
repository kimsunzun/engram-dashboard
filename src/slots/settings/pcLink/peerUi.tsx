// The PC link's answer and safety pieces, shared by the PC connection tab (`PcConnectionTab.tsx`), its dialogs and the approval popup
//   (`ApprovalPopup.tsx`): a request's title, body and answer buttons, notices and refusals, and the words for the daemon's states.
// ★Actions run only on the human path★: an answer goes through a `humanOnly` command of `commands/peerCommands.ts` run by the caller
//   through `runAsHuman` (never `run`, never the bus).
// ★A button works on the first press★ (ADR-0547): nothing on a page or in a dialog holds one because the window, the scroll or the rows moved. What
//   keeps a stray press from saying yes:
//   - the approval popup's first second is the shared modal's (`components/ui/inputGate.ts`), every button and Esc included. The plain no is
//     marked as the default answer (`data-default-answer`, where the dialog's first Tab lands);
//   - "Start with a new ID" needs a second activation of its own ([`ConfirmButton`]), not taken within [`HOLD_MS`] of the first: neither a double click
//     nor a held key passes.
// ADR-0549: ★the question is drawn from the daemon's fields★ ([`RequestBody`]) — title, what changes, the ID to compare, what follows, notes; the
//   IDs and the request number behind Details. An older daemon sends none (`title_text` absent): its finished lines are shown instead. An
//   answer names the asking it read (`presentation`), so one that changed meanwhile is refused and read again.
// ★Text from outside is data★: PC names, agent names, IDs, the daemon's lines and errors are React text nodes only (no HTML), each in a
//   `<bdi>` so a right-to-left or control character cannot reorder the sentence around it.
// ★Notices are kept as data and translated at render★ (ADR-0373) — a language switch re-words them.
// ADR-0519: ★every peer command is called through [`peerCall`]★, which tags its rejection with the operation ([`PeerOp`]). ADR-0586 decision 4: a
//   refusal whose reason the daemon types has the page's own sentence ([`ownWords`]); any other reads as that operation's head, an action chosen
//   by code and reason, and the daemon's detail as the cause ([`refusalLine`]), unless the page's words say all of it (ADR-0600 decision 4). One about a value stands at its field ([`refusedAt`]).
// ADR-0394

import { useContext, useEffect, useState, type CSSProperties, type KeyboardEvent, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateChange } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateChange'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { Button, type ButtonProps } from '../../../components/ui/Button'
import { tagged, type DaemonWait, type Refusal, type RunResult } from '../../../components/ui/daemonWait'
import { DisclosureButton } from '../../../components/ui/DisclosureButton'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { PressHoldContext } from '../../../components/ui/pressHold'
import { SendButton } from '../../../components/ui/SendButton'
import { useCopyResult } from '../../../components/ui/useCopyResult'
import { getLanguage, t } from '../../../i18n'
import { applyParticles } from '../../../i18n/koParticle'
import type { PlainKey, StringKey } from '../../../i18n'
import { lookup, onlineKey } from '../../../lib/peerWords'
import { usePeerStore } from '../../../store/peerStore'
import type { SettingProblem } from '../settingSender'
import { cardFieldLabel, isCardKey, settingLabel, type CardKey } from './cardFields'
import { PageBlockContext, UNREACHED, useForgetBlocked, type PageBlock } from './pageBlock'
import { pcNameError } from './pcName'

/** A setting that can keep the switch from going on: one under Connection methods, or this PC's Name (ADR-0548 decision 3). */
export type HoldingField = CardKey | 'lan_name'

/** How long after its first press a two-step button takes no second one, and an ignored row keeps its place at least — as long as the shared modal's hold. */
export const HOLD_MS = MODAL_GUARD_MS
/** How long an armed two-step button waits for its second click. */
export const CONFIRM_MS = 4000

/** Blocks in which no new key can be made: the daemon refuses it, or is not reached. */
export const NO_REGENERATE = new Set(['key_transient', 'adopt_or_fresh', 'unavailable', 'not_started', UNREACHED])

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

/** `retrying` = whether the daemon tries again by itself, where that is known: only then does the list's refusal say more than that. */
export function StateWord({ word, retrying }: { word: string; retrying?: boolean }) {
  const key =
    word === 'list_refused' && retrying !== undefined ? (retrying ? 'peers.stateListRetrying' : 'peers.stateListNewer') : lookup(STATE_KEY, word)
  return key ? <>{t(key)}</> : <Sentence text={t('peers.stateOther', { word: '{word}' })} values={{ word }} />
}

// ── notices: data, translated at render ──────────────────────────────────────

export type Notice =
  /** The command worked and there is nothing to say: what it changed shows (ADR-0600 decision 5). */
  | { kind: 'done' }
  /** The settings that had changed since the request, by the daemon's names of them. */
  | { kind: 'moved'; fields: readonly string[] }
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
  | 'pcLink.refusedSetAddressAfterRename'
  | 'phones.gone'

/** A refusal for the block of the page ([`PageBlock`]). */
export function isBlocked(notice: Notice | undefined): boolean {
  return notice?.kind === 'failed' && reasonOf(notice.refusal) === 'blocked'
}

/** Drops a `notice` that the line of the page's block says already, for good ([`useForgetBlocked`]). */
export function useForgetNotice(notice: Notice | undefined, forget: () => void): void {
  useForgetBlocked(useContext(PageBlockContext), isBlocked(notice), forget)
}

export function NoticeLine({ notice }: { notice: Notice | undefined }) {
  if (!notice || notice.kind === 'done') return null
  let body: ReactNode
  switch (notice.kind) {
    case 'moved':
      // A switch and its value have one name.
      body = <Sentence text={t('peers.networkMoved', { fields: '{fields}' })} values={{ fields: [...new Set(notice.fields.map(settingLabel))].join(', ') }} />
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
  const failed = notice.kind === 'failed' || (notice.kind === 'line' && (notice.key.includes('.noAnswer') || notice.key.includes('.refused')))
  return (
    <div role="status" style={{ color: failed ? 'var(--status-danger)' : 'var(--text-muted)' }}>
      {body}
    </div>
  )
}

/** The line under what a dialog holds: what its last send came to — while the page is blocked, the block, which keeps its main button off. */
export function DialogLine({ notice }: { notice: Notice | undefined }) {
  const block = useContext(PageBlockContext)
  if (block === null) return <NoticeLine notice={notice} />
  return (
    <div role="alert" data-testid="dialog-blocked" style={{ color: 'var(--status-danger)' }}>
      {block.word === UNREACHED ? t('connection.head') : <StateWord word={block.word} retrying={block.retrying} />}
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

/** The operations of a phone's entry, whose name goes by the phones' rule. */
const PHONE_OPS: ReadonlySet<string> = new Set<PeerOp>(['phoneAdd', 'phoneRename'])
/** The switches that let others link: a value they are refused for stands elsewhere on the page. */
const SWITCH_OPS: ReadonlySet<string> = new Set<PeerOp>(['networkSwitch', 'phoneAccess'])

/** What a value of `field` has to be; `null` = a field this page does not know. */
function valueWords(field: unknown, tag: string | undefined): string | null {
  switch (field) {
    case 'relay':
    case 'address_lookup':
      return t('pcLink.badServer')
    case 'port':
      return t('pcLink.badPort')
    case 'address':
      return t('pcLink.badAddress')
    case 'lan_name':
    case 'name':
      return t(tag !== undefined && PHONE_OPS.has(tag) ? 'phones.nameCharacters' : 'pcLink.nameCharacters')
    default:
      return null
  }
}

/** What is wrong with the value alone, for the field it stands in; `null` = the refusal is about no value. */
function valueRefusal(refusal: Refusal): { field: string; words: string } | null {
  const { field, kind } = refusal.args ?? {}
  const phone = kind === 'phone'
  switch (reasonOf(refusal)) {
    case 'bad_value': {
      const words = valueWords(field, refusal.tag)
      return words === null ? null : { field: String(field), words }
    }
    case 'name_taken':
      return { field: 'name', words: t(phone ? 'phones.nameTaken' : 'pcLink.nameTaken') }
    case 'already_listed':
      return { field: 'id', words: t(phone ? 'phones.alreadyAdded' : 'pcLink.alreadyAdded') }
    case 'own_id':
      return { field: 'id', words: t('pcLink.ownId') }
    default:
      return null
  }
}

/** The field of a dialog that `notice` refuses, and what to say there instead of its help line. */
export function refusedAt(notice: Notice | undefined): { field: string; words: string } | null {
  return notice?.kind === 'failed' ? valueRefusal(notice.refusal) : null
}

/** What the daemon refused about the text in `field` of a settings control, to stand in place of its help line; `null` = nothing about it. */
export function refusedValue(problem: SettingProblem | null, field: string): string | null {
  const refused = problem?.refusal === undefined || !problem.fields.includes(field) ? null : valueRefusal(problem.refusal)
  return refused?.field === field ? refused.words : null
}

/** The value of a connection method that a link switch is refused for — one stored as well as one typed; `null` = it is refused for something else. */
export function refusedMethodValue(refusal: Refusal | undefined): CardKey | null {
  const field = refusal !== undefined && reasonOf(refusal) === 'bad_value' ? refusal.args?.field : undefined
  return typeof field === 'string' && isCardKey(field) ? field : null
}

/** As [`refusedValue`], for a PC name: the daemon does not say which part of the rule it breaks, the page's own check may. */
export function refusedName(problem: SettingProblem | null, field: string, text: string): string | null {
  const words = refusedValue(problem, field)
  return words === null ? null : t(pcNameError(text) ?? 'pcLink.nameCharacters')
}

/** The page's own sentence for a refusal whose reason the daemon typed; `null` = it has none. */
// ADR-0586 decision 4: no English detail, but for a save that failed: its cause lies outside Engram.
function ownWords(refusal: Refusal): ReactNode {
  const { tag, args } = refusal
  const reason = reasonOf(refusal)
  switch (reason) {
    case 'blocked':
      return typeof args?.state === 'string' ? (
        <>
          {t(headOf(refusal))} <StateWord word={args.state} />
        </>
      ) : null
    case 'link_busy':
      return t('pcLink.linkBusy')
    case 'list_not_writable':
      return (
        <>
          {t('pcLink.listNotWritable')}
          <Detail refusal={refusal} />
        </>
      )
  }
  const value = valueRefusal(refusal)
  if (value === null) return null
  if (reason !== 'bad_value') return value.words
  if (tag !== undefined && SWITCH_OPS.has(tag) && (value.field === 'lan_name' || isCardKey(value.field))) return <HeldBackText field={value.field} refused />
  return `${t(headOf(refusal))} ${value.words}`
}

/** The daemon's detail as the cause — outside text, English in every language. */
function Detail({ refusal: { detail } }: { refusal: Refusal }) {
  return detail === '' ? null : (
    <>
      {' '}
      <Outside>{detail}</Outside>
    </>
  )
}

function headOf({ tag }: Refusal): PlainKey {
  return (tag === undefined ? undefined : lookup(OP_HEAD, tag)) ?? 'pcLink.refusedOther'
}

/** The answer named an asking that is not the one listed now — nothing was done. */
export function questionChanged(notice: Notice): boolean {
  return notice.kind === 'failed' && reasonOf(notice.refusal) === 'question_changed'
}

/** An approved request used up whose apply failed — the answer was recorded, so no line that says otherwise replaces it. */
function appliedFailed(refusal: Refusal): boolean {
  return reasonOf(refusal) === 'applied_failed'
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
  const head = headOf(refusal)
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

/**
 * The lines that say all the daemon's detail does that a person can act on: no English after them. Not the one of an approval used up: there the detail has
 * the cause of the failure.
 */
// ADR-0600 decision 4
const SAYS_ALL: ReadonlySet<PlainKey> = new Set<PlainKey>([
  'pcLink.questionChanged',
  ...Object.values(REASK_HEAD),
  'pcLink.refusalLinkOff',
  'pcLink.refusalLinkDown',
  'pcLink.refusalNotListed',
])

/** A refusal's line: the page's own sentence, else its head, its action, then the daemon's detail unless one of them [`SAYS_ALL`]. */
function RefusalText({ refusal }: { refusal: Refusal }) {
  const field = notSavedField(refusal)
  if (field !== null) return <HeldBackText field={field} refused={refusal.args?.refused === true} />
  const own = ownWords(refusal)
  if (own !== null) return <>{own}</>
  const { head, action } = refusalLine(refusal)
  return (
    <>
      {t(head)}
      {action !== undefined && ` ${t(action)}`}
      {!SAYS_ALL.has(action ?? head) && <Detail refusal={refusal} />}
    </>
  )
}

/** Why a settings control's last send did not land (`../settingSender.ts`): the refusal, else the control's no-answer line. */
export function ProblemText({ problem, noAnswer }: { problem: SettingProblem; noAnswer: LineKey }) {
  return problem.refusal === undefined ? <>{t(noAnswer)}</> : <RefusalText refusal={problem.refusal} />
}

/** What keeps the endpoint from running although a switch is on; `unknown` = the page has no words for the cause, the daemon's text says it. */
export type EndpointCause = 'relay' | 'address_lookup' | 'port' | 'unknown'

export function endpointCause({ endpoint, endpoint_error: error, endpoint_reason: why }: PeerState): EndpointCause | null {
  if (endpoint !== 'error' || error === null) return null
  if (why?.reason === 'bad_server' && (why.field === 'relay' || why.field === 'address_lookup')) return why.field
  return why?.reason === 'port_in_use' && typeof why.port === 'number' ? 'port' : 'unknown'
}

/** The page's sentence for `cause`; `port` = the one in use. */
export function endpointWords(cause: EndpointCause, port: number): string {
  switch (cause) {
    case 'relay':
    case 'address_lookup':
      return t('pcLink.endpointBadServer', { field: cardFieldLabel(cause) })
    case 'port':
      return t('pcLink.endpointPortInUse', { port: String(port) })
    case 'unknown':
      return t('pcLink.endpointFailed')
  }
}

/** Why no PC links now; `null` = they do. `waits` = nothing is wrong, the endpoint is not up yet. */
export type NotLinking = 'off' | 'noMethod' | 'error' | 'waits'

export function notLinking(state: PeerState): NotLinking | null {
  const { network } = state
  if (pcsMayLink(state)) return null
  if (network?.enabled === false) return 'off'
  if (network !== null && !network.lan && !network.relay_on && !network.direct && !network.lookup_on) return 'noMethod'
  return endpointCause(state) !== null ? 'error' : 'waits'
}

/** The daemon's warning about `pc`, whole; `null` = none that counts now: the daemon keeps it while it runs, and it says nothing about a PC that cannot link. */
export function warningAbout(pc: PeerState['pcs'][number], state: PeerState): string | null {
  return notLinking(state) === null ? pc.warning : null
}

/** [`notLinking`] in words, for a dialog. */
export function NotLinkingText({ state }: { state: PeerState }) {
  const cause = endpointCause(state)
  switch (notLinking(state)) {
    case null:
      return null
    case 'off':
      return <>{t('pcLink.othersOff')}</>
    case 'noMethod':
      return <>{t('pcLink.othersNoMethod')}</>
    case 'waits':
      return <>{t('pcLink.linkStarting')}</>
    case 'error':
      return (
        <>
          {cause !== null && endpointWords(cause, state.endpoint_reason?.port ?? 0)}
          {cause === 'unknown' && (
            <>
              {' '}
              <Outside>{state.endpoint_error ?? ''}</Outside>
            </>
          )}
        </>
      )
  }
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
      if (Array.isArray(a.moved) && a.moved.length > 0) return { kind: 'moved', fields: a.moved.map(String) }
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
        // Over the buttons around it, so that they stay one row.
        <div role="alert" style={{ flexBasis: '100%', order: -1 }}>
          {warning}
        </div>
      )}
    </>
  )
}

/** What the copy came to stands in the label's place for a moment. `text` `null` = there is nothing to copy yet: the button is off. */
export function CopyButton({ text, testId }: { text: string | null; testId?: string }) {
  const { result, copy } = useCopyResult('pcLink')
  return (
    <Button testId={testId} disabled={text === null} onClick={() => text !== null && copy(text)}>
      {result === 'copied' ? t('peers.copied') : result === 'failed' ? <span role="alert">{t('peers.copyFailed')}</span> : t('peers.copy')}
    </Button>
  )
}

export function CopyFailed() {
  return (
    <div role="alert" style={{ color: 'var(--status-danger)' }}>
      {t('pcLink.copyFailed')}
    </div>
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
 * `runAsHuman` on the lock group of `on` and keeps what it came to, when that says something, as the notice of `scope` (`null` = the caller shows it). It never
 * throws — a failure is a `failed` outcome; `null` when the group already waits (nothing sent, no notice touched). `block` = what the page's own line says
 * now: a refusal for it is no notice.
 */
export function useHumanAct<S extends string>(block: PageBlock | null = null) {
  const [notices, setNotices] = useState<Partial<Record<S, Notice>>>({})
  /** Sets the notice of `scope`, or derives it from the one shown now. */
  const setNotice = (scope: S, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) =>
    setNotices(n => ({ ...n, [scope]: typeof notice === 'function' ? notice(n[scope]) : notice }))
  useForgetBlocked(block, Object.values<Notice | undefined>(notices).some(isBlocked), () =>
    setNotices(n => Object.fromEntries(Object.entries<Notice | undefined>(n).filter(([, notice]) => !isBlocked(notice))) as Partial<Record<S, Notice>>),
  )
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
    if (scope && done.notice.kind !== 'done') setNotice(scope, done.notice)
    return done
  }
  return { notices, setNotice, act }
}

/** What a request asks now: another one after the same request was put off or asked again. */
export function askingOf(r: PeerStateRequest): string {
  return `${r.request}#${r.presentation ?? `${r.title_text ?? r.heading}\n${r.lines.join('\n')}`}`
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

/** Who wants to do what — the dialog's title. */
export function RequestTitle({ request: r }: { request: PeerStateRequest }) {
  const title = r.title_text ?? r.heading
  return title !== '' ? <Outside>{title}</Outside> : <KindWord word={r.kind} />
}

/** A PC ID as the daemon writes it in a question, in groups of four. */
const GROUPED_ID = /^[0-9a-f]{4}( [0-9a-f]{4}){15}$/

/** The daemon's label of a PC's ID in every language (`LABELS_EN`, `LABELS_KO` in its `approvals/text.rs`): the PC's address is the line after it. */
const PC_ID_LABEL = 'PC ID'

/**
 * Whether line `i` begins another thing than the lines above it, in a question that lists PCs or phones: a name, which its ID follows, or what comes after
 * such an entry.
 */
function startsApart(changes: readonly PeerStateChange[], i: number): boolean {
  const isId = (at: number) => at >= 0 && at < changes.length && GROUPED_ID.test(changes[at].to)
  if (i === 0) return false
  if (isId(i + 1)) return true
  return isId(i - 1) ? changes[i - 1].label !== PC_ID_LABEL : isId(i - 2) && changes[i - 2].label === PC_ID_LABEL
}

function ChangeLine({ change: { label, from, to }, apart }: { change: PeerStateChange; apart: boolean }) {
  return (
    <div className={apart ? 'mt-2.5' : undefined}>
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
  // The dialog that came up by itself refuses every press of its first second.
  const held = useContext(PressHoldContext)
  if (r.title_text == null) return <RequestLines request={r} />
  const { changes = [], compare_id: compareId, consequence, notes = [], details = [] } = r
  return (
    <div data-testid="peers-request-body" className="flex flex-col gap-2.5">
      {(changes.length > 0 || compareId != null) && (
        <div className="ui-dialog-block" data-testid="peers-request-changes">
          {changes.map((change, i) => (
            <ChangeLine key={i} change={change} apart={startsApart(changes, i)} />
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

/** The way out of a question the person opened: it closes the dialog and answers nothing. */
export interface WayBack {
  ref: RefObject<HTMLButtonElement | null>
  onClose: () => void
}

/**
 * A request's answers, the plain no before the yes — ordinary buttons all, so nothing invites an unread press (ADR-0549 decision 3).
 * ★Two ways to be asked★ (ADR-0586 decision 2): one that came up by itself is closed by an answer only, and its plain no is the default answer (module
 * head). One the person opened has `back` for that, and offers what puts the question off only as far as it is not put off yet.
 */
export function RequestButtons({
  request,
  wait,
  answer,
  back,
}: {
  request: PeerStateRequest
  /** The lock group of this request's answers — they are off while it waits. */
  wait: DaemonWait
  answer: (given: Given) => void
  back?: WayBack
}) {
  const send = (tag: AnswerTag, command: Given['command'], extra?: Record<string, unknown>) => ({
    wait,
    tag,
    onClick: () => answer(given(request, command, tag, extra)),
  })
  const no = { 'data-default-answer': '' }
  const leave = back && (
    <Button ref={back.ref} testId="peers-question-close" onClick={back.onClose}>
      {wait.waiting ? t('pcLink.close') : t('peers.cancel')}
    </Button>
  )
  if (request.kind === 'adopt') {
    // The third answer is an approve with `start_fresh`, never a deny with `stop_asking`.
    const fresh = given(request, 'peers.approve', 'third', { startFresh: true })
    const starting = wait.showing && wait.tag === 'third'
    const start = (
      <ConfirmButton
        // Armed for one question only.
        key={askingOf(request)}
        testId="peers-start-fresh"
        disabled={wait.waiting}
        busy={starting}
        warning={t('peers.startFreshConfirm')}
        onConfirm={() => answer(fresh)}
      >
        {starting ? t('pcLink.startingFresh') : t('peers.startFresh')}
      </ConfirmButton>
    )
    const cancel = leave ?? <SendButton {...send('no', 'peers.deny')} {...no} testId="peers-not-this-run" label={t('peers.cancel')} busyLabel={t('pcLink.saving')} />
    // The daemon would refuse the yes; the question's notes say why.
    if (request.takes_yes === false) {
      return (
        <>
          {cancel}
          {start}
        </>
      )
    }
    return (
      <>
        {start}
        {cancel}
        <SendButton {...send('yes', 'peers.approve')} testId="peers-adopt" label={t('peers.adopt')} busyLabel={t('pcLink.adopting')} />
      </>
    )
  }
  if (request.kind === 'acceptList') {
    return (
      <>
        {back && request.put_off !== 'run' && (
          <SendButton
            {...send('third', 'peers.deny', { stopAsking: true })}
            testId="peers-not-this-run"
            label={t('peers.notThisRun')}
            busyLabel={t('pcLink.saving')}
          />
        )}
        {request.put_off == null && (
          <SendButton {...send('no', 'peers.deny')} {...(back ? {} : no)} testId="peers-later" label={t('peers.notNow')} busyLabel={t('pcLink.saving')} />
        )}
        {leave}
        <SendButton {...send('yes', 'peers.approve')} testId="peers-accept" label={t('peers.acceptList')} busyLabel={t('pcLink.accepting')} />
      </>
    )
  }
  return (
    <>
      <SendButton {...send('no', 'peers.deny')} {...no} testId="peers-deny" label={t('peers.deny')} busyLabel={t('pcLink.denying')} />
      {leave}
      <SendButton {...send('yes', 'peers.approve')} testId="peers-approve" label={t('peers.approve')} busyLabel={t('pcLink.allowing')} />
    </>
  )
}
