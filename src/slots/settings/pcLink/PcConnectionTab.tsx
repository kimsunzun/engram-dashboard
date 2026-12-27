// ADR-0463 · ADR-0506 · ADR-0548: the PC connection tab of the settings slot, on the shared settings parts (ui-rules R26) — in the order of R31:
//   the switch "Connect with other PCs", PCs and phones asking to connect and Requests to confirm (each only while something waits, or it holds a
//   line or the focus), This PC (state word, system questions, Name, ID, the new-ID-key action), Other PCs, PCs nearby, Phones and Connection
//   methods.
// ★It only shows the daemon's peer state and calls `peer.*` and `phone.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
//   `runAsHuman` — every behaviour is the daemon's (that the switch turns Same network on, too); an agent does the same through the daemon's
//   own `peer.*`, where its trust changes become requests.
// ★The state is `usePeerStore`'s★: this tab reads `peer.list` on mount and every `peers.*` action reads it again; the pushed state
//   arrives only while the shell subscribes (`daemon_client::peer_watch`).
// ★Where the waiting requests show★: agent requests in Requests to confirm; the system questions (no asking agent — accept the trusted list,
//   adopt) in This PC (PRD R5b), a question put off among them. A line kept there goes when an answer is sent, or when a request not listed
//   before shows in that list while the request the line is about is gone. Both lists answer like the popup (`peers.approve` /
//   `peers.deny`); the `popup` row flag is not read here.
// ★Every button works on the first press★ (ADR-0547): no control of the page is held; what keeps a stray press from saying yes is in `peerUi.tsx`.
// ★No [Save]★ (ADR-0548): the switch, the Name and each connection method are one control each, sent by the rules of `../settingSender.ts`. A
//   method and its value go together when it is turned on; the master switch and the phones' go on only once the values of the methods that are on
//   landed, and the Name when turning on announces it. Same network turned on while one of them is on waits for the Name too.
// ★Waiting for the daemon★ (`docs/conventions/settings-ui-conventions.md` rule 6, `components/ui/daemonWait.tsx`): each control is one lock
//   group — a settings control still takes a newer value meanwhile, every other one (a request's answers, a knock row's [Add] and [Ignore],
//   the new-ID-key confirm, each dialog, an entry's Remove — `removal.tsx`) is off while its own send waits. ★Every group joins the wait
//   scope of the panel's host★ (`../SettingsPanelHost.tsx`), and so do the values typed here — what an in-page leave reads.
// ★The new-ID-key confirm, the remove confirm and the add / edit dialogs are modals in the window's top layer★ (ADR-0429 ·
//   ADR-0431 — `Modal.tsx`), one at a time (settings-ui rule 11); a confirm's default answer is Cancel (the shared `components/ui/ConfirmDialog.tsx`).
//   The tab opens the add and edit dialogs through `PcDialogHost` (`PcDialogs.tsx`).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { NOT_SENT, type SettingProblem, type SettingValue } from '../settingSender'
import { useSettingSend, type SettingSend } from '../useSettingSend'
import type { CardKey, Method } from './cardFields'
import { KnocksSection } from './knocks'
import { OtherPcsSection } from './otherPcs'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import { pcNameError } from './pcName'
import {
  CopyButton,
  fieldNotSaved,
  groupId,
  HeldBackText,
  HOLD_MS,
  NO_REGENERATE,
  NoticeLine,
  notSavedField,
  Outside,
  peerCall,
  ProblemText,
  RequestList,
  Sentence,
  StateWord,
  useHumanAct,
  useRevealNew,
  type ActOn,
  type Done,
  type Ghost,
  type HoldingField,
  type Notice,
  type PeerOp,
} from './peerUi'
import { PhonesSection } from './phones'
import { AnnouncedName, endOf, sectionOf } from './rowParts'
import { BusySwitch, SentField } from './settingControls'

/** Where a notice shows — next to what was acted on. */
type Scope = 'requests' | 'system' | 'my' | 'key' | 'knocks' | 'phoneKnocks'
type Act = (scope: Scope | null, op: PeerOp, id: string, args: Record<string, unknown> | undefined, on: ActOn) => Promise<Done | null>

/**
 * Calls `clear` when `requests` lists one the last render did not while the request the section's line is about (`about`) is no
 * longer listed — a line kept for a gone card does not stay under a new one, and a line for a card still answerable stays.
 */
function useClearOnNew(requests: PeerStateRequest[], about: () => string | undefined, clear: () => void): void {
  const listed = useRef<Set<string>>(new Set())
  const key = requests.map(r => r.request).join('|')
  // Before paint, so a line already set does not show under the new card (one that settles later still can — accepted).
  useLayoutEffect(() => {
    const fresh = requests.some(r => !listed.current.has(r.request))
    listed.current = new Set(requests.map(r => r.request))
    if (fresh && !listed.current.has(about() ?? '')) clear()
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
}

/** A question Engram raises about the peer state (accept the trusted list, adopt) — no asking agent. */
function isSystemQuestion(r: PeerStateRequest): boolean {
  return r.agent_id === null
}

/** The daemon's network settings as the page shows them — a default value (n0's servers, the build's port, the computer name) as an empty field. */
type Network = Record<CardKey | 'enabled' | 'lan_name', SettingValue>

const TYPED = ['relay', 'port', 'address_lookup', 'lan_name'] as const

function networkOf(n: PeerStateNetwork): Network {
  const field = (value: string) => (value === 'default' ? '' : value)
  return {
    enabled: n.enabled,
    lan: n.lan,
    relay_on: n.relay_on,
    relay: field(n.relay),
    direct: n.direct,
    port: n.port === null ? '' : String(n.port),
    lookup_on: n.lookup_on,
    address_lookup: field(n.address_lookup),
    lan_name: n.lan_name ?? '',
  }
}

/** The switch "Allow phones to connect", as the page shows it. */
type PhoneAccess = { phone_access: boolean }

// A daemon built before phones says nothing, which reads as off.
const accessOf = (state: PeerState): PhoneAccess => ({ phone_access: state.phone_access === true })

/** A value as the daemon words it — an empty field = `default`. */
function word(_field: string, value: SettingValue): SettingValue {
  return typeof value !== 'string' ? value : value.trim() === '' ? 'default' : value.trim()
}

async function rereadNetwork(): Promise<Network | null> {
  await usePeerStore.getState().read()
  // Not only this read's own answer: a push that overtook it is newer.
  const { state, readFailed } = usePeerStore.getState()
  return readFailed || state === null || state.network === null ? null : networkOf(state.network)
}

/** A connection method: its switch, and the value that goes with it. */
interface MethodSpec {
  on: Method
  value?: Extract<CardKey, 'relay' | 'port' | 'address_lookup'>
}
const METHODS = {
  lan: { on: 'lan' },
  relay: { on: 'relay_on', value: 'relay' },
  direct: { on: 'direct', value: 'port' },
  lookup: { on: 'lookup_on', value: 'address_lookup' },
} as const satisfies Record<string, MethodSpec>
type MethodId = keyof typeof METHODS

const METHOD_IDS = Object.keys(METHODS) as MethodId[]
type Methods = Record<MethodId, SettingSend<Network>>
/** What the switch waits for: the methods, and the Name while turning on announces it ([`announces`]). */
interface Waited {
  methods: Methods
  name: SettingSend<Network>
}

const noneOn = (methods: Methods) => METHOD_IDS.every(id => methods[id].shown(METHODS[id].on) !== true)

/** Turning the link on announces the Name: Same network is on, or no method is — then the daemon turns it on (ADR-0548 decision 5). */
const announces = (methods: Methods) => methods.lan.shown('lan') === true || noneOn(methods)

/**
 * The field that keeps the switch from going on (ADR-0548 decision 3): a method whose last on or off did not land, so what the screen shows
 * for it is not what the person asked for — unless that failure is in `accepted`; the value of a method that is on, not the daemon's yet; or
 * the Name, not the daemon's yet, when turning on announces it. `null` = none.
 */
function heldBackBy(waited: Waited, accepted: Accepted): { field: HoldingField; refused: boolean } | null {
  const field = METHOD_IDS.map(id => heldBackField(waited.methods, id, accepted)).find(held => held !== null) ?? heldBackName(waited)
  return field === null ? null : { field, refused: isRefused(waited, field) }
}

/** The Name is a value: no second press accepts it (ADR-0548 decision 3). */
function heldBackName({ methods, name }: Waited): 'lan_name' | null {
  return announces(methods) && !name.landed('lan_name') ? 'lan_name' : null
}

/** The failures of an on or off the person has read about and pressed the switch again over; a later failure is another one. */
type Accepted = Pick<WeakSet<SettingProblem>, 'has' | 'add'>

function heldBackField(methods: Methods, id: MethodId, accepted: Accepted): CardKey | null {
  const { on, value }: MethodSpec = METHODS[id]
  const control = methods[id]
  if (value !== undefined && control.shown(on) === true && !control.landed(value)) return value
  if (control.problem?.fields.includes(on) && !accepted.has(control.problem)) return value !== undefined && control.problem.fields.includes(value) ? value : on
  return null
}

/**
 * The value of `field` was refused for what it is — by the daemon, or the Name by the page itself — so it has to be corrected. A switch
 * refused, a refusal for another reason (a failed save) and anything not answered have nothing to correct.
 */
function isRefused({ methods, name }: Waited, field: HoldingField): boolean {
  if (field === 'lan_name' && nameError(name) !== null) return true
  const method = METHOD_IDS.find(id => (METHODS[id] as MethodSpec).value === field)
  const control = field === 'lan_name' ? name : method === undefined ? undefined : methods[method]
  const problem = control?.problem
  return problem?.refusal?.code === 'INVALID_ARGUMENT' && problem.fields.includes(field)
}

/** What the page finds wrong with the Name on screen. */
function nameError(name: SettingSend<Network>): ReturnType<typeof pcNameError> {
  return pcNameError(String(name.shown('lan_name') ?? '').trim())
}

/**
 * What turns the link on: everything the screen shows of the methods, so that nothing another window or an agent changed meanwhile starts
 * unseen — each method's switch, and the value of each that is on. With no method on, relay, direct and lookup are named as off and `lan`
 * is left out: then the daemon turns Same network on (ADR-0548 decision 5). The Name goes with it when that announces it ([`announces`]).
 */
function turningOn({ methods, name }: Waited): Partial<Network> {
  const patch: Partial<Network> = { enabled: true }
  const none = noneOn(methods)
  for (const id of METHOD_IDS) {
    const { on, value }: MethodSpec = METHODS[id]
    const isOn = methods[id].shown(on) === true
    if (none && on === 'lan') continue
    patch[on] = isOn
    if (isOn && value !== undefined) patch[value] = word(value, methods[id].shown(value) ?? '')
  }
  if (announces(methods)) patch.lan_name = word('lan_name', name.shown('lan_name') ?? '')
  return patch
}

/** The page's settings controls, each sending on its own (ADR-0548). */
function useNetworkControls(state: PeerState | null) {
  const network = state?.network ?? null
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  /**
   * The send that turns the link on, while it is out — whether it landed: a method or the Name changed meanwhile goes after it, or that send
   * could undo the change.
   */
  const turnsOn = useRef<Promise<boolean> | null>(null)
  /** That switch was pressed on and still waits: it lets nothing link yet. */
  const switchWaits = useRef({ pcs: false, phones: false })
  // Off for this run, but the daemon could not save it.
  const [accessNotSaved, setAccessNotSaved] = useState(false)
  const [accepted] = useState<Accepted>(() => new WeakSet())
  const base = {
    saved: useMemo(() => (network === null ? null : networkOf(network)), [network]),
    source: state,
    typed: TYPED,
    word,
    reread: rereadNetwork,
  }
  const call = async (op: PeerOp, patch: Partial<Network>): Promise<void> => {
    await peerCall(op, () => runAsHuman('peers.setNetwork', patch))
  }
  const callAfterTurnOn = async (op: PeerOp, patch: Partial<Network>, superseded: () => boolean) => {
    if (turnsOn.current !== null) {
      await turnsOn.current
      if (superseded()) return NOT_SENT
    }
    return call(op, patch)
  }
  const linkOn = () =>
    (master.shown('enabled') === true && !switchWaits.current.pcs) || (phones.shown('phone_access') === true && !switchWaits.current.phones)
  /** On while something links announces the Name at once, so it waits for it as a link switch does — which, while it waits, sees to it itself. */
  const sendLan = async (patch: Partial<Network>, superseded: () => boolean) => {
    if (patch.lan === true && (turnsOn.current === null || (await turnsOn.current)) && !superseded() && linkOn()) {
      name.commit(true)
      while (name.sending()) await name.idle()
      if (superseded()) return NOT_SENT
      if (!mounted.current) {
        console.warn('[pcLink] Same network was not turned on: its page went while it waited')
        return NOT_SENT
      }
      if (linkOn() && !name.landed('lan_name')) {
        throw Object.assign(fieldNotSaved('lan_name', isRefused({ methods, name }, 'lan_name')), { tag: 'methods' })
      }
    }
    if (superseded()) return NOT_SENT
    return callAfterTurnOn('methods', patch, superseded)
  }
  const method = {
    ...base,
    send: (patch: Partial<Network>, superseded: () => boolean) => callAfterTurnOn('methods', patch, superseded),
    noAnswerLabel: 'pcLink.noAnswerMethods',
  } as const
  // Before the methods: a leave sends the typed values in the order of these hooks, the Name first.
  const name = useSettingSend<Network>({
    ...base,
    refuses: (field, value) => field === 'lan_name' && typeof value === 'string' && pcNameError(value.trim()) !== null,
    send: (patch, superseded) => callAfterTurnOn('lanName', patch, superseded),
    noAnswerLabel: 'pcLink.noAnswerName',
  })
  const methods: Methods = {
    lan: useSettingSend<Network>({ ...method, send: sendLan }),
    relay: useSettingSend<Network>(method),
    direct: useSettingSend<Network>(method),
    lookup: useSettingSend<Network>(method),
  }
  // ADR-0548 decision 3: a switch goes on only with what the screen shows — the methods, and the Name when this announces it — once all of it
  //   landed. `send` is called with nothing waiting in between, so nothing can change before it.
  const turnOn = async (which: 'pcs' | 'phones', op: PeerOp, superseded: () => boolean, send: () => Promise<void>) => {
    switchWaits.current[which] = true
    // The values open at the press. One typed after it goes when it is left, as always.
    for (const id of METHOD_IDS) if (methods[id].shown(METHODS[id].on) === true) methods[id].commit(true)
    if (announces(methods)) name.commit(true)
    // Asked again each time: a method that landed or went back meanwhile can change whether the Name is announced.
    const sending = () => [...Object.values(methods), ...(announces(methods) ? [name] : [])].filter(control => control.sending())
    for (let open = sending(); open.length > 0; open = sending()) await Promise.all(open.map(control => control.idle()))
    switchWaits.current[which] = false
    if (superseded()) return NOT_SENT
    if (!mounted.current || methods.lan.shown('lan') === undefined) {
      console.warn('[pcLink] the switch was not turned on: its page went, or its settings became unknown, while it waited')
      return NOT_SENT
    }
    const held = heldBackBy({ methods, name }, accepted)
    if (held !== null) throw Object.assign(fieldNotSaved(held.field, held.refused), { tag: op })
    const out = send()
    const done = out.then(
      () => true,
      () => false,
    )
    turnsOn.current = done
    void done.then(() => {
      if (turnsOn.current === done) turnsOn.current = null
    })
    return out
  }
  const master = useSettingSend<Network>({
    ...base,
    send: (patch, superseded) =>
      patch.enabled === true
        ? turnOn('pcs', 'networkSwitch', superseded, () => call('networkSwitch', turningOn({ methods, name })))
        : call('networkSwitch', patch),
    noAnswerLabel: 'pcLink.noAnswerSwitch',
  })
  // ADR-0552: a switch of its own, on the same endpoint and methods. The daemon takes nothing but on or off with it.
  const setAccess = async (enabled: boolean): Promise<void> => {
    setAccessNotSaved(false)
    const answer = await peerCall('phoneAccess', () => runAsHuman('phones.setAccess', { enabled }))
    if ((answer as { saved?: unknown } | null)?.saved === false) setAccessNotSaved(true)
  }
  const phones = useSettingSend<PhoneAccess>({
    saved: useMemo(() => (state === null ? null : accessOf(state)), [state]),
    source: state,
    send: (patch, superseded) =>
      patch.phone_access === true ? turnOn('phones', 'phoneAccess', superseded, () => setAccess(true)) : setAccess(false),
    reread: async () => {
      await usePeerStore.getState().read()
      const now = usePeerStore.getState()
      return now.readFailed || now.state === null ? null : accessOf(now.state)
    },
    noAnswerLabel: 'pcLink.noAnswerSwitch',
  })
  return { methods, name, master, phones, accessNotSaved, accepted }
}
type NetworkControls = ReturnType<typeof useNetworkControls>

export default function PcConnectionTab() {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  useLanguage()
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const { notices, setNotice, act } = useHumanAct<Scope>()
  const [cardGhosts, setCardGhosts] = useState<Ghost[]>([])
  const [systemGhosts, setSystemGhosts] = useState<Ghost[]>([])
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const controls = useNetworkControls(state)
  // A row's send outlives the row (a push can remove it first): its outcome is shown here while this panel is mounted.
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const panelMounted = useCallback(() => mounted.current, [])

  // The tab's own read: makes this PC's ID the first time (ADR-0389 d3) and fills a window that missed the pushed state.
  useEffect(() => {
    void usePeerStore.getState().read()
  }, [])

  const page = useRef<HTMLDivElement>(null)
  const requests = state?.requests ?? []
  const cards = requests.filter(r => !isSystemQuestion(r))
  const system = requests.filter(isSystemQuestion)
  useRevealNew(() => sectionOf(page, 'pc-requests'), cards)
  // The request each section's line is about — set with the line by `RequestList`.
  const lineAbout = useRef<{ requests?: string; system?: string }>({})
  useClearOnNew(cards, () => lineAbout.current.requests, () => setNotice('requests', undefined))
  useRevealNew(() => sectionOf(page, 'pc-system-questions'), system)
  useClearOnNew(system, () => lineAbout.current.system, () => setNotice('system', undefined))

  const run = (op: PeerOp, id: string, args: Record<string, unknown>, on: ActOn) => act(null, op, id, args, on)

  return (
    <div ref={page}>
      <SettingsPage testId="settings-pc-connection">
        {state === null ? (
          <p className="text-muted">{readFailed ? t('peers.readFailed') : t('peers.loading')}</p>
        ) : (
          <>
            {/* A failed read (the tab's own, or the one after an action) leaves the last state on screen — say it may be stale. */}
            {readFailed && (
              <p role="status" data-testid="pc-read-failed" className="mb-3 text-muted">
                {t('pcLink.readFailedStale')}
              </p>
            )}
            <SwitchSection state={state} controls={controls} />
            <KnocksSection
              kind="pc"
              state={state}
              page={page}
              act={(...run) => act('knocks', ...run)}
              notice={notices.knocks}
              shownWhile={panelMounted}
              // The name is only its editable label, and no address goes with it (ADR-0465 d4).
              onAdd={knock => setDialog({ kind: 'add', prefill: { id: knock.id, name: knock.name } })}
            />
            <KnocksSection
              kind="phone"
              state={state}
              page={page}
              act={(...run) => act('phoneKnocks', ...run)}
              notice={notices.phoneKnocks}
              shownWhile={panelMounted}
              onAdd={knock => setDialog({ kind: 'addPhone', id: knock.id })}
            />
            {/* Kept while its line is set: the card a failed answer belongs to may already be gone (the daemon consumes a request first). */}
            {(cards.length > 0 || cardGhosts.length > 0 || notices.requests !== undefined) && (
              <SettingsGroup title={t('pcLink.requests')} testId="pc-requests" note={notices.requests && <NoticeLine notice={notices.requests} />}>
                {(cards.length > 0 || cardGhosts.length > 0) && (
                  <RequestList
                    requests={cards}
                    ghosts={cardGhosts}
                    setGhosts={setCardGhosts}
                    shownWhile={panelMounted}
                    run={run}
                    setNotice={(notice, request) => {
                      lineAbout.current.requests = request
                      setNotice('requests', notice)
                    }}
                  />
                )}
              </SettingsGroup>
            )}
            <SettingsGroup title={t('pcLink.thisPc')} testId="pc-this" note={notices.my && <NoticeLine notice={notices.my} />}>
              {state.state !== 'ready' && (
                <SettingsRow
                  name={
                    <span role="alert" style={{ color: 'var(--status-blocked)' }}>
                      <StateWord word={state.state} />
                    </span>
                  }
                />
              )}
              {(system.length > 0 || systemGhosts.length > 0 || notices.system !== undefined) && (
                <div role="group" aria-label={t('pcLink.systemQuestions')} data-testid="pc-system-questions" className="[&>*+*]:border-t [&>*+*]:border-[var(--border)]">
                  <RequestList
                    requests={system}
                    ghosts={systemGhosts}
                    setGhosts={setSystemGhosts}
                    shownWhile={panelMounted}
                    run={run}
                    setNotice={(notice, request) => {
                      lineAbout.current.system = request
                      setNotice('system', notice)
                    }}
                  />
                  {notices.system !== undefined && <SettingsRow name={<NoticeLine notice={notices.system} />} />}
                </div>
              )}
              {state.network !== null && <NameRow control={controls.name} effective={state.name} />}
              <SettingsRow
                name={t('pcLink.id')}
                description={
                  state.id !== null ? (
                    <span data-testid="pc-my-id">
                      <Outside mono>{groupId(state.id)}</Outside>
                    </span>
                  ) : (
                    t('peers.stateNoIdentity')
                  )
                }
                control={state.id !== null && <CopyButton text={state.id} />}
              />
              {!NO_REGENERATE.has(state.state) && <NewKeyRow page={page} act={act} notice={notices.key} setNotice={setNotice} />}
            </SettingsGroup>
            <OtherPcsSection state={state} page={page} openDialog={setDialog} />
            <NearbySection state={state} openDialog={setDialog} />
            <PhonesSection
              state={state}
              page={page}
              openDialog={setDialog}
              access={<PhoneAccessSwitch state={state} controls={controls} />}
              accessNotSaved={controls.accessNotSaved}
            />
            {state.network !== null && <MethodsSection network={state.network} controls={controls} />}
            <PcDialogHost request={dialog} state={state} onClose={() => setDialog(null)} />
          </>
        )}
      </SettingsPage>
    </div>
  )
}

/** Ends the problem of a switch another field held back once that field no longer does, so its line does not come back. */
function useDismissSettled({ dismissProblem }: SettingSend<Network>, settled: boolean): void {
  useEffect(() => {
    if (settled) dismissProblem()
  }, [settled]) // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * A switch that lets others link: PCs or phones. Its second line says what leaves this PC (ui-rules R32). ★What holds it back is said as it is now★: the line follows the
 * method or the Name it names, and goes once that has landed or turning on no longer needs it. ★It has a way out★: where only an on or off
 * did not land, a press made once the line could be read ([`HOLD_MS`] — not the second click of a double click) takes the method as the
 * screen shows it now; the send names it so. A value the daemon refused, or does not have for a method that is on, holds it still, and so
 * does the Name.
 */
function LinkSwitch<F extends Record<string, SettingValue>>({
  control,
  field,
  controls: { methods, name, accepted },
  known,
  title,
  lines,
  linkError,
  testId,
}: {
  control: SettingSend<F>
  /** The switch's value in `control`. */
  field: keyof F & string
  controls: NetworkControls
  /** The daemon's settings are known, so there is something to switch. */
  known: boolean
  title: string
  lines: ReactNode
  /** Why nothing links although it is on. */
  linkError: string | null
  testId: string
}) {
  const refused = (held: HoldingField) => isRefused({ methods, name }, held)
  const heldField = notSavedField(control.problem?.refusal)
  const heldId = heldField === null ? undefined : METHOD_IDS.find(id => METHODS[id].on === heldField || (METHODS[id] as MethodSpec).value === heldField)
  const heldNow = heldField === 'lan_name' ? heldBackName({ methods, name }) : heldId === undefined ? null : heldBackField(methods, heldId, accepted)
  const settled = heldField !== null && heldNow === null
  useDismissSettled(control, settled)
  const problem = settled ? null : control.problem
  const lineSince = useRef(0)
  useEffect(() => {
    if (heldNow !== null) lineSince.current = Date.now()
  }, [heldNow])
  const press = (on: boolean) => {
    if (on && heldId !== undefined && heldNow !== null && Date.now() - lineSince.current >= HOLD_MS) {
      const failed = methods[heldId].problem
      const onlyOnOff = heldNow === METHODS[heldId].on || methods[heldId].shown(METHODS[heldId].on) !== true
      if (failed !== null && onlyOnOff && !refused(heldNow)) accepted.add(failed)
    }
    control.set({ [field]: on } as Partial<F>)
  }
  return (
    <SettingsRow
      name={title}
      testId={`${testId}-row`}
      description={lines}
      error={
        (linkError !== null || problem !== null) && (
          <>
            {problem !== null && (
              <div>
                {heldNow !== null ? (
                  <HeldBackText field={heldNow} refused={refused(heldNow)} />
                ) : (
                  <ProblemText problem={problem} noAnswer="pcLink.noAnswerSwitch" />
                )}
              </div>
            )}
            {linkError !== null && (
              <div>
                <Sentence text={t('peers.endpointError', { error: '{error}' })} values={{ error: linkError }} />
              </div>
            )}
          </>
        )
      }
      control={ids =>
        known && (
          <BusySwitch
            control={control}
            checked={control.shown(field) === true}
            labelledBy={ids.nameId}
            describedBy={ids.descriptionId}
            testId={testId}
            onChange={press}
          />
        )
      }
    />
  )
}

function SwitchSection({ state, controls }: { state: PeerState; controls: NetworkControls }) {
  return (
    <SettingsGroup aria-label={t('pcLink.switch')} testId="pc-switch-section">
      <LinkSwitch
        control={controls.master}
        field="enabled"
        controls={controls}
        known={state.network !== null}
        title={t('pcLink.switch')}
        lines={
          <>
            <div>{t('pcLink.switchLine')}</div>
            <div>{t('pcLink.switchExposes')}</div>
          </>
        }
        // With only the phones' switch on, the endpoint is theirs and its row says it.
        linkError={state.phone_access === true && state.network?.enabled === false ? null : endpointError(state)}
        testId="pc-switch"
      />
    </SettingsGroup>
  )
}

/** The switch of the Phones group — it lives by the same rules, since it starts the same endpoint (ADR-0552). */
function PhoneAccessSwitch({ state, controls }: { state: PeerState; controls: NetworkControls }) {
  return (
    <LinkSwitch
      control={controls.phones}
      field="phone_access"
      controls={controls}
      known={state.network !== null}
      title={t('phones.access')}
      lines={
        <>
          <div>{t('phones.accessLine')}</div>
          <div>{t('pcLink.switchExposes')}</div>
        </>
      }
      linkError={state.phone_access === true ? endpointError(state) : null}
      testId="phone-access"
    />
  )
}

const endpointError = (state: PeerState): string | null => (state.endpoint === 'error' ? state.endpoint_error : null)

/**
 * This PC's name on the same network — the saved `lan_name` (empty = the computer name, `default` to the daemon). ★A name the daemon's name
 * rule refuses (`pcName.ts`) is never sent★: its line shows while the field holds it; a name the daemon still refuses shows its refusal.
 */
function NameRow({ control, effective }: { control: NetworkControls['name']; effective: string | null }) {
  const error = nameError(control)
  return (
    <SettingsRow
      name={t('pcLink.name')}
      description={effective !== null && <Sentence text={t('pcLink.nameHint', { name: '{name}' })} values={{ name: effective }} />}
      control={ids => (
        <SentField
          control={control}
          field="lan_name"
          testId="pc-name"
          noAnswer="pcLink.noAnswerName"
          aria-labelledby={ids.nameId}
          aria-describedby={ids.descriptionId}
          placeholder={effective ?? ''}
          error={error !== null ? t(error) : undefined}
        />
      )}
    />
  )
}

function NearbySection({ state, openDialog }: { state: PeerState; openDialog: (request: PcDialogRequest) => void }) {
  const none = state.network?.lan !== true ? t('pcLink.nearbyOff') : state.nearby.length === 0 ? t('pcLink.nearbyNone') : null
  return (
    <SettingsGroup title={t('pcLink.nearby')} testId="pc-nearby">
      {none !== null ? (
        <SettingsRow name={<span className="text-muted">{none}</span>} />
      ) : (
        state.nearby.map(n => (
          <SettingsRow
            key={n.id}
            data-nearby={n.id}
            name={<AnnouncedName name={n.name} id={n.id} />}
            description={
              <>
                {t('pcLink.nearbyLine', { end: endOf(n.id) })}
                {n.addresses.length > 0 && (
                  <>
                    {' · '}
                    <Outside mono>{n.addresses[0]}</Outside>
                  </>
                )}
              </>
            }
            control={
              <Button testId="pc-nearby-add" onClick={() => openDialog({ kind: 'add', prefill: { id: n.id, name: n.name } })}>
                {t('pcLink.add')}
              </Button>
            }
          />
        ))
      )}
    </SettingsGroup>
  )
}

/** One connection method: its switch and, under its line, the value that goes with it — one control (ADR-0548 decision 3). */
function MethodRow({
  id,
  control,
  name,
  description,
  error,
  children,
}: {
  id: MethodId
  control: SettingSend<Network>
  name: string
  description: ReactNode
  /** Instead of the control's own problem. */
  error?: ReactNode
  /** The value's field, tied to the row's name. */
  children?: (nameId: string) => ReactNode
}) {
  const { on, value }: MethodSpec = METHODS[id]
  const { problem } = control
  return (
    <SettingsRow
      data-method={id}
      name={name}
      description={description}
      // A problem of the value is under its field.
      error={
        error ?? (problem !== null && (value === undefined || !problem.fields.includes(value)) && <ProblemText problem={problem} noAnswer="pcLink.noAnswerMethods" />)
      }
      control={ids => (
        <BusySwitch
          control={control}
          checked={control.shown(on) === true}
          labelledBy={ids.nameId}
          describedBy={ids.descriptionId}
          testId={`pc-method-${id}`}
          // On with the value on screen, so the method never starts with a stored one the screen does not show.
          onChange={checked => control.set(checked && value !== undefined ? { [on]: true, [value]: control.shown(value) } : { [on]: checked })}
        />
      )}
    >
      {children && (ids => children(ids.nameId))}
    </SettingsRow>
  )
}

/**
 * The connection methods (ADR-0463 d2: one switched off keeps its value, so the values stay editable whatever the switches say). A change
 * of a method that is on restarts this PC's link. What the Name holds back at Same network is said as it is now, as at the master switch.
 */
function MethodsSection({ network, controls }: { network: PeerStateNetwork; controls: NetworkControls }) {
  const { methods, name, master, phones } = controls
  const lanHeld = notSavedField(methods.lan.problem?.refusal) !== null
  const phonesOn = phones.shown('phone_access') === true
  const nameHolds = (master.shown('enabled') === true || phonesOn) && !name.landed('lan_name')
  useDismissSettled(methods.lan, lanHeld && !nameHolds)
  // The port sits where `{n}` is in "Port {n}", so the words keep each language's order.
  const [portBefore, portAfter] = t('pcLink.port', { n: '\0' }).split('\0')
  const url = (id: 'relay' | 'lookup', field: 'relay' | 'address_lookup') => (nameId: string) => (
    <SentField
      control={methods[id]}
      field={field}
      testId={`pc-${id}-value`}
      noAnswer="pcLink.noAnswerMethods"
      aria-labelledby={nameId}
      width={290}
      placeholder={t('pcLink.helperDefault')}
    />
  )
  return (
    <SettingsGroup title={t('pcLink.methods')} testId="pc-methods" note={t('pcLink.methodsNote')}>
      <MethodRow
        id="lan"
        control={methods.lan}
        name={t('pcLink.methodLan')}
        description={t('pcLink.descLan')}
        error={lanHeld ? nameHolds && <HeldBackText field="lan_name" refused={isRefused({ methods, name }, 'lan_name')} /> : undefined}
      />
      <MethodRow
        id="relay"
        control={methods.relay}
        name={t('pcLink.methodRelay')}
        description={
          <>
            <div>{t('pcLink.descRelay')}</div>
            {phonesOn && methods.relay.shown('relay_on') !== true && <div data-testid="phone-relay-hint">{t('phones.relayLine')}</div>}
          </>
        }
      >
        {url('relay', 'relay')}
      </MethodRow>
      <MethodRow id="direct" control={methods.direct} name={t('pcLink.methodDirect')} description={t('pcLink.descDirect')}>
        {() => (
          <div className="flex flex-wrap items-center gap-1.5">
            {portBefore.trim() !== '' && <span>{portBefore.trim()}</span>}
            <SentField
              control={methods.direct}
              field="port"
              testId="pc-port-value"
              noAnswer="pcLink.noAnswerMethods"
              aria-label={t('pcLink.port', { n: '' }).trim()}
              inputMode="numeric"
              width={methods.direct.problem === null ? 80 : 290}
              placeholder={String(network.listen_port)}
            />
            {portAfter.trim() !== '' && <span>{portAfter.trim()}</span>}
          </div>
        )}
      </MethodRow>
      <MethodRow id="lookup" control={methods.lookup} name={t('pcLink.methodLookup')} description={t('pcLink.descLookup')}>
        {url('lookup', 'address_lookup')}
      </MethodRow>
    </SettingsGroup>
  )
}

/**
 * The new-ID-key action. ★Its wait lives here, not in the confirm★, so the outcome shows when the confirm was cancelled meanwhile. The
 * confirm stays open while the key is made and closes on the outcome. A new key per call (not a repeat that does nothing), so after no
 * answer the confirm is not opened again by itself: the line goes to This PC, whose ID row the next push corrects.
 */
function NewKeyRow({
  page,
  act,
  notice,
  setNotice,
}: {
  page: RefObject<HTMLElement | null>
  act: Act
  notice: Notice | undefined
  setNotice: (scope: Scope, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) => void
}) {
  const wait = useDaemonWait()
  const [asking, setAsking] = useState(false)
  const wasAsking = useRef(false)
  // Back to the button that opened it, not to the page — after the dialog is gone, once the window is no longer inert.
  useEffect(() => {
    if (wasAsking.current && !asking) sectionOf(page, 'pc-new-key')?.focus()
    wasAsking.current = asking
  }, [asking]) // eslint-disable-line react-hooks/exhaustive-deps
  const close = () => setAsking(false)
  const make = async () => {
    const done = await act(null, 'newKey', 'peers.regenerateKey', undefined, {
      wait,
      noAnswer: 'pcLink.noAnswerNewKey',
      admitted: () => setNotice('key', undefined),
    })
    if (done === null) return
    close()
    setNotice(done.outcome === 'noAnswer' ? 'my' : 'key', done.notice)
    // A key made now settles what an earlier no-answer said in This PC; any other line there stays.
    if (done.outcome === 'ok') setNotice('my', shown => (shown?.kind === 'line' && shown.key === 'pcLink.noAnswerNewKey' ? undefined : shown))
  }
  return (
    <>
      <SettingsRow
        testId="pc-new-key-row"
        name={t('pcLink.newKey')}
        description={t('pcLink.newKeyLine')}
        control={
          <Button danger testId="pc-new-key" disabled={wait.waiting} onClick={() => setAsking(true)}>
            {t('pcLink.newKeyButton')}
          </Button>
        }
      >
        {notice && <NoticeLine notice={notice} />}
      </SettingsRow>
      {asking && (
        <ConfirmDialog
          testId="pc-new-key"
          title={t('pcLink.newKeyTitle')}
          body={t('pcLink.newKeyBody')}
          confirmLabel={t('pcLink.newKeyConfirm')}
          danger
          onAnswer={answer => (answer === 'confirm' ? void make() : close())}
          waiting={{ wait, busyLabel: t('pcLink.makingNewKey') }}
        />
      )}
    </>
  )
}
