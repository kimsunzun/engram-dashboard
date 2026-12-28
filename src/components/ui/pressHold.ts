// Whether the dialog around a control refuses presses for now (ui-rules R24: a question that just came up by itself). ★The look only★: the dialog
//   provides it and refuses the press itself; a control reads it to show that. A module of its own, so that a button does not load the
//   dialog's machinery (key bindings, the modal stack).

import { createContext } from 'react'

export const PressHoldContext = createContext(false)
