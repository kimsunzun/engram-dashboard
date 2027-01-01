// The factory creates the singleton (agentClient) at module load → isolate each case with vi.resetModules and then
// a dynamic import. @tauri-apps/api/core is mocked (invoke is not called at instantiation time).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async () => undefined),
  Channel: class {
    onmessage: unknown = null
  },
}))
/** Listener registration that succeeds — only the boot-attach cases use it (`vi.doMock` before the import). */
function mockTauriEvents(): void {
  vi.doMock('@tauri-apps/api/event', () => ({
    listen: vi.fn(async () => () => {}),
  }))
  vi.doMock('@tauri-apps/api/window', () => ({
    getCurrentWindow: () => ({ label: 'main' }),
  }))
}

type Win = Window & {
  __ENGRAM_AGENT__?: unknown
  __ENGRAM_DAEMON__?: unknown
}

function clearEnv() {
  const w = window as Win
  delete w.__ENGRAM_AGENT__
  delete w.__ENGRAM_DAEMON__
}

beforeEach(() => {
  vi.resetModules()
  clearEnv()
})
afterEach(() => {
  clearEnv()
  vi.doUnmock('@tauri-apps/api/event')
  vi.doUnmock('@tauri-apps/api/window')
})

describe('clientFactory (daemon-only)', () => {
  it('getAgentClient → ProtocolClient over Ws (lazy connect, so down before a command)', async () => {
    const factory = await import('./clientFactory')
    const { ProtocolClient } = await import('./protocolClient')
    const client = factory.getAgentClient()
    expect(client).toBeInstanceOf(ProtocolClient)
    expect(client.connectionState).toBe('down')
  })

  it('getAgentClient is a singleton (two calls give the same instance) + exposes window.__ENGRAM_AGENT__', async () => {
    const factory = await import('./clientFactory')
    const a = factory.getAgentClient()
    const b = factory.getAgentClient()
    expect(a).toBe(b)
    // ADR-0603: not the client itself but the same one without the screens of plain terminals.
    const exposed = (window as Win).__ENGRAM_AGENT__ as typeof a
    expect([exposed === a, exposed.connectionState]).toEqual([false, 'down'])
    const { useTerminalStore } = await import('../store/terminalStore')
    useTerminalStore.getState().setTerminals([{ id: 'aa-1' } as never])
    await expect(exposed.getSnapshot('AA-1')).rejects.toThrow(/plain terminal/)
  })

  it('instantiation alone does not call invoke(discover) — lazy connect', async () => {
    const core = await import('@tauri-apps/api/core')
    const factory = await import('./clientFactory')
    const client = factory.getAgentClient()
    expect(client.connectionState).toBe('down')
    expect(core.invoke).not.toHaveBeenCalled()
  })

  // ── ADR-0021: DaemonControl exposure (always the real implementation) ──────────────────────────────────
  it('getDaemonControl → DaemonDaemonControl (real) + exposes window.__ENGRAM_DAEMON__', async () => {
    const factory = await import('./clientFactory')
    const { DaemonDaemonControl } = await import('./daemonControl')
    const ctrl = factory.getDaemonControl()
    expect(ctrl).toBeInstanceOf(DaemonDaemonControl)
    expect((window as Win).__ENGRAM_DAEMON__).toBe(ctrl)
  })

  // ADR-0442: a window's boot only attaches — the app process starts the daemon at launch; no window starts it on its own.
  it('the boot attaches only — daemon_ensure, never daemon_start or daemon_connect', async () => {
    mockTauriEvents()
    const core = await import('@tauri-apps/api/core')
    const factory = await import('./clientFactory')
    await factory.attachDaemonAtBoot()
    const called = vi.mocked(core.invoke).mock.calls.map((c) => c[0])
    expect(called).toContain('daemon_ensure')
    expect(called).not.toContain('daemon_start')
    expect(called).not.toContain('daemon_connect')
    expect(called).not.toContain('discover_daemon')
  })

  it('a boot attach that finds no daemon does not throw', async () => {
    mockTauriEvents()
    const core = await import('@tauri-apps/api/core')
    vi.mocked(core.invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'daemon_ensure') throw 'no live daemon (no endpoint record) — is the daemon running?'
      return undefined
    })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const factory = await import('./clientFactory')
    await expect(factory.attachDaemonAtBoot()).resolves.toBeUndefined()
    warn.mockRestore()
  })
})
