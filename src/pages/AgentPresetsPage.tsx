// An agent's preset window ("Presets…"), a kind of light window (`LightWindowPage.tsx`, which picks it and boots what it reads through): the agent's preset editor with
//   every edit of the preset slot (`AgentPresetsSlot.tsx`) and no detail card — the window has no room beside it. How it closes = the frame and
//   `components/window/lightWindow.ts`.
// ADR-0591

import { useEffect, useRef, type RefObject } from 'react'

import PresetEditor from '../components/preset/PresetEditor'
import { WHOLE_REASONS } from '../components/preset/ProblemList'
import { useWindowEditor } from '../components/preset/useWindowEditor'
import LightWindowFrame from '../components/window/LightWindowFrame'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { kindIcon } from '../slots/library/kindIcon'
import { useAgentPresetsView } from '../slots/library/libraryQueries'
import { reportFirstPaint } from '../theme/firstPaint'
import type { LightWindowKindProps } from './LightWindowPage'

/** `name` = the agent's name as the shell knew it when the window opened, for the title until the editor's own read answers; empty = not known. */
export default function AgentPresetsPage({ agentId, name, attached }: LightWindowKindProps & { agentId: string; name: string }) {
  useLanguage()
  const rootRef = useRef<HTMLDivElement>(null)
  const read = useAgentPresetsView(attached ? agentId : null).data
  const agent = read?.name ?? name
  // The title and the editor's own loading line are something to show.
  useEffect(() => reportFirstPaint(null), [])
  return (
    <LightWindowFrame
      icon={kindIcon('Preset')}
      title={t('slot.presetsTitle', { agent: agent.trim() === '' ? t('slot.presetsAgentUnknown') : agent })}
      contentRef={rootRef}
      className={`p-[12px] ${WHOLE_REASONS}`}
    >
      {attached && <Editor agentId={agentId} rootRef={rootRef} />}
    </LightWindowFrame>
  )
}

function Editor({ agentId, rootRef }: { agentId: string; rootRef: RefObject<HTMLDivElement | null> }) {
  useWindowEditor(rootRef)
  return (
    <div style={{ flex: 1, minHeight: 0 }}>
      <PresetEditor
        target={{ kind: 'agent', agentId }}
        noCard
        hostRef={rootRef}
        agentEdits={{ attach: true, detach: true, reorder: true, relink: true }}
      />
    </div>
  )
}
