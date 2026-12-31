// ADR-0602 · ui-rules R61: which surface hides its scroll bar while it is still, and which box on the shared ScrollArea keeps its bar in view. A new pane
//   that scrolls joins the first list; a menu, a dialog or a box cut to a height never does. That each class stands on the box that scrolls is held by the
//   pane's own test.

import { describe, expect, it } from 'vitest'

import { rules, sources } from '../../styles/testing/sources'

/** How often each shipped component matches `what`; the ones that do not are left out. */
const uses = (what: RegExp) =>
  Object.fromEntries(
    sources()
      .filter(path => path.endsWith('.tsx'))
      .map(path => [path, rules(`src/${path}`).match(what)?.length ?? 0] as const)
      .filter(([, count]) => count > 0)
      .sort(([a], [b]) => (a < b ? -1 : 1)),
  )

describe('the scroll bars', () => {
  it('hide in what fills a pane, and nowhere else', () => {
    expect(uses(/engram-scrollbar-hides/g)).toEqual({
      'components/agent/AgentList.tsx': 1,
      'components/preset/AgentTargetEditor.tsx': 1,
      'components/preset/PresetEditor.tsx': 1,
      'slots/library/LibrarySlot.tsx': 3,
      'slots/library/detail/LibraryDetailPane.tsx': 1,
      'slots/library/list/ListTable.tsx': 1,
      'slots/library/tree/LibraryTreePane.tsx': 1,
    })
  })

  it('stay in view in the opened reasoning, the usage popup and the monitoring picker', () => {
    expect(uses(/<ScrollArea\b[^>]*\sbarInView\s/g)).toEqual({
      'components/slot/AgentMonitoringPicker.tsx': 1,
      'components/slot/UsageSlot.tsx': 1,
      'components/slot/chat/ThoughtRow.tsx': 1,
    })
  })
})
