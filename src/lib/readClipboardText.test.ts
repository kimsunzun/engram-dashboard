// What the clipboard plugin's answers mean to a paste (ADR-0584 decision 7). Its words for "no text" on a PC are compared with `arboard`'s in `src-tauri/src/pc/run.rs`.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ invoke: vi.fn<(command: string) => Promise<string>>() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))

import { readClipboardText } from './readClipboardText'

beforeEach(() => {
  shell.invoke.mockReset()
})

describe('readClipboardText', () => {
  it('gives the text the plugin read', async () => {
    shell.invoke.mockResolvedValue('a\nb')
    expect(await readClipboardText('x')).toBe('a\nb')
    expect(shell.invoke.mock.calls).toEqual([['plugin:clipboard-manager|read_text']])
  })

  it.each([
    'The clipboard contents were not available in the requested format or the clipboard is empty.',
    'Clipboard is empty',
    'Clipboard content reader not implemented',
  ])('no text there is an empty text, not a failure: %s', async words => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.invoke.mockRejectedValue(words)
    expect(await readClipboardText('x')).toBe('')
    expect(warn).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it.each(['The native clipboard is not accessible due to being held by another party.', 'clipboard-manager.read_text not allowed on window "main"', new Error('no plugin')])(
    'anything else is a failure, with its reason in the log: %s',
    async why => {
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
      shell.invoke.mockRejectedValue(why)
      expect(await readClipboardText('terminal.paste')).toBeNull()
      expect(warn).toHaveBeenCalledWith('[terminal.paste] reading the clipboard failed:', why)
      warn.mockRestore()
    },
  )
})
