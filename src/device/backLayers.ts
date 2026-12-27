// What a phone's Back closes: the open layers of this page, oldest first. The newest one answers.
// ★Not the popup registry of ADR-0530★ (`keymap/openPopups.ts`): that one feeds the PC's Esc key, and a notice listed there would take Esc from a
//   terminal. ★And Back is no made-up Esc key★: in the chat Esc interrupts the agent.
// Who tells the phone that a layer is open: `backButton.ts`.

import { useLayoutEffect, useRef } from 'react'

/** What a layer does on Back: closes itself, a dialog as its [Cancel] — or stays, because it has to be answered. */
export type BackAnswer = (() => void) | 'must-answer'

const layers: { answer: () => BackAnswer }[] = []
const listeners = new Set<() => void>()

function changed(): void {
  for (const listener of listeners) listener()
}

export function subscribeBackLayers(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function backLayerOpen(): boolean {
  return layers.length > 0
}

/** Gives Back to the newest layer; `false` = none is open. */
export function answerBack(): boolean {
  const answer = layers[layers.length - 1]?.answer()
  if (answer === undefined) return false
  if (answer !== 'must-answer') answer()
  return true
}

/** The component is a layer while `answer` is not `null`. */
export function useBackLayer(answer: BackAnswer | null): void {
  const latest = useRef(answer)
  latest.current = answer
  const open = answer !== null
  // A layout effect, as the modal stack's: of two layers of one commit the one on top is the newer here too.
  useLayoutEffect(() => {
    if (!open) return
    const layer = { answer: () => latest.current ?? 'must-answer' }
    layers.push(layer)
    changed()
    return () => {
      layers.splice(layers.indexOf(layer), 1)
      changed()
    }
  }, [open])
}
