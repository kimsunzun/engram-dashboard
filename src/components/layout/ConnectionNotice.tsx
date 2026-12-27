// The connection band (TRD S36 §3-4 · ADR-0350 · ADR-0356 · ADR-0134 decision 4) — ① "not connected", ② "version mismatch", the account band (ADR-0395), the volume band (ADR-0399) or a phone's own bands (`phoneBandView`, ADR-0554).
// ★Why on screen★: a daemon that cannot start because the data folder is not writable reached nowhere in release — no daemon console, no WebView2 release devtools — so the user saw only a causeless 'down'.
// ★The shell decides the band★: this renders `agentClient.connectionBand` as it comes; the start cause (`connectionError`, from the shell's status — ADR-0442) is only ①'s cause text and never raises a band on its own (`bandView`).
// ★"Reconnect" only with `actions` — the main window★ (ADR-0345 · ADR-0356: no stop button on either band): it calls the existing `DaemonControl.start()` — an explicit start the shell runs (ADR-0442), same as the LLM `connection.reconnect` (`connectionCommands`) — no new control surface. Popouts and the spare show the text only. While start runs the button shows the busy label, disabled; afterwards the band follows the shell.
// ★It takes no place of its own★ — the call site puts it on the layer that covers rather than pushes the layout (`NoticeOverlay`; ADR-0277 — ADR-0180 amendment: layout fixed, covered area closable with ✕). That layer covers the top of the canvas below the title bar (T-66).
// ★The ✕ and the closed memory are load-bearing★ — the area the band covers cannot receive clicks. Without the ✕ the covered top of the canvas (slot content · split lines) is blocked while the band holds; without the closed memory the ✕ is powerless — the state surface notifies on every status change, so the same band would redraw at once. The memory is the band kind + the untranslated cause (ADR-0373 — a language switch must not bring a closed band back): a different band or cause shows again, `connected` releases it, and a later recurrence of the same cause is the common case, so closing must not mute it for good.
// ★Not always-on chrome (ADR-0063)★: it draws only when there is a band; with none it is null, so the DOM is empty and the StatusBar ADR-0063 removed is not revived.

import { useEffect, useState } from 'react'

import { agentClient, getDaemonControl } from '../../api/clientFactory'
import { causeText, headText, shownBand, waitingText, type BandView } from '../../api/connectionBand'
import { runAsHuman } from '../../commands/registry'
import { t } from '../../i18n'
import { groupId } from '../../slots/settings/pcLink/peerUi'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import NoticeBand from './NoticeBand'

/** A short loss of the PC on a phone — a walk past a lift — is not worth a band; one that lasts this long is. */
export const RECONNECTING_AFTER_MS = 800

function readStatus() {
  return { state: agentClient.connectionState, band: agentClient.connectionBand, error: agentClient.connectionError }
}

/** What went wrong or needs the person is red; what is on its way, or ends by itself, is not. */
const WAITING = new Set<BandView['kind']>(['no_pc_added', 'connecting', 'reconnecting', 'offline', 'access_off'])

interface BandAction {
  label: string
  busyLabel: string
  run: () => unknown
}

/** The band's one button. A phone's bands that end by themselves, or at the PC, have none. */
function actionOf(view: BandView, phone: boolean): BandAction | null {
  if (!phone) {
    // Nothing failed and a reconnect has nothing to reach.
    if (view.kind === 'no_pc_added') return null
    return { label: t('connection.reconnect'), busyLabel: t('connection.reconnecting'), run: () => getDaemonControl().start() }
  }
  switch (view.kind) {
    case 'no_pc_added':
      return { label: t('pcLink.addPc'), busyLabel: t('pcLink.addPc'), run: () => usePhoneLinkStore.getState().openDialog('add') }
    case 'unreachable':
    case 'link_failed':
      return { label: t('pcLink.tryAgain'), busyLabel: t('pcLink.retrying'), run: () => getDaemonControl().start() }
    case 'not_added':
      // Asking a PC that took this phone off its list is a step of its own: a plain new try would only hear the same answer.
      return view.removed
        ? { label: t('phone.askAgain'), busyLabel: t('phone.askAgain'), run: () => runAsHuman('phoneLink.askAgain') }
        : { label: t('peers.cancel'), busyLabel: t('pcLink.cancelling'), run: () => runAsHuman('phoneLink.removePc') }
    default:
      return null
  }
}

/** `actions` = draw the band's button — the main window only. */
export default function ConnectionNotice({ actions = false }: { actions?: boolean }) {
  const [status, setStatus] = useState(readStatus)
  const [dismissed, setDismissed] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  // The refusal of the band's own button, with the band it was pressed in.
  const [failed, setFailed] = useState<{ key: string; why: string } | null>(null)
  const link = usePhoneLinkStore(s => s.link)
  const saidElsewhere = usePhoneLinkStore(s => s.saying > 0)

  useEffect(
    () =>
      // The state surface also notifies on a band or cause change with the word unchanged (ProtocolClient).
      agentClient.onConnectionStateChange(state => {
        setStatus(readStatus())
        if (state === 'connected') setDismissed(null)
      }),
    [],
  )

  const view = shownBand(status.state, status.band, status.error, link)
  const reconnecting = view?.kind === 'reconnecting'
  const [lasts, setLasts] = useState(false)
  useEffect(() => {
    setLasts(false)
    if (!reconnecting) return
    const timer = setTimeout(() => setLasts(true), RECONNECTING_AFTER_MS)
    return () => clearTimeout(timer)
  }, [reconnecting])

  if (view === null || (reconnecting && !lasts) || (view.kind === 'no_pc_added' && saidElsewhere)) return null
  // `shownBand` builds the object in a fixed field order, so equal views give equal keys. The same band about another PC is a new one.
  const key = JSON.stringify([view, link?.pc?.id])
  if (key === dismissed) return null

  const action = actions ? actionOf(view, link !== null) : null
  const press = async (run: () => unknown): Promise<void> => {
    setBusy(true)
    setFailed(null)
    try {
      await run()
    } catch (err: unknown) {
      // A failed start's cause comes back with the shell's status as `connectionError`, which shows only under a plain ①; under ②, the account
      //   band, the volume band or ① `refused` it is not read and the band itself is the signal.
      console.warn('[ConnectionNotice] reconnect failed:', err)
      // The shell of a phone says nothing more of a change it could not save, and a new try of the PC answers with the band.
      if (view.kind === 'not_added') setFailed({ key, why: err instanceof Error ? err.message : String(err) })
    } finally {
      setBusy(false)
    }
  }

  const how = waitingText(view)
  return (
    <NoticeBand
      severity={WAITING.has(view.kind) || how !== null ? 'warning' : 'danger'}
      role="alert"
      data-band={view.kind}
      action={action === null ? undefined : { label: busy ? action.busyLabel : action.label, busy, onClick: () => void press(action.run) }}
      dismissLabel={t('connection.dismiss')}
      onDismiss={() => setDismissed(key)}
    >
      <span className="font-medium">{headText(view)}</span>
      {view.cause !== null && (
        <>
          {' '}
          <span className="opacity-90 [[data-theme=e-ink]_&]:opacity-100">{causeText(view.cause)}</span>
        </>
      )}
      {how !== null && <div>{how}</div>}
      {view.id != null && (
        <div data-testid="band-phone-id" style={{ fontFamily: 'var(--font-mono, monospace)' }}>
          {groupId(view.id)}
        </div>
      )}
      {failed?.key === key && (
        <div role="status" style={{ color: 'var(--status-danger)' }}>
          {t('phone.problem', { error: failed.why })}
        </div>
      )}
    </NoticeBand>
  )
}
