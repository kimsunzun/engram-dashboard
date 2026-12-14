// Fixtures of the PC connection tab's dialog tests (`AddPcDialog.test`, `EditPcDialog.test`, `PcDialogs.test`): a peer state, a fake
//   daemon behind the test file's mocked `agentClient.peerCommand`, and the tab's side of the dialog seam over the real peer store —
//   with the panel's real Remove guards (`RemoveGuards`), whose section lines are recorded in `seam.lines`.

import { act, fireEvent, render } from '@testing-library/react'
import { useState, type ReactElement } from 'react'
import { vi, type Mock } from 'vitest'

import type { PeerState } from '../../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { usePeerStore } from '../../../../store/peerStore'
import { RemoveGuards, type OthersLine } from '../PcConnectionTab'
import { PcDialogHost, type PcDialogRequest } from '../PcDialogs'
import { HOLD_MS } from '../peerUi'

export const MY_ID = 'a'.repeat(64)
export const PC_ID = 'b'.repeat(56) + '12345678'

export function state(over: Partial<PeerState> = {}): PeerState {
  return {
    state: 'ready',
    reason: null,
    id: MY_ID,
    addresses: [],
    network: {
      enabled: true,
      lan: true,
      relay_on: false,
      relay: 'default',
      direct: false,
      port: null,
      listen_port: 47120,
      lookup_on: false,
      address_lookup: 'default',
      lan_name: null,
    },
    name: 'DESKTOP-1',
    endpoint: 'up',
    endpoint_error: null,
    pcs: [],
    knocks: [],
    nearby: [],
    requests: [],
    actions: [],
    ...over,
  }
}

export function pc(online: string, over: Partial<PeerState['pcs'][number]> = {}): PeerState['pcs'][number] {
  return { id: PC_ID, name: 'office', address: null, online, warning: null, directory: 'unknown', agents: [], last_connected_ms: null, ...over }
}

type PeerCommand = Mock<(name: string, args: Record<string, unknown>) => Promise<unknown>>

/**
 * A fake daemon: `peer.list` answers the last pushed state (so the read after each command brings nothing older), every other command
 * its entry in `answers` (absent = `{}`) — an entry may throw (a refusal) or return a promise (an answer that comes later).
 */
export const daemon = {
  listed: state(),
  answers: {} as Record<string, (args: Record<string, unknown>) => unknown>,
  install(peerCommand: PeerCommand) {
    daemon.listed = state()
    daemon.answers = {}
    usePeerStore.setState({ state: null, broadcasts: 0, readFailed: false, drops: 0 })
    peerCommand.mockImplementation(async (name: string, args: Record<string, unknown>) => {
      if (name === 'peer.list') return daemon.listed
      const answer = daemon.answers[name]
      return answer ? answer(args) : {}
    })
  },
  /** What was sent for `name`, in order. */
  sent(peerCommand: PeerCommand, name: string): Record<string, unknown>[] {
    return peerCommand.mock.calls.filter(c => c[0] === name).map(c => c[1])
  },
}

/** A pushed state, as the store receives it. */
export function push(s: PeerState) {
  daemon.listed = s
  act(() => usePeerStore.getState().receive(s))
}

/**
 * The tab's side of the seam: the store's state and a request, cleared when the dialog closes (`seam.closed` counts it); the Other PCs
 * section lines the Remove guards set, in order (`seam.lines`).
 */
export const seam = {
  closed: 0,
  lines: [] as (OthersLine | undefined)[],
  ask: (_request: PcDialogRequest | null) => {},
}

function Tab({ first }: { first: PcDialogRequest | null }) {
  const [request, setRequest] = useState<PcDialogRequest | null>(first)
  const s = usePeerStore(x => x.state)
  seam.ask = setRequest
  if (s === null) return null
  return (
    <RemoveGuards ids={s.pcs.map(pc => pc.id)} showLine={line => seam.lines.push(line)}>
      <PcDialogHost
        request={request}
        state={s}
        onClose={() => {
          seam.closed += 1
          setRequest(null)
        }}
      />
    </RemoveGuards>
  )
}

/** Opens `request` (`null` = none yet) over `s`, the tab rendered inside `wrapper` when given. */
export async function open(request: PcDialogRequest | null, s: PeerState = state(), wrapper?: (tab: ReactElement) => ReactElement) {
  seam.closed = 0
  seam.lines = []
  push(s)
  const tab = <Tab first={request} />
  render(wrapper ? wrapper(tab) : tab)
  await act(async () => {})
}

/** Asks for another dialog (or none), as a press in the tab does. */
export async function ask(request: PcDialogRequest | null) {
  act(() => seam.ask(request))
  await act(async () => {})
}

export async function pastHold() {
  await act(async () => {
    vi.advanceTimersByTime(HOLD_MS)
  })
}

export async function advance(ms: number) {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}

export async function click(el: HTMLElement) {
  fireEvent.click(el)
  await act(async () => {})
}

export function type(el: HTMLElement, value: string) {
  fireEvent.change(el, { target: { value } })
}

export const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'

/** A promise and its resolve — an answer that comes when the test says. */
export function later<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return { promise, resolve }
}
