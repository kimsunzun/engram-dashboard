// Another PC on a phone (ADR-0554): what a window holds of the daemon goes, through the event bus, and nothing still being read of it comes back.

import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { UsageLimitSnapshot } from '../../crates/engram-dashboard-protocol/bindings/UsageLimitSnapshot'
import type { AgentInfo, AgentProfile } from '../api/types'

const h = vi.hoisted(() => ({
  replaced: null as (() => void) | null,
  state: null as ((s: string) => void) | null,
  answers: {} as Record<string, () => Promise<unknown>>,
}))
vi.mock('../api/clientFactory', () => {
  const answer = (name: string, otherwise: unknown) => () => h.answers[name]?.() ?? Promise.resolve(otherwise)
  const own: Record<string, unknown> = {
    connectionState: 'connected',
    onDaemonReplaced: (cb: () => void) => {
      h.replaced = cb
      return () => {}
    },
    onConnectionStateChange: (cb: (s: string) => void) => {
      h.state = cb
      return () => {}
    },
    getUsageSnapshot: answer('usage', { socketEpoch: 0, snapshots: [] }),
    getCachedPeerState: answer('peerState', null),
    getCachedPeerAgents: answer('peerAgents', null),
    peerCommand: answer('peer.list', {}),
    getAgents: answer('agents', []),
    listProfiles: answer('profiles', []),
    busCommand: answer('bus', { harnesses: [] }),
  }
  return { agentClient: new Proxy(own, { get: (target, name: string) => target[name] ?? (() => () => {}) }) }
})
vi.mock('./viewStore', () => ({
  subscribeViewEvents: () => ({ dispose: () => {}, ready: Promise.resolve() }),
  initMainWindowFromBackend: async () => {},
}))

import { keyFailures, reportKeyFailure } from '../keymap/keyFailures'
import { createFailures, reportCreateFailure } from '../lib/createFailures'
import { queueLaunchNotices, useLaunchNoticeQueue } from '../lib/launchNoticeQueue'
import { fetchPresetPreviewFolder } from '../slots/library/libraryQueries'
import { reportSettingFailure, settingFailures } from '../slots/settings/settingFailures'
import { useAgentStore } from './agentStore'
import { initEventBus } from './eventBus'
import { useHarnessStore } from './harnessStore'
import { useInterruptStore } from './interruptStore'
import { usePeerStore } from './peerStore'
import { useRuntimeStore } from './runtimeStore'
import { useTerminalStore } from './terminalStore'
import { useUsageStore } from './usageStore'

const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve()
}
const usage = { vendor: 'claude', revision: 3, state: { kind: 'Ready' } } as unknown as UsageLimitSnapshot
const pc = (name: string) => ({ state: 'ready', pcs: [{ id: name, name, online: 'online' }], requests: [] }) as unknown as PeerState

beforeEach(async () => {
  h.answers = {}
  await initEventBus()
  await settle()
})

describe('dropDaemonCopies', () => {
  it('empties every store of the daemon, the marks that it was loaded included', async () => {
    useAgentStore.getState().setAgents([{ id: 'a' } as AgentInfo])
    useAgentStore.getState().setProfiles([{ id: 'a' } as AgentProfile])
    useAgentStore.getState().setSelectedAgent('a')
    useHarnessStore.setState({ rows: [], asked: true })
    useRuntimeStore.setState({ snapshot: { revision: 4 } as never, revision: 4, socketEpoch: 2, answered: true })
    useUsageStore.getState().merge(usage, 2)
    usePeerStore.getState().receive(pc('A'))
    usePeerStore.getState().receiveAgents({ pcs: [{ id: 'A' }] } as never)
    useTerminalStore.getState().setTerminals([{ id: 't' } as never])
    queueLaunchNotices('a', [{}] as never, null)
    useInterruptStore.getState().watch('a')
    useInterruptStore.getState().begin('a', Promise.resolve())
    reportCreateFailure(new Error('no reply'))
    reportKeyFailure({ key: null, commandId: 'agent.kill', message: null })
    for (const keptBy of ['daemon', 'shell'] as const) reportSettingFailure({ setting: { id: keptBy, name: () => '', keptBy }, noAnswer: false, words: () => '' })
    expect([useInterruptStore.getState().pending, createFailures(), keyFailures()].map(held => Object.keys(held).length)).toEqual([1, 1, 1])
    // A library read that is still out: a second one of the same key would wait for it.
    h.answers.bus = () => new Promise(() => {})
    void fetchPresetPreviewFolder('C:/x').catch(() => {})
    await settle()
    const before = useAgentStore.getState().daemon

    h.replaced!()

    expect(useAgentStore.getState()).toMatchObject({ agents: [], agentsLoaded: false, profiles: [], profilesLoaded: false, selectedAgentId: null, daemon: before + 1 })
    // A view that showed the harnesses still wants them.
    expect(useHarnessStore.getState()).toMatchObject({ rows: null, asked: true })
    expect(useRuntimeStore.getState()).toMatchObject({ snapshot: null, revision: null, answered: false })
    expect(useUsageStore.getState().vendors).toEqual({})
    expect(useTerminalStore.getState()).toMatchObject({ terminals: [], loaded: false })
    expect(usePeerStore.getState()).toMatchObject({ state: null, readFailed: false, listedPcs: [] })
    expect(usePeerStore.getState().agentsByPc.size).toBe(0)
    expect(useLaunchNoticeQueue.getState()).toMatchObject({ pending: [], entries: [] })
    expect(useInterruptStore.getState().pending).toEqual({})
    expect(createFailures()).toEqual([])
    expect(keyFailures()).toEqual([])
    // What the phone itself keeps is not the daemon's.
    expect(settingFailures().map(failure => failure.setting.id)).toEqual(['shell'])
    let read: unknown
    h.answers.bus = async () => 'new'
    void fetchPresetPreviewFolder('C:/x').then(answer => (read = answer))
    await settle()
    expect(read).toBe('new')
  })

  it('an answer about the old daemon that comes afterwards is dropped', async () => {
    const late: Record<string, (value: unknown) => void> = {}
    for (const name of ['usage', 'peerState', 'peerAgents', 'peer.list']) {
      h.answers[name] = () => new Promise(resolve => (late[name] = resolve))
    }
    const reads = [
      useUsageStore.getState().pull(),
      usePeerStore.getState().fetchCached(),
      usePeerStore.getState().fetchCachedAgents(),
      usePeerStore.getState().read(),
    ]
    await settle()
    h.replaced!()
    late.usage({ socketEpoch: 2, snapshots: [usage] })
    late.peerState(pc('A'))
    late.peerAgents({ pcs: [{ id: 'A' }] })
    late['peer.list'](pc('A'))
    await Promise.all(reads)
    expect(useUsageStore.getState().vendors).toEqual({})
    expect(usePeerStore.getState()).toMatchObject({ state: null, listedPcs: [] })
    expect(usePeerStore.getState().agentsByPc.size).toBe(0)
  })

  it('the next daemon fills them again when its link comes up', async () => {
    h.replaced!()
    h.state!('down')
    h.answers.agents = async () => [{ id: 'b' }]
    h.answers.profiles = async () => [{ id: 'b' }]
    h.state!('connected')
    await settle()
    expect(useAgentStore.getState()).toMatchObject({ agents: [{ id: 'b' }], agentsLoaded: true, profilesLoaded: true })
  })
})
