// ADR-0493 · T-234, ADR-0513: the hidden-confirmation set — the id list pinned to the shell's, the read over a fake settings client,
//   and the add, which goes to the shell as one id (a real settings client over a fake shell that holds the set).

import { describe, expect, it, vi } from 'vitest'

import registrySource from '../../src-tauri/src/settings/registry.rs?raw'
import { CONFIRM_HIDDEN_KEY, CONFIRM_IDS, hideConfirm, isConfirmHidden } from './confirmHidden'
import { createSettingsClient, type SetOutcome, type SettingsClient } from './settingsClient'

/** A client holding `value` for the key (`undefined` = not received). */
function clientWith(value: string | undefined): SettingsClient {
  return {
    get: key => (key === CONFIRM_HIDDEN_KEY ? value : undefined),
    set: () => Promise.reject(new Error('unused')),
    hideConfirm: () => Promise.reject(new Error('unused')),
    subscribe: () => () => {},
    reset: () => Promise.reject(new Error('unused')),
    install: () => () => {},
  }
}

/** A shell holding the set: `settings_set` replaces it, `settings_hide_confirm` adds one id to what it holds — the shell's rule. */
function fakeShell(held: string) {
  let rev = 0
  const answer = (value: string): SetOutcome => ({ rev: ++rev, key: CONFIRM_HIDDEN_KEY, value, changed: true })
  const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>): Promise<unknown> => {
    if (cmd === 'settings_get') return { rev, items: [{ key: CONFIRM_HIDDEN_KEY, value: held, is_default: held === '' }] }
    if (cmd === 'settings_set') return answer((held = String(args?.value)))
    if (cmd === 'settings_hide_confirm') {
      const ids = new Set(held.split(',').filter(id => id !== ''))
      ids.add(String(args?.id))
      return answer((held = [...ids].sort().join(',')))
    }
    throw new Error(`unexpected ${cmd}`)
  })
  return { invoke, held: () => held }
}

describe('confirmHidden', () => {
  it("lists the same ids as the shell's confirm.hidden Kind::IdSet", () => {
    const def = /key: "confirm\.hidden",\s*kind: Kind::IdSet\(&\[([^\]]*)\]\)/.exec(registrySource)
    expect(def).not.toBeNull()
    const shellIds = [...def![1].matchAll(/"([^"]+)"/g)].map(m => m[1])
    expect([...CONFIRM_IDS].sort()).toEqual(shellIds.sort())
  })

  it('an id is hidden only when the received set holds it; a set not received yet hides nothing', () => {
    expect(isConfirmHidden('mount-remove', clientWith('detach-default, mount-remove'))).toBe(true)
    expect(isConfirmHidden('mount-remove', clientWith('detach-default'))).toBe(false)
    expect(isConfirmHidden('mount-remove', clientWith(''))).toBe(false)
    expect(isConfirmHidden('mount-remove', clientWith(undefined))).toBe(false)
  })

  // T-234: the tray Quit adds `app.quit` in the shell; this window's copy has not heard of it yet when it adds its own id.
  it('an add after a tray add the window has not received yet keeps both ids', async () => {
    const shell = fakeShell('')
    const client = createSettingsClient({ listen: async () => () => {}, invoke: (cmd, args) => shell.invoke(cmd, args) as never })
    client.install()
    await vi.waitFor(() => expect(client.get(CONFIRM_HIDDEN_KEY)).toBe(''))
    await shell.invoke('settings_hide_confirm', { id: 'app.quit' })

    await hideConfirm('mount-remove', client)
    expect(shell.held()).toBe('app.quit,mount-remove')
    expect(client.get(CONFIRM_HIDDEN_KEY)).toBe('app.quit,mount-remove')
    expect(shell.invoke).not.toHaveBeenCalledWith('settings_set', expect.anything())
  })

  it('an add goes as the one id to settings_hide_confirm, also before the set is received', async () => {
    const shell = fakeShell('detach-default')
    const client = createSettingsClient({ listen: async () => () => {}, invoke: (cmd, args) => shell.invoke(cmd, args) as never })
    await hideConfirm('mount-remove', client)
    expect(shell.invoke.mock.calls).toEqual([['settings_hide_confirm', { id: 'mount-remove' }]])
    expect(shell.held()).toBe('detach-default,mount-remove')
  })
})
