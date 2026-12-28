// The open layers of this page, oldest first, and what a phone's Back does with them: the newest one that takes Back answers.
//   `presses.ts` reads the list too: a tap that closed one of them opens nothing beneath.
// ★Not the popup registry of ADR-0530★ (`keymap/openPopups.ts`): that one feeds the PC's Esc key, and a notice listed there would take Esc from a
//   terminal. ★And Back is no made-up Esc key★: in the chat Esc interrupts the agent.
// Who tells the phone that a layer is open: `backButton.ts`.

import { useLayoutEffect, useRef } from 'react'

/** What a layer does on Back: closes itself, a dialog as its [Cancel] — or stays, because it has to be answered. */
export type BackAnswer = (() => void) | 'must-answer'

/** `not-a-layer` = Back passes it by, but it is open: a press can close it (the detail card). */
type LayerAnswer = BackAnswer | 'not-a-layer'

export interface Layer {
  answer: () => LayerAnswer
}

let layers: readonly Layer[] = []
const listeners = new Set<() => void>()

function changed(): void {
  for (const listener of listeners) listener()
}

export function subscribeBackLayers(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Every open layer now, the ones Back passes by included; a new array on each change. */
export function openLayers(): readonly Layer[] {
  return layers
}

function newest(): BackAnswer | null {
  for (let i = layers.length - 1; i >= 0; i--) {
    const answer = layers[i].answer()
    if (answer !== 'not-a-layer') return answer
  }
  return null
}

export function backLayerOpen(): boolean {
  return newest() !== null
}

/** Gives Back to the newest layer; `false` = none is open. */
export function answerBack(): boolean {
  const answer = newest()
  if (answer === null) return false
  if (answer !== 'must-answer') answer()
  return true
}

/** The component is a layer while `answer` is not `null`. */
export function useBackLayer(answer: LayerAnswer | null): void {
  const latest = useRef(answer)
  latest.current = answer
  const open = answer !== null
  // A layout effect, as the modal stack's: of two layers of one commit the one on top is the newer here too.
  useLayoutEffect(() => {
    if (!open) return
    const layer: Layer = { answer: () => latest.current ?? 'must-answer' }
    layers = [...layers, layer]
    changed()
    return () => {
      layers = layers.filter(other => other !== layer)
      changed()
    }
  }, [open])
}
