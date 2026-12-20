// ADR-0505: one keymap per webview — the window's capture-phase keydown listener and the resolver entry it shares with the terminal
//   pre-key hook. Both entry points run the same order: the Modal pause first, then the IME and key-shape checks (`keymap/keyEvent.ts`),
//   then the area chain from DOM focus and the row choice (`keymap/areas.ts`, `keymap/resolver.ts`). A consumed key has its default
//   prevented and its propagation stopped and runs exactly one command; any other key reaches the element untouched.
// Rows = default rows (code) + the user rows of the shell's keybindings file (`api/keybindingsClient.ts`).

import { keybindingsClient, type KeybindingsClient, type KeybindingsSnapshot } from '../api/keybindingsClient'
import { areaChain } from '../keymap/areas'
import { classifyKeydown, noteKeydown, trackComposition, type CompositionFlag } from '../keymap/keyEvent'
import { resolveKey, type FocusedSlot } from '../keymap/resolver'
import { keymapIndex, userRowsOf } from '../keymap/rows'
import { currentViewId, useViewStore } from '../store/viewStore'
import { runFromKey } from './dispatch'

/** The holds that keep shortcuts from firing — one per open modal (and the agent monitoring picker until S68 U8); shortcuts fire only while none is held. */
const pauses = new Set<symbol>()

/**
 * Stops shortcut firing in this window until the returned release is called (calling it again does nothing). Owners = the shared
 * `Modal` (ADR-0484) and, until S68 U8 moves it onto `Modal` and drops this call, the agent monitoring picker — each holds its own pause, so one closing does not resume shortcuts under another still open. If a
 * modal blocked only the mouse, shortcuts would change the screen beneath it. Both entry points check it first. Separate per window
 * (this module is one per webview).
 */
export function pauseKeybindings(): () => void {
  const hold = Symbol('keybindings pause')
  pauses.add(hold)
  return () => {
    pauses.delete(hold)
  }
}

/** The window's composition flag (`keymap/keyEvent.ts`), shared by both entry points. */
const composition: CompositionFlag = { open: false }

/** ADR-0505 decision 1: with no slot target in the chain, the slot that has focus in this window's active tab. */
const focusedSlot: FocusedSlot = () => {
  const viewId = currentViewId()
  const slotId = viewId === null ? null : useViewStore.getState().layouts[viewId]?.focusedSlotId
  return viewId !== null && slotId ? { viewId, slotId } : null
}

let client: KeybindingsClient = keybindingsClient

/**
 * The resolver entry of both entry points — the window listener below and the terminal pre-key hook. Returns `true` when the key was
 * consumed (a command ran; default prevented, propagation stopped); `false` = the key goes on to its element.
 */
export function handleKeydown(e: KeyboardEvent): boolean {
  noteKeydown(composition, e)
  if (pauses.size > 0) return false
  const verdict = classifyKeydown(e, composition)
  if (verdict.kind !== 'key') return false
  const target = e.target instanceof Element ? e.target : null
  const decision = resolveKey(
    { chain: areaChain(target), candidates: verdict.candidates, target, repeat: e.repeat },
    keymapIndex(userRowsOf(client.snapshot()).rows),
    focusedSlot,
  )
  if (decision.kind !== 'run') return false
  e.preventDefault()
  e.stopPropagation()
  runFromKey(decision.command.id, decision.ctx.args, decision.ctx)
  return true
}

const warned = new WeakSet<KeybindingsSnapshot>()

/** One console line per applied snapshot whose rows have problems (the persisted log has no frontend path — ADR-0528). */
function warnProblems(snap: KeybindingsSnapshot): void {
  if (warned.has(snap)) return
  warned.add(snap)
  const { problems } = userRowsOf(snap)
  if (problems.length === 0) return
  console.warn(
    `[keymap] keybindings.json rev ${snap.rev}: ${problems.length} row(s) not applied — ${problems
      .map(p => `#${p.index} ${p.reason}`)
      .join(', ')}`,
  )
}

/**
 * Attach the listener by an explicit call, not at import time (wiring · cleanup under control). `source` = the keybindings client
 * whose rows apply (tests plug in a fake). Returns = disposer; call it on HMR/unmount to prevent duplicate accumulation.
 */
export function installKeybindings(source: KeybindingsClient = keybindingsClient): () => void {
  client = source
  const onKeyDown = (e: KeyboardEvent): void => {
    // Keys aimed at a terminal belong to the terminal pre-key hook (TRD S68 §4-6, added in U4): it resolves them through
    //   `handleKeydown` and can stop xterm from sending a consumed key to the PTY, which this listener cannot. Until U4 lands,
    //   terminal keys reach xterm untouched, as before.
    if (e.target instanceof Element && e.target.closest('.xterm')) return
    handleKeydown(e)
  }
  // Capture phase on the window: before React's delegated handlers and xterm's textarea listener (paseo, orca — ADR-0505).
  window.addEventListener('keydown', onKeyDown, true)
  const stopTracking = trackComposition(window, composition)
  const unsubscribe = source.subscribe(warnProblems)
  return () => {
    window.removeEventListener('keydown', onKeyDown, true)
    stopTracking()
    unsubscribe()
  }
}
