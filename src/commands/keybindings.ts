// ADR-0055: minimal skeleton — saving a custom keymap (localStorage) is follow-up.

import { fireAndForget } from './dispatch'
import { focusedLibraryNumber, focusWithin, PRESET_EDITOR_SCOPE } from './focusScope'
import { getCommand } from './registry'

// ─────────────────────────────────────────────────────────────────────────────
// ★LOAD-BEARING focus guard (ADR-0055 · CLAUDE.md 「LLM-우선 제어」)★ // hangul-ok
//   The global keydown must not intercept shortcuts while the user is typing. ★If this guard has a hole, shortcuts
//   intercept terminal/input typing★ — e.g. the regression where pressing 't' in the terminal changes the theme.
// ─────────────────────────────────────────────────────────────────────────────
export function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== 'function') return false
  const el = target as Element

  const tag = el.tagName
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true

  // ★contenteditable is decided by isContentEditable alone★ (FIX-A, load-bearing): HTMLElement.isContentEditable returns the
  //   *effective* editability per the HTML spec — it reports true for contenteditable="" / "true" / "plaintext-only"
  //   and also for editability inherited from an ancestor, and conversely sees a contenteditable="false" island as exactly false even
  //   under an editable ancestor. Do not add a closest('[contenteditable]:not([="false"])') fallback: closest passes the "false" boundary
  //   and matches the editable ancestor above it, swallowing shortcuts even over a non-editable island (e.g. a contenteditable="false"
  //   button inside an editable div). isContentEditable already handles inheritance. An Element that is not an HTMLElement (SVG, etc.)
  //   lacks this property, so it is undefined→falsy, which is right since SVG is not an HTML-contenteditable target.
  if ((el as HTMLElement).isContentEditable) return true

  // Inside the xterm.js terminal — shortcuts must not swallow terminal key input (load-bearing).
  if (el.closest('.xterm')) return true

  return false
}

/** KeyboardEvent → normalized combo string (e.g. 'ctrl+shift+t'). */
export function comboOf(e: KeyboardEvent): string {
  const parts: string[] = []
  if (e.ctrlKey) parts.push('ctrl')
  if (e.altKey) parts.push('alt')
  if (e.shiftKey) parts.push('shift')
  if (e.metaKey) parts.push('meta')
  // Normalize key to lowercase (avoids uppercase with shift combinations).
  const key = e.key.toLowerCase()
  if (key !== 'control' && key !== 'alt' && key !== 'shift' && key !== 'meta') {
    parts.push(key)
  }
  return parts.join('+')
}

/**
 * One row of the key table. `win` = the combination on every platform but macOS, `mac` = on macOS; null = unbound there. Write
 * combinations as `modifier+…+key` in any modifier order with `KeyboardEvent.key` lowercased (e.g. 'meta+shift+z', 'escape').
 */
export interface KeyBinding {
  win: string | null
  mac: string | null
  command: string
  /** This row's context gate (e.g. `focusWithin(scope)`); false or a throw passes the row over. */
  when?: () => boolean
  /**
   * Taken even in a text field (the focus guard below passes every other row over there) — only for a key the field has no use for
   * and the webview would otherwise act on (F5 reload, Ctrl+F find). Default false.
   */
  beforeEditableGuard?: boolean
}

/** Command ids the preset editor registers (S25 step ③); bound below before they exist, so until then their keys fall through. */
export const PRESET_EDITOR_COMMANDS = {
  closeCard: 'presetEditor.closeCard',
  undo: 'presetEditor.undo',
  redo: 'presetEditor.redo',
  save: 'presetEditor.save',
} as const

const inPresetEditor = (): boolean => focusWithin(PRESET_EDITOR_SCOPE)

/** Command ids the library screen registers (`src/slots/library/list/listCommands.ts`) — for the library slot holding the focus. */
export const LIBRARY_COMMANDS = {
  back: 'libraryScreen.back',
  forward: 'libraryScreen.forward',
  refresh: 'libraryScreen.refresh',
  find: 'libraryScreen.find',
} as const

const inLibrary = (): boolean => focusedLibraryNumber() !== null

// Several rows may share a combination: the first, in table order, whose own `when` holds and whose command is registered with a
//   holding `when` takes the key. A key no row takes is not touched — the webview, a text field's own undo, or another listener gets it.
//   So an id with a typo here never fires and leaves no trace — check a new id against its `register` call. (ADR-0167 removed the
//   theme command Ctrl+Shift+T pointed at; back then such a row swallowed the key.)
const KEY_TABLE: readonly KeyBinding[] = [
  // ★Ctrl+Tab (D-8, ADR-0057)★: tab.next goes by the same path as a human click (switch_tab).
  { win: 'ctrl+tab', mac: 'ctrl+tab', command: 'tab.next' },
  // PRD SD15: Esc closes the detail card only while the focus is in the edit area or the card; a focused terminal or chat input is an
  //   editable target, passed over by the guard above, so Esc stays the agent's interrupt there.
  { win: 'escape', mac: 'escape', command: PRESET_EDITOR_COMMANDS.closeCard, when: inPresetEditor },
  // PRD SD8: undo · redo · save of the draft.
  { win: 'ctrl+z', mac: 'meta+z', command: PRESET_EDITOR_COMMANDS.undo, when: inPresetEditor },
  { win: 'ctrl+shift+z', mac: 'meta+shift+z', command: PRESET_EDITOR_COMMANDS.redo, when: inPresetEditor },
  { win: 'ctrl+y', mac: null, command: PRESET_EDITOR_COMMANDS.redo, when: inPresetEditor },
  { win: 'ctrl+s', mac: 'meta+s', command: PRESET_EDITOR_COMMANDS.save, when: inPresetEditor },
  // PRD R14 · R50: the library's history while the focus is in a library slot — Alt+← → as Explorer, Cmd+[ ] as Finder. Taking the
  //   key also stops the webview's own history navigation.
  { win: 'alt+arrowleft', mac: 'meta+[', command: LIBRARY_COMMANDS.back, when: inLibrary },
  { win: 'alt+arrowright', mac: 'meta+]', command: LIBRARY_COMMANDS.forward, when: inLibrary },
  // R50: Refresh and the search box anywhere in a library slot; taking the key stops the webview's reload and find.
  { win: 'f5', mac: 'meta+r', command: LIBRARY_COMMANDS.refresh, when: inLibrary, beforeEditableGuard: true },
  { win: 'ctrl+f', mac: 'meta+f', command: LIBRARY_COMMANDS.find, when: inLibrary, beforeEditableGuard: true },
]

/** The one OS decision of the key table. */
export function isMacPlatform(): boolean {
  return /^Mac/.test(navigator.platform)
}

const MODIFIER_ORDER = ['ctrl', 'alt', 'shift', 'meta']

// comboOf emits modifiers as ctrl+alt+shift+meta; a row written 'meta+shift+z' would otherwise never match.
function canonicalCombo(written: string): string {
  const parts = written.split('+')
  const key = parts.pop()
  return [...MODIFIER_ORDER.filter(m => parts.includes(m)), key].join('+')
}

function rowsByCombo(table: readonly KeyBinding[], mac: boolean): Map<string, KeyBinding[]> {
  const byCombo = new Map<string, KeyBinding[]>()
  for (const row of table) {
    const written = mac ? row.mac : row.win
    if (written !== null) {
      const combo = canonicalCombo(written)
      byCombo.set(combo, [...(byCombo.get(combo) ?? []), row])
    }
  }
  return byCombo
}

/**
 * ★`when` is evaluated defensively★ (FIX-B): a throw leaking out of the load-bearing global keydown listener would be fatal. Per VS Code
 * when-clause semantics, a throw = "context not met" = false.
 */
function holds(when: (() => boolean) | undefined): boolean {
  if (!when) return true
  try {
    return when()
  } catch {
    return false
  }
}

/** The holds that keep shortcuts from firing — one per open modal; shortcuts fire only while none is held. */
const pauses = new Set<symbol>()

/**
 * Stops shortcut firing in this window until the returned release is called (calling it again does nothing). Owners = the modals
 * that block the window: main's restore modal and the PC connection tab's dialogs — each holds its own pause, so one closing does not
 * resume shortcuts under another still open. If a modal blocks only the mouse, shortcuts change the screen beneath it (TRD
 * S21-storage §6-7 N4). Separate per window (this module is one per webview).
 */
export function pauseKeybindings(): () => void {
  const hold = Symbol('keybindings pause')
  pauses.add(hold)
  return () => {
    pauses.delete(hold)
  }
}

/**
 * Attach the listener by an explicit call, not at import time (wiring · cleanup under control).
 * Returns = disposer (removes the listener). Call it on HMR/unmount to prevent duplicate accumulation.
 * `table` and `mac` are test seams; production passes neither.
 */
export function installKeybindings(
  table: readonly KeyBinding[] = KEY_TABLE,
  mac: boolean = isMacPlatform(),
): () => void {
  const byCombo = rowsByCombo(table, mac)
  const onKeyDown = (e: KeyboardEvent): void => {
    if (pauses.size > 0) return
    // ★Focus guard first★ (the invariant above): in a text field only the rows marked `beforeEditableGuard` are considered.
    const editable = isEditableTarget(e.target)

    // ★The command's when gate lives only here (the keybinding consumer)★ (FIX-5, VS Code semantics): when is a "UI context gate", not
    //   the command's own executability condition. A *context-triggered* consumer like keys/palette passes over the command as if it did not see it
    //   when when is false, letting the key flow through. In contrast, an explicit run('id') · __engramCmd · cdp
    //   call runs unconditionally (the caller has already decided) → registry.run() does not read when.
    const row = byCombo.get(comboOf(e))?.find(r => {
      if (editable && !r.beforeEditableGuard) return false
      if (!holds(r.when)) return false
      const cmd = getCommand(r.command)
      return cmd !== undefined && holds(cmd.when)
    })
    if (!row) return

    e.preventDefault()
    // ★Run as fire-and-forget★ (FIX-3/4): since we do not wait for the result, use the shared helper that swallows both sync throw and async reject
    //   (so the listener does not die). Do not call run() directly — prevents reimplementing the safety net.
    fireAndForget(row.command)
  }

  // ★The listener is attached to document★ (FIX-2, ADR-0055 contract): the global keydown receives bubbling at the document level.
  //   add/remove must pass the same handler reference for cleanup to hold (the disposer removes exactly this listener).
  document.addEventListener('keydown', onKeyDown)
  return () => document.removeEventListener('keydown', onKeyDown)
}
