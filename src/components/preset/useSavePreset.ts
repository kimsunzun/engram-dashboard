// The [Save] state machine over `preset.save` (PRD R47 · SD8): a save sends the lists of one draft snapshot, named by its id;
//   on success the answer (the preset as committed) goes into the query data and the caller marks that snapshot saved — the ●
//   clears only if it is still the one shown, so an edit made during the save stays unsaved; on refusal the draft is kept and the
//   reason shows at the button (failure rule a). When saves overlap, only the reply of the last one sent is applied.
// No `base_rev` (last save wins, G53) and no `root_generation` (a save of the current mounts). `hooks` and `folders` are always sent.

import { useCallback, useRef, useState } from 'react'

import { agentClient } from '../../api/clientFactory'
import type { PresetSaveOk } from '../../api/busTypes'
import { putPresetView } from '../../slots/library/libraryQueries'
import { entryArgs, type DraftLists } from './presetDraft'
import { failureText } from './presetWords'

export type SaveState = { status: 'idle' } | { status: 'saving' } | { status: 'refused'; why: string }

/** One save: the snapshot `id` of the draft for `path`, with its `lists`. */
export interface SaveRequest {
  id: number
  path: string
  lists: DraftLists
}

/**
 * The save machine of one editor. `onSaved(id)` runs when the last save sent succeeded, with the snapshot id it sent; the answer
 * goes into the query data right after it, so the editor sees the snapshot marked saved before it sees the committed lists.
 */
export function useSavePreset(onSaved: (id: number) => void): { state: SaveState; save: (request: SaveRequest) => void } {
  const [state, setState] = useState<SaveState>({ status: 'idle' })
  const sent = useRef(0)
  const latestOnSaved = useRef(onSaved)
  latestOnSaved.current = onSaved

  const save = useCallback((request: SaveRequest) => {
    const number = ++sent.current
    setState({ status: 'saving' })
    agentClient.busCommand('preset.save', { path: request.path, ...entryArgs(request.lists) }).then(
      (answer: PresetSaveOk) => {
        if (number !== sent.current) return
        latestOnSaved.current(request.id)
        putPresetView(answer)
        setState({ status: 'idle' })
      },
      (e: unknown) => {
        if (number !== sent.current) return
        const why = failureText(e)
        console.error(`[PresetEditor] preset.save refused: ${why}`)
        setState({ status: 'refused', why })
      },
    )
  }, [])

  return { state, save }
}
