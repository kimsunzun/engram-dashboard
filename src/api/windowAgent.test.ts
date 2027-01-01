// `window.__ENGRAM_AGENT__` (ADR-0603 decision 7): the page's client, but for the screen and the keys of a plain terminal.

import { describe, expect, it, vi } from 'vitest'

import type { AgentClient } from './agentClient'
import { agentForWindow } from './windowAgent'

const PLAIN = 'terminal-1'
const noop = () => {}

function make() {
  const inner = {
    count: 0,
    connectionState: 'connected',
    getSnapshot: vi.fn(async (id: string) => [id]),
    writeStdin: vi.fn(async () => undefined),
    subscribeOutput: vi.fn(async () => ({ unsubscribe: noop })),
    killAgent(this: { count: number }) {
      this.count += 1
      return Promise.resolve(undefined)
    },
  }
  return { inner, outer: agentForWindow(inner as unknown as AgentClient, id => id === PLAIN) }
}

describe('agentForWindow', () => {
  it('refuses to read a plain terminal and to type into it', async () => {
    const { inner, outer } = make()
    await expect(outer.getSnapshot(PLAIN)).rejects.toThrow(/terminal-1 is a plain terminal/)
    await expect(outer.writeStdin(PLAIN, new Uint8Array([13]))).rejects.toThrow(/plain terminal/)
    await expect(outer.subscribeOutput('slot', PLAIN, noop)).rejects.toThrow(/plain terminal/)
    expect([inner.getSnapshot, inner.writeStdin, inner.subscribeOutput].map(f => f.mock.calls.length)).toEqual([0, 0, 0])
  })

  it("an agent's terminal is read and typed into as before", async () => {
    const { inner, outer } = make()
    expect(await outer.getSnapshot('agent-1')).toEqual(['agent-1'])
    await outer.writeStdin('agent-1', new Uint8Array([13]))
    await outer.subscribeOutput(PLAIN, 'agent-1', noop)
    expect(inner.writeStdin).toHaveBeenCalledWith('agent-1', new Uint8Array([13]))
    expect(inner.subscribeOutput).toHaveBeenCalledWith(PLAIN, 'agent-1', noop)
  })

  it('everything else is the client itself, its state included; a method put in by a measurement reaches the slots', async () => {
    const { inner, outer } = make()
    await outer.killAgent('agent-1')
    expect([outer.connectionState, inner.count]).toEqual(['connected', 1])
    const mine = vi.fn(async () => ({ unsubscribe: noop }))
    outer.subscribeOutput = mine
    expect(inner.subscribeOutput).toBe(mine)
  })
})
