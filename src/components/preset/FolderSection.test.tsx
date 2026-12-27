import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
import { act, cleanup, fireEvent, render, renderHook, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
const os = vi.hoisted(() => ({ pickFolder: vi.fn(async (_title: string): Promise<string | null> => null) }))
vi.mock('../../api/localOs', () => ({ pickFolder: (title: string) => os.pickFolder(title) }))

import type { PresetGetOk, PresetPreviewFolderOk } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider, usePresetPreviewFolder } from '../../slots/library/libraryQueries'
import FolderSection, { refusalText, type FolderSectionProps } from './FolderSection'
import PresetEditor from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'
import type { DraftEdit } from './presetDraft'
import { answerBack } from '../../device/backLayers'

function accepted(path: string): PresetPreviewFolderOk {
  return { path, refused: null, loads: [], truncated: false, skipped: [] }
}

function refused(path: string, code: string, why: string | null = null): PresetPreviewFolderOk {
  return { path: null, refused: { path, code, why }, loads: [], truncated: false, skipped: [] }
}

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

async function flush() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0)
  })
}

const previewCalls = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'preset.previewFolder')

function mountSection(over: Partial<FolderSectionProps> = {}) {
  const dispatch = vi.fn<(edit: DraftEdit) => void>()
  render(
    <FolderSection
      title="Folders"
      conflicts={[]}
      folders={[{ path: 'D:/docs', backend: null }]}
      readOnly={false}
      after={null}
      dispatch={dispatch}
      {...over}
    >
      <div role="listitem" aria-label="D:/docs" />
    </FolderSection>,
  )
  return dispatch
}

const plus = () => screen.getByRole('button', { name: 'Add to Folders' })
const input = () => screen.getByRole('textbox', { name: 'Folder path' })

function typeAndSubmit(path: string) {
  fireEvent.change(input(), { target: { value: path } })
  fireEvent.click(screen.getByRole('button', { name: 'Add' }))
}

beforeEach(() => {
  installFakeDraftShell()
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  daemon.busCommand.mockReset()
  os.pickFolder.mockReset()
  os.pickFolder.mockResolvedValue(null)
  clearLibraryQueriesForTest()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

afterEach(() => {
  removeFakeDraftShell()
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('FolderSection add form', () => {
  it('a typed path enters the draft only after preset.previewFolder, in the normalized form it answers, after the pressed row', async () => {
    daemon.busCommand.mockResolvedValue(accepted('E:\\Rules'))
    const dispatch = mountSection({ after: 'D:/docs' })
    fireEvent.click(plus())
    typeAndSubmit('  e:/rules/  ')
    expect(dispatch).not.toHaveBeenCalled()
    await flush()
    expect(previewCalls()).toEqual([['preset.previewFolder', { folder: 'e:/rules/' }]])
    expect(dispatch).toHaveBeenCalledWith({
      type: 'add',
      section: 'folders',
      entries: [{ path: 'E:\\Rules', backend: null }],
      after: 'D:/docs',
    })
    expect(screen.queryByRole('textbox', { name: 'Folder path' })).toBeNull()
    expect(document.activeElement).toBe(plus())
  })

  it('a refused path stays out of the draft and shows the add refusal in the row-mark wording', async () => {
    daemon.busCommand.mockResolvedValue(refused('D:/gone', 'folder-not-found', 'missing'))
    const dispatch = mountSection()
    fireEvent.click(plus())
    typeAndSubmit('D:/gone')
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
    expect(screen.getByRole('alert').textContent).toBe('Not added — folder D:\\gone: folder not found or not a folder')
    // The reason is the field's own error line.
    expect(input().getAttribute('aria-invalid')).toBe('true')
    expect(input().getAttribute('aria-describedby')).toBe(screen.getByRole('alert').id)
    // It is about the text sent, not about the next one.
    fireEvent.change(input(), { target: { value: 'D:/gon' } })
    expect(screen.queryByRole('alert')).toBeNull()
    expect(input().getAttribute('aria-invalid')).toBeNull()
  })

  it('words each preset.add folder refusal code by the launch wording', () => {
    expect(refusalText({ path: 'x', code: 'folder-path-relative' })).toBe('folder x: the folder path is not absolute')
    expect(refusalText({ path: 'D:/a', code: 'folder-unreadable', why: 'access denied' })).toBe('folder D:\\a: the folder cannot be read')
    expect(refusalText({ path: 'D:/a', code: 'folder-path-cli-unsafe' })).toBe(
      "folder D:\\a: the agent's command line cannot carry this folder path",
    )
  })

  it('skips a folder the draft already lists after normalization and says so', async () => {
    daemon.busCommand.mockResolvedValue(accepted('D:/docs'))
    const dispatch = mountSection()
    fireEvent.click(plus())
    typeAndSubmit('d:\\docs')
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
    expect(screen.getByRole('status').textContent).toBe('Already in this preset: D:/docs')
  })

  it("a refusal of a text edited since it was sent is not the field's error", async () => {
    const pending = deferred<PresetPreviewFolderOk>()
    daemon.busCommand.mockReturnValueOnce(pending.promise)
    mountSection()
    fireEvent.click(plus())
    typeAndSubmit('D:/gone')
    fireEvent.change(input(), { target: { value: 'D:/other' } })
    pending.resolve(refused('D:/gone', 'folder-not-found'))
    await flush()
    expect(screen.getByRole('alert').textContent).toContain('D:\\gone')
    expect(input().getAttribute('aria-invalid')).toBeNull()
  })

  it("an answer with neither a path nor a refusal adds nothing and says so, not as the field's error", async () => {
    daemon.busCommand.mockResolvedValue({ ...accepted('D:/a'), path: null })
    const dispatch = mountSection()
    fireEvent.click(plus())
    typeAndSubmit('D:/a')
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
    expect(screen.getByRole('alert').textContent).toMatch(/^The folder could not be checked: ./)
    expect(input().getAttribute('aria-invalid')).toBeNull()
  })

  it('a picker that did not open says so on a line of its own', async () => {
    os.pickFolder.mockRejectedValueOnce(new Error('no dialog'))
    mountSection()
    fireEvent.click(plus())
    fireEvent.click(screen.getByRole('button', { name: 'Browse…' }))
    await flush()
    expect(screen.getByRole('alert').textContent).toContain('no dialog')
    expect(input().getAttribute('aria-invalid')).toBeNull()
  })

  it('a failed check shows why and adds nothing', async () => {
    daemon.busCommand.mockRejectedValue(new Error('link down'))
    const dispatch = mountSection()
    fireEvent.click(plus())
    typeAndSubmit('D:/a')
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
    expect(screen.getByRole('alert').textContent).toBe('The folder could not be checked: link down')
    // Nothing is known to be wrong with the text in the field.
    expect(input().getAttribute('aria-invalid')).toBeNull()
  })

  it('applies only the answer of the last check sent', async () => {
    const first = deferred<PresetPreviewFolderOk>()
    const second = deferred<PresetPreviewFolderOk>()
    daemon.busCommand.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)
    const dispatch = mountSection()
    fireEvent.click(plus())
    fireEvent.change(input(), { target: { value: 'D:/one' } })
    fireEvent.submit(screen.getByRole('form', { name: 'Add a folder' }))
    fireEvent.change(input(), { target: { value: 'D:/two' } })
    fireEvent.submit(screen.getByRole('form', { name: 'Add a folder' }))
    second.resolve(accepted('D:/two'))
    await flush()
    first.resolve(accepted('D:/one'))
    await flush()
    expect(dispatch).toHaveBeenCalledTimes(1)
    expect(dispatch.mock.calls[0][0]).toMatchObject({ entries: [{ path: 'D:/two', backend: null }] })
  })

  it('Browse… checks and adds the picked folder; a cancelled pick asks nothing', async () => {
    daemon.busCommand.mockResolvedValue(accepted('F:/picked'))
    const dispatch = mountSection()
    fireEvent.click(plus())
    fireEvent.click(screen.getByRole('button', { name: 'Browse…' }))
    await flush()
    expect(os.pickFolder).toHaveBeenCalledWith('Select a folder for this preset')
    expect(previewCalls()).toEqual([])

    os.pickFolder.mockResolvedValueOnce('F:/picked')
    fireEvent.click(screen.getByRole('button', { name: 'Browse…' }))
    await flush()
    expect(previewCalls()).toEqual([['preset.previewFolder', { folder: 'F:/picked' }]])
    expect(dispatch).toHaveBeenCalledWith(expect.objectContaining({ entries: [{ path: 'F:/picked', backend: null }] }))
  })

  it('Back closes the open form', () => {
    mountSection()
    expect(answerBack()).toBe(false)
    fireEvent.click(plus())
    act(() => void answerBack())
    expect(screen.queryByRole('textbox', { name: 'Folder path' })).toBeNull()
    expect(document.activeElement).toBe(plus())
  })

  it('Escape in the path input closes the form and drops the check in flight', async () => {
    const pending = deferred<PresetPreviewFolderOk>()
    daemon.busCommand.mockReturnValueOnce(pending.promise)
    const dispatch = mountSection()
    fireEvent.click(plus())
    typeAndSubmit('D:/a')
    expect(document.activeElement).toBe(input())
    fireEvent.keyDown(input(), { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: 'Folder path' })).toBeNull()
    expect(document.activeElement).toBe(plus())
    pending.resolve(accepted('D:/a'))
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
  })

  it('Add moves the focus to the path input, so Esc while the check is pending closes the form and drops the late answer', async () => {
    const pending = deferred<PresetPreviewFolderOk>()
    daemon.busCommand.mockReturnValueOnce(pending.promise)
    const dispatch = mountSection()
    fireEvent.click(plus())
    fireEvent.change(input(), { target: { value: 'D:/slow' } })
    const add = screen.getByRole('button', { name: 'Add' })
    add.focus()
    fireEvent.click(add)
    expect(add.getAttribute('aria-disabled')).toBe('true')
    expect(document.activeElement).toBe(input())
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: 'Folder path' })).toBeNull()
    expect(document.activeElement).toBe(plus())
    pending.resolve(accepted('D:/slow'))
    await flush()
    expect(dispatch).not.toHaveBeenCalled()
  })

  it('a check that ends without adding puts the focus back on the path input — from <body> or a form button, never from outside', async () => {
    daemon.busCommand.mockResolvedValue(refused('D:/gone', 'folder-not-found'))
    mountSection()
    fireEvent.click(plus())
    fireEvent.change(input(), { target: { value: 'D:/gone' } })
    fireEvent.submit(screen.getByRole('form', { name: 'Add a folder' }))
    // The focus dropped to <body> while the check ran.
    input().blur()
    expect(document.activeElement).toBe(document.body)
    await flush()
    expect(screen.getByRole('alert')).toBeTruthy()
    expect(document.activeElement).toBe(input())

    daemon.busCommand.mockRejectedValue(new Error('link down'))
    os.pickFolder.mockResolvedValueOnce('D:/a')
    const browse = screen.getByRole('button', { name: 'Browse…' })
    browse.focus()
    fireEvent.click(browse)
    await flush()
    expect(screen.getByRole('alert').textContent).toBe('The folder could not be checked: link down')
    expect(document.activeElement).toBe(input())

    // The person moved on while the check ran: the focus stays where they put it.
    fireEvent.submit(screen.getByRole('form', { name: 'Add a folder' }))
    plus().focus()
    await flush()
    expect(screen.getByRole('alert').textContent).toBe('The folder could not be checked: link down')
    expect(document.activeElement).toBe(plus())
  })

  it('Escape on a button of the form closes it too, and a reopened form starts empty', () => {
    mountSection()
    fireEvent.click(plus())
    fireEvent.change(input(), { target: { value: 'D:/typed' } })
    const browse = screen.getByRole('button', { name: 'Browse…' })
    browse.focus()
    fireEvent.keyDown(browse, { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: 'Folder path' })).toBeNull()
    expect(document.activeElement).toBe(plus())
    fireEvent.click(plus())
    expect((input() as HTMLInputElement).value).toBe('')
  })

  it('a read-only section has no "+"', () => {
    mountSection({ readOnly: true })
    expect(screen.queryByRole('button', { name: 'Add to Folders' })).toBeNull()
  })
})

describe('usePresetPreviewFolder', () => {
  it('reads preset.previewFolder for the folder, nothing for null, and drops the last answer on a new folder', async () => {
    daemon.busCommand.mockImplementation(async (_n, args) => accepted((args as { folder: string }).folder))
    const { result, rerender } = renderHook(({ folder }: { folder: string | null }) => usePresetPreviewFolder(folder), {
      initialProps: { folder: null as string | null },
      wrapper: LibraryQueryProvider,
    })
    await flush()
    expect(previewCalls()).toEqual([])
    expect(result.current.data).toBeUndefined()

    rerender({ folder: 'D:/a' })
    expect(result.current.isPending).toBe(true)
    await flush()
    expect(result.current).toMatchObject({ data: accepted('D:/a'), error: null, isPending: false })

    rerender({ folder: 'D:/b' })
    expect(result.current.data).toBeUndefined()
    await flush()
    expect(result.current.data).toEqual(accepted('D:/b'))
    expect(previewCalls().map(([, a]) => a)).toEqual([{ folder: 'D:/a' }, { folder: 'D:/b' }])
  })

  it('carries a refusal of the read as its error', async () => {
    daemon.busCommand.mockRejectedValue(new Error('no library'))
    const { result } = renderHook(() => usePresetPreviewFolder('D:/a'), { wrapper: LibraryQueryProvider })
    await flush()
    expect(result.current.error?.message).toBe('no library')
    expect(result.current.isPending).toBe(false)
  })
})

describe('FolderSection in PresetEditor', () => {
  const ROOT = 'team/p.yaml'
  const VIEW: PresetGetOk = {
    path: ROOT,
    rev: 'r1',
    presets: [],
    instructions: [],
    skills: [],
    hooks: [],
    settings: [],
    folders: [{ path: 'D:/docs', line: 2, status: 'ok' }],
    conflicts: [],
    problems: [],
    notices: [],
    agents: 0,
  }

  beforeEach(() => {
    __resetRegistryForTest()
    clearLibraryQueriesForTest()
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'preset.get') return VIEW
      if (name === 'preset.check') return { save_refuses: false, folders: [], conflicts: [], problems: [] }
      if (name === 'preset.previewFolder') return accepted((args as { folder: string }).folder.toUpperCase())
      if (name === 'library.status') return { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 1 }
      throw new Error(`unexpected ${name}`)
    })
  })

  it('an added folder becomes an unsaved draft row of the folder section', async () => {
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(flush)
    const section = screen.getByRole('region', { name: 'Folders' })
    expect(screen.queryByLabelText('Unsaved changes')).toBeNull()
    fireEvent.click(within(section).getByRole('button', { name: 'Add to Folders' }))
    typeAndSubmit('e:/rules')
    await flush()
    expect(within(section).getAllByRole('listitem').map(r => r.getAttribute('aria-label'))).toEqual(['D:\\docs', 'E:\\RULES'])
    expect(screen.getByLabelText('Unsaved changes')).toBeTruthy()
  })

  it('Ctrl+Z right after an add, without refocusing, undoes it (the focus went back to "+", not <body>)', async () => {
    const dispose = installKeybindings()
    try {
      render(
        <LibraryQueryProvider>
          <PresetEditor target={{ kind: 'preset', path: ROOT }} />
        </LibraryQueryProvider>,
      )
      await untilDrawn(flush)
      const section = screen.getByRole('region', { name: 'Folders' })
      fireEvent.click(within(section).getByRole('button', { name: 'Add to Folders' }))
      typeAndSubmit('e:/rules')
      await flush()
      expect(within(section).getAllByRole('listitem')).toHaveLength(2)
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await flush()
      expect(within(section).getAllByRole('listitem').map(r => r.getAttribute('aria-label'))).toEqual(['D:\\docs'])

      fireEvent.click(within(section).getByRole('button', { name: 'Add to Folders' }))
      fireEvent.keyDown(input(), { key: 'Escape' })
      fireEvent.keyDown(document.activeElement!, { key: 'y', ctrlKey: true })
      await flush()
      expect(within(section).getAllByRole('listitem')).toHaveLength(2)
    } finally {
      dispose()
    }
  })

  it('Esc on the Browse button of the open form closes the form alone — the keymap leaves it to the form, and the editor keeps its selection', async () => {
    const dispose = installKeybindings()
    try {
      render(
        <LibraryQueryProvider>
          <PresetEditor target={{ kind: 'preset', path: ROOT }} />
        </LibraryQueryProvider>,
      )
      await untilDrawn(flush)
      const section = screen.getByRole('region', { name: 'Folders' })
      const folder = within(section).getAllByRole('listitem')[0]
      fireEvent.click(folder)
      fireEvent.click(folder)
      expect(folder.hasAttribute('data-selected')).toBe(true)
      fireEvent.click(within(section).getByRole('button', { name: 'Add to Folders' }))
      const browse = screen.getByRole('button', { name: 'Browse…' })
      browse.focus()
      fireEvent.keyDown(browse, { key: 'Escape' })
      expect(screen.queryByRole('button', { name: 'Browse…' })).toBeNull()
      expect(within(section).getAllByRole('listitem')[0].hasAttribute('data-selected')).toBe(true)
    } finally {
      dispose()
    }
  })

  it('a built-in preset shows its folders without "+"', async () => {
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} readOnly />
      </LibraryQueryProvider>,
    )
    await untilDrawn(flush)
    const section = screen.getByRole('region', { name: 'Folders' })
    expect(within(section).getAllByRole('listitem')).toHaveLength(1)
    expect(within(section).queryByRole('button', { name: 'Add to Folders' })).toBeNull()
  })
})
