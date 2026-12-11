// The [Save] state machine over `preset.save` (PRD R47 · SD8). One save is out at a time: `save` sends nothing while one is out (the
//   editor turns [Save] and Ctrl+S off meanwhile), so each save is built from the draft as the last answer left it — two saves out
//   together raced (a later one leaving out a list the earlier one was still changing; a refusal hidden behind a later edit).
// On success the caller marks the snapshot it sent saved — in the draft it was sent from only, and only that snapshot, so an edit
//   made during the save stays unsaved — then the answer (the preset as committed) goes into the query data and a failure line goes.
//   On failure the draft is kept and the reason shows until the next successful save or a dismiss, whatever the draft has become
//   meanwhile (failure rule a).
// No `base_rev` (last save wins, G53); `root_generation` = the request's (`presetDraft.saveArgs`).

import { useCallback, useRef, useState } from 'react'

import { agentClient } from '../../api/clientFactory'
import type { PresetSaveArgs, PresetSaveOk } from '../../api/busTypes'
import { escapeControls } from '../../lib/launchText'
import { reasonCode } from '../../lib/refusalCode'
import { putPresetView } from '../../slots/library/libraryQueries'
import type { RootGeneration } from './presetDraft'
import { failureText } from './presetWords'

export interface SaveState {
  /** A save is out. */
  saving: boolean
  /** Why the last save failed; `null` = it did not, or the line was dismissed. */
  failure: string | null
}

/** One save: snapshot `id` of draft `instance`, as `preset.save` arguments under root generation `generation`. */
export interface SaveRequest {
  instance: number
  id: number
  generation: RootGeneration
  args: PresetSaveArgs
}

/** `busy` = another save was out, so this one was not sent. */
export type SaveOutcome = { status: 'saved' } | { status: 'failed'; error: unknown } | { status: 'busy' }

/**
 * The save machine of one editor. `onSaved(request)` runs when a save succeeded; the answer goes into the query data right after
 * it, so the editor sees the snapshot marked saved before it sees the committed lists.
 */
export function useSavePreset(onSaved: (request: SaveRequest) => void): {
  state: SaveState
  save: (request: SaveRequest) => Promise<SaveOutcome>
  dismiss: () => void
} {
  const [state, setState] = useState<SaveState>({ saving: false, failure: null })
  const out = useRef(false)
  const latestOnSaved = useRef(onSaved)
  latestOnSaved.current = onSaved

  const save = useCallback((request: SaveRequest): Promise<SaveOutcome> => {
    if (out.current) return Promise.resolve({ status: 'busy' })
    out.current = true
    setState(s => ({ ...s, saving: true }))
    return agentClient.busCommand('preset.save', request.args).then(
      (answer: PresetSaveOk): SaveOutcome => {
        out.current = false
        latestOnSaved.current(request)
        putPresetView(answer)
        setState({ saving: false, failure: null })
        return { status: 'saved' }
      },
      (e: unknown): SaveOutcome => {
        out.current = false
        const code = reasonCode(e)
        if (code === null) console.error(`[PresetEditor] preset.save failed: ${escapeControls(String(e))}`)
        else console.error(`[PresetEditor] preset.save refused: ${escapeControls(code)}`)
        setState({ saving: false, failure: failureText(e) })
        return { status: 'failed', error: e }
      },
    )
  }, [])
  const dismiss = useCallback(() => setState(s => ({ ...s, failure: null })), [])

  return { state, save, dismiss }
}
