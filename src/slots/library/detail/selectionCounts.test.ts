import { describe, expect, it } from 'vitest'

import type { LibraryListOk } from '../../../api/busTypes'
import { countsNeedListing, selectionCounts } from './selectionCounts'

const listing: LibraryListOk = {
  folder: 'team',
  folders: [{ path: 'team/docs', name: 'docs' }],
  rows: [
    { path: 'team/a.md', kind: 'Instruction', name: 'a.md', references: 0, description: '' },
    { path: 'team/b.md', kind: 'Instruction', name: 'b.md', references: 0, description: '' },
    { path: 'team/review', kind: 'Skill', name: 'review', references: 0, description: '' },
    { path: 'team/review/SKILL.md', kind: 'SkillFile', name: 'SKILL.md', references: 0, description: '' },
    { path: 'team/broken.yaml', kind: null, name: 'broken.yaml', references: 0, description: '' },
  ],
  unavailable: [],
}

describe('selectionCounts — "N items selected" counts per kind (PRD R15)', () => {
  it('a selection of one kind is counted from its one kind word, without the listing', () => {
    expect(countsNeedListing(['preset'])).toBe(false)
    expect(selectionCounts(['x/a.yaml', 'x/b.yaml', 'x/c.yaml'], ['preset'], undefined)).toEqual([{ kind: 'preset', count: 3 }])
  })

  it("a mixed selection is counted from the listing's rows, in the filter order with folders first", () => {
    expect(countsNeedListing(['instruction', 'folder'])).toBe(true)
    const paths = ['team/a.md', 'team/review/SKILL.md', 'team/docs', 'team/b.md', 'team/broken.yaml']
    expect(selectionCounts(paths, ['instruction', 'folder', 'skill', 'file'], listing)).toEqual([
      { kind: 'folder', count: 1 },
      { kind: 'instruction', count: 2 },
      { kind: 'skill', count: 1 },
      { kind: 'file', count: 1 },
    ])
  })

  it('a path the listing does not hold (a search hit in a subfolder) gives no per-kind counts at all', () => {
    expect(countsNeedListing([])).toBe(true)
    expect(selectionCounts(['team/a.md', 'team/deep/x.md'], ['instruction'], listing)).toEqual([{ kind: 'instruction', count: 2 }])
    expect(selectionCounts(['team/a.md', 'team/deep/x.md'], ['instruction', 'preset'], listing)).toBeNull()
    expect(selectionCounts(['team/a.md', 'team/docs'], ['instruction', 'folder'], undefined)).toBeNull()
  })
})
