// What the band of a setting that could not be saved says (`settingFailures.ts`): the setting by the name of its row, then the line a leave shows for the same
//   failure (`RunLine`), so that the two never differ.
// ADR-0598

import type { RunLabels } from '../../components/ui/daemonWait'
import { RunLine } from './pcLink/peerUi'
import type { SettingProblem } from './settingSender'

export function SettingFailureText({ name, problem, labels }: { name: string; problem: SettingProblem; labels: Pick<RunLabels, 'noAnswerLabel' | 'failureLine'> }) {
  const { refusal } = problem
  return (
    <>
      {name}
      {': '}
      <RunLine
        result={
          refusal === undefined
            ? { outcome: 'noAnswer', label: labels.noAnswerLabel ?? 'pcLink.noAnswerSwitch' }
            : { outcome: 'failed', refusal, failureLine: labels.failureLine }
        }
      />
    </>
  )
}
