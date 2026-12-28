// The shell's local OS requests (ADR-0492) — screen-only invokes, not bus commands: the native folder picker and opening or
//   revealing a library file (`os_pick_folder` · `os_open_path` · `os_reveal`, `src-tauri/src/pc/commands/local_os.rs`). The
//   webview holds no dialog or opener permission for these; the shell calls the plugins' Rust API.
// ★A phone has none of them★: its folders are not the PC's, so `pickFolder` asks the PC for its folders in a dialog of the page.

import { invoke } from '@tauri-apps/api/core'

import type { LibraryFile } from '../../src-tauri/bindings/LibraryFile'
import type { OpenOutcome } from '../../src-tauri/bindings/OpenOutcome'
import { pickPcFolder } from '../device/folderPicker'
import { isPhone } from '../device/phone'

export type { LibraryFile, OpenOutcome }

/** A folder of the PC: the native picker, owned by the calling window; on a phone the page's own (ADR-0553). `null` = the person cancelled. */
export function pickFolder(title: string): Promise<string | null> {
  if (isPhone()) return pickPcFolder(title)
  return invoke<string | null>('os_pick_folder', { title })
}

/**
 * Opens a library file in the OS default app — or reveals it in its folder when its type is not opened (the answer says
 * which). A refusal rejects with the shell's `LocalOsRefusal` `{code, args}`.
 */
export function openPath(file: LibraryFile): Promise<OpenOutcome> {
  return invoke<OpenOutcome>('os_open_path', { file })
}

/** Reveals a library file selected in its folder. A refusal rejects as `openPath`'s does. */
export function reveal(file: LibraryFile): Promise<void> {
  return invoke<void>('os_reveal', { file })
}
