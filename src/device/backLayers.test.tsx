// What Back closes, in which order, and what it does not touch. The popups with an own answer are tested beside each of them.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConfirmDialog } from '../components/ui/ConfirmDialog'
import ContextMenu from '../components/ui/ContextMenu'
import FloatingLayer from '../components/ui/FloatingLayer'
import { Modal, MODAL_GUARD_MS } from '../components/ui/Modal'
import { resetModalCloseForTest } from '../components/ui/modalStack'
import { TabShownContext } from '../components/ui/tabShown'
import { answerBack, backLayerOpen, useBackLayer, type BackAnswer } from './backLayers'

beforeEach(() => {
  vi.useFakeTimers()
  resetModalCloseForTest()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  expect(backLayerOpen()).toBe(false)
})

const back = () => {
  let taken = false
  act(() => {
    taken = answerBack()
  })
  return taken
}

function Layer({ answer }: { answer: BackAnswer | null }) {
  useBackLayer(answer)
  return null
}

it('the newest layer answers, then the one before it, and with none open Back is not taken', () => {
  const calls: string[] = []
  const both = (second: boolean) => (
    <>
      <Layer answer={() => calls.push('first')} />
      {second && <Layer answer={() => calls.push('second')} />}
    </>
  )
  const { rerender, unmount } = render(both(true))
  expect(back()).toBe(true)
  rerender(both(false))
  expect(back()).toBe(true)
  unmount()
  expect(back()).toBe(false)
  expect(calls).toEqual(['second', 'first'])
})

it('a layer that has to be answered keeps Back and hands it to nobody beneath', () => {
  const beneath = vi.fn()
  render(
    <>
      <Layer answer={beneath} />
      <Layer answer="must-answer" />
    </>,
  )
  expect(back()).toBe(true)
  expect(beneath).not.toHaveBeenCalled()
})

it('a component is a layer only while it has an answer', () => {
  const { rerender } = render(<Layer answer={null} />)
  expect(back()).toBe(false)
  rerender(<Layer answer={() => {}} />)
  expect(back()).toBe(true)
  rerender(<Layer answer={null} />)
  expect(back()).toBe(false)
})

it('a modal the person opened closes on Back at once', () => {
  const onBack = vi.fn()
  render(
    <Modal testId="m" labelledBy="t" onBack={onBack}>
      <h2 id="t">m</h2>
    </Modal>,
  )
  back()
  expect(onBack).toHaveBeenCalledTimes(1)
})

it('a modal that came up by itself takes Back but does nothing in its first second', async () => {
  const onBack = vi.fn()
  render(
    <Modal testId="m" labelledBy="t" appearedByItself onBack={onBack}>
      <h2 id="t">m</h2>
    </Modal>,
  )
  expect(back()).toBe(true)
  expect(onBack).not.toHaveBeenCalled()
  await act(async () => void (await vi.advanceTimersByTimeAsync(MODAL_GUARD_MS)))
  back()
  expect(onBack).toHaveBeenCalledTimes(1)
})

it('Back is Cancel in the yes/no dialog, and is held while its act runs', () => {
  const onAnswer = vi.fn()
  const dialog = (waiting: boolean) => (
    <ConfirmDialog
      testId="c"
      title="?"
      confirmLabel="Go"
      waiting={{ wait: { waiting, shown: waiting, tag: null, run: vi.fn() } as never, busyLabel: 'Going…' }}
      onAnswer={onAnswer}
    />
  )
  const { rerender } = render(dialog(true))
  expect(back()).toBe(true)
  expect(onAnswer).not.toHaveBeenCalled()
  rerender(dialog(false))
  back()
  expect(onAnswer.mock.calls).toEqual([['cancel']])
})

it('a floating box is a layer unless it says it is none, and not while its tab is hidden', () => {
  const onBack = vi.fn()
  const box = (answer: (() => void) | 'not-a-layer', shown: boolean) => (
    <TabShownContext value={shown}>
      <FloatingLayer anchor={{ kind: 'point', x: 0, y: 0 }} onBack={answer} />
    </TabShownContext>
  )
  const { rerender } = render(box('not-a-layer', true))
  expect(backLayerOpen()).toBe(false)
  expect(back()).toBe(false)
  rerender(box(onBack, false))
  expect(back()).toBe(false)
  rerender(box(onBack, true))
  expect(back()).toBe(true)
  expect(onBack).toHaveBeenCalledTimes(1)
})

it('a layer Back passes by leaves it to the one beneath', () => {
  const onBack = vi.fn()
  render(
    <>
      <Layer answer={onBack} />
      <FloatingLayer anchor={{ kind: 'point', x: 0, y: 0 }} onBack="not-a-layer" />
    </>,
  )
  expect(back()).toBe(true)
  expect(onBack).toHaveBeenCalledTimes(1)
})

it('Back closes an open submenu first and the menu next', () => {
  function Host() {
    const [open, setOpen] = useState(true)
    return open ? (
      <ContextMenu x={0} y={0} onClose={() => setOpen(false)} items={[{ id: 'new', label: 'New', children: [{ id: 'a', label: 'A' }] }]} />
    ) : null
  }
  render(<Host />)
  fireEvent.mouseEnter(screen.getByText('New').closest('[role="none"]')!)
  expect(screen.queryByText('A')).not.toBeNull()
  back()
  expect(screen.queryByText('A')).toBeNull()
  expect(screen.queryByText('New')).not.toBeNull()
  back()
  expect(screen.queryByText('New')).toBeNull()
})
