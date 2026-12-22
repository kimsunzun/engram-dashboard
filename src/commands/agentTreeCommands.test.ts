import { afterEach, describe, expect, it } from 'vitest'

import { AGENT_ROW_COMMAND } from './agentLinks'
import { offerAgentRowSelect } from './agentTreeCommands'
import { CommandFailure, getCommand, run, runAsHuman } from './registry'

const A1 = '00000000-0000-4000-8000-000000000001'
const A2 = '00000000-0000-4000-8000-000000000002'

const withdrawals: Array<() => void> = []
afterEach(() => {
  for (const withdraw of withdrawals.splice(0)) withdraw()
})

function offer(select: (agentId: string, focus: boolean) => boolean): void {
  withdrawals.push(offerAgentRowSelect(select))
}

describe('agentTree.select (CP5)', () => {
  it('is registered under the contact point name with help for the bus (agent required, marked for name resolution)', () => {
    const cmd = getCommand(AGENT_ROW_COMMAND)
    expect(AGENT_ROW_COMMAND).toBe('agentTree.select')
    expect(cmd?.help?.required).toEqual(['agent'])
    // ADR-0503 d6: the mark makes the daemon turn a name into the id before the bus call reaches `run`.
    expect(cmd?.help?.agentArgs).toEqual(['agent'])
    // What __engramCmd.list() shows too: it must not promise a name to an in-window caller.
    expect(cmd?.help?.args?.agent?.description).toMatch(/daemon bus/)
    expect(cmd?.help?.args?.agent?.description).toMatch(/in-window .*the id|the id .*in-window/)
    expect(cmd?.help?.args?.agent?.type).toBe('string')
    expect(cmd?.help?.effect).toBe('write')
  })

  it('no tree in this window → selected: false', () => {
    expect(run(AGENT_ROW_COMMAND, { agent: A1 })).toEqual({ selected: false })
  })

  it('a tree that does not show that row → selected: false; one that does → selected: true', () => {
    offer(agentId => agentId === A1)
    expect(run(AGENT_ROW_COMMAND, { agent: A2 })).toEqual({ selected: false })
    expect(run(AGENT_ROW_COMMAND, { agent: A1 })).toEqual({ selected: true })
  })

  it('the first tree that shows the row answers — a tree answering false (hidden) is passed over', () => {
    const asked: string[] = []
    offer(() => {
      asked.push('hidden')
      return false
    })
    offer(() => {
      asked.push('shown')
      return true
    })
    expect(run(AGENT_ROW_COMMAND, { agent: A1 })).toEqual({ selected: true })
    expect(asked).toEqual(['hidden', 'shown'])
  })

  it('a withdrawn tree (unmounted) is not asked', () => {
    const withdraw = offerAgentRowSelect(() => true)
    withdraw()
    expect(run(AGENT_ROW_COMMAND, { agent: A1 })).toEqual({ selected: false })
  })

  it("only a person's call moves the focus (ADR-0302) — the LLM surface selects without it", () => {
    const asked: boolean[] = []
    offer((_agentId, focus) => {
      asked.push(focus)
      return true
    })
    run(AGENT_ROW_COMMAND, { agent: A1 })
    runAsHuman(AGENT_ROW_COMMAND, { agent: A1 })
    run(AGENT_ROW_COMMAND, { agent: A1 }, { human: true })
    expect(asked).toEqual([false, true, false])
  })

  it('a non-string agent is refused INVALID_ARGUMENT as not a string, naming the value — not with the in-window id rule (the daemon resolves only strings) — no tree is asked', () => {
    let asked = false
    offer(() => {
      asked = true
      return true
    })
    for (const agent of [undefined, 42]) {
      let error: unknown
      try {
        run(AGENT_ROW_COMMAND, agent === undefined ? {} : { agent })
      } catch (e) {
        error = e
      }
      expect(error).toBeInstanceOf(CommandFailure)
      expect((error as CommandFailure).code).toBe('INVALID_ARGUMENT')
      expect((error as CommandFailure).message).toBe(
        `[agentTree.select] agent must be a string — an agent name or id (the daemon bus resolves a name; an in-window call takes the id); got ${JSON.stringify(agent)}`,
      )
    }
    expect(asked).toBe(false)
  })

  it('an in-window call (no daemon hop) still takes only an id: a string that is not one is refused INVALID_ARGUMENT, naming the value — no tree is asked', () => {
    let asked = false
    offer(() => {
      asked = true
      return true
    })
    for (const agent of ['  ', 'reviewer']) {
      let error: unknown
      try {
        run(AGENT_ROW_COMMAND, agent === undefined ? {} : { agent })
      } catch (e) {
        error = e
      }
      expect(error).toBeInstanceOf(CommandFailure)
      expect((error as CommandFailure).code).toBe('INVALID_ARGUMENT')
      expect((error as CommandFailure).message).toBe(
        `[agentTree.select] agent takes the agent id (a UUID) in an in-window call — a name resolves only over the daemon bus; got ${JSON.stringify(agent)}`,
      )
    }
    expect(asked).toBe(false)
  })

  it('an id with surrounding spaces is trimmed', () => {
    const asked: string[] = []
    offer(agentId => {
      asked.push(agentId)
      return true
    })
    run(AGENT_ROW_COMMAND, { agent: ` ${A1} ` })
    expect(asked).toEqual([A1])
  })
})
