// The connection band (TRD S36 §3-4 · ADR-0350 · ADR-0356 · ADR-0134 decision 4) — ① "not connected", ② "version mismatch", the account band (ADR-0395), the volume band (ADR-0399) or a phone's own bands (`phoneBandView`, ADR-0554).
// ★Why on screen★: a daemon that cannot start because the data folder is not writable reached nowhere in release — no daemon console, no WebView2 release devtools — so the user saw only a causeless 'down'.
// ★The shell decides the band★: this renders `agentClient.connectionBand` as it comes; the start cause (`connectionError`, from the shell's status — ADR-0442) is only ①'s cause text and never raises a band on its own (`bandView`).
// ★"Reconnect" only with `actions` — the main window★ (ADR-0345 · ADR-0356: no stop button on either band): it calls the existing `DaemonControl.start()` — an explicit start the shell runs (ADR-0442), same as the LLM `connection.reconnect` (`connectionCommands`) — no new control surface. Popouts and the spare show the text only. While start runs the button is off, with the busy label after a second (settings-ui-conventions rule 6; the start carries no deadline of its own); afterwards the band follows the shell.
// ★It takes no place of its own★ — the call site puts it on the layer that covers rather than pushes the layout (`NoticeOverlay`; ADR-0277 — ADR-0180 amendment: layout fixed, covered area closable with ✕). That layer covers the top of the canvas below the title bar (T-66).
// ★The ✕ and the closed memory are load-bearing★ — the area the band covers cannot receive clicks. Without the ✕ the covered top of the canvas (slot content · split lines) is blocked while the band holds; without the closed memory the ✕ is powerless — the state surface notifies on every status change, so the same band would redraw at once. The memory is the band kind + the untranslated cause (ADR-0373 — a language switch must not bring a closed band back): a different band or cause shows again, `connected` releases it, and a later recurrence of the same cause is the common case, so closing must not mute it for good.
// ★Not always-on chrome (ADR-0063)★: it draws only when there is a band; with none it is null, so the DOM is empty and the StatusBar ADR-0063 removed is not revived.

import { useEffect, useState } from 'react'

import { agentClient } from '../../api/clientFactory'
import { causeText, headText, shownBand, waitingText, type BandView } from '../../api/connectionBand'
import { t } from '../../i18n'
import { groupId } from '../../slots/settings/pcLink/peerUi'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import { WaitLabel } from '../ui/daemonWait'
import { bandAction, useBandPress } from './bandAction'
import NoticeBand from './NoticeBand'

/** A short loss of the PC on a phone — a walk past a lift — is not worth a band; one that lasts this long is. */
export const RECONNECTING_AFTER_MS = 800

function readStatus() {
  return { state: agentClient.connectionState, band: agentClient.connectionBand, error: agentClient.connectionError }
}

/** What went wrong or needs the person is red; what is on its way, or ends by itself, is not. */
const WAITING = new Set<BandView['kind']>(['no_pc_added', 'connecting', 'reconnecting', 'offline', 'access_off'])

/** `actions` = draw the band's button — the main window only. */
export default function ConnectionNotice({ actions = false }: { actions?: boolean }) {
  const [status, setStatus] = useState(readStatus)
  const [dismissed, setDismissed] = useState<string | null>(null)
  const link = usePhoneLinkStore(s => s.link)
  const pcSilent = usePhoneLinkStore(s => s.pcSilent)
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

  const view = shownBand(status.state, status.band, status.error, { link, pcSilent })
  // `shownBand` builds the object in a fixed field order, so equal views give equal keys. The same band about another PC is a new one.
  const key = JSON.stringify([view, link?.pc?.id])
  const { wait, refused, press } = useBandPress(key)
  const reconnecting = view?.kind === 'reconnecting'
  const [lasts, setLasts] = useState(false)
  useEffect(() => {
    setLasts(false)
    if (!reconnecting) return
    const timer = setTimeout(() => setLasts(true), RECONNECTING_AFTER_MS)
    return () => clearTimeout(timer)
  }, [reconnecting])

  if (view === null || (reconnecting && !lasts) || (view.kind === 'no_pc_added' && saidElsewhere)) return null
  if (key === dismissed) return null

  const action = actions ? bandAction(view, link !== null) : null
  const how = waitingText(view)
  return (
    <NoticeBand
      severity={WAITING.has(view.kind) || how !== null ? 'warning' : 'danger'}
      role="alert"
      data-band={view.kind}
      action={
        action === null
          ? undefined
          : {
              label: <WaitLabel wait={wait} label={action.label} busyLabel={action.busyLabel} />,
              busy: wait.waiting,
              onClick: () => void press(action),
            }
      }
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
      {refused !== null && (
        <div role="status" style={{ color: 'var(--status-danger)' }}>
          {t('phone.problem', { error: refused })}
        </div>
      )}
    </NoticeBand>
  )
}
