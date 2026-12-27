// ADR-0463 · ADR-0506 · ADR-0548: the PC connection tab of the settings slot, on the shared settings parts (ui-rules R26) — in the order of R31:
//   the switch "Connect with other PCs", PCs asking to connect and Requests to confirm (each only while something waits, or it holds a line or
//   the focus), This PC (state word, system questions, Name, ID, the new-ID-key action), Other PCs, PCs nearby, Connection methods and app
//   connection (coming soon, inert).
// ★It only shows the daemon's peer state and calls `peer.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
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
//   method and its value go together when it is turned on; the master switch goes on only once the values of the methods that are on landed, and
//   the Name when turning on announces it. Same network turned on while the switch is on waits for the Name too.
// ★Waiting for the daemon★ (`docs/conventions/settings-ui-conventions.md` rule 6, `components/ui/daemonWait.tsx`): each control is one lock
//   group — a settings control still takes a newer value meanwhile, every other one (a request's answers, a knock row's [Add] and [Ignore],
//   the new-ID-key confirm, each dialog, a PC's Remove — [`RemoveGuards`]) is off while its own send waits. ★Every group joins the panel's one
//   `WaitScope`★, owned by the wrapper above the panel (a hook in the provider's own component would not join), and the panel registers that
//   scope with its controls under its slot id (`../leaveCheck.ts`) — what an in-page leave reads.
// ★The new-ID-key confirm, a PC's remove confirm and the add / edit dialogs are modals in the window's top layer★ (ADR-0429 ·
//   ADR-0431 — `Modal.tsx`), one at a time (settings-ui rule 11); a confirm's default answer is Cancel (the shared `components/ui/ConfirmDialog.tsx`).
//   The tab opens the add and edit dialogs through `PcDialogHost` (`PcDialogs.tsx`).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait, WaitScope, WaitScopeProvider, WaitSpinner, type DaemonWait } from '../../../components/ui/daemonWait'
import { TextField } from '../../../components/ui/Field'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { Switch } from '../../../components/ui/Switch'
import { t } from '../../../i18n'
import { perLanguage } from '../../../i18n/intlLocale'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { register } from '../leaveCheck'
import { NOT_SENT, type SettingProblem, type SettingValue } from '../settingSender'
import type { SettingsPanelProps } from '../settingsTabs'
import { useSettingSend, type SettingSend } from '../useSettingSend'
import type { CardKey, Method } from './cardFields'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import { pcNameError } from './pcName'
import {
  CopyButton,
  copyText,
  fieldNotSaved,
  groupId,
  HeldBackText,
  HOLD_MS,
  idEnd,
  noKeyRepeat,
  NO_REGENERATE,
  NoticeLine,
  notSavedField,
  OnlineWord,
  Outside,
  peerCall,
  ProblemText,
  RequestList,
  SendButton,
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

/** Where a notice shows — next to what was acted on. */
type Scope = 'requests' | 'system' | 'my' | 'key' | 'knocks'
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

// ADR-0373: in the locale of the UI language.
const relative = perLanguage(locale => new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }))

/** How long ago `ms` (Unix milliseconds) was, in the UI language — a time ahead of this PC's clock reads as now. */
export function ago(ms: number, now: number = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000))
  if (s < 60) return relative().format(-s, 'second')
  if (s < 3600) return relative().format(-Math.floor(s / 60), 'minute')
  if (s < 86400) return relative().format(-Math.floor(s / 3600), 'hour')
  return relative().format(-Math.floor(s / 86400), 'day')
}

/**
 * The panel as the settings slot mounts it: the wait scope every lock group of the panel joins sits here, above the component that
 * holds their hooks — a hook in the component that renders the provider would not join it.
 */
export default function PcConnectionPanel(props: SettingsPanelProps) {
  const [scope] = useState(() => new WaitScope())
  return (
    <WaitScopeProvider scope={scope}>
      <PcConnectionTab {...props} scope={scope} />
    </WaitScopeProvider>
  )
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
  /** The switch was pressed on and still waits: the link is not on yet. */
  const turnOnWaits = useRef(false)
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
  const linkOn = () => master.shown('enabled') === true && !turnOnWaits.current
  /** On while the link is on announces the Name at once, so it waits for it as the master switch does — which, while it waits, sees to it itself. */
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
  const methods: Methods = {
    lan: useSettingSend<Network>({ ...method, send: sendLan }),
    relay: useSettingSend<Network>(method),
    direct: useSettingSend<Network>(method),
    lookup: useSettingSend<Network>(method),
  }
  const name = useSettingSend<Network>({
    ...base,
    refuses: (field, value) => field === 'lan_name' && typeof value === 'string' && pcNameError(value.trim()) !== null,
    send: (patch, superseded) => callAfterTurnOn('lanName', patch, superseded),
    noAnswerLabel: 'pcLink.noAnswerName',
  })
  // ADR-0548 decision 3: on only with what the screen shows — the methods, and the Name when this announces it — once all of it landed.
  const turnOn = async (superseded: () => boolean) => {
    turnOnWaits.current = true
    // The values open at the press. One typed after it goes when it is left, as always.
    for (const id of METHOD_IDS) if (methods[id].shown(METHODS[id].on) === true) methods[id].commit(true)
    if (announces(methods)) name.commit(true)
    // Asked again each time: a method that landed or went back meanwhile can change whether the Name is announced.
    const sending = () => [...Object.values(methods), ...(announces(methods) ? [name] : [])].filter(control => control.sending())
    for (let open = sending(); open.length > 0; open = sending()) await Promise.all(open.map(control => control.idle()))
    turnOnWaits.current = false
    // From here to the call nothing waits, so nothing can change in between.
    if (superseded()) return NOT_SENT
    if (!mounted.current || methods.lan.shown('lan') === undefined) {
      console.warn('[pcLink] the switch was not turned on: its page went, or its settings became unknown, while it waited')
      return NOT_SENT
    }
    const held = heldBackBy({ methods, name }, accepted)
    if (held !== null) throw Object.assign(fieldNotSaved(held.field, held.refused), { tag: 'networkSwitch' })
    const out = call('networkSwitch', turningOn({ methods, name }))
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
    send: (patch, superseded) => (patch.enabled === true ? turnOn(superseded) : call('networkSwitch', patch)),
    noAnswerLabel: 'pcLink.noAnswerSwitch',
  })
  return { methods, name, master, accepted }
}
type NetworkControls = ReturnType<typeof useNetworkControls>

function PcConnectionTab({ slotId, scope }: SettingsPanelProps & { scope: WaitScope }) {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  useLanguage()
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const { notices, setNotice, act } = useHumanAct<Scope>()
  const [cardGhosts, setCardGhosts] = useState<Ghost[]>([])
  const [systemGhosts, setSystemGhosts] = useState<Ghost[]>([])
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const controls = useNetworkControls(state)
  // The leave seam reads the controls and the panel's open runs through this registration while the panel is mounted.
  const latest = useRef(controls)
  latest.current = controls
  useEffect(() => {
    const typed = () => [latest.current.name, ...Object.values(latest.current.methods)]
    return register(slotId, {
      commit: () => typed().forEach(control => control.commit()),
      hasPendingEdits: () => typed().some(control => control.pending()),
      inFlight: () => scope.inFlight(),
    })
  }, [slotId, scope])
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
            <KnocksSection state={state} page={page} act={act} notice={notices.knocks} shownWhile={panelMounted} openDialog={setDialog} />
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
            {state.network !== null && <MethodsSection network={state.network} controls={controls} />}
            <ComingSoonSection />
            <PcDialogHost request={dialog} state={state} onClose={() => setDialog(null)} />
          </>
        )}
      </SettingsPage>
    </div>
  )
}

/** The element of this page marked `testId` — a settings part hands out no ref of its own. */
function sectionOf(page: RefObject<HTMLElement | null>, testId: string): HTMLElement | null {
  return page.current?.querySelector<HTMLElement>(`[data-testid="${testId}"]`) ?? null
}

/** App connection, coming soon: dimmed and inert (nothing in it takes focus or a click). */
function ComingSoonSection() {
  return (
    <SettingsGroup
      title={t('pcLink.appConnection')}
      action={<span className="text-muted">{t('settings.comingSoon')}</span>}
      testId="pc-app-connection"
      aria-disabled="true"
      inert
      style={{ opacity: 0.5 }}
    >
      {null}
    </SettingsGroup>
  )
}

/** The spinner of a switch that has waited a while, before it so that it does not move. */
function BusySwitch({
  control,
  checked,
  labelledBy,
  describedBy,
  testId,
  onChange,
}: {
  control: SettingSend<Network>
  checked: boolean
  labelledBy: string
  describedBy?: string
  testId: string
  onChange: (on: boolean) => void
}) {
  return (
    <>
      {control.showing && <WaitSpinner />}
      <Switch checked={checked} busy={control.waiting} aria-labelledby={labelledBy} aria-describedby={describedBy} testId={testId} onChange={onChange} />
    </>
  )
}

/** Ends the problem of a switch another field held back once that field no longer does, so its line does not come back. */
function useDismissSettled({ dismissProblem }: SettingSend<Network>, settled: boolean): void {
  useEffect(() => {
    if (settled) dismissProblem()
  }, [settled]) // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * The master switch. Its second line says what leaves this PC (ui-rules R32). ★What holds it back is said as it is now★: the line follows the
 * method or the Name it names, and goes once that has landed or turning on no longer needs it. ★It has a way out★: where only an on or off
 * did not land, a press made once the line could be read ([`HOLD_MS`] — not the second click of a double click) takes the method as the
 * screen shows it now; the send names it so. A value the daemon refused, or does not have for a method that is on, holds it still, and so
 * does the Name.
 */
function SwitchSection({ state, controls }: { state: PeerState; controls: NetworkControls }) {
  const { master: control, methods, name, accepted } = controls
  const refused = (field: HoldingField) => isRefused({ methods, name }, field)
  const linkError = state.endpoint === 'error' ? state.endpoint_error : null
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
    control.set({ enabled: on })
  }
  return (
    <SettingsGroup aria-label={t('pcLink.switch')} testId="pc-switch-section">
      <SettingsRow
        name={t('pcLink.switch')}
        testId="pc-switch-row"
        description={
          <>
            <div>{t('pcLink.switchLine')}</div>
            <div>{t('pcLink.switchExposes')}</div>
          </>
        }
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
          state.network !== null && (
            <BusySwitch
              control={control}
              checked={control.shown('enabled') === true}
              labelledBy={ids.nameId}
              describedBy={ids.descriptionId}
              testId="pc-switch"
              onChange={press}
            />
          )
        }
      />
    </SettingsGroup>
  )
}

/** A typed setting: Enter or leaving it sends it (ADR-0548); its problem shows under it until it is typed in again. */
function SentField({
  control,
  field,
  error,
  noAnswer,
  ...rest
}: {
  control: SettingSend<Network>
  field: (typeof TYPED)[number]
  /** What the page itself finds wrong with the text. */
  error?: ReactNode
  noAnswer: 'pcLink.noAnswerName' | 'pcLink.noAnswerMethods'
  testId: string
  width?: number
  placeholder?: string
  inputMode?: 'numeric'
  'aria-label'?: string
  'aria-labelledby'?: string
  'aria-describedby'?: string
}) {
  const problem = control.problem?.fields.includes(field) ? control.problem : null
  return (
    <TextField
      {...rest}
      spellCheck={false}
      value={String(control.shown(field) ?? '')}
      error={error ?? (problem && <ProblemText problem={problem} noAnswer={noAnswer} />)}
      onChange={e => control.type(field, e.target.value)}
      onBlur={() => control.commit()}
      onKeyDown={e => {
        // An Enter that confirms IME composition (isComposing, keyCode 229 in WebView2) is not a commit — as `RichSlot`'s input.
        if (e.key === 'Enter' && !(e.nativeEvent.isComposing || e.keyCode === 229)) control.commit()
      }}
    />
  )
}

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

/**
 * The listed PCs, each row with its ⋮ menu: Edit…, Copy ID, Remove… (ui-rules R34). Remove… opens one confirm from the page
 * ([`RemoveConfirm`], ADR-0518 d2); the Remove itself runs on the PC's guard ([`RemoveGuards`]), so it outlives the confirm and the row. A
 * Remove's outcome the confirm does not show goes to the section's line, below the rows, since the row goes with any removal.
 */
function OtherPcsSection({
  state,
  page,
  openDialog,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  openDialog: (request: PcDialogRequest) => void
}) {
  const up = state.endpoint === 'up'
  const [line, setLine] = useState<OthersLine | undefined>(undefined)
  // The PC whose remove confirm is open, named as its row showed it when Remove… was pressed.
  const [asking, setAsking] = useState<{ id: string; name: string } | null>(null)
  const wasAsking = useRef<string | null>(null)
  // A row went with the focus inside it (its ⋮ after a confirm closed, say): the focus goes to [Add PC], not to the body.
  const focusLost = useRef(false)
  useLayoutEffect(() => {
    if (!focusLost.current) return
    focusLost.current = false
    const add = sectionOf(page, 'pc-add')
    if (add && add.closest('[inert]') === null) add.focus()
  })
  // Back to the row's ⋮ once the confirm is gone and the window is no longer inert; with the row gone, to [Add PC] — WAI-ARIA
  //   APG dialog pattern: focus goes to the invoking element, or to one in the logical work flow when it no longer exists.
  useEffect(() => {
    const was = wasAsking.current
    wasAsking.current = asking?.id ?? null
    if (was === null || asking !== null) return
    const rowEl = [...(page.current?.querySelectorAll<HTMLElement>('[data-pc]') ?? [])].find(el => el.dataset.pc === was)
    const back = rowEl?.querySelector<HTMLElement>('[data-testid="pc-more"]') ?? sectionOf(page, 'pc-add')
    back?.focus()
  }, [asking]) // eslint-disable-line react-hooks/exhaustive-deps
  const listed = state.pcs.map(pc => pc.id)
  const listedIds = new Set(listed)
  return (
    <SettingsGroup
      title={t('pcLink.otherPcs')}
      testId="pc-others"
      action={
        <Button testId="pc-add" onClick={() => openDialog({ kind: 'add' })}>
          {t('pcLink.addPc')}
        </Button>
      }
      note={
        <>
          {!up && <div data-testid="pc-turn-on-hint">{t('pcLink.turnOnHint')}</div>}
          <div data-testid="pc-others-line">
            {line?.kind === 'removeNotSaved' ? <div role="status">{t('pcLink.removeNotSaved')}</div> : <NoticeLine notice={line} />}
          </div>
        </>
      }
    >
      {state.pcs.length === 0 && <SettingsRow name={<span className="text-muted">{t('pcLink.noPcs')}</span>} />}
      {/* The open confirm's PC keeps its guard once no longer listed, so its [Remove] can be pressed again after no answer (`RemoveConfirm`). */}
      <RemoveGuards ids={asking === null ? listed : [...listed, asking.id]} showLine={setLine}>
        {removals => (
          <>
            {state.pcs.map(pc => {
              const guard = removals.guardOf(pc.id)
              return (
                <PcRow
                  key={pc.id}
                  pc={pc}
                  relayOff={state.network?.relay_on === false}
                  onEdit={() => openDialog({ kind: 'edit', id: pc.id })}
                  removeOff={guard === undefined || guard.wait.waiting}
                  onRemove={() => setAsking({ id: pc.id, name: pc.name })}
                  onCopied={ok =>
                    setLine(shown => (!ok ? { kind: 'line', key: 'pcLink.copyFailed' } : shown?.kind === 'line' && shown.key === 'pcLink.copyFailed' ? undefined : shown))
                  }
                  onFocusLost={() => (focusLost.current = true)}
                />
              )
            })}
            {asking !== null && (
              <RemoveConfirm
                key={asking.id}
                pc={asking}
                listed={listedIds.has(asking.id)}
                removals={removals}
                showLine={setLine}
                onClose={() => setAsking(null)}
              />
            )}
          </>
        )}
      </RemoveGuards>
    </SettingsGroup>
  )
}

/**
 * The confirm of one PC's Remove, opened from its row — one dialog at a time (settings-ui rule 11). While it is open it shows the
 * Remove's outcome: removed (saved or not) or no longer listed closes it, the warnings going to the section's line; a refusal or no
 * answer shows in it with its buttons on again, so [Remove] can be pressed again (settings-ui rule 6 — T-222).
 * ★Once its PC has left the list it never acts on a listed entry again★ — `peers.remove` names only the ID, so it would remove an entry
 * added again meanwhile. It closes, sending nothing, when its PC is not listed and no Remove it sent may have removed it (none sent, or
 * the last one refused), and whenever the same ID is listed again after leaving; only a Remove waiting or unanswered keeps it open while
 * the PC is not listed (the T-222 retry). The line it shows as it closes goes to the section's line, and it does not come back.
 */
function RemoveConfirm({
  pc,
  listed,
  removals,
  showLine,
  onClose,
}: {
  pc: { id: string; name: string }
  /** Its PC is in the list. */
  listed: boolean
  removals: PcRemovals
  /** Sets the Other PCs section's line — where this confirm's line goes when it closes on its own. */
  showLine: (line: OthersLine) => void
  onClose: () => void
}) {
  const guard = removals.guardOf(pc.id)
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  // Set as the Remove is sent; a refusal removed nothing, so only no answer keeps it.
  const [mayHaveRemoved, setMayHaveRemoved] = useState(false)
  const close = useRef(onClose)
  close.current = onClose
  const { listen } = removals
  useEffect(
    () =>
      listen(pc.id, outcome => {
        if ('close' in outcome) {
          close.current()
          return
        }
        setNotice(outcome.notice)
        setMayHaveRemoved(outcome.noAnswer)
      }),
    [listen, pc.id],
  )
  // Sticky: its PC left the list while this confirm was open.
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
  // Placed before the row could open this confirm, and kept while it is open (`OtherPcsSection`).
  if (guard === undefined || stale) return null
  return (
    <ConfirmDialog
      testId="pc-remove"
      title={<Sentence text={t('pcLink.removeTitle', { name: '{name}' })} values={{ name: pc.name }} />}
      body={t('pcLink.removeBody')}
      confirmLabel={t('peers.remove')}
      danger
      notice={notice && <NoticeLine notice={notice} />}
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

/** The Other PCs section's line — a Remove's outcome ([`RemoveGuards`]). */
type OthersLine = Notice | { kind: 'removeNotSaved' }

/** What a Remove of one PC came to, as the remove confirm open for that PC is told. */
type RemoveOutcome =
  /** Removed (saved or not) or no longer listed: the confirm closes — a warning shows in the Other PCs section. */
  | { close: true }
  /** Refused, or no answer in time: shown in the confirm, or in the Other PCs section line when the confirm closes itself. */
  | { notice: Notice; noAnswer: boolean }

/** The panel's Remove guard of one PC. */
interface RemoveGuard {
  /** Its lock group — waiting while a Remove of that PC is on its way. */
  wait: DaemonWait
  /** Sends `peers.remove --id` on it; nothing while it waits. */
  remove(): void
}

/** The panel's Remove guards, as the Other PCs rows and the remove confirm reach them. */
interface PcRemovals {
  /** The guard of a placed PC — `undefined` until [`RemoveGuards`] has placed it. */
  guardOf(id: string): RemoveGuard | undefined
  /** Makes `show` the receiver of that PC's Remove outcomes until the returned call — the remove confirm open for that PC. */
  listen(id: string, show: (outcome: RemoveOutcome) => void): () => void
}

/**
 * ★The panel's per-row Remove guards★: one lock group per PC, held here and not in the confirm, so a Remove outlives the confirm that
 * sent it and counts in the panel's wait scope. A guard is placed for every PC in `ids` and stays while its Remove waits — also after
 * the push that drops the row (`PeerStore::remove` drops the PC before it saves). ★Where the outcome shows★: in the remove confirm open
 * for that PC then (`listen`) — a refusal or no answer; removed (saved or not) or no longer listed (`NOT_FOUND`) closes it.
 * `showLine` gets every outcome while no confirm for that PC is open, and "not saved" / "no longer in the list" always; a send clears
 * it. Removed but not saved is not a failure (a leave waiting on it goes on), so it is also logged — the line goes with the panel such a
 * leave removes (`docs/conventions/failure-reporting-conventions.md` exception).
 */
function RemoveGuards({
  ids,
  showLine,
  children,
}: {
  /** The PCs to place a guard for. */
  ids: string[]
  showLine: (line: OthersLine | undefined) => void
  children: (removals: PcRemovals) => ReactNode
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
  const removals = useMemo<PcRemovals>(() => {
    const send = (id: string, wait: DaemonWait) => {
      let saved = true
      let notFound = false
      void wait
        .run(
          async () => {
            line.current(undefined)
            try {
              const answer = await peerCall('remove', () => runAsHuman('peers.remove', { id }))
              saved = (answer as { saved?: unknown } | null)?.saved !== false
            } catch (e) {
              notFound = e instanceof BusCommandError && e.code === 'NOT_FOUND'
              throw e
            }
          },
          undefined,
          { noAnswerLabel: 'pcLink.noAnswerChange', notFoundLabel: 'pcLink.ignoreGone' },
        )
        .then(result => {
          if ('busy' in result) return
          const show = listeners.current.get(id)
          if ('ok' in result) {
            show?.({ close: true })
            if (!saved) {
              console.warn('[RemoveGuards] peers.remove: removed for this run, not saved:', JSON.stringify(id))
              line.current({ kind: 'removeNotSaved' })
            } else if (show === undefined) line.current({ kind: 'done' })
          } else if (notFound) {
            show?.({ close: true })
            line.current({ kind: 'line', key: 'pcLink.ignoreGone' })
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
  }, [waits, listen])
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

/** One PC's Remove guard — renders nothing; hands its lock group to [`RemoveGuards`] whenever it changes. */
function RemoveGuard({ id, publish }: { id: string; publish: (id: string, wait: DaemonWait | null) => void }) {
  const wait = useDaemonWait()
  // The hook's object is new each render; it is handed on only when what it says changes.
  useLayoutEffect(() => publish(id, wait), [id, publish, wait.waiting, wait.showing, wait.tag, wait.run]) // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(() => () => publish(id, null), [id, publish])
  return null
}

/** One state for a PC row: the page's words for connected, waiting for the other PC and disconnected, the daemon's words for the rest. */
function PcState({ pc }: { pc: PeerStatePc }) {
  switch (pc.online) {
    case 'online':
      return <>{t('pcLink.stateConnected')}</>
    case 'refused':
      return <Sentence text={t('pcLink.stateRequested', { name: '{name}' })} values={{ name: pc.name }} />
    case 'offline':
      return (
        <>
          {t('pcLink.stateDisconnected')}
          {pc.last_connected_ms !== null && ` · ${t('pcLink.lastConnected', { when: ago(pc.last_connected_ms) })}`}
        </>
      )
    default:
      return <OnlineWord word={pc.online} />
  }
}

/** The colour of the state beside its word, which says it: connected, something to do, not connected. */
const STATE_DOT = { online: 'var(--status-running)', offline: 'var(--text-muted)' } as Record<string, string | undefined>

function PcRow({
  pc,
  relayOff,
  onEdit,
  removeOff,
  onRemove,
  onCopied,
  onFocusLost,
}: {
  pc: PeerStatePc
  /** This PC does not use the relay server. */
  relayOff: boolean
  onEdit: () => void
  /** Off while a Remove of this PC waits ([`RemoveGuards`]). */
  removeOff: boolean
  onRemove: () => void
  /** Copy ID ran; `ok` = the ID is on the clipboard. */
  onCopied: (ok: boolean) => void
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
}) {
  const inRow = useLostFocus(onFocusLost)
  return (
    <SettingsRow
      data-pc={pc.id}
      name={
        <span ref={inRow}>
          <Outside>{pc.name}</Outside>
        </span>
      }
      description={
        <>
          <span
            aria-hidden="true"
            className="mr-[7px] inline-block size-2 rounded-full"
            style={{ background: STATE_DOT[pc.online] ?? 'var(--status-blocked)' }}
          />
          <span data-online={pc.online}>
            <PcState pc={pc} />
          </span>
          {/* ui-rules R31: nothing tells whether that PC is on another network, so the row says when it matters. */}
          {pc.online === 'offline' && relayOff && <div data-testid="pc-relay-hint">{t('pcLink.relayHint')}</div>}
        </>
      }
      error={pc.warning !== null && <Outside>{pc.warning}</Outside>}
      control={
        <RowMenu
          testId="pc-more"
          label={t('pcLink.rowMenu', { name: pc.name })}
          markerPrefix="pc-menu"
          items={[
            { id: 'edit', label: t('pcLink.edit'), onSelect: onEdit },
            { id: 'copy-id', label: t('pcLink.copyId'), onSelect: () => void copyText(pc.id).then(onCopied) },
            { id: 'remove', label: t('pcLink.removeItem'), danger: true, separatorBefore: true, disabled: removeOff, onSelect: onRemove },
          ]}
        />
      }
    />
  )
}

/** Goes on an element of a row: calls `lost` as that row goes with the focus inside it — before the browser drops that focus. */
function useLostFocus(lost: () => void): RefObject<HTMLSpanElement | null> {
  const inRow = useRef<HTMLSpanElement>(null)
  const latest = useRef(lost)
  latest.current = lost
  // A layout cleanup runs while the row is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const row = inRow.current?.closest('.ui-settings-row')
    return () => {
      if (row?.contains(document.activeElement)) latest.current()
    }
  }, [])
  return inRow
}

/** A name a PC announces, else its ID end — unauthenticated, so the line under it always has the ID end. */
function AnnouncedName({ name, id }: { name: string | null; id: string }) {
  return name !== null ? <Outside>{name}</Outside> : <Outside mono>{idEnd(id)}</Outside>
}

/** The ID end in a sentence that calls it that. */
const endOf = (id: string) => idEnd(id).slice(1)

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

type Knock = PeerState['knocks'][number]

/**
 * PCs asking to connect — its own section (ui-rules R31, R35), shown while it lists a row, holds its line or holds the focus: an ignored row goes with the push, often before the answer brings the line, and the focus it held is
 * handed to the section's heading, so the section stays until the focus leaves it.
 */
function KnocksSection({
  state,
  page,
  act,
  notice,
  shownWhile,
  openDialog,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  act: Act
  /** What the last [Ignore] came to — below the rows, so it stays when its row has gone. */
  notice: Notice | undefined
  /** While the panel showing `notice` is mounted — a knock row's run outlives the row ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  // A knock row that goes with the focus in it (ignored, added, evicted) hands the focus on instead of dropping it to the page: the
  //   [Ignore] of the nearest row still listed — the first after it in the old order, else the nearest before — else the section's
  //   first button, else its heading (focusable only until it loses the focus).
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
  const [holdsFocus, setHoldsFocus] = useState(false)
  // ★A row keeps its place from the press of its [Ignore]★, as a request card does (`RequestList`): the push that answers the ignore takes the
  //   row away, often before the reply, and the second click of a double click would ignore the next PC.
  const [held, setHeld] = useState<{ knock: Knock; index: number }[]>([])
  const rows: { knock: Knock; gone: boolean }[] = state.knocks.map(knock => ({ knock, gone: false }))
  for (const place of held) {
    if (!state.knocks.some(k => k.id === place.knock.id)) rows.splice(Math.min(place.index, rows.length), 0, { knock: place.knock, gone: true })
  }
  const hold = (knock: Knock, index: number) => {
    const place = { knock, index }
    const pressedAt = Date.now()
    setHeld(places => [...places.filter(p => p.knock.id !== knock.id), place])
    return () => {
      const leave = () => setHeld(places => places.filter(p => p !== place))
      const rest = pressedAt + HOLD_MS - Date.now()
      if (rest > 0) setTimeout(leave, rest)
      else leave()
    }
  }
  useLayoutEffect(() => {
    const before = shownOrder.current
    shownOrder.current = rows.map(row => row.knock.id)
    const gone = lost.current
    const box = sectionOf(page, 'pc-knocks')
    if (gone === null || box === null) return
    lost.current = null
    const listed = new Set(shownOrder.current)
    const at = before.indexOf(gone)
    const heir = [...before.slice(at + 1), ...before.slice(0, Math.max(at, 0)).reverse()].find(id => listed.has(id))
    const rowButton = heir === undefined ? null : box.querySelector<HTMLElement>(`[data-knock="${heir}"] [data-testid="pc-knock-ignore"]`)
    const next = rowButton ?? box.querySelector<HTMLElement>('button')
    const heading = box.querySelector<HTMLElement>('h3')
    if (next) next.focus()
    else if (heading) {
      heading.tabIndex = -1
      heading.addEventListener('blur', () => heading.removeAttribute('tabindex'), { once: true })
      heading.focus()
    }
  })
  if (rows.length === 0 && notice === undefined && !holdsFocus) return null
  return (
    <SettingsGroup
      title={t('pcLink.knocks')}
      testId="pc-knocks"
      note={notice && <NoticeLine notice={notice} />}
      onFocus={() => setHoldsFocus(true)}
      onBlur={e => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHoldsFocus(false)
      }}
    >
      {rows.map(({ knock: k, gone }, index) => (
        <KnockRow
          key={k.id}
          knock={k}
          gone={gone}
          hold={() => hold(k, index)}
          onFocusLost={() => (lost.current = k.id)}
          addresses={state.nearby.find(n => n.id === k.id)?.addresses ?? []}
          act={act}
          shownWhile={shownWhile}
          openDialog={openDialog}
        />
      ))}
    </SettingsGroup>
  )
}

/**
 * A PC asking to connect: its announced name and the addresses heard for the same ID on the same network — both unauthenticated, so
 * shown only with the ID end (ADR-0465 d4). [Add] prefills the add dialog with the ID and the name as its editable label, never an
 * address. Its [Add] and [Ignore] are one lock group; the outcome shows below the rows (the row goes with the push that answers an
 * ignore), so the run outlives the row in the panel's wait scope.
 */
function KnockRow({
  knock: k,
  gone,
  hold,
  onFocusLost,
  addresses,
  act,
  shownWhile,
  openDialog,
}: {
  knock: Knock
  /** It has left the list and only keeps the place: nothing on it can be pressed. */
  gone: boolean
  /** Keeps the row's place until the returned call. */
  hold: () => () => void
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
  addresses: string[]
  act: Act
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  const wait = useDaemonWait({ shownWhile })
  const inRow = useLostFocus(onFocusLost)
  return (
    <SettingsRow
      data-knock={k.id}
      name={
        <span ref={inRow}>
          <AnnouncedName name={k.name} id={k.id} />
        </span>
      }
      description={
        <>
          {t('pcLink.knockLine', { when: ago(k.last_at_ms), end: endOf(k.id) })}
          {addresses.map(address => (
            <span key={address}>
              {' · '}
              <Outside mono>{address}</Outside>
            </span>
          ))}
        </>
      }
      control={
        <>
          <SendButton
            testId="pc-knock-ignore"
            wait={wait}
            tag="ignore"
            label={t('pcLink.ignore')}
            busyLabel={t('pcLink.ignoring')}
            disabled={gone}
            // The focus comes here from a row that has gone, maybe under an Enter still held.
            onKeyDown={noKeyRepeat}
            onClick={() => {
              let release = () => {}
              void act(
                'knocks',
                'ignore',
                'peers.ignore',
                { id: k.id },
                { wait, tag: 'ignore', noAnswer: 'pcLink.noAnswerIgnore', notFound: 'pcLink.ignoreGone', admitted: () => (release = hold()) },
              ).then(() => release())
            }}
          />
          <Button
            kind="main"
            testId="pc-knock-add"
            disabled={gone || wait.waiting}
            onClick={() => openDialog({ kind: 'add', prefill: { id: k.id, name: k.name } })}
          >
            {t('pcLink.add')}
          </Button>
        </>
      }
    />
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
  description: string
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
  const { methods, name, master } = controls
  const lanHeld = notSavedField(methods.lan.problem?.refusal) !== null
  const nameHolds = master.shown('enabled') === true && !name.landed('lan_name')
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
      <MethodRow id="relay" control={methods.relay} name={t('pcLink.methodRelay')} description={t('pcLink.descRelay')}>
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
