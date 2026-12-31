// Whether this window has the OS focus, for a window the shell sends no window facts to (a light window is not in the tab model, `window_frame` refuses it). Tauri's own
//   focus events are the ones the shell's window facts come from (`WindowEvent::Focused` in `src-tauri/src/pc/run.rs`), so a small window dims at the same moments.
// ★The target must be of the kind `Window`★: Tauri sends these two events to listeners of that kind only (tauri 2.11.3 `manager/window.rs` `emit_to_window`), and a bare
//   label as target (`windowIpc`) hears nothing.
// ADR-0599

import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import { listenThen } from '../../api/shellMirror'

const EVT_FOCUS = 'tauri://focus'
const EVT_BLUR = 'tauri://blur'

/** `true` until the window has said otherwise. */
export function useWindowFocused(): boolean {
  const [focused, setFocused] = useState(true)
  useEffect(() => {
    let told = false
    const follow = (event: string, value: boolean) =>
      listenThen(
        {
          tag: 'windowFocus',
          event,
          listen: (name, handler) => listen(name, e => handler(e.payload), { target: { kind: 'Window', label: getCurrentWindow().label } }),
          onEvent: () => {
            told = true
            setFocused(value)
          },
          deaf: 'the title row may dim at the wrong moments',
        },
        // A change before the registration was missed. A window that is opened behind another one gets no event at all.
        () => {
          if (!told) setFocused(document.hasFocus())
        },
      )
    const offs = [follow(EVT_FOCUS, true), follow(EVT_BLUR, false)]
    return () => offs.forEach(off => off())
  }, [])
  return focused
}
