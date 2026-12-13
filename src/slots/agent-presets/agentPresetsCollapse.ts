// The window's drawing copy of the agent preset areas' fold (one set shared by every agent preset slot — PRD R31): the shell owns
//   it (`src-tauri/src/layout/library_view.rs`), this store holds what the shell last sent — its `agent-presets:collapse` notice and
//   the `agent_presets` part of a `view_states` read — and a fold head writes `agentPresets.setCollapse` (the LLM's command, through
//   the library screen invoke), never an optimistic change.
// Revisions: the notice is one stream; one not above the last applied is dropped, and a `view_states` read is the lower bound.
//   The notice reaches only windows showing an agent preset slot and the open launch-block windows, so each one re-reads
//   `view_states` when it mounts.
// ADR-0428

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { create } from 'zustand'

import type { AgentPresetsCollapse } from '../../../src-tauri/bindings/AgentPresetsCollapse'
import type { AgentPresetsNotice } from '../../../src-tauri/bindings/AgentPresetsNotice'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'
import { runLibraryScreenCommand } from '../../api/libraryScreenCommand'
import { escapeControls } from '../../lib/launchText'
import type { LibraryViewIpc } from '../library/libraryViewStore'

export type { AgentPresetsCollapse }

/** The area words of `agentPresets.setCollapse`. */
export type PresetsArea = 'WorkingFolder' | 'Presets'

const EVT_AGENT_PRESETS_COLLAPSE = 'agent-presets:collapse'
const CMD_VIEW_STATES = 'view_states'

interface CollapseState {
  /** `null` until the first read or notice — the areas draw open meanwhile. */
  collapse: AgentPresetsCollapse | null
}

const useStore = create<CollapseState>(() => ({ collapse: null }))

const tauriIpc: LibraryViewIpc = {
  listen: (event, handler) => listen(event, e => handler(e.payload)),
  invoke: cmd => invoke(cmd),
}

let revision = -1
let installing: Promise<boolean> | null = null

function apply(rev: number, state: AgentPresetsCollapse): void {
  if (rev <= revision) return
  revision = rev
  useStore.setState({ collapse: { working_folder: state.working_folder, presets: state.presets } })
}

// The shell exports this shape as a type, so a mismatch means a broken build — dropped with a log rather than painted.
function isNotice(raw: unknown): raw is AgentPresetsNotice {
  const n = raw as Partial<AgentPresetsNotice> | null
  return (
    typeof n?.revision === 'number' &&
    typeof n.state?.working_folder === 'boolean' &&
    typeof n.state.presets === 'boolean'
  )
}

/**
 * Starts listening to the shell's notice — once per window; later calls wait for the same registration. Resolves `true` when
 * listening (then call [`refreshAgentPresetsCollapse`]); `false` after a failure (logged) — the next call tries again.
 */
export function installAgentPresetsCollapse(ipc: LibraryViewIpc = tauriIpc): Promise<boolean> {
  installing ??= ipc
    .listen(EVT_AGENT_PRESETS_COLLAPSE, raw => {
      if (isNotice(raw)) apply(raw.revision, raw.state)
      else console.warn(`[agentPresetsCollapse] ${EVT_AGENT_PRESETS_COLLAPSE}: not the notice shape — dropped`, raw)
    })
    .then(
      () => true,
      (e: unknown) => {
        installing = null
        console.error(`[agentPresetsCollapse] listening failed: ${escapeControls(String(e))}`)
        return false
      },
    )
  return installing
}

/** Reads the fold from the shell and applies it when newer than what this window holds. Rejects with the read's failure. */
export async function refreshAgentPresetsCollapse(ipc: LibraryViewIpc = tauriIpc): Promise<void> {
  const read = await ipc.invoke<ViewStates>(CMD_VIEW_STATES)
  apply(read.revision, read.agent_presets)
}

/**
 * A fold the shell took that this window could not draw: the read after it failed (`reason`) and the area is not drawn as asked —
 * with no listener no notice comes, and with one the notice may have gone out before the registration took hold.
 */
export class CollapseNotRedrawnError extends Error {
  constructor(readonly reason: unknown) {
    super(`agentPresets.setCollapse went through; view_states after it failed: ${escapeControls(String(reason))}`)
  }
}

/** The fold as the shell last sent it; `null` until the first read or notice. */
export function useAgentPresetsCollapse(): AgentPresetsCollapse | null {
  return useStore(s => s.collapse)
}

/**
 * Folds (`collapsed` = true) or opens one area — the shell's command, sent at once; the drawing follows its notice, and a read of
 * the fold once the write went through and the listener is registered (one that could not be registered is tried again first).
 * Rejects with the write's failure; a failed read after it is logged, and rejects with [`CollapseNotRedrawnError`] unless the area
 * is already drawn as asked (by a notice, or from before).
 */
export async function setAgentPresetsCollapse(area: PresetsArea, collapsed: boolean, ipc: LibraryViewIpc = tauriIpc): Promise<void> {
  const listening = installAgentPresetsCollapse(ipc)
  await runLibraryScreenCommand('agentPresets.setCollapse', { area, collapsed })
  // Read only after the registration settled: the read covers every change before it, the listener every change after it — a read
  //   before it could miss a notice sent in between.
  await listening
  await refreshAgentPresetsCollapse(ipc).catch((e: unknown) => {
    console.error(`[agentPresetsCollapse] view_states after agentPresets.setCollapse failed: ${escapeControls(String(e))}`)
    // The write's answer carries no revision to wait for a notice by, so what is drawn decides: an area drawn as asked needs no redraw.
    const drawn = useStore.getState().collapse
    if (drawn === null || (area === 'WorkingFolder' ? drawn.working_folder : drawn.presets) !== collapsed) throw new CollapseNotRedrawnError(e)
  })
}

/** Tests only: forget the fold, the revision and the registration. */
export function resetAgentPresetsCollapseForTest(): void {
  revision = -1
  installing = null
  useStore.setState({ collapse: null })
}
