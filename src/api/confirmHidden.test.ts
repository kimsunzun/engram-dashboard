// ADR-0493: the hidden-confirmation set over a fake settings client — the id list pinned to the shell's, the read, and the add.

import { describe, expect, it, vi } from 'vitest'

import registrySource from '../../src-tauri/src/settings/registry.rs?raw'
import { CONFIRM_HIDDEN_KEY, CONFIRM_IDS, hideConfirm, isConfirmHidden } from './confirmHidden'
import type { SetOutcome, SettingsClient } from './settingsClient'

/** A client holding `value` for the key (`undefined` = not received); `set` answers the value it was given. */
function clientWith(value: string | undefined) {
  const set = vi.fn(async (key: string, v: string): Promise<SetOutcome> => ({ rev: 1, key, value: v, changed: true }))
  const client: SettingsClient = {
    get: key => (key === CONFIRM_HIDDEN_KEY ? value : undefined),
    set,
    subscribe: () => () => {},
    reset: () => Promise.reject(new Error('unused')),
    install: () => () => {},
  }
  return { client, set }
}

describe('confirmHidden', () => {
  it("lists the same ids as the shell's confirm.hidden Kind::IdSet", () => {
    const def = /key: "confirm\.hidden",\s*kind: Kind::IdSet\(&\[([^\]]*)\]\)/.exec(registrySource)
    expect(def).not.toBeNull()
    const shellIds = [...def![1].matchAll(/"([^"]+)"/g)].map(m => m[1])
    expect([...CONFIRM_IDS].sort()).toEqual(shellIds.sort())
  })

  it('an id is hidden only when the received set holds it; a set not received yet hides nothing', () => {
    expect(isConfirmHidden('mount-remove', clientWith('detach-default, mount-remove').client)).toBe(true)
    expect(isConfirmHidden('mount-remove', clientWith('detach-default').client)).toBe(false)
    expect(isConfirmHidden('mount-remove', clientWith('').client)).toBe(false)
    expect(isConfirmHidden('mount-remove', clientWith(undefined).client)).toBe(false)
  })

  it('adding writes the received set with the id added, keeping the ids already there', async () => {
    const { client, set } = clientWith('mount-remove')
    await hideConfirm('detach-default', client)
    expect(set).toHaveBeenCalledWith(CONFIRM_HIDDEN_KEY, 'mount-remove,detach-default')
    const empty = clientWith('')
    await hideConfirm('detach-default', empty.client)
    expect(empty.set).toHaveBeenCalledWith(CONFIRM_HIDDEN_KEY, 'detach-default')
  })

  it('adding an id already hidden writes the set unchanged', async () => {
    const { client, set } = clientWith('detach-default,mount-remove')
    await hideConfirm('detach-default', client)
    expect(set).toHaveBeenCalledWith(CONFIRM_HIDDEN_KEY, 'detach-default,mount-remove')
  })

  it('adding is refused and writes nothing while the set is not received yet', async () => {
    const { client, set } = clientWith(undefined)
    await expect(hideConfirm('detach-default', client)).rejects.toThrow('not received')
    expect(set).not.toHaveBeenCalled()
  })
})
