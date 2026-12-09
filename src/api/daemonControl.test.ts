import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => undefined as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

import { DaemonDaemonControl, DaemonStartError } from './daemonControl'
import type { AgentClient, ConnectionState } from './agentClient'

function fakeClient(
  state: ConnectionState,
  overrides: {
    connect?: ReturnType<typeof vi.fn>
  } = {},
): AgentClient {
  return {
    connectionState: state,
    connectionError: null,
    connect: overrides.connect ?? vi.fn(async () => undefined),
  } as unknown as AgentClient
}

beforeEach(() => {
  invokeMock.mockClear()
  invokeMock.mockImplementation(async () => undefined)
})
afterEach(() => {
  vi.restoreAllMocks()
})

describe('DaemonDaemonControl (daemon mode)', () => {
  // ADR-0442: the shell runs the start and writes its failure cause into the connection status; this surface only passes the error on.
  it('start failure → throws the shell\'s error as is and does not connect', async () => {
    const connect = vi.fn(async () => undefined)
    const ctrl = new DaemonDaemonControl(fakeClient('down', { connect }))
    invokeMock.mockRejectedValueOnce('cannot write to the data folder (C:\\x): Access is denied. (os error 5) — please extract to a writable location')
    await expect(ctrl.start()).rejects.toBe(
      'cannot write to the data folder (C:\\x): Access is denied. (os error 5) — please extract to a writable location',
    )
    expect(connect).not.toHaveBeenCalled()
  })

  // The shell's real rejection is a `StartFailure` object — it reaches callers as an Error with the English text, so a reply that prints
  //   the error does not read `[object Object]`; the typed drive refusal rides along, the band itself is the shell's.
  it.each([
    [null, 'timed out waiting for the daemon to start (over 5s)'],
    ['unprotected', 'the data folder (E:/x) is on a drive that does not store file permissions (FAT or exFAT)'],
    ['unreadable', 'could not read the properties of the drive holding the data folder (E:/x)'],
  ] as const)('a StartFailure (refusal %s) → rejects with a DaemonStartError carrying its message, and does not connect', async (refusal, message) => {
    const connect = vi.fn(async () => undefined)
    const ctrl = new DaemonDaemonControl(fakeClient('down', { connect }))
    invokeMock.mockRejectedValueOnce({ refusal, message })
    const err = await ctrl.start().catch((e: unknown) => e)
    expect(err).toBeInstanceOf(DaemonStartError)
    expect(err).toMatchObject({ name: 'DaemonStartError', message, refusal })
    expect(String(err)).toBe(`DaemonStartError: ${message}`)
    expect(connect).not.toHaveBeenCalled()
  })

  it('start → daemon_start invoke (console/timeout passed) + client.connect (explicit spawn connection)', async () => {
    const connect = vi.fn(async () => undefined)
    const ctrl = new DaemonDaemonControl(fakeClient('down', { connect }))
    invokeMock.mockResolvedValueOnce({ pid: 1, host: '127.0.0.1', port: 5, protocol_version: 1 })
    await ctrl.start({ console: true, timeoutMs: 3000 })
    expect(invokeMock).toHaveBeenCalledWith('daemon_start', { console: true, timeoutMs: 3000 })
    // ADR-0021 §1: only start calls client.connect (= transport.start, spawn allowed).
    expect(connect).toHaveBeenCalledTimes(1)
  })

  it('start defaults → console=false, timeoutMs=null', async () => {
    const ctrl = new DaemonDaemonControl(fakeClient('down'))
    invokeMock.mockResolvedValueOnce({ pid: 1, host: '127.0.0.1', port: 5, protocol_version: 1 })
    await ctrl.start()
    expect(invokeMock).toHaveBeenCalledWith('daemon_start', { console: false, timeoutMs: null })
  })

  it('status → returns the daemon_status invoke result', async () => {
    const ctrl = new DaemonDaemonControl(fakeClient('connected'))
    invokeMock.mockResolvedValueOnce({ alive: true, pid: 42, port: 9999 })
    const s = await ctrl.status()
    expect(invokeMock).toHaveBeenCalledWith('daemon_status')
    expect(s).toEqual({ alive: true, pid: 42, port: 9999 })
  })
})
