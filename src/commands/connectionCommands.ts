// The connection band's actions on the LLM surface (TRD S36 §3-6 · ADR-0350) — `connection.status` and
//   `connection.reconnect` on `window.__engramCmd`. No stop here or anywhere on the LLM surface (ADR-0451).
//
// ★Main window only★: popouts and the spare window show the band text only.
// ★No `help`★ — they stay off the daemon bus: in every state with a band the shell has no daemon link
//   (ADR-0344 d7 · ADR-0345 d5), so a bus call could not reach them.

import type { Band } from '../../src-tauri/bindings/Band'
import type { AgentClient, ConnectionState } from '../api/agentClient'
import { agentClient, getDaemonControl } from '../api/clientFactory'
import { bandText, shownBand } from '../api/connectionBand'
import { t } from '../i18n'
import { usePhoneLinkStore } from '../store/phoneLinkStore'
import { MAIN_WINDOW_LABEL, readWindowLabelFromHash } from '../store/viewStore'
import { register } from './registry'

/** `text` = the sentence the band shows, or null when there is no band. */
export interface ConnectionStatusReply {
  state: ConnectionState
  band: Band | null
  text: string | null
}

export interface ConnectionCommandDeps {
  client: AgentClient
  /** `DaemonControl.start()` — the band's 「Reconnect」. */
  start: () => Promise<unknown>
}

function statusReply(client: AgentClient): ConnectionStatusReply {
  const band = client.connectionBand
  const view = shownBand(client.connectionState, band, client.connectionError, usePhoneLinkStore.getState().link)
  return { state: client.connectionState, band, text: view === null ? null : bandText(view) }
}

export function registerConnectionCommands({ client, start }: ConnectionCommandDeps): void {
  register({
    id: 'connection.status',
    title: () => t('connection.statusCmd'),
    category: 'connection',
    run: (): ConnectionStatusReply => statusReply(client),
  })

  register({
    id: 'connection.reconnect',
    title: () => t('connection.reconnectCmd'),
    category: 'connection',
    // A failure rethrows the start's error rather than replying a status: the band in a status read right after a
    //   failure can still be the one before it — the shell answers before it emits that answer's band.
    run: async (): Promise<ConnectionStatusReply> => {
      await start()
      return statusReply(client)
    },
  })
}

if (readWindowLabelFromHash() === MAIN_WINDOW_LABEL) {
  registerConnectionCommands({
    client: agentClient,
    start: () => getDaemonControl().start(),
  })
}
