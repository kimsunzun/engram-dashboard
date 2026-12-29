// Whether the settings group around a control is off (`SettingsGroup`'s `off`, `SettingsParts.tsx`): every shared control in it but one reads this and is
//   unavailable, on top of its own `disabled`, so no screen turns them off one by one. ★Not `DisclosureButton`★: opening a detail changes nothing.
// ★It ends at a dialog★: `Modal` sets it back.
// A module of its own, so that a button does not load the settings parts.

import { createContext } from 'react'

export const GroupOffContext = createContext(false)
