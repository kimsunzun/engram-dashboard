// The reasons a start was refused for, with the agent's preset editor to put them right — on a phone the dialog of what the PC shows in a window of its own.
// Closing keeps nothing back: every edit in it has applied at once.
// ADR-0497 · ADR-0551

import { useRef } from 'react'

import { BlockedAgent } from '../components/launch/BlockedAgent'
import { WHOLE_REASONS } from '../components/preset/ProblemList'
import { Button } from '../components/ui/Button'
import { Dialog } from '../components/ui/Dialog'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { LibraryQueryProvider } from '../slots/library/libraryQueries'
import { closeBlockedLaunch, useBlockedLaunch, type BlockedLaunch } from './blockedLaunch'

export function BlockedLaunchDialog({ blocked }: { blocked: BlockedLaunch }) {
  useLanguage()
  const root = useRef<HTMLDivElement>(null)
  // The answer can come when this dialog has given way to the next one.
  const closeThis = () => {
    if (useBlockedLaunch.getState().blocked === blocked) closeBlockedLaunch()
  }
  return (
    <Dialog
      testId="blocked-launch"
      title={t('launchBlocked.title')}
      maxWidth={440}
      onEscape={closeBlockedLaunch}
      onBack={closeBlockedLaunch}
      actions={
        <Button testId="blocked-launch-close" onClick={closeBlockedLaunch}>
          {t('launchBlocked.close')}
        </Button>
      }
    >
      <LibraryQueryProvider>
        {/* The editor fills its host, so the host has a height: the PC window's, where the screen has room for it. */}
        <div ref={root} tabIndex={-1} className={`flex h-[min(440px,55vh)] flex-col text-[12px] outline-none ${WHOLE_REASONS}`}>
          <BlockedAgent agentId={blocked.agentId} since={blocked.at} reasons={blocked.reasons} rootRef={root} onShownElsewhere={closeThis} />
        </div>
      </LibraryQueryProvider>
    </Dialog>
  )
}
