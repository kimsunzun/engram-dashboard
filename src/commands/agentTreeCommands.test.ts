import { afterEach, describe, expect, it, vi } from 'vitest'

import { fakeKeybindingsClient } from '../api/testing/fakeKeybindingsClient'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../keymap/rows'
import { AGENT_ROW_COMMAND } from './agentLinks'
import { AGENT_TREE_COMMANDS, agentTreeKeyRows, attachAgentTreeKeys, findAgentRow, offerAgentRows } from './agentTreeCommands'
import { installKeybindings } from './keybindings'
import { CommandFailure, getCommand, run, runAsHuman } from './registry'

const A1 = '00000000-0000-4000-8000-000000000001'
const A2 = '00000000-0000-4000-8000-000000000002'

const withdrawals: Array<() => void> = []
afterEach(() => {
  for (const withdraw of withdrawals.splice(0)) withdraw()
})

/** A tree that has the rows `has` says yes to. */
function offer(has: (agentId: string) => boolean, select: (focus: boolean) => void = () => {}): void {
  withdrawals.push(offerAgentRows(agentId => (has(agentId) ? select : null)))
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
    const withdraw = offerAgentRows(() => () => {})
    withdraw()
    expect(run(AGENT_ROW_COMMAND, { agent: A1 })).toEqual({ selected: false })
  })

  it('finding a row selects nothing', () => {
    const select = vi.fn()
    offer(agentId => agentId === A1, select)
    expect(findAgentRow(A2)).toBeNull()
    expect(findAgentRow(A1)).toBe(select)
    expect(select).not.toHaveBeenCalled()
  })

  it("only a person's call moves the focus (ADR-0302) — the LLM surface selects without it", () => {
    const asked: boolean[] = []
    offer(() => true, focus => asked.push(focus))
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

  it('an id in capitals is the same agent', () => {
    const id = '0f8fad5b-d9cb-469f-a165-70867728950e'
    offer(agentId => agentId === id)
    expect(run(AGENT_ROW_COMMAND, { agent: id.toUpperCase() })).toEqual({ selected: true })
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

// What a mounted tree does with them is in `AgentList.test.tsx`.
describe('the keys of the tree', () => {
  const tree = () => {
    const handlers = { naming: vi.fn(() => false), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    const withdraw = attachAgentTreeKeys({ current: handlers })
    withdrawals.push(withdraw)
    return { handlers, withdraw }
  }
  let dispose: (() => void) | null = null
  const install = (mac = false) => {
    __resetDefaultKeybindingsForTest()
    registerDefaultKeybindings(agentTreeKeyRows(mac))
    dispose = installKeybindings(fakeKeybindingsClient().client)
  }
  afterEach(() => {
    dispose?.()
    dispose = null
    document.body.innerHTML = ''
  })
  /** Presses a key on the element `on` of a page with a tree, a library tree and a terminal; `true` = the app took it. */
  const press = (on: string, init: KeyboardEventInit) => {
    document.body.innerHTML = `
      <div data-agent-list="1"><button id="button"></button>
        <div role="tree" id="tree"><div role="treeitem" id="row"><input id="field" /></div></div></div>
      <div role="tree"><div role="treeitem" id="folder"></div></div>
      <div class="xterm"><textarea id="terminal"></textarea></div>`
    return !document.getElementById(on)!.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }))
  }

  it('F2, Del and Shift+Del on the tree or a row of it, once while held; not in a field or on a button of it, another tree or a terminal', () => {
    const { handlers } = tree()
    install()
    for (const on of ['button', 'field', 'folder', 'terminal']) for (const key of ['F2', 'Delete']) expect(press(on, { key }), `${key} in ${on}`).toBe(false)
    expect(handlers.rename).not.toHaveBeenCalled()
    expect(handlers.delete).not.toHaveBeenCalled()
    for (const on of ['tree', 'row']) {
      expect(press(on, { key: 'F2' })).toBe(true)
      expect(press(on, { key: 'F2', repeat: true })).toBe(true)
      expect(press(on, { key: 'Delete' })).toBe(true)
      expect(press(on, { key: 'Delete', repeat: true })).toBe(true)
      expect(press(on, { key: 'Delete', shiftKey: true })).toBe(true)
    }
    expect(handlers.rename.mock.calls).toEqual([[undefined, true], [undefined, true]])
    expect(handlers.delete).toHaveBeenCalledTimes(4)
    expect(press('row', { key: 'Delete', ctrlKey: true })).toBe(false)
  })

  it('Mac: neither is taken', () => {
    tree()
    install(true)
    for (const key of ['F2', 'Delete']) expect(press('row', { key })).toBe(false)
  })

  it('neither is offered on the bus (no help)', () => {
    for (const id of Object.values(AGENT_TREE_COMMANDS)) expect(getCommand(id)?.help).toBeUndefined()
  })

  it('the first tree that takes it answers; with none it is false; a withdrawn one is not asked', () => {
    const first = tree()
    first.handlers.rename.mockReturnValue(false)
    const second = tree()
    expect(runAsHuman(AGENT_TREE_COMMANDS.rename)).toBe(true)
    expect(second.handlers.rename.mock.calls).toEqual([[undefined, true]])
    second.withdraw()
    expect(runAsHuman(AGENT_TREE_COMMANDS.rename)).toBe(false)
  })

  it('an id in capitals is the same agent', () => {
    const id = '0f8fad5b-d9cb-469f-a165-70867728950e'
    const one = tree()
    run(AGENT_TREE_COMMANDS.rename, { agent: id.toUpperCase() })
    expect(one.handlers.rename.mock.calls).toEqual([[id, false]])
  })

  it('agent null = not given: the focused row', () => {
    const one = tree()
    expect(runAsHuman(AGENT_TREE_COMMANDS.rename, { agent: null })).toBe(true)
    expect(one.handlers.rename.mock.calls).toEqual([[undefined, true]])
  })

  it("an agent's rename names no person's, and waits while one names something in any tree; its delete is refused", () => {
    const one = tree()
    const other = tree()
    expect(run(AGENT_TREE_COMMANDS.rename, { agent: A1 })).toBe(true)
    expect(one.handlers.rename.mock.calls).toEqual([[A1, false]])
    other.handlers.naming.mockReturnValue(true)
    expect(() => run(AGENT_TREE_COMMANDS.rename, { agent: A1 })).toThrow(/a person is naming an agent/)
    expect(() => run(AGENT_TREE_COMMANDS.rename, { agent: 'reviewer' })).toThrow(/takes the agent id/)
    expect(() => run(AGENT_TREE_COMMANDS.delete)).toThrow(/asks the person/)
    expect(one.handlers.rename).toHaveBeenCalledTimes(1)
    expect(one.handlers.delete).not.toHaveBeenCalled()
    expect(runAsHuman(AGENT_TREE_COMMANDS.delete)).toBe(true)
  })
})
