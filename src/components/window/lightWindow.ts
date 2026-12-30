// The close of a light window, seen from its page. × · Esc and every command ask the shell, which asks the page (`light-window:close`): the page waits for the
//   edits it sent, then hands the ask back. All went through = the shell closes the window; one failed = it stays open with that edit's line. A second
//   request the shell carries out by itself, also over a page that hangs. How long the wait can be is the time limit of each edit.
// ADR-0591

import { createContext, useCallback, useContext, useMemo, useRef } from 'react'
import { invoke } from '@tauri-apps/api/core'

import type { CloseAsk } from '../../../src-tauri/bindings/CloseAsk'

export interface LightWindow {
  /** × and Esc. */
  close: () => void
  /**
   * Keeps the window open while `work` runs — called as an edit is sent. It resolves to whether the edit is done with; `false` = the person has to
   * read a line about it. It must not reject: outside a light window nobody looks at it.
   */
  hold: (work: Promise<boolean>) => void
}

/** Outside a light window (a slot, a phone's dialog) nothing waits for an edit. */
export const LightWindowContext = createContext<LightWindow>({ close: () => {}, hold: () => {} })

export function useCloseHold(): LightWindow['hold'] {
  return useContext(LightWindowContext).hold
}

/** The page's side: `answer` takes the shell's ask, from the event or from `light_window_view`. */
export function useLightWindowClose(): { light: LightWindow; answer: (ask: CloseAsk) => void } {
  const running = useRef(new Set<Promise<boolean>>())
  // The event and the read can both bring one ask.
  const answered = useRef(0)

  const light = useMemo<LightWindow>(
    () => ({
      close: () => {
        invoke<void>('close_light_window').catch(e => console.warn('[lightWindow] close failed:', e))
      },
      hold: work => {
        const held: Promise<boolean> = work
          .catch(() => false)
          .then(done => {
            running.current.delete(held)
            return done
          })
        running.current.add(held)
      },
    }),
    [],
  )
  const answer = useCallback(({ ask }: CloseAsk) => {
    if (ask <= answered.current) return
    answered.current = ask
    void (async () => {
      let close = true
      // An edit pressed during the wait is waited for too.
      while (running.current.size > 0) {
        const done = await Promise.all(running.current)
        close &&= done.every(Boolean)
      }
      await invoke<void>('settle_light_window_close', { ask, close })
    })().catch(e => console.warn('[lightWindow] settling the close failed:', e))
  }, [])
  return { light, answer }
}
