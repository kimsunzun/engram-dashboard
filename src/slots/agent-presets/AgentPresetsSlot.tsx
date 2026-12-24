// The agent preset slot (TRD §1-10 "Agent preset slot shell" · B15): one agent's preset editor (`PresetEditor`, agent target) and
//   nothing of the library screen — no tree, list or filter. It joins the library re-fetch causes (`useLibraryTriggers` — the
//   library, agent list or profile list changed, link back, the slot shown, the focus entering it; ADR-0426) and reports focus for
//   find-and-focus (`focusReport.ts`). It is the editor's host: the detail card attaches outside its right edge, and a press on
//   its empty space clears the editor's selected row (PRD L186). Every edit of the Presets area is on (PRD R31).
// ADR-0428

import { useRef, type RefObject } from 'react'

import PresetEditor from '../../components/preset/PresetEditor'
import { useViewStore } from '../../store/viewStore'
import { reportSlotFocus } from '../focusReport'
import { LibraryQueryProvider } from '../library/libraryQueries'
import { useLibraryTriggers } from '../library/useLibraryTriggers'

export default function AgentPresetsSlot({ slotId, agentId, title }: { slotId: string; agentId: string; title: string }) {
  const rootRef = useRef<HTMLDivElement>(null)
  const generation = useViewStore(s => s.slotGenerations[slotId] ?? 0)
  const report = () => reportSlotFocus(slotId, generation)
  return (
    <LibraryQueryProvider>
      <div
        ref={rootRef}
        data-focus-report={slotId}
        data-agent-presets-slot=""
        role="region"
        aria-label={title}
        // Focusable, so a press on empty space gives the slot the focus the report follows.
        tabIndex={-1}
        onPointerDownCapture={report}
        onFocusCapture={report}
        className="flex size-full flex-col p-1"
        style={{ fontFamily: 'var(--font-ui)', fontSize: '12px', color: 'var(--text)' }}
      >
        <AgentPresetsBody rootRef={rootRef} agentId={agentId} />
      </div>
    </LibraryQueryProvider>
  )
}

function AgentPresetsBody({ rootRef, agentId }: { rootRef: RefObject<HTMLDivElement | null>; agentId: string }) {
  useLibraryTriggers(rootRef)
  return (
    <PresetEditor
      key={agentId}
      target={{ kind: 'agent', agentId }}
      hostRef={rootRef}
      agentEdits={{ attach: true, detach: true, reorder: true, relink: true }}
    />
  )
}
