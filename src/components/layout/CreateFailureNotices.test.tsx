// The bands of a failed "Create agent" that no agent row carries (ADR-0550 decision 1, failure-reporting rule a).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { LaunchRefusedError, OutcomeUnknownError } from '../../api/agentClient'
import { setLanguage, t } from '../../i18n'
import { clearCreateFailures, reportCreateFailure } from '../../lib/createFailures'
import { blockReasonText } from '../../lib/launchText'
import NoticeOverlay from './NoticeOverlay'

afterEach(() => {
  cleanup()
  clearCreateFailures()
  setLanguage('en')
})

const reasons = [
  { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} },
  { kind: 'missing', item: 'team/gone.md', via: [], code: 'not-found', args: {} },
]
const lines = () => screen.getAllByRole('alert').map(band => band.firstElementChild?.textContent)

describe('CreateFailureNotices', () => {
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
