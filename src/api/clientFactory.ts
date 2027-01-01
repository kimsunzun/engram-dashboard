// AgentClient factory — daemon-only single path (ADR-0029). However many windows there are, the daemon sees one Rust DaemonClient connection (ADR-0036); the frontend receives broadcasts via Rust app.emit and sends commands via invoke.
// §5 LLM-first control: the control surface (AgentClient · DaemonControl) is exposed on window so cdp.mjs eval / a (future) backend-side LLM calls the same entry points as a human click (temporary path, until the real command bus).

import type { AgentClient } from './agentClient'
import { type DaemonControl, DaemonDaemonControl } from './daemonControl'
import { ProtocolClient } from './protocolClient'
import { TauriTransport } from './tauriTransport'
import { agentForWindow } from './windowAgent'
import { useTerminalStore } from '../store/terminalStore'
import { retryAsync } from '../util/retryInvoke'

/** Whatever its letter case: the daemon reads an id in either. */
const isTerminal = (id: string): boolean => useTerminalStore.getState().terminals.some(terminal => terminal.id === id.toLowerCase())

let instance: AgentClient | null = null
let transportInstance: TauriTransport | null = null
let daemonControlInstance: DaemonControl | null = null

// ★TauriTransport needs an async init (listener registration) — the singleton initialization is guarded with async.
let initPromise: Promise<void> | null = null

/** The single AgentClient instance. Components · stores · the (future) LLM all go through it. */
export function getAgentClient(): AgentClient {
  if (!instance) {
    const transport = new TauriTransport()
    transportInstance = transport
    instance = new ProtocolClient(transport)
    daemonControlInstance = new DaemonDaemonControl(instance)
    ;(window as unknown as { __ENGRAM_AGENT__?: AgentClient }).__ENGRAM_AGENT__ = agentForWindow(instance, isTerminal)
    // Expose daemon control (start/status) the same way — the LLM and cdp drive the same handle as boot.
    ;(window as unknown as { __ENGRAM_DAEMON__?: DaemonControl }).__ENGRAM_DAEMON__ =
      daemonControlInstance
    // ★Register the TauriTransport Tauri event listeners (async)★: events arriving before registration may be lost, but registration ends with a pull of the shell's status (`TauriTransport.init`) and the boot attach follows (`attachDaemonAtBoot`). Until registration completes the connection state is 'down', so ProtocolClient sends nothing (ensureReady rejects).
    // ★Retry safety★: on partial failure registerListeners() inside init() cleans up what it registered and throws (unlisten emptied), so the next attempt re-registers from scratch — no double-listener risk (the ADR-0102 pattern on the init path).
    initPromise = retryAsync(() => transport.init(), {
      onRetry: (err, attempt) => {
        console.warn(`[clientFactory] retrying TauriTransport listener registration #${attempt}:`, err)
      },
    }).catch((e: unknown) => {
      console.error('[clientFactory] TauriTransport listener registration finally failed — events cannot be received:', e)
    })
  }
  return instance
}

/** Wait for TauriTransport initialization (listener registration and the status pull) to finish. `attachDaemonAtBoot` waits for it. */
export async function waitForTransportInit(): Promise<void> {
  getAgentClient() // Guarantees singleton creation.
  if (initPromise) await initPromise
}

export function getDaemonControl(): DaemonControl {
  if (!daemonControlInstance) getAgentClient() // Ensures both are initialized together.
  return daemonControlInstance!
}

/**
 * A window's boot: attach to the daemon the shell's link follows, and pull its status — never a start (ADR-0442: the app process starts the
 * daemon at launch; a window never starts it on its own). One attempt (`daemon_ensure`): with no daemon the shell's link keeps retrying (not
 * on a phone that no PC was added to) and its status reaches this window by event; a failure is logged and swallowed so it does not block boot.
 */
export async function attachDaemonAtBoot(): Promise<void> {
  await waitForTransportInit()
  try {
    await transportInstance?.ensureReady()
  } catch (err) {
    console.warn('[clientFactory] boot attach found no daemon:', err)
  }
}

/** Module-load-time singleton (most components import this). */
export const agentClient = getAgentClient()
