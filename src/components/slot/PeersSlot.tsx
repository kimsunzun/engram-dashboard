//! PeersSlot — the PC list slot: the requests waiting for a human (agents' trust changes and the questions Engram raises), this PC's ID
//!   and direct addresses, the paired PCs with their link state, PCs that knocked, the network settings and the regenerate-key button.
//!   ★It only shows the daemon's `peer.list` and calls `peer.*`★ — every behaviour is the daemon's.
//!
//! ★Actions run only on the human path★: each button calls a `humanOnly` command of `commands/peerCommands.ts` through `runAsHuman`
//!   (never `run`, never the bus). While this slot is open in any tab of any window, on screen or not, the daemon routes its approval
//!   questions here instead of the OS dialog (ADR-0410; the shell reports it — `daemon_client::peer_watch`), so a request card shows
//!   what the dialog shows: the daemon's own question text in the UI language (heading and lines — every value, the grouped IDs, what
//!   approving allows).
//! ★Mis-aimed clicks★ — the rules and the pieces that keep them are in `slots/settings/pcLink/peerUi.tsx`; this slot's part:
//!   - the requests sit first, in a section that is always there;
//!   - its hold key counts the cards shown, the UI language, the size of the slot, a section, a card or the scroll content (a row added
//!     or removed anywhere — the state row, a notice), a scroll of the slot, the window resized, coming to the front (`focus` — the
//!     click that activates a window raised by an agent) or becoming visible (`visibilitychange`), and this slot's own place in the
//!     layout (its rectangle in the shell's snapshot — a split ratio pair can move it without resizing it; a layout change renders
//!     this slot in the same commit that moves its leaf);
//!   - regenerate and remove need a second click, not taken within [`HOLD_MS`] of the first.

// ADR-0394

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStatePc } from '../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import type { PeerStateRequest } from '../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import {
  Btn,
  ConfirmBtn,
  CopyButton,
  groupId,
  heading,
  input,
  merged,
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
  MoveClockContext,
} from '../../slots/settings/pcLink/peerUi'
import { usePeerStore } from '../../store/peerStore'
import { ScrollArea } from '../ui/scroll-area'

export { ANSWERED_MS, CONFIRM_MS, groupId, HOLD_MS, useHold } from '../../slots/settings/pcLink/peerUi'

/** Where a notice shows — next to what was acted on. */
type Scope = 'requests' | 'my' | 'pcs' | 'knocks' | 'network'

/** Runs one human-only slot command; its notice shows in `scope` (`null` = the caller shows it). */
type Act = (scope: Scope | null, id: string, args?: Record<string, unknown>) => Promise<Done>

/** `viewId` · `slotId` = where this slot sits (`LayoutLeaf`), to read its own rectangle; without them only the rest of the key holds. */
export default function PeersSlot({ viewId = null, slotId = null }: { viewId?: string | null; slotId?: string | null }) {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  const lang = useLanguage()
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const { busy, notices, setNotice, act } = useHumanAct<Scope>()
  const [ghosts, setGhosts] = useState<Ghost[]>([])
  const root = useRef<HTMLDivElement>(null)
  const viewport = useRef<HTMLDivElement>(null)
  const clock = useRef<MoveClock>({ last: -Infinity }).current
  const geometry = useGeometry(root, viewport, clock)

  // The slot's own read: makes this PC's ID the first time (ADR-0389 d3) and fills a window that missed the broadcasts.
  useEffect(() => {
    void usePeerStore.getState().read()
  }, [])

  // Anything that can move a button under a resting pointer is in the key: the cards shown (incl. answered placeholders, in order),
  //   the language (button and line widths), the boxes' sizes and the window events (`geometry`) and this slot's place.
  const shown = state ? merged(state.requests, ghosts).map(item => ('ghost' in item ? `~${item.ghost.id}` : item.request.request)) : []
  const place = useSlotPlace(viewId, slotId)
  const held = useHold(`${lang}|${geometry}|${place}|${shown.join(',')}`, clock)


  return (
    <MoveClockContext.Provider value={clock}>
      <div
        ref={root}
        data-peers-slot=""
        style={{
          position: 'absolute',
          inset: 0,
          display: 'flex',
          flexDirection: 'column',
          fontFamily: 'var(--font-ui)',
          fontSize: 12,
          color: 'var(--text)',
          // An unbroken run (a long name, an ID) wraps instead of widening the scroll content past the slot's right edge.
          overflowWrap: 'anywhere',
        }}
      >
        <ScrollArea ref={viewport} style={{ flex: 1, minHeight: 0 }}>
          {state === null ? (
            <div style={{ ...section, ...muted }}>{readFailed ? t('peers.readFailed') : t('peers.loading')}</div>
          ) : (
            <>
              {/* First and always present, so the first request does not push other rows under the pointer. */}
              <RequestsSection
                requests={state.requests}
                ghosts={ghosts}
                setGhosts={setGhosts}
                held={held}
                busy={busy}
                act={act}
                notice={notices.requests}
                setNotice={notice => setNotice('requests', notice)}
              />
              {state.state !== 'ready' && (
                <div role="alert" style={section} data-peers-geom="">
                  <StateWord word={state.state} />
                </div>
              )}
              <MySection state={state} held={held} busy={busy} act={act} notice={notices.my} />
              <PcsSection pcs={state.pcs} held={held} busy={busy} act={act} notice={notices.pcs} />
              {state.knocks.length > 0 && <KnocksSection state={state} busy={busy} act={act} notice={notices.knocks} />}
              {/* Keyed by the settings, so a change from elsewhere resets the draft fields. */}
              {state.network !== null && (
                <NetworkSection key={JSON.stringify(state.network)} state={state} busy={busy} act={act} notice={notices.network} />
              )}
            </>
          )}
        </ScrollArea>
      </div>
    </MoveClockContext.Provider>
  )
}

function MySection({
  state,
  held,
  busy,
  act,
  notice,
}: {
  state: PeerState
  held: boolean
  busy: boolean
  act: Act
  notice: Notice | undefined
}) {
  return (
    <div style={section} data-peers-geom="">
      <div style={heading}>{t('peers.myId')}</div>
      {state.id !== null ? (
        <div style={row}>
          <span data-testid="peers-my-id">
            <Outside mono>{groupId(state.id)}</Outside>
          </span>
          <CopyButton text={state.id} />
        </div>
      ) : (
        <div style={muted}>{t('peers.stateNoIdentity')}</div>
      )}
      <div style={muted}>{t('peers.myIdHint')}</div>
      <div style={{ ...heading, marginTop: 6 }}>{t('peers.myAddresses')}</div>
      {state.addresses.length === 0 ? (
        <div style={muted}>{t('peers.noAddresses')}</div>
      ) : (
        state.addresses.map(address => (
          <div key={address} style={row}>
            <Outside mono>{address}</Outside>
            <CopyButton text={address} />
          </div>
        ))
      )}
      {state.endpoint === 'error' && state.endpoint_error !== null && (
        <div role="alert">
          <Sentence text={t('peers.endpointError', { error: '{error}' })} values={{ error: state.endpoint_error }} />
        </div>
      )}
      {!NO_REGENERATE.has(state.state) && (
        <div style={{ ...row, marginTop: 6 }}>
          <ConfirmBtn
            testId="peers-regenerate"
            off={busy || held}
            warning={t('peers.regenerateConfirm')}
            onConfirm={() => void act('my', 'peers.regenerateKey')}
          >
            {t('peers.regenerate')}
          </ConfirmBtn>
        </div>
      )}
      <NoticeLine notice={notice} />
    </div>
  )
}

function RequestsSection({
  requests,
  ghosts,
  setGhosts,
  held,
  busy,
  act,
  notice,
  setNotice,
}: {
  requests: PeerStateRequest[]
  ghosts: Ghost[]
  setGhosts: (update: (ghosts: Ghost[]) => Ghost[]) => void
  held: boolean
  busy: boolean
  act: Act
  notice: Notice | undefined
  setNotice: (notice: Notice | undefined) => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  // A request this slot has not shown before → bring the section into view (the attention cue beside the count badge).
  useRevealNew(ref, requests)
  return (
    <div ref={ref} style={section} data-testid="peers-requests" data-peers-geom="" data-waiting={requests.length}>
      <div style={heading}>
        {t('peers.requests')}
        {requests.length > 0 && (
          <span data-testid="peers-requests-count" style={{ marginLeft: 6, border: '1px solid var(--border)', borderRadius: 8, padding: '0 6px' }}>
            {t('peers.requestsWaiting', { count: String(requests.length) })}
          </span>
        )}
      </div>
      {merged(requests, ghosts).length === 0 && <div style={muted}>{t('peers.noRequests')}</div>}
      <RequestList
        requests={requests}
        ghosts={ghosts}
        setGhosts={setGhosts}
        held={held}
        busy={busy}
        run={(id, args) => act(null, id, args)}
        setNotice={setNotice}
      />
      <NoticeLine notice={notice} />
    </div>
  )
}

function PcsSection({
  pcs,
  held,
  busy,
  act,
  notice,
}: {
  pcs: PeerStatePc[]
  held: boolean
  busy: boolean
  act: Act
  notice: Notice | undefined
}) {
  const [adding, setAdding] = useState(false)
  return (
    <div style={section} data-peers-geom="">
      <div style={heading}>{t('peers.pcs')}</div>
      {pcs.length === 0 && <div style={muted}>{t('peers.noPcs')}</div>}
      {pcs.map(pc => (
        <PcRow key={pc.id} pc={pc} held={held} busy={busy} act={act} />
      ))}
      {adding ? (
        <AddForm scope="pcs" busy={busy} act={act} onDone={() => setAdding(false)} />
      ) : (
        <div style={row}>
          <Btn testId="peers-add" off={busy} onClick={() => setAdding(true)}>
            {t('peers.add')}
          </Btn>
        </div>
      )}
      <NoticeLine notice={notice} />
    </div>
  )
}

function PcRow({ pc, held, busy, act }: { pc: PeerStatePc; held: boolean; busy: boolean; act: Act }) {
  const [editing, setEditing] = useState<'name' | 'address' | null>(null)
  const [draft, setDraft] = useState('')
  const start = (what: 'name' | 'address') => {
    setEditing(what)
    setDraft(what === 'name' ? pc.name : (pc.address ?? ''))
  }
  // The edit stays open with what was typed until the daemon applies it — a refusal loses nothing.
  const save = async () => {
    const done =
      editing === 'name'
        ? await act('pcs', 'peers.rename', { id: pc.id, name: draft })
        : await act('pcs', 'peers.setAddress', { id: pc.id, address: draft })
    if (done.ok) setEditing(null)
  }
  return (
    <div data-pc={pc.id} style={{ padding: '4px 0' }}>
      <div style={row}>
        <strong>
          <Outside>{pc.name}</Outside>
        </strong>
        <span data-online={pc.online}>
          <OnlineWord word={pc.online} />
        </span>
        {pc.address !== null && (
          <span style={muted}>
            <Outside mono>{pc.address}</Outside>
          </span>
        )}
      </div>
      <div style={muted}>
        <Outside mono>{groupId(pc.id)}</Outside>
      </div>
      {pc.online === 'refused' && <div style={muted}>{t('peers.refusedHint')}</div>}
      {pc.online === 'version_mismatch' && <div style={muted}>{t('peers.versionHint')}</div>}
      {pc.warning !== null && (
        <div role="alert">
          <Outside>{pc.warning}</Outside>
        </div>
      )}
      {editing !== null ? (
        <div style={row}>
          <input
            style={input}
            aria-label={editing === 'name' ? t('peers.name') : t('peers.address')}
            placeholder={editing === 'address' ? t('peers.addressPlaceholder') : undefined}
            value={draft}
            onChange={e => setDraft(e.target.value)}
          />
          <Btn off={busy} testId="peers-edit-save" onClick={() => void save()}>
            {t('peers.save')}
          </Btn>
          <Btn onClick={() => setEditing(null)}>{t('peers.cancel')}</Btn>
        </div>
      ) : (
        <div style={row}>
          <Btn off={busy} onClick={() => start('name')}>
            {t('peers.rename')}
          </Btn>
          <Btn off={busy} onClick={() => start('address')}>
            {t('peers.editAddress')}
          </Btn>
          <ConfirmBtn
            off={busy || held}
            testId="peers-remove"
            warning={<Sentence text={t('peers.removeConfirm', { name: '{name}' })} values={{ name: pc.name }} />}
            onConfirm={() => void act('pcs', 'peers.remove', { id: pc.id })}
          >
            {t('peers.remove')}
          </ConfirmBtn>
        </div>
      )}
    </div>
  )
}

function AddForm({
  scope,
  busy,
  act,
  onDone,
  initialId,
}: {
  scope: Scope
  busy: boolean
  act: Act
  onDone: () => void
  initialId?: string
}) {
  const [id, setId] = useState(initialId ?? '')
  const [name, setName] = useState('')
  const [address, setAddress] = useState('')
  return (
    <div data-testid="peers-add-form">
      {initialId !== undefined && <div role="note">{t('peers.knockConfirm')}</div>}
      <div style={row}>
        <input style={{ ...input, flex: 2 }} aria-label={t('peers.id')} placeholder={t('peers.id')} value={id} onChange={e => setId(e.target.value)} />
        <input style={{ ...input, flex: 1 }} aria-label={t('peers.name')} placeholder={t('peers.name')} value={name} onChange={e => setName(e.target.value)} />
        <input
          style={{ ...input, flex: 1 }}
          aria-label={t('peers.address')}
          placeholder={t('peers.addressPlaceholder')}
          value={address}
          onChange={e => setAddress(e.target.value)}
        />
      </div>
      <div style={row}>
        <Btn
          testId="peers-add-save"
          off={busy || id.trim() === '' || name.trim() === ''}
          onClick={() => {
            // The form stays with what was typed until the daemon applies it — a refusal loses nothing.
            void act(scope, 'peers.add', { id, name, address }).then(done => {
              if (done.ok) onDone()
            })
          }}
        >
          {t('peers.save')}
        </Btn>
        <Btn onClick={onDone}>{t('peers.cancel')}</Btn>
      </div>
    </div>
  )
}

function KnocksSection({ state, busy, act, notice }: { state: PeerState; busy: boolean; act: Act; notice: Notice | undefined }) {
  const [adding, setAdding] = useState<string | null>(null)
  return (
    <div style={section}>
      <div style={heading}>{t('peers.knocks')}</div>
      {state.knocks.map(k => (
        <div key={k.id} data-knock={k.id} style={{ padding: '2px 0' }}>
          <div style={{ wordBreak: 'break-all' }}>
            <Outside mono>{groupId(k.id)}</Outside>
          </div>
          <div style={row}>
            <span style={muted}>{t('peers.knockCount', { count: String(k.count) })}</span>
            <Btn off={busy} onClick={() => setAdding(k.id)}>
              {t('peers.knockAdd')}
            </Btn>
          </div>
          {adding === k.id && <AddForm scope="knocks" busy={busy} act={act} initialId={k.id} onDone={() => setAdding(null)} />}
        </div>
      ))}
      <NoticeLine notice={notice} />
    </div>
  )
}

function NetworkSection({ state, busy, act, notice }: { state: PeerState; busy: boolean; act: Act; notice: Notice | undefined }) {
  const network = state.network!
  const [port, setPort] = useState(network.port === null ? '' : String(network.port))
  const [relay, setRelay] = useState(network.relay)
  const [lookup, setLookup] = useState(network.address_lookup)
  const [lan, setLan] = useState(network.lan)
  return (
    <div style={section} data-testid="peers-network">
      <div style={heading}>{t('peers.network')}</div>
      <div style={row}>
        <label>
          {t('peers.port')}{' '}
          <input
            style={{ ...input, width: 90 }}
            value={port}
            placeholder={t('peers.portDefault', { port: String(network.listen_port) })}
            onChange={e => setPort(e.target.value)}
          />
        </label>
      </div>
      <div style={row}>
        <label>
          {t('peers.relay')} <input style={input} value={relay} placeholder={t('peers.helperHint')} onChange={e => setRelay(e.target.value)} />
        </label>
      </div>
      <div style={row}>
        <label>
          {t('peers.addressLookup')}{' '}
          <input style={input} value={lookup} placeholder={t('peers.helperHint')} onChange={e => setLookup(e.target.value)} />
        </label>
      </div>
      <div style={row}>
        <label>
          <input type="checkbox" checked={lan} onChange={e => setLan(e.target.checked)} /> {t('peers.mdns')}
        </label>
      </div>
      <div style={row}>
        <Btn
          off={busy}
          onClick={() =>
            void act('network', 'peers.setNetwork', {
              port: port.trim() === '' ? 'default' : port,
              relay,
              address_lookup: lookup,
              lan,
            })
          }
        >
          {t('peers.apply')}
        </Btn>
      </div>
      <NoticeLine notice={notice} />
    </div>
  )
}
