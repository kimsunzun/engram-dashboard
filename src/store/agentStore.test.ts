// agentsLoaded wiring regression (ADR-0148).
//
// ★Why this one line gets a test★: this flag is the only signal that tells "the authoritative registry not yet received" from "truly empty". If it does not
//   stand, the slot of an agent reaped by exit looks permanently like 「Connecting to agent…」 (the unavailable display never
//   shows up), and conversely if the initial value is true, right after boot every slot is decided unavailable and looks dead.
//   Both malfunctions show only when you look at the screen, so we pin it here.
//
// The boot pull (App.tsx) · reconnect resync (eventBus) · broadcast all pass through setAgents in one place, so only that one place is looked at.

import { beforeEach, describe, expect, it } from 'vitest'

import type { AgentInfo } from '../api/types'
import { useAgentStore } from './agentStore'

function agent(id: string): AgentInfo {
  return {
    id,
    name: id,
    cwd: 'C:/x',
    status: { type: 'Running' },
    cols: 80,
    rows: 24,
    epoch: 0,
    capabilities: {
      input: { raw: true, message: false, attachment: false },
      output: { terminal_bytes: true, structured: false, markdown: false, tool_events: false, usage: false },
      control: { resize: true, interrupt: true, cancel: false, graceful_shutdown: false },
      session: { resume: true, snapshot: false, cwd_env: true },
      model: { select: false, temperature: false, max_tokens: false },
    },
  }
}

beforeEach(() => {
  useAgentStore.setState({ agents: [], agentsLoaded: false })
})

describe('agentStore — agentsLoaded', () => {
  it('the initial value is false (not received yet)', () => {
    expect(useAgentStore.getState().agentsLoaded).toBe(false)
  })

  it('once setAgents sets it, it never comes down — even received as an empty list it is "received"', () => {
    // ★The empty array is the key case★: when the last agent exits the registry arrives as []. The flag must stand then too
    //   for it to be decided "truly empty".
    useAgentStore.getState().setAgents([])
    expect(useAgentStore.getState().agentsLoaded).toBe(true)

    useAgentStore.getState().setAgents([agent('a1')])
    expect(useAgentStore.getState().agentsLoaded).toBe(true)

    useAgentStore.getState().setAgents([])
    expect(useAgentStore.getState().agentsLoaded).toBe(true)
    expect(useAgentStore.getState().agents).toEqual([])
  })
})

// ADR-0475: a status notice of another incarnation (a late one of the old session, or one ahead of the list that names the new) is dropped.
describe('agentStore — onStatusChanged takes only the listed incarnation', () => {
  it('a notice whose epoch is not the listed agent\'s leaves the status as listed', () => {
    useAgentStore.getState().setAgents([{ ...agent('a1'), epoch: 7 }])
    useAgentStore.getState().onStatusChanged('a1', { type: 'Exited', code: 0 }, 6)
    expect(useAgentStore.getState().agents[0].status).toEqual({ type: 'Running' })
    useAgentStore.getState().onStatusChanged('a1', { type: 'Exited', code: 0 }, 7)
    expect(useAgentStore.getState().agents[0].status).toEqual({ type: 'Exited', code: 0 })
  })
})
