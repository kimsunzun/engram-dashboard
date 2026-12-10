// The shell's local OS requests (ADR-0492) — screen-only invokes, not bus commands: the native folder picker (here) and
//   opening or revealing a library file (`os_open_path` · `os_reveal`, `src-tauri/src/commands/local_os.rs`). The webview holds
//   no dialog or opener permission for these; the shell calls the plugins' Rust API.

import { invoke } from '@tauri-apps/api/core'

/** The native folder picker, owned by the calling window. `null` = the person cancelled. */
export function pickFolder(title: string): Promise<string | null> {
  return invoke<string | null>('os_pick_folder', { title })
}
