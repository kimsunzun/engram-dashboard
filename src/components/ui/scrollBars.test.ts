// ADR-0602 · ui-rules R61: which surface hides its scroll bar while it is still, and which box on the shared ScrollArea keeps its bar in view. A new pane
//   that scrolls, or a card as high as its pane, joins the first list; a menu, a dialog or a box cut to a height never does. That each class stands on the box that scrolls is held by the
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
  it('hide in what fills a pane or a card as high as one, and nowhere else', () => {
    expect(uses(/engram-scrollbar-hides/g)).toEqual({
      'components/agent/AgentList.tsx': 1,
      'components/preset/AgentTargetEditor.tsx': 1,
      'components/preset/DetailFlyout.tsx': 1,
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

  // Beside the bar stand the ends of the rows: 44 px of pointer area would take the presses there all the time.
  it('one that stays in view takes the pointer in its own track only: the thumb and the padding around it', () => {
    const css = rules('src/components/ui/scroll-area.css')
    const declarations = (selector: string) =>
      [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
        .filter(m => m[1].trim() === selector)
        .flatMap(m => m[2].split(';').map(d => d.trim()).filter(d => d !== ''))
    expect(declarations('.engram-scrollbar')).toContain('padding: 2px')
    expect(declarations('.engram-scrollbar[data-in-view] .engram-scrollbar-thumb::before')).toEqual([
      'inset: -2px',
      'transform: none',
      'width: auto',
      'height: auto',
      'min-width: 0',
      'min-height: 0',
    ])
  })

  // The usage popup and the picker keep their text off the bar with 10 px of their own (their tests); the reasoning takes the variable.
  it('are 10 px wide on the shared ScrollArea', () => {
    expect(rules('src/styles/theme.css')).toMatch(/--scrollbar-size: 10px;/)
  })
})
