// The failures of "Create agent" that no agent row can carry (failure-reporting rule a, ADR-0550 decision 1): the start was refused before the
//   agent was saved — a preset that blocks the launch, a chat harness whose program is not installed — or no tree on screen shows the row
//   of the one that was saved. A lost answer is kept here too, until the agent it may have made appears.

import { LaunchRefusedError } from '../api/agentClient'
import { t } from '../i18n'
import { useAgentStore } from '../store/agentStore'
import { showFailures, type FailureBand } from '../store/failureBandStore'
import { blockReasonText } from './launchText'
import { isNoAnswer } from './refusalCode'

export interface CreateFailure {
  id: number
  /** Set for a lost answer: whether the agent has appeared after all. */
  made?: () => boolean
  /** The rejection as it came. */
  error: unknown
}

let failures: readonly CreateFailure[] = []
let lastId = 0

/** The watch on the agent list — only while a lost answer is shown. */
let unwatch: (() => void) | null = null

// A launch block is written from its reasons, in the block window's words, as at a row; any other refusal in its own text.
function sentence(error: unknown): string {
  if (isNoAnswer(error)) return t('agentTree.createMayFinish')
  const refused = error instanceof LaunchRefusedError ? error : null
  const reasons = refused?.blocked?.reasons ?? []
  const err =
    reasons.length > 0
      ? reasons.map(blockReasonText).join(t('agentTree.blockReasonSeparator'))
      : error instanceof Error
        ? error.message
        : String(error)
  return refused?.createdAgentId != null ? t('agentTree.createdNotStarted', { err }) : t('agentTree.createFailed', { err })
}

const bandOf = ({ id, error }: CreateFailure): FailureBand => ({
  id: String(id),
  // A lost answer is no failure yet.
  ...(isNoAnswer(error) ? { severity: 'warning', role: 'status' } : { severity: 'danger', role: 'alert' }),
  words: () => sentence(error),
  dismissLabel: () => t('agentTree.dismissCreateFailed'),
  dismiss: () => set(failures.filter(failure => failure.id !== id)),
  mark: { 'data-create-failure': '' },
})

function set(next: readonly CreateFailure[]): void {
  failures = next
  const waiting = next.some(failure => failure.made !== undefined)
  if (waiting && unwatch === null) unwatch = useAgentStore.subscribe(dropMade)
  if (!waiting) {
    unwatch?.()
    unwatch = null
  }
  showFailures('create', next.map(bandOf))
}

function dropMade(): void {
  const left = failures.filter(failure => failure.made?.() !== true)
  if (left.length < failures.length) set(left)
}

/** `made` = for a lost answer, how to tell that the agent is there: then nothing is shown (any more). */
export function reportCreateFailure(error: unknown, made?: () => boolean): void {
  if (made?.() !== true) set([...failures, { id: ++lastId, error, ...(made && { made }) }])
}

/** A new try is on its way — what the last one came to is no news any more. */
export function clearCreateFailures(): void {
  if (failures.length > 0) set([])
}

/** Test only. */
export function createFailures(): readonly CreateFailure[] {
  return failures
}
