// The shell's local OS requests (ADR-0492) — screen-only invokes, not bus commands: the native folder picker and opening or
//   revealing a library file (`os_pick_folder` · `os_open_path` · `os_reveal`, `src-tauri/src/pc/commands/local_os.rs`). The
//   webview holds no dialog or opener permission for these; the shell calls the plugins' Rust API.

import { invoke } from '@tauri-apps/api/core'

import type { LibraryFile } from '../../src-tauri/bindings/LibraryFile'
import type { OpenOutcome } from '../../src-tauri/bindings/OpenOutcome'

export type { LibraryFile, OpenOutcome }

/** The native folder picker, owned by the calling window. `null` = the person cancelled. */
export function pickFolder(title: string): Promise<string | null> {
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
