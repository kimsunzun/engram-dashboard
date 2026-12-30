// ADR-0463 · ADR-0506 · ADR-0548: the PC connection tab of the settings slot, on the shared settings parts (ui-rules R26) — in the order of R31:
//   the switch "Connect with other PCs", PCs and phones asking to connect (each only while something waits, or it holds a line or the focus), This PC
//   (what blocks the page, Name, ID, the new-ID-key action), Other PCs, PCs nearby, Phones and Connection methods.
// ★A text that changes by itself leaves the page as long as it is★ (ADR-0592, ui-rules R56): a place whose words change with a link, the daemon,
//   another PC or a phone has them all in one cell (`OneCellText`), and a text that only a state brings may not stand in a line of its own — but for the
//   line that says a block. What a person's press came to may, and an entry that comes or goes (a PC or phone that asks, a PC nearby) makes the page
//   longer or shorter. `docs/process/S100-pc-connection-page/capture-harness` measures it.
// ★While "Connect with other PCs" is off★ (ADR-0586 decision 5) Other PCs and PCs nearby are off, with one line each that says so, and the connection
//   methods unless phones may connect — but for a method whose value has to be corrected before the switch goes on: typed and
//   not landed, or stored and named by the switch's last refusal.
// ★It only shows the daemon's peer state and calls `peer.*` and `phone.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
//   `runAsHuman` — every behaviour is the daemon's (that the switch turns Local network on, too); an agent does the same through the daemon's
//   own `peer.*`, where its trust changes become requests.
// ★The state is `usePeerStore`'s★: this tab reads `peer.list` on mount and every `peers.*` action reads it again; the pushed state
//   arrives only while the shell subscribes (`daemon_client::peer_watch`).
// ADR-0586: ★a state that blocks the whole page is said once★ (`pageBlock.ts`), in the line at the top of This PC with the button that ends it. While that
//   line shows, everything the daemon refuses is off with its values readable (`PageBlockContext` tells the sections and the dialogs), a setting shows the
//   saved value again, and a refusal `blocked` is not drawn. Without it every refusal is said.
// ★Where it is said★ (ADR-0598): of a typed value, one that turns its method on included, at its field; of a switch in a band of the window
//   (`useSettingSend`), but for what names another field to correct first: that stands in the switch's row and follows the field.
// ★No question is answered here★ (ADR-0586 decision 2): the line's button opens Engram's own question in the approval popup's dialog
//   (`ApprovalPopup.tsx`), which each window has once. An agent's request is asked by main's alone.
// ★Every button works on the first press★ (ADR-0547): no control of the page is held; what keeps a stray press from saying yes is in `peerUi.tsx`.
// ★No [Save]★ (ADR-0548): the switch, the Name and each connection method are one control each, sent by the rules of `../settingSender.ts`. A
//   method and its value go together when it is turned on; the master switch and the phones' go on only once the Name — turning on always announces
//   it — and the values of the methods that are on landed. Local network turned on while one of them is on waits for the Name too.
// ★Waiting for the daemon★ (`docs/conventions/settings-ui-conventions.md` rule 6, `components/ui/daemonWait.tsx`): each control is one lock
//   group — a settings control still takes a newer value meanwhile, every other one (a knock row's [Add] and [Ignore],
//   the new-ID-key confirm, each dialog, an entry's Remove — `removal.tsx`) is off while its own send waits. ★Every group joins the wait
//   scope of the panel's host★ (`../SettingsPanelHost.tsx`), and so do the values typed here — what an in-page leave reads.
// ★The new-ID-key confirm, the remove confirm and the add / edit dialogs are modals in the window's top layer★ (ADR-0429 ·
//   ADR-0431 — `Modal.tsx`), one at a time (settings-ui rule 11); a confirm's default answer is Cancel (the shared `components/ui/ConfirmDialog.tsx`).
//   The tab opens the add and edit dialogs through `PcDialogHost` (`PcDialogs.tsx`).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { DisclosureButton } from '../../../components/ui/DisclosureButton'
import { OneCellText } from '../../../components/ui/OneCellText'
import { SettingsField, SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { t, type StringKey } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import type { BandSetting } from '../settingFailures'
import { NOT_SENT, type SettingProblem, type SettingValue } from '../settingSender'
import { useSettingSend, type SettingSend } from '../useSettingSend'
import { cardFieldLabel, type CardKey, type Method } from './cardFields'
import { KnocksSection } from './knocks'
import { OtherPcsSection } from './otherPcs'
import { systemQuestion, useOpenedQuestion } from './openedQuestion'
import { PageBlockContext, useBlocked, usePageBlock, type PageBlock, type WayOut } from './pageBlock'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import { pcNameError } from './pcName'
import {
  CopyButton,
  DialogLine,
  endpointCause,
  endpointWords,
  fieldNotSaved,
  groupId,
  HeldBackText,
  HOLD_MS,
  namesAnotherField,
  NO_REGENERATE,
  NoticeLine,
  notSavedField,
  Outside,
  peerCall,
  ProblemText,
  refusedMethodValue,
  refusedValue,
  Sentence,
  StateWord,
  useHumanAct,
  type ActOn,
  type Done,
  type HoldingField,
  type Notice,
  type PeerOp,
} from './peerUi'
import { PhonesSection } from './phones'
import { PC_REMOVAL } from './removal'
import { AnnouncedName, announcedLine, EmptyRow, ID_COPY, sectionOf, STATE_LINE, useLostFocus } from './rowParts'
import { BusySwitch, SentField, ServerField, SwitchPlace } from './settingControls'

/** Where a notice shows — next to what was acted on. */
type Scope = 'my' | 'key' | 'knocks' | 'phoneKnocks'
type Act = (scope: Scope | null, op: PeerOp, id: string, args: Record<string, unknown> | undefined, on: ActOn) => Promise<Done | null>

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
/**
 * The methods that start with the switch as their own switches show them. Not Local network: the daemon turns it on with the switch, whatever its
 * switch showed (ADR-0548 decision 5).
 */
const AS_SHOWN = METHOD_IDS.filter(id => id !== 'lan')
type Methods = Record<MethodId, SettingSend<Network>>
/** What the switch waits for. */
interface Waited {
  methods: Methods
  name: SettingSend<Network>
}

/**
 * The field that keeps the switch from going on (ADR-0548 decision 3): a method that starts as shown and whose last on or off did not land, so
 * what the screen shows for it is not what the person asked for — unless that failure is in `accepted`; the value of a method that is on, not
 * the daemon's yet; or the Name, not the daemon's yet. `null` = none.
 */
function heldBackBy(waited: Waited, accepted: Accepted): { field: HoldingField; refused: boolean } | null {
  const field = AS_SHOWN.map(id => heldBackField(waited.methods, id, accepted)).find(held => held !== null) ?? heldBackName(waited.name)
  return field === null ? null : { field, refused: isRefused(waited, field) }
}

/** The Name is a value: no second press accepts it (ADR-0548 decision 3). */
function heldBackName(name: SettingSend<Network>): 'lan_name' | null {
  return name.landed('lan_name') ? null : 'lan_name'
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
 * What turns the link on: the Name and everything the screen shows of the methods, so that nothing another window or an agent changed meanwhile
 * starts unseen — each method's switch, and the value of each that is on. `lan` is left out: only then does the daemon turn Local network on
 * (ADR-0548 decision 5).
 */
function turningOn({ methods, name }: Waited): Partial<Network> {
  const patch: Partial<Network> = { enabled: true }
  for (const id of AS_SHOWN) {
    const { on, value }: MethodSpec = METHODS[id]
    const isOn = methods[id].shown(on) === true
    patch[on] = isOn
    if (isOn && value !== undefined) patch[value] = word(value, methods[id].shown(value) ?? '')
  }
  patch.lan_name = word('lan_name', name.shown('lan_name') ?? '')
  return patch
}

/** The page's settings controls, each sending on its own (ADR-0548); `off` = the page is blocked. */
function useNetworkControls(state: PeerState | null, off: boolean) {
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
    off,
  }
  const setting = (id: string, name: () => string): BandSetting => ({ id: `pc.${id}`, name, keptBy: 'daemon' })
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
        console.warn('[pcLink] Local network was not turned on: its page went while it waited')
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
    setting: setting('lan_name', () => t('pcLink.name')),
    refuses: (field, value) => field === 'lan_name' && typeof value === 'string' && pcNameError(value.trim()) !== null,
    send: (patch, superseded) => callAfterTurnOn('lanName', patch, superseded),
    noAnswerLabel: 'pcLink.noAnswerName',
  })
  const methodSetting = (id: MethodId) => setting(id, () => cardFieldLabel(METHODS[id].on))
  const methods: Methods = {
    lan: useSettingSend<Network>({ ...method, setting: methodSetting('lan'), send: sendLan, saidInRow: namesAnotherField }),
    relay: useSettingSend<Network>({ ...method, setting: methodSetting('relay') }),
    direct: useSettingSend<Network>({ ...method, setting: methodSetting('direct') }),
    lookup: useSettingSend<Network>({ ...method, setting: methodSetting('lookup') }),
  }
  // ADR-0548 decision 3: a switch goes on only with what the screen shows of the methods and the Name, once all of it landed. `send` is called with
  //   nothing waiting in between, so nothing can change before it.
  const turnOn = async (which: 'pcs' | 'phones', op: PeerOp, superseded: () => boolean, send: () => Promise<void>) => {
    switchWaits.current[which] = true
    // The values open at the press. One typed after it goes when it is left, as always.
    for (const id of METHOD_IDS) if (methods[id].shown(METHODS[id].on) === true) methods[id].commit(true)
    name.commit(true)
    const sending = () => [...Object.values(methods), name].filter(control => control.sending())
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
    setting: setting('enabled', () => t('pcLink.switch')),
    saidInRow: namesAnotherField,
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
    setting: setting('phone_access', () => t('phones.access')),
    saidInRow: namesAnotherField,
    saved: useMemo(() => (state === null ? null : accessOf(state)), [state]),
    source: state,
    send: (patch, superseded) =>
      patch.phone_access === true ? turnOn('phones', 'phoneAccess', superseded, () => setAccess(true)) : setAccess(false),
    reread: async () => {
      await usePeerStore.getState().read()
      const now = usePeerStore.getState()
      return now.readFailed || now.state === null ? null : accessOf(now.state)
    },
    off,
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
  const block = usePageBlock(state)
  const blocked = block !== null
  const { notices, setNotice, act } = useHumanAct<Scope>(block)
  const [askingKey, setAskingKey] = useState<AskedFrom | null>(null)
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const controls = useNetworkControls(state, blocked)
  // A row's send outlives the row (a push can remove it first): its outcome is shown here while this panel is mounted.
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const panelMounted = useCallback(() => mounted.current, [])
  const switchOff = controls.master.shown('enabled') === false

  // The tab's own read: makes this PC's ID the first time (ADR-0389 d3) and fills a window that missed the pushed state.
  useEffect(() => {
    void usePeerStore.getState().read()
  }, [])

  const page = useRef<HTMLDivElement>(null)
  // The line went with the focus on its button (ui-rules R44). After the commit: a new ID brings its [Copy] with it.
  const lineLost = useRef(false)
  useLayoutEffect(() => {
    if (!lineLost.current) return
    lineLost.current = false
    ;(sectionOf(page, ID_COPY) ?? sectionOf(page, NEW_KEY))?.focus({ preventScroll: true })
  })

  return (
    <PageBlockContext value={block}>
      <div ref={page}>
        <SettingsPage testId="settings-pc-connection">
          {state === null ? (
            <p className="text-muted">{readFailed ? t('peers.readFailed') : t('peers.loading')}</p>
          ) : (
            <>
              <SwitchSection state={state} controls={controls} stale={readFailed} />
              <KnocksSection
                kind="pc"
                state={state}
                page={page}
                act={(...run) => act('knocks', ...run)}
                notice={notices.knocks}
                shownWhile={panelMounted}
                switchOff={switchOff}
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
              <SettingsGroup title={t('pcLink.thisPc')} testId="pc-this" note={notices.my && <NoticeLine notice={notices.my} />}>
                {block !== null && (
                  <StateLine block={block} state={state} onNewKey={() => setAskingKey('line')} onFocusLost={() => (lineLost.current = true)} />
                )}
                <NameRow control={controls.name} known={state.network !== null} effective={state.name} />
                <SettingsRow
                  name={t('pcLink.id')}
                  description={
                    <OneCellText
                      testId={state.id !== null ? 'pc-my-id' : 'pc-no-id'}
                      texts={{
                        id: <Outside mono>{groupId(state.id ?? '0'.repeat(64))}</Outside>,
                        none: t('peers.stateNoIdentity'),
                        unreadable: t('pcLink.idUnreadable'),
                        loading: t('pcLink.idLoading'),
                        unknown: '',
                      }}
                      shown={state.id !== null ? 'id' : (NO_ID.get(state.state) ?? 'unknown')}
                    />
                  }
                  control={<CopyButton testId={ID_COPY} text={state.id} />}
                />
                <NewKeyRow
                  page={page}
                  act={act}
                  notice={notices.key}
                  setNotice={setNotice}
                  block={block}
                  asking={askingKey}
                  setAsking={setAskingKey}
                />
              </SettingsGroup>
              <OtherPcsSection state={state} page={page} openDialog={setDialog} switchOff={switchOff} />
              <NearbySection state={state} page={page} switchOff={switchOff} openDialog={setDialog} />
              <PhonesSection
                state={state}
                page={page}
                openDialog={setDialog}
                access={<PhoneAccessSwitch state={state} controls={controls} />}
                accessNotSaved={controls.accessNotSaved}
              />
              <MethodsSection network={state.network} controls={controls} switchOff={switchOff} />
              <PcDialogHost request={dialog} state={state} page={page} onClose={() => setDialog(null)} />
            </>
          )}
        </SettingsPage>
      </div>
    </PageBlockContext>
  )
}

const NEW_KEY = 'pc-new-key'

/** What the ID row says without an ID, by the daemon's state word: "none yet" only where the daemon knows that. */
const NO_ID: ReadonlyMap<string, 'none' | 'unreadable' | 'loading'> = new Map([
  ['no_identity', 'none'],
  ['adopt_or_fresh', 'none'],
  ['list_refused', 'none'],
  ['key_unreadable', 'unreadable'],
  ['key_transient', 'unreadable'],
  ['unavailable', 'unreadable'],
  ['not_started', 'loading'],
])

const WAY_LABEL = {
  acceptList: 'pcLink.reviewList',
  adopt: 'pcLink.chooseId',
  newKey: 'pcLink.makeNewKey',
} as const satisfies Record<WayOut, StringKey>

/** What blocks the page, with the button that ends it where a person can. */
function StateLine({ block, state, onNewKey, onFocusLost }: { block: PageBlock; state: PeerState; onNewKey: () => void; onFocusLost: () => void }) {
  return (
    <SettingsRow
      testId={STATE_LINE}
      name={
        <span role="alert" style={{ color: 'var(--status-blocked)' }}>
          <StateWord word={block.word} retrying={block.retrying} />
        </span>
      }
      control={block.way !== null && <WayOutButton way={block.way} state={state} onNewKey={onNewKey} onFocusLost={onFocusLost} />}
    />
  )
}

function WayOutButton({ way, state, onNewKey, onFocusLost }: { way: WayOut; state: PeerState; onNewKey: () => void; onFocusLost: () => void }) {
  const button = useLostFocus(onFocusLost)
  const open = useOpenedQuestion(s => s.open)
  // An answer is being applied, or the question is asked again: it comes back with the question.
  const busy = way !== 'newKey' && systemQuestion(state.requests) === undefined
  return (
    <span ref={button}>
      <Button testId="pc-way-out" busy={busy} onClick={way === 'newKey' ? onNewKey : open}>
        {t(WAY_LABEL[way])}
      </Button>
    </span>
  )
}


/** Ends the problem of a switch that is about another field once that field is no longer in the way, so its line does not come back. */
function useDismissSettled({ dismissProblem }: SettingSend<Network>, settled: boolean): void {
  useEffect(() => {
    if (settled) dismissProblem()
  }, [settled]) // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * A switch that lets others link: PCs or phones. ★What holds it back is said as it is now★: the line follows the method or the Name it names, and
 * goes once that has landed or, for a method's value, the method is off. ★It has a way out★: where only an on or off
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
  line,
  help,
  stale,
  state,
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
  line: string
  /** The second line, while there is nothing else to say there. */
  help: string
  /** The page's state may be out of date; `undefined` = this row is not the one that says it. */
  stale?: boolean
  state: PeerState
  /** This row is the one that says what keeps the endpoint down. */
  linkError: boolean
  testId: string
}) {
  const [detail, setDetail] = useState(false)
  const detailButton = useRef<HTMLDivElement>(null)
  const cause = linkError ? endpointCause(state) : null
  const shown = stale ? 'stale' : (cause ?? 'help')
  const unknown = shown === 'unknown'
  // The button to the detail goes with the failure: the focus on it goes to the switch, before the browser drops it.
  useLayoutEffect(() => {
    if (unknown) return
    setDetail(false)
    const row = detailButton.current?.contains(document.activeElement) ? detailButton.current.closest('.ui-settings-row') : null
    row?.querySelector<HTMLElement>('[role="switch"]')?.focus({ preventScroll: true })
  }, [unknown])
  const port = state.endpoint_reason?.port ?? state.network?.port ?? state.network?.listen_port ?? 0
  const failure = (words: string) => (
    <span role="alert" style={{ color: 'var(--status-danger)' }}>
      {words}
    </span>
  )
  const refused = (held: HoldingField) => isRefused({ methods, name }, held)
  const heldField = notSavedField(control.problem?.refusal)
  const heldId = heldField === null ? undefined : METHOD_IDS.find(id => METHODS[id].on === heldField || (METHODS[id] as MethodSpec).value === heldField)
  const heldNow = heldField === 'lan_name' ? heldBackName(name) : heldId === undefined ? null : heldBackField(methods, heldId, accepted)
  // The daemon refused the switch for the stored value of a method that is on: over once that value is another one, or the method off.
  const valueField = refusedMethodValue(control.problem?.refusal)
  const valueId = METHOD_IDS.find(id => valueField !== null && (METHODS[id] as MethodSpec).value === valueField)
  const stored = valueField === null || state.network === null ? null : networkOf(state.network)[valueField]
  const refusedAs = useRef<{ problem: SettingProblem; value: SettingValue } | null>(null)
  if (valueField !== null && control.problem !== null && refusedAs.current?.problem !== control.problem) {
    refusedAs.current = { problem: control.problem, value: stored }
  }
  const corrected = valueId !== undefined && (stored !== refusedAs.current?.value || methods[valueId].shown(METHODS[valueId].on) !== true)
  const settled = heldField !== null ? heldNow === null : corrected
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
      description={
        <>
          <div>{line}</div>
          <OneCellText
            testId={`${testId}-line`}
            texts={{
              help,
              stale: stale === undefined ? '' : <span role="status">{t('pcLink.readFailedStale')}</span>,
              relay: failure(endpointWords('relay', port)),
              address_lookup: failure(endpointWords('address_lookup', port)),
              port: failure(endpointWords('port', port)),
              unknown: (
                // Beside the sentence, so that the place needs no line more for it.
                <div className="flex flex-wrap items-baseline gap-x-2.5">
                  {failure(endpointWords('unknown', port))}
                  <div ref={detailButton} className="flex-none">
                    <DisclosureButton open={detail} className="w-auto whitespace-nowrap" onClick={() => setDetail(o => !o)}>
                      {t('pcLink.details')}
                    </DisclosureButton>
                  </div>
                </div>
              ),
            }}
            shown={shown}
          />
          {unknown && detail && (
            <div data-testid={`${testId}-detail`}>
              <Outside>{state.endpoint_error ?? ''}</Outside>
            </div>
          )}
        </>
      }
      error={
        problem !== null &&
        namesAnotherField(problem) &&
        (heldNow !== null ? (
          <HeldBackText field={heldNow} refused={refused(heldNow)} />
        ) : (
          <ProblemText problem={problem} noAnswer="pcLink.noAnswerSwitch" />
        ))
      }
      control={ids =>
        !known ? (
          <SwitchPlace />
        ) : (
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

function SwitchSection({ state, controls, stale }: { state: PeerState; controls: NetworkControls; stale: boolean }) {
  return (
    <SettingsGroup aria-label={t('pcLink.switch')} testId="pc-switch-section" off={useBlocked()}>
      <LinkSwitch
        control={controls.master}
        field="enabled"
        controls={controls}
        known={state.network !== null}
        title={t('pcLink.switch')}
        line={t('pcLink.switchLine')}
        help={t('pcLink.switchHow')}
        // A failed read (the tab's own, or the one after an action) leaves the last state on screen. Said once, on the row that is always first.
        stale={stale}
        // With only the phones' switch on, the endpoint is theirs and its row says it.
        state={state}
        linkError={!(state.phone_access === true && state.network?.enabled === false)}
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
      line={t('phones.accessLine')}
      help={t('phones.accessExposes')}
      state={state}
      linkError={state.phone_access === true}
      testId="phone-access"
    />
  )
}

/**
 * This PC's name on the same network — the saved `lan_name` (empty = the computer name, `default` to the daemon). ★A name the daemon's name
 * rule refuses (`pcName.ts`) is never sent★: its line shows while the field holds it; a name the daemon still refuses shows its refusal.
 */
function NameRow({ control, known, effective }: { control: NetworkControls['name']; known: boolean; effective: string | null }) {
  const error = known ? nameError(control) : null
  const blocked = useBlocked()
  return (
    <SettingsRow
      off={blocked || !known}
      name={t('pcLink.name')}
      description={
        <OneCellText
          texts={{ hint: <Sentence text={t('pcLink.nameHint', { name: '{name}' })} values={{ name: effective ?? '' }} />, none: '' }}
          shown={effective !== null ? 'hint' : 'none'}
        />
      }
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

function NearbySection({
  state,
  page,
  switchOff,
  openDialog,
}: {
  state: PeerState
  page: RefObject<HTMLElement | null>
  switchOff: boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  const blocked = useBlocked()
  // A row that went with the focus in it (ui-rules R44): to its own row in the list of the other PCs when it was added, else to [Add PC], else — that is
  //   off with the whole group — to the last ⋮ of that list or this PC's ID, which stay usable. No press did it, so the page does not scroll there.
  const lost = useRef<string | null>(null)
  useLayoutEffect(() => {
    const id = lost.current
    if (id === null) return
    lost.current = null
    const more = [...(page.current?.querySelectorAll<HTMLElement>(`[${PC_REMOVAL.row}] [data-testid="${PC_REMOVAL.more}"]`) ?? [])]
    const own = more.find(el => el.closest(`[${PC_REMOVAL.row}]`)?.getAttribute(PC_REMOVAL.row) === id)
    const add = sectionOf(page, PC_REMOVAL.heir)
    ;(own ?? (add?.getAttribute('aria-disabled') === 'true' ? (more[more.length - 1] ?? sectionOf(page, ID_COPY)) : add))?.focus({ preventScroll: true })
  })
  const none = blocked ? 'blocked' : switchOff ? 'switchOff' : state.network?.lan !== true ? 'lanOff' : state.nearby.length === 0 ? 'none' : null
  return (
    <SettingsGroup title={t('pcLink.nearby')} testId="pc-nearby" off={blocked || switchOff}>
      {none !== null ? (
        <EmptyRow>
          <OneCellText
            testId="pc-nearby-none"
            texts={{
              blocked: t('pcLink.nearbyBlocked'),
              switchOff: t('pcLink.nearbySwitchOff'),
              lanOff: t('pcLink.nearbyOff'),
              none: t('pcLink.nearbyNone'),
            }}
            shown={none}
          />
        </EmptyRow>
      ) : (
        state.nearby.map(n => (
          <SettingsRow
            key={n.id}
            data-nearby={n.id}
            name={<NearbyName pc={n} onFocusLost={() => (lost.current = n.id)} />}
            description={
              <>
                {announcedLine(n, end => t('pcLink.nearbyLine', { end }), () => t('pcLink.nearbyLineShort'))}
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

/** The name of a nearby PC, which tells when its row goes with the focus ([`useLostFocus`]). */
function NearbyName({ pc, onFocusLost }: { pc: PeerState['nearby'][number]; onFocusLost: () => void }) {
  return (
    <span ref={useLostFocus(onFocusLost)}>
      <AnnouncedName name={pc.name} id={pc.id} />
    </span>
  )
}

/** One connection method: its switch and, under its line, the value that goes with it — one control (ADR-0548 decision 3). */
function MethodRow({
  id,
  control,
  known,
  off,
  name,
  description,
  error,
  children,
}: {
  id: MethodId
  control: SettingSend<Network>
  /** The daemon's settings are known. */
  known: boolean
  /** Nothing uses the methods now, as neither switch is on, and neither names this one as what holds it back. */
  off: boolean
  name: string
  description: ReactNode
  /** What holds its switch back. A failed change is said elsewhere: of the value under its field, of the switch in a band. */
  error?: ReactNode
  /** The value's field. */
  children?: ReactNode
}) {
  const { on, value }: MethodSpec = METHODS[id]
  // A value typed here and not the daemon's keeps the row usable, or nothing could correct it. So does the focus in its field: what is typed can pass by
  //   the saved value, or the switch go off elsewhere, and a field that turns off no longer sends when it is left.
  const [typing, setTyping] = useState(false)
  const isOff = !known || (off && !typing && (value === undefined || control.landed(value)))
  return (
    <SettingsRow
      data-method={id}
      off={isOff}
      onFocus={e => {
        if (!isOff && e.target instanceof HTMLInputElement) setTyping(true)
      }}
      onBlur={() => setTyping(false)}
      name={name}
      description={description}
      error={error}
      control={ids =>
        !known ? (
          <SwitchPlace />
        ) : (
          <BusySwitch
            control={control}
            checked={control.shown(on) === true}
            labelledBy={ids.nameId}
            describedBy={ids.descriptionId}
            testId={`pc-method-${id}`}
            // On with the value on screen, so the method never starts with a stored one the screen does not show.
            onChange={checked => control.set(checked && value !== undefined ? { [on]: true, [value]: control.shown(value) } : { [on]: checked })}
          />
        )
      }
    >
      {children}
    </SettingsRow>
  )
}

/**
 * The connection methods (ADR-0463 d2: one switched off keeps its value, which can be edited while either switch is on). A change
 * of a method that is on restarts this PC's link. What the Name holds back at Local network is said as it is now, as at the master switch.
 */
function MethodsSection({ network, controls, switchOff }: { network: PeerStateNetwork | null; controls: NetworkControls; switchOff: boolean }) {
  const { methods, name, master, phones } = controls
  const lanHeld = notSavedField(methods.lan.problem?.refusal) !== null
  const phonesOn = phones.shown('phone_access') === true
  const nameHolds = (master.shown('enabled') === true || phonesOn) && !name.landed('lan_name')
  useDismissSettled(methods.lan, lanHeld && !nameHolds)
  const refusedPort = refusedValue(methods.direct.problem, 'port')
  const blocked = useBlocked()
  const unused = switchOff && phones.shown('phone_access') === false
  // What a link switch tells the person to look at under this group must be usable there, though nothing was typed.
  const named = [master, phones].map(({ problem }) => notSavedField(problem?.refusal) ?? refusedMethodValue(problem?.refusal))
  const row = (id: MethodId) => {
    const { on, value }: MethodSpec = METHODS[id]
    return { id, known: network !== null, off: unused && !named.some(field => field !== null && (field === on || field === value)) }
  }
  return (
    <SettingsGroup
      title={t('pcLink.methods')}
      testId="pc-methods"
      off={blocked}
      note={
        <OneCellText
          testId="pc-methods-note"
          texts={{ none: '', note: t('pcLink.methodsNote'), off: t('pcLink.methodsOff') }}
          shown={blocked ? 'none' : unused ? 'off' : 'note'}
        />
      }
    >
      <MethodRow
        {...row('lan')}
        control={methods.lan}
        name={t('pcLink.methodLan')}
        description={t('pcLink.descLan')}
        error={lanHeld && nameHolds && <HeldBackText field="lan_name" refused={isRefused({ methods, name }, 'lan_name')} />}
      />
      <MethodRow
        {...row('relay')}
        control={methods.relay}
        name={t('pcLink.methodRelay')}
        description={
          <>
            <div>{t('pcLink.descRelay')}</div>
            {/* ui-rules R31: nothing tells whether another device is on another network. */}
            <div>{t('pcLink.relayNeeded')}</div>
          </>
        }
      >
        <ServerField control={methods.relay} field="relay" testId="pc-relay-value" />
      </MethodRow>
      <MethodRow {...row('direct')} control={methods.direct} name={t('pcLink.methodDirect')} description={t('pcLink.descDirect')}>
        <SettingsField
          label={t('pcLink.port')}
          help={t('pcLink.portHelp', { port: String(network?.port ?? network?.listen_port ?? '') })}
          error={refusedPort}
          testId="pc-port-value"
        >
          {({ id, helpId }) => (
            <SentField
              control={methods.direct}
              field="port"
              testId="pc-port-value"
              noAnswer="pcLink.noAnswerMethods"
              id={id}
              aria-describedby={helpId}
              inputMode="numeric"
              // Room for a problem that stands under it.
              width={methods.direct.problem === null || refusedPort !== null ? 80 : 290}
              placeholder={network === null ? '' : String(network.listen_port)}
            />
          )}
        </SettingsField>
      </MethodRow>
      <MethodRow
        {...row('lookup')}
        control={methods.lookup}
        name={t('pcLink.methodLookup')}
        description={
          <>
            <div>{t('pcLink.descLookup')}</div>
            <div>{t('pcLink.descLookupExposes')}</div>
          </>
        }
      >
        <ServerField control={methods.lookup} field="address_lookup" testId="pc-lookup-value" />
      </MethodRow>
    </SettingsGroup>
  )
}

/** What opened the confirm of a new key: its row, or the line that says the key cannot be read. */
type AskedFrom = 'row' | 'line'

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
  block,
  asking,
  setAsking,
}: {
  page: RefObject<HTMLElement | null>
  act: Act
  notice: Notice | undefined
  setNotice: (scope: Scope, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) => void
  block: PageBlock | null
  /** Its confirm is open, and what opened it. */
  asking: AskedFrom | null
  setAsking: (from: AskedFrom | null) => void
}) {
  const wait = useDaemonWait()
  // The daemon refuses a new key in this state: the row stays, off.
  const off = block !== null && NO_REGENERATE.has(block.word)
  const from = useRef<AskedFrom>('row')
  if (asking !== null) from.current = asking
  // The line's button goes with the block.
  useDialogReturn(asking !== null, { fallback: () => (from.current === 'line' ? sectionOf(page, ID_COPY) : null) ?? sectionOf(page, NEW_KEY) })
  const close = () => setAsking(null)
  // Asked because the key cannot be read, and that is over: a new one would replace a good key.
  const settled = asking === 'line' && !wait.waiting && block?.way !== 'newKey'
  useLayoutEffect(() => {
    if (settled) setAsking(null)
  }, [settled, setAsking])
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
        off={off}
        name={t('pcLink.newKey')}
        description={t('pcLink.newKeyLine')}
        control={
          <Button testId={NEW_KEY} disabled={wait.waiting} onClick={() => setAsking('row')}>
            {t('pcLink.newKeyButton')}
          </Button>
        }
      >
        {notice && <NoticeLine notice={notice} />}
      </SettingsRow>
      {asking !== null && (
        <ConfirmDialog
          testId={NEW_KEY}
          title={t('pcLink.newKeyTitle')}
          body={t('pcLink.newKeyBody')}
          confirmLabel={t('pcLink.newKeyConfirm')}
          actingOff={off}
          notice={off && <DialogLine notice={undefined} />}
          onAnswer={answer => (answer === 'confirm' ? void make() : close())}
          waiting={{ wait, busyLabel: t('pcLink.makingNewKey') }}
        />
      )}
    </>
  )
}
