// The agent tree's human request for the launch-block window (`show_launch_blocked`, `src-tauri/src/pc/commands/launch_block.rs`)
//   — the human path of the bus `agentPresets.showBlocked`, which the LLM calls instead. The shell decides whether a window
//   opens (`Opened` · `Reused`) or not (`NotBlocked`; `NoWindow` for an agent with only `built-in/presets/default.yaml` attached).
// On a phone the shell decides the same and opens nothing: `Opened` is shown here, in the page's dialog (`device/blockedLaunch.ts`).
// ADR-0497

import { invoke } from '@tauri-apps/api/core'

import type { BlockAnchor } from '../../src-tauri/bindings/BlockAnchor'
import type { ShowBlockedAnswer } from '../../src-tauri/bindings/ShowBlockedAnswer'
import { showBlockedLaunch } from '../device/blockedLaunch'
import { isPhone } from '../device/phone'
import { BusCommandError } from './agentClient'

export type { BlockAnchor, ShowBlockedAnswer }

/**
 * Asks the shell to show `agentId`'s block window (an agent id, not a name) beside `anchor` — the agent tree row's
 * rectangle in CSS px of this window's client area (`getBoundingClientRect`); `null` = not anchored. A shell refusal
 * (`ShowBlockedRefusal`) rejects as a `BusCommandError`; an invoke that never reached the command, as an `Error`.
 */
export async function showLaunchBlocked(agentId: string, anchor: BlockAnchor | null): Promise<ShowBlockedAnswer> {
  try {
    const answer = await invoke<ShowBlockedAnswer>('show_launch_blocked', { agentId, anchor })
    if (isPhone() && answer.shown === 'Opened') showBlockedLaunch(agentId, answer.reasons)
    return answer
  } catch (e) {
    if (e !== null && typeof e === 'object' && 'code' in e) throw new BusCommandError(e as Record<string, unknown>)
    throw e instanceof Error ? e : new Error(`show_launch_blocked: ${String(e)}`)
  }
}
