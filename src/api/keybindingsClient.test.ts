// keybindingsClient — subscribe first · apply a whole snapshot only when its rev is newer · write answers applied (twin of
//   settingsClient.test.ts).

import { describe, expect, it, vi } from 'vitest'

import { createKeybindingsClient, type KeybindingsIpc, type KeybindingsSnapshot } from './keybindingsClient'

const EVT = 'keybindings:changed'

function deferred<T>(): { promise: Promise<T>; resolve: (v: T) => void } {
  let resolve: (v: T) => void = () => {}
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return { promise, resolve }
}

/** Fake IPC — the test holds and releases the `listen` registration and the `keybindings_get` answer. */
function fakeIpc() {
  const calls: string[] = []
  const listenGate = deferred<void>()
  const getAnswer = deferred<unknown>()
  let handler: ((payload: unknown) => void) | undefined
  const unlisten = vi.fn()
  const invokeArgs: Array<[string, Record<string, unknown> | undefined]> = []
  const writeAnswers = new Map<string, unknown>()

  const ipc: KeybindingsIpc = {
    async listen(event, h) {
      calls.push(`listen:${event}`)
      await listenGate.promise
      handler = h
      return unlisten
    },
    async invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
      calls.push(`invoke:${cmd}`)
      invokeArgs.push([cmd, args])
      if (cmd === 'keybindings_get') return (await getAnswer.promise) as T
      if (writeAnswers.has(cmd)) return writeAnswers.get(cmd) as T
      throw new Error(`unexpected command ${cmd}`)
    },
  }

  return {
    ipc,
    calls,
    invokeArgs,
    unlisten,
    writeAnswers,
    openListen: () => listenGate.resolve(),
    answerGet: (v: unknown) => getAnswer.resolve(v),
    push: (payload: unknown) => {
      if (!handler) throw new Error('no listener yet')
      handler(payload)
    },
  }
}

async function flush(): Promise<void> {
  for (let i = 0; i < 10; i++) await Promise.resolve()
}

function snap(rev: number, bindings: unknown[] = [], file: KeybindingsSnapshot['file'] = 'ok'): KeybindingsSnapshot {
  return { rev, file, bindings }
}

describe('keybindingsClient — subscribe first, pull later', () => {
  it('does not issue keybindings_get before listen registration finishes', async () => {
    const f = fakeIpc()
    createKeybindingsClient(f.ipc).install()
    await flush()
    expect(f.calls).toEqual([`listen:${EVT}`])

    f.openListen()
    await flush()
    expect(f.calls).toEqual([`listen:${EVT}`, 'invoke:keybindings_get'])
  })

  it('applies the first snapshot as is, even rev 0', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()
    f.answerGet(snap(0, [{ key: 'ctrl+tab', command: null }], 'missing'))
    await flush()
    expect(client.snapshot()).toEqual(snap(0, [{ key: 'ctrl+tab', command: null }], 'missing'))
  })
})

describe('keybindingsClient — rev ordering', () => {
  it('drops a snapshot at or below the applied rev and applies only a larger one', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()

    f.push(snap(5, ['a']))
    f.push(snap(5, ['same-rev']))
    f.push(snap(4, ['older']))
    expect(client.snapshot()?.bindings).toEqual(['a'])

    f.push(snap(6, ['newer']))
    expect(client.snapshot()?.bindings).toEqual(['newer'])
  })

  it('a pull answer older than a notice already applied does not overwrite it', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()

    f.push(snap(3, ['new']))
    f.answerGet(snap(2, ['old']))
    await flush()
    expect(client.snapshot()?.bindings).toEqual(['new'])
  })

  it('drops a payload whose shape differs from the contract', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()

    f.push({ rev: '7', file: 'ok', bindings: [] })
    f.push({ rev: 7, file: 'weird', bindings: [] })
    f.push({ rev: 7, file: 'ok', bindings: {} })
    f.push(null)
    expect(client.snapshot()).toBeNull()
    expect(warn).toHaveBeenCalledTimes(4)
    warn.mockRestore()
  })
})

describe('keybindingsClient — subscribers', () => {
  it('gets the current snapshot on subscribing, then each newer one', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()
    f.push(snap(1))

    const seen: number[] = []
    const off = client.subscribe(s => seen.push(s.rev))
    expect(seen).toEqual([1])
    f.push(snap(1))
    f.push(snap(2))
    expect(seen).toEqual([1, 2])
    off()
    f.push(snap(3))
    expect(seen).toEqual([1, 2])
  })
})

describe('keybindingsClient — writes', () => {
  it('write goes as keybindings_write {expectedRev, rows}, and the answer snapshot is applied', async () => {
    const f = fakeIpc()
    const answer = { snapshot: snap(4, [{ key: 'ctrl+tab', command: null }]), recovery: null }
    f.writeAnswers.set('keybindings_write', answer)
    const client = createKeybindingsClient(f.ipc)

    const rows = [{ keep: 0 }, { row: { key: 'ctrl+tab', command: null } }]
    await expect(client.write(3, rows)).resolves.toEqual(answer)
    expect(f.invokeArgs).toEqual([['keybindings_write', { expectedRev: 3, rows }]])
    expect(client.snapshot()?.rev).toBe(4)
  })

  it('a write answer at or below the applied rev does not overwrite a newer notice', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    client.install()
    f.openListen()
    await flush()
    f.push(snap(7, ['newer']))

    f.writeAnswers.set('keybindings_write', { snapshot: snap(6, ['older']), recovery: null })
    await client.write(5, [])
    expect(client.snapshot()?.bindings).toEqual(['newer'])
  })

  it('a typed refusal is rejected to the caller as is', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    const refusal = { kind: 'stale', message: 'the keybindings changed — read them again' }
    f.ipc.invoke = async () => {
      throw refusal
    }
    await expect(client.write(0, [])).rejects.toBe(refusal)
  })
})

describe('keybindingsClient — lifetime', () => {
  it('dispose calls unlisten, and after that notices and pull answers do not apply', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    const dispose = client.install()
    f.openListen()
    await flush()

    dispose()
    expect(f.unlisten).toHaveBeenCalledTimes(1)
    f.push(snap(1))
    f.answerGet(snap(2))
    await flush()
    expect(client.snapshot()).toBeNull()
  })

  it('when disposed before registration finishes, it releases the registration as soon as it arrives and does not pull', async () => {
    const f = fakeIpc()
    const client = createKeybindingsClient(f.ipc)
    const dispose = client.install()
    await flush()
    dispose()

    f.openListen()
    await flush()
    expect(f.unlisten).toHaveBeenCalledTimes(1)
    expect(f.calls).not.toContain('invoke:keybindings_get')
  })
})

describe('keybindingsClient — pull', () => {
  function getIpc(answers: unknown[]): KeybindingsIpc {
    return {
      listen: async () => () => {},
      invoke: async <T>(cmd: string): Promise<T> => {
        if (cmd !== 'keybindings_get') throw new Error(`unexpected command ${cmd}`)
        return answers.shift() as T
      },
    }
  }

  it('applies the answer and resolves it, notifying subscribers', async () => {
    const client = createKeybindingsClient(getIpc([snap(3, ['a'])]))
    const seen: number[] = []
    client.subscribe(s => seen.push(s.rev))
    await expect(client.pull()).resolves.toEqual(snap(3, ['a']))
    expect(client.snapshot()).toEqual(snap(3, ['a']))
    expect(seen).toEqual([3])
  })

  it('an answer older than the applied snapshot resolves the applied one', async () => {
    const client = createKeybindingsClient(getIpc([snap(5, ['new']), snap(4, ['old'])]))
    await client.pull()
    await expect(client.pull()).resolves.toEqual(snap(5, ['new']))
  })

  it('rejects an answer of another shape and keeps the applied snapshot', async () => {
    const client = createKeybindingsClient(getIpc([snap(2, ['a']), { rev: 9, file: 'bogus', bindings: [] }]))
    await client.pull()
    await expect(client.pull()).rejects.toThrow(/shape differs from the contract/)
    expect(client.snapshot()).toEqual(snap(2, ['a']))
  })
})
