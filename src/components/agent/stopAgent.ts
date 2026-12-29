// A person's stop of an agent, once per window: the request, the question while the agent works, and the request that names the incarnation
//   the question was about. The agent tree and the slot menu's command call it; `StopQuestion` (mounted by `WindowLayout`) draws the question.
// ★Every way for a person to stop an agent goes through [`stopAsPerson`]★ — `agentClient.killAgent` without a condition stops a working agent
//   unasked, which is what a program's `agent.kill` does.
// ★The daemon decides whether the agent works★, in the request that stops it. Nothing here reads that first, and a request that fails is thrown
//   to the caller, which shows it where it was pressed: it is no answer to the check, so it neither asks nor stops.
// ADR-0576

import { agentClient } from '../../api/clientFactory'
import { isConfirmHidden } from '../../api/confirmHidden'
import { useAgentStore } from '../../store/agentStore'
import { agentTreeName } from './mergeTreeNodes'

/** The id of the question among the confirmations a person can hide. */
export const STOP_CONFIRM_ID = 'agent-stop'

/** An answer of the daemon later than this after the press brings a question nobody waits for (ADR-0547 decision 2). */
const LATE_ANSWER_MS = 1000

/**
 * - `replaced`: another incarnation stood there by the time of the answer, and it runs on.
 * - `under-way`: a stop of this agent is already under way in this window; this press did nothing.
 */
export type StopResult = 'stopped' | 'cancelled' | 'replaced' | 'under-way'

export interface StopQuestion {
  /** Tells one question from the next. */
  id: number
  /** The agent's name when the question came up. */
  name: string
  /** It came late ([`LATE_ANSWER_MS`]). */
  late: boolean
  /** Only the first answer counts. */
  answer(stop: boolean): void
}

const underWay = new Set<string>()
/** The open questions, oldest first: the first one is shown, the others wait for it. */
let questions: readonly StopQuestion[] = []
let lastId = 0
const listeners = new Set<() => void>()

function setQuestions(next: readonly StopQuestion[]): void {
  questions = next
  for (const listener of [...listeners]) listener()
}

/** `useSyncExternalStore` pair: the question whose turn it is. */
export function stopQuestion(): StopQuestion | null {
  return questions[0] ?? null
}

export function subscribeStopQuestion(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function ask(agentId: string, late: boolean): Promise<boolean> {
  const { agents, profiles } = useAgentStore.getState()
  return new Promise(resolve => {
    const question: StopQuestion = {
      id: ++lastId,
      name: agentTreeName(agentId, agents, profiles) ?? agentId.slice(0, 8),
      late,
      answer: stop => {
        if (!questions.includes(question)) return
        setQuestions(questions.filter(other => other !== question))
        resolve(stop)
      },
    }
    setQuestions([...questions, question])
  })
}

/**
 * Stops `agentId` for a person, asking first while it works. Rejects with a failed request. `onConfirmed` = the person answered [Stop] and the
 * request for that incarnation goes out now: a failure from here on is that request's.
 */
export async function stopAsPerson(agentId: string, onConfirmed?: (epoch: number) => void): Promise<StopResult> {
  if (underWay.has(agentId)) return 'under-way'
  underWay.add(agentId)
  try {
    const pressedAt = performance.now()
    const working = await agentClient.killAgent(agentId, isConfirmHidden(STOP_CONFIRM_ID) ? {} : { unlessWorking: true })
    if (working === undefined) return 'stopped'
    if (!(await ask(agentId, performance.now() - pressedAt > LATE_ANSWER_MS))) return 'cancelled'
    onConfirmed?.(working.epoch)
    const other = await agentClient.killAgent(agentId, { epoch: working.epoch })
    return other === undefined ? 'stopped' : 'replaced'
  } finally {
    underWay.delete(agentId)
  }
}

/** Tests only: no stop is under way and no question is open. */
export function __resetStopsForTest(): void {
  underWay.clear()
  setQuestions([])
}
