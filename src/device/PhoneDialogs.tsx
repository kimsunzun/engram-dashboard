// The phone's stand-ins for what the PC app opens outside its page: the system's folder picker and the window of a refused start. Mounted once, in main.

import { useEffect } from 'react'

import { agentClient } from '../api/clientFactory'
import { useDialogReturn } from '../components/ui/useDialogReturn'
import { BlockedLaunchDialog } from './BlockedLaunchDialog'
import { closeBlockedLaunch, useBlockedLaunch } from './blockedLaunch'
import { FolderPickerDialog } from './FolderPickerDialog'
import { closeFolderPicker, useFolderPicker } from './folderPicker'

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
  useDialogReturn(blocked !== null, { opener: blocked?.opener })
  useDialogReturn(question !== null, { opener: question?.opener })
  return (
    <>
      {blocked !== null && <BlockedLaunchDialog key={blocked.at} blocked={blocked} />}
      {/* Last: the editor in the dialog above asks for folders too. */}
      {question !== null && <FolderPickerDialog question={question} />}
    </>
  )
}
