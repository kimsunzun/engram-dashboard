// The failure bands (failure-reporting rule a): of a failed "Create agent" that no agent row carries (ADR-0550 decision 1), of a refused tab move, and the
//   order of all. The command-failure bands' own tests are in `KeybindingNotices.test.tsx`.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { LaunchRefusedError, OutcomeUnknownError } from '../../api/agentClient'
import { clearTabMoveFailure, reportTabMoveFailure } from '../../device/tabMoveFailure'
import { setLanguage, t } from '../../i18n'
import { __resetKeyFailuresForTest, reportKeyFailure } from '../../keymap/keyFailures'
import { clearCreateFailures, reportCreateFailure } from '../../lib/createFailures'
import { blockReasonText } from '../../lib/launchText'
import NoticeOverlay from './NoticeOverlay'

afterEach(() => {
  cleanup()
  clearCreateFailures()
  clearTabMoveFailure()
  __resetKeyFailuresForTest()
  setLanguage('en')
})

const reasons = [
  { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} },
  { kind: 'missing', item: 'team/gone.md', via: [], code: 'not-found', args: {} },
]
const lines = () => screen.getAllByRole('alert').map(band => band.firstElementChild?.textContent)

describe('the bands of a failed "Create agent"', () => {
  it("a launch block writes every reason in the block window's words, not the daemon's text, and follows a language switch", () => {
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    act(() => reportCreateFailure(new LaunchRefusedError('launch blocked: raw', { reasons }, null)))
    const expected = () => t('agentTree.createFailed', { err: reasons.map(blockReasonText).join('; ') })
    expect(lines()).toEqual([expected()])
    const english = expected()
    act(() => setLanguage('ko'))
    expect(expected()).not.toBe(english)
    expect(lines()).toEqual([expected()])
  })

  it('any other refusal writes its own text; a saved agent is said to be there; a lost answer is not called a failure', () => {
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    act(() => {
      reportCreateFailure(new Error('spawn failed: chat launch refused: not found'))
      reportCreateFailure('not connected')
      reportCreateFailure(new LaunchRefusedError('the program was not found', null, 'made'))
      reportCreateFailure(new OutcomeUnknownError('no reply'))
    })
    expect(lines()).toEqual([
      'Could not create the agent: spawn failed: chat launch refused: not found',
      'Could not create the agent: not connected',
      'The agent was created but not started: the program was not found',
    ])
    // A warning, announced as one — not among the alerts.
    const warning = screen.getByRole('status')
    expect(warning.firstElementChild?.textContent).toBe('The agent may still be created — check the agent tree.')
    expect(warning.className).toContain('band-warning')
  })

  it('✕ closes that band alone', () => {
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    act(() => {
      reportCreateFailure(new Error('one'))
      reportCreateFailure(new Error('two'))
    })
    fireEvent.click(screen.getAllByRole('button', { name: 'Dismiss agent notice' })[0])
    expect(lines()).toEqual(['Could not create the agent: two'])
  })
})

describe('the band of a refused tab move', () => {
  it('is the last one only, follows a language switch, and goes with ✕ or the next move', () => {
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    act(() => reportTabMoveFailure('one'))
    act(() => reportTabMoveFailure('two'))
    expect(lines()).toEqual([t('touch.tabMoveFailed', { err: 'two' })])
    expect(screen.getByRole('alert').getAttribute('data-tab-move-failure')).toBe('')
    expect(screen.getByRole('alert').className).toContain('band-danger')
    act(() => setLanguage('ko'))
    expect(lines()).toEqual([t('touch.tabMoveFailed', { err: 'two' })])
    fireEvent.click(screen.getByRole('button', { name: t('touch.dismissTabMoveFailed') }))
    expect(screen.queryByRole('alert')).toBeNull()
    act(() => reportTabMoveFailure('three'))
    act(() => clearTabMoveFailure())
    expect(screen.queryByRole('alert')).toBeNull()
  })
})

it('the bands stand in the order create, tab move, command, whichever came first; closing one leaves the others', () => {
  render(<NoticeOverlay>{null}</NoticeOverlay>)
  act(() => {
    reportKeyFailure({ key: null, commandId: 'x', message: 'm' })
    reportTabMoveFailure('why')
    reportCreateFailure(new Error('one'))
  })
  const marks = () => screen.getAllByRole('alert').map(band => ['data-create-failure', 'data-tab-move-failure', 'data-key-failure'].find(mark => band.hasAttribute(mark)))
  expect(marks()).toEqual(['data-create-failure', 'data-tab-move-failure', 'data-key-failure'])
  fireEvent.click(screen.getByRole('button', { name: t('touch.dismissTabMoveFailed') }))
  expect(marks()).toEqual(['data-create-failure', 'data-key-failure'])
})
