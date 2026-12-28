// The phone's stand-ins for what the PC app opens outside its page: the system's folder picker and the window of a refused start. Mounted once, in main.

import { useEffect, useRef } from 'react'

import { agentClient } from '../api/clientFactory'
import { returnFocus } from '../components/ui/returnFocus'
import { BlockedLaunchDialog } from './BlockedLaunchDialog'
import { closeBlockedLaunch, useBlockedLaunch } from './blockedLaunch'
import { FolderPickerDialog } from './FolderPickerDialog'
import { closeFolderPicker, useFolderPicker } from './folderPicker'

/** After the close: the dialog has unmounted by then, and the opener is no longer inert. */
function useFocusBack(shown: { opener: Element | null } | null): void {
  const last = useRef(shown)
  useEffect(() => {
    if (shown === null && last.current !== null) returnFocus(last.current.opener, null)
    last.current = shown
  }, [shown])
}

export function PhoneDialogs() {
  const blocked = useBlockedLaunch(s => s.blocked)
  const question = useFolderPicker(s => s.question)
  // Both are about the PC that was left: a path or an agent of it means nothing to the next one (ADR-0554).
  useEffect(
    () =>
      agentClient.onDaemonReplaced(() => {
        closeFolderPicker()
        closeBlockedLaunch()
      }),
    [],
  )
  useFocusBack(blocked)
  useFocusBack(question)
  return (
    <>
      {blocked !== null && <BlockedLaunchDialog key={blocked.at} blocked={blocked} />}
      {/* Last: the editor in the dialog above asks for folders too. */}
      {question !== null && <FolderPickerDialog question={question} />}
    </>
  )
}
