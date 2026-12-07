// ADR-0463 · ADR-0466: the PC connection tab of the settings slot — top to bottom (the approved screen): the switch "Connect with
//   other PCs", ① requests to confirm (only while something waits), ② this PC, ③ other PCs with the accept-new window, ④ PCs nearby and
//   PCs that tried to connect, ⑤ connection methods, ⑥ app connection (coming soon, inert) and the new-ID-key action with its confirm.
// ★It only shows the daemon's peer state and calls `peer.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
//   `runAsHuman` — every behaviour is the daemon's; an agent does the same through the daemon's own `peer.*`, where its trust changes
//   become requests.
// ★The state is `usePeerStore`'s★: this tab reads `peer.list` on mount and every `peers.*` action reads it again; the pushed state
//   arrives only while the shell subscribes (`daemon_client::peer_watch`).
// ★Where the waiting requests show★: agent requests and incoming cards in ① (shown only while one waits or an answered placeholder
//   stays); the system questions (no asking agent, not an incoming card — accept the trusted list, adopt) as a warning line in ②
//   (PRD R5b). Both lists answer like the popup (`peers.approve` / `peers.deny`); the `popup` row flag is not read here. Approving a
//   card is not blocked by unapplied typed values in ② / ⑤: what it starts is the saved values its own text lists (ADR-0394 d6).
// ★Mis-aimed clicks★ (rules in `peerUi.tsx`): the hold key counts the cards and placeholders of both lists, the UI language, the size
//   of the tab and its marked boxes, a scroll of the panel it scrolls in, the window events and this slot's place in the layout. Held:
//   the answer buttons, and every control in its turn-on direction — the switch, a method switch, "Allow new PCs" (ADR-0463 d4,
//   ADR-0466 d5: an agent may only request these). Turning off and "Stop allowing" are never held.
// ★The new-ID-key confirm is a dialog in the window's top layer★ (ADR-0429 · ADR-0431): a portal to the document body, capped at the
//   window with its own scroll; while it is open the rest of the window is inert and the shortcut dispatcher paused. Cancel has the
//   focus; Enter (off the confirm button), Esc and a click on the backdrop cancel; its confirm button is held for HOLD_MS after it opens.
// ★Nothing turns exposure on while a typed value is unconfirmed★: the values edited in place (② name, ⑤ relay URL, port, lookup URL)
//   are drafts held by the tab (`useNetworkDrafts`). While any differs from its saved value, every control that turns exposure on
//   (the switch, a method, "Allow new PCs") is off with one hint line, until the person applies (Save / Apply — only the values on
//   screen) or undoes them; a switch never carries a draft. Turning off stays available. A draft remembers the saved value it started
//   from and goes when that saved value moves (changed elsewhere), so the row shows the new one — no silent revert by a later Apply.
// ★The countdown is local★: `accept_new.closes_in_s` is as of the state received; the line counts down from then and goes at 0:00.
// ★Live actions need the peer link up★ (ADR-0466 d5): "Allow new PCs" is off with the turn-on hint while `endpoint` is not `up`.
// ★Style = variables only (theme-compliant)★ like the other slot contents.

import {
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from 'react'
import { createPortal } from 'react-dom'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { pauseKeybindings } from '../../../commands/keybindings'
import { t } from '../../../i18n'
import { perLanguage } from '../../../i18n/intlLocale'
import { useLanguage } from '../../../i18n/react'
import { useModalLayer } from '../../../components/ui/modalStack'
import { usePeerStore } from '../../../store/peerStore'
import type { SettingsPanelProps } from '../settingsTabs'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import {
  Btn,
  CopyButton,
  groupId,
  heading,
  HOLD_MS,
  idEnd,
  input,
  merged,
  MoveClockContext,
  muted,
  NO_REGENERATE,
  NoticeLine,
  OnlineWord,
  Outside,
  RequestList,
  row,
  section,
  Sentence,
  StateWord,
  useGeometry,
  useHold,
  useHumanAct,
  useRevealNew,
  useSlotPlace,
  type Done,
  type Ghost,
  type MoveClock,
  type Notice,
} from './peerUi'

/** Where a notice shows — next to what was acted on. */
type Scope = 'switch' | 'requests' | 'system' | 'my' | 'pcs' | 'methods' | 'key'
type Act = (scope: Scope | null, id: string, args?: Record<string, unknown>) => Promise<Done>

/** A question Engram raises about the peer state (accept the trusted list, adopt) — no asking agent and not an incoming card. */
function isSystemQuestion(r: PeerStateRequest): boolean {
  return r.agent_id === null && r.kind !== 'incoming'
}

/** `m:ss` of a number of seconds. */
export function clock(seconds: number): string {
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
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

/** The nearest ancestor that scrolls this tab — the settings slot's panel; its scroll moves every button in the tab. */
function scrollParent(el: HTMLElement | null): HTMLElement | null {
  for (let p = el?.parentElement ?? null; p !== null; p = p.parentElement) {
    const style = getComputedStyle(p)
    if (/(auto|scroll)/.test(`${style.overflowY} ${style.overflow}`)) return p
  }
  return null
}

export default function PcConnectionTab({ viewId, slotId }: SettingsPanelProps) {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  const lang = useLanguage()
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const { busy, notices, setNotice, act } = useHumanAct<Scope>()
  const [cardGhosts, setCardGhosts] = useState<Ghost[]>([])
  const [systemGhosts, setSystemGhosts] = useState<Ghost[]>([])
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const root = useRef<HTMLDivElement>(null)
  const scroller = useRef<HTMLElement | null>(null)
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  // Before `useGeometry`'s effect, which listens to the scroller's scroll.
  useLayoutEffect(() => {
    scroller.current = scrollParent(root.current)
  }, [])
  const geometry = useGeometry(root, scroller, moveClock)
  const place = useSlotPlace(viewId, slotId)
  const drafts = useNetworkDrafts(state?.network ?? null, act)
  const dirtyHintId = useId()

  // The tab's own read: makes this PC's ID the first time (ADR-0389 d3) and fills a window that missed the pushed state.
  useEffect(() => {
    void usePeerStore.getState().read()
  }, [])

  const requests = state?.requests ?? []
  const cards = requests.filter(r => !isSystemQuestion(r))
  const system = requests.filter(isSystemQuestion)
  const shown = [...merged(cards, cardGhosts), ...merged(system, systemGhosts)].map(item =>
    'ghost' in item ? `~${item.ghost.id}` : item.request.request,
  )
  const held = useHold(`${lang}|${geometry}|${place}|${shown.join(',')}`, moveClock)
  const requestsRef = useRef<HTMLElement>(null)
  useRevealNew(requestsRef, cards)
  const systemRef = useRef<HTMLDivElement>(null)
  useRevealNew(systemRef, system)

  const run = (id: string, args?: Record<string, unknown>) => act(null, id, args)

  return (
    <MoveClockContext.Provider value={moveClock}>
      <div
        ref={root}
        data-testid="settings-pc-connection"
        style={{ display: 'flex', flexDirection: 'column', color: 'var(--text)', fontSize: 12, overflowWrap: 'anywhere', maxWidth: 720 }}
      >
        {state === null ? (
          <div style={{ ...section, ...muted }}>{readFailed ? t('peers.readFailed') : t('peers.loading')}</div>
        ) : (
          <>
            <SwitchSection state={state} busy={busy} held={held} dirty={drafts.dirty} dirtyHintId={dirtyHintId} act={act} notice={notices.switch} />
            {(cards.length > 0 || cardGhosts.length > 0) && (
              <Section
                sectionRef={requestsRef}
                title={t('pcLink.requests')}
                testId="pc-requests"
                style={{ background: 'color-mix(in srgb, var(--status-blocked) 12%, transparent)' }}
              >
                <RequestList
                  requests={cards}
                  ghosts={cardGhosts}
                  setGhosts={setCardGhosts}
                  held={held}
                  busy={busy}
                  run={run}
                  setNotice={notice => setNotice('requests', notice)}
                />
                <NoticeLine notice={notices.requests} />
              </Section>
            )}
            <Section title={t('pcLink.thisPc')} testId="pc-this">
              {state.state !== 'ready' && (
                <div role="alert" data-peers-geom="">
                  <StateWord word={state.state} />
                </div>
              )}
              {(system.length > 0 || systemGhosts.length > 0) && (
                <div
                  ref={systemRef}
                  role="group"
                  aria-label={t('pcLink.systemQuestions')}
                  data-testid="pc-system-questions"
                  data-peers-geom=""
                  style={{ borderLeft: '3px solid var(--status-blocked)', paddingLeft: 8, margin: '4px 0' }}
                >
                  <RequestList
                    requests={system}
                    ghosts={systemGhosts}
                    setGhosts={setSystemGhosts}
                    held={held}
                    busy={busy}
                    run={run}
                    setNotice={notice => setNotice('system', notice)}
                  />
                  <NoticeLine notice={notices.system} />
                </div>
              )}
              {state.network !== null && <NameRow effective={state.name} busy={busy} drafts={drafts} />}
              <div style={row}>
                <span style={{ ...muted, minWidth: 48 }}>{t('pcLink.id')}</span>
                {state.id !== null ? (
                  <>
                    <span data-testid="pc-my-id">
                      <Outside mono>{groupId(state.id)}</Outside>
                    </span>
                    <CopyButton text={state.id} />
                  </>
                ) : (
                  <span style={muted}>{t('peers.stateNoIdentity')}</span>
                )}
              </div>
              <NoticeLine notice={notices.my} />
            </Section>
            <OtherPcsSection
              state={state}
              busy={busy}
              held={held}
              dirty={drafts.dirty}
              dirtyHintId={dirtyHintId}
              act={act}
              notice={notices.pcs}
              openDialog={setDialog}
            />
            <NearbySection state={state} busy={busy} openDialog={setDialog} />
            {state.network !== null && (
              <MethodsSection
                network={state.network}
                busy={busy}
                held={held}
                drafts={drafts}
                dirtyHintId={dirtyHintId}
                act={act}
                notice={notices.methods}
              />
            )}
            <ComingSoonSection />
            {!NO_REGENERATE.has(state.state) && <NewKeyRow busy={busy} act={act} notice={notices.key} />}
            <PcDialogHost request={dialog} state={state} onClose={() => setDialog(null)} />
          </>
        )}
      </div>
    </MoveClockContext.Provider>
  )
}

/** The values a person edits in place: this PC's name (②) and the three method values (⑤). */
type DraftKey = 'lan_name' | 'relay' | 'port' | 'address_lookup'
const DRAFT_KEYS: DraftKey[] = ['lan_name', 'relay', 'port', 'address_lookup']
type Method = 'lan' | 'relay_on' | 'direct' | 'lookup_on'

/** A saved value as the daemon words it (`default` = the computer name, n0's servers, the build's port). */
function savedWord(network: PeerStateNetwork, key: DraftKey): string {
  switch (key) {
    case 'lan_name':
      return network.lan_name ?? 'default'
    case 'relay':
      return network.relay
    case 'port':
      return network.port === null ? 'default' : String(network.port)
    case 'address_lookup':
      return network.address_lookup
  }
}

/** A row's text as the daemon words it — empty = `default`. */
function word(text: string): string {
  return text.trim() === '' ? 'default' : text.trim()
}

/** What a person typed in a row, and the saved value (daemon words) it was typed over. */
type Draft = { text: string; base: string }

interface NetworkDrafts {
  /** What a row shows: its draft, else its saved value (empty for `default`). */
  text(key: DraftKey): string
  set(key: DraftKey, text: string): void
  /** The row's value as the daemon words it while it differs from the saved one. */
  pending(key: DraftKey): string | undefined
  /** Some typed value differs from its saved one — the controls that turn exposure on wait for Apply or Undo. */
  dirty: boolean
  /**
   * Sends `peers.setNetwork` with the pending values of `keys` — only the values on screen. On success a draft goes if its row still
   * shows the value sent; one typed further during the call stays, over the value sent. On a refusal everything stays and the
   * notice of `scope` says why.
   */
  apply(scope: Scope, keys: DraftKey[]): void
  /** Drops the drafts of `keys` — the rows show their saved values again. */
  undo(keys: DraftKey[]): void
}

function useNetworkDrafts(network: PeerStateNetwork | null, act: Act): NetworkDrafts {
  const [drafts, setDrafts] = useState<Partial<Record<DraftKey, Draft>>>({})
  // The values this tab is sending — a saved value that moves to one of them is this tab's own change, not one made elsewhere.
  const sending = useRef<Partial<Record<DraftKey, string>>>({})
  const settle = (key: DraftKey, sent: string) =>
    setDrafts(d => {
      const draft = d[key]
      if (draft === undefined) return d
      const next = { ...d }
      if (word(draft.text) === sent) delete next[key]
      else next[key] = { text: draft.text, base: sent }
      return next
    })
  // A draft whose saved value moved away from its base was overtaken by a change made elsewhere: it goes, the row shows the new value.
  useEffect(() => {
    if (network === null) return
    for (const key of DRAFT_KEYS) {
      if (sending.current[key] !== undefined && savedWord(network, key) === sending.current[key]) settle(key, sending.current[key]!)
    }
    setDrafts(d => {
      const left = DRAFT_KEYS.filter(k => d[k] !== undefined && d[k]!.base === savedWord(network, k))
      return left.length === Object.keys(d).length ? d : Object.fromEntries(left.map(k => [k, d[k]]))
    })
  }, [network]) // eslint-disable-line react-hooks/exhaustive-deps
  const pending = (key: DraftKey) => {
    const draft = drafts[key]
    if (network === null || draft === undefined) return undefined
    return word(draft.text) !== savedWord(network, key) ? word(draft.text) : undefined
  }
  return {
    text: key => drafts[key]?.text ?? (network === null || savedWord(network, key) === 'default' ? '' : savedWord(network, key)),
    set: (key, text) => {
      if (network === null) return
      setDrafts(d => ({ ...d, [key]: { text, base: d[key]?.base ?? savedWord(network, key) } }))
    },
    pending,
    dirty: DRAFT_KEYS.some(key => pending(key) !== undefined),
    apply: (scope, keys) => {
      const values: Partial<Record<DraftKey, string>> = {}
      for (const key of keys) {
        const value = pending(key)
        if (value !== undefined) values[key] = value
      }
      Object.assign(sending.current, values)
      void act(scope, 'peers.setNetwork', values).then(done => {
        for (const [key, sent] of Object.entries(values) as [DraftKey, string][]) {
          if (sending.current[key] === sent) delete sending.current[key]
          if (done.ok) settle(key, sent)
        }
      })
    },
    undo: keys => setDrafts(d => Object.fromEntries(Object.entries(d).filter(([k]) => !keys.includes(k as DraftKey)))),
  }
}

/** One line under the controls that turn exposure on while a typed value waits — they are off until it is applied or undone. */
function DirtyHint({ id, testId = 'pc-dirty-hint' }: { id: string; testId?: string }) {
  return (
    <div id={id} data-testid={testId} role="note" style={{ color: 'var(--status-blocked)' }}>
      {t('pcLink.dirtyHint')}
    </div>
  )
}

/** ⑥ — app connection, coming soon: dimmed and inert (nothing in it takes focus or a click). */
function ComingSoonSection() {
  const titleId = useId()
  return (
    <section aria-labelledby={titleId} aria-disabled="true" inert data-testid="pc-app-connection" style={{ ...section, opacity: 0.5 }}>
      <h3 id={titleId} style={{ ...heading, display: 'flex', gap: 6, fontSize: 13 }}>
        <span>{t('pcLink.appConnection')}</span>
        <span style={muted}>{t('settings.comingSoon')}</span>
      </h3>
    </section>
  )
}

function Section({
  title,
  testId,
  children,
  sectionRef,
  style,
  actions,
}: {
  title: string
  testId: string
  children: ReactNode
  sectionRef?: RefObject<HTMLElement | null>
  style?: CSSProperties
  /** Buttons at the right of the heading. */
  actions?: ReactNode
}) {
  const titleId = useId()
  return (
    <section ref={sectionRef} aria-labelledby={titleId} data-testid={testId} data-peers-geom="" style={{ ...section, ...style }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 4 }}>
        <h3 id={titleId} style={{ ...heading, margin: 0, flex: 1, fontSize: 13 }}>
          {title}
        </h3>
        {actions}
      </div>
      {children}
    </section>
  )
}

/**
 * An on/off switch — `aria-disabled`, not `disabled`, so a focused switch that becomes unavailable keeps the focus. ★Turning it on is
 * held★ like an answer button: off while `held`, and a press within [`HOLD_MS`] of the last move ([`MoveClock`]) is refused at click
 * time; turning it off never is. The hold counts every move of the tab, the switches' own effects included: a notice line appearing
 * under a switch (an error, an outcome) re-holds every switch for HOLD_MS, so a second turn-on within that second is refused, dimmed.
 */
function Toggle({
  checked,
  labelledBy,
  describedBy,
  off,
  held,
  blocked,
  testId,
  onChange,
}: {
  checked: boolean
  labelledBy: string
  describedBy?: string
  off?: boolean
  held: boolean
  /** A typed value waits for Apply or Undo — turning on is off, turning off is not. */
  blocked: boolean
  testId: string
  onChange: (on: boolean) => void
}) {
  const clock = useContext(MoveClockContext)
  const unavailable = off || (!checked && (held || blocked))
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      aria-disabled={unavailable || undefined}
      data-testid={testId}
      onClick={() => {
        if (unavailable) return
        if (!checked && performance.now() - clock.last < HOLD_MS) return
        onChange(!checked)
      }}
      style={{
        position: 'relative',
        flexShrink: 0,
        width: 28,
        height: 16,
        padding: 0,
        borderRadius: 8,
        border: '1px solid var(--border)',
        background: checked ? 'var(--accent)' : 'var(--bg-secondary)',
        cursor: unavailable ? 'not-allowed' : 'pointer',
        opacity: unavailable ? 0.45 : undefined,
      }}
    >
      <span
        aria-hidden="true"
        style={{ position: 'absolute', top: 1, left: checked ? 13 : 1, width: 12, height: 12, borderRadius: '50%', background: 'var(--text)' }}
      />
    </button>
  )
}

function SwitchSection({
  state,
  busy,
  held,
  dirty,
  dirtyHintId,
  act,
  notice,
}: {
  state: PeerState
  busy: boolean
  held: boolean
  dirty: boolean
  dirtyHintId: string
  act: Act
  notice: Notice | undefined
}) {
  const labelId = useId()
  const lineId = useId()
  return (
    <section aria-labelledby={labelId} data-testid="pc-switch-section" data-peers-geom="" style={section}>
      {state.network !== null && (
        <div style={row}>
          <Toggle
            checked={state.network.enabled}
            labelledBy={labelId}
            describedBy={dirty && !state.network.enabled ? `${lineId} ${dirtyHintId}` : lineId}
            off={busy}
            held={held}
            testId="pc-switch"
            blocked={dirty}
            onChange={on => void act('switch', 'peers.setNetwork', { enabled: on })}
          />
          <strong id={labelId} style={{ fontSize: 13 }}>
            {t('pcLink.switch')}
          </strong>
        </div>
      )}
      <div id={lineId} style={muted}>
        {t('pcLink.switchLine')}
      </div>
      {dirty && <DirtyHint id={dirtyHintId} />}
      {state.endpoint === 'error' && state.endpoint_error !== null && (
        <div role="alert">
          <Sentence text={t('peers.endpointError', { error: '{error}' })} values={{ error: state.endpoint_error }} />
        </div>
      )}
      <NoticeLine notice={notice} />
    </section>
  )
}

/** This PC's name on the same network: the saved `lan_name` (empty = the computer name, `default` to the daemon), saved while it differs. */
function NameRow({ effective, busy, drafts }: { effective: string | null; busy: boolean; drafts: NetworkDrafts }) {
  const inputId = useId()
  const hintId = useId()
  const dirtyId = useId()
  return (
    <>
      <div style={row}>
        <label htmlFor={inputId} style={{ ...muted, minWidth: 48 }}>
          {t('pcLink.name')}
        </label>
        <input
          id={inputId}
          aria-describedby={effective !== null ? hintId : undefined}
          style={{ ...input, flex: '0 1 220px' }}
          value={drafts.text('lan_name')}
          placeholder={effective ?? ''}
          onChange={e => drafts.set('lan_name', e.target.value)}
        />
        {drafts.pending('lan_name') !== undefined && (
          <>
            <Btn testId="pc-name-save" off={busy} onClick={() => drafts.apply('my', ['lan_name'])}>
              {t('peers.save')}
            </Btn>
            <Btn testId="pc-name-undo" off={busy} onClick={() => drafts.undo(['lan_name'])}>
              {t('pcLink.undo')}
            </Btn>
          </>
        )}
      </div>
      {/* Beside its Save / Undo too — the line under the switch can be scrolled out of view. */}
      {drafts.pending('lan_name') !== undefined && <DirtyHint id={dirtyId} testId="pc-dirty-hint-name" />}
      {effective !== null && (
        <div id={hintId} style={{ ...muted, marginLeft: 54 }}>
          <Sentence text={t('pcLink.nameHint', { name: '{name}' })} values={{ name: effective }} />
        </div>
      )}
    </>
  )
}

/** Seconds left in the accept-new window as of now, or `null` while it is closed — counted from the state received, ticking. */
function useWindowLeft(state: PeerState): number | null {
  const { open, closes_in_s } = state.accept_new
  // The moment this state came — `closes_in_s` is as of then.
  const receivedAt = useMemo(() => Date.now(), [state]) // eslint-disable-line react-hooks/exhaustive-deps
  const [, setTick] = useState(0)
  const ticking = open && closes_in_s !== null
  useEffect(() => {
    if (!ticking) return
    const timer = setInterval(() => setTick(n => n + 1), 1000)
    return () => clearInterval(timer)
  }, [ticking, receivedAt])
  if (!ticking) return null
  const left = Math.ceil(closes_in_s - (Date.now() - receivedAt) / 1000)
  return left > 0 ? left : null
}

function OtherPcsSection({
  state,
  busy,
  held,
  dirty,
  dirtyHintId,
  act,
  notice,
  openDialog,
}: {
  state: PeerState
  busy: boolean
  held: boolean
  dirty: boolean
  dirtyHintId: string
  act: Act
  notice: Notice | undefined
  openDialog: (request: PcDialogRequest) => void
}) {
  const up = state.endpoint === 'up'
  const left = useWindowLeft(state)
  const hintId = useId()
  return (
    <Section
      title={t('pcLink.otherPcs')}
      testId="pc-others"
      actions={
        <>
          <Btn
            testId="pc-allow-new"
            guarded
            off={busy || !up || held || dirty}
            describedBy={!up ? hintId : dirty ? dirtyHintId : undefined}
            onClick={() => void act('pcs', 'peers.acceptNew', { open: true })}
          >
            {t('pcLink.allowNew')}
          </Btn>
          <Btn testId="pc-add" off={busy} onClick={() => openDialog({ kind: 'add' })}>
            {t('pcLink.addPc')}
          </Btn>
        </>
      }
    >
      {!up && (
        <div id={hintId} data-testid="pc-turn-on-hint" style={muted}>
          {t('pcLink.turnOnHint')}
        </div>
      )}
      {left !== null && (
        <div data-testid="pc-accept-window" data-peers-geom="" style={row}>
          <span aria-hidden="true" style={{ color: 'var(--status-running)' }}>
            ●
          </span>
          <span>{t('pcLink.receiving', { time: clock(left) })}</span>
          <Btn testId="pc-stop-allowing" off={busy} onClick={() => void act('pcs', 'peers.acceptNew', { open: false })}>
            {t('pcLink.stopAllowing')}
          </Btn>
        </div>
      )}
      {state.pcs.length === 0 && <div style={muted}>{t('pcLink.noPcs')}</div>}
      {state.pcs.map(pc => (
        <PcRow key={pc.id} pc={pc} busy={busy} onEdit={() => openDialog({ kind: 'edit', id: pc.id })} />
      ))}
      <NoticeLine notice={notice} />
    </Section>
  )
}

/** One state for a PC row: the approved words for connected, requested and disconnected, the existing words for the rest. */
function PcState({ pc }: { pc: PeerStatePc }) {
  switch (pc.online) {
    case 'online':
      return <>{t('pcLink.stateConnected')}</>
    case 'refused':
      return <>{t('pcLink.stateRequested')}</>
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

function PcRow({ pc, busy, onEdit }: { pc: PeerStatePc; busy: boolean; onEdit: () => void }) {
  return (
    <div data-pc={pc.id} style={{ padding: '4px 0', borderTop: '1px solid var(--border)' }}>
      <div style={row}>
        <span style={{ flex: 1, minWidth: 0 }}>
          <strong>
            <Outside>{pc.name}</Outside>
          </strong>{' '}
          <span data-online={pc.online} style={muted}>
            <PcState pc={pc} />
          </span>
        </span>
        <Btn testId="pc-edit" off={busy} ariaLabel={t('pcLink.editTitle', { name: pc.name })} onClick={onEdit}>
          {t('pcLink.edit')}
        </Btn>
      </div>
      {pc.warning !== null && (
        <div role="alert">
          <Outside>{pc.warning}</Outside>
        </div>
      )}
    </div>
  )
}

/** A name (when announced) · the ID end — an unauthenticated name never shows without the ID end beside it. */
function NameAndEnd({ name, id }: { name: string | null; id: string }) {
  return (
    <>
      {name !== null && (
        <>
          <Outside>{name}</Outside>
          {' · '}
        </>
      )}
      <Outside mono>{idEnd(id)}</Outside>
    </>
  )
}

function NearbySection({ state, busy, openDialog }: { state: PeerState; busy: boolean; openDialog: (request: PcDialogRequest) => void }) {
  const lan = state.network?.lan === true
  return (
    <Section title={t('pcLink.nearby')} testId="pc-nearby">
      {!lan ? (
        <div style={muted}>{t('pcLink.nearbyOff')}</div>
      ) : state.nearby.length === 0 ? (
        <div style={muted}>{t('pcLink.nearbyNone')}</div>
      ) : (
        state.nearby.map(n => (
          <div key={n.id} data-nearby={n.id} style={row}>
            <span style={{ flex: 1, minWidth: 0 }}>
              <NameAndEnd name={n.name} id={n.id} />
              {n.addresses.length > 0 && (
                <span style={muted}>
                  {' · '}
                  <Outside mono>{n.addresses[0]}</Outside>
                </span>
              )}
            </span>
            <Btn testId="pc-nearby-add" off={busy} onClick={() => openDialog({ kind: 'add', prefill: { id: n.id, name: n.name } })}>
              {t('pcLink.add')}
            </Btn>
          </div>
        ))
      )}
      {state.knocks.length > 0 && (
        <div data-testid="pc-knocks" data-peers-geom="" style={{ marginTop: 8 }}>
          <h4 style={{ ...heading, fontSize: 12 }}>{t('pcLink.knocks')}</h4>
          {state.knocks.map(k => (
            <div key={k.id} data-knock={k.id} style={row}>
              <span style={{ flex: 1, minWidth: 0 }}>
                <NameAndEnd name={k.name} id={k.id} />
                <span style={muted}>
                  {' · '}
                  {t('peers.knockCount', { count: String(k.count) })}
                  {' · '}
                  {t('pcLink.knockLast', { when: ago(k.last_at_ms) })}
                </span>
              </span>
              <Btn testId="pc-knock-add" off={busy} onClick={() => openDialog({ kind: 'add', prefill: { id: k.id, name: k.name } })}>
                {t('pcLink.add')}
              </Btn>
            </div>
          ))}
        </div>
      )}
    </Section>
  )
}

/** One connection method: its switch, its name, its value in the row, and its description always shown below. */
function MethodRow({
  method,
  checked,
  title,
  description,
  off,
  held,
  blocked,
  onToggle,
  children,
}: {
  method: 'lan' | 'relay' | 'direct' | 'lookup'
  checked: boolean
  title: string
  description: string
  off: boolean
  held: boolean
  /** The id of the hint line saying why turning on is off — set while a typed value waits. */
  blocked: string | null
  onToggle: (on: boolean) => void
  children?: ReactNode
}) {
  const titleId = useId()
  const descId = useId()
  return (
    <div data-method={method} style={{ padding: '4px 0' }}>
      <div style={row}>
        <Toggle
          checked={checked}
          labelledBy={titleId}
          describedBy={blocked !== null && !checked ? `${descId} ${blocked}` : descId}
          off={off}
          held={held}
          blocked={blocked !== null}
          testId={`pc-method-${method}`} onChange={onToggle} />
        <span id={titleId}>{title}</span>
        {children}
      </div>
      <div id={descId} data-testid={`pc-method-${method}-description`} style={{ ...muted, marginLeft: 34 }}>
        {description}
      </div>
    </div>
  )
}

/**
 * ⑤ — the four method switches act at once and send only their flag; the values (relay URL, port, lookup URL) are drafts edited in
 * their rows, sent by one Apply or dropped by Undo, both shown while any differs from the saved one. While a typed value waits
 * (`useNetworkDrafts`), turning a method on is off. A method switched off keeps its value (ADR-0463 d2), so the values stay
 * editable whatever the switches say.
 */
function MethodsSection({
  network,
  busy,
  held,
  drafts,
  dirtyHintId,
  act,
  notice,
}: {
  network: PeerStateNetwork
  busy: boolean
  held: boolean
  drafts: NetworkDrafts
  dirtyHintId: string
  act: Act
  notice: Notice | undefined
}) {
  const toggle = (method: Method) => (on: boolean) => void act('methods', 'peers.setNetwork', { [method]: on })
  const values: DraftKey[] = ['relay', 'port', 'address_lookup']
  const applying = values.filter(key => drafts.pending(key) !== undefined)
  // The blocked switches here point to the hint beside Apply / Undo while it shows, else to the one under the switch.
  const dirtyId = useId()
  const blockedBy = !drafts.dirty ? null : applying.length > 0 ? dirtyId : dirtyHintId
  // The port sits where `{n}` is in "Port {n}", so the words keep each language's order.
  const [portBefore, portAfter] = t('pcLink.port', { n: '\0' }).split('\0')
  const urlInput = (label: string, key: DraftKey, testId: string) => (
    <input
      aria-label={label}
      data-testid={testId}
      style={{ ...input, flex: '0 1 260px' }}
      value={drafts.text(key)}
      placeholder={t('pcLink.helperDefault')}
      onChange={e => drafts.set(key, e.target.value)}
    />
  )
  return (
    <Section title={t('pcLink.methods')} testId="pc-methods">
      <MethodRow
        method="lan"
        checked={network.lan}
        title={t('pcLink.methodLan')}
        description={t('pcLink.descLan')}
        off={busy}
        held={held}
        blocked={blockedBy}
        onToggle={toggle('lan')}
      />
      <MethodRow
        method="relay"
        checked={network.relay_on}
        title={t('pcLink.methodRelay')}
        description={t('pcLink.descRelay')}
        off={busy}
        held={held}
        blocked={blockedBy}
        onToggle={toggle('relay_on')}
      >
        {urlInput(t('pcLink.methodRelay'), 'relay', 'pc-relay-value')}
      </MethodRow>
      <MethodRow
        method="direct"
        checked={network.direct}
        title={t('pcLink.methodDirect')}
        description={t('pcLink.descDirect')}
        off={busy}
        held={held}
        blocked={blockedBy}
        onToggle={toggle('direct')}
      >
        <label style={row}>
          {portBefore.trim() !== '' && <span>{portBefore.trim()}</span>}
          <input
            data-testid="pc-port-value"
            inputMode="numeric"
            style={{ ...input, width: 70 }}
            value={drafts.text('port')}
            placeholder={String(network.listen_port)}
            onChange={e => drafts.set('port', e.target.value)}
          />
          {portAfter.trim() !== '' && <span>{portAfter.trim()}</span>}
        </label>
      </MethodRow>
      <MethodRow
        method="lookup"
        checked={network.lookup_on}
        title={t('pcLink.methodLookup')}
        description={t('pcLink.descLookup')}
        off={busy}
        held={held}
        blocked={blockedBy}
        onToggle={toggle('lookup_on')}
      >
        {urlInput(t('pcLink.methodLookup'), 'address_lookup', 'pc-lookup-value')}
      </MethodRow>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.sameRelayNote')}</div>
      {applying.length > 0 && (
        <div style={row}>
          <Btn testId="pc-methods-apply" off={busy} onClick={() => drafts.apply('methods', applying)}>
            {t('peers.apply')}
          </Btn>
          <Btn testId="pc-methods-undo" off={busy} onClick={() => drafts.undo(values)}>
            {t('pcLink.undo')}
          </Btn>
        </div>
      )}
      {applying.length > 0 && <DirtyHint id={dirtyId} testId="pc-dirty-hint-methods" />}
      <NoticeLine notice={notice} />
    </Section>
  )
}

function NewKeyRow({ busy, act, notice }: { busy: boolean; act: Act; notice: Notice | undefined }) {
  const [asking, setAsking] = useState(false)
  const opener = useRef<HTMLDivElement>(null)
  const wasAsking = useRef(false)
  // Back to the button that opened it, not to the page — after the dialog is gone, once the window is no longer inert.
  useEffect(() => {
    if (wasAsking.current && !asking) opener.current?.querySelector<HTMLElement>('[data-testid="pc-new-key"]')?.focus()
    wasAsking.current = asking
  }, [asking])
  const close = () => setAsking(false)
  return (
    <div ref={opener} data-testid="pc-new-key-row" style={{ ...section, borderBottom: 'none', marginTop: 8 }}>
      <Btn testId="pc-new-key" off={busy} onClick={() => setAsking(true)}>
        <span style={{ color: 'var(--status-danger)' }}>{t('pcLink.newKey')}</span>
      </Btn>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.newKeyLine')}</div>
      <NoticeLine notice={notice} />
      {asking && (
        <NewKeyConfirm
          onCancel={close}
          onConfirm={() => {
            close()
            void act('key', 'peers.regenerateKey')
          }}
        />
      )}
    </div>
  )
}

/**
 * The confirm of a new ID key — a modal in the window's top layer (ADR-0429: a portal to the document body, never inside the slot;
 * ADR-0431: capped at the window, scrolling inside). While it is open and on top of the window's modal stack (`useModalLayer`) the
 * rest of the window is `inert` and the shortcut dispatcher
 * is paused (as `RestoreModal`), so no key or click reaches what is behind it. ★A portal's events still bubble up the React tree★
 * (to the slot's `LayoutLeaf`: its click focuses the slot, its right-click opens the slot menu), so the overlay stops them there. ★The default is Cancel★: it has the focus when the
 * dialog opens, and Enter cancels unless the focus is on the confirm button (then the button's own press acts); Esc and a press on the
 * backdrop cancel. The confirm button is held for HOLD_MS after the dialog appears (a double click on "Make a new ID key…" must not
 * land on it). Tab stays inside.
 */
function NewKeyConfirm({ onCancel, onConfirm }: { onCancel: () => void; onConfirm: () => void }) {
  const overlay = useRef<HTMLDivElement>(null)
  const dialog = useRef<HTMLDivElement>(null)
  const cancel = useRef<HTMLButtonElement>(null)
  const titleId = useId()
  const descId = useId()
  const held = useHold('open')
  useModalLayer(overlay)
  // Stops right after commit, before paint — so no key in between reaches a shortcut beneath it.
  useLayoutEffect(() => pauseKeybindings(), [])
  useEffect(() => {
    cancel.current?.focus()
  }, [])
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape' || (e.key === 'Enter' && (e.target as HTMLElement).dataset.testid !== 'pc-new-key-confirm')) {
      e.preventDefault()
      e.stopPropagation()
      onCancel()
      return
    }
    if (e.key !== 'Tab') return
    const items = [...(dialog.current?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
    const first = items[0]
    const last = items[items.length - 1]
    if (document.activeElement === (e.shiftKey ? first : last)) {
      e.preventDefault()
      ;(e.shiftKey ? last : first)?.focus()
    }
  }
  return createPortal(
    <div
      ref={overlay}
      data-testid="pc-new-key-overlay"
      onMouseDown={e => {
        e.stopPropagation()
        // A primary press on the backdrop cancels, and its default (moving the focus to the body — after the opener got it back) is
        //   cancelled; another button does not cancel (a right press would leave its contextmenu to land beneath the closed overlay);
        //   one inside the dialog off a button keeps the focus where it is.
        if (!dialog.current?.contains(e.target as Node)) {
          e.preventDefault()
          if (e.button === 0) onCancel()
        } else if (!(e.target as Element).closest('button')) e.preventDefault()
      }}
      onClick={e => e.stopPropagation()}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={e => e.stopPropagation()}
      onKeyDown={e => e.stopPropagation()}
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 50,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 16,
        boxSizing: 'border-box',
        background: 'rgba(0, 0, 0, 0.55)',
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
      }}
    >
      <div
        ref={dialog}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        onKeyDown={onKeyDown}
        style={{
          maxWidth: 380,
          maxHeight: '100%',
          overflowY: 'auto',
          boxSizing: 'border-box',
          padding: 16,
          borderRadius: 6,
          border: '1px solid var(--border)',
          background: 'var(--bg-secondary)',
          color: 'var(--text)',
          overflowWrap: 'anywhere',
        }}
      >
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {t('pcLink.newKeyTitle')}
        </h2>
        <p id={descId} style={{ margin: '0 0 12px' }}>
          {t('pcLink.newKeyLine')}
        </p>
        <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6 }}>
          <button
            ref={cancel}
            type="button"
            data-testid="pc-new-key-cancel"
            onClick={onCancel}
            style={{ background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 4, padding: '1px 8px', fontSize: 12 }}
          >
            {t('peers.cancel')}
          </button>
          <Btn guarded off={held} testId="pc-new-key-confirm" onClick={onConfirm}>
            <span style={{ color: 'var(--status-danger)' }}>{t('pcLink.newKeyConfirm')}</span>
          </Btn>
        </div>
      </div>
    </div>,
    document.body,
  )
}
