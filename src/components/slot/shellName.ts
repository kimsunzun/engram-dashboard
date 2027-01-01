import type { ShellKind } from '../../api/types'
import { t, type PlainKey } from '../../i18n'

// The tab's automatic name has the same words (`src-tauri/src/ui_text.rs` `TabWord`).
const NAMES: Record<ShellKind, PlainKey> = { PowerShell: 'terminal.powerShell', Cmd: 'terminal.commandPrompt' }

/** What the person calls the shell of a plain terminal. */
// ADR-0603
export const shellName = (shell: ShellKind): string => t(NAMES[shell])
