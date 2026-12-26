// Whether this window is on the screen at all — not minimized, not hidden to the tray. A window behind another one counts as shown.
// ★`document.visibilityState` alone does not say it★: WebView2 reports `visible` for a minimized or hidden window until its host clears the
//   controller's `IsVisible`, and wry sets that once at creation and skips `WM_SIZE` for a minimize (read in wry 0.55.1 `webview2/mod.rs`;
//   tauri-apps/tauri#10592, tauri-apps/wry#1984). So the shell is asked, through Tauri's own getters (`core:default` grants them to every
//   window). `hidden` from the page is still believed.
// ★Asked again, not told★: a restore brings a window focus event, but a window shown without being activated brings nothing, so it is also
//   asked every POLL_MS while someone watches.
// ADR-0547

import { useLayoutEffect, useState } from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'

const POLL_MS = 500

/** The shell's answer; `null` = no shell to ask (a plain browser, a test). */
function askShell(): Promise<boolean> | null {
  try {
    const win = getCurrentWindow()
    return Promise.all([win.isVisible(), win.isMinimized()]).then(([visible, minimized]) => visible && !minimized)
  } catch {
    return null
  }
}

/**
 * Whether this window is shown, followed while `watching`; `false` until the first answer and while not watching. A shell that refuses to
 * answer leaves the page's own word, so a question can always be answered in the end.
 */
export function useWindowShown(watching: boolean): boolean {
  const [shown, setShown] = useState(false)
  useLayoutEffect(() => {
    if (!watching) return
    let asked = 0
    let taken = 0
    const ask = () => {
      const mine = ++asked
      const take = (now: boolean) => {
        if (mine < taken) return
        taken = mine
        setShown(now)
      }
      const answer = document.visibilityState === 'visible' ? askShell() : Promise.resolve(false)
      if (answer === null) take(true)
      else
        answer.then(take, (e: unknown) => {
          console.warn('[windowShown] the shell did not say whether the window is shown:', e)
          take(true)
        })
    }
    ask()
    const timer = setInterval(ask, POLL_MS)
    window.addEventListener('focus', ask)
    window.addEventListener('blur', ask)
    document.addEventListener('visibilitychange', ask)
    return () => {
      taken = Infinity
      clearInterval(timer)
      window.removeEventListener('focus', ask)
      window.removeEventListener('blur', ask)
      document.removeEventListener('visibilitychange', ask)
      setShown(false)
    }
  }, [watching])
  return shown
}
