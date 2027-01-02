// App boot with the real event bus: what reaches a window whose daemon attach has not answered.

import { StrictMode } from 'react'
import { act, render, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import type { ViewSnapshot } from './api/layoutTypes'

const shell = vi.hoisted(() => ({
  listen: vi.fn(async (_event: string, _heard: (e: { payload: unknown }) => void) => () => {}),
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: shell.listen }))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: () => new Promise(() => {}),
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('./api/clientFactory', () => ({
  attachDaemonAtBoot: () => new Promise(() => {}),
  waitForTransportInit: async () => {},
  agentClient: new Proxy({ connectionState: 'down' } as Record<string, unknown>, {
    get: (known, name: string) => known[name] ?? (name.startsWith('on') ? () => () => {} : () => new Promise(() => {})),
  }),
}))
vi.mock('./theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
vi.mock('./commands/keybindings', () => ({ installKeybindings: () => () => {} }))
vi.mock('./commands/viewCommandBridge', () => ({ installViewCommandBridge: () => () => {} }))
vi.mock('./commands/agentLinks', () => ({ installAgentRowAnswers: () => () => {}, AGENT_ROW_COMMAND: 'agentTree.select' }))
vi.mock('./commands/contributions', () => ({}))
vi.mock('./components/layout/AppLayout', () => ({ default: () => null }))
vi.mock('./pages/PopoutPage', () => ({ default: () => null }))

import App from './App'
import { useViewStore } from './store/viewStore'

it('a layout change made while the attach has not answered reaches the window, heard once also in StrictMode', async () => {
  render(
    <StrictMode>
      <App />
    </StrictMode>,
  )
  await act(async () => {})
  const heard = () => shell.listen.mock.calls.filter(([event]) => event === 'layout:updated')
  await waitFor(() => expect(heard()).toHaveLength(1))

  const change = { view_id: 'v1', layout: { type: 'slot', id: 's1' }, slot_spatial: [], slot_generations: [], version: 2 }
  heard()[0][1]({ payload: change as unknown as ViewSnapshot })
  expect(useViewStore.getState().layouts.v1?.version).toBe(2)
})
