// The clipboard's text where no paste event brings it: a menu entry, not a key. ★Not `navigator.clipboard.readText`★: the webview asks the person each time,
//   and letting it stop asking would let every page it shows read the clipboard. The shell's clipboard plugin answers only this app's own pages, in the
//   windows `src-tauri/capabilities/clipboard.json` names.
// ADR-0584

import { invoke } from '@tauri-apps/api/core'

/** What the plugin answers when the clipboard holds no text: it has no code of its own for that. */
const NO_TEXT: readonly unknown[] = [
  // On a PC, the words of its `arboard` crate, which a test in `src-tauri/src/pc/run.rs` compares with these.
  'The clipboard contents were not available in the requested format or the clipboard is empty.',
  // On Android, the plugin's own: nothing there, and something that is no text.
  'Clipboard is empty',
  'Clipboard content reader not implemented',
]

/** The text, `''` when the clipboard holds none; `null` = it could not be read, logged as `[tag]`. */
export async function readClipboardText(tag: string): Promise<string | null> {
  try {
    return await invoke<string>('plugin:clipboard-manager|read_text')
  } catch (e) {
    if (NO_TEXT.includes(e)) return ''
    console.warn(`[${tag}] reading the clipboard failed:`, e)
    return null
  }
}
