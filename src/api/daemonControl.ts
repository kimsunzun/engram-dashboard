// DaemonControl — the frontend's explicit daemon start/status surface (ADR-0021 §5): the band's 「Reconnect」, the LLM `connection.reconnect` and window.__ENGRAM_DAEMON__ (LLM · cdp.mjs) go through it (§5 LLM-first control). A window's boot never starts the daemon — the app process does at launch (ADR-0442). Daemon-only (ADR-0029): clientFactory always exposes DaemonDaemonControl.
// ADR-0350 · ADR-0451: no stop here — the shell owns the one stop path (tray Stop · Quit; agents cannot stop the daemon). A frontend stop calling client.disconnect() races that path.
// ★ensure/reconnect separation (ADR-0021 invariant)★: only start triggers a spawn; the wsTransport reconnect loop never calls this surface (attach-only). If the daemon is stopped, reconnect cannot attach and the state stays 'down' until the user starts again.

import { invoke } from '@tauri-apps/api/core'

import type { StartFailure } from '../../src-tauri/bindings/StartFailure'
import type { VolumeRefusal } from '../../src-tauri/bindings/VolumeRefusal'
import type { AgentClient } from './agentClient'

/** daemon_status Tauri command return (mirror of DaemonStatusDto). */
export interface DaemonStatus {
  alive: boolean
  pid: number | null
  port: number | null
}

/** discover_daemon/daemon_start result (mirrors DaemonInfoDto). Carries no daemon token — the WebView never receives it. */
export interface DaemonInfo {
  pid: number
  host: string
  port: number
  protocol_version: number
}

export interface DaemonControl {
  /** Explicit start (ensure). Attach if already alive, spawn if not. With console=true it comes with a console window (debug). */
  start(opts?: { console?: boolean; timeoutMs?: number }): Promise<DaemonInfo>
  status(): Promise<DaemonStatus>
}

/**
 * A failed `daemon_start` as an `Error`: the shell rejects with a [`StartFailure`] object, which a caller that formats `e.message` or
 * `String(e)` (the LLM `connection.reconnect` reply, `viewCommandBridge`) would otherwise print as `[object Object]`. `message` = the shell's
 * English text; `refusal` = the typed drive refusal (ADR-0399), whose band the shell shows — the cause text is the shell's to keep or drop
 * (ADR-0442), never stored here.
 */
export class DaemonStartError extends Error {
  readonly refusal: VolumeRefusal | null

  constructor(failure: StartFailure) {
    super(failure.message)
    this.name = 'DaemonStartError'
    this.refusal = failure.refusal
  }
}

function isStartFailure(err: unknown): err is StartFailure {
  return typeof err === 'object' && err !== null && typeof (err as { message?: unknown }).message === 'string' && 'refusal' in err
}

export class DaemonDaemonControl implements DaemonControl {
  private readonly client: AgentClient

  constructor(client: AgentClient) {
    this.client = client
  }

  // ADR-0442: the shell runs the start (its one serialized start) and is the one writer of a failed start's cause — it reaches every window with the connection status (`connectionError`), not from here.
  async start(opts?: { console?: boolean; timeoutMs?: number }): Promise<DaemonInfo> {
    // 1) The shell's one start: attach if a daemon runs, else spawn it. console is a spawn-time parameter (runtime toggle not implemented — M-2).
    let info: DaemonInfo
    try {
      info = await invoke<DaemonInfo>('daemon_start', {
        console: opts?.console ?? false,
        timeoutMs: opts?.timeoutMs ?? null,
      })
    } catch (err) {
      // The shell's rejection is a `StartFailure` (`pc/commands/discovery.rs`); anything else (an IPC error string) passes as is.
      throw isStartFailure(err) ? new DaemonStartError(err) : err
    }
    // 2) ★Explicit connect★ (ADR-0021 §1): client.connect → transport.start (closedByUser/attempt reset) — undoes a user close of this window's transport.
    await this.client.connect()
    return info
  }

  status(): Promise<DaemonStatus> {
    return invoke<DaemonStatus>('daemon_status')
  }
}
