// Whether this window is on the screen at all — not minimized, not hidden to the tray. A window behind another one counts as shown.
// ★`document.visibilityState` alone does not say it★: WebView2 reports `visible` for a minimized or hidden window until its host clears the
//   controller's `IsVisible`, and wry sets that once at creation and skips `WM_SIZE` for a minimize (read in wry 0.55.1 `webview2/mod.rs`;
//   tauri-apps/tauri#10592, tauri-apps/wry#1984). So the shell is asked, through Tauri's own getters (`core:default` grants them to every
//   window). `hidden` from the page is still believed.
// ★An answer is about the moment it was asked, not about now★: it says when it was asked and when it came, and who counts shown time counts only
//   between two answers that said shown (`inputGate.ts`). Nothing tells the page of a window shown without being activated, so the caller also
//   asks on a timer of its own.
// ★A phone's page speaks for itself★: Android keeps `visibilityState` right, and Tauri's getters do not answer there — `isVisible` is false for a window
//   in full view, `isMinimized` fails.
// ADR-0547

import { getCurrentWindow } from '@tauri-apps/api/window'

import { isPhone } from '../../device/phone'

/** The shell's answer; `null` = nothing to ask (a phone, a plain browser, a test). */
function askShell(): Promise<boolean> | null {
  if (isPhone()) return null
  try {
    const win = getCurrentWindow()
    return Promise.all([win.isVisible(), win.isMinimized()]).then(([visible, minimized]) => visible && !minimized)
  } catch {
    return null
  }
}

/** Whether the window was shown, sampled somewhere between `asked` and `answered` (`performance.now()`). */
export type WindowAnswer = (shown: boolean, asked: number, answered: number) => void

/**
 * Asks whether this window is shown: at every `ask`, and whenever the window gets or loses the focus or the page's visibility changes, until
 * `stop`. An answer overtaken by a later one is dropped; none comes after `stop`. Without a shell the answer comes inside `ask`. A shell that
 * refuses to answer leaves the page's own word, so a question can always be answered in the end.
 */
export function watchWindow(onAnswer: WindowAnswer): { ask: () => void; stop: () => void } {
  let asks = 0
  let taken = 0
  const ask = () => {
    const mine = ++asks
    const asked = performance.now()
    const take = (shown: boolean) => {
      if (mine < taken) return
      taken = mine
      onAnswer(shown, asked, performance.now())
    }
    const answer = document.visibilityState === 'visible' ? askShell() : false
    if (answer === null) take(true)
    else if (answer === false) take(false)
    else
      answer.then(take, (e: unknown) => {
        console.warn('[windowShown] the shell did not say whether the window is shown:', e)
        take(document.visibilityState === 'visible')
      })
  }
  window.addEventListener('focus', ask)
  window.addEventListener('blur', ask)
  document.addEventListener('visibilitychange', ask)
  return {
    ask,
    stop: () => {
      taken = Infinity
      window.removeEventListener('focus', ask)
      window.removeEventListener('blur', ask)
      document.removeEventListener('visibilitychange', ask)
    },
  }
}
