// The PC connection tab as a phone has it (ADR-0552), in the PC page's parts and order: the PC it uses, This phone, Connection methods — all kept by the phone's
//   own shell (`store/phoneLinkStore.ts`), so they work with no PC connected — and, read from that PC, its other PCs.
// ★What only the PC may do is not here★ (ADR-0553): the PC's switches, its identity and letting anyone in. Its other PCs can be renamed and removed, as the
//   daemon lets a phone do.
// Each setting is sent on its own by the rules of every settings control (ADR-0548).

import { useEffect, useMemo, useRef, useState, type RefObject } from 'react'

import type { PhoneLinkMethods } from '../../../../src-tauri/bindings/PhoneLinkMethods'
import type { PhoneLinkPc } from '../../../../src-tauri/bindings/PhoneLinkPc'
import type { PhoneLinkState } from '../../../../src-tauri/bindings/PhoneLinkState'
import { agentClient } from '../../../api/clientFactory'
import { causeText, headText, shownBand, type BandView } from '../../../api/connectionBand'
import { runAsHuman } from '../../../commands/registry'
import { askNowAction, useBandPress, type BandAction } from '../../../components/layout/bandAction'
import { Button } from '../../../components/ui/Button'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait, WaitLabel, type DaemonWait } from '../../../components/ui/daemonWait'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { copyText } from '../../../lib/copyText'
import { usePeerStore } from '../../../store/peerStore'
import { usePhoneLinkStore } from '../../../store/phoneLinkStore'
import { OtherPcsSection } from '../pcLink/otherPcs'
import { PcDialogHost, type PcDialogRequest } from '../pcLink/PcDialogs'
import { CopyButton, groupId, NoticeLine, Outside, peerCall, ProblemText, Sentence, type Notice } from '../pcLink/peerUi'
import { sectionOf, StateDot, useLostFocus } from '../pcLink/rowParts'
import { BusySwitch, SentField } from '../pcLink/settingControls'
import type { SettingValue } from '../settingSender'
import { useSettingSend } from '../useSettingSend'
import { useSaysNoPc } from './NoPcAdded'

export default function PhoneConnectionTab() {
  useLanguage()
  const link = usePhoneLinkStore(s => s.link)
  const page = useRef<HTMLDivElement>(null)
  return (
    <div ref={page}>
      <SettingsPage testId="settings-phone-connection">
        {link !== null && (
          <>
            {/* What is asked or opened about one PC goes with it: the key makes both sections new for another one. */}
            <PcSection key={`pc:${link.pc?.id}`} link={link} page={page} />
            <ThisPhoneSection link={link} page={page} />
            <MethodsSection methods={link.methods} />
            {link.pc !== null && <PcsOfThePc key={`others:${link.pc.id}`} pc={link.pc} page={page} />}
          </>
        )}
      </SettingsPage>
    </div>
  )
}

/** The PC the phone uses: its state in the words of the band with the band's button for asking it again — a closed band must not take that along —, and ⋮. */
function PcSection({ link, page }: { link: PhoneLinkState; page: RefObject<HTMLElement | null> }) {
  const [line, setLine] = useState<Notice | undefined>(undefined)
  const [asking, setAsking] = useState(false)
  const { pc } = link
  const view = usePcView(link)
  const { wait, refused, press } = useBandPress(JSON.stringify(view))
  const askNow = view === null ? null : askNowAction(view)
  useSaysNoPc(pc === null)
  const add = () => usePhoneLinkStore.getState().openDialog('add')
  return (
    <SettingsGroup
      title={t('phone.pc')}
      testId="phone-pc"
      action={
        pc === null && (
          <Button testId="phone-pc-add" onClick={add}>
            {t('pcLink.addPc')}
          </Button>
        )
      }
      note={<NoticeLine notice={line} />}
    >
      {pc === null ? (
        <SettingsRow name={<span className="text-muted">{t('phone.noPcAdded')}</span>} />
      ) : (
        <SettingsRow
          testId="phone-pc-row"
          name={<Outside>{pc.name}</Outside>}
          description={<PcState view={view} />}
          error={
            (link.id_changed || refused !== null) && (
              <>
                {link.id_changed && <Sentence text={t('phone.idChanged', { pc: '{pc}' })} values={{ pc: pc.name }} />}
                {refused !== null && (
                  <div role="status">
                    <Sentence text={t('phone.problem', { error: '{error}' })} values={{ error: refused }} />
                  </div>
                )}
              </>
            )
          }
          control={
            <>
              {askNow !== null && (
                <AskNowButton action={askNow} wait={wait} press={press} onFocusLost={() => sectionOf(page, 'phone-pc-more')?.focus()} />
              )}
              <RowMenu
                testId="phone-pc-more"
                label={t('ui.moreActionsFor', { name: pc.name })}
                markerPrefix="phone-pc-menu"
                items={[
                  { id: 'edit', label: t('pcLink.edit'), onSelect: () => usePhoneLinkStore.getState().openDialog('edit') },
                  {
                    id: 'copy-id',
                    label: t('pcLink.copyId'),
                    onSelect: () => void copyText(pc.id, 'phoneLink').then(ok => setLine(ok ? undefined : { kind: 'line', key: 'pcLink.copyFailed' })),
                  },
                  { id: 'remove', label: t('pcLink.removeItem'), danger: true, separatorBefore: true, onSelect: () => setAsking(true) },
                ]}
              />
            </>
          }
        />
      )}
      {asking && pc !== null && <RemovePc pc={pc} page={page} onClose={() => setAsking(false)} />}
    </SettingsGroup>
  )
}

/** `onFocusLost`: a press that worked takes the button away, and the focus must not drop to the page. */
function AskNowButton({ action, wait, press, onFocusLost }: { action: BandAction; wait: DaemonWait; press: (action: BandAction) => Promise<void>; onFocusLost: () => void }) {
  const inRow = useLostFocus(onFocusLost)
  return (
    <span ref={inRow}>
      <Button testId="phone-pc-ask" disabled={wait.waiting} aria-busy={wait.waiting || undefined} onClick={() => void press(action)}>
        <WaitLabel wait={wait} label={action.label} busyLabel={action.busyLabel} />
      </Button>
    </span>
  )
}

function useConnection() {
  const read = () => ({ state: agentClient.connectionState, band: agentClient.connectionBand, error: agentClient.connectionError })
  const [connection, setConnection] = useState(read)
  useEffect(() => agentClient.onConnectionStateChange(() => setConnection(read())), [])
  return connection
}

function usePcView(link: PhoneLinkState): BandView | null {
  const { state, band, error } = useConnection()
  const pcSilent = usePhoneLinkStore(s => s.pcSilent)
  return shownBand(state, band, error, { link, pcSilent })
}

function PcState({ view }: { view: BandView | null }) {
  const online = view === null ? 'online' : view.kind === 'not_added' || view.kind === 'access_off' || view.kind === 'other_version' ? 'refused' : 'offline'
  return (
    <>
      <StateDot online={online} />
      <span data-online={online}>
        {view === null ? t('pcLink.stateConnected') : headText(view)}
        {view !== null && view.cause !== null && (
          <>
            {' '}
            <Outside>{causeText(view.cause)}</Outside>
          </>
        )}
      </span>
    </>
  )
}

function RemovePc({ pc, page, onClose }: { pc: PhoneLinkPc; page: RefObject<HTMLElement | null>; onClose: () => void }) {
  const wait = useDaemonWait()
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const remove = async () => {
    const result = await wait.run(() => {
      setNotice(undefined)
      return peerCall('remove', () => runAsHuman('phoneLink.removePc'))
    })
    if ('ok' in result) {
      onClose()
      // Its row is gone, and with it the ⋮ that had the focus.
      requestAnimationFrame(() => sectionOf(page, 'phone-pc-add')?.focus())
    } else if ('failed' in result) setNotice(result.failed)
  }
  return (
    <ConfirmDialog
      testId="phone-pc-remove"
      title={<Sentence text={t('pcLink.removeTitle', { name: '{name}' })} values={{ name: pc.name }} />}
      body={t('phone.removePcBody')}
      confirmLabel={t('peers.remove')}
      danger
      notice={notice && <NoticeLine notice={notice} />}
      onAnswer={answer => (answer === 'confirm' ? void remove() : onClose())}
      waiting={{ wait, busyLabel: t('pcLink.removing') }}
    />
  )
}

function ThisPhoneSection({ link, page }: { link: PhoneLinkState; page: RefObject<HTMLElement | null> }) {
  return (
    <SettingsGroup title={t('phone.thisPhone')} testId="phone-this">
      {link.problem !== null && (
        <SettingsRow
          testId="phone-problem"
          name={
            <span role="alert" style={{ color: 'var(--status-blocked)' }}>
              <Sentence text={t('phone.problem', { error: '{error}' })} values={{ error: link.problem }} />
            </span>
          }
        />
      )}
      <SettingsRow
        name={t('pcLink.id')}
        description={
          link.id === null ? (
            t('phone.noId')
          ) : (
            <span data-testid="phone-my-id">
              <Outside mono>{groupId(link.id)}</Outside>
            </span>
          )
        }
        control={link.id !== null && <CopyButton text={link.id} />}
      />
      <NewIdRow page={page} />
    </SettingsGroup>
  )
}

/** A new ID, also the way out when the key cannot be read. */
function NewIdRow({ page }: { page: RefObject<HTMLElement | null> }) {
  const wait = useDaemonWait()
  const [asking, setAsking] = useState(false)
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const wasAsking = useRef(false)
  // Back to the button that opened it — after the dialog is gone, once the window is no longer inert.
  useEffect(() => {
    if (wasAsking.current && !asking) sectionOf(page, 'phone-new-id')?.focus()
    wasAsking.current = asking
  }, [asking]) // eslint-disable-line react-hooks/exhaustive-deps
  const make = async () => {
    const result = await wait.run(() => {
      setNotice(undefined)
      return peerCall('newKey', () => runAsHuman('phoneLink.newId'))
    })
    if ('busy' in result) return
    setAsking(false)
    if ('failed' in result) setNotice(result.failed)
  }
  return (
    <>
      <SettingsRow
        name={t('pcLink.newKey')}
        description={t('phone.newIdLine')}
        control={
          <Button danger testId="phone-new-id" disabled={wait.waiting} onClick={() => setAsking(true)}>
            {t('pcLink.newKeyButton')}
          </Button>
        }
      >
        {notice && <NoticeLine notice={notice} />}
      </SettingsRow>
      {asking && (
        <ConfirmDialog
          testId="phone-new-id"
          title={t('pcLink.newKeyTitle')}
          body={t('phone.newIdBody')}
          confirmLabel={t('pcLink.newKeyConfirm')}
          danger
          onAnswer={answer => (answer === 'confirm' ? void make() : setAsking(false))}
          waiting={{ wait, busyLabel: t('pcLink.makingNewKey') }}
        />
      )}
    </>
  )
}

/** The methods as the page shows them — the default relay as an empty field, as on the PC. */
type Methods = { lan: boolean; relay_on: boolean; relay: string }
const methodsOf = (m: PhoneLinkMethods): Methods => ({ lan: m.lan, relay_on: m.relay_on, relay: m.relay === 'default' ? '' : m.relay })
const TYPED = ['relay'] as const
const word = (_field: string, value: SettingValue): SettingValue =>
  typeof value !== 'string' ? value : value.trim() === '' ? 'default' : value.trim()

function MethodsSection({ methods }: { methods: PhoneLinkMethods }) {
  const options = {
    saved: useMemo(() => methodsOf(methods), [methods]),
    source: methods,
    typed: TYPED,
    word,
    send: async (patch: Partial<Methods>) => {
      await peerCall('methods', () => runAsHuman('phoneLink.setMethods', patch))
    },
    noAnswerLabel: 'pcLink.noAnswerMethods',
  } as const
  const lan = useSettingSend<Methods>(options)
  const relay = useSettingSend<Methods>(options)
  return (
    <SettingsGroup title={t('pcLink.methods')} testId="phone-methods" note={t('phone.methodsNote')}>
      <SettingsRow
        name={t('pcLink.methodLan')}
        description={t('phone.descLan')}
        error={lan.problem !== null && <ProblemText problem={lan.problem} noAnswer="pcLink.noAnswerMethods" />}
        control={ids => (
          <BusySwitch
            control={lan}
            checked={lan.shown('lan') === true}
            labelledBy={ids.nameId}
            describedBy={ids.descriptionId}
            testId="phone-method-lan"
            onChange={on => lan.set({ lan: on })}
          />
        )}
      />
      <SettingsRow
        name={t('pcLink.methodRelay')}
        description={t('phone.descRelay')}
        // A problem of the address is under its field.
        error={
          relay.problem !== null && !relay.problem.fields.includes('relay') && <ProblemText problem={relay.problem} noAnswer="pcLink.noAnswerMethods" />
        }
        control={ids => (
          <BusySwitch
            control={relay}
            checked={relay.shown('relay_on') === true}
            labelledBy={ids.nameId}
            describedBy={ids.descriptionId}
            testId="phone-method-relay"
            // With the address on screen, so it never starts with a stored one the screen does not show.
            onChange={on => relay.set(on ? { relay_on: true, relay: relay.shown('relay') ?? '' } : { relay_on: false })}
          />
        )}
      >
        {ids => (
          <SentField
            control={relay}
            field="relay"
            testId="phone-relay-value"
            noAnswer="pcLink.noAnswerMethods"
            aria-labelledby={ids.nameId}
            width={290}
            placeholder={t('pcLink.helperDefault')}
          />
        )}
      </SettingsRow>
    </SettingsGroup>
  )
}

/** The other PCs of the PC in use, read from it; what was read stays while the connection is down. */
function PcsOfThePc({ pc, page }: { pc: PhoneLinkPc; page: RefObject<HTMLElement | null> }) {
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const connected = useConnection().state === 'connected'
  useEffect(() => {
    if (connected) void usePeerStore.getState().read()
  }, [connected])
  const title = <Sentence text={t('phone.otherPcs', { pc: '{pc}' })} values={{ pc: pc.name }} />
  if (state === null) {
    return (
      <SettingsGroup title={title} testId="pc-others">
        <SettingsRow name={<span className="text-muted">{!connected ? t('phone.otherPcsLater') : readFailed ? t('peers.readFailed') : t('peers.loading')}</span>} />
      </SettingsGroup>
    )
  }
  return (
    <>
      {readFailed && (
        <p role="status" data-testid="pc-read-failed" className="mb-3 text-muted">
          {t('pcLink.readFailedStale')}
        </p>
      )}
      <OtherPcsSection state={state} page={page} openDialog={setDialog} readFrom={title} />
      <PcDialogHost request={dialog} state={state} onClose={() => setDialog(null)} />
    </>
  )
}
