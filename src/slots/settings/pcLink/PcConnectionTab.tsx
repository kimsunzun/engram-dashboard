// ADR-0463 · ADR-0506: the PC connection tab of the settings slot — top to bottom (the approved screen): the switch "Connect with
//   other PCs", ① requests to confirm (only while something waits or it holds a line), ② this PC, ③ other PCs, ④ PCs nearby and
//   PCs that tried to connect, ⑤ connection methods, ⑥ app connection (coming soon, inert) and the new-ID-key action with its confirm.
// ★It only shows the daemon's peer state and calls `peer.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
//   `runAsHuman` — every behaviour is the daemon's; an agent does the same through the daemon's own `peer.*`, where its trust changes
//   become requests.
// ★The state is `usePeerStore`'s★: this tab reads `peer.list` on mount and every `peers.*` action reads it again; the pushed state
//   arrives only while the shell subscribes (`daemon_client::peer_watch`).
// ★Where the waiting requests show★: agent requests in ① (shown only while one waits, an answered placeholder
//   stays or it holds an answer's line); the system questions (no asking agent — accept the trusted list, adopt) as a warning line in ②
//   (PRD R5b), kept the same way. A line kept there goes when an answer is sent, or when a request not listed before shows in that list while the request the line
//   is about is gone. Both lists answer like the popup (`peers.approve` / `peers.deny`); the `popup` row flag is not read here. Approving a
//   card is not blocked by unapplied typed values in ② / ⑤: what it starts is the saved values its own text lists (ADR-0394 d6).
// ★Mis-aimed clicks★ (rules in `peerUi.tsx`): the hold key counts the cards and placeholders of both lists, the UI language, the size
//   of the tab and its marked boxes, a scroll of the panel it scrolls in, the window events and this slot's place in the layout. Held:
//   the answer buttons, and every control in its turn-on direction — the switch, a method switch (ADR-0463 d4: an agent may only
//   request these). Turning off is never held.
// ★Waiting for the daemon★ (`docs/reference/settings-ui-conventions.md` rule 6, `components/ui/daemonWait.tsx`): each of these is
//   one lock group, off only while its own send waits — a request's answers, a knock row's [Add] and [Ignore], the switch, the
//   new-ID-key confirm. Nothing else on the page is held by them. The methods and the name hold nothing while they send.
// ★The new-ID-key confirm and the add / edit dialogs are modals in the window's top layer★ (ADR-0429 · ADR-0431 — `Modal.tsx`); the
//   confirm's default answer is Cancel and its confirm button waits out the hold (`ConfirmDialog`). The tab opens the add and edit
//   dialogs through `PcDialogHost` (`PcDialogs.tsx`).
// ★Nothing turns exposure on while a typed value is unconfirmed★: the values edited in place (② name, ⑤ relay URL, port, lookup URL)
//   are drafts held by the tab (`useNetworkDrafts`). While any differs from its saved value, every control that turns exposure on
//   (the switch, a method) is off with one hint line, until the person applies (Save / Apply — only the values on
//   screen) or undoes them; a switch never carries a draft. Turning off stays available. A draft remembers the saved value it started
//   from and goes when that saved value moves (changed elsewhere), so the row shows the new one — no silent revert by a later Apply.
// ★Style = variables only (theme-compliant)★ like the other slot contents.

import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { useDaemonWait, WaitLabel, WaitSpinner } from '../../../components/ui/daemonWait'
import { t } from '../../../i18n'
import { perLanguage } from '../../../i18n/intlLocale'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import type { SettingsPanelProps } from '../settingsTabs'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import { ConfirmDialog } from './ConfirmDialog'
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
  type ActOn,
  type Done,
  type Ghost,
  type MoveClock,
  type Notice,
} from './peerUi'

/** Where a notice shows — next to what was acted on. */
type Scope = 'switch' | 'requests' | 'system' | 'my' | 'methods' | 'key' | 'knocks'
type Act = (scope: Scope | null, id: string, args?: Record<string, unknown>, on?: ActOn) => Promise<Done | null>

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
  const { notices, setNotice, act } = useHumanAct<Scope>()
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

  const requests = state?.requests ?? []
  const cards = requests.filter(r => !isSystemQuestion(r))
  const system = requests.filter(isSystemQuestion)
  const shown = [...merged(cards, cardGhosts), ...merged(system, systemGhosts)].map(item =>
    'ghost' in item ? `~${item.ghost.id}` : item.request.request,
  )
  // The stale-read line comes and goes above every section, so it moves the guarded controls too.
  const held = useHold(`${lang}|${geometry}|${place}|${readFailed}|${shown.join(',')}`, moveClock)
  const requestsRef = useRef<HTMLElement>(null)
  useRevealNew(requestsRef, cards)
  // The request each section's line is about — set with the line by `RequestList`.
  const lineAbout = useRef<{ requests?: string; system?: string }>({})
  useClearOnNew(cards, () => lineAbout.current.requests, () => setNotice('requests', undefined))
  const systemRef = useRef<HTMLDivElement>(null)
  useRevealNew(systemRef, system)
  useClearOnNew(system, () => lineAbout.current.system, () => setNotice('system', undefined))

  const run = (id: string, args: Record<string, unknown>, on: ActOn) => act(null, id, args, on)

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
            {/* A failed read (the tab's own, or the one after an action) leaves the last state on screen — say it may be stale. */}
            {readFailed && (
              <div role="status" data-testid="pc-read-failed" style={{ ...section, ...muted }}>
                {t('pcLink.readFailedStale')}
              </div>
            )}
            <SwitchSection state={state} held={held} dirty={drafts.dirty} dirtyHintId={dirtyHintId} act={act} notice={notices.switch} />
            {/* Kept while its line is set: the card a failed answer belongs to may already be gone (the daemon consumes a request first). */}
            {(cards.length > 0 || cardGhosts.length > 0 || notices.requests !== undefined) && (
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
                  shownWhile={panelMounted}
                  run={run}
                  setNotice={(notice, request) => {
                    lineAbout.current.requests = request
                    setNotice('requests', notice)
                  }}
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
              {(system.length > 0 || systemGhosts.length > 0 || notices.system !== undefined) && (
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
                    shownWhile={panelMounted}
                    run={run}
                    setNotice={(notice, request) => {
                      lineAbout.current.system = request
                      setNotice('system', notice)
                    }}
                  />
                  <NoticeLine notice={notices.system} />
                </div>
              )}
              {state.network !== null && <NameRow effective={state.name} drafts={drafts} />}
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
            <OtherPcsSection state={state} openDialog={setDialog} />
            <NearbySection state={state} act={act} notice={notices.knocks} shownWhile={panelMounted} openDialog={setDialog} />
            {state.network !== null && (
              <MethodsSection
                network={state.network}
                held={held}
                drafts={drafts}
                dirtyHintId={dirtyHintId}
                act={act}
                notice={notices.methods}
              />
            )}
            <ComingSoonSection />
            {!NO_REGENERATE.has(state.state) && <NewKeyRow act={act} notice={notices.key} setNotice={setNotice} />}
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
          if (done?.outcome === 'ok') settle(key, sent)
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
  busy,
  held,
  blocked,
  testId,
  onChange,
}: {
  checked: boolean
  labelledBy: string
  describedBy?: string
  off?: boolean
  /** Its own send waits for the daemon — told apart from plain off in the accessibility tree. */
  busy?: boolean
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
      aria-busy={busy || undefined}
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
  held,
  dirty,
  dirtyHintId,
  act,
  notice,
}: {
  state: PeerState
  held: boolean
  dirty: boolean
  dirtyHintId: string
  act: Act
  notice: Notice | undefined
}) {
  const labelId = useId()
  const lineId = useId()
  const wait = useDaemonWait()
  return (
    <section aria-labelledby={labelId} data-testid="pc-switch-section" data-peers-geom="" style={section}>
      {state.network !== null && (
        <div style={row}>
          <Toggle
            checked={state.network.enabled}
            labelledBy={labelId}
            describedBy={dirty && !state.network.enabled ? `${lineId} ${dirtyHintId}` : lineId}
            off={wait.waiting}
            busy={wait.waiting}
            held={held}
            testId="pc-switch"
            blocked={dirty}
            onChange={on => void act('switch', 'peers.setNetwork', { enabled: on }, { wait, noAnswer: 'pcLink.noAnswerSwitch' })}
          />
          <strong id={labelId} style={{ fontSize: 13 }}>
            {t('pcLink.switch')}
          </strong>
          {/* A switch's label does not change while it waits — the spinner beside it says so. */}
          {wait.showing && <WaitSpinner />}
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
function NameRow({ effective, drafts }: { effective: string | null; drafts: NetworkDrafts }) {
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
            <Btn testId="pc-name-save" onClick={() => drafts.apply('my', ['lan_name'])}>
              {t('peers.save')}
            </Btn>
            <Btn testId="pc-name-undo" onClick={() => drafts.undo(['lan_name'])}>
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

function OtherPcsSection({ state, openDialog }: { state: PeerState; openDialog: (request: PcDialogRequest) => void }) {
  const up = state.endpoint === 'up'
  return (
    <Section
      title={t('pcLink.otherPcs')}
      testId="pc-others"
      actions={
        <Btn testId="pc-add" onClick={() => openDialog({ kind: 'add' })}>
          {t('pcLink.addPc')}
        </Btn>
      }
    >
      {!up && (
        <div data-testid="pc-turn-on-hint" style={muted}>
          {t('pcLink.turnOnHint')}
        </div>
      )}
      {state.pcs.length === 0 && <div style={muted}>{t('pcLink.noPcs')}</div>}
      {state.pcs.map(pc => (
        <PcRow key={pc.id} pc={pc} onEdit={() => openDialog({ kind: 'edit', id: pc.id })} />
      ))}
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

function PcRow({ pc, onEdit }: { pc: PeerStatePc; onEdit: () => void }) {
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
        <Btn testId="pc-edit" ariaLabel={t('pcLink.editTitle', { name: pc.name })} onClick={onEdit}>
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

function NearbySection({
  state,
  act,
  notice,
  shownWhile,
  openDialog,
}: {
  state: PeerState
  act: Act
  /** What the last [Ignore] came to — below the rows, so it stays when its row has gone. */
  notice: Notice | undefined
  /** While the panel showing `notice` is mounted — a knock row's run outlives the row ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  const lan = state.network?.lan === true
  // A knock row that goes with the focus in it (ignored, added, evicted) hands the focus on instead of dropping it to the page: the
  //   [Ignore] of the nearest row still listed — the first after it in the old order, else the nearest before — else the section's
  //   first button, else its heading (focusable only until it loses the focus).
  const sectionRef = useRef<HTMLElement>(null)
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
  useLayoutEffect(() => {
    const before = shownOrder.current
    shownOrder.current = state.knocks.map(k => k.id)
    const gone = lost.current
    const box = sectionRef.current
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
  return (
    <Section title={t('pcLink.nearby')} testId="pc-nearby" sectionRef={sectionRef}>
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
            <Btn testId="pc-nearby-add" onClick={() => openDialog({ kind: 'add', prefill: { id: n.id, name: n.name } })}>
              {t('pcLink.add')}
            </Btn>
          </div>
        ))
      )}
      {state.knocks.length > 0 && (
        <div data-testid="pc-knocks" data-peers-geom="" style={{ marginTop: 8 }}>
          <h4 style={{ ...heading, fontSize: 12 }}>{t('pcLink.knocks')}</h4>
          {state.knocks.map(k => (
            <KnockRow
              key={k.id}
              knock={k}
              onFocusLost={() => (lost.current = k.id)}
              addresses={state.nearby.find(n => n.id === k.id)?.addresses ?? []}
              act={act}
              shownWhile={shownWhile}
              openDialog={openDialog}
            />
          ))}
        </div>
      )}
      <NoticeLine notice={notice} />
    </Section>
  )
}

/**
 * A PC that tried to connect: its announced name and the addresses heard for the same ID on the same network — both unauthenticated, so
 * shown only beside the ID end (ADR-0465 d4). [Add] prefills the add dialog with the ID and the name as its editable label, never an
 * address. Its [Add] and [Ignore] are one lock group; the outcome shows below the rows (the row goes with the push that answers an
 * ignore), so the run outlives the row in the panel's wait scope.
 */
function KnockRow({
  knock: k,
  onFocusLost,
  addresses,
  act,
  shownWhile,
  openDialog,
}: {
  knock: PeerState['knocks'][number]
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
  addresses: string[]
  act: Act
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  const wait = useDaemonWait({ shownWhile })
  const rowRef = useRef<HTMLDivElement>(null)
  const lost = useRef(onFocusLost)
  lost.current = onFocusLost
  // A layout cleanup runs while the row is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const el = rowRef.current
    return () => {
      if (el?.contains(document.activeElement)) lost.current()
    }
  }, [])
  return (
    <div ref={rowRef} data-knock={k.id} style={row}>
      <span style={{ flex: 1, minWidth: 0 }}>
        <NameAndEnd name={k.name} id={k.id} />
        <span style={muted}>
          {addresses.map(address => (
            <span key={address}>
              {' · '}
              <Outside mono>{address}</Outside>
            </span>
          ))}
          {' · '}
          {t('peers.knockCount', { count: String(k.count) })}
          {' · '}
          {t('pcLink.knockLast', { when: ago(k.last_at_ms) })}
        </span>
      </span>
      <Btn testId="pc-knock-add" off={wait.waiting} onClick={() => openDialog({ kind: 'add', prefill: { id: k.id, name: k.name } })}>
        {t('pcLink.add')}
      </Btn>
      <Btn
        testId="pc-knock-ignore"
        off={wait.waiting}
        onClick={() =>
          void act('knocks', 'peers.ignore', { id: k.id }, { wait, noAnswer: 'pcLink.noAnswerIgnore', notFound: 'pcLink.ignoreGone' })
        }
      >
        <WaitLabel wait={wait} label={t('pcLink.ignore')} busyLabel={t('pcLink.ignoring')} />
      </Btn>
    </div>
  )
}

/** One connection method: its switch, its name, its value in the row, and its description always shown below. */
function MethodRow({
  method,
  checked,
  title,
  description,
  held,
  blocked,
  onToggle,
  children,
}: {
  method: 'lan' | 'relay' | 'direct' | 'lookup'
  checked: boolean
  title: string
  description: string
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
  held,
  drafts,
  dirtyHintId,
  act,
  notice,
}: {
  network: PeerStateNetwork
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
        held={held}
        blocked={blockedBy}
        onToggle={toggle('lan')}
      />
      <MethodRow
        method="relay"
        checked={network.relay_on}
        title={t('pcLink.methodRelay')}
        description={t('pcLink.descRelay')}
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
        held={held}
        blocked={blockedBy}
        onToggle={toggle('lookup_on')}
      >
        {urlInput(t('pcLink.methodLookup'), 'address_lookup', 'pc-lookup-value')}
      </MethodRow>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.sameRelayNote')}</div>
      {applying.length > 0 && (
        <div style={row}>
          <Btn testId="pc-methods-apply" onClick={() => drafts.apply('methods', applying)}>
            {t('peers.apply')}
          </Btn>
          <Btn testId="pc-methods-undo" onClick={() => drafts.undo(values)}>
            {t('pcLink.undo')}
          </Btn>
        </div>
      )}
      {applying.length > 0 && <DirtyHint id={dirtyId} testId="pc-dirty-hint-methods" />}
      <NoticeLine notice={notice} />
    </Section>
  )
}

/**
 * The new-ID-key action. ★Its wait lives here, not in the confirm★, so the outcome shows when the confirm was cancelled meanwhile. The
 * confirm stays open while the key is made and closes on the outcome. A new key per call (not a repeat that does nothing), so after no
 * answer the confirm is not opened again by itself: the line goes to This PC, whose ID row the next push corrects.
 */
function NewKeyRow({
  act,
  notice,
  setNotice,
}: {
  act: Act
  notice: Notice | undefined
  setNotice: (scope: Scope, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) => void
}) {
  const wait = useDaemonWait()
  const [asking, setAsking] = useState(false)
  const opener = useRef<HTMLDivElement>(null)
  const wasAsking = useRef(false)
  // Back to the button that opened it, not to the page — after the dialog is gone, once the window is no longer inert.
  useEffect(() => {
    if (wasAsking.current && !asking) opener.current?.querySelector<HTMLElement>('[data-testid="pc-new-key"]')?.focus()
    wasAsking.current = asking
  }, [asking])
  const close = () => setAsking(false)
  const make = async () => {
    const done = await act(null, 'peers.regenerateKey', undefined, {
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
    <div ref={opener} data-testid="pc-new-key-row" style={{ ...section, borderBottom: 'none', marginTop: 8 }}>
      <Btn testId="pc-new-key" off={wait.waiting} onClick={() => setAsking(true)}>
        <span style={{ color: 'var(--status-danger)' }}>{t('pcLink.newKey')}</span>
      </Btn>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.newKeyLine')}</div>
      <NoticeLine notice={notice} />
      {asking && (
        <ConfirmDialog
          testId="pc-new-key"
          title={t('pcLink.newKeyTitle')}
          line={t('pcLink.newKeyLine')}
          confirmLabel={t('pcLink.newKeyConfirm')}
          onCancel={close}
          onConfirm={() => void make()}
          waiting={{ wait, busyLabel: t('pcLink.makingNewKey') }}
        />
      )}
    </div>
  )
}
