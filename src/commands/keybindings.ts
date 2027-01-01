// ADR-0505: one keymap per webview — the window's capture-phase keydown listener and the resolver entry it shares with the terminal
//   pre-key hook. Both entry points run the same order: the repeats of a spent press (not under a Modal), then the IME and key-shape checks
//   (`keymap/keyEvent.ts`), then the area chain from DOM focus and the row choice (`keymap/areas.ts`, `keymap/resolver.ts`), then the Modal pause,
//   which lets only an `underModal` command run (ADR-0580). A consumed key has its default prevented (but for a `keepsDefault` command) and its
//   propagation stopped and runs exactly one command, or none when it is a repeat that has no business where it arrives (`handleKeydown`); any
//   other key reaches the element untouched.
// Rows = default rows (code) + the user rows of the shell's keybindings file (`api/keybindingsClient.ts`).

import { keybindingsClient, type KeybindingsClient, type KeybindingsSnapshot } from '../api/keybindingsClient'
import { areaChain, isTypingTarget } from '../keymap/areas'
import { classifyComposingKeydown, classifyKeydown, isBareModifier, noteKeydown, trackComposition, type CompositionFlag } from '../keymap/keyEvent'
import { resolveKey, type Decision, type FocusedSlot } from '../keymap/resolver'
import { keymapIndex, userRowsOf, type KeyRow } from '../keymap/rows'
import { currentViewId, useViewStore } from '../store/viewStore'
import { runFromKey } from './dispatch'
import { getCommand } from './registry'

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

/** The first keydown of the key held now. A new one replaces it and the window losing the focus ends it, so a release the window never saw leaves nothing behind. */
interface Press {
  key: string
  target: EventTarget | null
  /** The command it ran. */
  command: string | null
  /**
   * All it does is done: it ran a `oncePerPress` command, or a modal had it. Its repeats are the app's wherever the focus went meanwhile: a held
   * Ctrl+W that closed a tab must not go on as the shell's Ctrl+W in the terminal of the next one, nor Enter that answered a dialog as the answer to
   * what an agent asks.
   */
  spent: boolean
  /** Its keydown, or the last repeat, met an unbind row. Ends with the release. */
  unbound: boolean
}
let press: Press | null = null

/**
 * Whether an unbind row gave the key held now to its element. For what the browser does by itself on such a key (a paste): the event it raises comes
 * before the release and does not say which key made it.
 */
export function heldKeyIsUnbound(): boolean {
  return press?.unbound === true
}

const keyOf = (e: KeyboardEvent): string => e.code || e.key

/** S68 C29: a held Esc goes on where the focus went. */
const isEscape = (e: KeyboardEvent): boolean => e.key === 'Escape' || e.code === 'Escape'

function notePress(e: KeyboardEvent): void {
  if (e.repeat || isBareModifier(e.key)) return
  press = { key: keyOf(e), target: e.target, command: null, spent: pauses.size > 0 && !isEscape(e), unbound: false }
}

/**
 * `null` = the key is the IME's or has no name in the grammar. While an IME composes it is the IME's but for a `whileComposing` command, and for an unbind
 * row on the key of one: the browser answers that key all the same ([`heldKeyIsUnbound`]).
 */
function decide(e: KeyboardEvent, target: Element | null): Decision | null {
  const verdict = e.isComposing ? classifyComposingKeydown(e) : classifyKeydown(e, composition)
  if (verdict.kind !== 'key') return null
  const chain = areaChain(target)
  const index = keymapIndex(userRowsOf(client.snapshot()).rows)
  const decision = resolveKey({ chain, candidates: verdict.candidates, target, repeat: e.repeat }, index, focusedSlot)
  if (!e.isComposing) return decision
  if (decision.kind === 'run') return decision.command.whileComposing ? decision : null
  const { candidates } = verdict
  const takenFrom = (row: KeyRow): boolean => row.command !== null && getCommand(row.command)?.whileComposing === true
  return decision.kind === 'unbound' && chain.some(({ area }) => candidates.some(key => index.rowsFor(area, key).some(takenFrom))) ? decision : null
}

/** Whether a key pressed while an IME composes is the keymap's all the same ([`handleKeydown`]): the key of a `whileComposing` command, unbound or not. */
export function takesWhileComposing(e: KeyboardEvent): boolean {
  return decide(e, e.target instanceof Element ? e.target : null) !== null
}

/** The command the key of `e` stands for where it was pressed, for one who only watches keys: it runs nothing. */
export function commandOfKey(e: KeyboardEvent): string | null {
  const decision = decide(e, e.target instanceof Element ? e.target : null)
  return decision?.kind === 'run' ? decision.command.id : null
}

/**
 * The resolver entry of both entry points — the window listener below and the terminal pre-key hook. Returns `true` when the key was
 * consumed (a command ran, or the key is a repeat that has no business here; default prevented unless the command `keepsDefault`, propagation stopped);
 * `false` = the key goes on to its element.
 * ★A repeat only goes on with what its press did★: on another element than the press it runs no other command, and a terminal or a text field does not
 * get it — the press sent the focus there. Tab still goes on through the fields. On the element of the last press nothing is held back but what is
 * spent: an IME can end a syllable by one Enter and send another. While a modal is open none of this holds a repeat back: every key is the modal's but
 * that of an `underModal` command.
 */
export function handleKeydown(e: KeyboardEvent): boolean {
  noteKeydown(composition, e)
  notePress(e)
  const paused = pauses.size > 0
  const began = press?.key === keyOf(e) ? press : null
  if (!paused && e.repeat && began?.spent) return consume(e)
  const target = e.target instanceof Element ? e.target : null
  const inTerminal = target !== null && target.closest('.xterm') !== null
  // Without its press the key went down in another window.
  const strayed = e.repeat && !isEscape(e) && press?.target !== e.target && (began !== null || inTerminal)
  const decision = decide(e, target)
  if (began !== null) began.unbound = decision?.kind === 'unbound'
  if (paused && !(decision?.kind === 'run' && decision.command.underModal)) return false
  if (decision?.kind !== 'run') return strayed && (inTerminal || (isTypingTarget(target) && e.key !== 'Tab')) ? consume(e) : false
  if (decision.command.oncePerPress && e.repeat) return consume(e)
  if (strayed && began?.command !== decision.command.id) return consume(e)
  if (!e.repeat && began !== null) {
    began.command = decision.command.id
    began.spent = decision.command.oncePerPress === true
  }
  if (decision.command.keepsDefault) e.stopPropagation()
  else consume(e)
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
    // Here for every key: the terminal's hook hands on no composing one but a copy or a paste key.
    notePress(e)
    // ADR-0505: keys aimed at a terminal are resolved by its pre-key hook (`TerminalView.tsx`) through `handleKeydown` — skipped here
    //   so one keydown is resolved once.
    if (e.target instanceof Element && e.target.closest('.xterm')) return
    handleKeydown(e)
  }
  // Capture phase on the window: before React's delegated handlers and xterm's textarea listener (paseo, orca — ADR-0505).
  window.addEventListener('keydown', onKeyDown, true)
  // Not in the capture phase: that would hear every element's blur.
  const onBlur = (): void => {
    press = null
  }
  window.addEventListener('blur', onBlur)
  const onKeyUp = (): void => {
    if (press !== null) press.unbound = false
  }
  window.addEventListener('keyup', onKeyUp, true)
  let live = true
  installed++
  const stopTracking = trackComposition(window, composition)
  const unsubscribe = source.subscribe(warnProblems)
  return () => {
    window.removeEventListener('keydown', onKeyDown, true)
    window.removeEventListener('blur', onBlur)
    window.removeEventListener('keyup', onKeyUp, true)
    if (live) installed--
    live = false
    stopTracking()
    unsubscribe()
  }
}
