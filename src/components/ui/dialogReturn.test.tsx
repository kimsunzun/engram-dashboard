// Where the focus goes after a dialog (`useDialogReturn.ts`), over every host of one, in a slot as the app has it. ★A new dialog is a row of `DIALOGS`★ — the
//   last tests count the dialog tags of each file and the places that mount one, so another tag, also in a file that has a row, fails until it is
//   counted here. That its host gives the focus back is what its row shows. Not seen: a dialog drawn by another way than a tag of its own name.
// Not provable here: jsdom enforces no `inert` and focuses an element that is not drawn, so "cannot take it" is an `inert` the tests set, and a tab that is
//   not shown is seen by the hosts inside it alone.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useRef, useState, type ReactElement } from 'react'
import ts from 'typescript'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  killAgent: vi.fn(async (_id: string, _condition?: unknown) => ({ reason: 'working', epoch: 1 })),
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
/** The rename plan the daemon asks to confirm. */
const refusal = vi.hoisted(() => ({ rename: null as Error | null }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    ...client,
    busCommand: async (name: string) => {
      if (name === 'library.renameMount' && refusal.rename !== null) throw refusal.rename
      if (name === 'host.folders') return { path: '', display: '', parent: null, entries: [], truncated: false, unspellable: 0 }
      if (name === 'agent.rosterSummary') return { agents: [] }
      if (name === 'library.deletePlan') {
        const plan = { presets: [], agents: [], new_agent_preset: null, default_slot: [], new_agent_preset_unset: false, roles: [] }
        return { items: [{ path: 'team/a.md', would: 'delete', reason: null, plan: null }], plan, plan_digest: 'x' }
      }
      const rows = name === 'library.list' ? [{ path: 'team/a.md', name: 'a.md', kind: 'Instruction', references: 0, description: '' }] : []
      return { rows, folders: [], unavailable: [], errors: [] }
    },
    connectionState: 'connected',
    connectionBand: null,
    connectionError: null,
    onConnectionStateChange: () => () => {},
    onDaemonReplaced: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
  getDaemonControl: () => ({ start: async () => undefined }),
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: async (cmd: string) => (cmd === 'os_pick_folder' ? 'D:/rules' : null) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import type { PeerState } from '../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { AgentProfile } from '../../api/types'
import { BusCommandError } from '../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { closeBlockedLaunch, showBlockedLaunch } from '../../device/blockedLaunch'
import { closeFolderPicker, pickPcFolder } from '../../device/folderPicker'
import { PhoneDialogs } from '../../device/PhoneDialogs'
import { mainPointer } from '../../device/testing/finger'
import type { LibraryActions } from '../../slots/library/libraryActions'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { resetLibraryViewStoreForTest } from '../../slots/library/libraryViewStore'
import LibraryListPane from '../../slots/library/list/LibraryListPane'
import LibraryTreePane from '../../slots/library/tree/LibraryTreePane'
import { askedLeave, confirmLeave, register } from '../../slots/settings/leaveCheck'
import LeavePrompt from '../../slots/settings/LeavePrompt'
import ApprovalPopup from '../../slots/settings/pcLink/ApprovalPopup'
import PcConnectionTab from '../../slots/settings/pcLink/PcConnectionTab'
import { PcDialogHost, type PcDialogRequest } from '../../slots/settings/pcLink/PcDialogs'
import { daemon, PC_ID, pc, state } from '../../slots/settings/pcLink/testing/dialogFixtures'
import PhoneConnectionTab from '../../slots/settings/phoneLink/PhoneConnectionTab'
import { PhoneLinkDialogHost } from '../../slots/settings/phoneLink/PhoneLinkDialogHost'
import { phoneState } from '../../slots/settings/phoneLink/testing/phoneLinkState'
import { SettingsPanelHost } from '../../slots/settings/SettingsPanelHost'
import { useAgentStore } from '../../store/agentStore'
import { usePeerStore } from '../../store/peerStore'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import { useViewStore } from '../../store/viewStore'
import AgentList from '../agent/AgentList'
import StopQuestion from '../agent/StopQuestion'
import { stopAsPerson } from '../agent/stopAgent'
import { closeAsking, giveUpClose } from '../preset/draftClose'
import DraftQuestionHost from '../preset/DraftQuestionHost'
import { PresetDraftBinding } from '../preset/presetDraftBinding'
import QuitHeldQuestion from '../preset/QuitHeldQuestion'
import { MODAL_GUARD_MS, Modal } from './Modal'
import { modalOpen } from './modalStack'
import { TabShownContext } from './tabShown'
import { pressButton } from './testing/pressButton'
import { useDialogReturn, type DialogReturn } from './useDialogReturn'

const PHONE = 'd'.repeat(56) + '77777777'
const WIRE = { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [] }
const el = (testId: string) => screen.getByTestId(testId)
const opener = () => el('opener')
const elsewhere = () => el('elsewhere')

const advance = (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
async function until<T>(find: () => T | null | undefined | false): Promise<T> {
  for (let turn = 0; turn < 50; turn++) {
    const found = find()
    if (found) return found
    await advance()
  }
  throw new Error('it did not come')
}
const shown = (testId: string) => until(() => screen.queryByTestId(testId))
async function press(target: HTMLElement) {
  pressButton(target)
  await advance()
}

let drafts: FakeDraftShell
const undo: Array<() => void> = []

interface Row {
  name: string
  /** Where the dialog is drawn, under `src/`. */
  dialog: string
  /** What mounts it; absent = the same file. */
  host?: string
  Host: () => ReactElement | null
  /** Its host stands in a tab. */
  inTab?: true
  /** Opens the dialog, with the focus where the person had it. */
  open: () => Promise<unknown> | void
  /** Closes it without a yes, in one step. */
  close: () => void
  /** What has the focus again. */
  back: () => HTMLElement
  /** What gets it when what had it — `had`, the focus put there first when given — cannot take it any more. */
  instead?: { had: () => HTMLElement; el: () => HTMLElement }
}

const clicks = (testId: string) => () => void fireEvent.click(el(testId))

// ── the PC's page and its dialogs ──
let request: (request: PcDialogRequest | null) => void = () => {}
const pcState = (over: Partial<PeerState> = {}) =>
  state({ pcs: [pc('online')], phones: [{ id: PHONE, name: 'Pixel 9', connected: false, last_connected_ms: null }], ...over })
function PcDialogTab() {
  const [asked, ask] = useState<PcDialogRequest | null>(null)
  const page = useRef<HTMLDivElement>(null)
  request = ask
  return (
    <div ref={page}>
      <PcDialogHost request={asked} state={pcState()} page={page} onClose={() => ask(null)} />
    </div>
  )
}
const pcDialog = (name: string, dialog: string, asked: PcDialogRequest, close: string): Row => ({
  name,
  dialog: `slots/settings/pcLink/${dialog}.tsx`,
  host: 'slots/settings/pcLink/PcDialogs.tsx',
  Host: PcDialogTab,
  inTab: true,
  open: () => act(() => request(asked)),
  close: clicks(close),
  back: opener,
})
const PcPage = () => (
  <SettingsPanelHost slotId="s1">
    <PcConnectionTab />
  </SettingsPanelHost>
)
const PhonePage = () => (
  <SettingsPanelHost slotId="s1">
    <PhoneConnectionTab />
  </SettingsPanelHost>
)
/** Opens the row menu of the ⋮ `testId` and takes one of its items. */
async function rowItem(testId: string, marker: string, item: string) {
  await press(await shown(testId))
  await press(document.querySelector<HTMLElement>(`[data-${marker}-item="${item}"]`)!)
}
const removal = (name: string, more: string, marker: string, confirm: string): Row => ({
  name,
  dialog: 'slots/settings/pcLink/removal.tsx',
  Host: PcPage,
  inTab: true,
  open: () => rowItem(more, marker, 'remove'),
  close: clicks(`${confirm}-cancel`),
  back: () => el(more),
})
/** A question a button of the page opens; by a click that leaves the focus elsewhere, the button still gets it. */
const fromButton = (name: string, file: string, Host: Row['Host'], button: string): Row => ({
  name,
  dialog: file,
  Host,
  inTab: true,
  open: async () => {
    await shown(button)
    if (document.activeElement === elsewhere()) fireEvent.click(el(button))
    else pressButton(el(button))
  },
  close: clicks(`${button}-cancel`),
  back: () => el(button),
  instead: { had: elsewhere, el: () => el(button) },
})

// ── the library ──
const ACTIONS = new Proxy({}, { get: () => async () => {} }) as LibraryActions
const MOUNT = { name: 'team', path: 'C:/lib/team', default: false, builtin: false, writable: true, state: 'ok' } as const
const VIEW = { folder: null, selection: [], selection_kinds: [], expanded: [], show_builtin: true, widths: [], sort_column: null, sort_descending: false, filter: [], locked: null }
const STATUS = { data: { daemon_id: 'd', mounts: [MOUNT], config: 'ok', suggested_new: '', root_generation: 1n }, error: null, isPending: false, isFetching: false }
const Library = () => (
  <LibraryQueryProvider>
    <LibraryTreePane number={1} view={VIEW} status={STATUS} actions={ACTIONS} />
  </LibraryQueryProvider>
)
const LibraryList = () => (
  <LibraryQueryProvider>
    <div data-library-slot="1">
      <LibraryListPane number={1} view={{ ...VIEW, folder: 'team' }} status={STATUS} actions={ACTIONS} />
    </div>
  </LibraryQueryProvider>
)
const listBody = () => document.querySelector<HTMLElement>('[data-library-list-body]')!
const treeEl = () => screen.getByRole('tree', { hidden: true })
const mountRow = () => screen.getByRole('treeitem', { hidden: true })
async function mountItem(item: string) {
  await until(() => screen.queryByRole('treeitem'))
  act(() => treeEl().focus())
  expect(document.activeElement).toBe(mountRow())
  fireEvent.contextMenu(mountRow().querySelector('[data-library-tree-row]')!)
  await press(await until(() => document.querySelector<HTMLElement>(`[data-library-tree-menu-item="${item}"]`)))
}
const libraryRow = (row: Pick<Row, 'name' | 'open' | 'close'> & Partial<Row>): Row => ({
  dialog: 'slots/library/tree/MountNamePrompt.tsx',
  host: 'slots/library/tree/LibraryTreePane.tsx',
  Host: Library,
  inTab: true,
  back: mountRow,
  instead: { had: mountRow, el: treeEl },
  ...row,
})

// ── the agent tree ──
const AGENT: AgentProfile = {
  id: 'p1', name: '', display_name: 'builder', parent_id: null, command: { kind: 'Harness', harness: 'claude', mode: 'Terminal', extra_args: [] },
  cwd: 'C:/a', env: [], backend_session_id: null, old_session_ids: [], epoch: 0, auto_restore: false, restart_policy: 'Never', restart_count: 0,
  failed_reason: null, last_failure: null, last_failure_reason: null, created_at: 0, last_active: 0, last_start_at: null,
}
const firstAgent = () => screen.getAllByRole('treeitem', { hidden: true })[0]
const agentRow = (row: Pick<Row, 'name' | 'dialog' | 'host' | 'close'>, item: string): Row => ({
  ...row,
  Host: AgentList,
  inTab: true,
  open: async () => {
    act(() => firstAgent().focus())
    fireEvent.contextMenu(firstAgent().querySelector('[data-agent-row]')!)
    await press(await until(() => document.querySelector<HTMLElement>(`[data-agent-row-menu-item="${item}"]`)))
  },
  back: firstAgent,
  instead: { had: firstAgent, el: treeEl },
})
function AgentListByFinger() {
  useState(() => mainPointer('finger'))
  return <AgentList />
}

const DIALOGS: Row[] = [
  agentRow({ name: 'delete an agent', dialog: 'components/agent/AgentList.tsx', close: clicks('agent-delete-cancel') }, 'cancelReserved'),
  {
    ...agentRow(
      {
        name: 'the new place of an agent, where a finger does not drag',
        dialog: 'device/MoveUnderPicker.tsx',
        host: 'components/agent/AgentList.tsx',
        close: () => void fireEvent.keyDown(document.activeElement!, { key: 'Escape' }),
      },
      'moveUnder',
    ),
    Host: AgentListByFinger,
  },
  pcDialog('add a PC', 'AddPcDialog', { kind: 'add' }, 'pc-add-close'),
  pcDialog('edit a PC', 'EditPcDialog', { kind: 'edit', id: PC_ID }, 'pc-edit-close'),
  pcDialog('add a phone', 'AddPhoneDialog', { kind: 'addPhone', id: 'e'.repeat(64) }, 'phone-add-close'),
  pcDialog('rename a phone', 'RenamePhoneDialog', { kind: 'renamePhone', id: PHONE }, 'phone-rename-close'),
  removal('remove a PC', 'pc-more', 'pc-menu', 'pc-remove'),
  removal('remove a phone', 'phone-more', 'phone-menu', 'phone-remove'),
  fromButton("a new key for this PC's ID", 'slots/settings/pcLink/PcConnectionTab.tsx', PcPage, 'pc-new-key'),
  {
    name: 'an approval, which comes by itself',
    dialog: 'slots/settings/pcLink/ApprovalPopup.tsx',
    Host: () => <ApprovalPopup />,
    open: () => {
      const asks: PeerState['requests'][number] = {
        request: 'r1',
        kind: 'add',
        summary: '',
        agent_id: null,
        agent_name: null,
        origin: null,
        asked_at_ms: 0,
        expires_in_s: 100,
        title: '',
        heading: 'Allow?',
        lines: ['Approving adds it.'],
        popup: true,
        waits_for_ready: false,
      }
      act(() => usePeerStore.getState().receive(state({ requests: [asks] })))
    },
    close: () => usePeerStore.getState().receive(state()),
    back: opener,
  },
  {
    name: "Engram's own question, opened from the PC's page",
    dialog: 'slots/settings/pcLink/ApprovalPopup.tsx',
    Host: () => (
      <>
        <PcPage />
        <ApprovalPopup />
      </>
    ),
    open: async () => {
      await shown('pc-new-key')
      const asks: PeerState['requests'][number] = {
        request: 'q1',
        kind: 'acceptList',
        summary: '',
        agent_id: null,
        agent_name: null,
        origin: null,
        asked_at_ms: 0,
        expires_in_s: null,
        title: '',
        heading: 'The list was changed',
        lines: [],
        popup: false,
        waits_for_ready: false,
        put_off: 'run',
      }
      act(() => usePeerStore.getState().receive(pcState({ state: 'list_changed_outside', requests: [asks] })))
      pressButton(el('pc-way-out'))
    },
    close: clicks('peers-question-close'),
    back: () => el('pc-way-out'),
  },
  {
    name: 'leaving a page with a typed value',
    dialog: 'slots/settings/LeavePrompt.tsx',
    Host: () => <LeavePrompt label="main" />,
    open: async () => {
      undo.push(register('s1', { commit: () => {}, hasPendingEdits: () => true, inFlight: () => [] }))
      await act(async () => void confirmLeave(['s1']))
    },
    close: clicks('leave-prompt-cancel'),
    back: opener,
  },
  ...(['add', 'edit'] as const).map(
    (kind): Row => ({
      name: `the PC of a phone: ${kind}`,
      dialog: 'slots/settings/phoneLink/PhonePcDialog.tsx',
      host: 'slots/settings/phoneLink/PhoneLinkDialogHost.tsx',
      Host: PhoneLinkDialogHost,
      open: () => act(() => usePhoneLinkStore.getState().openDialog(kind)),
      close: clicks('phone-pc-close'),
      back: opener,
    }),
  ),
  {
    ...fromButton('remove the PC of a phone', 'slots/settings/phoneLink/PhoneConnectionTab.tsx', PhonePage, 'phone-pc-more'),
    open: () => rowItem('phone-pc-more', 'phone-pc-menu', 'remove'),
    close: clicks('phone-pc-remove-cancel'),
    instead: undefined,
  },
  fromButton('a new ID for a phone', 'slots/settings/phoneLink/PhoneConnectionTab.tsx', PhonePage, 'phone-new-id'),
  libraryRow({
    name: 'the name of a folder to add',
    open: async () => {
      await press(await until(() => screen.queryByRole('button', { name: 'Add folder…' })))
      await shown('library-mount-add-overlay')
    },
    close: clicks('library-mount-add-cancel'),
    back: () => screen.getByRole('button', { name: 'Add folder…' }),
    instead: { had: () => screen.getByRole('button', { name: 'Add folder…', hidden: true }), el: treeEl },
  }),
  libraryRow({ name: 'the new name of a library folder', open: () => mountItem('rename'), close: clicks('library-mount-rename-name-cancel') }),
  libraryRow({
    name: 'the new name of a library folder, back after its plan was cancelled',
    open: async () => {
      await mountItem('rename')
      fireEvent.change(el('library-mount-rename-name-name'), { target: { value: 'crew' } })
      await press(el('library-mount-rename-name-confirm'))
      await shown('library-mount-rename-overlay')
      await advance(MODAL_GUARD_MS)
      await press(el('library-mount-rename-cancel'))
      expect(document.activeElement).toBe(el('library-mount-rename-name-name'))
      await advance(MODAL_GUARD_MS)
    },
    close: clicks('library-mount-rename-name-cancel'),
  }),
  libraryRow({
    name: 'remove a library folder',
    dialog: 'slots/library/tree/LibraryTreePane.tsx',
    host: undefined,
    open: () => mountItem('remove'),
    close: clicks('library-mount-remove-cancel'),
  }),
  libraryRow({
    name: "a file's extension, changed in the library list",
    dialog: 'slots/library/list/LibraryListPane.tsx',
    host: undefined,
    Host: LibraryList,
    open: async () => {
      const row = await until(() => document.querySelector<HTMLElement>('[data-library-list-row]'))
      act(() => listBody().focus())
      fireEvent.contextMenu(row)
      await press(await until(() => document.querySelector<HTMLElement>('[data-library-list-menu-item="rename"]')))
      const field = await until(() => screen.queryByRole('textbox', { name: 'Name' }))
      fireEvent.change(field, { target: { value: 'a.txt' } })
      await act(async () => void fireEvent.keyDown(field, { key: 'Enter' }))
    },
    close: clicks('library-rename-extension-cancel'),
    back: listBody,
    instead: undefined,
  }),
  libraryRow({
    name: 'delete an item of the library list',
    dialog: 'slots/library/list/LibraryListPane.tsx',
    host: undefined,
    Host: LibraryList,
    open: async () => {
      const row = await until(() => document.querySelector<HTMLElement>('[data-library-list-row]'))
      act(() => listBody().focus())
      fireEvent.contextMenu(row)
      await press(await until(() => document.querySelector<HTMLElement>('[data-library-list-menu-item="delete"]')))
      await shown('library-delete-overlay')
    },
    close: clicks('library-delete-cancel'),
    back: listBody,
    instead: undefined,
  }),
  libraryRow({
    name: 'discard all drafts',
    dialog: 'slots/library/tree/UnsavedDrafts.tsx',
    host: undefined,
    open: async () => {
      drafts.put('d', 'team/a.yaml', WIRE, { baseline: { ...WIRE, skills: [{ path: 'team/x', backend: null }] } })
      await act(async () => drafts.emit('drafts:changed', { daemon_id: 'd', path: 'team/a.yaml', dirty: true, saving: false }))
      await press(await shown('drafts-unsaved'))
      await press(screen.getByRole('button', { name: 'Discard All' }))
    },
    close: clicks('drafts-discard-all-cancel'),
    back: () => screen.getByRole('button', { name: 'Discard All' }),
    instead: undefined,
  }),
  {
    name: 'a folder of the PC, picked on a phone',
    dialog: 'device/FolderPickerDialog.tsx',
    host: 'device/PhoneDialogs.tsx',
    Host: PhoneDialogs,
    open: () => act(() => void pickPcFolder('Folder')),
    close: clicks('folder-picker-cancel'),
    back: opener,
  },
  {
    name: 'a refused start, on a phone',
    dialog: 'device/BlockedLaunchDialog.tsx',
    host: 'device/PhoneDialogs.tsx',
    Host: PhoneDialogs,
    open: () => act(() => showBlockedLaunch('a1', [])),
    close: clicks('blocked-launch-close'),
    back: opener,
  },
  {
    name: 'stopping an agent that works',
    dialog: 'components/agent/StopQuestion.tsx',
    Host: StopQuestion,
    open: () => act(async () => void stopAsPerson('a1')),
    close: clicks('agent-stop-cancel'),
    back: opener,
  },
  {
    name: 'closing a view of an unsaved draft',
    dialog: 'components/preset/DraftQuestionHost.tsx',
    Host: DraftQuestionHost,
    open: async () => {
      drafts.put('d', 'team/p.yaml', WIRE, { baseline: { ...WIRE, skills: [{ path: 'team/x', backend: null }] } })
      const view = document.createElement('div')
      document.body.append(view)
      const binding = new PresetDraftBinding('d', 'team/p.yaml', { reread: () => {}, element: () => view })
      undo.push(() => {
        binding.stop()
        view.remove()
      })
      binding.start()
      await until(() => binding.dirty)
      act(() => void closeAsking(view, () => true))
    },
    close: clicks('draft-close-cancel'),
    back: opener,
  },
  {
    name: 'closing a plain terminal something runs in',
    dialog: 'components/preset/DraftQuestionHost.tsx',
    Host: DraftQuestionHost,
    open: async () => {
      const tab = document.createElement('div')
      tab.dataset.viewId = 'v1'
      tab.innerHTML = '<div data-slot-id="s1" data-slot-terminal="t1"></div>'
      document.body.append(tab)
      const { terminalsLeaving } = useViewStore.getState()
      useViewStore.setState({ terminalsLeaving: async () => ({ leaving: ['t1'], busy: ['t1'] }) })
      undo.push(() => {
        useViewStore.setState({ terminalsLeaving })
        tab.remove()
      })
      await act(async () => void closeAsking(tab, () => true))
    },
    close: clicks('terminal-close-cancel'),
    back: opener,
  },
  {
    name: 'a quit held for a draft, which comes by itself',
    dialog: 'components/preset/QuitHeldQuestion.tsx',
    Host: QuitHeldQuestion,
    open: async () => {
      const put = (dirty: boolean) => drafts.put('d', 'team/q.yaml', WIRE, dirty ? { baseline: { ...WIRE, skills: [{ path: 'team/x', backend: null }] } } : {})
      put(true)
      await act(async () => drafts.emit('drafts:quit-held', { hold: 7, drafts: [{ daemon_id: 'd', path: 'team/q.yaml', saving: false }] }))
      await shown('quit-held-overlay')
      await advance(MODAL_GUARD_MS)
    },
    // Its draft was saved elsewhere: the one end of it that needs no answer of the shell.
    close: () => drafts.emit('drafts:changed', { daemon_id: 'd', path: 'team/q.yaml', dirty: false, saving: false }),
    back: opener,
  },
]
const ROWS = DIALOGS.map(row => [row.name, row] as const)

let showTab: (shown: boolean) => void = () => {}

/** The host in a tab, the opener and another button beside it; the dialog open, opened with the focus on `from` where the row does not say. */
async function open(row: Row, from: () => HTMLElement = opener) {
  const { Host } = row
  function Tab() {
    const [tabShown, setTabShown] = useState(true)
    showTab = setTabShown
    return (
      <TabShownContext value={tabShown}>
        <Host />
      </TabShownContext>
    )
  }
  render(
    <>
      <button data-testid="opener" />
      <div className="engram-slot-frame" data-slot-id="s1">
        <div tabIndex={-1}>
          <Tab />
        </div>
      </div>
      <button data-testid="elsewhere" />
    </>,
  )
  await advance()
  act(() => from().focus())
  await row.open()
  await until(modalOpen)
  expect(document.activeElement?.closest('[aria-modal]')).not.toBeNull()
}

async function close(row: Row, then?: () => void) {
  act(() => {
    row.close()
    then?.()
  })
  await until(() => !modalOpen())
  await advance()
}

// The library list draws the rows that fit its height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
  else delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight
})

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
  daemon.install(client.peerCommand)
  daemon.listed = pcState()
  usePhoneLinkStore.setState({ link: phoneState(), pcSilent: false, dialog: null })
  resetLibraryViewStoreForTest()
  useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [AGENT, { ...AGENT, id: 'p2', created_at: 1 }], profilesLoaded: true })
  drafts = installFakeDraftShell()
  const plan = { mount: 'team', to: 'crew', files: [], unread: [], agents: [], whole_files: true, already_pointing: { presets: 0, agents: 0 } }
  refusal.rename = new BusCommandError({
    code: 'CONFLICT',
    message: 'unconfirmed',
    args: { code: 'mount-rename-unconfirmed', args: { plan, root_generation: 4, plan_digest: 'dg' } },
  })
})
afterEach(() => {
  act(() => askedLeave()?.settle(false))
  act(() => {
    closeFolderPicker()
    closeBlockedLaunch()
  })
  cleanup()
  giveUpClose()
  for (const go of undo.splice(0)) go()
  removeFakeDraftShell()
  clearLibraryQueriesForTest()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe.each(ROWS)('after the dialog "%s"', (_name, row) => {
  it('the focus is back where it was', async () => {
    await open(row)
    await close(row)
    expect(document.activeElement).toBe(row.back())
  })

  it('it stays where the act of the answer put it', async () => {
    await open(row)
    await close(row, () => elsewhere().focus())
    expect(document.activeElement).toBe(elsewhere())
  })

  if (row.inTab)
    it('it does not go into a tab that is not shown', async () => {
      await open(row)
      act(() => showTab(false))
      await close(row)
      expect(document.activeElement).toBe(document.body)
    })

  const { instead } = row
  if (instead)
    it('it goes to what the host names when what had it cannot take it', async () => {
      await open(row, () => (instead.had === elsewhere ? elsewhere() : opener()))
      if (instead.had() !== instead.el()) instead.had().setAttribute('inert', '')
      await close(row)
      expect(instead.el().contains(document.activeElement)).toBe(true)
    })
})

describe('useDialogReturn', () => {
  let ask: (...dialogs: string[]) => void = () => {}
  /** Two hosts: `a` under `b` where both are open. */
  function Hosts({ a }: { a?: () => DialogReturn }) {
    const [asked, setAsked] = useState<string[]>([])
    ask = (...dialogs) => act(() => setAsked(dialogs))
    return (
      <>
        <One name="a" open={asked.includes('a')} returning={a?.() ?? {}} />
        <One name="b" open={asked.includes('b')} returning={{ fallback: () => screen.queryByTestId('in-page') }} />
      </>
    )
  }
  function One({ name, open, returning }: { name: string; open: boolean; returning: DialogReturn }) {
    useDialogReturn(open, returning)
    if (!open) return null
    return (
      // As a dialog that puts its own focus right when it is on top again.
      <Modal testId={name} labelledBy={name} onBack="must-answer" onTopAgain={() => el(`${name}-first`).focus()}>
        <h2 id={name}>{name}</h2>
        <button data-testid={`${name}-first`} />
        <button data-testid={`${name}-second`} />
      </Modal>
    )
  }
  let rows: (has: boolean) => void = () => {}
  /** The page and its hosts, drawn anew as one; `rows(false)` takes the opener away. */
  const mount = (a?: () => DialogReturn) => {
    const page = (has: boolean) => (
      <>
        {has && <button data-testid="opener" />}
        <button data-testid="in-page" />
        <Hosts a={a} />
      </>
    )
    const { rerender } = render(page(true))
    rows = has => rerender(page(has))
    act(() => opener().focus())
  }

  it('closed over another dialog, it goes to the very element of that dialog, not to where that dialog starts', () => {
    mount()
    ask('a')
    act(() => el('a-second').focus())
    ask('a', 'b')
    expect(el('b').contains(document.activeElement)).toBe(true)
    ask('a')
    expect(document.activeElement).toBe(el('a-second'))
  })

  it('closed under another dialog, it leaves the focus in that one, whatever it names', () => {
    mount(() => ({ fallback: () => el('in-page') }))
    ask('a')
    ask('a', 'b')
    const focused = document.activeElement
    ask('b')
    expect(document.activeElement).toBe(focused)
    expect(el('b').contains(focused)).toBe(true)
  })

  it('an opener it names goes before what had the focus; when it names none, that has it', () => {
    let named: HTMLElement | null = null
    mount(() => ({ opener: named }))
    ask('a')
    ask()
    expect(document.activeElement).toBe(opener())
    named = el('in-page')
    ask('a')
    ask()
    expect(document.activeElement).toBe(el('in-page'))
  })

  it('what had it goes after the return: with the focus on it the fallback has it, else nothing moves', () => {
    mount(() => ({ fallback: () => el('in-page') }))
    ask('a')
    ask()
    expect(document.activeElement).toBe(opener())
    rows(false)
    expect(document.activeElement).toBe(el('in-page'))

    rows(true)
    act(() => opener().focus())
    ask('a')
    ask()
    act(() => opener().blur())
    rows(false)
    expect(document.activeElement).toBe(document.body)
  })

  it('opened with the focus nowhere, it gives the fallback the focus once and not again when the person leaves it', () => {
    mount(() => ({ fallback: () => el('in-page') }))
    act(() => opener().blur())
    ask('a')
    ask()
    expect(document.activeElement).toBe(el('in-page'))
    act(() => el('in-page').blur())
    rows(true)
    expect(document.activeElement).toBe(document.body)
  })

  it('the dialog beneath keeps its own opener after one over it gave it the focus', () => {
    // `b` names a fallback: it must not take the focus as `a`, which had it from `b`, closes.
    mount()
    ask('a')
    ask('a', 'b')
    ask('a')
    ask()
    expect(document.activeElement).toBe(opener())
  })

  it('moves nothing before a dialog was open', () => {
    mount(() => ({ fallback: () => el('in-page') }))
    act(() => opener().blur())
    ask()
    expect(document.activeElement).toBe(document.body)
  })
})

describe('the table', () => {
  const SRC = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/src/`
  const sources = ts.sys
    .readDirectory(SRC, ['.tsx'])
    .map(path => path.replace(/\\/g, '/').slice(SRC.length))
    .filter(path => !/\.test\.tsx$|\/testing\//.test(path))
    .map(path => ({ path, text: ts.sys.readFile(SRC + path) ?? '' }))
  /** The file of every tag `names` in the code, one for each. */
  const drawing = (...names: string[]) => {
    const tag = new RegExp(`<(?:${names.join('|')})\\b`)
    const count = (node: ts.Node): number => {
      let found = (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && names.includes(node.tagName.getText()) ? 1 : 0
      ts.forEachChild(node, child => void (found += count(child)))
      return found
    }
    return sources
      .filter(({ text }) => tag.test(text))
      .flatMap(({ path, text }) => Array<string>(count(ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX))).fill(path))
      .sort()
  }
  /** The files of the table with more dialog tags than one. */
  const TAGS: Record<string, number> = {
    // Remove, and a new ID.
    'slots/settings/phoneLink/PhoneConnectionTab.tsx': 2,
    // One opening: the question, and what stands in its place while the draft saves.
    'components/preset/QuitHeldQuestion.tsx': 2,
    // About a draft, and about the plain terminals: one opening, one host.
    'components/preset/DraftQuestionHost.tsx': 2,
  }
  const PARTS = ['components/ui/Dialog.tsx', 'components/ui/ConfirmDialog.tsx']
  /** Drawn by a host that is not in the table, and why. */
  const APART: Record<string, string> = {
    'components/layout/RestoreModal.tsx': 'its host `AppLayout` gives it back (`RestoreModal.test.tsx`)',
    'components/slot/SlotPicker.tsx': 'gives it back after a dismissal alone; a choice sends it into the filled slot (ADR-0577)',
  }
  // A question asked through `useConfirm` has it without the caller's doing.
  const direct = DIALOGS.filter(({ dialog }) => /<(?:Modal|Dialog|ConfirmDialog)\b/.test(sources.find(({ path }) => path === dialog)?.text ?? ''))

  it('counts every dialog that is drawn', () => {
    const drawn = drawing('Modal', 'Dialog', 'ConfirmDialog').filter(path => !PARTS.includes(path))
    const listed = [...new Set([...direct.map(row => row.dialog), ...Object.keys(APART)])]
    expect(drawn).toEqual(listed.flatMap(path => Array<string>(TAGS[path] ?? 1).fill(path)).sort())
  })

  it.each([...new Map(DIALOGS.map(({ dialog, host = dialog }) => [dialog, host]))])('%s is mounted by its host alone, which gives the focus back', (dialog, host) => {
    expect(sources.find(({ path }) => path === host)?.text).toMatch(/\b(?:useDialogReturn|useConfirm)\(/)
    if (host !== dialog) expect(drawing(dialog.slice(dialog.lastIndexOf('/') + 1, -'.tsx'.length))).toEqual([host])
  })
})
