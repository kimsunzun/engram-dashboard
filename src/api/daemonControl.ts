// DaemonControl — the frontend's explicit daemon start/status surface (ADR-0021 §5): the band's 「Reconnect」, the LLM `connection.reconnect` and window.__ENGRAM_DAEMON__ (LLM · cdp.mjs) go through it (§5 LLM-first control). A window's boot never starts the daemon — the app process does at launch (ADR-0442). Daemon-only (ADR-0029): clientFactory always exposes DaemonDaemonControl.
// ADR-0350: no stop method here — the shell owns the one stop path (tray Stop / Quit); the frontend only asks it through `shutdownDaemon` below (the LLM `daemon.stop`). A frontend stop calling client.disconnect() races that path.
// ★ensure/reconnect separation (ADR-0021 invariant)★: only start triggers a spawn; the wsTransport reconnect loop never calls this surface (attach-only). If the daemon is stopped, reconnect cannot attach and the state stays 'down' until the user starts again.

import { invoke } from '@tauri-apps/api/core'

import type { DaemonShutdownReply } from '../../src-tauri/bindings/DaemonShutdownReply'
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

export class DaemonDaemonControl implements DaemonControl {
  private readonly client: AgentClient

  constructor(client: AgentClient) {
    this.client = client
  }

  // ADR-0442: the shell runs the start (its one serialized start) and is the one writer of a failed start's cause — it reaches every window with the connection status (`connectionError`), not from here.
  async start(opts?: { console?: boolean; timeoutMs?: number }): Promise<DaemonInfo> {
    // 1) The shell's one start: attach if a daemon runs, else spawn it. console is a spawn-time parameter (runtime toggle not implemented — M-2).
    const info = await invoke<DaemonInfo>('daemon_start', {
      console: opts?.console ?? false,
      timeoutMs: opts?.timeoutMs ?? null,
    })
    // 2) ★Explicit connect★ (ADR-0021 §1): client.connect → transport.start (closedByUser/attempt reset) — undoes a user close of this window's transport.
    await this.client.connect()
    return info
  }

  status(): Promise<DaemonStatus> {
    return invoke<DaemonStatus>('daemon_status')
  }
}

/**
 * Stops the daemon through the shell's one stop path (`daemon_shutdown` — graceful, then an identity-checked kill; joins a stop already in flight). No confirm: the caller is the LLM `daemon.stop` (TRD S21 trd-3-2-u5 D5).
 * ★Never `client.disconnect()`★ — the shell's link stays open through a stop and reports the next band itself (ADR-0352); a frontend close would leave the window with no band. A stop sets no band and no cause (TRD S21 trd-3-2-u5 U6). A rejection = the command did not run (e.g. no shell client).
 */
export function shutdownDaemon(): Promise<DaemonShutdownReply> {
  return invoke<DaemonShutdownReply>('daemon_shutdown')
}
