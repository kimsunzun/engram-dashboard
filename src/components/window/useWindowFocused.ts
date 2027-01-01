// Whether this window has the OS focus, for a window the shell sends no window facts to (a light window is not in the tab model, `window_frame` refuses it). Tauri's own
//   focus events are the ones the shell's window facts come from (`WindowEvent::Focused` in `src-tauri/src/pc/run.rs`), so a small window dims at the same moments.
// The page asks once for the whole window (`LightWindowPage.tsx`) and the title row reads the answer from the context: a frame comes and goes with what the window shows, and
//   an event told to an earlier frame would be lost.
// ★The target must be of the kind `Window`★: Tauri sends these two events to listeners of that kind only (tauri 2.11.3 `manager/window.rs` `emit_to_window`), and a bare
//   label as target (`windowIpc`) hears nothing.
// ADR-0599

import { createContext, useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import { listenThen } from '../../api/shellMirror'

const EVT_FOCUS = 'tauri://focus'
const EVT_BLUR = 'tauri://blur'

export const WindowFocusedContext = createContext(true)

/**
 * `activated` = what the shell knows of the focus when the page loads (`LightWindowView.activated`), `undefined` = not read yet. It counts until the first event: a window that
 * comes up without the focus gets none, and a page loaded again none for the focus its window has already. The OS cannot be asked instead: on the first load the window is still hidden.
 */
export function useWindowFocused(activated: boolean | undefined): boolean {
  const [told, setTold] = useState<boolean | null>(null)
  useEffect(() => {
    const follow = (event: string, value: boolean) =>
      listenThen(
        {
          tag: 'windowFocus',
          event,
          listen: (name, handler) => listen(name, e => handler(e.payload), { target: { kind: 'Window', label: getCurrentWindow().label } }),
          onEvent: () => setTold(value),
          deaf: 'the title row may dim at the wrong moments',
        },
        () => {},
      )
    const offs = [follow(EVT_FOCUS, true), follow(EVT_BLUR, false)]
    return () => offs.forEach(off => off())
  }, [])
  return told ?? activated ?? true
}
