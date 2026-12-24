// The preset editor's key commands and their default rows in the keymap's `presetEditor` area (Esc, Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y,
//   Ctrl+S), each for the editor holding the keyboard focus (the innermost `data-focus-scope="preset-editor"` around it).
// Window-only (no `help`): they act on a person's in-memory draft, which the LLM cannot see or address (known gap G52 · M93). The
//   LLM edits and saves presets through the bus `preset.*` commands (`preset.add` / `remove` / `reorder` / `setHarness` /
//   `save`).

import { FOCUS_SCOPE_ATTR, focusWithin, OWN_ESCAPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { getCommand, register, type Command, type KeyContext } from '../../commands/registry'
import { t } from '../../i18n'
import { AREA, isTypingTarget } from '../../keymap/areas'
import { isMacPlatform } from '../../keymap/platform'
import { registerDefaultKeybindings, type DefaultRowInput } from '../../keymap/rows'

/** Command ids of the preset editor's keys. */
export const PRESET_EDITOR_COMMANDS = {
  closeCard: 'presetEditor.closeCard',
  undo: 'presetEditor.undo',
  redo: 'presetEditor.redo',
  save: 'presetEditor.save',
} as const

/** What a mounted editor does for its keys. */
export interface EditorKeyHandlers {
  undo(): void
  redo(): void
  save(): void
  /** Esc — closes the detail card (piece B); until the card exists it does nothing. */
  closeCard(): void
}

const editors = new Map<Element, EditorKeyHandlers>()

/**
 * Hands the keys of the editor whose scope element is `root` to `handlers`; the returned release takes them back. A part the
 * editor renders through a portal (the detail card) carries the same scope marker and attaches its own element with the same
 * handlers.
 */
export function attachEditorKeys(root: Element, handlers: EditorKeyHandlers): () => void {
  editors.set(root, handlers)
  return () => {
    if (editors.get(root) === handlers) editors.delete(root)
  }
}

/** `false` when the focus is in no attached editor. */
function toEditor(act: (editor: EditorKeyHandlers) => void): boolean {
  const scope = document.activeElement?.closest(`[${FOCUS_SCOPE_ATTR}="${PRESET_EDITOR_SCOPE}"]`)
  const editor = scope ? editors.get(scope) : undefined
  if (!editor) return false
  act(editor)
  return true
}

// PRD SD15: a text field in the editor keeps its own Esc and undo, and a terminal or a chat input its Esc (the agent's interrupt).
const inEditor = (ctx: KeyContext): boolean => focusWithin(PRESET_EDITOR_SCOPE) && !isTypingTarget(ctx.target)

const COMMANDS: Command[] = [
  {
    id: PRESET_EDITOR_COMMANDS.closeCard,
    title: () => t('presetEditor.closeCardCmd'),
    category: 'presetEditor',
    when: ctx => inEditor(ctx) && !ctx.target?.closest(`[${OWN_ESCAPE_ATTR}]`),
    run: () => toEditor(e => e.closeCard()),
  },
  { id: PRESET_EDITOR_COMMANDS.undo, title: () => t('presetEditor.undoCmd'), category: 'presetEditor', when: inEditor, run: () => toEditor(e => e.undo()) },
  { id: PRESET_EDITOR_COMMANDS.redo, title: () => t('presetEditor.redoCmd'), category: 'presetEditor', when: inEditor, run: () => toEditor(e => e.redo()) },
  { id: PRESET_EDITOR_COMMANDS.save, title: () => t('presetEditor.saveCmd'), category: 'presetEditor', when: inEditor, run: () => toEditor(e => e.save()) },
]

/** Registers the commands once per window; a later call does nothing. */
export function registerPresetEditorCommands(): void {
  for (const command of COMMANDS) if (getCommand(command.id) === undefined) register(command)
}

/** PRD SD15: Esc closes the detail card. PRD SD8: undo · redo · save of the draft. */
export function presetEditorKeyRows(mac: boolean): DefaultRowInput[] {
  const area = AREA.presetEditor
  const mod = mac ? 'meta' : 'ctrl'
  return [
    { key: 'escape', area, command: PRESET_EDITOR_COMMANDS.closeCard },
    { key: `${mod}+z`, area, command: PRESET_EDITOR_COMMANDS.undo },
    { key: `${mod}+shift+z`, area, command: PRESET_EDITOR_COMMANDS.redo },
    ...(mac ? [] : [{ key: 'ctrl+y', area, command: PRESET_EDITOR_COMMANDS.redo }]),
    { key: `${mod}+s`, area, command: PRESET_EDITOR_COMMANDS.save },
  ]
}

registerDefaultKeybindings(presetEditorKeyRows(isMacPlatform()))
