// ADR-0505: one keymap per webview — the window's capture-phase keydown listener and the resolver entry it shares with the terminal
//   pre-key hook. Both entry points run the same order: the IME and key-shape checks (`keymap/keyEvent.ts`),
//   then the area chain from DOM focus and the row choice (`keymap/areas.ts`, `keymap/resolver.ts`), then the Modal pause, which lets only an
//   `underModal` command run (ADR-0580). A consumed key has its default
//   prevented and its propagation stopped and runs exactly one command (a repeat of one that runs once per press: none); any other key
//   reaches the element untouched.
// Rows = default rows (code) + the user rows of the shell's keybindings file (`api/keybindingsClient.ts`).

import { keybindingsClient, type KeybindingsClient, type KeybindingsSnapshot } from '../api/keybindingsClient'
import { areaChain } from '../keymap/areas'
import { classifyKeydown, noteKeydown, trackComposition, type CompositionFlag } from '../keymap/keyEvent'
import { resolveKey, type FocusedSlot } from '../keymap/resolver'
import { keymapIndex, userRowsOf } from '../keymap/rows'
import { currentViewId, useViewStore } from '../store/viewStore'
import { runFromKey } from './dispatch'

/** The holds that keep shortcuts from firing — one per open modal; shortcuts fire only while none is held. */
const pauses = new Set<symbol>()

/**
 * Stops shortcut firing in this window until the returned release is called (calling it again does nothing). Owners = the shared
 * `Modal` (ADR-0484), one hold per open modal, so one closing does not resume shortcuts under another still open. If a
 * modal blocked only the mouse, shortcuts would change the screen beneath it. A command marked `underModal` still runs. Separate per window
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
 * `code` of the key being held whose press ran a `oncePerPress` command. Its repeats are the app's wherever the focus went meanwhile: a held
 * Ctrl+W that closed a tab must not go on as the shell's Ctrl+W in the terminal of the next one.
 */
let spent: string | null = null

/**
 * The resolver entry of both entry points — the window listener below and the terminal pre-key hook. Returns `true` when the key was
 * consumed (a command ran, or the key is the repeat of one that runs once per press; default prevented, propagation stopped); `false` = the key goes on to its element.
 */
export function handleKeydown(e: KeyboardEvent): boolean {
  noteKeydown(composition, e)
  if (!e.repeat) spent = null
  const paused = pauses.size > 0
  if (!paused && spent !== null && e.code === spent) return consume(e)
  const verdict = classifyKeydown(e, composition)
  if (verdict.kind !== 'key') return false
  const target = e.target instanceof Element ? e.target : null
  const decision = resolveKey(
    { chain: areaChain(target), candidates: verdict.candidates, target, repeat: e.repeat },
    keymapIndex(userRowsOf(client.snapshot()).rows),
    focusedSlot,
  )
  if (decision.kind !== 'run' || (paused && !decision.command.underModal)) return false
  if (decision.command.oncePerPress) {
    if (e.repeat) return consume(e)
    spent = e.code
  }
  consume(e)
  runFromKey(decision.command.id, decision.ctx.args, decision.ctx)
  return true
}

function consume(e: KeyboardEvent): true {
  e.preventDefault()
  e.stopPropagation()
  return true
}

/** Installed listeners of this window (0 or 1 in the app). */
let installed = 0

/**
 * Whether the keymap runs in this window. The launch-block window installs none (`pages/LaunchBlockedPage.tsx`), so a widget whose
 * keys are keymap rows answers them itself there — and only there, else an unbound key would still act.
 */
export function isKeymapInstalled(): boolean {
  return installed > 0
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
    // ADR-0505: keys aimed at a terminal are resolved by its pre-key hook (`TerminalSlot.tsx`) through `handleKeydown` — skipped here
    //   so one keydown is resolved once.
    if (e.target instanceof Element && e.target.closest('.xterm')) return
    handleKeydown(e)
  }
  // Capture phase on the window: before React's delegated handlers and xterm's textarea listener (paseo, orca — ADR-0505).
  window.addEventListener('keydown', onKeyDown, true)
  let live = true
  installed++
  const stopTracking = trackComposition(window, composition)
  const unsubscribe = source.subscribe(warnProblems)
  return () => {
    window.removeEventListener('keydown', onKeyDown, true)
    if (live) installed--
    live = false
    stopTracking()
    unsubscribe()
  }
}
